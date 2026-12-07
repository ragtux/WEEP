//! SQLite through `rusqlite`, compiled in.

use crate::catalog::{
    self, action, chosen, flag, name, quote, text, Catalog, ForeignKey, Index, Key, Row, Schema,
    Table, TableKind, Trigger,
};
use crate::connections::{Options, ServerInfo, Target};
use crate::session::Canceller;
use crate::value::{changes_rows, Column, Error, ErrorKind, Origin, Outcome, ResultSet, Value};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Rows, Statement};
use std::ptr::NonNull;
use std::sync::Arc;

pub struct Sqlite {
    /// Leaked at the open and taken back in `drop`, so a [`Stream`] can
    /// borrow it for as long as the session lives. Every stream is dropped
    /// before it (`Session` drops its results first).
    connection: &'static Connection,
}

impl Drop for Sqlite {
    fn drop(&mut self) {
        // SAFETY: leaked by `Sqlite::open`; no stream is left (each borrows
        // the session mutably to read, and the session drops them first;
        // a stream that outlived it would fail SQLite's own `close` check,
        // which rusqlite reports and does not crash on).
        unsafe {
            drop(Box::from_raw(
                self.connection as *const Connection as *mut Connection,
            ))
        }
    }
}

/// A statement under way, its rows read as they are asked for. The
/// statement is leaked and taken back in `drop`, after its rows.
pub struct Stream {
    rows: Option<Rows<'static>>,
    statement: NonNull<Statement<'static>>,
    count: usize,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // The rows reset the statement as they go, then the statement is
        // finalized. SAFETY: `statement` came from `Box::leak` in
        // `Sqlite::start` and nothing else borrows it once `rows` is gone.
        self.rows = None;
        unsafe { drop(Box::from_raw(self.statement.as_ptr())) }
    }
}

