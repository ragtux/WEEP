//! The SQL console (the databases pack, step 5; `docs/roadmap.md`): a
//! `.sql` file of the workspace run on a connection of the store
//! (`database_store.rs`), with what it gave in the Query Output tool
//! (`query_output.rs`).
//!
//! - **A console is a file.** Any SQL file (the language table's `sql` row,
//!   else the `.sql` extension) is one; WEEP keeps none of its own and
//!   opens none. The file's connection shows as a status bar item while
//!   the file is the active editor (the toolchain item's place and form)
//!   and is chosen from a list in the Goto frame (`list_popup.rs`), on a
//!   click or `weep/database/attach`. The choice is kept per file in
//!   `layout.json` (`sqlConnections`), not in the workspace's shared
//!   files. Where the workspace has one connection, that one is offered
//!   without a choice ([`attached`], tested). Nothing connects until a
//!   statement is run.
//! - **Run** (`weep/database/run`, Ctrl+Enter in a SQL file): the
//!   statement at the caret, or the selection's statements;
//!   `weep/database/run-file` the whole file ([`pieces`], tested, over
//!   `weep_db::script`). They run one after another and stop at the first
//!   error: the next is sent only when the one before answered. Outside a
//!   SQL file the chord goes on to its next binding (Fleet's "insert new
//!   line below").
//! - **In the editor**: the statement that runs is marked as a problem of
//!   the least severity ("running…") until it answers; an error's place,
//!   where the database gave one (`weep_db::log::position`), is an error
//!   problem at that char with the database's words, until the next run
//!   in the file or an edit at that char; other edits move it, and the
//!   edits made while a statement ran move its place ([`follow`], tested).
//! - **Results**: rows go to a result tab of the output tool, the first
//!   one not pinned. A page is 500 rows. The tab's result stays open on
//!   the connection (`DatabaseStore::run_kept`, under a key of the tab's
//!   run), so another page is read from the same result, never the
//!   statement run again (`weep_db::session`, "Results kept for their
//!   later pages"). The tab's next run, its closing, and the connection's
//!   end close it; a page asked after that says so. The row count is
//!   asked only on a click: the paging label, or Last Page while no total
//!   is known ([`page_step`], tested).
//! - **A table's rows** (a double click in the Database tool):
//!   `SELECT * FROM` its quoted name ([`table_select`], tested), run and
//!   logged like any statement.
//! - **Transactions**: `weep/database/commit`, `weep/database/rollback`
//!   and `weep/database/toggle-transaction-mode` act on the active SQL
//!   file's connection (else the Database tool's selected one). An open
//!   or failed transaction shows in the status item and at the output
//!   tool's strip. Disconnecting, closing the window or quitting with one
//!   open asks first (Fleet's confirm dialog), since a closed connection
//!   rolls it back.
//! - After a statement that changes what the database holds (`CREATE`,
//!   `ALTER`, `DROP`) answers, the connection's catalog is read again.
//!
//! - **Run icons**: a SQL file with a connection has one in the gutter on
//!   each statement's first line (`EditorView::set_sql_driver`, told here
//!   when the editor opens and when the connections or a choice change); a
//!   click runs that statement.

use super::*;
use crate::data_grid::{DataGrid, GridEvent, PageRequest};
use crate::database_store::{ConnectionId, ConnectionInfo, RequestId, Scope, StoreEvent};
use crate::document::{Problem, Severity};
use crate::list_popup::{ListPopup, ListPopupEvent, ListRow};
use crate::query_output::{result_title, LogEntry, OutputEvent, QueryOutput};
use gpui::{AnyElement, Subscription, WeakEntity};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::time::SystemTime;
use weep_db::catalog::{quote, Schema};
use weep_db::grid::PAGE_ROWS;
use weep_db::log::{self, Entry, Log, Sent, What};
use weep_db::script;
use weep_db::session::TransactionState;
use weep_db::{Driver, Outcome, ResultSet, Transactions};

/// The document's diagnostic sources the console writes (`Document::
/// set_diagnostics_from`): an error's place, and the statement running.
pub(super) const ERROR_SOURCE: &str = "weep-sql";
pub(super) const RUNNING_SOURCE: &str = "weep-sql-running";

/// Whether a file is a console: the language table's SQL row once it has
/// one, else the `.sql` extension.
pub fn is_sql(path: &Path) -> bool {
    match weep_lang::of_path(path) {
        Some(row) => row.id == "sql",
        None => path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("sql")),
    }
}

/// One statement to send: its text, and where it is in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub sql: String,
    pub range: Range<usize>,
}

/// What a run sends, in order: the whole file's statements (`whole`), the
/// selection's when something is selected, else the one at the caret.
pub fn pieces(text: &str, driver: &Driver, selection: Range<usize>, whole: bool) -> Vec<Piece> {
    let statements = if whole {
        script::split(text, driver)
    } else if selection.start < selection.end {
        script::in_selection(text, selection, driver)
    } else {
        let all = script::split(text, driver);
        match script::at_caret(text, &all, selection.start) {
            Some(index) => vec![all[index].clone()],
            None => Vec::new(),
        }
    };
    statements
        .into_iter()
        .map(|statement| Piece {
            sql: statement.text(text).to_string(),
            range: statement.range,
        })
        .filter(|piece| !piece.sql.trim().is_empty())
        .collect()
}

/// What a page request of a result tab asks of its kept result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageStep {
    /// Rows of that page (from 0).
    Fetch(usize),
    /// The row count first; `then_last`: then the last page.
    Count {
        then_last: bool,
    },
    Nothing,
}

/// The last page (from 0) of a result of `total` rows.
pub fn last_page(total: usize) -> usize {
    total.saturating_sub(1) / PAGE_ROWS
}

/// The step for a request on page `page`, the total known or not.
pub fn page_step(request: PageRequest, page: usize, total: Option<usize>) -> PageStep {
    match (request, total) {
        (PageRequest::Count, None) => PageStep::Count { then_last: false },
        (PageRequest::Last, None) => PageStep::Count { then_last: true },
        _ => match request.target(page, total.map(last_page)) {
            Some(to) => PageStep::Fetch(to),
            None => PageStep::Nothing,
        },
    }
}

/// Where `range` of a text is after `edits`, and whether one of them
/// touched it (replaced, or wrote at or into it).
pub fn follow(mut range: Range<usize>, edits: &[weep_text::Edit]) -> (Range<usize>, bool) {
    let mut touched = false;
    for edit in edits {
        touched |= edit.offset <= range.end && edit.offset + edit.old_len >= range.start;
        let start = edit.adjust(range.start);
        range = start..edit.adjust(range.end).max(start);
    }
    (range, touched)
}

/// The statement that shows a table's rows: its name quoted, with its
/// schema (and for DuckDB its database) before it. PostgreSQL's database
/// is the connection's, so it is left out there.
pub fn table_select(driver: &Driver, schema: &Schema, table: &str) -> String {
    let mut parts = Vec::new();
    if *driver == Driver::Duckdb {
        parts.extend(schema.database.as_deref().map(quote));
    }
    parts.push(quote(&schema.name));
    parts.push(quote(table));
    format!("SELECT * FROM {}", parts.join("."))
}

/// The connection a file runs on: the one chosen for it while the store
/// still has it, else the only connection there is.
pub fn attached(chosen: Option<&ConnectionId>, connections: &[ConnectionInfo]) -> Option<usize> {
    if let Some(at) = chosen.and_then(|id| connections.iter().position(|c| &c.id == id)) {
        return Some(at);
    }
    match connections {
        [_] => Some(0),
        _ => None,
    }
}

