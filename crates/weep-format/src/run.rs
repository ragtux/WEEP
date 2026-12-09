//! A tool's command line run on unsaved text: the text on standard input,
//! the new text read from standard output, on a worker thread whose result
//! the owner takes through [`Running::poll`] once `wake` has run (the way
//! `weep_cargo::Job` answers). A timeout or [`Running::cancel`] (the text
//! changed meanwhile) kills the process.
//!
//! The roadmap's "on its CLI": a process a run, measured on this machine
//! (`docs/web/format.md`, "The CLI's start") rather than a long-lived
//! helper as WebStorm keeps.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use weep_lang::formatters::Cli;

use crate::Found;

/// What to run: a found tool, for one file's text.
#[derive(Clone, Debug)]
pub struct Request {
    pub program: PathBuf,
    /// `node`, for a script; `None` runs `program` itself.
    pub node: Option<PathBuf>,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Variables set over the inherited environment: the Node.js
    /// runtime's (its `bin` first on `PATH`), so a tool's own `node` and
    /// the scripts it starts are the workspace's.
    pub env: Vec<(OsString, OsString)>,
    pub text: String,
    pub timeout: Duration,
    /// The row's reading of the exit codes.
    pub text_exits: Vec<i32>,
    pub unconfigured_exit: Option<i32>,
    pub empty_is_unchanged: bool,
}

impl Request {
    /// The request for `cli` found at `found`, on `file`'s `text`; `range`
    /// limits it to char offsets of the text where the tool takes one.
    /// `None` when the tool is a script and no `node` was found.
    pub fn new(
        cli: &Cli,
        found: &Found,
        node: Option<PathBuf>,
        file: &std::path::Path,
        text: String,
        range: Option<std::ops::Range<usize>>,
        timeout: Duration,
    ) -> Option<Request> {
        if found.script && node.is_none() {
            return None;
        }
        let file = file.to_string_lossy();
        let mut args: Vec<String> = cli
            .args
            .iter()
            .map(|a| a.replace("{file}", &file))
            .collect();
        if let (Some((start, end)), Some(range)) = (cli.range, range) {
            args.push(start.into());
            args.push(utf16_offset(&text, range.start).to_string());
            args.push(end.into());
            args.push(utf16_offset(&text, range.end).to_string());
        }
        Some(Request {
            program: found.program.clone(),
            node: if found.script { node } else { None },
            args,
            cwd: found.cwd.clone(),
            env: Vec::new(),
            text,
            timeout,
            text_exits: cli.text_exits.to_vec(),
            unconfigured_exit: cli.unconfigured_exit,
            empty_is_unchanged: cli.empty_is_unchanged,
        })
    }
}

impl Request {
    /// The request run with `env` set (the Node.js runtime's).
    pub fn with_env(mut self, env: Vec<(OsString, OsString)>) -> Request {
        self.env = env;
        self
    }
}

/// A char offset of `text` in UTF-16 units, as JavaScript counts.
fn utf16_offset(text: &str, chars: usize) -> usize {
    text.chars().take(chars).map(char::len_utf16).sum()
}

/// What a run gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The tool's text (perhaps the same as before).
    Text(String),
    /// The tool left the file alone (an ignored file).
    Unchanged,
    Failed(Failure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    /// It could not be started.
    NotStarted,
    /// It said the file could not be handled: a syntax error, a bad
    /// configuration.
    Error,
    /// The project has not configured it.
    Unconfigured,
    TimedOut,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    /// The tool's own words, a few lines.
    pub message: String,
}

impl Failure {
    fn new(kind: FailureKind, message: impl Into<String>) -> Failure {
        Failure {
            kind,
            message: message.into(),
        }
    }
}

/// Stops a run from another thread.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// How long a tool's error may be in a message, in lines.
const MESSAGE_LINES: usize = 6;
/// How often the worker looks whether the process ended, was cancelled or
/// ran out of time (estimate).
const TICK: Duration = Duration::from_millis(5);

