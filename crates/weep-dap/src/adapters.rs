//! Where the debug adapter is on this machine, and what it needs to show
//! Rust well. lldb-dap (LLVM's adapter, `lldb-vscode` before LLVM 18)
//! debugs C, C++ and Rust through LLDB; Rust's own value formatters ship
//! with the toolchain (`rust-lldb` loads them) and are loaded here through
//! the launch's `initCommands`.

use crate::AdapterCommand;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The name WEEP gives LLDB's adapter, whatever its program is called
/// (`lldb-vscode` before LLVM 18): the language table's `adapter` for the
/// languages LLDB debugs (`weep_lang`, Rust's row).
pub const LLDB_DAP: &str = "lldb-dap";

/// The adapter for a program of no language the table knows (a `command`
/// row of run.json, a process attached to): LLDB's, which debugs whatever
/// has native debug information.
pub const NATIVE: &str = LLDB_DAP;

/// The adapter the language table names (`weep_lang::Language::adapter`),
/// where it is on this machine. `None` when it is not installed, or the
/// name is none WEEP knows.
pub fn find(name: &str) -> Option<AdapterCommand> {
    match name {
        LLDB_DAP => AdapterCommand::find_lldb(),
        _ => None,
    }
}

/// Whether `name` is an adapter WEEP knows how to look for.
pub fn known(name: &str) -> bool {
    name == LLDB_DAP
}

/// What to say where [`find`] found nothing: what was looked for and what
/// brings it (WEEP downloads no adapter).
pub fn missing(name: &str) -> String {
    match name {
        LLDB_DAP => {
            let how = if cfg!(target_os = "macos") {
                "It comes with Xcode or its command line tools (xcode-select --install)"
            } else if cfg!(windows) {
                "It comes with LLVM for Windows (winget install LLVM.LLVM)"
            } else {
                "It comes with LLDB (the lldb package of most distributions)"
            };
            format!("Debugging needs lldb-dap (or lldb-vscode) on PATH. {how}.")
        }
        other => format!("Debugging needs {other} on PATH."),
    }
}

impl AdapterCommand {
    /// The adapter is LLDB's: its `repl` runs LLDB commands behind the
    /// command escape, it evaluates Rust paths through LLDB's evaluator
    /// and takes the Rust panic breakpoint as an LLDB regex breakpoint.
    pub fn is_lldb(&self) -> bool {
        self.name == LLDB_DAP
    }

    /// lldb-dap: on `PATH`, then `xcrun -f lldb-dap` on macOS, then the
    /// versioned LLVM installs on Linux (`lldb-dap-NN` on `PATH`,
    /// `/usr/lib/llvm-NN/bin/lldb-dap`), then `lldb-vscode` (its old name)
    /// the same ways. `None` when none is installed.
    pub fn find_lldb() -> Option<AdapterCommand> {
        let program = lldb_candidates().into_iter().find(|p| p.is_file())?;
        Some(AdapterCommand {
            name: LLDB_DAP.into(),
            program,
            args: Vec::new(),
        })
    }
}

fn lldb_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for name in ["lldb-dap", "lldb-vscode"] {
        out.extend(find_on_path(name));
        if cfg!(target_os = "macos") {
            out.extend(xcrun_find(name));
        }
        if cfg!(target_os = "linux") {
            out.extend(versioned_on_path(name));
            out.extend(versioned_llvm(name));
        }
    }
    out
}

/// `xcrun -f <name>`: Xcode's (or the command line tools') copy.
fn xcrun_find(name: &str) -> Option<PathBuf> {
    let out = std::process::Command::new("xcrun")
        .args(["-f", name])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    path.is_file().then_some(path)
}

/// `<name>-NN` anywhere on `PATH` (Debian's and Ubuntu's packages), newest
/// version first.
fn versioned_on_path(name: &str) -> Vec<PathBuf> {
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    let mut found: Vec<(u32, PathBuf)> = Vec::new();
    for dir in std::env::split_paths(&path) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if let Some(v) = version_suffix(&file, name) {
                found.push((v, entry.path()));
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|(_, p)| p).collect()
}

/// `/usr/lib/llvm-NN/bin/<name>`, newest version first.
fn versioned_llvm(name: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir("/usr/lib") else {
        return Vec::new();
    };
    let mut found: Vec<(u32, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let file = e.file_name();
            let v = version_suffix(&file.to_string_lossy(), "llvm")?;
            Some((v, e.path().join("bin").join(name)))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|(_, p)| p).collect()
}

/// `NN` out of `<name>-NN`.
fn version_suffix(file: &str, name: &str) -> Option<u32> {
    file.strip_prefix(name)?.strip_prefix('-')?.parse().ok()
}

/// The first `name` (with the platform's executable suffix) on `PATH`.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(&path)
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

/// The LLDB commands that teach LLDB Rust's types (what `rust-lldb` does):
/// the toolchain's `lldb_lookup.py` (with `lldb_commands` on toolchains
/// that still ship it) and, when the `rust-src` component is installed, a
/// source map from the `/rustc/<commit>` paths in std's debug info to it.
/// Empty without a `rustc` on `PATH` (rustup's or a distribution's: nixpkgs'
/// sysroot in the nix store has the files and LLDB's Python loads them),
/// or for a toolchain without the files. For WEEP's own folder: see
/// [`rust_init_commands_in`].
pub fn rust_init_commands() -> Vec<String> {
    let dir = std::env::current_dir().unwrap_or_default();
    rust_init_commands_in(&dir)
}

