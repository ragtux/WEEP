//! The workspace's database connections (the databases pack, step 4;
//! `docs/roadmap.md`): what `weep-db` reads, opens and remembers, held for
//! the app as one gpui entity per workspace. The Database tool
//! (`database_tool.rs`) draws it; the SQL console and the data grid are to
//! stand on the same entity.
//!
//! The store reads the workspace's `.fleet/weep.connections.json` with its
//! `.local` twin and the same pair in WEEP's config folder, and reads them
//! again when one changes on disk. It writes neither. It opens no
//! connection by itself: a connection is opened by [`DatabaseStore::connect`],
//! by [`DatabaseStore::test`] or by the first [`DatabaseStore::run`] on it.
//! Each open connection is one `weep_db::Worker` (a thread of its own),
//! drained here when it wakes the store.
//!
//! # For the tools on top
//!
//! Hold the `Entity<DatabaseStore>` (`Workspace::database_store`) and
//! `cx.subscribe` to it for [`StoreEvent`]s:
//!
//! ```text
//! connections(&self) -> Vec<ConnectionInfo>           every connection, the workspace's first
//! info(&self, &ConnectionId) -> Option<ConnectionInfo>  one: name, driver, state, server, busy, catalog
//! state(&self, &ConnectionId) -> Option<&ConnectionState>
//! catalog(&self, &ConnectionId) -> Option<Arc<Catalog>>  the last read, or the cache's before a connect
//! connection(&self, &ConnectionId) -> Option<&Connection>  the row of the file
//! run(&mut self, &ConnectionId, sql, limit, cx) -> Option<RequestId>
//! cancel(&mut self, &ConnectionId, cx)                stops the running statement or catalog read
//! commit / rollback(&mut self, &ConnectionId, cx) -> Option<RequestId>   answered by `Ended`
//! set_transactions(&mut self, &ConnectionId, Transactions, cx)        answered by `Transaction`
//! transaction(&self, &ConnectionId) -> Option<(Transactions, TransactionState)>
//! connect / disconnect / close_when_done / refresh / test   what the Database tool's actions call
//! run_kept(&mut self, &ConnectionId, key, sql, limit, cx) -> Option<RequestId>   the rest kept under `key`
//! fetch(&mut self, &ConnectionId, key, from, limit, cx) -> Option<RequestId>   answered by `Fetched`
//! count(&mut self, &ConnectionId, key, cx) -> Option<RequestId>        answered by `Counted`
//! discard(&mut self, &ConnectionId, key)                              closes a kept result
//! ```
//!
//! A result tab keeps its result open on the connection (`weep_db::session`,
//! "Results kept for their later pages"): [`DatabaseStore::run_kept`] runs
//! the statement with the tab's key, a later page is a
//! [`DatabaseStore::fetch`] of rows from that result, and the row count is
//! a [`DatabaseStore::count`], asked only on the user's click. A closed
//! connection has no kept result: a fetch there is an error.
//!
//! For the console's log the store also says what a connection did:
//! [`StoreEvent::Opened`] (a connect's result), [`StoreEvent::Closed`],
//! [`StoreEvent::Notice`] (a server's notice, before the result of the
//! request it came with; `request` is none for the connect's) and
//! [`StoreEvent::Transaction`] (the mode or the state changed).
//!
//! [`DatabaseStore::run`] queues one statement and returns at once; its
//! result comes as [`StoreEvent::Ran`] with the id returned (`None`: no
//! such connection). Statements of one connection run in the order asked.
//! On a connection that is not open, `run` opens it first (the user asked
//! for the statement, so for the connection); if that fails or the user
//! gives no password, every statement queued meanwhile ends in a `Ran`
//! with the error. `limit` is the page: the result says whether there were
//! more rows (`ResultSet::more`).
//!
//! [`StoreEvent::Connection`] says a connection's state, server or catalog
//! changed, [`StoreEvent::Connections`] that the list itself did (ids may
//! be gone). A [`ConnectionId`] is the file's scope and the connection's
//! key (`Connection::key`), so it outlives a rename of a connection that
//! has an id.
//!
//! # Passwords
//!
//! `weep_db::secrets` decides; the store carries it out with gpui's
//! credentials. A file database takes none and the keyring is never
//! touched for it. Where a password must be asked, the store emits
//! [`StoreEvent::Password`] and waits for [`DatabaseStore::password_entered`]
//! or [`DatabaseStore::password_cancelled`] (the workspace shows Fleet's
//! dialog with a field, `workspace/databases.rs`). A typed password is kept
//! where `savePassword` says only after the server took it; one the server
//! refused is forgotten (the keyring's too, and the keyring is asked again
//! only once its entry is gone) and asked for again. The keyring's entry is
//! kept with the account it is for (the user at the server) and sent to no
//! other, since its name is the connection's key alone and another
//! workspace's file may give that key to another server. It is deleted when
//! the files are read again and the connection is gone from them, or its
//! `savePassword` is no longer `forever`: the user's way to have a password
//! forgotten. The store writes the per-user file alone, never the shared
//! one, and no `password` key the user wrote into it.

use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::StreamExt;
use gpui::{AppContext, Context, EventEmitter, Task};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use weep_db::secrets::{self, Keep, Keyring, SavePassword, Step};
use weep_db::session::{Closed, Ended, Event, Open, TransactionState, Worker};
use weep_db::{
    Auth, Cached, Catalog, Connection, Connections, Driver, ErrorKind, Files, Local, Notice,
    Outcome, ResultSet, ServerInfo, ServerTarget, Target, Transactions,
};

/// Which pair of files a connection is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// The workspace's `.fleet/weep.connections.json`.
    Workspace,
    /// `connections.json` in WEEP's config folder.
    User,
}

/// A connection, for as long as its file names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnectionId {
    pub scope: Scope,
    /// `Connection::key`: its id, or its name where it has none.
    pub key: String,
}

/// A [`DatabaseStore::run`], as its [`StoreEvent::Ran`] names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(pub u64);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    /// Opening, or waiting for the password.
    Connecting,
    Connected,
    /// The last connect failed, or the connection was lost: the database's
    /// own words.
    Failed(String),
}

/// What an open connection is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Busy {
    #[default]
    Idle,
    /// Reading the catalog.
    Reading,
    /// Running a statement.
    Running,
}

/// One connection as the tools see it.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionInfo {
    pub id: ConnectionId,
    pub name: String,
    pub driver: Driver,
    pub state: ConnectionState,
    /// What the database said it is: at this connect, or (before one) when
    /// the cached catalog was read.
    pub server: Option<ServerInfo>,
    pub busy: Busy,
    pub catalog: Option<Arc<Catalog>>,
    /// The catalog is the cache's: nothing was read since WEEP started.
    pub cached: bool,
    /// The last catalog read failed with this.
    pub read_error: Option<String>,
    /// The transaction mode (the connection's `transactions` until changed)
    /// and whether one is open, as the session last said.
    pub mode: Transactions,
    pub transaction: TransactionState,
}

