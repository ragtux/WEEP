//! The databases pack's side of the workspace, step 4 (`docs/roadmap.md`):
//! the store of connections (`database_store.rs`, whose top comment is its
//! API for the console and the grid), the Database tool over it
//! (`database_tool.rs`) and the `weep/database/*` actions.
//!
//! - **Quiet until needed** (rule 4 of admission, [`shows`], tested): the
//!   tool is offered (the `+` chooser, Goto's Tools) and its actions are
//!   listed in Goto only in a workspace that holds a `.sql` file, a
//!   database file (`.sqlite`, `.sqlite3`, `.db`, `.duckdb`) or the
//!   connections file `.fleet/weep.connections.json`. Looked at with the
//!   file index and when the connection files change.
//! - **No connection unasked**: the store opens one on Connect, Refresh,
//!   Test Connection or a statement, never by itself.
//! - **The password** is asked in Fleet's confirm dialog with a field
//!   (the form of "Push to a New Remote Branch"), the field painted as
//!   bullets, with a check box only where the password can be kept
//!   (`weep_db::secrets` decides, the store carries it out).
//! - **`weep/database/open-connections`** opens the connections file in the
//!   editor: the workspace's, or WEEP's own where the selected connection is
//!   from there. A workspace without one gets it written on this action
//!   alone ([`skeleton`], tested): a row for each database file found in
//!   the workspace, or one SQLite database in memory as the example (a row
//!   naming a file that is not there would make SQLite create it), with the
//!   format said in the first row's `comment` (the file is JSON and takes
//!   no comment of its own).
//! - **Test Connection** answers in a notification: the database, its
//!   version and the time of one small query, or the database's error.
//!
//! [`DatabaseToolEvent::OpenTable`] (a double click or Enter on a table)
//! shows the table's rows through the console (`workspace/console.rs`),
//! and [`DatabaseToolEvent::Disconnect`] goes through its question about
//! an open transaction.

use super::*;
use crate::database_store::{ConnectionId, DatabaseStore, Scope, StoreEvent};
use crate::database_tool::{DatabaseTool, DatabaseToolEvent, Verb};
use crate::dialog::DialogEvent;
use weep_db::secrets::Keep;
use weep_db::{Connection, Connections, Driver, Files, Local};

/// The store, the tool's view and whether the workspace shows them.
pub(super) struct DatabasesState {
    pub(super) store: Entity<DatabaseStore>,
    pub(super) tool: Entity<DatabaseTool>,
    /// Rule 4: the workspace holds something of a database.
    pub(super) shown: bool,
    /// The workspace holds a file that shows as a table (CSV, TSV).
    tables: bool,
    /// What the files of the last index hold, read off the main thread
    /// with the walk ([`DatabaseFiles::among`]).
    pub(super) files: DatabaseFiles,
    /// The password dialog that is up, and whose it is.
    asking: Option<(ConnectionId, Entity<ConfirmDialog>)>,
}

/// What a workspace's files hold for the database tools: a SQL or
/// database file (rule 4), a file that shows as a table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct DatabaseFiles {
    database: bool,
    tables: bool,
}

impl DatabaseFiles {
    /// Among the files of the root folder itself and the index's `entries`
    /// (a pass over every file: the walk's thread runs it).
    pub(super) fn among(root: &Path, entries: &[String]) -> DatabaseFiles {
        let top = top_files(root);
        let names = top.iter().chain(entries).map(String::as_str);
        DatabaseFiles {
            database: shows(names.clone(), false),
            tables: has_table_file(names),
        }
    }
}

impl DatabasesState {
    pub(super) fn new(root: PathBuf, cx: &mut App) -> DatabasesState {
        let store = cx.new(|cx| DatabaseStore::new(root.clone(), cx));
        let tool = cx.new(|cx| {
            let mut tool = DatabaseTool::new(store.clone(), cx);
            tool.remember_in(root.clone(), cx);
            tool
        });
        DatabasesState {
            store,
            tool,
            shown: false,
            tables: false,
            files: DatabaseFiles::default(),
            asking: None,
        }
    }
}

pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::database_jump_to_tool))
        .on_action(cx.listener(Workspace::database_connect))
        .on_action(cx.listener(Workspace::database_disconnect))
        .on_action(cx.listener(Workspace::database_refresh))
        .on_action(cx.listener(Workspace::database_cancel))
        .on_action(cx.listener(Workspace::database_test_connection))
        .on_action(cx.listener(Workspace::database_copy_name))
        .on_action(cx.listener(Workspace::database_copy_qualified_name))
        .on_action(cx.listener(Workspace::database_open_connections))
}

/// The starts of the pack's action ids, for Goto to leave them out of a
/// workspace that has nothing for them: the database tools', a CSV file's
/// table's, the data grid's.
pub(super) const ACTIONS: &str = "weep/database/";
pub(super) const TABLE_ACTIONS: &str = "weep/csv/";
pub(super) const GRID_ACTIONS: &str = "weep/grid/";

/// Rule 4 for Goto's Actions: the starts of the ids left out. `databases`:
/// the workspace shows the database tools ([`shows`]); `tables`: it holds a
/// CSV or TSV file ([`has_table_file`]). A data grid is a statement's
/// result or such a file's table, so its actions wait for either.
pub fn hidden(databases: bool, tables: bool) -> Vec<&'static str> {
    let mut hidden = Vec::new();
    if !databases {
        hidden.push(ACTIONS);
    }
    if !tables {
        hidden.push(TABLE_ACTIONS);
    }
    if !databases && !tables {
        hidden.push(GRID_ACTIONS);
    }
    hidden
}

/// Whether one of these files can show as a table (`workspace/tables.rs`).
pub fn has_table_file<'a>(files: impl IntoIterator<Item = &'a str>) -> bool {
    files
        .into_iter()
        .any(|name| weep_db::csv::is_table_file(Path::new(name)))
}

/// The driver of a database file, by its name: `.sqlite`, `.sqlite3` and
/// `.db` are SQLite's, `.duckdb` DuckDB's.
pub fn database_file(name: &str) -> Option<Driver> {
    let extension = Path::new(name).extension()?.to_str()?;
    match extension.to_ascii_lowercase().as_str() {
        "sqlite" | "sqlite3" | "db" => Some(Driver::Sqlite),
        "duckdb" => Some(Driver::Duckdb),
        _ => None,
    }
}

fn is_sql(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("sql"))
}

/// Rule 4 for the database tools: whether a workspace with these files
/// shows them. `connections_file`: it has `.fleet/weep.connections.json`.
pub fn shows<'a>(files: impl IntoIterator<Item = &'a str>, connections_file: bool) -> bool {
    connections_file
        || files
            .into_iter()
            .any(|name| is_sql(name) || database_file(name).is_some())
}

/// The most database files a new connections file gets rows for.
const SKELETON_ROWS: usize = 8;

/// What the first row's `comment` says in a file WEEP writes.
const SKELETON_COMMENT: &str = "`driver` is sqlite, duckdb or postgresql. A file database has `file` (a path, relative to the workspace, or :memory:), a server `host`, `port` and `database`; either may be one `url` instead. No password goes in this file: WEEP asks for it and keeps it in the system's keyring.";

/// The text of a new connections file for a workspace with these files
/// (paths relative to `root`): a connection per database file among them,
/// or one SQLite database in memory where there is none.
pub fn skeleton<'a>(root: &Path, files: impl IntoIterator<Item = &'a str>) -> String {
    let mut connections = Connections::default();
    let mut found: Vec<(&str, Driver)> = files
        .into_iter()
        .filter_map(|name| Some((name, database_file(name)?)))
        .collect();
    found.sort_by_key(|(name, _)| *name);
    found.dedup_by_key(|(name, _)| *name);
    found.truncate(SKELETON_ROWS);
    for (file, driver) in found {
        let connection = Connection {
            driver,
            file: Some(file.to_string()),
            ..Connection::default()
        };
        connections.add(connection, Local::default(), root);
    }
    if connections.shared.connections.is_empty() {
        let connection = Connection {
            name: "example".to_string(),
            driver: Driver::Sqlite,
            file: Some(weep_db::connections::MEMORY.to_string()),
            ..Connection::default()
        };
        connections.add(connection, Local::default(), root);
    }
    connections.shared.connections[0].comment = Some(SKELETON_COMMENT.to_string());
    connections.shared.to_text()
}

