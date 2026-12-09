//! The Rust kind: the toolchains rustup keeps and the `cargo` on `PATH`.
//!
//! **Found from files** ([`discover`]): each folder under rustup's
//! `toolchains` (`$RUSTUP_HOME`, else `~/.rustup`), whether or not the
//! `rustup` program is installed, its version from the channel manifest
//! rustup writes beside it; and the `cargo` on `PATH` with the `rustc` on
//! `PATH` when that `cargo` is not one of rustup's proxies (a distribution's
//! or nixpkgs' Rust: a folder with `cargo` and no `rustup` beside it).
//!
//! **Detected** (the one a bare `cargo` in the workspace runs): the `PATH`
//! toolchain when `PATH`'s `cargo` is no proxy; otherwise rustup's rules,
//! read from its files: `RUSTUP_TOOLCHAIN` in WEEP's own environment, then,
//! from the workspace's folder up, a directory override (rustup's
//! `settings.toml`) or a `rust-toolchain.toml`/`rust-toolchain` file, then
//! rustup's default. A pinned channel no folder matches is
//! [`Discovery::missing`]: WEEP installs nothing.
//!
//! **Probed** ([`probe`], which starts processes): each toolchain's
//! `rustc -vV` for its version, and `rustup show active-toolchain` for
//! rustup's own answer when rustup is there.
//!
//! **What a choice changes**: the toolchain's `cargo`, `rustc` and the rest
//! of its `bin` for those bare names; `CARGO` and `RUSTC` set to them (cargo
//! takes its compiler from `RUSTC`, rust-analyzer both from the two); a
//! rustup toolchain's `bin` first on `PATH` and `RUSTUP_TOOLCHAIN` set to
//! its name, so rustup's proxies (`cargo clippy`'s driver, rustfmt) pick it
//! too. The `PATH` toolchain changes no `PATH`: its folder is often a whole
//! profile's `bin`, already on `PATH`.

use crate::{find_on, tilde, tools_in, Discovery, Kind, Toolchain};
use std::ffi::OsString;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub const KIND: Kind = Kind {
    id: "rust",
    name: "Rust",
    extensions: &["rs"],
    discover,
    from_folder,
    probe,
    opt_out,
    programs: &["cargo", "rustc"],
    install,
    noun: "Toolchain",
    list_key: None,
    follows_pin: false,
};

/// rustup's line for a toolchain it does not have.
fn install(channel: &str) -> String {
    format!("rustup toolchain install {channel}")
}

/// The key of the toolchain on `PATH`.
pub const PATH_KEY: &str = "PATH";

/// What discovery reads of the process's environment.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub path: Option<OsString>,
    pub rustup_home: Option<PathBuf>,
    /// `RUSTUP_TOOLCHAIN` as WEEP was started with it.
    pub rustup_toolchain: Option<String>,
}

impl Env {
    pub fn from_process() -> Env {
        let rustup_home = std::env::var_os("RUSTUP_HOME")
            .map(PathBuf::from)
            .or_else(|| crate::home().map(|h| h.join(".rustup")));
        Env {
            path: std::env::var_os("PATH"),
            rustup_home,
            rustup_toolchain: std::env::var("RUSTUP_TOOLCHAIN")
                .ok()
                .filter(|s| !s.is_empty()),
        }
    }
}

pub fn discover(root: &Path) -> Discovery {
    discover_in(root, &Env::from_process())
}

