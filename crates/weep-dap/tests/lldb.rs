//! The client against the real lldb-dap, as weep-lsp's tests run against
//! the real rust-analyzer: tiny C and Rust programs built with debug info in
//! a temporary folder, then launched (or attached to) and driven through
//! breakpoints, frames, variables, steps, pause and exit. Each test skips
//! itself (saying why) when no adapter or compiler is installed, so CI
//! without LLDB passes.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use weep_dap::{
    AdapterCommand, Client, DataAccess, DataBreakpoint, EvalContext, Event, FunctionBreakpoint,
    LaunchRequest, OutputCategory, RequestId, Response, SourceBreakpoint, Start,
};

const TIMEOUT: Duration = Duration::from_secs(60);

/// 0-based lines of `C_SOURCE` the tests stop at.
const C_CALL_LINE: usize = 10;
const C_PRINT_LINE: usize = 11;

const C_SOURCE: &str = r#"#include <stdio.h>
#include <unistd.h>

int add(int a, int b) {
    int sum = a + b;
    return sum;
}

int main(int argc, char **argv) {
    int x = 41;
    int y = add(x, 1);
    printf("result %d\n", y);
    fflush(stdout);
    if (argc > 1) {
        volatile int spins = 0;
        for (;;) {
            spins++;
            usleep(1000);
        }
    }
    return y - 40;
}
"#;

/// 0-based line of `RUST_SOURCE`'s `println!`.
const RUST_PRINT_LINE: usize = 4;

const RUST_SOURCE: &str = r#"fn main() {
    let answer: i32 = 42;
    let greeting = String::from("hello");
    let numbers = vec![1, 2, 3];
    println!("{greeting} {answer} {}", numbers.len());
}
"#;

/// 0-based line of `RUST_EVAL_SOURCE`'s `println!`.
const RUST_EVAL_LINE: usize = 8;

/// The fixture's `misc/debuggee.rs` (batch 13) with a tuple, a reference
/// and an `Option` beside its `points`, `label` and `total`.
const RUST_EVAL_SOURCE: &str = r#"fn main() {
    let points = vec![Point { x: 1, y: 2 }, Point { x: 3, y: 4 }];
    let label = String::from("points");
    let pair = (7, "seven");
    let first = &points[0];
    let maybe = Some(Point { x: 5, y: 6 });
    let total = sum(&points);
    let _ = (&pair, first, &maybe);
    println!("{label}: {total}");
}

#[derive(Debug)]
struct Point {
    x: i32,
    y: i32,
}

fn sum(points: &[Point]) -> i32 {
    points.iter().map(|p| p.x * p.y).sum()
}
"#;

/// 0-based lines of `RUST_PANIC_SOURCE`: `depth`'s `return`, its recursive
/// call, `main`'s call of `depth` and `boom`'s panic.
const PANIC_RETURN_LINE: usize = 12;
const PANIC_RECURSE_LINE: usize = 14;
const PANIC_MAIN_CALL_LINE: usize = 2;
const PANIC_LINE: usize = 18;

const RUST_PANIC_SOURCE: &str = r#"fn main() {
    let v = vec![1, 2, 3];
    let n = depth(3);
    println!("n = {}", n);
    if v.len() == 3 {
        boom(n);
    }
}

fn depth(k: i32) -> i32 {
    let here = k * 10;
    if k == 0 {
        return here;
    }
    depth(k - 1) + here
}

fn boom(n: i32) {
    panic!("boom {}", n);
}
"#;

/// A C program that spins until it is killed. On Linux it lets any process
/// of the user attach to it, since Yama's `ptrace_scope` 1 (many
/// distributions' default) lets only an ancestor, and the adapter is the
/// test's other child.
const C_SPIN_SOURCE: &str = r#"#include <unistd.h>
#ifdef __linux__
#include <sys/prctl.h>
#endif

int main(void) {
#ifdef __linux__
    prctl(PR_SET_PTRACER, PR_SET_PTRACER_ANY, 0, 0, 0);
#endif
    volatile int spins = 0;
    for (;;) {
        spins++;
        usleep(1000);
    }
}
"#;

/// The same in Rust, with a `String` and a `Vec` in `main`'s frame.
const RUST_SPIN_SOURCE: &str = r#"#[cfg(target_os = "linux")]
extern "C" {
    fn prctl(option: i32, ...) -> i32;
}

fn main() {
    // PR_SET_PTRACER, PR_SET_PTRACER_ANY.
    #[cfg(target_os = "linux")]
    unsafe {
        prctl(0x59616d61, usize::MAX, 0usize, 0usize, 0usize);
    }
    let greeting = String::from("hello");
    let numbers = vec![1, 2, 3];
    loop {
        std::thread::sleep(std::time::Duration::from_millis(1));
        std::hint::black_box((&greeting, &numbers));
    }
}
"#;

/// A C program that prints its `PATH` and whether it has the variable its
/// argument names.
const C_ENV_SOURCE: &str = r#"#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    const char *path = getenv("PATH");
    int kept = argc > 1 && getenv(argv[1]) != NULL;
    printf("path=[%s] kept=%d\n", path ? path : "", kept);
    fflush(stdout);
    return 0;
}
"#;

/// LLDB's answer to whether Rust's formatter script is loaded in it.
const LOOKUP_LOADED: &str = "script import sys; print('lldb_lookup' in sys.modules)";

fn adapter() -> Option<AdapterCommand> {
    let found = AdapterCommand::find_lldb();
    if found.is_none() {
        eprintln!("skipped: no lldb-dap (or lldb-vscode) on this machine");
    }
    found
}

/// Builds `C_SOURCE` with `cc -g -O0`; the folder and the source path,
/// both canonical (macOS's temp folder is behind a symlink).
fn build_c() -> Option<(tempfile::TempDir, PathBuf, PathBuf)> {
    build_c_from(C_SOURCE)
}

fn build_c_from(text: &str) -> Option<(tempfile::TempDir, PathBuf, PathBuf)> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let source = root.join("probe.c");
    std::fs::write(&source, text).unwrap();
    let program = root.join("probe");
    let status = Command::new("cc")
        .args(["-g", "-O0", "-o"])
        .arg(&program)
        .arg(&source)
        .status();
    if !status.is_ok_and(|s| s.success()) {
        eprintln!("skipped: cc could not build the C probe");
        return None;
    }
    Some((dir, source, program))
}

fn build_rust() -> Option<(tempfile::TempDir, PathBuf, PathBuf)> {
    build_rust_from(RUST_SOURCE)
}

fn build_rust_from(text: &str) -> Option<(tempfile::TempDir, PathBuf, PathBuf)> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let source = root.join("main.rs");
    std::fs::write(&source, text).unwrap();
    let program = root.join("main");
    let mut rustc = Command::new("rustc");
    rustc.args(["-g", "-C", "opt-level=0"]);
    // macOS: a `cc` earlier on PATH than Apple's (a Nix one) links binaries
    // whose panics cannot unwind ("failed to initiate panic, error 5").
    if cfg!(target_os = "macos") && Path::new("/usr/bin/cc").exists() {
        rustc.args(["-C", "linker=/usr/bin/cc"]);
    }
    let status = rustc.arg("-o").arg(&program).arg(&source).status();
    if !status.is_ok_and(|s| s.success()) {
        eprintln!("skipped: rustc could not build the Rust probe");
        return None;
    }
    Some((dir, source, program))
}

fn launch(program: &Path, args: &[&str], rust_formatters: bool) -> Start {
    Start::Launch(LaunchRequest {
        program: program.to_path_buf(),
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: program.parent().unwrap().to_path_buf(),
        env: vec![("WEEP_DAP_TEST".into(), "1".into())],
        stop_on_entry: false,
        rust_formatters,
        run_in_terminal: false,
    })
}

fn line(n: usize) -> SourceBreakpoint {
    SourceBreakpoint {
        line: n,
        ..Default::default()
    }
}

struct Session {
    client: Client,
    /// Arrived and not yet taken by a `wait`.
    events: Vec<Event>,
    /// Everything that arrived, for the failure messages.
    log: Vec<Event>,
    woken: Receiver<()>,
}