impl Stream {
    /// Up to `limit` more rows; fewer once the statement has none left.
    pub fn next(&mut self, limit: usize) -> Result<Vec<Vec<crate::value::Value>>, Error> {
        let mut out = Vec::new();
        let Some(rows) = &mut self.rows else {
            return Ok(out);
        };
        while out.len() < limit {
            let Some(row) = rows.next().map_err(error)? else {
                self.rows = None;
                break;
            };
            let mut values = Vec::with_capacity(self.count);
            for index in 0..self.count {
                values.push(match row.get_ref(index).map_err(error)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(value) => Value::Int(value),
                    ValueRef::Real(value) => Value::Float(value),
                    ValueRef::Text(text) => Value::Text(String::from_utf8_lossy(text).into_owned()),
                    ValueRef::Blob(bytes) => Value::Bytes(bytes.to_vec()),
                });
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

fn error(e: rusqlite::Error) -> Error {
    match &e {
        rusqlite::Error::SqliteFailure(failure, message) => Error {
            message: message.clone().unwrap_or_else(|| failure.to_string()),
            code: Some(format!("{:?}", failure.code)),
            position: None,
            kind: if failure.code == rusqlite::ErrorCode::OperationInterrupted {
                ErrorKind::Cancelled
            } else {
                ErrorKind::Other
            },
        },
        rusqlite::Error::SqlInputError {
            error: failure,
            msg,
            sql,
            offset,
        } => Error {
            message: msg.clone(),
            code: Some(format!("{:?}", failure.code)),
            // SQLite counts bytes; the statement's text is at hand.
            position: usize::try_from(*offset)
                .ok()
                .and_then(|offset| sql.get(..offset))
                .map(|before| before.chars().count()),
            kind: ErrorKind::Other,
        },
        _ => Error::new(e.to_string()),
    }
}

impl Sqlite {
    pub fn open(target: &Target, options: &Options) -> Result<Sqlite, Error> {
        // A file that is not there is created, as SQLite does; never by a
        // read-only connection.
        let flags = if options.read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        } | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI;
        let connection = match target {
            Target::File(path) => Connection::open_with_flags(path, flags),
            // Memory cannot be opened read-only: there would be nothing in it.
            Target::Memory => Connection::open_in_memory(),
            Target::Server(_) => return Err(Error::new("SQLite is a file, not a server")),
        }
        .map_err(error)?;
        let connection: &'static Connection = Box::leak(Box::new(connection));
        // From here on a failure drops `Sqlite`, which takes it back.
        let session = Sqlite { connection };
        if options.read_only {
            connection
                .execute_batch("PRAGMA query_only = ON")
                .map_err(error)?;
        }
        // SQLite opens lazily: a file that is no database says so only at
        // the first read.
        connection
            .query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
            .map_err(error)?;
        if let Some(script) = options.startup_script.as_deref() {
            connection.execute_batch(script).map_err(error)?;
        }
        Ok(session)
    }

    pub fn info(&mut self) -> Result<ServerInfo, Error> {
        Ok(ServerInfo {
            product: "SQLite".to_string(),
            version: rusqlite::version().to_string(),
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

    /// Whether a transaction is open: SQLite's own answer.
    pub fn in_transaction(&self) -> bool {
        !self.connection.is_autocommit()
    }

    pub fn canceller(&self) -> Canceller {
        let handle = self.connection.get_interrupt_handle();
        Canceller(Arc::new(move || handle.interrupt()))
    }

    /// Starts a statement: one without columns runs to its end; one with
    /// columns gives a [`Stream`]. A statement that writes (`INSERT ...
    /// RETURNING`) holds SQLite's write lock until it is reset, so it is
    /// read to its end here and its rows handed over whole.
    pub fn start(&mut self, sql: &str) -> Result<Started, Error> {
        let mut statement = self.connection.prepare(sql).map_err(error)?;
        let count = statement.column_count();
        if count == 0 {
            let before = self.connection.total_changes();
            statement.raw_execute().map_err(error)?;
            let changed = self.connection.total_changes() - before;
            return Ok(Started::Did(if changes_rows(sql) {
                Outcome::Changed(changed)
            } else {
                Outcome::Done
            }));
        }
        let columns: Vec<Column> = statement
            .columns()
            .zip(statement.columns_with_metadata())
            .map(|(column, origin)| Column {
                name: column.name().to_string(),
                type_name: column.decl_type().unwrap_or_default().to_string(),
                origin: match (origin.table_name(), origin.origin_name()) {
                    (Some(table), Some(name)) => Some(Origin {
                        schema: origin.database_name().map(str::to_string),
                        table: table.to_string(),
                        column: name.to_string(),
                    }),
                    _ => None,
                },
            })
            .collect();
        let whole = !statement.readonly();
        // SAFETY: from `Box::into_raw`, freed only by `Stream::drop`; every
        // borrow of it is derived from this pointer.
        let pointer = NonNull::from(Box::leak(Box::new(statement)));
        let statement: &'static mut Statement<'static> = unsafe { &mut *pointer.as_ptr() };
        let mut stream = Stream {
            rows: Some(statement.raw_query()),
            statement: pointer,
            count,
        };
        if whole {
            let rows = stream.next(usize::MAX)?;
            return Ok(Started::Did(Outcome::Rows(ResultSet {
                columns,
                rows,
                more: false,
            })));
        }
        Ok(Started::Rows(columns, stream))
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

    /// One object's part of the catalog: a table whose module is missing or
    /// whose view no longer compiles fails alone and is left without that
    /// part. A cancel still ends the whole read.
    fn part(&mut self, sql: &str) -> Result<Vec<Row>, Error> {
        match self.rows(sql) {
            Err(e) if e.kind == ErrorKind::Cancelled => Err(e),
            rows => Ok(rows.unwrap_or_default()),
        }
    }

    /// The catalog: a schema per database of the connection (`main`, `temp`
    /// once it holds something, each attached file), read with the pragmas
    /// and `sqlite_master`. A CHECK has no pragma; the table's source has it.
    pub fn introspect(&mut self, keys: &[String]) -> Result<Catalog, Error> {
        let mut catalog = Catalog::default();
        for database in self.rows("PRAGMA database_list")? {
            let mut schema = Schema {
                name: name(&database, 1),
                ..Schema::default()
            };
            schema.current = schema.name == "main";
            if schema.name == "temp" {
                let count = self.rows("SELECT count(*) FROM temp.sqlite_master")?;
                if count.first().and_then(|row| text(row, 0)).as_deref() == Some("0") {
                    continue;
                }
            }
            if chosen(keys, &schema, true) {
                self.load(&mut schema)?;
                schema.loaded = true;
            }
            catalog.schemas.push(schema);
        }
        Ok(catalog)
    }

    fn load(&mut self, schema: &mut Schema) -> Result<(), Error> {
        let prefix = quote(&schema.name);
        // type, name, tbl_name, sql
        let master = self.rows(&format!(
            "SELECT type, name, tbl_name, sql FROM {prefix}.sqlite_master"
        ))?;
        let source = |kind: &[&str], wanted: &str| {
            master
                .iter()
                .find(|row| kind.contains(&name(row, 0).as_str()) && name(row, 1) == wanted)
                .and_then(|row| text(row, 3))
        };
        // schema, name, type, ncol, wr, strict
        let mut listed = self.rows(&format!("PRAGMA {prefix}.table_list"))?;
        listed.sort_by_key(|row| name(row, 1));
        for row in listed {
            let mut table = Table {
                name: name(&row, 1),
                ..Table::default()
            };
            let kind = name(&row, 2);
            table.kind = match kind.as_str() {
                "view" => TableKind::View,
                "virtual" => TableKind::Virtual,
                _ => TableKind::Table,
            };
            table.system = kind == "shadow" || table.name.starts_with("sqlite_");
            table.source = source(&["table", "view"], &table.name);
            let quoted = quote(&table.name);

            // cid, name, type, notnull, dflt_value, pk, hidden
            let columns = self.part(&format!("PRAGMA {prefix}.table_xinfo({quoted})"))?;
            let mut primary: Vec<(u32, String)> = Vec::new();
            for column in &columns {
                let hidden = name(column, 6);
                if hidden == "1" {
                    // A virtual table's hidden column: not in `SELECT *`.
                    continue;
                }
                if let Some(place) = text(column, 5).and_then(|pk| pk.parse().ok()) {
                    if place > 0 {
                        primary.push((place, name(column, 1)));
                    }
                }
                table.columns.push(catalog::Column {
                    name: name(column, 1),
                    type_name: name(column, 2),
                    not_null: flag(column, 3),
                    default: text(column, 4),
                    generated: hidden == "2" || hidden == "3",
                    comment: None,
                });
            }
            if !primary.is_empty() {
                primary.sort();
                table.keys.push(Key {
                    name: None,
                    primary: true,
                    columns: primary.into_iter().map(|(_, column)| column).collect(),
                });
            }
            if table.kind == TableKind::Table && !flag(&row, 4) {
                table.row_id = ["rowid", "_rowid_", "oid"]
                    .into_iter()
                    .find(|alias| {
                        !table
                            .columns
                            .iter()
                            .any(|column| column.name.eq_ignore_ascii_case(alias))
                    })
                    .map(str::to_string);
            }

            // seq, name, unique, origin, partial
            for index in self.part(&format!("PRAGMA {prefix}.index_list({quoted})"))? {
                let origin = name(&index, 3);
                if origin == "pk" {
                    continue;
                }
                let index_name = name(&index, 1);
                // seqno, cid, name, desc, coll, key
                let columns: Vec<String> = self
                    .part(&format!(
                        "PRAGMA {prefix}.index_xinfo({})",
                        quote(&index_name)
                    ))?
                    .iter()
                    .filter(|part| flag(part, 5))
                    .map(|part| text(part, 2).unwrap_or_else(|| catalog::EXPRESSION.to_string()))
                    .collect();
                if origin == "u" {
                    table.keys.push(Key {
                        name: None,
                        primary: false,
                        columns,
                    });
                } else {
                    table.indexes.push(Index {
                        source: source(&["index"], &index_name),
                        name: index_name,
                        unique: flag(&index, 2),
                        columns,
                    });
                }
            }
            table.indexes.sort_by(|a, b| a.name.cmp(&b.name));

            // id, seq, table, from, to, on_update, on_delete, match
            let mut references =
                self.part(&format!("PRAGMA {prefix}.foreign_key_list({quoted})"))?;
            let number = |row: &Row, index| name(row, index).parse::<u32>().unwrap_or_default();
            references.sort_by_key(|row| (number(row, 0), number(row, 1)));
            let mut last = None;
            for reference in &references {
                let id = number(reference, 0);
                if last != Some(id) {
                    last = Some(id);
                    table.foreign_keys.push(ForeignKey {
                        table: name(reference, 2),
                        on_update: action(text(reference, 5)),
                        on_delete: action(text(reference, 6)),
                        ..ForeignKey::default()
                    });
                }
                if let Some(key) = table.foreign_keys.last_mut() {
                    key.columns.push(name(reference, 3));
                    key.to.extend(text(reference, 4));
                }
            }

            table.triggers = master
                .iter()
                .filter(|row| name(row, 0) == "trigger" && name(row, 2) == table.name)
                .map(|row| Trigger {
                    name: name(row, 1),
                    source: text(row, 3),
                })
                .collect();
            table.triggers.sort_by(|a, b| a.name.cmp(&b.name));
            schema.tables.push(table);
        }
        Ok(())
    }
}