/// The names of the files in `root` itself, which are known before the
/// index is built (and whatever it leaves out, as an ignored `.db`).
fn top_files(root: &Path) -> Vec<String> {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// Test Connection's notification: its title and text.
pub fn tested_words(
    name: &str,
    result: &Result<(weep_db::ServerInfo, Duration), String>,
) -> (String, String) {
    match result {
        Ok((server, took)) => {
            let what = format!("{} {}", server.product, server.version);
            (
                format!("Connected to {name}"),
                format!(
                    "{}, answered in {:.1} ms",
                    what.trim(),
                    took.as_secs_f64() * 1000.
                ),
            )
        }
        Err(error) => (format!("Cannot connect to {name}"), error.clone()),
    }
}

/// The password dialog's check box: where the password would be kept.
pub fn keep_label(keep: Keep) -> Option<&'static str> {
    match keep {
        Keep::Keyring => Some("Save in the system's keyring"),
        Keep::Memory => Some("Remember until WEEP quits"),
        Keep::Nowhere => None,
    }
}

impl Workspace {
    /// The workspace's database connections: what the console and the grid
    /// stand on (`database_store.rs`).
    #[allow(dead_code)]
    pub(crate) fn database_store(&self) -> &Entity<DatabaseStore> {
        &self.databases.store
    }

    pub(super) fn init_databases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.databases.store.clone();
        cx.subscribe(&store, |this, _, event: &StoreEvent, cx| {
            this.on_database_store_event(event, cx)
        })
        .detach();
        let tool = self.databases.tool.clone();
        cx.subscribe_in(&tool, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe(&tool, |this, _, event: &DatabaseToolEvent, cx| {
            this.on_database_tool_event(event, cx)
        })
        .detach();
        // A password dialog that another dialog took the place of was
        // closed without an answer.
        cx.observe_self(|this, cx| this.database_dialog_gone(cx))
            .detach();
        self.databases.files = DatabaseFiles::among(&self.root, self.file_index.entries());
        self.databases_indexed(cx);
    }

    /// The password dialog is no longer the one shown, and nobody answered
    /// it: nothing connects.
    fn database_dialog_gone(&mut self, cx: &mut Context<Self>) {
        let gone = match &self.databases.asking {
            Some((_, asked)) => self.dialog.as_ref() != Some(asked),
            None => false,
        };
        if gone {
            if let Some((id, _)) = self.databases.asking.take() {
                self.databases
                    .store
                    .update(cx, |store, cx| store.password_cancelled(&id, cx));
            }
        }
    }

    /// Looks again at whether the workspace shows the database tools: with
    /// a new file index, and when the connection files change.
    pub(super) fn databases_indexed(&mut self, cx: &mut Context<Self>) {
        let files = self.databases.files;
        let shown = files.database || self.databases.store.read(cx).has_workspace_file();
        let tables = files.tables;
        if shown != self.databases.shown || tables != self.databases.tables {
            self.databases.shown = shown;
            self.databases.tables = tables;
            cx.notify();
        }
    }

    /// Whether the Database tool is offered here (rule 4).
    pub(super) fn offers_databases(&self) -> bool {
        self.databases.shown
    }