/// Runs `request` here and now.
pub fn run(request: &Request, cancel: &Cancel) -> Outcome {
    let (program, mut args) = match &request.node {
        Some(node) => (
            node.clone(),
            vec![request.program.to_string_lossy().to_string()],
        ),
        None => (request.program.clone(), Vec::new()),
    };
    args.extend(request.args.iter().cloned());
    let mut command = Command::new(&program);
    command
        .args(&args)
        .current_dir(&request.cwd)
        .envs(request.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Plain words in errors, whatever the user's terminal set.
        .env("NO_COLOR", "1")
        .env("FORCE_COLOR", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // A group of its own, so a kill reaches what the tool started too.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            return Outcome::Failed(Failure::new(
                FailureKind::NotStarted,
                format!("{}: {e}", program.display()),
            ))
        }
    };
    // Written and read on threads of their own: a tool that answers
    // before it has read everything must not stall the other pipe.
    let mut stdin = child.stdin.take();
    let text = request.text.clone();
    let writer = std::thread::spawn(move || {
        if let Some(stdin) = stdin.as_mut() {
            let _ = stdin.write_all(text.as_bytes());
        }
        drop(stdin);
    });
    // Each pipe's reader answers on a channel: a process the tool left
    // behind may hold a pipe open, and nothing here waits on it past the
    // deadline.
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut out);
            }
            let _ = tx.send(out);
        });
        rx
    };
    let stdout = read(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = read(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + request.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        if cancel.is_cancelled() || Instant::now() >= deadline {
            kill_tree(&mut child);
            let _ = child.wait();
            // The pipes' threads end when the last holder does; none is
            // waited for.
            return Outcome::Failed(if cancel.is_cancelled() {
                Failure::new(FailureKind::Cancelled, "")
            } else {
                timed_out(request)
            });
        }
        std::thread::sleep(TICK);
    };
    // The tool ended; what it started may still hold a pipe. Its output is
    // waited for until the deadline, then what is left is killed.
    let mut outputs = [&stdout, &stderr].map(|rx| loop {
        match rx.recv_timeout(TICK) {
            Ok(out) => break Some(out),
            Err(RecvTimeoutError::Disconnected) => break Some(Vec::new()),
            Err(RecvTimeoutError::Timeout) => {
                if cancel.is_cancelled() || Instant::now() >= deadline {
                    break None;
                }
            }
        }
    });
    if outputs.iter().any(Option::is_none) {
        kill_group(child.id());
        return Outcome::Failed(if cancel.is_cancelled() {
            Failure::new(FailureKind::Cancelled, "")
        } else {
            timed_out(request)
        });
    }
    drop(writer);
    let err = outputs[1].take().unwrap_or_default();
    let out = outputs[0].take().unwrap_or_default();
    let code = status.and_then(|s| s.code());
    read_outcome(request, code, &out, &err)
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn timed_out(request: &Request) -> Failure {
    Failure::new(
        FailureKind::TimedOut,
        format!("no answer in {} ms", request.timeout.as_millis()),
    )
}

/// Kills the tool and what it started: its process group on Unix, the
/// tree under it on Windows (`prettier.cmd` is cmd.exe running node).
fn kill_tree(child: &mut std::process::Child) {
    kill_group(child.id());
    let _ = child.kill();
}

/// Kills the process group `pid` leads (Unix), or the process tree under
/// `pid` (Windows, `taskkill /T`). On Unix the id names that group as long
/// as the tool is unreaped or any process of the group lives (a group's id
/// is not handed to another process meanwhile): the timeout's kill comes
/// before the reap, and the kill after the tool's exit only while a
/// process of its holds a pipe. On Windows the tree is found from the
/// tool, so once the tool has exited what it left is out of reach.
fn kill_group(pid: u32) {
    #[cfg(unix)]
    if let Ok(group) = libc::pid_t::try_from(pid) {
        unsafe {
            libc::kill(-group, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// What the exit code and the two outputs say, by the row's reading.
fn read_outcome(request: &Request, code: Option<i32>, out: &[u8], err: &[u8]) -> Outcome {
    let words = || message(err, out);
    let Some(code) = code else {
        return Outcome::Failed(Failure::new(FailureKind::Error, words()));
    };
    if request.unconfigured_exit == Some(code) {
        return Outcome::Failed(Failure::new(FailureKind::Unconfigured, words()));
    }
    if !request.text_exits.contains(&code) {
        return Outcome::Failed(Failure::new(FailureKind::Error, words()));
    }
    if out.is_empty() {
        if code == 0 && request.empty_is_unchanged {
            return Outcome::Unchanged;
        }
        // Stylelint's syntax error: exit 2 and nothing on standard output.
        if code != 0 || !request.text.is_empty() {
            return Outcome::Failed(Failure::new(FailureKind::Error, words()));
        }
    }
    match String::from_utf8(out.to_vec()) {
        Ok(text) => Outcome::Text(text),
        Err(_) => Outcome::Failed(Failure::new(FailureKind::Error, "the output is not UTF-8")),
    }
}

/// The first lines of standard error (else of standard output) that say
/// something.
fn message(err: &[u8], out: &[u8]) -> String {
    let text = if err.iter().any(|b| !b.is_ascii_whitespace()) {
        String::from_utf8_lossy(err)
    } else {
        String::from_utf8_lossy(out)
    };
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .take(MESSAGE_LINES)
        .collect();
    lines.join("\n")
}

/// A run on a worker thread.
pub struct Running {
    rx: Receiver<Outcome>,
    cancel: Cancel,
    done: bool,
}

/// Starts `request` on a worker; `wake` runs there once the outcome is in.
pub fn start(request: Request, wake: impl FnOnce() + Send + 'static) -> Running {
    let (tx, rx) = channel();
    let cancel = Cancel::default();
    let theirs = cancel.clone();
    std::thread::spawn(move || {
        if tx.send(run(&request, &theirs)).is_ok() {
            wake();
        }
    });
    Running {
        rx,
        cancel,
        done: false,
    }
}

impl Running {
    /// The outcome, once; `None` while the run goes on and after it was
    /// taken.
    pub fn poll(&mut self) -> Option<Outcome> {
        if self.done {
            return None;
        }
        match self.rx.try_recv() {
            Ok(outcome) => {
                self.done = true;
                Some(outcome)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.done = true;
                Some(Outcome::Failed(Failure::new(
                    FailureKind::Error,
                    "the worker stopped",
                )))
            }
        }
    }

    /// Waits for the outcome.
    pub fn wait(mut self) -> Outcome {
        if self.done {
            return Outcome::Failed(Failure::new(FailureKind::Cancelled, ""));
        }
        self.done = true;
        self.rx.recv().unwrap_or_else(|_| {
            Outcome::Failed(Failure::new(FailureKind::Error, "the worker stopped"))
        })
    }

    /// Kills the process; the outcome is a cancelled failure.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// The handle that cancels it from elsewhere.
    pub fn canceller(&self) -> Cancel {
        self.cancel.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(program: &str, args: &[&str], text: &str) -> Request {
        Request {
            program: program.into(),
            node: None,
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            text: text.into(),
            timeout: Duration::from_secs(10),
            text_exits: vec![0],
            unconfigured_exit: None,
            empty_is_unchanged: false,
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_text_goes_through_standard_input_and_back() {
        let r = request("tr", &["a-z", "A-Z"], "abc\nünï\n");
        assert_eq!(
            run(&r, &Cancel::default()),
            Outcome::Text("ABC\nüNï\n".into())
        );
        // A big text does not stall either pipe.
        let big = "x".repeat(4 << 20);
        let r = request("cat", &[], &big);
        assert_eq!(run(&r, &Cancel::default()), Outcome::Text(big));
    }

    /// The Node.js runtime's variables reach the tool (the web pack's
    /// merge: the workspace's node first on `PATH`).
    #[cfg(unix)]
    #[test]
    fn the_runtimes_environment_is_the_tools() {
        let r = request("sh", &["-c", "echo \"$WEEP_FORMAT_PROBE\""], "")
            .with_env(vec![("WEEP_FORMAT_PROBE".into(), "/n/bin".into())]);
        assert_eq!(
            run(&r, &Cancel::default()),
            Outcome::Text("/n/bin\n".into())
        );
    }

    #[cfg(unix)]
    #[test]
    fn errors_timeouts_and_cancels_are_failures() {
        let r = request("sh", &["-c", "echo 'syntax error at 2:1' >&2; exit 2"], "x");
        let Outcome::Failed(f) = run(&r, &Cancel::default()) else {
            panic!()
        };
        assert_eq!(
            (f.kind, f.message.as_str()),
            (FailureKind::Error, "syntax error at 2:1")
        );
        let mut r = request("sleep", &["30"], "");
        r.timeout = Duration::from_millis(100);
        let started = Instant::now();
        let Outcome::Failed(f) = run(&r, &Cancel::default()) else {
            panic!()
        };
        assert_eq!(f.kind, FailureKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));
        r.timeout = Duration::from_secs(30);
        let running = start(r, || {});
        running.cancel();
        assert_eq!(
            running.wait(),
            Outcome::Failed(Failure::new(FailureKind::Cancelled, ""))
        );
        let missing = request("/no/such/program", &[], "");
        assert!(matches!(
            run(&missing, &Cancel::default()),
            Outcome::Failed(Failure {
                kind: FailureKind::NotStarted,
                ..
            })
        ));
    }

    /// A tool that started a process of its own (`prettier.cmd` through
    /// cmd.exe, a shell's background job): a timeout kills both, and the
    /// run does not wait for the pipes the grandchild holds open.
    #[cfg(unix)]
    #[test]
    fn a_timeout_kills_what_the_tool_started_and_does_not_wait_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("survived");
        let script = format!("(sleep 1; touch '{}') & sleep 30", marker.display());
        let mut r = request("sh", &["-c", &script], "");
        r.timeout = Duration::from_millis(200);
        let started = Instant::now();
        let Outcome::Failed(f) = run(&r, &Cancel::default()) else {
            panic!()
        };
        assert_eq!(f.kind, FailureKind::TimedOut);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!marker.exists(), "the tool's own process outlived the kill");
        // The tool itself ended, a process it left holds standard output:
        // the run ends by its timeout, not by that process.
        let mut r = request("sh", &["-c", "echo x; sleep 30 &"], "");
        r.timeout = Duration::from_millis(300);
        let started = Instant::now();
        let _ = run(&r, &Cancel::default());
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_rows_exit_codes_are_read() {
        // Stylelint's reading: text on exit 2, nothing for an ignored file,
        // 78 for no configuration.
        let mut r = request("sh", &["-c", "cat; exit 2"], "a{}\n");
        r.text_exits = vec![0, 2];
        r.unconfigured_exit = Some(78);
        r.empty_is_unchanged = true;
        assert_eq!(run(&r, &Cancel::default()), Outcome::Text("a{}\n".into()));
        r.args = vec!["-c".into(), "cat >/dev/null; exit 0".into()];
        assert_eq!(run(&r, &Cancel::default()), Outcome::Unchanged);
        r.args = vec![
            "-c".into(),
            "cat >/dev/null; echo broken >&2; exit 2".into(),
        ];
        assert!(matches!(
            run(&r, &Cancel::default()),
            Outcome::Failed(Failure {
                kind: FailureKind::Error,
                ..
            })
        ));
        r.args = vec!["-c".into(), "cat >/dev/null; exit 78".into()];
        assert!(matches!(
            run(&r, &Cancel::default()),
            Outcome::Failed(Failure {
                kind: FailureKind::Unconfigured,
                ..
            })
        ));
    }

    #[test]
    fn a_range_is_sent_in_utf16_units() {
        let cli = weep_lang::formatters::formatter("prettier")
            .unwrap()
            .cli()
            .unwrap();
        let found = Found {
            program: "/p/prettier.cjs".into(),
            script: true,
            cwd: "/p".into(),
            project: None,
        };
        let text = "😀a\nbc\n".to_string();
        let file = std::path::Path::new("/p/a.ts");
        assert!(
            Request::new(cli, &found, None, file, text.clone(), None, Duration::ZERO).is_none()
        );
        let r = Request::new(
            cli,
            &found,
            Some("/n/node".into()),
            file,
            text,
            Some(1..3),
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(r.node.as_deref(), Some(std::path::Path::new("/n/node")));
        assert_eq!(
            r.args,
            [
                "--stdin-filepath",
                "/p/a.ts",
                "--range-start",
                "2",
                "--range-end",
                "4"
            ]
        );
    }
}
