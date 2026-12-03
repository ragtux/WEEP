//! Where a language server is on this machine. Which servers run on a
//! file is the language table's (`weep_lang`, M11): [`find`] takes a row of
//! it. Fleet's `toolchains` setting names the toolchain a workspace uses
//! (M10, `weep-toolchain`): a server whose row names a toolchain kind is
//! that toolchain's own when it has one (rustup's `rust-analyzer`
//! component), else the one on `PATH`, else rustup's through `rustup
//! which`; it then runs under the toolchain (`Client::spawn`), so its cargo
//! and rustc are the chosen ones.

use std::path::{Path, PathBuf};

/// A server to start: its presentable name, the program and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerCommand {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The language table's row of the server, which says what is its own
    /// (its settings section, rust-analyzer's extras). Without one (a
    /// test's script) the server is treated as rust-analyzer always was.
    pub row: Option<&'static weep_lang::Server>,
}

impl ServerCommand {
    /// The section of `workspace/configuration` that is the server's own.
    pub fn section(&self) -> &str {
        self.row.map_or(self.name.as_str(), |r| r.section)
    }

    /// Whether the settings are also its `initializationOptions`.
    pub fn init_from_settings(&self) -> bool {
        self.row.is_none_or(|r| r.init_from_settings)
    }

    /// Whether rust-analyzer's experimental client capabilities are sent.
    pub fn rust_analyzer(&self) -> bool {
        self.row.is_none_or(|r| r.rust_analyzer)
    }
}

/// A server that is not on this machine: its row and where it was looked
/// for, in the order looked (rule 4 of admission: WEEP says what is
/// missing and downloads nothing by itself).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub server: &'static weep_lang::Server,
    pub looked: Vec<String>,
}

impl Missing {
    /// One line for a message: the server's name and where it was not.
    pub fn summary(&self) -> String {
        format!(
            "{} was not found ({})",
            self.server.name,
            self.looked.join(", ")
        )
    }
}

/// The LSP language id of a file: its language's in the language table
/// (`weep_lang`), `plaintext` for any other.
pub fn language_id(path: &Path) -> &'static str {
    weep_lang::of_path(path).map_or("plaintext", |l| l.id)
}

/// The table's row `server` on this machine, for the workspace at `root`
/// (M11): each of the row's programs in turn, the first found wins.
///
/// A row with a toolchain kind is looked for in the toolchain chosen for
/// the workspace first (M10: rustup's `rust-analyzer` component), then on
/// `PATH`, then through `rustup which`, and a candidate counts only when it
/// runs (rustup's proxy on `PATH` is a file also when the component is
/// missing). With a toolchain chosen the proxy on `PATH` is passed over:
/// under the choice's `RUSTUP_TOOLCHAIN` it would look for the component in
/// the chosen toolchain, which lacks it, so the binary of rustup's default
/// runs, against the chosen cargo and rustc. Any other row is the first of
/// its programs that is a file on `PATH`.
pub fn find(server: &'static weep_lang::Server, root: &Path) -> Result<ServerCommand, Missing> {
    let mut looked = Vec::new();
    let toolchain = server
        .toolchain
        .and_then(|kind| weep_toolchain::active_of(kind, root));
    for program in server.programs {
        let found = |path: PathBuf| ServerCommand {
            name: server.name.into(),
            program: path,
            args: program_args(program),
            row: Some(server),
        };
        let Some(kind) = server.toolchain else {
            match find_on_path(program.name) {
                Some(path) => return Ok(found(path)),
                None => looked.push(format!("{} on PATH", program.name)),
            }
            continue;
        };
        let own = toolchain
            .as_ref()
            .and_then(|t| t.tool(program.name).map(Path::to_path_buf));
        if toolchain.is_some() {
            looked.push(format!("{} in the chosen toolchain", program.name));
        }
        let chosen = toolchain.is_some();
        let on_path = find_on_path(program.name).filter(|p| {
            !chosen
                || !p
                    .parent()
                    .is_some_and(|d| d.join("rustup").is_file() || d.join("rustup.exe").is_file())
        });
        looked.push(format!("{} on PATH", program.name));
        let through_rustup = (kind == "rust")
            .then(|| {
                looked.push(format!("rustup which {}", program.name));
                rustup_which(program.name)
            })
            .flatten();
        let candidates = own.into_iter().chain(on_path).chain(through_rustup);
        if let Some(path) = candidates.into_iter().find(|p| runs(p)) {
            return Ok(found(path));
        }
    }
    Err(Missing { server, looked })
}

