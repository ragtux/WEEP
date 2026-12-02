//! One debug session: the adapter spawned on its pipes and taken through
//! the protocol's handshake. `initialize` goes out first; its answer
//! brings the adapter's capabilities and sends `launch` (or `attach`); the
//! adapter's `initialized` event then asks for the configuration: the
//! breakpoints of every file, then `configurationDone`, whose answer is
//! [`Event::Running`]. lldb-dap answers `launch` only after
//! `configurationDone`, so nothing here waits for that answer.
//!
//! Nothing blocks: a request is written by the writer thread and its
//! answer arrives on a later [`Client::poll`] as [`Event::Response`] with
//! the id the request was given; `wake` tells the owner to poll. Requests
//! made before the configuration is sent wait in a queue: breakpoints (line,
//! function and exception ones) go out with the configuration, the rest
//! right after it.
//!
//! The adapter's reverse requests: `runInTerminal` becomes
//! [`Event::RunInTerminal`], answered by [`Client::answer_run_in_terminal`];
//! any other is declined.
//!
//! What the client does on its own with LLDB (M9): the Rust panic's
//! function breakpoint becomes a regex breakpoint set through LLDB's
//! command channel ([`Client::set_function_breakpoints`]); the launch's
//! `initCommands` set `stop-disassembly-display never` (a frame keeps its
//! file after a call that never returns) and its arguments turn on
//! lldb-dap's auto summaries; lldb-dap's one-time "baseline" answer to
//! `threads` is taken before the first stop's own `threads`; a
//! watchpoint's stop is reported with DAP's reason "data breakpoint". It
//! keeps each frame's instruction pointer and each variable's memory
//! reference until the next stop, for the disassembly and memory views.

use crate::eval::{self, EvalRequest, Walk};
use crate::protocol::{self, FunctionPart, Pending};
use crate::transport::{self, Incoming, Wake};
use crate::{
    AdapterCommand, Breakpoint, DataBreakpoint, EvalContext, Event, FunctionBreakpoint, RequestId,
    Response, SourceBreakpoint, StackFrame, Start, Thread, ThreadStack, RUST_PANIC,
    RUST_PANIC_REGEX,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;

/// lldb-dap's default `commandEscapePrefix`: a `repl` evaluation starting
/// with it is an LLDB command ([`Client::command`]).
pub const COMMAND_ESCAPE: &str = "`";

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// `initialize` sent, not answered.
    Initializing,
    /// `launch`/`attach` sent; waiting for `initialized`.
    Configuring,
    /// The configuration went out; requests go straight to the pipe.
    Configured,
    /// The adapter exited, or was killed.
    Over,
}

/// The LLDB breakpoint name the panic's regex breakpoint carries
/// (`breakpoint list weep_rust_panic`).
const PANIC_BREAKPOINT_NAME: &str = "weep_rust_panic";

/// LLDB's setting behind [`Client::set_step_filter`].
const STEP_AVOID: &str = "target.process.thread.step-avoid-regexp";

/// A `setFunctionBreakpoints` split in parts, waiting for their answers.
struct FunctionJoin {
    /// The owner's breakpoints in order: `true` for the panic's.
    panic_slots: Vec<bool>,
    adapter: Option<Result<Vec<Breakpoint>, String>>,
    panic: Option<Breakpoint>,
    waiting: usize,
}

/// [`Client::all_stacks`] waiting for the threads' stacks.
struct StacksJoin {
    threads: Vec<Thread>,
    frames: Vec<Option<Vec<StackFrame>>>,
    waiting: usize,
}

/// A request made before the configuration went out.
struct Queued {
    id: RequestId,
    command: &'static str,
    arguments: Value,
    pending: Pending,
}

/// One debug session: the adapter process and the protocol state.
pub struct Client {
    name: String,
    child: Child,
    socket_address: Option<crate::socket::Address>,
    adapter: AdapterCommand,
    /// js-debug's launcher stays connected while the target handles DAP
    /// requests on its own connection.
    launcher: Option<crate::socket::Connection>,
    node_target: Option<(String, Value)>,
    node_breakpoints: HashMap<PathBuf, Vec<SourceBreakpoint>>,
    node_filters: Vec<String>,
    out: Sender<Vec<u8>>,
    incoming: Receiver<Incoming>,
    stderr: Receiver<String>,
    wake: Wake,
    /// The seq of the next message on the wire (requests and the answers
    /// to the adapter's requests share it).
    next_seq: i64,
    /// The next id handed to the owner.
    next_id: i64,
    phase: Phase,
    start: Option<Start>,
    attach: bool,
    /// The breakpoints to send on `initialized`, with the ids their
    /// answers will carry.
    initial_breakpoints: Vec<(RequestId, PathBuf, Vec<SourceBreakpoint>)>,
    queued: Vec<Queued>,
    /// Requests on the wire by seq: the owner's id (none for the client's
    /// own) and what the answer means.
    pending: HashMap<i64, (Option<RequestId>, Pending)>,
    capabilities: Value,
    /// The file of each breakpoint id the adapter answered: its
    /// `breakpoint` events leave the source out.
    breakpoint_paths: HashMap<i64, PathBuf>,
    /// Events made here rather than read off the pipe (a request after
    /// the end, a failed handshake); they come first on the next poll.
    local: Vec<Event>,
    terminate_sent: bool,
    disconnect_sent: bool,
    terminated_reported: bool,
    running_reported: bool,
    /// A `pause` went out and no stop came yet (lldb-dap reports the stop
    /// a pause makes as an "exception", "signal SIGSTOP").
    pausing: bool,
    /// `stopOnEntry` was asked and the first stop has not come yet (the
    /// same SIGSTOP "exception" in lldb-dap).
    entry_pending: bool,
    /// The LLDB id of the Rust panic's regex breakpoint, while set.
    panic_breakpoint: Option<i64>,
    /// lldb-dap answers the first `threads` after `configurationDone` from
    /// the threads it had then (the protocol's "baseline", which lets a
    /// client name a thread while the debuggee runs), once. Not asked for
    /// before a stop, that stale answer would go to the stop's first
    /// `threads` and miss every thread started since.
    baseline_pending: bool,
    /// A stop came since the configuration.
    stopped_once: bool,
    function_joins: HashMap<RequestId, FunctionJoin>,
    stacks_joins: HashMap<RequestId, StacksJoin>,
    /// Since the last stop: each frame's instruction pointer ...
    instruction_pointers: HashMap<i64, String>,
    /// ... and each variable's memory reference, by its container and name.
    memory_references: HashMap<(i64, String), String>,
}

