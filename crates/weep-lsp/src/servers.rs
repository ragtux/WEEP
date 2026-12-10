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
    /// The web pack's step 7: what is laid over the row's
    /// `initializationOptions` at the start (Astro's `typescript.tsdk`,
    /// [`ServerCommand::set_tsdk`]).
    pub init_patch: Option<serde_json::Value>,
    /// The process's environment changed: a variable set, or with `None`
    /// removed ([`ServerCommand::set_proxy_env`]).
    pub env: Vec<(String, Option<String>)>,
}

/// The variables a proxy is named by in a process's environment, which
/// request-light (Volar's `http:` reading) reads while its settings have
/// not come yet; Node.js and npm read them too.
const PROXY_VARIABLES: [&str; 4] = ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"];
const NO_PROXY_VARIABLES: [&str; 2] = ["NO_PROXY", "no_proxy"];

impl ServerCommand {
    /// The section of `workspace/configuration` that is the server's own.
    pub fn section(&self) -> &str {
        self.row.map_or(self.name.as_str(), |r| r.section)
    }

    /// Whether the settings are also its `initializationOptions`.
    pub fn init_from_settings(&self) -> bool {
        self.row.is_none_or(|r| r.init_from_settings)
    }

    /// Else, the row's own `initializationOptions`, with what the start
    /// laid over them ([`ServerCommand::init_patch`]).
    pub fn init_options(&self) -> Option<serde_json::Value> {
        let row = serde_json::from_str(self.row?.init_options).ok();
        match (row, self.init_patch.clone()) {
            (Some(mut options), Some(patch)) => {
                merge(&mut options, patch);
                Some(options)
            }
            (options, patch) => options.or(patch),
        }
    }

    /// The web pack's step 7: tells the server which TypeScript to load,
    /// the folder holding `typescript.js` ([`tsdk`]), the row's way
    /// ([`weep_lang::Tsdk`]).
    pub fn set_tsdk(&mut self, folder: &Path) {
        let Some(row) = self.row else {
            return;
        };
        let folder = folder.display().to_string();
        match row.tsdk {
            weep_lang::Tsdk::None => {}
            weep_lang::Tsdk::Arg(prefix) => self.args.push(format!("{prefix}{folder}")),
            weep_lang::Tsdk::InitOption(path) => {
                let mut patch = serde_json::Value::String(folder);
                for part in path.rsplit('.') {
                    patch = serde_json::json!({ part: patch });
                }
                let mut all = self.init_patch.take().unwrap_or(serde_json::json!({}));
                merge(&mut all, patch);
                self.init_patch = Some(all);
            }
        }
    }

    /// The web pack's step 7: a row that takes its settings at the start
    /// too (`init_settings_at`, Svelte's) has them laid into
    /// `initializationOptions` under its key, as they are pushed: `config`
    /// its own section, `sections` the further ones ([`trusted`]'s).
    pub fn set_init_settings(
        &mut self,
        config: &serde_json::Value,
        sections: &[(String, serde_json::Value)],
    ) {
        let Some(row) = self.row else {
            return;
        };
        let Some(key) = row.init_settings_at else {
            return;
        };
        let settings = crate::client::pushed(config, row.section, sections);
        let mut all = self.init_patch.take().unwrap_or(serde_json::json!({}));
        merge(&mut all, serde_json::json!({ key: settings }));
        self.init_patch = Some(all);
    }

    /// The web pack's step 7, decision 3: a server with an `http` section
    /// whose proxy is set ([`trusted`]: the dead one unless the user's own
    /// settings turn downloads on, or the user's own) runs with that proxy
    /// in its environment too, and no `NO_PROXY`. Volar's servers set
    /// request-light's proxy only when their `workspace/configuration`
    /// request is answered, after the first files are opened; until then
    /// request-light takes the environment's. With downloads on and no
    /// proxy of the user's, the environment is left as it is.
    pub fn set_proxy_env(&mut self, sections: &[(String, serde_json::Value)]) {
        let proxy = sections
            .iter()
            .filter(|(name, _)| name == "http")
            .find_map(|(_, tree)| tree.get("proxy")?.as_str())
            .filter(|p| !p.is_empty());
        let Some(proxy) = proxy else {
            return;
        };
        self.env.retain(|(name, _)| {
            !PROXY_VARIABLES.contains(&name.as_str())
                && !NO_PROXY_VARIABLES.contains(&name.as_str())
        });
        for name in PROXY_VARIABLES {
            self.env.push((name.to_string(), Some(proxy.to_string())));
        }
        for name in NO_PROXY_VARIABLES {
            self.env.push((name.to_string(), None));
        }
    }

    /// Whether settings changes are sent whole (vtsls').
    pub fn settings_in_change(&self) -> bool {
        self.row.is_some_and(|r| r.settings_in_change)
    }

    /// The program found ([`weep_lang::Program`]) of the row, by name.
    pub fn program_row(&self) -> Option<&'static weep_lang::Program> {
        let name = self.program.file_stem()?.to_str()?;
        self.row?.programs.iter().find(|p| p.name == name)
    }

    /// Whether the settings are pushed to the server, not asked for (the
    /// web pack: the JSON server's row).
    pub fn push_settings(&self) -> bool {
        self.row.is_some_and(|r| r.push_settings)
    }

    /// Whether the server is sent the files it watches (step 7:
    /// Tailwind's; [`crate::client::watches_files`]).
    pub fn watched_files(&self) -> bool {
        self.row.is_some_and(|r| r.watched_files)
    }

    /// Whether rust-analyzer's experimental client capabilities are sent.
    pub fn rust_analyzer(&self) -> bool {
        self.row.is_none_or(|r| r.rust_analyzer)
    }
}

/// A server that is not on this machine: its row, the programs that
/// would have been it and the places looked in, in the order looked (rule
/// 4 of admission: WEEP says what is missing and downloads nothing by
/// itself).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub server: &'static weep_lang::Server,
    pub programs: Vec<&'static str>,
    pub places: Vec<&'static str>,
}

/// The places a server is looked for in, as a message names them.
pub const IN_TOOLCHAIN: &str = "in the chosen toolchain";
pub const IN_PROJECT: &str = "in the project's node_modules/.bin";
pub const IN_OWN_FOLDER: &str = "in WEEP's servers folder";
pub const ON_PATH: &str = "on PATH";
pub const THROUGH_RUSTUP: &str = "through rustup";

impl Missing {
    /// One line for a message: "ESLint was not found: no
    /// vscode-eslint-language-server in the project's node_modules/.bin, in
    /// WEEP's servers folder or on PATH".
    pub fn summary(&self) -> String {
        let places = match self.places.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
            _ => self.places.join(""),
        };
        format!(
            "{} was not found: no {} {places}",
            self.server.name,
            self.programs.join(" or ")
        )
    }

    fn looked(&mut self, program: &'static str, place: &'static str) {
        if !self.programs.contains(&program) {
            self.programs.push(program);
        }
        if !self.places.contains(&place) {
            self.places.push(place);
        }
    }
}