/// The words for an open or failed transaction; `bad` for a failed one.
pub fn transaction_words(state: TransactionState) -> Option<(&'static str, bool)> {
    match state {
        TransactionState::Idle => None,
        TransactionState::Open => Some(("transaction open", false)),
        TransactionState::Failed => Some(("transaction failed", true)),
    }
}

/// The status bar item of a SQL file: the connection's name, with the
/// transaction mode where it is manual and the transaction's state while
/// one is open; and the item's tooltip.
pub fn status_words(connection: Option<&ConnectionInfo>) -> (String, String) {
    let Some(info) = connection else {
        return (
            "No connection".to_string(),
            "Choose the connection this file runs on".to_string(),
        );
    };
    let mut text = info.name.clone();
    if info.mode == Transactions::Manual {
        text.push_str(" (manual)");
    }
    if let Some((words, _)) = transaction_words(info.transaction) {
        text.push_str(&format!(": {words}"));
    }
    (text, format!("Runs on {}. Click to choose", info.name))
}

/// The attachments as `layout.json` keeps them: a file's path relative to
/// the workspace to its connection's scope and key.
pub fn attachments_to_json(root: &Path, attached: &HashMap<PathBuf, ConnectionId>) -> Value {
    let mut map = serde_json::Map::new();
    let mut rows: Vec<(&PathBuf, &ConnectionId)> = attached.iter().collect();
    rows.sort();
    for (path, id) in rows {
        let name = path.strip_prefix(root).unwrap_or(path);
        let scope = match id.scope {
            Scope::Workspace => "workspace",
            Scope::User => "user",
        };
        map.insert(
            name.to_string_lossy().into_owned(),
            serde_json::json!({ "scope": scope, "key": id.key }),
        );
    }
    Value::Object(map)
}

pub fn attachments_from_json(root: &Path, value: Option<&Value>) -> HashMap<PathBuf, ConnectionId> {
    let mut out = HashMap::new();
    for (name, entry) in value.and_then(Value::as_object).into_iter().flatten() {
        let scope = match entry.get("scope").and_then(Value::as_str) {
            Some("user") => Scope::User,
            _ => Scope::Workspace,
        };
        if let Some(key) = entry.get("key").and_then(Value::as_str) {
            let id = ConnectionId {
                scope,
                key: key.to_string(),
            };
            out.insert(root.join(name), id);
        }
    }
    out
}

/// A log entry as the output tool shows it. `file`: the console's text,
/// for an error's line and column; `path`: the console's file, for the
/// way back to an error's place; `after`: how many statements behind a
/// failed one were not run.
pub fn shown(
    entry: &Entry,
    file: Option<&str>,
    path: Option<&Path>,
    after: usize,
    utc_offset: i64,
) -> LogEntry {
    let mut lines = vec![entry.words(file)];
    if after == 1 {
        lines.push("the statement after it was not run".to_string());
    } else if after > 1 {
        lines.push(format!("the {after} statements after it were not run"));
    }
    let at = match &entry.what {
        What::Ran {
            result: Err(failure),
            ..
        } => failure.at,
        _ => None,
    };
    LogEntry {
        time: log::clock(entry.at, utc_offset),
        heading: entry.heading(),
        lines,
        notices: entry.notices.iter().flat_map(log::notice_lines).collect(),
        failed: entry.failed(),
        target: path.map(Path::to_path_buf).zip(at),
    }
}

/// Why a statement was sent.
#[derive(Clone, Debug, PartialEq)]
enum Purpose {
    /// A statement of a run, its result kept under `key`; `title`: its
    /// result tab's own name (a table's).
    Statement { key: u64, title: Option<String> },
}

/// A page or a count asked of a result tab's kept result.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Page { grid: EntityId, page: usize },
    Count { grid: EntityId, then_last: bool },
}

struct Pending {
    sent: Sent,
    /// The file's version `sent.start` is of.
    version: u64,
    connection: ConnectionId,
    path: Option<PathBuf>,
    purpose: Purpose,
    /// The run it is a statement of.
    batch: Option<u64>,
}

/// The statements of a run not sent yet.
struct Batch {
    id: u64,
    connection: ConnectionId,
    path: Option<PathBuf>,
    rest: VecDeque<Piece>,
    /// The file's version the pieces' ranges are of.
    version: u64,
    /// The result tab's name where the run is a table's rows.
    title: Option<String>,
}

/// What a result tab's grid shows, for its next page.
struct ResultSource {
    connection: ConnectionId,
    sql: String,
    page: usize,
    title: Option<String>,
    /// The key its result is kept under on the connection; none where the
    /// first page was all of it, or the result is closed.
    key: Option<u64>,
    total: Option<usize>,
}

pub(super) struct ConsoleState {
    pub(super) output: Entity<QueryOutput>,
    /// A statement was run in this window: the output tool is offered.
    pub(super) ran: bool,
    attached: HashMap<PathBuf, ConnectionId>,
    log: Log,
    pending: HashMap<RequestId, Pending>,
    batches: Vec<Batch>,
    next_batch: u64,
    results: HashMap<EntityId, ResultSource>,
    /// The pages and counts asked, by request.
    asked: HashMap<RequestId, Asked>,
    /// The last key a statement's result was kept under.
    next_key: u64,
    /// The commits and rollbacks asked, by request.
    ends: HashMap<RequestId, String>,
    /// The connection list that is up, the file it is for, the rows'
    /// connections and what to run once one is chosen.
    popup: Option<(Entity<ListPopup>, PathBuf, Vec<ConnectionId>, Option<bool>)>,
    /// The documents with an error's place set, each with the watch that
    /// takes it away at the next edit.
    errors: HashMap<EntityId, Subscription>,
    /// The user said yes to closing with a transaction open.
    close_confirmed: bool,
    /// The SQL files' editors, told their connection's driver for the
    /// gutter's run icons.
    editors: Vec<WeakEntity<EditorView>>,
    _grids: Vec<Subscription>,
}

impl ConsoleState {
    pub(super) fn new(root: &Path, cx: &mut App) -> ConsoleState {
        ConsoleState {
            output: cx.new(QueryOutput::new),
            ran: false,
            attached: attachments_from_json(root, Layout::load_sql_connections(root).as_ref()),
            log: Log::default(),
            pending: HashMap::new(),
            batches: Vec::new(),
            next_batch: 0,
            results: HashMap::new(),
            asked: HashMap::new(),
            next_key: 0,
            ends: HashMap::new(),
            popup: None,
            errors: HashMap::new(),
            close_confirmed: false,
            editors: Vec::new(),
            _grids: Vec::new(),
        }
    }
}

pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::database_run))
        .on_action(cx.listener(Workspace::database_run_file))
        .on_action(cx.listener(Workspace::database_attach))
        .on_action(cx.listener(Workspace::database_commit))
        .on_action(cx.listener(Workspace::database_rollback))
        .on_action(cx.listener(Workspace::database_toggle_transaction_mode))
        .on_action(cx.listener(Workspace::query_output_jump_to_tool))
}

/// The status bar's item for a SQL file.
pub(in crate::workspace) struct ConsoleStatus {
    pub text: SharedString,
    pub tooltip: SharedString,
    /// The transaction failed: the item is in the error colour.
    pub bad: bool,
}

