//! The Database tool (the databases pack, step 4; `docs/roadmap.md`): the
//! explorer tree over the workspace's connections, from the
//! [`DatabaseStore`] (`database_store.rs`).
//!
//! The tree ([`tree_rows`], tested): a connection (its state in the note:
//! the database's name and version, "connecting…", or the database's own
//! error), under it the databases where the catalog has that level more
//! than once (DuckDB), then the schemas (the database's own last, a schema
//! only named marked so and read when it is opened on an open connection),
//! in a schema the groups that have something (Tables, Views, Routines,
//! Sequences, each with its count), a table's parts the same way (Columns,
//! Keys, Foreign Keys, Indexes, Checks, Triggers) and their rows: a column
//! with its type, `not null` and default, a key with its columns, a
//! foreign key with what it points at. The catalog shown before a connect
//! is the cache's.
//!
//! A click selects and folds; a double click or Enter on a closed
//! connection opens it (nothing connects otherwise), and on a table asks
//! for its rows ([`DatabaseToolEvent::OpenTable`], for the data grid). The
//! right click and the `weep/database/*` actions act on the selected row
//! ([`verbs`], tested).
//!
//! Fleet has no such tool. The rows are the file tree's (its pitch, inset,
//! indent and washes), the header the Breakpoints tool's, the empty tool
//! Fleet's; the words, the icons and the panel are WEEP's own, estimates
//! (`docs/fleet-probe.md`). DataGrip's explorer gave the behaviour only:
//! groups with counts, a column's type and default beside its name.

use crate::actions::DatabaseOpenConnections;
use crate::assets::icon;
use crate::database_store::{
    Busy, ConnectionId, ConnectionInfo, ConnectionState, DatabaseStore, StoreEvent,
};
use crate::debug_tool::section_title;
use crate::empty_state::{EmptyButton, EmptyState};
use crate::git_tool::tui_list;
use crate::menu::MenuEntry;
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::scrollbar::scrollbar;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, ClipboardItem, Context, ElementId, Entity,
    EventEmitter, FocusHandle, Focusable, Hsla, MouseButton, MouseDownEvent, Pixels, Point, Render,
    SharedString, Subscription, UniformListScrollHandle, Window,
};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use weep_db::catalog::{
    quote, Catalog, Check, Column, ForeignKey, Index, Key, Routine, RoutineKind, Schema, Table,
    TableKind,
};
use weep_db::Driver;

/// A schema's groups, in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Tables,
    Views,
    Routines,
    Sequences,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Tables => "Tables",
            Group::Views => "Views",
            Group::Routines => "Routines",
            Group::Sequences => "Sequences",
        }
    }
}

/// A table's parts, in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Columns,
    Keys,
    ForeignKeys,
    Indexes,
    Checks,
    Triggers,
}

impl Part {
    pub const ALL: [Part; 6] = [
        Part::Columns,
        Part::Keys,
        Part::ForeignKeys,
        Part::Indexes,
        Part::Checks,
        Part::Triggers,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Part::Columns => "Columns",
            Part::Keys => "Keys",
            Part::ForeignKeys => "Foreign Keys",
            Part::Indexes => "Indexes",
            Part::Checks => "Checks",
            Part::Triggers => "Triggers",
        }
    }
}

/// One level of the way from a connection down to a row.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Database(String),
    /// By `Schema::key`.
    Schema(String),
    Group(Group),
    /// A table or a view, by name.
    Table(String),
    Part(Part),
    /// A part's or a group's row, by its place in the catalog's list.
    Item(usize),
    /// A line that says something in place of rows ("Not connected").
    Note,
}

/// A row of the tree: its connection and the way down. The connection's
/// own row has an empty way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    pub connection: ConnectionId,
    pub path: Vec<Step>,
}

impl Node {
    pub fn connection(id: &ConnectionId) -> Node {
        Node {
            connection: id.clone(),
            path: Vec::new(),
        }
    }

    fn child(&self, step: Step) -> Node {
        let mut path = self.path.clone();
        path.push(step);
        Node {
            connection: self.connection.clone(),
            path,
        }
    }

    pub fn depth(&self) -> usize {
        self.path.len()
    }

    pub fn is_connection(&self) -> bool {
        self.path.is_empty()
    }

    /// The schema the row is in or is, by its key.
    pub fn schema(&self) -> Option<&str> {
        self.path.iter().find_map(|step| match step {
            Step::Schema(key) => Some(key.as_str()),
            _ => None,
        })
    }

    /// The table the row is in or is.
    pub fn table(&self) -> Option<&str> {
        self.path.iter().find_map(|step| match step {
            Step::Table(name) => Some(name.as_str()),
            _ => None,
        })
    }

    /// Whether the row is a table's or a view's own.
    pub fn is_table(&self) -> bool {
        matches!(self.path.last(), Some(Step::Table(_)))
    }
}

/// What a row shows before its label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Connection,
    Database,
    Schema,
    Folder,
    Table,
    View,
    Column,
    Key,
    ForeignKey,
    Index,
    Check,
    Trigger,
    Routine,
    Sequence,
    None,
}

impl Mark {
    /// The Fleet skin's icon and the tui skin's glyph (estimates: Fleet
    /// has no such tool).
    pub fn icon(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Mark::Connection | Mark::Database => ("weep/database", "◆"),
            Mark::Schema => ("expui/toolwindows/structure", "⊡"),
            Mark::Folder => ("weep/folder-outline", "▫"),
            Mark::Table => ("weep/table", "⌸"),
            Mark::View => ("expui/general/show", "◫"),
            Mark::Column => ("weep/column", "▪"),
            Mark::Key => ("weep/key", "*"),
            Mark::ForeignKey => ("weep/key", "→"),
            Mark::Index => ("expui/toolwindows/find", "≡"),
            Mark::Check => ("weep/check", "✓"),
            Mark::Trigger => ("expui/actions/lightning", "!"),
            Mark::Routine => ("expui/nodes/tag", "ƒ"),
            Mark::Sequence => ("expui/general/moreHorizontal", "#"),
            Mark::None => return None,
        })
    }
}

/// How a row's texts are coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// The database's own objects, a line that only says something.
    Dim,
    /// The note is the database's error.
    Error,
}

/// What can be done to a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Connect,
    Disconnect,
    Refresh,
    Cancel,
    Test,
    CopyName,
    CopyQualifiedName,
    OpenConnections,
}

impl Verb {
    /// The action's id (`docs/weep-ids.md`).
    pub fn id(self) -> &'static str {
        match self {
            Verb::Connect => "weep/database/connect",
            Verb::Disconnect => "weep/database/disconnect",
            Verb::Refresh => "weep/database/refresh",
            Verb::Cancel => "weep/database/cancel",
            Verb::Test => "weep/database/test-connection",
            Verb::CopyName => "weep/database/copy-name",
            Verb::CopyQualifiedName => "weep/database/copy-qualified-name",
            Verb::OpenConnections => "weep/database/open-connections",
        }
    }

    /// The menu row's words (the action's own title says "Database", which
    /// the tool's menu need not).
    pub fn label(self) -> &'static str {
        match self {
            Verb::Connect => "Connect",
            Verb::Disconnect => "Disconnect",
            Verb::Refresh => "Refresh",
            Verb::Cancel => "Cancel",
            Verb::Test => "Test Connection",
            Verb::CopyName => "Copy Name",
            Verb::CopyQualifiedName => "Copy Qualified Name",
            Verb::OpenConnections => "Open Connections File",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub node: Node,
    /// `None`: nothing under it.
    pub open: Option<bool>,
    pub mark: Mark,
    pub label: String,
    /// The secondary text after the label.
    pub note: String,
    pub tone: Tone,
    /// What Copy Name copies, where the row has a name.
    pub name: Option<String>,
    /// The button at a connection row's end.
    pub quick: Option<Verb>,
}

impl Row {
    fn new(node: Node, mark: Mark, label: impl Into<String>) -> Row {
        let label = label.into();
        Row {
            node,
            open: None,
            mark,
            name: Some(label.clone()),
            label,
            note: String::new(),
            tone: Tone::Normal,
            quick: None,
        }
    }

    fn note(mut self, note: impl Into<String>) -> Row {
        self.note = note.into();
        self
    }

    fn nameless(mut self) -> Row {
        self.name = None;
        self
    }

    fn dim(mut self, dim: bool) -> Row {
        if dim {
            self.tone = Tone::Dim;
        }
        self
    }

    fn folds(mut self, open: &BTreeSet<Node>) -> Row {
        self.open = Some(open.contains(&self.node));
        self
    }

    fn is_open(&self) -> bool {
        self.open == Some(true)
    }
}

