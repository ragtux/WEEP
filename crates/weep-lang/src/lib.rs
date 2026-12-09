//! The language table (`docs/roadmap.md`, M11): what WEEP knows of each
//! language, as data, so that a second language is a row and not new code
//! in every crate. Nothing here starts a process, reads a setting or draws.
//!
//! - A [`Language`] is one LSP language id: its name, the files that are in
//!   it, the grammar that parses it (`weep-syntax` holds the grammars, by
//!   this name), its comment marks, the servers that run on its files in
//!   the order they are asked, and the names of what climbs the ladder
//!   above them: the toolchain kind (`weep-toolchain`), the debug adapter
//!   (`weep-dap`), the test runner (`weep-run::testing`), the build tool
//!   and its manifests (`weep-cargo`, `weep-crates`) and the `run.json`
//!   types (`weep-run`). The code behind each name stays in its crate.
//! - A [`Server`] is one language server: the programs that may be it (the
//!   first found wins), what marks a project's root and whether it runs
//!   once a workspace or once a root ([`Server::root`]), the settings keys
//!   it is handed, and the line that installs it.
//!
//! Rule 4 of admission ("quiet until needed") is asked here:
//! [`Language::owns`] says whether a workspace file makes the language
//! present.

mod table;
// The web pack's step 2: the tools that format or fix a file beside its server.
pub mod formatters;

use std::path::{Path, PathBuf};

pub use table::{LANGUAGES, SERVERS};

/// One language, by the id LSP gives it.
#[derive(Debug, PartialEq, Eq)]
pub struct Language {
    /// LSP's language id (`rust`, `typescriptreact`), VS Code's spelling,
    /// which snippet files are named by too.
    pub id: &'static str,
    /// The name the status bar shows, Fleet's spelling.
    pub name: &'static str,
    /// Extensions without the dot, lower case.
    pub extensions: &'static [&'static str],
    /// Whole file names, which win over an extension.
    pub file_names: &'static [&'static str],
    /// The grammar that parses it, by `weep-syntax`'s name for it; several
    /// languages may share one (`json` and `jsonc`).
    pub grammar: Option<&'static str>,
    /// The line-comment prefix a comment toggle writes.
    pub line_comment: Option<&'static str>,
    /// The block-comment delimiters.
    pub block_comment: Option<(&'static str, &'static str)>,
    /// Whether typing an opening bracket or quote inserts its closer.
    pub auto_pairs: bool,
    /// The servers on a file of it ([`Server::id`]), in the order they are
    /// asked: a request goes to the first that answers it.
    pub servers: &'static [&'static str],
    /// The toolchain kind its tools run under (`weep_toolchain::kind`).
    pub toolchain: Option<&'static str>,
    /// The checker whose state the status bar shows (`weep_lsp::checker`):
    /// what a server runs over the project beside its own analysis (a
    /// check on save, a linter).
    pub checker: Option<&'static str>,
    /// The debug adapter (`weep_dap::adapters`).
    pub adapter: Option<&'static str>,
    /// The test runners whose output the Tests tool reads, each with the
    /// `run.json` type whose rows it runs (one of [`Language::run_types`]):
    /// a language may have several (`jest`, `vitest`, `mocha`), each a
    /// type of its own.
    pub test_runners: &'static [(&'static str, &'static str)],
    /// The build tool behind the build tool's tool.
    pub build_tool: Option<&'static str>,
    /// The file names of the build tool's manifests.
    pub manifests: &'static [&'static str],
    /// The `"type"`s of `.fleet/run.json` rows that are this language's.
    pub run_types: &'static [&'static str],
}

/// Where a server's project root is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roots {
    /// One server a workspace, at its root: the server finds the projects
    /// below it itself (rust-analyzer's Cargo workspaces, a TypeScript
    /// server's `tsconfig.json` per file).
    Workspace,
    /// One server per project: the outermost folder between the workspace's
    /// root and the file that holds one of [`Server::root_markers`], else
    /// the workspace's root.
    Marker,
}