// The console and the grid (steps 5 and 6) read what the tool does not.
#[allow(dead_code)]
pub enum StoreEvent {
    /// The list of connections changed.
    Connections,
    /// A connection's state, server, busy or catalog changed.
    Connection(ConnectionId),
    /// A [`DatabaseStore::run`]'s result.
    Ran {
        request: RequestId,
        connection: ConnectionId,
        result: Result<Outcome, weep_db::Error>,
        took: Duration,
    },
    /// A password is needed: answer with [`DatabaseStore::password_entered`]
    /// or [`DatabaseStore::password_cancelled`].
    Password {
        connection: ConnectionId,
        name: String,
        user: Option<String>,
        /// Where a typed password can be kept, if anywhere (the prompt
        /// offers nothing it cannot do).
        keep: Keep,
        /// The server's words when it refused the last password.
        refused: Option<String>,
    },
    /// A connect's result, for the log.
    Opened {
        connection: ConnectionId,
        name: String,
        result: Result<(ServerInfo, Duration), weep_db::Error>,
    },
    /// A connection is gone: asked for, idle, or lost.
    Closed {
        connection: ConnectionId,
        name: String,
        reason: Closed,
    },
    /// A [`DatabaseStore::commit`]'s or [`DatabaseStore::rollback`]'s result.
    Ended {
        request: RequestId,
        connection: ConnectionId,
        commit: bool,
        result: Result<Ended, weep_db::Error>,
        took: Duration,
    },
    /// A notice of the server's, before the result of the request it came
    /// with (none: the connect's).
    Notice {
        connection: ConnectionId,
        request: Option<RequestId>,
        notice: Notice,
    },
    /// The transaction mode or state changed; `mode_changed` where it was
    /// the mode.
    Transaction {
        connection: ConnectionId,
        mode: Transactions,
        state: TransactionState,
        mode_changed: bool,
    },
    /// A [`DatabaseStore::fetch`]'s rows.
    Fetched {
        request: RequestId,
        connection: ConnectionId,
        result: Result<ResultSet, weep_db::Error>,
        took: Duration,
    },
    /// A [`DatabaseStore::count`]'s answer.
    Counted {
        request: RequestId,
        connection: ConnectionId,
        result: Result<u64, weep_db::Error>,
        took: Duration,
    },
    /// A transaction of the user's was rolled back without being asked: the
    /// connection closed with it open (the idle disconnect, a connection
    /// gone from its file, a lost or closed connection). Before `Closed`.
    RolledBack {
        connection: ConnectionId,
        name: String,
    },
    /// An open connection's row changed on disk in what its connect uses:
    /// it keeps what it was opened with until it is connected again.
    Changed {
        connection: ConnectionId,
        name: String,
    },
    /// Test Connection's result: the database, its version and the time of
    /// one small query, or the database's error.
    Tested {
        connection: ConnectionId,
        name: String,
        result: Result<(ServerInfo, Duration), String>,
    },
}

/// Why a worker was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Connect,
    Test,
}

/// Where the password of a connect came from, for what to do when the
/// server takes or refuses it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    None,
    Memory,
    Keyring,
    /// Typed into the prompt; `keep` is the prompt's check box.
    Typed {
        keep: bool,
    },
}

/// A catalog read in flight.
#[derive(Clone, Copy, Debug)]
struct Read {
    /// A refresh of the whole connection: the schemas the user loaded by
    /// hand are read again after it.
    follow: bool,
    /// One schema asked for by the user (its row expanded, or Refresh on
    /// it): once read, the loaded schemas are the connection's choice, kept
    /// in the per-user file's `schemas`.
    by_hand: bool,
}

struct Live {
    serial: u64,
    purpose: Purpose,
    worker: Worker,
    opened: bool,
    password: Option<String>,
    /// Whose password it is, for the keyring ([`secrets::keyring_account`]):
    /// the server this was opened on, whatever the files say since.
    account: Option<String>,
    source: Source,
    reads: HashMap<u64, Read>,
    runs: HashMap<u64, RequestId>,
    /// Pages and counts of kept results in flight.
    fetches: HashMap<u64, RequestId>,
    counts: HashMap<u64, RequestId>,
    /// Commits (true) and rollbacks in flight.
    ends: HashMap<u64, (RequestId, bool)>,
    /// A ping asked by Test Connection on an open connection.
    pinging: bool,
    _pump: Task<()>,
}

struct Entry {
    id: ConnectionId,
    connection: Connection,
    local: Local,
    state: ConnectionState,
    server: Option<ServerInfo>,
    catalog: Option<Arc<Catalog>>,
    cached: bool,
    read_error: Option<String>,
    live: Option<Live>,
    /// Test Connection's own worker, beside a closed connection.
    test: Option<Live>,
    /// The password prompt is up for this.
    asking: Option<Purpose>,
    /// The keyring answered at the last connect (so a password can go in).
    keyring_works: bool,
    /// Statements asked before the connection opened.
    queued: Vec<(RequestId, String, usize, Option<u64>)>,
    mode: Transactions,
    transaction: TransactionState,
}

impl Entry {
    fn new(id: ConnectionId, connection: Connection, local: Local) -> Entry {
        let connection_mode = connection.options.transactions;
        Entry {
            id,
            connection,
            local,
            state: ConnectionState::Disconnected,
            server: None,
            catalog: None,
            cached: false,
            read_error: None,
            live: None,
            test: None,
            asking: None,
            keyring_works: false,
            queued: Vec::new(),
            mode: connection_mode,
            transaction: TransactionState::Idle,
        }
    }

    fn busy(&self) -> Busy {
        match &self.live {
            Some(live) if !live.reads.is_empty() => Busy::Reading,
            Some(live)
                if !live.runs.is_empty()
                    || !live.ends.is_empty()
                    || !live.fetches.is_empty()
                    || !live.counts.is_empty() =>
            {
                Busy::Running
            }
            _ => Busy::Idle,
        }
    }

    fn info(&self) -> ConnectionInfo {
        ConnectionInfo {
            id: self.id.clone(),
            name: shown_name(&self.connection),
            driver: self.connection.driver.clone(),
            state: self.state.clone(),
            server: self.server.clone(),
            busy: self.busy(),
            catalog: self.catalog.clone(),
            cached: self.cached,
            read_error: self.read_error.clone(),
            mode: self.mode,
            transaction: self.transaction,
        }
    }
}

/// The name a connection's row shows: its own, or its key where the file
/// gives it none.
pub fn shown_name(connection: &Connection) -> String {
    if connection.name.trim().is_empty() {
        connection.key().to_string()
    } else {
        connection.name.clone()
    }
}

/// How the user is known to the database: a file database takes no
/// password, whatever the per-user file says.
pub fn effective_auth(driver: &Driver, local: &Local) -> Auth {
    if driver.is_file() {
        Auth::None
    } else {
        local.auth
    }
}

/// Whether the keyring is to be asked before this connect: only for a
/// password kept `forever` that this run does not hold already.
pub fn consults_keyring(auth: Auth, save: SavePassword, remembered: bool) -> bool {
    auth == Auth::Password && save == SavePassword::Forever && !remembered
}

/// A connection's state once its worker has closed.
pub fn state_after_close(reason: &Closed) -> ConnectionState {
    match reason {
        Closed::Asked | Closed::Idle => ConnectionState::Disconnected,
        Closed::Lost(error) => ConnectionState::Failed(error.to_string()),
    }
}

/// The schemas to read after a refresh of the whole connection: those
/// loaded before that the new read only names (the user opened them by
/// hand; the connection's own choice was just read).
pub fn left_behind(before: &Catalog, after: &Catalog) -> Vec<String> {
    after
        .schemas
        .iter()
        .filter(|schema| !schema.loaded)
        .map(|schema| schema.key())
        .filter(|key| before.schema(key).is_some_and(|known| known.loaded))
        .collect()
}

/// Whether a connection's row changed in what a connect uses: its shared
/// row (a rename alone does not: the session is the same), or the user's
/// part other than what WEEP itself writes there (`server`, `schemas`).
pub fn changes_the_connect(
    connection: &Connection,
    local: &Local,
    later: &Connection,
    later_local: &Local,
) -> bool {
    let own = |local: &Local| Local {
        server: None,
        schemas: Vec::new(),
        ..local.clone()
    };
    let renamed = Connection {
        name: later.name.clone(),
        ..connection.clone()
    };
    renamed != *later || own(local) != own(later_local)
}

/// The keys of a catalog's loaded schemas, in its order: the choice the
/// per-user file keeps once the user loaded one by hand.
pub fn loaded_keys(catalog: &Catalog) -> Vec<String> {
    catalog
        .schemas
        .iter()
        .filter(|schema| schema.loaded)
        .map(|schema| schema.key())
        .collect()
}

