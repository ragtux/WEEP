//! WEEP's toolchains (M10), free of gpui: Fleet's `toolchains` setting and
//! `select-toolchain` action, for every language that supplies a kind.
//!
//! - [`Kind`]: what a language supplies, as data and three functions: its
//!   id (the `kind` of a `toolchains` entry), its name, the file extensions
//!   that make it present in a workspace, how its toolchains are found
//!   ([`Kind::discover`], file reads only), how one is asked for its version
//!   ([`Kind::probe`], which runs it) and when a command line picks its own
//!   toolchain ([`Kind::opt_out`]). [`kinds`] is the table: Rust's row
//!   ([`rust`]) and Node.js's ([`node`], the web pack). The language
//!   table's rows name them.
//! - [`Toolchain`]: one found, as the list shows it (name, version, where
//!   it was found) and as a process gets it (its programs by name, the
//!   folders put first on `PATH`, the variables set).
//! - [`Discovery`]: a kind's toolchains for a workspace, with the one its
//!   own rules pick when nothing is chosen ([`Discovery::detected`]).
//! - The **resolver**: the toolchains chosen per workspace root
//!   ([`activate`]) and [`command`]/[`resolve`], through which every process
//!   of a language's tools starts (the language server, the runs, the
//!   tests, the build tool's jobs, the debugger's build, the version
//!   probes). A process started in a folder under a root gets that root's
//!   choice: a bare program name that a chosen toolchain has becomes that
//!   toolchain's program, and the toolchain's variables and `PATH` go with
//!   it. With nothing chosen the resolver changes nothing, so a workspace
//!   whose user never chose runs what it ran before.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

pub mod node;
pub mod rust;

/// A kind of toolchain, supplied by a language.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    /// The `kind` of a `toolchains` entry.
    pub id: &'static str,
    /// The language's name, for titles and tooltips.
    pub name: &'static str,
    /// A file with one of these extensions makes the kind present in a
    /// workspace (rule 4 of admission: nothing shows before).
    pub extensions: &'static [&'static str],
    /// The toolchains on this machine for the workspace at the given root,
    /// from files alone (no process starts).
    pub discover: fn(&Path) -> Discovery,
    /// A toolchain named by its folder (a `toolchains` entry whose key is a
    /// path), when the folder holds one.
    pub from_folder: fn(&Path) -> Option<Toolchain>,
    /// Fills in what only running the toolchains tells (their versions;
    /// the version manager's own answer to which one is detected). Starts
    /// processes: call it off the UI thread, and only once the user wants
    /// the answer or the language's tools run anyway.
    pub probe: fn(&Path, &mut Discovery),
    /// Whether a command line names its own toolchain, which the choice
    /// then leaves alone (`cargo +nightly ...`): the program's file name
    /// and its first argument.
    pub opt_out: fn(&str, Option<&str>) -> bool,
    /// The programs whose path the selector shows for a toolchain, the
    /// first it has (M12).
    pub programs: &'static [&'static str],
    /// The line that installs a toolchain the workspace names and the
    /// machine lacks (WEEP installs none; M12).
    pub install: fn(&str) -> String,
    /// What the language calls one of its toolchains, in the status item's
    /// tooltip and the selector's add row ("Select Rust Toolchain...",
    /// Fleet's "Select Node.js Interpreter...").
    pub noun: &'static str,
    /// Fleet's settings key that lists further toolchains of the kind by
    /// their paths (`nodejs.interpreters`), where Fleet has one: each
    /// entry is read with [`Kind::from_folder`], and the selector's "Edit
    /// in settings.json" opens the user's file at it, as Fleet's does.
    pub list_key: Option<&'static str>,
    /// A bare program of the kind does not read the workspace's pin by
    /// itself (`node` knows nothing of an `.nvmrc`; `cargo` through rustup
    /// reads `rust-toolchain.toml`), so the detected toolchain is applied
    /// where the user chose none.
    pub follows_pin: bool,
}