/// A line in place of rows.
fn said(parent: &Node, text: &str) -> Row {
    Row::new(parent.child(Step::Note), Mark::None, text)
        .nameless()
        .dim(true)
}

/// A connection row's note: what the connection is, or what went wrong.
pub fn connection_note(info: &ConnectionInfo) -> (String, Tone) {
    let server = || match &info.server {
        Some(server) if !server.product.is_empty() => {
            format!("{} {}", server.product, server.version)
                .trim()
                .to_string()
        }
        _ => info.driver.name().to_string(),
    };
    match &info.state {
        ConnectionState::Failed(message) => (first_line(message), Tone::Error),
        ConnectionState::Connecting => ("connecting…".to_string(), Tone::Normal),
        ConnectionState::Connected => match (info.busy, &info.read_error) {
            (Busy::Reading, _) => (format!("{}, reading…", server()), Tone::Normal),
            (Busy::Running, _) => (format!("{}, running…", server()), Tone::Normal),
            (Busy::Idle, Some(error)) => (first_line(error), Tone::Error),
            (Busy::Idle, None) => (server(), Tone::Normal),
        },
        ConnectionState::Disconnected => (server(), Tone::Normal),
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}

/// The button at a connection row's end.
pub fn quick_verb(info: &ConnectionInfo) -> Verb {
    match (&info.state, info.busy) {
        (ConnectionState::Connecting, _) => Verb::Cancel,
        (ConnectionState::Connected, Busy::Idle) => Verb::Disconnect,
        (ConnectionState::Connected, _) => Verb::Cancel,
        (ConnectionState::Disconnected | ConnectionState::Failed(_), _) => Verb::Connect,
    }
}

fn columns(names: &[String]) -> String {
    format!("({})", names.join(", "))
}

/// A column's note: its type, then what else the catalog says of it.
pub fn column_note(column: &Column) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !column.type_name.is_empty() {
        parts.push(column.type_name.clone());
    }
    if column.not_null {
        parts.push("not null".into());
    }
    if column.generated {
        parts.push("generated".into());
    }
    if let Some(default) = &column.default {
        parts.push(format!("= {default}"));
    }
    parts.join(" ")
}

/// A key's label and note: its name where it has one, else its columns.
pub fn key_texts(key: &Key) -> (String, String) {
    let kind = if key.primary { "primary key" } else { "unique" };
    match &key.name {
        Some(name) => (name.clone(), format!("{kind} {}", columns(&key.columns))),
        None => (columns(&key.columns), kind.to_string()),
    }
}

/// A foreign key's label and note: where it points and what it does there.
pub fn foreign_key_texts(key: &ForeignKey) -> (String, String) {
    let mut target = match &key.schema {
        Some(schema) => format!("{schema}.{}", key.table),
        None => key.table.clone(),
    };
    if !key.to.is_empty() {
        target = format!("{target} {}", columns(&key.to));
    }
    let mut note = format!("→ {target}");
    if let Some(action) = &key.on_update {
        note.push_str(&format!(" on update {}", action.to_lowercase()));
    }
    if let Some(action) = &key.on_delete {
        note.push_str(&format!(" on delete {}", action.to_lowercase()));
    }
    match &key.name {
        Some(name) => (name.clone(), format!("{} {note}", columns(&key.columns))),
        None => (columns(&key.columns), note),
    }
}

pub fn index_note(index: &Index) -> String {
    let columns = columns(&index.columns);
    if index.unique {
        format!("unique {columns}")
    } else {
        columns
    }
}

pub fn check_texts(check: &Check) -> (String, String) {
    match &check.name {
        Some(name) => (name.clone(), check.expression.clone()),
        None => (check.expression.clone(), String::new()),
    }
}

pub fn routine_note(routine: &Routine) -> String {
    let mut note = format!("({})", routine.arguments);
    if let Some(returns) = &routine.returns {
        note.push_str(&format!(" → {returns}"));
    }
    match routine.kind {
        RoutineKind::Function => note,
        RoutineKind::Procedure => format!("{note} procedure"),
        RoutineKind::Aggregate => format!("{note} aggregate"),
        RoutineKind::Macro => format!("{note} macro"),
    }
}

/// Which group a table is listed in.
pub fn group_of(kind: TableKind) -> Group {
    match kind {
        TableKind::View | TableKind::MaterializedView => Group::Views,
        TableKind::Table | TableKind::Virtual | TableKind::Foreign => Group::Tables,
    }
}

fn table_note(table: &Table) -> &'static str {
    match table.kind {
        TableKind::Table | TableKind::View => "",
        TableKind::MaterializedView => "materialized",
        TableKind::Virtual => "virtual",
        TableKind::Foreign => "foreign",
    }
}

fn part_len(table: &Table, part: Part) -> usize {
    match part {
        Part::Columns => table.columns.len(),
        Part::Keys => table.keys.len(),
        Part::ForeignKeys => table.foreign_keys.len(),
        Part::Indexes => table.indexes.len(),
        Part::Checks => table.checks.len(),
        Part::Triggers => table.triggers.len(),
    }
}

/// Whether the catalog's schemas are shown under their databases: only
/// where it names more than one.
pub fn shows_databases(catalog: &Catalog) -> bool {
    let mut names = catalog.schemas.iter().filter_map(|s| s.database.as_deref());
    match names.next() {
        Some(first) => names.any(|name| name != first),
        None => false,
    }
}

/// The schemas in the order shown: the user's, then the database's own.
fn ordered(catalog: &Catalog) -> Vec<&Schema> {
    let (system, user): (Vec<&Schema>, Vec<&Schema>) =
        catalog.schemas.iter().partition(|schema| schema.system);
    user.into_iter().chain(system).collect()
}

fn table_rows(rows: &mut Vec<Row>, at: &Node, table: &Table, open: &BTreeSet<Node>) {
    for part in Part::ALL {
        let count = part_len(table, part);
        if count == 0 {
            continue;
        }
        let node = at.child(Step::Part(part));
        let row = Row::new(node.clone(), Mark::Folder, part.label())
            .nameless()
            .note(count.to_string())
            .folds(open);
        let is_open = row.is_open();
        rows.push(row);
        if !is_open {
            continue;
        }
        for ix in 0..count {
            let item = node.child(Step::Item(ix));
            rows.push(match part {
                Part::Columns => {
                    let column = &table.columns[ix];
                    Row::new(item, Mark::Column, &column.name).note(column_note(column))
                }
                Part::Keys => {
                    let key = &table.keys[ix];
                    let (label, note) = key_texts(key);
                    let mut row = Row::new(item, Mark::Key, label).note(note);
                    row.name = key.name.clone();
                    row
                }
                Part::ForeignKeys => {
                    let key = &table.foreign_keys[ix];
                    let (label, note) = foreign_key_texts(key);
                    let mut row = Row::new(item, Mark::ForeignKey, label).note(note);
                    row.name = key.name.clone();
                    row
                }
                Part::Indexes => {
                    let index = &table.indexes[ix];
                    Row::new(item, Mark::Index, &index.name).note(index_note(index))
                }
                Part::Checks => {
                    let check = &table.checks[ix];
                    let (label, note) = check_texts(check);
                    let mut row = Row::new(item, Mark::Check, label).note(note);
                    row.name = check.name.clone();
                    row
                }
                Part::Triggers => Row::new(item, Mark::Trigger, &table.triggers[ix].name),
            });
        }
    }
}

fn schema_rows(
    rows: &mut Vec<Row>,
    at: &Node,
    schema: &Schema,
    info: &ConnectionInfo,
    open: &BTreeSet<Node>,
) {
    if !schema.loaded {
        let text = match (&info.state, info.busy) {
            (ConnectionState::Connected, Busy::Reading) => "Reading…",
            (ConnectionState::Connected, _) => "Not read",
            _ => "Connect to read this schema",
        };
        rows.push(said(at, text));
        return;
    }
    let listed = |group: Group| -> Vec<&Table> {
        schema
            .tables
            .iter()
            .filter(|table| group_of(table.kind) == group)
            .collect()
    };
    let mut any = false;
    for group in [Group::Tables, Group::Views] {
        let tables = listed(group);
        if tables.is_empty() {
            continue;
        }
        any = true;
        let node = at.child(Step::Group(group));
        let row = Row::new(node.clone(), Mark::Folder, group.label())
            .nameless()
            .note(tables.len().to_string())
            .folds(open);
        let is_open = row.is_open();
        rows.push(row);
        if !is_open {
            continue;
        }
        for table in tables {
            let node = node.child(Step::Table(table.name.clone()));
            let mark = match group {
                Group::Views => Mark::View,
                _ => Mark::Table,
            };
            let row = Row::new(node.clone(), mark, &table.name)
                .note(table_note(table))
                .dim(table.system)
                .folds(open);
            let is_open = row.is_open();
            rows.push(row);
            if is_open {
                table_rows(rows, &node, table, open);
            }
        }
    }
    if !schema.routines.is_empty() {
        any = true;
        let node = at.child(Step::Group(Group::Routines));
        let row = Row::new(node.clone(), Mark::Folder, Group::Routines.label())
            .nameless()
            .note(schema.routines.len().to_string())
            .folds(open);
        let is_open = row.is_open();
        rows.push(row);
        if is_open {
            for (ix, routine) in schema.routines.iter().enumerate() {
                rows.push(
                    Row::new(node.child(Step::Item(ix)), Mark::Routine, &routine.name)
                        .note(routine_note(routine)),
                );
            }
        }
    }
    if !schema.sequences.is_empty() {
        any = true;
        let node = at.child(Step::Group(Group::Sequences));
        let row = Row::new(node.clone(), Mark::Folder, Group::Sequences.label())
            .nameless()
            .note(schema.sequences.len().to_string())
            .folds(open);
        let is_open = row.is_open();
        rows.push(row);
        if is_open {
            for (ix, name) in schema.sequences.iter().enumerate() {
                rows.push(Row::new(node.child(Step::Item(ix)), Mark::Sequence, name));
            }
        }
    }
    if !any {
        rows.push(said(at, "Empty"));
    }
}

