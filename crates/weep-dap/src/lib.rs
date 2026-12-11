//! A debug adapter client, free of gpui: Fleet's debugger (`docs/roadmap.md`,
//! M8) with the IntelliJ backend replaced by an adapter speaking the Debug
//! Adapter Protocol (lldb-dap first). The app owns one [`Client`] per debug
//! session; answers and events arrive through [`Client::poll`] as
//! [`Event`]s, woken the way `weep-lsp`'s client wakes its owner.
//!
//! One [`Client`] is one debug session as its owner sees it, whatever
//! the adapter makes of it: `tree` keeps the sessions an adapter asks for
//! with `startDebugging` (a child process, a worker, a browser's targets)
//! behind the one client; `server` starts an adapter that listens on a
//! socket instead of speaking on its pipes; `js` holds vscode-js-debug's
//! configurations for Node and the browsers (`docs/web/debug.md`).
//!
//! Modules: `transport` (the `Content-Length` framing on worker threads),
//! `protocol` (the JSON both ways, 0-based lines to 1-based and back),
//! `client` (the session: handshake, requests, events), `adapters` (where
//! lldb-dap is, and the Rust formatters' `initCommands`), `eval` (Rust
//! expressions through LLDB: what lldb-dap answers, the fallbacks),
//! `stacks` (every thread's stack merged into a parallel-stacks tree),
//! `step_filter` (LLDB's step-avoid regex for std and dependencies),
//! `memory` (base64 and addresses for memory and disassembly).
//!
//! Lines and columns in this API are 0-based (WEEP's); the client converts
//! to the protocol's 1-based ones (`linesStartAt1`).

mod adapters;
mod client;
mod eval;
pub mod install;
pub mod js;
pub mod memory;
pub mod protocol;
mod server;
pub mod transport;
mod tree;

pub use adapters::{attach_to, find_in as find_adapter_in, has_formatters, JS_DEBUG};
pub use adapters::{
    find as find_adapter, known as known_adapter, missing as missing_adapter,
    NATIVE as NATIVE_ADAPTER,
};
pub use adapters::{
    find_on_path, rust_init_commands, rust_init_commands_for, rust_init_commands_in, LLDB_DAP,
};
pub use eval::{clean_error, rust_path};
pub use protocol::exception_filters;
pub use tree::{own_id, session_of, Client, Prepared};

use std::path::PathBuf;

/// A request's id, echoed by its [`Event::Response`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(pub i64);

/// Where an adapter is and how to start it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterCommand {
    /// Shown in messages, e.g. "lldb-dap".
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The adapter is a server (`server.rs`): started with the address to
    /// listen on after `args`, it takes a connection per session, so it
    /// can have child sessions.
    pub server: bool,
}

/// An adapter's own `launch` or `attach` arguments, made by the module
/// that knows the adapter ([`js`]), and the configuration a
/// `startDebugging` request carries for a child session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Configuration {
    /// `attach` rather than `launch`.
    pub attach: bool,
    pub arguments: serde_json::Value,
    /// The folder the adapter starts in (empty: the client's own).
    pub cwd: PathBuf,
    /// A command run to its end before the adapter starts (program, then
    /// arguments): what the session needs done first. js-debug's attach to
    /// a process id needs the process's inspector turned on.
    pub before: Vec<String>,
}

/// What to start under the debugger (`launch`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchRequest {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub stop_on_entry: bool,
    /// Load the Rust toolchain's LLDB formatters for a known Rust target.
    /// They can also match C++ types, so plain native launches leave them off.
    pub rust_formatters: bool,
    /// lldb-dap's `runInTerminal`: the debuggee runs in a terminal the
    /// client opens ([`Event::RunInTerminal`]) instead of on the adapter's
    /// pty. Off unless asked (Fleet's run.json has no key for it).
    pub run_in_terminal: bool,
}