/// A file's connections as the store lists them: in the file's order,
/// without those that have no key and without a second one of a key.
pub fn listed(connections: &Connections) -> Vec<(&Connection, Local)> {
    let mut seen = BTreeSet::new();
    connections
        .shared
        .connections
        .iter()
        .filter(|c| !c.key().is_empty() && seen.insert(c.key().to_string()))
        .map(|c| (c, connections.local(c.key()).cloned().unwrap_or_default()))
        .collect()
}

/// What is wrong with a pair of files, a line each: `SharedFile::problems`
/// and the passwords written where none belongs (never the password).
pub fn problems(connections: &Connections) -> Vec<String> {
    let mut out = connections.shared.problems();
    for leak in connections.shared.leaks() {
        out.push(format!(
            "`{}` has a password in its {}: WEEP does not use it and keeps passwords in the system's keyring",
            leak.name, leak.place
        ));
    }
    for key in connections.local.leaks() {
        let name = connections
            .get(key)
            .map(shown_name)
            .unwrap_or_else(|| key.to_string());
        out.push(format!(
            "`{name}` has a password in the per-user file: WEEP does not use it and keeps passwords in the system's keyring"
        ));
    }
    out
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn error(message: &str) -> weep_db::Error {
    weep_db::Error::new(message)
}

pub struct DatabaseStore {
    root: PathBuf,
    config_dir: Option<PathBuf>,
    entries: Vec<Entry>,
    /// What is wrong with each scope's files (a file that does not parse
    /// keeps the connections last read from it).
    problems: [Vec<String>; 2],
    stamps: Vec<Option<(SystemTime, u64)>>,
    memory: secrets::Memory,
    next_request: u64,
    next_serial: u64,
    _watch: Task<()>,
}

impl EventEmitter<StoreEvent> for DatabaseStore {}

/// A [`DatabaseStore::apply`]'s result (the grid's editing, step 7): an
/// event of its own, so the console's match on [`StoreEvent`] is untouched.
/// A connection that closes first ends it as a [`StoreEvent::Ran`] with an
/// error instead.
pub struct AppliedEvent {
    pub request: RequestId,
    pub connection: ConnectionId,
    pub result: Result<weep_db::edit::Applied, weep_db::edit::Failed>,
    pub took: Duration,
}

impl EventEmitter<AppliedEvent> for DatabaseStore {}

impl DatabaseStore {
    /// The store of the workspace at `root`. It reads the files at once
    /// and looks at them again every two seconds.
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> DatabaseStore {
        let watch = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            if this.update(cx, |this, cx| this.check_files(cx)).is_err() {
                break;
            }
        });
        let mut this = DatabaseStore {
            root,
            config_dir: weep_settings::weep_config_dir(),
            entries: Vec::new(),
            problems: Default::default(),
            stamps: Vec::new(),
            memory: secrets::Memory::default(),
            next_request: 0,
            next_serial: 0,
            _watch: watch,
        };
        this.stamps = this.read_stamps();
        this.reload(cx);
        this
    }

    // ---- the files ------------------------------------------------------

    /// A scope's pair of files.
    pub fn files(&self, scope: Scope) -> Option<Files> {
        match scope {
            Scope::Workspace => Some(Files::workspace(&self.root)),
            Scope::User => self.config_dir.as_deref().map(Files::user),
        }
    }

    fn read_stamps(&self) -> Vec<Option<(SystemTime, u64)>> {
        [Scope::Workspace, Scope::User]
            .into_iter()
            .filter_map(|scope| self.files(scope))
            .flat_map(|files| [stamp(&files.shared), stamp(&files.local)])
            .collect()
    }

    fn check_files(&mut self, cx: &mut Context<Self>) {
        let stamps = self.read_stamps();
        if stamps != self.stamps {
            self.stamps = stamps;
            self.reload(cx);
        }
    }

    /// Reads the files again now (after WEEP itself wrote one).
    pub fn reload_now(&mut self, cx: &mut Context<Self>) {
        self.stamps = self.read_stamps();
        self.reload(cx);
    }

    /// Whether the workspace has a connections file.
    pub fn has_workspace_file(&self) -> bool {
        Files::workspace(&self.root).shared.is_file()
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        for (ix, scope) in [Scope::Workspace, Scope::User].into_iter().enumerate() {
            let Some(files) = self.files(scope) else {
                continue;
            };
            let connections = match Connections::load(&files) {
                Ok(connections) => connections,
                Err(e) => {
                    // The connections last read stay; the file is named.
                    self.problems[ix] = vec![e];
                    continue;
                }
            };
            self.problems[ix] = problems(&connections);
            let mut old: Vec<Entry> = Vec::new();
            let mut kept: Vec<Entry> = Vec::new();
            for entry in self.entries.drain(..) {
                if entry.id.scope == scope {
                    old.push(entry);
                } else {
                    kept.push(entry);
                }
            }
            let mut new: Vec<Entry> = Vec::new();
            // The connections whose password the keyring is to forget.
            let mut forgotten: Vec<String> = Vec::new();
            let keeps = |connection: &Connection, local: &Local| {
                (
                    effective_auth(&connection.driver, local),
                    local.save_password,
                )
            };
            for (connection, local) in listed(&connections) {
                let key = connection.key();
                let entry = match old.iter().position(|e| e.id.key == key) {
                    // An open connection stays as it was opened; what
                    // changed applies at the next connect, and the user
                    // is told so.
                    Some(at) => {
                        let mut entry = old.remove(at);
                        let (was, now) = (
                            keeps(&entry.connection, &entry.local),
                            keeps(connection, &local),
                        );
                        if was != now {
                            self.memory.forget(key);
                        }
                        if secrets::forgets(was, Some(now)) {
                            forgotten.push(key.to_string());
                        }
                        let open = entry.live.as_ref().is_some_and(|live| live.opened);
                        if open
                            && changes_the_connect(
                                &entry.connection,
                                &entry.local,
                                connection,
                                &local,
                            )
                        {
                            cx.emit(StoreEvent::Changed {
                                connection: entry.id.clone(),
                                name: shown_name(connection),
                            });
                        }
                        entry.connection = connection.clone();
                        entry.local = local;
                        entry
                    }
                    None => {
                        let id = ConnectionId {
                            scope,
                            key: key.to_string(),
                        };
                        self.load_cache(&id, &files.root, cx);
                        Entry::new(id, connection.clone(), local)
                    }
                };
                new.push(entry);
            }
            // The connections gone from the file close with their entries
            // (their workers roll back what is open): the log is told.
            for gone in &old {
                self.memory.forget(&gone.id.key);
                if secrets::forgets(keeps(&gone.connection, &gone.local), None) {
                    forgotten.push(gone.id.key.clone());
                }
                if !gone.live.as_ref().is_some_and(|live| live.opened) {
                    continue;
                }
                let name = shown_name(&gone.connection);
                if gone.transaction != TransactionState::Idle {
                    cx.emit(StoreEvent::RolledBack {
                        connection: gone.id.clone(),
                        name: name.clone(),
                    });
                }
                cx.emit(StoreEvent::Closed {
                    connection: gone.id.clone(),
                    name,
                    reason: Closed::Asked,
                });
            }
            drop(old);
            match scope {
                Scope::Workspace => {
                    new.extend(kept);
                    self.entries = new;
                }
                Scope::User => {
                    kept.extend(new);
                    self.entries = kept;
                }
            }
            // The keyring's name is the key alone: one the other scope
            // still keeps a password under stays.
            for key in forgotten {
                let kept_elsewhere = self.entries.iter().any(|e| {
                    e.id.key == key && secrets::forgets(keeps(&e.connection, &e.local), None)
                });
                if !kept_elsewhere {
                    cx.delete_credentials(&secrets::keyring_url(&key)).detach();
                }
            }
        }
        cx.emit(StoreEvent::Connections);
        cx.notify();
    }

    /// The catalog kept for a connection, read off the main thread and
    /// shown until the connection's own first read.
    fn load_cache(&self, id: &ConnectionId, root: &Path, cx: &mut Context<Self>) {
        let Some(config) = self.config_dir.clone() else {
            return;
        };
        let (id, root) = (id.clone(), root.to_path_buf());
        cx.spawn(async move |this, cx| {
            let key = id.key.clone();
            let cached = cx
                .background_spawn(async move { Cached::load(&config, &root, &key) })
                .await;
            let Some(cached) = cached else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let Some(entry) = this.entry_mut(&id) else {
                    return;
                };
                if entry.catalog.is_none() {
                    entry.catalog = Some(Arc::new(cached.catalog));
                    entry.cached = true;
                    if entry.server.is_none() {
                        entry.server = cached.server;
                    }
                    cx.emit(StoreEvent::Connection(id.clone()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// What is wrong with the connection files, a line each.
    pub fn problems(&self) -> Vec<String> {
        self.problems.iter().flatten().cloned().collect()
    }

    // ---- reading --------------------------------------------------------

    fn entry(&self, id: &ConnectionId) -> Option<&Entry> {
        self.entries.iter().find(|e| &e.id == id)
    }

    fn entry_mut(&mut self, id: &ConnectionId) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| &e.id == id)
    }

    /// Every connection, the workspace's first, each file's in its order.
    pub fn connections(&self) -> Vec<ConnectionInfo> {
        self.entries.iter().map(Entry::info).collect()
    }

    pub fn info(&self, id: &ConnectionId) -> Option<ConnectionInfo> {
        self.entry(id).map(Entry::info)
    }

    pub fn state(&self, id: &ConnectionId) -> Option<&ConnectionState> {
        self.entry(id).map(|e| &e.state)
    }

    /// The catalog last read, or the cache's before a connect.
    pub fn catalog(&self, id: &ConnectionId) -> Option<Arc<Catalog>> {
        self.entry(id)?.catalog.clone()
    }

    /// The connection as its file has it.
    #[allow(dead_code)] // for the console (step 5)
    pub fn connection(&self, id: &ConnectionId) -> Option<&Connection> {
        self.entry(id).map(|e| &e.connection)
    }

    // ---- connecting -----------------------------------------------------

    /// Opens a connection (nothing where it is open or opening), then
    /// reads its catalog.
    pub fn connect(&mut self, id: &ConnectionId, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        if entry.live.is_some() || entry.state == ConnectionState::Connecting {
            return;
        }
        entry.state = ConnectionState::Connecting;
        entry.read_error = None;
        cx.emit(StoreEvent::Connection(id.clone()));
        cx.notify();
        self.begin(id, Purpose::Connect, None, cx);
    }

    /// Test Connection: on an open connection one small query, else a
    /// connect that is closed again; the answer is [`StoreEvent::Tested`].
    pub fn test(&mut self, id: &ConnectionId, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        if let Some(live) = &mut entry.live {
            // Opening: its result will say.
            if live.opened {
                live.pinging = true;
                live.worker.ping();
            }
        } else if entry.test.is_none() && entry.asking.is_none() {
            self.begin(id, Purpose::Test, None, cx);
        }
    }

    /// The server a connection's files name now, with the user from where
    /// it is written (the per-user file, else the URL).
    fn server(&self, id: &ConnectionId) -> Option<ServerTarget> {
        let files = self.files(id.scope)?;
        let entry = self.entry(id)?;
        match entry.connection.target(&files.root, Some(&entry.local)) {
            Ok(Target::Server(server)) => Some(*server),
            _ => None,
        }
    }

    /// Whose password the keyring keeps for this connection
    /// ([`secrets::keyring_account`]).
    fn account(&self, id: &ConnectionId) -> Option<String> {
        self.server(id)
            .map(|server| secrets::keyring_account(&server))
    }

    /// The step before a connect: the password from where it is kept, or
    /// the prompt. `refused` is what the server said to the last one.
    fn begin(
        &mut self,
        id: &ConnectionId,
        purpose: Purpose,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.entry(id) else {
            return;
        };
        let auth = effective_auth(&entry.connection.driver, &entry.local);
        let save = entry.local.save_password;
        let remembered = self.memory.get(&id.key).map(str::to_string);
        if !consults_keyring(auth, save, remembered.is_some()) {
            self.decide(
                id,
                purpose,
                remembered,
                Keyring::Unavailable,
                false,
                refused,
                cx,
            );
            return;
        }
        let account = self.account(id).unwrap_or_default();
        let read = cx.read_credentials(&secrets::keyring_url(&id.key));
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            let (keyring, works) = match read.await {
                Ok(entry) => {
                    let entry = entry.map(|(kept_for, password)| {
                        (kept_for, String::from_utf8_lossy(&password).into_owned())
                    });
                    (secrets::found_in_keyring(entry, &account), true)
                }
                Err(_) => (Keyring::Unavailable, false),
            };
            let _ = this.update(cx, |this, cx| {
                this.decide(&id, purpose, None, keyring, works, refused, cx)
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn decide(
        &mut self,
        id: &ConnectionId,
        purpose: Purpose,
        remembered: Option<String>,
        keyring: Keyring,
        keyring_works: bool,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        // The prompt names the user the server will be asked for.
        let user = self.server(id).and_then(|server| server.user);
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        // Disconnected meanwhile.
        if purpose == Purpose::Connect && entry.state != ConnectionState::Connecting {
            return;
        }
        entry.keyring_works = keyring_works;
        let auth = effective_auth(&entry.connection.driver, &entry.local);
        let save = entry.local.save_password;
        let step = secrets::before_connect(auth, save, remembered.as_deref(), &keyring);
        match step {
            Step::Connect(password) => {
                let source = match (&password, &remembered, &keyring) {
                    (None, _, _) => Source::None,
                    (Some(_), Some(_), _) => Source::Memory,
                    (Some(_), None, _) => Source::Keyring,
                };
                self.open(id, purpose, password, source, cx);
            }
            Step::Ask { can_save } => {
                entry.asking = Some(purpose);
                let keep = if can_save {
                    secrets::after_connect(save, keyring_works)
                } else {
                    Keep::Nowhere
                };
                cx.emit(StoreEvent::Password {
                    connection: id.clone(),
                    name: shown_name(&entry.connection),
                    user,
                    keep,
                    refused,
                });
            }
        }
    }

    /// The prompt's answer: connect with `password`; `keep` is whether to
    /// keep it where `savePassword` says once the server took it.
    pub fn password_entered(
        &mut self,
        id: &ConnectionId,
        password: String,
        keep: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(purpose) = self.entry_mut(id).and_then(|e| e.asking.take()) else {
            return;
        };
        self.open(id, purpose, Some(password), Source::Typed { keep }, cx);
    }

    /// The prompt was closed without a password: nothing connects.
    pub fn password_cancelled(&mut self, id: &ConnectionId, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        if entry.asking.take() == Some(Purpose::Connect) {
            entry.state = ConnectionState::Disconnected;
            self.fail_queued(id, "no password was given", cx);
            cx.emit(StoreEvent::Connection(id.clone()));
            cx.notify();
        }
    }

    /// Starts the worker.
    fn open(
        &mut self,
        id: &ConnectionId,
        purpose: Purpose,
        password: Option<String>,
        source: Source,
        cx: &mut Context<Self>,
    ) {
        let Some(files) = self.files(id.scope) else {
            return;
        };
        self.next_serial += 1;
        let serial = self.next_serial;
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        let target = match entry.connection.target(&files.root, Some(&entry.local)) {
            Ok(target) => target,
            Err(e) => {
                self.refused(id, purpose, e, cx);
                return;
            }
        };
        let account = match &target {
            Target::Server(server) => Some(secrets::keyring_account(server)),
            _ => None,
        };
        let mut options = entry.connection.options.clone();
        options.transactions = entry.mode;
        let open = Open {
            driver: entry.connection.driver.clone(),
            target,
            options,
            auth: effective_auth(&entry.connection.driver, &entry.local),
            password: password.clone(),
            home: Some(files.root.clone()),
        };
        let (tx, rx) = unbounded::<()>();
        let worker = Worker::spawn(open, move || {
            let _ = tx.unbounded_send(());
        });
        let live = Live {
            serial,
            purpose,
            worker,
            opened: false,
            password,
            account,
            source,
            reads: HashMap::new(),
            runs: HashMap::new(),
            fetches: HashMap::new(),
            counts: HashMap::new(),
            ends: HashMap::new(),
            pinging: false,
            _pump: Self::pump(rx, id.clone(), serial, cx),
        };
        match purpose {
            Purpose::Connect => entry.live = Some(live),
            Purpose::Test => entry.test = Some(live),
        }
    }

    /// A connect that could not start, or that the database refused.
    fn refused(
        &mut self,
        id: &ConnectionId,
        purpose: Purpose,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        match purpose {
            Purpose::Test => {
                entry.test = None;
                let name = shown_name(&entry.connection);
                cx.emit(StoreEvent::Tested {
                    connection: id.clone(),
                    name,
                    result: Err(message),
                });
            }
            Purpose::Connect => {
                entry.live = None;
                cx.emit(StoreEvent::Opened {
                    connection: id.clone(),
                    name: shown_name(&entry.connection),
                    result: Err(error(&message)),
                });
                entry.state = ConnectionState::Failed(message.clone());
                self.fail_queued(id, &message, cx);
                cx.emit(StoreEvent::Connection(id.clone()));
                cx.notify();
            }
        }
    }

    fn pump(
        mut rx: UnboundedReceiver<()>,
        id: ConnectionId,
        serial: u64,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                if this
                    .update(cx, |this, cx| this.drain(&id, serial, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    /// Takes what a worker has to say.
    fn drain(&mut self, id: &ConnectionId, serial: u64, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        let live = [&mut entry.live, &mut entry.test]
            .into_iter()
            .flatten()
            .find(|live| live.serial == serial);
        let Some(live) = live else {
            return;
        };
        let purpose = live.purpose;
        for event in live.worker.poll() {
            match (purpose, event) {
                (_, Event::Opened(result)) => self.opened(id, purpose, result, cx),
                (Purpose::Test, _) => {}
                (
                    _,
                    Event::Ran {
                        id: run,
                        result,
                        took,
                    },
                ) => {
                    let request = self
                        .entry_mut(id)
                        .and_then(|e| e.live.as_mut())
                        .and_then(|live| live.runs.remove(&run));
                    if let Some(request) = request {
                        cx.emit(StoreEvent::Ran {
                            request,
                            connection: id.clone(),
                            result,
                            took,
                        });
                    }
                    cx.emit(StoreEvent::Connection(id.clone()));
                }
                (
                    _,
                    Event::Introspected {
                        id: read, result, ..
                    },
                ) => self.introspected(id, read, result, cx),
                (_, Event::Pinged(result)) => {
                    let Some(entry) = self.entry_mut(id) else {
                        continue;
                    };
                    let asked = entry
                        .live
                        .as_mut()
                        .is_some_and(|live| std::mem::take(&mut live.pinging));
                    if asked {
                        let server = entry.server.clone().unwrap_or_default();
                        cx.emit(StoreEvent::Tested {
                            connection: id.clone(),
                            name: shown_name(&entry.connection),
                            result: result.map(|took| (server, took)).map_err(|e| e.to_string()),
                        });
                    }
                }
                (
                    _,
                    Event::Ended {
                        id: end,
                        result,
                        took,
                    },
                ) => {
                    let ended = self
                        .entry_mut(id)
                        .and_then(|e| e.live.as_mut())
                        .and_then(|live| live.ends.remove(&end));
                    if let Some((request, commit)) = ended {
                        cx.emit(StoreEvent::Ended {
                            request,
                            connection: id.clone(),
                            commit,
                            result,
                            took,
                        });
                    }
                    cx.emit(StoreEvent::Connection(id.clone()));
                }
                (_, Event::Notice { id: of, notice }) => {
                    let Some(live) = self.entry(id).and_then(|e| e.live.as_ref()) else {
                        continue;
                    };
                    // A catalog read's notices are nobody's to see.
                    if live.reads.contains_key(&of) {
                        continue;
                    }
                    let request = live
                        .runs
                        .get(&of)
                        .or_else(|| live.fetches.get(&of))
                        .or_else(|| live.counts.get(&of))
                        .copied()
                        .or_else(|| live.ends.get(&of).map(|(request, _)| *request));
                    if request.is_some() || of == 0 {
                        cx.emit(StoreEvent::Notice {
                            connection: id.clone(),
                            request,
                            notice,
                        });
                    }
                }
                (_, Event::Transaction { mode, state }) => {
                    let Some(entry) = self.entry_mut(id) else {
                        continue;
                    };
                    if (entry.mode, entry.transaction) != (mode, state) {
                        let mode_changed = entry.mode != mode;
                        entry.mode = mode;
                        entry.transaction = state;
                        cx.emit(StoreEvent::Transaction {
                            connection: id.clone(),
                            mode,
                            state,
                            mode_changed,
                        });
                        cx.emit(StoreEvent::Connection(id.clone()));
                    }
                }
                (
                    _,
                    Event::Fetched {
                        id: fetch,
                        result,
                        took,
                    },
                ) => {
                    let request = self
                        .entry_mut(id)
                        .and_then(|e| e.live.as_mut())
                        .and_then(|live| live.fetches.remove(&fetch));
                    if let Some(request) = request {
                        cx.emit(StoreEvent::Fetched {
                            request,
                            connection: id.clone(),
                            result,
                            took,
                        });
                    }
                    cx.emit(StoreEvent::Connection(id.clone()));
                }
                (
                    _,
                    Event::Counted {
                        id: count,
                        result,
                        took,
                    },
                ) => {
                    let request = self
                        .entry_mut(id)
                        .and_then(|e| e.live.as_mut())
                        .and_then(|live| live.counts.remove(&count));
                    if let Some(request) = request {
                        cx.emit(StoreEvent::Counted {
                            request,
                            connection: id.clone(),
                            result,
                            took,
                        });
                    }
                    cx.emit(StoreEvent::Connection(id.clone()));
                }
                (_, Event::RolledBack) => {
                    if let Some(entry) = self.entry(id) {
                        cx.emit(StoreEvent::RolledBack {
                            connection: id.clone(),
                            name: shown_name(&entry.connection),
                        });
                    }
                }
                (_, Event::Closed(reason)) => {
                    let Some(entry) = self.entry_mut(id) else {
                        continue;
                    };
                    let live = entry.live.take();
                    entry.transaction = TransactionState::Idle;
                    let name = shown_name(&entry.connection);
                    cx.emit(StoreEvent::Closed {
                        connection: id.clone(),
                        name,
                        reason: reason.clone(),
                    });
                    let entry = self.entry_mut(id).expect("found above");
                    entry.state = state_after_close(&reason);
                    let message = match &entry.state {
                        ConnectionState::Failed(message) => message.clone(),
                        _ => "the connection was closed".to_string(),
                    };
                    self.fail_runs(id, live, &message, cx);
                    cx.emit(StoreEvent::Connection(id.clone()));
                }
                (
                    _,
                    Event::Applied {
                        id: run,
                        result,
                        took,
                    },
                ) => {
                    let request = self
                        .entry_mut(id)
                        .and_then(|e| e.live.as_mut())
                        .and_then(|live| live.runs.remove(&run));
                    if let Some(request) = request {
                        cx.emit(AppliedEvent {
                            request,
                            connection: id.clone(),
                            result,
                            took,
                        });
                    }
                    cx.emit(StoreEvent::Connection(id.clone()));
                }
                // What a later step of the pack adds to a worker's events.
                #[allow(unreachable_patterns)]
                _ => {}
            }
        }
        cx.notify();
    }

    fn opened(
        &mut self,
        id: &ConnectionId,
        purpose: Purpose,
        result: Result<(ServerInfo, Duration), weep_db::Error>,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        let slot = match purpose {
            Purpose::Connect => &mut entry.live,
            Purpose::Test => &mut entry.test,
        };
        let Some(live) = slot else {
            return;
        };
        let (password, source) = (live.password.clone(), live.source.clone());
        let account = live.account.clone().unwrap_or_default();
        let auth = effective_auth(&entry.connection.driver, &entry.local);
        let save = entry.local.save_password;
        let keyring_works = entry.keyring_works;
        match result {
            Ok((info, took)) => {
                // The server took the password: keep a typed one.
                if let (Some(password), Source::Typed { keep: true }) = (&password, &source) {
                    match secrets::after_connect(save, keyring_works) {
                        Keep::Keyring => cx
                            .write_credentials(
                                &secrets::keyring_url(&id.key),
                                &account,
                                password.as_bytes(),
                            )
                            .detach(),
                        Keep::Memory => self.memory.remember(&id.key, password),
                        Keep::Nowhere => {}
                    }
                }
                let Some(entry) = self.entry_mut(id) else {
                    return;
                };
                match purpose {
                    Purpose::Test => {
                        entry.test = None;
                        cx.emit(StoreEvent::Tested {
                            connection: id.clone(),
                            name: shown_name(&entry.connection),
                            result: Ok((info, took)),
                        });
                    }
                    Purpose::Connect => {
                        cx.emit(StoreEvent::Opened {
                            connection: id.clone(),
                            name: shown_name(&entry.connection),
                            result: Ok((info.clone(), took)),
                        });
                        entry.state = ConnectionState::Connected;
                        entry.server = Some(info.clone());
                        let schemas = entry.local.schemas.clone();
                        let queued = std::mem::take(&mut entry.queued);
                        if let Some(live) = &mut entry.live {
                            live.opened = true;
                            live.password = None;
                            let read = live.worker.introspect(&schemas);
                            live.reads.insert(
                                read,
                                Read {
                                    follow: false,
                                    by_hand: false,
                                },
                            );
                            for (request, sql, limit, key) in queued {
                                let run = match key {
                                    Some(key) => live.worker.run_kept(key, &sql, limit),
                                    None => live.worker.run(&sql, limit),
                                };
                                live.runs.insert(run, request);
                            }
                        }
                        // What the server said it is, for the tree before
                        // the next connect.
                        self.write_local(id, |local| {
                            let changed = local.server.as_ref() != Some(&info);
                            local.server = Some(info);
                            changed
                        });
                        cx.emit(StoreEvent::Connection(id.clone()));
                    }
                }
            }
            Err(e) => {
                *slot = None;
                if e.kind == ErrorKind::Auth && auth == Auth::Password {
                    // Forget what the server refused, then ask.
                    let refused = Some(e.to_string());
                    match source {
                        Source::Memory => self.memory.forget(&id.key),
                        Source::Keyring => {
                            // The keyring is asked again only once its
                            // entry is gone: read while it goes, it gave
                            // the refused password once more or failed
                            // (and the prompt then offered no keyring).
                            let delete = cx.delete_credentials(&secrets::keyring_url(&id.key));
                            let id = id.clone();
                            cx.spawn(async move |this, cx| {
                                // An entry that would not go is not tried
                                // again: the prompt, with nothing to keep.
                                let gone = delete.await.is_ok();
                                let _ = this.update(cx, |this, cx| {
                                    if gone {
                                        this.begin(&id, purpose, refused, cx)
                                    } else {
                                        let none = Keyring::Unavailable;
                                        this.decide(&id, purpose, None, none, false, refused, cx)
                                    }
                                });
                            })
                            .detach();
                            return;
                        }
                        Source::Typed { .. } | Source::None => {}
                    }
                    self.begin(id, purpose, refused, cx);
                } else {
                    self.refused(id, purpose, e.to_string(), cx);
                }
            }
        }
    }

    fn introspected(
        &mut self,
        id: &ConnectionId,
        read: u64,
        result: Result<Catalog, weep_db::Error>,
        cx: &mut Context<Self>,
    ) {
        let config = self.config_dir.clone();
        let root = self.files(id.scope).map(|files| files.root);
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        let Some(live) = &mut entry.live else {
            return;
        };
        let Some(Read { follow, by_hand }) = live.reads.remove(&read) else {
            return;
        };
        let mut chose = None;
        match result {
            Ok(later) => {
                // A schema the user had only named is loaded now: the
                // choice is written, so it is loaded at the next connect
                // without the cache.
                let before = entry
                    .catalog
                    .as_deref()
                    .map(loaded_keys)
                    .unwrap_or_default();
                let catalog = match &entry.catalog {
                    Some(known) => {
                        if follow {
                            let again = left_behind(known, &later);
                            if !again.is_empty() {
                                let read = live.worker.introspect(&again);
                                live.reads.insert(
                                    read,
                                    Read {
                                        follow: false,
                                        by_hand: false,
                                    },
                                );
                            }
                        }
                        known.refreshed(later)
                    }
                    None => later,
                };
                let after = loaded_keys(&catalog);
                if by_hand && after.iter().any(|key| !before.contains(key)) {
                    chose = Some(after);
                }
                entry.catalog = Some(Arc::new(catalog.clone()));
                entry.cached = false;
                entry.read_error = None;
                // The cache follows every read.
                if let (Some(config), Some(root)) = (config, root) {
                    let cached = Cached::new(&root, &id.key, entry.server.clone(), catalog);
                    cx.background_spawn(async move {
                        if let Err(e) = cached.store(&config) {
                            eprintln!("weep: database cache: {e}");
                        }
                    })
                    .detach();
                }
            }
            Err(e) if e.kind == ErrorKind::Cancelled => {}
            Err(e) => entry.read_error = Some(e.to_string()),
        }
        if let Some(keys) = chose {
            self.write_local(id, |local| {
                let changed = local.schemas != keys;
                local.schemas = keys;
                changed
            });
        }
        cx.emit(StoreEvent::Connection(id.clone()));
    }

    /// Changes the user's part of a connection in its per-user file (the
    /// `.local` twin), when `change` says it changed something. A file that
    /// does not parse is not written over.
    fn write_local(&mut self, id: &ConnectionId, change: impl FnOnce(&mut Local) -> bool) {
        let Some(files) = self.files(id.scope) else {
            return;
        };
        let Ok(mut connections) = Connections::load(&files) else {
            return;
        };
        let mut local = connections.local(&id.key).cloned().unwrap_or_default();
        if !change(&mut local) {
            return;
        }
        connections.set_local(&id.key, local.clone());
        // The per-user file alone: the shared one is the user's writing.
        if let Err(e) = connections.save_local(&files) {
            eprintln!("weep: connections: {e}");
            return;
        }
        if let Some(entry) = self.entry_mut(id) {
            entry.local = local;
        }
        // Its own write is no change from outside. What it left out (a
        // password written into the user's part) is no longer a problem.
        self.stamps = self.read_stamps();
        if let Ok(written) = Connections::load(&files) {
            let ix = match id.scope {
                Scope::Workspace => 0,
                Scope::User => 1,
            };
            self.problems[ix] = problems(&written);
        }
    }

    /// Ends the statements of a connection that is gone with an error.
    fn fail_runs(
        &mut self,
        id: &ConnectionId,
        live: Option<Live>,
        message: &str,
        cx: &mut Context<Self>,
    ) {
        let mut pages: Vec<(RequestId, bool)> = Vec::new();
        let (mut requests, mut ends): (Vec<RequestId>, Vec<(RequestId, bool)>) = live
            .map(|live| {
                pages.extend(live.fetches.into_values().map(|r| (r, true)));
                pages.extend(live.counts.into_values().map(|r| (r, false)));
                (
                    live.runs.into_values().collect(),
                    live.ends.into_values().collect(),
                )
            })
            .unwrap_or_default();
        requests.sort();
        ends.sort();
        pages.sort();
        for (request, fetch) in pages {
            let connection = id.clone();
            cx.emit(if fetch {
                StoreEvent::Fetched {
                    request,
                    connection,
                    result: Err(error(message)),
                    took: Duration::ZERO,
                }
            } else {
                StoreEvent::Counted {
                    request,
                    connection,
                    result: Err(error(message)),
                    took: Duration::ZERO,
                }
            });
        }
        for (request, commit) in ends {
            cx.emit(StoreEvent::Ended {
                request,
                connection: id.clone(),
                commit,
                result: Err(error(message)),
                took: Duration::ZERO,
            });
        }
        for request in requests {
            cx.emit(StoreEvent::Ran {
                request,
                connection: id.clone(),
                result: Err(error(message)),
                took: Duration::ZERO,
            });
        }
        self.fail_queued(id, message, cx);
    }

    fn fail_queued(&mut self, id: &ConnectionId, message: &str, cx: &mut Context<Self>) {
        let queued = self
            .entry_mut(id)
            .map(|e| std::mem::take(&mut e.queued))
            .unwrap_or_default();
        for (request, _, _, _) in queued {
            cx.emit(StoreEvent::Ran {
                request,
                connection: id.clone(),
                result: Err(error(message)),
                took: Duration::ZERO,
            });
        }
    }

    /// Closes a connection now: the running statement is stopped, and what
    /// was queued ends with an error.
    pub fn disconnect(&mut self, id: &ConnectionId, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        let live = entry.live.take();
        entry.asking = None;
        if let Some(live) = &live {
            live.worker.cancel();
            live.worker.close();
            // The worker rolls it back once it is gone from here: say so.
            if live.opened && entry.transaction != TransactionState::Idle {
                cx.emit(StoreEvent::RolledBack {
                    connection: id.clone(),
                    name: shown_name(&entry.connection),
                });
            }
            if live.opened {
                cx.emit(StoreEvent::Closed {
                    connection: id.clone(),
                    name: shown_name(&entry.connection),
                    reason: Closed::Asked,
                });
            }
        }
        entry.transaction = TransactionState::Idle;
        entry.state = ConnectionState::Disconnected;
        self.fail_runs(id, live, "the connection was closed", cx);
        cx.emit(StoreEvent::Connection(id.clone()));
        cx.notify();
    }

    // ---- on an open connection ------------------------------------------

    /// Queues one statement; its result is a [`StoreEvent::Ran`] with the
    /// id returned. A connection that is not open is opened first. `None`:
    /// there is no such connection.
    #[allow(dead_code)] // for the console and the grid (steps 5 and 6)
    pub fn run(
        &mut self,
        id: &ConnectionId,
        sql: &str,
        limit: usize,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        self.run_keeping(id, None, sql, limit, cx)
    }

    /// Queues one statement as [`DatabaseStore::run`] does, its result kept
    /// under `key` past the first page (one key per result tab; a run under
    /// a key replaces what it kept).
    pub fn run_kept(
        &mut self,
        id: &ConnectionId,
        key: u64,
        sql: &str,
        limit: usize,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        self.run_keeping(id, Some(key), sql, limit, cx)
    }

    fn run_keeping(
        &mut self,
        id: &ConnectionId,
        key: Option<u64>,
        sql: &str,
        limit: usize,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        self.next_request += 1;
        let request = RequestId(self.next_request);
        let entry = self.entry_mut(id)?;
        match &mut entry.live {
            Some(live) if live.opened => {
                let run = match key {
                    Some(key) => live.worker.run_kept(key, sql, limit),
                    None => live.worker.run(sql, limit),
                };
                live.runs.insert(run, request);
                cx.emit(StoreEvent::Connection(id.clone()));
                cx.notify();
            }
            _ => {
                entry.queued.push((request, sql.to_string(), limit, key));
                self.connect(id, cx);
            }
        }
        Some(request)
    }

    /// Rows `from..from + limit` of the result kept under `key`; the answer
    /// is a [`StoreEvent::Fetched`]. `None`: the connection is not open
    /// (it kept nothing then).
    pub fn fetch(
        &mut self,
        id: &ConnectionId,
        key: u64,
        from: usize,
        limit: usize,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        self.next_request += 1;
        let request = RequestId(self.next_request);
        let live = self
            .entry_mut(id)?
            .live
            .as_mut()
            .filter(|live| live.opened)?;
        let fetch = live.worker.fetch(key, from, limit);
        live.fetches.insert(fetch, request);
        cx.emit(StoreEvent::Connection(id.clone()));
        cx.notify();
        Some(request)
    }

    /// The row count of the result kept under `key`; the answer is a
    /// [`StoreEvent::Counted`]. `None`: the connection is not open.
    pub fn count(
        &mut self,
        id: &ConnectionId,
        key: u64,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        self.next_request += 1;
        let request = RequestId(self.next_request);
        let live = self
            .entry_mut(id)?
            .live
            .as_mut()
            .filter(|live| live.opened)?;
        let count = live.worker.count(key);
        live.counts.insert(count, request);
        cx.emit(StoreEvent::Connection(id.clone()));
        cx.notify();
        Some(request)
    }

    /// Closes the result kept under `key` (its tab closed or ran again
    /// elsewhere); nothing answers.
    pub fn discard(&mut self, id: &ConnectionId, key: u64) {
        if let Some(live) = self.entry(id).and_then(|e| e.live.as_ref()) {
            live.worker.discard(key);
        }
    }

    /// Queues a grid's changes, as statements run in one transaction
    /// (`weep_db::edit::submit`); the answer is an [`AppliedEvent`]. `None`:
    /// the connection is not open (the grid's changes stay pending).
    pub fn apply(
        &mut self,
        id: &ConnectionId,
        statements: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        self.next_request += 1;
        let request = RequestId(self.next_request);
        let live = self
            .entry_mut(id)?
            .live
            .as_mut()
            .filter(|live| live.opened)?;
        // Kept with the runs: busy while it runs, ended with them when the
        // connection goes.
        let run = live.worker.apply(statements);
        live.runs.insert(run, request);
        cx.emit(StoreEvent::Connection(id.clone()));
        cx.notify();
        Some(request)
    }

    fn end(
        &mut self,
        id: &ConnectionId,
        commit: bool,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        self.next_request += 1;
        let request = RequestId(self.next_request);
        let live = self
            .entry_mut(id)?
            .live
            .as_mut()
            .filter(|live| live.opened)?;
        let end = if commit {
            live.worker.commit()
        } else {
            live.worker.rollback()
        };
        live.ends.insert(end, (request, commit));
        cx.emit(StoreEvent::Connection(id.clone()));
        cx.notify();
        Some(request)
    }

    /// Commits the open transaction, after what is queued; the answer is a
    /// [`StoreEvent::Ended`]. `None`: the connection is not open.
    pub fn commit(&mut self, id: &ConnectionId, cx: &mut Context<Self>) -> Option<RequestId> {
        self.end(id, true, cx)
    }

    /// Rolls the open transaction back; as [`DatabaseStore::commit`].
    pub fn rollback(&mut self, id: &ConnectionId, cx: &mut Context<Self>) -> Option<RequestId> {
        self.end(id, false, cx)
    }

    /// Changes the transaction mode of an open connection (refused by the
    /// session while a transaction is open); the answer is a
    /// [`StoreEvent::Transaction`] where it changed. On a closed connection
    /// the mode is kept for the next connect of this run.
    pub fn set_transactions(
        &mut self,
        id: &ConnectionId,
        mode: Transactions,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        match entry.live.as_ref().filter(|live| live.opened) {
            Some(live) => live.worker.set_transactions(mode),
            None => {
                if entry.mode != mode {
                    entry.mode = mode;
                    let state = entry.transaction;
                    cx.emit(StoreEvent::Transaction {
                        connection: id.clone(),
                        mode,
                        state,
                        mode_changed: true,
                    });
                    cx.emit(StoreEvent::Connection(id.clone()));
                    cx.notify();
                }
            }
        }
    }

    /// The transaction mode and whether a transaction is open.
    #[allow(dead_code)] // `ConnectionInfo` carries both; for a caller with an id alone
    pub fn transaction(&self, id: &ConnectionId) -> Option<(Transactions, TransactionState)> {
        self.entry(id).map(|e| (e.mode, e.transaction))
    }

    /// Closes a connection once what is queued has run (a commit asked just
    /// before); its [`StoreEvent::Closed`] says when.
    pub fn close_when_done(&mut self, id: &ConnectionId) {
        if let Some(live) = self.entry(id).and_then(|e| e.live.as_ref()) {
            live.worker.close();
        }
    }

    /// Stops what the connection is running (a statement or a catalog
    /// read; those queued behind it still run). A connect that has not
    /// answered yet is given up.
    pub fn cancel(&mut self, id: &ConnectionId, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        let opened = entry.live.as_ref().is_some_and(|live| live.opened);
        if opened {
            if let Some(live) = &entry.live {
                live.worker.cancel();
            }
        } else if entry.state == ConnectionState::Connecting {
            self.disconnect(id, cx);
        }
    }

    /// Reads the catalog again: one schema (by `Schema::key`), or with
    /// `None` what the connection's `schemas` choose and then every schema
    /// loaded by hand. A connection that is not open is opened, which reads
    /// it.
    pub fn refresh(&mut self, id: &ConnectionId, schema: Option<&str>, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(id) else {
            return;
        };
        let schemas = match schema {
            Some(key) => vec![key.to_string()],
            None => entry.local.schemas.clone(),
        };
        match &mut entry.live {
            Some(live) if live.opened => {
                let read = live.worker.introspect(&schemas);
                live.reads.insert(
                    read,
                    Read {
                        follow: schema.is_none(),
                        by_hand: schema.is_some(),
                    },
                );
                cx.emit(StoreEvent::Connection(id.clone()));
                cx.notify();
            }
            Some(_) => {}
            None => self.connect(id, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_db::catalog::Schema;

    fn schema(name: &str, loaded: bool) -> Schema {
        Schema {
            name: name.to_string(),
            loaded,
            ..Schema::default()
        }
    }

    #[test]
    fn a_file_database_takes_no_password() {
        let local = Local::default();
        assert_eq!(local.auth, Auth::Password);
        assert_eq!(effective_auth(&Driver::Sqlite, &local), Auth::None);
        assert_eq!(effective_auth(&Driver::Duckdb, &local), Auth::None);
        assert_eq!(effective_auth(&Driver::Postgresql, &local), Auth::Password);
        let pgpass = Local {
            auth: Auth::Pgpass,
            ..Local::default()
        };
        assert_eq!(effective_auth(&Driver::Postgresql, &pgpass), Auth::Pgpass);
    }

    #[test]
    fn the_keyring_is_asked_only_for_a_password_kept_forever() {
        use SavePassword::*;
        assert!(consults_keyring(Auth::Password, Forever, false));
        // Held in memory already.
        assert!(!consults_keyring(Auth::Password, Forever, true));
        assert!(!consults_keyring(Auth::Password, UntilRestart, false));
        assert!(!consults_keyring(Auth::Password, Never, false));
        assert!(!consults_keyring(Auth::None, Forever, false));
        assert!(!consults_keyring(Auth::Pgpass, Forever, false));
    }

    #[test]
    fn a_lost_connection_keeps_the_database_s_words() {
        assert_eq!(
            state_after_close(&Closed::Asked),
            ConnectionState::Disconnected
        );
        assert_eq!(
            state_after_close(&Closed::Idle),
            ConnectionState::Disconnected
        );
        let lost = Closed::Lost(weep_db::Error {
            message: "server closed the connection".into(),
            code: Some("57P01".into()),
            ..weep_db::Error::default()
        });
        assert_eq!(
            state_after_close(&lost),
            ConnectionState::Failed("[57P01] server closed the connection".into())
        );
    }

    #[test]
    fn a_refresh_reads_again_what_was_loaded_by_hand() {
        let before = Catalog {
            schemas: vec![
                schema("public", true),
                schema("pg_catalog", true),
                schema("audit", false),
                schema("gone", true),
            ],
        };
        let after = Catalog {
            schemas: vec![
                schema("public", true),
                schema("pg_catalog", false),
                schema("audit", false),
                schema("new", false),
            ],
        };
        assert_eq!(left_behind(&before, &after), vec!["pg_catalog".to_string()]);
        assert!(left_behind(&after, &after).is_empty());
    }

    #[test]
    fn the_choice_kept_is_the_loaded_schemas() {
        let catalog = Catalog {
            schemas: vec![
                schema("public", true),
                schema("pg_catalog", false),
                schema("audit", true),
            ],
        };
        assert_eq!(loaded_keys(&catalog), ["public", "audit"]);
    }

    #[test]
    fn an_open_connection_is_told_only_of_what_its_connect_uses() {
        let shop: Connection = serde_json::from_str(
            r#"{"name": "shop", "driver": "postgresql", "host": "db", "port": 5432}"#,
        )
        .unwrap();
        let local = Local::default();
        assert!(!changes_the_connect(&shop, &local, &shop, &local));
        let moved: Connection = serde_json::from_str(
            r#"{"name": "shop", "driver": "postgresql", "host": "db2", "port": 5432}"#,
        )
        .unwrap();
        assert!(changes_the_connect(&shop, &local, &moved, &local));
        // What WEEP writes itself is no change to the connect.
        let written = Local {
            schemas: vec!["public".into()],
            server: Some(ServerInfo::default()),
            ..Local::default()
        };
        assert!(!changes_the_connect(&shop, &local, &shop, &written));
        let user = Local {
            user: Some("ann".into()),
            ..Local::default()
        };
        assert!(changes_the_connect(&shop, &local, &shop, &user));
    }

    #[test]
    fn connections_are_listed_once_and_only_with_a_key() {
        let shared = weep_db::SharedFile::parse(
            r#"{"connections": [
                {"name": "shop", "driver": "sqlite", "file": "shop.db"},
                {"driver": "sqlite", "file": "x.db"},
                {"name": "shop", "driver": "duckdb", "file": "lake.duckdb"},
                {"id": "7", "name": "pg", "driver": "postgresql", "host": "db"}
            ]}"#,
        )
        .unwrap();
        let local =
            weep_db::LocalFile::parse(r#"{"connections": {"7": {"user": "ada"}}}"#).unwrap();
        let connections = Connections { shared, local };
        let listed = listed(&connections);
        let keys: Vec<&str> = listed.iter().map(|(c, _)| c.key()).collect();
        assert_eq!(keys, ["shop", "7"]);
        assert_eq!(listed[0].0.driver, Driver::Sqlite);
        assert_eq!(listed[1].1.user.as_deref(), Some("ada"));
        assert_eq!(shown_name(listed[1].0), "pg");
    }

    #[test]
    fn a_password_in_a_file_is_named_and_never_shown() {
        let shared = weep_db::SharedFile::parse(
            r#"{"connections": [
                {"name": "pg", "driver": "postgresql", "url": "postgresql://ada:hunter2@db/shop"},
                {"name": "old", "driver": "oracle", "host": "db"}
            ]}"#,
        )
        .unwrap();
        let connections = Connections {
            shared,
            local: Default::default(),
        };
        let said = problems(&connections);
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said.iter().any(|line| line.contains("`pg` has a password")));
        assert!(said.iter().any(|line| line.contains("oracle")));
        assert!(said.iter().all(|line| !line.contains("hunter2")));
        // One written into the user's part is named too.
        let connections = Connections {
            shared: weep_db::SharedFile::parse(
                r#"{"connections": [{"id": "a", "name": "pg", "driver": "postgresql", "host": "db"}]}"#,
            )
            .unwrap(),
            local: weep_db::LocalFile::parse(
                r#"{"connections": {"a": {"user": "ada", "password": "hunter2"}}}"#,
            )
            .unwrap(),
        };
        let said = problems(&connections);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("`pg` has a password in the per-user file"));
        assert!(!said[0].contains("hunter2"));
    }
}
