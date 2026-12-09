//! What a run.json row is to vscode-js-debug (web pack,
//! `docs/web/debug.md`): Fleet's `node`, `nodeAttach` and `browser` rows as
//! the adapter's launch and attach (`weep_dap::js`), by Fleet's field names
//! (read out of Fleet 1.48's `documentation.yaml`, `docs/web/debug.md`,
//! "The run.json types"):
//!
//! | type | Fleet's fields | WEEP's own |
//! |---|---|---|
//! | `node` | `file`, `nodeOptions`, `appOptions`, `nodeExecutablePath` | |
//! | `nodeAttach` | `pid`, `kind` | `weep.port`, `weep.host` |
//! | `browser` | `url`, `commandLineOptions`, `browserKind`, `browserExecutablePath` | `weep.port`, `weep.host`, `weep.webRoot` |
//!
//! with every row's `workingDir`, `environment` and `environmentFile`.
//! Fleet's `nodeAttach` names a process; attaching to a port, and to a
//! browser already running, are WEEP's own, under `weep.` keys.
//!
//! Plain functions, tested below; `pack.rs` reaches them by the adapter's
//! name, `workspace/debug.rs` starts what they return.

use serde_json::Value;
use std::path::{Path, PathBuf};
use weep_dap::js::{self, Browser, BrowserLaunch, NodeLaunch};
use weep_dap::Start;
use weep_run::RunConfig;

/// Fleet's run.json types this adapter debugs.
pub const NODE: &str = "node";
pub const NODE_ATTACH: &str = "nodeAttach";
pub const BROWSER: &str = "browser";

/// What a start needs beside the row.
pub struct Context<'a> {
    /// The workspace's root.
    pub root: &'a Path,
    /// `run.environmentFile`, read when the row names none.
    pub env_file: Option<&'a Path>,
    /// WEEP's config folder: the debugged browser's profile lives there.
    pub config_dir: Option<&'a Path>,
    /// `weep.debugger.skipDependenciesInStepping`.
    pub skip_dependencies: bool,
}

/// js-debug's `skipFiles`: Node's own code always (the adapter's default,
/// and what stepping "into" a `require` would otherwise show), and the
/// packages under `node_modules` when the step filter's setting says.
pub fn skip_files(skip_dependencies: bool) -> Vec<String> {
    let mut out = vec![js::NODE_INTERNALS.to_string()];
    if skip_dependencies {
        out.push("**/node_modules/**".to_string());
    }
    out
}

/// A field that is a list of options: Fleet's array of strings, or one
/// string split at spaces.
fn options(config: &RunConfig, key: &str) -> Vec<String> {
    match config.rest.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(Value::String(text)) => text.split_whitespace().map(str::to_string).collect(),
        _ => Vec::new(),
    }
}

fn text<'a>(config: &'a RunConfig, key: &str) -> Option<&'a str> {
    config
        .rest
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}