/// The tree's rows with `open` unfolded.
pub fn tree_rows(connections: &[ConnectionInfo], open: &BTreeSet<Node>) -> Vec<Row> {
    let mut rows = Vec::new();
    for info in connections {
        let node = Node::connection(&info.id);
        let (note, tone) = connection_note(info);
        let mut row = Row::new(node.clone(), Mark::Connection, &info.name)
            .note(note)
            .folds(open);
        row.tone = tone;
        row.quick = Some(quick_verb(info));
        let is_open = row.is_open();
        rows.push(row);
        if !is_open {
            continue;
        }
        let Some(catalog) = &info.catalog else {
            let text = match (&info.state, info.busy) {
                (ConnectionState::Connecting, _) => "Connecting…",
                (ConnectionState::Connected, Busy::Reading) => "Reading the catalog…",
                (ConnectionState::Connected, _) => "Nothing read",
                _ => "Not connected",
            };
            rows.push(said(&node, text));
            continue;
        };
        let by_database = shows_databases(catalog);
        let mut database: Option<(&str, Node, bool)> = None;
        // A database's schemas are together in every driver's read; the
        // user's databases come first as their schemas do.
        let mut schemas = ordered(catalog);
        if by_database {
            schemas.sort_by_key(|schema| {
                catalog
                    .schemas
                    .iter()
                    .position(|s| s.database == schema.database && !s.system)
                    .unwrap_or(usize::MAX)
            });
        }
        if schemas.is_empty() {
            rows.push(said(&node, "Empty"));
        }
        for schema in schemas {
            let parent = if by_database {
                let name = schema.database.as_deref().unwrap_or_default();
                if database.as_ref().map(|(known, _, _)| *known) != Some(name) {
                    let at = node.child(Step::Database(name.to_string()));
                    let row = Row::new(at.clone(), Mark::Database, name).folds(open);
                    let is_open = row.is_open();
                    rows.push(row);
                    database = Some((name, at, is_open));
                }
                match &database {
                    Some((_, at, true)) => at.clone(),
                    _ => continue,
                }
            } else {
                node.clone()
            };
            let at = parent.child(Step::Schema(schema.key()));
            let note = match (schema.loaded, schema.current) {
                (false, _) => "not loaded",
                (true, true) => "current",
                (true, false) => "",
            };
            let row = Row::new(at.clone(), Mark::Schema, &schema.name)
                .note(note)
                .dim(schema.system || !schema.loaded)
                .folds(open);
            let is_open = row.is_open();
            rows.push(row);
            if is_open {
                schema_rows(&mut rows, &at, schema, info, open);
            }
        }
    }
    rows
}

/// What a connect opens in the tree once the catalog is read: the
/// connection, and the way down to the tables of the schema names are
/// looked up in first.
pub fn opened_on_connect(id: &ConnectionId, catalog: &Catalog) -> Vec<Node> {
    let connection = Node::connection(id);
    let mut nodes = vec![connection.clone()];
    let current = catalog
        .schemas
        .iter()
        .find(|schema| schema.current && schema.loaded && !schema.system);
    if let Some(schema) = current {
        let mut at = connection;
        if shows_databases(catalog) {
            at = at.child(Step::Database(schema.database.clone().unwrap_or_default()));
            nodes.push(at.clone());
        }
        at = at.child(Step::Schema(schema.key()));
        nodes.push(at.clone());
        nodes.push(at.child(Step::Group(Group::Tables)));
    }
    nodes
}

/// A row's way down as `layout.json` keeps it: a word per step.
fn step_to_text(step: &Step) -> String {
    match step {
        Step::Database(name) => format!("database:{name}"),
        Step::Schema(key) => format!("schema:{key}"),
        Step::Group(group) => format!("group:{}", group.label()),
        Step::Table(name) => format!("table:{name}"),
        Step::Part(part) => format!("part:{}", part.label()),
        Step::Item(ix) => format!("item:{ix}"),
        Step::Note => "note".to_string(),
    }
}

fn step_from_text(text: &str) -> Option<Step> {
    if text == "note" {
        return Some(Step::Note);
    }
    let (kind, rest) = text.split_once(':')?;
    Some(match kind {
        "database" => Step::Database(rest.to_string()),
        "schema" => Step::Schema(rest.to_string()),
        "group" => Step::Group(
            [
                Group::Tables,
                Group::Views,
                Group::Routines,
                Group::Sequences,
            ]
            .into_iter()
            .find(|group| group.label() == rest)?,
        ),
        "table" => Step::Table(rest.to_string()),
        "part" => Step::Part(Part::ALL.into_iter().find(|part| part.label() == rest)?),
        "item" => Step::Item(rest.parse().ok()?),
        _ => return None,
    })
}

fn node_to_json(node: &Node) -> serde_json::Value {
    let scope = match node.connection.scope {
        crate::database_store::Scope::Workspace => "workspace",
        crate::database_store::Scope::User => "user",
    };
    let path: Vec<String> = node.path.iter().map(step_to_text).collect();
    serde_json::json!({ "scope": scope, "key": node.connection.key, "path": path })
}

fn node_from_json(value: &serde_json::Value) -> Option<Node> {
    let scope = match value.get("scope")?.as_str()? {
        "user" => crate::database_store::Scope::User,
        _ => crate::database_store::Scope::Workspace,
    };
    let key = value.get("key")?.as_str()?.to_string();
    let path = value
        .get("path")?
        .as_array()?
        .iter()
        .map(|step| step_from_text(step.as_str()?))
        .collect::<Option<Vec<Step>>>()?;
    Some(Node {
        connection: ConnectionId { scope, key },
        path,
    })
}

/// The tool's folds and selection as `layout.json` keeps them.
pub fn tree_to_json(open: &BTreeSet<Node>, selected: Option<&Node>) -> serde_json::Value {
    serde_json::json!({
        "open": open.iter().map(node_to_json).collect::<Vec<_>>(),
        "selected": selected.map(node_to_json),
    })
}

/// What [`tree_to_json`] wrote; a node it cannot read is left out.
pub fn tree_from_json(value: &serde_json::Value) -> (BTreeSet<Node>, Option<Node>) {
    let open = value
        .get("open")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(node_from_json)
        .collect();
    let selected = value.get("selected").and_then(node_from_json);
    (open, selected)
}

/// A row's name as a statement would write it: quoted, with its schema
/// (and for DuckDB its database) before it, a column with its table too.
/// PostgreSQL's database is the connection's, so it is left out. `None`
/// for a row that has no name of its own in a statement (a key, a check,
/// a trigger, a group).
pub fn qualified_name(driver: &Driver, catalog: &Catalog, node: &Node) -> Option<String> {
    let schema = catalog.schema(node.schema()?)?;
    let mut parts = Vec::new();
    if *driver == Driver::Duckdb {
        parts.extend(schema.database.as_deref().map(quote));
    }
    parts.push(quote(&schema.name));
    let path = &node.path;
    let at = path
        .iter()
        .position(|step| matches!(step, Step::Schema(_)))?;
    match &path[at + 1..] {
        [] => {}
        [Step::Group(Group::Routines), Step::Item(ix)] => {
            parts.push(quote(&schema.routines.get(*ix)?.name));
        }
        [Step::Group(Group::Sequences), Step::Item(ix)] => {
            parts.push(quote(schema.sequences.get(*ix)?));
        }
        [Step::Group(_), Step::Table(table)] => parts.push(quote(table)),
        [Step::Group(_), Step::Table(table), Step::Part(Part::Columns), Step::Item(ix)] => {
            let column = schema.table(table)?.columns.get(*ix)?;
            parts.push(quote(table));
            parts.push(quote(&column.name));
        }
        [Step::Group(_), Step::Table(table), Step::Part(Part::Indexes), Step::Item(ix)] => {
            parts.push(quote(&schema.table(table)?.indexes.get(*ix)?.name));
        }
        _ => return None,
    }
    Some(parts.join("."))
}

