//! The Node.js kind (the web pack, `docs/web/package.md`): the `node` on
//! `PATH` and the versions the version managers keep.
//!
//! **Found from files** ([`discover`]): each version in the folders of nvm
//! (`$NVM_DIR`, else `~/.nvm`: `versions/node/v*`), fnm (`$FNM_DIR`, else
//! `$XDG_DATA_HOME/fnm` or `~/.fnm`: `node-versions/v*/installation`),
//! Volta (`$VOLTA_HOME`, else `~/.volta`: `tools/image/node/*`), asdf
//! (`$ASDF_DATA_DIR`, else `~/.asdf`: `installs/nodejs/*`), mise
//! (`$MISE_DATA_DIR`, else `$XDG_DATA_HOME/mise`: `installs/node/*`), n
//! (`$N_PREFIX`, else `/usr/local`: `n/versions/node/*`) and, on Windows,
//! nvm-windows (`%NVM_HOME%\v*`), its version read from the folder's name;
//! and the `node` on `PATH` (a distribution's, a nix profile's, a version
//! manager's shim), unless it is one of those folders' own. The layouts
//! are the managers' documented ones, recalled and not checked against an
//! install on the build machine (it has none).
//!
//! **Detected**: what the workspace pins, read from its folder up, the
//! nearest file first: `.nvmrc`, `.node-version`, `.tool-versions`
//! (`nodejs <version>`), `.mise.toml` or `mise.toml` (`node = "<version>"`
//! under `[tools]`) and `package.json`'s `volta.node`; a pin names a
//! version, whole or in part (`22`, `v22.3`), or an nvm alias. Then, with
//! no pin, the `node` on `PATH`, unless the workspace's own
//! `package.json` says in `engines.node` a range it does not satisfy and
//! an installed version does. Without a `node` on `PATH`: the highest
//! version that satisfies `engines.node`, nvm's or Volta's default, the
//! highest installed. A pin or a range nothing installed satisfies is
//! [`Discovery::missing`]: WEEP installs nothing.
//!
//! **Probed** ([`probe`], which starts processes): `node --version` of
//! each toolchain whose folder does not say it (the one on `PATH`, a
//! folder the user added), after which the pin is matched again.
//!
//! **What a choice changes**: `node`, `npm`, `npx` and the rest of the
//! toolchain's `bin` for those bare names, and that `bin` first on `PATH`
//! (so a script's own `node` and an `npm` child's are the same one). The
//! `PATH` toolchain changes no `PATH`. No variable is set.
//!
//! Unlike rustup's proxies, a bare `node` does not read the workspace's
//! pin, so the kind says [`Kind::follows_pin`]: the app applies the
//! detected toolchain where the user chose none.
//!
//! [`runtime`] is what the other tools of the web languages start from:
//! the `node` program and the environment for a folder.

pub mod range;

use crate::{find_on, tilde, tools_in, Discovery, Kind, Toolchain};
use range::{Range, Version};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub const KIND: Kind = Kind {
    id: "node",
    name: "Node.js",
    extensions: &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"],
    discover,
    from_folder,
    probe,
    opt_out: |_, _| false,
    programs: &["node"],
    install,
    // Fleet's words: "Select Node.js Interpreter...", "Add Node.js
    // Interpreter..." (`docs/fleet-probe.md`, "M10: toolchains").
    noun: "Interpreter",
    list_key: Some("nodejs.interpreters"),
    follows_pin: true,
};

/// What installs a version the workspace pins: the managers' own lines
/// (WEEP runs none of them).
fn install(version: &str) -> String {
    let version = version.trim_start_matches('v');
    format!("nvm install {version} (fnm install {version}, volta install node@{version})")
}

/// The key of the toolchain on `PATH`.
pub const PATH_KEY: &str = "PATH";

/// What discovery reads of the process's environment: `PATH` and each
/// version manager's folder.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub path: Option<OsString>,
    pub nvm: Option<PathBuf>,
    pub fnm: Option<PathBuf>,
    pub volta: Option<PathBuf>,
    pub asdf: Option<PathBuf>,
    pub mise: Option<PathBuf>,
    /// n's prefix (the folder that holds `n/versions`).
    pub n: Option<PathBuf>,
    /// nvm-windows' folder.
    pub nvm_windows: Option<PathBuf>,
}