impl Session {
    fn start(
        adapter: &AdapterCommand,
        start: Start,
        breakpoints: Vec<(PathBuf, Vec<SourceBreakpoint>)>,
    ) -> Session {
        let (tx, woken) = channel();
        let client = Client::start(adapter, start, breakpoints, move || {
            let _ = tx.send(());
        })
        .expect("the adapter starts");
        Session {
            client,
            events: Vec::new(),
            log: Vec::new(),
            woken,
        }
    }

    /// Takes the first event `f` accepts (in any position among those not
    /// yet taken), waiting for more as they arrive.
    fn wait<T>(&mut self, what: &str, mut f: impl FnMut(&Event) -> Option<T>) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let fresh = self.client.poll();
            self.log.extend(fresh.iter().cloned());
            self.events.extend(fresh);
            if let Some((i, v)) = self
                .events
                .iter()
                .enumerate()
                .find_map(|(i, e)| f(e).map(|v| (i, v)))
            {
                self.events.remove(i);
                return v;
            }
            let now = Instant::now();
            if now >= deadline {
                panic!(
                    "timed out waiting for {what}; events so far: {:#?}",
                    self.log
                );
            }
            let _ = self
                .woken
                .recv_timeout((deadline - now).min(Duration::from_millis(200)));
        }
    }

    fn response(&mut self, id: RequestId) -> Result<Response, String> {
        self.wait(&format!("the response to {id:?}"), |e| match e {
            Event::Response { id: got, result } if *got == id => Some(result.clone()),
            _ => None,
        })
    }

    fn ok(&mut self, id: RequestId) -> Response {
        self.response(id)
            .unwrap_or_else(|e| panic!("request {id:?} failed: {e}; events: {:#?}", self.log))
    }

    fn frames(&mut self, thread: i64) -> Vec<weep_dap::StackFrame> {
        let id = self.client.stack_trace(thread);
        match self.ok(id) {
            Response::StackTrace { frames, .. } => frames,
            other => panic!("{other:?}"),
        }
    }

    fn value(&mut self, expression: &str, frame: i64) -> String {
        let id = self
            .client
            .evaluate(expression, Some(frame), EvalContext::Watch);
        match self.ok(id) {
            Response::Evaluate { result, .. } => result,
            other => panic!("{other:?}"),
        }
    }

    fn stopped(&mut self) -> (String, i64) {
        self.wait("a stopped event", |e| match e {
            Event::Stopped {
                reason,
                thread_id: Some(t),
                ..
            } => Some((reason.clone(), *t)),
            _ => None,
        })
    }

    fn top_frame(&mut self, thread: i64) -> weep_dap::StackFrame {
        let id = self.client.stack_trace(thread);
        match self.ok(id) {
            Response::StackTrace { thread_id, frames } => {
                assert_eq!(thread_id, thread);
                frames.into_iter().next().expect("a frame")
            }
            other => panic!("{other:?}"),
        }
    }

    fn locals(&mut self, frame: i64) -> Vec<weep_dap::Variable> {
        let id = self.client.scopes(frame);
        let scopes = match self.ok(id) {
            Response::Scopes { frame_id, scopes } => {
                assert_eq!(frame_id, frame);
                scopes
            }
            other => panic!("{other:?}"),
        };
        let locals = scopes
            .iter()
            .find(|s| s.name.to_lowercase().contains("local"))
            .unwrap_or_else(|| panic!("a Locals scope in {scopes:?}"));
        let reference = locals.variables_reference;
        let id = self.client.variables(reference);
        match self.ok(id) {
            Response::Variables {
                reference: r,
                variables,
            } => {
                assert_eq!(r, reference);
                variables
            }
            other => panic!("{other:?}"),
        }
    }

    fn first_thread(&mut self) -> i64 {
        let id = self.client.threads();
        match self.ok(id) {
            Response::Threads(threads) => threads.first().expect("a thread").id,
            other => panic!("{other:?}"),
        }
    }

    /// The stop of a process just attached to: lldb-dap stops it and may
    /// already say so; else it is paused. lldb-dap may still hold it from
    /// the attach when the pause arrives, take the pause as done and then
    /// let it run (seen on CI's Mac: `threads` and `pause` answered, no
    /// stop), so the pause is asked again until a stop is told.
    fn paused(&mut self, thread: i64) -> (String, i64) {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let stop = |e: &Event| match e {
                Event::Stopped {
                    reason,
                    thread_id: Some(t),
                    ..
                } => Some((reason.clone(), *t)),
                _ => None,
            };
            if let Some(i) = self.events.iter().position(|e| stop(e).is_some()) {
                return stop(&self.events.remove(i)).unwrap();
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for a stop after a pause; events so far: {:#?}",
                    self.log
                );
            }
            let id = self.client.pause(thread);
            let _ = self.response(id);
            let until = Instant::now() + Duration::from_secs(3);
            while Instant::now() < until && !self.events.iter().any(|e| stop(e).is_some()) {
                let fresh = self.client.poll();
                self.log.extend(fresh.iter().cloned());
                self.events.extend(fresh);
                let _ = self.woken.recv_timeout(Duration::from_millis(200));
            }
        }
    }

    fn terminated(&mut self) {
        self.wait("terminated", |e| {
            matches!(e, Event::Terminated).then_some(())
        });
    }

    fn print_log(&self, name: &str) {
        eprintln!("{name}: every event: {:#?}", self.log);
    }
}

#[test]
fn c_breakpoint_frames_variables_step_and_exit() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_c() else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], false),
        vec![(source.clone(), vec![line(C_CALL_LINE)])],
    );

    // The breakpoint is verified at the line it was set on.
    let (path, bps) = s.wait("the first setBreakpoints", |e| match e {
        Event::Response {
            result: Ok(Response::SetBreakpoints { path, breakpoints }),
            ..
        } => Some((path.clone(), breakpoints.clone())),
        _ => None,
    });
    assert_eq!(path, source);
    assert_eq!(bps.len(), 1);
    s.wait("running", |e| matches!(e, Event::Running).then_some(()));

    // ... and hit.
    let (reason, thread) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let bps_now = s.log.iter().rev().find_map(|e| match e {
        Event::BreakpointChanged { path, breakpoint } => {
            // lldb-dap leaves the source out; the client fills it in.
            assert_eq!(path.as_deref(), Some(source.as_path()));
            Some(breakpoint.clone())
        }
        _ => None,
    });
    assert!(
        bps[0].verified || bps_now.is_some_and(|b| b.verified),
        "the breakpoint was never verified: {bps:?}"
    );

    let frame = s.top_frame(thread);
    assert!(frame.name.contains("main"), "{frame:?}");
    assert_eq!(frame.path.as_deref(), Some(source.as_path()));
    assert_eq!(frame.line, C_CALL_LINE);
    let id = s.client.stack_trace(thread);
    if let Response::StackTrace { frames, .. } = s.ok(id) {
        // dyld's `start` has no file (lldb-dap serves its disassembly).
        assert!(frames[1..].iter().all(|f| f.path.is_none()), "{frames:?}");
    }

    let locals = s.locals(frame.id);
    let x = locals
        .iter()
        .find(|v| v.name == "x")
        .unwrap_or_else(|| panic!("x in {locals:?}"));
    assert_eq!(x.value, "41");
    assert_eq!(x.type_name.as_deref(), Some("int"));

    let id = s
        .client
        .evaluate("x + 1", Some(frame.id), EvalContext::Watch);
    match s.ok(id) {
        Response::Evaluate { result, .. } => assert_eq!(result, "42"),
        other => panic!("{other:?}"),
    }
    let id = s
        .client
        .evaluate("no_such_name", Some(frame.id), EvalContext::Hover);
    assert!(s.response(id).is_err());

    // Step over moves one line.
    let id = s.client.step_over(thread);
    assert_eq!(s.ok(id), Response::Ack);
    let (reason, thread) = s.stopped();
    assert_eq!(reason, "step");
    let frame = s.top_frame(thread);
    assert_eq!(frame.line, C_PRINT_LINE);
    let locals = s.locals(frame.id);
    assert_eq!(
        locals
            .iter()
            .find(|v| v.name == "y")
            .map(|v| v.value.as_str()),
        Some("42")
    );

    // Continue to the end: the output, the exit code, the end.
    let id = s.client.resume(thread);
    assert_eq!(s.ok(id), Response::Ack);
    let out = s.wait("the program's output", |e| match e {
        Event::Output { category, text } if text.contains("result 42") => {
            // The line's end may come in an event of its own.
            assert_eq!(text.trim_end_matches(['\r', '\n']), "result 42");
            Some(*category)
        }
        _ => None,
    });
    assert_eq!(out, OutputCategory::Stdout);
    let code = s.wait("exited", |e| match e {
        Event::Exited(code) => Some(*code),
        _ => None,
    });
    assert_eq!(code, 2);
    s.terminated();
    s.print_log("c");
    // After the end requests are answered at once, with an error.
    let id = s.client.threads();
    assert!(s.response(id).is_err());
}

