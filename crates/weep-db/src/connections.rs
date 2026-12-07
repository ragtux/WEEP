//! The connection files. A workspace has two: `.fleet/weep.connections.json`,
//! meant for version control, and `.fleet/weep.connections.local.json`, the
//! user's own part of each connection (the user name, how the password is
//! kept, the schemas chosen, what the server said it is). WEEP's config
//! folder holds the same pair for connections of no workspace. Fleet has no
//! such file; the split is DataGrip's (`dataSources.xml` and its `.local`
//! twin), the format WEEP's own.
//!
//! No password is in either file. One found in a hand-written file is
//! reported ([`SharedFile::leaks`]) and left out of whatever WEEP writes.
//!
//! Only what differs from the default is written, a file database inside the
//! workspace by its relative path, and every key WEEP does not know is kept.

use crate::secrets::SavePassword;
use crate::url;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher};
use std::path::{Component, Path, PathBuf};

/// The shared file's path in a workspace.
pub const SHARED: &str = ".fleet/weep.connections.json";
/// Its per-user twin.
pub const LOCAL: &str = ".fleet/weep.connections.local.json";
/// The same pair in WEEP's config folder.
pub const USER_SHARED: &str = "connections.json";
pub const USER_LOCAL: &str = "connections.local.json";

/// The text of a file database kept in memory, in `file` and in a URL.
pub const MEMORY: &str = ":memory:";

/// Which database a connection is to, by DataGrip's driver ids so its data
/// sources can be imported by name. WEEP has drivers for the first three; any
/// other id is kept as written and cannot connect.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Driver {
    #[default]
    Sqlite,
    Postgresql,
    Duckdb,
    Other(String),
}

impl Driver {
    /// The drivers WEEP has, in the order a list offers them.
    pub const ALL: [Driver; 3] = [Driver::Sqlite, Driver::Postgresql, Driver::Duckdb];

    pub fn id(&self) -> &str {
        match self {
            Driver::Sqlite => "sqlite",
            Driver::Postgresql => "postgresql",
            Driver::Duckdb => "duckdb",
            Driver::Other(id) => id,
        }
    }

    /// The database's own spelling of its name.
    pub fn name(&self) -> &str {
        match self {
            Driver::Sqlite => "SQLite",
            Driver::Postgresql => "PostgreSQL",
            Driver::Duckdb => "DuckDB",
            Driver::Other(id) => id,
        }
    }

    pub fn is_supported(&self) -> bool {
        !matches!(self, Driver::Other(_))
    }

    /// A database that is a file (or memory), opened in WEEP's own process.
    pub fn is_file(&self) -> bool {
        matches!(self, Driver::Sqlite | Driver::Duckdb)
    }

    /// The port a server listens on when none is given.
    pub fn default_port(&self) -> Option<u16> {
        matches!(self, Driver::Postgresql).then_some(5432)
    }

    /// The driver a URL's scheme names.
    pub fn of_scheme(scheme: &str) -> Option<Driver> {
        match scheme {
            "sqlite" => Some(Driver::Sqlite),
            "postgresql" | "postgres" => Some(Driver::Postgresql),
            "duckdb" => Some(Driver::Duckdb),
            _ => None,
        }
    }
}

impl From<String> for Driver {
    fn from(id: String) -> Driver {
        match id.as_str() {
            "sqlite" => Driver::Sqlite,
            "postgresql" => Driver::Postgresql,
            "duckdb" => Driver::Duckdb,
            _ => Driver::Other(id),
        }
    }
}

impl From<Driver> for String {
    fn from(driver: Driver) -> String {
        driver.id().to_string()
    }
}

/// `options.transactions`: whether each statement commits by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transactions {
    #[default]
    Auto,
    Manual,
}

/// `options.isolation`: the level asked of the server, or its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Isolation {
    #[default]
    Default,
    ReadUncommitted,
    ReadCommitted,
    RepeatableRead,
    Serializable,
}

/// `options.switchSchema`: whether a console's chosen schema is set on the
/// session (`SET search_path`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SwitchSchema {
    Auto,
    Manual,
    Disabled,
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// A connection's `options`. The defaults are the ones DataGrip showed for a
/// new data source (`live.md`, "Options").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    /// Nothing is written through this connection.
    #[serde(default, skip_serializing_if = "is_default")]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub transactions: Transactions,
    #[serde(default, skip_serializing_if = "is_default")]
    pub isolation: Isolation,
    /// Unset, it is the driver's: see [`Connection::switch_schema`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_schema: Option<SwitchSchema>,
    /// The session's time zone; unset, the server's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// A keep-alive query every so many seconds; unset, none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_alive_seconds: Option<u32>,
    /// Disconnect after so many idle seconds; unset, never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_disconnect_seconds: Option<u32>,
    /// SQL run on every new session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_script: Option<String>,
    /// The schema is read again after a statement that changes it.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub auto_sync: bool,
    /// Every other key, kept for a rewrite.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            read_only: false,
            transactions: Transactions::Auto,
            isolation: Isolation::Default,
            switch_schema: None,
            time_zone: None,
            keep_alive_seconds: None,
            auto_disconnect_seconds: None,
            startup_script: None,
            auto_sync: true,
            rest: Map::new(),
        }
    }
}

/// `ssl.mode`, in libpq's words: encrypt; also check the certificate's
/// authority; also check the host's name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SslMode {
    #[default]
    Require,
    VerifyCa,
    VerifyFull,
}

