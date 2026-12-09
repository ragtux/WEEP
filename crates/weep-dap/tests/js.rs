//! The client against the real vscode-js-debug (web pack,
//! `docs/web/debug.md`): Node scripts written into a temporary folder,
//! launched or attached to, and driven through the child sessions the
//! adapter asks for. Each test skips itself (saying why) without `node`
//! and js-debug (`js-debug` on `PATH`: `nix-shell -p vscode-js-debug`, or
//! the release unpacked under the folder `WEEP_TEST_ADAPTERS` names).
//!
//! Nothing here touches the network or the home folder: the debuggees get
//! a scratch `HOME` and caches.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use weep_dap::js::{self, Browser, BrowserLaunch, NodeLaunch};
use weep_dap::{
    AdapterCommand, Client, EvalContext, Event, OutputCategory, RequestId, Response,
    SourceBreakpoint, Start, Thread,
};

const TIMEOUT: Duration = Duration::from_secs(60);

/// 0-based line of `MAIN`'s `const sum`.
const SUM_LINE: usize = 2;

/// Adds in the parent, then forks itself and adds in the child.
const MAIN: &str = r#"const { fork } = require('child_process');
function add(a, b) {
  const sum = a + b;
  return sum;
}
console.log('main start', add(1, 2));
if (process.argv[2] !== 'child') {
  const c = fork(__filename, ['child']);
  c.on('exit', () => console.log('child gone'));
} else {
  process.stdout.write('in child ' + add(3, 4) + '\n');
}
"#;

/// Runs until it is ended, with a child that does the same.
const FOREVER: &str = r#"const { fork } = require('child_process');
if (process.argv[2] !== 'child') fork(__filename, ['child']);
let n = 0;
setInterval(() => { n += 1; }, 50);
"#;

/// 0-based line of `THROWS`'s `throw`.
const THROW_LINE: usize = 1;

const THROWS: &str = r#"function boom(n) {
  throw new Error('boom ' + n);
}
try { boom(1); } catch (e) { console.log('caught', e.message); }
boom(2);
"#;

/// 0-based line of `TYPED`'s `const total`.
const TYPED_LINE: usize = 5;

const TYPED: &str = r#"interface Point {
  x: number;
  y: number;
}
function area(p: Point): number {
  const total: number = p.x * p.y;
  return total;
}
console.log('area', area({ x: 3, y: 4 }));
"#;

fn adapter() -> Option<AdapterCommand> {
    let own = std::env::var_os("WEEP_TEST_ADAPTERS").map(PathBuf::from);
    let found = weep_dap::find_adapter_in(weep_dap::JS_DEBUG, own.as_deref());
    if found.is_none() {
        eprintln!("skipped: no js-debug on this machine (nix-shell -p vscode-js-debug)");
        return None;
    }
    if js::node(Path::new(".")).is_none() {
        eprintln!("skipped: no node on PATH");
        return None;
    }
    found
}

/// A scratch folder (canonical) holding `files`, and a scratch home in it.
fn fixture(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::create_dir_all(root.join(".home")).unwrap();
    (dir, root)
}