#[test]
fn pause_a_looping_program_then_stop() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, _source, program)) = build_c() else {
        return;
    };
    let mut s = Session::start(&adapter, launch(&program, &["loop"], false), Vec::new());
    // Asked before the handshake finished: queued, then answered.
    let early = s.client.threads();
    s.wait("running", |e| matches!(e, Event::Running).then_some(()));
    let thread = match s.ok(early) {
        Response::Threads(threads) => threads.first().expect("a thread").id,
        other => panic!("{other:?}"),
    };
    s.wait("the program's output", |e| match e {
        Event::Output { text, .. } if text.contains("result 42") => Some(()),
        _ => None,
    });
    // lldb-dap answers `threads` only while the process is stopped.
    let id = s.client.threads();
    assert!(s.response(id).is_err());
    let id = s.client.pause(thread);
    assert_eq!(s.ok(id), Response::Ack);
    let (reason, _) = s.stopped();
    assert_eq!(reason, "pause");
    s.client.stop();
    s.terminated();
    s.print_log("pause");
}

#[test]
fn stop_on_entry() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, _source, program)) = build_c() else {
        return;
    };
    let mut start = launch(&program, &[], false);
    if let Start::Launch(l) = &mut start {
        l.stop_on_entry = true;
    }
    let mut s = Session::start(&adapter, start, Vec::new());
    let (reason, _) = s.stopped();
    assert_eq!(reason, "entry");
    // The session ran before it stopped, whatever order lldb-dap answers in.
    let running = s.log.iter().position(|e| matches!(e, Event::Running));
    let stopped = s
        .log
        .iter()
        .position(|e| matches!(e, Event::Stopped { .. }));
    assert!(running.is_some() && running < stopped, "{:#?}", s.log);
    s.client.stop();
    s.terminated();
    s.print_log("entry");
}

#[test]
fn attach_to_a_running_process() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, _source, program)) = build_c() else {
        return;
    };
    let mut child = Reaped(
        Command::new(&program)
            .arg("loop")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    std::thread::sleep(Duration::from_millis(300));
    let mut s = Session::start(
        &adapter,
        Start::Attach {
            pid: child.id(),
            rust_formatters: None,
        },
        Vec::new(),
    );
    let outcome = s.wait("running or an error", |e| match e {
        Event::Running => Some(Ok(())),
        Event::Error(m) if !m.starts_with("lldb-dap:") => Some(Err(m.clone())),
        _ => None,
    });
    if let Err(e) = outcome {
        eprintln!("skipped: the OS refused the attach: {e}");
        let _ = child.kill();
        let _ = child.wait();
        return;
    }
    // lldb-dap stops the process it attached to; it may already say so.
    let thread = s.first_thread();
    let (reason, _) = s.paused(thread);
    assert_eq!(reason, "pause");
    s.client.stop();
    s.terminated();
    s.print_log("attach");
    // A detach leaves the process running.
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        child.try_wait().unwrap().is_none(),
        "the attached process died"
    );
    let _ = child.kill();
    let _ = child.wait();
}

/// Starts `program`, attaches to it naming no folder for Rust's formatters
/// and pauses it: the session, the process and the stopped thread, or none
/// when the OS refused the attach.
fn attach_and_pause(adapter: &AdapterCommand, program: &Path) -> Option<(Session, Reaped, i64)> {
    let child = Reaped(
        Command::new(program)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    std::thread::sleep(Duration::from_millis(300));
    let mut s = Session::start(
        adapter,
        Start::Attach {
            pid: child.0.id(),
            rust_formatters: None,
        },
        Vec::new(),
    );
    let outcome = s.wait("running or an error", |e| match e {
        Event::Running => Some(Ok(())),
        Event::Error(m) if !m.starts_with("lldb-dap:") => Some(Err(m.clone())),
        _ => None,
    });
    if let Err(e) = outcome {
        eprintln!("skipped: the OS refused the attach: {e}");
        return None;
    }
    let thread = s.first_thread();
    let (_, thread) = s.paused(thread);
    Some((s, child, thread))
}

impl Session {
    /// Whether Rust's formatter script is loaded in the session's LLDB.
    fn lookup_loaded(&mut self) -> bool {
        let id = self.client.command(LOOKUP_LOADED, None);
        match self.ok(id) {
            Response::Evaluate { result, .. } => match result.trim() {
                "True" => true,
                "False" => false,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }
}

/// An attach that names no folder for Rust's formatters (a workspace
/// without a Rust file) gets them when the program is Rust's: LLDB is asked
/// for a Rust compile unit once it has attached.
#[test]
fn an_attach_to_a_rust_program_gets_the_formatters_unasked() {
    let Some(adapter) = adapter() else { return };
    if weep_dap::rust_init_commands().is_empty() {
        eprintln!("skipped: no Rust formatters in this toolchain");
        return;
    }
    let Some((_dir, source, program)) = build_rust_from(RUST_SPIN_SOURCE) else {
        return;
    };
    let Some((mut s, mut child, thread)) = attach_and_pause(&adapter, &program) else {
        return;
    };
    // The question's answer and the commands after it may still be on
    // their way when the stop arrives.
    let deadline = Instant::now() + TIMEOUT;
    while !s.lookup_loaded() {
        assert!(Instant::now() < deadline, "the formatters never loaded");
        std::thread::sleep(Duration::from_millis(50));
    }
    let frames = s.frames(thread);
    let frame = frames
        .iter()
        .find(|f| f.path.as_deref() == Some(source.as_path()))
        .unwrap_or_else(|| panic!("no frame in the probe: {frames:#?}"));
    let locals = s.locals(frame.id);
    eprintln!("attached rust locals: {locals:#?}");
    let greeting = locals
        .iter()
        .find(|v| v.name == "greeting")
        .expect("greeting");
    assert!(greeting.value.contains("hello"), "{greeting:?}");
    let numbers = locals
        .iter()
        .find(|v| v.name == "numbers")
        .expect("numbers");
    assert!(numbers.value.contains("size=3"), "{numbers:?}");
    s.client.stop();
    s.terminated();
    let _ = child.0.kill();
    let _ = child.0.wait();
}

/// The same attach to a program without a Rust unit loads nothing of Rust.
#[test]
fn an_attach_to_a_c_program_loads_no_rust_formatters() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, _source, program)) = build_c_from(C_SPIN_SOURCE) else {
        return;
    };
    let Some((mut s, mut child, _thread)) = attach_and_pause(&adapter, &program) else {
        return;
    };
    // LLDB answers in order and the question went out before the pause.
    // The first answer here comes after the question's, so by the second
    // whatever the client sent on reading that one has run too.
    assert!(!s.lookup_loaded());
    assert!(!s.lookup_loaded());
    s.client.stop();
    s.terminated();
    let _ = child.0.kill();
    let _ = child.0.wait();
}

/// lldb-dap lays a launch's `env` over its own variable by variable: a
/// `PATH` named there is the program's whole `PATH`, the other variables
/// stay. On Windows the client counts on it to hand the program WEEP's own
/// `PATH` when lldb-dap's was extended.
#[test]
fn a_launchs_path_replaces_the_adapters_for_the_program() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, _source, program)) = build_c_from(C_ENV_SOURCE) else {
        return;
    };
    // A variable the adapter inherits from this process and no launch names.
    let Some(inherited) = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .find(|name| name != "PATH" && name.chars().all(|c| c.is_ascii_alphanumeric()))
    else {
        eprintln!("skipped: no variable to inherit");
        return;
    };
    let mut start = launch(&program, &[&inherited], false);
    if let Start::Launch(l) = &mut start {
        l.env = vec![("PATH".into(), "/weep/own/path".into())];
    }
    let mut s = Session::start(&adapter, start, Vec::new());
    let text = s.wait("the program's output", |e| match e {
        Event::Output { text, .. } if text.contains("path=[") => Some(text.clone()),
        _ => None,
    });
    assert!(text.contains("path=[/weep/own/path] kept=1"), "{text:?}");
    s.wait("exited", |e| matches!(e, Event::Exited(_)).then_some(()));
    s.terminated();
}