/// `ssl`: present, the connection is encrypted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ssl {
    #[serde(default, skip_serializing_if = "is_default")]
    pub mode: SslMode,
    /// The authority's certificate file; unset, the system's roots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca: Option<String>,
    /// The client's certificate and key files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// `ssh`: present, the server is reached through a tunnel from this host.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ssh {
    #[serde(default)]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// The tunnel's local port; unset, any free one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_port: Option<u16>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// One connection in the shared file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    /// What the per-user file and the keyring know the connection by, so a
    /// rename keeps both. WEEP gives a new connection one; a hand-written
    /// connection may leave it out and is then known by its name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub driver: Driver,
    /// A file database's path, relative to the workspace when not absolute,
    /// or `:memory:`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    /// The whole address as a URL ([`crate::url`]); given, it stands in for
    /// the fields above. Never with a password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub options: Options,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssl: Option<Ssl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<Ssh>,
    /// The driver's own connection parameters (`application_name`), passed
    /// as they are, over a URL's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, String>,
    /// The explorer's folder, `/` between levels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Every other key, kept for a rewrite.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// A password found where none belongs.
#[derive(Clone, PartialEq, Eq)]
pub struct Leak {
    /// The connection's key.
    pub key: String,
    pub name: String,
    /// `url` or `properties`.
    pub place: &'static str,
    pub password: String,
}

impl std::fmt::Debug for Leak {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Leak({} in {})", self.name, self.place)
    }
}

/// What a connection resolves to for a driver.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A file database at this absolute path.
    File(PathBuf),
    /// A file database in memory.
    Memory,
    Server(Box<ServerTarget>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerTarget {
    pub host: String,
    pub port: u16,
    /// Unset, the server's default for the user.
    pub database: Option<String>,
    /// Unset, the operating system's user.
    pub user: Option<String>,
    /// The driver's parameters: the URL's query under `properties`.
    pub params: BTreeMap<String, String>,
    /// With its files as absolute paths.
    pub ssl: Option<Ssl>,
    pub ssh: Option<Ssh>,
}

fn is_password_key(key: &str) -> bool {
    key.eq_ignore_ascii_case("password")
}

/// A JSON value as the text the user wrote: a string without its quotes.
fn json_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

impl Connection {
    /// What the per-user file and the keyring know this connection by.
    pub fn key(&self) -> &str {
        if self.id.is_empty() {
            &self.name
        } else {
            &self.id
        }
    }

    /// DataGrip's defaults, seen live: a PostgreSQL console's schema is set
    /// by hand, a file database's follows the console.
    pub fn switch_schema(&self) -> SwitchSchema {
        self.options.switch_schema.unwrap_or(match self.driver {
            Driver::Postgresql => SwitchSchema::Manual,
            _ => SwitchSchema::Auto,
        })
    }

    /// The passwords written into this connection.
    pub fn leaks(&self) -> Vec<Leak> {
        let leak = |place, password: String| Leak {
            key: self.key().to_string(),
            name: self.name.clone(),
            place,
            password,
        };
        let mut out = Vec::new();
        if let Some((_, Some(password))) = self.url.as_deref().map(url::strip_password) {
            out.push(leak("url", password));
        }
        for (key, value) in &self.properties {
            if is_password_key(key) {
                out.push(leak("properties", value.clone()));
            }
        }
        // A key WEEP does not know, written beside `host`.
        for (key, value) in &self.rest {
            if is_password_key(key) {
                out.push(leak("`password` key", json_text(value)));
            }
        }
        out
    }

    /// The connection as WEEP writes it: without a password.
    pub fn without_passwords(&self) -> Connection {
        let mut out = self.clone();
        if let Some(text) = &self.url {
            out.url = Some(url::strip_password(text).0);
        }
        out.properties.retain(|key, _| !is_password_key(key));
        out.rest.retain(|key, _| !is_password_key(key));
        out
    }

    /// Takes the driver its URL's scheme names, for a row written without
    /// a `driver`; any other URL leaves the driver as it is.
    pub fn driver_from_url(&mut self) {
        let parts = self.url.as_deref().and_then(|text| url::parse(text).ok());
        if let Some(driver) = parts.and_then(|parts| Driver::of_scheme(&parts.scheme)) {
            self.driver = driver;
        }
    }

    /// What a driver connects to. `root` is the workspace (or WEEP's config
    /// folder), `local` the user's part of the connection.
    pub fn target(&self, root: &Path, local: Option<&Local>) -> Result<Target, String> {
        if !self.driver.is_supported() {
            return Err(format!("WEEP has no driver for `{}`", self.driver.id()));
        }
        let parts = match self.url.as_deref().map(str::trim) {
            Some(text) if !text.is_empty() => {
                let parts = url::parse(text)?;
                if Driver::of_scheme(&parts.scheme).as_ref() != Some(&self.driver) {
                    return Err(format!(
                        "the URL is `{}:`, the driver {}",
                        parts.scheme,
                        self.driver.name()
                    ));
                }
                Some(parts)
            }
            _ => None,
        };
        if self.driver.is_file() {
            let path = match (&parts, &self.file) {
                (Some(parts), _) => parts.path.trim(),
                (None, Some(file)) if !file.trim().is_empty() => file.trim(),
                _ => return Err("the connection names no file".to_string()),
            };
            if path.is_empty() || path == MEMORY {
                return Ok(Target::Memory);
            }
            return Ok(Target::File(resolve_path(root, path)));
        }
        let parts = parts.unwrap_or_default();
        let mut params = parts.params;
        for (key, value) in &self.properties {
            params.insert(key.clone(), value.clone());
        }
        let url_user = params.remove("user").or(parts.user);
        params.retain(|key, _| !is_password_key(key));
        let in_root = |file: &Option<String>| {
            file.as_deref()
                .map(|file| resolve_path(root, file).to_string_lossy().into_owned())
        };
        Ok(Target::Server(Box::new(ServerTarget {
            host: parts
                .host
                .or_else(|| self.host.clone().filter(|host| !host.trim().is_empty()))
                .unwrap_or_else(|| "localhost".to_string()),
            port: parts
                .port
                .or(self.port)
                .or(self.driver.default_port())
                .unwrap_or_default(),
            database: parts
                .database
                .or_else(|| self.database.clone().filter(|name| !name.is_empty())),
            user: local
                .and_then(|local| local.user.clone())
                .filter(|user| !user.is_empty())
                .or(url_user),
            params,
            ssl: self.ssl.as_ref().map(|ssl| Ssl {
                ca: in_root(&ssl.ca),
                cert: in_root(&ssl.cert),
                key: in_root(&ssl.key),
                ..ssl.clone()
            }),
            ssh: self.ssh.clone(),
        })))
    }

    /// The name a new connection starts with: the file's name, or
    /// `database@host`.
    pub fn default_name(&self, root: &Path) -> String {
        match self.target(root, None) {
            Ok(Target::File(path)) => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.driver.name().to_string()),
            Ok(Target::Server(server)) => match &server.database {
                Some(database) => format!("{database}@{}", server.host),
                None => server.host,
            },
            Ok(Target::Memory) | Err(_) => self.driver.name().to_string(),
        }
    }
}

