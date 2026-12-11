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
//! Every other type of the web languages (`npm`, `vitest`, `jest`,
//! `mocha`, and a `node` row passing `--test`) is debugged as the command
//! line its run starts (`RunConfig::command`, `weep-run`'s), under Node
//! ([`debug_command`]): js-debug follows every Node process the command
//! starts, a script's or a runner's workers.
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
/// string split as a shell splits it (`weep-run`'s reading of every web
/// row's lists).
fn options(config: &RunConfig, key: &str) -> Vec<String> {
    weep_run::node::words(config, key, &|s| s.to_string())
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
/// (`workingDir`, `environmentFile`, `environment`, the `$..$` variables:
/// `RunConfig::place`, what every type shares).
fn folder_and_environment(config: &RunConfig, cx: &Context) -> (PathBuf, Vec<(String, String)>) {
    config.place(cx.root, cx.env_file, None)
}

/// Whether a row of this type is debugged as the command line its run
/// starts ([`debug_command`]) rather than by a launch of js-debug's own:
/// any type of the web languages but the three above, and a `node` row
/// that runs Node's own test runner.
fn as_command(config: &RunConfig) -> bool {
    match config.kind.as_str() {
        NODE => weep_run::node::passes_test(config),
        NODE_ATTACH | BROWSER => false,
        _ => true,
    }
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
    if as_command(config) {
        // `weep-run` makes the command (an `npm` row's package manager, a
        // test row's runner, name pattern and file) and says what it lacks.
        let command = config.command(cx.root, cx.env_file)?;
        return Ok(debug_command(name, &command, cx.skip_dependencies));
    }
    let (cwd, env) = folder_and_environment(config, cx);
    let skip = skip_files(cx.skip_dependencies);
    match config.kind.as_str() {
        NODE => {
            // The fields a run of the row reads, read the same way.
            let home = weep_toolchain::home();
            let x = |s: &str| weep_run::config::expand_variables(s, cx.root, home.as_deref());
            let fields = weep_run::node::node_fields(config, &x);
            let file = fields.file.ok_or_else(|| format!("'{name}' has no file"))?;
            let runtime = match fields.executable {
                Some(path) => Some(resolve(&path, &cwd)),
                None => js::node(&cwd),
            };
            Ok(js::node_launch(&NodeLaunch {
                name: name.clone(),
                program: Some(resolve(&file, &cwd)),
                args: fields.app_options,
                runtime,
                runtime_args: fields.node_options,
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
/// and every Node process it starts is debugged. A bare program (`npm`,
/// `node`) is the one a run would start: under the workspace's Node.js
/// toolchain, whose `PATH` is set unless the row sets its own
/// (`weep_toolchain::resolve`, as `Run::spawn` does).
pub fn debug_command(name: &str, command: &weep_run::Command, skip_dependencies: bool) -> Start {
    let resolved =
        weep_toolchain::resolve(Path::new(&command.program), &command.args, &command.cwd);
    let mut env: Vec<(String, String)> = resolved
        .env
        .iter()
        .filter(|(k, _)| !command.env.iter().any(|(own, _)| k == own.as_str()))
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .collect();
    env.extend(command.env.iter().cloned());
    js::command_under_node(
        name,
        &resolved.program,
        &command.args,
        &command.cwd,
        &env,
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
        // Joined as the row's folder is: the platform's separator between.
        let app = Path::new("/w").join("app");
        assert_eq!(a["program"], json!(app.join("src/server.js")));
        assert_eq!(a["cwd"], json!(app));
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
        assert_eq!(a["program"], json!(Path::new("/w").join("a.js")));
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
        assert!(matches!(&by_pid, Start::Configured(c) if c.before.last()
                .is_some_and(|script| script.contains("const pid = 4242,"))));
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
        assert_eq!(a["webRoot"], json!(root.join("public")));
        assert_eq!(
            a["userDataDir"],
            json!(Path::new("/c/weep").join("browser-profiles").join("chrome"))
        );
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

    /// The web pack's merge: an `npm` row, a test runner's row and Node's
    /// own test runner's are debugged as the command a run of them starts.
    #[test]
    fn the_other_web_rows_are_debugged_as_their_runs_command() {
        let dir = std::env::temp_dir().join(format!("weep-js-debug-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.as_path();
        std::fs::write(root.join("package.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join("node_modules/vitest")).unwrap();
        std::fs::write(root.join("node_modules/vitest/vitest.mjs"), "").unwrap();
        let command_of = |text: &str| {
            let (attach, a) = arguments(start(&row(text), &cx(root)).unwrap());
            assert!(!attach);
            assert_eq!(a.get("program"), None, "{a}");
            (a["runtimeExecutable"].clone(), a["runtimeArgs"].clone(), a)
        };
        let (program, args, a) = command_of(
            r#"{"type": "npm", "name": "dev", "scripts": "dev", "commandArguments": "--port 1",
                "environment": {"MODE": "dev"}}"#,
        );
        assert_eq!(program, json!("npm"));
        assert_eq!(args, json!(["run", "dev", "--", "--port", "1"]));
        assert_eq!(a["cwd"], json!(root));
        assert_eq!(a["env"]["MODE"], json!("dev"));
        assert_eq!(a["autoAttachChildProcesses"], json!(true));
        let entry = root.join("node_modules/vitest/vitest.mjs");
        let file = root.join("a.test.ts");
        let (program, args, _) = command_of(
            r#"{"type": "vitest", "name": "adds", "file": "a.test.ts", "testNames": ["adds"]}"#,
        );
        assert_eq!(program, json!("node"));
        let args: Vec<String> = serde_json::from_value(args).unwrap();
        // As paths: the runner's entry is joined part by part.
        assert_eq!(
            (Path::new(&args[0]), args[1].as_str()),
            (entry.as_path(), "--run")
        );
        assert!(args[2].starts_with("--testNamePattern=^ ?adds"), "{args:?}");
        assert_eq!(args[3], file.display().to_string());
        let (program, args, _) = command_of(
            r#"{"type": "node", "name": "t", "file": "a.test.js", "nodeOptions": ["--test"]}"#,
        );
        assert_eq!(program, json!("node"));
        assert_eq!(args, json!(["--test", root.join("a.test.js")]));
        // What the run would say is said: Jest is not installed here.
        let error = start(
            &row(r#"{"type": "jest", "name": "j", "file": "a.test.js"}"#),
            &cx(root),
        )
        .unwrap_err();
        assert!(error.contains("jest is not installed"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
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