/// Every kind WEEP knows (M11 moves this table into the language table).
pub fn kinds() -> &'static [Kind] {
    static KINDS: [Kind; 2] = [rust::KIND, node::KIND];
    &KINDS
}

/// The kind with this id.
pub fn kind(id: &str) -> Option<&'static Kind> {
    kinds().iter().find(|k| k.id == id)
}

impl Kind {
    /// Whether a workspace file at `path` (relative or not) is this kind's.
    pub fn owns(&self, path: &str) -> bool {
        Path::new(path)
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|e| self.extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
    }

    /// [`Kind::discover`], with the toolchain a chosen key names by its
    /// folder added when discovery did not find it.
    pub fn discover_with(&self, root: &Path, chosen: Option<&str>) -> Discovery {
        let mut found = (self.discover)(root);
        if let Some(key) = chosen {
            let path = Path::new(key);
            if found.find(key).is_none() && path.is_absolute() {
                if let Some(t) = (self.from_folder)(path) {
                    found.toolchains.push(t);
                }
            }
        }
        found
    }
}

/// A toolchain found on this machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Toolchain {
    /// Its kind's id.
    pub kind: &'static str,
    /// What a `toolchains` entry names it by: stable across runs (a version
    /// manager's name for it, `PATH`, or its folder).
    pub key: String,
    /// The list's text.
    pub name: String,
    /// The short form the status bar shows before the version.
    pub short: String,
    /// Its version, once known (from a file, or from [`Kind::probe`]).
    pub version: Option<String>,
    /// Where it was found ("rustup", "PATH", a file's name).
    pub source: String,
    /// Its folder, when it has one of its own.
    pub home: Option<PathBuf>,
    /// Its programs by name (without the platform's executable suffix).
    pub tools: Vec<(String, PathBuf)>,
    /// Folders put first on `PATH` for its processes.
    pub path: Vec<PathBuf>,
    /// Variables set for its processes.
    pub env: Vec<(String, String)>,
}

impl Toolchain {
    /// The program it has under `name` (`cargo`, `cargo.exe`).
    pub fn tool(&self, name: &str) -> Option<&Path> {
        let name = strip_exe(name);
        self.tools
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p.as_path())
    }

    /// The status bar's words: the short name and the version.
    pub fn label(&self) -> String {
        match &self.version {
            Some(v) if !self.short.contains(v.as_str()) => format!("{} {v}", self.short),
            _ => self.short.clone(),
        }
    }
}

fn strip_exe(name: &str) -> &str {
    name.strip_suffix(".exe").unwrap_or(name)
}

/// A kind's toolchains for one workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Discovery {
    pub toolchains: Vec<Toolchain>,
    /// The key of the one the kind's own rules pick when nothing is chosen
    /// (what a bare `cargo` in the workspace runs).
    pub detected: Option<String>,
    /// Why that one ("rustup default", "rust-toolchain.toml", "PATH").
    pub reason: Option<String>,
    /// What the workspace asks for and this machine lacks (a pinned
    /// channel nobody installed); WEEP installs nothing.
    pub missing: Option<String>,
}

impl Discovery {
    pub fn find(&self, key: &str) -> Option<&Toolchain> {
        self.toolchains.iter().find(|t| t.key == key)
    }

    /// The toolchain in use: the chosen one when it is here, else the
    /// detected one, else the first.
    pub fn effective(&self, chosen: Option<&str>) -> Option<&Toolchain> {
        chosen
            .and_then(|k| self.find(k))
            .or_else(|| self.detected.as_deref().and_then(|k| self.find(k)))
            .or_else(|| self.toolchains.first())
    }

    /// Whether `key` is chosen but not on this machine.
    pub fn chosen_missing(&self, chosen: Option<&str>) -> bool {
        chosen.is_some_and(|k| self.find(k).is_none())
    }
}

// ---- the resolver ----------------------------------------------------------------

/// The chosen toolchains of each workspace root.
static ACTIVE: Mutex<Vec<(PathBuf, Vec<Toolchain>)>> = Mutex::new(Vec::new());