impl Workspace {
    pub(super) fn init_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.databases.store.clone();
        cx.subscribe_in(&store, window, Self::on_console_store_event)
            .detach();
        let output = self.console.output.clone();
        cx.subscribe_in(&output, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe(&output, |this, _, event: &OutputEvent, cx| match event {
            OutputEvent::OpenAt { path, offset } => {
                this.open_path(path.clone(), false, cx);
                if let Some(editor) = this.active_editor().cloned() {
                    editor.update(cx, |e, cx| e.select_range(*offset..*offset, cx));
                }
                this.focus_active_editor(cx);
            }
            OutputEvent::Closed(grid) => {
                // The tab's result is closed with it.
                if let Some(source) = this.console.results.remove(grid) {
                    this.discard_kept(&source, cx);
                }
            }
            OutputEvent::Cleared => this.console.log.clear(),
        })
        .detach();
    }

    // ---- which connection -------------------------------------------------------

    /// The active editor's file, when it is a console.
    fn console_file(&self, cx: &App) -> Option<(Entity<EditorView>, PathBuf)> {
        let editor = self.active_editor()?.clone();
        let path = editor.read(cx).path(cx)?;
        is_sql(&path).then_some((editor, path))
    }

    /// The connection `path` runs on.
    pub(super) fn console_connection(&self, path: &Path, cx: &App) -> Option<ConnectionInfo> {
        let connections = self.databases.store.read(cx).connections();
        let at = attached(self.console.attached.get(path), &connections)?;
        connections.into_iter().nth(at)
    }

    /// The connection commit, rollback and the mode act on: the active
    /// console's, else the Database tool's selected one.
    fn transaction_connection(&self, cx: &App) -> Option<ConnectionInfo> {
        if let Some((_, path)) = self.console_file(cx) {
            if let Some(info) = self.console_connection(&path, cx) {
                return Some(info);
            }
        }
        let id = self.databases.tool.read(cx).selected_connection()?;
        self.databases.store.read(cx).info(&id)
    }

    /// The status bar's item, while a SQL file is the active editor.
    pub(in crate::workspace) fn console_status(&self, cx: &App) -> Option<ConsoleStatus> {
        let (_, path) = self.console_file(cx)?;
        let info = self.console_connection(&path, cx);
        let (text, tooltip) = status_words(info.as_ref());
        let bad = info.is_some_and(|i| i.transaction == TransactionState::Failed);
        Some(ConsoleStatus {
            text: text.into(),
            tooltip: tooltip.into(),
            bad,
        })
    }