    /// The actions Goto leaves out of this workspace.
    pub(super) fn hidden_actions(&self) -> Vec<&'static str> {
        let mut hidden = hidden(self.databases.shown, self.databases.tables);
        // M12: the actions of a tool on a rung no language present has.
        hidden.extend(self.present.hidden_actions());
        hidden
    }

    fn on_database_store_event(&mut self, event: &StoreEvent, cx: &mut Context<Self>) {
        match event {
            StoreEvent::Connections => self.databases_indexed(cx),
            StoreEvent::Password {
                connection,
                name,
                user,
                keep,
                refused,
            } => self.ask_database_password(
                connection.clone(),
                name,
                user.as_deref(),
                *keep,
                refused.clone(),
                cx,
            ),
            StoreEvent::Tested { name, result, .. } => {
                let (title, text) = tested_words(name, result);
                let level = if result.is_ok() {
                    Level::Info
                } else {
                    Level::Error
                };
                self.notify(level, title, Some(text), cx);
            }
            // The console's (`workspace/console.rs`).
            _ => {}
        }
    }

    fn on_database_tool_event(&mut self, event: &DatabaseToolEvent, cx: &mut Context<Self>) {
        match event {
            DatabaseToolEvent::Disconnect(id) => self.disconnect_asking(id, cx),
            // Its rows in a result tab (`workspace/console.rs`).
            DatabaseToolEvent::OpenTable {
                connection,
                schema,
                table,
            } => self.open_table(connection, schema, table, cx),
        }
    }

    /// Fleet's confirm dialog with a field: the password of a connection.
    /// Enter or "Connect" hands it to the store; Escape, the cross or
    /// "Cancel" tells the store nothing connects.
    fn ask_database_password(
        &mut self,
        id: ConnectionId,
        name: &str,
        user: Option<&str>,
        keep: Keep,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let label: SharedString = match user {
            Some(user) if !user.is_empty() => format!("Password of {user}").into(),
            _ => "Password".into(),
        };
        self.confirm(
            format!("Connect to {name}"),
            refused.map(Into::into),
            vec![
                DialogButton::primary("Connect"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            |_, _, _| {},
        );
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        dialog.update(cx, |d, cx| {
            d.set_field(label, "", cx);
            d.mask_field(cx);
            if let Some(label) = keep_label(keep) {
                d.set_ticked_check(label, cx);
            }
        });
        if let Some(handle) = dialog.read(cx).field_focus(cx) {
            self.focus_later(handle, cx);
        }
        // The answer, whichever way the dialog closes.
        cx.subscribe(&dialog, |this, dialog, event: &DialogEvent, cx| {
            let Some((id, asked)) = this.databases.asking.take() else {
                return;
            };
            if asked != dialog {
                this.databases.asking = Some((id, asked));
                return;
            }
            let store = this.databases.store.clone();
            let d = dialog.read(cx);
            if d.cancels(event) {
                store.update(cx, |store, cx| store.password_cancelled(&id, cx));
            } else {
                let (password, keep) = (d.field_text(cx), d.checked());
                store.update(cx, |store, cx| {
                    store.password_entered(&id, password, keep, cx)
                });
            }
        })
        .detach();
        // A dialog this one replaced was another connection's question.
        if let Some((other, _)) = self.databases.asking.replace((id, dialog)) {
            self.databases
                .store
                .update(cx, |store, cx| store.password_cancelled(&other, cx));
        }
    }

    fn database_verb(&mut self, verb: Verb, window: &mut Window, cx: &mut Context<Self>) {
        self.jump_to_tool(Tool::Database, window, cx);
        self.databases.tool.update(cx, |tool, cx| {
            tool.act(verb, cx);
        });
    }

    /// `weep/database/jump-to-tool`.
    fn database_jump_to_tool(
        &mut self,
        _: &DatabaseJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Database, window, cx);
    }

    /// `weep/database/connect`: opens the selected row's connection.
    fn database_connect(
        &mut self,
        _: &DatabaseConnect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.database_verb(Verb::Connect, window, cx);
    }

    /// `weep/database/disconnect`.
    fn database_disconnect(
        &mut self,
        _: &DatabaseDisconnect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.database_verb(Verb::Disconnect, window, cx);
    }

    /// `weep/database/refresh`: reads the catalog again, the selected
    /// row's schema or the whole connection.
    fn database_refresh(
        &mut self,
        _: &DatabaseRefresh,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.database_verb(Verb::Refresh, window, cx);
    }

    /// `weep/database/cancel`: stops what the connection is running.
    fn database_cancel(&mut self, _: &DatabaseCancel, window: &mut Window, cx: &mut Context<Self>) {
        // A console with something running stops that.
        if self.cancel_console(cx) {
            return;
        }
        self.database_verb(Verb::Cancel, window, cx);
    }

    /// `weep/database/test-connection`.
    fn database_test_connection(
        &mut self,
        _: &DatabaseTestConnection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.database_verb(Verb::Test, window, cx);
    }

    /// `weep/database/copy-name`: the selected row's name to the clipboard.
    fn database_copy_name(
        &mut self,
        _: &DatabaseCopyName,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.database_verb(Verb::CopyName, window, cx);
    }

    /// `weep/database/copy-qualified-name`: the selected row's name as a
    /// statement writes it, quoted, with its schema.
    fn database_copy_qualified_name(
        &mut self,
        _: &DatabaseCopyQualifiedName,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.database_verb(Verb::CopyQualifiedName, window, cx);
    }

    /// `weep/database/open-connections`: the connections file in the
    /// editor, written first where the workspace has none.
    fn database_open_connections(
        &mut self,
        _: &DatabaseOpenConnections,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = self
            .databases
            .tool
            .read(cx)
            .selected_scope()
            .unwrap_or(Scope::Workspace);
        let files = match self.databases.store.read(cx).files(scope) {
            Some(files) if scope == Scope::Workspace || files.shared.is_file() => files,
            _ => Files::workspace(&self.root),
        };
        if !files.shared.exists() {
            let top = top_files(&self.root);
            let names = top
                .iter()
                .chain(self.file_index.entries())
                .map(String::as_str);
            let text = skeleton(&self.root, names);
            let written = files
                .shared
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&files.shared, text));
            if let Err(e) = written {
                let message = format!("{}: {e}", files.shared.display());
                self.notify_error("Cannot write the connections file", message, cx);
                return;
            }
            self.databases
                .store
                .update(cx, |store, cx| store.reload_now(cx));
            self.files_changed(cx);
        }
        self.open_path(files.shared, false, cx);
        self.focus_active_editor(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_wait_for_something_of_a_database() {
        let shown = |files: &[&str]| shows(files.iter().copied(), false);
        assert!(!shown(&[]));
        assert!(!shown(&[
            "src/main.rs",
            "Cargo.toml",
            "notes.md",
            "db",
            "sql"
        ]));
        assert!(shown(&["src/main.rs", "migrations/001_init.sql"]));
        assert!(shown(&["QUERY.SQL"]));
        assert!(shown(&["data/shop.sqlite"]));
        assert!(shown(&["shop.sqlite3"]));
        assert!(shown(&["shop.db"]));
        assert!(shown(&["lake.duckdb"]));
        // Not a database's: the name only contains one of the endings.
        assert!(!shown(&["shop.db.bak", "sqlite.txt", "a.dbf", "x.sqlx"]));
        // The connections file alone is enough.
        assert!(shows(std::iter::empty(), true));
    }

    #[test]
    fn goto_lists_the_packs_actions_only_where_they_have_something() {
        use crate::keymap::ACTION_IDS;
        let listed = |databases: bool, tables: bool| -> Vec<&str> {
            let hidden = hidden(databases, tables);
            ACTION_IDS
                .iter()
                .copied()
                .filter(|id| !hidden.iter().any(|start| id.starts_with(start)))
                .filter(|id| {
                    [ACTIONS, TABLE_ACTIONS, GRID_ACTIONS]
                        .iter()
                        .any(|start| id.starts_with(start))
                })
                .collect()
        };
        // Nothing of the pack: none of its actions, the grid's and the
        // CSV table's included.
        assert_eq!(listed(false, false), [] as [&str; 0]);
        // A CSV file alone: its table and the grid, no database action.
        let csv = listed(false, true);
        assert!(csv.contains(&"weep/csv/toggle-table") && csv.contains(&"weep/grid/copy"));
        assert!(!csv.iter().any(|id| id.starts_with(ACTIONS)));
        // A database alone: its tools and the grid of a result, no CSV action.
        let db = listed(true, false);
        assert!(db.contains(&"weep/database/run") && db.contains(&"weep/grid/submit"));
        assert!(!db.iter().any(|id| id.starts_with(TABLE_ACTIONS)));
        // Every id of the pack is under one of the three starts.
        let own = ACTION_IDS.iter().filter(|id| id.starts_with("weep/"));
        assert_eq!(listed(true, true).len(), 37);
        assert!(own.count() >= 37);
        assert!(has_table_file(["src/main.rs", "data/rows.csv"]));
        assert!(has_table_file(["rows.TSV"]));
        assert!(!has_table_file(["csv", "rows.csv.bak", "notes.txt"]));
    }

    #[test]
    fn a_database_file_names_its_driver() {
        assert_eq!(database_file("shop.db"), Some(Driver::Sqlite));
        assert_eq!(database_file("a/b/shop.SQLite"), Some(Driver::Sqlite));
        assert_eq!(database_file("lake.duckdb"), Some(Driver::Duckdb));
        assert_eq!(database_file("query.sql"), None);
        assert_eq!(database_file("Makefile"), None);
    }

    #[test]
    fn a_new_connections_file_lists_the_databases_found() {
        let root = Path::new("/work/shop");
        let text = skeleton(
            root,
            ["src/main.rs", "data/shop.db", "lake.duckdb", "data/shop.db"],
        );
        let file = weep_db::SharedFile::parse(&text).unwrap();
        let rows: Vec<(&str, &Driver, Option<&str>)> = file
            .connections
            .iter()
            .map(|c| (c.name.as_str(), &c.driver, c.file.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                ("shop.db", &Driver::Sqlite, Some("data/shop.db")),
                ("lake.duckdb", &Driver::Duckdb, Some("lake.duckdb")),
            ]
        );
        // WEEP's own rows have an id, and the first one says the format.
        assert!(file.connections.iter().all(|c| !c.id.is_empty()));
        assert!(file.connections[0]
            .comment
            .as_deref()
            .is_some_and(|c| c.contains("keyring")));
        assert_eq!(file.connections[1].comment, None);
        assert!(file.problems().is_empty());
        assert!(file.leaks().is_empty());
    }

    #[test]
    fn a_new_connections_file_without_a_database_names_no_file() {
        let text = skeleton(Path::new("/work/site"), ["index.html", "query.sql"]);
        let file = weep_db::SharedFile::parse(&text).unwrap();
        assert_eq!(file.connections.len(), 1);
        let example = &file.connections[0];
        assert_eq!(example.name, "example");
        // In memory: connecting creates nothing on disk.
        assert_eq!(
            example.target(Path::new("/work/site"), None),
            Ok(weep_db::Target::Memory)
        );
        assert!(example.comment.is_some());
    }

    #[test]
    fn a_skeleton_stops_at_a_few_rows() {
        let names: Vec<String> = (0..30).map(|n| format!("d{n:02}.sqlite")).collect();
        let text = skeleton(Path::new("/w"), names.iter().map(String::as_str));
        let file = weep_db::SharedFile::parse(&text).unwrap();
        assert_eq!(file.connections.len(), SKELETON_ROWS);
    }

    #[test]
    fn test_connection_says_what_answered() {
        let server = weep_db::ServerInfo {
            product: "SQLite".into(),
            version: "3.50.2".into(),
        };
        assert_eq!(
            tested_words("shop", &Ok((server, Duration::from_micros(2400)))),
            (
                "Connected to shop".to_string(),
                "SQLite 3.50.2, answered in 2.4 ms".to_string()
            )
        );
        assert_eq!(
            tested_words("pg", &Err("[28P01] password authentication failed".into())),
            (
                "Cannot connect to pg".to_string(),
                "[28P01] password authentication failed".to_string()
            )
        );
    }

    #[test]
    fn the_password_dialog_offers_only_what_it_can_keep() {
        assert!(keep_label(Keep::Keyring).is_some());
        assert!(keep_label(Keep::Memory).is_some());
        assert_eq!(keep_label(Keep::Nowhere), None);
    }
}