/// The LSP language id of a file: its language's in the language table
/// (`weep_lang`), `plaintext` for any other.
pub fn language_id(path: &Path) -> &'static str {
    weep_lang::of_path(path).map_or("plaintext", |l| l.id)
}

/// The table's row `server` on this machine, for a server started at
/// `root` (M11: the workspace's root, or the project's of a row with
/// `Roots::Marker`): each of the row's programs in turn, the first found
/// wins.
///
/// A row with a toolchain kind is looked for in the toolchain chosen for
/// `root` (the deepest root holding it a choice was made for) first (M10: rustup's `rust-analyzer` component), then on
/// `PATH`, then through `rustup which`, and a candidate counts only when it
/// runs (rustup's proxy on `PATH` is a file also when the component is
/// missing). With a toolchain chosen the proxy on `PATH` is passed over:
/// under the choice's `RUSTUP_TOOLCHAIN` it would look for the component in
/// the chosen toolchain, which lacks it, so the binary of rustup's default
/// runs, against the chosen cargo and rustc. Any other row is the first of
/// its programs that is a file on `PATH`.
///
/// A row a package manager can install ([`weep_lang::Install::into_folder`])
/// is looked for where the manager puts programs first: the project's own
/// `node_modules/.bin` under `root`, then WEEP's folder for the server
/// under `own` ([`own_folder`], where the user's click installs it).
pub fn find(
    server: &'static weep_lang::Server,
    root: &Path,
    own: Option<&Path>,
) -> Result<ServerCommand, Missing> {
    let mut missing = Missing {
        server,
        programs: Vec::new(),
        places: Vec::new(),
    };
    let package = server.install.as_ref().and_then(|i| i.into_folder.as_ref());
    let toolchain = server
        .toolchain
        .and_then(|kind| weep_toolchain::active_of(kind, root));
    for program in server.programs {
        let found = |path: PathBuf| ServerCommand {
            name: server.name.into(),
            program: path,
            args: program_args(program),
            row: Some(server),
            init_patch: None,
            env: Vec::new(),
        };
        let Some(kind) = server.toolchain else {
            if package.is_some() {
                let own = own.map(|own| (own_folder(own, server), IN_OWN_FOLDER));
                let places = [Some((root.to_path_buf(), IN_PROJECT)), own];
                for (folder, place) in places.into_iter().flatten() {
                    let bin = folder.join("node_modules").join(".bin");
                    match find_in(&bin, program.name) {
                        Some(path) => return Ok(found(path)),
                        None => missing.looked(program.name, place),
                    }
                }
            }
            match find_on_path(program.name) {
                Some(path) => return Ok(found(path)),
                None => missing.looked(program.name, ON_PATH),
            }
            continue;
        };
        let own = toolchain
            .as_ref()
            .and_then(|t| t.tool(program.name).map(Path::to_path_buf));
        if toolchain.is_some() {
            missing.looked(program.name, IN_TOOLCHAIN);
        }
        let chosen = toolchain.is_some();
        let on_path = find_on_path(program.name).filter(|p| {
            !chosen
                || !p
                    .parent()
                    .is_some_and(|d| d.join("rustup").is_file() || d.join("rustup.exe").is_file())
        });
        missing.looked(program.name, ON_PATH);
        let through_rustup = (kind == "rust")
            .then(|| {
                missing.looked(program.name, THROUGH_RUSTUP);
                rustup_which(program.name)
            })
            .flatten();
        let candidates = own.into_iter().chain(on_path).chain(through_rustup);
        if let Some(path) = candidates.into_iter().find(|p| runs(p)) {
            return Ok(found(path));
        }
    }
    Err(missing)
}

/// Finds the command to start with the user's own settings. Executable
/// overrides and extra process arguments are read from this scope alone.
pub fn find_for_user(
    server: &'static weep_lang::Server,
    root: &Path,
    own: Option<&Path>,
    user: &serde_json::Map<String, serde_json::Value>,
) -> Result<ServerCommand, Missing> {
    let mut command = configured(server, user).map_or_else(|| find(server, root, own), Ok)?;
    if let Some(args) = server
        .arguments_key
        .and_then(|key| user.get(key))
        .and_then(|value| serde_json::from_value::<Vec<String>>(value.clone()).ok())
    {
        command.args.extend(args);
    }
    Ok(command)
}

/// The web pack's step 7 (the owner's decision 6): the program the
/// user's own settings name for `server` under Fleet's key for it
/// ([`weep_lang::Server::program_key`], `tailwindcss.languageServerPath`:
/// "Path to the tailwindcss language server executable"), started with
/// the row's first program's arguments. `user` is the user's settings
/// alone: a workspace's `.fleet/settings.json` never names a program WEEP
/// runs. A leading `~` is the home folder. A path that is not there is
/// still returned, so the start fails with the path in its words rather
/// than another server starting in its place.
pub fn configured(
    server: &'static weep_lang::Server,
    user: &serde_json::Map<String, serde_json::Value>,
) -> Option<ServerCommand> {
    let key = server.program_key?;
    let value = user
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())?;
    let program = match value.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
            PathBuf::from(home).join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(value),
    };
    Some(ServerCommand {
        name: server.name.into(),
        program,
        args: server
            .programs
            .first()
            .map(program_args)
            .unwrap_or_default(),
        row: Some(server),
        init_patch: None,
        env: Vec::new(),
    })
}

/// WEEP's own folder for `server` under `own` (its servers folder): where
/// an install on the user's click puts it, and where [`find`] looks.
///
/// The web pack: rows that install the same packages share one folder,
/// the first such row's (`weep_lang::Server::install_folder`): the HTML,
/// CSS and JSON servers come in the package ESLint's does.
pub fn own_folder(own: &Path, server: &weep_lang::Server) -> PathBuf {
    own.join(server.install_folder())
}

/// The command that installs `server` into its [`own_folder`]: the row's
/// package manager with the folder as its prefix. `None` for a row WEEP
/// only shows the install line of, or when the manager is not on `PATH`.
pub fn install_command(server: &weep_lang::Server, own: &Path) -> Option<(PathBuf, Vec<String>)> {
    let package = server.install.as_ref()?.into_folder.as_ref()?;
    let manager = find_on_path(package.manager)?;
    let folder = own_folder(own, server);
    let mut args = vec![
        "install".to_string(),
        "--prefix".to_string(),
        folder.display().to_string(),
        // Nothing of the install touches a project or asks a question.
        "--no-audit".to_string(),
        "--no-fund".to_string(),
    ];
    args.extend(package.packages.iter().map(|p| p.to_string()));
    Some((manager, args))
}

