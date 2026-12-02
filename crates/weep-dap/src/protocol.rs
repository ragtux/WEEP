//! The protocol's JSON as WEEP's types, both ways: request arguments from
//! the API's values (0-based lines made 1-based) and responses and events
//! into [`Response`] and [`Event`] (1-based lines made 0-based). Pure
//! functions, so the mapping is tested without an adapter.

use crate::eval::{EvalRequest, Walk};
use crate::memory::{base64_decode, parse_address};
use crate::{
    Breakpoint, DataAccess, DataBreakpoint, DataBreakpointInfo, EvalContext, Event,
    ExceptionFilter, ExceptionInfo, FunctionBreakpoint, Instruction, LaunchRequest, Memory,
    OutputCategory, RequestId, Response, RunInTerminalRequest, Scope, SourceBreakpoint, StackFrame,
    Thread, Variable,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// What a request was, kept by its seq until its response arrives, so the
/// answer carries the request's context (the path, the thread, ...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pending {
    Initialize,
    Launch,
    Attach,
    ConfigurationDone,
    Terminate,
    Disconnect,
    SetBreakpoints(PathBuf),
    SetFunctionBreakpoints,
    /// The filters the owner asked for; the ones the adapter offers go out
    /// (the arguments are made when the request is written).
    SetExceptionBreakpoints(Vec<String>),
    ExceptionInfo,
    /// [`crate::Client::drop_frame`] through LLDB: `frame select` answered
    /// (`returned` false), then `thread return`.
    DropFrame {
        returned: bool,
    },
    Threads,
    StackTrace(i64),
    Scopes(i64),
    Variables(i64),
    Evaluate(EvalRequest),
    /// An evaluation through the variables tree, waiting on `scopes`.
    WalkScopes(Walk),
    /// ... and on a `variables`.
    WalkVariables(Walk),
    /// continue, next, stepIn, stepOut, pause: nothing to keep.
    Ack,
    ReadMemory,
    WriteMemory,
    Disassemble,
    DataBreakpointInfo,
    SetDataBreakpoints,
    /// One part of a `setFunctionBreakpoints` the client split (the Rust
    /// panic's regex breakpoint goes through LLDB's command channel); the
    /// owner's answer comes when every part answered.
    FunctionPart {
        owner: RequestId,
        part: FunctionPart,
    },
    /// [`crate::Client::all_stacks`]: the threads, then ...
    AllStacksThreads,
    /// ... each thread's stack.
    AllStacksTrace {
        owner: RequestId,
        index: usize,
    },
    /// An LLDB command whose output is the answer: an `error:` line fails
    /// it, anything else is [`Response::Ack`].
    Command,
}

/// The parts of a split `setFunctionBreakpoints`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionPart {
    /// The adapter's own function breakpoints.
    Adapter,
    /// `breakpoint delete` of the previous panic breakpoint.
    Delete,
    /// `breakpoint set -r` of the panic's.
    Panic,
}

/// A 1-based protocol line or column as WEEP's 0-based one.
pub fn from_protocol(n: i64) -> usize {
    (n.max(1) - 1) as usize
}

/// A 0-based line or column as the protocol's 1-based one.
pub fn to_protocol(n: usize) -> i64 {
    n as i64 + 1
}

pub(crate) fn initialize_arguments(adapter_id: &str) -> Value {
    json!({
        "clientID": "weep",
        "clientName": "WEEP",
        "adapterID": adapter_id,
        "locale": "en-US",
        "linesStartAt1": true,
        "columnsStartAt1": true,
        "pathFormat": "path",
        "supportsVariableType": true,
        "supportsVariablePaging": false,
        "supportsRunInTerminalRequest": true,
        "supportsMemoryReferences": true,
        "supportsProgressReporting": false,
        "supportsInvalidatedEvent": false,
        "supportsStartDebuggingRequest": adapter_id == "pwa-node",
    })
}

pub(crate) fn managed_launch(adapter: &str, launch: &LaunchRequest, runtime: &Path) -> Value {
    let env: std::collections::BTreeMap<_, _> = launch.env.iter().cloned().collect();
    let mut args = json!({
        "request": "launch", "name": "WEEP", "program": launch.program,
        "args": launch.args, "cwd": launch.cwd, "env": env, "stopOnEntry": launch.stop_on_entry,
    });
    if adapter == "lua" {
        args["type"] = json!("lua");
        args["workspaceFolder"] = json!(launch.cwd);
        args["luaVersion"] = json!("lua54");
        args["console"] = json!("internalConsole");
        args["arg"] = json!(launch.args);
    } else if adapter == "delve" {
        args["mode"] = json!("debug");
        args["outputMode"] = json!("remote");
    } else if adapter == "js-debug" {
        args["type"] = json!("pwa-node");
        args["console"] = json!("internalConsole");
        args["autoAttachChildProcesses"] = json!(false);
        args["skipFiles"] = json!(["<node_internals>/**"]);
        args["runtimeExecutable"] = json!(runtime);
    } else {
        args["type"] = json!("python");
        args["console"] = json!("internalConsole");
        args["python"] = json!([runtime]);
        args["subProcess"] = json!(false);
        args["redirectOutput"] = json!(true);
    }
    args
}

/// lldb-dap's `launch` arguments: the program, its arguments, folder and
/// environment (`K=V` strings), `stopOnEntry`, and the LLDB commands to
/// run before the target is created (the Rust formatters).
pub fn launch_arguments(launch: &LaunchRequest, init_commands: &[String]) -> Value {
    let mut args = json!({
        "program": launch.program,
        "args": launch.args,
        "env": launch
            .env
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>(),
        "stopOnEntry": launch.stop_on_entry,
        // A pointer's value with its pointee's summary (`0x… {x:1, y:2}`)
        // and a struct without a formatter summarised by its fields, as
        // Xcode's lldb-dap shows them by default; LLVM's has it off.
        "enableAutoVariableSummaries": true,
    });
    if !launch.cwd.as_os_str().is_empty() {
        args["cwd"] = json!(launch.cwd);
    }
    if !init_commands.is_empty() {
        args["initCommands"] = json!(init_commands);
    }
    if launch.run_in_terminal {
        args["runInTerminal"] = json!(true);
    }
    args
}