/// `text` as a path: `~` is the home folder, a relative path is in `root`.
pub fn resolve_path(root: &Path, text: &str) -> PathBuf {
    let home = || {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    };
    if text == "~" {
        if let Some(home) = home() {
            return home;
        }
    }
    if let Some(rest) = text.strip_prefix("~/") {
        if let Some(home) = home() {
            return home.join(rest);
        }
    }
    let path = Path::new(text);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

/// `path` as a connection file keeps it: relative to `root` with `/` between
/// its parts when inside it, so the file means the same on another machine;
/// as it is otherwise.
pub fn store_path(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(inside)
            if inside
                .components()
                .all(|c| matches!(c, Component::Normal(_))) =>
        {
            inside
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        }
        _ => path.to_string_lossy().into_owned(),
    }
}

/// A new connection's id, in a UUID's form. Its bits are the standard
/// library's per-process hash keys (the system's randomness) over a counter:
/// unique, not secret, and no dependency.
pub fn new_id() -> String {
    let word = || {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(0);
        hasher.finish()
    };
    let (a, b) = (word(), word());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        0x8000 | (b >> 48) & 0x3fff,
        b & 0xffff_ffff_ffff
    )
}

/// The shared file: the connections and whatever else it holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SharedFile {
    #[serde(default)]
    pub connections: Vec<Connection>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

fn to_text<T: Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_default();
    text.push('\n');
    text
}

impl SharedFile {
    /// Parses the file's text; the error is serde's message. A row that is
    /// a URL and names no driver takes the driver of the URL's scheme.
    pub fn parse(text: &str) -> Result<SharedFile, String> {
        let mut file: SharedFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let rows: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let rows = rows.get("connections").and_then(Value::as_array);
        for (connection, row) in file.connections.iter_mut().zip(rows.into_iter().flatten()) {
            if row.get("driver").is_none() {
                connection.driver_from_url();
            }
        }
        Ok(file)
    }

    /// The file's text with 2-space indentation, without any password.
    pub fn to_text(&self) -> String {
        let clean = SharedFile {
            connections: self
                .connections
                .iter()
                .map(Connection::without_passwords)
                .collect(),
            rest: self.rest.clone(),
        };
        to_text(&clean)
    }

    /// Every password written into the file, for the app to offer the
    /// keyring and to say that the file held one.
    pub fn leaks(&self) -> Vec<Leak> {
        self.connections
            .iter()
            .flat_map(Connection::leaks)
            .collect()
    }

    /// What a hand-written file has wrong, one line each.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for (index, connection) in self.connections.iter().enumerate() {
            let key = connection.key();
            let shown = if connection.name.is_empty() {
                format!("connection {}", index + 1)
            } else {
                format!("`{}`", connection.name)
            };
            if key.is_empty() {
                out.push(format!("{shown} has neither a name nor an id"));
            } else if !seen.insert(key) {
                out.push(format!("{shown} is there twice (`{key}`)"));
            }
            if !connection.driver.is_supported() {
                out.push(format!(
                    "{shown}: WEEP has no driver for `{}`",
                    connection.driver.id()
                ));
            }
        }
        out
    }
}

/// `auth` in the per-user file: how the user is known to a server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Auth {
    /// A user and a password ([`crate::secrets`]).
    #[default]
    Password,
    /// Nothing sent: the server trusts the user, or the operating system's
    /// user is the database's.
    None,
    /// The password is libpq's to find in `~/.pgpass`.
    Pgpass,
}

/// What a server said it is at the last connect.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    #[serde(default)]
    pub product: String,
    #[serde(default)]
    pub version: String,
}