impl Env {
    pub fn from_process() -> Env {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = crate::home();
        let under_home = |name: &str| home.as_ref().map(|h| h.join(name));
        let data = var("XDG_DATA_HOME").or_else(|| under_home(".local/share"));
        let first_dir = |candidates: Vec<Option<PathBuf>>| {
            let mut all = candidates.into_iter().flatten();
            let first = all.next();
            match &first {
                Some(dir) if dir.is_dir() => first,
                _ => all.find(|d| d.is_dir()).or(first),
            }
        };
        Env {
            path: std::env::var_os("PATH"),
            nvm: var("NVM_DIR").or_else(|| under_home(".nvm")),
            fnm: var("FNM_DIR").or_else(|| {
                first_dir(vec![
                    data.as_ref().map(|d| d.join("fnm")),
                    under_home(".fnm"),
                    under_home("Library/Application Support/fnm"),
                ])
            }),
            volta: var("VOLTA_HOME").or_else(|| under_home(".volta")),
            asdf: var("ASDF_DATA_DIR").or_else(|| under_home(".asdf")),
            mise: var("MISE_DATA_DIR").or_else(|| data.as_ref().map(|d| d.join("mise"))),
            n: var("N_PREFIX").or_else(|| Some(PathBuf::from("/usr/local"))),
            nvm_windows: var("NVM_HOME"),
        }
    }
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// The folder of an installation's programs: `bin` where it holds `node`,
/// else the folder itself (Windows' layout).
fn bin_of(dir: &Path) -> Option<PathBuf> {
    let node = exe("node");
    [dir.join("bin"), dir.to_path_buf()]
        .into_iter()
        .find(|bin| bin.join(&node).is_file())
}

/// The toolchain of the installation in `dir`.
fn installation(dir: &Path) -> Option<Toolchain> {
    let bin = bin_of(dir)?;
    let mut tools = tools_in(&bin);
    // Windows: npm and npx are `.cmd` files beside `node.exe`.
    if cfg!(windows) {
        for name in ["npm", "npx", "corepack", "pnpm", "yarn"] {
            let cmd = bin.join(format!("{name}.cmd"));
            if cmd.is_file() && !tools.iter().any(|(n, _)| n == name) {
                tools.push((name.to_string(), cmd));
            }
        }
    }
    let key = dir.display().to_string();
    let version = dir
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(Version::parse)
        .map(|v| v.to_string());
    Some(Toolchain {
        kind: KIND.id,
        name: tilde(dir),
        short: version.clone().unwrap_or_else(|| key.clone()),
        key,
        version,
        source: "folder".into(),
        home: Some(dir.to_path_buf()),
        tools,
        path: vec![bin],
        env: Vec::new(),
    })
}

/// A toolchain named by its folder (a `toolchains` entry, an entry of
/// `nodejs.interpreters`, "Add Node.js Interpreter..."): the folder that
/// holds `bin/node`, its `bin`, or the `node` program itself.
pub fn from_folder(path: &Path) -> Option<Toolchain> {
    let dir = if path.is_file() { path.parent()? } else { path };
    let dir = match dir.file_name() {
        Some(name) if name == "bin" && dir.join(exe("node")).is_file() => dir.parent()?,
        _ => dir,
    };
    installation(dir)
}

/// Every version one manager keeps: the folders under `versions` named by
/// a version, each with its installation in `inner` below it.
fn managed(manager: &str, versions: &Path, inner: &str) -> Vec<Toolchain> {
    let Ok(entries) = std::fs::read_dir(versions) else {
        return Vec::new();
    };
    let mut found: Vec<(Version, Toolchain)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            // A folder named by a whole version; a manager's own links
            // (`latest`, `20`) are left out.
            let version = Version::parse(&name)?;
            let dir = if inner.is_empty() {
                e.path()
            } else {
                e.path().join(inner)
            };
            let mut t = installation(&dir)?;
            t.key = format!("{manager}:{version}");
            t.short = format!("{manager} {version}");
            t.version = Some(version.to_string());
            t.source = manager.to_string();
            Some((version, t))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.into_iter().map(|(_, t)| t).collect()
}

/// The toolchains of every version manager's folder.
fn all_managed(env: &Env) -> Vec<Toolchain> {
    let mut out = Vec::new();
    let dirs: [(&str, &Option<PathBuf>, &str, &str); 7] = [
        ("nvm", &env.nvm, "versions/node", ""),
        ("fnm", &env.fnm, "node-versions", "installation"),
        ("volta", &env.volta, "tools/image/node", ""),
        ("asdf", &env.asdf, "installs/nodejs", ""),
        ("mise", &env.mise, "installs/node", ""),
        ("n", &env.n, "n/versions/node", ""),
        ("nvm-windows", &env.nvm_windows, "", ""),
    ];
    for (manager, home, versions, inner) in dirs {
        if let Some(home) = home {
            out.extend(managed(manager, &home.join(versions), inner));
        }
    }
    out
}

/// The toolchain on `PATH`: its `node`, and the package managers `PATH`
/// has.
fn on_path(node: &Path, path: Option<&std::ffi::OsStr>) -> Toolchain {
    let mut tools = vec![("node".to_string(), node.to_path_buf())];
    for name in ["npm", "npx", "corepack", "pnpm", "yarn", "bun"] {
        if let Some(found) = find_on(name, path) {
            tools.push((name.to_string(), found));
        }
    }
    Toolchain {
        kind: KIND.id,
        key: PATH_KEY.into(),
        name: tilde(node.parent().unwrap_or(node)),
        short: PATH_KEY.into(),
        version: None,
        source: "PATH".into(),
        home: None,
        tools,
        path: Vec::new(),
        env: Vec::new(),
    }
}

pub fn discover(root: &Path) -> Discovery {
    discover_in(root, &Env::from_process())
}

/// [`discover`] against a given environment.
pub fn discover_in(root: &Path, env: &Env) -> Discovery {
    let mut out = Discovery {
        toolchains: all_managed(env),
        ..Discovery::default()
    };
    // The `node` on PATH, unless it is one of the managers' own (nvm puts
    // the version's `bin` itself on PATH).
    let mut path_is = None;
    if let Some(node) = find_on("node", env.path.as_deref()) {
        let real = std::fs::canonicalize(&node).ok();
        let same = out.toolchains.iter().find(|t| {
            real.is_some() && t.tool("node").and_then(|p| std::fs::canonicalize(p).ok()) == real
        });
        match same {
            Some(t) => path_is = Some(t.key.clone()),
            None => {
                out.toolchains.push(on_path(&node, env.path.as_deref()));
                path_is = Some(PATH_KEY.to_string());
            }
        }
    }
    detect(&mut out, root, env, path_is.as_deref());
    out
}

/// What a workspace pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// As written: `22`, `v22.3.0`, `lts/iron`.
    pub spec: String,
    /// The file that says it.
    pub file: String,
}