/// lldb-dap's `attach` arguments for a running process.
pub fn attach_arguments(pid: u32, init_commands: &[String]) -> Value {
    attach_with(json!({ "pid": pid }), init_commands)
}

/// lldb-dap's `attach` that waits for the next process started from
/// `program` (`waitFor`).
pub fn attach_wait_arguments(program: &Path, init_commands: &[String]) -> Value {
    attach_with(
        json!({ "program": program, "waitFor": true }),
        init_commands,
    )
}

/// lldb-dap's `attach` to a gdb-remote server at `host:port`, `program`
/// the local executable for symbols.
pub fn remote_attach_arguments(
    program: Option<&Path>,
    host: &str,
    port: u16,
    init_commands: &[String],
) -> Value {
    let mut args = json!({ "gdb-remote-port": port, "gdb-remote-hostname": host });
    if let Some(program) = program {
        args["program"] = json!(program);
    }
    attach_with(args, init_commands)
}

fn attach_with(mut args: Value, init_commands: &[String]) -> Value {
    if !init_commands.is_empty() {
        args["initCommands"] = json!(init_commands);
    }
    args["enableAutoVariableSummaries"] = json!(true);
    args
}

pub fn read_memory_arguments(memory_reference: &str, offset: i64, count: usize) -> Value {
    let mut args = json!({ "memoryReference": memory_reference, "count": count });
    if offset != 0 {
        args["offset"] = json!(offset);
    }
    args
}

pub fn write_memory_arguments(memory_reference: &str, offset: i64, data: &[u8]) -> Value {
    let mut args = json!({
        "memoryReference": memory_reference,
        "data": crate::memory::base64_encode(data),
    });
    if offset != 0 {
        args["offset"] = json!(offset);
    }
    args
}

/// `disassemble` of `count` instructions starting `instruction_offset`
/// instructions from the one at `memory_reference` (negative: before it).
pub fn disassemble_arguments(
    memory_reference: &str,
    instruction_offset: i64,
    count: usize,
) -> Value {
    json!({
        "memoryReference": memory_reference,
        "instructionOffset": instruction_offset,
        "instructionCount": count,
        "resolveSymbols": true,
    })
}

/// `dataBreakpointInfo` for the child `name` of a variables container.
pub fn data_breakpoint_info_arguments(variables_reference: i64, name: &str) -> Value {
    json!({ "variablesReference": variables_reference, "name": name })
}

/// `dataBreakpointInfo` for an expression in a frame: lldb-dap evaluates
/// it and watches the address it yields (so `&total`, not `total`), as
/// many bytes as the pointee's type.
pub fn data_breakpoint_info_expression_arguments(expression: &str, frame_id: Option<i64>) -> Value {
    let mut args = json!({ "name": expression });
    if let Some(id) = frame_id {
        args["frameId"] = json!(id);
    }
    args
}

pub fn set_data_breakpoints_arguments(breakpoints: &[DataBreakpoint]) -> Value {
    let rows: Vec<Value> = breakpoints
        .iter()
        .map(|b| {
            let mut row = json!({ "dataId": b.data_id });
            if let Some(a) = b.access_type {
                row["accessType"] = json!(a.as_str());
            }
            if let Some(c) = b.condition.as_ref().filter(|c| !c.trim().is_empty()) {
                row["condition"] = json!(c);
            }
            if let Some(h) = b.hit_condition.as_ref().filter(|h| !h.trim().is_empty()) {
                row["hitCondition"] = json!(h);
            }
            row
        })
        .collect();
    json!({ "breakpoints": rows })
}

pub fn set_breakpoints_arguments(path: &Path, breakpoints: &[SourceBreakpoint]) -> Value {
    let rows: Vec<Value> = breakpoints
        .iter()
        .map(|b| {
            let mut row = json!({ "line": to_protocol(b.line) });
            if let Some(c) = b.condition.as_ref().filter(|c| !c.is_empty()) {
                row["condition"] = json!(c);
            }
            if let Some(m) = b.log_message.as_ref().filter(|m| !m.is_empty()) {
                row["logMessage"] = json!(m);
            }
            if let Some(h) = b.hit_condition.as_ref().filter(|h| !h.is_empty()) {
                row["hitCondition"] = json!(h);
            }
            row
        })
        .collect();
    json!({
        "source": {
            "path": path,
            "name": path.file_name().map(|n| n.to_string_lossy().into_owned()),
        },
        "breakpoints": rows,
        "sourceModified": false,
    })
}

pub fn set_function_breakpoints_arguments(breakpoints: &[FunctionBreakpoint]) -> Value {
    let rows: Vec<Value> = breakpoints
        .iter()
        .map(|b| {
            let mut row = json!({ "name": b.name });
            if let Some(c) = b.condition.as_ref().filter(|c| !c.trim().is_empty()) {
                row["condition"] = json!(c);
            }
            row
        })
        .collect();
    json!({ "breakpoints": rows })
}

/// `setExceptionBreakpoints` with the `filters` the adapter offers (in its
/// `capabilities`), the others left out: an adapter may refuse an unknown
/// filter, and the store keeps every adapter's.
pub fn set_exception_breakpoints_arguments(filters: &[String], capabilities: &Value) -> Value {
    let offered = exception_filters(capabilities);
    let filters: Vec<&String> = filters
        .iter()
        .filter(|f| offered.iter().any(|o| &o.filter == *f))
        .collect();
    json!({ "filters": filters })
}

/// The `exceptionBreakpointFilters` of an `initialize` answer.
pub fn exception_filters(capabilities: &Value) -> Vec<ExceptionFilter> {
    list(capabilities, "exceptionBreakpointFilters", |v| {
        let filter = str_field(v, "filter")?;
        Some(ExceptionFilter {
            label: str_field(v, "label").unwrap_or_else(|| filter.clone()),
            default: v.get("default").and_then(Value::as_bool).unwrap_or(false),
            filter,
        })
    })
}