/// The user's own part of one connection.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Local {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub auth: Auth,
    #[serde(default, skip_serializing_if = "SavePassword::is_default")]
    pub save_password: SavePassword,
    /// The schemas the explorer shows, `database:schema` where the database
    /// has both levels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schemas: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerInfo>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// The per-user file: a connection's key to the user's part of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LocalFile {
    #[serde(default)]
    pub connections: BTreeMap<String, Local>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl LocalFile {
    pub fn parse(text: &str) -> Result<LocalFile, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// The file's text, without the connections that say nothing and
    /// without any password.
    pub fn to_text(&self) -> String {
        let mut clean = self.clone();
        for local in clean.connections.values_mut() {
            local.rest.retain(|key, _| !is_password_key(key));
        }
        clean.connections.retain(|_, local| !is_default(local));
        to_text(&clean)
    }

    /// The keys of the connections whose part has a `password` key: WEEP
    /// reads none from the file.
    pub fn leaks(&self) -> Vec<&str> {
        self.connections
            .iter()
            .filter(|(_, local)| local.rest.keys().any(|key| is_password_key(key)))
            .map(|(key, _)| key.as_str())
            .collect()
    }

    fn says_nothing(&self) -> bool {
        self.rest.is_empty() && self.connections.values().all(is_default)
    }
}

/// Where a pair of connection files is, and what their relative paths are
/// relative to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    pub shared: PathBuf,
    pub local: PathBuf,
    pub root: PathBuf,
}

impl Files {
    /// A workspace's pair, under its `.fleet`.
    pub fn workspace(root: &Path) -> Files {
        Files {
            shared: root.join(SHARED),
            local: root.join(LOCAL),
            root: root.to_path_buf(),
        }
    }

    /// The pair in WEEP's config folder, for connections of no workspace.
    pub fn user(config_dir: &Path) -> Files {
        Files {
            shared: config_dir.join(USER_SHARED),
            local: config_dir.join(USER_LOCAL),
            root: config_dir.to_path_buf(),
        }
    }
}

/// Both files of a pair, and the edits a connection list makes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connections {
    pub shared: SharedFile,
    pub local: LocalFile,
}

/// A file's text, `None` where there is no file.
pub(crate) fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Writes `text` beside `path` and renames it over, so a reader never sees
/// half a file.
pub(crate) fn write(path: &Path, text: &str) -> Result<(), String> {
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(said)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let temp = path.with_file_name(name);
    std::fs::write(&temp, text).map_err(said)?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        said(e)
    })
}

impl Connections {
    /// Reads the pair. A missing file is an empty one; a file that does not
    /// parse is an error naming it, and nothing is loaded, so WEEP never
    /// writes over a file it could not read.
    pub fn load(files: &Files) -> Result<Connections, String> {
        let named = |path: &Path, e: String| format!("{}: {e}", path.display());
        let shared = match read(&files.shared)? {
            Some(text) => SharedFile::parse(&text).map_err(|e| named(&files.shared, e))?,
            None => SharedFile::default(),
        };
        let local = match read(&files.local)? {
            Some(text) => LocalFile::parse(&text).map_err(|e| named(&files.local, e))?,
            None => LocalFile::default(),
        };
        Ok(Connections { shared, local })
    }

    /// Writes each file whose text is not the disk's. A file that would say
    /// nothing is not created.
    pub fn save(&self, files: &Files) -> Result<(), String> {
        let shared_empty = self.shared.connections.is_empty() && self.shared.rest.is_empty();
        for (path, text, empty) in [
            (&files.shared, self.shared.to_text(), shared_empty),
            (
                &files.local,
                self.local.to_text(),
                self.local.says_nothing(),
            ),
        ] {
            let on_disk = read(path)?;
            if on_disk.as_deref() == Some(text.as_str()) || (empty && on_disk.is_none()) {
                continue;
            }
            write(path, &text)?;
        }
        Ok(())
    }

    /// Writes the per-user file alone, where its text is not the disk's:
    /// what WEEP notes by itself at a connect (the server, the schemas
    /// chosen) must not write the shared file again in WEEP's own layout,
    /// a file under version control that the user wrote by hand.
    pub fn save_local(&self, files: &Files) -> Result<(), String> {
        let text = self.local.to_text();
        let on_disk = read(&files.local)?;
        if on_disk.as_deref() == Some(text.as_str())
            || (self.local.says_nothing() && on_disk.is_none())
        {
            return Ok(());
        }
        write(&files.local, &text)
    }