/// A program that may be a server, with the arguments it is started with.
#[derive(Debug, PartialEq, Eq)]
pub struct Program {
    pub name: &'static str,
    pub args: &'static [&'static str],
}

/// A section of `workspace/configuration` and the prefix of the flat
/// `settings.json` keys that answer it.
#[derive(Debug, PartialEq, Eq)]
pub struct Section {
    pub settings: &'static str,
    pub section: &'static str,
    /// What the section starts as, under the user's keys: a JSON object,
    /// or nothing.
    pub defaults: &'static str,
}

/// How a missing server is installed.
#[derive(Debug, PartialEq, Eq)]
pub struct Install {
    /// The line a user would type, shown as it is.
    pub line: &'static str,
    /// The package manager that can put it into a folder of WEEP's own
    /// (`npm`: `npm install --prefix <folder> <packages>`), when one can:
    /// the offer beside the line (rule 4 of admission). `None`: WEEP only
    /// shows the line. A server with one is also looked for where the
    /// manager puts programs: the project's own `node_modules/.bin`, then
    /// WEEP's folder, before `PATH`.
    pub into_folder: Option<Package>,
}

/// What a package manager installs into WEEP's own folder.
#[derive(Debug, PartialEq, Eq)]
pub struct Package {
    /// The program that installs (`npm`).
    pub manager: &'static str,
    /// The packages, as the manager names them.
    pub packages: &'static [&'static str],
}

/// One language server.
#[derive(Debug, PartialEq, Eq)]
pub struct Server {
    /// The row's key, in [`Language::servers`] and wherever a running
    /// server is told from another.
    pub id: &'static str,
    /// What messages and the Smart Mode card call it.
    pub name: &'static str,
    /// Candidates, the first found wins.
    pub programs: &'static [Program],
    /// Files or folders that mark a project's root.
    pub root_markers: &'static [&'static str],
    pub roots: Roots,
    /// The server runs only for a file with one of the markers in its
    /// folder or a folder above it, up to the workspace's root: a linter
    /// is neither started nor missed in a project that has not set it up
    /// (rule 4 of admission).
    pub needs_marker: bool,
    /// The prefix of the flat `settings.json` keys that are this server's:
    /// `<prefix>.a.b` is handed to it as `{"a": {"b": ...}}`. Fleet's own
    /// prefix where Fleet has keys for the server (`rust-analyzer`), else
    /// one under `weep.`.
    pub settings: &'static str,
    /// The section of `workspace/configuration` the settings answer to;
    /// a request that names no section gets them too.
    pub section: &'static str,
    /// Further sections the server asks for, each with the prefix of the
    /// settings keys that answer it (a TypeScript server reads
    /// `typescript` and `javascript` beside its own).
    pub more_sections: &'static [Section],
    /// What the server's own section starts as, under the user's keys: a
    /// JSON object, for a server that does not run on an empty one.
    pub defaults: &'static str,
    /// Whether the settings are also sent as `initializationOptions`.
    pub init_from_settings: bool,
    /// Else, what is sent as `initializationOptions`: a JSON object, or
    /// nothing.
    pub init_options: &'static str,
    /// The toolchain kind that may carry the program and under which it
    /// starts (rustup's `rust-analyzer` component).
    pub toolchain: Option<&'static str>,
    /// rust-analyzer's own requests and client capabilities
    /// (`experimental/*`, `rust-analyzer/*`) are sent to this server.
    pub rust_analyzer: bool,
    pub install: Option<Install>,
    /// The web pack (`docs/web/markup.md`): the server takes its settings
    /// pushed, not asked for: after the handshake and at every change it
    /// is sent `workspace/didChangeConfiguration` with its own section and
    /// the further ones, each under its name (the JSON server never asks).
    pub push_settings: bool,
    /// The web pack: the language does without the server (its files sit
    /// in projects of every other language, as a JSON file does), so one
    /// that is missing is said as information and once on this machine,
    /// not as an error once a session (rule 4 of admission: quiet).
    pub optional: bool,
}

