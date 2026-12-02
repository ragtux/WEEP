//! Which language server runs for which language, and where it is on this
//! machine. Rust uses the selected workspace toolchain when available.

use std::path::{Path, PathBuf};

/// A server to start: its presentable name, the program and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerCommand {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// The LSP language id of one of WEEP's languages (`weep_syntax::Language`
/// is named after the file type; the id is what servers expect).
pub fn language_id(language: &str) -> &'static str {
    match language.to_ascii_lowercase().as_str() {
        "rust" => "rust",
        "c" => "c",
        "c++" => "cpp",
        "go" => "go",
        "javascript" => "javascript",
        "jsx" => "javascriptreact",
        "typescript" => "typescript",
        "tsx" => "typescriptreact",
        "json" => "json",
        "toml" => "toml",
        "markdown" => "markdown",
        _ => "plaintext",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileLanguage {
    pub id: &'static str,
    pub display_name: &'static str,
}

/// Language id and status-bar label for files without a bundled grammar.
pub fn other_language_for_path(path: &Path) -> Option<FileLanguage> {
    let name = path.file_name()?.to_str()?;
    let (id, display_name) = match name {
        "go.mod" => ("go.mod", "Go Modules"),
        "go.work" => ("go.work", "Go Workspace"),
        "Gemfile" | "Rakefile" => ("ruby", "Ruby"),
        _ => match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "py" | "pyi" | "pyw" => ("python", "Python"),
            "cs" => ("csharp", "C#"),
            "java" => ("java", "Java"),
            "kt" | "kts" => ("kotlin", "Kotlin"),
            "php" | "phtml" => ("php", "PHP"),
            "dart" => ("dart", "Dart"),
            "lua" => ("lua", "Lua"),
            "rb" => ("ruby", "Ruby"),
            "scala" | "sc" => ("scala", "Scala"),
            "swift" => ("swift", "Swift"),
            "html" | "htm" => ("html", "HTML"),
            "css" => ("css", "CSS"),
            "sql" => ("sql", "SQL"),
            "sh" | "bash" => ("shellscript", "Shell Script"),
            _ => return None,
        },
    };
    Some(FileLanguage { id, display_name })
}

type Launch = (&'static str, &'static [&'static str]);

/// Shared alternatives in discovery order. Documents using the same list
/// share a process within their workspace.
fn candidates(language: &str) -> &'static [Launch] {
    match language {
        "rust" => &[("rust-analyzer", &[])],
        "c" | "cpp" => &[("clangd", &[])],
        "go" | "go.mod" | "go.work" => &[("gopls", &[])],
        "javascript" | "javascriptreact" | "typescript" | "typescriptreact" => &[
            ("typescript-language-server", &["--stdio"]),
            ("vtsls", &["--stdio"]),
        ],
        "python" => &[
            ("pyright-langserver", &["--stdio"]),
            ("basedpyright-langserver", &["--stdio"]),
            ("pylsp", &[]),
            ("jedi-language-server", &[]),
        ],
        "csharp" => &[("roslyn-language-server", &["--stdio"]), ("csharp-ls", &[])],
        "java" => &[("jdtls", &[])],
        "kotlin" => &[
            ("kotlin-lsp", &["--stdio"]),
            ("kotlin-language-server", &[]),
        ],
        "php" => &[("intelephense", &["--stdio"])],
        "dart" => &[("dart", &["language-server"])],
        "lua" => &[("lua-language-server", &[])],
        "ruby" => &[("ruby-lsp", &[])],
        "scala" => &[("metals", &[])],
        "swift" => &[("sourcekit-lsp", &[])],
        "html" => &[("vscode-html-language-server", &["--stdio"])],
        "css" => &[("vscode-css-language-server", &["--stdio"])],
        "json" => &[("vscode-json-language-server", &["--stdio"])],
        "sql" => &[("sqls", &[])],
        "toml" => &[("taplo", &["lsp", "stdio"])],
        "shellscript" => &[("bash-language-server", &["start"])],
        _ => &[],
    }
}

pub fn family(language: &str) -> Option<&'static str> {
    candidates(language).first().map(|&(program, _)| program)
}