/// [`discover`] against a given environment.
pub fn discover_in(root: &Path, env: &Env) -> Discovery {
    let mut out = Discovery::default();
    let rustup_dir = env.rustup_home.clone().filter(|h| h.is_dir());
    if let Some(home) = &rustup_dir {
        out.toolchains.extend(managed_toolchains(home));
    }
    let path_cargo = find_on("cargo", env.path.as_deref());
    let proxied = path_cargo.as_deref().is_some_and(is_proxy);
    if let Some(cargo) = path_cargo.as_deref().filter(|_| !proxied) {
        let rustc = find_on("rustc", env.path.as_deref()).filter(|r| !is_proxy(r));
        out.toolchains.push(on_path(cargo, rustc.as_deref()));
        out.detected = Some(PATH_KEY.into());
        out.reason = Some("PATH".into());
        return out;
    }
    // rustup decides: its proxies are on PATH, or nothing is and rustup's
    // folder is what is left.
    let Some(home) = rustup_dir else {
        return out;
    };
    let settings = RustupSettings::read(&home);
    let (wanted, reason) = match &env.rustup_toolchain {
        Some(t) => (
            Some(Wanted::Channel(t.clone())),
            "RUSTUP_TOOLCHAIN".to_string(),
        ),
        None => match pinned(root, &settings) {
            Some((w, r)) => (Some(w), r),
            None => (
                settings.default.clone().map(Wanted::Channel),
                "rustup default".into(),
            ),
        },
    };
    match wanted {
        Some(Wanted::Channel(channel)) => match match_channel(&out.toolchains, &channel) {
            Some(key) => {
                out.detected = Some(key);
                out.reason = Some(reason);
            }
            None => out.missing = Some(channel),
        },
        Some(Wanted::Folder(dir, file)) => {
            if let Some(mut t) = from_folder(&dir) {
                t.source = file.clone();
                out.detected = Some(t.key.clone());
                out.reason = Some(file);
                out.toolchains.push(t);
            } else {
                out.missing = Some(dir.display().to_string());
            }
        }
        None => {}
    }
    out
}