/// The language with this id.
pub fn language(id: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| l.id == id)
}

/// The language a file is in: by its whole name, else by its extension
/// (without regard to case).
pub fn of_path(path: &Path) -> Option<&'static Language> {
    let name = path.file_name()?.to_str()?;
    if let Some(by_name) = LANGUAGES.iter().find(|l| l.file_names.contains(&name)) {
        return Some(by_name);
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    LANGUAGES
        .iter()
        .find(|l| l.extensions.contains(&ext.as_str()))
}

/// The server with this id.
pub fn server(id: &str) -> Option<&'static Server> {
    SERVERS.iter().find(|s| s.id == id)
}

/// The language a `.fleet/run.json` row of this `"type"` is of
/// ([`Language::run_types`]). `None` for a type that is no language's
/// (`command`).
pub fn of_run_type(kind: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| l.run_types.contains(&kind))
}

/// The name of the test runner of `.fleet/run.json` rows of this `"type"`
/// ([`Language::test_runners`]). `None` for a type no runner is named
/// for: a language's type that runs no tests, or no language's (`command`).
pub fn test_runner_of_run_type(kind: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .flat_map(|l| l.test_runners.iter())
        .find(|(of, _)| *of == kind)
        .map(|(_, runner)| *runner)
}

/// The language whose build tool reads the file at `path` as its manifest
/// ([`Language::manifests`]).
pub fn of_manifest(path: &Path) -> Option<&'static Language> {
    LANGUAGES
        .iter()
        .find(|l| l.build_tool.is_some() && l.is_manifest(path))
}

/// The languages present in a workspace that holds the files at `paths`
/// (relative or not), in the table's order: those with a file of theirs
/// or a manifest of their build tool among them. Rule 4 of admission:
/// nothing of a language shows before.
pub fn present<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<&'static Language> {
    let mut seen = vec![false; LANGUAGES.len()];
    for path in paths {
        let path = Path::new(path);
        for (ix, l) in LANGUAGES.iter().enumerate() {
            if !seen[ix] && (l.owns(path) || l.is_manifest(path)) {
                seen[ix] = true;
            }
        }
    }
    LANGUAGES
        .iter()
        .zip(seen)
        .filter_map(|(l, seen)| seen.then_some(l))
        .collect()
}

impl Language {
    /// Whether a workspace file at `path` (relative or not) is in this
    /// language: what makes the language present (rule 4 of admission).
    pub fn owns(&self, path: &Path) -> bool {
        of_path(path).is_some_and(|l| l.id == self.id)
    }

    /// Its servers' rows, in the order they are asked.
    pub fn servers(&self) -> impl Iterator<Item = &'static Server> {
        self.servers.iter().filter_map(|id| server(id))
    }

    /// Whether a file named `name` is one of its build tool's manifests.
    pub fn is_manifest(&self, path: &Path) -> bool {
        path.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| self.manifests.contains(&n))
    }
}

impl Server {
    /// The languages this server runs on.
    pub fn languages(&self) -> impl Iterator<Item = &'static Language> + '_ {
        LANGUAGES.iter().filter(|l| l.servers.contains(&self.id))
    }

    /// The folder this server is started in for `file` of the workspace at
    /// `workspace` ([`Roots`]). `holds` says whether a folder has an entry
    /// of that name (the disk's `exists`, or a test's). A file outside the
    /// workspace gets the workspace's root: it goes to the server already
    /// running there.
    pub fn root(
        &self,
        workspace: &Path,
        file: &Path,
        holds: &dyn Fn(&Path, &str) -> bool,
    ) -> PathBuf {
        if self.roots == Roots::Workspace {
            return workspace.to_path_buf();
        }
        let Ok(inside) = file.strip_prefix(workspace) else {
            return workspace.to_path_buf();
        };
        // From the workspace's root down to the file's folder: the first
        // folder with a marker is the outermost.
        let mut folder = workspace.to_path_buf();
        let mut below = inside.parent().into_iter().flat_map(|p| p.components());
        loop {
            if self.root_markers.iter().any(|m| holds(&folder, m)) {
                return folder;
            }
            match below.next() {
                Some(part) => folder.push(part),
                None => return workspace.to_path_buf(),
            }
        }
    }