#[test]
fn rust_breakpoint_and_formatted_values() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust() else {
        return;
    };
    let mut s = Session::start(&adapter, launch(&program, &[], true), Vec::new());
    // Set after the start, before `initialized`: queued into the configuration.
    let id = s.client.set_breakpoints(&source, &[line(RUST_PRINT_LINE)]);
    match s.ok(id) {
        Response::SetBreakpoints { path, breakpoints } => {
            assert_eq!(path, source);
            assert_eq!(breakpoints.len(), 1);
        }
        other => panic!("{other:?}"),
    }
    let (reason, thread) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let frame = s.top_frame(thread);
    eprintln!("rust frame: {frame:?}");
    assert!(frame.name.contains("main"), "{frame:?}");
    assert_eq!(frame.path.as_deref(), Some(source.as_path()));
    assert_eq!(frame.line, RUST_PRINT_LINE);
    let locals = s.locals(frame.id);
    eprintln!("rust locals: {locals:#?}");
    let answer = locals.iter().find(|v| v.name == "answer").expect("answer");
    assert_eq!(answer.value, "42");
    let greeting = locals
        .iter()
        .find(|v| v.name == "greeting")
        .expect("greeting");
    if weep_dap::rust_init_commands().is_empty() {
        eprintln!(
            "no Rust formatters in this toolchain: greeting = {}",
            greeting.value
        );
    } else {
        assert!(greeting.value.contains("hello"), "{greeting:?}");
    }
    let id = s
        .client
        .evaluate("answer", Some(frame.id), EvalContext::Watch);
    match s.ok(id) {
        Response::Evaluate { result, .. } => assert_eq!(result, "42"),
        other => panic!("{other:?}"),
    }
    // The console's context answers as LLDB's `expression` prints.
    let id = s
        .client
        .evaluate("answer", Some(frame.id), EvalContext::Repl);
    match s.ok(id) {
        Response::Evaluate { result, .. } => assert!(result.contains("= 42"), "{result}"),
        other => panic!("{other:?}"),
    }
    // `println!` puts code at two places on its line (breakpoint 1.1 and
    // 1.2): cleared, so the program runs to its end.
    let id = s.client.set_breakpoints(&source, &[]);
    match s.ok(id) {
        Response::SetBreakpoints { breakpoints, .. } => assert!(breakpoints.is_empty()),
        other => panic!("{other:?}"),
    }
    let id = s.client.resume(thread);
    s.ok(id);
    s.wait("the program's output", |e| match e {
        Event::Output {
            category: OutputCategory::Stdout,
            text,
        } if text.contains("hello 42 3") => Some(()),
        _ => None,
    });
    let code = s.wait("exited", |e| match e {
        Event::Exited(code) => Some(*code),
        _ => None,
    });
    assert_eq!(code, 0);
    s.terminated();
    s.print_log("rust");
}

#[test]
fn rust_expressions_through_lldb() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_EVAL_SOURCE) else {
        return;
    };
    let formatters = !weep_dap::rust_init_commands().is_empty();
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(RUST_EVAL_LINE)])],
    );
    let (reason, thread) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let frame = s.top_frame(thread);
    assert_eq!(frame.line, RUST_EVAL_LINE);
    let mut eval = |expression: &str, context: EvalContext| {
        let id = s.client.evaluate(expression, Some(frame.id), context);
        let result = s.response(id).map(|r| match r {
            Response::Evaluate {
                result,
                type_name,
                variables_reference,
            } => (result, type_name, variables_reference),
            other => panic!("{other:?}"),
        });
        eprintln!("{expression} ({context:?}): {result:?}");
        result
    };
    use EvalContext::{Hover, Repl, Watch};

    // LLDB's evaluator (Objective C++) does arithmetic; hover, a variable
    // path only, is retried as a watch.
    assert_eq!(eval("total * 2", Watch).unwrap().0, "28");
    assert_eq!(eval("total * 2", Hover).unwrap().0, "28");
    assert!(eval("total * 2", Repl).unwrap().0.ends_with("= 28"));
    for context in [Watch, Hover] {
        let (value, type_name, _) = eval("total", context).unwrap();
        assert_eq!((value.as_str(), type_name.as_deref()), ("14", Some("int")));
        assert_eq!(eval("points[0].x", context).unwrap().0, "1");
        // `.` through a reference: hover's path refuses it, the tree has it.
        assert_eq!(eval("first.x", context).unwrap().0, "1");
        // A tuple field: the evaluator would answer 0 (a float `.0`).
        let (value, type_name, _) = eval("pair.0", context).unwrap();
        assert_eq!((value.as_str(), type_name.as_deref()), ("7", Some("int")));
        let (value, _, children) = eval("maybe.0", context).unwrap();
        assert!(children > 0, "maybe.0 = {value}");
        let (value, _, children) = eval("&points[0]", context).unwrap();
        assert!(value.starts_with("0x"), "{value}");
        assert!(children > 0);
        if formatters {
            assert_eq!(eval("label", context).unwrap().0, "\"points\"");
            assert!(value.ends_with("{x:1, y:2}"), "{value}");
        }
    }
    assert_eq!(eval("pair.0", Repl).unwrap().0, "(int) pair.0 = 7");

    // Failures are LLDB's one error line, the fallback warning dropped.
    let one_line = |e: &str| !e.contains('\n') && !e.contains("Falling back") && !e.is_empty();
    for context in [Watch, Hover, Repl] {
        let e = eval("points.len()", context).unwrap_err();
        assert!(one_line(&e), "{e}");
        let e = eval("nope * 2", context).unwrap_err();
        assert_eq!(e, "use of undeclared identifier 'nope'");
        let e = eval("maybe.x", context).unwrap_err();
        assert!(one_line(&e) && e.contains('x'), "{e}");
        let e = eval("pair.5", context).unwrap_err();
        assert!(one_line(&e), "{e}");
    }

    // lldb-dap's evaluateName of a Vec's element ("[0]->[0]") is dropped.
    let locals = s.locals(frame.id);
    let points = locals.iter().find(|v| v.name == "points").expect("points");
    assert_eq!(points.evaluate_name.as_deref(), Some("points"));
    let id = s.client.variables(points.variables_reference);
    if let Response::Variables { variables, .. } = s.ok(id) {
        assert!(
            variables.iter().all(|v| v.evaluate_name.is_none()),
            "{variables:?}"
        );
    }
    s.client.stop();
    s.terminated();
}

/// The Debugger Console's "commands" mode: a line is an LLDB command (even
/// one lldb-dap's `auto` mode would evaluate as an expression), its output
/// the answer; a mistyped command answers LLDB's error as output.
#[test]
fn console_commands_through_lldb() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_EVAL_SOURCE) else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(RUST_EVAL_LINE)])],
    );
    let (reason, thread) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let frame = s.top_frame(thread);
    let mut command = |line: &str| {
        let id = s.client.command(line, Some(frame.id));
        let answer = s.response(id).map(|r| match r {
            Response::Evaluate {
                result, type_name, ..
            } => (result, type_name),
            other => panic!("{other:?}"),
        });
        eprintln!("{line}: {answer:?}");
        answer
    };
    let (out, type_name) = command("frame variable total").unwrap();
    assert_eq!(out.trim_end(), "(int) total = 14");
    assert_eq!(type_name, None);
    let (out, _) = command("p total * 2").unwrap();
    assert!(out.trim_end().ends_with("28"), "{out}");
    // In `auto` mode this would be the expression `total`.
    let (out, _) = command("total").unwrap();
    assert!(out.contains("not a valid command"), "{out}");
    let (out, _) = command("bt 1").unwrap();
    assert!(out.contains("frame #0"), "{out}");
    s.client.stop();
    s.terminated();
}

#[test]
fn a_launch_that_fails_says_why_and_ends() {
    let Some(adapter) = adapter() else { return };
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-such-program");
    let mut s = Session::start(&adapter, launch(&missing, &[], false), Vec::new());
    let early = s.client.threads();
    let message = s.wait("an error", |e| match e {
        Event::Error(m) if m.starts_with("launch:") => Some(m.clone()),
        _ => None,
    });
    eprintln!("failed launch: {message}");
    s.terminated();
    assert!(s.response(early).is_err());
}

