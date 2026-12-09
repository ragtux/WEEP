//! vscode-js-debug's configurations (web pack, `docs/web/debug.md`): what
//! `launch` and `attach` take for Node and for the Chromium browsers, as
//! [`Start`]s. The option names are js-debug's (its `OPTIONS.md`); each
//! was tried against the real adapter (`tests/js.rs`).
//!
//! js-debug's first session is a parent only. A launched Node process, and
//! every Node process that one starts (js-debug puts its bootloader into
//! `NODE_OPTIONS`, so an `npm` script's or a test runner's children attach
//! too: `autoAttachChildProcesses`), a worker and each browser target get
//! a session of their own through `startDebugging` (`tree.rs`).
//!
//! Source maps are the adapter's: a breakpoint in a `.ts` file is sent
//! with the file's own path and bound where the map says.

use crate::{Configuration, Start};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// js-debug's `type` for Node and for the two browsers it drives.
pub const NODE: &str = "pwa-node";
pub const CHROME: &str = "pwa-chrome";
pub const EDGE: &str = "pwa-msedge";

/// js-debug's own default `skipFiles`: Node's internals are stepped over.
pub const NODE_INTERNALS: &str = "<node_internals>/**";

/// A Node program to launch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeLaunch {
    /// The session's name (the configuration's), which js-debug puts in
    /// its children's.
    pub name: String,
    /// The script (`program`); none when [`NodeLaunch::runtime`] with its
    /// arguments is the whole command.
    pub program: Option<PathBuf>,
    /// The script's arguments.
    pub args: Vec<String>,
    /// `runtimeExecutable`: the `node` to run, or any program whose Node
    /// children are to be debugged (`npm`, a test runner).
    pub runtime: Option<PathBuf>,
    /// `runtimeArgs`: what goes before the script (`--import tsx`,
    /// `run test`).
    pub runtime_args: Vec<String>,
    pub cwd: PathBuf,
    /// The workspace's root: where compiled files and their source maps
    /// are looked for, packages aside. Empty: [`NodeLaunch::cwd`].
    pub root: PathBuf,
    pub env: Vec<(String, String)>,
    pub stop_on_entry: bool,
    /// `skipFiles`: globs of files to step over and leave out of stacks.
    pub skip_files: Vec<String>,
}

fn common(kind: &str, request: &str, name: &str, skip_files: &[String]) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("type".into(), json!(kind));
    m.insert("request".into(), json!(request));
    m.insert("name".into(), json!(name));
    m.insert("skipFiles".into(), json!(skip_files));
    m.insert("sourceMaps".into(), json!(true));
    m
}

/// Where compiled JavaScript and its maps are, for a breakpoint set in a
/// source to bind before the compiled file runs. js-debug's defaults
/// (`outFiles`, `resolveSourceMapLocations`, `rootPath`, the path
/// overrides) all say `${workspaceFolder}`, which VS Code fills in through
/// the adapter's `__workspaceFolder`: so does WEEP. Seen with 1.117.0:
/// without it a breakpoint in a compiled file's source never binds, with
/// `outFiles` and `rootPath` spelled out or not (the breakpoint predictor
/// finds no file), and with it the defaults do.
fn source_maps(m: &mut Map<String, Value>, root: &Path) {
    m.insert("__workspaceFolder".into(), json!(root));
}

fn configured(attach: bool, arguments: Map<String, Value>, cwd: &Path) -> Start {
    Start::Configured(Configuration {
        attach,
        arguments: Value::Object(arguments),
        cwd: cwd.to_path_buf(),
        before: Vec::new(),
    })
}