/// How a session starts: a new process, or one already running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Launch(LaunchRequest),
    /// Each attach's `rust_formatters`: the Rust toolchain's LLDB formatters
    /// are loaded, those of the toolchain chosen for this folder (the
    /// workspace's root: an attach has no launch folder). With `None` LLDB
    /// is asked, once it has attached, whether the program has a compile
    /// unit in Rust, and only such a program gets them, those of the
    /// toolchain of WEEP's own folder; nothing of Rust runs for another.
    Attach {
        pid: u32,
        rust_formatters: Option<PathBuf>,
    },
    /// lldb-dap's `waitFor`: attach to the next process started from
    /// `program` (matched by its name), RustRover's "unstarted process".
    AttachWait {
        program: PathBuf,
        rust_formatters: Option<PathBuf>,
    },
    /// A process under a gdb-remote server (`lldb-server gdbserver
    /// host:port prog`, `gdbserver`, qemu's `-g`): lldb-dap's
    /// `gdb-remote-hostname` and `gdb-remote-port`. `program` is the local
    /// copy of the executable, for its symbols.
    Remote {
        program: Option<PathBuf>,
        host: String,
        port: u16,
        rust_formatters: Option<PathBuf>,
    },
    /// What the adapter's own module made ([`js`]).
    Configured(Configuration),
}

impl Start {
    /// Whether the session attaches to something running (a stop then
    /// detaches) rather than launching it.
    pub fn is_attach(&self) -> bool {
        match self {
            Start::Launch(_) => false,
            Start::Configured(c) => c.attach,
            _ => true,
        }
    }

    /// The folder the adapter starts in, when the start names one.
    pub fn cwd(&self) -> Option<&std::path::Path> {
        match self {
            Start::Launch(l) => Some(&l.cwd),
            Start::Configured(c) if !c.cwd.as_os_str().is_empty() => Some(&c.cwd),
            _ => None,
        }
    }
}

/// A line breakpoint as sent with `setBreakpoints`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceBreakpoint {
    pub line: usize,
    pub condition: Option<String>,
    pub log_message: Option<String>,
    /// DAP's `hitCondition`.
    pub hit_condition: Option<String>,
}

/// The function breakpoint name that stands for "break on a Rust panic":
/// std's `rust_panic`, which every panic calls before it unwinds. With
/// LLDB the client sets it as a regex breakpoint ([`RUST_PANIC_REGEX`]),
/// whatever the toolchain names the symbol.
pub const RUST_PANIC: &str = "rust_panic";

/// The LLDB regex [`RUST_PANIC`] stands for: `rust_panic` as the whole
/// name, a path's last segment (`__rustc::rust_panic`, Rust 1.9x's v0
/// mangled std-internal symbol), or with a legacy mangling's hash
/// (`std::panicking::rust_panic::h0123456789abcdef`).
pub const RUST_PANIC_REGEX: &str = "(^|::)rust_panic(::h[0-9a-f]{16})?$";

/// A function breakpoint as sent with `setFunctionBreakpoints`. lldb-dap
/// looks `name` up as LLDB's `breakpoint set -n` does: a base name binds
/// through debug info, or through a symbol LLDB can split (C++). A symbol
/// without debug info and mangled the Rust v0 way (`__rustc::rust_panic`
/// in a std built without debug info, as nixpkgs' rustc is) binds under
/// neither name; [`RUST_PANIC`] is handled by the client (a regex).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FunctionBreakpoint {
    pub name: String,
    pub condition: Option<String>,
}

/// What a data breakpoint (watchpoint) stops on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataAccess {
    Read,
    Write,
    ReadWrite,
}

impl DataAccess {
    /// The protocol's name: `read`, `write`, `readWrite`.
    pub fn as_str(self) -> &'static str {
        match self {
            DataAccess::Read => "read",
            DataAccess::Write => "write",
            DataAccess::ReadWrite => "readWrite",
        }
    }

    pub fn parse(s: &str) -> Option<DataAccess> {
        match s {
            "read" => Some(DataAccess::Read),
            "write" => Some(DataAccess::Write),
            "readWrite" => Some(DataAccess::ReadWrite),
            _ => None,
        }
    }
}

/// The adapter's answer to `dataBreakpointInfo`: whether (and how) the
/// variable can be watched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataBreakpointInfo {
    /// What `setDataBreakpoints` takes; `None` when the variable cannot be
    /// watched (`description` says why). lldb-dap's: `<hex address>/<size>`.
    pub data_id: Option<String>,
    /// lldb-dap's: "4 bytes at 7FFFFFFF71BC total".
    pub description: String,
    /// The access types offered; empty means the adapter did not say.
    pub access_types: Vec<DataAccess>,
    /// Whether the breakpoint can outlive the session (lldb-dap: never).
    pub can_persist: bool,
}