fn active_lock() -> MutexGuard<'static, Vec<(PathBuf, Vec<Toolchain>)>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Makes `toolchain` the one of its kind for every process started under
/// `root`; `None` takes the kind's choice away (the processes then run
/// what they would without WEEP).
pub fn activate(root: &Path, kind: &str, toolchain: Option<Toolchain>) {
    let mut all = active_lock();
    let ix = match all.iter().position(|(r, _)| r == root) {
        Some(ix) => ix,
        None => {
            all.push((root.to_path_buf(), Vec::new()));
            all.len() - 1
        }
    };
    let list = &mut all[ix].1;
    list.retain(|t| t.kind != kind);
    list.extend(toolchain);
    if list.is_empty() {
        all.remove(ix);
    }
}

/// Forgets every choice for `root` (its window closed).
pub fn deactivate(root: &Path) {
    active_lock().retain(|(r, _)| r != root);
}

/// The toolchains chosen for processes in `dir`: those of the deepest
/// activated root holding it.
pub fn active(dir: &Path) -> Vec<Toolchain> {
    let dir = absolute(dir);
    let all = active_lock();
    all.iter()
        .filter(|(root, _)| dir.starts_with(root))
        .max_by_key(|(root, _)| root.components().count())
        .map(|(_, list)| list.clone())
        .unwrap_or_default()
}

/// The chosen toolchain of `kind` for processes in `dir`.
pub fn active_of(kind: &str, dir: &Path) -> Option<Toolchain> {
    active(dir).into_iter().find(|t| t.kind == kind)
}

fn absolute(dir: &Path) -> PathBuf {
    if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|c| c.join(dir))
            .unwrap_or_else(|_| dir.to_path_buf())
    }
}

/// What a process becomes under the choice: its program and the
/// variables set for it (over the inherited environment).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolved {
    pub program: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    /// The toolchains that applied, by key.
    pub applied: Vec<String>,
}

impl Resolved {
    /// The program a spawn names. Windows starts a bare name only as an
    /// `.exe`, and npm, pnpm and yarn are `.cmd` files: one found on the
    /// `PATH` the process gets (`own_path` when the caller sets one, else
    /// the one set here, else WEEP's own) is named whole. The standard
    /// library then quotes the arguments for `cmd`, and refuses those it
    /// cannot. Elsewhere the program as it is.
    pub fn spawned(&self, own_path: Option<&OsStr>) -> PathBuf {
        if !cfg!(windows) {
            return self.program.clone();
        }
        let path = own_path
            .map(OsString::from)
            .or_else(|| {
                let mut set = self.env.iter().rev();
                set.find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
                    .map(|(_, v)| v.clone())
            })
            .or_else(|| std::env::var_os("PATH"));
        script_on(&self.program, path.as_deref()).unwrap_or_else(|| self.program.clone())
    }
}

/// The `.cmd` file a bare `program` without a suffix means on `path`, when
/// no `.exe` of that name comes before it (Windows; nowhere else is one
/// found).
pub fn script_on(program: &Path, path: Option<&OsStr>) -> Option<PathBuf> {
    if program.components().count() != 1 || program.extension().is_some() {
        return None;
    }
    let found = find_on(program.to_str()?, path)?;
    found
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"))
        .then_some(found)
}

/// `program` with `args`, started in `dir`, under the choice for `dir`.
pub fn resolve<S: AsRef<OsStr>>(program: &Path, args: &[S], dir: &Path) -> Resolved {
    resolve_with(program, args, &active(dir), std::env::var_os("PATH"))
}

