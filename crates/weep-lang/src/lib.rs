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
    /// The web pack's step 7: where in the server's own settings section
    /// a list of TypeScript server plugins goes (a JSON pointer), for a
    /// program that loads the plugins other rows name
    /// ([`Server::ts_plugin`]): vtsls' `tsserver.globalPlugins`. `None`
    /// for a program that takes none.
    pub plugins_at: Option<&'static str>,
}

impl Program {
    /// A program with arguments and nothing else.
    pub const fn new(name: &'static str, args: &'static [&'static str]) -> Program {
        Program {
            name,
            args,
            plugins_at: None,
        }
    }
}

/// The web pack's step 7: a plugin a framework's server needs inside the
/// workspace's TypeScript server, so that `.ts` files know the
/// framework's files (`@vue/typescript-plugin`, `typescript-svelte-plugin`,
/// `@astrojs/ts-plugin`). It is handed to a program with
/// [`Program::plugins_at`] once a file of the row's languages is in the
/// workspace (`weep_lsp::servers::global_plugins`).
#[derive(Debug, PartialEq, Eq)]
pub struct TsPlugin {
    /// The npm package, which is the plugin's name.
    pub name: &'static str,
    /// The language ids the TypeScript server is to take files of for
    /// it (`["vue"]`); empty for a plugin that only teaches `.ts` files.
    pub languages: &'static [&'static str],
    /// The settings section the plugin reads its options from.
    pub config_namespace: Option<&'static str>,
}

/// The web pack's step 7: how a server is told which TypeScript to load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tsdk {
    /// It is not told (it brings its own, or needs none).
    None,
    /// An argument, the folder written right after it (`--tsdk=`).
    Arg(&'static str),
    /// A dotted path in `initializationOptions` (`typescript.tsdk`).
    InitOption(&'static str),
}

/// The web pack's step 7: a notification a server wants when a file of
/// other languages is saved (Svelte's server hears of `.ts` and `.js`
/// files through `$/onDidChangeTsOrJsFile`, `{uri}`).
#[derive(Debug, PartialEq, Eq)]
pub struct ToldOf {
    /// The language ids of the files it is told of.
    pub languages: &'static [&'static str],
    pub method: &'static str,
}

/// The web pack's step 7: a `window/showMessage` of a server's that WEEP
/// says in its own words, once a session, or not at all: a message that
/// repeats at every start or asks for what WEEP does not do ("restart the
/// language server").
#[derive(Debug, PartialEq, Eq)]
pub struct Reworded {
    /// How the server's message starts.
    pub starts: &'static str,
    /// WEEP's words for it; `None` drops it.
    pub says: Option<&'static str>,
}

/// What a project must hold for a server to run in it at all (rule 4 of
/// admission: a linter or a framework's server is neither started nor
/// missed where the project has not set it up).
#[derive(Debug, PartialEq, Eq)]
pub enum Marker {
    /// Nothing: the server runs for every file of its languages.
    Always,
    /// One of [`Server::root_markers`] in the file's folder or a folder
    /// above it, up to the workspace's root (ESLint's configuration).
    RootMarker,
    /// The manifest in the file's folder or any above it up to the
    /// workspace's root lists one of `names` among its dependencies
    /// (`package.json`'s `dependencies`, `devDependencies`,
    /// `peerDependencies`). A name ending in `*` takes what starts so
    /// (`@tailwindcss/*`, a scope).
    Dependency {
        manifest: &'static str,
        names: &'static [&'static str],
    },
    /// A file of the workspace's index whose name matches one of these
    /// (`*` any run of chars).
    Files(&'static [&'static str]),
    /// A file of the workspace's index whose name matches one of
    /// [`Text::files`] and whose first [`Text::HEAD`] bytes hold one of
    /// its patterns.
    Text(Text),
    /// Any of these.
    Any(&'static [Marker]),
}

/// What [`Marker::Text`] looks for in a file's text. Plain patterns, not
/// regular expressions: the table has no dependency. Comments (`/* */`,
/// and `//` in the style sheet languages that take it) are no text, and
/// an at-rule counts only in the form its tool writes it: a Less or SCSS
/// variable (`@theme: dark;`) or Less's own `@plugin` is not Tailwind's.
#[derive(Debug, PartialEq, Eq)]
pub struct Text {
    pub files: &'static [&'static str],
    pub at_rules: &'static [AtRule],
    /// `@import` of a package, with or without a path inside it:
    /// `@import "tailwindcss"`, `@import 'tailwindcss/theme.css'`.
    pub imports: &'static [&'static str],
}

/// An at-rule [`Text`] looks for: `@name`, then what its tool writes after
/// it ([`Then`]).
#[derive(Debug, PartialEq, Eq)]
pub struct AtRule {
    pub name: &'static str,
    pub then: Then,
    /// File name patterns where the at-rule is another language's own
    /// (`*.less` for `@plugin`): there it counts for nothing.
    pub not_in: &'static [&'static str],
}

/// What follows an at-rule's name. Whatever the form, a char of a name
/// right after it makes it another at-rule (`@themes`), and a `:` after
/// the name (whitespace between or not) a Less or SCSS variable
/// (`@theme: dark;`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// Words (names, `*`, keywords) and then a block: `@theme {`,
    /// `@theme inline {`, `@utility tab-* {`, `@variant dark {`.
    Block,
    /// A name and then a block or a selector in parentheses:
    /// `@custom-variant dark (&:where(.dark *));`.
    BlockOrParens,
    /// A quoted string, not empty: `@plugin "@tailwindcss/forms";`,
    /// `@config "./tailwind.config.js";`.
    Quoted,
    /// One name and then `;`: `@tailwind base;`.
    Word,
    /// Whitespace, then a list of names ended by `;` or `}`:
    /// `@apply px-4 hover:bg-red-500;`.
    Names,
}