/// A `cargo` that is one of rustup's proxies: `rustup` sits beside it, or
/// it is a link to `rustup`.
fn is_proxy(program: &Path) -> bool {
    let beside = program
        .parent()
        .is_some_and(|dir| dir.join("rustup").is_file() || dir.join("rustup.exe").is_file());
    beside
        || std::fs::canonicalize(program).is_ok_and(|real| {
            real.file_stem()
                .is_some_and(|s| s == "rustup" || s == "rustup-init")
        })
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Every toolchain folder rustup keeps.
fn managed_toolchains(home: &Path) -> Vec<Toolchain> {
    let Ok(entries) = std::fs::read_dir(home.join("toolchains")) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .filter_map(|dir| {
            let name = dir.file_name()?.to_str()?.to_string();
            let mut t = folder_toolchain(&dir)?;
            t.key = name.clone();
            t.name = name.clone();
            t.short = channel_of(&name).to_string();
            t.source = "rustup".into();
            t.env.push(("RUSTUP_TOOLCHAIN".into(), name));
            Some(t)
        })
        .collect()
}

/// A toolchain in a folder with a `bin` holding `cargo` or `rustc`.
fn folder_toolchain(dir: &Path) -> Option<Toolchain> {
    let bin = dir.join("bin");
    if !bin.join(exe("cargo")).is_file() && !bin.join(exe("rustc")).is_file() {
        return None;
    }
    let tools = tools_in(&bin);
    let mut env = Vec::new();
    for (var, tool) in [("CARGO", "cargo"), ("RUSTC", "rustc")] {
        if let Some((_, p)) = tools.iter().find(|(n, _)| n == tool) {
            env.push((var.to_string(), p.display().to_string()));
        }
    }
    let key = dir.display().to_string();
    Some(Toolchain {
        kind: KIND.id,
        name: tilde(dir),
        short: dir
            .file_name()
            .map(|n| channel_of(&n.to_string_lossy()).to_string())
            .unwrap_or_else(|| key.clone()),
        key,
        version: manifest_version(dir),
        source: "folder".into(),
        home: Some(dir.to_path_buf()),
        tools,
        path: vec![bin],
        env,
    })
}

/// A toolchain named by its folder (a `toolchains` entry, a toolchain
/// file's `path`): the folder that holds `bin`, or `bin` itself.
pub fn from_folder(dir: &Path) -> Option<Toolchain> {
    let dir = if dir.file_name().is_some_and(|n| n == "bin") && dir.join(exe("cargo")).is_file() {
        dir.parent()?
    } else {
        dir
    };
    folder_toolchain(dir)
}

/// The toolchain on `PATH`: its `cargo` and `rustc` where `PATH` has them.
fn on_path(cargo: &Path, rustc: Option<&Path>) -> Toolchain {
    let mut tools = vec![("cargo".to_string(), cargo.to_path_buf())];
    let mut env = vec![("CARGO".to_string(), cargo.display().to_string())];
    if let Some(rustc) = rustc {
        tools.push(("rustc".into(), rustc.to_path_buf()));
        env.push(("RUSTC".into(), rustc.display().to_string()));
    }
    let folder = cargo.parent().unwrap_or(cargo);
    Toolchain {
        kind: KIND.id,
        key: PATH_KEY.into(),
        name: tilde(folder),
        short: PATH_KEY.into(),
        version: None,
        source: "PATH".into(),
        home: None,
        tools,
        path: Vec::new(),
        env,
    }
}

/// `stable` of `stable-x86_64-unknown-linux-gnu`: a toolchain's name
/// without its host triple (a triple has at least two dashes after the
/// channel and starts with an architecture).
pub fn channel_of(name: &str) -> &str {
    const ARCHES: [&str; 12] = [
        "x86_64-",
        "i686-",
        "i586-",
        "aarch64-",
        "arm-",
        "armv7-",
        "riscv64",
        "powerpc",
        "s390x-",
        "loongarch64-",
        "wasm32-",
        "mips",
    ];
    for (ix, _) in name.match_indices('-') {
        let rest = &name[ix + 1..];
        if ARCHES.iter().any(|a| rest.starts_with(a)) && rest.matches('-').count() >= 2 {
            return &name[..ix];
        }
    }
    name
}

/// The installed toolchain a channel names: the same name, or the name
/// with a host triple after it.
pub fn match_channel(toolchains: &[Toolchain], channel: &str) -> Option<String> {
    let managed = || toolchains.iter().filter(|t| t.source == "rustup");
    managed()
        .find(|t| t.key == channel)
        .or_else(|| managed().find(|t| channel_of(&t.key) == channel))
        .map(|t| t.key.clone())
}

/// The version in the channel manifest rustup writes into a toolchain
/// (`[pkg.rustc] version = "1.91.0 (f8297e351 2025-10-28)"`).
fn manifest_version(dir: &Path) -> Option<String> {
    let file = std::fs::File::open(dir.join("lib/rustlib/multirust-channel-manifest.toml")).ok()?;
    let mut in_rustc = false;
    for line in std::io::BufReader::new(file).lines() {
        let line = line.ok()?;
        let line = line.trim();
        if line.starts_with('[') {
            if in_rustc {
                return None;
            }
            in_rustc = line == "[pkg.rustc]";
        } else if in_rustc {
            if let Some(value) = toml_string(line, "version") {
                return value.split_whitespace().next().map(str::to_string);
            }
        }
    }
    None
}

/// `"value"` of a `key = "value"` line.
fn toml_string(line: &str, key: &str) -> Option<String> {
    let (k, v) = line.split_once('=')?;
    if k.trim().trim_matches('"') != key {
        return None;
    }
    let v = v.trim();
    let v = v.split(" #").next().unwrap_or(v).trim();
    Some(v.trim_matches(|c| c == '"' || c == '\'').to_string())
}

/// What rustup's own `settings.toml` says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RustupSettings {
    default: Option<String>,
    overrides: Vec<(PathBuf, String)>,
}

impl RustupSettings {
    fn read(home: &Path) -> RustupSettings {
        std::fs::read_to_string(home.join("settings.toml"))
            .map(|t| RustupSettings::parse(&t))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> RustupSettings {
        let mut out = RustupSettings::default();
        let mut table = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                table = line
                    .trim_matches(|c| c == '[' || c == ']')
                    .trim()
                    .to_string();
                continue;
            }
            if table.is_empty() {
                if let Some(v) = toml_string(line, "default_toolchain") {
                    out.default = Some(v);
                }
            } else if table == "overrides" {
                if let Some((k, v)) = line.split_once('=') {
                    let dir = k.trim().trim_matches('"').replace("\\\\", "\\");
                    let name = v.trim().trim_matches('"').to_string();
                    out.overrides.push((PathBuf::from(dir), name));
                }
            }
        }
        out
    }
}

enum Wanted {
    Channel(String),
    /// A toolchain file's `path`, with the file's name.
    Folder(PathBuf, String),
}

