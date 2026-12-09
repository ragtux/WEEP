//! An adapter that is a server (web pack, `docs/web/debug.md`): it speaks
//! the protocol on a socket it listens on, not on its pipes, and takes one
//! connection per debug session, so a client can open a session per child
//! process (`startDebugging`, `tree.rs`). vscode-js-debug's
//! `dapDebugServer.js` is the first: started with `[port|socket path]
//! [host]`, it prints `Debug server listening at <address>` on its stdout.
//!
//! Where the address is: a Unix socket in a folder of its own that only
//! the user can enter (so no other user of the machine can drive the
//! debugger), where the platform has them (under `/tmp` when the usual
//! folders' paths are too long for a socket's name); else, on Windows or
//! with `WEEP_DAP_TCP`, a TCP port the system picks on 127.0.0.1, which
//! any local user could connect to (`docs/web/debug.md`, "Left").
//!
//! The server and everything it starts (the debuggees, their children, a
//! browser) run in a process group of their own, killed as a whole when
//! the [`Server`] is dropped. On Unix a watchdog (a `sh` reading a pipe
//! this process holds) kills the group when WEEP itself is gone, however
//! it went: the server would otherwise listen on, and a debuggee stopped at
//! a breakpoint would stay stopped for good.

use crate::transport::Wake;
use crate::AdapterCommand;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// How long a server may take to say where it listens (estimate: node
/// starts js-debug in a fraction of a second; a cold disk takes longer).
const ANNOUNCE_TIMEOUT: Duration = Duration::from_secs(20);

/// The longest path a Unix socket's name can have, short of the smallest
/// platform limit (104 bytes on macOS, 108 on Linux).
const SOCKET_PATH_LIMIT: usize = 100;

/// Where a server listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Address {
    /// A Unix socket's path.
    Path(PathBuf),
    Tcp(String, u16),
}

/// The address out of a line a server prints when it is ready: what
/// follows `listening at ` (js-debug's `Debug server listening at
/// 127.0.0.1:8123`, or a socket's path).
pub fn announced(line: &str) -> Option<Address> {
    let at = line.split_once("listening at ")?.1.trim();
    if at.is_empty() {
        return None;
    }
    if at.starts_with('/') || at.starts_with('\\') {
        return Some(Address::Path(PathBuf::from(at)));
    }
    let (host, port) = at.rsplit_once(':')?;
    let port = port.parse().ok()?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    Some(Address::Tcp(host.to_string(), port))
}

/// Both halves of one connection, and the handle that closes it.
pub(crate) struct Stream {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub closer: Closer,
}

/// Shuts a connection down from either side, so its reader thread ends.
pub(crate) enum Closer {
    Tcp(std::net::TcpStream),
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixStream),
}

