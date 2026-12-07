//! DuckDB through the `duckdb` crate, compiled in.

use crate::catalog::{
    self, chosen, flag, name, text, Catalog, Check, ForeignKey, Index, Key, Routine, RoutineKind,
    Row, Schema, Table, TableKind,
};
use crate::connections::{Options, ServerInfo, Target};
use crate::session::{Canceller, TransactionState};
use crate::value::{self, changes_rows, Column, Error, ErrorKind, Outcome, ResultSet, Value};
use duckdb::core::{LogicalTypeHandle, LogicalTypeId};
use duckdb::types::{TimeUnit, Value as Duck};
use duckdb::{AccessMode, Config, Connection, Rows, Statement};
use std::ptr::NonNull;
use std::sync::Arc;

pub struct DuckDb {
    /// Leaked at the open and taken back in `drop`, so a [`Stream`] can
    /// borrow it; the session drops every stream first.
    connection: &'static Connection,
}

impl Drop for DuckDb {
    fn drop(&mut self) {
        // SAFETY: leaked by `DuckDb::open`; the session drops its streams
        // before its engine.
        unsafe {
            drop(Box::from_raw(
                self.connection as *const Connection as *mut Connection,
            ))
        }
    }
}

/// A streamed result, its rows read as they are asked for. DuckDB runs no
/// other statement on the connection while one is open ("connection has an
/// open result"), so the session reads it to its end before any other.
pub struct Stream {
    rows: Option<Rows<'static>>,
    statement: NonNull<Statement<'static>>,
    zoned: Vec<bool>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: `statement` came from `Box::leak` in `DuckDb::start`, and
        // nothing borrows it once `rows` is gone.
        self.rows = None;
        unsafe { drop(Box::from_raw(self.statement.as_ptr())) }
    }
}

impl Stream {
    /// Up to `limit` more rows; fewer once the result has none left.
    pub fn next(&mut self, limit: usize) -> Result<Vec<Vec<Value>>, Error> {
        let mut out = Vec::new();
        let Some(rows) = &mut self.rows else {
            return Ok(out);
        };
        while out.len() < limit {
            let Some(row) = rows.next().map_err(error)? else {
                self.rows = None;
                break;
            };
            let mut values = Vec::with_capacity(self.zoned.len());
            for (index, zoned) in self.zoned.iter().enumerate() {
                let value = row.get_ref(index).map_err(error)?.to_owned();
                values.push(convert(value, *zoned));
            }
            out.push(values);
        }
        Ok(out)
    }
}

/// What a statement started as: rows to read, or what it did.
pub enum Started {
    Rows(Vec<Column>, Stream),
    Did(Outcome),
}

fn error(e: duckdb::Error) -> Error {
    let message = match &e {
        duckdb::Error::DuckDBFailure(_, Some(message)) => message.clone(),
        _ => e.to_string(),
    };
    Error {
        kind: if message.contains("INTERRUPT") {
            ErrorKind::Cancelled
        } else {
            ErrorKind::Other
        },
        message,
        code: None,
        position: None,
    }
}

/// A type's name as DuckDB spells it.
fn type_name(handle: &LogicalTypeHandle) -> String {
    match handle.id() {
        LogicalTypeId::Decimal => {
            format!(
                "DECIMAL({},{})",
                handle.decimal_width(),
                handle.decimal_scale()
            )
        }
        LogicalTypeId::List | LogicalTypeId::Array => format!("{}[]", type_name(&handle.child(0))),
        LogicalTypeId::Struct => {
            let fields: Vec<String> = (0..handle.num_children())
                .map(|i| format!("{} {}", handle.child_name(i), type_name(&handle.child(i))))
                .collect();
            format!("STRUCT({})", fields.join(", "))
        }
        LogicalTypeId::TimestampTZ => "TIMESTAMP WITH TIME ZONE".to_string(),
        LogicalTypeId::TimeTZ => "TIME WITH TIME ZONE".to_string(),
        LogicalTypeId::TimestampS => "TIMESTAMP_S".to_string(),
        LogicalTypeId::TimestampMs => "TIMESTAMP_MS".to_string(),
        LogicalTypeId::TimestampNs => "TIMESTAMP_NS".to_string(),
        LogicalTypeId::TimeNs => "TIME_NS".to_string(),
        LogicalTypeId::SqlNull => "NULL".to_string(),
        id => format!("{id:?}").to_ascii_uppercase(),
    }
}