/// A `runInTerminal` reverse request's arguments; `None` without `args`.
pub fn run_in_terminal_request(seq: i64, arguments: &Value) -> Option<RunInTerminalRequest> {
    let args: Vec<String> = arguments
        .get("args")?
        .as_array()?
        .iter()
        .filter_map(|a| a.as_str().map(str::to_string))
        .collect();
    if args.is_empty() {
        return None;
    }
    let env = arguments
        .get("env")
        .and_then(Value::as_object)
        .map(|vars| {
            vars.iter()
                .map(|(k, v)| (k.clone(), v.as_str().map(str::to_string)))
                .collect()
        })
        .unwrap_or_default();
    Some(RunInTerminalRequest {
        id: seq,
        kind: str_field(arguments, "kind").unwrap_or_else(|| "integrated".into()),
        title: str_field(arguments, "title"),
        cwd: str_field(arguments, "cwd")
            .map(PathBuf::from)
            .unwrap_or_default(),
        args,
        env,
    })
}

pub fn evaluate_arguments(expression: &str, frame_id: Option<i64>, context: EvalContext) -> Value {
    let mut args = json!({
        "expression": expression,
        "context": match context {
            EvalContext::Watch => "watch",
            EvalContext::Repl => "repl",
            EvalContext::Hover => "hover",
        },
    });
    if let Some(id) = frame_id {
        args["frameId"] = json!(id);
    }
    args
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn int_field(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

/// The `source.path` of a frame or breakpoint, when it names a file: a
/// source the adapter serves itself (`sourceReference` > 0, e.g. lldb-dap's
/// disassembly of `/usr/lib/dyld`start`) has no file behind its path.
fn source_path(v: &Value) -> Option<PathBuf> {
    let source = v.get("source")?;
    if source
        .get("sourceReference")
        .and_then(Value::as_i64)
        .is_some_and(|r| r > 0)
    {
        return None;
    }
    source
        .get("path")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .map(|path| {
            // LLVM's Windows PDB reader can collapse the leading pair of
            // slashes of an extended-length path to one in a stack frame.
            if cfg!(windows) && path.starts_with(r"\?\") {
                PathBuf::from(format!("\\{path}"))
            } else {
                PathBuf::from(path)
            }
        })
}

pub fn breakpoint(v: &Value) -> Breakpoint {
    Breakpoint {
        id: int_field(v, "id"),
        verified: v.get("verified").and_then(Value::as_bool).unwrap_or(false),
        line: int_field(v, "line").map(from_protocol),
        message: str_field(v, "message"),
    }
}

pub fn thread(v: &Value) -> Option<Thread> {
    Some(Thread {
        id: int_field(v, "id")?,
        name: str_field(v, "name").unwrap_or_default(),
    })
}

pub fn stack_frame(v: &Value) -> Option<StackFrame> {
    // Line 0: an address the line table gives no line (mid-line after an
    // instruction step, compiler-generated code): no place in the file.
    let line = int_field(v, "line").unwrap_or(0);
    Some(StackFrame {
        id: int_field(v, "id")?,
        name: str_field(v, "name").unwrap_or_default(),
        path: source_path(v).filter(|_| line > 0),
        line: from_protocol(int_field(v, "line").unwrap_or(0)),
        column: from_protocol(int_field(v, "column").unwrap_or(0)),
        presentation_hint: str_field(v, "presentationHint")
            .filter(|h| h != "normal")
            .or_else(|| {
                v.get("source")
                    .and_then(|s| str_field(s, "presentationHint"))
                    .filter(|h| h != "normal")
            }),
    })
}

pub fn scope(v: &Value) -> Option<Scope> {
    Some(Scope {
        name: str_field(v, "name")?,
        variables_reference: int_field(v, "variablesReference").unwrap_or(0),
        expensive: v.get("expensive").and_then(Value::as_bool).unwrap_or(false),
    })
}

pub fn variable(v: &Value) -> Option<Variable> {
    Some(Variable {
        name: str_field(v, "name")?,
        value: str_field(v, "value").unwrap_or_default(),
        type_name: str_field(v, "type").filter(|t| !t.is_empty()),
        variables_reference: int_field(v, "variablesReference").unwrap_or(0),
        // lldb-dap's names for the Rust formatters' children name nothing;
        // with auto summaries a pointer's is `first->*first`.
        evaluate_name: str_field(v, "evaluateName")
            .map(|n| crate::eval::clean_evaluate_name(&n))
            .filter(|n| crate::eval::usable_evaluate_name(n)),
    })
}

/// A variable's (or an evaluation's) `memoryReference`: where its value
/// lives, for the memory view.
pub fn memory_reference(v: &Value) -> Option<String> {
    str_field(v, "memoryReference").filter(|r| !r.is_empty())
}

/// A frame's `instructionPointerReference`, for disassembly.
pub fn instruction_pointer(v: &Value) -> Option<String> {
    str_field(v, "instructionPointerReference").filter(|r| !r.is_empty())
}

/// A `readMemory` answer: the data from `address`, then the unreadable
/// rest.
pub fn memory(body: &Value) -> Memory {
    Memory {
        address: str_field(body, "address")
            .and_then(|a| parse_address(&a))
            .unwrap_or(0),
        data: str_field(body, "data")
            .and_then(|d| base64_decode(&d))
            .unwrap_or_default(),
        unreadable: body
            .get("unreadableBytes")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    }
}

/// A `disassemble` answer's instructions, the source file and line carried
/// forward to the instructions that leave them out.
pub fn instructions(body: &Value) -> Vec<Instruction> {
    let mut path: Option<PathBuf> = None;
    let mut line: Option<usize> = None;
    list(body, "instructions", |v| {
        let reference = str_field(v, "address")?;
        if let Some(location) = v.get("location") {
            let given = location
                .get("sourceReference")
                .and_then(Value::as_i64)
                .is_some_and(|r| r > 0);
            let p = str_field(location, "path")
                .filter(|p| !p.is_empty() && !given)
                .map(PathBuf::from);
            if p != path {
                path = p;
                line = None;
            }
        }
        let own = int_field(v, "line").filter(|l| *l > 0).map(from_protocol);
        if own.is_some() {
            line = own;
        }
        Some(Instruction {
            address: parse_address(&reference).unwrap_or(0),
            reference,
            bytes: str_field(v, "instructionBytes").filter(|b| !b.is_empty()),
            text: str_field(v, "instruction")
                .unwrap_or_default()
                .trim_end()
                .to_string(),
            symbol: str_field(v, "symbol").filter(|s| !s.is_empty()),
            path: path.clone(),
            line: path.as_ref().and(line),
            line_start: own.is_some(),
            presentation_hint: str_field(v, "presentationHint"),
        })
    })
}

pub fn data_breakpoint_info(body: &Value) -> DataBreakpointInfo {
    DataBreakpointInfo {
        data_id: str_field(body, "dataId").filter(|d| !d.is_empty()),
        description: str_field(body, "description").unwrap_or_default(),
        access_types: body
            .get("accessTypes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.as_str().and_then(DataAccess::parse))
                    .collect()
            })
            .unwrap_or_default(),
        can_persist: body
            .get("canPersist")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

/// The output of an LLDB command run through `evaluate`: its first
/// `error:` line, if any.
pub fn command_error(output: &str) -> Option<String> {
    output
        .lines()
        .find_map(|l| l.trim().strip_prefix("error:"))
        .map(|e| e.trim().to_string())
}

/// LLDB's answer to `breakpoint set`: "Breakpoint 4: where = …" (bound),
/// "Breakpoint 4: no locations (pending)." or "Breakpoint 4: 2 locations."
/// as the breakpoint the protocol would give; an error line as an
/// unverified breakpoint saying why.
pub fn command_breakpoint(output: &str) -> Breakpoint {
    if let Some(e) = command_error(output) {
        return Breakpoint {
            message: Some(e),
            ..Default::default()
        };
    }
    let id = output.lines().find_map(|l| {
        let rest = l.trim().strip_prefix("Breakpoint ")?;
        rest.split(':').next()?.trim().parse::<i64>().ok()
    });
    let pending = output.contains("no locations");
    Breakpoint {
        id,
        verified: id.is_some() && !pending,
        line: None,
        message: pending.then(|| "no function matches yet".to_string()),
    }
}

fn list<T>(body: &Value, key: &str, item: impl FnMut(&Value) -> Option<T>) -> Vec<T> {
    body.get(key)
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(item).collect())
        .unwrap_or_default()
}

/// A failed response's text: the formatted `body.error` when the adapter
/// gave one, else its `message`, else the command.
pub fn error_text(command: &str, message: Option<&str>, body: &Value) -> String {
    let detail = body
        .get("error")
        .and_then(|e| e.get("format"))
        .and_then(Value::as_str);
    match (detail, message) {
        (Some(d), _) if !d.is_empty() => d.to_string(),
        (_, Some(m)) if !m.is_empty() => m.to_string(),
        _ => format!("{command} failed"),
    }
}

/// A response to one of the owner's requests as the API's [`Response`].
pub(crate) fn response(pending: &Pending, body: &Value) -> Response {
    match pending {
        Pending::SetBreakpoints(path) => Response::SetBreakpoints {
            path: path.clone(),
            breakpoints: body
                .get("breakpoints")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().map(breakpoint).collect())
                .unwrap_or_default(),
        },
        Pending::SetFunctionBreakpoints => Response::SetFunctionBreakpoints(
            body.get("breakpoints")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().map(breakpoint).collect())
                .unwrap_or_default(),
        ),
        Pending::SetExceptionBreakpoints(_) => Response::SetExceptionBreakpoints(
            body.get("breakpoints")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().map(breakpoint).collect())
                .unwrap_or_default(),
        ),
        Pending::ExceptionInfo => Response::ExceptionInfo(ExceptionInfo {
            exception_id: str_field(body, "exceptionId").unwrap_or_default(),
            description: str_field(body, "description").filter(|d| !d.is_empty()),
            break_mode: str_field(body, "breakMode").unwrap_or_default(),
        }),
        Pending::Threads => Response::Threads(list(body, "threads", thread)),
        Pending::StackTrace(thread_id) => Response::StackTrace {
            thread_id: *thread_id,
            frames: list(body, "stackFrames", stack_frame),
        },
        Pending::Scopes(frame_id) => Response::Scopes {
            frame_id: *frame_id,
            scopes: list(body, "scopes", scope),
        },
        Pending::Variables(reference) => Response::Variables {
            reference: *reference,
            variables: list(body, "variables", variable),
        },
        Pending::ReadMemory => Response::ReadMemory(memory(body)),
        Pending::WriteMemory => Response::WriteMemory {
            bytes_written: body.get("bytesWritten").and_then(Value::as_u64),
        },
        Pending::Disassemble => Response::Disassemble(instructions(body)),
        Pending::DataBreakpointInfo => Response::DataBreakpointInfo(data_breakpoint_info(body)),
        Pending::SetDataBreakpoints => Response::SetDataBreakpoints(
            body.get("breakpoints")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().map(breakpoint).collect())
                .unwrap_or_default(),
        ),
        Pending::Evaluate(_) => Response::Evaluate {
            result: crate::eval::clean_result(str_field(body, "result").unwrap_or_default()),
            type_name: str_field(body, "type").filter(|t| !t.is_empty()),
            variables_reference: int_field(body, "variablesReference").unwrap_or(0),
        },
        _ => Response::Ack,
    }
}