impl Text {
    /// How much of a file is read.
    pub const HEAD: usize = 64 * 1024;
}

/// What a [`Marker`] asks of the workspace: the disk and its file index,
/// or a test's stand-in.
pub trait Project {
    /// Whether `folder` has an entry `name`.
    fn holds(&self, folder: &Path, name: &str) -> bool;
    /// The dependency names a manifest lists, `None` when it is not there
    /// or not read.
    fn dependencies(&self, manifest: &Path) -> Option<Vec<String>>;
    /// The workspace's files, relative to its root, `/` between parts:
    /// its index, which leaves out what is ignored.
    fn files(&self) -> &[String];
    /// The first `bytes` of a file of [`Project::files`], as text.
    fn head(&self, file: &str, bytes: usize) -> Option<String>;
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
    /// What the project must hold for the server to run at all
    /// ([`Server::wanted`]): ESLint's configuration files, Tailwind's
    /// dependency, configuration or style sheet (rule 4 of admission).
    pub marker: Marker,
    /// The prefix of the flat `settings.json` keys that are this server's:
    /// `<prefix>.a.b` is handed to it as `{"a": {"b": ...}}`. Fleet's own
    /// prefix where Fleet has keys for the server (`rust-analyzer`), else
    /// one under `weep.`. Empty if the server takes no protocol settings.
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
    /// The web pack's step 7 (Svelte's): the settings as they are pushed
    /// (its own section and the further ones, each under its name) are
    /// also sent at the start, under this key of `initializationOptions`
    /// (`configuration`).
    pub init_settings_at: Option<&'static str>,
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
    /// The web pack's step 7: the plugin the server needs inside the
    /// workspace's TypeScript server.
    pub ts_plugin: Option<TsPlugin>,
    /// The web pack's step 7: the server asks its client to pass requests
    /// on to the TypeScript server (`tsserver/request`, answered with
    /// `tsserver/response`; Vue's). It runs only beside a TypeScript
    /// server that loads plugins ([`Program::plugins_at`]).
    pub type_server_relay: bool,
    /// The web pack's step 7: how it is told which TypeScript to load.
    pub tsdk: Tsdk,
    /// The web pack's step 7: what it is told of other files.
    pub told_of: Option<ToldOf>,
    /// The web pack's step 7: the server is sent
    /// `workspace/didChangeWatchedFiles` for files created, changed and
    /// deleted in the workspace (Tailwind's, which reloads its project when
    /// a configuration or a style sheet changes).
    pub watched_files: bool,
    /// The web pack's step 7: a change of settings is sent whole in
    /// `workspace/didChangeConfiguration`, not as `null` with the server
    /// left to ask: vtsls takes the notification's settings as all of its
    /// own, so `null` drops its plugins.
    pub settings_in_change: bool,
    /// The web pack's step 7: Fleet's key naming the server's program (a
    /// path to an executable: `tailwindcss.languageServerPath`), read from
    /// the user's own settings only, never a workspace's (the owner's
    /// decision 6: a cloned repository must not name a program WEEP runs).
    pub program_key: Option<&'static str>,
    /// A user settings key for extra process arguments, as an array of
    /// strings. It belongs to the command line alone.
    pub arguments_key: Option<&'static str>,
    /// The web pack's step 7: the server's own notifications after which
    /// the colours of its open files are asked again (Tailwind's
    /// `@/tailwindCSS/projectInitialized`: its project is built after the
    /// file opened, and its first answer was empty).
    pub colours_again: &'static [&'static str],
    /// The web pack's step 7: the server's messages said otherwise
    /// ([`Reworded`]; Astro's warnings of a missing Astro or Prettier).
    pub messages: &'static [Reworded],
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
        // [`Language::owns`] and [`Language::is_manifest`] of every row,
        // with the path's language looked up once rather than once a row:
        // a workspace may hold hundreds of thousands of files.
        let path = Path::new(path);
        let of = of_path(path).map(|l| l.id);
        let name = path.file_name().and_then(|n| n.to_str());
        for (ix, l) in LANGUAGES.iter().enumerate() {
            if !seen[ix] && (of == Some(l.id) || name.is_some_and(|n| l.manifests.contains(&n))) {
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

    /// Whether the server runs for `file` at all ([`Server::marker`]).
    /// A file outside the workspace is looked at in its own folder alone.
    pub fn wanted(&self, workspace: &Path, file: &Path, project: &dyn Project) -> bool {
        self.marker
            .holds(self.root_markers, workspace, file, project)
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

    /// [`Server::root`] against the disk.
    pub fn root_on_disk(&self, workspace: &Path, file: &Path) -> PathBuf {
        self.root(workspace, file, &|folder, name| folder.join(name).exists())
    }
}

impl Server {
    /// A row with nothing in it, to build rows and tests' rows on
    /// (`..Server::BLANK`).
    pub const BLANK: Server = Server {
        id: "",
        name: "",
        programs: &[],
        root_markers: &[],
        roots: Roots::Workspace,
        marker: Marker::Always,
        settings: "",
        section: "",
        more_sections: &[],
        defaults: "",
        init_from_settings: false,
        init_options: "",
        init_settings_at: None,
        toolchain: None,
        rust_analyzer: false,
        install: None,
        push_settings: false,
        optional: false,
        ts_plugin: None,
        type_server_relay: false,
        tsdk: Tsdk::None,
        told_of: None,
        watched_files: false,
        settings_in_change: false,
        program_key: None,
        arguments_key: None,
        colours_again: &[],
        messages: &[],
    };

    /// Whether this server is told of the files of the language `id`
    /// ([`Server::told_of`]).
    pub fn is_told_of(&self, id: &str) -> bool {
        self.told_of
            .as_ref()
            .is_some_and(|t| t.languages.contains(&id))
    }
}

impl Marker {
    /// Whether the project holds what the marker asks for, for `file` of
    /// the workspace at `workspace`; `root_markers` are the row's. The
    /// same as [`Marker::holds_beside`] or [`Marker::in_index`].
    pub fn holds(
        &self,
        root_markers: &[&str],
        workspace: &Path,
        file: &Path,
        project: &dyn Project,
    ) -> bool {
        self.holds_beside(root_markers, workspace, file, project) || self.in_index(project)
    }

    /// The part of the answer that depends on the file's folder (a root
    /// marker, a manifest's dependencies at or above it); the parts that
    /// read the index ([`Marker::in_index`]) count for nothing here.
    pub fn holds_beside(
        &self,
        root_markers: &[&str],
        workspace: &Path,
        file: &Path,
        project: &dyn Project,
    ) -> bool {
        match self {
            Marker::Always => true,
            Marker::RootMarker => folders_up(workspace, file)
                .iter()
                .any(|folder| root_markers.iter().any(|m| project.holds(folder, m))),
            Marker::Dependency { manifest, names } => {
                folders_up(workspace, file).iter().any(|folder| {
                    if !project.holds(folder, manifest) {
                        return false;
                    }
                    let listed = project.dependencies(&folder.join(manifest));
                    listed.is_some_and(|listed| {
                        listed
                            .iter()
                            .any(|dep| names.iter().any(|n| names_package(n, dep)))
                    })
                })
            }
            Marker::Files(_) | Marker::Text(_) => false,
            Marker::Any(markers) => markers
                .iter()
                .any(|m| m.holds_beside(root_markers, workspace, file, project)),
        }
    }

    /// The part of the answer that reads the index ([`Marker::Files`],
    /// [`Marker::Text`]): the same for every file of the workspace, so the
    /// workspace asks it once an index, off its main thread.
    pub fn in_index(&self, project: &dyn Project) -> bool {
        match self {
            Marker::Files(patterns) => project
                .files()
                .iter()
                .filter(|f| !in_node_modules(f))
                .any(|f| patterns.iter().any(|p| matches_name(p, file_name(f)))),
            Marker::Text(text) => project.files().iter().any(|f| {
                text.reads(f)
                    && project
                        .head(f, Text::HEAD)
                        .is_some_and(|head| text.finds(f, &head))
            }),
            Marker::Any(markers) => markers.iter().any(|m| m.in_index(project)),
            Marker::Always | Marker::RootMarker | Marker::Dependency { .. } => false,
        }
    }

    /// Whether the marker reads the index ([`Marker::Files`] or
    /// [`Marker::Text`]): its answer may change while WEEP runs.
    pub fn reads_index(&self) -> bool {
        match self {
            Marker::Files(_) | Marker::Text(_) => true,
            Marker::Any(markers) => markers.iter().any(Marker::reads_index),
            _ => false,
        }
    }

    /// Whether a change to the text of `file` (a path relative to the
    /// workspace or not, `/` between parts) may change the answer: it is a
    /// [`Marker::Dependency`]'s manifest, or a file [`Marker::Text`]
    /// reads. A [`Marker::Files`] answer changes only when files come or
    /// go.
    pub fn reads_text_of(&self, file: &str) -> Option<Reads> {
        match self {
            Marker::Dependency { manifest, .. } => {
                (file_name(file) == *manifest && !in_node_modules(file)).then_some(Reads::Manifest)
            }
            Marker::Text(text) => text.reads(file).then_some(Reads::Index),
            Marker::Any(markers) => {
                let mut reads = markers.iter().filter_map(|m| m.reads_text_of(file));
                reads.next()
            }
            Marker::Always | Marker::RootMarker | Marker::Files(_) => None,
        }
    }
}

/// Which part of a marker's answer a file's text feeds
/// ([`Marker::reads_text_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    /// [`Marker::holds_beside`]: a manifest at or above a file's folder.
    Manifest,
    /// [`Marker::in_index`]: a file of the index.
    Index,
}

/// The index part of every row's marker that reads the index
/// ([`Marker::in_index`]), by the row's id: what the workspace asks once
/// an index.
pub fn markers_in_index(project: &dyn Project) -> Vec<(&'static str, bool)> {
    SERVERS
        .iter()
        .filter(|s| s.marker.reads_index())
        .map(|s| (s.id, s.marker.in_index(project)))
        .collect()
}

impl Text {
    /// Whether the text of `file` is read: its name is one of
    /// [`Text::files`], and it is not in `node_modules`.
    pub fn reads(&self, file: &str) -> bool {
        !in_node_modules(file) && self.files.iter().any(|p| matches_name(p, file_name(file)))
    }

    /// Whether `text`, the head of the file `file` (its name or path),
    /// holds one of the patterns outside a comment.
    pub fn finds(&self, file: &str, text: &str) -> bool {
        let name = file_name(file);
        let text = uncommented(text, line_comments(name));
        for (at, _) in text.match_indices('@') {
            // `x@apply` is no at-rule (an address, a name).
            if text[..at].ends_with(name_char) {
                continue;
            }
            let rest = &text[at + 1..];
            for rule in self.at_rules {
                let Some(after) = rest.strip_prefix(rule.name) else {
                    continue;
                };
                if !rule.not_in.iter().any(|p| matches_name(p, name)) && rule.then.follows(after) {
                    return true;
                }
            }
            let Some(after) = rest.strip_prefix("import") else {
                continue;
            };
            let Some(named) = quoted(after.trim_start()) else {
                continue;
            };
            for package in self.imports {
                if let Some(path) = named.strip_prefix(package) {
                    if path.is_empty() || (path.len() > 1 && path.starts_with('/')) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

impl Then {
    /// Whether `after`, the text right after an at-rule's name, is in this
    /// form.
    fn follows(self, after: &str) -> bool {
        if after.starts_with(name_char) {
            return false;
        }
        let rest = after.trim_start();
        if rest.starts_with(':') {
            return false;
        }
        let name = |s: &str| {
            s.trim_start_matches(|c: char| name_char(c) || c == '*')
                .len()
        };
        match self {
            Then::Block => rest
                .trim_start_matches(|c: char| name_char(c) || c == '*' || c.is_whitespace())
                .starts_with('{'),
            Then::BlockOrParens => {
                let after_name = &rest[rest.len() - name(rest)..];
                after_name.len() < rest.len() && after_name.trim_start().starts_with(['{', '('])
            }
            Then::Quoted => quoted(rest).is_some_and(|q| !q.is_empty()),
            Then::Word => {
                let after_name = &rest[rest.len() - name(rest)..];
                after_name.len() < rest.len() && after_name.trim_start().starts_with(';')
            }
            Then::Names => {
                let list = rest.split([';', '}', '\n']).next().unwrap_or("");
                after.len() > rest.len()
                    && !list.trim().is_empty()
                    && !list.starts_with(['(', '{', '"', '\''])
                    && rest[list.len()..].starts_with([';', '}'])
            }
        }
    }
}

/// A char of a CSS name.
fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// The quoted string `text` starts with, without its quotes.
fn quoted(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let inside = &text[1..];
    let end = inside.find(quote)?;
    Some(&inside[..end])
}

/// Whether a style sheet named `name` takes `//` line comments (SCSS,
/// Less, Sass; plain CSS and PostCSS do not).
fn line_comments(name: &str) -> bool {
    ["*.scss", "*.sass", "*.less"]
        .iter()
        .any(|p| matches_name(p, name))
}

/// `text` with its comments blanked: `/* */`, and with `line` a `//` at a
/// line's start or after whitespace or `;`, `{`, `}` (not the one in
/// `url(https://…)`) up to the line's end. A comment's chars become spaces
/// (its line breaks kept), so nothing joins across it.
fn uncommented(text: &str, line: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut last = '\n';
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        if c == '/' && next == Some('*') {
            chars.next();
            out.push_str("  ");
            let mut star = false;
            for c in chars.by_ref() {
                out.push(if c == '\n' { '\n' } else { ' ' });
                if star && c == '/' {
                    break;
                }
                star = c == '*';
            }
            last = ' ';
            continue;
        }
        let starts = last.is_whitespace() || matches!(last, ';' | '{' | '}');
        if line && c == '/' && next == Some('/') && starts {
            out.push(' ');
            while chars.peek().is_some_and(|c| *c != '\n') {
                chars.next();
                out.push(' ');
            }
            last = ' ';
            continue;
        }
        out.push(c);
        last = c;
    }
    out
}

/// The folders from `file`'s up to the workspace's root, nearest first; a
/// file outside the workspace has its own folder alone.
fn folders_up(workspace: &Path, file: &Path) -> Vec<PathBuf> {
    let Some(folder) = file.parent() else {
        return Vec::new();
    };
    if !folder.starts_with(workspace) {
        return vec![folder.to_path_buf()];
    }
    folder
        .ancestors()
        .take_while(|a| a.starts_with(workspace))
        .map(Path::to_path_buf)
        .collect()
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether `path` (`/` between parts) is inside a `node_modules` folder:
/// a dependency's own files, which say nothing of the project.
pub fn in_node_modules(path: &str) -> bool {
    path.split('/').any(|part| part == "node_modules")
}

/// Whether a dependency `dep` is the package `name` names (a name ending
/// in `*` takes what starts so: `@tailwindcss/*`).
fn names_package(name: &str, dep: &str) -> bool {
    match name.strip_suffix('*') {
        Some(scope) => dep.starts_with(scope) && dep.len() > scope.len(),
        None => name == dep,
    }
}

/// `name` against a pattern where `*` is any run of chars.
pub fn matches_name(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((head, tail)) => {
            let Some(rest) = name.strip_prefix(head) else {
                return false;
            };
            (0..=rest.len())
                .filter(|&i| rest.is_char_boundary(i))
                .any(|i| matches_name(tail, &rest[i..]))
        }
    }
}

/// The disk, without an index: [`Project::files`] is empty and no
/// manifest is read, so only [`Marker::RootMarker`] can hold (a caller
/// without the index).
pub struct Disk;

impl Project for Disk {
    fn holds(&self, folder: &Path, name: &str) -> bool {
        folder.join(name).exists()
    }
    fn dependencies(&self, _: &Path) -> Option<Vec<String>> {
        None
    }
    fn files(&self) -> &[String] {
        &[]
    }
    fn head(&self, _: &str, _: usize) -> Option<String> {
        None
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

    #[test]
    fn c_and_cpp_extensions_determine_language_and_presence() {
        for (id, paths) in [
            // Extensions are matched without regard to case, so `.C` and
            // `.H` (C++ to GCC on a case-sensitive volume) are C here, as
            // they are wherever a volume does not keep the case apart.
            (
                "c",
                &["src/main.c", "api.h", "lib.C", "api.H", "MAIN.C"][..],
            ),
            (
                "cpp",
                &[
                    "lib.cc",
                    "lib.CPP",
                    "lib.cxx",
                    "lib.c++",
                    "api.HPP",
                    "api.hxx",
                    "inline.inl",
                    "module.cppm",
                    "module.ixx",
                ],
            ),
        ] {
            let row = language(id).unwrap();
            assert_eq!(row.grammar, Some(id));
            assert_eq!(row.line_comment, Some("// "));
            assert_eq!(row.block_comment, Some(("/*", "*/")));
            assert_eq!(row.adapter, Some("lldb-dap"));
            assert!(row.run_types.is_empty());
            assert_eq!(row.servers().map(|s| s.id).collect::<Vec<_>>(), ["clangd"]);
            for path in paths {
                assert_eq!(of_path(Path::new(path)), Some(row), "{path}");
                assert!(row.owns(Path::new(path)), "{path}");
                assert_eq!(present([*path]), [row], "{path}");
            }
        }
        assert_eq!(of_path(Path::new("src/MAIN.RS")).unwrap().id, "rust");
        assert!(present(["CMakeLists.txt", ".clangd", "compile_flags.txt"]).is_empty());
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
    fn presence_is_each_rows_own_and_manifest_test() {
        // `present` looks a path's language up once; each row's
        // `owns` and `is_manifest` say the same, a path at a time.
        let paths = [
            "src/main.rs",
            "Cargo.toml",
            "web/app.tsx",
            "a/b/package.json",
            "tsconfig.json",
            "data.sql",
            "x.csv",
            "style.scss",
            "Makefile",
            "noext",
            "dir/",
        ];
        for path in paths {
            let by_row: Vec<&str> = LANGUAGES
                .iter()
                .filter(|l| l.owns(Path::new(path)) || l.is_manifest(Path::new(path)))
                .map(|l| l.id)
                .collect();
            let ids: Vec<&str> = present([path]).iter().map(|l| l.id).collect();
            assert_eq!(ids, by_row, "{path}");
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
            assert_eq!(servers, ["typescript", "eslint", "tailwind"], "{id}");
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
            for prefix in prefixes.filter(|prefix| !prefix.is_empty()) {
                // Fleet's own: rust-analyzer's keys, and `editor.*`
                // (Tailwind's `editor` section: `editor.tabSize`).
                assert!(
                    prefix.starts_with("weep.") || ["rust-analyzer", "editor"].contains(&prefix),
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
        assert_eq!(servers("html"), ["html", "tailwind"]);
        for id in ["css", "scss", "less"] {
            assert_eq!(servers(id), ["css", "tailwind"], "{id}");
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
            assert!(
                row.marker == Marker::Always && row.roots == Roots::Workspace,
                "{id}"
            );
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
                ["clangd", "html", "css", "json", "tailwind"].contains(&s.id),
                "{}",
                s.id
            );
            // Only the JSON server and Svelte's never ask for their
            // settings; Svelte's takes them at the start too.
            assert_eq!(
                s.push_settings,
                ["json", "svelte"].contains(&s.id),
                "{}",
                s.id
            );
            assert_eq!(s.init_settings_at.is_some(), s.id == "svelte", "{}", s.id);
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
        root_markers: &["go.work", "go.mod"],
        roots: Roots::Marker,
        settings: "weep.m",
        section: "m",
        ..Server::BLANK
    };

    /// A test's folders answer [`Project::holds`]; nothing else is there.
    impl<F: Fn(&Path, &str) -> bool> Project for F {
        fn holds(&self, folder: &Path, name: &str) -> bool {
            self(folder, name)
        }
        fn dependencies(&self, _: &Path) -> Option<Vec<String>> {
            None
        }
        fn files(&self) -> &[String] {
            &[]
        }
        fn head(&self, _: &str, _: usize) -> Option<String> {
            None
        }
    }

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
    fn clangd_uses_project_markers_with_workspace_fallback() {
        let clangd = server("clangd").unwrap();
        let w = Path::new("/w");
        let markers = holds(&[
            "/w/a/CMakeLists.txt",
            "/w/a/src/.clangd",
            "/w/b/compile_commands.json",
            "/w/c/compile_flags.txt",
            "/w/d/.clangd",
        ]);
        assert!(clangd.optional);
        assert_eq!(
            clangd.languages().map(|l| l.id).collect::<Vec<_>>(),
            ["c", "cpp"]
        );
        for (file, root) in [
            ("/w/a/src/main.c", "/w/a"),
            ("/w/a/src/main.cpp", "/w/a"),
            ("/w/b/main.cc", "/w/b"),
            ("/w/c/main.h", "/w/c"),
            ("/w/d/main.cc", "/w/d"),
            ("/w/unmarked/main.c", "/w"),
            ("/w/unmarked/main.cpp", "/w"),
        ] {
            let file = Path::new(file);
            assert!(clangd.wanted(w, file, &markers));
            assert_eq!(clangd.root(w, file, &markers), Path::new(root));
        }
    }

    #[test]
    fn a_linter_runs_only_where_a_project_set_it_up() {
        let eslint = server("eslint").unwrap();
        assert_eq!(eslint.marker, Marker::RootMarker);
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

/// The web pack's step 7 (`docs/web/frameworks.md`): the components' rows,
/// the frameworks' servers and what starts Tailwind's.
#[cfg(test)]
mod frameworks {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn a_component_is_in_its_frameworks_language() {
        let id = |p: &str| of_path(Path::new(p)).map(|l| l.id);
        assert_eq!(id("src/App.vue"), Some("vue"));
        assert_eq!(id("src/routes/+page.svelte"), Some("svelte"));
        assert_eq!(id("src/pages/index.astro"), Some("astro"));
        let servers =
            |id: &str| -> Vec<&str> { language(id).unwrap().servers().map(|s| s.id).collect() };
        assert_eq!(servers("vue"), ["typescript", "vue", "eslint", "tailwind"]);
        assert_eq!(servers("svelte"), ["svelte", "eslint", "tailwind"]);
        assert_eq!(servers("astro"), ["astro", "eslint", "tailwind"]);
        for id in ["vue", "svelte", "astro"] {
            let row = language(id).unwrap();
            assert_eq!(row.grammar, Some(id));
            assert_eq!(
                (row.toolchain, row.adapter),
                (Some("node"), Some("js-debug"))
            );
            // The run types stay JavaScript's: a dev server is an npm script.
            assert!(row.run_types.is_empty() && row.build_tool.is_none());
        }
        // Tailwind's server on every file that may hold classes.
        for id in [
            "html",
            "css",
            "scss",
            "less",
            "typescript",
            "typescriptreact",
            "javascript",
            "javascriptreact",
            "vue",
            "svelte",
            "astro",
        ] {
            assert_eq!(servers(id).last(), Some(&"tailwind"), "{id}");
        }
        assert!(!servers("json").contains(&"tailwind"));
    }

    #[test]
    fn the_frameworks_servers_say_what_they_need() {
        let vue = server("vue").unwrap();
        assert!(vue.type_server_relay);
        assert_eq!(vue.tsdk, Tsdk::Arg("--tsdk="));
        let plugin = vue.ts_plugin.as_ref().unwrap();
        assert_eq!(
            (plugin.name, plugin.languages),
            ("@vue/typescript-plugin", &["vue"][..])
        );
        let astro = server("astro").unwrap();
        assert_eq!(astro.tsdk, Tsdk::InitOption("typescript.tsdk"));
        let svelte = server("svelte").unwrap();
        assert!(svelte.is_told_of("typescript") && svelte.is_told_of("javascript"));
        assert!(!svelte.is_told_of("svelte") && !vue.is_told_of("typescript"));
        assert!(server("tailwind").unwrap().watched_files);
        // Only vtsls loads plugins, and its settings go whole.
        let types = server("typescript").unwrap();
        assert_eq!(
            types.programs[0].plugins_at,
            Some("/tsserver/globalPlugins")
        );
        assert_eq!(types.programs[1].plugins_at, None);
        assert!(types.settings_in_change);
        for s in SERVERS {
            assert_eq!(s.settings_in_change, s.id == "typescript", "{}", s.id);
            // Every TypeScript an install brings is 6, the last with a
            // `tsserver` the plugins load in (decision 8).
            if let Some(install) = &s.install {
                assert!(!install.line.contains("typescript "), "{}", s.id);
                assert!(!install.line.ends_with("typescript"), "{}", s.id);
            }
        }
        // Volar's servers get the dead proxy (decision 3).
        for id in ["vue", "astro"] {
            let http = server(id)
                .unwrap()
                .more_sections
                .iter()
                .find(|s| s.section == "http");
            assert!(http.unwrap().defaults.contains("127.0.0.1"), "{id}");
        }
        // The packages: one folder each.
        for id in ["vue", "svelte", "astro", "tailwind"] {
            assert_eq!(server(id).unwrap().install_folder(), id);
        }
    }

    #[test]
    fn a_pattern_takes_a_name() {
        assert!(matches_name("tailwind.config.js", "tailwind.config.js"));
        assert!(matches_name(
            "tailwind.config.*.ts",
            "tailwind.config.dark.ts"
        ));
        assert!(matches_name(
            "tailwind.*.config.cjs",
            "tailwind.site.config.cjs"
        ));
        assert!(!matches_name(
            "tailwind.*.config.cjs",
            "tailwind.config.cjs.bak"
        ));
        assert!(matches_name("*.css", "a.css"));
        assert!(!matches_name("*.css", "a.scss"));
        assert!(matches_name("*.scss", "a.scss"));
    }

    fn tailwind_text() -> &'static Text {
        match &server("tailwind").unwrap().marker {
            Marker::Any(markers) => markers
                .iter()
                .find_map(|m| match m {
                    Marker::Text(t) => Some(t),
                    _ => None,
                })
                .unwrap(),
            _ => panic!("Tailwind's marker is several"),
        }
    }

    #[test]
    fn a_style_sheet_that_uses_tailwind_is_known_by_its_text() {
        let text = tailwind_text();
        for yes in [
            "@import \"tailwindcss\";",
            "@import 'tailwindcss/theme.css' layer(theme);",
            "@import\"tailwindcss\";",
            "@theme { --color-x: red; }",
            "@theme{}",
            "@theme inline {\n  --font-sans: x;\n}",
            "@theme static default {}",
            "@plugin \"@tailwindcss/forms\";",
            "@plugin '@tailwindcss/typography' { strategy: 'class'; }",
            "@utility tab-4 { tab-size: 4; }",
            "@utility tab-* { tab-size: --value(integer); }",
            "@custom-variant dark (&:where(.dark, .dark *));",
            "@custom-variant pointer-coarse { @media (pointer: coarse) { @slot; } }",
            ".x { @variant dark { color: red; } }",
            "@reference \"../app.css\";",
            "@tailwind base;",
            "@tailwind utilities ;",
            "@config \"./tailwind.config.js\";",
            ".btn { @apply px-4 py-2; }",
            ".btn { @apply hover:bg-red-500 }",
            "/* a note */ @tailwind components;",
            "a { background: url(https://x.test/a.png); }\n@apply p-4;",
        ] {
            assert!(text.finds("app.css", yes), "{yes}");
        }
        for no in [
            "@import \"tailwindcss-animate-not\";",
            "@import \"./tailwindcss.css\";",
            "@import \"tailwindcss/\";",
            "@media (min-width: 40em) {}",
            "@themes {}",
            "@applying {}",
            "a { color: red }",
            "",
            // Less and SCSS variables named as Tailwind's at-rules.
            "@theme: dark;",
            "@theme : dark;",
            "@variant: primary;",
            "@config: 1;",
            "@apply: none;",
            "@tailwind: 3;",
            "@utility: x;",
            "@custom-variant: x;",
            "@reference: x;",
            // A Less detached ruleset or mixin called.
            "@theme();",
            "@apply();",
            // In a comment.
            "/* x@apply.dev */",
            "/* @import \"tailwindcss\"; */",
            "/*\n @theme {\n}\n*/",
            // Not the at-rule's form.
            "@tailwind;",
            "@config;",
            "@reference \"\";",
            "@variant dark;",
            "@apply\n",
            "mail@apply.dev",
            "@plugin x;",
        ] {
            assert!(!text.finds("app.css", no), "{no}");
            assert!(!text.finds("app.less", no), "{no}");
        }
        // Less's own `@plugin`.
        let plugin = "@plugin \"my-plugin\";\n.a { width: pi(); }";
        assert!(!text.finds("site.less", plugin));
        assert!(!text.finds("src/site.less", plugin));
        assert!(text.finds("site.scss", plugin));
        // `//` is a comment in SCSS, Less and Sass, not in CSS (where the
        // reviewer's case reads as a rule after a stray `//`).
        let line = "// @apply p-4;\n.a { color: red; }";
        assert!(!text.finds("a.scss", line));
        assert!(!text.finds("a.less", line));
        assert!(!text.finds("a.sass", line));
        assert!(text.finds("a.css", line));
        // `//` inside a line is a comment there too, not in an address.
        assert!(!text.finds("a.scss", ".a { color: red; } // @tailwind base;"));
        assert!(text.finds("a.scss", ".a{background:url(//x.test/a.png)}@apply p-4;"));
        // A comment does not hide what follows it.
        assert!(text.finds("a.scss", "/* @theme */\n@import \"tailwindcss\";"));
        assert!(text.finds("a.less", "// x\n@tailwind base;"));
    }

    /// A workspace in memory: its files with their text, and the
    /// dependencies of its manifests.
    #[derive(Default)]
    struct Fake {
        files: HashMap<String, String>,
        names: Vec<String>,
        deps: HashMap<PathBuf, Vec<String>>,
    }

    impl Fake {
        fn file(mut self, path: &str, text: &str) -> Fake {
            if self
                .files
                .insert(path.to_string(), text.to_string())
                .is_none()
            {
                self.names.push(path.to_string());
            }
            self
        }
        fn manifest(mut self, folder: &str, deps: &[&str]) -> Fake {
            let at = Path::new("/w").join(folder).join("package.json");
            self.deps
                .insert(at, deps.iter().map(|d| d.to_string()).collect());
            self.file(
                format!("{folder}/package.json").trim_start_matches('/'),
                "{}",
            )
        }
    }

    impl Project for Fake {
        fn holds(&self, folder: &Path, name: &str) -> bool {
            let Ok(inside) = folder.join(name).strip_prefix("/w").map(Path::to_path_buf) else {
                return false;
            };
            // The files' names have `/` between parts; a joined path has
            // Windows' own separator there.
            let parts: Vec<&str> = inside.iter().map(|p| p.to_str().unwrap()).collect();
            self.files.contains_key(&parts.join("/"))
        }
        fn dependencies(&self, manifest: &Path) -> Option<Vec<String>> {
            self.deps.get(manifest).cloned()
        }
        fn files(&self) -> &[String] {
            &self.names
        }
        fn head(&self, file: &str, bytes: usize) -> Option<String> {
            let text = self.files.get(file)?;
            Some(text[..bytes.min(text.len())].to_string())
        }
    }

    /// The owner's decision 2: Tailwind starts where a `package.json` at or
    /// above the file lists it, a configuration file is in the index, or a
    /// style sheet imports or configures it; never for `node_modules`.
    #[test]
    fn tailwind_starts_where_the_project_uses_it() {
        let tailwind = server("tailwind").unwrap();
        let w = Path::new("/w");
        let file = Path::new("/w/app/src/index.html");
        let wanted = |p: Fake| tailwind.wanted(w, file, &p);
        // Nothing: a plain HTML and CSS workspace starts nothing.
        assert!(!wanted(
            Fake::default()
                .file("app/src/index.html", "<p class=\"p-4\">")
                .file("app/src/site.css", "a { color: red }")
                .manifest("app", &["vite"])
        ));
        // (a) a dependency, here or above, a scope's too.
        assert!(wanted(Fake::default().manifest("app", &["tailwindcss"])));
        assert!(wanted(Fake::default().manifest("", &["@tailwindcss/vite"])));
        assert!(!wanted(Fake::default().manifest("other", &["tailwindcss"])));
        assert!(!wanted(
            Fake::default().manifest("", &["tailwindcss-animate"])
        ));
        // (b) a configuration file anywhere in the index.
        assert!(wanted(Fake::default().file("web/tailwind.config.ts", "")));
        assert!(wanted(Fake::default().file("tailwind.config.cjs", "")));
        assert!(!wanted(Fake::default().file("tailwind.config.json", "")));
        assert!(!wanted(
            Fake::default().file("node_modules/x/tailwind.config.js", "")
        ));
        // (c) a style sheet.
        assert!(wanted(
            Fake::default().file("app/main.css", "@import \"tailwindcss\";")
        ));
        assert!(wanted(Fake::default().file("s.scss", ".a { @apply p-4; }")));
        assert!(!wanted(
            Fake::default().file("main.js", "@import \"tailwindcss\";")
        ));
        assert!(!wanted(
            Fake::default().file("node_modules/t/index.css", "@import \"tailwindcss\";")
        ));
        // Past the first 64 KB nothing is read.
        let late = format!("{}@tailwind base;", " ".repeat(Text::HEAD));
        assert!(!wanted(Fake::default().file("late.css", &late)));
        assert!(tailwind.marker.reads_index());
        assert!(!server("eslint").unwrap().marker.reads_index());
    }

    /// The review's case: a Less project with variables named as
    /// Tailwind's at-rules, Less's own `@plugin` and a comment naming
    /// `@apply` starts nothing; Tailwind added starts it.
    #[test]
    fn a_less_project_without_tailwind_starts_nothing() {
        let tailwind = server("tailwind").unwrap();
        let w = Path::new("/w");
        let less = Fake::default()
            .file(
                "src/site.less",
                "@theme: dark;\n@variant: primary;\n@config: 1;\n@plugin \"less-plugin\";\n\
                 /* see x@apply.dev */\n// @apply p-4;\n.a { color: @theme; }",
            )
            .file("src/index.html", "<p>")
            .manifest("", &["less"]);
        for file in ["/w/src/index.html", "/w/src/site.less", "/w/src/main.ts"] {
            assert!(!tailwind.wanted(w, Path::new(file), &less), "{file}");
        }
        let added = less.file("src/app.css", "@import \"tailwindcss\";");
        assert!(tailwind.wanted(w, Path::new("/w/src/index.html"), &added));
    }

    /// The two parts of a marker's answer: what the file's folder says
    /// (asked per folder) and what the index says (asked once an index),
    /// the answer either; and which files' text feeds which part.
    #[test]
    fn a_markers_answer_is_its_folders_part_or_its_index_part() {
        let tailwind = server("tailwind").unwrap();
        let (m, w) = (&tailwind.marker, Path::new("/w"));
        let file = Path::new("/w/app/index.html");
        let by_dependency = Fake::default().manifest("app", &["tailwindcss"]);
        assert!(m.holds_beside(&[], w, file, &by_dependency));
        assert!(!m.in_index(&by_dependency));
        let by_sheet = Fake::default().file("other/main.css", "@tailwind base;");
        assert!(!m.holds_beside(&[], w, file, &by_sheet));
        assert!(m.in_index(&by_sheet));
        let by_config = Fake::default().file("tailwind.config.ts", "");
        assert!(m.in_index(&by_config));
        for p in [&by_dependency, &by_sheet, &by_config] {
            assert!(m.holds(&[], w, file, p));
        }
        // Once an index, for every row that reads it.
        assert_eq!(markers_in_index(&by_sheet), [("tailwind", true)]);
        assert_eq!(markers_in_index(&by_dependency), [("tailwind", false)]);
        // A save of these may change the answer; of others, not.
        assert_eq!(m.reads_text_of("app/package.json"), Some(Reads::Manifest));
        assert_eq!(m.reads_text_of("/w/package.json"), Some(Reads::Manifest));
        assert_eq!(m.reads_text_of("src/app.css"), Some(Reads::Index));
        assert_eq!(m.reads_text_of("src/theme.less"), Some(Reads::Index));
        for no in [
            "src/main.ts",
            "src/index.html",
            "tailwind.config.js",
            "node_modules/x/package.json",
            "node_modules/x/a.css",
        ] {
            assert_eq!(m.reads_text_of(no), None, "{no}");
        }
        let eslint = &server("eslint").unwrap().marker;
        assert_eq!(eslint.reads_text_of("package.json"), None);
    }
}