#[cfg(unix)]
#[test]
fn kill_ends_the_session_at_once() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, _source, program)) = build_c() else {
        return;
    };
    let mut s = Session::start(&adapter, launch(&program, &["loop"], false), Vec::new());
    s.wait("running", |e| matches!(e, Event::Running).then_some(()));
    let pid = s.client.adapter_pid();
    s.client.kill();
    s.terminated();
    assert!(s.client.is_over());
    // The adapter is gone (`kill -0` fails on a reaped pid).
    let alive = Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|st| st.success());
    assert!(!alive, "the adapter {pid} still runs");
}

/// WEEP's Rust panic breakpoint: a function breakpoint on `rust_panic` set
/// before the configuration is done, with the adapter's exception filters
/// (an unknown one left out). With LLDB the client makes it a regex
/// breakpoint, which binds `__rustc::rust_panic` (Rust 1.9x, v0 mangled,
/// no debug info in nixpkgs' std) where lldb-dap's lookup by name does
/// not; the stop names the breakpoint it hit, and the frames below it
/// reach the panicking function, with its file.
#[test]
fn a_panic_stops_on_the_rust_panic_breakpoint() {
    let Some(adapter) = adapter() else { return };
    let Some((dir, source, program)) = build_rust_from(RUST_PANIC_SOURCE) else {
        return;
    };
    let mut s = Session::start(&adapter, launch(&program, &[], true), Vec::new());
    let function = s.client.set_function_breakpoints(&[FunctionBreakpoint {
        name: "rust_panic".into(),
        condition: None,
    }]);
    let exceptions = s
        .client
        .set_exception_breakpoints(&["cpp_throw".into(), "no_such_filter".into()]);
    let filters = s.wait("the exception filters", |e| match e {
        Event::ExceptionFilters(f) => Some(f.clone()),
        _ => None,
    });
    eprintln!("exception filters: {filters:?}");
    assert!(filters
        .iter()
        .any(|f| f.filter == "cpp_throw" && !f.label.is_empty()));
    let ids = match s.ok(function) {
        Response::SetFunctionBreakpoints(bps) => {
            assert_eq!(bps.len(), 1);
            assert!(bps[0].verified, "{bps:?}");
            bps.iter().filter_map(|b| b.id).collect::<Vec<_>>()
        }
        other => panic!("{other:?}"),
    };
    assert!(matches!(
        s.ok(exceptions),
        Response::SetExceptionBreakpoints(_)
    ));
    let (reason, hit, thread) = s.wait("the panic's stop", |e| match e {
        Event::Stopped {
            reason,
            hit_breakpoint_ids,
            thread_id: Some(t),
            ..
        } => Some((reason.clone(), hit_breakpoint_ids.clone(), *t)),
        _ => None,
    });
    assert_eq!(reason, "breakpoint");
    assert!(hit.iter().any(|h| ids.contains(h)), "{hit:?} of {ids:?}");
    let frames = s.frames(thread);
    assert!(frames[0].name.contains("rust_panic"), "{:?}", frames[0]);
    let boom = frames
        .iter()
        .find(|f| f.path.as_deref() == Some(source.as_path()))
        .expect("the panicking function's frame");
    assert!(boom.name.contains("boom"), "{boom:?}");
    assert_eq!(boom.line, PANIC_LINE);
    // The library's frames: none under the probe's folder; std's own,
    // without debug info here (nixpkgs' rustc), have no file at all.
    let root = dir.path().canonicalize().unwrap();
    let library = frames
        .iter()
        .filter(|f| !f.path.as_ref().is_some_and(|p| p.starts_with(&root)))
        .count();
    assert!(library > frames.len() / 2, "{frames:#?}");
    assert!(frames.iter().any(|f| f.path.is_none()), "{frames:#?}");
    // The breakpoint is LLDB's regex one, named for `breakpoint list`.
    assert_eq!(s.client.panic_breakpoint_id(), ids.first().copied());
    let id = s.client.command("breakpoint list weep_rust_panic", None);
    match s.ok(id) {
        Response::Evaluate { result, .. } => {
            assert!(result.contains("rust_panic"), "{result}");
            assert!(result.contains("hit count = 1"), "{result}");
        }
        other => panic!("{other:?}"),
    }
    // lldb-dap answers exceptionInfo for any stop.
    let id = s.client.exception_info(thread);
    match s.response(id) {
        Ok(Response::ExceptionInfo(info)) => eprintln!("exception info: {info:?}"),
        other => panic!("{other:?}"),
    }
    // The panic's message reached stderr before the stop's report.
    let text: String = s
        .log
        .iter()
        .filter_map(|e| match e {
            Event::Output { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    eprintln!("panic output: {text:?}");
    s.client.stop();
    s.terminated();
}

/// `debug/drop-frame` through LLDB: `frame select` and `thread return` pop
/// the selected frame and those above it; the caller is then the top frame,
/// stopped at its call. lldb-dap has no `restartFrame`.
#[test]
fn drop_frame_returns_to_the_caller() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_PANIC_SOURCE) else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(PANIC_RETURN_LINE)])],
    );
    let (reason, thread) = s.stopped();
    assert_eq!(reason, "breakpoint");
    assert!(!s.client.supports("supportsRestartFrame"));
    assert!(s.client.can_drop_frame());
    // depth(0) .. depth(3), main.
    let before = s.frames(thread);
    assert_eq!(s.value("k", before[0].id), "0");
    assert_eq!(before[1].line, PANIC_RECURSE_LINE);
    // Drop depth(0), depth(1) and depth(2): depth(3) is on top.
    let id = s.client.drop_frame(2, before[2].id);
    assert_eq!(s.ok(id), Response::Ack);
    let after = s.frames(thread);
    assert_eq!(after.len(), before.len() - 3, "{after:#?}");
    assert_eq!(after[0].line, PANIC_RECURSE_LINE);
    assert_eq!(s.value("k", after[0].id), "3");
    // The top frame alone: main, at its call of depth.
    let id = s.client.drop_frame(0, after[0].id);
    assert_eq!(s.ok(id), Response::Ack);
    let top = s.top_frame(thread);
    assert!(top.name.contains("main"), "{top:?}");
    assert_eq!(top.line, PANIC_MAIN_CALL_LINE);
    // The debuggee goes on from there (the breakpoint cleared).
    let id = s.client.set_breakpoints(&source, &[]);
    s.ok(id);
    let id = s.client.resume(thread);
    s.ok(id);
    s.wait("exited", |e| matches!(e, Event::Exited(_)).then_some(()));
    s.terminated();
}

/// An ad-hoc signed copy of an Apple-signed lldb-dap (macOS): the
/// `runInTerminal` launcher is lldb-dap itself, waiting for the adapter to
/// attach before it starts the debuggee, and macOS refuses an attach to
/// Xcode's binary ("Not allowed to attach to process"). The copy finds
/// LLDB.framework through `DYLD_FRAMEWORK_PATH`.
#[cfg(target_os = "macos")]
fn attachable_launcher(program: &str, dir: &Path) -> Option<(PathBuf, Vec<(String, String)>)> {
    let program = Path::new(program).canonicalize().ok()?;
    let developer = program.ancestors().find(|p| p.ends_with("Developer"))?;
    let frameworks = developer.parent()?.join("SharedFrameworks");
    let copy = dir.join("lldb-dap-launcher");
    std::fs::copy(&program, &copy).ok()?;
    let signed = Command::new("codesign")
        .args(["-s", "-", "-f"])
        .arg(&copy)
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    signed.then(|| {
        (
            copy,
            vec![(
                "DYLD_FRAMEWORK_PATH".into(),
                frameworks.display().to_string(),
            )],
        )
    })
}