/// What a row's menu offers, in order (a separator before `CopyName`).
pub fn verbs(row: &Row, info: &ConnectionInfo) -> Vec<Verb> {
    let mut out = Vec::new();
    let connected = info.state == ConnectionState::Connected;
    if row.node.is_connection() {
        out.push(match info.state {
            ConnectionState::Disconnected | ConnectionState::Failed(_) => Verb::Connect,
            ConnectionState::Connecting | ConnectionState::Connected => Verb::Disconnect,
        });
        out.push(Verb::Refresh);
        if info.state == ConnectionState::Connecting || info.busy != Busy::Idle {
            out.push(Verb::Cancel);
        }
        out.push(Verb::Test);
    } else if connected && row.node.path.last() != Some(&Step::Note) {
        // A row in a schema reads that schema again.
        out.push(Verb::Refresh);
    }
    if row.name.is_some() {
        out.push(Verb::CopyName);
        let catalog = info.catalog.as_deref();
        if catalog
            .and_then(|c| qualified_name(&info.driver, c, &row.node))
            .is_some()
        {
            out.push(Verb::CopyQualifiedName);
        }
    }
    if row.node.is_connection() {
        out.push(Verb::OpenConnections);
    }
    out
}

/// The tool with no connection to show.
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/database",
        glyph: "◆",
        title: "Database",
        description: "Describe a connection in .fleet/weep.connections.json to see its tables here",
        button: Some(EmptyButton {
            id: "database-open-connections",
            label: "Open Connections File",
            chord: None,
            on_click: Rc::new(|window, cx| {
                window.dispatch_action(Box::new(DatabaseOpenConnections), cx)
            }),
        }),
    }
}

/// What the tool asks of the workspace beside a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DatabaseToolEvent {
    /// Disconnect was asked for a connection: the workspace's to do, since
    /// it asks first where a transaction is open.
    Disconnect(ConnectionId),
    /// A double click or Enter on a table or a view: show its rows (the
    /// console's to answer, in a result tab).
    OpenTable {
        connection: ConnectionId,
        /// `Schema::key`.
        schema: String,
        table: String,
    },
}

pub struct DatabaseTool {
    shell: ToolShell,
    store: Entity<DatabaseStore>,
    open: BTreeSet<Node>,
    selected: Option<Node>,
    reveal: bool,
    scroll: UniformListScrollHandle,
    tui_scroll: RowScroll,
    /// The connections whose connect was asked here: their tree opens when
    /// the catalog is read.
    awaiting: BTreeSet<ConnectionId>,
    /// The workspace whose `layout.json` entry keeps the folds and the
    /// selection, and what was written there last.
    remembered: Option<(PathBuf, serde_json::Value)>,
    _subscription: Subscription,
}

impl EventEmitter<ToolEvent> for DatabaseTool {}
impl EventEmitter<DatabaseToolEvent> for DatabaseTool {}

impl Focusable for DatabaseTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

impl DatabaseTool {
    pub fn new(store: Entity<DatabaseStore>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&store, |this, _, event: &StoreEvent, cx| {
            if let StoreEvent::Connection(id) = event {
                this.connection_changed(id, cx);
            }
            cx.notify();
        });
        DatabaseTool {
            shell: ToolShell::new(cx),
            store,
            open: BTreeSet::new(),
            selected: None,
            reveal: false,
            scroll: UniformListScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            awaiting: BTreeSet::new(),
            remembered: None,
            _subscription: subscription,
        }
    }

    /// Takes the folds and the selection `layout.json` keeps for `root`,
    /// and keeps them there as they change.
    pub fn remember_in(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let saved = crate::layout::Layout::load_database_tree(&root);
        if let Some((open, selected)) = saved.as_ref().map(tree_from_json) {
            self.open = open;
            self.selected = selected;
        }
        let now = tree_to_json(&self.open, self.selected.as_ref());
        self.remembered = Some((root, now));
        cx.observe_self(|this, _| this.remember()).detach();
    }

    fn remember(&mut self) {
        let now = tree_to_json(&self.open, self.selected.as_ref());
        let Some((root, last)) = &mut self.remembered else {
            return;
        };
        if *last != now {
            crate::layout::Layout::save_database_tree(root, now.clone());
            *last = now;
        }
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// The selected row's connection.
    pub fn selected_connection(&self) -> Option<ConnectionId> {
        self.selected.as_ref().map(|node| node.connection.clone())
    }

    /// The file the selected row's connection is from.
    pub fn selected_scope(&self) -> Option<crate::database_store::Scope> {
        self.selected.as_ref().map(|node| node.connection.scope)
    }

    /// A connect asked here opens the tree once its catalog is read.
    fn connection_changed(&mut self, id: &ConnectionId, cx: &mut Context<Self>) {
        if !self.awaiting.contains(id) {
            return;
        }
        let Some(info) = self.store.read(cx).info(id) else {
            self.awaiting.remove(id);
            return;
        };
        match (&info.state, &info.catalog) {
            (ConnectionState::Connected, Some(catalog)) if !info.cached => {
                self.open.extend(opened_on_connect(id, catalog));
                self.awaiting.remove(id);
            }
            (ConnectionState::Connected | ConnectionState::Connecting, _) => {}
            _ => {
                self.awaiting.remove(id);
            }
        }
    }

    fn rows(&self, cx: &App) -> Vec<Row> {
        tree_rows(&self.store.read(cx).connections(), &self.open)
    }

    fn selected_ix(&self, rows: &[Row]) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        rows.iter().position(|row| &row.node == selected)
    }

    fn select(&mut self, node: Node, cx: &mut Context<Self>) {
        self.selected = Some(node);
        self.reveal = true;
        cx.notify();
    }

    /// Left folds the row (or goes to its parent), Right unfolds it.
    fn left(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let Some(ix) = self.selected_ix(&rows) else {
            return;
        };
        let row = &rows[ix];
        if row.is_open() {
            self.open.remove(&row.node);
            cx.notify();
            return;
        }
        let depth = row.node.depth();
        if let Some(parent) = rows[..ix].iter().rfind(|r| r.node.depth() < depth) {
            self.select(parent.node.clone(), cx);
        }
    }

    fn right(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let Some(row) = self.selected_ix(&rows).map(|ix| &rows[ix]) else {
            return;
        };
        if row.open == Some(false) {
            self.unfold(&row.node.clone(), cx);
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        if let Some(row) = self.selected_ix(&rows).map(|ix| rows[ix].clone()) {
            self.activate(&row, true, cx);
        }
    }

    fn state_of(&self, id: &ConnectionId, cx: &App) -> ConnectionState {
        self.store.read(cx).state(id).cloned().unwrap_or_default()
    }

    /// Opens a row's fold; a schema only named is read as it opens.
    fn unfold(&mut self, node: &Node, cx: &mut Context<Self>) {
        self.open.insert(node.clone());
        if let Some(Step::Schema(key)) = node.path.last() {
            let id = node.connection.clone();
            let store = self.store.read(cx);
            let loaded = store
                .catalog(&id)
                .and_then(|catalog| catalog.schema(key).map(|schema| schema.loaded))
                .unwrap_or(true);
            let free = store
                .info(&id)
                .is_some_and(|info| info.state == ConnectionState::Connected);
            if !loaded && free {
                let key = key.clone();
                self.store
                    .update(cx, |store, cx| store.refresh(&id, Some(&key), cx));
            }
        }
        cx.notify();
    }

    fn toggle(&mut self, row: &Row, cx: &mut Context<Self>) {
        match row.open {
            Some(true) => {
                self.open.remove(&row.node);
                cx.notify();
            }
            Some(false) => self.unfold(&row.node, cx),
            None => {}
        }
    }

    /// Enter or a double click: a closed connection connects, a table asks
    /// for its rows, anything else folds (`fold`: Enter folds, the second
    /// click of a double click does not fold again).
    fn activate(&mut self, row: &Row, fold: bool, cx: &mut Context<Self>) {
        let id = row.node.connection.clone();
        if row.node.is_connection() {
            let state = self.state_of(&id, cx);
            if matches!(
                state,
                ConnectionState::Disconnected | ConnectionState::Failed(_)
            ) {
                self.connect(&id, cx);
                return;
            }
        }
        if row.node.is_table() {
            if let (Some(schema), Some(table)) = (row.node.schema(), row.node.table()) {
                cx.emit(DatabaseToolEvent::OpenTable {
                    connection: id,
                    schema: schema.to_string(),
                    table: table.to_string(),
                });
            }
            return;
        }
        if fold {
            self.toggle(row, cx);
        }
    }

    fn connect(&mut self, id: &ConnectionId, cx: &mut Context<Self>) {
        self.awaiting.insert(id.clone());
        self.open.insert(Node::connection(id));
        self.store.update(cx, |store, cx| store.connect(id, cx));
        cx.notify();
    }

    fn click(&mut self, row: &Row, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.focus_handle().focus(window, cx);
        self.select(row.node.clone(), cx);
        if count >= 2 {
            self.activate(row, false, cx);
        } else {
            self.toggle(row, cx);
        }
    }

    /// The row an action without a click means: the selected one, else the
    /// only connection's.
    fn target(&self, cx: &App) -> Option<Row> {
        let rows = self.rows(cx);
        if let Some(ix) = self.selected_ix(&rows) {
            return rows.get(ix).cloned();
        }
        let mut connections = rows.iter().filter(|row| row.node.is_connection());
        match (connections.next(), connections.next()) {
            (Some(row), None) => Some(row.clone()),
            _ => None,
        }
    }

    /// Carries out a `weep/database/*` action on the selected row. Returns
    /// whether there was a row for it.
    pub fn act(&mut self, verb: Verb, cx: &mut Context<Self>) -> bool {
        let Some(row) = self.target(cx) else {
            return false;
        };
        let id = row.node.connection.clone();
        match verb {
            Verb::Connect => self.connect(&id, cx),
            Verb::Disconnect => cx.emit(DatabaseToolEvent::Disconnect(id)),
            Verb::Cancel => self.store.update(cx, |s, cx| s.cancel(&id, cx)),
            Verb::Test => self.store.update(cx, |s, cx| s.test(&id, cx)),
            Verb::Refresh => {
                let schema = row.node.schema().map(str::to_string);
                if self.state_of(&id, cx) != ConnectionState::Connected {
                    // Refresh on a closed connection connects, which reads.
                    self.connect(&id, cx);
                } else {
                    self.store
                        .update(cx, |s, cx| s.refresh(&id, schema.as_deref(), cx));
                }
            }
            Verb::CopyName => match row.name {
                Some(name) => cx.write_to_clipboard(ClipboardItem::new_string(name)),
                None => return false,
            },
            Verb::CopyQualifiedName => {
                let info = self.store.read(cx).info(&id);
                let name = info.as_ref().and_then(|info| {
                    qualified_name(&info.driver, info.catalog.as_deref()?, &row.node)
                });
                match name {
                    Some(name) => cx.write_to_clipboard(ClipboardItem::new_string(name)),
                    None => return false,
                }
            }
            // The workspace's: it has the editor.
            Verb::OpenConnections => return false,
        }
        true
    }

    /// A right click: the row's verbs as the actions' rows.
    fn row_menu(&mut self, row: &Row, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.select(row.node.clone(), cx);
        let Some(info) = self.store.read(cx).info(&row.node.connection) else {
            return;
        };
        let mut entries = Vec::new();
        for verb in verbs(row, &info) {
            if verb == Verb::CopyName && !entries.is_empty() {
                entries.push(MenuEntry::Separator);
            }
            entries.extend(MenuEntry::labelled(verb.label(), verb.id(), cx));
        }
        cx.emit(ToolEvent::menu(at, entries));
    }

    fn quick(&mut self, row: &Row, cx: &mut Context<Self>) {
        self.selected = Some(row.node.clone());
        if let Some(verb) = row.quick {
            self.act(verb, cx);
        }
    }
}