/// The first installed server for the LSP language id.
pub fn for_language(language_id: &str) -> Option<ServerCommand> {
    if language_id == "rust" {
        return rust_analyzer();
    }
    #[cfg(windows)]
    if matches!(language_id, "c" | "cpp") {
        // Use the clangd shipped with the MSVC toolchain whose C++ standard
        // library it will parse. An older LLVM on PATH may reject those headers.
        let bundled = find_msvc_tools::find_tool(std::env::consts::ARCH, "clang++.exe")
            .map(|tool| tool.path().with_file_name("clangd.exe"));
        if let Some(program) = bundled.filter(|p| p.is_file()) {
            return Some(ServerCommand {
                name: "clangd".into(),
                program,
                args: Vec::new(),
            });
        }
    }
    let installed = candidates(language_id).iter().find_map(|&(name, args)| {
        Some(ServerCommand {
            name: name.to_string(),
            program: find_on_path(name)?,
            args: args.iter().map(|s| s.to_string()).collect(),
        })
    });
    #[cfg(windows)]
    if installed.is_none() && family(language_id) == Some("typescript-language-server") {
        let tools =
            PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("weep/tools/node/node_modules");
        let cli = tools.join("typescript-language-server/lib/cli.mjs");
        if cli.is_file() {
            return Some(ServerCommand {
                name: "typescript-language-server".into(),
                program: find_on_path("node")?,
                args: vec![cli.to_str()?.to_string(), "--stdio".into()],
            });
        }
    }
    installed
}

/// [`for_language`] for the workspace at `root`, under the toolchain chosen
/// for it (M10).
pub fn for_language_in(language_id: &str, root: &Path) -> Option<ServerCommand> {
    match language_id {
        "rust" => rust_analyzer_in(root),
        _ => for_language(language_id),
    }
}

/// rust-analyzer for the workspace at `root`: the chosen toolchain's own
/// when it has one, else [`rust_analyzer`]'s, but past rustup's proxy (with
/// the choice's `RUSTUP_TOOLCHAIN` the proxy would look for the component
/// in the chosen toolchain, which lacks it), so the binary of rustup's
/// default runs, against the chosen cargo and rustc.
pub fn rust_analyzer_in(root: &Path) -> Option<ServerCommand> {
    let Some(toolchain) = weep_toolchain::active_of("rust", root) else {
        return rust_analyzer();
    };
    let own = toolchain.tool("rust-analyzer").map(Path::to_path_buf);
    let on_path = find_on_path("rust-analyzer").filter(|p| {
        !p.parent()
            .is_some_and(|d| d.join("rustup").is_file() || d.join("rustup.exe").is_file())
    });
    let candidates = own
        .into_iter()
        .chain(on_path)
        .chain(rustup_which("rust-analyzer"));
    for program in candidates {
        if runs(&program) {
            return Some(ServerCommand {
                name: "rust-analyzer".into(),
                program,
                args: Vec::new(),
            });
        }
    }
    None
}

/// rust-analyzer: on `PATH`, else the toolchain's component through
/// `rustup which` (rustup's own `rust-analyzer` proxy on `PATH` fails when
/// the component is missing, so the proxy is checked by running it).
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
    fn language_ids() {
        assert_eq!(language_id("Rust"), "rust");
        assert_eq!(language_id("Markdown"), "markdown");
        assert_eq!(language_id("Text"), "plaintext");
    }

    #[test]
    fn languages_without_grammars_have_ui_labels_and_lsp_ids() {
        for (path, id, display_name) in [
            ("probe.PY", "python", "Python"),
            ("plugin.lua", "lua", "Lua"),
            ("main.cs", "csharp", "C#"),
            ("Gemfile", "ruby", "Ruby"),
            ("go.mod", "go.mod", "Go Modules"),
        ] {
            assert_eq!(
                other_language_for_path(Path::new(path)),
                Some(FileLanguage { id, display_name })
            );
        }
        assert_eq!(other_language_for_path(Path::new("notes.txt")), None);
    }

    #[test]
    fn cargo_is_on_the_path() {
        // The test runs under cargo, so cargo is there; the lookup must find it.
        assert!(find_on_path("cargo").is_some());
        assert!(find_on_path("weep-no-such-program").is_none());
    }
}