/// `runInTerminal`: with `run_in_terminal` set lldb-dap asks the client to
/// start its launcher (`lldb-dap --comm-file … --launch-target <program>
/// <args>`) in a terminal; the test starts it itself (no terminal) and
/// answers with its pid; the adapter attaches to it and the breakpoint is
/// hit as with a plain launch.
#[test]
fn run_in_terminal_is_asked_of_the_client() {
    let Some(adapter) = adapter() else { return };
    let Some((dir, source, program)) = build_rust_from(RUST_PANIC_SOURCE) else {
        return;
    };
    let mut start = launch(&program, &["one two"], true);
    if let Start::Launch(l) = &mut start {
        l.run_in_terminal = true;
    }
    let mut s = Session::start(
        &adapter,
        start,
        vec![(source.clone(), vec![line(PANIC_RETURN_LINE)])],
    );
    let request = s.wait("the runInTerminal request", |e| match e {
        Event::RunInTerminal(r) => Some(r.clone()),
        _ => None,
    });
    eprintln!("runInTerminal: {request:#?}");
    assert_eq!(request.kind, "integrated");
    assert_eq!(request.cwd, program.parent().unwrap());
    let target = request
        .args
        .iter()
        .position(|a| a == "--launch-target")
        .expect("the launcher's --launch-target");
    assert_eq!(Path::new(&request.args[target + 1]), program.as_path());
    assert_eq!(request.args[target + 2], "one two");
    assert!(request
        .env
        .iter()
        .any(|(k, v)| k == "WEEP_DAP_TEST" && v.as_deref() == Some("1")));

    #[cfg(target_os = "macos")]
    let (launcher, extra_env) = attachable_launcher(&request.args[0], dir.path())
        .unwrap_or_else(|| (PathBuf::from(&request.args[0]), Vec::new()));
    #[cfg(not(target_os = "macos"))]
    let (launcher, extra_env): (PathBuf, Vec<(String, String)>) =
        (PathBuf::from(&request.args[0]), Vec::new());
    // The build's folder stays until the end; only macOS reads it.
    #[cfg(not(target_os = "macos"))]
    let _ = &dir;
    let mut cmd = Command::new(&launcher);
    cmd.args(&request.args[1..])
        .current_dir(&request.cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    for (k, v) in &request.env {
        match v {
            Some(v) => cmd.env(k, v),
            None => cmd.env_remove(k),
        };
    }
    cmd.envs(extra_env);
    let mut child = Reaped(cmd.spawn().expect("the launcher starts"));
    s.client.answer_run_in_terminal(request.id, Ok(child.id()));

    let outcome = s.wait("a stop or a failed launch", |e| match e {
        Event::Stopped {
            thread_id: Some(t), ..
        } => Some(Ok(*t)),
        Event::Error(m) if m.starts_with("launch:") => Some(Err(m.clone())),
        _ => None,
    });
    match outcome {
        Ok(thread) => {
            let frame = s.top_frame(thread);
            assert_eq!(frame.line, PANIC_RETURN_LINE);
            assert_eq!(frame.path.as_deref(), Some(source.as_path()));
            s.client.stop();
            s.terminated();
        }
        Err(e) => {
            // The adapter took the answer and tried the attach.
            assert!(e.contains("attach"), "{e}");
            eprintln!("skipped the debuggee: {e}");
            s.terminated();
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// 0-based lines of `RUST_M9_SOURCE`: the loop that writes `counter`,
/// `v.push(1)`, the `RefCell` borrow, the call of `helper`, `stop_here`'s
/// call (every thread alive) and `helper`'s body.
const M9_LOOP_LINE: usize = 8;
const M9_PUSH_LINE: usize = 5;
const M9_BORROW_LINE: usize = 12;
const M9_HELPER_CALL_LINE: usize = 13;
const M9_STOP_LINE: usize = 22;
const M9_HELPER_LINE: usize = 38;

/// The M9 fixture: a counter to watch, std calls to step over (`Vec::push`,
/// `String::from`, `RefCell::borrow_mut`, whose `Cell::replace` is
/// inlined), a call of the user's own `helper`, and three worker threads
/// waiting while `main` stops (two in `worker`, one a call deeper). `main`
/// sleeps a moment after the barrier, on the barrier's own line so the
/// line constants hold: a worker still on its way out of `Barrier::wait`
/// would be a third stack beside the two asleep.
const RUST_M9_SOURCE: &str = r#"use std::cell::RefCell;
use std::sync::{Arc, Barrier};

fn main() {
    let mut v: Vec<i32> = Vec::new();
    v.push(1);
    let s = String::from("x");
    let mut counter = 0u64;
    for i in 1..4 {
        counter += i;
    }
    let cell = RefCell::new(0);
    *cell.borrow_mut() += 1;
    helper(&mut v);
    println!("{} {} {} {}", v.len(), s, counter, cell.borrow());
    let barrier = Arc::new(Barrier::new(4));
    let mut handles = Vec::new();
    for n in 0..3 {
        let b = barrier.clone();
        handles.push(std::thread::spawn(move || worker(n, b)));
    }
    barrier.wait(); std::thread::sleep(std::time::Duration::from_millis(150));
    stop_here(counter);
    for h in handles {
        h.join().unwrap();
    }
}

fn worker(n: u64, b: Arc<Barrier>) {
    if n == 0 {
        inner(b);
    } else {
        b.wait();
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
}

fn helper(v: &mut Vec<i32>) {
    v.push(2);
}

fn inner(b: Arc<Barrier>) {
    b.wait();
    std::thread::sleep(std::time::Duration::from_millis(400));
}

#[inline(never)]
fn stop_here(c: u64) -> u64 {
    c + 1
}
"#;

impl Session {
    fn variable(&mut self, frame: i64, name: &str) -> (i64, weep_dap::Variable) {
        let id = self.client.scopes(frame);
        let scopes = match self.ok(id) {
            Response::Scopes { scopes, .. } => scopes,
            other => panic!("{other:?}"),
        };
        let locals = scopes
            .iter()
            .find(|s| s.name.to_lowercase().contains("local"))
            .expect("Locals")
            .variables_reference;
        let id = self.client.variables(locals);
        let found = match self.ok(id) {
            Response::Variables { variables, .. } => variables.into_iter().find(|v| v.name == name),
            other => panic!("{other:?}"),
        };
        (
            locals,
            found.unwrap_or_else(|| panic!("{name} in the locals")),
        )
    }

    /// Steps in, returns the new top frame.
    fn step_in(&mut self, thread: i64) -> weep_dap::StackFrame {
        let id = self.client.step_into(thread);
        self.ok(id);
        let (reason, _) = self.stopped();
        assert_eq!(reason, "step");
        self.top_frame(thread)
    }
}

/// Memory at a variable: its reference from the variables answer, the
/// bytes read, a write seen by the next evaluation, an unmapped page read
/// as unreadable bytes; the Registers scope.
#[test]
fn memory_at_a_variable() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_M9_SOURCE) else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(M9_BORROW_LINE)])],
    );
    let (_, thread) = s.stopped();
    let frame = s.top_frame(thread);
    let (locals, counter) = s.variable(frame.id, "counter");
    assert_eq!(counter.value, "6");
    let reference = s
        .client
        .memory_reference(locals, "counter")
        .expect("counter's memory reference")
        .to_string();
    assert!(reference.starts_with("0x"), "{reference}");
    let id = s.client.read_memory(&reference, 0, 8);
    let Response::ReadMemory(memory) = s.ok(id) else {
        panic!()
    };
    assert_eq!(
        weep_dap::memory::reference(memory.address).to_lowercase(),
        reference.to_lowercase()
    );
    assert_eq!(memory.data, 6u64.to_le_bytes());
    assert_eq!(memory.unreadable, 0);
    // One byte before and after, through the offset.
    let id = s.client.read_memory(&reference, -1, 10);
    let Response::ReadMemory(around) = s.ok(id) else {
        panic!()
    };
    assert_eq!(around.address, memory.address - 1);
    assert_eq!(&around.data[1..9], &memory.data[..]);

    let id = s.client.write_memory(&reference, 0, &41u64.to_le_bytes());
    assert_eq!(
        s.ok(id),
        Response::WriteMemory {
            bytes_written: Some(8)
        }
    );
    assert_eq!(s.value("counter", frame.id), "41");

    let id = s.client.read_memory("0x0", 0, 16);
    let Response::ReadMemory(null) = s.ok(id) else {
        panic!()
    };
    assert!(null.data.is_empty());
    assert_eq!(null.unreadable, 16);

    // lldb-dap's registers: a scope of register sets.
    let id = s.client.scopes(frame.id);
    let Response::Scopes { scopes, .. } = s.ok(id) else {
        panic!()
    };
    let registers = scopes.iter().find(|s| s.is_registers()).expect("Registers");
    let id = s.client.variables(registers.variables_reference);
    let Response::Variables { variables, .. } = s.ok(id) else {
        panic!()
    };
    eprintln!(
        "register sets: {:?}",
        variables.iter().map(|v| &v.name).collect::<Vec<_>>()
    );
    assert!(variables.iter().any(|v| v.name.contains("General Purpose")));
    s.client.stop();
    s.terminated();
}