impl Closer {
    pub fn close(&self) {
        match self {
            Closer::Tcp(s) => {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
            #[cfg(unix)]
            Closer::Unix(s) => {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
        }
    }
}

/// A running server adapter.
pub(crate) struct Server {
    child: Child,
    address: Address,
    /// The folder made for the socket, removed with the server.
    folder: Option<PathBuf>,
    /// The watchdog and the pipe it reads: closed (by a drop, or by this
    /// process ending) it kills the server's process group.
    watchdog: Option<Child>,
}

impl Server {
    /// Starts `adapter` with the address to listen on after its own
    /// arguments, and waits for it to say it listens. Its stderr goes to
    /// `stderr` a line at a time. `tcp` asks for a TCP port even where a
    /// Unix socket would do.
    pub fn start(
        adapter: &AdapterCommand,
        cwd: Option<&std::path::Path>,
        stderr: Sender<String>,
        wake: Wake,
        tcp: bool,
    ) -> Result<Server, String> {
        let folder = if tcp { None } else { socket_folder() };
        let mut args: Vec<std::ffi::OsString> = adapter.args.iter().map(|a| a.into()).collect();
        match &folder {
            Some(folder) => args.push(folder.join("dap").into()),
            None => args.extend(["0".into(), "127.0.0.1".into()]),
        }
        let cwd = cwd.filter(|c| c.is_dir());
        let mut cmd = match cwd {
            // Under the workspace's toolchain (its `bin` first on `PATH`),
            // which the debuggees inherit: a server run by node runs on
            // the workspace's node.
            Some(dir) => {
                let program = match crate::js::is_node(&adapter.program.to_string_lossy()) {
                    true => crate::js::node(dir).unwrap_or_else(|| adapter.program.clone()),
                    false => adapter.program.clone(),
                };
                let mut cmd = weep_toolchain::command(&program, &args, dir);
                cmd.current_dir(dir);
                cmd
            }
            None => {
                let mut cmd = Command::new(&adapter.program);
                cmd.args(&args);
                cmd
            }
        };
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // A group of its own: what the server starts is killed with it.
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(crate::client::CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| {
            remove_folder(&folder);
            // estimate: the words. An installed release is found without
            // a node (`adapters.rs`): its absence shows here.
            let node = match crate::js::is_node(&adapter.program.to_string_lossy()) {
                true => format!(
                    "; {} runs on Node.js: install it, or choose a Node.js toolchain",
                    adapter.name
                ),
                false => String::new(),
            };
            format!("cannot start {}: {e}{node}", adapter.program.display())
        })?;
        let watchdog = watchdog(child.id());
        let stdout = child.stdout.take();
        let err = child.stderr.take();
        let mut server = Server {
            child,
            address: Address::Tcp(String::new(), 0),
            folder,
            watchdog,
        };
        if let Some(err) = err {
            crate::transport::spawn_stderr(Box::new(err), stderr, wake);
        }
        let Some(stdout) = stdout else {
            return Err(format!("{}: no stdout", adapter.name));
        };
        // The announcement, then whatever else it prints, read to the end
        // so the pipe never fills.
        let (tx, rx) = channel::<Address>();
        std::thread::spawn(move || {
            let mut tx = Some(tx);
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(address) = announced(&line) {
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(address);
                    }
                }
            }
        });
        server.address = wait_for(&rx, &mut server.child, &adapter.name)?;
        Ok(server)
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    #[cfg(test)]
    pub fn address(&self) -> &Address {
        &self.address
    }

    /// A server that is only `child` (in a process group of its own), for
    /// tests that speak for the adapter themselves.
    #[cfg(test)]
    pub fn stand_in(child: Child) -> Server {
        Server {
            child,
            address: Address::Tcp(String::new(), 0),
            folder: None,
            watchdog: None,
        }
    }

    /// One more connection: a session of its own.
    pub fn connect(&self) -> Result<Stream, String> {
        match &self.address {
            Address::Tcp(host, port) => {
                let stream = std::net::TcpStream::connect((host.as_str(), *port))
                    .map_err(|e| format!("cannot connect to {host}:{port}: {e}"))?;
                let _ = stream.set_nodelay(true);
                let clone = |s: &std::net::TcpStream| s.try_clone().map_err(|e| e.to_string());
                Ok(Stream {
                    reader: Box::new(clone(&stream)?),
                    writer: Box::new(clone(&stream)?),
                    closer: Closer::Tcp(stream),
                })
            }
            #[cfg(unix)]
            Address::Path(path) => {
                let stream = std::os::unix::net::UnixStream::connect(path)
                    .map_err(|e| format!("cannot connect to {}: {e}", path.display()))?;
                let clone =
                    |s: &std::os::unix::net::UnixStream| s.try_clone().map_err(|e| e.to_string());
                Ok(Stream {
                    reader: Box::new(clone(&stream)?),
                    writer: Box::new(clone(&stream)?),
                    closer: Closer::Unix(stream),
                })
            }
            #[cfg(not(unix))]
            Address::Path(path) => Err(format!(
                "cannot connect to {}: no Unix sockets here",
                path.display()
            )),
        }
    }

    /// Kills the server and its whole process group.
    pub fn kill(&mut self) {
        if let Some(mut watchdog) = self.watchdog.take() {
            // First, so it does not fire on a group id used again.
            let _ = watchdog.kill();
            let _ = watchdog.wait();
        }
        kill_group(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
        remove_folder(&self.folder.take());
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.kill();
    }
}

fn wait_for(rx: &Receiver<Address>, child: &mut Child, name: &str) -> Result<Address, String> {
    let deadline = Instant::now() + ANNOUNCE_TIMEOUT;
    loop {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(address) => return Ok(address),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let _ = child.wait();
                return Err(format!("{name} ended before it listened"));
            }
        }
        if Instant::now() > deadline {
            return Err(format!("{name} did not say where it listens"));
        }
    }
}

fn remove_folder(folder: &Option<PathBuf>) {
    if let Some(folder) = folder {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// A fresh folder only the user can enter, for the socket: under the
/// user's runtime folder (`XDG_RUNTIME_DIR`), else the temporary one,
/// else (where those paths are too long for a socket's name) `/tmp`.
/// `None` where there are no Unix sockets or no folder could be made:
/// only then does the server listen on TCP.
#[cfg(unix)]
fn socket_folder() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir());
    let bases = runtime
        .into_iter()
        .chain([std::env::temp_dir(), PathBuf::from("/tmp")]);
    bases.into_iter().find_map(|base| socket_folder_in(&base))
}