/// A quick button's icon, its tui glyph and its tooltip.
fn quick_look(verb: Verb) -> (&'static str, &'static str, &'static str) {
    match verb {
        Verb::Connect => ("expui/run/run", "▶", "Connect"),
        Verb::Disconnect => ("expui/run/stop", "■", "Disconnect"),
        _ => ("expui/general/close", "×", "Cancel"),
    }
}

impl crate::list::ListKeys for DatabaseTool {
    fn list_len(&mut self, cx: &mut Context<Self>) -> usize {
        self.rows(cx).len()
    }
    fn list_cursor(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let rows = self.rows(cx);
        self.selected_ix(&rows)
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.rows(cx).get(ix) {
            let node = row.node.clone();
            self.select(node, cx);
        }
    }
    fn list_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.left(cx);
    }
    fn list_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.right(cx);
    }
    fn list_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.confirm(cx);
    }
    /// Space does what Enter does (the tool's since step 4).
    fn list_select(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.confirm(cx);
    }
    fn list_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        if let Some(ix) = self.selected_ix(&rows) {
            let at = self.shell.anchor.at(window.mouse_position());
            self.row_menu(&rows[ix], at, cx);
        }
    }
}

impl Render for DatabaseTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = crate::list::keys(self.shell.list_root("DatabaseTool", cx), cx);
        let store = self.store.read(cx);
        let problems = store.problems();
        let connections = store.connections();
        if connections.is_empty() && problems.is_empty() {
            let empty = self.shell.empty(nothing(), cx);
            return root.child(empty);
        }
        let rows = tree_rows(&connections, &self.open);
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(rows, connections.len(), problems, window, cx)
        } else {
            self.render_fleet(rows, connections.len(), problems, window, cx)
        };
        root.child(body)
    }
}

impl DatabaseTool {
    fn render_fleet(
        &mut self,
        rows: Vec<Row>,
        count: usize,
        problems: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let anchor = self.shell.anchor.clone();
        let selected = self.selected_ix(&rows);
        if std::mem::take(&mut self.reveal) {
            if let Some(ix) = selected {
                self.scroll
                    .scroll_to_item(ix, gpui::ScrollStrategy::Nearest);
            }
        }
        let tool_button = |id: &'static str, path: &'static str, tip: &'static str| {
            div()
                .id(id)
                .size(px(m.run_tool_button))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(m.button_radius))
                .cursor_pointer()
                .hover(|s| s.bg(theme.ghost_hovered))
                .tooltip(Tooltip::text(tip))
                .child(icon(path, m.icon_size, theme.icon_primary))
        };
        let header = div()
            .flex_shrink_0()
            .h(px(m.breakpoints_header))
            .mt(px(m.breakpoints_top))
            .mx(px(m.panel_pad_x))
            .pl(px(m.debug_section_pad_x))
            .flex()
            .items_center()
            .child(section_title("Connections", &theme, &m))
            .child(
                div()
                    .ml(px(m.breakpoints_count_gap))
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(count.to_string())),
            )
            .child(div().flex_1())
            .child(
                tool_button("database-refresh", "expui/general/refresh", "Refresh").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.act(Verb::Refresh, cx);
                    }),
                ),
            )
            .child(
                tool_button(
                    "database-edit",
                    "expui/general/edit",
                    "Open Connections File",
                )
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(DatabaseOpenConnections), cx)
                }),
            );
        let said = problems.into_iter().enumerate().map(|(ix, text)| {
            div()
                .id(ElementId::NamedInteger(
                    "database-problem".into(),
                    ix as u64,
                ))
                .flex_shrink_0()
                .mx(px(m.panel_pad_x))
                .px(px(m.debug_section_pad_x))
                .truncate()
                .text_color(theme.text_dangerous)
                .tooltip(Tooltip::text(text.clone()))
                .child(SharedString::from(text))
        });
        let total = rows.len();
        let rows = Rc::new(rows);
        let list_theme = theme.clone();
        let list = uniform_list("database-rows", total, move |range, _window, _cx| {
            range
                .map(|ix| {
                    fleet_row(
                        ix,
                        &rows[ix],
                        selected == Some(ix),
                        focused,
                        &list_theme,
                        &m,
                        &entity,
                        &anchor,
                    )
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .size_full();
        let base = self.scroll.0.borrow().base_handle.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(said)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(div().size_full().px(px(m.panel_pad_x)).child(list))
                    .child(scrollbar(
                        "database-scrollbar",
                        &base,
                        m.scrollbar_thumb,
                        &theme,
                        &m,
                    )),
            )
            .into_any_element()
    }

    /// The tool in the tui skin: ` Connections 2` with `[ Refresh ]` and
    /// `[ Edit ]` at its right end, a row per problem with the files, then
    /// the tree on whole rows: two cells a level, `▸ ▾` on a row that
    /// folds and the kind's glyph on one that does not, the note in the
    /// secondary colour, `▶ ■ ×` at a connection's right end.
    fn render_tui(
        &mut self,
        rows: Vec<Row>,
        count: usize,
        problems: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let anchor = self.shell.anchor.clone();
        let (cols, grid_rows) = self.shell.tui_grid();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        let header = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .child(gap())
            .child(div().text_color(theme.text_primary).child("Connections "))
            .child(
                div()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(count.to_string())),
            )
            .child(div().flex_1())
            .child(
                skin::button("database-refresh", "Refresh", false, &theme, cell).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.act(Verb::Refresh, cx);
                    }),
                ),
            )
            .child(gap())
            .child(
                skin::button("database-edit", "Edit", false, &theme, cell).on_click(
                    |_, window, cx| window.dispatch_action(Box::new(DatabaseOpenConnections), cx),
                ),
            )
            .child(gap());
        let said: Vec<AnyElement> = problems
            .iter()
            .map(|text| {
                div()
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(theme.text_dangerous)
                    .child(SharedString::from(format!(
                        " {}",
                        skin::fit_text(text, cols.saturating_sub(1))
                    )))
                    .into_any_element()
            })
            .collect();
        let visible = grid_rows.saturating_sub(1 + said.len());
        let total = rows.len();
        let selected = self.selected_ix(&rows);
        if std::mem::take(&mut self.reveal) {
            crate::file_tree::reveal_rows(&mut self.tui_scroll, selected, total, visible);
        }
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        let children: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, row)| {
                tui_row(
                    ix - top,
                    row,
                    selected == Some(ix),
                    focused,
                    cols,
                    cell,
                    &theme,
                    &entity,
                    &anchor,
                )
            })
            .collect();
        let list = tui_list(
            "database-list",
            &entity,
            |this: &mut DatabaseTool| &mut this.tui_scroll,
            top,
            total,
            cols,
            visible,
            div()
                .flex()
                .flex_col()
                .children(children)
                .into_any_element(),
            cell,
            &self.shell.tui_bars(),
        );
        div()
            .flex()
            .flex_col()
            .child(header)
            .children(said)
            .child(list)
            .into_any_element()
    }
}