/// Disassembly around the frame's instruction pointer, each instruction
/// with its source line; a step by one instruction stays on the line and
/// moves the pointer.
#[test]
fn disassembly_around_the_frame() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_M9_SOURCE) else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(M9_HELPER_CALL_LINE)])],
    );
    let (_, thread) = s.stopped();
    let frame = s.top_frame(thread);
    assert!(s.client.supports("supportsDisassembleRequest"));
    let ip = s
        .client
        .instruction_pointer(frame.id)
        .expect("the frame's instruction pointer")
        .to_string();
    let pc = weep_dap::memory::parse_address(&ip).unwrap();
    let id = s.client.disassemble_frame(frame.id, 4, 12);
    let Response::Disassemble(instructions) = s.ok(id) else {
        panic!()
    };
    for i in &instructions {
        eprintln!(
            "{:#x} {:?}{} {}",
            i.address,
            i.line,
            if i.line_start { "*" } else { " " },
            i.text
        );
    }
    assert_eq!(instructions.len(), 12);
    assert_eq!(instructions[4].address, pc);
    assert!(instructions.windows(2).all(|w| w[0].address < w[1].address));
    let at = &instructions[4];
    assert_eq!(at.path.as_deref(), Some(source.as_path()));
    assert_eq!(at.line, Some(M9_HELPER_CALL_LINE));
    assert!(at.line_start);
    assert!(instructions.iter().all(|i| !i.text.is_empty()));
    // x86 `call`; arm64 `bl` or `blr`.
    assert!(instructions.iter().any(|i| {
        let op = i.text.split_whitespace().next().unwrap_or("");
        matches!(op, "bl" | "blr") || op.starts_with("call")
    }));

    // An instruction step: same line, next instruction.
    let id = s.client.step_over_instruction(thread);
    s.ok(id);
    let (reason, _) = s.stopped();
    assert_eq!(reason, "step");
    let after = s.top_frame(thread);
    assert_eq!(after.line, M9_HELPER_CALL_LINE);
    let next = s.client.instruction_pointer(after.id).unwrap().to_string();
    assert_eq!(
        weep_dap::memory::parse_address(&next),
        Some(instructions[5].address)
    );
    // A frame never listed has no pointer: an error at once.
    let id = s.client.disassemble_frame(-5, 0, 4);
    assert!(s.response(id).is_err());
    s.client.stop();
    s.terminated();
}

/// A watchpoint on a local: `dataBreakpointInfo`, then a write breakpoint
/// stops after each write, with the reason "data breakpoint".
#[test]
fn a_data_breakpoint_stops_on_a_write() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_M9_SOURCE) else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(M9_LOOP_LINE)])],
    );
    let (_, thread) = s.stopped();
    let frame = s.top_frame(thread);
    assert!(s.client.supports_data_breakpoints());
    let (locals, _) = s.variable(frame.id, "counter");
    let id = s.client.data_breakpoint_info(locals, "counter");
    let Response::DataBreakpointInfo(info) = s.ok(id) else {
        panic!()
    };
    eprintln!("data breakpoint info: {info:?}");
    let data_id = info.data_id.clone().expect("counter can be watched");
    assert!(info.access_types.contains(&DataAccess::Write));
    assert!(info.description.contains("counter"));
    // The same through an expression: its address, its pointee's size.
    let id = s.client.data_breakpoint_info_at("&counter", Some(frame.id));
    let Response::DataBreakpointInfo(by_expression) = s.ok(id) else {
        panic!()
    };
    assert_eq!(by_expression.data_id.as_deref(), Some(data_id.as_str()));

    let id = s.client.set_data_breakpoints(&[DataBreakpoint {
        data_id,
        access_type: Some(DataAccess::Write),
        condition: None,
        hit_condition: None,
    }]);
    let Response::SetDataBreakpoints(bps) = s.ok(id) else {
        panic!()
    };
    assert_eq!(bps.len(), 1);
    assert!(bps[0].verified, "{bps:?}");
    // The line breakpoint out of the way: the watchpoint alone stops.
    let id = s.client.set_breakpoints(&source, &[]);
    s.ok(id);
    let mut seen = Vec::new();
    for _ in 0..2 {
        let id = s.client.resume(thread);
        s.ok(id);
        let (reason, t) = s.stopped();
        assert_eq!(reason, "data breakpoint");
        let frame = s.top_frame(t);
        assert_eq!(frame.path.as_deref(), Some(source.as_path()));
        seen.push(s.value("counter", frame.id));
    }
    assert_eq!(seen, vec!["1", "3"]);
    // Cleared: the program runs to its end.
    let id = s.client.set_data_breakpoints(&[]);
    assert_eq!(s.ok(id), Response::SetDataBreakpoints(Vec::new()));
    let id = s.client.resume(thread);
    s.ok(id);
    let code = s.wait("exited", |e| match e {
        Event::Exited(code) => Some(*code),
        _ => None,
    });
    assert_eq!(code, 0);
    s.terminated();
}

/// Every thread's stack in one answer, merged into parallel stacks. The
/// first stop's answer has every thread (the client took lldb-dap's
/// one-time baseline of `threads` itself).
#[test]
fn all_stacks_merge_into_parallel_stacks() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_M9_SOURCE) else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(M9_STOP_LINE)])],
    );
    let (_, thread) = s.stopped();
    let id = s.client.all_stacks();
    let Response::AllStacks(stacks) = s.ok(id) else {
        panic!()
    };
    for st in &stacks {
        eprintln!(
            "{} {}: {:?}",
            st.thread.id,
            st.thread.name,
            st.frames
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(stacks.len(), 4, "{stacks:#?}");
    assert_eq!(stacks[0].thread.id, thread);
    assert!(stacks.iter().all(|st| !st.frames.is_empty()));
    // The frames' instruction pointers are known for disassembly.
    assert!(s
        .client
        .instruction_pointer(stacks[1].frames[0].id)
        .is_some());

    let forest = weep_dap::parallel_stacks(&stacks);
    // main's own stack and the workers' (started by `clone`).
    assert_eq!(forest.len(), 2, "{forest:#?}");
    let main = forest.iter().find(|g| g.threads == vec![thread]).unwrap();
    assert!(main.frames.last().unwrap().name.contains("main"));
    let workers = forest.iter().find(|g| g.threads.len() == 3).unwrap();
    let last = workers.frames.last().unwrap();
    assert!(last.name.contains("worker"), "{workers:#?}");
    assert_eq!(last.path.as_deref(), Some(source.as_path()));
    // One worker went on into `inner`, two straight into `sleep`.
    assert_eq!(workers.children.len(), 2, "{workers:#?}");
    let sizes: Vec<usize> = workers.children.iter().map(|c| c.threads.len()).collect();
    assert!(sizes.contains(&1) && sizes.contains(&2), "{sizes:?}");
    let deeper = workers
        .children
        .iter()
        .find(|c| c.threads.len() == 1)
        .unwrap();
    assert!(deeper.frames[0].name.contains("inner"), "{deeper:#?}");
    s.client.stop();
    s.terminated();
}

/// The step filter: with std's crates filtered, steps into `Vec::push`,
/// `String::from` and `RefCell::borrow_mut` (its `Cell::replace`
/// inlined) stay in `main`, a step into the user's `helper` enters it;
/// cleared, a step into `Vec::push` enters alloc's code.
#[test]
fn the_step_filter_keeps_steps_out_of_std() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_M9_SOURCE) else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(M9_PUSH_LINE)])],
    );
    let regex = weep_dap::step_avoid_regex(weep_dap::STD_CRATES).unwrap();
    // Made before the configuration: it goes out with it.
    let filter = s.client.set_step_filter(Some(&regex));
    assert_eq!(s.ok(filter), Response::Ack);
    let (_, thread) = s.stopped();
    let id = s.client.command(
        "settings show target.process.thread.step-avoid-regexp",
        None,
    );
    match s.ok(id) {
        Response::Evaluate { result, .. } => assert!(result.contains(&regex), "{result}"),
        other => panic!("{other:?}"),
    }
    // push, String::from, the counter's lines, the loop, the RefCell ...
    let mut lines = Vec::new();
    loop {
        let frame = s.step_in(thread);
        assert!(frame.name.contains("main"), "stepped into {frame:?}");
        lines.push(frame.line);
        if frame.line == M9_HELPER_CALL_LINE {
            break;
        }
        assert!(lines.len() < 20, "{lines:?}");
    }
    assert!(lines.contains(&M9_BORROW_LINE), "{lines:?}");
    // ... and the user's own function is entered.
    let frame = s.step_in(thread);
    assert!(frame.name.contains("helper"), "{frame:?}");
    assert_eq!(frame.line, M9_HELPER_LINE);

    // Cleared (LLDB's own `^std::`): `Vec::push` is entered.
    let id = s.client.set_step_filter(None);
    assert_eq!(s.ok(id), Response::Ack);
    let frame = s.step_in(thread);
    assert!(frame.name.contains("push"), "{frame:?}");
    s.client.stop();
    s.terminated();
}

