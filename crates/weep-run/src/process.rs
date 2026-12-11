//! A running configuration: the child process, its output a line at a time
//! (stdout and stderr told apart: the run tool paints stderr red, batch 13),
//! and its exit. Two threads read stdout and stderr, a third waits for the
//! exit; each sends on a channel and wakes the owner. On Unix the process
//! leads a session, and so a process group, of its own; stopping it signals
//! the group. It has no terminal: opening `/dev/tty` fails at once (a
//! password prompt ends with an error). In a mere background group the
//! kernel would stop it there, for good, when WEEP was started from one.

use crate::config::Command;
use std::io::Read;
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// What the process sent: a line of stdout or of stderr (without its
/// newline), or its exit code (`None` when a signal ended it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Line(String),
    Stderr(String),
    Exited(Option<i32>),
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where the output goes: the [`Run`]'s channel, with each pipe's unfinished
/// line; `None` once the run was left going ([`LeftRuns`]), and the readers
/// then throw everything away.
type Output = Arc<Mutex<Option<Sink>>>;

struct Sink {
    tx: Sender<Event>,
    wake: Wake,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// What stopping a run needs.
struct Process {
    pid: u32,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Whether the process was reaped, and with it its group's id let go
    /// (on Windows: its handle closed, and with it its id let go). The
    /// waiting thread does that and [`Process::stop`] signals only under
    /// this lock, so a signal never meets an id that was given out again.
    reaped: bool,
    /// The [`LeftRuns`] holding the process, to leave once it is reaped.
    left: Weak<Mutex<Vec<Arc<Process>>>>,
}

/// A started process: poll it for its lines and its exit, kill it to stop.
pub struct Run {
    process: Arc<Process>,
    output: Output,
    rx: Receiver<Event>,
    exited: bool,
}

/// The runs left going after their windows closed. Only what stopping them
/// takes is kept, until each ends; their readers go on in fixed memory.
#[derive(Clone, Default)]
pub struct LeftRuns(Arc<Mutex<Vec<Arc<Process>>>>);

impl LeftRuns {
    /// Takes `run` over, unless it has ended.
    pub fn take(&self, run: Run) {
        {
            let mut state = lock(&run.process.state);
            if !state.reaped {
                state.left = Arc::downgrade(&self.0);
                lock(&self.0).push(run.process.clone());
            }
        }
        // Before the receiver goes with `run`: a reader that finds no sink
        // reads on, one that cannot send stops and closes its pipe.
        let sink = lock(&run.output).take();
        drop(sink);
    }

    /// Stops every one still going, as [`Run::kill`] does.
    pub fn stop(&self) {
        // Not under the list's lock: a process leaves the list while its
        // own is held.
        let processes = lock(&self.0).clone();
        for process in processes {
            process.stop();
        }
    }