/// The chars from which a note gets a tooltip with the whole of it.
const LONG_NOTE: usize = 24;

fn tone_colors(row: &Row, selected: bool, focused: bool, theme: &Theme) -> (Hsla, Hsla) {
    let label = match row.tone {
        Tone::Dim => theme.list_text_secondary,
        _ if selected && focused => theme.list_text_focused,
        _ => theme.list_text,
    };
    let note = match row.tone {
        Tone::Error => theme.text_dangerous,
        _ => theme.list_text_secondary,
    };
    (label, note)
}

/// A row in the Fleet skin: the file tree's row (26 px pitch, the wash 1 px
/// in, 16 px a level), a chevron's box where the row folds, the kind's
/// icon, the label, the note in the secondary colour, and on a
/// connection's row its button, shown under the pointer or when selected.
#[allow(clippy::too_many_arguments)]
fn fleet_row(
    ix: usize,
    row: &Row,
    selected: bool,
    focused: bool,
    theme: &Theme,
    m: &Metrics,
    entity: &Entity<DatabaseTool>,
    anchor: &crate::list::Anchor,
) -> AnyElement {
    let (label_color, note_color) = tone_colors(row, selected, focused, theme);
    let indent = m.tree_pad_left + row.node.depth() as f32 * m.tree_indent;
    let boxed = |child: Option<gpui::Svg>| {
        div()
            .size(px(m.icon_size))
            .flex_shrink_0()
            .mr(px(m.tree_icon_gap))
            .flex()
            .items_center()
            .justify_center()
            .children(child)
    };
    let chevron = row.open.map(|open| {
        icon(
            if open {
                "expui/general/chevronDown"
            } else {
                "expui/general/chevronRight"
            },
            m.icon_size,
            theme.icon_secondary,
        )
    });
    let mark = row
        .mark
        .icon()
        .map(|(path, _)| icon(path, m.icon_size, theme.icon_secondary));
    let group: SharedString = format!("database-row-{ix}").into();
    let quick = row.quick.map(|verb| {
        let (path, _, tip) = quick_look(verb);
        let (e, r) = (entity.clone(), row.clone());
        div()
            .id(ElementId::NamedInteger("database-quick".into(), ix as u64))
            .size(px(m.icon_size + 4. * m.zoom))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(m.button_radius))
            .cursor_pointer()
            .hover(|s| s.bg(theme.ghost_hovered))
            .when(!selected, |d| {
                d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            })
            .tooltip(Tooltip::text(tip))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                e.update(cx, |this, cx| this.quick(&r, cx));
            })
            .child(icon(
                path,
                m.icon_size,
                if verb == Verb::Connect {
                    theme.icon_green
                } else {
                    theme.icon_primary
                },
            ))
    });
    let (click, menu) = (entity.clone(), entity.clone());
    let (click_row, menu_row) = (row.clone(), row.clone());
    // The whole of a note the row may cut: an error, a long definition.
    let tip = (row.tone == Tone::Error || row.note.chars().count() > LONG_NOTE)
        .then(|| format!("{} {}", row.label, row.note));
    div()
        .id(ElementId::NamedInteger("database-row".into(), ix as u64))
        .when(selected, |d| d.child(anchor.child()))
        .h(px(m.tree_row_height))
        .py(px(m.tree_row_inset))
        .w_full()
        .cursor_pointer()
        .group(group.clone())
        .on_click(move |e, window, cx| {
            let count = e.click_count();
            click.update(cx, |this, cx| this.click(&click_row, count, window, cx));
        })
        .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, window, cx| {
            let at = e.position;
            menu.update(cx, |this, cx| {
                this.shell.focus_handle().focus(window, cx);
                this.row_menu(&menu_row, at, cx)
            });
        })
        .when_some(tip, |d, tip| d.tooltip(Tooltip::text(tip)))
        .child(
            div()
                .h_full()
                .w_full()
                .flex()
                .items_center()
                .pl(px(indent))
                .pr(px(m.panel_pad_x))
                .rounded(px(m.tree_row_radius))
                .whitespace_nowrap()
                .overflow_hidden()
                .when(selected && focused, |d| d.bg(theme.list_bg_focused))
                .when(selected && !focused, |d| d.bg(theme.list_bg_selected))
                .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                .child(boxed(chevron))
                .when(row.mark != Mark::None, |d| d.child(boxed(mark)))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(label_color)
                        .child(SharedString::from(row.label.clone())),
                )
                .child(
                    div()
                        .ml(px(m.tree_icon_gap))
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_color(note_color)
                        .child(SharedString::from(row.note.clone())),
                )
                .children(quick),
        )
        .into_any_element()
}