/// The panic breakpoint switched during a session: cleared, the LLDB
/// breakpoint goes; set again, a new one binds.
#[test]
fn the_panic_breakpoint_switches_during_a_session() {
    let Some(adapter) = adapter() else { return };
    let Some((_dir, source, program)) = build_rust_from(RUST_PANIC_SOURCE) else {
        return;
    };
    let mut s = Session::start(
        &adapter,
        launch(&program, &[], true),
        vec![(source.clone(), vec![line(PANIC_RETURN_LINE)])],
    );
    let panic = FunctionBreakpoint {
        name: weep_dap::RUST_PANIC.into(),
        condition: None,
    };
    let other = FunctionBreakpoint {
        name: "no_such_function_anywhere".into(),
        condition: None,
    };
    let id = s
        .client
        .set_function_breakpoints(&[other.clone(), panic.clone()]);
    let Response::SetFunctionBreakpoints(first) = s.ok(id) else {
        panic!()
    };
    // In the order sent: the adapter's (pending), then the panic's.
    assert_eq!(first.len(), 2);
    assert!(!first[0].verified);
    assert!(first[1].verified, "{first:?}");
    assert_eq!(first[1].id, s.client.panic_breakpoint_id());
    let (_, thread) = s.stopped();
    let list = |s: &mut Session| {
        let id = s.client.command("breakpoint list weep_rust_panic", None);
        match s.ok(id) {
            Response::Evaluate { result, .. } => result,
            other => panic!("{other:?}"),
        }
    };
    assert!(list(&mut s).contains("rust_panic"));

    let id = s.client.set_function_breakpoints(&[]);
    assert_eq!(s.ok(id), Response::SetFunctionBreakpoints(Vec::new()));
    assert_eq!(s.client.panic_breakpoint_id(), None);
    assert!(!list(&mut s).contains("regex"));

    let id = s.client.set_function_breakpoints(&[panic]);
    let Response::SetFunctionBreakpoints(again) = s.ok(id) else {
        panic!()
    };
    assert!(again[0].verified);
    assert_ne!(again[0].id, first[1].id);
    let id = s.client.set_breakpoints(&source, &[]);
    s.ok(id);
    let id = s.client.resume(thread);
    s.ok(id);
    let hit = s.wait("the panic's stop", |e| match e {
        Event::Stopped {
            hit_breakpoint_ids, ..
        } => Some(hit_breakpoint_ids.clone()),
        _ => None,
    });
    assert_eq!(hit, vec![again[0].id.unwrap()]);
    s.client.stop();
    s.terminated();
}

/// `lldb-server` beside lldb-dap (or on `PATH`).
fn lldb_server(adapter: &AdapterCommand) -> Option<PathBuf> {
    let beside = adapter
        .program
        .canonicalize()
        .ok()?
        .parent()?
        .join("lldb-server");
    if beside.is_file() {
        return Some(beside);
    }
    weep_dap::find_on_path("lldb-server")
}

/// A process the test started, killed and reaped when the test ends, a
/// failed assertion included.
struct Reaped(std::process::Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl std::ops::Deref for Reaped {
    type Target = std::process::Child;
    fn deref(&self) -> &std::process::Child {
        &self.0
    }
}

impl std::ops::DerefMut for Reaped {
    fn deref_mut(&mut self) -> &mut std::process::Child {
        &mut self.0
    }
}

/// Kills what a test started outside the session when it ends, a failed
/// assertion included: the gdb-remote server and the process it debugs
/// (left stopped by a detach).
struct Reaper {
    server: std::process::Child,
    pids: Vec<u32>,
}

impl Drop for Reaper {
    fn drop(&mut self) {
        for pid in &self.pids {
            let _ = Command::new("kill")
                .args(["-9", &pid.to_string()])
                .stderr(std::process::Stdio::null())
                .status();
        }
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

/// Remote debugging: lldb-server starts the C fixture under a gdb-remote
/// server on a local port; the session attaches there (lldb-dap reports
/// the attach's SIGSTOP as a stop, over by the time it is read), stops at
/// a line breakpoint in `main` with its file and variables, and runs the
/// program to its end.
#[cfg(target_os = "linux")]
#[test]
fn attach_to_a_gdb_remote_server() {
    let Some(adapter) = adapter() else { return };
    let Some(server) = lldb_server(&adapter) else {
        eprintln!("skipped: no lldb-server");
        return;
    };
    let Some((_dir, source, program)) = build_c() else {
        return;
    };
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let server = Command::new(server)
        .arg("gdbserver")
        .arg(format!("127.0.0.1:{port}"))
        .arg(&program)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut reaper = Reaper {
        server,
        pids: Vec::new(),
    };
    std::thread::sleep(Duration::from_millis(500));
    let mut s = Session::start(
        &adapter,
        Start::Remote {
            program: Some(program.clone()),
            host: "127.0.0.1".into(),
            port,
            rust_formatters: None,
        },
        vec![(source.clone(), vec![line(C_CALL_LINE)])],
    );
    assert!(s.client.is_attach());
    let outcome = s.wait("running or an error", |e| match e {
        Event::Running => Some(Ok(())),
        Event::Error(m) if m.starts_with("attach:") => Some(Err(m.clone())),
        _ => None,
    });
    if let Err(e) = outcome {
        panic!("the remote attach failed: {e}");
    }
    let id = s.client.command("process status", None);
    if let Response::Evaluate { result, .. } = s.ok(id) {
        let pid = result
            .split_whitespace()
            .skip_while(|w| *w != "Process")
            .nth(1)
            .and_then(|p| p.parse::<u32>().ok());
        eprintln!("remote process: {result:?}");
        reaper.pids.extend(pid);
    }
    // Run until the line breakpoint in main, through whatever stops come
    // first; then on to the end.
    let mut stops = Vec::new();
    let mut at_main = false;
    while stops.len() < 10 {
        let stop = s.wait("a stop or the exit", |e| match e {
            Event::Stopped {
                reason,
                thread_id,
                description,
                ..
            } => Some(Some((reason.clone(), *thread_id, description.clone()))),
            Event::Exited(_) => Some(None),
            _ => None,
        });
        let Some((reason, thread, description)) = stop else {
            break;
        };
        stops.push((reason.clone(), description));
        // The attach's own stop is over by the time it is read (the
        // configuration resumed the program): its stack is empty.
        let Some(thread) = thread.filter(|t| *t > 0) else {
            continue;
        };
        let id = s.client.stack_trace(thread);
        let Ok(Response::StackTrace { frames, .. }) = s.response(id) else {
            continue;
        };
        if frames.is_empty() {
            continue;
        }
        if !at_main && frames.first().is_some_and(|f| f.name.contains("main")) {
            at_main = true;
            assert_eq!(frames[0].line, C_CALL_LINE);
            assert_eq!(frames[0].path.as_deref(), Some(source.as_path()));
            assert_eq!(s.value("x", frames[0].id), "41");
            let id = s.client.set_breakpoints(&source, &[]);
            s.ok(id);
        }
        let id = s.client.resume(thread);
        s.ok(id);
    }
    eprintln!("remote stops: {stops:?}");
    assert!(at_main, "{stops:?}");
    s.client.stop();
    s.terminated();
}