fn program_args(program: &weep_lang::Program) -> Vec<String> {
    program.args.iter().map(|a| a.to_string()).collect()
}

/// rust-analyzer with no workspace's toolchain chosen: on `PATH`, else the
/// toolchain's component through `rustup which` (the tests' server).
pub fn rust_analyzer() -> Option<ServerCommand> {
    let candidates = find_on_path("rust-analyzer")
        .into_iter()
        .chain(rustup_which("rust-analyzer"));
    for program in candidates {
        if runs(&program) {
            return Some(ServerCommand {
                name: "rust-analyzer".into(),
                program,
                args: Vec::new(),
                row: weep_lang::server("rust-analyzer"),
            });
        }
    }
    None
}

/// `program --version` exits 0: the binary exists and is not a dead proxy.
fn runs(program: &Path) -> bool {
    let mut cmd = std::process::Command::new(program);
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.status().is_ok_and(|s| s.success())
}

fn rustup_which(name: &str) -> Option<PathBuf> {
    let mut cmd = std::process::Command::new("rustup");
    cmd.args(["which", name])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    path.is_file().then_some(path)
}

/// The first `name` (with the platform's executable suffixes) on `PATH`.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names: Vec<String> = if cfg!(windows) {
        vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            name.to_string(),
        ]
    } else {
        vec![name.to_string()]
    };
    for dir in std::env::split_paths(&path) {
        for n in &names {
            let candidate = dir.join(n);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_is_on_the_path() {
        // The test runs under cargo, so cargo is there; the lookup must find it.
        assert!(find_on_path("cargo").is_some());
        assert!(find_on_path("weep-no-such-program").is_none());
    }

    #[test]
    fn a_files_language_id_is_its_rows() {
        assert_eq!(language_id(Path::new("src/main.rs")), "rust");
        assert_eq!(language_id(Path::new("a.jsonc")), "jsonc");
        assert_eq!(language_id(Path::new("notes.txt")), "plaintext");
    }

    #[test]
    fn a_missing_server_says_where_it_was_looked_for() {
        static NOWHERE: weep_lang::Server = weep_lang::Server {
            id: "nowhere",
            name: "Nowhere",
            programs: &[
                weep_lang::Program {
                    name: "weep-no-such-server",
                    args: &["--stdio"],
                },
                weep_lang::Program {
                    name: "weep-no-such-server-either",
                    args: &[],
                },
            ],
            root_markers: &[],
            roots: weep_lang::Roots::Workspace,
            settings: "weep.nowhere",
            section: "nowhere",
            init_from_settings: false,
            toolchain: None,
            rust_analyzer: false,
            install: None,
        };
        let missing = find(&NOWHERE, Path::new("/")).unwrap_err();
        assert_eq!(
            missing.looked,
            [
                "weep-no-such-server on PATH",
                "weep-no-such-server-either on PATH"
            ]
        );
        assert_eq!(
            missing.summary(),
            "Nowhere was not found (weep-no-such-server on PATH, \
             weep-no-such-server-either on PATH)"
        );
    }

    #[test]
    fn a_row_without_a_toolchain_is_the_first_program_on_path() {
        // `cargo` stands in for a server: it is on the tests' PATH.
        static CARGO: weep_lang::Server = weep_lang::Server {
            id: "c",
            name: "Stand-in",
            programs: &[
                weep_lang::Program {
                    name: "weep-no-such-server",
                    args: &[],
                },
                weep_lang::Program {
                    name: "cargo",
                    args: &["lsp", "--stdio"],
                },
            ],
            root_markers: &[],
            roots: weep_lang::Roots::Workspace,
            settings: "weep.c",
            section: "c",
            init_from_settings: false,
            toolchain: None,
            rust_analyzer: false,
            install: None,
        };
        let found = find(&CARGO, Path::new("/")).unwrap();
        assert_eq!(found.name, "Stand-in");
        assert_eq!(found.args, ["lsp", "--stdio"]);
        assert_eq!(Some(found.program), find_on_path("cargo"));
    }
}