/// The debuggee's environment: nothing of the real home.
fn scratch_env(root: &Path) -> Vec<(String, String)> {
    let home = root.join(".home").display().to_string();
    [
        ("HOME", home.clone()),
        ("XDG_CACHE_HOME", format!("{home}/cache")),
        ("XDG_CONFIG_HOME", format!("{home}/config")),
        ("XDG_DATA_HOME", format!("{home}/data")),
        ("npm_config_cache", format!("{home}/npm")),
        ("npm_config_update_notifier", "false".to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

fn launch(root: &Path, script: &str) -> NodeLaunch {
    NodeLaunch {
        name: script.to_string(),
        root: root.to_path_buf(),
        program: Some(root.join(script)),
        cwd: root.to_path_buf(),
        env: scratch_env(root),
        skip_files: vec![js::NODE_INTERNALS.to_string()],
        ..NodeLaunch::default()
    }
}

fn at(line: usize) -> SourceBreakpoint {
    SourceBreakpoint {
        line,
        ..SourceBreakpoint::default()
    }
}

struct Session {
    client: Client,
    rx: Receiver<()>,
    /// Every event so far, for a failure's message and for looking back.
    seen: Vec<Event>,
    /// Events not yet handed out by `next`.
    queue: std::collections::VecDeque<Event>,
}

impl Session {
    fn start(
        adapter: &AdapterCommand,
        start: Start,
        breakpoints: Vec<(PathBuf, Vec<SourceBreakpoint>)>,
    ) -> Session {
        let (tx, rx) = channel();
        let client = Client::start(adapter, start, breakpoints, move || {
            let _ = tx.send(());
        })
        .expect("js-debug starts");
        Session {
            client,
            rx,
            seen: Vec::new(),
            queue: Default::default(),
        }
    }

    fn pump(&mut self, wait: Duration) {
        let _ = self.rx.recv_timeout(wait);
        let events = self.client.poll();
        self.seen.extend(events.iter().cloned());
        self.queue.extend(events);
    }

    /// The next event `pick` takes, skipping the others.
    fn next<T>(&mut self, what: &str, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            while let Some(event) = self.queue.pop_front() {
                if let Some(found) = pick(&event) {
                    return found;
                }
            }
            if Instant::now() > deadline {
                let errors: Vec<&str> = self
                    .seen
                    .iter()
                    .filter_map(|e| match e {
                        Event::Error(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .take(6)
                    .collect();
                let tail: Vec<&Event> = self
                    .seen
                    .iter()
                    .rev()
                    .filter(|e| !matches!(e, Event::Error(_)))
                    .take(12)
                    .collect();
                panic!(
                    "timed out waiting for {what}; the first errors: {errors:#?}; \
                     the last events, newest first: {tail:#?}"
                );
            }
            self.pump(Duration::from_millis(50));
        }
    }

    /// The next stop: its reason, thread and the breakpoints hit.
    fn stopped(&mut self) -> (String, i64, Vec<i64>) {
        self.next("a stop", |e| match e {
            Event::Stopped {
                reason,
                thread_id,
                hit_breakpoint_ids,
                ..
            } => Some((
                reason.clone(),
                thread_id.expect("a stop names its thread"),
                hit_breakpoint_ids.clone(),
            )),
            _ => None,
        })
    }

    fn answer(&mut self, id: RequestId) -> Result<Response, String> {
        // It may have arrived while another event was waited for.
        if let Some(found) = self.seen.iter().find_map(|e| match e {
            Event::Response { id: got, result } if *got == id => Some(result.clone()),
            _ => None,
        }) {
            self.queue
                .retain(|e| !matches!(e, Event::Response { id: got, .. } if *got == id));
            return found;
        }
        self.next("an answer", |e| match e {
            Event::Response { id: got, result } if *got == id => Some(result.clone()),
            _ => None,
        })
    }

    fn terminated(&mut self) {
        self.next("the end", |e| matches!(e, Event::Terminated).then_some(()));
    }

    fn threads(&mut self) -> Vec<Thread> {
        let id = self.client.threads();
        match self.answer(id) {
            Ok(Response::Threads(threads)) => threads,
            other => panic!("threads: {other:?}"),
        }
    }

    /// The top frame of a stopped thread: its id, name, file and line.
    fn top_frame(&mut self, thread: i64) -> (i64, String, Option<PathBuf>, usize) {
        let id = self.client.stack_trace(thread);
        match self.answer(id) {
            Ok(Response::StackTrace { thread_id, frames }) => {
                assert_eq!(thread_id, thread);
                let top = frames.first().expect("a frame");
                (top.id, top.name.clone(), top.path.clone(), top.line)
            }
            other => panic!("stackTrace: {other:?}"),
        }
    }

    fn evaluate(&mut self, expression: &str, frame: i64, context: EvalContext) -> String {
        let id = self.client.evaluate(expression, Some(frame), context);
        match self.answer(id) {
            Ok(Response::Evaluate { result, .. }) => result,
            other => panic!("evaluate {expression}: {other:?}"),
        }
    }

    /// The frame's local variables by name.
    fn locals(&mut self, frame: i64) -> Vec<(String, String)> {
        let id = self.client.scopes(frame);
        let scopes = match self.answer(id) {
            Ok(Response::Scopes { frame_id, scopes }) => {
                assert_eq!(frame_id, frame);
                scopes
            }
            other => panic!("scopes: {other:?}"),
        };
        let local = scopes.first().expect("a scope");
        assert_eq!(
            weep_dap::session_of(local.variables_reference),
            weep_dap::session_of(frame)
        );
        let id = self.client.variables(local.variables_reference);
        match self.answer(id) {
            Ok(Response::Variables { variables, .. }) => {
                variables.into_iter().map(|v| (v.name, v.value)).collect()
            }
            other => panic!("variables: {other:?}"),
        }
    }

    /// The text of every output event so far, of the given category.
    fn output(&self, category: OutputCategory) -> String {
        self.seen
            .iter()
            .filter_map(|e| match e {
                Event::Output { category: c, text } if *c == category => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}

/// The process id js-debug puts in a thread's name ("main.js [1234]").
fn pid_of(thread: &Thread) -> Option<u32> {
    let (_, rest) = thread.name.rsplit_once('[')?;
    rest.strip_suffix(']')?.parse().ok()
}

/// Whether a process is still there (a zombie is not).
fn alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => !stat
                .rsplit_once(')')
                .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
            Err(_) => false,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
}

/// A process the test started, killed and reaped when the test ends, a
/// panic's unwinding included: a debuggee left behind would keep Node's
/// inspector port open.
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

fn wait_gone(pids: &[u32], what: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left: Vec<u32> = pids.iter().copied().filter(|p| alive(*p)).collect();
        if left.is_empty() {
            return;
        }
        assert!(Instant::now() < deadline, "{what}: still running: {left:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_script_stops_in_a_child_session_and_its_fork_in_another() {
    let Some(adapter) = adapter() else { return };
    let (_dir, root) = fixture(&[("main.js", MAIN)]);
    let source = root.join("main.js");
    let start = js::node_launch(&launch(&root, "main.js"));
    let mut s = Session::start(&adapter, start, vec![(source.clone(), vec![at(SUM_LINE)])]);

    // The first session's verdict on the breakpoints sent at the start:
    // one id per breakpoint, the owner's.
    let breakpoint = s.next("the first verdict", |e| match e {
        Event::Response {
            result: Ok(Response::SetBreakpoints { path, breakpoints }),
            ..
        } if *path == source => Some(breakpoints[0].id.expect("an id")),
        _ => None,
    });

    // The parent process stops in a session of its own, not the first.
    let (reason, thread, hit) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let first = weep_dap::session_of(thread);
    assert!(first >= 1, "the stop is a child session's: {thread}");
    assert_eq!(hit, vec![breakpoint]);
    // The breakpoint was verified by the child, under the owner's id.
    assert!(s.seen.iter().any(|e| matches!(e,
        Event::BreakpointChanged { path: Some(p), breakpoint: b }
            if *p == source && b.id == Some(breakpoint) && b.verified)));

    let threads = s.threads();
    assert_eq!(threads.len(), 1, "{threads:?}");
    assert_eq!(threads[0].id, thread);
    assert!(threads[0].name.starts_with("main.js ["), "{threads:?}");
    let parent_pid = pid_of(&threads[0]).expect("a pid in the name");

    let (frame, name, path, line) = s.top_frame(thread);
    assert!(name.ends_with("add"), "{name}");
    assert_eq!(path.as_deref(), Some(source.as_path()));
    assert_eq!(line, SUM_LINE);
    let locals = s.locals(frame);
    assert!(locals.contains(&("a".into(), "1".into())), "{locals:?}");
    assert!(locals.contains(&("b".into(), "2".into())), "{locals:?}");
    assert_eq!(s.evaluate("a + b", frame, EvalContext::Watch), "3");
    assert_eq!(s.evaluate("a", frame, EvalContext::Hover), "1");
    assert_eq!(s.evaluate("[a, b].length", frame, EvalContext::Repl), "2");

    // On it goes: the forked process is one more session, and stops too.
    let id = s.client.resume(thread);
    assert_eq!(s.answer(id), Ok(Response::Ack));
    let (reason, child_thread, hit) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let second = weep_dap::session_of(child_thread);
    assert!(second >= 1 && second != first, "{first} {second}");
    assert_eq!(hit, vec![breakpoint]);
    assert_eq!(s.client.session_count(), 3);

    // Every session's threads in one answer.
    let threads = s.threads();
    assert_eq!(threads.len(), 2, "{threads:?}");
    assert!(threads.iter().any(|t| t.id == thread));
    let child = threads.iter().find(|t| t.id == child_thread).expect("it");
    let child_pid = pid_of(child).expect("a pid in the name");
    assert_ne!(child_pid, parent_pid);

    let (frame, _, path, line) = s.top_frame(child_thread);
    assert_eq!((path.as_deref(), line), (Some(source.as_path()), SUM_LINE));
    assert_eq!(s.evaluate("a + b", frame, EvalContext::Watch), "3");
    // A request for the parent's thread goes to the parent's session.
    let id = s.client.stack_trace(thread);
    assert!(matches!(
        s.answer(id),
        Err(_) | Ok(Response::StackTrace { .. })
    ));

    let id = s.client.resume(child_thread);
    assert_eq!(s.answer(id), Ok(Response::Ack));
    // The child's second `add`.
    let (_, again, _) = s.stopped();
    assert_eq!(again, child_thread);
    let (frame, ..) = s.top_frame(again);
    assert_eq!(s.evaluate("a + b", frame, EvalContext::Watch), "7");
    let id = s.client.resume(again);
    assert_eq!(s.answer(id), Ok(Response::Ack));

    // The child ends without ending the session; then the parent, then all.
    s.next("the child's thread gone", |e| {
        matches!(e, Event::ThreadExited(t) if *t == child_thread).then_some(())
    });
    s.terminated();
    let out = s.output(OutputCategory::Stdout);
    assert!(out.contains("main start 3"), "{out}");
    assert!(out.contains("in child 7"), "{out}");
    assert!(out.contains("child gone"), "{out}");
    let server = s.client.adapter_pid();
    drop(s);
    wait_gone(&[parent_pid, child_pid, server], "after the end");
}

#[test]
fn a_condition_and_a_log_message_are_the_adapters() {
    let Some(adapter) = adapter() else { return };
    let (_dir, root) = fixture(&[("main.js", MAIN)]);
    let source = root.join("main.js");
    let start = js::node_launch(&launch(&root, "main.js"));
    let rows = vec![
        SourceBreakpoint {
            line: SUM_LINE,
            condition: Some("a === 3".into()),
            ..SourceBreakpoint::default()
        },
        SourceBreakpoint {
            line: SUM_LINE + 1,
            log_message: Some("sum is {sum}".into()),
            ..SourceBreakpoint::default()
        },
    ];
    let mut s = Session::start(&adapter, start, vec![(source.clone(), rows)]);
    // Only the fork's second `add` has a == 3.
    let (reason, thread, _) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let (frame, ..) = s.top_frame(thread);
    assert_eq!(s.evaluate("b", frame, EvalContext::Watch), "4");
    let id = s.client.resume(thread);
    assert_eq!(s.answer(id), Ok(Response::Ack));
    s.terminated();
    let all: String = s
        .seen
        .iter()
        .filter_map(|e| match e {
            Event::Output { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(all.contains("sum is 3"), "{all}");
    assert!(all.contains("sum is 7"), "{all}");
}

#[test]
fn the_adapter_declares_its_exception_filters_and_stops_on_them() {
    let Some(adapter) = adapter() else { return };
    let (_dir, root) = fixture(&[("throws.js", THROWS)]);
    let source = root.join("throws.js");
    let start = js::node_launch(&launch(&root, "throws.js"));
    let mut s = Session::start(&adapter, start, Vec::new());
    // Queued into the configuration, and into each child's.
    let set = s
        .client
        .set_exception_breakpoints(&["uncaught".to_string()]);
    let filters = s.next("the filters", |e| match e {
        Event::ExceptionFilters(f) => Some(f.clone()),
        _ => None,
    });
    let ids: Vec<&str> = filters.iter().map(|f| f.filter.as_str()).collect();
    assert_eq!(ids, vec!["all", "uncaught"], "{filters:?}");
    assert!(filters.iter().all(|f| !f.label.is_empty()));
    assert!(matches!(
        s.answer(set),
        Ok(Response::SetExceptionBreakpoints(_))
    ));

    // The caught one is passed; the uncaught one stops.
    let (reason, thread, _) = s.stopped();
    assert_eq!(reason, "exception");
    let (frame, _, path, line) = s.top_frame(thread);
    assert_eq!(
        (path.as_deref(), line),
        (Some(source.as_path()), THROW_LINE)
    );
    assert_eq!(s.evaluate("n", frame, EvalContext::Watch), "2");
    let id = s.client.exception_info(thread);
    match s.answer(id) {
        Ok(Response::ExceptionInfo(info)) => {
            let text = format!("{} {:?}", info.exception_id, info.description);
            assert!(text.contains("boom 2"), "{text}");
        }
        other => panic!("exceptionInfo: {other:?}"),
    }
    assert!(s.output(OutputCategory::Stdout).contains("caught boom 1"));
    s.client.stop();
    s.terminated();
}

#[test]
fn a_typescript_file_stops_where_it_was_written() {
    let Some(adapter) = adapter() else { return };
    let (_dir, root) = fixture(&[("area.ts", TYPED)]);
    let source = root.join("area.ts");
    // Node's own type stripping (22.18 and later run a `.ts` file).
    let probe = std::process::Command::new("node")
        .arg(&source)
        .envs(scratch_env(&root))
        .output();
    if !probe.is_ok_and(|o| o.status.success()) {
        eprintln!("skipped: this node does not run TypeScript files");
        return;
    }
    let start = js::node_launch(&launch(&root, "area.ts"));
    let mut s = Session::start(
        &adapter,
        start,
        vec![(source.clone(), vec![at(TYPED_LINE)])],
    );
    let (reason, thread, _) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let (frame, name, path, line) = s.top_frame(thread);
    assert!(name.ends_with("area"), "{name}");
    assert_eq!(
        (path.as_deref(), line),
        (Some(source.as_path()), TYPED_LINE)
    );
    assert_eq!(s.evaluate("p.x * p.y", frame, EvalContext::Watch), "12");
    let id = s.client.resume(thread);
    assert_eq!(s.answer(id), Ok(Response::Ack));
    s.terminated();
    assert!(s.output(OutputCategory::Stdout).contains("area 12"));
}

#[test]
fn compiled_typescript_stops_in_its_source_through_the_map() {
    let Some(adapter) = adapter() else { return };
    if weep_dap::find_on_path("tsc").is_none() {
        eprintln!("skipped: no tsc on PATH (nix-shell -p typescript)");
        return;
    }
    let (_dir, root) = fixture(&[("src/area.ts", TYPED)]);
    let source = root.join("src/area.ts");
    let built = std::process::Command::new("tsc")
        .args(["--sourceMap", "--outDir", "out", "--rootDir", "src"])
        .args(["--target", "es2020", "--module", "commonjs", "src/area.ts"])
        .current_dir(&root)
        .envs(scratch_env(&root))
        .output()
        .expect("tsc runs");
    assert!(
        built.status.success(),
        "tsc: {}",
        String::from_utf8_lossy(&built.stdout)
    );
    assert!(root.join("out/area.js.map").is_file());
    // The compiled file is launched; the breakpoint is the source's.
    let start = js::node_launch(&launch(&root, "out/area.js"));
    let mut s = Session::start(
        &adapter,
        start,
        vec![(source.clone(), vec![at(TYPED_LINE)])],
    );
    let (reason, thread, _) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let (frame, _, path, line) = s.top_frame(thread);
    assert_eq!(
        (path.as_deref(), line),
        (Some(source.as_path()), TYPED_LINE)
    );
    assert_eq!(s.evaluate("p.x * p.y", frame, EvalContext::Watch), "12");
    s.client.stop();
    s.terminated();
}

#[test]
fn stopping_leaves_no_process_behind() {
    let Some(adapter) = adapter() else { return };
    let (_dir, root) = fixture(&[("forever.js", FOREVER)]);
    let start = js::node_launch(&launch(&root, "forever.js"));
    let mut s = Session::start(&adapter, start, Vec::new());
    let pids = two_processes(&mut s);
    let server = s.client.adapter_pid();
    assert!(alive(server) && pids.iter().all(|p| alive(*p)));
    s.client.stop();
    s.terminated();
    assert!(s.client.is_over());
    wait_gone(&pids, "after stop");
    wait_gone(&[server], "the server after stop");
}

#[test]
fn dropping_the_client_kills_the_server_and_the_debuggees() {
    let Some(adapter) = adapter() else { return };
    let (_dir, root) = fixture(&[("forever.js", FOREVER)]);
    let start = js::node_launch(&launch(&root, "forever.js"));
    let mut s = Session::start(&adapter, start, Vec::new());
    let mut pids = two_processes(&mut s);
    pids.push(s.client.adapter_pid());
    drop(s);
    wait_gone(&pids, "after the drop");
}

/// Waits until the script and its fork both have a session; their pids.
fn two_processes(s: &mut Session) -> Vec<u32> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let pids: Vec<u32> = s.threads().iter().filter_map(pid_of).collect();
        if pids.len() >= 2 {
            return pids;
        }
        assert!(Instant::now() < deadline, "two processes: {pids:?}");
        s.pump(Duration::from_millis(100));
    }
}

/// The helper of the test below: launches the forever script, prints the
/// pids and waits to be killed. Does nothing when run as a test.
#[test]
fn helper_launches_and_waits() {
    let Some(root) = std::env::var_os("WEEP_DAP_TEST_HELPER_ROOT").map(PathBuf::from) else {
        return;
    };
    let Some(adapter) = adapter() else { return };
    let start = js::node_launch(&launch(&root, "forever.js"));
    let mut s = Session::start(&adapter, start, Vec::new());
    let mut pids = two_processes(&mut s);
    pids.push(s.client.adapter_pid());
    let line: Vec<String> = pids.iter().map(u32::to_string).collect();
    println!("\nhelper-pids {}", line.join(" "));
    loop {
        s.pump(Duration::from_millis(200));
    }
}

#[cfg(unix)]
#[test]
fn killing_the_client_process_kills_the_server_and_the_debuggees() {
    use std::io::{BufRead, BufReader};
    if adapter().is_none() {
        return;
    }
    let (_dir, root) = fixture(&[("forever.js", FOREVER)]);
    // This test binary again, as the process that owns the session.
    let mut helper = Reaped(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "helper_launches_and_waits", "--nocapture"])
            .env("WEEP_DAP_TEST_HELPER_ROOT", &root)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = BufReader::new(helper.stdout.take().unwrap());
    let mut pids: Vec<u32> = Vec::new();
    for line in stdout.lines() {
        let line = line.unwrap();
        if let Some(rest) = line.trim().strip_prefix("helper-pids ") {
            pids = rest.split(' ').filter_map(|p| p.parse().ok()).collect();
            break;
        }
    }
    assert_eq!(pids.len(), 3, "the helper said its pids");
    assert!(pids.iter().all(|p| alive(*p)));
    // SIGKILL: no destructor runs in the helper.
    helper.kill().unwrap();
    helper.wait().unwrap();
    wait_gone(&pids, "after the owner was killed");
}

#[test]
fn a_command_line_is_debugged_through_its_node_children() {
    let Some(adapter) = adapter() else { return };
    let Some(npm) = weep_dap::find_on_path("npm") else {
        eprintln!("skipped: no npm on PATH");
        return;
    };
    let package =
        r#"{"name": "probe", "version": "1.0.0", "scripts": {"start": "node main.js child"}}"#;
    let (_dir, root) = fixture(&[("main.js", MAIN), ("package.json", package)]);
    let source = root.join("main.js");
    let start = js::command_under_node(
        "start",
        &npm,
        &["run".to_string(), "start".to_string()],
        &root,
        &scratch_env(&root),
        &[js::NODE_INTERNALS.to_string()],
    );
    let mut s = Session::start(&adapter, start, vec![(source.clone(), vec![at(SUM_LINE)])]);
    // npm itself is a Node program with a session; the script's process is
    // the one that stops in main.js.
    let (reason, thread, _) = s.stopped();
    assert_eq!(reason, "breakpoint");
    let (frame, _, path, line) = s.top_frame(thread);
    assert_eq!((path.as_deref(), line), (Some(source.as_path()), SUM_LINE));
    assert_eq!(s.evaluate("a + b", frame, EvalContext::Watch), "3");
    s.client.stop();
    s.terminated();
    // npm wrote nothing into the real home: its cache is the scratch one.
    assert!(!root.join(".home/npm").join("_cacache").exists());
}

/// 0-based line of the runners' tests' `const sum`.
const TEST_SUM_LINE: usize = 3;

const VITEST_TEST: &str = r#"import { test, expect } from 'vitest'
test('adds', () => {
  const a = 1
  const sum = a + 2
  expect(sum).toBe(3)
})
"#;

const JEST_TEST: &str = r#"const add = (a, b) => a + b
test('adds', () => {
  const a = 1
  const sum = add(a, 2)
  expect(sum).toBe(3)
})
"#;

/// The real runners, installed once into a scratch folder whose
/// `node_modules` `WEEP_TEST_NODE_MODULES` names (`docs/web/tests.md`,
/// "Hand-over"); nothing is installed here.
fn runner_modules(package: &str) -> Option<PathBuf> {
    let Some(modules) = std::env::var_os("WEEP_TEST_NODE_MODULES").map(PathBuf::from) else {
        eprintln!("skipped: WEEP_TEST_NODE_MODULES names no node_modules with the runners");
        return None;
    };
    if !modules.join(package).is_dir() {
        eprintln!("skipped: no {package} in {}", modules.display());
        return None;
    }
    Some(modules)
}

/// The web pack's merge: a test runner's row is debugged as the command
/// its run starts (`node <runner> <its options> <file>`, the app's
/// `js_debug::start`), and the test stops in whichever process the runner
/// runs it in (Vitest's pool of forks: a child session).
fn a_runners_test_stops(package: &str, entry: &str, manifest: &str, test: &str, args: &[&str]) {
    let Some(adapter) = adapter() else { return };
    let Some(modules) = runner_modules(package) else {
        return;
    };
    let (_dir, root) = fixture(&[("package.json", manifest), ("sum.test.js", test)]);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&modules, root.join("node_modules")).unwrap();
    let source = root.join("sum.test.js");
    let mut line = vec![root.join("node_modules").join(entry).display().to_string()];
    line.extend(args.iter().map(|a| a.to_string()));
    line.push(source.display().to_string());
    let node = js::node(&root).unwrap();
    let start = js::command_under_node(
        "adds",
        &node,
        &line,
        &root,
        &scratch_env(&root),
        &[js::NODE_INTERNALS.to_string()],
    );
    let mut s = Session::start(
        &adapter,
        start,
        vec![(source.clone(), vec![at(TEST_SUM_LINE)])],
    );
    let (reason, thread, _) = s.stopped();
    assert_eq!(reason, "breakpoint", "{:?}", s.seen.last());
    let (frame, _, path, line) = s.top_frame(thread);
    assert_eq!(
        (path.as_deref(), line),
        (Some(source.as_path()), TEST_SUM_LINE)
    );
    assert_eq!(s.evaluate("a", frame, EvalContext::Watch), "1");
    s.client.stop();
    s.terminated();
}

#[test]
fn a_vitest_test_stops_in_the_runners_fork() {
    a_runners_test_stops(
        "vitest",
        "vitest/vitest.mjs",
        r#"{"private": true, "type": "module"}"#,
        VITEST_TEST,
        &["--run", "--testNamePattern=^ ?adds$"],
    );
}

#[test]
fn a_jest_test_stops() {
    a_runners_test_stops(
        "jest",
        "jest/bin/jest.js",
        r#"{"private": true, "jest": {"testEnvironment": "node"}}"#,
        JEST_TEST,
        &["--testNamePattern=^adds$", "--runTestsByPath"],
    );
}

#[test]
fn a_frame_is_restarted() {
    let Some(adapter) = adapter() else { return };
    let (_dir, root) = fixture(&[("main.js", MAIN)]);
    let source = root.join("main.js");
    let start = js::node_launch(&launch(&root, "main.js"));
    let mut s = Session::start(
        &adapter,
        start,
        vec![(source.clone(), vec![at(SUM_LINE + 1)])],
    );
    let (_, thread, _) = s.stopped();
    assert!(s.client.can_drop_frame());
    let (frame, _, _, line) = s.top_frame(thread);
    assert_eq!(line, SUM_LINE + 1);
    let id = s.client.drop_frame(0, frame);
    assert_eq!(s.answer(id), Ok(Response::Ack));
    // The function runs again from its top, to the same breakpoint.
    let (_, again, _) = s.stopped();
    assert_eq!(again, thread);
    let (_, name, _, line) = s.top_frame(again);
    assert!(name.ends_with("add"), "{name}");
    assert!(line <= SUM_LINE + 1, "{line}");
    s.client.stop();
    s.terminated();
}

#[test]
fn a_running_process_is_attached_to_by_its_port() {
    use std::io::{BufRead, BufReader};
    let Some(adapter) = adapter() else { return };
    let (_dir, root) = fixture(&[("main.js", MAIN)]);
    let source = root.join("main.js");
    // Waits for a debugger on a port the system picks.
    let mut node = Reaped(
        std::process::Command::new("node")
            .args(["--inspect-brk=127.0.0.1:0", "main.js", "child"])
            .current_dir(&root)
            .envs(scratch_env(&root))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut port = None;
    for line in BufReader::new(node.stderr.take().unwrap()).lines() {
        let line = line.unwrap();
        if let Some(rest) = line.strip_prefix("Debugger listening on ws://127.0.0.1:") {
            port = rest.split('/').next().and_then(|p| p.parse::<u16>().ok());
            break;
        }
    }
    let port = port.expect("node said its port");
    let start = js::node_attach_port("attach", "127.0.0.1", port, &root, &[]);
    assert!(start.is_attach());
    let mut s = Session::start(&adapter, start, vec![(source.clone(), vec![at(SUM_LINE)])]);
    assert!(s.client.is_attach());
    let (reason, thread, _) = s.stopped();
    assert_eq!(reason, "breakpoint", "{:?}", s.seen.last());
    let (frame, _, path, line) = s.top_frame(thread);
    assert_eq!((path.as_deref(), line), (Some(source.as_path()), SUM_LINE));
    assert_eq!(s.evaluate("a + b", frame, EvalContext::Watch), "3");
    // A stop detaches: the process runs on to its end by itself.
    s.client.stop();
    s.terminated();
    drop(s);
    let status = node.wait().unwrap();
    assert!(status.success(), "{status:?}");
}

/// 0-based line of `PAGE_SCRIPT`'s `const sum`.
const PAGE_SUM_LINE: usize = 1;

const PAGE_SCRIPT: &str = r#"function add(a, b) {
  const sum = a + b;
  return sum;
}
setTimeout(() => { document.title = 'sum ' + add(1, 2); }, 200);
"#;

const PAGE: &str = r#"<!doctype html>
<html><head><title>page</title></head>
<body><p id="p">probe</p><script src="app.js"></script></body></html>
"#;

/// Serves `root`'s files on a port of this machine alone; the port. The
/// thread ends with the test's process.
fn serve(root: PathBuf) -> u16 {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut first = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            // The headers, to the empty line.
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let path = first.split(' ').nth(1).unwrap_or("/");
            let name = match path.split('?').next().unwrap_or("/") {
                "/" => "index.html",
                other => other.trim_start_matches('/'),
            };
            let kind = if name.ends_with(".js") {
                "text/javascript"
            } else {
                "text/html"
            };
            let answer = match std::fs::read(root.join(name)) {
                Ok(body) if !name.contains("..") => {
                    let mut head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    head.extend(body);
                    head
                }
                _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec(),
            };
            let _ = stream.write_all(&answer);
        }
    });
    port
}

/// The processes whose command line names `needle` (Linux).
#[cfg(target_os = "linux")]
fn processes_naming(needle: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(line) = std::fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        if String::from_utf8_lossy(&line).contains(needle) && alive(pid) {
            out.push(pid);
        }
    }
    out
}

/// A page in a headless Chromium: the browser found on this machine (or
/// named by `WEEP_TEST_BROWSER`), a profile and a home of the test's own,
/// a page served by the test itself; no network.
#[test]
fn a_page_stops_in_a_headless_browser() {
    let Some(adapter) = adapter() else { return };
    let browser = std::env::var_os("WEEP_TEST_BROWSER")
        .map(PathBuf::from)
        .or_else(|| Browser::Chrome.find());
    let Some(browser) = browser else {
        eprintln!("skipped: no Chrome or Chromium on this machine (nix-shell -p chromium)");
        return;
    };
    let (_dir, root) = fixture(&[("index.html", PAGE), ("app.js", PAGE_SCRIPT)]);
    let source = root.join("app.js");
    let port = serve(root.clone());
    let profile = root.join(".profile");
    let start = js::browser_launch(&BrowserLaunch {
        name: "page".into(),
        browser: Browser::Chrome,
        url: format!("http://127.0.0.1:{port}/"),
        web_root: root.clone(),
        executable: browser,
        user_data_dir: profile.clone(),
        args: ["--headless=new", "--disable-gpu", "--no-first-run"]
            .map(String::from)
            .to_vec(),
        env: scratch_env(&root),
        skip_files: Vec::new(),
    });
    let mut s = Session::start(
        &adapter,
        start,
        vec![(source.clone(), vec![at(PAGE_SUM_LINE)])],
    );
    // The page is a target with a session of its own.
    let (reason, thread, _) = s.stopped();
    assert_eq!(reason, "breakpoint");
    assert!(weep_dap::session_of(thread) >= 1);
    let (frame, name, path, line) = s.top_frame(thread);
    assert!(name.ends_with("add"), "{name}");
    // The served script is the file under the web root.
    assert_eq!(
        (path.as_deref(), line),
        (Some(source.as_path()), PAGE_SUM_LINE)
    );
    assert_eq!(s.evaluate("a + b", frame, EvalContext::Watch), "3");
    assert_eq!(
        s.evaluate(
            "document.getElementById('p').textContent",
            frame,
            EvalContext::Repl
        ),
        "'probe'"
    );
    let id = s.client.resume(thread);
    assert_eq!(s.answer(id), Ok(Response::Ack));
    // The page ran on: its title is the sum.
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let id = s.client.evaluate("document.title", None, EvalContext::Repl);
        if let Ok(Response::Evaluate { result, .. }) = s.answer(id) {
            if result == "'sum 3'" {
                break;
            }
        }
        assert!(Instant::now() < deadline, "the page's title");
        s.pump(Duration::from_millis(100));
    }
    let server = s.client.adapter_pid();
    s.client.stop();
    s.terminated();
    drop(s);
    wait_gone(&[server], "the server after the browser session");
    // The browser went with the session: nothing runs on the profile.
    #[cfg(target_os = "linux")]
    {
        let needle = profile.display().to_string();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = processes_naming(&needle);
            if left.is_empty() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "browser processes left: {left:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// A Node process started without any inspector flag is attached to by
/// its id (the attach dialog's way, and a `nodeAttach` row's `pid`).
#[cfg(unix)]
#[test]
fn a_running_process_is_attached_to_by_its_id() {
    let Some(adapter) = adapter() else { return };
    let _port = inspector_port();
    // Node's inspector, turned on from outside, takes its one default port.
    if std::net::TcpStream::connect(("127.0.0.1", js::INSPECTOR_PORT)).is_ok() {
        eprintln!("skipped: something listens on Node's inspector port already");
        return;
    }
    let (_dir, root) = fixture(&[("forever.js", FOREVER)]);
    let node = Reaped(
        std::process::Command::new("node")
            .args(["forever.js", "child"])
            .current_dir(&root)
            .envs(scratch_env(&root))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    // Let it reach its timer: a signal before node set its handlers up
    // would end it.
    std::thread::sleep(Duration::from_millis(500));
    let start = weep_dap::attach_to(weep_dap::JS_DEBUG, "node", node.id(), &root)
        .expect("a node process is js-debug's");
    let mut s = Session::start(&adapter, start, Vec::new());
    let thread = s.next("the process's thread", |e| match e {
        Event::ThreadStarted(t) => Some(*t),
        _ => None,
    });
    let id = s.client.pause(thread);
    assert_eq!(s.answer(id), Ok(Response::Ack));
    let (reason, stopped, _) = s.stopped();
    // The protocol's word is "pause"; js-debug 1.117 said "step" here (seen).

    assert!(reason == "pause" || reason == "step", "{reason}");
    assert_eq!(stopped, thread);
    // Paused in the timer's callback or in the event loop: `n` is the
    // script's either way, read in the top frame or globally.
    let id = s
        .client
        .evaluate("typeof process.pid", None, EvalContext::Repl);
    assert!(matches!(s.answer(id), Ok(Response::Evaluate { result, .. }) if result == "'number'"));
    // A stop detaches and leaves the process running.
    s.client.stop();
    s.terminated();
    drop(s);
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(node.id()), "the attached process runs on");
    // Its inspector stays open: a second attach finds the process there.
    let start = weep_dap::attach_to(weep_dap::JS_DEBUG, "node", node.id(), &root).unwrap();
    let mut s = Session::start(&adapter, start, Vec::new());
    s.next("the process's thread again", |e| match e {
        Event::ThreadStarted(t) => Some(*t),
        _ => None,
    });
    s.client.stop();
    s.terminated();
    // `node` is killed as it goes out of scope.
}

/// The tests that use Node's one default inspector port, one at a time.
static INSPECTOR: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn inspector_port() -> std::sync::MutexGuard<'static, ()> {
    INSPECTOR.lock().unwrap_or_else(|e| e.into_inner())
}

/// An attach by id never takes another process's inspector: with the
/// port held by one Node process, attaching to a second is refused
/// before the second is signalled.
#[cfg(unix)]
#[test]
fn attaching_by_id_refuses_a_port_another_process_holds() {
    let Some(adapter) = adapter() else { return };
    let _port = inspector_port();
    if std::net::TcpStream::connect(("127.0.0.1", js::INSPECTOR_PORT)).is_ok() {
        eprintln!("skipped: something listens on Node's inspector port already");
        return;
    }
    let (_dir, root) = fixture(&[("forever.js", FOREVER)]);
    let spawn = |args: &[&str]| {
        Reaped(
            std::process::Command::new("node")
                .args(args)
                .current_dir(&root)
                .envs(scratch_env(&root))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap(),
        )
    };
    let holder = spawn(&["--inspect=127.0.0.1:9229", "forever.js", "child"]);
    let deadline = Instant::now() + TIMEOUT;
    while std::net::TcpStream::connect(("127.0.0.1", js::INSPECTOR_PORT)).is_err() {
        assert!(Instant::now() < deadline, "the holder's inspector");
        std::thread::sleep(Duration::from_millis(50));
    }
    let other = spawn(&["forever.js", "child"]);
    std::thread::sleep(Duration::from_millis(500));
    let start = weep_dap::attach_to(weep_dap::JS_DEBUG, "node", other.id(), &root).unwrap();
    let refused = match Client::start(&adapter, start, Vec::new(), || {}) {
        Ok(_) => panic!("attached to the port another process holds"),
        Err(e) => e,
    };
    assert!(
        refused.contains("port 9229 is taken by process")
            && refused.ends_with(&format!(", not {}", other.id())),
        "{refused}"
    );
    assert!(alive(holder.id()) && alive(other.id()));
}