/// `launch` of a Node program. The process's stdout and stderr are
/// captured as they are written (`outputCapture: std`), not only what the
/// console API prints; child processes are debugged too.
pub fn node_launch(launch: &NodeLaunch) -> Start {
    let mut m = common(NODE, "launch", &launch.name, &launch.skip_files);
    if let Some(program) = &launch.program {
        m.insert("program".into(), json!(program));
    }
    m.insert("args".into(), json!(launch.args));
    if let Some(runtime) = &launch.runtime {
        m.insert("runtimeExecutable".into(), json!(runtime));
    }
    m.insert("runtimeArgs".into(), json!(launch.runtime_args));
    m.insert("cwd".into(), json!(launch.cwd));
    let root = if launch.root.as_os_str().is_empty() {
        &launch.cwd
    } else {
        &launch.root
    };
    source_maps(&mut m, root);
    let env: Map<String, Value> = launch
        .env
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    m.insert("env".into(), Value::Object(env));
    m.insert("stopOnEntry".into(), json!(launch.stop_on_entry));
    m.insert("console".into(), json!("internalConsole"));
    m.insert("outputCapture".into(), json!("std"));
    m.insert("autoAttachChildProcesses".into(), json!(true));
    configured(false, m, &launch.cwd)
}

/// "Debug this command line under Node": `program` with `args` is started
/// as it is, and every Node process it starts is debugged (an `npm` script,
/// a test runner's workers). The package and the test rows' debug.
pub fn command_under_node(
    name: &str,
    program: &Path,
    args: &[String],
    cwd: &Path,
    env: &[(String, String)],
    skip_files: &[String],
) -> Start {
    node_launch(&NodeLaunch {
        name: name.to_string(),
        program: None,
        args: Vec::new(),
        runtime: Some(program.to_path_buf()),
        runtime_args: args.to_vec(),
        cwd: cwd.to_path_buf(),
        root: cwd.to_path_buf(),
        env: env.to_vec(),
        stop_on_entry: false,
        skip_files: skip_files.to_vec(),
    })
}

/// `attach` to a Node process listening for an inspector (`node
/// --inspect[=host:port]`).
pub fn node_attach_port(
    name: &str,
    host: &str,
    port: u16,
    cwd: &Path,
    skip_files: &[String],
) -> Start {
    let mut m = common(NODE, "attach", name, skip_files);
    m.insert("address".into(), json!(host));
    m.insert("port".into(), json!(port));
    m.insert("cwd".into(), json!(cwd));
    source_maps(&mut m, cwd);
    m.insert("continueOnAttach".into(), json!(true));
    m.insert("attachExistingChildren".into(), json!(true));
    configured(true, m, cwd)
}

/// The port a Node process's inspector listens on when it is turned on
/// from outside (Node's default; a process started with
/// `--inspect-port` has its own, which a `weep.port` row names).
pub const INSPECTOR_PORT: u16 = 9229;

/// `attach` to a running Node process by its id. The adapter's `processId`
/// is VS Code's to resolve, not the DAP server's (seen with 1.117.0: it
/// connects to port 9229 and finds nothing), so WEEP does what VS Code
/// does: Node's own `process._debugProcess(pid)` turns the process's
/// inspector on (SIGUSR1 on Unix, a debug event on Windows), run by
/// `node` before the session starts; then the port is attached to. One
/// process at a time can be attached this way: the port is Node's fixed
/// default.
///
/// The port being fixed, the process that answers on it is checked
/// ([`ATTACH_CHECK`]): a port another process holds is refused before
/// anything is signalled, and the inspector that opens is asked its
/// process id; any other than `pid` is refused.
pub fn node_attach_pid(name: &str, pid: u32, cwd: &Path, skip_files: &[String]) -> Start {
    let start = node_attach_port(name, "127.0.0.1", INSPECTOR_PORT, cwd, skip_files);
    let node = node(cwd).unwrap_or_else(|| PathBuf::from("node"));
    match start {
        Start::Configured(mut configuration) => {
            configuration.before = vec![
                node.display().to_string(),
                "-e".into(),
                attach_check(pid, INSPECTOR_PORT),
            ];
            Start::Configured(configuration)
        }
        other => other,
    }
}