    pub(in crate::workspace) fn console_status_clicked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.database_attach(&DatabaseAttach, window, cx);
    }

    /// `weep/database/attach`: the list of connections for the active SQL
    /// file.
    fn database_attach(&mut self, _: &DatabaseAttach, _: &mut Window, cx: &mut Context<Self>) {
        let Some((_, path)) = self.console_file(cx) else {
            self.notify(
                Level::Info,
                "No SQL file",
                Some("Open a .sql file to choose the connection it runs on".into()),
                cx,
            );
            return;
        };
        self.show_connections(path, None, cx);
    }

    /// The list of connections in the Goto frame. `then`: the run that
    /// waits for the choice (`whole`).
    fn show_connections(&mut self, path: PathBuf, then: Option<bool>, cx: &mut Context<Self>) {
        let connections = self.databases.store.read(cx).connections();
        let current = attached(self.console.attached.get(&path), &connections);
        let mut rows: Vec<ListRow> = connections
            .iter()
            .enumerate()
            .map(|(ix, info)| ListRow {
                icon: Some("weep/database"),
                text: info.name.clone().into(),
                detail: Some(info.driver.name().to_string().into()),
                right: (current == Some(ix)).then(|| "this file's".into()),
                dirty: false,
            })
            .collect();
        // The way to a connection where there is none to choose.
        rows.push(ListRow {
            icon: Some("expui/general/edit"),
            text: "Open Connections File".into(),
            detail: None,
            dirty: false,
            right: None,
        });
        let ids: Vec<ConnectionId> = connections.into_iter().map(|c| c.id).collect();
        let popup = cx.new(|cx| ListPopup::new("Connections", rows, cx));
        cx.subscribe(&popup, |this, popup, event: &ListPopupEvent, cx| {
            if this.console.popup.as_ref().map(|p| &p.0) != Some(&popup) {
                return;
            }
            let (_, path, ids, then) = this.console.popup.take().expect("checked");
            this.focus_active_editor(cx);
            cx.notify();
            let ListPopupEvent::Open(ix) = event else {
                return;
            };
            match ids.get(*ix) {
                Some(id) => {
                    this.console.attached.insert(path.clone(), id.clone());
                    this.sync_sql_editors(cx);
                    this.sql_connection_chosen(&path, cx);
                    Layout::save_sql_connections(
                        &this.root,
                        attachments_to_json(&this.root, &this.console.attached),
                    );
                    if let Some(whole) = then {
                        this.run_console(whole, cx);
                    }
                }
                // The last row.
                None => {
                    let window = this.window;
                    cx.defer(move |cx| {
                        let _ = window.update(cx, |_, window, cx| {
                            window.dispatch_action(Box::new(DatabaseOpenConnections), cx)
                        });
                    });
                }
            }
        })
        .detach();
        let handle = popup.read(cx).focus_handle(cx);
        self.console.popup = Some((popup, path, ids, then));
        self.focus_later(handle, cx);
        cx.notify();
    }

    pub(super) fn console_overlays(&self) -> Option<AnyElement> {
        self.console
            .popup
            .as_ref()
            .map(|p| p.0.clone().into_any_element())
    }

    // ---- the gutter's run icons ------------------------------------------------------

    /// A new editor: a SQL file's is told its connection's driver.
    pub(super) fn console_editor_created(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) {
        if editor.read(cx).path(cx).is_some_and(|path| is_sql(&path)) {
            self.console.editors.push(editor.downgrade());
            self.sync_sql_editors(cx);
        }
    }

    /// Tells each SQL file's editor the driver of the connection it runs
    /// on (a run icon per statement), or that it has none.
    fn sync_sql_editors(&mut self, cx: &mut Context<Self>) {
        self.console.editors.retain(|e| e.upgrade().is_some());
        for editor in self.console.editors.clone() {
            let Some(editor) = editor.upgrade() else {
                continue;
            };
            let driver = editor
                .read(cx)
                .path(cx)
                .and_then(|path| self.console_connection(&path, cx))
                .map(|info| info.driver);
            editor.update(cx, |e, cx| e.set_sql_driver(driver, cx));
        }
    }

    /// A click on a statement's run icon: that statement runs, as
    /// `weep/database/run` with the caret in it would. False where the
    /// editor is no SQL file on a connection.
    pub(super) fn run_statement_icon(
        &mut self,
        editor: &Entity<EditorView>,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = editor.read(cx).path(cx).filter(|p| is_sql(p)) else {
            return false;
        };
        let Some(info) = self.console_connection(&path, cx) else {
            return false;
        };
        let text = editor.read(cx).document.read(cx).buffer.text();
        let Some(statement) = script::split(&text, &info.driver).into_iter().nth(ix) else {
            return true;
        };
        let piece = Piece {
            sql: statement.text(&text).to_string(),
            range: statement.range,
        };
        self.clear_console_error(&path, cx);
        self.start_batch(info.id, Some(path), vec![piece], None, cx);
        true
    }

    // ---- running ----------------------------------------------------------------

    /// `weep/database/run`: in a SQL file, the statement at the caret or
    /// the selection's; anywhere else the chord goes on to its next
    /// binding.
    fn database_run(&mut self, _: &DatabaseRun, _: &mut Window, cx: &mut Context<Self>) {
        if self.console_file(cx).is_none() {
            cx.propagate();
            return;
        }
        self.run_console(false, cx);
    }

    /// `weep/database/run-file`: every statement of the active SQL file.
    fn database_run_file(&mut self, _: &DatabaseRunFile, _: &mut Window, cx: &mut Context<Self>) {
        if self.console_file(cx).is_none() {
            self.notify(
                Level::Info,
                "No SQL file",
                Some("Open a .sql file to run it".into()),
                cx,
            );
            return;
        }
        self.run_console(true, cx);
    }

    fn run_console(&mut self, whole: bool, cx: &mut Context<Self>) {
        let Some((editor, path)) = self.console_file(cx) else {
            return;
        };
        let Some(info) = self.console_connection(&path, cx) else {
            // Several connections and none chosen: choose, then run.
            self.show_connections(path, Some(whole), cx);
            return;
        };
        let text = editor.read(cx).document.read(cx).buffer.text();
        let selection = editor.update(cx, |e, cx| e.selection_range(cx));
        let pieces = pieces(&text, &info.driver, selection, whole);
        if pieces.is_empty() {
            self.notify(Level::Info, "No statement to run here", None, cx);
            return;
        }
        // A run in a file takes the last run's error mark with it.
        self.clear_console_error(&path, cx);
        self.start_batch(info.id, Some(path), pieces, None, cx);
    }

    /// Starts a run: its first statement is sent, the next when it answers.
    fn start_batch(
        &mut self,
        connection: ConnectionId,
        path: Option<PathBuf>,
        pieces: Vec<Piece>,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.console.next_batch += 1;
        let id = self.console.next_batch;
        let version = path
            .as_deref()
            .and_then(|path| self.console_document(path, cx))
            .map_or(0, |doc| doc.read(cx).buffer.version());
        self.console.batches.push(Batch {
            id,
            connection,
            path,
            rest: pieces.into(),
            version,
            title,
        });
        self.reveal_output(cx);
        self.send_next(id, cx);
    }

    /// Sends a run's next statement; the run is over when it has none.
    fn send_next(&mut self, batch: u64, cx: &mut Context<Self>) {
        let Some(at) = self.console.batches.iter().position(|b| b.id == batch) else {
            return;
        };
        let Some(mut piece) = self.console.batches[at].rest.pop_front() else {
            self.console.batches.remove(at);
            return;
        };
        let (connection, path, title, version) = {
            let batch = &self.console.batches[at];
            (
                batch.connection.clone(),
                batch.path.clone(),
                batch.title.clone(),
                batch.version,
            )
        };
        // The file may have been edited since the run began: the statement
        // is where its text went.
        if let Some(edits) = path
            .as_deref()
            .and_then(|path| self.console_edits_since(path, version, cx))
        {
            piece.range = follow(piece.range, &edits).0;
        }
        self.console.next_key += 1;
        let key = self.console.next_key;
        let sent = self.send_statement(
            &connection,
            &piece.sql,
            PAGE_ROWS,
            path.as_ref().map(|_| piece.range.start),
            path.clone(),
            Purpose::Statement { key, title },
            Some(batch),
            cx,
        );
        if !sent {
            self.console.batches.retain(|b| b.id != batch);
            return;
        }
        if let Some(path) = &path {
            self.mark_running(path, Some(piece.range), cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_statement(
        &mut self,
        connection: &ConnectionId,
        sql: &str,
        limit: usize,
        start: Option<usize>,
        path: Option<PathBuf>,
        purpose: Purpose,
        batch: Option<u64>,
        cx: &mut Context<Self>,
    ) -> bool {
        let store = self.databases.store.clone();
        let name = store
            .read(cx)
            .info(connection)
            .map(|info| info.name)
            .unwrap_or_default();
        let Purpose::Statement { key, .. } = &purpose;
        let key = *key;
        let Some(request) = store.update(cx, |store, cx| {
            store.run_kept(connection, key, sql, limit, cx)
        }) else {
            self.notify_error(
                "Cannot run the statement",
                "Its connection is no longer in the connections file".into(),
                cx,
            );
            return false;
        };
        let version = path
            .as_deref()
            .and_then(|path| self.console_document(path, cx))
            .map_or(0, |doc| doc.read(cx).buffer.version());
        self.console.pending.insert(
            request,
            Pending {
                version,
                sent: Sent {
                    connection: name,
                    sql: sql.to_string(),
                    start,
                },
                connection: connection.clone(),
                path,
                purpose,
                batch,
            },
        );
        true
    }

    /// Shows the output tool's tab without taking the focus from the
    /// editor, in the panel it is in or the one it opens in.
    fn reveal_output(&mut self, cx: &mut Context<Self>) {
        self.console.ran = true;
        let tool = Tool::QueryOutput;
        if self.hosted_tool(|t| t.tool == tool).is_some() {
            return;
        }
        let side = self
            .side_showing(tool)
            .unwrap_or(workbench::tool_side(tool));
        let panel = self.panel_mut(side);
        let ix = match panel.seek(|t| t.tool == tool) {
            Some(ix) => ix,
            None => {
                panel.tools.push(ToolTab::single(tool));
                panel.tools.len() - 1
            }
        };
        panel.active = ix;
        panel.open = true;
        self.save_layout();
        cx.notify();
    }

    /// `weep/database/output/jump-to-tool`.
    fn query_output_jump_to_tool(
        &mut self,
        _: &QueryOutputJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::QueryOutput, window, cx);
    }

    /// Whether the output tool is offered: once something ran (rule 4).
    pub(super) fn offers_query_output(&self) -> bool {
        self.console.ran
    }

    /// `weep/database/cancel` from a console: stops what its connection
    /// runs and drops what its run had still to send. False where the
    /// active editor is no console with something running.
    pub(super) fn cancel_console(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((_, path)) = self.console_file(cx) else {
            return false;
        };
        let Some(info) = self.console_connection(&path, cx) else {
            return false;
        };
        let running = self
            .console
            .pending
            .values()
            .any(|p| p.connection == info.id);
        if !running {
            return false;
        }
        self.console.batches.retain(|b| b.connection != info.id);
        self.databases
            .store
            .update(cx, |store, cx| store.cancel(&info.id, cx));
        true
    }

    /// A table's rows (the Database tool's double click).
    pub(super) fn open_table(
        &mut self,
        connection: &ConnectionId,
        schema: &str,
        table: &str,
        cx: &mut Context<Self>,
    ) {
        let store = self.databases.store.read(cx);
        let Some(info) = store.info(connection) else {
            return;
        };
        let Some(sql) = info
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.schema(schema))
            .map(|schema| table_select(&info.driver, schema, table))
        else {
            return;
        };
        let range = 0..sql.chars().count();
        let pieces = vec![Piece { sql, range }];
        self.start_batch(
            connection.clone(),
            None,
            pieces,
            Some(table.to_string()),
            cx,
        );
    }

    // ---- what the store says ------------------------------------------------------

    /// The edits to a console's file since `version`; none where the file
    /// is not open or the log no longer reaches that far.
    fn console_edits_since(
        &self,
        path: &Path,
        version: u64,
        cx: &App,
    ) -> Option<Vec<weep_text::Edit>> {
        let doc = self.console_document(path, cx)?;
        doc.read(cx).buffer.edits_since(version)
    }

    fn console_document(&self, path: &Path, cx: &App) -> Option<Entity<Document>> {
        self.documents
            .iter()
            .find(|d| d.read(cx).path.as_deref() == Some(path))
            .cloned()
    }

    /// Adds the log's newest entry to the output tool.
    fn show_log_entry(&mut self, path: Option<&Path>, after: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.console.log.entries().next_back().cloned() else {
            return;
        };
        let text = path
            .and_then(|path| self.console_document(path, cx))
            .map(|doc| doc.read(cx).buffer.text());
        let secs = entry
            .at
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let offset = i64::from(weep_history::local_offset(secs));
        let line = shown(&entry, text.as_deref(), path, after, offset);
        self.console
            .output
            .update(cx, |output, cx| output.push(line, cx));
    }

    fn push_log(
        &mut self,
        id: Option<u64>,
        connection: String,
        what: What,
        cx: &mut Context<Self>,
    ) {
        self.console.log.push(
            id,
            Entry {
                at: SystemTime::now(),
                connection,
                what,
                notices: Vec::new(),
            },
        );
        self.show_log_entry(None, 0, cx);
    }

    fn on_console_store_event(
        &mut self,
        _: &Entity<crate::database_store::DatabaseStore>,
        event: &StoreEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            StoreEvent::Ran {
                request,
                connection,
                result,
                took,
            } => self.console_ran(*request, connection, result, *took, window, cx),
            StoreEvent::Notice {
                request, notice, ..
            } => {
                // The connect's notices are held under 0, which no request has.
                let id = request.map_or(0, |r| r.0);
                self.console.log.notice(id, notice.clone());
            }
            StoreEvent::Opened { name, result, .. } => {
                let what = match result {
                    Ok((info, took)) => What::Connected {
                        info: info.clone(),
                        took: *took,
                    },
                    Err(error) => What::NotConnected(error.clone()),
                };
                self.push_log(Some(0), name.clone(), what, cx);
            }
            StoreEvent::Closed {
                connection,
                name,
                reason,
            } => {
                self.push_log(None, name.clone(), What::Closed(reason.clone()), cx);
                // Nothing is kept on a closed connection.
                for source in self.console.results.values_mut() {
                    if &source.connection == connection {
                        source.key = None;
                    }
                }
                self.transactions_changed(cx);
            }
            StoreEvent::RolledBack { name, .. } => {
                self.push_log(None, name.clone(), What::RolledBack, cx);
                self.console.output.update(cx, |o, cx| o.show_log(cx));
            }
            StoreEvent::Fetched {
                request, result, ..
            } => self.console_fetched(*request, result, cx),
            StoreEvent::Counted {
                request, result, ..
            } => self.console_counted(*request, result, cx),
            StoreEvent::Ended {
                request,
                commit,
                result,
                took,
                ..
            } => {
                let name = self.console.ends.remove(request).unwrap_or_default();
                let what = What::Ended {
                    commit: *commit,
                    result: result.clone(),
                    took: *took,
                };
                self.push_log(Some(request.0), name, what, cx);
                self.console.output.update(cx, |o, cx| o.show_log(cx));
            }
            StoreEvent::Transaction {
                connection,
                mode,
                state,
                mode_changed,
            } => {
                // The mode's own change (a statement's and an end's changes
                // of state have their entries already).
                if *mode_changed {
                    let name = self
                        .databases
                        .store
                        .read(cx)
                        .info(connection)
                        .map(|info| info.name)
                        .unwrap_or_default();
                    self.push_log(None, name, What::Mode(*mode), cx);
                }
                if *state != TransactionState::Idle {
                    self.console.close_confirmed = false;
                }
                self.transactions_changed(cx);
            }
            StoreEvent::Connection(_) => cx.notify(),
            StoreEvent::Connections => self.sync_sql_editors(cx),
            StoreEvent::Changed { name, .. } => self.notify(
                Level::Info,
                format!("{name} changed in its connections file"),
                Some("It keeps the settings it was opened with: disconnect and connect again to use the new ones".into()),
                cx,
            ),
            StoreEvent::Password { .. } | StoreEvent::Tested { .. } => {}
        }
    }

    /// The output tool's line about transactions: the first connection
    /// with one open.
    fn transactions_changed(&mut self, cx: &mut Context<Self>) {
        let status = self
            .databases
            .store
            .read(cx)
            .connections()
            .into_iter()
            .find_map(|info| {
                let (words, bad) = transaction_words(info.transaction)?;
                Some((SharedString::from(format!("{}: {words}", info.name)), bad))
            });
        self.console
            .output
            .update(cx, |output, cx| output.set_status(status, cx));
        cx.notify();
    }

    fn console_ran(
        &mut self,
        request: RequestId,
        connection: &ConnectionId,
        result: &Result<Outcome, weep_db::Error>,
        took: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut pending) = self.console.pending.remove(&request) else {
            return;
        };
        let path = pending.path.clone();
        // Edits made while it ran: the error's place is in the text as it
        // is now, and none where an edit took the char it was at.
        let edits = path
            .as_deref()
            .and_then(|path| self.console_edits_since(path, pending.version, cx));
        let error_at = match (result, &edits) {
            (Err(error), Some(edits)) => {
                log::position(pending.sent.start, &pending.sent.sql, error).and_then(|at| {
                    match follow(at..at + 1, edits) {
                        (_, true) => None,
                        (moved, false) => Some(moved.start),
                    }
                })
            }
            (Err(error), None) => log::position(pending.sent.start, &pending.sent.sql, error),
            _ => None,
        };
        if let (Some(start), Some(edits)) = (pending.sent.start, &edits) {
            pending.sent.start = Some(follow(start..start, edits).0.start);
        }
        if let Some(path) = &path {
            self.mark_running(path, None, cx);
        }
        // What the run had still to send, dropped by an error.
        let mut after = 0;
        if let (Err(_), Some(batch)) = (result, pending.batch) {
            if let Some(at) = self.console.batches.iter().position(|b| b.id == batch) {
                after = self.console.batches.remove(at).rest.len();
            }
        }
        self.console
            .log
            .ran(request.0, &pending.sent, result, took, SystemTime::now());
        self.show_log_entry(path.as_deref(), after, cx);
        let output = self.console.output.clone();
        // What the database holds changed, or an `ATTACH` or `USE` changed
        // what the session sees (whatever the statement gave:
        // DuckDB answers a `CREATE TABLE AS` with a count's row).
        let defines = matches!(pending.purpose, Purpose::Statement { .. })
            && script::reshapes(&pending.sent.sql);
        if result.is_ok() && defines {
            self.databases
                .store
                .update(cx, |store, cx| store.refresh(connection, None, cx));
        }
        match (&pending.purpose, result) {
            (Purpose::Statement { key, title }, Ok(Outcome::Rows(rows))) => {
                let source = ResultSource {
                    connection: connection.clone(),
                    sql: pending.sent.sql.clone(),
                    page: 0,
                    title: title.clone(),
                    // The session keeps it only where there is more.
                    key: rows.more.then_some(*key),
                    total: (!rows.more).then_some(rows.rows.len()),
                };
                self.show_result(rows.clone(), source, window, cx);
            }
            (Purpose::Statement { .. }, Ok(_)) => output.update(cx, |o, cx| o.show_log(cx)),
            (_, Err(error)) => {
                output.update(cx, |o, cx| o.show_log(cx));
                if let (Some(path), Some(at)) = (&path, error_at) {
                    self.mark_console_error(path, at, error.to_string(), cx);
                }
            }
        }
        if let (Ok(_), Some(batch)) = (result, pending.batch) {
            self.send_next(batch, cx);
        }
    }

    /// Shows rows in the result tab that is free, or in a new one.
    fn show_result(
        &mut self,
        rows: ResultSet,
        source: ResultSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let output = self.console.output.clone();
        let title = match &source.title {
            Some(title) => title.clone(),
            None => result_title(&source.sql),
        };
        let total = source.total;
        let grid = match output.read(cx).free_grid() {
            Some(grid) => {
                // The tab's last result is closed for this one.
                if let Some(old) = self.console.results.remove(&grid.entity_id()) {
                    self.discard_kept(&old, cx);
                }
                grid.update(cx, |g, cx| g.set_page(rows, 0, total, cx));
                grid
            }
            None => {
                let grid = cx.new(|cx| DataGrid::for_result(rows, cx));
                self.host_grid(&grid, window, cx);
                let sub = cx.subscribe(&grid, |this, grid, event: &GridEvent, cx| {
                    if let GridEvent::Page(request) = event {
                        this.console_page(&grid, *request, cx);
                    }
                });
                self.console._grids.push(sub);
                grid
            }
        };
        grid.update(cx, |g, _| {
            g.set_export_name(title.trim_end_matches('…').trim())
        });
        // Step 7: what the grid edits (`workspace/grid_edits.rs`).
        self.grid_source(&grid, &source.connection, &source.sql, cx);
        self.console.results.insert(grid.entity_id(), source);
        output.update(cx, |o, cx| o.show_result(grid, title, cx));
    }

    /// Closes the result a tab kept on its connection.
    fn discard_kept(&mut self, source: &ResultSource, cx: &mut Context<Self>) {
        if let Some(key) = source.key {
            let connection = source.connection.clone();
            self.databases
                .store
                .update(cx, |store, _| store.discard(&connection, key));
        }
    }

    /// Another page of a result, or its count: read from the result the
    /// tab keeps open.
    fn console_page(
        &mut self,
        grid: &Entity<DataGrid>,
        request: PageRequest,
        cx: &mut Context<Self>,
    ) {
        let id = grid.entity_id();
        let Some(source) = self.console.results.get(&id) else {
            return;
        };
        let step = page_step(request, source.page, source.total);
        if step == PageStep::Nothing {
            return;
        }
        let Some(key) = source.key else {
            self.notify(
                Level::Info,
                "The result is closed",
                Some("Run the statement again for its other rows".into()),
                cx,
            );
            return;
        };
        // One request of a grid at a time.
        if self.console.asked.values().any(|asked| match asked {
            Asked::Page { grid, .. } | Asked::Count { grid, .. } => *grid == id,
        }) {
            return;
        }
        let connection = source.connection.clone();
        let store = self.databases.store.clone();
        let (request, asked) = match step {
            PageStep::Fetch(page) => (
                store.update(cx, |store, cx| {
                    store.fetch(&connection, key, page * PAGE_ROWS, PAGE_ROWS, cx)
                }),
                Asked::Page { grid: id, page },
            ),
            PageStep::Count { then_last } => (
                store.update(cx, |store, cx| store.count(&connection, key, cx)),
                Asked::Count {
                    grid: id,
                    then_last,
                },
            ),
            PageStep::Nothing => return,
        };
        match request {
            Some(request) => {
                self.console.asked.insert(request, asked);
            }
            None => {
                if let Some(source) = self.console.results.get_mut(&id) {
                    source.key = None;
                }
                self.notify(
                    Level::Info,
                    "The result is closed",
                    Some("Its connection is closed: run the statement again".into()),
                    cx,
                );
            }
        }
    }

    fn console_fetched(
        &mut self,
        request: RequestId,
        result: &Result<ResultSet, weep_db::Error>,
        cx: &mut Context<Self>,
    ) {
        let Some(Asked::Page { grid, page }) = self.console.asked.remove(&request) else {
            return;
        };
        let view = self.console.output.read(cx).grid_of(grid);
        let Some(source) = self.console.results.get_mut(&grid) else {
            return;
        };
        match result {
            Ok(rows) if rows.rows.is_empty() && page > 0 => {
                // Fewer rows than counted (the count was of an earlier run).
                self.notify(Level::Info, "No more rows", None, cx);
            }
            Ok(rows) => {
                source.page = page;
                let total = source.total;
                if let Some(view) = view {
                    view.update(cx, |g, cx| g.set_page(rows.clone(), page, total, cx));
                }
            }
            Err(error) => {
                source.key = None;
                self.notify_error("Cannot read the page", error.to_string(), cx);
            }
        }
    }

    fn console_counted(
        &mut self,
        request: RequestId,
        result: &Result<u64, weep_db::Error>,
        cx: &mut Context<Self>,
    ) {
        let Some(Asked::Count { grid, then_last }) = self.console.asked.remove(&request) else {
            return;
        };
        let Some(source) = self.console.results.get_mut(&grid) else {
            return;
        };
        match result {
            Ok(total) => {
                let total = usize::try_from(*total).unwrap_or(usize::MAX);
                source.total = Some(total);
                // The page shown again with its total (the session has its
                // rows), or the last.
                let page = match then_last {
                    true => last_page(total),
                    false => source.page,
                };
                if let (Some(key), Some(grid_view)) =
                    (source.key, self.console.output.read(cx).grid_of(grid))
                {
                    let connection = source.connection.clone();
                    let request = self.databases.store.update(cx, |store, cx| {
                        store.fetch(&connection, key, page * PAGE_ROWS, PAGE_ROWS, cx)
                    });
                    if let Some(request) = request {
                        self.console.asked.insert(
                            request,
                            Asked::Page {
                                grid: grid_view.entity_id(),
                                page,
                            },
                        );
                    }
                }
            }
            Err(error) => {
                source.key = None;
                self.notify_error("Cannot count the rows", error.to_string(), cx);
            }
        }
    }

    // ---- in the editor --------------------------------------------------------------

    fn drop_console_source(doc: &Entity<Document>, source: &'static str, cx: &mut App) {
        doc.update(cx, |d, cx| {
            if !d.has_diagnostics_from(source) {
                return;
            }
            if !d.drop_diagnostics_from(source, cx) {
                // It was the last source: back to the parser's errors.
                d.clear_server_state(cx);
            }
        });
    }

    /// Marks `range` of the file as running, or with none takes the mark
    /// away.
    fn mark_running(&mut self, path: &Path, range: Option<Range<usize>>, cx: &mut Context<Self>) {
        let Some(doc) = self.console_document(path, cx) else {
            return;
        };
        match range {
            Some(range) => doc.update(cx, |d, cx| {
                let version = d.buffer.version();
                let problem = Problem {
                    range,
                    message: "running…".to_string(),
                    severity: Severity::Info,
                    unused: false,
                    deprecated: false,
                    diagnostic: None,
                };
                d.set_diagnostics_from(RUNNING_SOURCE, version, vec![problem], cx);
            }),
            None => Self::drop_console_source(&doc, RUNNING_SOURCE, cx),
        }
    }

    /// An error's place in the file: a problem at that char, taken away by
    /// the file's next edit.
    fn mark_console_error(
        &mut self,
        path: &Path,
        at: usize,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.console_document(path, cx) else {
            return;
        };
        let marked = doc.update(cx, |d, cx| {
            let version = d.buffer.version();
            let end = (at + 1).min(d.buffer.len_chars());
            let problem = Problem {
                range: at.min(end)..end,
                message,
                severity: Severity::Error,
                unused: false,
                deprecated: false,
                diagnostic: None,
            };
            d.set_diagnostics_from(ERROR_SOURCE, version, vec![problem], cx);
            version
        });
        // The document moves the mark through edits; an edit at the
        // marked char takes it away.
        let path = path.to_path_buf();
        let mut kept = (marked, at..at + 1);
        let sub = cx.subscribe(
            &doc,
            move |this, doc, _: &crate::document::DocumentEvent, cx| {
                let buffer = &doc.read(cx).buffer;
                let now = buffer.version();
                if now == kept.0 {
                    return;
                }
                match buffer
                    .edits_since(kept.0)
                    .map(|e| follow(kept.1.clone(), &e))
                {
                    Some((moved, false)) => kept = (now, moved),
                    _ => this.clear_console_error(&path, cx),
                }
            },
        );
        self.console.errors.insert(doc.entity_id(), sub);
    }

    fn clear_console_error(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(doc) = self.console_document(path, cx) else {
            return;
        };
        if self.console.errors.remove(&doc.entity_id()).is_some() {
            Self::drop_console_source(&doc, ERROR_SOURCE, cx);
        }
    }

    // ---- transactions -------------------------------------------------------------

    fn end_transaction(&mut self, commit: bool, cx: &mut Context<Self>) {
        let Some(info) = self.transaction_connection(cx) else {
            self.notify(Level::Info, "No connection chosen", None, cx);
            return;
        };
        let request = self.databases.store.update(cx, |store, cx| {
            if commit {
                store.commit(&info.id, cx)
            } else {
                store.rollback(&info.id, cx)
            }
        });
        match request {
            Some(request) => {
                self.console.ends.insert(request, info.name);
                self.reveal_output(cx);
            }
            None => self.notify(
                Level::Info,
                format!("{} is not connected", info.name),
                None,
                cx,
            ),
        }
    }

    /// `weep/database/commit`.
    fn database_commit(&mut self, _: &DatabaseCommit, _: &mut Window, cx: &mut Context<Self>) {
        self.end_transaction(true, cx);
    }

    /// `weep/database/rollback`.
    fn database_rollback(&mut self, _: &DatabaseRollback, _: &mut Window, cx: &mut Context<Self>) {
        self.end_transaction(false, cx);
    }

    /// `weep/database/toggle-transaction-mode`: auto (each statement
    /// commits) or manual, for this run of WEEP; the connections file's
    /// `transactions` is the mode a connection starts with.
    fn database_toggle_transaction_mode(
        &mut self,
        _: &DatabaseToggleTransactionMode,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(info) = self.transaction_connection(cx) else {
            self.notify(Level::Info, "No connection chosen", None, cx);
            return;
        };
        if info.transaction != TransactionState::Idle {
            self.notify(
                Level::Info,
                "A transaction is open",
                Some("Commit or roll back before changing the mode".into()),
                cx,
            );
            return;
        }
        let mode = match info.mode {
            Transactions::Auto => Transactions::Manual,
            Transactions::Manual => Transactions::Auto,
        };
        self.databases
            .store
            .update(cx, |store, cx| store.set_transactions(&info.id, mode, cx));
    }

    /// Disconnects, asking first where a transaction is open: closing the
    /// connection rolls it back.
    pub(super) fn disconnect_asking(&mut self, id: &ConnectionId, cx: &mut Context<Self>) {
        let store = self.databases.store.clone();
        let Some(info) = store.read(cx).info(id) else {
            return;
        };
        if info.transaction == TransactionState::Idle {
            store.update(cx, |store, cx| store.disconnect(id, cx));
            return;
        }
        let id = id.clone();
        let name = info.name.clone();
        self.confirm(
            format!("Disconnect from {}?", info.name),
            Some("A transaction is open. Disconnecting without a commit rolls it back.".into()),
            vec![
                DialogButton::primary("Commit and Disconnect"),
                DialogButton::dangerous("Roll Back and Disconnect"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |this, choice, cx| match choice {
                0 => {
                    let request = store.update(cx, |store, cx| {
                        let request = store.commit(&id, cx);
                        store.close_when_done(&id);
                        request
                    });
                    if let Some(request) = request {
                        this.console.ends.insert(request, name);
                    }
                }
                1 => store.update(cx, |store, cx| store.disconnect(&id, cx)),
                _ => {}
            },
        );
    }

    /// The connections with a transaction open, by name.
    pub(super) fn open_transactions(&self, cx: &App) -> Vec<String> {
        let connections = self.databases.store.read(cx).connections();
        connections
            .into_iter()
            .filter(|info| info.transaction != TransactionState::Idle)
            .map(|info| info.name)
            .collect()
    }

    /// Whether closing this window must ask about open transactions first.
    pub(super) fn transactions_hold(&self, cx: &App) -> bool {
        !self.console.close_confirmed && !self.open_transactions(cx).is_empty()
    }

    /// Asks whether to close with transactions open (closing rolls them
    /// back); `then` runs on yes. False where there is nothing to ask.
    pub(super) fn ask_about_transactions(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Workspace, &mut Context<Workspace>) + 'static,
    ) -> bool {
        if !self.transactions_hold(cx) {
            return false;
        }
        let names = self.open_transactions(cx).join(", ");
        self.confirm(
            "Close with a transaction open?".into(),
            Some(format!("{names}: closing the connection rolls the transaction back.").into()),
            vec![
                DialogButton::dangerous("Roll Back and Close"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |this, choice, cx| {
                if choice == 0 {
                    this.console.close_confirmed = true;
                    // Once this dialog has given the focus back.
                    let entity = cx.entity();
                    cx.defer(move |cx| entity.update(cx, |this, cx| then(this, cx)));
                }
            },
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database_store::{Busy, ConnectionState};

    fn id(key: &str) -> ConnectionId {
        ConnectionId {
            scope: Scope::Workspace,
            key: key.to_string(),
        }
    }

    fn info(key: &str) -> ConnectionInfo {
        ConnectionInfo {
            id: id(key),
            name: key.to_string(),
            driver: Driver::Sqlite,
            state: ConnectionState::Disconnected,
            server: None,
            busy: Busy::Idle,
            catalog: None,
            cached: false,
            read_error: None,
            mode: Transactions::Auto,
            transaction: TransactionState::Idle,
        }
    }

    #[test]
    fn a_sql_file_is_a_console() {
        assert!(is_sql(Path::new("query.sql")));
        assert!(is_sql(Path::new("db/migrations/001_INIT.SQL")));
        assert!(!is_sql(Path::new("query.sql.bak")));
        assert!(!is_sql(Path::new("main.rs")));
        assert!(!is_sql(Path::new("sql")));
    }

    #[test]
    fn a_run_sends_the_caret_s_statement_the_selection_or_the_file() {
        let text = "select 1;\n\nselect 2;\nselect 3";
        let sqls = |selection: Range<usize>, whole: bool| -> Vec<String> {
            pieces(text, &Driver::Sqlite, selection, whole)
                .into_iter()
                .map(|p| p.sql)
                .collect()
        };
        // The caret in the second statement.
        assert_eq!(sqls(14..14, false), ["select 2"]);
        // A selection across the last two.
        assert_eq!(sqls(11..29, false), ["select 2", "select 3"]);
        assert_eq!(sqls(0..0, true), ["select 1", "select 2", "select 3"]);
        // Where each is in the file, for the mark and an error's place.
        let all = pieces(text, &Driver::Sqlite, 0..0, true);
        assert_eq!(all[1].range, 11..19);
        assert!(pieces("  \n-- nothing\n", &Driver::Sqlite, 0..0, true).is_empty());
    }

    #[test]
    fn a_page_is_read_from_the_kept_result_and_counted_only_when_asked() {
        use PageRequest::*;
        assert_eq!(last_page(1), 0);
        assert_eq!(last_page(PAGE_ROWS), 0);
        assert_eq!(last_page(PAGE_ROWS + 1), 1);
        assert_eq!(last_page(0), 0);
        // No total yet: Next and Previous move, Last counts first.
        assert_eq!(page_step(Next, 0, None), PageStep::Fetch(1));
        assert_eq!(page_step(Previous, 2, None), PageStep::Fetch(1));
        assert_eq!(page_step(Previous, 0, None), PageStep::Nothing);
        assert_eq!(page_step(First, 3, None), PageStep::Fetch(0));
        assert_eq!(
            page_step(Last, 1, None),
            PageStep::Count { then_last: true }
        );
        assert_eq!(
            page_step(Count, 1, None),
            PageStep::Count { then_last: false }
        );
        // Counted: Last is a page, Count asks nothing again.
        let total = Some(3 * PAGE_ROWS + 7);
        assert_eq!(page_step(Last, 0, total), PageStep::Fetch(3));
        assert_eq!(page_step(Last, 3, total), PageStep::Nothing);
        assert_eq!(page_step(Next, 3, total), PageStep::Nothing);
        assert_eq!(page_step(Count, 0, total), PageStep::Nothing);
    }

    #[test]
    fn a_range_follows_the_edits_and_knows_when_one_touched_it() {
        let edit = |offset, old_len, new_len| weep_text::Edit {
            version: 0,
            offset,
            old_len,
            new_len,
        };
        // Three chars typed before it, then one deleted before it.
        assert_eq!(
            follow(10..15, &[edit(0, 0, 3), edit(1, 1, 0)]),
            (12..17, false)
        );
        // After it: it stays.
        assert_eq!(follow(10..15, &[edit(20, 2, 0)]), (10..15, false));
        // Typed inside, at its start, or at its end: touched.
        assert_eq!(follow(10..15, &[edit(12, 0, 4)]), (10..19, true));
        assert!(follow(10..11, &[edit(10, 0, 1)]).1);
        assert!(follow(10..11, &[edit(11, 0, 1)]).1);
        // Deleted whole: an empty range where it was.
        assert_eq!(follow(10..15, &[edit(8, 10, 0)]), (8..8, true));
    }

    #[test]
    fn a_table_is_selected_by_its_quoted_name() {
        let main = Schema {
            name: "main".into(),
            ..Schema::default()
        };
        assert_eq!(
            table_select(&Driver::Sqlite, &main, "orders"),
            r#"SELECT * FROM "main"."orders""#
        );
        let odd = Schema {
            database: Some("lake".into()),
            name: "raw data".into(),
            ..Schema::default()
        };
        assert_eq!(
            table_select(&Driver::Duckdb, &odd, r#"say "hi""#),
            r#"SELECT * FROM "lake"."raw data"."say ""hi""""#
        );
        // PostgreSQL's database is the connection's.
        let public = Schema {
            database: Some("shop".into()),
            name: "public".into(),
            ..Schema::default()
        };
        assert_eq!(
            table_select(&Driver::Postgresql, &public, "Orders"),
            r#"SELECT * FROM "public"."Orders""#
        );
    }

    #[test]
    fn a_file_runs_on_its_choice_or_on_the_only_connection() {
        let one = [info("shop")];
        let two = [info("shop"), info("lake")];
        assert_eq!(attached(None, &[]), None);
        // One connection: offered without a choice.
        assert_eq!(attached(None, &one), Some(0));
        assert_eq!(attached(None, &two), None);
        assert_eq!(attached(Some(&id("lake")), &two), Some(1));
        // A choice that is gone from the file.
        assert_eq!(attached(Some(&id("old")), &two), None);
        assert_eq!(attached(Some(&id("old")), &one), Some(0));
    }

    #[test]
    fn the_status_item_names_the_connection_and_its_transaction() {
        assert_eq!(status_words(None).0, "No connection");
        let mut shop = info("shop");
        assert_eq!(status_words(Some(&shop)).0, "shop");
        shop.mode = Transactions::Manual;
        assert_eq!(status_words(Some(&shop)).0, "shop (manual)");
        shop.transaction = TransactionState::Open;
        assert_eq!(
            status_words(Some(&shop)).0,
            "shop (manual): transaction open"
        );
        shop.transaction = TransactionState::Failed;
        assert_eq!(
            status_words(Some(&shop)).0,
            "shop (manual): transaction failed"
        );
        assert_eq!(transaction_words(TransactionState::Idle), None);
        assert_eq!(
            transaction_words(TransactionState::Failed),
            Some(("transaction failed", true))
        );
    }

    #[test]
    fn attachments_are_kept_by_the_file_s_path_in_the_workspace() {
        let root = Path::new("/work/shop");
        let mut attached = HashMap::new();
        attached.insert(root.join("db/query.sql"), id("7"));
        attached.insert(
            root.join("report.sql"),
            ConnectionId {
                scope: Scope::User,
                key: "warehouse".into(),
            },
        );
        let json = attachments_to_json(root, &attached);
        assert_eq!(
            json,
            serde_json::json!({
                "db/query.sql": {"scope": "workspace", "key": "7"},
                "report.sql": {"scope": "user", "key": "warehouse"},
            })
        );
        assert_eq!(attachments_from_json(root, Some(&json)), attached);
        assert!(attachments_from_json(root, None).is_empty());
        assert!(attachments_from_json(root, Some(&serde_json::json!([1]))).is_empty());
    }

    #[test]
    fn a_failed_statement_s_entry_points_into_its_file() {
        let text = "select 1;\nselect * from nowhere;\nselect 3;";
        let mut log = Log::default();
        let sent = Sent {
            connection: "pg".into(),
            sql: "select * from nowhere".into(),
            start: Some(10),
        };
        let error = weep_db::Error {
            message: "relation \"nowhere\" does not exist".into(),
            code: Some("42P01".into()),
            position: Some(14),
            ..weep_db::Error::default()
        };
        log.ran(
            3,
            &sent,
            &Err(error),
            Duration::from_millis(2),
            SystemTime::UNIX_EPOCH + Duration::from_millis(3_723_004),
        );
        let entry = log.entries().next_back().unwrap();
        let path = Path::new("/w/query.sql");
        let line = shown(entry, Some(text), Some(path), 1, 3600);
        assert_eq!(line.time, "02:02:03.004");
        assert_eq!(line.heading.as_deref(), Some("pg> select * from nowhere"));
        assert!(line.failed);
        assert_eq!(line.target, Some((path.to_path_buf(), 24)));
        assert!(line.lines[0].contains("nowhere"), "{:?}", line.lines);
        assert_eq!(line.lines[1], "the statement after it was not run");
        // Run from no file (a table's rows): nowhere to go.
        assert_eq!(shown(entry, None, None, 0, 0).target, None);
        assert_eq!(
            shown(entry, None, None, 3, 0).lines[1],
            "the 3 statements after it were not run"
        );
    }
}