/// [`rust_init_commands`] for a debuggee started in `dir`: the `rustc` of
/// the toolchain chosen for the folder (M10, `weep-toolchain`), else the
/// one on `PATH`. Computed once per toolchain and process.
pub fn rust_init_commands_in(dir: &Path) -> Vec<String> {
    static COMMANDS: Mutex<Option<HashMap<Vec<String>, Vec<String>>>> = Mutex::new(None);
    let key = weep_toolchain::resolve(Path::new("rustc"), &[] as &[&str], dir).applied;
    if let Some(found) = COMMANDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&key))
    {
        return found.clone();
    }
    let commands = match rustc_line(dir, &["--print", "sysroot"]).map(PathBuf::from) {
        Some(sysroot) => {
            let commit = rustc_commit(dir);
            rust_init_commands_for(&sysroot, commit.as_deref())
        }
        None => Vec::new(),
    };
    COMMANDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key, commands.clone());
    commands
}

/// [`rust_init_commands`] for a given sysroot and rustc commit hash.
pub fn rust_init_commands_for(sysroot: &Path, commit: Option<&str>) -> Vec<String> {
    let etc = sysroot.join("lib/rustlib/etc");
    let lookup = etc.join("lldb_lookup.py");
    let mut out = Vec::new();
    if !lookup.is_file() {
        return out;
    }
    out.push(format!("command script import {}", quoted(&lookup)));
    let commands = etc.join("lldb_commands");
    if commands.is_file() {
        out.push(format!("command source -s true {}", quoted(&commands)));
    }
    let src = sysroot.join("lib/rustlib/src/rust");
    if let Some(commit) = commit.filter(|c| !c.is_empty()) {
        if src.is_dir() {
            out.push(format!(
                "settings append target.source-map /rustc/{commit} {}",
                quoted(&src)
            ));
        }
    }
    out
}

fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.display().to_string().replace('"', "\\\""))
}

fn rustc_output(dir: &Path, args: &[&str]) -> Option<String> {
    // M10: the rustc of the toolchain chosen for `dir`.
    let mut cmd = weep_toolchain::command("rustc", args, dir);
    cmd.stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::client::CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn rustc_line(dir: &Path, args: &[&str]) -> Option<String> {
    let text = rustc_output(dir, args)?;
    let line = text.lines().next()?.trim().to_string();
    (!line.is_empty()).then_some(line)
}

/// `commit-hash:` out of `rustc -vV`.
fn rustc_commit(dir: &Path) -> Option<String> {
    let text = rustc_output(dir, &["-vV"])?;
    commit_hash(&text)
}

fn commit_hash(verbose_version: &str) -> Option<String> {
    verbose_version
        .lines()
        .find_map(|l| l.strip_prefix("commit-hash:"))
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty() && h != "unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_adapter_is_found_by_the_tables_name() {
        // Whether LLDB's is installed is the machine's; the name's lookup is not.
        assert_eq!(
            find(LLDB_DAP).map(|a| a.name),
            AdapterCommand::find_lldb().map(|a| a.name)
        );
        assert!(find("debugpy").is_none());
        assert!(known(LLDB_DAP) && !known("debugpy"));
        assert!(missing(LLDB_DAP)
            .starts_with("Debugging needs lldb-dap (or lldb-vscode) on PATH. It comes with "));
        assert_eq!(NATIVE, LLDB_DAP);
    }

    #[test]
    fn lldb_is_known_by_its_name_not_its_program() {
        let adapter = |name: &str, program: &str| AdapterCommand {
            name: name.into(),
            program: PathBuf::from(program),
            args: Vec::new(),
        };
        assert!(adapter(LLDB_DAP, "/usr/bin/lldb-vscode-14").is_lldb());
        assert!(!adapter("codelldb", "/opt/codelldb/adapter").is_lldb());
        assert!(!adapter("debugpy", "/usr/bin/python3").is_lldb());
    }

    #[test]
    fn versions_are_read_off_the_name() {
        assert_eq!(version_suffix("lldb-dap-18", "lldb-dap"), Some(18));
        assert_eq!(version_suffix("llvm-17", "llvm"), Some(17));
        assert_eq!(version_suffix("lldb-dap", "lldb-dap"), None);
        assert_eq!(version_suffix("lldb-dapper", "lldb-dap"), None);
    }

    #[test]
    fn the_commit_hash_comes_from_rustc_vv() {
        let text = "rustc 1.98.1 (48a229cea 2026-09-01)\nbinary: rustc\ncommit-hash: 48a229ceaffe\nhost: aarch64-apple-darwin\n";
        assert_eq!(commit_hash(text).as_deref(), Some("48a229ceaffe"));
        assert_eq!(commit_hash("commit-hash: unknown\n"), None);
    }

    #[test]
    fn rust_formatters_load_from_the_sysroot() {
        let dir = tempfile::tempdir().unwrap();
        assert!(rust_init_commands_for(dir.path(), Some("abc")).is_empty());
        let etc = dir.path().join("lib/rustlib/etc");
        std::fs::create_dir_all(&etc).unwrap();
        std::fs::write(etc.join("lldb_lookup.py"), "").unwrap();
        let got = rust_init_commands_for(dir.path(), Some("abc"));
        assert_eq!(got.len(), 1);
        assert!(got[0].starts_with("command script import \""));
        assert!(got[0].ends_with("lldb_lookup.py\""));
        std::fs::write(etc.join("lldb_commands"), "").unwrap();
        std::fs::create_dir_all(dir.path().join("lib/rustlib/src/rust")).unwrap();
        let got = rust_init_commands_for(dir.path(), Some("abc"));
        assert_eq!(got.len(), 3);
        assert!(got[1].starts_with("command source -s true \""));
        assert!(got[2].starts_with("settings append target.source-map /rustc/abc \""));
    }

    #[test]
    fn the_path_lookup_finds_a_program() {
        // The test runs under cargo, so cargo is there.
        assert!(find_on_path("cargo").is_some());
        assert!(find_on_path("weep-no-such-program").is_none());
    }
}