fn number(config: &RunConfig, key: &str) -> Option<u64> {
    match config.rest.get(key)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The row's folder and environment, as a run of it resolves them
/// (`workingDir`, `environmentFile`, `environment`, the `$..$` variables).
// web pack merge: lane `package` makes `weep-run` resolve `node` rows itself
// (`RunConfig::command`); take the folder and environment from there.
fn folder_and_environment(
    config: &RunConfig,
    cx: &Context,
) -> Result<(PathBuf, Vec<(String, String)>), String> {
    let mut plain = config.clone();
    plain.kind = "command".into();
    plain.program = Some("node".into());
    plain.args.clear();
    let command = plain.command(cx.root, cx.env_file)?;
    Ok((command.cwd, command.env))
}

/// A path of the row: absolute, or relative to the row's folder.
fn resolve(path: &str, cwd: &Path) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

/// The debug session a row of one of the three types starts, or why not.
pub fn start(config: &RunConfig, cx: &Context) -> Result<Start, String> {
    let name = &config.name;
    let (cwd, env) = folder_and_environment(config, cx)?;
    let skip = skip_files(cx.skip_dependencies);
    match config.kind.as_str() {
        NODE => {
            let file = text(config, "file").ok_or_else(|| format!("'{name}' has no file"))?;
            let runtime = match text(config, "nodeExecutablePath") {
                Some(path) => Some(resolve(path, &cwd)),
                None => js::node(cx.root),
            };
            Ok(js::node_launch(&NodeLaunch {
                name: name.clone(),
                program: Some(resolve(file, &cwd)),
                args: options(config, "appOptions"),
                runtime,
                runtime_args: options(config, "nodeOptions"),
                cwd,
                root: cx.root.to_path_buf(),
                env,
                stop_on_entry: false,
                skip_files: skip,
            }))
        }
        NODE_ATTACH => {
            // Fleet's `kind`: "Kind of process to attach", `node` unless said.
            if let Some(kind) = text(config, "kind").filter(|k| *k != "node") {
                return Err(format!(
                    "WEEP attaches to node processes, not '{kind}' ('{name}')"
                ));
            }
            if let Some(port) = number(config, "weep.port") {
                let port =
                    u16::try_from(port).map_err(|_| format!("'{name}': {port} is no port"))?;
                let host = text(config, "weep.host").unwrap_or("127.0.0.1");
                return Ok(js::node_attach_port(name, host, port, &cwd, &skip));
            }
            let pid = number(config, "pid")
                .and_then(|p| u32::try_from(p).ok())
                .ok_or_else(|| format!("'{name}' has no pid (or weep.port)"))?;
            Ok(js::node_attach_pid(name, pid, &cwd, &skip))
        }
        BROWSER => {
            let kind = text(config, "browserKind").unwrap_or("chrome");
            let browser = Browser::parse(kind).ok_or_else(|| {
                format!("WEEP debugs in chrome and edge, not '{kind}' ('{name}')")
            })?;
            let web_root = match text(config, "weep.webRoot") {
                Some(dir) => resolve(dir, &cwd),
                None => cwd.clone(),
            };
            let url = text(config, "url");
            if let Some(port) = number(config, "weep.port") {
                let port =
                    u16::try_from(port).map_err(|_| format!("'{name}': {port} is no port"))?;
                let host = text(config, "weep.host").unwrap_or("127.0.0.1");
                return Ok(js::browser_attach(
                    name, browser, host, port, url, &web_root, &skip,
                ));
            }
            let url = url.ok_or_else(|| format!("'{name}' has no url"))?;
            let executable = match text(config, "browserExecutablePath") {
                Some(path) => resolve(path, &cwd),
                None => browser.find().ok_or_else(|| browser.missing())?,
            };
            Ok(js::browser_launch(&BrowserLaunch {
                name: name.clone(),
                browser,
                url: url.to_string(),
                web_root,
                executable,
                user_data_dir: browser_profile(cx.config_dir, kind),
                args: options(config, "commandLineOptions"),
                env,
                skip_files: skip,
            }))
        }
        other => Err(format!(
            "WEEP cannot debug '{other}' configurations ('{name}')"
        )),
    }
}

/// The profile a debugged browser runs with: a folder of WEEP's own per
/// browser kind (`browser-profiles/<kind>` in its config folder), never
/// the user's profile (a browser refuses to be debugged on that one, and
/// a debug session has no business in it). Kept between sessions, so a
/// page's storage and the DevTools settings stay.
pub fn browser_profile(config_dir: Option<&Path>, kind: &str) -> PathBuf {
    let base = match config_dir {
        Some(dir) => dir.to_path_buf(),
        None => std::env::temp_dir().join("weep"),
    };
    base.join("browser-profiles").join(kind)
}

/// "Debug this command line under Node": the command is started as it is
/// and every Node process it starts is debugged.
// web pack merge: the `npm` rows (lane `package`) and the `vitest`, `jest`
// and `mocha` rows (lane `tests`) debug through this, with the command
// their own code resolves; `pack::debug_start` is where they are wired.
#[allow(dead_code)] // no caller until the merge
pub fn debug_command(name: &str, command: &weep_run::Command, skip_dependencies: bool) -> Start {
    js::command_under_node(
        name,
        Path::new(&command.program),
        &command.args,
        &command.cwd,
        &command.env,
        &skip_files(skip_dependencies),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(text: &str) -> RunConfig {
        serde_json::from_str(text).unwrap()
    }

    fn cx(root: &Path) -> Context<'_> {
        Context {
            root,
            env_file: None,
            config_dir: Some(Path::new("/c/weep")),
            skip_dependencies: false,
        }
    }

    fn arguments(start: Start) -> (bool, Value) {
        match start {
            Start::Configured(c) => (c.attach, c.arguments),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_node_row_launches_its_file_by_fleets_fields() {
        let config = row(
            r#"{"type": "node", "name": "server", "file": "src/server.js",
                "nodeOptions": ["--enable-source-maps"], "appOptions": ["--port", "8080"],
                "nodeExecutablePath": "/opt/node/bin/node", "workingDir": "app",
                "environment": {"MODE": "dev"}}"#,
        );
        let (attach, a) = arguments(start(&config, &cx(Path::new("/w"))).unwrap());
        assert!(!attach);
        assert_eq!(a["type"], json!("pwa-node"));
        assert_eq!(a["name"], json!("server"));
        assert_eq!(a["program"], json!("/w/app/src/server.js"));
        assert_eq!(a["cwd"], json!("/w/app"));
        assert_eq!(a["runtimeExecutable"], json!("/opt/node/bin/node"));
        assert_eq!(a["runtimeArgs"], json!(["--enable-source-maps"]));
        assert_eq!(a["args"], json!(["--port", "8080"]));
        assert_eq!(a["env"], json!({"MODE": "dev"}));
        assert_eq!(a["skipFiles"], json!(["<node_internals>/**"]));
        // Options written as one string are split.
        let config =
            row(r#"{"type": "node", "name": "x", "file": "a.js", "appOptions": "-a  -b"}"#);
        let (_, a) = arguments(start(&config, &cx(Path::new("/w"))).unwrap());
        assert_eq!(a["args"], json!(["-a", "-b"]));
        assert_eq!(a["program"], json!("/w/a.js"));
        let config = row(r#"{"type": "node", "name": "x"}"#);
        assert_eq!(
            start(&config, &cx(Path::new("/w"))).unwrap_err(),
            "'x' has no file"
        );
    }

    #[test]
    fn an_attach_row_names_a_process_or_a_port() {
        let root = Path::new("/w");
        let config = row(r#"{"type": "nodeAttach", "name": "a", "pid": 4242}"#);
        let by_pid = start(&config, &cx(root)).unwrap();
        assert!(
            matches!(&by_pid, Start::Configured(c) if c.before.last().map(String::as_str)
                == Some("process._debugProcess(4242)"))
        );
        let (attach, a) = arguments(by_pid);
        assert!(attach);
        assert_eq!(a["port"], json!(9229));
        let config = row(r#"{"type": "nodeAttach", "name": "a", "weep.port": 9229}"#);
        let (_, a) = arguments(start(&config, &cx(root)).unwrap());
        assert_eq!(
            (&a["port"], &a["address"]),
            (&json!(9229), &json!("127.0.0.1"))
        );
        let config = row(r#"{"type": "nodeAttach", "name": "a"}"#);
        assert_eq!(
            start(&config, &cx(root)).unwrap_err(),
            "'a' has no pid (or weep.port)"
        );
        let config = row(r#"{"type": "nodeAttach", "name": "a", "pid": 1, "kind": "deno"}"#);
        assert!(start(&config, &cx(root)).unwrap_err().contains("'deno'"));
        let config = row(r#"{"type": "nodeAttach", "name": "a", "weep.port": 99999}"#);
        assert_eq!(
            start(&config, &cx(root)).unwrap_err(),
            "'a': 99999 is no port"
        );
    }

    #[test]
    fn a_browser_row_runs_on_weeps_profile() {
        let root = Path::new("/w");
        let config = row(
            r#"{"type": "browser", "name": "page", "url": "http://localhost:5173/",
                "browserExecutablePath": "/usr/bin/chromium",
                "commandLineOptions": ["--headless=new"], "weep.webRoot": "public"}"#,
        );
        let (attach, a) = arguments(start(&config, &cx(root)).unwrap());
        assert!(!attach);
        assert_eq!(a["type"], json!("pwa-chrome"));
        assert_eq!(a["url"], json!("http://localhost:5173/"));
        assert_eq!(a["runtimeExecutable"], json!("/usr/bin/chromium"));
        assert_eq!(a["runtimeArgs"], json!(["--headless=new"]));
        assert_eq!(a["webRoot"], json!("/w/public"));
        assert_eq!(a["userDataDir"], json!("/c/weep/browser-profiles/chrome"));
        // Attached to by its debugging port, no browser is looked for.
        let config =
            row(r#"{"type": "browser", "name": "page", "browserKind": "edge", "weep.port": 9222}"#);
        let (attach, a) = arguments(start(&config, &cx(root)).unwrap());
        assert!(attach);
        assert_eq!(a["type"], json!("pwa-msedge"));
        assert_eq!(a["port"], json!(9222));
        let config = row(r#"{"type": "browser", "name": "page", "browserKind": "firefox"}"#);
        assert!(start(&config, &cx(root)).unwrap_err().contains("'firefox'"));
        let config = row(
            r#"{"type": "browser", "name": "page", "browserExecutablePath": "/usr/bin/chromium"}"#,
        );
        assert_eq!(start(&config, &cx(root)).unwrap_err(), "'page' has no url");
    }

    #[test]
    fn the_step_filters_setting_skips_the_packages() {
        assert_eq!(skip_files(false), vec!["<node_internals>/**"]);
        assert_eq!(
            skip_files(true),
            vec!["<node_internals>/**", "**/node_modules/**"]
        );
        let config = row(r#"{"type": "node", "name": "x", "file": "a.js"}"#);
        let mut context = cx(Path::new("/w"));
        context.skip_dependencies = true;
        let (_, a) = arguments(start(&config, &context).unwrap());
        assert_eq!(
            a["skipFiles"],
            json!(["<node_internals>/**", "**/node_modules/**"])
        );
    }

    #[test]
    fn a_command_line_is_debugged_as_it_is() {
        let command = weep_run::Command {
            program: "npm".into(),
            args: vec!["run".into(), "test".into()],
            cwd: PathBuf::from("/w"),
            env: vec![("CI".into(), "1".into())],
            display: "npm run test".into(),
        };
        let (attach, a) = arguments(debug_command("test", &command, false));
        assert!(!attach);
        assert_eq!(a["runtimeExecutable"], json!("npm"));
        assert_eq!(a["runtimeArgs"], json!(["run", "test"]));
        assert_eq!(a["env"], json!({"CI": "1"}));
        assert_eq!(a.get("program"), None);
    }

    #[test]
    fn the_profile_is_never_the_users() {
        assert_eq!(
            browser_profile(Some(Path::new("/c/weep")), "chrome"),
            PathBuf::from("/c/weep/browser-profiles/chrome")
        );
        assert!(browser_profile(None, "edge").ends_with("weep/browser-profiles/edge"));
    }
}