/// The workspace's pin: from its folder up, a directory override or a
/// toolchain file, the nearer first (at one folder, the override).
fn pinned(root: &Path, settings: &RustupSettings) -> Option<(Wanted, String)> {
    for dir in root.ancestors() {
        if let Some((_, name)) = settings.overrides.iter().find(|(d, _)| d == dir) {
            return Some((Wanted::Channel(name.clone()), "directory override".into()));
        }
        for file in ["rust-toolchain", "rust-toolchain.toml"] {
            let Ok(text) = std::fs::read_to_string(dir.join(file)) else {
                continue;
            };
            return toolchain_file(&text, dir).map(|w| (w, file.to_string()));
        }
    }
    None
}

/// A toolchain file's wish: `[toolchain] channel` or `path`, or the old
/// form, a channel alone on its line.
fn toolchain_file(text: &str, dir: &Path) -> Option<Wanted> {
    let mut table = String::new();
    let mut tomlish = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            tomlish = true;
            table = line
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_string();
            continue;
        }
        if line.contains('=') {
            tomlish = true;
        }
        if table == "toolchain" {
            if let Some(c) = toml_string(line, "channel") {
                return Some(Wanted::Channel(c));
            }
            if let Some(p) = toml_string(line, "path") {
                let p = PathBuf::from(p);
                let p = if p.is_absolute() { p } else { dir.join(p) };
                return Some(Wanted::Folder(p, "rust-toolchain.toml".into()));
            }
        }
        if !tomlish {
            return Some(Wanted::Channel(line.to_string()));
        }
    }
    None
}

/// `cargo +nightly ...`, `rustc +beta ...`: the line names its toolchain.
pub fn opt_out(program: &str, first: Option<&str>) -> bool {
    matches!(program, "cargo" | "rustc" | "rustdoc" | "rustup")
        && first.is_some_and(|a| a.starts_with('+'))
}

// ---- probing ---------------------------------------------------------------------

pub fn probe(root: &Path, found: &mut Discovery) {
    for t in &mut found.toolchains {
        if t.version.is_some() {
            continue;
        }
        let rustc = t
            .tool("rustc")
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("rustc"));
        t.version = rustc_release(&rustc, &t.env);
    }
    // rustup's own answer, when it decides and is installed.
    if found.detected.as_deref() != Some(PATH_KEY) {
        if let Some((name, reason)) = rustup_active(root) {
            if found.find(&name).is_some() {
                found.detected = Some(name);
                found.reason = Some(reason);
                found.missing = None;
            }
        }
    }
}

fn quiet(cmd: &mut std::process::Command) {
    cmd.stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

/// `release:` of `rustc -vV`.
pub fn rustc_release(rustc: &Path, env: &[(String, String)]) -> Option<String> {
    let mut cmd = std::process::Command::new(rustc);
    cmd.arg("-vV").envs(env.iter().map(|(k, v)| (k, v)));
    quiet(&mut cmd);
    let out = cmd.output().ok().filter(|o| o.status.success())?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("release: "))
        .map(|v| v.trim().to_string())
}

/// `rustup show active-toolchain` in `root`: the name and rustup's reason.
fn rustup_active(root: &Path) -> Option<(String, String)> {
    let rustup = find_on("rustup", std::env::var_os("PATH").as_deref())?;
    let mut cmd = std::process::Command::new(rustup);
    cmd.args(["show", "active-toolchain"]).current_dir(root);
    quiet(&mut cmd);
    let out = cmd.output().ok().filter(|o| o.status.success())?;
    parse_active(&String::from_utf8_lossy(&out.stdout))
}