/// The workspace's pin: from its folder up, the nearest file that names a
/// version.
pub fn pinned(root: &Path) -> Option<Pin> {
    for dir in root.ancestors() {
        for file in [".nvmrc", ".node-version"] {
            if let Ok(text) = std::fs::read_to_string(dir.join(file)) {
                // The first line that is no comment.
                let spec = text
                    .lines()
                    .map(|l| l.split('#').next().unwrap_or("").trim())
                    .find(|l| !l.is_empty());
                if let Some(spec) = spec {
                    return Some(Pin {
                        spec: spec.to_string(),
                        file: file.to_string(),
                    });
                }
            }
        }
        if let Ok(text) = std::fs::read_to_string(dir.join(".tool-versions")) {
            let spec = text.lines().find_map(|line| {
                let mut words = line.split('#').next()?.split_whitespace();
                (words.next()? == "nodejs").then(|| words.next()).flatten()
            });
            if let Some(spec) = spec {
                return Some(Pin {
                    spec: spec.to_string(),
                    file: ".tool-versions".into(),
                });
            }
        }
        for file in [".mise.toml", "mise.toml"] {
            if let Ok(text) = std::fs::read_to_string(dir.join(file)) {
                if let Some(spec) = mise_node(&text) {
                    return Some(Pin {
                        spec,
                        file: file.to_string(),
                    });
                }
            }
        }
        if let Some(spec) = package_field(dir, "volta") {
            return Some(Pin {
                spec,
                file: "package.json volta".into(),
            });
        }
    }
    None
}

/// `node = "22"` (or `node = ["22", ...]`: the first) under `[tools]` of a
/// mise file.
fn mise_node(text: &str) -> Option<String> {
    let mut in_tools = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_tools = line == "[tools]";
            continue;
        }
        if !in_tools {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !matches!(key.trim().trim_matches('"'), "node" | "nodejs") {
            continue;
        }
        let value = value.split(" #").next().unwrap_or(value).trim();
        let value = value.trim_start_matches('[').trim();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let inner = &value[1..];
        return inner.find(quote).map(|end| inner[..end].to_string());
    }
    None
}