/// What `node -e` runs before an attach by process id: asks whoever
/// listens on 127.0.0.1:`__PORT__` (only there, never another host) for
/// its process id through the inspector's own protocol (`/json/list`,
/// then `Runtime.evaluate` of `process.pid` on its WebSocket). The asked
/// process already listening is attached to as it is; another process
/// listening is refused; nobody listening, the process's inspector is
/// turned on (`process._debugProcess`), waited for and asked the same.
/// It ends 0 to go on, else 1 with the reason on stderr (the first line
/// is the session's failure). A Node without a WebSocket client (before
/// 22) cannot ask: it goes on with the port's having been free.
/// (estimate: the 5 s wait for the inspector and its answer; the words.)
const ATTACH_CHECK: &str = r#"
const net = require('net'), http = require('http');
const pid = __PID__, port = __PORT__, host = '127.0.0.1';
const fail = (m) => { process.stderr.write(m + '\n'); process.exit(1); };
const deadline = Date.now() + 5000;
function list(then, none) {
  const req = http.get({ host, port, path: '/json/list', timeout: 2000 }, (res) => {
    let body = '';
    res.on('data', (d) => (body += d));
    res.on('end', () => {
      let url;
      try { url = (JSON.parse(body)[0] || {}).webSocketDebuggerUrl; } catch (e) {}
      if (!url || !url.startsWith('ws://' + host + ':' + port + '/')) {
        fail('port ' + port + ' is taken by something other than a Node inspector');
      }
      then(url);
    });
  });
  req.on('timeout', () => req.destroy());
  req.on('error', none);
}
function owner(url, then) {
  if (typeof WebSocket !== 'function') return then(undefined);
  const ws = new WebSocket(url);
  const timer = setTimeout(() => fail('the inspector on port ' + port + ' did not answer'), Math.max(deadline - Date.now(), 1000));
  ws.onopen = () => ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: 'process.pid' } }));
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id !== 1) return;
    clearTimeout(timer);
    ws.close();
    then(m.result && m.result.result && m.result.result.value);
  };
  ws.onerror = () => fail('the inspector on port ' + port + ' could not be asked');
}
function check(url, signalled) {
  owner(url, (got) => {
    if (got === undefined && signalled) process.exit(0);
    if (got === pid) process.exit(0);
    fail('port ' + port + ' is taken by ' + (got === undefined ? 'another process' : 'process ' + got) + ', not ' + pid);
  });
}
function wait() {
  list((url) => check(url, true), () => {
    if (Date.now() > deadline) fail('process ' + pid + ' did not open its inspector on port ' + port);
    setTimeout(wait, 100);
  });
}
list((url) => check(url, false), () => {
  try { process._debugProcess(pid); } catch (e) { fail('process ' + pid + ': ' + e.message); }
  wait();
});
"#;

/// [`ATTACH_CHECK`] for one process and port.
fn attach_check(pid: u32, port: u16) -> String {
    ATTACH_CHECK
        .replace("__PID__", &pid.to_string())
        .replace("__PORT__", &port.to_string())
}

/// Whether a process's program is Node itself, by its name ("node",
/// "nodejs", with or without a folder and `.exe`).
pub fn is_node(process: &str) -> bool {
    let file = process
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(process)
        .to_ascii_lowercase();
    let stem = file.strip_suffix(".exe").unwrap_or(&file);
    stem == "node" || stem == "nodejs"
}

/// The browsers js-debug drives over the DevTools protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Edge,
}

impl Browser {
    /// Fleet's `browserKind` ("Currently only 'chrome' is supported";
    /// `edge` is WEEP's reading of js-debug's second type).
    pub fn parse(kind: &str) -> Option<Browser> {
        match kind {
            "chrome" | "chromium" => Some(Browser::Chrome),
            "edge" | "msedge" => Some(Browser::Edge),
            _ => None,
        }
    }