/// A data breakpoint as sent with `setDataBreakpoints`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataBreakpoint {
    /// A [`DataBreakpointInfo::data_id`].
    pub data_id: String,
    /// `None`: the adapter's default (lldb-dap: write).
    pub access_type: Option<DataAccess>,
    pub condition: Option<String>,
    pub hit_condition: Option<String>,
}

/// Bytes of the debuggee's memory (`readMemory`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// The address of the first byte of `data`.
    pub address: u64,
    pub data: Vec<u8>,
    /// Bytes past `data` that could not be read (lldb-dap: the whole
    /// request when its first byte is unmapped).
    pub unreadable: u64,
}

/// One instruction of a `disassemble` answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Instruction {
    pub address: u64,
    /// The address as the adapter wrote it, a memory reference.
    pub reference: String,
    /// The instruction's bytes in hex ("48 89 b4 24"), when given.
    pub bytes: Option<String>,
    /// The instruction text (lldb-dap's carries a `; <symbol> at file`
    /// comment on branches).
    pub text: String,
    /// The function the instruction belongs to, when the adapter says.
    pub symbol: Option<String>,
    /// The source file of the instruction: the adapter's `location`, or the
    /// last one given (the protocol leaves it out when it repeats).
    pub path: Option<PathBuf>,
    /// The 0-based source line: the adapter's, or carried from the last
    /// instruction that gave one (lldb-dap names the line only on the
    /// first instruction of each line-table row).
    pub line: Option<usize>,
    /// Whether the adapter named `line` on this instruction (it starts a
    /// row of the line table), rather than it being carried.
    pub line_start: bool,
    /// DAP's `presentationHint`: `invalid` for an address that holds none.
    pub presentation_hint: Option<String>,
}

/// One thread's stack, for [`Client::all_stacks`] and [`parallel_stacks`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadStack {
    pub thread: Thread,
    /// Innermost first; empty when the adapter could not give them (the
    /// thread exited meanwhile).
    pub frames: Vec<StackFrame>,
}

mod stacks;
pub use stacks::{parallel_stacks, GroupFrame, StackGroup};

mod step_filter;
pub use step_filter::{step_avoid_regex, STD_CRATES};

/// One of the adapter's `exceptionBreakpointFilters` (lldb-dap's: C++,
/// Objective-C and Swift catch and throw).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExceptionFilter {
    /// The id `setExceptionBreakpoints` sends back.
    pub filter: String,
    pub label: String,
    /// Whether the adapter wants it on unless the user said otherwise.
    pub default: bool,
}

/// What the adapter says about the exception a thread stopped on
/// (`exceptionInfo`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExceptionInfo {
    pub exception_id: String,
    pub description: Option<String>,
    /// `never`, `always`, `unhandled` or `userUnhandled`.
    pub break_mode: String,
}

/// The adapter's `runInTerminal` reverse request: start `args` in a
/// terminal, in `cwd` with `env` over the client's environment (a `None`
/// value unsets the variable), then answer with the process id
/// ([`Client::answer_run_in_terminal`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunInTerminalRequest {
    /// The request's seq, for the answer.
    pub id: i64,
    /// `integrated` (the client's own terminal) or `external`.
    pub kind: String,
    pub title: Option<String>,
    pub cwd: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, Option<String>)>,
}

/// A breakpoint as the adapter reports it back (same order as sent).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakpoint {
    pub id: Option<i64>,
    pub verified: bool,
    pub line: Option<usize>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFrame {
    pub id: i64,
    pub name: String,
    /// The source file, when the frame has one on disk.
    pub path: Option<PathBuf>,
    pub line: usize,
    pub column: usize,
    /// DAP's `presentationHint`: the frame's own (`normal`, `label`,
    /// `subtle`), else its source's (`emphasize`, `deemphasize`: lldb-dap's
    /// for a frame it only has disassembly of).
    pub presentation_hint: Option<String>,
}

