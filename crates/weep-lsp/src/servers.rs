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

    /// Else, the row's own `initializationOptions`.
    pub fn init_options(&self) -> Option<serde_json::Value> {
        serde_json::from_str(self.row?.init_options).ok()
    }

    /// Whether the settings are pushed to the server, not asked for (the
    /// web pack: the JSON server's row).
    pub fn push_settings(&self) -> bool {
        self.row.is_some_and(|r| r.push_settings)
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
    let user = crate::client::config_from_settings(server.settings, settings);
    merge(&mut config, user);
    config
}

/// Settings that make a server download something, which a workspace's
/// own `.fleet/settings.json` (a cloned repository's) may not turn on:
/// each a settings prefix (a server's or a section's) and the pointer in
/// the tree it makes. Their values are the user's own settings' (rule 4 of
/// admission), as `weep.npm.registryLookups` and
/// `weep.cargo.registryLookups` are read; in a list, the workspace's
/// entries that name no `http:` or `https:` address are kept beside the
/// user's (a local schema).
pub const USER_ONLY: &[(&str, &str)] = &[
    ("weep.json", "/schemaDownload/enable"),
    ("weep.json", "/schemas"),
    // Type acquisition runs npm.
    ("weep.typescript", "/disableAutomaticTypeAcquisition"),
];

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
    for (_, pointer) in USER_ONLY.iter().filter(|(p, _)| *p == prefix) {
        let theirs = tree.pointer(pointer).cloned();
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
            needs_marker: false,
            push_settings: false,
            optional: false,
            settings: "weep.nowhere",
            section: "nowhere",
            more_sections: &[],
            defaults: "",
            init_from_settings: false,
            init_options: "",
            toolchain: None,
            rust_analyzer: false,
            install: None,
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
            needs_marker: false,
            push_settings: false,
            optional: false,
            settings: "weep.c",
            section: "c",
            more_sections: &[],
            defaults: "",
            init_from_settings: false,
            init_options: "",
            toolchain: None,
            rust_analyzer: false,
            install: None,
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
            programs: Box::leak(Box::new([weep_lang::Program {
                name: program,
                args: &[],
            }])),
            root_markers: &["project.marker"],
            roots: weep_lang::Roots::Marker,
            needs_marker: false,
            push_settings: false,
            optional: false,
            settings: "weep.marked",
            section: "marked",
            more_sections: &[],
            defaults: "",
            init_from_settings: false,
            init_options: "",
            toolchain,
            rust_analyzer: false,
            install: into_folder.then_some(weep_lang::Install {
                line: "npm install marked",
                into_folder: Some(weep_lang::Package {
                    manager: "npm",
                    packages: &["marked"],
                }),
            }),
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