    fn kind(self) -> &'static str {
        match self {
            Browser::Chrome => CHROME,
            Browser::Edge => EDGE,
        }
    }

    /// The program names looked for on `PATH`, in a folder's order.
    pub fn programs(self) -> &'static [&'static str] {
        match self {
            Browser::Chrome => &[
                "google-chrome-stable",
                "google-chrome",
                "chromium",
                "chromium-browser",
                "chrome",
            ],
            Browser::Edge => &["microsoft-edge-stable", "microsoft-edge", "msedge"],
        }
    }

    /// Where the browser is installed outside `PATH` (macOS's
    /// applications, Windows's program folders).
    fn places(self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if cfg!(target_os = "macos") {
            let apps: &[&str] = match self {
                Browser::Chrome => &[
                    "Google Chrome.app/Contents/MacOS/Google Chrome",
                    "Chromium.app/Contents/MacOS/Chromium",
                ],
                Browser::Edge => &["Microsoft Edge.app/Contents/MacOS/Microsoft Edge"],
            };
            for app in apps {
                out.push(Path::new("/Applications").join(app));
                if let Some(home) = std::env::var_os("HOME") {
                    out.push(Path::new(&home).join("Applications").join(app));
                }
            }
        }
        if cfg!(windows) {
            let tail = match self {
                Browser::Chrome => "Google\\Chrome\\Application\\chrome.exe",
                Browser::Edge => "Microsoft\\Edge\\Application\\msedge.exe",
            };
            for var in ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"] {
                if let Some(base) = std::env::var_os(var) {
                    out.push(Path::new(&base).join(tail));
                }
            }
        }
        out
    }

    /// The browser on this machine: found, never downloaded. The user's
    /// own choice wins: the row's `browserExecutablePath` (its caller's),
    /// then `PATH` in its order, so a Chromium in a folder before Chrome's
    /// is the one started (`google-chrome-stable` before `chromium` only
    /// within one folder), then the usual install places outside `PATH`.
    /// WebStorm starts its configured browser, "First listed" or a custom
    /// path (the probe's `02-run-tools.md`, 5.4). js-debug's own lookup is
    /// never asked: what is found goes as `runtimeExecutable`.
    pub fn find(self) -> Option<PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
        first_in(&folders, self.programs())
            .or_else(|| self.places().into_iter().find(|p| p.is_file()))
    }

    /// What to say when there is none.
    pub fn missing(self) -> String {
        let name = match self {
            Browser::Chrome => "Chrome or Chromium",
            Browser::Edge => "Microsoft Edge",
        };
        format!(
            "Debugging in a browser needs {name} on this machine ({} on PATH); WEEP downloads none. \
             Or name one in the configuration's browserExecutablePath.",
            self.programs().join(", ")
        )
    }
}

/// The first of `programs` in `folders`, the folders' order before the
/// names'.
fn first_in(folders: &[PathBuf], programs: &[&str]) -> Option<PathBuf> {
    folders.iter().find_map(|dir| {
        programs.iter().find_map(|name| {
            let file = match cfg!(windows) {
                true => dir.join(format!("{name}.exe")),
                false => dir.join(name),
            };
            file.is_file().then_some(file)
        })
    })
}

/// A browser to launch on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserLaunch {
    pub name: String,
    pub browser: Browser,
    pub url: String,
    /// The folder the page's files are served from (`webRoot`): the
    /// workspace's, unless the configuration says.
    pub web_root: PathBuf,
    /// The browser's program (`runtimeExecutable`).
    pub executable: PathBuf,
    /// The profile the browser runs with (`userDataDir`): never the
    /// user's own, which a browser refuses to debug.
    pub user_data_dir: PathBuf,
    /// More command line options (`runtimeArgs`).
    pub args: Vec<String>,
    /// The browser's environment, over the adapter's own (`env`).
    pub env: Vec<(String, String)>,
    pub skip_files: Vec<String>,
}