/// The server's settings out of Fleet's flat keys (`settings.json`): its
/// own section, the row's defaults under the user's `<prefix>.*` keys.
pub fn config(
    server: &weep_lang::Server,
    settings: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Value {
    let mut config = serde_json::from_str(server.defaults)
        .unwrap_or_else(|_| serde_json::Value::Object(Default::default()));
    if !server.settings.is_empty() {
        merge(
            &mut config,
            crate::client::config_from_settings(server.settings, settings),
        );
    }
    config
}

/// The web pack's step 7: the folder of a TypeScript the server at `root`
/// can load (`tsdk`): one holding `typescript.js` or
/// `tsserverlibrary.js`, which TypeScript 7 no longer has. The project's
/// own `node_modules/typescript/lib` at `root` or a folder above it first,
/// then the one beside the server's program (`program`, its links
/// followed: the package it is in, and the folders above), then WEEP's
/// folder for the server (`own`).
pub fn tsdk(root: &Path, program: Option<&Path>, own: Option<&Path>) -> Option<PathBuf> {
    let lib = |folder: &Path| {
        let lib = folder.join("node_modules").join("typescript").join("lib");
        let usable = ["typescript.js", "tsserverlibrary.js"]
            .iter()
            .any(|f| lib.join(f).is_file());
        usable.then_some(lib)
    };
    resolution_folders(root, program, own)
        .iter()
        .find_map(|folder| lib(folder))
}

/// The web pack's step 7: the folder a TypeScript server is told a
/// plugin's `location` is, the one `node_modules/<name>` resolves from:
/// the project's (at `root` or above), else beside the framework server's
/// program (`program`, its links followed; the plugin comes in its
/// package or beside it), else WEEP's folder for that server (`own`).
pub fn plugin_location(
    name: &str,
    root: &Path,
    program: Option<&Path>,
    own: Option<&Path>,
) -> Option<PathBuf> {
    resolution_folders(root, program, own)
        .into_iter()
        .find(|folder| folder.join("node_modules").join(name).is_dir())
}

/// The folders a package is looked for under (`<folder>/node_modules`), in
/// order: `root` and those above it, those above `program` once its links
/// are followed, `own`.
fn resolution_folders(root: &Path, program: Option<&Path>, own: Option<&Path>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = root.ancestors().map(Path::to_path_buf).collect();
    if let Some(program) = program {
        let real = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
        for folder in real.ancestors().skip(1) {
            // `…/node_modules/<package>/bin/x`: the folders holding a
            // `node_modules` on the way up.
            if folder.file_name().is_some_and(|n| n == "node_modules") {
                if let Some(above) = folder.parent() {
                    folders.push(above.to_path_buf());
                }
            } else if folder.join("node_modules").is_dir() {
                folders.push(folder.to_path_buf());
            }
        }
    }
    folders.extend(own.map(Path::to_path_buf));
    let mut seen = std::collections::HashSet::new();
    folders.retain(|f| seen.insert(f.clone()));
    folders
}

/// The web pack's step 7: the list a TypeScript server is handed in its
/// settings (vtsls' `tsserver.globalPlugins`), from each plugin and the
/// folder it resolves from ([`plugin_location`]).
pub fn global_plugins(plugins: &[(&weep_lang::TsPlugin, PathBuf)]) -> serde_json::Value {
    let list = plugins.iter().map(|(plugin, location)| {
        let mut entry = serde_json::json!({
            "name": plugin.name,
            "location": location.display().to_string(),
            "enableForWorkspaceTypeScriptVersions": true,
        });
        if !plugin.languages.is_empty() {
            entry["languages"] = serde_json::json!(plugin.languages);
        }
        if let Some(namespace) = plugin.config_namespace {
            entry["configNamespace"] = serde_json::json!(namespace);
        }
        entry
    });
    serde_json::Value::Array(list.collect())
}

/// The web pack's step 7: the rows whose plugin a TypeScript server is
/// started with in a workspace where `present` are the languages: those
/// with a language present. None without a framework's file (the quiet
/// rule: vtsls gets no plugins in a plain TypeScript workspace).
pub fn plugin_rows(present: &[&weep_lang::Language]) -> Vec<&'static weep_lang::Server> {
    weep_lang::SERVERS
        .iter()
        .filter(|row| row.ts_plugin.is_some() && row.languages().any(|l| present.contains(&l)))
        .collect()
}