    /// Whether the server runs for `file` at all ([`Server::needs_marker`]).
    /// A file outside the workspace is looked at in its own folder alone.
    pub fn wanted(
        &self,
        workspace: &Path,
        file: &Path,
        holds: &dyn Fn(&Path, &str) -> bool,
    ) -> bool {
        if !self.needs_marker {
            return true;
        }
        let marked = |folder: &Path| self.root_markers.iter().any(|m| holds(folder, m));
        let Some(folder) = file.parent() else {
            return false;
        };
        if !folder.starts_with(workspace) {
            return marked(folder);
        }
        folder
            .ancestors()
            .take_while(|a| a.starts_with(workspace))
            .any(marked)
    }

    /// The folder under WEEP's servers folder this server is installed
    /// into and looked for in: the id of the first row that installs the
    /// same packages (the HTML, CSS and JSON servers come in ESLint's
    /// package, so one install serves the four), else its own.
    pub fn install_folder(&self) -> &'static str {
        let packages = |s: &Server| {
            s.install
                .as_ref()
                .and_then(|i| i.into_folder.as_ref())
                .map(|p| (p.manager, p.packages))
        };
        let Some(own) = packages(self) else {
            return self.id;
        };
        SERVERS
            .iter()
            .find(|s| packages(s) == Some(own))
            .map_or(self.id, |s| s.id)
    }

    /// [`Server::wanted`] against the disk.
    pub fn wanted_on_disk(&self, workspace: &Path, file: &Path) -> bool {
        self.wanted(workspace, file, &|folder, name| folder.join(name).exists())
    }

    /// [`Server::root`] against the disk.
    pub fn root_on_disk(&self, workspace: &Path, file: &Path) -> PathBuf {
        self.root(workspace, file, &|folder, name| folder.join(name).exists())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_names_rows_that_exist() {
        for l in LANGUAGES {
            for id in l.servers {
                assert!(server(id).is_some(), "{}: no server {id}", l.id);
            }
            assert_eq!(language(l.id), Some(l), "{}: the id is used twice", l.id);
        }
        for s in SERVERS {
            assert_eq!(server(s.id), Some(s), "{}: the id is used twice", s.id);
            assert!(s.languages().next().is_some(), "{}: no language", s.id);
            assert!(!s.programs.is_empty(), "{}: no program", s.id);
        }
    }

    #[test]
    fn no_file_is_in_two_languages() {
        let mut seen = std::collections::HashMap::new();
        for l in LANGUAGES {
            for e in l.extensions {
                assert_eq!(e.to_ascii_lowercase(), *e);
                assert_eq!(seen.insert(format!(".{e}"), l.id), None, "{e}");
            }
            for n in l.file_names {
                assert_eq!(seen.insert(n.to_string(), l.id), None, "{n}");
            }
        }
    }

    #[test]
    fn a_file_is_in_the_language_of_its_name_then_its_extension() {
        let id = |p: &str| of_path(Path::new(p)).map(|l| l.id);
        assert_eq!(id("a/b.rs"), Some("rust"));
        assert_eq!(id("A.RS"), Some("rust"));
        assert_eq!(id("Cargo.toml"), Some("toml"));
        assert_eq!(id("x.json"), Some("json"));
        assert_eq!(id("x.jsonc"), Some("jsonc"));
        assert_eq!(id("README.markdown"), Some("markdown"));
        assert_eq!(id("x.txt"), None);
        assert_eq!(id("rs"), None);
        assert_eq!(id("src/app.tsx"), Some("typescriptreact"));
        assert_eq!(id("src/app.mts"), Some("typescript"));
        assert_eq!(id("lib/index.cjs"), Some("javascript"));
        assert_eq!(id("lib/view.jsx"), Some("javascriptreact"));
        assert_eq!(id("db/schema.sql"), Some("sql"));
        assert_eq!(id("MIGRATE.SQL"), Some("sql"));
        assert_eq!(id("schema.ddl"), Some("sql"));
        assert_eq!(id("out/rows.csv"), Some("csv"));
        assert_eq!(id("rows.tsv"), Some("tsv"));
        // A database file is no text.
        assert_eq!(id("app.sqlite"), None);
        assert_eq!(id("app.db"), None);
    }

    /// The databases pack's language: comment marks for the toggle, the
    /// grammar, and nothing above rung 0.
    #[test]
    fn sql_has_its_grammar_and_comments_and_no_tools() {
        let sql = language("sql").unwrap();
        assert_eq!(sql.name, "SQL");
        assert_eq!(sql.grammar, Some("sql"));
        assert_eq!(sql.line_comment, Some("-- "));
        assert_eq!(sql.block_comment, Some(("/*", "*/")));
        assert!(sql.auto_pairs);
        assert_eq!(sql.servers().count(), 0);
        assert_eq!(
            (sql.toolchain, sql.adapter, sql.build_tool),
            (None, None, None)
        );
        assert!(sql.test_runners.is_empty());
        assert!(sql.manifests.is_empty() && sql.run_types.is_empty());
        // CSV and TSV are known, with no grammar and no comment marks.
        for id in ["csv", "tsv"] {
            let row = language(id).unwrap();
            assert_eq!(row.grammar, None, "{id}");
            assert_eq!((row.line_comment, row.block_comment), (None, None), "{id}");
            assert_eq!(row.servers().count(), 0, "{id}");
        }
        assert_eq!(
            present(["q/report.sql", "out.csv"])
                .iter()
                .map(|l| l.id)
                .collect::<Vec<_>>(),
            ["sql", "csv"]
        );
    }

    #[test]
    fn rust_is_the_first_row_and_stands_on_every_rung() {
        let rust = &LANGUAGES[0];
        assert_eq!(rust.id, "rust");
        assert_eq!(rust.grammar, Some("rust"));
        let servers: Vec<_> = rust.servers().map(|s| s.id).collect();
        assert_eq!(servers, ["rust-analyzer"]);
        assert_eq!(rust.toolchain, Some("rust"));
        assert_eq!(rust.adapter, Some("lldb-dap"));
        assert_eq!(rust.test_runners, [("cargo", "libtest")]);
        assert_eq!(rust.build_tool, Some("cargo"));
        assert!(rust.is_manifest(Path::new("/w/a/Cargo.toml")));
        assert!(!rust.is_manifest(Path::new("/w/a/Cargo.lock")));
        assert!(rust.owns(Path::new("src/main.rs")));
        assert!(!rust.owns(Path::new("Cargo.toml")));
        let ra = server("rust-analyzer").unwrap();
        assert_eq!(ra.settings, "rust-analyzer");
        assert!(ra.rust_analyzer);
    }

    #[test]
    fn a_run_type_and_a_manifest_name_their_language() {
        assert_eq!(of_run_type("cargo").map(|l| l.id), Some("rust"));
        // Fleet's `command` rows are no language's, nor is an unknown type.
        assert_eq!(of_run_type("command"), None);
        assert_eq!(of_run_type("gradle"), None);
        let manifest = |p: &str| of_manifest(Path::new(p)).map(|l| l.id);
        assert_eq!(manifest("/w/Cargo.toml"), Some("rust"));
        assert_eq!(manifest("/w/member/Cargo.toml"), Some("rust"));
        assert_eq!(manifest("/w/Cargo.lock"), None);
        // The web pack: `package.json` and Fleet's `npm` and `node` rows
        // are JavaScript's row's, for all four web languages.
        assert_eq!(manifest("/w/package.json"), Some("javascript"));
        assert_eq!(manifest("/w/web/package.json"), Some("javascript"));
        assert_eq!(manifest("/w/package-lock.json"), None);
        assert_eq!(of_run_type("npm").map(|l| l.id), Some("javascript"));
        assert_eq!(of_run_type("node").map(|l| l.id), Some("javascript"));
        // A runner hangs on a run type of its own language, one a type.
        assert_eq!(test_runner_of_run_type("cargo"), Some("libtest"));
        assert_eq!(test_runner_of_run_type("command"), None);
        // A language may have several, each on a type of its own.
        assert_eq!(test_runner_of_run_type("jest"), Some("jest"));
        assert_eq!(test_runner_of_run_type("vitest"), Some("vitest"));
        assert_eq!(test_runner_of_run_type("node"), Some("node-test"));
        assert_eq!(test_runner_of_run_type("gradle"), None);
        for l in LANGUAGES {
            for (i, (kind, _)) in l.test_runners.iter().enumerate() {
                assert!(of_run_type(kind).is_some(), "{}: {kind}", l.id);
                assert!(l.test_runners[..i].iter().all(|(k, _)| k != kind), "{kind}");
            }
        }
        // A run type is one language's: the web's are the JavaScript
        // row's, whose `package.json` makes it present.
        let mut seen = std::collections::HashSet::new();
        for l in LANGUAGES {
            for t in l.run_types {
                assert!(seen.insert(*t), "{t} is on two rows");
            }
        }
    }

    #[test]
    fn a_language_is_present_with_a_file_or_a_manifest_of_it() {
        let ids = |paths: &[&str]| -> Vec<&str> {
            present(paths.iter().copied())
                .iter()
                .map(|l| l.id)
                .collect()
        };
        assert_eq!(ids(&[]), [] as [&str; 0]);
        assert_eq!(ids(&["README.md", "notes.txt"]), ["markdown"]);
        // The table's order, each once.
        assert_eq!(
            ids(&["web/app.ts", "src/main.rs", "src/lib.rs", "Cargo.toml"]),
            ["rust", "toml", "typescript"]
        );
        // A manifest alone makes its build tool's language present.
        assert_eq!(ids(&["Cargo.toml"]), ["rust", "toml"]);
        assert_eq!(ids(&["package.json"]), ["json", "javascript"]);
        // Its lock alone does not, nor another JSON file.
        // (`tsconfig.json` is JSON with comments, by its name.)
        assert_eq!(
            ids(&["package-lock.json", "tsconfig.json"]),
            ["json", "jsonc"]
        );
        // The four web languages share one toolchain kind.
        for id in [
            "typescript",
            "typescriptreact",
            "javascript",
            "javascriptreact",
        ] {
            assert_eq!(language(id).unwrap().toolchain, Some("node"), "{id}");
        }
    }

    #[test]
    fn a_web_file_has_a_type_server_and_a_linter_in_that_order() {
        for id in [
            "typescript",
            "typescriptreact",
            "javascript",
            "javascriptreact",
        ] {
            let servers: Vec<_> = language(id).unwrap().servers().map(|s| s.id).collect();
            assert_eq!(servers, ["typescript", "eslint"], "{id}");
        }
        // Neither is on a machine by default: both can go into WEEP's folder.
        for id in ["typescript", "eslint"] {
            let install = server(id).unwrap().install.as_ref().unwrap();
            assert_eq!(install.into_folder.as_ref().unwrap().manager, "npm");
            assert!(!server(id).unwrap().rust_analyzer);
        }
    }

    /// Rule 4 of admission: nothing goes to the network unless a `weep.`
    /// key turns it on. A TypeScript server fetches type packages through
    /// npm by itself unless told not to, in two spellings: VS Code's
    /// setting (vtsls) and typescript-language-server's option.
    #[test]
    fn the_type_server_is_told_not_to_download_types() {
        let types = server("typescript").unwrap();
        let section = types
            .more_sections
            .iter()
            .find(|s| s.section == "typescript");
        assert!(section
            .unwrap()
            .defaults
            .contains("\"disableAutomaticTypeAcquisition\": true"));
        assert!(types
            .init_options
            .contains("\"disableAutomaticTypingAcquisition\": true"));
    }

    #[test]
    fn a_settings_prefix_is_fleets_or_under_weep() {
        for s in SERVERS {
            let prefixes =
                std::iter::once(s.settings).chain(s.more_sections.iter().map(|m| m.settings));
            for prefix in prefixes {
                assert!(
                    prefix.starts_with("weep.") || prefix == "rust-analyzer",
                    "{}: {prefix}",
                    s.id
                );
            }
        }
    }

    /// The web pack's markup (`docs/web/markup.md`).
    #[test]
    fn the_markup_languages_have_their_servers() {
        let servers =
            |id: &str| -> Vec<&str> { language(id).unwrap().servers().map(|s| s.id).collect() };
        assert_eq!(servers("html"), ["html"]);
        for id in ["css", "scss", "less"] {
            assert_eq!(servers(id), ["css"], "{id}");
        }
        for id in ["json", "jsonc"] {
            assert_eq!(servers(id), ["json"], "{id}");
        }
        let id = |p: &str| of_path(Path::new(p)).map(|l| l.id);
        assert_eq!(id("site/index.HTML"), Some("html"));
        assert_eq!(id("a.htm"), Some("html"));
        assert_eq!(id("a.scss"), Some("scss"));
        assert_eq!(id("a.less"), Some("less"));
        // TypeScript's configuration files take comments.
        assert_eq!(id("app/tsconfig.json"), Some("jsonc"));
        assert_eq!(id("jsconfig.json"), Some("jsonc"));
        assert_eq!(id("tsconfig.build.json"), Some("jsonc"));
        assert_eq!(id("tsconfig.mine.json"), Some("json"));
        assert_eq!(id("package.json"), Some("json"));
        for id in ["html", "css", "json"] {
            let row = server(id).unwrap();
            // A file of theirs is read well without: a missing one is no
            // error (rule 4 of admission).
            assert!(row.optional, "{id}");
            assert!(!row.needs_marker && row.roots == Roots::Workspace, "{id}");
            // One install serves the three and ESLint: its package's.
            assert_eq!(row.install_folder(), "eslint", "{id}");
            // Each is told to offer its formatter and to read `file:` alone.
            assert!(row.init_options.contains("\"provideFormatter\": true"));
            assert!(row.init_options.contains("[\"file\"]"), "{id}");
        }
        // A row alone in its package keeps its own folder, as one that
        // installs into none does.
        assert_eq!(server("eslint").unwrap().install_folder(), "eslint");
        assert_eq!(server("typescript").unwrap().install_folder(), "typescript");
        assert_eq!(
            server("rust-analyzer").unwrap().install_folder(),
            "rust-analyzer"
        );
        for s in SERVERS {
            assert_eq!(
                s.optional,
                ["html", "css", "json"].contains(&s.id),
                "{}",
                s.id
            );
            // Only the JSON server never asks for its settings.
            assert_eq!(s.push_settings, s.id == "json", "{}", s.id);
        }
        // Nothing of a schema is fetched unless the user's key says so.
        let json = server("json").unwrap();
        assert!(json
            .defaults
            .contains("\"schemaDownload\": {\"enable\": false}"));
        assert!(json.init_options.contains("handledSchemaProtocols"));
    }

    const MARKED: Server = Server {
        id: "m",
        name: "m",
        programs: &[],
        root_markers: &["go.work", "go.mod"],
        roots: Roots::Marker,
        needs_marker: false,
        settings: "weep.m",
        section: "m",
        more_sections: &[],
        defaults: "",
        init_from_settings: false,
        init_options: "",
        toolchain: None,
        rust_analyzer: false,
        install: None,
        push_settings: false,
        optional: false,
    };

    fn holds<'a>(marked: &'a [&'a str]) -> impl Fn(&Path, &str) -> bool + 'a {
        // As paths: a joined one carries the platform's separator.
        move |folder, name| marked.iter().any(|m| Path::new(m) == folder.join(name))
    }

    #[test]
    fn a_project_root_is_the_outermost_marked_folder() {
        let w = Path::new("/w");
        let file = Path::new("/w/a/b/c/x.go");
        let root = |marked: &[&str]| MARKED.root(w, file, &holds(marked));
        assert_eq!(root(&[]), w);
        assert_eq!(root(&["/w/a/b/go.mod"]), Path::new("/w/a/b"));
        // The outermost wins: a module inside a module's folder is its part.
        assert_eq!(root(&["/w/a/b/go.mod", "/w/a/go.work"]), Path::new("/w/a"));
        assert_eq!(root(&["/w/go.mod", "/w/a/b/go.mod"]), w);
        // A marker beside the file's folder, or below it, is not its root.
        assert_eq!(root(&["/w/z/go.mod", "/w/a/b/c/d/go.mod"]), w);
        // Above the workspace nothing is looked at.
        assert_eq!(root(&["/go.mod"]), w);
    }

    #[test]
    fn a_linter_runs_only_where_a_project_set_it_up() {
        let eslint = server("eslint").unwrap();
        assert!(eslint.needs_marker);
        let w = Path::new("/w");
        let file = Path::new("/w/app/src/a.ts");
        let wanted = |marked: &[&str]| eslint.wanted(w, file, &holds(marked));
        assert!(!wanted(&[]));
        assert!(wanted(&["/w/eslint.config.js"]));
        assert!(wanted(&["/w/app/eslint.config.mjs"]));
        assert!(wanted(&["/w/app/src/.eslintrc.json"]));
        // Another project's, a folder below, or one above the workspace: no.
        assert!(!wanted(&[
            "/w/other/eslint.config.js",
            "/w/app/src/deep/eslint.config.js"
        ]));
        assert!(!wanted(&["/eslint.config.js"]));
        // A `package.json` alone sets no linter up.
        assert!(!wanted(&["/w/package.json"]));
        // Outside the workspace: the file's own folder.
        let outside = Path::new("/dep/x.js");
        assert!(eslint.wanted(w, outside, &holds(&["/dep/eslint.config.js"])));
        assert!(!eslint.wanted(w, outside, &holds(&["/eslint.config.js"])));
        // A server without the rule always runs.
        let types = server("typescript").unwrap();
        assert!(types.wanted(w, file, &holds(&[])));
        assert!(server("rust-analyzer")
            .unwrap()
            .wanted(w, file, &holds(&[])));
    }

    #[test]
    fn a_file_outside_the_workspace_goes_to_the_workspaces_server() {
        let w = Path::new("/w");
        let root = MARKED.root(w, Path::new("/dep/pkg/x.go"), &holds(&["/dep/pkg/go.mod"]));
        assert_eq!(root, w);
    }

    #[test]
    fn a_workspace_server_starts_at_the_workspaces_root() {
        let ra = server("rust-analyzer").unwrap();
        let root = ra.root(
            Path::new("/w"),
            Path::new("/w/a/src/main.rs"),
            &holds(&["/w/a/Cargo.toml"]),
        );
        assert_eq!(root, Path::new("/w"));
    }

    #[test]
    fn the_disk_is_asked_for_the_markers() {
        let dir = tempfile::tempdir().unwrap();
        let w = dir.path();
        std::fs::create_dir_all(w.join("svc/cmd")).unwrap();
        std::fs::write(w.join("svc/go.mod"), "").unwrap();
        assert_eq!(
            MARKED.root_on_disk(w, &w.join("svc/cmd/main.go")),
            w.join("svc")
        );
        assert_eq!(MARKED.root_on_disk(w, &w.join("other/main.go")), w);
    }
}