/// Whether the statement is a query, whose `Count` column would be its own.
fn asks(sql: &str) -> bool {
    value::only_reads(sql) || matches!(value::first_word(sql).as_str(), "with" | "from")
}

fn per_second(unit: &TimeUnit) -> i64 {
    match unit {
        TimeUnit::Second => 1,
        TimeUnit::Millisecond => 1_000,
        TimeUnit::Microsecond => 1_000_000,
        TimeUnit::Nanosecond => 1_000_000_000,
    }
}

/// A value inside a list, struct or map, as DuckDB writes it there.
fn nested(value: Duck, zoned: bool) -> String {
    match value {
        Duck::Null => "NULL".to_string(),
        other => convert(other, zoned).to_string(),
    }
}

fn convert(value: Duck, zoned: bool) -> Value {
    match value {
        Duck::Null => Value::Null,
        Duck::Boolean(value) => Value::Bool(value),
        Duck::TinyInt(value) => Value::Int(value.into()),
        Duck::SmallInt(value) => Value::Int(value.into()),
        Duck::Int(value) => Value::Int(value.into()),
        Duck::BigInt(value) => Value::Int(value),
        Duck::UTinyInt(value) => Value::Int(value.into()),
        Duck::USmallInt(value) => Value::Int(value.into()),
        Duck::UInt(value) => Value::Int(value.into()),
        Duck::UBigInt(value) => Value::Number(value.to_string()),
        Duck::HugeInt(value) => Value::Number(value.to_string()),
        Duck::UHugeInt(value) => Value::Number(value.to_string()),
        // Through its text, so 0.1 stays 0.1 and not the nearest double.
        Duck::Float(value) => Value::Float(value.to_string().parse().unwrap_or(value.into())),
        Duck::Double(value) => Value::Float(value),
        Duck::Decimal(value) => Value::Number(value.to_string()),
        Duck::Timestamp(unit, count) => {
            let mut text = value::timestamp(count, per_second(&unit));
            if zoned {
                // Stored in UTC; DuckDB's own zone names need its ICU
                // extension, which is not compiled in.
                text.push_str("+00");
            }
            Value::Other(text)
        }
        Duck::Text(text) => Value::Text(text),
        Duck::Enum(text) => Value::Text(text),
        Duck::Blob(bytes) | Duck::Geometry(bytes) => Value::Bytes(bytes),
        Duck::Date32(days) => Value::Other(value::date(days.into())),
        Duck::Time64(unit, count) => {
            Value::Other(value::time(count * (1_000_000_000 / per_second(&unit))))
        }
        Duck::Interval {
            months,
            days,
            nanos,
        } => Value::Other(value::interval(months, days, nanos)),
        Duck::List(items) | Duck::Array(items) => {
            let items: Vec<String> = items.into_iter().map(|item| nested(item, zoned)).collect();
            Value::Other(format!("[{}]", items.join(", ")))
        }
        Duck::Struct(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .map(|(name, item)| format!("'{name}': {}", nested(item.clone(), zoned)))
                .collect();
            Value::Other(format!("{{{}}}", fields.join(", ")))
        }
        Duck::Map(pairs) => {
            let pairs: Vec<String> = pairs
                .iter()
                .map(|(key, item)| {
                    format!(
                        "{}={}",
                        nested(key.clone(), zoned),
                        nested(item.clone(), zoned)
                    )
                })
                .collect();
            Value::Other(format!("{{{}}}", pairs.join(", ")))
        }
        Duck::Union(inner) => convert(*inner, zoned),
        other => Value::Other(format!("{other:?}")),
    }
}