    /// How many are still going.
    pub fn count(&self) -> usize {
        lock(&self.0).len()
    }
}

/// Why a run could not start, naming the working directory when it is the
/// cause (the OS says only "No such file or directory" for a missing folder
/// and a missing program alike).
pub fn spawn_error(error: &std::io::Error, cwd: &std::path::Path) -> String {
    match std::fs::metadata(cwd) {
        Err(_) => format!("the working directory {} does not exist", cwd.display()),
        Ok(m) if !m.is_dir() => format!("the working directory {} is not a folder", cwd.display()),
        Ok(_) => error.to_string(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Run {
    /// Starts `command`; `wake` runs on a worker thread whenever a line or
    /// the exit arrives, so the owner knows to [`Run::poll`].
    pub fn spawn(
        command: &Command,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Run, String> {
        restore_sigchld();
        let wake: Wake = Arc::new(wake);
        // M10: under the workspace's chosen toolchain (`cargo` becomes its
        // cargo, its variables set); the row's own variables win.
        let resolved = weep_toolchain::resolve(
            std::path::Path::new(&command.program),
            &command.args,
            &command.cwd,
        );
        #[cfg(windows)]
        let resolved = with_script(resolved, &command.env);
        let mut cmd = std::process::Command::new(&resolved.program);
        cmd.args(&command.args)
            .envs(resolved.env.iter().map(|(k, v)| (k, v)))
            .current_dir(&command.cwd)
            .envs(command.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Between fork and exec only async-signal-safe calls are allowed;
            // setsid is one, and an OS error holds no memory. It also makes
            // the group (and would fail if the process led one already).
            unsafe {
                cmd.pre_exec(|| match libc::setsid() {
                    -1 => Err(std::io::Error::last_os_error()),
                    _ => Ok(()),
                });
            }
        }
        let mut child = cmd.spawn().map_err(|e| spawn_error(&e, &command.cwd))?;
        let pid = child.id();
        let (tx, rx) = channel();
        let output: Output = Arc::new(Mutex::new(Some(Sink {
            tx,
            wake,
            stdout: Vec::new(),
            stderr: Vec::new(),
        })));
        let mut readers = Vec::new();
        if let Some(out) = child.stdout.take() {
            readers.push(reader(Box::new(out), false, output.clone()));
        }
        if let Some(err) = child.stderr.take() {
            readers.push(reader(Box::new(err), true, output.clone()));
        }
        // The exit is reported after the readers drained the pipes, so no
        // line arrives after `Exited`. Until then the process stays unreaped,
        // so `kill` reaches whatever in its group still holds the pipes.
        let process = Arc::new(Process {
            pid,
            state: Mutex::default(),
        });
        let (ended, sink) = (process.clone(), output.clone());
        std::thread::spawn(move || {
            for r in readers {
                let _ = r.join();
            }
            // A process can close its pipes and run on: wait for its exit
            // without the lock and without letting its id go.
            #[cfg(unix)]
            wait_unreaped(pid);
            #[cfg(not(unix))]
            let _ = child.wait();
            let status = {
                let mut state = lock(&ended.state);
                state.reaped = true;
                let status = child.wait();
                drop(child);
                if let Some(left) = state.left.upgrade() {
                    lock(&left).retain(|p| !Arc::ptr_eq(p, &ended));
                }
                status
            };
            let code = status.ok().and_then(|s| s.code());
            let sink = lock(&sink).take();
            if let Some(sink) = sink {
                let _ = sink.tx.send(Event::Exited(code));
                (sink.wake)();
            }
        });
        Ok(Run {
            process,
            output,
            rx,
            exited: false,
        })
    }

    /// Everything the process sent since the last poll.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            if matches!(event, Event::Exited(_)) {
                self.exited = true;
            }
            out.push(event);
        }
        out
    }

    pub fn exited(&self) -> bool {
        self.exited
    }

    pub fn pid(&self) -> u32 {
        self.process.pid
    }

    /// Stops the process and everything it started: SIGTERM to its process
    /// group on Unix, then SIGCONT for what is stopped there and would not
    /// act on it (nothing stronger follows); `taskkill /T` for the tree on
    /// Windows. A process that moved itself to another group or session
    /// is out of reach. One left in the group after the main process exited
    /// is reached for as long as it holds the output pipes.
    pub fn kill(&self) {
        if !self.exited {
            self.process.stop();
        }
    }
}

impl Process {
    fn stop(&self) {
        // The id cannot have been reused: an unreaped process keeps it
        // even after it exits (`restore_sigchld` sees to it that the
        // kernel does not reap by itself), as an open handle does on
        // Windows, and neither is let go while this lock is held.
        let state = lock(&self.state);
        if state.reaped {
            return;
        }
        #[cfg(unix)]
        if let Ok(group) = libc::pid_t::try_from(self.pid) {
            unsafe {
                libc::kill(-group, libc::SIGTERM);
                libc::kill(-group, libc::SIGCONT);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &self.pid.to_string(), "/T", "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// Waits until our child `pid` has exited and leaves it to be reaped. On an
/// error there is nothing to hold on to; the `wait` that follows reports it.
#[cfg(unix)]
fn wait_unreaped(pid: u32) {
    loop {
        let result = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        let interrupted = std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
        if result == 0 || !interrupted {
            return;
        }
    }
}

/// Sets an ignored SIGCHLD back to its default and leaves any other
/// disposition alone. A program can be started with it ignored; the kernel
/// then reaps its children as they exit, which loses their exit codes and
/// lets their ids be reused while a [`Run`] still means to signal them.
/// [`Run::spawn`] calls it; the app does so too before it starts anything.
pub fn restore_sigchld() {
    #[cfg(unix)]
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        if libc::sigaction(libc::SIGCHLD, std::ptr::null(), &mut action) == 0
            && action.sa_sigaction == libc::SIG_IGN
        {
            libc::signal(libc::SIGCHLD, libc::SIG_DFL);
        }
    }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Windows starts a bare name only as an `.exe`, and npm, pnpm and yarn are
/// `.cmd` files: one found on the `PATH` the process gets (the row's, else
/// the toolchain's, else WEEP's own) is named whole. The standard library
/// then quotes the arguments for `cmd`, and refuses those it cannot.
#[cfg(windows)]
fn with_script(
    mut resolved: weep_toolchain::Resolved,
    env: &[(String, String)],
) -> weep_toolchain::Resolved {
    use std::ffi::OsString;
    let path = env
        .iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| OsString::from(v))
        .or_else(|| {
            let mut set = resolved.env.iter().rev();
            set.find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
                .map(|(_, v)| v.clone())
        })
        .or_else(|| std::env::var_os("PATH"));
    if let Some(script) = script_on_path(&resolved.program, path.as_deref()) {
        resolved.program = script;
    }
    resolved
}

/// The `.cmd` file a bare `program` without a suffix means on `path`, when
/// no `.exe` of that name comes before it.
#[cfg(windows)]
fn script_on_path(
    program: &std::path::Path,
    path: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    if program.components().count() != 1 || program.extension().is_some() {
        return None;
    }
    let found = weep_toolchain::find_on(program.to_str()?, path)?;
    found
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"))
        .then_some(found)
}

/// Reads a pipe to its end in chunks of a fixed size, a line at a time into
/// the sink for as long as there is one.
fn reader(
    mut source: Box<dyn Read + Send>,
    stderr: bool,
    output: Output,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut chunk = [0; 8192];
        loop {
            let read = match source.read(&mut chunk) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
                Ok(n) => n,
            };
            let wake = match lock(&output).as_mut() {
                None => None,
                Some(sink) => match sink.receive(&chunk[..read], stderr) {
                    Ok(true) => Some(sink.wake.clone()),
                    Ok(false) => None,
                    Err(()) => break,
                },
            };
            if let Some(wake) = wake {
                wake();
            }
            if read == 0 {
                break;
            }
        }
    })
}

impl Sink {
    /// Sends the lines `bytes` completes (no bytes: the end of the pipe,
    /// which ends its last line) and says whether there were any; an error
    /// when the [`Run`] is gone.
    fn receive(&mut self, bytes: &[u8], stderr: bool) -> Result<bool, ()> {
        let partial = if stderr {
            &mut self.stderr
        } else {
            &mut self.stdout
        };
        let mut sent = false;
        for piece in bytes.split_inclusive(|b| *b == b'\n') {
            partial.extend_from_slice(piece);
            if piece.ends_with(b"\n") {
                send_line(&self.tx, partial, stderr)?;
                sent = true;
            }
        }
        if bytes.is_empty() && !partial.is_empty() {
            send_line(&self.tx, partial, stderr)?;
            sent = true;
        }
        Ok(sent)
    }
}

fn send_line(tx: &Sender<Event>, line: &mut Vec<u8>, stderr: bool) -> Result<(), ()> {
    while line.last().is_some_and(|c| *c == b'\n' || *c == b'\r') {
        line.pop();
    }
    let text = String::from_utf8_lossy(line).into_owned();
    line.clear();
    let event = if stderr {
        Event::Stderr(text)
    } else {
        Event::Line(text)
    };
    tx.send(event).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn drain(run: &mut Run) -> Vec<Event> {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut events = Vec::new();
        while Instant::now() < deadline {
            events.extend(run.poll());
            if run.exited() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        events
    }

    #[test]
    fn echo_then_exit_zero() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        let command = Command::shell("echo hello from the fixture", Path::new("."));
        let mut run = Run::spawn(&command, move || {
            w.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        let events = drain(&mut run);
        assert_eq!(
            events,
            vec![
                Event::Line("hello from the fixture".into()),
                Event::Exited(Some(0))
            ]
        );
        assert!(wakes.load(Ordering::SeqCst) >= 1);
    }

    /// Windows: a bare name that is a `.cmd` file on the row's `PATH`
    /// starts, with its arguments; an `.exe` before it, a path and a name
    /// with a suffix are left to the system.
    #[cfg(windows)]
    #[test]
    fn a_bare_name_starts_its_cmd_file() {
        let dir = tempfile::tempdir().unwrap();
        let (bin, other) = (dir.path().join("bin"), dir.path().join("other"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(bin.join("weep-says.cmd"), "@echo said %~1\r\n").unwrap();
        std::fs::write(other.join("weep-says.exe"), "").unwrap();
        let path = |dirs: &[&Path]| std::env::join_paths(dirs).unwrap();
        let found = |name: &str, dirs: &[&Path]| script_on_path(Path::new(name), Some(&path(dirs)));
        assert_eq!(
            found("weep-says", &[&bin, &other]),
            Some(bin.join("weep-says.cmd"))
        );
        assert_eq!(found("weep-says", &[&other, &bin]), None);
        assert_eq!(found("weep-says.cmd", &[&bin]), None);
        assert_eq!(found("./weep-says", &[&bin]), None);
        assert_eq!(found("weep-none", &[&bin]), None);

        let mut command = Command::shell("", dir.path());
        command.program = "weep-says".into();
        command.args = vec!["a b".into()];
        command.env = vec![("Path".into(), path(&[&bin]).into_string().unwrap())];
        let mut run = Run::spawn(&command, || {}).unwrap();
        assert_eq!(
            drain(&mut run),
            vec![Event::Line("said a b".into()), Event::Exited(Some(0))]
        );
    }

    /// M10: a run under a root with a chosen toolchain starts that
    /// toolchain's `cargo`, with its variables.
    #[cfg(unix)]
    #[test]
    fn a_run_takes_the_chosen_toolchain() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let toolchain = tmp.path().join("stand-in");
        std::fs::create_dir_all(toolchain.join("bin")).unwrap();
        let cargo = toolchain.join("bin/cargo");
        std::fs::write(&cargo, "#!/bin/sh\necho \"stand-in $1 RUSTC=$RUSTC\"\n").unwrap();
        std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(toolchain.join("bin/rustc"), "").unwrap();
        let root = tmp.path().join("ws");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let chosen = weep_toolchain::rust::from_folder(&toolchain).unwrap();
        weep_toolchain::activate(&root, "rust", Some(chosen));
        let command = Command {
            program: "cargo".into(),
            args: vec!["build".into()],
            cwd: root.join("sub"),
            env: Vec::new(),
            display: String::new(),
        };
        let mut run = Run::spawn(&command, || {}).unwrap();
        let events = drain(&mut run);
        weep_toolchain::deactivate(&root);
        let rustc = toolchain.join("bin/rustc");
        assert_eq!(
            events.first(),
            Some(&Event::Line(format!(
                "stand-in build RUSTC={}",
                rustc.display()
            )))
        );
    }

    #[test]
    fn exit_code_is_reported() {
        let command = Command::shell("exit 3", Path::new("."));
        let mut run = Run::spawn(&command, || {}).unwrap();
        let events = drain(&mut run);
        assert_eq!(events.last(), Some(&Event::Exited(Some(3))));
    }

    #[test]
    fn stderr_lines_are_told_apart() {
        // No space before the redirection: cmd would echo it.
        let command = Command::shell("echo to-err>&2", Path::new("."));
        let mut run = Run::spawn(&command, || {}).unwrap();
        let events = drain(&mut run);
        assert_eq!(
            events,
            vec![Event::Stderr("to-err".into()), Event::Exited(Some(0))]
        );
    }

    /// The pids of the running processes whose command line is `argv`.
    #[cfg(target_os = "linux")]
    fn running(argv: &[&str]) -> Vec<u32> {
        let want: Vec<u8> = argv
            .iter()
            .flat_map(|a| a.bytes().chain(std::iter::once(0)))
            .collect();
        std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
            .filter(|pid| std::fs::read(format!("/proc/{pid}/cmdline")).ok() == Some(want.clone()))
            .collect()
    }

    /// Waits until `done`, for a few seconds at most; whether it was.
    #[cfg(target_os = "linux")]
    fn until(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// Ends the test's own sleeps whatever the test found.
    #[cfg(target_os = "linux")]
    struct Cleanup(Vec<&'static str>);

    #[cfg(target_os = "linux")]
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for pid in self.0.iter().flat_map(|d| running(&["sleep", d])) {
                let _ = std::process::Command::new("kill")
                    .arg(pid.to_string())
                    .status();
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stopping_ends_everything_the_run_started() {
        let _cleanup = Cleanup(vec!["3111.71", "3112.71"]);
        let command = Command::shell("sleep 3111.71 & sleep 3112.71", Path::new("."));
        let mut run = Run::spawn(&command, || {}).unwrap();
        let gone = || running(&["sleep", "3111.71"]).is_empty();
        let gone2 = || running(&["sleep", "3112.71"]).is_empty();
        assert!(until(|| !gone() && !gone2()));
        let stopped = Instant::now();
        run.kill();
        let events = drain(&mut run);
        assert_eq!(events, vec![Event::Exited(None)]);
        assert!(stopped.elapsed() < Duration::from_secs(5));
        assert!(until(|| gone() && gone2()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stopping_reaches_a_child_whose_parent_has_exited() {
        let _cleanup = Cleanup(vec!["3113.71"]);
        let command = Command::shell("sleep 3113.71 & echo started; exit 7", Path::new("."));
        let mut run = Run::spawn(&command, || {}).unwrap();
        let mut events = Vec::new();
        assert!(until(|| {
            events.extend(run.poll());
            !events.is_empty() && !running(&["sleep", "3113.71"]).is_empty()
        }));
        // The shell has exited (a zombie until it is reaped); the sleep
        // still holds the pipes, so nothing else arrives.
        let stat = format!("/proc/{}/stat", run.pid());
        assert!(until(
            || std::fs::read_to_string(&stat).map_or(true, |s| s.contains(") Z "))
        ));
        assert_eq!(events, vec![Event::Line("started".into())]);
        let stopped = Instant::now();
        run.kill();
        let events = drain(&mut run);
        assert_eq!(events, vec![Event::Exited(Some(7))]);
        assert!(stopped.elapsed() < Duration::from_secs(5));
        assert!(until(|| running(&["sleep", "3113.71"]).is_empty()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stopping_leaves_processes_outside_the_group() {
        // This test's own process (and its group) is outside too.
        let mut other = std::process::Command::new("sleep")
            .arg("3114.71")
            .spawn()
            .unwrap();
        let _cleanup = Cleanup(vec!["3114.71", "3115.71"]);
        let command = Command::shell("sleep 3115.71", Path::new("."));
        let mut run = Run::spawn(&command, || {}).unwrap();
        assert!(until(|| !running(&["sleep", "3115.71"]).is_empty()));
        run.kill();
        drain(&mut run);
        assert!(run.exited());
        // Stopping again after the exit signals nothing.
        run.kill();
        assert_eq!(other.try_wait().unwrap(), None);
        other.kill().unwrap();
        other.wait().unwrap();
    }

    /// Runs the test `name` of this binary in a process of its own, where
    /// `setup` ran after the fork, so this process's signals stay as they are.
    #[cfg(unix)]
    fn in_helper(
        name: &str,
        setup: impl Fn() -> std::io::Result<()> + Send + Sync + 'static,
    ) -> bool {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", name, "--nocapture"])
            .env("WEEP_RUN_TEST_HELPER", name)
            .stdout(Stdio::null());
        unsafe {
            cmd.pre_exec(setup);
        }
        let status = cmd.status().unwrap();
        if !status.success() {
            // A helper a signal ended printed nothing of its own.
            eprintln!("the helper for {name} ended with {status}");
        }
        status.success()
    }

    #[cfg(unix)]
    fn sigchld() -> libc::sighandler_t {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            assert_eq!(
                libc::sigaction(libc::SIGCHLD, std::ptr::null(), &mut action),
                0
            );
            action.sa_sigaction
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_ignored_sigchld_goes_back_to_its_default() {
        let name = "process::tests::an_ignored_sigchld_goes_back_to_its_default";
        if std::env::var("WEEP_RUN_TEST_HELPER").as_deref() != Ok(name) {
            let before = sigchld();
            assert!(in_helper(name, || {
                unsafe { libc::signal(libc::SIGCHLD, libc::SIG_IGN) };
                Ok(())
            }));
            assert_eq!(sigchld(), before);
            return;
        }
        assert_eq!(sigchld(), libc::SIG_IGN);
        // Spawning alone restores it, and the exit code arrives.
        let command = Command::shell("exit 3", Path::new("."));
        let mut run = Run::spawn(&command, || {}).unwrap();
        assert_eq!(drain(&mut run), vec![Event::Exited(Some(3))]);
        assert_eq!(sigchld(), libc::SIG_DFL);
    }

    #[cfg(unix)]
    #[test]
    fn another_sigchld_disposition_is_left_alone() {
        extern "C" fn handler(_: libc::c_int) {}
        let name = "process::tests::another_sigchld_disposition_is_left_alone";
        if std::env::var("WEEP_RUN_TEST_HELPER").as_deref() != Ok(name) {
            assert!(in_helper(name, || Ok(())));
            return;
        }
        restore_sigchld();
        assert_eq!(sigchld(), libc::SIG_DFL);
        let handler = handler as extern "C" fn(libc::c_int) as libc::sighandler_t;
        unsafe { libc::signal(libc::SIGCHLD, handler) };
        restore_sigchld();
        assert_eq!(sigchld(), handler);
    }

    /// Ends a run the test could not (one the kernel stopped, say).
    #[cfg(unix)]
    struct KillGroup(Run);

    #[cfg(unix)]
    impl Drop for KillGroup {
        fn drop(&mut self) {
            let state = lock(&self.0.process.state);
            if !state.reaped {
                unsafe { libc::kill(-(self.0.pid() as libc::pid_t), libc::SIGKILL) };
            }
        }
    }

    /// The app as the foreground job of a terminal: a helper process leads a
    /// session whose controlling terminal is a pseudo-terminal of its own.
    #[cfg(unix)]
    #[test]
    fn a_run_does_not_hang_on_the_apps_terminal() {
        let name = "process::tests::a_run_does_not_hang_on_the_apps_terminal";
        if std::env::var("WEEP_RUN_TEST_HELPER").as_deref() != Ok(name) {
            let (mut master, mut slave) = (-1, -1);
            let opened = unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            assert_eq!(opened, 0);
            let ok = in_helper(name, move || unsafe {
                if libc::setsid() < 0 || libc::ioctl(slave, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
            unsafe {
                libc::close(slave);
                libc::close(master);
            }
            assert!(ok);
            return;
        }
        assert!(std::fs::File::open("/dev/tty").is_ok());
        let mut scripts = vec!["read x </dev/tty"];
        if cfg!(target_os = "linux") {
            scripts.push("stty -F /dev/tty sane");
        }
        for script in scripts {
            let command = Command::shell(script, Path::new("."));
            let mut run = KillGroup(Run::spawn(&command, || {}).unwrap());
            let started = Instant::now();
            let events = drain(&mut run.0);
            assert!(started.elapsed() < Duration::from_secs(5), "{script}");
            let Some(Event::Exited(Some(code))) = events.last() else {
                panic!("{script}: {events:?}");
            };
            assert_ne!(*code, 0, "{script}");
            assert!(matches!(events[0], Event::Stderr(_)), "{script}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stopping_ends_a_stopped_run() {
        let _cleanup = Cleanup(vec!["3116.71"]);
        let command = Command::shell("sleep 3116.71 & wait", Path::new("."));
        let mut run = KillGroup(Run::spawn(&command, || {}).unwrap());
        assert!(until(|| !running(&["sleep", "3116.71"]).is_empty()));
        let pid = run.0.pid() as libc::pid_t;
        unsafe { libc::kill(-pid, libc::SIGSTOP) };
        let stat = format!("/proc/{pid}/stat");
        assert!(until(
            || std::fs::read_to_string(&stat).is_ok_and(|s| s.contains(") T "))
        ));
        let stopped = Instant::now();
        run.0.kill();
        assert_eq!(drain(&mut run.0), vec![Event::Exited(None)]);
        assert!(stopped.elapsed() < Duration::from_secs(5));
        assert!(until(|| running(&["sleep", "3116.71"]).is_empty()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_leads_its_own_session_and_group() {
        let _cleanup = Cleanup(vec!["3117.71"]);
        let command = Command::shell("sleep 3117.71 & wait", Path::new("."));
        let mut run = KillGroup(Run::spawn(&command, || {}).unwrap());
        let pid = run.0.pid() as libc::pid_t;
        assert_eq!(unsafe { libc::getsid(pid) }, pid);
        assert_eq!(unsafe { libc::getpgid(pid) }, pid);
        run.0.kill();
        drain(&mut run.0);
    }

    #[test]
    fn a_spawn_keeps_its_errors_folder_and_path() {
        // What the standard library does the same way however it starts it.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shell = |text: &str| Command::shell(text, &root);
        let first = |command: &Command| {
            let mut run = Run::spawn(command, || {}).unwrap();
            drain(&mut run).remove(0)
        };
        if cfg!(unix) {
            let here = Event::Line(root.display().to_string());
            assert_eq!(first(&shell("pwd -P")), here);
        }
        let mut gone = shell("echo hi");
        gone.cwd = root.join("gone");
        let error = Run::spawn(&gone, || {}).err().unwrap();
        let gone_dir = root.join("gone");
        assert_eq!(
            error,
            format!(
                "the working directory {} does not exist",
                gone_dir.display()
            )
        );
        std::fs::write(root.join("plain"), "").unwrap();
        gone.cwd = root.join("plain");
        let error = Run::spawn(&gone, || {}).err().unwrap();
        assert!(error.contains("is not a folder"), "{error}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let tool = root.join("weep-run-tool");
            std::fs::write(&tool, "#!/bin/sh\necho found\n").unwrap();
            let mut command = shell("");
            command.program = "weep-run-tool".into();
            command.args.clear();
            command.env = vec![("PATH".into(), root.display().to_string())];
            // Not executable, then found through the run's own PATH.
            let error = Run::spawn(&command, || {}).err().unwrap();
            assert!(error.contains("os error 13"), "{error}");
            std::fs::set_permissions(&tool, PermissionsExt::from_mode(0o755)).unwrap();
            assert_eq!(first(&command), Event::Line("found".into()));
            command.program = "weep-no-such-program".into();
            let error = Run::spawn(&command, || {}).err().unwrap();
            assert!(error.contains("os error 2"), "{error}");
        }
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let command = Command {
            program: "weep-no-such-program".into(),
            args: Vec::new(),
            cwd: Path::new(".").to_path_buf(),
            env: Vec::new(),
            display: String::new(),
        };
        assert!(Run::spawn(&command, || {}).is_err());
    }

    /// A shell script's `go` file, and the number it last wrote to `n`.
    #[cfg(target_os = "linux")]
    fn written(path: &Path) -> u64 {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        text.trim().parse().unwrap_or(0)
    }

    #[cfg(target_os = "linux")]
    struct StopLeft<'a>(&'a LeftRuns);

    #[cfg(target_os = "linux")]
    impl Drop for StopLeft<'_> {
        fn drop(&mut self) {
            self.0.stop();
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_left_run_keeps_printing_until_it_is_stopped() {
        for script in [
            "i=0; while :; do i=$((i+1)); echo line; echo $i > n; sleep 0.05; done",
            "(i=0; while :; do i=$((i+1)); echo line; echo $i > n; sleep 0.05; done) & exit 0",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let n = dir.path().join("n");
            let (left, wake) = (LeftRuns::default(), Arc::new(()));
            let _stop = StopLeft(&left);
            let held = wake.clone();
            let command = Command::shell(script, dir.path());
            let run = Run::spawn(&command, move || {
                let _ = &held;
            })
            .unwrap();
            assert!(until(|| written(&n) > 2), "{script}");
            left.take(run);
            assert_eq!(left.count(), 1);
            assert!(until(|| Arc::strong_count(&wake) == 1), "no callback kept");
            let at = written(&n);
            assert!(until(|| written(&n) > at + 10), "{script}: goes on");
            left.stop();
            assert!(until(|| left.count() == 0), "{script}: reaped and dropped");
            let at = written(&n);
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(written(&n), at, "{script}: stopped");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_left_run_can_print_more_than_a_pipe_holds() {
        for print in [
            "i=0; while [ $i -lt 30000 ]; do echo 123456789; i=$((i+1)); done",
            "printf '%0300000d\\n' 7",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let script = format!("while [ ! -e go ]; do sleep 0.02; done; {print}; echo 1 > n");
            let left = LeftRuns::default();
            let _stop = StopLeft(&left);
            left.take(Run::spawn(&Command::shell(&script, dir.path()), || {}).unwrap());
            std::fs::write(dir.path().join("go"), "").unwrap();
            assert!(until(|| left.count() == 0), "{print}: ends by itself");
            assert_eq!(written(&dir.path().join("n")), 1, "{print}: wrote it all");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_left_with_a_full_pipe_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let n = dir.path().join("n");
        let script =
            "i=0; while [ $i -lt 300 ]; do printf '%01000d\\n' 7; i=$((i+1)); echo $i > n; done";
        let left = LeftRuns::default();
        let _stop = StopLeft(&left);
        let run = Run::spawn(&Command::shell(script, dir.path()), || {}).unwrap();
        // The reader waits for the output, so the pipe fills.
        let output = run.output.clone();
        let held = output.lock().unwrap();
        let mut last = 0;
        assert!(until(|| {
            std::thread::sleep(Duration::from_millis(200));
            let now = written(&n);
            std::mem::replace(&mut last, now) == now && now > 0
        }));
        assert!(last < 300, "stuck on the full pipe");
        drop(held);
        left.take(run);
        assert!(until(|| left.count() == 0));
        assert_eq!(written(&n), 300);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn leaving_a_run_lets_its_unfinished_line_go() {
        let dir = tempfile::tempdir().unwrap();
        let left = LeftRuns::default();
        let _stop = StopLeft(&left);
        let command = Command::shell("printf '%0300000d' 7; exec sleep 3127", dir.path());
        let run = Run::spawn(&command, || {}).unwrap();
        let output = run.output.clone();
        let kept = || output.lock().unwrap().as_ref().map(|s| s.stdout.len());
        assert!(until(|| kept() == Some(300_000)));
        left.take(run);
        assert_eq!(kept(), None);
    }

    #[test]
    fn a_run_that_has_ended_is_not_kept() {
        let left = LeftRuns::default();
        let mut run = Run::spawn(&Command::shell("exit 0", Path::new(".")), || {}).unwrap();
        drain(&mut run);
        left.take(run);
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn lines_survive_any_chunking() {
        let text = "one\r\n\ntwo \u{1F600}\nlast".as_bytes();
        for size in 1..=text.len() {
            let (tx, rx) = channel();
            let mut sink = Sink {
                tx,
                wake: Arc::new(|| {}),
                stdout: Vec::new(),
                stderr: Vec::new(),
            };
            for chunk in text.chunks(size).chain([&[][..]]) {
                sink.receive(chunk, false).unwrap();
            }
            let lines: Vec<Event> = rx.try_iter().collect();
            let want = ["one", "", "two \u{1F600}", "last"].map(|l| Event::Line(l.into()));
            assert_eq!(lines, want, "{size}");
        }
    }
}