/// [`resolve`] against given toolchains and an inherited `PATH`.
pub fn resolve_with<S: AsRef<OsStr>>(
    program: &Path,
    args: &[S],
    toolchains: &[Toolchain],
    inherited_path: Option<OsString>,
) -> Resolved {
    let mut out = Resolved {
        program: program.to_path_buf(),
        ..Resolved::default()
    };
    if toolchains.is_empty() {
        return out;
    }
    let file = program
        .file_name()
        .and_then(OsStr::to_str)
        .map(strip_exe)
        .unwrap_or_default()
        .to_string();
    let first = args.first().and_then(|a| a.as_ref().to_str());
    let bare = program.components().count() == 1 && !program.is_absolute();
    let mut path_front: Vec<PathBuf> = Vec::new();
    for t in toolchains {
        let Some(kind) = kind(t.kind) else { continue };
        if (kind.opt_out)(&file, first) {
            continue;
        }
        if bare {
            if let Some(p) = t.tool(&file) {
                out.program = p.to_path_buf();
            }
        }
        for (k, v) in &t.env {
            out.env.retain(|(ok, _)| ok != OsStr::new(k));
            out.env.push((k.into(), v.into()));
        }
        path_front.extend(t.path.iter().cloned());
        out.applied.push(t.key.clone());
    }
    if !path_front.is_empty() {
        let rest = inherited_path
            .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
            .unwrap_or_default();
        let mut dirs = path_front;
        for d in rest {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        if let Ok(joined) = std::env::join_paths(dirs) {
            out.env.push(("PATH".into(), joined));
        }
    }
    out
}

/// A `std::process::Command` for `program` with `args`, under the choice
/// for `dir` (the program replaced, the variables set). The caller sets
/// the directory, its own variables (which win), the pipes.
pub fn command<S: AsRef<OsStr>>(
    program: impl AsRef<Path>,
    args: &[S],
    dir: &Path,
) -> std::process::Command {
    let resolved = resolve(program.as_ref(), args, dir);
    let mut cmd = std::process::Command::new(resolved.spawned(None));
    cmd.args(args);
    for (k, v) in &resolved.env {
        cmd.env(k, v);
    }
    cmd
}

// ---- shared by the kinds ---------------------------------------------------------

/// The first `name` (with the platform's executable suffixes) on `path`.
pub fn find_on(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let path = path?;
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd"), name.into()]
    } else {
        vec![name.into()]
    };
    std::env::split_paths(path).find_map(|dir| {
        names
            .iter()
            .map(|n| dir.join(n))
            .find(|candidate| candidate.is_file())
    })
}