/// [`socket_folder`] under one base folder: made with mode 0700 by a
/// `create` that fails on a folder already there (as `mkdtemp` does), so
/// nobody else made it first and nobody else can enter it.
#[cfg(unix)]
fn socket_folder_in(base: &std::path::Path) -> Option<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    for _ in 0..8 {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = base.join(format!("weep-dap-{}-{n}-{nanos:x}", std::process::id()));
        if folder.join("dap").as_os_str().len() > SOCKET_PATH_LIMIT {
            return None;
        }
        if std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&folder)
            .is_ok()
        {
            return Some(folder);
        }
    }
    None
}

#[cfg(not(unix))]
fn socket_folder() -> Option<PathBuf> {
    None
}

/// Kills the process group `pgid` when this process is gone: a shell that
/// reads a pipe only this process holds, in a group of its own (a
/// terminal's Ctrl+C ends WEEP, not it), and kills on the pipe's end.
#[cfg(unix)]
fn watchdog(pgid: u32) -> Option<Child> {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        "while read -r _; do :; done; kill -KILL -- \"-$0\" 2>/dev/null",
        &pgid.to_string(),
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .process_group(0);
    cmd.spawn().ok()
}

#[cfg(not(unix))]
fn watchdog(_pgid: u32) -> Option<Child> {
    None
}

#[cfg(unix)]
fn kill_group(pgid: u32) {
    if let Ok(group) = libc::pid_t::try_from(pgid) {
        if group > 1 {
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
    }
}

#[cfg(not(unix))]
fn kill_group(_pgid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_announcement_names_the_address() {
        assert_eq!(
            announced("Debug server listening at 127.0.0.1:8123"),
            Some(Address::Tcp("127.0.0.1".into(), 8123))
        );
        assert_eq!(
            announced("Debug server listening at ::1:40001\r"),
            Some(Address::Tcp("::1".into(), 40001))
        );
        assert_eq!(
            announced("Debug server listening at /run/user/1000/weep-dap-1-0-0/dap"),
            Some(Address::Path(PathBuf::from(
                "/run/user/1000/weep-dap-1-0-0/dap"
            )))
        );
        assert_eq!(announced("Debug server listening at "), None);
        assert_eq!(announced("something else"), None);
        assert_eq!(announced("listening at host:port"), None);
    }

    /// The real js-debug on a TCP port the system picks (what a platform
    /// without Unix sockets gets): it says where, takes a connection and
    /// answers `initialize`. Skipped without js-debug.
    #[test]
    fn a_server_is_reached_over_tcp_too() {
        let Some(adapter) = crate::find_adapter(crate::JS_DEBUG) else {
            eprintln!("skipped: no js-debug on this machine");
            return;
        };
        let (tx, _rx) = channel();
        let server = Server::start(&adapter, None, tx, std::sync::Arc::new(|| {}), true).unwrap();
        match server.address() {
            Address::Tcp(host, port) => assert!(host == "127.0.0.1" && *port != 0),
            other => panic!("{other:?}"),
        }
        let mut stream = server.connect().unwrap();
        let request =
            r#"{"seq":1,"type":"request","command":"initialize","arguments":{"adapterID":"x"}}"#;
        stream
            .writer
            .write_all(&crate::transport::frame(request))
            .unwrap();
        let mut reader = BufReader::new(stream.reader);
        let body = crate::transport::read_message(&mut reader)
            .unwrap()
            .unwrap();
        assert!(body.contains(r#""command":"initialize""#), "{body}");
        assert!(body.contains(r#""success":true"#), "{body}");
        stream.closer.close();
    }

    #[cfg(unix)]
    #[test]
    fn the_sockets_folder_is_the_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        // `/tmp` stands where the usual folders' paths are too long.
        let folder = socket_folder().expect("a folder for the socket");
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(folder.join("dap").as_os_str().len() <= SOCKET_PATH_LIMIT);
        std::fs::remove_dir_all(folder).unwrap();
        // A base too long for a socket's name gives no folder there.
        let long = tempfile::tempdir().unwrap();
        let deep = long.path().join("x".repeat(SOCKET_PATH_LIMIT));
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(socket_folder_in(&deep), None);
        let short = socket_folder_in(std::path::Path::new("/tmp")).unwrap();
        assert!(short.starts_with("/tmp"));
        std::fs::remove_dir_all(short).unwrap();
    }
}