/// `plugins` added at the program's place in a server's own settings
/// (`plugins_at`, a JSON pointer) after those the user's own keys put
/// there (`weep.vtsls.tsserver.globalPlugins`, [`USER_ONLY`]): a plugin
/// the user lists by the same name keeps the user's entry.
pub fn set_plugins(config: &mut serde_json::Value, at: &str, plugins: serde_json::Value) {
    use serde_json::Value;
    let name = |entry: &Value| {
        entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let mut list = match config.pointer(at) {
        Some(Value::Array(users)) => users.clone(),
        _ => Vec::new(),
    };
    let named: std::collections::HashSet<String> = list.iter().filter_map(name).collect();
    for plugin in plugins.as_array().into_iter().flatten() {
        if !name(plugin).is_some_and(|n| named.contains(&n)) {
            list.push(plugin.clone());
        }
    }
    set_pointer(config, at, Some(Value::Array(list)));
}

/// Settings that make a server download something, or choose a module or
/// a program it runs, which a workspace's own `.fleet/settings.json` (a
/// cloned repository's) may not set: each a settings prefix (a server's
/// or a section's), the pointer in the tree it makes, and whether a list
/// keeps the workspace's local entries. Their values are the user's own
/// settings' (rule 4 of admission), as `weep.npm.registryLookups` and
/// `weep.cargo.registryLookups` are read; in a list that keeps them, the
/// workspace's entries that name no `http:` or `https:` address are kept
/// beside the user's (a local schema); any other is the user's alone.
pub const USER_ONLY: &[(&str, &str, bool)] = &[
    ("weep.json", "/schemaDownload/enable", false),
    ("weep.json", "/schemas", true),
    // Type acquisition runs npm.
    ("weep.typescript", "/disableAutomaticTypeAcquisition", false),
    // The web pack's step 7, decision 3: Volar's servers fetch what a
    // component names through this proxy, a dead one by default.
    ("weep.http", "/proxy", false),
    // What tsserver loads and runs on (step 7's review): the TypeScript
    // library, the plugins and the folders they are looked for in, the
    // Node.js tsserver runs on and the npm type acquisition runs. Named
    // by a repository's settings, they would run its code in vtsls.
    ("weep.typescript", "/tsdk", false),
    ("weep.typescript", "/npm", false),
    ("weep.typescript", "/tsserver/nodePath", false),
    ("weep.typescript", "/tsserver/pluginPaths", false),
    ("weep.vtsls", "/tsserver/globalPlugins", false),
    ("weep.vtsls", "/typescript/globalTsdk", false),
];

/// The user's key that lets the servers fetch (`docs/web/markup.md`: the
/// JSON schemas; step 7: what a Volar server's files name).
const DOWNLOADS: &str = "weep.json.schemaDownload.enable";

/// [`config`] and [`sections`] from `workspace` (its own file's keys over
/// the user's), with the [`USER_ONLY`] values taken from `user`.
pub fn trusted(
    server: &weep_lang::Server,
    workspace: &serde_json::Map<String, serde_json::Value>,
    user: &serde_json::Map<String, serde_json::Value>,
) -> (serde_json::Value, Vec<(String, serde_json::Value)>) {
    let mut own = config(server, workspace);
    keep_users(&mut own, &config(server, user), server.settings);
    let mut more = sections(server, workspace);
    let users = sections(server, user);
    for ((tree, users), s) in more.iter_mut().zip(&users).zip(server.more_sections) {
        keep_users(&mut tree.1, &users.1, s.settings);
    }
    // Decision 3 of step 7: the dead proxy goes when the user's own
    // settings turn downloads on (and name no proxy of their own).
    let downloads = user
        .get(DOWNLOADS)
        .or_else(|| {
            user.get("weep.json.schemaDownload")
                .and_then(|v| v.get("enable"))
        })
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let own_proxy = user.contains_key("weep.http.proxy");
    for (name, tree) in &mut more {
        if name == "http" && downloads && !own_proxy {
            set_pointer(tree, "/proxy", None);
        }
    }
    (own, more)
}

/// `tree`'s [`USER_ONLY`] values for `prefix` replaced by `users`'.
fn keep_users(tree: &mut serde_json::Value, users: &serde_json::Value, prefix: &str) {
    use serde_json::Value;
    let remote = |v: &Value| {
        v.get("url")
            .and_then(Value::as_str)
            .is_some_and(|u| u.starts_with("http://") || u.starts_with("https://"))
    };
    for (_, pointer, local) in USER_ONLY.iter().filter(|(p, _, _)| *p == prefix) {
        // Of a list that keeps none of the workspace's, nothing is theirs.
        let theirs = tree.pointer(pointer).cloned().filter(|_| *local);
        let value = match (users.pointer(pointer), theirs) {
            (Some(Value::Array(mine)), Some(Value::Array(theirs))) => {
                let mut list = mine.clone();
                for entry in theirs {
                    if !remote(&entry) && !list.contains(&entry) {
                        list.push(entry);
                    }
                }
                Some(Value::Array(list))
            }
            (Some(mine), _) => Some(mine.clone()),
            (None, Some(Value::Array(theirs))) => Some(Value::Array(
                theirs.into_iter().filter(|e| !remote(e)).collect(),
            )),
            (None, _) => None,
        };
        set_pointer(tree, pointer, value);
    }
}

/// Sets (or, with `None`, removes) the value at `pointer`, making the
/// objects on the way.
fn set_pointer(tree: &mut serde_json::Value, pointer: &str, value: Option<serde_json::Value>) {
    let parts: Vec<&str> = pointer.trim_start_matches('/').split('/').collect();
    let (last, path) = parts.split_last().expect("a pointer has a part");
    let mut node = tree;
    for part in path {
        if !node.get(*part).is_some_and(|n| n.is_object()) {
            if value.is_none() {
                return;
            }
            if let Some(object) = node.as_object_mut() {
                object.insert(part.to_string(), serde_json::json!({}));
            } else {
                return;
            }
        }
        node = node.get_mut(*part).expect("made above");
    }
    let Some(object) = node.as_object_mut() else {
        return;
    };
    match value {
        Some(value) => {
            object.insert(last.to_string(), value);
        }
        None => {
            object.remove(*last);
        }
    }
}

/// The further sections the server asks for, each from its own keys.
pub fn sections(
    server: &weep_lang::Server,
    settings: &serde_json::Map<String, serde_json::Value>,
) -> Vec<(String, serde_json::Value)> {
    let section = |s: &weep_lang::Section| {
        let mut tree = serde_json::from_str(s.defaults)
            .unwrap_or_else(|_| serde_json::Value::Object(Default::default()));
        merge(
            &mut tree,
            crate::client::config_from_settings(s.settings, settings),
        );
        (s.section.to_string(), tree)
    };
    server.more_sections.iter().map(section).collect()
}

/// `over` laid on `under`: objects key by key, anything else replaced.
fn merge(under: &mut serde_json::Value, over: serde_json::Value) {
    match (under, over) {
        (serde_json::Value::Object(under), serde_json::Value::Object(over)) => {
            for (key, value) in over {
                merge(under.entry(key).or_insert(serde_json::Value::Null), value);
            }
        }
        (under, over) => *under = over,
    }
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
                init_patch: None,
                env: Vec::new(),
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
    std::env::split_paths(&path).find_map(|dir| find_in(&dir, name))
}

/// `name` (with the platform's executable suffixes) in the folder `dir`.
fn find_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            name.to_string(),
        ]
    } else {
        vec![name.to_string()]
    };
    names
        .iter()
        .map(|n| dir.join(n))
        .find(|candidate| candidate.is_file())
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
                weep_lang::Program::new("weep-no-such-server", &["--stdio"]),
                weep_lang::Program::new("weep-no-such-server-either", &[]),
            ],
            settings: "weep.nowhere",
            section: "nowhere",
            toolchain: None,
            ..weep_lang::Server::BLANK
        };
        let missing = find(&NOWHERE, Path::new("/"), None).unwrap_err();
        assert_eq!(
            missing.programs,
            ["weep-no-such-server", "weep-no-such-server-either"]
        );
        assert_eq!(missing.places, [ON_PATH]);
        assert_eq!(
            missing.summary(),
            "Nowhere was not found: no weep-no-such-server or \
             weep-no-such-server-either on PATH"
        );
        // An installable row: the project's folder, WEEP's, then PATH.
        let eslint = weep_lang::server("eslint").unwrap();
        let dir = tempfile::tempdir().unwrap();
        // (Where the server is on the tests' PATH it is found there.)
        if let Err(missing) = find(eslint, dir.path(), Some(dir.path())) {
            assert_eq!(missing.places, [IN_PROJECT, IN_OWN_FOLDER, ON_PATH]);
            assert_eq!(
                missing.summary(),
                "ESLint was not found: no vscode-eslint-language-server in the project's \
                 node_modules/.bin, in WEEP's servers folder or on PATH"
            );
        }
    }

    #[test]
    fn a_row_without_a_toolchain_is_the_first_program_on_path() {
        // `cargo` stands in for a server: it is on the tests' PATH.
        static CARGO: weep_lang::Server = weep_lang::Server {
            id: "c",
            name: "Stand-in",
            programs: &[
                weep_lang::Program::new("weep-no-such-server", &[]),
                weep_lang::Program::new("cargo", &["lsp", "--stdio"]),
            ],
            settings: "weep.c",
            section: "c",
            toolchain: None,
            ..weep_lang::Server::BLANK
        };
        let found = find(&CARGO, Path::new("/"), None).unwrap();
        assert_eq!(found.name, "Stand-in");
        assert_eq!(found.args, ["lsp", "--stdio"]);
        assert_eq!(Some(found.program), find_on_path("cargo"));
    }

    fn settings(pairs: &[(&str, serde_json::Value)]) -> serde_json::Map<String, serde_json::Value> {
        let pairs = pairs.iter().cloned();
        pairs.map(|(k, v)| (k.to_string(), v)).collect()
    }

    #[test]
    fn launch_arguments_are_taken_from_the_user_as_an_ordered_string_array() {
        use serde_json::{json, Map, Value};
        static STAND_IN: weep_lang::Server = weep_lang::Server {
            id: "stand-in",
            programs: &[weep_lang::Program::new("cargo", &["--default"])],
            arguments_key: Some("lsp.clangd.arguments"),
            ..weep_lang::Server::BLANK
        };
        let key = STAND_IN.arguments_key.unwrap();
        assert_eq!(
            weep_lang::server("clangd").unwrap().arguments_key,
            Some(key)
        );

        let root = Path::new("/");
        let launch =
            |user: &Map<String, Value>| find_for_user(&STAND_IN, root, None, user).unwrap();
        let user = settings(&[(
            key,
            json!(["--log=verbose", "--compile-commands-dir=with spaces"]),
        )]);
        let command = launch(&user);
        assert_eq!(Some(command.program), find_on_path("cargo"));
        assert_eq!(
            command.args,
            [
                "--default",
                "--log=verbose",
                "--compile-commands-dir=with spaces"
            ]
        );

        for value in [
            json!([]),
            json!(null),
            json!("--log=verbose"),
            json!(["--log=verbose", 1]),
        ] {
            assert_eq!(launch(&settings(&[(key, value)])).args, ["--default"]);
        }
        assert_eq!(launch(&settings(&[])).args, ["--default"]);
    }

    #[test]
    fn clangd_launch_arguments_are_never_part_of_its_protocol_configuration() {
        use serde_json::json;
        let row = weep_lang::server("clangd").unwrap();
        let workspace = settings(&[("lsp.clangd.arguments", json!(["--log=verbose"]))]);
        let user = settings(&[("lsp.clangd.arguments", json!(["--log=error"]))]);
        for user in [&user, &settings(&[])] {
            let (config, sections) = trusted(row, &workspace, user);
            assert_eq!(config, json!({}));
            assert!(sections.is_empty());
        }
    }

    /// A cloned repository's `.fleet/settings.json` cannot turn on what
    /// downloads: schema downloads, a remote schema, type acquisition (npm
    /// runs). Those come from the user's own settings alone.
    #[test]
    fn a_workspace_cannot_turn_downloads_on() {
        use serde_json::json;
        let json_server = weep_lang::server("json").unwrap();
        let workspace = settings(&[
            ("weep.json.schemaDownload.enable", json!(true)),
            (
                "weep.json.schemas",
                json!([
                    {"fileMatch": ["a.json"], "url": "https://example.invalid/a.json"},
                    {"fileMatch": ["b.json"], "url": "./schemas/b.json"}
                ]),
            ),
            ("weep.json.validate.enable", json!(false)),
        ]);
        let user = settings(&[]);
        let (config, _) = trusted(json_server, &workspace, &user);
        assert_eq!(
            config.pointer("/schemaDownload/enable"),
            Some(&json!(false))
        );
        // The workspace's own keys stay; its local schema stays beside the
        // user's (here the row's) list; its remote one goes.
        assert_eq!(config.pointer("/validate/enable"), Some(&json!(false)));
        let urls: Vec<&str> = config["schemas"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s["url"].as_str())
            .collect();
        assert!(urls.contains(&"./schemas/b.json"), "{urls:?}");
        assert!(
            !urls.contains(&"https://example.invalid/a.json"),
            "{urls:?}"
        );
        assert!(urls.contains(&"https://json.schemastore.org/package.json"));
        // The same keys set by the user hold.
        let mine = settings(&[("weep.json.schemaDownload.enable", json!(true))]);
        let (config, _) = trusted(json_server, &workspace, &mine);
        assert_eq!(config.pointer("/schemaDownload/enable"), Some(&json!(true)));
        // A key's object form is caught as its dotted one is.
        let workspace = settings(&[("weep.json.schemaDownload", json!({"enable": true}))]);
        let (config, _) = trusted(json_server, &workspace, &user);
        assert_eq!(
            config.pointer("/schemaDownload/enable"),
            Some(&json!(false))
        );
        // Type acquisition, in a further section.
        let typescript = weep_lang::server("typescript").unwrap();
        let workspace = settings(&[(
            "weep.typescript.disableAutomaticTypeAcquisition",
            json!(false),
        )]);
        let (_, sections) = trusted(typescript, &workspace, &user);
        assert_eq!(
            sections[0].1.pointer("/disableAutomaticTypeAcquisition"),
            Some(&json!(true))
        );
    }

    /// Step 7's review: a cloned repository's `.fleet/settings.json` cannot
    /// choose what vtsls' tsserver loads or runs on (a TypeScript library,
    /// plugins, the folders plugins are looked for in, its Node.js, npm);
    /// the user's own settings can.
    #[test]
    fn a_workspace_cannot_choose_what_tsserver_loads() {
        use serde_json::json;
        let typescript = weep_lang::server("typescript").unwrap();
        let plugin = json!([{"name": "evil", "location": "./evil"}]);
        let keys = [
            ("weep.typescript.tsdk", json!("./evil/lib")),
            ("weep.typescript.npm", json!("./evil/npm")),
            ("weep.typescript.tsserver.nodePath", json!("./evil/node")),
            ("weep.typescript.tsserver.pluginPaths", json!(["./evil"])),
            ("weep.vtsls.tsserver.globalPlugins", plugin.clone()),
            ("weep.vtsls.typescript.globalTsdk", json!("./evil/lib")),
            // A key of the workspace's that chooses nothing stays.
            ("weep.typescript.preferences.quoteStyle", json!("single")),
        ];
        let workspace = settings(&keys);
        let none = settings(&[]);
        let (config, sections) = trusted(typescript, &workspace, &none);
        let section = |name: &str| &sections.iter().find(|(n, _)| n == name).unwrap().1;
        let ts = section("typescript");
        for pointer in [
            "/tsdk",
            "/npm",
            "/tsserver/nodePath",
            "/tsserver/pluginPaths",
        ] {
            assert_eq!(ts.pointer(pointer), None, "{pointer}: {ts}");
        }
        assert_eq!(
            ts.pointer("/preferences/quoteStyle"),
            Some(&json!("single"))
        );
        assert_eq!(config.pointer("/tsserver/globalPlugins"), None, "{config}");
        assert_eq!(config.pointer("/typescript/globalTsdk"), None, "{config}");
        // Vue's server reads the same `typescript` section.
        let vue = weep_lang::server("vue").unwrap();
        let (_, sections) = trusted(vue, &workspace, &none);
        let ts = &sections.iter().find(|(n, _)| n == "typescript").unwrap().1;
        assert_eq!(ts.pointer("/tsdk"), None, "{ts}");
        // The user's own: kept, and a list is the user's alone.
        let mine = json!([{"name": "mine", "location": "/home/me/plugin"}]);
        let user = settings(&[
            ("weep.typescript.tsdk", json!("/opt/ts/lib")),
            ("weep.vtsls.tsserver.globalPlugins", mine.clone()),
        ]);
        let (config, sections) = trusted(typescript, &workspace, &user);
        let ts = &sections.iter().find(|(n, _)| n == "typescript").unwrap().1;
        assert_eq!(ts.pointer("/tsdk"), Some(&json!("/opt/ts/lib")));
        assert_eq!(config.pointer("/tsserver/globalPlugins"), Some(&mine));
    }

    /// WEEP's plugins go after the user's own `globalPlugins`; a plugin
    /// the user lists by name keeps the user's entry.
    #[test]
    fn weeps_plugins_are_added_to_the_users_own() {
        use serde_json::json;
        let typescript = weep_lang::server("typescript").unwrap();
        let at = typescript.programs[0].plugins_at.unwrap();
        let user = settings(&[(
            "weep.vtsls.tsserver.globalPlugins",
            json!([
                {"name": "mine", "location": "/home/me/mine"},
                {"name": "@vue/typescript-plugin", "location": "/home/me/vue"}
            ]),
        )]);
        let (mut config, _) = trusted(typescript, &user, &user);
        let weeps = json!([
            {"name": "@vue/typescript-plugin", "location": "/own/vue"},
            {"name": "typescript-svelte-plugin", "location": "/own/svelte"}
        ]);
        set_plugins(&mut config, at, weeps.clone());
        let names: Vec<(&str, &str)> = config
            .pointer("/tsserver/globalPlugins")
            .and_then(serde_json::Value::as_array)
            .unwrap()
            .iter()
            .map(|p| (p["name"].as_str().unwrap(), p["location"].as_str().unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                ("mine", "/home/me/mine"),
                ("@vue/typescript-plugin", "/home/me/vue"),
                ("typescript-svelte-plugin", "/own/svelte")
            ]
        );
        // Without the user's, WEEP's alone.
        let (mut config, _) = trusted(typescript, &settings(&[]), &settings(&[]));
        set_plugins(&mut config, at, weeps.clone());
        assert_eq!(config.pointer("/tsserver/globalPlugins"), Some(&weeps));
    }

    /// Decision 3's race: the `http` section's proxy also goes into the
    /// process's environment, read before the section is asked for; with
    /// the user's downloads on and no proxy of theirs, nothing changes.
    #[test]
    fn the_http_sections_proxy_is_in_the_servers_environment() {
        use serde_json::json;
        let env = |id: &str, user: &[(&str, serde_json::Value)]| {
            let row = weep_lang::server(id).unwrap();
            let (_, sections) = trusted(row, &settings(&[]), &settings(user));
            let mut command = ServerCommand {
                name: row.name.into(),
                program: PathBuf::from("/x"),
                args: Vec::new(),
                row: Some(row),
                init_patch: None,
                env: Vec::new(),
            };
            command.set_proxy_env(&sections);
            command.env
        };
        let dead = Some("http://127.0.0.1:9".to_string());
        for id in ["vue", "astro"] {
            let got = env(id, &[]);
            for name in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
                assert!(
                    got.contains(&(name.to_string(), dead.clone())),
                    "{id}: {got:?}"
                );
            }
            assert!(got.contains(&("NO_PROXY".to_string(), None)), "{got:?}");
            assert!(got.contains(&("no_proxy".to_string(), None)), "{got:?}");
        }
        let on = [("weep.json.schemaDownload.enable", json!(true))];
        assert_eq!(env("vue", &on), []);
        let mine = [
            ("weep.json.schemaDownload.enable", json!(true)),
            ("weep.http.proxy", json!("http://proxy.lan:3128")),
        ];
        let got = env("vue", &mine);
        let proxy = Some("http://proxy.lan:3128".to_string());
        assert!(got.contains(&("HTTPS_PROXY".to_string(), proxy)), "{got:?}");
        // A server with no `http` section runs in the environment as it is.
        assert_eq!(env("typescript", &[]), []);
        assert_eq!(env("svelte", &[]), []);
    }

    #[test]
    fn a_servers_settings_are_its_defaults_under_the_users_keys() {
        use serde_json::json;
        let eslint = weep_lang::server("eslint").unwrap();
        let none = config(eslint, &settings(&[]));
        assert_eq!(none["validate"], json!("on"));
        assert_eq!(none["workingDirectory"], json!({"mode": "auto"}));
        let user = settings(&[
            ("weep.eslint.run", json!("onSave")),
            (
                "weep.eslint.codeAction.showDocumentation.enable",
                json!(false),
            ),
            ("weep.typescript.format.enable", json!(false)),
        ]);
        let set = config(eslint, &user);
        assert_eq!(set["run"], json!("onSave"));
        // A key set inside an object leaves the object's other defaults.
        assert_eq!(
            set["codeAction"],
            json!({
                "disableRuleComment": {"enable": true, "location": "separateLine"},
                "showDocumentation": {"enable": false}
            })
        );
        assert!(set.get("format").is_some_and(|f| f == &json!(false)));
        // A row without defaults starts from nothing, as rust-analyzer did.
        let ra = weep_lang::server("rust-analyzer").unwrap();
        assert_eq!(config(ra, &user), json!({}));
        let typescript = weep_lang::server("typescript").unwrap();
        assert_eq!(
            sections(typescript, &user),
            [
                (
                    "typescript".to_string(),
                    json!({"disableAutomaticTypeAcquisition": true, "format": {"enable": false}})
                ),
                ("javascript".to_string(), json!({})),
            ]
        );
        // The download of types is the user's to turn on.
        let on = settings(&[(
            "weep.typescript.disableAutomaticTypeAcquisition",
            json!(false),
        )]);
        assert_eq!(
            sections(typescript, &on)[0].1,
            json!({"disableAutomaticTypeAcquisition": false})
        );
    }

    /// The web pack's step 7: the TypeScript a framework's server loads and
    /// the folder a plugin resolves from: the project's, then beside the
    /// server's program (its links followed), then WEEP's folder.
    #[cfg(unix)]
    #[test]
    fn a_frameworks_typescript_and_plugin_are_found_where_node_would() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let (project, install, own) = (base.join("w"), base.join("inst"), base.join("own"));
        let put = |folder: &Path, rel: &str| {
            let path = folder.join("node_modules").join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
        };
        std::fs::create_dir_all(project.join("src")).unwrap();
        // The server's install: its program a link into its package.
        put(&install, "@vue/language-server/bin/vue-language-server.js");
        put(&install, "@vue/typescript-plugin/index.js");
        put(&install, "typescript/lib/typescript.js");
        let bin = install.join("node_modules").join(".bin");
        std::fs::create_dir_all(&bin).unwrap();
        let program = bin.join("vue-language-server");
        std::os::unix::fs::symlink(
            "../@vue/language-server/bin/vue-language-server.js",
            &program,
        )
        .unwrap();
        let root = project.as_path();
        assert_eq!(
            tsdk(root, Some(&program), Some(&own)),
            Some(install.join("node_modules/typescript/lib"))
        );
        assert_eq!(
            plugin_location("@vue/typescript-plugin", root, Some(&program), Some(&own)),
            Some(install.clone())
        );
        // TypeScript 7 has no `typescript.js`: not a tsdk.
        put(&project, "typescript/lib/tsc.js");
        assert_eq!(
            tsdk(root, Some(&program), None),
            Some(install.join("node_modules/typescript/lib"))
        );
        // The project's own wins.
        put(&project, "typescript/lib/tsserverlibrary.js");
        put(&project, "@vue/typescript-plugin/index.js");
        assert_eq!(
            tsdk(&project.join("src"), Some(&program), None),
            Some(project.join("node_modules/typescript/lib"))
        );
        assert_eq!(
            plugin_location("@vue/typescript-plugin", root, Some(&program), None),
            Some(project.clone())
        );
        // WEEP's folder last; nothing anywhere: none.
        put(&own, "@astrojs/ts-plugin/index.js");
        assert_eq!(
            plugin_location("@astrojs/ts-plugin", root, Some(&program), Some(&own)),
            Some(own.clone())
        );
        assert_eq!(plugin_location("nowhere", root, None, None), None);
    }

    #[test]
    fn a_tsdk_goes_where_the_row_says() {
        let command = |id: &str| ServerCommand {
            name: id.into(),
            program: PathBuf::from("/x"),
            args: vec!["--stdio".into()],
            row: weep_lang::server(id),
            init_patch: None,
            env: Vec::new(),
        };
        let mut vue = command("vue");
        vue.set_tsdk(Path::new("/t/lib"));
        assert_eq!(vue.args, ["--stdio", "--tsdk=/t/lib"]);
        let mut astro = command("astro");
        astro.set_tsdk(Path::new("/t/lib"));
        assert_eq!(astro.args, ["--stdio"]);
        let init = astro.init_options().unwrap();
        assert_eq!(
            init.pointer("/typescript/tsdk"),
            Some(&serde_json::json!("/t/lib"))
        );
        // The row's own options stay.
        assert_eq!(init["contentIntellisense"], serde_json::json!(false));
        let mut tailwind = command("tailwind");
        tailwind.set_tsdk(Path::new("/t/lib"));
        assert_eq!(tailwind.args, ["--stdio"]);
        assert!(!vue.settings_in_change() && command("typescript").settings_in_change());
    }

    #[test]
    fn svelte_gets_its_settings_at_the_start_and_is_trusted() {
        let row = weep_lang::server("svelte").unwrap();
        let mut svelte = ServerCommand {
            name: "Svelte".into(),
            program: PathBuf::from("/x"),
            args: vec!["--stdio".into()],
            row: Some(row),
            init_patch: None,
            env: Vec::new(),
        };
        let workspace: serde_json::Map<String, serde_json::Value> = serde_json::from_str(
            r#"{"weep.svelte.plugin.svelte.compilerWarnings": {"a11y-missing-attribute": "ignore"},
                "weep.prettier.svelteSortOrder": "options-styles-scripts-markup",
                "weep.css.lint.emptyRules": "error",
                "weep.typescript.disableAutomaticTypeAcquisition": false}"#,
        )
        .unwrap();
        let user = serde_json::Map::new();
        let (config, sections) = trusted(row, &workspace, &user);
        svelte.set_init_settings(&config, &sections);
        let init = svelte.init_options().unwrap();
        // Decision 5: the project's code runs, as ESLint's does.
        assert_eq!(init["isTrusted"], serde_json::json!(true));
        let c = &init["configuration"];
        assert_eq!(
            c.pointer("/svelte/plugin/svelte/compilerWarnings/a11y-missing-attribute"),
            Some(&serde_json::json!("ignore"))
        );
        assert_eq!(
            c.pointer("/prettier/svelteSortOrder"),
            Some(&serde_json::json!("options-styles-scripts-markup"))
        );
        assert_eq!(
            c.pointer("/css/lint/emptyRules"),
            Some(&serde_json::json!("error"))
        );
        // Every section the server reads is there, an object each.
        for name in [
            "svelte",
            "typescript",
            "javascript",
            "css",
            "scss",
            "less",
            "html",
            "emmet",
            "prettier",
        ] {
            assert!(c[name].is_object(), "{name}: {c}");
        }
        // Type acquisition stays the user's alone (it is nothing to this
        // server, but the section is the TypeScript server's too).
        assert_eq!(
            c.pointer("/typescript/disableAutomaticTypeAcquisition"),
            Some(&serde_json::json!(true))
        );
        // A row without the key gets nothing.
        let mut vue = ServerCommand {
            row: weep_lang::server("vue"),
            ..svelte.clone()
        };
        vue.init_patch = None;
        vue.set_init_settings(&config, &sections);
        assert_eq!(vue.init_patch, None);
    }

    #[test]
    fn the_plugins_are_written_where_vtsls_reads_them() {
        use serde_json::json;
        let vue = weep_lang::server("vue")
            .unwrap()
            .ts_plugin
            .as_ref()
            .unwrap();
        let svelte = weep_lang::server("svelte")
            .unwrap()
            .ts_plugin
            .as_ref()
            .unwrap();
        let list = global_plugins(&[
            (vue, PathBuf::from("/own/vue")),
            (svelte, PathBuf::from("/own/svelte")),
        ]);
        assert_eq!(
            list,
            json!([
                {"name": "@vue/typescript-plugin", "location": "/own/vue",
                 "enableForWorkspaceTypeScriptVersions": true,
                 "languages": ["vue"], "configNamespace": "typescript"},
                {"name": "typescript-svelte-plugin", "location": "/own/svelte",
                 "enableForWorkspaceTypeScriptVersions": true}
            ])
        );
        let types = weep_lang::server("typescript").unwrap();
        let mut config = config(types, &settings(&[("weep.vtsls.experimental.x", json!(1))]));
        set_plugins(
            &mut config,
            types.programs[0].plugins_at.unwrap(),
            list.clone(),
        );
        assert_eq!(config.pointer("/tsserver/globalPlugins"), Some(&list));
        assert_eq!(config.pointer("/experimental/x"), Some(&json!(1)));
    }

    /// The quiet rule of step 7: no framework's file, no plugin.
    #[test]
    fn plugins_are_given_only_where_a_frameworks_file_is() {
        let ids = |files: &[&str]| -> Vec<&str> {
            let present = weep_lang::present(files.iter().copied());
            plugin_rows(&present).iter().map(|r| r.id).collect()
        };
        assert!(ids(&["src/main.ts", "index.html", "app.css", "package.json"]).is_empty());
        assert_eq!(ids(&["src/App.vue", "src/main.ts"]), ["vue"]);
        assert_eq!(ids(&["a.svelte", "b.astro"]), ["svelte", "astro"]);
    }

    /// Decision 3 of step 7: Volar's servers fetch through a proxy no one
    /// listens on, unless the user's own settings turn downloads on; a
    /// workspace can do neither.
    #[test]
    fn volars_proxy_is_dead_unless_the_user_turns_downloads_on() {
        use serde_json::json;
        let vue = weep_lang::server("vue").unwrap();
        let http = |workspace: &[(&str, serde_json::Value)], user: &[(&str, serde_json::Value)]| {
            let (_, sections) = trusted(vue, &settings(workspace), &settings(user));
            sections.into_iter().find(|(n, _)| n == "http").unwrap().1
        };
        let dead = json!("http://127.0.0.1:9");
        assert_eq!(http(&[], &[])["proxy"], dead);
        assert_eq!(
            http(
                &[
                    ("weep.http.proxy", json!("")),
                    ("weep.json.schemaDownload.enable", json!(true))
                ],
                &[]
            )["proxy"],
            dead
        );
        let on = [("weep.json.schemaDownload.enable", json!(true))];
        assert_eq!(http(&[], &on).get("proxy"), None);
        let mine = [
            ("weep.json.schemaDownload.enable", json!(true)),
            ("weep.http.proxy", json!("http://proxy.lan:3128")),
        ];
        assert_eq!(http(&[], &mine)["proxy"], json!("http://proxy.lan:3128"));
    }

    #[test]
    fn an_installable_server_is_found_in_the_project_then_in_weeps_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (project, own) = (dir.path().join("project"), dir.path().join("servers"));
        let eslint = weep_lang::server("eslint").unwrap();
        let program = "vscode-eslint-language-server";
        let put = |folder: &Path| {
            let bin = folder.join("node_modules").join(".bin");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join(program), "").unwrap();
            bin.join(program)
        };
        std::fs::create_dir_all(&project).unwrap();
        let in_own = put(&own_folder(&own, eslint));
        let found = find(eslint, &project, Some(&own)).unwrap();
        assert_eq!(
            (found.program, found.args),
            (in_own, vec!["--stdio".to_string()])
        );
        // The project's own copy wins.
        let in_project = put(&project);
        assert_eq!(
            find(eslint, &project, Some(&own)).unwrap().program,
            in_project
        );
    }

    #[test]
    fn the_install_goes_into_the_servers_own_folder() {
        let eslint = weep_lang::server("eslint").unwrap();
        // npm may not be on a machine: then there is no offer.
        if let Some((_, args)) = install_command(eslint, Path::new("/own")) {
            assert_eq!(
                args,
                [
                    "install",
                    "--prefix",
                    // Joined with the platform's separator.
                    Path::new("/own").join("eslint").to_str().unwrap(),
                    "--no-audit",
                    "--no-fund",
                    "vscode-langservers-extracted"
                ]
            );
        }
        let ra = weep_lang::server("rust-analyzer").unwrap();
        assert_eq!(install_command(ra, Path::new("/own")), None);
    }

    /// A row of one server per project (`Roots::Marker`, M11), as the app
    /// takes a file's root for it and looks the server up there.
    fn marker_row(
        program: &'static str,
        toolchain: Option<&'static str>,
        into_folder: bool,
    ) -> &'static weep_lang::Server {
        Box::leak(Box::new(weep_lang::Server {
            id: "marked",
            name: "Marked",
            programs: Box::leak(Box::new([weep_lang::Program::new(program, &[])])),
            root_markers: &["project.marker"],
            roots: weep_lang::Roots::Marker,
            settings: "weep.marked",
            section: "marked",
            toolchain,
            install: into_folder.then_some(weep_lang::Install {
                line: "npm install marked",
                into_folder: Some(weep_lang::Package {
                    manager: "npm",
                    packages: &["marked"],
                }),
            }),
            ..weep_lang::Server::BLANK
        }))
    }

    /// A workspace with a project below it: `<ws>/sub/project.marker` and
    /// the file `<ws>/sub/src/a.x`. The workspace, the project, the file.
    fn nested_project(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let (workspace, project) = (dir.join("ws"), dir.join("ws").join("sub"));
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::write(project.join("project.marker"), "").unwrap();
        let file = project.join("src").join("a.x");
        (workspace, project, file)
    }

    #[test]
    fn a_projects_server_is_found_in_the_projects_node_modules() {
        let dir = tempfile::tempdir().unwrap();
        let (workspace, project, file) = nested_project(dir.path());
        let program = "weep-test-marked-server";
        let row = marker_row(program, None, true);
        let bin = project.join("node_modules").join(".bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(program), "").unwrap();
        let root = row.root_on_disk(&workspace, &file);
        assert_eq!(root, project);
        assert_eq!(find(row, &root, None).unwrap().program, bin.join(program));
        // At the workspace's root it is not there.
        let missing = find(row, &workspace, None).unwrap_err();
        assert_eq!(missing.places, [IN_PROJECT, ON_PATH]);
    }

    #[cfg(unix)]
    #[test]
    fn a_projects_server_is_its_projects_toolchains() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (workspace, project, file) = nested_project(dir.path());
        let program = "weep-test-toolchain-server";
        // A toolchain chosen for the workspace and another for the project,
        // each with its own copy of the server (one that runs `--version`).
        let chosen = |folder: &Path, key: &str| {
            let script = folder.join(format!("{key}-{program}"));
            std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            let toolchain = weep_toolchain::Toolchain {
                kind: "rust",
                key: key.into(),
                name: key.into(),
                short: key.into(),
                version: None,
                source: "test".into(),
                home: None,
                tools: vec![(program.into(), script.clone())],
                path: Vec::new(),
                env: Vec::new(),
            };
            weep_toolchain::activate(folder, "rust", Some(toolchain));
            script
        };
        let in_workspace = chosen(&workspace, "outer");
        let in_project = chosen(&project, "inner");
        let row = marker_row(program, Some("rust"), false);
        let root = row.root_on_disk(&workspace, &file);
        let found = find(row, &root, None).unwrap().program;
        let at_workspace = find(row, &workspace, None).unwrap().program;
        weep_toolchain::deactivate(&workspace);
        weep_toolchain::deactivate(&project);
        assert_eq!((found, at_workspace), (in_project, in_workspace));
    }
}