/// The programs in a folder, by name without the executable suffix.
pub fn tools_in(bin: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(bin) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            if cfg!(windows) && !name.ends_with(".exe") {
                return None;
            }
            Some((strip_exe(name).to_string(), p.clone()))
        })
        .collect();
    out.sort();
    out
}

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// `path` with the home folder written `~`, for the list.
pub fn tilde(path: &Path) -> String {
    if let Some(home) = home() {
        if let Ok(rest) = path.strip_prefix(&home) {
            return if rest.as_os_str().is_empty() {
                "~".into()
            } else {
                format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
            };
        }
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(key: &str, bin: &str) -> Toolchain {
        Toolchain {
            kind: "rust",
            key: key.into(),
            name: key.into(),
            short: key.into(),
            tools: vec![
                ("cargo".into(), PathBuf::from(bin).join("cargo")),
                ("rustc".into(), PathBuf::from(bin).join("rustc")),
            ],
            path: vec![PathBuf::from(bin)],
            env: vec![("CARGO".into(), format!("{bin}/cargo"))],
            ..Toolchain::default()
        }
    }

    #[test]
    fn nothing_chosen_changes_nothing() {
        let r = resolve_with::<&str>(Path::new("cargo"), &["build"], &[], None);
        assert_eq!(r.program, PathBuf::from("cargo"));
        assert!(r.env.is_empty() && r.applied.is_empty());
    }

    #[test]
    fn a_bare_name_becomes_the_toolchains_program() {
        let t = chain("beta", "/tc/bin");
        let r = resolve_with(
            Path::new("cargo"),
            &["test"],
            std::slice::from_ref(&t),
            Some(OsString::from("/usr/bin")),
        );
        assert_eq!(r.program, PathBuf::from("/tc/bin/cargo"));
        assert!(r.env.contains(&("CARGO".into(), "/tc/bin/cargo".into())));
        let path = r.env.iter().find(|(k, _)| k == "PATH").unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&path.1).collect();
        assert_eq!(
            dirs,
            vec![PathBuf::from("/tc/bin"), PathBuf::from("/usr/bin")]
        );
        // A program it lacks keeps its name but gets the environment.
        let other = resolve_with::<&str>(Path::new("git"), &[], std::slice::from_ref(&t), None);
        assert_eq!(other.program, PathBuf::from("git"));
        assert_eq!(other.applied, vec!["beta".to_string()]);
        // A path is left as it is.
        let abs = resolve_with::<&str>(Path::new("/x/cargo"), &[], &[t], None);
        assert_eq!(abs.program, PathBuf::from("/x/cargo"));
    }

    /// Windows: a bare name that is a `.cmd` file on the `PATH` is named
    /// whole; an `.exe` before it, a path and a name with a suffix are left
    /// to the system. The caller's own `PATH` comes before the one set.
    #[cfg(windows)]
    #[test]
    fn a_bare_name_is_its_cmd_file() {
        let dir = tempfile::tempdir().unwrap();
        let (bin, other) = (dir.path().join("bin"), dir.path().join("other"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(bin.join("weep-says.cmd"), "").unwrap();
        std::fs::write(other.join("weep-says.exe"), "").unwrap();
        let path = |dirs: &[&Path]| std::env::join_paths(dirs).unwrap();
        let found = |name: &str, dirs: &[&Path]| script_on(Path::new(name), Some(&path(dirs)));
        let script = bin.join("weep-says.cmd");
        assert_eq!(found("weep-says", &[&bin, &other]), Some(script.clone()));
        assert_eq!(found("weep-says", &[&other, &bin]), None);
        assert_eq!(found("weep-says.cmd", &[&bin]), None);
        assert_eq!(found("./weep-says", &[&bin]), None);
        assert_eq!(found("weep-none", &[&bin]), None);

        let resolved = Resolved {
            program: "weep-says".into(),
            env: vec![("Path".into(), path(&[&bin]))],
            ..Resolved::default()
        };
        assert_eq!(resolved.spawned(None), script);
        assert_eq!(
            resolved.spawned(Some(&path(&[&other]))),
            PathBuf::from("weep-says")
        );
    }

    #[test]
    fn a_command_line_with_its_own_toolchain_is_left_alone() {
        let t = chain("beta", "/tc/bin");
        let r = resolve_with(Path::new("cargo"), &["+nightly", "build"], &[t], None);
        assert_eq!(r.program, PathBuf::from("cargo"));
        assert!(r.env.is_empty());
    }

    #[test]
    fn the_deepest_root_holding_the_folder_applies() {
        let outer = std::env::temp_dir().join("weep-toolchain-registry-outer");
        let inner = outer.join("inner");
        activate(&outer, "rust", Some(chain("a", "/a/bin")));
        activate(&inner, "rust", Some(chain("b", "/b/bin")));
        assert_eq!(active(&inner.join("src"))[0].key, "b");
        assert_eq!(active(&outer.join("src"))[0].key, "a");
        assert!(active(Path::new("/elsewhere")).is_empty());
        activate(&inner, "rust", None);
        assert_eq!(active(&inner)[0].key, "a");
        deactivate(&outer);
        assert!(active(&inner).is_empty());
    }

    #[test]
    fn the_effective_toolchain() {
        let d = Discovery {
            toolchains: vec![chain("a", "/a"), chain("b", "/b")],
            detected: Some("b".into()),
            ..Discovery::default()
        };
        assert_eq!(d.effective(None).unwrap().key, "b");
        assert_eq!(d.effective(Some("a")).unwrap().key, "a");
        assert_eq!(d.effective(Some("gone")).unwrap().key, "b");
        assert!(d.chosen_missing(Some("gone")) && !d.chosen_missing(Some("a")));
    }

    #[test]
    fn a_kind_owns_its_files() {
        let rust = kind("rust").unwrap();
        assert!(rust.owns("src/main.rs") && !rust.owns("Cargo.toml") && !rust.owns("rs"));
    }
}