/// `launch` of a browser on a URL.
pub fn browser_launch(launch: &BrowserLaunch) -> Start {
    let mut m = common(
        launch.browser.kind(),
        "launch",
        &launch.name,
        &launch.skip_files,
    );
    m.insert("url".into(), json!(launch.url));
    m.insert("webRoot".into(), json!(launch.web_root));
    source_maps(&mut m, &launch.web_root);
    m.insert("runtimeExecutable".into(), json!(launch.executable));
    m.insert("runtimeArgs".into(), json!(launch.args));
    m.insert("userDataDir".into(), json!(launch.user_data_dir));
    let env: Map<String, Value> = launch
        .env
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    m.insert("env".into(), Value::Object(env));
    // The browser goes with the session, not only its tab.
    m.insert("cleanUp".into(), json!("wholeBrowser"));
    configured(false, m, &launch.web_root)
}

/// `attach` to a browser started with `--remote-debugging-port`.
pub fn browser_attach(
    name: &str,
    browser: Browser,
    host: &str,
    port: u16,
    url: Option<&str>,
    web_root: &Path,
    skip_files: &[String],
) -> Start {
    let mut m = common(browser.kind(), "attach", name, skip_files);
    m.insert("address".into(), json!(host));
    m.insert("port".into(), json!(port));
    if let Some(url) = url.filter(|u| !u.is_empty()) {
        m.insert("urlFilter".into(), json!(url));
    }
    m.insert("webRoot".into(), json!(web_root));
    configured(true, m, web_root)
}