/// `stable-x86_64-unknown-linux-gnu (default)` and its newer and older forms.
fn parse_active(text: &str) -> Option<(String, String)> {
    let line = text.lines().find(|l| !l.trim().is_empty())?.trim();
    let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
    let reason = rest
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    let reason = if reason.is_empty() {
        "rustup".to_string()
    } else {
        reason.to_string()
    };
    Some((name.to_string(), reason))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }

    fn rustup_home(dir: &Path, names: &[&str]) -> PathBuf {
        let home = dir.join("rustup");
        for name in names {
            touch(
                &home
                    .join("toolchains")
                    .join(name)
                    .join("bin")
                    .join(exe("cargo")),
            );
            touch(
                &home
                    .join("toolchains")
                    .join(name)
                    .join("bin")
                    .join(exe("rustc")),
            );
        }
        home
    }

    #[test]
    fn channels_without_their_triple() {
        assert_eq!(channel_of("stable-x86_64-unknown-linux-gnu"), "stable");
        assert_eq!(
            channel_of("nightly-2024-05-01-aarch64-apple-darwin"),
            "nightly-2024-05-01"
        );
        assert_eq!(channel_of("1.80.0-x86_64-pc-windows-msvc"), "1.80.0");
        assert_eq!(channel_of("my-toolchain"), "my-toolchain");
    }

    #[test]
    fn rustups_settings() {
        let s = RustupSettings::parse(
            "default_toolchain = \"stable-x86_64-unknown-linux-gnu\"\nprofile = \"default\"\nversion = \"12\"\n\n[overrides]\n\"/home/u/p\" = \"nightly-x86_64-unknown-linux-gnu\"\n",
        );
        assert_eq!(
            s.default.as_deref(),
            Some("stable-x86_64-unknown-linux-gnu")
        );
        assert_eq!(
            s.overrides,
            vec![(
                PathBuf::from("/home/u/p"),
                "nightly-x86_64-unknown-linux-gnu".into()
            )]
        );
    }

    #[test]
    fn toolchain_files() {
        let dir = Path::new("/w");
        let channel = |t: &str| match toolchain_file(t, dir) {
            Some(Wanted::Channel(c)) => Some(c),
            _ => None,
        };
        assert_eq!(
            channel("[toolchain]\nchannel = \"1.80.0\"\ncomponents = [\"clippy\"]\n").as_deref(),
            Some("1.80.0")
        );
        assert_eq!(
            channel("nightly-2024-01-01\n").as_deref(),
            Some("nightly-2024-01-01")
        );
        assert!(matches!(
            toolchain_file("[toolchain]\npath = \"tc\"\n", dir),
            Some(Wanted::Folder(p, _)) if p == Path::new("/w/tc")
        ));
    }

    #[test]
    fn the_active_toolchains_reason() {
        assert_eq!(
            parse_active("stable-x86_64-unknown-linux-gnu (default)\n"),
            Some(("stable-x86_64-unknown-linux-gnu".into(), "default".into()))
        );
        assert_eq!(
            parse_active(
                "nightly-x86_64-unknown-linux-gnu (overridden by '/w/rust-toolchain.toml')"
            )
            .unwrap()
            .1,
            "overridden by '/w/rust-toolchain.toml'"
        );
    }

    #[test]
    fn a_plain_cargo_on_path_is_what_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let home = rustup_home(tmp.path(), &["stable-x86_64-unknown-linux-gnu"]);
        let bin = tmp.path().join("profile/bin");
        touch(&bin.join(exe("cargo")));
        touch(&bin.join(exe("rustc")));
        let env = Env {
            path: Some(std::env::join_paths([&bin]).unwrap()),
            rustup_home: Some(home.clone()),
            rustup_toolchain: None,
        };
        let found = discover_in(tmp.path(), &env);
        let keys: Vec<&str> = found.toolchains.iter().map(|t| t.key.as_str()).collect();
        assert_eq!(keys, vec!["stable-x86_64-unknown-linux-gnu", PATH_KEY]);
        assert_eq!(found.detected.as_deref(), Some(PATH_KEY));
        let path = found.find(PATH_KEY).unwrap();
        assert_eq!(path.tool("cargo"), Some(bin.join(exe("cargo")).as_path()));
        assert!(path.path.is_empty());
        let stable = found.find("stable-x86_64-unknown-linux-gnu").unwrap();
        assert_eq!(stable.short, "stable");
        assert_eq!(
            stable.path,
            vec![home.join("toolchains/stable-x86_64-unknown-linux-gnu/bin")]
        );
        assert!(stable.env.contains(&(
            "RUSTUP_TOOLCHAIN".into(),
            "stable-x86_64-unknown-linux-gnu".into()
        )));
    }

    #[test]
    fn rustups_proxies_follow_its_rules() {
        let tmp = tempfile::tempdir().unwrap();
        let triple = "x86_64-unknown-linux-gnu";
        let stable = format!("stable-{triple}");
        let nightly = format!("nightly-{triple}");
        let home = rustup_home(tmp.path(), &[&stable, &nightly]);
        std::fs::write(
            home.join("settings.toml"),
            format!("default_toolchain = \"{stable}\"\n"),
        )
        .unwrap();
        let cargo_bin = tmp.path().join("cargo/bin");
        touch(&cargo_bin.join(exe("cargo")));
        touch(&cargo_bin.join(exe("rustup")));
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(ws.join("src")).unwrap();
        let env = Env {
            path: Some(std::env::join_paths([&cargo_bin]).unwrap()),
            rustup_home: Some(home.clone()),
            rustup_toolchain: None,
        };
        // No PATH toolchain: the proxy is rustup's.
        let found = discover_in(&ws, &env);
        assert_eq!(found.toolchains.len(), 2);
        assert_eq!(found.detected.as_deref(), Some(stable.as_str()));
        assert_eq!(found.reason.as_deref(), Some("rustup default"));
        // A toolchain file in the workspace pins a channel.
        std::fs::write(
            ws.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"nightly\"\n",
        )
        .unwrap();
        let found = discover_in(&ws.join("src"), &env);
        assert_eq!(found.detected.as_deref(), Some(nightly.as_str()));
        assert_eq!(found.reason.as_deref(), Some("rust-toolchain.toml"));
        // One nobody installed is missing, not installed.
        std::fs::write(
            ws.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.70.0\"\n",
        )
        .unwrap();
        let found = discover_in(&ws, &env);
        assert_eq!(found.detected, None);
        assert_eq!(found.missing.as_deref(), Some("1.70.0"));
        // A directory override beats the file in the same folder.
        std::fs::write(
            home.join("settings.toml"),
            format!(
                "default_toolchain = \"{stable}\"\n[overrides]\n\"{}\" = \"{stable}\"\n",
                ws.display()
            ),
        )
        .unwrap();
        let found = discover_in(&ws, &env);
        assert_eq!(found.detected.as_deref(), Some(stable.as_str()));
        assert_eq!(found.reason.as_deref(), Some("directory override"));
        // WEEP's own RUSTUP_TOOLCHAIN beats them all.
        let env = Env {
            rustup_toolchain: Some("nightly".into()),
            ..env
        };
        assert_eq!(
            discover_in(&ws, &env).detected.as_deref(),
            Some(nightly.as_str())
        );
    }

    #[test]
    fn a_folder_names_a_toolchain() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("my-rust");
        touch(&dir.join("bin").join(exe("cargo")));
        touch(&dir.join("bin").join(exe("rustc")));
        let t = from_folder(&dir).unwrap();
        assert_eq!(t.key, dir.display().to_string());
        assert_eq!(from_folder(&dir.join("bin")).unwrap().key, t.key);
        assert!(from_folder(tmp.path()).is_none());
        assert!(t.env.iter().any(|(k, _)| k == "RUSTC"));
    }

    #[test]
    fn plus_toolchain_opts_out() {
        assert!(opt_out("cargo", Some("+nightly")));
        assert!(!opt_out("cargo", Some("build")));
        assert!(!opt_out("git", Some("+x")));
    }

    /// The machine's own toolchains, found and probed (whatever this
    /// machine has: a `PATH` cargo, rustup's, or both; the test runs under
    /// cargo, so there is at least one).
    #[test]
    fn this_machines_toolchains() {
        let root = std::env::current_dir().unwrap();
        let mut found = discover(&root);
        assert!(
            !found.toolchains.is_empty(),
            "no toolchain found: {found:?}"
        );
        probe(&root, &mut found);
        let effective = found.effective(None).expect("an effective toolchain");
        assert!(effective.version.is_some(), "no version: {effective:?}");
        eprintln!(
            "{}",
            found
                .toolchains
                .iter()
                .map(|t| format!("{} {} {:?} ({})", t.key, t.label(), t.home, t.source))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}