/// A row in the tui skin, one cell high: a cell of margin and two a
/// level, the mark, the label, the note, the connection's button.
#[allow(clippy::too_many_arguments)]
fn tui_row(
    slot: usize,
    row: &Row,
    selected: bool,
    focused: bool,
    cols: usize,
    cell: Cell,
    theme: &Theme,
    entity: &Entity<DatabaseTool>,
    anchor: &crate::list::Anchor,
) -> AnyElement {
    let (label_color, note_color) = tone_colors(row, selected, focused, theme);
    let indent = 1 + 2 * row.node.depth();
    let mark = match row.open {
        Some(true) => "▾",
        Some(false) => "▸",
        None => row.mark.icon().map_or(" ", |(_, glyph)| glyph),
    };
    let mark_cols = Cell::text_cols(mark) + 1;
    let quick = row.quick.map(|verb| {
        let (_, glyph, _) = quick_look(verb);
        let (e, r) = (entity.clone(), row.clone());
        div()
            .id(ElementId::NamedInteger(
                "database-quick".into(),
                slot as u64,
            ))
            .w(cell.cols(2))
            .flex_shrink_0()
            .text_color(if verb == Verb::Connect {
                theme.icon_green
            } else {
                theme.text_secondary
            })
            .cursor_pointer()
            .hover(|s| s.bg(theme.list_bg_hovered))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                e.update(cx, |this, cx| this.quick(&r, cx));
            })
            .child(glyph)
    });
    // The button's two cells and one before it, clear of the note.
    let quick_cols = if quick.is_some() { 3 } else { 0 };
    let room = cols.saturating_sub(indent + mark_cols + quick_cols + 1);
    let label = skin::fit_text(&row.label, room);
    let note = skin::fit_text(&row.note, room.saturating_sub(Cell::text_cols(&label) + 1));
    let (click, menu) = (entity.clone(), entity.clone());
    let (click_row, menu_row) = (row.clone(), row.clone());
    div()
        // Named by its place on screen, so the hover stays with the pointer
        // when the rows scroll under it (as the file tree's rows are).
        .id(ElementId::NamedInteger("database-row".into(), slot as u64))
        .when(selected, |d| d.child(anchor.child()))
        .h(px(cell.h))
        .w(cell.cols(cols))
        .flex_shrink_0()
        .flex()
        .whitespace_nowrap()
        .overflow_hidden()
        .cursor_pointer()
        .when(selected && focused, |d| d.bg(theme.list_bg_focused))
        .when(selected && !focused, |d| d.bg(theme.list_bg_selected))
        .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
        .on_click(move |e, window, cx| {
            let count = e.click_count();
            click.update(cx, |this, cx| this.click(&click_row, count, window, cx));
        })
        .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, window, cx| {
            let at = e.position;
            menu.update(cx, |this, cx| {
                this.shell.focus_handle().focus(window, cx);
                this.row_menu(&menu_row, at, cx)
            });
        })
        .child(div().w(cell.cols(indent)).flex_shrink_0())
        .child(
            div()
                .w(cell.cols(mark_cols))
                .flex_shrink_0()
                .text_color(theme.text_secondary)
                .child(mark),
        )
        .child(
            div()
                .text_color(label_color)
                .child(SharedString::from(label)),
        )
        .when(!note.is_empty(), |d| {
            d.child(
                div()
                    .text_color(note_color)
                    .child(SharedString::from(format!(" {note}"))),
            )
        })
        .child(div().flex_1())
        .children(quick)
        .child(div().w(px(cell.w)).flex_shrink_0())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database_store::Scope;
    use std::sync::Arc;
    use weep_db::catalog::Trigger;
    use weep_db::{Driver, ServerInfo};

    fn id(key: &str) -> ConnectionId {
        ConnectionId {
            scope: Scope::Workspace,
            key: key.to_string(),
        }
    }

    fn info(key: &str, state: ConnectionState, catalog: Option<Catalog>) -> ConnectionInfo {
        ConnectionInfo {
            id: id(key),
            name: key.to_string(),
            driver: Driver::Sqlite,
            state,
            server: None,
            busy: Busy::Idle,
            catalog: catalog.map(Arc::new),
            cached: false,
            read_error: None,
            mode: weep_db::Transactions::Auto,
            transaction: weep_db::session::TransactionState::Idle,
        }
    }

    fn column(name: &str, type_name: &str) -> Column {
        Column {
            name: name.to_string(),
            type_name: type_name.to_string(),
            ..Column::default()
        }
    }

    fn shop() -> Catalog {
        let orders = Table {
            name: "orders".into(),
            columns: vec![
                Column {
                    not_null: true,
                    ..column("id", "INTEGER")
                },
                column("customer_id", "INTEGER"),
                Column {
                    default: Some("'new'".into()),
                    ..column("status", "TEXT")
                },
            ],
            keys: vec![Key {
                name: None,
                primary: true,
                columns: vec!["id".into()],
            }],
            foreign_keys: vec![ForeignKey {
                columns: vec!["customer_id".into()],
                table: "customers".into(),
                to: vec!["id".into()],
                on_delete: Some("CASCADE".into()),
                ..ForeignKey::default()
            }],
            triggers: vec![Trigger {
                name: "orders_audit".into(),
                source: None,
            }],
            ..Table::default()
        };
        let customers = Table {
            name: "customers".into(),
            columns: vec![column("id", "INTEGER"), column("name", "TEXT")],
            ..Table::default()
        };
        let totals = Table {
            name: "customer_totals".into(),
            kind: TableKind::View,
            columns: vec![column("name", "TEXT")],
            ..Table::default()
        };
        Catalog {
            schemas: vec![
                Schema {
                    name: "main".into(),
                    current: true,
                    loaded: true,
                    tables: vec![orders, customers, totals],
                    ..Schema::default()
                },
                Schema {
                    name: "temp".into(),
                    ..Schema::default()
                },
            ],
        }
    }

    fn texts(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|row| {
                let fold = match row.open {
                    Some(true) => "v ",
                    Some(false) => "> ",
                    None => "  ",
                };
                let line = format!(
                    "{}{fold}{} {}",
                    "  ".repeat(row.node.depth()),
                    row.label,
                    row.note
                );
                line.trim_end().to_string()
            })
            .collect()
    }

    fn open_all(connections: &[ConnectionInfo]) -> BTreeSet<Node> {
        let mut open = BTreeSet::new();
        loop {
            let rows = tree_rows(connections, &open);
            let closed: Vec<Node> = rows
                .iter()
                .filter(|row| row.open == Some(false))
                .map(|row| row.node.clone())
                .collect();
            if closed.is_empty() {
                return open;
            }
            open.extend(closed);
        }
    }

    #[test]
    fn a_closed_tree_is_a_row_per_connection() {
        let connections = [
            info("shop", ConnectionState::Disconnected, Some(shop())),
            info("lake", ConnectionState::Connecting, None),
            info(
                "pg",
                ConnectionState::Failed("[28P01] password authentication failed\nmore".into()),
                None,
            ),
        ];
        let rows = tree_rows(&connections, &BTreeSet::new());
        assert_eq!(
            texts(&rows),
            [
                "> shop SQLite",
                "> lake connecting…",
                "> pg [28P01] password authentication failed"
            ]
        );
        assert_eq!(rows[0].tone, Tone::Normal);
        assert_eq!(rows[2].tone, Tone::Error);
        let quick: Vec<_> = rows.iter().map(|row| row.quick).collect();
        assert_eq!(
            quick,
            [Some(Verb::Connect), Some(Verb::Cancel), Some(Verb::Connect)]
        );
    }

    #[test]
    fn the_whole_tree_of_a_catalog() {
        let mut shop_info = info("shop", ConnectionState::Connected, Some(shop()));
        shop_info.server = Some(ServerInfo {
            product: "SQLite".into(),
            version: "3.50.2".into(),
        });
        let connections = [shop_info];
        let open = open_all(&connections);
        let rows = tree_rows(&connections, &open);
        assert_eq!(
            texts(&rows),
            [
                "v shop SQLite 3.50.2",
                "  v main current",
                "    v Tables 2",
                "      v orders",
                "        v Columns 3",
                "            id INTEGER not null",
                "            customer_id INTEGER",
                "            status TEXT = 'new'",
                "        v Keys 1",
                "            (id) primary key",
                "        v Foreign Keys 1",
                "            (customer_id) → customers (id) on delete cascade",
                "        v Triggers 1",
                "            orders_audit",
                "      v customers",
                "        v Columns 2",
                "            id INTEGER",
                "            name TEXT",
                "    v Views 1",
                "      v customer_totals",
                "        v Columns 1",
                "            name TEXT",
                "  v temp not loaded",
                "      Not read",
            ]
        );
        // Every row is its own node, so a fold and the selection hold.
        let nodes: BTreeSet<&Node> = rows.iter().map(|row| &row.node).collect();
        assert_eq!(nodes.len(), rows.len());
    }

    #[test]
    fn a_schema_only_named_says_what_reads_it() {
        let note = |state: ConnectionState, busy: Busy| {
            let mut one = info("shop", state, Some(shop()));
            one.busy = busy;
            let node = Node::connection(&id("shop"));
            let open = BTreeSet::from([node.clone(), node.child(Step::Schema("temp".into()))]);
            tree_rows(&[one], &open).last().unwrap().label.clone()
        };
        assert_eq!(
            note(ConnectionState::Disconnected, Busy::Idle),
            "Connect to read this schema"
        );
        assert_eq!(note(ConnectionState::Connected, Busy::Reading), "Reading…");
        assert_eq!(note(ConnectionState::Connected, Busy::Idle), "Not read");
    }

    #[test]
    fn an_open_connection_without_a_catalog_says_why() {
        let line = |state: ConnectionState, busy: Busy| {
            let mut one = info("shop", state, None);
            one.busy = busy;
            let open = BTreeSet::from([Node::connection(&id("shop"))]);
            let rows = tree_rows(&[one], &open);
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[1].name, None);
            rows[1].label.clone()
        };
        assert_eq!(
            line(ConnectionState::Disconnected, Busy::Idle),
            "Not connected"
        );
        assert_eq!(line(ConnectionState::Connecting, Busy::Idle), "Connecting…");
        assert_eq!(
            line(ConnectionState::Connected, Busy::Reading),
            "Reading the catalog…"
        );
    }

    fn duck() -> Catalog {
        let schema = |database: &str, name: &str, system: bool| Schema {
            database: Some(database.into()),
            name: name.into(),
            system,
            loaded: !system,
            current: database == "lake" && name == "main",
            ..Schema::default()
        };
        Catalog {
            schemas: vec![
                schema("system", "main", true),
                schema("lake", "main", false),
                schema("lake", "raw", false),
                schema("temp", "main", true),
            ],
        }
    }

    #[test]
    fn databases_show_where_the_catalog_names_several() {
        assert!(!shows_databases(&shop()));
        assert!(shows_databases(&duck()));
        let one = Catalog {
            schemas: vec![Schema {
                database: Some("shop".into()),
                name: "public".into(),
                ..Schema::default()
            }],
        };
        assert!(!shows_databases(&one));
        let connections = [info("lake", ConnectionState::Connected, Some(duck()))];
        let open = open_all(&connections);
        assert_eq!(
            texts(&tree_rows(&connections, &open)),
            [
                "v lake SQLite",
                "  v lake",
                "    v main current",
                "        Empty",
                "    v raw",
                "        Empty",
                "  v system",
                "    v main not loaded",
                "        Not read",
                "  v temp",
                "    v main not loaded",
                "        Not read",
            ]
        );
        // The schema's key carries its database, so two `main` are two rows.
        let rows = tree_rows(&connections, &open);
        assert_eq!(rows[2].node.schema(), Some("lake:main"));
        assert_eq!(rows[7].node.schema(), Some("system:main"));
    }

    #[test]
    fn a_connect_opens_the_way_to_the_tables() {
        let shop_id = id("shop");
        let nodes = opened_on_connect(&shop_id, &shop());
        let connections = [info("shop", ConnectionState::Connected, Some(shop()))];
        let open: BTreeSet<Node> = nodes.into_iter().collect();
        assert_eq!(
            texts(&tree_rows(&connections, &open)),
            [
                "v shop SQLite",
                "  v main current",
                "    v Tables 2",
                "      > orders",
                "      > customers",
                "    > Views 1",
                "  > temp not loaded",
            ]
        );
        let nodes = opened_on_connect(&id("lake"), &duck());
        assert_eq!(nodes.len(), 4);
        assert_eq!(nodes[1].path, [Step::Database("lake".into())]);
        // No current schema: the connection alone.
        assert_eq!(opened_on_connect(&shop_id, &Catalog::default()).len(), 1);
    }

    #[test]
    fn folds_and_the_selection_are_kept_as_json() {
        let at = Node::connection(&id("shop"))
            .child(Step::Database("lake".into()))
            .child(Step::Schema("lake:main".into()))
            .child(Step::Group(Group::Views))
            .child(Step::Table("a:b".into()));
        let column = at.child(Step::Part(Part::ForeignKeys)).child(Step::Item(3));
        let open = BTreeSet::from([Node::connection(&id("shop")), at.clone()]);
        let json = tree_to_json(&open, Some(&column));
        assert_eq!(tree_from_json(&json), (open.clone(), Some(column)));
        // A step it cannot read drops that node alone.
        let mut odd = json.clone();
        odd["open"][0]["path"] = serde_json::json!(["shelf:1"]);
        let (kept, _) = tree_from_json(&odd);
        assert_eq!(kept.len(), 1);
        assert_eq!(
            tree_from_json(&serde_json::json!(null)),
            (BTreeSet::new(), None)
        );
    }

    #[test]
    fn a_qualified_name_is_quoted_and_led_by_its_schema() {
        let catalog = shop();
        let at = Node::connection(&id("shop"))
            .child(Step::Schema("main".into()))
            .child(Step::Group(Group::Tables));
        let orders = at.child(Step::Table("orders".into()));
        let name = |driver: &Driver, node: &Node| qualified_name(driver, &catalog, node);
        assert_eq!(
            name(&Driver::Sqlite, &orders).as_deref(),
            Some(r#""main"."orders""#)
        );
        let status = orders.child(Step::Part(Part::Columns)).child(Step::Item(2));
        assert_eq!(
            name(&Driver::Sqlite, &status).as_deref(),
            Some(r#""main"."orders"."status""#)
        );
        // A key, a trigger, a group: no name a statement takes.
        let key = orders.child(Step::Part(Part::Keys)).child(Step::Item(0));
        assert_eq!(name(&Driver::Sqlite, &key), None);
        assert_eq!(name(&Driver::Sqlite, &at), None);
        // DuckDB's database leads; a name with a quote in it is doubled.
        let mut lake = catalog.clone();
        lake.schemas[0].database = Some("lake".into());
        lake.schemas[0].tables[0].name = "say \"hi\"".into();
        let node = Node::connection(&id("lake"))
            .child(Step::Schema("lake:main".into()))
            .child(Step::Group(Group::Tables))
            .child(Step::Table("say \"hi\"".into()));
        assert_eq!(
            qualified_name(&Driver::Duckdb, &lake, &node).as_deref(),
            Some(r#""lake"."main"."say ""hi""""#)
        );
    }

    #[test]
    fn a_row_offers_what_its_connection_can_do() {
        let node = Node::connection(&id("shop"));
        let open = BTreeSet::from([
            node.clone(),
            node.child(Step::Schema("main".into())),
            node.child(Step::Schema("temp".into())),
        ]);
        let closed = info("shop", ConnectionState::Disconnected, Some(shop()));
        let rows = tree_rows(std::slice::from_ref(&closed), &open);
        assert_eq!(
            verbs(&rows[0], &closed),
            [
                Verb::Connect,
                Verb::Refresh,
                Verb::Test,
                Verb::CopyName,
                Verb::OpenConnections
            ]
        );
        // A cached schema of a closed connection: its names alone.
        assert_eq!(
            verbs(&rows[1], &closed),
            [Verb::CopyName, Verb::CopyQualifiedName]
        );
        let mut live = info("shop", ConnectionState::Connected, Some(shop()));
        live.busy = Busy::Reading;
        let rows = tree_rows(std::slice::from_ref(&live), &open);
        assert_eq!(
            verbs(&rows[0], &live),
            [
                Verb::Disconnect,
                Verb::Refresh,
                Verb::Cancel,
                Verb::Test,
                Verb::CopyName,
                Verb::OpenConnections
            ]
        );
        assert_eq!(
            verbs(&rows[1], &live),
            [Verb::Refresh, Verb::CopyName, Verb::CopyQualifiedName]
        );
        // A group has no name to copy; a line that only says something
        // offers nothing.
        assert_eq!(rows[2].label, "Tables");
        assert_eq!(verbs(&rows[2], &live), [Verb::Refresh]);
        let note = rows.last().unwrap();
        assert_eq!(note.node.path.last(), Some(&Step::Note));
        assert!(verbs(note, &live).is_empty());
    }

    #[test]
    fn rows_name_what_the_catalog_names() {
        let named = Key {
            name: Some("orders_pk".into()),
            primary: true,
            columns: vec!["id".into(), "day".into()],
        };
        assert_eq!(
            key_texts(&named),
            ("orders_pk".into(), "primary key (id, day)".into())
        );
        let unique = Key {
            name: None,
            primary: false,
            columns: vec!["email".into()],
        };
        assert_eq!(key_texts(&unique), ("(email)".into(), "unique".into()));
        let fk = ForeignKey {
            name: Some("orders_customer_fk".into()),
            columns: vec!["customer_id".into()],
            schema: Some("app".into()),
            table: "customers".into(),
            to: Vec::new(),
            on_update: Some("SET NULL".into()),
            on_delete: None,
        };
        assert_eq!(
            foreign_key_texts(&fk),
            (
                "orders_customer_fk".into(),
                "(customer_id) → app.customers on update set null".into()
            )
        );
        let index = Index {
            name: "orders_by_day".into(),
            unique: true,
            columns: vec!["day".into(), "<expression>".into()],
            source: None,
        };
        assert_eq!(index_note(&index), "unique (day, <expression>)");
        let check = Check {
            name: None,
            expression: "total >= 0".into(),
        };
        assert_eq!(check_texts(&check), ("total >= 0".into(), String::new()));
        let routine = Routine {
            name: "add".into(),
            kind: RoutineKind::Macro,
            arguments: "a, b".into(),
            returns: Some("TABLE".into()),
            ..Routine::default()
        };
        assert_eq!(routine_note(&routine), "(a, b) → TABLE macro");
        let generated = Column {
            generated: true,
            not_null: true,
            ..column("total", "NUMERIC(10,2)")
        };
        assert_eq!(column_note(&generated), "NUMERIC(10,2) not null generated");
        assert_eq!(column_note(&column("x", "")), "");
        assert_eq!(group_of(TableKind::MaterializedView), Group::Views);
        assert_eq!(group_of(TableKind::Virtual), Group::Tables);
    }

    #[test]
    fn every_verb_has_an_action() {
        for verb in [
            Verb::Connect,
            Verb::Disconnect,
            Verb::Refresh,
            Verb::Cancel,
            Verb::Test,
            Verb::CopyName,
            Verb::OpenConnections,
        ] {
            assert!(
                crate::keymap::action_for(verb.id()).is_some(),
                "{}",
                verb.id()
            );
        }
    }
}