pub fn output_category(category: Option<&str>) -> Option<OutputCategory> {
    match category {
        // The protocol's default is the console.
        None | Some("console") | Some("important") => Some(OutputCategory::Console),
        Some("stdout") => Some(OutputCategory::Stdout),
        Some("stderr") => Some(OutputCategory::Stderr),
        // Telemetry is the adapter's business, not the user's.
        Some("telemetry") => None,
        Some(_) => Some(OutputCategory::Other),
    }
}

/// An adapter event as the API's [`Event`]; `None` for the ones the API
/// has no use for (and `initialized`, which the client handles itself).
pub fn event(name: &str, body: &Value) -> Option<Event> {
    match name {
        "stopped" => Some(Event::Stopped {
            reason: str_field(body, "reason").unwrap_or_default(),
            thread_id: int_field(body, "threadId"),
            all_threads: body
                .get("allThreadsStopped")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            description: str_field(body, "description").or_else(|| str_field(body, "text")),
            hit_breakpoint_ids: body
                .get("hitBreakpointIds")
                .and_then(Value::as_array)
                .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default(),
        }),
        "continued" => Some(Event::Continued {
            thread_id: int_field(body, "threadId"),
            all_threads: body
                .get("allThreadsContinued")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }),
        "output" => {
            let category = output_category(body.get("category").and_then(Value::as_str))?;
            // lldb-dap runs the debuggee on a pty: its lines end in CRLF.
            let text = str_field(body, "output")?.replace("\r\n", "\n");
            Some(Event::Output { category, text })
        }
        "breakpoint" => {
            let bp = body.get("breakpoint")?;
            Some(Event::BreakpointChanged {
                path: source_path(bp),
                breakpoint: breakpoint(bp),
            })
        }
        "thread" => {
            let id = int_field(body, "threadId")?;
            match body.get("reason").and_then(Value::as_str)? {
                "started" => Some(Event::ThreadStarted(id)),
                "exited" => Some(Event::ThreadExited(id)),
                _ => None,
            }
        }
        "exited" => Some(Event::Exited(int_field(body, "exitCode").unwrap_or(0))),
        "terminated" => Some(Event::Terminated),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_convert_both_ways() {
        assert_eq!(from_protocol(1), 0);
        assert_eq!(from_protocol(12), 11);
        // A frame without a source says line 0: kept at the top, not wrapped.
        assert_eq!(from_protocol(0), 0);
        assert_eq!(to_protocol(0), 1);
        assert_eq!(to_protocol(41), 42);
    }

    #[test]
    fn breakpoints_go_out_one_based() {
        let args = set_breakpoints_arguments(
            Path::new("/src/main.c"),
            &[
                SourceBreakpoint {
                    line: 4,
                    ..Default::default()
                },
                SourceBreakpoint {
                    line: 9,
                    condition: Some("i == 3".into()),
                    log_message: Some(String::new()),
                    hit_condition: None,
                },
            ],
        );
        assert_eq!(args["source"]["path"], json!("/src/main.c"));
        assert_eq!(args["source"]["name"], json!("main.c"));
        assert_eq!(args["breakpoints"][0], json!({"line": 5}));
        assert_eq!(
            args["breakpoints"][1],
            json!({"line": 10, "condition": "i == 3"})
        );
    }

    #[test]
    fn breakpoints_come_back_zero_based_with_their_path() {
        let body = json!({"breakpoints": [
            {"id": 1, "verified": true, "line": 5},
            {"id": 2, "verified": false, "message": "no code"}
        ]});
        let r = response(&Pending::SetBreakpoints("/src/main.c".into()), &body);
        assert_eq!(
            r,
            Response::SetBreakpoints {
                path: "/src/main.c".into(),
                breakpoints: vec![
                    Breakpoint {
                        id: Some(1),
                        verified: true,
                        line: Some(4),
                        message: None
                    },
                    Breakpoint {
                        id: Some(2),
                        verified: false,
                        line: None,
                        message: Some("no code".into())
                    },
                ]
            }
        );
    }

    #[test]
    fn frames_scopes_variables_keep_their_context() {
        let body = json!({"stackFrames": [
            {"id": 7, "name": "main", "line": 6, "column": 5, "source": {"path": "/src/main.c", "name": "main.c"}},
            {"id": 8, "name": "start", "line": 0, "column": 0, "source": {"name": "start", "path": "/usr/lib/dyld`start", "sourceReference": 3}}
        ], "totalFrames": 2});
        let Response::StackTrace { thread_id, frames } = response(&Pending::StackTrace(3), &body)
        else {
            panic!()
        };
        assert_eq!(thread_id, 3);
        assert_eq!(frames[0].path.as_deref(), Some(Path::new("/src/main.c")));
        assert_eq!((frames[0].line, frames[0].column), (5, 4));
        assert_eq!(frames[1].path, None);

        let body =
            json!({"scopes": [{"name": "Locals", "variablesReference": 11, "expensive": false}]});
        assert_eq!(
            response(&Pending::Scopes(7), &body),
            Response::Scopes {
                frame_id: 7,
                scopes: vec![Scope {
                    name: "Locals".into(),
                    variables_reference: 11,
                    expensive: false
                }]
            }
        );

        let body = json!({"variables": [{"name": "x", "value": "42", "type": "int", "variablesReference": 0}]});
        assert_eq!(
            response(&Pending::Variables(11), &body),
            Response::Variables {
                reference: 11,
                variables: vec![Variable {
                    name: "x".into(),
                    value: "42".into(),
                    type_name: Some("int".into()),
                    variables_reference: 0,
                    evaluate_name: None
                }]
            }
        );

        let body = json!({"result": "43", "type": "int", "variablesReference": 0});
        assert_eq!(
            response(
                &Pending::Evaluate(EvalRequest {
                    expression: "x + 1".into(),
                    frame_id: Some(7),
                    context: EvalContext::Watch,
                    retried: false,
                }),
                &body
            ),
            Response::Evaluate {
                result: "43".into(),
                type_name: Some("int".into()),
                variables_reference: 0
            }
        );
        assert_eq!(response(&Pending::Ack, &Value::Null), Response::Ack);
    }

    #[test]
    fn events_map() {
        assert_eq!(
            event(
                "stopped",
                &json!({"reason": "breakpoint", "threadId": 5, "allThreadsStopped": true, "description": "breakpoint 1.1"})
            ),
            Some(Event::Stopped {
                reason: "breakpoint".into(),
                thread_id: Some(5),
                all_threads: true,
                description: Some("breakpoint 1.1".into()),
                hit_breakpoint_ids: Vec::new(),
            })
        );
        assert_eq!(
            event("continued", &json!({"threadId": 5})),
            Some(Event::Continued {
                thread_id: Some(5),
                all_threads: true
            })
        );
        assert_eq!(
            event("output", &json!({"category": "stdout", "output": "hi\r\n"})),
            Some(Event::Output {
                category: OutputCategory::Stdout,
                text: "hi\n".into()
            })
        );
        assert_eq!(
            event("output", &json!({"output": "note\n"})),
            Some(Event::Output {
                category: OutputCategory::Console,
                text: "note\n".into()
            })
        );
        assert_eq!(
            event("output", &json!({"category": "telemetry", "output": "x"})),
            None
        );
        assert_eq!(
            event(
                "breakpoint",
                &json!({"reason": "changed", "breakpoint": {"id": 1, "verified": true, "line": 3, "source": {"path": "/a.rs"}}})
            ),
            Some(Event::BreakpointChanged {
                path: Some("/a.rs".into()),
                breakpoint: Breakpoint {
                    id: Some(1),
                    verified: true,
                    line: Some(2),
                    message: None
                }
            })
        );
        assert_eq!(
            event("thread", &json!({"reason": "started", "threadId": 2})),
            Some(Event::ThreadStarted(2))
        );
        assert_eq!(
            event("thread", &json!({"reason": "exited", "threadId": 2})),
            Some(Event::ThreadExited(2))
        );
        assert_eq!(
            event("exited", &json!({"exitCode": 3})),
            Some(Event::Exited(3))
        );
        assert_eq!(event("terminated", &Value::Null), Some(Event::Terminated));
        assert_eq!(event("process", &json!({"name": "a"})), None);
    }

    #[test]
    fn launch_arguments_are_lldb_dap_s() {
        let launch = LaunchRequest {
            program: "/bin/prog".into(),
            args: vec!["-v".into()],
            cwd: "/work".into(),
            env: vec![("RUST_LOG".into(), "debug".into())],
            stop_on_entry: true,
            run_in_terminal: false,
        };
        let args = launch_arguments(&launch, &["command script import x.py".into()]);
        assert_eq!(
            args,
            json!({
                "program": "/bin/prog",
                "args": ["-v"],
                "cwd": "/work",
                "env": ["RUST_LOG=debug"],
                "stopOnEntry": true,
                "initCommands": ["command script import x.py"],
                "enableAutoVariableSummaries": true,
            })
        );
        let args = attach_arguments(42, &[]);
        assert_eq!(
            args,
            json!({"pid": 42, "enableAutoVariableSummaries": true})
        );
        let args = attach_wait_arguments(Path::new("/bin/prog"), &[]);
        assert_eq!(args["program"], json!("/bin/prog"));
        assert_eq!(args["waitFor"], json!(true));
        let args = remote_attach_arguments(Some(Path::new("/bin/prog")), "127.0.0.1", 1234, &[]);
        assert_eq!(
            args,
            json!({"program": "/bin/prog", "gdb-remote-port": 1234,
                "gdb-remote-hostname": "127.0.0.1", "enableAutoVariableSummaries": true})
        );
        let args = evaluate_arguments("x + 1", Some(7), EvalContext::Hover);
        assert_eq!(
            args,
            json!({"expression": "x + 1", "frameId": 7, "context": "hover"})
        );
    }

    #[test]
    fn exception_and_function_breakpoints() {
        let caps = json!({"exceptionBreakpointFilters": [
            {"filter": "cpp_throw", "label": "C++ Throw"},
            {"filter": "rust_panic", "label": "Rust: on panic", "default": true},
            {"label": "no filter id"}
        ]});
        assert_eq!(
            exception_filters(&caps),
            vec![
                ExceptionFilter {
                    filter: "cpp_throw".into(),
                    label: "C++ Throw".into(),
                    default: false
                },
                ExceptionFilter {
                    filter: "rust_panic".into(),
                    label: "Rust: on panic".into(),
                    default: true
                },
            ]
        );
        assert!(exception_filters(&Value::Null).is_empty());
        // Only the filters the adapter offers go out.
        assert_eq!(
            set_exception_breakpoints_arguments(
                &["rust_panic".into(), "objc_throw".into(), "cpp_throw".into()],
                &caps
            ),
            json!({"filters": ["rust_panic", "cpp_throw"]})
        );
        assert_eq!(
            set_function_breakpoints_arguments(&[
                FunctionBreakpoint {
                    name: "rust_panic".into(),
                    condition: None
                },
                FunctionBreakpoint {
                    name: "f".into(),
                    condition: Some("x > 1".into())
                },
            ]),
            json!({"breakpoints": [{"name": "rust_panic"}, {"name": "f", "condition": "x > 1"}]})
        );
        let body = json!({"breakpoints": [{"id": 4, "verified": true, "line": 887}]});
        let Response::SetFunctionBreakpoints(bps) =
            response(&Pending::SetFunctionBreakpoints, &body)
        else {
            panic!()
        };
        assert_eq!((bps[0].id, bps[0].verified), (Some(4), true));
        assert_eq!(
            response(&Pending::SetExceptionBreakpoints(Vec::new()), &json!({})),
            Response::SetExceptionBreakpoints(Vec::new())
        );
        assert_eq!(
            response(
                &Pending::ExceptionInfo,
                &json!({"exceptionId": "signal", "description": "EXC_BAD_ACCESS", "breakMode": "always"})
            ),
            Response::ExceptionInfo(ExceptionInfo {
                exception_id: "signal".into(),
                description: Some("EXC_BAD_ACCESS".into()),
                break_mode: "always".into()
            })
        );
        // lldb-dap names the breakpoint a stop hit.
        let Some(Event::Stopped {
            hit_breakpoint_ids, ..
        }) = event(
            "stopped",
            &json!({"reason": "breakpoint", "threadId": 1, "hitBreakpointIds": [4]}),
        )
        else {
            panic!()
        };
        assert_eq!(hit_breakpoint_ids, vec![4]);
    }

    #[test]
    fn frames_carry_their_presentation_hint() {
        let frame = |v: Value| stack_frame(&v).unwrap();
        let f = frame(json!({"id": 1, "name": "main", "line": 1, "column": 1,
            "source": {"path": "/a.rs"}}));
        assert_eq!(f.presentation_hint, None);
        assert!(!f.is_subtle());
        let f = frame(json!({"id": 2, "name": "start", "line": 1, "column": 1,
            "source": {"path": "/usr/lib/dyld`start", "sourceReference": 3, "presentationHint": "deemphasize"}}));
        assert_eq!(f.presentation_hint.as_deref(), Some("deemphasize"));
        assert!(f.is_subtle());
        let f = frame(json!({"id": 3, "name": "x", "line": 1, "column": 1,
            "presentationHint": "subtle", "source": {"path": "/a.rs", "presentationHint": "normal"}}));
        assert!(f.is_subtle());
        let f = frame(json!({"id": 4, "name": "x", "line": 1, "column": 1,
            "presentationHint": "normal", "source": {"path": "/a.rs", "presentationHint": "emphasize"}}));
        assert_eq!(f.presentation_hint.as_deref(), Some("emphasize"));
        assert!(!f.is_subtle());
    }

    #[test]
    fn run_in_terminal_both_ways() {
        let launch = LaunchRequest {
            program: "/bin/prog".into(),
            run_in_terminal: true,
            ..Default::default()
        };
        assert_eq!(launch_arguments(&launch, &[])["runInTerminal"], json!(true));
        let launch = LaunchRequest {
            program: "/bin/prog".into(),
            ..Default::default()
        };
        assert_eq!(launch_arguments(&launch, &[]).get("runInTerminal"), None);
        assert_eq!(
            initialize_arguments("lldb-dap")["supportsRunInTerminalRequest"],
            json!(true)
        );
        let request = run_in_terminal_request(
            7,
            &json!({"kind": "integrated", "title": "prog", "cwd": "/work",
                "args": ["lldb-dap", "--launch-target", "/bin/prog"],
                "env": {"A": "1", "B": null}}),
        )
        .unwrap();
        assert_eq!(request.id, 7);
        assert_eq!(request.kind, "integrated");
        assert_eq!(request.title.as_deref(), Some("prog"));
        assert_eq!(request.cwd, PathBuf::from("/work"));
        assert_eq!(request.args.len(), 3);
        let mut env = request.env.clone();
        env.sort();
        assert_eq!(
            env,
            vec![("A".into(), Some("1".into())), ("B".into(), None)]
        );
        assert_eq!(run_in_terminal_request(1, &json!({"args": []})), None);
        assert_eq!(run_in_terminal_request(1, &json!({})), None);
    }

    #[test]
    fn errors_prefer_the_formatted_text() {
        assert_eq!(
            error_text(
                "evaluate",
                Some("error"),
                &json!({"error": {"id": 1, "format": "use of undeclared identifier 'y'"}})
            ),
            "use of undeclared identifier 'y'"
        );
        assert_eq!(
            error_text("launch", Some("no such file"), &Value::Null),
            "no such file"
        );
        assert_eq!(error_text("next", None, &Value::Null), "next failed");
    }

    #[test]
    fn memory_both_ways() {
        assert_eq!(
            read_memory_arguments("0x7FFFFFFF71BC", -4, 12),
            json!({"memoryReference": "0x7FFFFFFF71BC", "offset": -4, "count": 12})
        );
        assert_eq!(
            write_memory_arguments("0x10", 0, &[15, 0, 0, 0]),
            json!({"memoryReference": "0x10", "data": "DwAAAA=="})
        );
        // lldb-dap's answers: bytes, and an unmapped page.
        assert_eq!(
            response(
                &Pending::ReadMemory,
                &json!({"address": "0x7FFFFFFF71BC", "data": "DgAAAAAgAAA="})
            ),
            Response::ReadMemory(Memory {
                address: 0x7fff_ffff_71bc,
                data: vec![14, 0, 0, 0, 0, 0x20, 0, 0],
                unreadable: 0
            })
        );
        assert_eq!(
            memory(&json!({"address": "0x0", "unreadableBytes": 16})),
            Memory {
                address: 0,
                data: Vec::new(),
                unreadable: 16
            }
        );
        assert_eq!(
            response(&Pending::WriteMemory, &json!({"bytesWritten": 4})),
            Response::WriteMemory {
                bytes_written: Some(4)
            }
        );
        let v = json!({"name": "total", "value": "14", "memoryReference": "0x7FFFFFFF71BC"});
        assert_eq!(memory_reference(&v).as_deref(), Some("0x7FFFFFFF71BC"));
        assert_eq!(memory_reference(&json!({"name": "rax"})), None);
        let f = json!({"id": 1, "name": "main", "instructionPointerReference": "0x55555555EB04"});
        assert_eq!(instruction_pointer(&f).as_deref(), Some("0x55555555EB04"));
    }

    /// lldb-dap 21.1.8's answer around a Rust frame's instruction pointer:
    /// a line only where a line-table row starts, the location only when
    /// it changes.
    #[test]
    fn disassembly_carries_lines_forward() {
        assert_eq!(
            disassemble_arguments("0x55555555EB04", -4, 10),
            json!({"memoryReference": "0x55555555EB04", "instructionOffset": -4,
                "instructionCount": 10, "resolveSymbols": true})
        );
        let body = json!({"instructions": [
            {"address": "0x55555555EAF2", "instruction": "jmp     0x55555555eaf4            ; <+548> at eval.rs", "instructionBytes": "eb 00"},
            {"address": "0x55555555EAF8", "column": 17, "endColumn": 4, "endLine": 9, "instruction": "movl    %eax, 0x8c(%rsp)         ", "instructionBytes": "89 84 24 8c 00 00 00", "line": 7, "location": {"name": "eval.rs", "path": "/src/eval.rs"}},
            {"address": "0x55555555EAFF", "instruction": "leaq    0x50(%rsp), %rsi         ", "instructionBytes": "48 8d 74 24 50"},
            {"address": "0x55555555EB04", "column": 5, "instruction": "movq    %rsi, 0xf0(%rsp)", "line": 9, "location": {"name": "eval.rs", "path": "/src/eval.rs"}},
            {"address": "0x7FFFF7C2B285", "instruction": "callq 0x1", "location": {"name": "libc.so.6`f", "path": "/lib/libc.so.6`f", "sourceReference": 4}},
            {"address": "0x0", "instruction": "<invalid>", "presentationHint": "invalid"}
        ]});
        let Response::Disassemble(ins) = response(&Pending::Disassemble, &body) else {
            panic!()
        };
        assert_eq!(ins.len(), 6);
        assert_eq!(ins[0].address, 0x5555_5555_eaf2);
        assert_eq!(ins[0].reference, "0x55555555EAF2");
        assert_eq!((ins[0].path.as_ref(), ins[0].line), (None, None));
        assert_eq!(ins[0].bytes.as_deref(), Some("eb 00"));
        assert!(ins[0].text.ends_with("at eval.rs"));
        assert_eq!(ins[1].path.as_deref(), Some(Path::new("/src/eval.rs")));
        assert_eq!((ins[1].line, ins[1].line_start), (Some(6), true));
        assert_eq!(ins[1].text, "movl    %eax, 0x8c(%rsp)");
        assert_eq!((ins[2].line, ins[2].line_start), (Some(6), false));
        assert_eq!((ins[3].line, ins[3].line_start), (Some(8), true));
        // A source the adapter serves (no file): no path, no line.
        assert_eq!((ins[4].path.as_ref(), ins[4].line), (None, None));
        assert_eq!(ins[5].presentation_hint.as_deref(), Some("invalid"));
    }

    #[test]
    fn data_breakpoints_both_ways() {
        assert_eq!(
            data_breakpoint_info_arguments(1, "total"),
            json!({"variablesReference": 1, "name": "total"})
        );
        assert_eq!(
            data_breakpoint_info_expression_arguments("&total", Some(7)),
            json!({"name": "&total", "frameId": 7})
        );
        assert_eq!(
            response(
                &Pending::DataBreakpointInfo,
                &json!({"accessTypes": ["read", "write", "readWrite"], "dataId": "7FFFFFFF71BC/4",
                    "description": "4 bytes at 7FFFFFFF71BC total"})
            ),
            Response::DataBreakpointInfo(DataBreakpointInfo {
                data_id: Some("7FFFFFFF71BC/4".into()),
                description: "4 bytes at 7FFFFFFF71BC total".into(),
                access_types: vec![DataAccess::Read, DataAccess::Write, DataAccess::ReadWrite],
                can_persist: false
            })
        );
        // Not watchable: no id, the reason.
        let info = data_breakpoint_info(&json!({"dataId": null,
            "description": "memory region for address F has no read or write permissions"}));
        assert_eq!(info.data_id, None);
        assert!(info.description.contains("no read or write"));
        assert_eq!(
            set_data_breakpoints_arguments(&[DataBreakpoint {
                data_id: "7FFFFFFF71BC/4".into(),
                access_type: Some(DataAccess::Write),
                condition: Some("total > 1".into()),
                hit_condition: Some(" ".into()),
            }]),
            json!({"breakpoints": [{"dataId": "7FFFFFFF71BC/4", "accessType": "write", "condition": "total > 1"}]})
        );
        assert_eq!(
            response(
                &Pending::SetDataBreakpoints,
                &json!({"breakpoints": [{"verified": true}]})
            ),
            Response::SetDataBreakpoints(vec![Breakpoint {
                verified: true,
                ..Default::default()
            }])
        );
        assert_eq!(DataAccess::parse("readWrite"), Some(DataAccess::ReadWrite));
        assert_eq!(DataAccess::parse("execute"), None);
    }

    #[test]
    fn lldb_command_answers() {
        let bp = command_breakpoint(
            "Breakpoint 2: where = panic`__rustc::rust_panic, address = 0x000055555555a850\n",
        );
        assert_eq!((bp.id, bp.verified), (Some(2), true));
        let bp = command_breakpoint("Breakpoint 7: no locations (pending).\nWARNING:  Unable to resolve breakpoint to any actual locations.\n");
        assert_eq!((bp.id, bp.verified), (Some(7), false));
        assert!(bp.message.is_some());
        let bp = command_breakpoint("Breakpoint 3: 2 locations.\n");
        assert_eq!((bp.id, bp.verified), (Some(3), true));
        let bp = command_breakpoint(
            "error: Invalid value ('a-b') for -N (breakpoint-name): Invalid breakpoint name\n",
        );
        assert_eq!((bp.id, bp.verified), (None, false));
        assert!(bp.message.unwrap().starts_with("Invalid value"));
        assert_eq!(command_error("1 breakpoints deleted;\n"), None);
    }

    #[test]
    fn auto_summaries_pointer_names_are_cleaned() {
        let v = variable(
            &json!({"name": "first", "value": "0x00005555555b8dd0 {x:1, y:2}",
            "evaluateName": "first->*first"}),
        )
        .unwrap();
        assert_eq!(v.evaluate_name.as_deref(), Some("first"));
        let v = variable(&json!({"name": "x", "value": "1", "evaluateName": "a->*b"})).unwrap();
        assert_eq!(v.evaluate_name, None);
    }
}