impl DuckDb {
    pub fn open(target: &Target, options: &Options) -> Result<DuckDb, Error> {
        // DuckDB fetches an extension it knows by itself the first time a
        // statement needs one (`httpfs` for a URL, a scanner for ATTACH).
        // WEEP downloads nothing unasked: off, and an `INSTALL` the user
        // types is the asking. An installed extension still loads itself.
        let mut config = Config::default()
            .with("autoinstall_known_extensions", "false")
            .map_err(error)?;
        if options.read_only {
            config = config.access_mode(AccessMode::ReadOnly).map_err(error)?;
        }
        let connection = match target {
            Target::File(path) => Connection::open_with_flags(path, config),
            Target::Memory if options.read_only => {
                // DuckDB refuses a read-only database in memory.
                Connection::open_in_memory()
            }
            Target::Memory => Connection::open_in_memory_with_flags(config),
            Target::Server(_) => return Err(Error::new("DuckDB is a file, not a server")),
        }
        .map_err(error)?;
        let connection: &'static Connection = Box::leak(Box::new(connection));
        let session = DuckDb { connection };
        if let Some(script) = options.startup_script.as_deref() {
            connection.execute_batch(script).map_err(error)?;
        }
        Ok(session)
    }

    pub fn info(&mut self) -> Result<ServerInfo, Error> {
        Ok(ServerInfo {
            product: "DuckDB".to_string(),
            version: self.connection.version().map_err(error)?,
        })
    }

    pub fn ping(&mut self) -> Result<(), Error> {
        self.connection
            .query_row("SELECT 1", [], |_| Ok(()))
            .map_err(error)
    }

    /// Statements run for their effect alone (`BEGIN`, `COMMIT`).
    pub fn batch(&mut self, sql: &str) -> Result<(), Error> {
        self.connection.execute_batch(sql).map_err(error)
    }

    /// Whether a transaction is open, asked of DuckDB: `txid_current()`
    /// gives each statement outside a transaction an id of its own and every
    /// statement inside one the same, and refuses to run in a failed one.
    /// None where DuckDB said something else. (The crate's
    /// `is_autocommit` always says yes, and the C API has no such call.)
    pub fn transaction(&mut self) -> Option<TransactionState> {
        let id = |connection: &Connection| {
            connection.query_row("SELECT txid_current()", [], |row| row.get::<_, i64>(0))
        };
        match (id(self.connection), id(self.connection)) {
            (Ok(a), Ok(b)) if a == b => Some(TransactionState::Open),
            (Ok(_), Ok(_)) => Some(TransactionState::Idle),
            (Err(e), _) | (_, Err(e)) => {
                let aborted = error(e).message.contains("transaction is aborted");
                aborted.then_some(TransactionState::Failed)
            }
        }
    }

    pub fn canceller(&self) -> Canceller {
        let handle = self.connection.interrupt_handle();
        Canceller(Arc::new(move || handle.interrupt()))
    }

    /// Starts a statement, streamed, so a statement with many rows is not
    /// held whole before the first of them are read. A statement that is no
    /// query (`asks`) is read here to its end: DuckDB answers it with a
    /// `Count` column (one row for an INSERT, UPDATE or DELETE, none for the
    /// rest), and one with `RETURNING` has changed its rows already.
    pub fn start(&mut self, sql: &str) -> Result<Started, Error> {
        let statement = self.connection.prepare(sql).map_err(error)?;
        // SAFETY: from `Box::into_raw`, freed only by `Stream::drop`; every
        // borrow of it is derived from this pointer.
        let pointer = NonNull::from(Box::leak(Box::new(statement)));
        let statement: &'static mut Statement<'static> = unsafe { &mut *pointer.as_ptr() };
        // `raw_query` then walks the result this started.
        let streamed = statement.stream_arrow([]).map(drop);
        let count = statement.column_count();
        let mut zoned = Vec::with_capacity(count);
        let mut columns = Vec::with_capacity(count);
        if streamed.is_ok() {
            for index in 0..count {
                let handle = statement.column_logical_type(index);
                zoned.push(handle.id() == LogicalTypeId::TimestampTZ);
                columns.push(Column {
                    name: statement.column_name(index).cloned().unwrap_or_default(),
                    type_name: type_name(&handle),
                    origin: None,
                });
            }
        }
        let mut stream = Stream {
            rows: None,
            statement: pointer,
            zoned,
        };
        streamed.map_err(error)?;
        if count == 0 {
            return Ok(Started::Did(Outcome::Done));
        }
        // SAFETY: the statement lives until `stream` is dropped, which drops
        // these rows first.
        let statement: &'static Statement<'static> = unsafe { &*pointer.as_ptr() };
        stream.rows = Some(statement.raw_query());
        if asks(sql) {
            return Ok(Started::Rows(columns, stream));
        }
        let rows = stream.next(usize::MAX)?;
        if count == 1 && columns[0].name == "Count" {
            match rows.first().map(Vec::as_slice) {
                Some([Value::Int(changed)]) if changes_rows(sql) => {
                    let changed = u64::try_from(*changed).unwrap_or_default();
                    return Ok(Started::Did(Outcome::Changed(changed)));
                }
                None => return Ok(Started::Did(Outcome::Done)),
                Some(_) => {}
            }
        }
        // What it gave back, whole.
        Ok(Started::Did(Outcome::Rows(ResultSet {
            columns,
            rows,
            more: false,
        })))
    }