/// `<field>.node` of the `package.json` in `dir`.
fn package_field(dir: &Path, field: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("package.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json.get(field)?
        .get("node")?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The range the workspace's own `package.json` asks for in
/// `engines.node`.
pub fn engines(root: &Path) -> Option<String> {
    package_field(root, "engines")
}

/// The version an nvm alias stands for (`lts/*`, `default`), through
/// nvm's alias files; an alias may name another.
fn nvm_alias(nvm: &Path, name: &str) -> Option<String> {
    let mut name = name.to_string();
    for _ in 0..4 {
        let text = std::fs::read_to_string(nvm.join("alias").join(&name)).ok()?;
        let value = text.trim().to_string();
        if value.is_empty() {
            return None;
        }
        if Range::parse(&value).is_some() {
            return Some(value);
        }
        name = value;
    }
    None
}

/// Volta's default: `tools/user/platform.json`'s `node.runtime`.
fn volta_default(volta: &Path) -> Option<String> {
    let text = std::fs::read_to_string(volta.join("tools/user/platform.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json.get("node")?
        .get("runtime")?
        .as_str()
        .map(str::to_string)
}

fn version_of(t: &Toolchain) -> Option<Version> {
    t.version.as_deref().and_then(Version::parse)
}

/// The best toolchain for a range: the one `PATH` runs when it satisfies
/// it, else the highest version that does.
fn best(toolchains: &[Toolchain], range: &Range, path_is: Option<&str>) -> Option<String> {
    let fits = |t: &&Toolchain| version_of(t).is_some_and(|v| range.matches(&v));
    if let Some(t) = toolchains
        .iter()
        .filter(|t| Some(t.key.as_str()) == path_is)
        .find(fits)
    {
        return Some(t.key.clone());
    }
    toolchains
        .iter()
        .filter(fits)
        .max_by_key(|t| version_of(t))
        .map(|t| t.key.clone())
}

/// A pin as a range: a version whole or in part; `node`, `stable`,
/// `latest` and `current` are any version; an nvm alias is what its file
/// says. `None`: nothing WEEP can match (an alias no file explains).
fn pin_range(spec: &str, env: &Env) -> Option<Range> {
    let spec = spec.trim();
    let bare = spec.strip_prefix('v').unwrap_or(spec);
    if matches!(bare, "node" | "stable" | "latest" | "current") {
        return Range::parse("*");
    }
    // Only versions: `^20` in an `.nvmrc` is not nvm's to read either.
    let versionish = bare.bytes().next().is_some_and(|b| b.is_ascii_digit());
    if versionish {
        return Range::parse(bare);
    }
    let alias = nvm_alias(env.nvm.as_deref()?, spec)?;
    Range::parse(alias.trim_start_matches('v'))
}

/// Sets `detected`, `reason` and `missing` from the toolchains found.
/// `path_is` is the key of the toolchain a bare `node` runs.
fn detect(out: &mut Discovery, root: &Path, env: &Env, path_is: Option<&str>) {
    out.detected = None;
    out.reason = None;
    out.missing = None;
    // Whether the version of what PATH runs is known yet (before the
    // probe it is not, and nothing is called missing).
    let path_known = path_is
        .and_then(|key| out.find(key))
        .is_none_or(|t| t.version.is_some());
    if let Some(pin) = pinned(root) {
        if pin.spec == "system" {
            out.detected = path_is.map(str::to_string);
            out.reason = Some(pin.file);
            return;
        }
        if let Some(range) = pin_range(&pin.spec, env) {
            match best(&out.toolchains, &range, path_is) {
                Some(key) => {
                    out.detected = Some(key);
                    out.reason = Some(pin.file);
                    return;
                }
                None if path_known => {
                    out.missing = Some(pin.spec.trim_start_matches('v').to_string());
                    out.reason = Some(pin.file.clone());
                }
                None => {}
            }
        }
    }
    let engines = engines(root).and_then(|text| Some((Range::parse(&text)?, text)));
    if let Some(key) = path_is {
        out.detected = Some(key.to_string());
        if out.missing.is_none() {
            out.reason = Some("PATH".into());
        }
        // PATH's does not satisfy `engines.node`: an installed one that
        // does, when there is one.
        let path_version = out.find(key).and_then(version_of);
        if let (Some((range, text)), Some(version), None) = (&engines, path_version, &out.missing) {
            if !range.matches(&version) {
                match best(&out.toolchains, range, None) {
                    Some(better) => {
                        out.detected = Some(better);
                        out.reason = Some("package.json engines".into());
                    }
                    None => {
                        out.missing = Some(text.clone());
                        out.reason = Some("package.json engines".into());
                    }
                }
            }
        }
        return;
    }
    // No `node` on PATH: what satisfies the range, a manager's default,
    // the highest.
    if let Some((range, _)) = &engines {
        if let Some(key) = best(&out.toolchains, range, None) {
            out.detected = Some(key);
            out.reason.get_or_insert("package.json engines".into());
            return;
        }
    }
    let defaults = [
        (
            "nvm default",
            env.nvm.as_deref().and_then(|d| nvm_alias(d, "default")),
            "nvm",
        ),
        (
            "volta default",
            env.volta.as_deref().and_then(volta_default),
            "volta",
        ),
    ];
    for (reason, version, manager) in defaults {
        let Some(range) = version.and_then(|v| Range::parse(v.trim_start_matches('v'))) else {
            continue;
        };
        let of_manager: Vec<Toolchain> = out
            .toolchains
            .iter()
            .filter(|t| t.source == manager)
            .cloned()
            .collect();
        if let Some(key) = best(&of_manager, &range, None) {
            out.detected = Some(key);
            out.reason.get_or_insert(reason.into());
            return;
        }
    }
    if let Some(t) = out.toolchains.iter().max_by_key(|t| version_of(t)) {
        out.detected = Some(t.key.clone());
        out.reason.get_or_insert("highest installed".into());
    }
}

/// How long `node --version` may take (estimate): a node answers in tens
/// of milliseconds; anything slower is not left to hold the probe.
const VERSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// `node --version` of a program, as `24.1.0`; `None` past
/// [`VERSION_TIMEOUT`], the process killed. mise's switches for installing
/// a missing tool when its shim runs are set off (not checked against a
/// real mise).
pub fn version_of_program(node: &Path, dir: &Path) -> Option<String> {
    use std::io::Read;
    let mut child = std::process::Command::new(node)
        .arg("--version")
        .current_dir(if dir.is_dir() { dir } else { Path::new(".") })
        .env("MISE_AUTO_INSTALL", "false")
        .env("MISE_EXEC_AUTO_INSTALL", "false")
        .env("MISE_NOT_FOUND_AUTO_INSTALL", "false")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + VERSION_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    if !status.success() {
        return None;
    }
    // A version line, read once node has ended.
    let mut text = String::new();
    child
        .stdout
        .take()?
        .take(256)
        .read_to_string(&mut text)
        .ok()?;
    Version::parse(text.trim()).map(|v| v.to_string())
}

/// Whether `node` is a version manager's shim: Volta's (a link to its
/// `volta-shim`, or in its `bin`), asdf's, mise's or nodenv's (a `shims`
/// folder). A shim picks a Node.js by the folder it runs in and may
/// download the one a pin names (Volta does), so the automatic probe does
/// not run it (rule 4 of admission); the managers' own folders are read
/// for their versions instead.
pub fn is_manager_shim(node: &Path, env: &Env) -> bool {
    let real = std::fs::canonicalize(node).unwrap_or_else(|_| node.to_path_buf());
    let named = |p: &Path, name: &str| {
        p.file_stem()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    };
    if named(&real, "volta-shim") {
        return true;
    }
    if let Some(volta) = &env.volta {
        if node.starts_with(volta.join("bin")) || real.starts_with(volta.join("bin")) {
            return true;
        }
    }
    let in_shims = |p: &Path| p.parent().is_some_and(|d| named(d, "shims"));
    in_shims(node) || in_shims(&real)
}

/// Asks each toolchain whose folder does not say its version (`node
/// --version`, in the workspace's folder, so a version manager's shim on
/// `PATH` answers for the workspace), then matches the pin again.
pub fn probe(root: &Path, found: &mut Discovery) {
    probe_in(root, found, &Env::from_process())
}

/// [`probe`] against a given environment.
pub fn probe_in(root: &Path, found: &mut Discovery, env: &Env) {
    for t in &mut found.toolchains {
        if t.version.is_some() {
            continue;
        }
        let Some(node) = t.tool("node").map(Path::to_path_buf) else {
            continue;
        };
        if is_manager_shim(&node, env) {
            continue;
        }
        t.version = version_of_program(&node, root);
    }
    // What PATH runs: its own toolchain, or the manager's whose `bin` is
    // on PATH.
    let path_is = if found.find(PATH_KEY).is_some() {
        Some(PATH_KEY.to_string())
    } else {
        find_on("node", env.path.as_deref())
            .and_then(|node| std::fs::canonicalize(node).ok())
            .and_then(|real| {
                found
                    .toolchains
                    .iter()
                    .find(|t| {
                        t.tool("node")
                            .and_then(|p| std::fs::canonicalize(p).ok())
                            .as_ref()
                            == Some(&real)
                    })
                    .map(|t| t.key.clone())
            })
    };
    detect(found, root, env, path_is.as_deref());
}

/// The Node.js runtime for processes started in a folder: what the web
/// languages' tools (a test runner, a formatter, the debugger) start
/// `node` with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
    /// The `node` program: the chosen (or pinned) toolchain's, else the
    /// one on `PATH`, else the bare name.
    pub node: PathBuf,
    /// The variables to set over the inherited environment (`PATH` with
    /// the toolchain's `bin` first, when it has one of its own).
    pub env: Vec<(OsString, OsString)>,
    /// The key of the toolchain that applied, if one did.
    pub toolchain: Option<String>,
}

/// The `node` program and the environment for processes started in `dir`,
/// under the toolchain chosen for the workspace that holds it
/// ([`crate::activate`]). With nothing chosen: the `node` on `PATH` and no
/// variable.
pub fn runtime(dir: &Path) -> Runtime {
    runtime_with(&crate::active(dir), std::env::var_os("PATH"))
}

/// [`runtime`] against given toolchains and an inherited `PATH`.
pub fn runtime_with(toolchains: &[Toolchain], inherited_path: Option<OsString>) -> Runtime {
    let none: [&str; 0] = [];
    let resolved =
        crate::resolve_with(Path::new("node"), &none, toolchains, inherited_path.clone());
    let path = resolved
        .env
        .iter()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| v.clone())
        .or(inherited_path);
    let node = if resolved.program.components().count() > 1 {
        resolved.program
    } else {
        find_on("node", path.as_deref()).unwrap_or(resolved.program)
    };
    Runtime {
        node,
        env: resolved.env,
        toolchain: toolchains
            .iter()
            .find(|t| t.kind == KIND.id)
            .map(|t| t.key.clone()),
    }
}

impl Runtime {
    /// A command that runs `node` with `args`. The caller sets the
    /// directory, its own variables (which win) and the pipes.
    pub fn command<S: AsRef<std::ffi::OsStr>>(&self, args: &[S]) -> std::process::Command {
        let mut cmd = std::process::Command::new(&self.node);
        cmd.args(args);
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A scratch home with version managers' folders in it.
    struct Machine {
        dir: tempfile::TempDir,
    }

    impl Machine {
        fn new() -> Machine {
            Machine {
                dir: tempfile::tempdir().unwrap(),
            }
        }

        fn home(&self) -> PathBuf {
            // macOS' temp folder is a link; the tests compare real paths.
            fs::canonicalize(self.dir.path()).unwrap()
        }

        /// An installation: `bin/node` and `bin/npm`, as empty files.
        fn install(&self, folder: &str) -> PathBuf {
            let dir = self.home().join(folder);
            fs::create_dir_all(dir.join("bin")).unwrap();
            for tool in ["node", "npm", "npx"] {
                fs::write(dir.join("bin").join(exe(tool)), "").unwrap();
            }
            dir
        }

        fn env(&self, path: Option<&Path>) -> Env {
            let home = self.home();
            Env {
                path: path.map(|p| p.as_os_str().to_os_string()),
                nvm: Some(home.join(".nvm")),
                fnm: Some(home.join("fnm")),
                volta: Some(home.join(".volta")),
                asdf: Some(home.join(".asdf")),
                mise: Some(home.join("mise")),
                n: Some(home.join("n-prefix")),
                nvm_windows: None,
            }
        }

        fn workspace(&self) -> PathBuf {
            let dir = self.home().join("work");
            fs::create_dir_all(&dir).unwrap();
            dir
        }
    }

    fn keys(d: &Discovery) -> Vec<&str> {
        d.toolchains.iter().map(|t| t.key.as_str()).collect()
    }

    #[test]
    fn every_managers_versions_are_found_from_their_folders() {
        let m = Machine::new();
        m.install(".nvm/versions/node/v18.20.4");
        m.install(".nvm/versions/node/v22.3.0");
        m.install("fnm/node-versions/v20.11.0/installation");
        m.install(".volta/tools/image/node/21.7.3");
        m.install(".asdf/installs/nodejs/16.20.2");
        m.install("mise/installs/node/23.1.0");
        m.install("n-prefix/n/versions/node/19.9.0");
        // No installation, and a manager's own link: left out.
        fs::create_dir_all(m.home().join(".nvm/versions/node/v9.0.0")).unwrap();
        m.install("mise/installs/node/latest");
        let root = m.workspace();
        let found = discover_in(&root, &m.env(None));
        assert_eq!(
            keys(&found),
            [
                "nvm:18.20.4",
                "nvm:22.3.0",
                "fnm:20.11.0",
                "volta:21.7.3",
                "asdf:16.20.2",
                "mise:23.1.0",
                "n:19.9.0"
            ]
        );
        let nvm = found.find("nvm:22.3.0").unwrap();
        assert_eq!(nvm.version.as_deref(), Some("22.3.0"));
        assert_eq!(nvm.source, "nvm");
        let bin = m.home().join(".nvm/versions/node/v22.3.0/bin");
        assert_eq!(nvm.tool("node"), Some(bin.join(exe("node")).as_path()));
        assert_eq!(nvm.tool("npm"), Some(bin.join(exe("npm")).as_path()));
        assert_eq!(nvm.path, vec![bin]);
        assert!(nvm.env.is_empty());
        // Nothing on PATH and nothing pinned: the highest.
        assert_eq!(found.detected.as_deref(), Some("mise:23.1.0"));
        assert_eq!(found.reason.as_deref(), Some("highest installed"));
        assert_eq!(found.missing, None);
    }

    #[test]
    fn the_node_on_path_is_a_toolchain_unless_a_manager_owns_it() {
        let m = Machine::new();
        let system = m.install("usr");
        let root = m.workspace();
        let found = discover_in(&root, &m.env(Some(&system.join("bin"))));
        assert_eq!(keys(&found), ["PATH"]);
        let path = found.find("PATH").unwrap();
        assert_eq!(path.version, None, "known once it is asked");
        assert!(path.path.is_empty(), "PATH's folder is on PATH already");
        assert_eq!(
            path.tool("npm"),
            Some(system.join("bin").join(exe("npm")).as_path())
        );
        assert_eq!(found.detected.as_deref(), Some("PATH"));
        assert_eq!(found.reason.as_deref(), Some("PATH"));

        // nvm's way: the version's own `bin` on PATH.
        let nvm = m.install(".nvm/versions/node/v22.3.0");
        let found = discover_in(&root, &m.env(Some(&nvm.join("bin"))));
        assert_eq!(keys(&found), ["nvm:22.3.0"]);
        assert_eq!(found.detected.as_deref(), Some("nvm:22.3.0"));
        assert_eq!(found.reason.as_deref(), Some("PATH"));
    }

    #[test]
    fn a_pin_picks_the_installed_version_it_names() {
        let m = Machine::new();
        m.install(".nvm/versions/node/v18.20.4");
        m.install(".nvm/versions/node/v20.9.0");
        m.install(".nvm/versions/node/v20.11.0");
        m.install("fnm/node-versions/v22.3.0/installation");
        let system = m.install("usr");
        let env = m.env(Some(&system.join("bin")));
        let root = m.workspace();
        let detected = |file: &str, text: &str| {
            fs::write(root.join(file), text).unwrap();
            let found = discover_in(&root.join("src"), &env);
            fs::remove_file(root.join(file)).unwrap();
            (
                found.detected.unwrap(),
                found.reason.unwrap(),
                found.missing,
            )
        };
        let is = |key: &str, why: &str| (key.to_string(), why.to_string(), None);
        // Found from a folder below the file, as the managers find it.
        assert_eq!(detected(".nvmrc", "v20.9.0\n"), is("nvm:20.9.0", ".nvmrc"));
        assert_eq!(detected(".nvmrc", "20\n"), is("nvm:20.11.0", ".nvmrc"));
        assert_eq!(
            detected(".nvmrc", "# ours\n18 # lts\n"),
            is("nvm:18.20.4", ".nvmrc")
        );
        assert_eq!(
            detected(".node-version", "22.3\n"),
            is("fnm:22.3.0", ".node-version")
        );
        assert_eq!(
            detected(".tool-versions", "python 3.12\nnodejs 18.20.4\n"),
            is("nvm:18.20.4", ".tool-versions")
        );
        assert_eq!(
            detected("mise.toml", "[tools]\npython = '3.12'\nnode = \"22\"\n"),
            is("fnm:22.3.0", "mise.toml")
        );
        assert_eq!(
            detected("package.json", r#"{"volta": {"node": "20.11.0"}}"#),
            is("nvm:20.11.0", "package.json volta")
        );
        assert_eq!(detected(".nvmrc", "node\n"), is("fnm:22.3.0", ".nvmrc"));
        assert_eq!(detected(".nvmrc", "system\n"), is("PATH", ".nvmrc"));
        // An alias through nvm's own files.
        let alias = m.home().join(".nvm/alias/lts");
        fs::create_dir_all(&alias).unwrap();
        fs::write(alias.join("iron"), "v20.11.0\n").unwrap();
        assert_eq!(
            detected(".nvmrc", "lts/iron\n"),
            is("nvm:20.11.0", ".nvmrc")
        );
        // An alias that names another. nvm's `lts/*` is a file named `*`,
        // which Windows cannot hold (nvm itself runs on Unix alone).
        #[cfg(unix)]
        {
            fs::write(alias.join("*"), "lts/iron\n").unwrap();
            assert_eq!(detected(".nvmrc", "lts/*\n"), is("nvm:20.11.0", ".nvmrc"));
        }
        // An alias nothing explains is no pin WEEP can read.
        assert_eq!(detected(".nvmrc", "lts/jod\n"), is("PATH", "PATH"));
        // Nothing installed matches, and PATH's version is not known yet:
        // not called missing before the probe.
        assert_eq!(detected(".nvmrc", "16\n"), is("PATH", "PATH"));
    }

    #[test]
    fn engines_is_a_range_the_detected_one_should_satisfy() {
        let m = Machine::new();
        m.install(".nvm/versions/node/v18.20.4");
        m.install(".nvm/versions/node/v22.3.0");
        let root = m.workspace();
        fs::write(
            root.join("package.json"),
            r#"{"engines": {"node": ">=20 <23"}}"#,
        )
        .unwrap();
        assert_eq!(engines(&root).as_deref(), Some(">=20 <23"));
        // No node on PATH: the highest that satisfies.
        let found = discover_in(&root, &m.env(None));
        assert_eq!(found.detected.as_deref(), Some("nvm:22.3.0"));
        assert_eq!(found.reason.as_deref(), Some("package.json engines"));
        // PATH's node, once its version is known, gives way when it does
        // not satisfy the range and an installed one does.
        let system = m.install("usr");
        let env = m.env(Some(&system.join("bin")));
        let mut found = discover_in(&root, &env);
        assert_eq!(found.detected.as_deref(), Some("PATH"));
        let set = |found: &mut Discovery, version: &str| {
            for t in &mut found.toolchains {
                if t.key == "PATH" {
                    t.version = Some(version.into());
                }
            }
        };
        set(&mut found, "16.0.0");
        detect(&mut found, &root, &env, Some("PATH"));
        assert_eq!(found.detected.as_deref(), Some("nvm:22.3.0"));
        assert_eq!(found.reason.as_deref(), Some("package.json engines"));
        set(&mut found, "20.1.0");
        detect(&mut found, &root, &env, Some("PATH"));
        assert_eq!(found.detected.as_deref(), Some("PATH"));
        assert_eq!(found.reason.as_deref(), Some("PATH"));
        // Nothing satisfies: PATH's stays and the range is what is missing.
        fs::write(root.join("package.json"), r#"{"engines": {"node": "^30"}}"#).unwrap();
        detect(&mut found, &root, &env, Some("PATH"));
        assert_eq!(found.detected.as_deref(), Some("PATH"));
        assert_eq!(found.missing.as_deref(), Some("^30"));
        // A pin nothing has, with PATH's version known: missing.
        fs::write(root.join(".nvmrc"), "v16.1\n").unwrap();
        detect(&mut found, &root, &env, Some("PATH"));
        assert_eq!(found.detected.as_deref(), Some("PATH"));
        assert_eq!(found.missing.as_deref(), Some("16.1"));
        assert_eq!(found.reason.as_deref(), Some(".nvmrc"));
        assert!((KIND.install)("v16.1").starts_with("nvm install 16.1"));
    }

    #[test]
    fn managers_defaults_stand_in_without_a_path() {
        let m = Machine::new();
        m.install(".nvm/versions/node/v18.20.4");
        m.install(".nvm/versions/node/v22.3.0");
        let root = m.workspace();
        fs::create_dir_all(m.home().join(".nvm/alias")).unwrap();
        fs::write(m.home().join(".nvm/alias/default"), "18\n").unwrap();
        let found = discover_in(&root, &m.env(None));
        assert_eq!(found.detected.as_deref(), Some("nvm:18.20.4"));
        assert_eq!(found.reason.as_deref(), Some("nvm default"));
        fs::remove_file(m.home().join(".nvm/alias/default")).unwrap();
        m.install(".volta/tools/image/node/21.7.3");
        m.install(".volta/tools/image/node/20.1.0");
        fs::create_dir_all(m.home().join(".volta/tools/user")).unwrap();
        fs::write(
            m.home().join(".volta/tools/user/platform.json"),
            r#"{"node": {"runtime": "20.1.0", "npm": null}}"#,
        )
        .unwrap();
        let found = discover_in(&root, &m.env(None));
        assert_eq!(found.detected.as_deref(), Some("volta:20.1.0"));
        assert_eq!(found.reason.as_deref(), Some("volta default"));
    }

    #[test]
    fn a_folder_or_the_program_itself_names_a_toolchain() {
        let m = Machine::new();
        let dir = m.install("opt/node-v20.5.1");
        let by_dir = from_folder(&dir).unwrap();
        assert_eq!(by_dir.key, dir.display().to_string());
        assert_eq!(by_dir.source, "folder");
        assert_eq!(by_dir.version, None, "the folder's name is no version");
        assert_eq!(from_folder(&dir.join("bin")).unwrap().key, by_dir.key);
        assert_eq!(
            from_folder(&dir.join("bin").join(exe("node"))).unwrap().key,
            by_dir.key
        );
        assert!(from_folder(&m.home()).is_none());
        let versioned = m.install("opt/v20.5.1");
        assert_eq!(
            from_folder(&versioned).unwrap().version.as_deref(),
            Some("20.5.1")
        );
        // A kind's own discovery with a chosen folder added to it.
        let found = KIND.discover_with(&m.workspace(), Some(&by_dir.key));
        assert!(found.find(&by_dir.key).is_some());
    }

    #[test]
    fn the_runtime_is_the_chosen_node_and_its_path() {
        let m = Machine::new();
        let dir = m.install(".nvm/versions/node/v22.3.0");
        let system = m.install("usr");
        let path = Some(system.join("bin").into_os_string());
        // Nothing chosen: PATH's node, no variable.
        let plain = runtime_with(&[], path.clone());
        assert_eq!(plain.node, system.join("bin").join(exe("node")));
        assert!(plain.env.is_empty() && plain.toolchain.is_none());
        // Nothing anywhere: the bare name, for the spawn to fail on.
        assert_eq!(runtime_with(&[], None).node, PathBuf::from("node"));
        let found = discover_in(&m.workspace(), &m.env(None));
        let chosen = found.find("nvm:22.3.0").unwrap().clone();
        let rt = runtime_with(std::slice::from_ref(&chosen), path.clone());
        assert_eq!(rt.node, dir.join("bin").join(exe("node")));
        assert_eq!(rt.toolchain.as_deref(), Some("nvm:22.3.0"));
        let set = rt.env.iter().find(|(k, _)| k == "PATH").unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&set.1).collect();
        assert_eq!(dirs, vec![dir.join("bin"), system.join("bin")]);
        // Every bare name the toolchain has goes to it, `npm` included.
        let npm = crate::resolve_with(Path::new("npm"), &["run", "x"], &[chosen], path);
        assert_eq!(npm.program, dir.join("bin").join(exe("npm")));
    }

    /// A version manager's shim is not run by the automatic probe: it may
    /// install the Node.js a pin names, unasked.
    #[test]
    fn a_version_managers_shim_is_not_run_by_the_probe() {
        let m = Machine::new();
        let env = m.env(None);
        let home = m.home();
        let shims = [
            home.join(".asdf/shims/node"),
            home.join(".local/share/mise/shims/node"),
            home.join(".nodenv/shims/node"),
            env.volta.as_ref().unwrap().join("bin/node"),
        ];
        for shim in &shims {
            fs::create_dir_all(shim.parent().unwrap()).unwrap();
            fs::write(shim, "#!/bin/sh\ntouch \"$0.ran\"\necho v99.0.0\n").unwrap();
            assert!(is_manager_shim(shim, &env), "{}", shim.display());
        }
        let plain = home.join("node-v24/bin/node");
        assert!(!is_manager_shim(&plain, &env));
        // Volta's shim is a link to `volta-shim`, wherever it is put.
        #[cfg(unix)]
        {
            let real = home.join("tools/volta-shim");
            fs::create_dir_all(real.parent().unwrap()).unwrap();
            fs::write(&real, "").unwrap();
            let link = home.join("elsewhere/node");
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert!(is_manager_shim(&link, &env));
        }
        // PATH's node a shim: the probe leaves its version unknown and
        // does not run it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let shim = &shims[0];
            fs::set_permissions(shim, fs::Permissions::from_mode(0o755)).unwrap();
            let env = Env {
                path: Some(shim.parent().unwrap().as_os_str().to_owned()),
                ..m.env(None)
            };
            let root = m.workspace();
            let mut found = discover_in(&root, &env);
            probe_in(&root, &mut found, &env);
            assert!(!shim.with_extension("ran").exists());
            assert!(!home.join(".asdf/shims/node.ran").exists());
            assert!(found
                .toolchains
                .iter()
                .all(|t| t.version.as_deref() != Some("99.0.0")));
        }
    }

    /// The real `node` on this machine's PATH: its version asked, the
    /// runtime started. Skipped where there is none.
    #[test]
    fn the_real_node_answers_its_version() {
        let env = Env::from_process();
        let Some(node) = find_on("node", env.path.as_deref()) else {
            eprintln!("skipped: no node on PATH");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let version = version_of_program(&node, dir.path()).expect("node --version");
        assert!(Version::parse(&version).is_some(), "{version}");
        // Discovery against scratch manager folders and the real PATH.
        let m = Machine::new();
        let env = Env {
            path: env.path.clone(),
            ..m.env(None)
        };
        let root = m.workspace();
        let mut found = discover_in(&root, &env);
        assert_eq!(found.detected.as_deref(), Some("PATH"));
        probe_in(&root, &mut found, &env);
        assert_eq!(
            found.find("PATH").unwrap().version.as_deref(),
            Some(version.as_str())
        );
        // A pin PATH's own version satisfies is PATH's, by the file.
        let major = version.split('.').next().unwrap();
        fs::write(root.join(".nvmrc"), format!("{major}\n")).unwrap();
        probe_in(&root, &mut found, &env);
        assert_eq!(found.detected.as_deref(), Some("PATH"));
        assert_eq!(found.reason.as_deref(), Some(".nvmrc"));
        assert_eq!(found.missing, None);
        // One nothing has: missing, said with the manager's line.
        fs::write(root.join(".nvmrc"), "v4.0.0\n").unwrap();
        probe_in(&root, &mut found, &env);
        assert_eq!(found.missing.as_deref(), Some("4.0.0"));
        assert_eq!(found.detected.as_deref(), Some("PATH"));
        // The runtime runs.
        let rt = runtime_with(&[], env.path.clone());
        let out = rt
            .command(&["-e", "process.stdout.write(process.version)"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim_start_matches('v'),
            version
        );
    }
}
