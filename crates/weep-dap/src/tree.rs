//! A debug session as its owner sees it: one [`Client`], whatever the
//! adapter makes of it. An adapter on its pipes (lldb-dap) is one
//! connection, and this module hands everything through untouched. A
//! server adapter (`server.rs`; vscode-js-debug) may ask for more
//! sessions with the protocol's `startDebugging` reverse request
//! (`supportsStartDebuggingRequest`): a child session is one more
//! connection to the same server, started with the configuration the
//! request carries, and it may ask for children of its own (a Node process
//! that forks, a worker, a page's frames and workers). js-debug's first
//! session is only a parent: every thread, stack and breakpoint lives in a
//! child.
//!
//! The owner still sees **one** session (`docs/web/debug.md`, "One
//! session, its processes as threads"):
//!
//! - Every id a session hands out (threads, frames, variable references,
//!   requests, `runInTerminal`'s) is the owner's with the session's number
//!   in its high bits ([`SHIFT`]); the first session's are untouched. A
//!   request goes to the session its id names.
//! - `threads` and [`Client::all_stacks`] ask every session and answer once.
//! - Breakpoints (line, function, exception filters) go to every session,
//!   and to each child as it starts, before its `configurationDone`. A
//!   line breakpoint is verified once any session verified it; the owner
//!   sees one id per breakpoint, the tree's own, whatever each session
//!   calls it.
//! - A stop names its thread; `all_threads` is the adapter's only while
//!   one session lives. When the session the owner was shown runs on and
//!   another is still stopped, that one's stop is reported again, so
//!   stops are seen one after the other.
//! - A child ending takes its threads away and nothing else; the first
//!   session's end is the session's. [`Client::stop`] is the first
//!   session's `terminate` or `disconnect`, which the adapter carries to
//!   its children; the server and whatever it started are killed with the
//!   [`Client`].
//! - A request with no id to route by (an evaluation with no frame, a
//!   memory read) goes to the session last stopped, else the newest.