impl Client {
    /// Starts `adapter`, sends `initialize`, then `launch`/`attach`; on the
    /// adapter's `initialized` event sends `breakpoints` (per file) and
    /// `configurationDone`, then reports [`Event::Running`]. `wake` runs on
    /// a worker thread whenever something arrived, so the owner knows to
    /// [`Client::poll`].
    ///
    /// The answers to these first `setBreakpoints` arrive as
    /// [`Response::SetBreakpoints`] with ids the owner never saw: match
    /// them by their path. Rust's formatters
    /// ([`crate::rust_init_commands`]) go with the `launch`/`attach`.
    pub fn start(
        adapter: &AdapterCommand,
        start: Start,
        breakpoints: Vec<(PathBuf, Vec<SourceBreakpoint>)>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Client, String> {
        let wake: Wake = Arc::new(wake);
        let mut cmd = std::process::Command::new(&adapter.program);
        if adapter.name == "lldb-dap" {
            crate::adapters::lldb_environment(&mut cmd);
        }
        cmd.args(&adapter.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Start::Launch(launch) = &start {
            if launch.cwd.is_dir() {
                cmd.current_dir(&launch.cwd);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", adapter.program.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let (out_tx, out_rx) = channel::<Vec<u8>>();
        let (in_tx, in_rx) = channel::<Incoming>();
        let (err_tx, err_rx) = channel::<String>();
        let socket_address = if matches!(adapter.name.as_str(), "delve" | "js-debug") {
            Some(crate::socket::announced(
                stdout,
                out_rx,
                in_tx,
                err_tx.clone(),
                wake.clone(),
            ))
        } else {
            transport::spawn_writer(Box::new(stdin), out_rx);
            transport::spawn_reader(Box::new(stdout), in_tx, wake.clone());
            None
        };
        transport::spawn_stderr(Box::new(stderr), err_tx, wake.clone());
        let attach = !matches!(start, Start::Launch(_));
        let entry_pending = matches!(&start, Start::Launch(l) if l.stop_on_entry);
        let mut client = Client {
            name: adapter.name.clone(),
            child,
            socket_address,
            adapter: adapter.clone(),
            launcher: None,
            node_target: None,
            node_breakpoints: if adapter.name == "js-debug" {
                breakpoints.iter().cloned().collect()
            } else {
                HashMap::new()
            },
            node_filters: Vec::new(),
            out: out_tx,
            incoming: in_rx,
            stderr: err_rx,
            wake,
            next_seq: 1,
            next_id: 1,
            phase: Phase::Initializing,
            start: Some(start),
            attach,
            initial_breakpoints: Vec::new(),
            queued: Vec::new(),
            pending: HashMap::new(),
            capabilities: Value::Null,
            breakpoint_paths: HashMap::new(),
            local: Vec::new(),
            terminate_sent: false,
            disconnect_sent: false,
            terminated_reported: false,
            running_reported: false,
            pausing: false,
            entry_pending,
            panic_breakpoint: None,
            baseline_pending: false,
            stopped_once: false,
            function_joins: HashMap::new(),
            stacks_joins: HashMap::new(),
            instruction_pointers: HashMap::new(),
            memory_references: HashMap::new(),
        };
        client.initial_breakpoints = breakpoints
            .into_iter()
            .map(|(path, rows)| (client.allocate(), path, rows))
            .collect();
        client.write(
            None,
            "initialize",
            protocol::initialize_arguments(adapter.adapter_id()),
            Pending::Initialize,
        );
        Ok(client)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The adapter's answer to `initialize` (`supportsConditionalBreakpoints`,
    /// `exceptionBreakpointFilters`, ...); null until it arrived.
    pub fn capabilities(&self) -> &Value {
        &self.capabilities
    }

    /// Whether the adapter declared the `supports<Name>` capability, e.g.
    /// `supports("supportsTerminateRequest")`.
    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities
            .get(capability)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Whether the session attached to a running process (rather than
    /// launching one).
    pub fn is_attach(&self) -> bool {
        self.attach
    }

    /// Whether the session is over (the adapter exited or was killed).
    pub fn is_over(&self) -> bool {
        self.phase == Phase::Over
    }

    /// The adapter's process id.
    pub fn adapter_pid(&self) -> u32 {
        self.child.id()
    }

    /// The adapter is LLDB's (lldb-dap, or its old name lldb-vscode): its
    /// `repl` runs LLDB commands behind [`COMMAND_ESCAPE`].
    pub fn is_lldb(&self) -> bool {
        self.name.contains("lldb")
    }

    /// Whether [`Client::drop_frame`] can work: the adapter's
    /// `restartFrame`, or LLDB's `thread return`.
    pub fn can_drop_frame(&self) -> bool {
        self.supports("supportsRestartFrame") || self.is_lldb()
    }

    fn allocate(&mut self) -> RequestId {
        let id = RequestId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Puts a request on the wire now.
    fn write(&mut self, id: Option<RequestId>, command: &str, arguments: Value, pending: Pending) {
        if command == "threads" && self.baseline_pending {
            self.baseline_pending = false;
            if self.stopped_once {
                // The stale baseline answers this one, dropped.
                self.write(None, "threads", json!({}), Pending::Ack);
            }
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        let body = json!({
            "seq": seq,
            "type": "request",
            "command": command,
            "arguments": arguments,
        });
        self.pending.insert(seq, (id, pending));
        let _ = self.out.send(transport::frame(&body.to_string()));
    }

    /// One of the owner's requests: on the wire once the configuration
    /// went out, queued before, answered with an error after the end.
    fn request(&mut self, command: &'static str, arguments: Value, pending: Pending) -> RequestId {
        let id = self.allocate();
        match self.phase {
            Phase::Configured => self.send_queued(Queued {
                id,
                command,
                arguments,
                pending,
            }),
            Phase::Initializing | Phase::Configuring => self.queued.push(Queued {
                id,
                command,
                arguments,
                pending,
            }),
            Phase::Over => {
                self.local.push(Event::Response {
                    id,
                    result: Err(format!("{}: the debug session is over", self.name)),
                });
                (self.wake)();
            }
        }
        id
    }

    /// Writes one of the owner's requests, the capabilities known: the
    /// exception filters cut to the adapter's, a request the adapter cannot
    /// take answered here.
    fn send_queued(&mut self, q: Queued) {
        let refuse = match &q.pending {
            Pending::SetFunctionBreakpoints => !self.supports("supportsFunctionBreakpoints"),
            Pending::ExceptionInfo => !self.supports("supportsExceptionInfoRequest"),
            Pending::ReadMemory => !self.supports("supportsReadMemoryRequest"),
            Pending::WriteMemory => !self.supports("supportsWriteMemoryRequest"),
            Pending::Disassemble => !self.supports("supportsDisassembleRequest"),
            Pending::DataBreakpointInfo | Pending::SetDataBreakpoints => {
                !self.supports("supportsDataBreakpoints")
            }
            _ => false,
        };
        if refuse {
            self.local.push(Event::Response {
                id: q.id,
                result: Err(format!("{} cannot take a {} request", self.name, q.command)),
            });
            (self.wake)();
            return;
        }
        if q.pending == Pending::SetFunctionBreakpoints
            && self.is_lldb()
            && (self.panic_breakpoint.is_some() || names_panic(&q.arguments))
        {
            return self.split_function_breakpoints(q);
        }
        let arguments = match &q.pending {
            Pending::SetExceptionBreakpoints(filters) => {
                protocol::set_exception_breakpoints_arguments(filters, &self.capabilities)
            }
            _ => q.arguments,
        };
        self.write(Some(q.id), q.command, arguments, q.pending);
    }

    /// [`RUST_PANIC`] with LLDB: lldb-dap looks a function breakpoint up
    /// by name only, and Rust 1.9x's `__rustc::rust_panic` (v0 mangled,
    /// in a std without debug info) answers to neither `rust_panic` nor its
    /// full name. So the owner's list goes out without it, the previous
    /// panic breakpoint is deleted and a regex breakpoint
    /// ([`RUST_PANIC_REGEX`]) is set through LLDB's command channel, which
    /// binds the symbol under any toolchain's name. The owner's answer
    /// merges the parts in its order: the panic's slot carries the LLDB
    /// breakpoint's id, which a stop on it names in `hitBreakpointIds`.
    /// All parts are written at once, so a split made during the
    /// configuration is in place before `configurationDone` runs the
    /// debuggee.
    fn split_function_breakpoints(&mut self, q: Queued) {
        let rows: Vec<Value> = q
            .arguments
            .get("breakpoints")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let is_panic = |row: &Value| row.get("name").and_then(Value::as_str) == Some(RUST_PANIC);
        let panic_slots: Vec<bool> = rows.iter().map(is_panic).collect();
        let panic_condition = rows.iter().find(|r| is_panic(r)).map(|r| {
            r.get("condition")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        let adapter_rows: Vec<Value> = rows.into_iter().filter(|r| !is_panic(r)).collect();
        let owner = q.id;
        let mut waiting = 1;
        self.write(
            None,
            "setFunctionBreakpoints",
            json!({ "breakpoints": adapter_rows }),
            Pending::FunctionPart {
                owner,
                part: FunctionPart::Adapter,
            },
        );
        if let Some(old) = self.panic_breakpoint.take() {
            waiting += 1;
            let line = format!("{COMMAND_ESCAPE}breakpoint delete {old}");
            self.write(
                None,
                "evaluate",
                protocol::evaluate_arguments(&line, None, EvalContext::Repl),
                Pending::FunctionPart {
                    owner,
                    part: FunctionPart::Delete,
                },
            );
        }
        if let Some(condition) = panic_condition {
            waiting += 1;
            let line = panic_breakpoint_command(condition.as_deref());
            self.write(
                None,
                "evaluate",
                protocol::evaluate_arguments(&line, None, EvalContext::Repl),
                Pending::FunctionPart {
                    owner,
                    part: FunctionPart::Panic,
                },
            );
        }
        self.function_joins.insert(
            owner,
            FunctionJoin {
                panic_slots,
                adapter: None,
                panic: None,
                waiting,
            },
        );
    }

    /// One part of a split `setFunctionBreakpoints` answered; the owner's
    /// answer once all have.
    fn function_part(
        &mut self,
        owner: RequestId,
        part: FunctionPart,
        error: Option<String>,
        body: &Value,
        events: &mut Vec<Event>,
    ) {
        let Some(join) = self.function_joins.get_mut(&owner) else {
            return;
        };
        join.waiting -= 1;
        match part {
            FunctionPart::Adapter => {
                join.adapter = Some(match error {
                    None => match protocol::response(&Pending::SetFunctionBreakpoints, body) {
                        Response::SetFunctionBreakpoints(bps) => Ok(bps),
                        _ => Ok(Vec::new()),
                    },
                    Some(e) => Err(e),
                });
            }
            FunctionPart::Delete => {}
            FunctionPart::Panic => {
                let bp = match error {
                    None => protocol::command_breakpoint(
                        body.get("result").and_then(Value::as_str).unwrap_or(""),
                    ),
                    Some(e) => Breakpoint {
                        message: Some(eval::clean_error(&e)),
                        ..Default::default()
                    },
                };
                self.panic_breakpoint = bp.id;
                join.panic = Some(bp);
            }
        }
        if join.waiting > 0 {
            return;
        }
        let Some(join) = self.function_joins.remove(&owner) else {
            return;
        };
        let result = match join.adapter.unwrap_or(Ok(Vec::new())) {
            Ok(adapter) => {
                let mut adapter = adapter.into_iter();
                let panic = join.panic.unwrap_or_default();
                Ok(Response::SetFunctionBreakpoints(
                    join.panic_slots
                        .iter()
                        .map(|&p| {
                            if p {
                                panic.clone()
                            } else {
                                adapter.next().unwrap_or_default()
                            }
                        })
                        .collect(),
                ))
            }
            Err(e) => Err(e),
        };
        events.push(Event::Response { id: owner, result });
    }

    /// [`Client::all_stacks`]: the threads answered; a `stackTrace` for
    /// each goes out.
    fn stacks_threads(
        &mut self,
        owner: RequestId,
        error: Option<String>,
        body: &Value,
        events: &mut Vec<Event>,
    ) {
        if let Some(e) = error {
            events.push(Event::Response {
                id: owner,
                result: Err(e),
            });
            return;
        }
        let threads: Vec<Thread> = body
            .get("threads")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(protocol::thread).collect())
            .unwrap_or_default();
        if threads.is_empty() || self.phase != Phase::Configured {
            events.push(Event::Response {
                id: owner,
                result: Ok(Response::AllStacks(Vec::new())),
            });
            return;
        }
        for (index, t) in threads.iter().enumerate() {
            self.write(
                None,
                "stackTrace",
                json!({"threadId": t.id, "startFrame": 0}),
                Pending::AllStacksTrace { owner, index },
            );
        }
        self.stacks_joins.insert(
            owner,
            StacksJoin {
                frames: vec![None; threads.len()],
                waiting: threads.len(),
                threads,
            },
        );
    }

    /// One thread's stack for [`Client::all_stacks`]; the answer once all
    /// came (a thread gone meanwhile has no frames).
    fn stacks_trace(
        &mut self,
        owner: RequestId,
        index: usize,
        error: Option<String>,
        body: &Value,
        events: &mut Vec<Event>,
    ) {
        if error.is_none() {
            self.remember_frames(body);
        }
        let Some(join) = self.stacks_joins.get_mut(&owner) else {
            return;
        };
        if let Some(slot) = join.frames.get_mut(index) {
            *slot = Some(match error {
                None => body
                    .get("stackFrames")
                    .and_then(Value::as_array)
                    .map(|rows| rows.iter().filter_map(protocol::stack_frame).collect())
                    .unwrap_or_default(),
                Some(_) => Vec::new(),
            });
        }
        join.waiting -= 1;
        if join.waiting > 0 {
            return;
        }
        let Some(join) = self.stacks_joins.remove(&owner) else {
            return;
        };
        let stacks = join
            .threads
            .into_iter()
            .zip(join.frames)
            .map(|(thread, frames)| ThreadStack {
                thread,
                frames: frames.unwrap_or_default(),
            })
            .collect();
        events.push(Event::Response {
            id: owner,
            result: Ok(Response::AllStacks(stacks)),
        });
    }

    /// Keeps the instruction pointers of a `stackTrace` answer's frames.
    fn remember_frames(&mut self, body: &Value) {
        for f in body
            .get("stackFrames")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let (Some(id), Some(ip)) = (
                f.get("id").and_then(Value::as_i64),
                protocol::instruction_pointer(f),
            ) {
                self.instruction_pointers.insert(id, ip);
            }
        }
    }

    /// Keeps the memory references of a `variables` answer's variables.
    fn remember_variables(&mut self, reference: i64, body: &Value) {
        for v in body
            .get("variables")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let (Some(name), Some(memory)) = (
                v.get("name").and_then(Value::as_str),
                protocol::memory_reference(v),
            ) {
                self.memory_references
                    .insert((reference, name.to_string()), memory);
            }
        }
    }

    /// Answers one of the adapter's requests.
    fn respond(&mut self, request_seq: i64, command: &str, result: Result<Value, String>) {
        let seq = self.next_seq;
        self.next_seq += 1;
        Self::send_response(&self.out, seq, request_seq, command, result);
    }

    fn send_response(
        out: &Sender<Vec<u8>>,
        seq: i64,
        request_seq: i64,
        command: &str,
        result: Result<Value, String>,
    ) {
        let body = match result {
            Ok(body) => json!({
                "seq": seq, "type": "response", "request_seq": request_seq,
                "success": true, "command": command, "body": body,
            }),
            Err(message) => json!({
                "seq": seq, "type": "response", "request_seq": request_seq,
                "success": false, "command": command, "message": message,
            }),
        };
        let _ = out.send(transport::frame(&body.to_string()));
    }

    /// Everything that arrived since the last call; never blocks.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = std::mem::take(&mut self.local);
        while let Ok(line) = self.stderr.try_recv() {
            if !line.trim().is_empty() {
                events.push(Event::Error(format!("{}: {line}", self.name)));
            }
        }
        // The launcher owns the debuggee's output and session lifetime. Its
        // launch response can arrive after the target has already stopped.
        if let Some(launcher) = &self.launcher {
            let reply = launcher.out.clone();
            let messages: Vec<_> = launcher.incoming.try_iter().collect();
            for message in messages {
                match &message {
                    Incoming::Event { event, .. } if event == "terminated" => {
                        self.report_terminated(&mut events);
                        self.kill_now();
                    }
                    Incoming::Event { event, .. } if event != "output" && event != "exited" => {}
                    Incoming::Request { seq, command, .. } => {
                        Self::send_response(&reply, self.next_seq, *seq, command,
                            Err(format!("The Node launcher cannot start {command} while its target is active")));
                        self.next_seq += 1;
                    }
                    _ => self.handle(message, &mut events),
                }
            }
        }
        let mut closed = false;
        loop {
            match self.incoming.try_recv() {
                Ok(message) => self.handle(message, &mut events),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        if closed && self.phase != Phase::Over {
            // The adapter's stdout closed: it is gone, whatever it said.
            if self.socket_address.is_some() {
                // The standalone adapter can keep listening after a target
                // closes its socket. Waiting for that process would hang.
                self.kill_adapter();
            }
            let _ = self.child.wait();
            self.phase = Phase::Over;
            self.fail_queued(&mut events);
            self.report_terminated(&mut events);
        }
        events
    }

    fn report_running(&mut self, events: &mut Vec<Event>) {
        if !self.running_reported {
            self.running_reported = true;
            events.push(Event::Running);
        }
    }

    fn report_terminated(&mut self, events: &mut Vec<Event>) {
        if !self.terminated_reported {
            self.terminated_reported = true;
            events.push(Event::Terminated);
        }
    }

    /// Answers every request that will now never go out.
    fn fail_queued(&mut self, events: &mut Vec<Event>) {
        for q in std::mem::take(&mut self.queued) {
            events.push(Event::Response {
                id: q.id,
                result: Err(format!("{}: the debug session is over", self.name)),
            });
        }
        for (id, _) in std::mem::take(&mut self.pending).into_values() {
            if let Some(id) = id {
                events.push(Event::Response {
                    id,
                    result: Err(format!("{}: the debug session is over", self.name)),
                });
            }
        }
        // Requests split in parts answer their owner's id themselves.
        let owners: Vec<RequestId> = std::mem::take(&mut self.function_joins)
            .into_keys()
            .chain(std::mem::take(&mut self.stacks_joins).into_keys())
            .collect();
        for id in owners {
            events.push(Event::Response {
                id,
                result: Err(format!("{}: the debug session is over", self.name)),
            });
        }
    }

    fn handle(&mut self, message: Incoming, events: &mut Vec<Event>) {
        match message {
            Incoming::Response {
                request_seq,
                success,
                command,
                message,
                body,
            } => {
                let Some((id, pending)) = self.pending.remove(&request_seq) else {
                    return;
                };
                let error =
                    (!success).then(|| protocol::error_text(&command, message.as_deref(), &body));
                self.answered(id, pending, error, &body, events);
            }
            Incoming::Event { event, body } => self.event(&event, body, events),
            Incoming::Request {
                seq,
                command,
                arguments,
            } => {
                if command == "runInTerminal" {
                    if let Some(request) = protocol::run_in_terminal_request(seq, &arguments) {
                        events.push(Event::RunInTerminal(request));
                        return;
                    }
                }
                if command == "startDebugging" && self.name == "js-debug" {
                    if let Err(e) = self.start_node_target(seq, &arguments) {
                        self.respond(seq, &command, Err(e));
                    }
                    return;
                }
                let message = format!("WEEP does not support the {command} request");
                self.respond(seq, &command, Err(message));
            }
        }
    }

    fn start_node_target(&mut self, seq: i64, args: &Value) -> Result<(), String> {
        if self.launcher.is_some() {
            return Err("A Node.js target is already active".into());
        }
        let configuration = args
            .get("configuration")
            .filter(|v| v.is_object())
            .ok_or("Missing child configuration")?
            .clone();
        let request = args
            .get("request")
            .and_then(Value::as_str)
            .filter(|r| matches!(*r, "launch" | "attach"))
            .ok_or("Invalid child request")?;
        let address = self
            .socket_address
            .as_ref()
            .and_then(|a| a.get())
            .ok_or("Missing adapter port")?;
        let target =
            crate::socket::child(*address, self.wake.clone()).map_err(|e| e.to_string())?;
        self.respond(seq, "startDebugging", Ok(json!({})));
        self.launcher = Some(crate::socket::Connection {
            out: std::mem::replace(&mut self.out, target.out),
            incoming: std::mem::replace(&mut self.incoming, target.incoming),
        });
        self.node_target = Some((request.into(), configuration));
        self.phase = Phase::Initializing;
        let rows = self.node_breakpoints.clone();
        self.initial_breakpoints = rows
            .into_iter()
            .map(|(p, rows)| (self.allocate(), p, rows))
            .collect();
        self.set_exception_breakpoints(&self.node_filters.clone());
        self.write(
            None,
            "initialize",
            protocol::initialize_arguments("pwa-node"),
            Pending::Initialize,
        );
        Ok(())
    }

    fn answered(
        &mut self,
        id: Option<RequestId>,
        pending: Pending,
        error: Option<String>,
        body: &Value,
        events: &mut Vec<Event>,
    ) {
        match pending {
            Pending::Initialize => match error {
                None => {
                    self.capabilities = body.clone();
                    self.phase = Phase::Configuring;
                    events.push(Event::ExceptionFilters(protocol::exception_filters(body)));
                    if let Some((request, args)) = self.node_target.take() {
                        self.write(
                            None,
                            if request == "attach" {
                                "attach"
                            } else {
                                "launch"
                            },
                            args,
                            Pending::Launch,
                        );
                        return;
                    }
                    // M10: the formatters of the toolchain chosen for the
                    // folder the debuggee starts in (an attach: WEEP's own).
                    let mut init = Vec::new();
                    if self.is_lldb() {
                        init = match &self.start {
                            Some(Start::Launch(launch)) => {
                                crate::rust_init_commands_in(&launch.cwd)
                            }
                            _ => crate::rust_init_commands(),
                        };
                        // lldb-dap gives a frame its file only when LLDB's
                        // setting would not show disassembly at the frame's
                        // pc. The default (`no-debuginfo`) looks the line up
                        // at the return address, which after a call that
                        // never returns (`panic!` at a function's end, on
                        // x86-64) lies past the function's lines: the
                        // panicking frame lost its file. `never` takes the
                        // frame's own line entry; frames without debug info
                        // still have no file.
                        init.push("settings set stop-disassembly-display never".to_string());
                    }
                    match self.start.take() {
                        Some(Start::Launch(launch)) => self.write(
                            None,
                            "launch",
                            self.adapter.launch_arguments(&launch, &init),
                            Pending::Launch,
                        ),
                        Some(Start::Attach { pid }) => self.write(
                            None,
                            "attach",
                            protocol::attach_arguments(pid, &init),
                            Pending::Attach,
                        ),
                        Some(Start::AttachWait { program }) => self.write(
                            None,
                            "attach",
                            protocol::attach_wait_arguments(&program, &init),
                            Pending::Attach,
                        ),
                        Some(Start::Remote {
                            program,
                            host,
                            port,
                        }) => self.write(
                            None,
                            "attach",
                            protocol::remote_attach_arguments(
                                program.as_deref(),
                                &host,
                                port,
                                &init,
                            ),
                            Pending::Attach,
                        ),
                        None => {}
                    }
                }
                Some(e) => self.give_up(format!("{}: initialize: {e}", self.name), events),
            },
            Pending::Launch | Pending::Attach => {
                if let Some(e) = error {
                    let what = if pending == Pending::Launch {
                        "launch"
                    } else {
                        "attach"
                    };
                    self.give_up(format!("{what}: {e}"), events);
                }
            }
            Pending::ConfigurationDone => match error {
                None => self.report_running(events),
                Some(e) => events.push(Event::Error(format!("configurationDone: {e}"))),
            },
            Pending::Terminate => {
                // The adapter ends the debuggee and says `terminated`; the
                // adapter itself goes with `disconnect`, sent here in case
                // that event never comes.
                self.disconnect();
            }
            Pending::Disconnect => {}
            Pending::DropFrame { returned } => {
                if let Some(id) = id {
                    self.frame_dropped(id, returned, error, body, events);
                }
            }
            Pending::Evaluate(request) => {
                if let Some(id) = id {
                    self.evaluated(id, request, error, body, events);
                }
            }
            Pending::WalkScopes(walk) => {
                if let Some(id) = id {
                    self.walked(id, walk, true, error, body, events);
                }
            }
            Pending::WalkVariables(walk) => {
                if let Some(id) = id {
                    self.walked(id, walk, false, error, body, events);
                }
            }
            Pending::FunctionPart { owner, part } => {
                self.function_part(owner, part, error, body, events)
            }
            Pending::AllStacksThreads => {
                if let Some(id) = id {
                    self.stacks_threads(id, error, body, events);
                }
            }
            Pending::AllStacksTrace { owner, index } => {
                self.stacks_trace(owner, index, error, body, events)
            }
            Pending::Command => {
                if let Some(id) = id {
                    let output = body.get("result").and_then(Value::as_str).unwrap_or("");
                    let failure = error
                        .map(|e| eval::clean_error(&e))
                        .or_else(|| protocol::command_error(output));
                    let result = match failure {
                        Some(e) => Err(e),
                        None => Ok(Response::Ack),
                    };
                    events.push(Event::Response { id, result });
                }
            }
            pending => {
                if error.is_none() {
                    match &pending {
                        Pending::StackTrace(_) => self.remember_frames(body),
                        Pending::Variables(reference) => self.remember_variables(*reference, body),
                        _ => {}
                    }
                }
                if let Some(id) = id {
                    let result = match error {
                        None => Ok(protocol::response(&pending, body)),
                        Some(e) => Err(e),
                    };
                    if let Ok(Response::SetBreakpoints { path, breakpoints }) = &result {
                        for id in breakpoints.iter().filter_map(|b| b.id) {
                            self.breakpoint_paths.insert(id, path.clone());
                        }
                    }
                    events.push(Event::Response { id, result });
                }
            }
        }
    }

    /// The session cannot go on: says why, ends the adapter.
    fn give_up(&mut self, message: String, events: &mut Vec<Event>) {
        events.push(Event::Error(message));
        self.kill_now();
        self.fail_queued(events);
        self.report_terminated(events);
    }

    fn event(&mut self, name: &str, body: Value, events: &mut Vec<Event>) {
        match name {
            "initialized" => self.configure(events),
            "capabilities" => {
                if let (Some(new), Some(old)) = (
                    body.get("capabilities").and_then(Value::as_object),
                    self.capabilities.as_object_mut(),
                ) {
                    for (k, v) in new {
                        old.insert(k.clone(), v.clone());
                    }
                }
            }
            "terminated" => {
                self.report_terminated(events);
                self.disconnect();
            }
            _ => match protocol::event(name, &body) {
                Some(Event::BreakpointChanged {
                    path: None,
                    breakpoint,
                }) => {
                    let path = breakpoint
                        .id
                        .and_then(|id| self.breakpoint_paths.get(&id).cloned());
                    events.push(Event::BreakpointChanged { path, breakpoint });
                }
                Some(Event::Stopped {
                    reason,
                    thread_id,
                    all_threads,
                    description,
                    hit_breakpoint_ids,
                }) => {
                    // lldb-dap may stop (on entry, at once) before it
                    // answers `configurationDone`: the session ran first.
                    self.report_running(events);
                    self.stopped_once = true;
                    // Frame ids and variable references are the stop's own.
                    self.instruction_pointers.clear();
                    self.memory_references.clear();
                    let sigstop = reason == "exception"
                        && description
                            .as_deref()
                            .is_some_and(|d| d.contains("SIGSTOP"));
                    // lldb-dap reports a watchpoint's stop as a "breakpoint"
                    // described "watchpoint 1", with no hit ids.
                    let watchpoint = reason == "breakpoint"
                        && description
                            .as_deref()
                            .is_some_and(|d| d.starts_with("watchpoint"));
                    let reason = if sigstop && self.entry_pending {
                        "entry".to_string()
                    } else if sigstop && self.pausing {
                        "pause".to_string()
                    } else if watchpoint {
                        "data breakpoint".to_string()
                    } else {
                        reason
                    };
                    self.entry_pending = false;
                    self.pausing = false;
                    events.push(Event::Stopped {
                        reason,
                        thread_id,
                        all_threads,
                        description,
                        hit_breakpoint_ids,
                    });
                }
                Some(e @ Event::Exited(_)) => {
                    self.report_running(events);
                    events.push(e);
                }
                Some(e) => events.push(e),
                None => {}
            },
        }
    }

    /// `initialized`: the breakpoints, the owner's queued breakpoints, then
    /// `configurationDone` and the rest of the queue.
    fn configure(&mut self, events: &mut Vec<Event>) {
        if self.phase != Phase::Configuring {
            return;
        }
        for (id, path, rows) in std::mem::take(&mut self.initial_breakpoints) {
            events.push(Event::ConfiguringBreakpoints {
                id,
                path: path.clone(),
                lines: rows.iter().map(|b| b.line).collect(),
            });
            let args = protocol::set_breakpoints_arguments(&path, &rows);
            self.write(
                Some(id),
                "setBreakpoints",
                args,
                Pending::SetBreakpoints(path),
            );
        }
        let (configuration, rest): (Vec<Queued>, Vec<Queued>) =
            std::mem::take(&mut self.queued).into_iter().partition(|q| {
                matches!(
                    q.pending,
                    Pending::SetBreakpoints(_)
                        | Pending::SetFunctionBreakpoints
                        | Pending::SetExceptionBreakpoints(_)
                        | Pending::Command
                )
            });
        for q in configuration {
            self.send_queued(q);
        }
        if self.supports("supportsConfigurationDoneRequest") {
            self.write(
                None,
                "configurationDone",
                json!({}),
                Pending::ConfigurationDone,
            );
        } else {
            self.report_running(events);
        }
        self.phase = Phase::Configured;
        self.baseline_pending = self.is_lldb();
        for q in rest {
            self.send_queued(q);
        }
    }

    /// Replaces the breakpoints of one file (an empty list clears them).
    pub fn set_breakpoints(&mut self, path: &Path, breakpoints: &[SourceBreakpoint]) -> RequestId {
        if self.name == "js-debug" {
            self.node_breakpoints
                .insert(path.into(), breakpoints.to_vec());
        }
        let args = protocol::set_breakpoints_arguments(path, breakpoints);
        self.request(
            "setBreakpoints",
            args,
            Pending::SetBreakpoints(path.to_path_buf()),
        )
    }

    /// Replaces every function breakpoint (an empty list clears them),
    /// answered by [`Response::SetFunctionBreakpoints`] in the order sent;
    /// an error when the adapter has no `supportsFunctionBreakpoints`.
    /// With LLDB a breakpoint named [`RUST_PANIC`] is LLDB's regex
    /// breakpoint on [`RUST_PANIC_REGEX`] (named `weep_rust_panic`): its
    /// slot in the answer carries that breakpoint's id, which a stop on it
    /// names in `hit_breakpoint_ids`.
    pub fn set_function_breakpoints(&mut self, breakpoints: &[FunctionBreakpoint]) -> RequestId {
        let args = protocol::set_function_breakpoints_arguments(breakpoints);
        self.request(
            "setFunctionBreakpoints",
            args,
            Pending::SetFunctionBreakpoints,
        )
    }

    /// Replaces the enabled exception filters: of `filters`, the ones the
    /// adapter offers ([`Event::ExceptionFilters`]) go out; answered by
    /// [`Response::SetExceptionBreakpoints`].
    pub fn set_exception_breakpoints(&mut self, filters: &[String]) -> RequestId {
        if self.name == "js-debug" {
            self.node_filters = filters.to_vec();
        }
        self.request(
            "setExceptionBreakpoints",
            json!({ "filters": filters }),
            Pending::SetExceptionBreakpoints(filters.to_vec()),
        )
    }

    /// What the thread stopped on (`exceptionInfo`), answered by
    /// [`Response::ExceptionInfo`]; an error when the adapter cannot tell.
    pub fn exception_info(&mut self, thread_id: i64) -> RequestId {
        self.request(
            "exceptionInfo",
            json!({ "threadId": thread_id }),
            Pending::ExceptionInfo,
        )
    }

    /// The LLDB id of the Rust panic's regex breakpoint while one is set
    /// (see [`Client::set_function_breakpoints`]).
    pub fn panic_breakpoint_id(&self) -> Option<i64> {
        self.panic_breakpoint
    }

    /// Reads `count` bytes at `memory_reference` + `offset`, answered by
    /// [`Response::ReadMemory`]: what could be read, and how many bytes
    /// past it could not (lldb-dap: all of them when the first byte is
    /// unmapped). A variable's reference is
    /// [`Client::memory_reference`]; any address is one
    /// ([`crate::memory::reference`]).
    pub fn read_memory(&mut self, memory_reference: &str, offset: i64, count: usize) -> RequestId {
        self.request(
            "readMemory",
            protocol::read_memory_arguments(memory_reference, offset, count),
            Pending::ReadMemory,
        )
    }

    /// Writes `data` at `memory_reference` + `offset`, answered by
    /// [`Response::WriteMemory`]. The variables shown before are stale.
    pub fn write_memory(&mut self, memory_reference: &str, offset: i64, data: &[u8]) -> RequestId {
        self.request(
            "writeMemory",
            protocol::write_memory_arguments(memory_reference, offset, data),
            Pending::WriteMemory,
        )
    }

    /// Where the variable `name` of the container `variables_reference`
    /// (a scope's or a variable's) lives, from the last `variables` answer
    /// for it since the stop: what "Show in Memory View" opens. `None` for
    /// a value with no address (a register, a synthetic child).
    pub fn memory_reference(&self, variables_reference: i64, name: &str) -> Option<&str> {
        self.memory_references
            .get(&(variables_reference, name.to_string()))
            .map(String::as_str)
    }

    /// The frame's instruction pointer (a memory reference), from the last
    /// `stackTrace` answer that listed it since the stop.
    pub fn instruction_pointer(&self, frame_id: i64) -> Option<&str> {
        self.instruction_pointers.get(&frame_id).map(String::as_str)
    }

    /// Disassembles `count` instructions from `instruction_offset`
    /// instructions after the one at `memory_reference` (negative: before
    /// it), answered by [`Response::Disassemble`] with each instruction's
    /// source line.
    pub fn disassemble(
        &mut self,
        memory_reference: &str,
        instruction_offset: i64,
        count: usize,
    ) -> RequestId {
        self.request(
            "disassemble",
            protocol::disassemble_arguments(memory_reference, instruction_offset, count),
            Pending::Disassemble,
        )
    }

    /// [`Client::disassemble`] around the frame's instruction pointer:
    /// `before` instructions, then the frame's and the ones after it,
    /// `count` in all. An error when the frame's stack was not asked for
    /// since the stop.
    pub fn disassemble_frame(&mut self, frame_id: i64, before: usize, count: usize) -> RequestId {
        match self.instruction_pointer(frame_id).map(str::to_string) {
            Some(ip) => self.disassemble(&ip, -(before as i64), count),
            None => self.refuse(format!("no instruction pointer for frame {frame_id}")),
        }
    }

    /// Answers a request at once with an error.
    fn refuse(&mut self, message: String) -> RequestId {
        let id = self.allocate();
        self.local.push(Event::Response {
            id,
            result: Err(message),
        });
        (self.wake)();
        id
    }

    /// Whether the adapter can watch memory ([`Client::data_breakpoint_info`]).
    pub fn supports_data_breakpoints(&self) -> bool {
        self.supports("supportsDataBreakpoints")
    }

    /// Whether the variable `name` of the container `variables_reference`
    /// can be watched, answered by [`Response::DataBreakpointInfo`].
    /// lldb-dap's: its address and size, the three access types.
    pub fn data_breakpoint_info(&mut self, variables_reference: i64, name: &str) -> RequestId {
        self.request(
            "dataBreakpointInfo",
            protocol::data_breakpoint_info_arguments(variables_reference, name),
            Pending::DataBreakpointInfo,
        )
    }

    /// [`Client::data_breakpoint_info`] for an expression evaluated in the
    /// frame. lldb-dap watches the address the expression yields, as many
    /// bytes as its pointee's type: `&total` watches `total` (`total`
    /// itself would watch the address its value names).
    pub fn data_breakpoint_info_at(
        &mut self,
        expression: &str,
        frame_id: Option<i64>,
    ) -> RequestId {
        self.request(
            "dataBreakpointInfo",
            protocol::data_breakpoint_info_expression_arguments(expression, frame_id),
            Pending::DataBreakpointInfo,
        )
    }

    /// Replaces every data breakpoint (an empty list clears them), answered
    /// by [`Response::SetDataBreakpoints`]. A hit stops with the reason
    /// "data breakpoint" (lldb-dap's description: "watchpoint 1"). They
    /// last as long as the session: the addresses are the process's.
    pub fn set_data_breakpoints(&mut self, breakpoints: &[DataBreakpoint]) -> RequestId {
        self.request(
            "setDataBreakpoints",
            protocol::set_data_breakpoints_arguments(breakpoints),
            Pending::SetDataBreakpoints,
        )
    }

    /// Every thread's stack in one answer, [`Response::AllStacks`]: the
    /// `threads`, then a `stackTrace` for each, written at once. What a
    /// parallel-stacks view merges ([`crate::parallel_stacks`]).
    pub fn all_stacks(&mut self) -> RequestId {
        self.request("threads", json!({}), Pending::AllStacksThreads)
    }

    /// The step filter: steps into a function whose name `regex` matches
    /// carry on out of it ([`crate::step_avoid_regex`] builds one for std
    /// and the dependencies); `None` restores LLDB's default (`^std::`).
    /// LLDB's `target.process.thread.step-avoid-regexp`, set through the
    /// command channel; it holds for inlined code too. Answered by
    /// [`Response::Ack`], or LLDB's error. Made before the configuration,
    /// it goes out with it. An error for an adapter that is not LLDB's.
    pub fn set_step_filter(&mut self, regex: Option<&str>) -> RequestId {
        if !self.is_lldb() {
            return self.refuse(format!("{} has no step filter", self.name));
        }
        // `settings set` takes the rest of the line, quotes and all.
        let line = match regex.map(str::trim).filter(|r| !r.is_empty()) {
            Some(re) => format!("{COMMAND_ESCAPE}settings set {STEP_AVOID} {re}"),
            None => format!("{COMMAND_ESCAPE}settings clear {STEP_AVOID}"),
        };
        let args = protocol::evaluate_arguments(&line, None, EvalContext::Repl);
        self.request("evaluate", args, Pending::Command)
    }

    /// `next` by one instruction (`granularity: instruction`), for the
    /// disassembly view; a plain `next` when the adapter has no
    /// granularity.
    pub fn step_over_instruction(&mut self, thread_id: i64) -> RequestId {
        let args = self.step_arguments(thread_id);
        self.request("next", args, Pending::Ack)
    }

    /// `stepIn` by one instruction (into a call's first instruction).
    pub fn step_into_instruction(&mut self, thread_id: i64) -> RequestId {
        let args = self.step_arguments(thread_id);
        self.request("stepIn", args, Pending::Ack)
    }

    fn step_arguments(&self, thread_id: i64) -> Value {
        if self.supports("supportsSteppingGranularity") {
            json!({"threadId": thread_id, "granularity": "instruction"})
        } else {
            json!({"threadId": thread_id})
        }
    }

    /// Drops the frames from the top down to the one at `index` (whose id
    /// is `frame_id`), answered by [`Response::Ack`] once done, or an error.
    ///
    /// With the adapter's `restartFrame` the frame starts over and a
    /// `stopped` (reason "restart") follows. lldb-dap has none (Xcode's,
    /// LLDB 2103): LLDB's `thread return` pops the selected frame and every
    /// one above it, so `frame select <index>` then `thread return` leave
    /// the debuggee stopped in the caller just after the call, the dropped
    /// function's result unset (native code cannot run a call again: its
    /// arguments are gone with the registers). lldb-dap runs a command in
    /// LLDB's own selected frame, whatever the request's frame, hence the
    /// `frame select`. No `stopped` comes: the owner asks for the stack
    /// again on the answer.
    pub fn drop_frame(&mut self, index: usize, frame_id: i64) -> RequestId {
        if self.supports("supportsRestartFrame") {
            return self.request("restartFrame", json!({ "frameId": frame_id }), Pending::Ack);
        }
        if !self.is_lldb() {
            let id = self.allocate();
            self.local.push(Event::Response {
                id,
                result: Err(format!("{} cannot drop a frame", self.name)),
            });
            (self.wake)();
            return id;
        }
        let line = format!("{COMMAND_ESCAPE}frame select {index}");
        let args = protocol::evaluate_arguments(&line, Some(frame_id), EvalContext::Repl);
        self.request("evaluate", args, Pending::DropFrame { returned: false })
    }

    /// One step of [`Client::drop_frame`] through LLDB answered.
    fn frame_dropped(
        &mut self,
        id: RequestId,
        returned: bool,
        error: Option<String>,
        body: &Value,
        events: &mut Vec<Event>,
    ) {
        // A command's own failure comes back as its output.
        let output = body.get("result").and_then(Value::as_str).unwrap_or("");
        let failure = error.map(|e| eval::clean_error(&e)).or_else(|| {
            output
                .lines()
                .find_map(|l| l.trim().strip_prefix("error:"))
                .map(|e| e.trim().to_string())
        });
        if let Some(e) = failure {
            events.push(Event::Response { id, result: Err(e) });
            return;
        }
        if returned {
            events.push(Event::Response {
                id,
                result: Ok(Response::Ack),
            });
            return;
        }
        let line = format!("{COMMAND_ESCAPE}thread return");
        let args = protocol::evaluate_arguments(&line, None, EvalContext::Repl);
        self.write(
            Some(id),
            "evaluate",
            args,
            Pending::DropFrame { returned: true },
        );
    }

    /// Answers the adapter's `runInTerminal` ([`Event::RunInTerminal`] with
    /// this `id`): the started process's id, or why it could not start.
    pub fn answer_run_in_terminal(&mut self, id: i64, result: Result<u32, String>) {
        if self.phase == Phase::Over {
            return;
        }
        let result = result.map(|pid| json!({ "processId": pid }));
        self.respond(id, "runInTerminal", result);
    }

    pub fn threads(&mut self) -> RequestId {
        self.request("threads", json!({}), Pending::Threads)
    }

    /// Every frame of the thread, innermost first.
    pub fn stack_trace(&mut self, thread_id: i64) -> RequestId {
        self.request(
            "stackTrace",
            json!({"threadId": thread_id, "startFrame": 0}),
            Pending::StackTrace(thread_id),
        )
    }

    pub fn scopes(&mut self, frame_id: i64) -> RequestId {
        self.request(
            "scopes",
            json!({"frameId": frame_id}),
            Pending::Scopes(frame_id),
        )
    }

    pub fn variables(&mut self, reference: i64) -> RequestId {
        self.request(
            "variables",
            json!({"variablesReference": reference}),
            Pending::Variables(reference),
        )
    }

    /// Evaluates `expression` in the frame, answered by
    /// [`Response::Evaluate`] (or one line of error). Rust through LLDB
    /// (see `eval.rs`): a path with a tuple field (`pair.0`, which LLDB's
    /// evaluator misreads) is looked up in the variables tree; a path the
    /// adapter cannot evaluate is retried there; a failed `hover` of
    /// anything else is retried in `watch` (the expression evaluator, for
    /// a selection's `total * 2`); a failure is LLDB's one error line.
    pub fn evaluate(
        &mut self,
        expression: &str,
        frame_id: Option<i64>,
        context: EvalContext,
    ) -> RequestId {
        if let (true, Some(path), Some(frame_id)) =
            (self.is_lldb(), eval::rust_path(expression), frame_id)
        {
            if eval::has_tuple_field(&path) {
                let walk = Walk::new(expression, context, path);
                return self.request(
                    "scopes",
                    json!({"frameId": frame_id}),
                    Pending::WalkScopes(walk),
                );
            }
        }
        let args = protocol::evaluate_arguments(expression, frame_id, context);
        let request = EvalRequest {
            expression: expression.to_string(),
            frame_id,
            context,
            retried: false,
        };
        self.request("evaluate", args, Pending::Evaluate(request))
    }

    /// Runs `command` as an LLDB command line in the frame, answered by
    /// [`Response::Evaluate`] whose `result` is the command's output as
    /// LLDB prints it (errors included: "error: 'x' is not a valid
    /// command.", a successful answer) and no type.
    ///
    /// lldb-dap decides per `repl` evaluation whether the text is a command
    /// or an expression (`--repl-mode`: `variable`, `command` or the default
    /// `auto`, which takes a first word LLDB knows that is no variable of the
    /// frame as a command, so `p total` runs and `total * 2` evaluates);
    /// a text starting with the launch's `commandEscapePrefix` (a backtick
    /// unless set) is always a command, the prefix taken off. So the
    /// command goes behind that prefix: Fleet's "commands" mode, whatever
    /// the adapter's own mode (Xcode's lldb-dap, LLDB 2103).
    pub fn command(&mut self, command: &str, frame_id: Option<i64>) -> RequestId {
        let line = if self.is_lldb() {
            format!("{COMMAND_ESCAPE}{}", command.trim())
        } else {
            command.trim().to_owned()
        };
        let args = protocol::evaluate_arguments(&line, frame_id, EvalContext::Repl);
        let request = EvalRequest {
            expression: line,
            frame_id,
            context: EvalContext::Repl,
            retried: false,
        };
        self.request("evaluate", args, Pending::Evaluate(request))
    }

    /// The answer to an `evaluate`: the owner's, or a fallback's request.
    fn evaluated(
        &mut self,
        id: RequestId,
        request: EvalRequest,
        error: Option<String>,
        body: &Value,
        events: &mut Vec<Event>,
    ) {
        let Some(error) = error else {
            let command = self
                .is_lldb()
                .then(|| request.expression.strip_prefix(COMMAND_ESCAPE))
                .flatten();
            let command_echo = command.map(|line| format!("(lldb) {line}\n"));
            let mut response = protocol::response(&Pending::Evaluate(request), body);
            if let (Response::Evaluate { result, .. }, Some(echo)) = (&mut response, command_echo) {
                if result.starts_with(&echo) {
                    result.drain(..echo.len());
                }
            }
            events.push(Event::Response {
                id,
                result: Ok(response),
            });
            return;
        };
        let cleaned = eval::clean_error(&error);
        if self.phase == Phase::Configured && self.is_lldb() {
            if let (Some(path), Some(frame_id)) =
                (eval::rust_path(&request.expression), request.frame_id)
            {
                let mut walk = Walk::new(&request.expression, request.context, path);
                walk.error = Some(cleaned);
                self.write(
                    Some(id),
                    "scopes",
                    json!({"frameId": frame_id}),
                    Pending::WalkScopes(walk),
                );
                return;
            }
            if request.context == EvalContext::Hover && !request.retried {
                let args = protocol::evaluate_arguments(
                    &request.expression,
                    request.frame_id,
                    EvalContext::Watch,
                );
                let request = EvalRequest {
                    retried: true,
                    ..request
                };
                self.write(Some(id), "evaluate", args, Pending::Evaluate(request));
                return;
            }
        }
        events.push(Event::Response {
            id,
            result: Err(cleaned),
        });
    }

    /// One step of an evaluation through the variables tree: the frame's
    /// scopes, a scope's variables, or a variable's children.
    fn walked(
        &mut self,
        id: RequestId,
        mut walk: Walk,
        scopes: bool,
        error: Option<String>,
        body: &Value,
        events: &mut Vec<Event>,
    ) {
        let fail = |walk: &Walk, segment: &str, events: &mut Vec<Event>| {
            events.push(Event::Response {
                id,
                result: Err(walk.not_found(segment)),
            });
        };
        let segment = walk.path.first().cloned().unwrap_or_default();
        if let Some(e) = error {
            let message = walk.error.clone().unwrap_or_else(|| eval::clean_error(&e));
            events.push(Event::Response {
                id,
                result: Err(message),
            });
            return;
        }
        if scopes {
            // The frame's scopes, registers aside: searched in order.
            walk.scopes = body
                .get("scopes")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().filter_map(protocol::scope).collect::<Vec<_>>())
                .unwrap_or_default()
                .into_iter()
                .filter(|s| s.variables_reference > 0 && !s.name.contains("Register"))
                .map(|s| s.variables_reference)
                .collect();
            return self.walk_next_scope(id, walk, events);
        }
        let variables: Vec<crate::Variable> = body
            .get("variables")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(protocol::variable).collect())
            .unwrap_or_default();
        let Some(found) = variables
            .into_iter()
            .find(|v| eval::child_matches(&v.name, &segment))
        else {
            if walk.at_root && !walk.scopes.is_empty() {
                return self.walk_next_scope(id, walk, events);
            }
            return fail(&walk, &segment, events);
        };
        walk.path.remove(0);
        if walk.path.is_empty() {
            events.push(Event::Response {
                id,
                result: Ok(Response::Evaluate {
                    result: walk.result_text(&found.value, found.type_name.as_deref()),
                    type_name: found.type_name,
                    variables_reference: found.variables_reference,
                }),
            });
            return;
        }
        walk.at_root = false;
        walk.scopes.clear();
        walk.parent_type = found.type_name.clone();
        if found.variables_reference <= 0 || self.phase != Phase::Configured {
            let next = walk.path[0].clone();
            return fail(&walk, &next, events);
        }
        self.write(
            Some(id),
            "variables",
            json!({"variablesReference": found.variables_reference}),
            Pending::WalkVariables(walk),
        );
    }

    /// Reads the next scope's variables for the walk's first segment.
    fn walk_next_scope(&mut self, id: RequestId, mut walk: Walk, events: &mut Vec<Event>) {
        if walk.scopes.is_empty() || self.phase != Phase::Configured {
            let segment = walk.path.first().cloned().unwrap_or_default();
            events.push(Event::Response {
                id,
                result: Err(walk.not_found(&segment)),
            });
            return;
        }
        let reference = walk.scopes.remove(0);
        self.write(
            Some(id),
            "variables",
            json!({"variablesReference": reference}),
            Pending::WalkVariables(walk),
        );
    }

    /// `continue`. The answer ([`Response::Ack`]) means the debuggee runs
    /// again: the protocol sends no `continued` for it (lldb-dap does, but
    /// other adapters need not). So for the steps.
    pub fn resume(&mut self, thread_id: i64) -> RequestId {
        self.request("continue", json!({"threadId": thread_id}), Pending::Ack)
    }

    /// `pause`: a `stopped` event with reason "pause" follows (lldb-dap's
    /// "exception" for the SIGSTOP is reported as "pause"; so is the first
    /// stop of a `stopOnEntry` launch, as "entry").
    pub fn pause(&mut self, thread_id: i64) -> RequestId {
        self.pausing = true;
        self.request("pause", json!({"threadId": thread_id}), Pending::Ack)
    }

    /// `next`: a `stopped` event with reason "step" follows.
    pub fn step_over(&mut self, thread_id: i64) -> RequestId {
        self.request("next", json!({"threadId": thread_id}), Pending::Ack)
    }

    pub fn step_into(&mut self, thread_id: i64) -> RequestId {
        self.request("stepIn", json!({"threadId": thread_id}), Pending::Ack)
    }

    pub fn step_out(&mut self, thread_id: i64) -> RequestId {
        self.request("stepOut", json!({"threadId": thread_id}), Pending::Ack)
    }

    /// Ends the session: `terminate` the debuggee when the adapter can
    /// (a launch), else `disconnect` (ending a launched debuggee, leaving
    /// an attached one running); `disconnect` follows `terminate`, and
    /// [`Event::Terminated`] arrives when the adapter is gone. A second
    /// call while the first is under way kills the adapter.
    pub fn stop(&mut self) {
        match self.phase {
            Phase::Over => {}
            Phase::Initializing => {
                self.kill();
            }
            _ if self.terminate_sent || self.disconnect_sent => self.kill(),
            Phase::Configuring | Phase::Configured => {
                if !self.attach && self.supports("supportsTerminateRequest") {
                    self.terminate_sent = true;
                    self.write(None, "terminate", json!({}), Pending::Terminate);
                } else {
                    self.disconnect();
                }
            }
        }
    }

    fn disconnect(&mut self) {
        if self.disconnect_sent || self.phase == Phase::Over {
            return;
        }
        self.disconnect_sent = true;
        self.write(
            None,
            "disconnect",
            json!({"restart": false, "terminateDebuggee": !self.attach}),
            Pending::Disconnect,
        );
    }

    fn kill_now(&mut self) {
        if self.phase != Phase::Over {
            self.kill_adapter();
            let _ = self.child.wait();
            self.phase = Phase::Over;
        }
    }

    fn kill_adapter(&mut self) {
        #[cfg(windows)]
        if matches!(self.name.as_str(), "js-debug" | "debugpy")
            && self.child.try_wait().ok() == Some(None)
        {
            // Runtime managers (e.g. Volta) spawn the interpreter and wait
            // for it. Terminate our owned descendants as well as the shim.
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &self.child.id().to_string(), "/T", "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = self.child.kill();
    }

    /// Kills the adapter without asking (the window closes);
    /// [`Event::Terminated`] comes on the next poll.
    pub fn kill(&mut self) {
        if self.phase == Phase::Over {
            return;
        }
        self.kill_now();
        let mut events = Vec::new();
        self.fail_queued(&mut events);
        self.report_terminated(&mut events);
        self.local.extend(events);
        (self.wake)();
    }
}

/// Whether a `setFunctionBreakpoints`'s arguments name [`RUST_PANIC`].
fn names_panic(arguments: &Value) -> bool {
    arguments
        .get("breakpoints")
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter()
                .any(|r| r.get("name").and_then(Value::as_str) == Some(RUST_PANIC))
        })
}

/// The LLDB command that sets the panic's regex breakpoint.
fn panic_breakpoint_command(condition: Option<&str>) -> String {
    let mut line = format!(
        "{COMMAND_ESCAPE}breakpoint set -N {PANIC_BREAKPOINT_NAME} -r \"{RUST_PANIC_REGEX}\""
    );
    if let Some(c) = condition.map(str::trim).filter(|c| !c.is_empty()) {
        let c = c.replace('\\', "\\\\").replace('"', "\\\"");
        line.push_str(&format!(" -c \"{c}\""));
    }
    line
}

impl Drop for Client {
    fn drop(&mut self) {
        self.kill_now();
    }
}

#[allow(dead_code)]
fn _assert_send() {
    fn is_send<T: Send>() {}
    is_send::<Client>();
}