/// The `node` for processes in `dir`, unless a configuration names
/// another: the Node.js toolchain chosen (or pinned) for the workspace
/// that holds `dir`, else the `node` on `PATH`
/// (`weep_toolchain::node::runtime`). `None` when there is none. Its
/// environment reaches the debuggee through the adapter's server, which
/// starts under the same toolchain (`Server::start`).
pub fn node(dir: &Path) -> Option<PathBuf> {
    let runtime = weep_toolchain::node::runtime(dir);
    runtime.node.is_absolute().then_some(runtime.node)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(start: Start) -> (bool, Value) {
        match start {
            Start::Configured(c) => (c.attach, c.arguments),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_node_launch_is_js_debugs() {
        let start = node_launch(&NodeLaunch {
            name: "main".into(),
            program: Some("/w/src/main.ts".into()),
            args: vec!["--port".into(), "1".into()],
            runtime: Some("/usr/bin/node".into()),
            runtime_args: vec!["--import".into(), "tsx".into()],
            cwd: "/w/app".into(),
            root: "/w".into(),
            env: vec![("A".into(), "1".into())],
            stop_on_entry: true,
            skip_files: vec![NODE_INTERNALS.into()],
        });
        assert_eq!(start.cwd(), Some(Path::new("/w/app")));
        assert!(!start.is_attach());
        let (attach, a) = arguments(start);
        assert!(!attach);
        assert_eq!(
            a,
            json!({
                "type": "pwa-node", "request": "launch", "name": "main",
                "program": "/w/src/main.ts", "args": ["--port", "1"],
                "runtimeExecutable": "/usr/bin/node", "runtimeArgs": ["--import", "tsx"],
                "cwd": "/w/app", "env": {"A": "1"}, "stopOnEntry": true,
                "__workspaceFolder": "/w",
                "skipFiles": ["<node_internals>/**"], "sourceMaps": true,
                "console": "internalConsole", "outputCapture": "std",
                "autoAttachChildProcesses": true,
            })
        );
    }

    #[test]
    fn a_command_under_node_has_no_program() {
        let start = command_under_node(
            "test",
            Path::new("npm"),
            &["run".into(), "test".into()],
            Path::new("/w"),
            &[],
            &[],
        );
        let (_, a) = arguments(start);
        assert_eq!(a["runtimeExecutable"], json!("npm"));
        assert_eq!(a["runtimeArgs"], json!(["run", "test"]));
        assert_eq!(a.get("program"), None);
        assert_eq!(a["autoAttachChildProcesses"], json!(true));
    }

    #[test]
    fn attaching_names_a_port_or_a_process() {
        let (attach, a) = arguments(node_attach_port(
            "a",
            "127.0.0.1",
            9229,
            Path::new("/w"),
            &[],
        ));
        assert!(attach);
        assert_eq!(a["request"], json!("attach"));
        assert_eq!(a["port"], json!(9229));
        assert_eq!(a["address"], json!("127.0.0.1"));
        // A process id: its inspector turned on first, then Node's port.
        let start = node_attach_pid("a", 4242, Path::new("/w"), &[]);
        assert!(start.is_attach());
        match &start {
            Start::Configured(c) => {
                assert_eq!(c.before[1], "-e");
                assert!(c.before[2].contains("const pid = 4242, port = 9229,"));
                assert!(c.before[2].contains("process._debugProcess(pid)"));
                assert!(!c.before[2].contains("__"));
                assert!(c.before[0].contains("node"));
            }
            other => panic!("{other:?}"),
        }
        let (_, a) = arguments(start);
        assert_eq!(a["port"], json!(9229));
        assert_eq!(a.get("processId"), None);
    }

    #[test]
    fn a_browser_runs_on_a_profile_of_its_own() {
        let (attach, a) = arguments(browser_launch(&BrowserLaunch {
            name: "page".into(),
            browser: Browser::Chrome,
            url: "http://localhost:5173/".into(),
            web_root: "/w".into(),
            executable: "/usr/bin/chromium".into(),
            user_data_dir: "/c/browser".into(),
            args: vec!["--headless=new".into()],
            env: vec![("HOME".into(), "/scratch".into())],
            skip_files: vec![],
        }));
        assert!(!attach);
        assert_eq!(a["type"], json!("pwa-chrome"));
        assert_eq!(a["userDataDir"], json!("/c/browser"));
        assert_eq!(a["runtimeExecutable"], json!("/usr/bin/chromium"));
        assert_eq!(a["webRoot"], json!("/w"));
        assert_eq!(a["runtimeArgs"], json!(["--headless=new"]));
        assert_eq!(a["env"], json!({"HOME": "/scratch"}));
        let (attach, a) = arguments(browser_attach(
            "page",
            Browser::Edge,
            "localhost",
            9222,
            Some("http://localhost:5173/*"),
            Path::new("/w"),
            &[],
        ));
        assert!(attach);
        assert_eq!(a["type"], json!("pwa-msedge"));
        assert_eq!(a["urlFilter"], json!("http://localhost:5173/*"));
    }

    #[test]
    fn browsers_are_named_as_fleet_names_them() {
        assert_eq!(Browser::parse("chrome"), Some(Browser::Chrome));
        assert_eq!(Browser::parse("edge"), Some(Browser::Edge));
        assert_eq!(Browser::parse("firefox"), None);
        assert!(Browser::Chrome.missing().contains("chromium"));
    }

    #[test]
    fn a_browser_earlier_on_path_wins() {
        let root = std::env::temp_dir().join(format!("weep-browsers-{}", std::process::id()));
        let (first, second) = (root.join("a"), root.join("b"));
        let exe = |name: &str| match cfg!(windows) {
            true => format!("{name}.exe"),
            false => name.to_string(),
        };
        for (dir, name) in [(&first, "chromium"), (&second, "google-chrome-stable")] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(exe(name)), "").unwrap();
        }
        let programs = Browser::Chrome.programs();
        let folders = [first.clone(), second.clone()];
        assert_eq!(
            first_in(&folders, programs),
            Some(first.join(exe("chromium")))
        );
        let folders = [second.clone(), first.clone()];
        assert_eq!(
            first_in(&folders, programs),
            Some(second.join(exe("google-chrome-stable")))
        );
        // Within one folder, the names' order.
        std::fs::write(first.join(exe("google-chrome")), "").unwrap();
        assert_eq!(
            first_in(std::slice::from_ref(&first), programs),
            Some(first.join(exe("google-chrome")))
        );
        assert_eq!(first_in(&[root.join("none")], programs), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