    pub fn get(&self, key: &str) -> Option<&Connection> {
        self.shared.connections.iter().find(|c| c.key() == key)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Connection> {
        self.shared.connections.iter_mut().find(|c| c.key() == key)
    }

    /// The user's part of a connection, if it says anything.
    pub fn local(&self, key: &str) -> Option<&Local> {
        self.local.connections.get(key)
    }

    /// Sets the user's part of a connection.
    pub fn set_local(&mut self, key: &str, local: Local) {
        if is_default(&local) {
            self.local.connections.remove(key);
        } else {
            self.local.connections.insert(key.to_string(), local);
        }
    }

    /// What `key` resolves to for a driver.
    pub fn target(&self, key: &str, root: &Path) -> Result<Target, String> {
        self.get(key)
            .ok_or_else(|| format!("there is no connection `{key}`"))?
            .target(root, self.local(key))
    }

    /// `base`, or `base 2`, `base 3`... where a connection has that name.
    pub fn unique_name(&self, base: &str) -> String {
        let taken = |name: &str| self.shared.connections.iter().any(|c| c.name == name);
        if !taken(base) {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// Adds a connection with a new id and a name no other has (its default
    /// name where it has none). Returns its key.
    pub fn add(&mut self, mut connection: Connection, local: Local, root: &Path) -> String {
        connection.id = new_id();
        let base = if connection.name.trim().is_empty() {
            connection.default_name(root)
        } else {
            connection.name.trim().to_string()
        };
        connection.name = self.unique_name(&base);
        let key = connection.id.clone();
        self.shared.connections.push(connection);
        self.set_local(&key, local);
        key
    }

    /// Removes a connection and the user's part of it. Its password in the
    /// keyring is the caller's to delete ([`crate::secrets::keyring_url`]).
    pub fn remove(&mut self, key: &str) -> Option<Connection> {
        let index = self
            .shared
            .connections
            .iter()
            .position(|c| c.key() == key)?;
        self.local.connections.remove(key);
        Some(self.shared.connections.remove(index))
    }

    /// A copy of a connection after it, with its own id and name. Returns
    /// the copy's key.
    pub fn duplicate(&mut self, key: &str) -> Option<String> {
        let index = self
            .shared
            .connections
            .iter()
            .position(|c| c.key() == key)?;
        let mut copy = self.shared.connections[index].clone();
        copy.id = new_id();
        copy.name = self.unique_name(&copy.name);
        let new_key = copy.id.clone();
        if let Some(local) = self.local(key).cloned() {
            self.set_local(&new_key, local);
        }
        self.shared.connections.insert(index + 1, copy);
        Some(new_key)
    }

    /// Renames a connection. A connection known by its name (no id) takes
    /// the user's part of it along.
    pub fn rename(&mut self, key: &str, name: &str) -> bool {
        let name = name.trim();
        let Some(index) = self.shared.connections.iter().position(|c| c.key() == key) else {
            return false;
        };
        if name.is_empty() || self.shared.connections[index].name == name {
            return false;
        }
        let name = self.unique_name(name);
        let by_name = self.shared.connections[index].id.is_empty();
        self.shared.connections[index].name = name.clone();
        if by_name {
            if let Some(local) = self.local.connections.remove(key) {
                self.local.connections.insert(name, local);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sqlite(file: &str) -> Connection {
        Connection {
            driver: Driver::Sqlite,
            file: Some(file.to_string()),
            ..Connection::default()
        }
    }

    fn postgres() -> Connection {
        Connection {
            driver: Driver::Postgresql,
            ..Connection::default()
        }
    }

    #[test]
    fn a_hand_written_file_needs_only_a_name_a_driver_and_where() {
        let file = SharedFile::parse(
            r#"{"connections": [
                {"name": "scratch", "driver": "sqlite", "file": "data/scratch.db"},
                {"name": "app", "driver": "postgresql", "database": "app", "url": null}
            ]}"#,
        )
        .unwrap();
        assert_eq!(file.problems(), Vec::<String>::new());
        assert_eq!(file.connections[0].key(), "scratch");
        let root = Path::new("/work/shop");
        assert_eq!(
            file.connections[0].target(root, None),
            Ok(Target::File(PathBuf::from("/work/shop/data/scratch.db")))
        );
        let Ok(Target::Server(server)) = file.connections[1].target(root, None) else {
            panic!("a server");
        };
        assert_eq!((server.host.as_str(), server.port), ("localhost", 5432));
        assert_eq!(server.database.as_deref(), Some("app"));
        assert_eq!(server.user, None);
    }

    #[test]
    fn only_what_differs_from_the_default_is_written() {
        let mut connections = Connections::default();
        let root = Path::new("/work/shop");
        let key = connections.add(sqlite("shop.db"), Local::default(), root);
        let text = connections.shared.to_text();
        assert_eq!(
            text,
            format!(
                "{{\n  \"connections\": [\n    {{\n      \"id\": \"{key}\",\n      \"name\": \"shop.db\",\n      \"driver\": \"sqlite\",\n      \"file\": \"shop.db\"\n    }}\n  ]\n}}\n"
            )
        );
        assert_eq!(connections.local.to_text(), "{\n  \"connections\": {}\n}\n");
    }

    #[test]
    fn every_option_survives_a_rewrite() {
        let text = r#"{
  "connections": [
    {
      "id": "6f0c",
      "name": "app (staging)",
      "driver": "postgresql",
      "host": "db.internal",
      "port": 6543,
      "database": "app",
      "options": {
        "readOnly": true,
        "transactions": "manual",
        "isolation": "repeatableRead",
        "switchSchema": "auto",
        "timeZone": "UTC",
        "keepAliveSeconds": 60,
        "autoDisconnectSeconds": 300,
        "startupScript": "set statement_timeout = 5000",
        "autoSync": false,
        "introspectionLevel": "auto"
      },
      "ssl": {
        "mode": "verify-full",
        "ca": "certs/ca.pem"
      },
      "ssh": {
        "host": "bastion",
        "user": "me",
        "localPort": 15432
      },
      "properties": {
        "application_name": "WEEP"
      },
      "folder": "work/staging",
      "color": "green",
      "comment": "read only",
      "futureKey": [
        1,
        2
      ]
    }
  ],
  "version": 1
}
"#;
        let file = SharedFile::parse(text).unwrap();
        let connection = &file.connections[0];
        assert!(connection.options.read_only);
        assert_eq!(connection.options.transactions, Transactions::Manual);
        assert_eq!(connection.options.isolation, Isolation::RepeatableRead);
        assert_eq!(connection.switch_schema(), SwitchSchema::Auto);
        assert_eq!(connection.ssl.as_ref().unwrap().mode, SslMode::VerifyFull);
        assert_eq!(connection.ssh.as_ref().unwrap().local_port, Some(15432));
        assert_eq!(file.to_text(), text);
    }

    #[test]
    fn the_drivers_defaults_differ() {
        assert_eq!(postgres().switch_schema(), SwitchSchema::Manual);
        assert_eq!(sqlite("a.db").switch_schema(), SwitchSchema::Auto);
        assert!(Options::default().auto_sync);
        let options: Options = serde_json::from_str("{}").unwrap();
        assert_eq!(options, Options::default());
    }

    #[test]
    fn a_password_in_the_file_is_reported_and_never_written_back() {
        let file = SharedFile::parse(
            r#"{"connections": [
                {"id": "a", "name": "app", "driver": "postgresql",
                 "url": "postgresql://ann:hunter2@localhost/app"},
                {"id": "b", "name": "old", "driver": "postgresql",
                 "properties": {"Password": "swordfish", "sslmode": "prefer"}}
            ]}"#,
        )
        .unwrap();
        let leaks = file.leaks();
        assert_eq!(leaks.len(), 2);
        assert_eq!((leaks[0].key.as_str(), leaks[0].place), ("a", "url"));
        assert_eq!(leaks[0].password, "hunter2");
        assert_eq!((leaks[1].key.as_str(), leaks[1].place), ("b", "properties"));
        assert!(!format!("{leaks:?}").contains("hunter2"));
        let text = file.to_text();
        assert!(
            !text.contains("hunter2") && !text.contains("swordfish"),
            "{text}"
        );
        assert!(text.contains("postgresql://ann@localhost/app"));
        assert!(text.contains("sslmode"));
        // And none reaches a driver's parameters: it comes from the keyring.
        let Ok(Target::Server(server)) = file.connections[1].target(Path::new("/w"), None) else {
            panic!("a server");
        };
        assert_eq!(server.params.len(), 1);
    }

    #[test]
    fn a_password_key_of_the_users_own_is_reported_and_never_written_back() {
        // Beside `host`, where WEEP knows no such key and would keep it.
        let file = SharedFile::parse(
            r#"{"connections": [
                {"id": "a", "name": "app", "driver": "postgresql",
                 "host": "db", "password": "hunter2", "team": "shop"}
            ]}"#,
        )
        .unwrap();
        let leaks = file.leaks();
        assert_eq!(leaks.len(), 1);
        assert_eq!(leaks[0].place, "`password` key");
        assert_eq!(leaks[0].password, "hunter2");
        let text = file.to_text();
        assert!(!text.contains("hunter2") && text.contains("team"), "{text}");
        // And in the user's part.
        let local = LocalFile::parse(
            r#"{"connections": {"a": {"user": "ann", "Password": "swordfish", "note": "x"}}}"#,
        )
        .unwrap();
        assert_eq!(local.leaks(), vec!["a"]);
        let text = local.to_text();
        assert!(!text.contains("swordfish"), "{text}");
        assert!(text.contains("ann") && text.contains("note"), "{text}");
    }

    #[test]
    fn a_url_stands_in_for_the_fields() {
        let mut connection = postgres();
        connection.host = Some("ignored".to_string());
        connection.url =
            Some("jdbc:postgresql://db:6543/shop?user=ann&sslmode=require".to_string());
        connection
            .properties
            .insert("sslmode".to_string(), "verify-full".to_string());
        let Ok(Target::Server(server)) = connection.target(Path::new("/w"), None) else {
            panic!("a server");
        };
        assert_eq!((server.host.as_str(), server.port), ("db", 6543));
        assert_eq!(server.database.as_deref(), Some("shop"));
        assert_eq!(server.user.as_deref(), Some("ann"));
        // `properties` over the URL's query; `user` is not a parameter.
        assert_eq!(server.params.len(), 1);
        assert_eq!(server.params["sslmode"], "verify-full");
        // The user's own file names the user before the shared URL does.
        let local = Local {
            user: Some("bob".to_string()),
            ..Local::default()
        };
        let Ok(Target::Server(server)) = connection.target(Path::new("/w"), Some(&local)) else {
            panic!("a server");
        };
        assert_eq!(server.user.as_deref(), Some("bob"));
    }

    #[test]
    fn a_file_database_is_a_path_or_memory() {
        let root = Path::new("/work/shop");
        assert_eq!(sqlite(":memory:").target(root, None), Ok(Target::Memory));
        assert_eq!(
            sqlite("/var/lib/shop.db").target(root, None),
            Ok(Target::File(PathBuf::from("/var/lib/shop.db")))
        );
        let mut duck = Connection {
            driver: Driver::Duckdb,
            url: Some("jdbc:duckdb:".to_string()),
            ..Connection::default()
        };
        assert_eq!(duck.target(root, None), Ok(Target::Memory));
        duck.url = Some("duckdb:lake.duckdb".to_string());
        assert_eq!(
            duck.target(root, None),
            Ok(Target::File(PathBuf::from("/work/shop/lake.duckdb")))
        );
    }

    #[test]
    fn a_url_alone_names_the_driver() {
        let file = SharedFile::parse(
            r#"{"connections": [
                {"name": "lake", "url": "duckdb:data/lake.duckdb"},
                {"name": "jdbc", "url": "jdbc:duckdb:"},
                {"name": "app", "url": "postgresql://localhost/app"},
                {"name": "wrong", "driver": "sqlite", "url": "duckdb:lake.duckdb"},
                {"name": "plain", "file": "a.db"}
            ]}"#,
        )
        .unwrap();
        let root = Path::new("/w");
        let drivers: Vec<&str> = file.connections.iter().map(|c| c.driver.id()).collect();
        assert_eq!(
            drivers,
            ["duckdb", "duckdb", "postgresql", "sqlite", "sqlite"]
        );
        assert_eq!(
            file.connections[0].target(root, None),
            Ok(Target::File(PathBuf::from("/w/data/lake.duckdb")))
        );
        assert_eq!(file.connections[1].target(root, None), Ok(Target::Memory));
        // A driver that is written is never overruled.
        assert_eq!(
            file.connections[3].target(root, None).unwrap_err(),
            "the URL is `duckdb:`, the driver SQLite"
        );
    }

    #[test]
    fn what_cannot_connect_says_why() {
        let root = Path::new("/w");
        let mysql: Connection =
            serde_json::from_str(r#"{"name": "shop", "driver": "mysql", "host": "db"}"#).unwrap();
        assert_eq!(mysql.driver, Driver::Other("mysql".to_string()));
        assert_eq!(
            mysql.target(root, None).unwrap_err(),
            "WEEP has no driver for `mysql`"
        );
        // Kept as written all the same.
        assert!(to_text(&mysql).contains("\"driver\": \"mysql\""));
        let none = Connection {
            driver: Driver::Sqlite,
            ..Connection::default()
        };
        assert_eq!(
            none.target(root, None).unwrap_err(),
            "the connection names no file"
        );
        let mut wrong = sqlite("a.db");
        wrong.url = Some("postgresql://localhost".to_string());
        assert_eq!(
            wrong.target(root, None).unwrap_err(),
            "the URL is `postgresql:`, the driver SQLite"
        );
    }

    #[test]
    fn a_hand_written_files_faults_are_listed() {
        let file = SharedFile::parse(
            r#"{"connections": [
                {"name": "a", "driver": "sqlite", "file": "a.db"},
                {"name": "a", "driver": "sqlite", "file": "b.db"},
                {"driver": "oracle"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            file.problems(),
            [
                "`a` is there twice (`a`)",
                "connection 3 has neither a name nor an id",
                "connection 3: WEEP has no driver for `oracle`",
            ]
        );
    }

    #[test]
    fn paths_inside_the_root_are_kept_relative() {
        let root = Path::new("/work/shop");
        assert_eq!(
            store_path(root, Path::new("/work/shop/data/a.db")),
            "data/a.db"
        );
        assert_eq!(
            store_path(root, Path::new("/var/lib/a.db")),
            "/var/lib/a.db"
        );
        assert_eq!(
            store_path(root, Path::new("/work/shop/../a.db")),
            "/work/shop/../a.db"
        );
        assert_eq!(
            resolve_path(root, "data/a.db"),
            PathBuf::from("/work/shop/data/a.db")
        );
        assert_eq!(
            resolve_path(root, &store_path(root, Path::new("/work/shop/data/a.db"))),
            PathBuf::from("/work/shop/data/a.db")
        );
    }

    #[test]
    fn ids_have_a_uuids_form_and_differ() {
        let ids: BTreeSet<String> = (0..200).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 200);
        for id in &ids {
            let parts: Vec<&str> = id.split('-').collect();
            let lengths: Vec<usize> = parts.iter().map(|part| part.len()).collect();
            assert_eq!(lengths, [8, 4, 4, 4, 12], "{id}");
            assert!(parts[2].starts_with('4'), "{id}");
            assert!(
                id.chars().all(|c| c == '-' || c.is_ascii_hexdigit()),
                "{id}"
            );
        }
    }

    #[test]
    fn new_connections_get_names_no_other_has() {
        let root = Path::new("/work/shop");
        let mut connections = Connections::default();
        let first = connections.add(sqlite("data/shop.db"), Local::default(), root);
        let second = connections.add(sqlite("other/shop.db"), Local::default(), root);
        let mut server = postgres();
        server.database = Some("shop".to_string());
        server.host = Some("127.0.0.1".to_string());
        let third = connections.add(server, Local::default(), root);
        let named = Connection {
            name: " mine ".to_string(),
            ..sqlite(":memory:")
        };
        let fourth = connections.add(named, Local::default(), root);
        let name = |key: &str| connections.get(key).unwrap().name.clone();
        assert_eq!(name(&first), "shop.db");
        assert_eq!(name(&second), "shop.db 2");
        assert_eq!(name(&third), "shop@127.0.0.1");
        assert_eq!(name(&fourth), "mine");
        assert_eq!(sqlite(":memory:").default_name(root), "SQLite");
    }

    #[test]
    fn remove_and_duplicate_take_the_users_part_along() {
        let root = Path::new("/w");
        let mut connections = Connections::default();
        let local = Local {
            user: Some("ann".to_string()),
            save_password: SavePassword::Never,
            ..Local::default()
        };
        let key = connections.add(postgres(), local.clone(), root);
        let copy = connections.duplicate(&key).unwrap();
        assert_ne!(copy, key);
        assert_eq!(connections.get(&copy).unwrap().name, "localhost 2");
        assert_eq!(connections.local(&copy), Some(&local));
        assert_eq!(connections.shared.connections[1].key(), copy);
        assert!(connections.remove(&key).is_some());
        assert_eq!(connections.local(&key), None);
        assert_eq!(connections.shared.connections.len(), 1);
        assert!(connections.remove(&key).is_none());
    }

    #[test]
    fn a_rename_keeps_the_users_part() {
        let mut connections = Connections {
            shared: SharedFile::parse(
                r#"{"connections": [{"name": "app", "driver": "postgresql"},
                                    {"id": "x1", "name": "other", "driver": "postgresql"}]}"#,
            )
            .unwrap(),
            local: LocalFile::parse(
                r#"{"connections": {"app": {"user": "ann"}, "x1": {"user": "bob"}}}"#,
            )
            .unwrap(),
        };
        // Known by its name: the user's part moves to the new name.
        assert!(connections.rename("app", "app (local)"));
        assert_eq!(
            connections.local("app (local)").unwrap().user.as_deref(),
            Some("ann")
        );
        assert_eq!(connections.local("app"), None);
        // Known by its id: nothing moves.
        assert!(connections.rename("x1", "app (local)"));
        assert_eq!(connections.get("x1").unwrap().name, "app (local) 2");
        assert_eq!(
            connections.local("x1").unwrap().user.as_deref(),
            Some("bob")
        );
        assert!(!connections.rename("x1", "  "));
        assert!(!connections.rename("gone", "name"));
    }

    #[test]
    fn the_per_user_file_holds_what_is_the_users() {
        let text = r#"{
  "connections": {
    "6f0c": {
      "user": "postgres",
      "auth": "pgpass",
      "savePassword": "untilRestart",
      "schemas": [
        "app:public",
        "app:audit"
      ],
      "server": {
        "product": "PostgreSQL",
        "version": "17.2"
      }
    }
  }
}
"#;
        let file = LocalFile::parse(text).unwrap();
        let local = &file.connections["6f0c"];
        assert_eq!(local.auth, Auth::Pgpass);
        assert_eq!(local.save_password, SavePassword::UntilRestart);
        assert_eq!(file.to_text(), text);
        // A part that says nothing is not written.
        let mut file = file;
        file.connections
            .insert("empty".to_string(), Local::default());
        assert_eq!(file.to_text(), text);
    }

    #[test]
    fn the_users_part_is_written_without_touching_the_shared_file() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::workspace(dir.path());
        std::fs::create_dir_all(files.shared.parent().unwrap()).unwrap();
        // Written by hand: one line, a password where none belongs.
        let by_hand = r#"{"connections": [{"id": "a", "name": "app", "driver": "postgresql",
            "url": "postgresql://ann:hunter2@db/app", "properties": {"sslmode": "prefer"}}]}"#;
        std::fs::write(&files.shared, by_hand).unwrap();
        let mut connections = Connections::load(&files).unwrap();
        let local = Local {
            user: Some("ann".to_string()),
            ..Local::default()
        };
        connections.set_local("a", local);
        connections.save_local(&files).unwrap();
        assert_eq!(std::fs::read_to_string(&files.shared).unwrap(), by_hand);
        let written = std::fs::read_to_string(&files.local).unwrap();
        assert!(written.contains("ann") && !written.contains("hunter2"));
        // The whole pair, which an edit of the list writes, has none.
        connections.save(&files).unwrap();
        assert!(!std::fs::read_to_string(&files.shared)
            .unwrap()
            .contains("hunter2"));
    }

    #[test]
    fn the_pair_is_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::workspace(dir.path());
        // Nothing there: empty, and saving nothing creates nothing.
        let mut connections = Connections::load(&files).unwrap();
        assert_eq!(connections, Connections::default());
        connections.save(&files).unwrap();
        assert!(!dir.path().join(".fleet").exists());

        let key = connections.add(sqlite("shop.db"), Local::default(), &files.root);
        connections.save(&files).unwrap();
        assert!(files.shared.exists());
        assert!(!files.local.exists(), "no user's part, no file");

        let local = Local {
            user: Some("ann".to_string()),
            ..Local::default()
        };
        connections.set_local(&key, local);
        connections.save(&files).unwrap();
        assert_eq!(Connections::load(&files).unwrap(), connections);
        assert_eq!(
            connections.target(&key, &files.root),
            Ok(Target::File(dir.path().join("shop.db")))
        );

        // The user's part emptied: the file stays, saying so.
        connections.set_local(&key, Local::default());
        connections.save(&files).unwrap();
        assert_eq!(
            std::fs::read_to_string(&files.local).unwrap(),
            "{\n  \"connections\": {}\n}\n"
        );
        // No temporary file is left behind.
        let left: Vec<_> = std::fs::read_dir(dir.path().join(".fleet"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert_eq!(left, Vec::<String>::new());
    }

    #[test]
    fn an_unchanged_file_is_not_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::user(dir.path());
        let mut connections = Connections::default();
        connections.add(sqlite("/var/lib/a.db"), Local::default(), &files.root);
        connections.save(&files).unwrap();
        // A hand-edited layout that parses to the same thing is rewritten;
        // the same text is left alone (its time stays).
        let before = std::fs::metadata(&files.shared)
            .unwrap()
            .modified()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        connections.save(&files).unwrap();
        let after = std::fs::metadata(&files.shared)
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn a_file_that_does_not_parse_is_named_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::workspace(dir.path());
        std::fs::create_dir_all(dir.path().join(".fleet")).unwrap();
        std::fs::write(&files.shared, "{\"connections\": [").unwrap();
        let error = Connections::load(&files).unwrap_err();
        assert!(error.contains("weep.connections.json"), "{error}");
        assert_eq!(
            std::fs::read_to_string(&files.shared).unwrap(),
            "{\"connections\": ["
        );
        // A port that is not a number says where.
        std::fs::write(
            &files.shared,
            "{\"connections\": [\n  {\"name\": \"a\", \"driver\": \"postgresql\", \"port\": \"5432\"}\n]}",
        )
        .unwrap();
        let error = Connections::load(&files).unwrap_err();
        assert!(error.contains("line 2"), "{error}");
    }
}