    pub fn run(&mut self, sql: &str, limit: usize) -> Result<Outcome, Error> {
        let (mut stream, columns) = match self.start(sql)? {
            Started::Did(Outcome::Rows(mut whole)) => {
                whole.more = whole.rows.len() > limit;
                whole.rows.truncate(limit);
                return Ok(Outcome::Rows(whole));
            }
            Started::Did(outcome) => return Ok(outcome),
            Started::Rows(columns, stream) => (stream, columns),
        };
        let mut rows = stream.next(limit.saturating_add(1))?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        Ok(Outcome::Rows(ResultSet {
            columns,
            rows,
            more,
        }))
    }

    fn rows(&mut self, sql: &str) -> Result<Vec<Row>, Error> {
        self.run(sql, usize::MAX).map(catalog::rows)
    }

    /// The catalog, from DuckDB's own table functions (`duckdb_schemas()`
    /// and the rest): a schema per database and schema, attached databases
    /// included. The `system` database is the system's; `temp` is listed once
    /// it holds something. DuckDB has no triggers.
    pub fn introspect(&mut self, keys: &[String]) -> Result<Catalog, Error> {
        let current = self.rows("SELECT current_database(), current_schema()")?;
        let current = current.first().cloned().unwrap_or_default();
        let mut schemas: Vec<Schema> = self
            .rows(
                "SELECT database_name, schema_name FROM duckdb_schemas() \
                 ORDER BY database_name, schema_name",
            )?
            .iter()
            .map(|row| {
                let mut schema = Schema {
                    database: text(row, 0),
                    name: name(row, 1),
                    ..Schema::default()
                };
                schema.system = schema.database.as_deref() == Some("system");
                schema.current = schema.database == text(&current, 0)
                    && Some(&schema.name) == text(&current, 1).as_ref();
                schema.loaded = chosen(keys, &schema, !schema.system);
                schema
            })
            .collect();

        // Every query below starts with the database and the schema.
        fn place<'a>(schemas: &'a mut [Schema], row: &Row) -> Option<&'a mut Schema> {
            schemas
                .iter_mut()
                .find(|schema| schema.database == text(row, 0) && schema.name == name(row, 1))
        }
        fn table<'a>(schemas: &'a mut [Schema], row: &Row) -> Option<&'a mut Table> {
            let wanted = name(row, 2);
            place(schemas, row)?
                .tables
                .iter_mut()
                .find(|table| table.name == wanted)
        }
        fn list(row: &Row, index: usize) -> Vec<String> {
            text(row, index)
                .and_then(|json| serde_json::from_str(&json).ok())
                .unwrap_or_default()
        }

        let mut temporary = false;
        for (sql, kind) in [
            (
                "SELECT database_name, schema_name, table_name, comment, sql \
                 FROM duckdb_tables() ORDER BY table_name",
                TableKind::Table,
            ),
            (
                "SELECT database_name, schema_name, view_name, comment, sql \
                 FROM duckdb_views() ORDER BY view_name",
                TableKind::View,
            ),
        ] {
            for row in self.rows(sql)? {
                temporary |= text(&row, 0).as_deref() == Some("temp");
                if let Some(schema) = place(&mut schemas, &row).filter(|schema| schema.loaded) {
                    schema.tables.push(Table {
                        name: name(&row, 2),
                        kind,
                        comment: text(&row, 3),
                        source: text(&row, 4),
                        ..Table::default()
                    });
                }
            }
        }
        for schema in &mut schemas {
            schema.tables.sort_by(|a, b| a.name.cmp(&b.name));
        }
        schemas.retain(|schema| temporary || schema.database.as_deref() != Some("temp"));

        for row in self.rows(
            "SELECT database_name, schema_name, table_name, column_name, data_type, \
             is_nullable, column_default, is_generated, comment \
             FROM duckdb_columns() ORDER BY column_index",
        )? {
            if let Some(table) = table(&mut schemas, &row) {
                let generated = flag(&row, 7);
                table.columns.push(catalog::Column {
                    name: name(&row, 3),
                    type_name: name(&row, 4),
                    not_null: !flag(&row, 5),
                    // A generated column's expression is given as its
                    // default; the table's source has it.
                    default: text(&row, 6).filter(|_| !generated),
                    generated,
                    comment: text(&row, 8),
                });
            }
        }

        for row in self.rows(
            "SELECT database_name, schema_name, table_name, constraint_type, constraint_name, \
             to_json(constraint_column_names)::VARCHAR, expression, referenced_table, \
             to_json(referenced_column_names)::VARCHAR \
             FROM duckdb_constraints() ORDER BY constraint_index",
        )? {
            let Some(table) = table(&mut schemas, &row) else {
                continue;
            };
            let columns = list(&row, 5);
            match name(&row, 3).as_str() {
                kind @ ("PRIMARY KEY" | "UNIQUE") => table.keys.push(Key {
                    name: text(&row, 4),
                    primary: kind == "PRIMARY KEY",
                    columns,
                }),
                "CHECK" => table.checks.push(Check {
                    name: text(&row, 4),
                    expression: name(&row, 6),
                }),
                "FOREIGN KEY" => table.foreign_keys.push(ForeignKey {
                    name: text(&row, 4),
                    columns,
                    table: name(&row, 7),
                    to: list(&row, 8),
                    ..ForeignKey::default()
                }),
                // NOT NULL is the column's own.
                _ => {}
            }
        }
        for schema in &mut schemas {
            for table in &mut schema.tables {
                table.keys.sort_by_key(|key| !key.primary);
            }
        }

        // `table_name` third, as in the others.
        for row in self.rows(
            "SELECT database_name, schema_name, table_name, index_name, is_unique, expressions, \
             sql FROM duckdb_indexes() WHERE NOT is_primary ORDER BY index_name",
        )? {
            if let Some(table) = table(&mut schemas, &row) {
                // `[a, (b + 1)]`: DuckDB's print of the list, good for showing.
                let printed = name(&row, 5);
                let inner = printed
                    .strip_prefix('[')
                    .and_then(|rest| rest.strip_suffix(']'))
                    .unwrap_or(&printed);
                table.indexes.push(Index {
                    name: name(&row, 3),
                    unique: flag(&row, 4),
                    columns: inner.split(", ").map(str::to_string).collect(),
                    source: text(&row, 6),
                });
            }
        }

        for row in self.rows(
            "SELECT database_name, schema_name, sequence_name FROM duckdb_sequences() \
             ORDER BY sequence_name",
        )? {
            if let Some(schema) = place(&mut schemas, &row).filter(|schema| schema.loaded) {
                schema.sequences.push(name(&row, 2));
            }
        }

        // The user's own: macros. DuckDB's built-in functions are thousands.
        for row in self.rows(
            "SELECT database_name, schema_name, function_name, function_type, \
             to_json(parameters)::VARCHAR, macro_definition, comment \
             FROM duckdb_functions() WHERE NOT internal ORDER BY function_name",
        )? {
            if let Some(schema) = place(&mut schemas, &row).filter(|schema| schema.loaded) {
                schema.routines.push(Routine {
                    name: name(&row, 2),
                    kind: RoutineKind::Macro,
                    arguments: list(&row, 4).join(", "),
                    returns: (name(&row, 3) == "table_macro").then(|| "TABLE".to_string()),
                    source: text(&row, 5),
                    comment: text(&row, 6),
                });
            }
        }
        Ok(Catalog { schemas })
    }
}