use crate::client::{Connection, StartDebugging};
use crate::server::Server;
use crate::transport::Wake;
use crate::{
    AdapterCommand, Breakpoint, Configuration, DataBreakpoint, EvalContext, Event,
    FunctionBreakpoint, RequestId, Response, SourceBreakpoint, Start, Thread, ThreadStack,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// The bits a session's own id keeps; the session's number sits above
/// them. JavaScript's adapters count ids up from zero and hash sources
/// into 31 bits; lldb-dap's frame ids are a thread index and a frame
/// packed in 32.
const SHIFT: u32 = 40;
const MASK: i64 = (1 << SHIFT) - 1;

/// The first breakpoint id the tree hands out for a server adapter's
/// sessions (their own ids need not agree with each other).
const BREAKPOINT_BASE: i64 = 1 << 20;

/// The number of the session an id of the owner's belongs to: 0 for the
/// first session's (and an adapter on its pipes has no other).
pub fn session_of(id: i64) -> usize {
    split(id).0
}

/// An id of the owner's as its session knows it: what the adapter calls
/// the thread, for showing (a child session's ids carry its number; one
/// that did not fit beside it shows its alias, [`ALIAS`] and up).
pub fn own_id(id: i64) -> i64 {
    split(id).1
}

/// A session's id as the owner's.
fn outer(session: usize, inner: i64) -> i64 {
    if session == 0 || !(0..=MASK).contains(&inner) {
        inner
    } else {
        ((session as i64) << SHIFT) | inner
    }
}

/// The owner's id as a session and its own id.
fn split(id: i64) -> (usize, i64) {
    if id < 0 {
        (0, id)
    } else {
        ((id >> SHIFT) as usize, id & MASK)
    }
}

/// A variables reference: zero stays "no children".
#[cfg(test)]
fn reference(session: usize, inner: i64) -> i64 {
    if inner == 0 {
        0
    } else {
        outer(session, inner)
    }
}

/// A child's own ids at or above this, and its negative ones, do not fit
/// beside the session's number: each gets an alias from here up, in a
/// table ([`Ids`]), so that it still names its session. (js-debug 1.117's
/// ids are small counters; an adapter's need not be.)
const ALIAS: i64 = 1 << (SHIFT - 1);

/// The owner's ids of every session: [`outer`] and [`split`] where a
/// child's id fits, an alias where it does not. The first session's ids
/// are untouched, as ever.
#[derive(Default)]
struct Ids {
    /// Each alias's session and own id, by `alias - ALIAS` ...
    real: std::cell::RefCell<Vec<(usize, i64)>>,
    /// ... and each aliased id's alias.
    alias: std::cell::RefCell<HashMap<(usize, i64), i64>>,
}

impl Ids {
    /// A session's id as the owner's.
    fn outer(&self, session: usize, inner: i64) -> i64 {
        if session == 0 || (0..ALIAS).contains(&inner) {
            return outer(session, inner);
        }
        let mut alias = self.alias.borrow_mut();
        let given = *alias.entry((session, inner)).or_insert_with(|| {
            let mut real = self.real.borrow_mut();
            real.push((session, inner));
            ALIAS + real.len() as i64 - 1
        });
        outer(session, given)
    }

    /// The owner's id as a session and its own id.
    fn split(&self, id: i64) -> (usize, i64) {
        let (session, inner) = split(id);
        if session != 0 && inner >= ALIAS {
            if let Some(found) = self.real.borrow().get((inner - ALIAS) as usize) {
                return *found;
            }
        }
        (session, inner)
    }

    /// A variables reference: zero stays "no children".
    fn reference(&self, session: usize, inner: i64) -> i64 {
        if inner == 0 {
            0
        } else {
            self.outer(session, inner)
        }
    }
}

struct Node {
    /// `None` once the session ended.
    conn: Option<Connection>,
    /// The session's threads, as far as it told (its own ids).
    threads: Vec<i64>,
    /// The stop the session is in, as it was reported.
    stopped: Option<Event>,
    /// The session's breakpoint ids: the file, the place in its list and
    /// the owner's id, as of the list the session last answered.
    breakpoint_ids: HashMap<i64, (PathBuf, usize, i64)>,
    /// The session's verdict on each file's breakpoints, in the order sent.
    verdicts: HashMap<PathBuf, Vec<Breakpoint>>,
    /// The last `setBreakpoints` of each file sent to the session (its
    /// request id) and whether it was answered: until it is, the maps
    /// above are the list before; an answer to an earlier request is an
    /// old one, never the list's verdicts.
    sent: HashMap<PathBuf, (i64, bool)>,
}

impl Node {
    fn new(conn: Connection) -> Node {
        // The lists the connection sends as it starts.
        let sent = conn
            .initial_breakpoint_requests()
            .map(|(path, id)| (path.to_path_buf(), (id, false)))
            .collect();
        Node {
            conn: Some(conn),
            threads: Vec::new(),
            stopped: None,
            breakpoint_ids: HashMap::new(),
            verdicts: HashMap::new(),
            sent,
        }
    }
}

/// `threads` or `all_stacks` asked of every session.
struct Join {
    waiting: HashSet<RequestId>,
    stacks: bool,
    threads: BTreeMap<usize, Vec<Thread>>,
    all: BTreeMap<usize, Vec<ThreadStack>>,
}

/// What [`Client::prepare`] made, for [`Client::open`]: a server adapter
/// listening and its first connection. Dropping it kills the server.
pub struct Prepared {
    wake: Wake,
    server: Option<(Server, crate::server::Stream, Receiver<String>)>,
}

/// One debug session: the adapter, and every session it asked for.
pub struct Client {
    adapter: AdapterCommand,
    nodes: Vec<Node>,
    /// The owner's ids of every session's.
    ids: Ids,
    /// A server adapter's process (none for an adapter on its pipes).
    server: Option<Server>,
    wake: Wake,
    /// What every session is told: each file's breakpoints, with the ids
    /// the owner knows them by ...
    breakpoints: BTreeMap<PathBuf, (Vec<SourceBreakpoint>, Vec<i64>)>,
    next_breakpoint: i64,
    /// ... the function breakpoints and the exception filters.
    function: Option<Vec<FunctionBreakpoint>>,
    exceptions: Option<Vec<String>>,
    /// Requests the tree made of a child for itself: their answers are its own.
    own: HashSet<RequestId>,
    joins: HashMap<RequestId, Join>,
    part_of: HashMap<RequestId, RequestId>,
    /// The session last stopped (or asked about).
    focus: usize,
    local: Vec<Event>,
    over: bool,
    /// [`Client::stop`] was asked of a server adapter: the session is over
    /// once its children are (js-debug ends them on the first session's
    /// `disconnect`, then says nothing more on it: no answer, no
    /// `terminated`, and the server listens on).
    stopping: bool,
}

impl Client {
    /// Starts `adapter` and its first session: `initialize`, then
    /// `launch`/`attach`; on the adapter's `initialized` event the
    /// `breakpoints` (per file) and `configurationDone`, then
    /// [`Event::Running`]. `wake` runs on a worker thread whenever
    /// something arrived, so the owner knows to [`Client::poll`].
    ///
    /// The answers to these first `setBreakpoints` arrive as
    /// [`Response::SetBreakpoints`] with ids the owner never saw: match
    /// them by their path.
    pub fn start(
        adapter: &AdapterCommand,
        start: Start,
        breakpoints: Vec<(PathBuf, Vec<SourceBreakpoint>)>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Client, String> {
        let prepared = Client::prepare(adapter, &start, wake)?;
        Client::open(adapter, prepared, start, breakpoints)
    }

    /// The part of [`Client::start`] that waits: a configuration's `before`
    /// command run to its end, a server adapter started and its
    /// announcement waited for (up to [`crate::server`]'s timeout), the
    /// first connection made. It blocks, so an owner with a window calls
    /// it off its main thread, then [`Client::open`] with what it gave.
    /// Dropping the [`Prepared`] kills the server.
    pub fn prepare(
        adapter: &AdapterCommand,
        start: &Start,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Prepared, String> {
        let wake: Wake = Arc::new(wake);
        if let Start::Configured(configuration) = start {
            run_before(&configuration.before)?;
        }
        let server = if adapter.server {
            let (err_tx, err_rx) = channel::<String>();
            let tcp = std::env::var_os("WEEP_DAP_TCP").is_some();
            let server = Server::start(adapter, start.cwd(), err_tx, wake.clone(), tcp)?;
            let stream = server.connect()?;
            Some((server, stream, err_rx))
        } else {
            None
        };
        Ok(Prepared { wake, server })
    }

    /// The rest of [`Client::start`], quick: the first session opened on
    /// what [`Client::prepare`] made (an adapter on its pipes is started
    /// here), `initialize` and the start sent.
    pub fn open(
        adapter: &AdapterCommand,
        prepared: Prepared,
        start: Start,
        breakpoints: Vec<(PathBuf, Vec<SourceBreakpoint>)>,
    ) -> Result<Client, String> {
        let Prepared { wake, server } = prepared;
        let mut client = Client {
            adapter: adapter.clone(),
            nodes: Vec::new(),
            ids: Ids::default(),
            server: None,
            wake: wake.clone(),
            breakpoints: BTreeMap::new(),
            next_breakpoint: BREAKPOINT_BASE,
            function: None,
            exceptions: None,
            own: HashSet::new(),
            joins: HashMap::new(),
            part_of: HashMap::new(),
            focus: 0,
            local: Vec::new(),
            over: false,
            stopping: false,
        };
        let root = match (adapter.server, server) {
            (true, Some((server, stream, err_rx))) => {
                for (path, rows) in &breakpoints {
                    client.remember_breakpoints(path, rows);
                }
                let pid = server.pid();
                client.server = Some(server);
                Connection::connect(adapter, stream, pid, err_rx, start, breakpoints, wake)
            }
            (false, None) => Connection::start(adapter, start, breakpoints, wake)?,
            _ => {
                return Err(format!(
                    "{}: prepared for another kind of adapter",
                    adapter.name
                ))
            }
        };
        client.nodes.push(Node::new(root));
        Ok(client)
    }

    fn root(&self) -> &Connection {
        self.nodes[0].conn.as_ref().expect("the first session")
    }

    fn root_mut(&mut self) -> &mut Connection {
        self.nodes[0].conn.as_mut().expect("the first session")
    }

    fn live(&self, session: usize) -> bool {
        self.nodes
            .get(session)
            .and_then(|n| n.conn.as_ref())
            .is_some_and(|c| !c.is_over())
    }

    /// The sessions that have not ended, the first included.
    pub fn session_count(&self) -> usize {
        (0..self.nodes.len()).filter(|i| self.live(*i)).count()
    }

    /// The session a request with nothing to route by goes to: the one
    /// last stopped while it lives, else the newest, else the first.
    fn focus(&self) -> usize {
        if self.live(self.focus) && (self.focus != 0 || self.nodes.len() == 1) {
            return self.focus;
        }
        (1..self.nodes.len())
            .rev()
            .find(|i| self.live(*i))
            .unwrap_or(0)
    }

    /// The session an id names, when it lives.
    fn route(&mut self, id: i64) -> Option<(&mut Connection, usize, i64)> {
        let (session, inner) = self.ids.split(id);
        if !self.live(session) {
            return None;
        }
        self.focus = session;
        let conn = self.nodes[session].conn.as_mut()?;
        Some((conn, session, inner))
    }

    /// A thread's session; a thread of the first session while children
    /// have the threads (an owner that knew none says thread 0) is the
    /// focused session's first.
    fn route_thread(&mut self, thread_id: i64) -> Option<(&mut Connection, usize, i64)> {
        let (session, _) = self.ids.split(thread_id);
        if session == 0 && self.nodes.len() > 1 {
            let focus = self.focus();
            if focus != 0 {
                let inner = self.nodes[focus].threads.first().copied()?;
                let conn = self.nodes[focus].conn.as_mut()?;
                return Some((conn, focus, inner));
            }
        }
        self.route(thread_id)
    }

    /// The answer to a request no session can take.
    fn refuse(&mut self) -> RequestId {
        let message = format!("{}: no such session", self.adapter.name);
        self.root_mut().refuse(message)
    }

    fn by_thread(
        &mut self,
        thread_id: i64,
        send: impl FnOnce(&mut Connection, i64) -> RequestId,
    ) -> RequestId {
        match self.route_thread(thread_id) {
            Some((conn, session, inner)) => {
                let id = send(conn, inner);
                RequestId(self.ids.outer(session, id.0))
            }
            None => self.refuse(),
        }
    }

    fn by_id(
        &mut self,
        id: i64,
        send: impl FnOnce(&mut Connection, i64) -> RequestId,
    ) -> RequestId {
        match self.route(id) {
            Some((conn, session, inner)) => {
                let id = send(conn, inner);
                RequestId(self.ids.outer(session, id.0))
            }
            None => self.refuse(),
        }
    }

    fn focused(&mut self, send: impl FnOnce(&mut Connection) -> RequestId) -> RequestId {
        let session = self.focus();
        match self.nodes[session].conn.as_mut() {
            Some(conn) => {
                let id = send(conn);
                RequestId(self.ids.outer(session, id.0))
            }
            None => self.refuse(),
        }
    }

    /// The same request to every session: the first one's answer is the
    /// owner's, the others' the tree's own.
    fn broadcast(&mut self, send: impl Fn(&mut Connection) -> RequestId) -> RequestId {
        let mut first = None;
        for session in 0..self.nodes.len() {
            if !self.live(session) {
                continue;
            }
            let Some(conn) = self.nodes[session].conn.as_mut() else {
                continue;
            };
            let id = RequestId(self.ids.outer(session, send(conn).0));
            if session == 0 {
                first = Some(id);
            } else {
                self.own.insert(id);
            }
        }
        first.unwrap_or_else(|| self.refuse())
    }

    pub fn name(&self) -> &str {
        &self.adapter.name
    }

    /// The adapter's answer to `initialize` (`supportsConditionalBreakpoints`,
    /// `exceptionBreakpointFilters`, ...); null until it arrived.
    pub fn capabilities(&self) -> &Value {
        self.root().capabilities()
    }

    /// Whether the adapter declared the `supports<Name>` capability, e.g.
    /// `supports("supportsTerminateRequest")`.
    pub fn supports(&self, capability: &str) -> bool {
        self.root().supports(capability)
    }

    /// Whether the session attached to a running process (rather than
    /// launching one).
    pub fn is_attach(&self) -> bool {
        self.root().is_attach()
    }

    /// Whether the session is over (the adapter exited or was killed).
    pub fn is_over(&self) -> bool {
        self.over || self.root().is_over()
    }

    /// The adapter's process id.
    pub fn adapter_pid(&self) -> u32 {
        self.root().adapter_pid()
    }

    /// The adapter is LLDB's ([`AdapterCommand::is_lldb`]): its `repl`
    /// runs LLDB commands behind the command escape.
    pub fn is_lldb(&self) -> bool {
        self.root().is_lldb()
    }

    /// Whether the adapter tells the debuggee's exit code
    /// ([`Event::Exited`]) when it ends by itself. lldb-dap does;
    /// js-debug 1.117 sends no `exited` at all (its sessions end with
    /// `terminated` alone), so an end without a code is no failure there.
    pub fn gives_exit_code(&self) -> bool {
        !self.adapter.server
    }

    /// Whether [`Client::drop_frame`] can work: the adapter's
    /// `restartFrame`, or LLDB's `thread return`.
    pub fn can_drop_frame(&self) -> bool {
        self.root().can_drop_frame()
    }

    // ---- breakpoints ----------------------------------------------------------------

    /// Keeps a file's breakpoints for the sessions to come and gives each
    /// the id the owner will know it by.
    fn remember_breakpoints(&mut self, path: &Path, rows: &[SourceBreakpoint]) {
        let ids = (0..rows.len())
            .map(|_| {
                self.next_breakpoint += 1;
                self.next_breakpoint
            })
            .collect();
        // Each session's maps of the list before stay until it answers the
        // new one: a stop meanwhile still names the breakpoint it hit.
        self.breakpoints
            .insert(path.to_path_buf(), (rows.to_vec(), ids));
    }

    /// Replaces the breakpoints of one file (an empty list clears them),
    /// in every session.
    pub fn set_breakpoints(&mut self, path: &Path, breakpoints: &[SourceBreakpoint]) -> RequestId {
        if self.server.is_none() {
            return self.broadcast(|c| c.set_breakpoints(path, breakpoints));
        }
        self.remember_breakpoints(path, breakpoints);
        let mut first = None;
        for session in 0..self.nodes.len() {
            if !self.live(session) {
                continue;
            }
            let node = &mut self.nodes[session];
            let Some(conn) = node.conn.as_mut() else {
                continue;
            };
            let inner = conn.set_breakpoints(path, breakpoints).0;
            node.sent.insert(path.to_path_buf(), (inner, false));
            let id = RequestId(self.ids.outer(session, inner));
            if session == 0 {
                first = Some(id);
            } else {
                self.own.insert(id);
            }
        }
        first.unwrap_or_else(|| self.refuse())
    }

    /// Replaces every function breakpoint (an empty list clears them),
    /// answered by [`Response::SetFunctionBreakpoints`] in the order sent;
    /// an error when the adapter has no `supportsFunctionBreakpoints`.
    /// With LLDB a breakpoint named [`crate::RUST_PANIC`] is LLDB's regex
    /// breakpoint on [`crate::RUST_PANIC_REGEX`] (named `weep_rust_panic`):
    /// its slot in the answer carries that breakpoint's id, which a stop
    /// on it names in `hit_breakpoint_ids`.
    pub fn set_function_breakpoints(&mut self, breakpoints: &[FunctionBreakpoint]) -> RequestId {
        if self.server.is_some() {
            self.function = Some(breakpoints.to_vec());
        }
        self.broadcast(|c| c.set_function_breakpoints(breakpoints))
    }

    /// Turns on these exception filters (of the adapter's
    /// `exceptionBreakpointFilters`; others are left out) and every other
    /// off, in every session.
    pub fn set_exception_breakpoints(&mut self, filters: &[String]) -> RequestId {
        if self.server.is_some() {
            self.exceptions = Some(filters.to_vec());
        }
        self.broadcast(|c| c.set_exception_breakpoints(filters))
    }

    pub fn exception_info(&mut self, thread_id: i64) -> RequestId {
        self.by_thread(thread_id, |c, t| c.exception_info(t))
    }

    /// The LLDB id of the Rust panic's regex breakpoint, while set.
    pub fn panic_breakpoint_id(&self) -> Option<i64> {
        self.root().panic_breakpoint_id()
    }

    // ---- memory, disassembly, data breakpoints (M9) ---------------------------------

    pub fn read_memory(&mut self, memory_reference: &str, offset: i64, count: usize) -> RequestId {
        self.focused(|c| c.read_memory(memory_reference, offset, count))
    }

    pub fn write_memory(&mut self, memory_reference: &str, offset: i64, data: &[u8]) -> RequestId {
        self.focused(|c| c.write_memory(memory_reference, offset, data))
    }

    /// The memory reference of the variable `name` in the container
    /// `variables_reference`, as its `variables` answer gave it.
    pub fn memory_reference(&self, variables_reference: i64, name: &str) -> Option<&str> {
        let (session, inner) = self.ids.split(variables_reference);
        self.nodes
            .get(session)?
            .conn
            .as_ref()?
            .memory_reference(inner, name)
    }

    /// The frame's instruction pointer, as its `stackTrace` answer gave it.
    pub fn instruction_pointer(&self, frame_id: i64) -> Option<&str> {
        let (session, inner) = self.ids.split(frame_id);
        self.nodes
            .get(session)?
            .conn
            .as_ref()?
            .instruction_pointer(inner)
    }

    pub fn disassemble(
        &mut self,
        memory_reference: &str,
        instruction_offset: i64,
        count: usize,
    ) -> RequestId {
        self.focused(|c| c.disassemble(memory_reference, instruction_offset, count))
    }

    pub fn disassemble_frame(&mut self, frame_id: i64, before: usize, count: usize) -> RequestId {
        self.by_id(frame_id, |c, f| c.disassemble_frame(f, before, count))
    }

    pub fn supports_data_breakpoints(&self) -> bool {
        self.root().supports_data_breakpoints()
    }

    pub fn data_breakpoint_info(&mut self, variables_reference: i64, name: &str) -> RequestId {
        self.by_id(variables_reference, |c, r| c.data_breakpoint_info(r, name))
    }

    pub fn data_breakpoint_info_at(
        &mut self,
        expression: &str,
        frame_id: Option<i64>,
    ) -> RequestId {
        match frame_id {
            Some(frame) => self.by_id(frame, |c, f| c.data_breakpoint_info_at(expression, Some(f))),
            None => self.focused(|c| c.data_breakpoint_info_at(expression, None)),
        }
    }

    /// Replaces every data breakpoint (the focused session's: a `dataId`
    /// is one process's).
    pub fn set_data_breakpoints(&mut self, breakpoints: &[DataBreakpoint]) -> RequestId {
        self.focused(|c| c.set_data_breakpoints(breakpoints))
    }

    /// Every thread's stack, of every session, answered once by
    /// [`Response::AllStacks`].
    pub fn all_stacks(&mut self) -> RequestId {
        self.join(true)
    }

    /// LLDB's step filter (`step_filter.rs`); the first session's.
    pub fn set_step_filter(&mut self, regex: Option<&str>) -> RequestId {
        self.root_mut().set_step_filter(regex)
    }

    pub fn step_over_instruction(&mut self, thread_id: i64) -> RequestId {
        self.moving(thread_id, |c, t| c.step_over_instruction(t))
    }

    pub fn step_into_instruction(&mut self, thread_id: i64) -> RequestId {
        self.moving(thread_id, |c, t| c.step_into_instruction(t))
    }

    /// Drops the frame (`restartFrame`, or LLDB's `thread return` for the
    /// frame at `index` of the stack).
    pub fn drop_frame(&mut self, index: usize, frame_id: i64) -> RequestId {
        self.by_id(frame_id, |c, f| c.drop_frame(index, f))
    }

    /// Answers the adapter's `runInTerminal` ([`Event::RunInTerminal`] with
    /// this `id`): the started process's id, or why it could not start.
    pub fn answer_run_in_terminal(&mut self, id: i64, result: Result<u32, String>) {
        let (session, inner) = self.ids.split(id);
        if let Some(conn) = self.nodes.get_mut(session).and_then(|n| n.conn.as_mut()) {
            conn.answer_run_in_terminal(inner, result);
        }
    }

    // ---- threads, frames, variables -------------------------------------------------

    /// Every session's threads, answered once.
    pub fn threads(&mut self) -> RequestId {
        self.join(false)
    }

    /// `threads` (or every stack) of each live session, joined under the
    /// first one's request id; one session answers for itself.
    fn join(&mut self, stacks: bool) -> RequestId {
        let ask = |c: &mut Connection| {
            if stacks {
                c.all_stacks()
            } else {
                c.threads()
            }
        };
        if self.nodes.len() == 1 {
            return ask(self.root_mut());
        }
        let mut waiting = HashSet::new();
        let mut owner = None;
        for session in 0..self.nodes.len() {
            if !self.live(session) {
                continue;
            }
            let Some(conn) = self.nodes[session].conn.as_mut() else {
                continue;
            };
            let id = RequestId(self.ids.outer(session, ask(conn).0));
            owner.get_or_insert(id);
            waiting.insert(id);
        }
        let Some(owner) = owner else {
            return self.refuse();
        };
        for part in &waiting {
            self.part_of.insert(*part, owner);
        }
        self.joins.insert(
            owner,
            Join {
                waiting,
                stacks,
                threads: BTreeMap::new(),
                all: BTreeMap::new(),
            },
        );
        owner
    }

    /// Every frame of the thread, innermost first.
    pub fn stack_trace(&mut self, thread_id: i64) -> RequestId {
        self.by_thread(thread_id, |c, t| c.stack_trace(t))
    }

    pub fn scopes(&mut self, frame_id: i64) -> RequestId {
        self.by_id(frame_id, |c, f| c.scopes(f))
    }

    pub fn variables(&mut self, reference: i64) -> RequestId {
        self.by_id(reference, |c, r| c.variables(r))
    }

    /// Evaluates `expression` in the frame (with none: in the focused
    /// session), answered by [`Response::Evaluate`] or one line of error.
    /// Rust through LLDB (`eval.rs`): a path with a tuple field is looked
    /// up in the variables tree; a path the adapter cannot evaluate is
    /// retried there; a failed `hover` of anything else is retried in
    /// `watch`.
    pub fn evaluate(
        &mut self,
        expression: &str,
        frame_id: Option<i64>,
        context: EvalContext,
    ) -> RequestId {
        match frame_id {
            Some(frame) => self.by_id(frame, |c, f| c.evaluate(expression, Some(f), context)),
            None => self.focused(|c| c.evaluate(expression, None, context)),
        }
    }

    /// Runs `command` as the adapter's `repl` line in the frame: with LLDB
    /// an LLDB command behind its command escape, with another adapter the
    /// line as typed. Answered by [`Response::Evaluate`] whose `result` is
    /// the output.
    pub fn command(&mut self, command: &str, frame_id: Option<i64>) -> RequestId {
        match frame_id {
            Some(frame) => self.by_id(frame, |c, f| c.command(command, Some(f))),
            None => self.focused(|c| c.command(command, None)),
        }
    }

    // ---- running --------------------------------------------------------------------

    /// A request that sets a stopped thread's session running: its stop is
    /// over, and another session still stopped is shown next.
    fn moving(
        &mut self,
        thread_id: i64,
        send: impl FnOnce(&mut Connection, i64) -> RequestId,
    ) -> RequestId {
        let id = self.by_thread(thread_id, send);
        let (session, _) = self.ids.split(id.0);
        if let Some(node) = self.nodes.get_mut(session) {
            if node.stopped.take().is_some() {
                let mut events = Vec::new();
                self.next_stop(&mut events);
                if !events.is_empty() {
                    self.local.extend(events);
                    (self.wake)();
                }
            }
        }
        id
    }

    /// `continue`. The answer ([`Response::Ack`]) means the thread's
    /// session runs again: the protocol sends no `continued` for it. So
    /// for the steps.
    pub fn resume(&mut self, thread_id: i64) -> RequestId {
        self.moving(thread_id, |c, t| c.resume(t))
    }

    /// `pause`: a `stopped` event with reason "pause" follows.
    pub fn pause(&mut self, thread_id: i64) -> RequestId {
        self.by_thread(thread_id, |c, t| c.pause(t))
    }

    /// `next`: a `stopped` event with reason "step" follows.
    pub fn step_over(&mut self, thread_id: i64) -> RequestId {
        self.moving(thread_id, |c, t| c.step_over(t))
    }

    pub fn step_into(&mut self, thread_id: i64) -> RequestId {
        self.moving(thread_id, |c, t| c.step_into(t))
    }

    pub fn step_out(&mut self, thread_id: i64) -> RequestId {
        self.moving(thread_id, |c, t| c.step_out(t))
    }

    /// Ends the session, children and all: `terminate` the debuggee when
    /// the adapter can (a launch), else `disconnect` (ending a launched
    /// debuggee, leaving an attached one running); [`Event::Terminated`]
    /// arrives when the adapter is gone. A second call while the first is
    /// under way kills the adapter.
    pub fn stop(&mut self) {
        if self.over {
            return;
        }
        self.root_mut().stop();
        if self.root().is_over() {
            self.end();
        } else if self.server.is_some() {
            self.stopping = true;
            // With no child there is nothing to wait for.
            (self.wake)();
        }
    }

    /// Kills the adapter without asking (the window closes);
    /// [`Event::Terminated`] comes on the next poll.
    pub fn kill(&mut self) {
        if self.over {
            return;
        }
        self.root_mut().kill();
        self.end();
    }

    /// The first session is over: the children's connections close and a
    /// server dies with everything it started.
    fn end(&mut self) {
        self.over = true;
        for node in self.nodes.iter_mut().skip(1) {
            if let Some(mut conn) = node.conn.take() {
                conn.close();
            }
        }
        self.server = None;
    }

    // ---- events ---------------------------------------------------------------------

    /// Everything that arrived since the last call; never blocks.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = std::mem::take(&mut self.local);
        let mut session = 0;
        // A child opened while polling is polled in the same round.
        while session < self.nodes.len() {
            let Some(conn) = self.nodes[session].conn.as_mut() else {
                session += 1;
                continue;
            };
            let arrived = conn.poll();
            let starts = conn.take_start_requests();
            for event in arrived {
                self.arrived(session, event, &mut events);
            }
            for start in starts {
                self.start_child(session, start, &mut events);
            }
            session += 1;
        }
        if !self.over && self.root().is_over() {
            self.end();
        }
        if self.stopping && !self.over && (1..self.nodes.len()).all(|i| !self.live(i)) {
            // Stopped, and every child is gone: the server's first
            // session will say no more.
            self.root_mut().kill();
            for event in self.root_mut().poll() {
                self.arrived(0, event, &mut events);
            }
        }
        events
    }

    /// One session's event, as the owner's.
    fn arrived(&mut self, session: usize, event: Event, events: &mut Vec<Event>) {
        let many = self.nodes.len() > 1;
        match event {
            Event::Response { id, result } => {
                let id = RequestId(self.ids.outer(session, id.0));
                self.answered(session, id, result, events);
            }
            Event::Running | Event::ExceptionFilters(_) | Event::Exited(_) if session != 0 => {}
            Event::Stopped {
                reason,
                thread_id,
                all_threads,
                description,
                hit_breakpoint_ids,
            } => {
                let node = &mut self.nodes[session];
                // A child is one process: its stop is its thread's.
                let thread_id = match thread_id {
                    None if session != 0 => node.threads.first().copied(),
                    known => known,
                };
                let hit_breakpoint_ids = if self.server.is_some() {
                    hit_breakpoint_ids
                        .iter()
                        .filter_map(|id| node.breakpoint_ids.get(id).map(|(_, _, own)| *own))
                        .collect()
                } else {
                    hit_breakpoint_ids
                };
                let event = Event::Stopped {
                    reason,
                    thread_id: thread_id.map(|t| self.ids.outer(session, t)),
                    all_threads: all_threads && !many,
                    description,
                    hit_breakpoint_ids,
                };
                node.stopped = Some(event.clone());
                self.focus = session;
                events.push(event);
            }
            Event::Continued {
                thread_id,
                all_threads,
            } => {
                let node = &mut self.nodes[session];
                let was_stopped = node.stopped.take().is_some();
                let thread_id = match thread_id {
                    None if session != 0 => node.threads.first().copied(),
                    known => known,
                };
                events.push(Event::Continued {
                    thread_id: thread_id.map(|t| self.ids.outer(session, t)),
                    all_threads: all_threads && !many,
                });
                if was_stopped {
                    self.next_stop(events);
                }
            }
            Event::BreakpointChanged { path, breakpoint } if self.server.is_some() => {
                self.breakpoint_changed(session, path, breakpoint, events);
            }
            Event::RunInTerminal(mut request) => {
                request.id = self.ids.outer(session, request.id);
                events.push(Event::RunInTerminal(request));
            }
            Event::ThreadStarted(id) => {
                let node = &mut self.nodes[session];
                if !node.threads.contains(&id) {
                    node.threads.push(id);
                }
                events.push(Event::ThreadStarted(self.ids.outer(session, id)));
            }
            Event::ThreadExited(id) => {
                self.nodes[session].threads.retain(|t| *t != id);
                events.push(Event::ThreadExited(self.ids.outer(session, id)));
            }
            Event::Terminated if session != 0 => self.child_ended(session, events),
            Event::Terminated => {
                events.push(Event::Terminated);
                if self.server.is_some() {
                    // A server stays up and need not answer the
                    // `disconnect` the connection sent: it goes now. (An
                    // adapter on its pipes ends by itself.)
                    self.root_mut().close();
                    self.end();
                }
            }
            other => events.push(other),
        }
    }

    /// A child session ended: its threads go, its stop is over.
    fn child_ended(&mut self, session: usize, events: &mut Vec<Event>) {
        let node = &mut self.nodes[session];
        let Some(mut conn) = node.conn.take() else {
            return;
        };
        conn.close();
        let threads = std::mem::take(&mut node.threads);
        if node.stopped.take().is_some() {
            events.push(Event::Continued {
                thread_id: threads.first().map(|t| self.ids.outer(session, *t)),
                all_threads: false,
            });
        }
        for thread in threads {
            events.push(Event::ThreadExited(self.ids.outer(session, thread)));
        }
        // Its answers will not come: the joins waiting for them go on.
        let parts: Vec<RequestId> = self
            .part_of
            .keys()
            .filter(|id| self.ids.split(id.0).0 == session)
            .copied()
            .collect();
        for part in parts {
            self.joined(session, part, Err(String::new()), events);
        }
        self.own.retain(|id| self.ids.split(id.0).0 != session);
        self.next_stop(events);
    }

    /// Another session still stopped is reported again: the owner shows
    /// one stop at a time.
    fn next_stop(&mut self, events: &mut Vec<Event>) {
        let next = (0..self.nodes.len())
            .rev()
            .find(|i| self.live(*i) && self.nodes[*i].stopped.is_some());
        if let Some(session) = next {
            self.focus = session;
            events.extend(self.nodes[session].stopped.clone());
        }
    }

    /// The adapter asked for a child session: one more connection to the
    /// server, started with the request's configuration and told every
    /// breakpoint before its `configurationDone`.
    fn start_child(&mut self, parent: usize, start: StartDebugging, events: &mut Vec<Event>) {
        let connected = match &self.server {
            Some(server) => server.connect().map(|stream| (stream, server.pid())),
            None => Err(format!(
                "{} speaks on its pipes: it has one session",
                self.adapter.name
            )),
        };
        let (stream, pid) = match connected {
            Ok(c) => c,
            Err(e) => {
                if let Some(conn) = self.nodes[parent].conn.as_mut() {
                    conn.answer_start_debugging(start.seq, Err(e.clone()));
                }
                events.push(Event::Error(format!("startDebugging: {e}")));
                return;
            }
        };
        if let Some(conn) = self.nodes[parent].conn.as_mut() {
            conn.answer_start_debugging(start.seq, Ok(()));
        }
        let breakpoints: Vec<(PathBuf, Vec<SourceBreakpoint>)> = self
            .breakpoints
            .iter()
            .filter(|(_, (rows, _))| !rows.is_empty())
            .map(|(path, (rows, _))| (path.clone(), rows.clone()))
            .collect();
        let configuration = Start::Configured(Configuration {
            attach: start.attach,
            arguments: start.configuration,
            cwd: PathBuf::new(),
            before: Vec::new(),
        });
        // Nothing writes to a child's stderr channel: the server's own
        // goes to the first session.
        let (_, no_stderr): (_, Receiver<String>) = channel();
        let mut conn = Connection::connect(
            &self.adapter,
            stream,
            pid,
            no_stderr,
            configuration,
            breakpoints,
            self.wake.clone(),
        );
        let session = self.nodes.len();
        // Queued by the connection into its configuration.
        if let Some(function) = &self.function {
            let id = conn.set_function_breakpoints(function);
            self.own.insert(RequestId(self.ids.outer(session, id.0)));
        }
        if let Some(filters) = &self.exceptions {
            let id = conn.set_exception_breakpoints(filters);
            self.own.insert(RequestId(self.ids.outer(session, id.0)));
        }
        self.nodes.push(Node::new(conn));
    }

    /// One session's answer.
    fn answered(
        &mut self,
        session: usize,
        id: RequestId,
        result: Result<Response, String>,
        events: &mut Vec<Event>,
    ) {
        let result = result.map(|r| translate(&self.ids, session, r));
        if self.part_of.contains_key(&id) {
            return self.joined(session, id, result, events);
        }
        if let Ok(Response::Threads(threads)) = &result {
            self.note_threads(session, threads);
        }
        // A file's breakpoints: this session's verdicts, the owner's ids.
        let result = match result {
            Ok(Response::SetBreakpoints { path, breakpoints }) if self.server.is_some() => {
                let request = self.ids.split(id.0).1;
                let answered =
                    self.breakpoints_answered(session, request, &path, breakpoints, events);
                // An old list's answer: nobody's (the owner has the new
                // list's answer to wait for).
                let Some(merged) = answered else {
                    self.own.remove(&id);
                    return;
                };
                Ok(Response::SetBreakpoints {
                    path,
                    breakpoints: merged,
                })
            }
            other => other,
        };
        if self.own.remove(&id) {
            return;
        }
        // A child's first `setBreakpoints` (sent as it started) is nobody's.
        if session != 0 && matches!(result, Ok(Response::SetBreakpoints { .. })) {
            return;
        }
        events.push(Event::Response { id, result });
    }

    fn note_threads(&mut self, session: usize, threads: &[Thread]) {
        self.nodes[session].threads = threads.iter().map(|t| self.ids.split(t.id).1).collect();
    }

    /// A part of a join arrived; the last one answers the owner.
    fn joined(
        &mut self,
        session: usize,
        part: RequestId,
        result: Result<Response, String>,
        events: &mut Vec<Event>,
    ) {
        let Some(owner) = self.part_of.remove(&part) else {
            return;
        };
        if let Ok(Response::Threads(threads)) = &result {
            self.note_threads(session, threads);
        }
        let Some(join) = self.joins.get_mut(&owner) else {
            return;
        };
        join.waiting.remove(&part);
        match result {
            Ok(Response::Threads(threads)) => {
                join.threads.insert(session, threads);
            }
            Ok(Response::AllStacks(stacks)) => {
                join.all.insert(session, stacks);
            }
            // A session that could not say (it ended, it has no threads).
            _ => {}
        }
        if !join.waiting.is_empty() {
            return;
        }
        let Some(join) = self.joins.remove(&owner) else {
            return;
        };
        let response = if join.stacks {
            Response::AllStacks(join.all.into_values().flatten().collect())
        } else {
            Response::Threads(join.threads.into_values().flatten().collect())
        };
        events.push(Event::Response {
            id: owner,
            result: Ok(response),
        });
    }

    /// A session's verdicts on a file's breakpoints, kept, and the list as
    /// the owner sees it: its ids, each verified once any session said so.
    /// A child's verdicts reach the owner as [`Event::BreakpointChanged`].
    /// `request` is the answered request's id as the session knows it: an
    /// answer to an older `setBreakpoints` than the one last sent is not
    /// the list's verdicts, whatever its length (`None`).
    fn breakpoints_answered(
        &mut self,
        session: usize,
        request: i64,
        path: &Path,
        breakpoints: Vec<Breakpoint>,
        events: &mut Vec<Event>,
    ) -> Option<Vec<Breakpoint>> {
        let node = &mut self.nodes[session];
        match node.sent.get_mut(path) {
            Some((sent, answered)) if *sent == request => *answered = true,
            // Not the last list sent: an old answer.
            _ => return None,
        }
        let ids = match self.breakpoints.get(path) {
            Some((rows, ids)) if rows.len() == breakpoints.len() => ids.clone(),
            // An answer that does not match the list: nothing to place.
            _ => return Some(breakpoints),
        };
        let node = &mut self.nodes[session];
        node.breakpoint_ids.retain(|_, (p, _, _)| p != path);
        for (slot, b) in breakpoints.iter().enumerate() {
            if let Some(id) = b.id {
                node.breakpoint_ids
                    .insert(id, (path.to_path_buf(), slot, ids[slot]));
            }
        }
        node.verdicts.insert(path.to_path_buf(), breakpoints);
        let merged: Vec<Breakpoint> = ids
            .iter()
            .enumerate()
            .map(|(slot, id)| self.merged(path, slot, *id))
            .collect();
        if session != 0 {
            for b in merged.iter().filter(|b| b.verified) {
                events.push(Event::BreakpointChanged {
                    path: Some(path.to_path_buf()),
                    breakpoint: b.clone(),
                });
            }
        }
        Some(merged)
    }

    /// One breakpoint over every session: verified where any verified it
    /// (that session's line and message), else the first session's word.
    /// A session still to answer the file's new list has no say.
    fn merged(&self, path: &Path, slot: usize, id: i64) -> Breakpoint {
        let verdicts = self
            .nodes
            .iter()
            .filter(|n| n.conn.is_some() && !waiting(n, path))
            .filter_map(|n| n.verdicts.get(path)?.get(slot));
        let mut first = None;
        for b in verdicts {
            if b.verified {
                return Breakpoint {
                    id: Some(id),
                    ..b.clone()
                };
            }
            first.get_or_insert(b);
        }
        Breakpoint {
            id: Some(id),
            ..first.cloned().unwrap_or_default()
        }
    }

    /// A session changed a breakpoint by itself (bound it as its script
    /// loaded): the owner's breakpoint, over every session.
    fn breakpoint_changed(
        &mut self,
        session: usize,
        path: Option<PathBuf>,
        breakpoint: Breakpoint,
        events: &mut Vec<Event>,
    ) {
        let node = &mut self.nodes[session];
        let Some((file, slot, id)) = breakpoint
            .id
            .and_then(|id| node.breakpoint_ids.get(&id).cloned())
        else {
            // Not one of the owner's (the adapter's own entry breakpoint).
            let _ = path;
            return;
        };
        if let Some(b) = node.verdicts.get_mut(&file).and_then(|v| v.get_mut(slot)) {
            *b = breakpoint;
        }
        // A list replaced since: the answer to the new one will say.
        if waiting(node, &file) {
            return;
        }
        let merged = self.merged(&file, slot, id);
        events.push(Event::BreakpointChanged {
            path: Some(file),
            breakpoint: merged,
        });
    }
}

/// Whether a session has a file's new list to answer still.
fn waiting(node: &Node, path: &Path) -> bool {
    node.sent.get(path).is_some_and(|(_, answered)| !answered)
}

/// Runs a configuration's `before` command to its end.
fn run_before(command: &[String]) -> Result<(), String> {
    let Some((program, args)) = command.split_first() else {
        return Ok(());
    };
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::client::CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("cannot start {program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said = said.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    Err(format!("{program} failed: {said}"))
}

/// A session's answer with the owner's ids.
fn translate(ids: &Ids, session: usize, response: Response) -> Response {
    if session == 0 {
        return response;
    }
    let thread = |t: Thread| Thread {
        id: ids.outer(session, t.id),
        ..t
    };
    let frame = |f: crate::StackFrame| crate::StackFrame {
        id: ids.outer(session, f.id),
        ..f
    };
    match response {
        Response::Threads(threads) => Response::Threads(threads.into_iter().map(thread).collect()),
        Response::StackTrace { thread_id, frames } => Response::StackTrace {
            thread_id: ids.outer(session, thread_id),
            frames: frames.into_iter().map(frame).collect(),
        },
        Response::Scopes { frame_id, scopes } => Response::Scopes {
            frame_id: ids.outer(session, frame_id),
            scopes: scopes
                .into_iter()
                .map(|s| crate::Scope {
                    variables_reference: ids.reference(session, s.variables_reference),
                    ..s
                })
                .collect(),
        },
        Response::Variables {
            reference: container,
            variables,
        } => Response::Variables {
            reference: ids.reference(session, container),
            variables: variables
                .into_iter()
                .map(|v| crate::Variable {
                    variables_reference: ids.reference(session, v.variables_reference),
                    ..v
                })
                .collect(),
        },
        Response::Evaluate {
            result,
            type_name,
            variables_reference,
        } => Response::Evaluate {
            result,
            type_name,
            variables_reference: ids.reference(session, variables_reference),
        },
        Response::AllStacks(stacks) => Response::AllStacks(
            stacks
                .into_iter()
                .map(|s| ThreadStack {
                    thread: thread(s.thread),
                    frames: s.frames.into_iter().map(frame).collect(),
                })
                .collect(),
        ),
        other => other,
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // A start that failed before its first session leaves nothing to
        // kill but the server, which drops itself.
        if !self.over && !self.nodes.is_empty() {
            self.root_mut().kill();
            self.end();
        }
    }
}

#[allow(dead_code)]
fn _assert_send() {
    fn is_send<T: Send>() {}
    is_send::<Client>();
    is_send::<Prepared>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_sessions_ids_are_the_owners() {
        for id in [0, 1, 7, 1 << 33, -1] {
            assert_eq!(outer(0, id), id);
            assert_eq!(split(id), (0, id));
        }
    }

    #[test]
    fn a_childs_ids_carry_its_session() {
        // js-debug's first thread and frame are 0.
        let thread = outer(2, 0);
        assert_ne!(thread, 0);
        assert_eq!(split(thread), (2, 0));
        assert_eq!((session_of(thread), own_id(thread)), (2, 0));
        assert_eq!(own_id(3212558), 3212558);
        assert_eq!(split(outer(3, 2_017_626_721)), (3, 2_017_626_721));
        // The bare encoding leaves an id that does not fit alone rather than
        // cut it; `Ids` gives it an alias.
        assert_eq!(outer(1, 1 << SHIFT), 1 << SHIFT);
        assert_eq!(outer(1, -5), -5);
    }

    #[test]
    fn a_childs_id_that_does_not_fit_is_aliased_in_its_session() {
        let ids = Ids::default();
        for (session, inner) in [(1, 1 << SHIFT), (2, -5), (3, i64::MAX), (1, ALIAS)] {
            let id = ids.outer(session, inner);
            assert_eq!(ids.split(id), (session, inner), "{session} {inner}");
            assert_eq!(session_of(id), session);
            // The same id is given the same alias again.
            assert_eq!(ids.outer(session, inner), id);
        }
        // An id that fits is as it was, and the first session's untouched.
        assert_eq!(ids.outer(2, 7), outer(2, 7));
        assert_eq!(ids.split(outer(2, 7)), (2, 7));
        assert_eq!(ids.outer(0, 1 << SHIFT), 1 << SHIFT);
        assert_eq!(ids.outer(0, -1), -1);
        assert_eq!(ids.split(-1), (0, -1));
        assert_eq!(ids.reference(2, 0), 0);
    }

    /// A server adapter's first session played by the test: `answer` is
    /// told each `setBreakpoints` (its count from 1 and its seq) and writes
    /// what the adapter says; every other request is answered with an
    /// empty success, `initialize` with `initialized` after it.
    #[cfg(unix)]
    fn played(
        mut answer: impl FnMut(usize, i64, &mut dyn FnMut(Value)) + Send + 'static,
        breakpoints: Vec<(PathBuf, Vec<SourceBreakpoint>)>,
    ) -> Client {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        use std::os::unix::process::CommandExt;
        let (ours, theirs) = UnixStream::pair().unwrap();
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(theirs.try_clone().unwrap());
            let mut writer = theirs;
            let mut send = move |body: Value| {
                let _ = writer.write_all(&crate::transport::frame(&body.to_string()));
            };
            let mut sets = 0;
            while let Ok(Some(text)) = crate::transport::read_message(&mut reader) {
                let m: Value = serde_json::from_str(&text).unwrap();
                let seq = m["seq"].as_i64().unwrap();
                let command = m["command"].as_str().unwrap_or("").to_string();
                if command == "setBreakpoints" {
                    sets += 1;
                    answer(sets, seq, &mut send);
                    continue;
                }
                let body = match command.as_str() {
                    "initialize" => serde_json::json!({"supportsConfigurationDoneRequest": true}),
                    _ => serde_json::json!({}),
                };
                send(
                    serde_json::json!({"seq": 0, "type": "response", "request_seq": seq,
                    "success": true, "command": command, "body": body}),
                );
                if command == "initialize" {
                    send(serde_json::json!({"seq": 0, "type": "event", "event": "initialized"}));
                }
            }
        });
        let child = std::process::Command::new("sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap();
        let stream = crate::server::Stream {
            reader: Box::new(ours.try_clone().unwrap()),
            writer: Box::new(ours.try_clone().unwrap()),
            closer: crate::server::Closer::Unix(ours),
        };
        let adapter = AdapterCommand {
            name: "played".into(),
            program: PathBuf::from("played"),
            args: Vec::new(),
            server: true,
        };
        let start = Start::Configured(Configuration {
            attach: false,
            arguments: serde_json::json!({"type": "played", "request": "launch"}),
            cwd: PathBuf::new(),
            before: Vec::new(),
        });
        let (_, stderr) = channel();
        let prepared = Prepared {
            wake: Arc::new(|| {}),
            server: Some((Server::stand_in(child), stream, stderr)),
        };
        Client::open(&adapter, prepared, start, breakpoints).unwrap()
    }

    #[cfg(unix)]
    fn answer_breakpoints(seq: i64, id: i64, line: usize) -> Value {
        serde_json::json!({"seq": 0, "type": "response", "request_seq": seq, "success": true,
            "command": "setBreakpoints",
            "body": {"breakpoints": [{"id": id, "verified": true, "line": line}]}})
    }

    #[cfg(unix)]
    fn stop_at(id: i64) -> Value {
        serde_json::json!({"seq": 0, "type": "event", "event": "stopped",
            "body": {"reason": "breakpoint", "threadId": 1, "hitBreakpointIds": [id]}})
    }

    /// Polls until `count` events of the kinds `keep` takes arrived.
    #[cfg(unix)]
    fn events(client: &mut Client, count: usize, keep: impl Fn(&Event) -> bool) -> Vec<Event> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut got = Vec::new();
        while got.len() < count {
            assert!(std::time::Instant::now() < deadline, "{got:#?}");
            got.extend(client.poll().into_iter().filter(|e| keep(e)));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        got
    }

    #[cfg(unix)]
    fn answered_or_stopped(e: &Event) -> bool {
        matches!(
            e,
            Event::Stopped { .. }
                | Event::Response {
                    result: Ok(Response::SetBreakpoints { .. }),
                    ..
                }
        )
    }

    fn at(line: usize) -> SourceBreakpoint {
        SourceBreakpoint {
            line,
            ..SourceBreakpoint::default()
        }
    }

    /// A stop between a file's new list going out and its answer names
    /// the breakpoint of the list before; the answer then names the new.
    #[cfg(unix)]
    #[test]
    fn a_stop_before_the_new_lists_answer_names_the_old_breakpoint() {
        let path = PathBuf::from("/w/main.js");
        let mut client = played(
            |n, seq, send| {
                if n == 1 {
                    send(answer_breakpoints(seq, 11, 3));
                } else {
                    send(stop_at(11));
                    send(answer_breakpoints(seq, 21, 5));
                    send(stop_at(21));
                }
            },
            vec![(path.clone(), vec![at(2)])],
        );
        let first = events(&mut client, 1, answered_or_stopped);
        let old = match &first[0] {
            Event::Response {
                result: Ok(Response::SetBreakpoints { breakpoints, .. }),
                ..
            } => breakpoints[0].id.unwrap(),
            other => panic!("{other:?}"),
        };
        let request = client.set_breakpoints(&path, &[at(4)]);
        let got = events(&mut client, 3, answered_or_stopped);
        let hit = |e: &Event| match e {
            Event::Stopped {
                hit_breakpoint_ids, ..
            } => hit_breakpoint_ids.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(hit(&got[0]), vec![old]);
        let new = match &got[1] {
            Event::Response {
                id,
                result: Ok(Response::SetBreakpoints { breakpoints, .. }),
            } if *id == request => breakpoints[0].id.unwrap(),
            other => panic!("{other:?}"),
        };
        assert_ne!(new, old);
        assert_eq!(hit(&got[2]), vec![new]);
    }

    /// An answer to an older `setBreakpoints` that comes after the new
    /// list's (the same length) is not taken as the new list's verdicts.
    #[cfg(unix)]
    #[test]
    fn an_old_lists_late_answer_is_not_the_new_lists() {
        let path = PathBuf::from("/w/main.js");
        let first = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut client = played(
            move |n, seq, send| {
                if n == 1 {
                    // Held back until the second list arrives.
                    *first.lock().unwrap() = Some(seq);
                    return;
                }
                send(answer_breakpoints(seq, 21, 5));
                let old = first.lock().unwrap().take().unwrap();
                let mut late = answer_breakpoints(old, 11, 3);
                late["body"]["breakpoints"][0]["verified"] = Value::Bool(false);
                send(late);
                send(stop_at(21));
            },
            vec![(path.clone(), vec![at(2)])],
        );
        let request = client.set_breakpoints(&path, &[at(4)]);
        let got = events(&mut client, 2, answered_or_stopped);
        let new = match &got[0] {
            Event::Response {
                id,
                result: Ok(Response::SetBreakpoints { breakpoints, .. }),
            } if *id == request => {
                assert!(breakpoints[0].verified);
                breakpoints[0].id.unwrap()
            }
            other => panic!("{other:?}"),
        };
        // The late answer said nothing: the next is the stop, on the new list.
        match &got[1] {
            Event::Stopped {
                hit_breakpoint_ids, ..
            } => assert_eq!(hit_breakpoint_ids, &vec![new]),
            other => panic!("{other:?}"),
        }
        assert!(client.merged(&path, 0, new).verified);
    }

    #[test]
    fn no_children_stays_no_children() {
        assert_eq!(reference(4, 0), 0);
        assert_eq!(split(reference(4, 9)), (4, 9));
    }

    #[test]
    fn an_answer_takes_the_owners_ids() {
        let frames = vec![crate::StackFrame {
            id: 17,
            name: "add".into(),
            path: None,
            line: 2,
            column: 0,
            presentation_hint: None,
        }];
        let got = translate(
            &Ids::default(),
            1,
            Response::StackTrace {
                thread_id: 0,
                frames: frames.clone(),
            },
        );
        match got {
            Response::StackTrace { thread_id, frames } => {
                assert_eq!(split(thread_id), (1, 0));
                assert_eq!(split(frames[0].id), (1, 17));
            }
            other => panic!("{other:?}"),
        }
        let same = Response::StackTrace {
            thread_id: 0,
            frames,
        };
        assert_eq!(translate(&Ids::default(), 0, same.clone()), same);
        let leaf = translate(
            &Ids::default(),
            2,
            Response::Variables {
                reference: 5,
                variables: vec![crate::Variable {
                    name: "n".into(),
                    value: "1".into(),
                    type_name: None,
                    variables_reference: 0,
                    evaluate_name: None,
                }],
            },
        );
        match leaf {
            Response::Variables {
                reference,
                variables,
            } => {
                assert_eq!(split(reference), (2, 5));
                assert_eq!(variables[0].variables_reference, 0);
            }
            other => panic!("{other:?}"),
        }
    }
}