impl StackFrame {
    /// Whether the adapter asks for the frame to be shown dimmed.
    pub fn is_subtle(&self) -> bool {
        matches!(
            self.presentation_hint.as_deref(),
            Some("subtle" | "deemphasize" | "label")
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub name: String,
    pub variables_reference: i64,
    pub expensive: bool,
}

impl Scope {
    /// lldb-dap's "Registers" scope: one child per register set ("General
    /// Purpose Registers", "Floating Point Registers", ...), each listing
    /// its registers with their values in hex.
    pub fn is_registers(&self) -> bool {
        self.name.contains("Register")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub type_name: Option<String>,
    /// Non-zero when the variable has children ([`Client::variables`]).
    pub variables_reference: i64,
    /// The adapter's expression for this variable (DAP's `evaluateName`),
    /// what "Add to Watches" adds when it is given.
    pub evaluate_name: Option<String>,
}

/// Where an `evaluate` comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvalContext {
    Watch,
    Repl,
    Hover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputCategory {
    Console,
    Stdout,
    Stderr,
    Other,
}

/// A request's answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Response {
    /// A request with no body worth keeping (continue, next, pause, ...).
    Ack,
    SetBreakpoints {
        path: PathBuf,
        breakpoints: Vec<Breakpoint>,
    },
    /// The function breakpoints' verdicts, in the order sent.
    SetFunctionBreakpoints(Vec<Breakpoint>),
    /// The exception filters' verdicts (empty when the adapter gives none).
    SetExceptionBreakpoints(Vec<Breakpoint>),
    ExceptionInfo(ExceptionInfo),
    Threads(Vec<Thread>),
    StackTrace {
        thread_id: i64,
        frames: Vec<StackFrame>,
    },
    Scopes {
        frame_id: i64,
        scopes: Vec<Scope>,
    },
    Variables {
        reference: i64,
        variables: Vec<Variable>,
    },
    Evaluate {
        result: String,
        type_name: Option<String>,
        variables_reference: i64,
    },
    /// [`Client::read_memory`].
    ReadMemory(Memory),
    /// [`Client::write_memory`]: how many bytes went in, when the adapter
    /// says.
    WriteMemory {
        bytes_written: Option<u64>,
    },
    /// [`Client::disassemble`]: the instructions in address order.
    Disassemble(Vec<Instruction>),
    DataBreakpointInfo(DataBreakpointInfo),
    /// The data breakpoints' verdicts, in the order sent (lldb-dap's carry
    /// no id).
    SetDataBreakpoints(Vec<Breakpoint>),
    /// [`Client::all_stacks`]: every thread's stack, in the adapter's
    /// thread order.
    AllStacks(Vec<ThreadStack>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Response {
        id: RequestId,
        result: Result<Response, String>,
    },
    /// The configuration is done (breakpoints sent, `configurationDone`
    /// answered): the debuggee runs.
    Running,
    /// The debuggee stopped. `reason` is the adapter's, but "entry" and
    /// "pause" for lldb-dap's SIGSTOP of a `stopOnEntry` or a pause, and
    /// "data breakpoint" for its watchpoint stop.
    Stopped {
        reason: String,
        thread_id: Option<i64>,
        all_threads: bool,
        description: Option<String>,
        /// The breakpoints that made a `breakpoint` stop (`hitBreakpointIds`).
        hit_breakpoint_ids: Vec<i64>,
    },
    Continued {
        thread_id: Option<i64>,
        all_threads: bool,
    },
    Output {
        category: OutputCategory,
        text: String,
    },
    /// The adapter changed a breakpoint by itself (verified it later, moved it).
    BreakpointChanged {
        path: Option<PathBuf>,
        breakpoint: Breakpoint,
    },
    /// The adapter's `exceptionBreakpointFilters`, once `initialize` answered.
    ExceptionFilters(Vec<ExceptionFilter>),
    /// The adapter asks for the debuggee to be started in a terminal; answer
    /// with [`Client::answer_run_in_terminal`].
    RunInTerminal(RunInTerminalRequest),
    ThreadStarted(i64),
    ThreadExited(i64),
    /// The debuggee exited with this code.
    Exited(i64),
    /// The session is over (the adapter said so, or its pipes closed).
    Terminated,
    /// A message for the user (the adapter's stderr, a failed launch).
    Error(String),
}
