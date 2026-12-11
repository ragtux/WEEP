//! Editing a result's rows (the databases pack, step 7; `docs/roadmap.md`):
//! whether a result can be edited and why not, the changes pending until
//! they are submitted, the statements they become, and the submit itself.
//!
//! - [`target`]: a result is editable only where each row's key is known.
//!   Every column that is a table's (by the origin SQLite and PostgreSQL
//!   give, by WEEP's own reading of DuckDB's parse for DuckDB, [`duck`])
//!   comes from one base table, that table is in the catalog, and its
//!   primary key (else a unique key of columns that are not null, else
//!   SQLite's rowid) is among the result's columns. A join, a `UNION`, a
//!   view, a grouped or computed column, a statement that writes, are
//!   read-only, with the words why; a computed column of an editable
//!   result is the one column that is read-only.
//! - [`Changes`]: what is pending, by the row's place among the grid's rows
//!   (the page's own, then the rows added): edited cells (a typed value,
//!   `NULL`, or the column's default), added rows, deleted rows; a cell, a
//!   row or all reverted.
//! - [`statements`]: each changed row as one statement, by its key's old
//!   values, written with the values as literals of the dialect, so the
//!   preview shows exactly what runs. An `UPDATE` and an `INSERT` return the
//!   row as the database now holds it (`RETURNING`), which the grid then
//!   shows.
//! - [`submit`]: the statements run in one transaction, each checked to have
//!   changed exactly one row. With the connection's `transactions: auto`
//!   the transaction is committed; with `manual` it is left open for Commit
//!   or Roll back. A failure takes every statement back (a savepoint inside
//!   a transaction that was already open, where the database has them) and
//!   the changes stay pending.

use crate::catalog::{self, Catalog, Schema, Table, TableKind};
use crate::connections::{Driver, Transactions};
use crate::script::{self, Kind, Tok};
use crate::session::{Ended, Session, TransactionState};
use crate::value::{Error, Outcome, ResultSet, Value};
use std::collections::{BTreeMap, BTreeSet};

// ---- what can be edited ------------------------------------------------------------

/// The table column a result column writes to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writable {
    /// As the catalog spells it.
    pub name: String,
    pub type_name: String,
    pub not_null: bool,
    /// The default's expression, as text.
    pub default: Option<String>,
    /// Computed by the database (a generated column, SQLite's rowid): shown,
    /// never written.
    pub generated: bool,
}

/// An editable result: the table its rows are, and which result column is
/// which of its columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub driver: Driver,
    /// The table's name as a statement writes it: its schema (and for
    /// DuckDB its database) then its name, each quoted.
    pub qualified: String,
    /// The table's name alone, for words.
    pub table: String,
    /// Per result column: the table's column it is, or none (computed).
    pub columns: Vec<Option<Writable>>,
    /// The result columns of the row's key, in the key's order.
    pub key: Vec<usize>,
}

impl Target {
    /// Whether a result column's cells can be edited.
    pub fn editable(&self, col: usize) -> bool {
        self.columns
            .get(col)
            .is_some_and(|c| c.as_ref().is_some_and(|c| !c.generated))
    }

    /// Why a column's cells cannot be edited, where they cannot.
    pub fn why_not(&self, col: usize) -> Option<String> {
        match self.columns.get(col) {
            Some(Some(column)) if column.generated => Some(format!(
                "{} is computed by the database and not written",
                column.name
            )),
            Some(Some(_)) => None,
            _ => Some(format!(
                "this column is not a column of {}: it is computed by the statement",
                self.table
            )),
        }
    }
}

/// Where a result column comes from, as found.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    /// DuckDB's database, where the statement names one.
    database: Option<String>,
    schema: Option<String>,
    table: String,
}

/// The words of a statement, upper case, with each quoted name's text
/// (unquoted) beside them, past comments and strings.
fn names(sql: &str, driver: &Driver) -> (Vec<String>, Vec<String>) {
    let chars: Vec<char> = sql.chars().collect();
    let mut words = Vec::new();
    let mut quoted = Vec::new();
    for (range, tok) in script::lex(&chars, driver) {
        let text: String = chars[range].iter().collect();
        match tok {
            Tok::Word => words.push(text.to_uppercase()),
            Tok::Other => {
                let unquoted = match text.chars().next() {
                    Some('"') => text.trim_matches('"').replace("\"\"", "\""),
                    Some('`') => text.trim_matches('`').to_string(),
                    Some('[') => text.trim_start_matches('[').trim_end_matches(']').into(),
                    _ => continue,
                };
                quoted.push(unquoted);
            }
            _ => {}
        }
    }
    (words, quoted)
}

/// Whether a result can be edited: the table it is and how its rows are
/// known, or the words why not. `sql` is the statement that gave it,
/// `catalog` what the connection holds (as last read).
pub fn target(
    driver: &Driver,
    sql: &str,
    result: &ResultSet,
    catalog: Option<&Catalog>,
) -> Result<Target, String> {
    if script::kind(sql) != Kind::Reads {
        return Err("these rows come from a statement that writes: run a SELECT to edit".into());
    }
    let (words, quoted) = names(sql, driver);
    if let Some(word) = words
        .iter()
        .find(|w| matches!(w.as_str(), "UNION" | "INTERSECT" | "EXCEPT"))
    {
        return Err(format!(
            "the rows of a {word} are read-only: they are not one table's"
        ));
    }
    if result.columns.is_empty() {
        return Err("the result has no columns".into());
    }
    let origins: Vec<Option<(Place, String)>> = match driver {
        Driver::Duckdb => duck::origins(sql, result, catalog)?,
        _ => result
            .columns
            .iter()
            .map(|column| {
                column.origin.as_ref().map(|origin| {
                    let place = Place {
                        database: None,
                        schema: origin.schema.clone(),
                        table: origin.table.clone(),
                    };
                    (place, origin.column.clone())
                })
            })
            .collect(),
    };
    let mut places: Vec<&Place> = origins.iter().flatten().map(|(p, _)| p).collect();
    places.dedup();
    places.sort_by(|a, b| (&a.schema, &a.table).cmp(&(&b.schema, &b.table)));
    places.dedup();
    let place = match places.as_slice() {
        [] => {
            return Err("no column of the result is a table's column: they are all computed".into())
        }
        [one] => (*one).clone(),
        _ => {
            return Err(
                "the rows come from more than one table (a join): WEEP edits one table's rows"
                    .into(),
            )
        }
    };
    let Some(catalog) = catalog else {
        return Err("the database's catalog is not read yet".into());
    };
    let (schema, table) = locate(driver, catalog, &place)?;
    match table.kind {
        TableKind::Table => {}
        TableKind::View | TableKind::MaterializedView => {
            return Err(format!(
                "{} is a view, which WEEP does not write through",
                table.name
            ))
        }
        _ => {
            return Err(format!(
                "{} is not a plain table: its rows are read-only",
                table.name
            ))
        }
    }
    // SQLite gives a view's columns the origin of the table under it.
    let through_view = schema.tables.iter().find(|t| {
        t.kind != TableKind::Table
            && (words.iter().any(|w| w.eq_ignore_ascii_case(&t.name))
                || quoted.iter().any(|q| q == &t.name))
    });
    if let Some(view) = through_view {
        return Err(format!(
            "the rows are read through the view {}, which WEEP does not write through",
            view.name
        ));
    }
    let insensitive = *driver == Driver::Duckdb;
    let same = |a: &str, b: &str| {
        if insensitive {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    let row_id = |name: &str| {
        *driver == Driver::Sqlite
            && table.row_id.is_some()
            && ["rowid", "oid", "_rowid_"]
                .iter()
                .any(|r| r.eq_ignore_ascii_case(name))
            && table.column(name).is_none()
    };
    let mut columns = Vec::with_capacity(origins.len());
    for origin in &origins {
        columns.push(match origin {
            None => None,
            Some((_, name)) if row_id(name) => Some(Writable {
                name: "rowid".into(),
                generated: true,
                not_null: true,
                ..Writable::default()
            }),
            Some((_, name)) => {
                let column = table.columns.iter().find(|c| same(&c.name, name));
                match column {
                    Some(c) => Some(Writable {
                        name: c.name.clone(),
                        type_name: c.type_name.clone(),
                        not_null: c.not_null,
                        default: c.default.clone(),
                        generated: c.generated,
                    }),
                    None => {
                        return Err(format!(
                        "{} has no column {name} in the catalog: refresh it in the Database tool",
                        table.name
                    ))
                    }
                }
            }
        });
    }
    for (ix, column) in columns.iter().enumerate() {
        let Some(column) = column else { continue };
        let again = columns[ix + 1..]
            .iter()
            .flatten()
            .any(|other| same(&other.name, &column.name));
        if again {
            return Err(format!(
                "{}.{} shows twice: WEEP cannot tell which to write",
                table.name, column.name
            ));
        }
    }
    let find = |name: &str| {
        columns
            .iter()
            .position(|c| c.as_ref().is_some_and(|c| same(&c.name, name)))
    };
    let all_found =
        |names: &[String]| -> Option<Vec<usize>> { names.iter().map(|n| find(n)).collect() };
    let not_null = |names: &[String]| {
        names
            .iter()
            .all(|n| table.column(n).is_some_and(|c| c.not_null))
    };
    let primary = table.primary_key();
    let key = primary
        .and_then(|k| all_found(&k.columns))
        .or_else(|| {
            table
                .keys
                .iter()
                .filter(|k| !k.primary && not_null(&k.columns))
                .find_map(|k| all_found(&k.columns))
        })
        .or_else(|| {
            find("rowid")
                .filter(|ix| columns[*ix].as_ref().is_some_and(|c| c.generated))
                .map(|ix| vec![ix])
        });
    let Some(key) = key else {
        return Err(match primary {
            Some(k) => format!(
                "the key of {} ({}) is not among the columns: add it to the SELECT to edit",
                table.name,
                k.columns.join(", ")
            ),
            None if table.row_id.is_some() && *driver == Driver::Sqlite => format!(
                "{} has no primary key: select its rowid too to edit",
                table.name
            ),
            None => format!(
                "{} has no primary key, nor a unique key of columns that are not null",
                table.name
            ),
        });
    };
    let mut parts = Vec::new();
    if *driver == Driver::Duckdb {
        parts.extend(schema.database.as_deref().map(catalog::quote));
    }
    parts.push(catalog::quote(&schema.name));
    parts.push(catalog::quote(&table.name));
    Ok(Target {
        driver: driver.clone(),
        qualified: parts.join("."),
        table: table.name.clone(),
        columns,
        key,
    })
}

/// The schema and table a place names in the catalog.
fn locate<'a>(
    driver: &Driver,
    catalog: &'a Catalog,
    place: &Place,
) -> Result<(&'a Schema, &'a Table), String> {
    let fold = |a: &str, b: &str| match driver {
        Driver::Duckdb => a.eq_ignore_ascii_case(b),
        _ => a == b,
    };
    let schemas: Vec<&Schema> = match (driver, &place.database, &place.schema) {
        (_, Some(database), Some(schema)) => catalog
            .schemas
            .iter()
            .filter(|s| {
                s.database.as_deref().is_some_and(|d| fold(d, database)) && fold(&s.name, schema)
            })
            .collect(),
        (Driver::Duckdb, None, Some(name)) => {
            // `x.t` is schema `x` of the current database, else database
            // `x`'s `main`.
            let current = catalog
                .schemas
                .iter()
                .find(|s| s.current)
                .and_then(|s| s.database.clone());
            let mut found: Vec<&Schema> = catalog
                .schemas
                .iter()
                .filter(|s| fold(&s.name, name) && s.database == current)
                .collect();
            if found.is_empty() {
                found = catalog
                    .schemas
                    .iter()
                    .filter(|s| {
                        s.database.as_deref().is_some_and(|d| fold(d, name)) && s.name == "main"
                    })
                    .collect();
            }
            found
        }
        (_, None, Some(name)) => catalog
            .schemas
            .iter()
            .filter(|s| fold(&s.name, name))
            .collect(),
        (_, _, None) => catalog.schemas.iter().filter(|s| s.current).collect(),
    };
    let Some(first) = schemas.first() else {
        return Err(format!(
            "the schema of {} is not in the catalog: refresh it in the Database tool",
            place.table
        ));
    };
    for schema in &schemas {
        if let Some(table) = schema.tables.iter().find(|t| fold(&t.name, &place.table)) {
            return Ok((schema, table));
        }
    }
    if !first.loaded {
        return Err(format!(
            "the schema {} is not read: expand it in the Database tool to edit",
            first.name
        ));
    }
    Err(format!(
        "{} is not in the catalog: refresh it in the Database tool",
        place.table
    ))
}

/// Whether the loaded rows can each be told apart by their key: none is
/// `NULL`, none comes twice (a join that repeats a row).
pub fn check_rows(target: &Target, rows: &[Vec<Value>]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for row in rows {
        let key: Vec<String> = target
            .key
            .iter()
            .map(|ix| row.get(*ix).cloned().unwrap_or(Value::Null))
            .map(|v| match v {
                Value::Null => String::from("\0null"),
                v => literal(&v, &target.driver),
            })
            .collect();
        if key.iter().any(|k| k == "\0null") {
            return Err("a row's key is NULL, so it cannot be told apart".into());
        }
        if !seen.insert(key) {
            return Err("a row comes twice (the same key): WEEP cannot tell which to write".into());
        }
    }
    Ok(())
}

/// DuckDB gives a result column no origin, so WEEP reads DuckDB's own parse
/// of the statement (`json_serialize_sql`, in an in-memory database of its
/// own: a parse only, nothing of the user's is touched) and is sure only of
/// this: one `SELECT` from one base table (no `WITH`, join, subquery or
/// table function, no `GROUP BY`, `HAVING` or `QUALIFY`), its list made of
/// plain column references and `*` (without `EXCLUDE`, `REPLACE`,
/// `COLUMNS`), `*` taken as the catalog's columns in their order and
/// checked against the result's names.
pub mod duck {
    use super::Place;
    use crate::catalog::Catalog;
    use crate::connections::Driver;
    use crate::value::ResultSet;
    use serde_json::Value as Json;
    #[cfg(feature = "duckdb")]
    use std::sync::{Mutex, PoisonError};

    /// One parser for the process, never closed. Not a `thread_local!`: its
    /// destructor would close the database while the thread ends, after
    /// DuckDB's own thread-local state is gone, and DuckDB crashes there.
    #[cfg(feature = "duckdb")]
    static PARSER: Mutex<Option<duckdb::Connection>> = Mutex::new(None);

    /// Without DuckDB compiled in there is no parse, and no result of its
    /// to edit either.
    #[cfg(not(feature = "duckdb"))]
    pub fn parse(_sql: &str) -> Result<Json, String> {
        Err("this build of WEEP has no DuckDB".into())
    }

    /// DuckDB's parse of a statement as JSON.
    #[cfg(feature = "duckdb")]
    pub fn parse(sql: &str) -> Result<Json, String> {
        let mut slot = PARSER.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(duckdb::Connection::open_in_memory().map_err(|e| e.to_string())?);
        }
        let connection = slot.as_ref().expect("opened above");
        let text: String = connection
            .query_row("SELECT json_serialize_sql(?)", [sql], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    fn text<'a>(json: &'a Json, key: &str) -> &'a str {
        json.get(key).and_then(Json::as_str).unwrap_or("")
    }

    fn empty(json: &Json, key: &str) -> bool {
        match json.get(key) {
            None | Some(Json::Null) => true,
            Some(Json::Array(items)) => items.is_empty(),
            Some(Json::Bool(b)) => !b,
            Some(Json::Object(map)) => map
                .get("map")
                .and_then(Json::as_array)
                .is_none_or(Vec::is_empty),
            _ => false,
        }
    }

    /// Each result column's place and table column, as [`super::target`]
    /// needs them; an error where the statement is not one WEEP is sure of.
    pub(super) fn origins(
        sql: &str,
        result: &ResultSet,
        catalog: Option<&Catalog>,
    ) -> Result<Vec<Option<(Place, String)>>, String> {
        let json = parse(sql)?;
        if json.get("error").and_then(Json::as_bool) == Some(true) {
            return Err("DuckDB's parse of the statement failed".into());
        }
        let statements = json.get("statements").and_then(Json::as_array);
        let node = match statements.map(Vec::as_slice) {
            Some([one]) => &one["node"],
            _ => return Err("not one statement".into()),
        };
        let read_only = |why: &str| {
            Err(format!(
                "{why}: DuckDB's rows are edited only from one table"
            ))
        };
        match text(node, "type") {
            "SELECT_NODE" => {}
            "SET_OPERATION_NODE" => return Err("the rows of a UNION are read-only".into()),
            _ => return read_only("not a plain SELECT"),
        }
        if !empty(node, "cte_map") {
            return read_only("a WITH");
        }
        if !empty(node, "group_expressions") || !empty(node, "having") || !empty(node, "qualify") {
            return Err("grouped rows are read-only".into());
        }
        let from = &node["from_table"];
        match text(from, "type") {
            "BASE_TABLE" => {}
            "EMPTY" => {
                return Err(
                    "no column of the result is a table's column: they are all computed".into(),
                )
            }
            "JOIN" => {
                return Err(
                    "the rows come from more than one table (a join): WEEP edits one table's rows"
                        .into(),
                )
            }
            _ => return read_only("rows not read from a table"),
        }
        let non_empty = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let place = Place {
            database: non_empty(text(from, "catalog_name")),
            schema: non_empty(text(from, "schema_name")),
            table: text(from, "table_name").to_string(),
        };
        let alias = text(from, "alias");
        let names_table = |qualifier: &str| {
            qualifier.eq_ignore_ascii_case(alias)
                || (alias.is_empty() && qualifier.eq_ignore_ascii_case(&place.table))
        };
        let mut out: Vec<Option<(Place, String)>> = Vec::new();
        // Which entries a `*` gave: those must be named as the result's are.
        let mut starred: Vec<bool> = Vec::new();
        let list = node["select_list"].as_array().cloned().unwrap_or_default();
        for item in &list {
            match text(item, "class") {
                "COLUMN_REF" => {
                    let path: Vec<&str> = item["column_names"]
                        .as_array()
                        .map(|names| names.iter().filter_map(Json::as_str).collect())
                        .unwrap_or_default();
                    let origin = match path.as_slice() {
                        [column] => Some(column.to_string()),
                        [.., qualifier, column] if names_table(qualifier) => {
                            Some(column.to_string())
                        }
                        _ => None,
                    };
                    out.push(origin.map(|c| (place.clone(), c)));
                    starred.push(false);
                }
                "STAR" => {
                    let plain = [
                        "exclude_list",
                        "replace_list",
                        "qualified_exclude_list",
                        "rename_list",
                        "columns",
                        "expr",
                    ]
                    .iter()
                    .all(|key| empty(item, key));
                    let relation = text(item, "relation_name");
                    if !plain || !(relation.is_empty() || names_table(relation)) {
                        return Err("a * with EXCLUDE, REPLACE or COLUMNS is read-only".into());
                    }
                    let Some(catalog) = catalog else {
                        return Err("the database's catalog is not read yet".into());
                    };
                    let (_, table) = super::locate(&Driver::Duckdb, catalog, &place)?;
                    for column in &table.columns {
                        out.push(Some((place.clone(), column.name.clone())));
                        starred.push(true);
                    }
                }
                _ => {
                    out.push(None);
                    starred.push(false);
                }
            }
        }
        // The `*` taken from the catalog must be what DuckDB gave.
        let matches = out.len() == result.columns.len()
            && out
                .iter()
                .zip(&starred)
                .zip(&result.columns)
                .all(|((origin, star), column)| match origin {
                    Some((_, name)) if *star => name.eq_ignore_ascii_case(&column.name),
                    _ => true,
                });
        if !matches {
            return Err(
                "the result's columns are not the table's as the catalog has them: \
                 refresh it in the Database tool"
                    .into(),
            );
        }
        Ok(out)
    }
}

// ---- values ------------------------------------------------------------------

/// What an edited cell becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum NewValue {
    Value(Value),
    /// The column's default.
    Default,
}

/// A type's family, by its name as the database spells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Integer,
    Float,
    Exact,
    Bool,
    Bytes,
    /// Text and everything the database reads from text (dates, JSON,
    /// UUIDs): the database checks it.
    Text,
    /// No type: SQLite's column of no affinity.
    None,
}

/// The family of a type name, for the three databases (SQLite's affinity
/// rules for SQLite).
pub fn family(type_name: &str, driver: &Driver) -> Family {
    let name = type_name.trim().to_ascii_uppercase();
    let base = name.split(['(', '[']).next().unwrap_or("").trim();
    if name.is_empty() {
        return Family::None;
    }
    if name.ends_with("[]") {
        return Family::Text;
    }
    if *driver == Driver::Sqlite {
        // SQLite's affinity, in its own order.
        return if name.contains("INT") {
            Family::Integer
        } else if name.contains("CHAR") || name.contains("CLOB") || name.contains("TEXT") {
            Family::Text
        } else if name.contains("BLOB") {
            Family::Bytes
        } else if name.contains("REAL") || name.contains("FLOA") || name.contains("DOUB") {
            Family::Float
        } else if name.contains("BOOL") {
            Family::Bool
        } else {
            Family::Exact
        };
    }
    match base {
        "TINYINT" | "SMALLINT" | "INTEGER" | "INT" | "BIGINT" | "INT2" | "INT4" | "INT8"
        | "INT1" | "SMALLSERIAL" | "SERIAL" | "BIGSERIAL" | "UTINYINT" | "USMALLINT"
        | "UINTEGER" | "UBIGINT" | "SHORT" | "LONG" | "SIGNED" => Family::Integer,
        "HUGEINT" | "UHUGEINT" | "INT128" | "UINT128" => Family::Exact,
        "REAL" | "FLOAT" | "FLOAT4" | "FLOAT8" | "DOUBLE" | "DOUBLE PRECISION" => Family::Float,
        "NUMERIC" | "DECIMAL" => Family::Exact,
        "BOOLEAN" | "BOOL" | "LOGICAL" => Family::Bool,
        "BYTEA" | "BLOB" | "BYTES" | "VARBINARY" | "BINARY" => Family::Bytes,
        _ => Family::Text,
    }
}

fn is_exact_number(text: &str) -> bool {
    let t = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match t.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e.strip_prefix(['+', '-']).unwrap_or(e))),
        None => (t, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    (!whole.is_empty() || !fraction.is_empty())
        && digits(whole)
        && digits(fraction)
        && exponent.is_none_or(|e| !e.is_empty() && digits(e))
}

/// The value typed into a cell of `column`, checked by its type where WEEP
/// can (numbers, booleans, bytes); everything else goes to the database as
/// text, which it reads by the column's type. `old` decides for a SQLite
/// column of no type: a number stays one.
pub fn parse(text: &str, column: &Writable, old: &Value, driver: &Driver) -> Result<Value, String> {
    let trimmed = text.trim();
    let family = match family(&column.type_name, driver) {
        Family::None | Family::Exact if *driver == Driver::Sqlite => match old {
            Value::Int(_) if trimmed.parse::<i64>().is_ok() => Family::Integer,
            Value::Float(_) | Value::Int(_) if trimmed.parse::<f64>().is_ok() => Family::Float,
            _ if column.type_name.is_empty() => Family::Text,
            _ if trimmed.parse::<i64>().is_ok() => Family::Integer,
            // A declared number (NUMERIC affinity) takes numbers: SQLite
            // would keep a text there, which is never what was meant.
            _ => Family::Float,
        },
        family => family,
    };
    let name = if column.type_name.is_empty() {
        "this column".to_string()
    } else {
        column.type_name.to_lowercase()
    };
    match family {
        Family::Integer => match trimmed.parse::<i64>() {
            Ok(n) => Ok(Value::Int(n)),
            Err(_) if is_exact_number(trimmed) && !trimmed.contains(['.', 'e', 'E']) => {
                Ok(Value::Number(trimmed.trim_start_matches('+').to_string()))
            }
            Err(_) => Err(format!("{name} takes a whole number, not “{text}”")),
        },
        Family::Float => {
            let lower = trimmed.to_ascii_lowercase();
            match lower.as_str() {
                "nan" | "infinity" | "-infinity" | "inf" | "-inf" if *driver != Driver::Sqlite => {
                    Ok(Value::Other(trimmed.to_string()))
                }
                _ => trimmed
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && is_exact_number(trimmed))
                    .map(Value::Float)
                    .ok_or_else(|| format!("{name} takes a number, not “{text}”")),
            }
        }
        Family::Exact => match is_exact_number(trimmed) {
            true => Ok(Value::Number(trimmed.trim_start_matches('+').to_string())),
            false => Err(format!("{name} takes a number, not “{text}”")),
        },
        Family::Bool => match trimmed.to_ascii_lowercase().as_str() {
            "true" | "t" | "yes" | "y" | "on" | "1" => Ok(Value::Bool(true)),
            "false" | "f" | "no" | "n" | "off" | "0" => Ok(Value::Bool(false)),
            _ => Err(format!("{name} takes true or false, not “{text}”")),
        },
        Family::Bytes => {
            let hex = trimmed
                .strip_prefix("\\x")
                .or_else(|| trimmed.strip_prefix("0x"))
                .ok_or_else(|| format!("{name} takes bytes written as \\x and their hex"))?;
            let hex: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
            if hex.len() % 2 != 0 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!("“{text}” is not \\x and pairs of hex digits"));
            }
            Ok(Value::Bytes(
                (0..hex.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("checked"))
                    .collect(),
            ))
        }
        Family::Text | Family::None => Ok(Value::Text(text.to_string())),
    }
}

/// A text as a string literal of the dialect.
fn string(text: &str, driver: &Driver) -> String {
    let doubled = text.replace('\'', "''");
    match driver {
        // An `E''` string reads the same whatever
        // `standard_conforming_strings` is.
        Driver::Postgresql if text.contains('\\') => {
            format!("E'{}'", doubled.replace('\\', "\\\\"))
        }
        _ => format!("'{doubled}'"),
    }
}

/// A value as a literal of the dialect: what runs, and what the preview
/// shows.
pub fn literal(value: &Value, driver: &Driver) -> String {
    match value {
        Value::Null => "NULL".into(),
        Value::Bool(true) => "TRUE".into(),
        Value::Bool(false) => "FALSE".into(),
        Value::Int(n) => n.to_string(),
        Value::Float(n) if n.is_finite() => format!("{n:?}"),
        Value::Float(n) => string(&n.to_string(), driver),
        Value::Number(text) if is_exact_number(text) => text.clone(),
        Value::Number(text) | Value::Text(text) | Value::Other(text) => string(text, driver),
        Value::Bytes(bytes) => {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            match driver {
                Driver::Sqlite => format!("X'{hex}'"),
                Driver::Postgresql => format!("'\\x{hex}'::bytea"),
                _ => {
                    let escaped: String = bytes.iter().map(|b| format!("\\x{b:02X}")).collect();
                    format!("'{escaped}'::BLOB")
                }
            }
        }
    }
}

// ---- what is pending ---------------------------------------------------------------

/// A row's state among the changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Kept,
    Changed,
    Inserted,
    Deleted,
}

/// The changes pending on a grid, by each row's place among the grid's rows
/// (the page's own first, the rows added after them) and each result
/// column.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    cells: BTreeMap<(usize, usize), NewValue>,
    deleted: BTreeSet<usize>,
    inserted: BTreeSet<usize>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.deleted.is_empty() && self.inserted.is_empty()
    }

    /// The statements they become: a row changed, added or deleted is one.
    pub fn count(&self) -> usize {
        let mut rows: BTreeSet<usize> = self.cells.keys().map(|(row, _)| *row).collect();
        rows.extend(&self.deleted);
        rows.extend(&self.inserted);
        rows.len()
    }

    pub fn row(&self, row: usize) -> RowState {
        if self.inserted.contains(&row) {
            RowState::Inserted
        } else if self.deleted.contains(&row) {
            RowState::Deleted
        } else if self
            .cells
            .range((row, 0)..=(row, usize::MAX))
            .next()
            .is_some()
        {
            RowState::Changed
        } else {
            RowState::Kept
        }
    }

    /// What a cell shows in place of its value, where it was edited.
    pub fn cell(&self, row: usize, col: usize) -> Option<&NewValue> {
        self.cells.get(&(row, col))
    }

    /// A cell edited. A value equal to the one loaded takes the edit back
    /// (not on an added row, whose every cell set is written).
    pub fn set(&mut self, row: usize, col: usize, value: NewValue, loaded: &Value) {
        if self.deleted.contains(&row) {
            return;
        }
        if value == NewValue::Value(loaded.clone()) && !self.inserted.contains(&row) {
            self.cells.remove(&(row, col));
        } else {
            self.cells.insert((row, col), value);
        }
    }

    /// A row added at `row` (the grid's new last row).
    pub fn insert(&mut self, row: usize) {
        self.inserted.insert(row);
    }

    /// A row deleted. True where it was an added row, which the grid then
    /// removes ([`Changes::removed`] has been applied here already).
    pub fn delete(&mut self, row: usize) -> bool {
        if self.inserted.contains(&row) {
            self.removed(row);
            return true;
        }
        self.cells.retain(|(r, _), _| *r != row);
        self.deleted.insert(row);
        false
    }

    pub fn revert_cell(&mut self, row: usize, col: usize) {
        self.cells.remove(&(row, col));
    }

    /// A row as loaded. True where it was an added row, which the grid then
    /// removes.
    pub fn revert_row(&mut self, row: usize) -> bool {
        if self.inserted.contains(&row) {
            self.removed(row);
            return true;
        }
        self.cells.retain(|(r, _), _| *r != row);
        self.deleted.remove(&row);
        false
    }

    /// The rows added, which the grid removes on a revert of all.
    pub fn inserted(&self) -> impl Iterator<Item = usize> + '_ {
        self.inserted.iter().copied()
    }

    pub fn clear(&mut self) {
        *self = Changes::default();
    }

    /// The grid's row `row` is gone: the rows after it move up one.
    pub fn removed(&mut self, row: usize) {
        let shift = |r: usize| if r > row { r - 1 } else { r };
        self.cells = std::mem::take(&mut self.cells)
            .into_iter()
            .filter(|((r, _), _)| *r != row)
            .map(|((r, c), v)| ((shift(r), c), v))
            .collect();
        self.deleted = self
            .deleted
            .iter()
            .filter(|r| **r != row)
            .map(|r| shift(*r))
            .collect();
        self.inserted = self
            .inserted
            .iter()
            .filter(|r| **r != row)
            .map(|r| shift(*r))
            .collect();
    }

    /// The rows a statement is made for, in the grid's order.
    pub fn rows(&self) -> Vec<usize> {
        let mut rows: BTreeSet<usize> = self.cells.keys().map(|(row, _)| *row).collect();
        rows.extend(&self.deleted);
        rows.extend(&self.inserted);
        rows.into_iter().collect()
    }
}

// ---- the statements ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Update,
    Insert,
    Delete,
}

/// One row's statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    /// The grid's row it is for.
    pub row: usize,
    pub verb: Verb,
    pub sql: String,
    /// It returns the row as the database then holds it: the result
    /// columns in [`Statement::returns`]' order.
    pub returns: Vec<usize>,
}

/// The pending changes as statements, a row each, in the grid's order of
/// rows. `loaded(row)` is a row's values as loaded (an added row's: what it
/// was given, `NULL` elsewhere).
pub fn statements<'a>(
    target: &Target,
    changes: &Changes,
    loaded: impl Fn(usize) -> Option<&'a [Value]>,
) -> Vec<Statement> {
    let driver = &target.driver;
    let returns: Vec<usize> = (0..target.columns.len())
        .filter(|ix| target.columns[*ix].is_some())
        .collect();
    let returning = {
        let names: Vec<String> = returns.iter().map(|ix| quote_column(target, *ix)).collect();
        format!(" RETURNING {}", names.join(", "))
    };
    let set_value = |ix: usize, value: &NewValue| -> String {
        match value {
            NewValue::Value(v) => literal(v, driver),
            NewValue::Default => match driver {
                // SQLite has no DEFAULT in an UPDATE: its expression.
                Driver::Sqlite => match target.columns[ix].as_ref().and_then(|c| c.default.clone())
                {
                    Some(expression) => format!("({expression})"),
                    None => "NULL".into(),
                },
                _ => "DEFAULT".into(),
            },
        }
    };
    let mut out = Vec::new();
    for row in changes.rows() {
        let values = loaded(row).unwrap_or(&[]);
        let key_where = || {
            let parts: Vec<String> = target
                .key
                .iter()
                .map(|ix| {
                    let value = values.get(*ix).cloned().unwrap_or(Value::Null);
                    format!(
                        "{} = {}",
                        quote_column(target, *ix),
                        literal(&value, driver)
                    )
                })
                .collect();
            parts.join(" AND ")
        };
        let edited: Vec<(usize, &NewValue)> = (0..target.columns.len())
            .filter(|ix| target.editable(*ix))
            .filter_map(|ix| changes.cell(row, ix).map(|v| (ix, v)))
            .collect();
        let statement = match changes.row(row) {
            RowState::Kept => continue,
            RowState::Deleted => Statement {
                row,
                verb: Verb::Delete,
                sql: format!("DELETE FROM {} WHERE {}", target.qualified, key_where()),
                returns: Vec::new(),
            },
            RowState::Changed => {
                let sets: Vec<String> = edited
                    .iter()
                    .map(|(ix, v)| format!("{} = {}", quote_column(target, *ix), set_value(*ix, v)))
                    .collect();
                if sets.is_empty() {
                    continue;
                }
                Statement {
                    row,
                    verb: Verb::Update,
                    sql: format!(
                        "UPDATE {} SET {} WHERE {}{returning}",
                        target.qualified,
                        sets.join(", "),
                        key_where()
                    ),
                    returns: returns.clone(),
                }
            }
            RowState::Inserted => {
                // A column left out takes its default; one set to DEFAULT
                // is left out too.
                let given: Vec<&(usize, &NewValue)> = edited
                    .iter()
                    .filter(|(_, v)| !matches!(v, NewValue::Default))
                    .collect();
                let sql = if given.is_empty() {
                    format!("INSERT INTO {} DEFAULT VALUES{returning}", target.qualified)
                } else {
                    let names: Vec<String> = given
                        .iter()
                        .map(|(ix, _)| quote_column(target, *ix))
                        .collect();
                    let values: Vec<String> =
                        given.iter().map(|(ix, v)| set_value(*ix, v)).collect();
                    format!(
                        "INSERT INTO {} ({}) VALUES ({}){returning}",
                        target.qualified,
                        names.join(", "),
                        values.join(", ")
                    )
                };
                Statement {
                    row,
                    verb: Verb::Insert,
                    sql,
                    returns: returns.clone(),
                }
            }
        };
        out.push(statement);
    }
    out
}

fn quote_column(target: &Target, ix: usize) -> String {
    match &target.columns[ix] {
        Some(column) if column.generated && column.name == "rowid" => "rowid".into(),
        Some(column) => catalog::quote(&column.name),
        None => "NULL".into(),
    }
}

/// The preview's text: each statement on its own line, ending in `;`.
pub fn preview(statements: &[Statement]) -> String {
    let lines: Vec<String> = statements.iter().map(|s| format!("{};", s.sql)).collect();
    lines.join("\n")
}

// ---- submitting ----------------------------------------------------------------------

/// How a submit ended well.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    /// Per statement, the row the database now holds where it returned one.
    pub rows: Vec<Option<Vec<Value>>>,
    /// The transaction was committed (auto mode); otherwise it is left open.
    pub committed: bool,
}

/// How a submit failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    /// The statement that failed, by its place; none: the transaction
    /// itself (its begin or commit).
    pub statement: Option<usize>,
    pub error: Error,
    /// The statements before the failed one that stay applied in the open
    /// transaction (DuckDB in manual mode, which has no savepoint); 0
    /// everywhere else.
    pub kept: usize,
}

const SAVEPOINT: &str = "weep_submit";

/// The rows a statement changed, by its outcome.
fn changed(outcome: &Outcome) -> u64 {
    match outcome {
        Outcome::Rows(rows) => rows.rows.len() as u64 + u64::from(rows.more),
        Outcome::Changed(n) => *n,
        Outcome::Done => 0,
    }
}

/// Runs the statements in one transaction (see the module's words), each
/// checked to have changed exactly one row.
pub fn submit(
    session: &mut Session,
    driver: &Driver,
    statements: &[String],
) -> Result<Applied, Failed> {
    let fail = |statement: Option<usize>, error: Error| Failed {
        statement,
        error,
        kept: 0,
    };
    if session.transaction() == TransactionState::Failed {
        return Err(fail(
            None,
            Error::new("the transaction has failed: roll it back first"),
        ));
    }
    let own = session.transaction() == TransactionState::Idle;
    // DuckDB has no savepoint.
    let savepoint = !own && *driver != Driver::Duckdb;
    if own {
        session.run("BEGIN", 1).map_err(|e| fail(None, e))?;
    } else if savepoint {
        session
            .run(&format!("SAVEPOINT {SAVEPOINT}"), 1)
            .map_err(|e| fail(None, e))?;
    }
    let mut rows = Vec::with_capacity(statements.len());
    let mut failure = None;
    for (ix, sql) in statements.iter().enumerate() {
        match session.run(sql, 16) {
            Ok(outcome) if changed(&outcome) == 1 => rows.push(match outcome {
                Outcome::Rows(mut result) => result.rows.pop(),
                _ => None,
            }),
            Ok(outcome) => {
                let n = changed(&outcome);
                let words = match n {
                    0 => "changed no row: it was changed or deleted since it was read".to_string(),
                    n => format!("would change {n} rows, not one"),
                };
                failure = Some(fail(
                    Some(ix),
                    Error::new(format!("statement {} {words}", ix + 1)),
                ));
                break;
            }
            Err(e) => {
                failure = Some(fail(Some(ix), e));
                break;
            }
        }
    }
    if let Some(mut failure) = failure {
        if own {
            let _ = session.rollback();
        } else if savepoint {
            let _ = session.run(&format!("ROLLBACK TO SAVEPOINT {SAVEPOINT}"), 1);
            let _ = session.run(&format!("RELEASE SAVEPOINT {SAVEPOINT}"), 1);
        } else if session.transaction() == TransactionState::Open {
            failure.kept = failure.statement.unwrap_or(0);
        }
        return Err(failure);
    }
    if savepoint {
        let _ = session.run(&format!("RELEASE SAVEPOINT {SAVEPOINT}"), 1);
    }
    let committed = own && session.transactions() == Transactions::Auto;
    if committed {
        match session.commit() {
            Ok(Ended::Committed) => {}
            Ok(_) => {
                let words = "the transaction had failed and was rolled back";
                return Err(fail(None, Error::new(words)));
            }
            Err(e) => return Err(fail(None, e)),
        }
    }
    Ok(Applied { rows, committed })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(type_name: &str) -> Writable {
        Writable {
            name: "c".into(),
            type_name: type_name.into(),
            ..Writable::default()
        }
    }

    #[test]
    fn a_type_name_has_a_family() {
        let pg = Driver::Postgresql;
        assert_eq!(family("integer", &pg), Family::Integer);
        assert_eq!(family("numeric(10,2)", &pg), Family::Exact);
        assert_eq!(family("double precision", &pg), Family::Float);
        assert_eq!(family("timestamp with time zone", &pg), Family::Text);
        assert_eq!(family("integer[]", &pg), Family::Text);
        assert_eq!(family("bytea", &pg), Family::Bytes);
        assert_eq!(family("HUGEINT", &Driver::Duckdb), Family::Exact);
        // SQLite's affinity rules.
        let lite = Driver::Sqlite;
        assert_eq!(family("BIGINT", &lite), Family::Integer);
        assert_eq!(family("varchar(80)", &lite), Family::Text);
        assert_eq!(family("FLOATING POINT", &lite), Family::Integer);
        assert_eq!(family("", &lite), Family::None);
        assert_eq!(family("decimal(10,2)", &lite), Family::Exact);
    }

    #[test]
    fn typed_text_is_checked_by_its_type() {
        let pg = Driver::Postgresql;
        let null = Value::Null;
        assert_eq!(
            parse(" 42 ", &column("int4"), &null, &pg),
            Ok(Value::Int(42))
        );
        assert_eq!(
            parse("99999999999999999999", &column("numeric"), &null, &pg),
            Ok(Value::Number("99999999999999999999".into()))
        );
        assert!(parse("4.2", &column("integer"), &null, &pg)
            .unwrap_err()
            .contains("whole number"));
        assert_eq!(
            parse("1e3", &column("float8"), &null, &pg),
            Ok(Value::Float(1000.))
        );
        assert_eq!(
            parse("NaN", &column("float8"), &null, &pg),
            Ok(Value::Other("NaN".into()))
        );
        assert!(parse("abc", &column("numeric"), &null, &pg).is_err());
        assert_eq!(
            parse("yes", &column("boolean"), &null, &pg),
            Ok(Value::Bool(true))
        );
        assert!(parse("maybe", &column("boolean"), &null, &pg).is_err());
        assert_eq!(
            parse("\\x00ff", &column("bytea"), &null, &pg),
            Ok(Value::Bytes(vec![0, 255]))
        );
        assert!(parse("\\x0", &column("bytea"), &null, &pg).is_err());
        assert_eq!(
            parse("2026-12-06", &column("date"), &null, &pg),
            Ok(Value::Text("2026-12-06".into()))
        );
        // Text is kept as typed, spaces and all.
        assert_eq!(
            parse(" a ", &column("text"), &null, &pg),
            Ok(Value::Text(" a ".into()))
        );
        // SQLite's column of no type: a number stays one.
        let lite = Driver::Sqlite;
        assert_eq!(
            parse("7", &column(""), &Value::Int(1), &lite),
            Ok(Value::Int(7))
        );
        assert_eq!(
            parse("7", &column(""), &Value::Text("x".into()), &lite),
            Ok(Value::Text("7".into()))
        );
        assert_eq!(
            parse("2.5", &column("decimal"), &null, &lite),
            Ok(Value::Float(2.5))
        );
        assert!(parse("abc", &column("decimal(10,2)"), &Value::Float(7.), &lite).is_err());
    }

    #[test]
    fn literals_are_the_dialect_s() {
        let pg = Driver::Postgresql;
        let lite = Driver::Sqlite;
        let duck = Driver::Duckdb;
        assert_eq!(literal(&Value::Text("it's".into()), &lite), "'it''s'");
        assert_eq!(literal(&Value::Text("a\\b".into()), &lite), "'a\\b'");
        assert_eq!(literal(&Value::Text("a\\b'".into()), &pg), "E'a\\\\b'''");
        assert_eq!(literal(&Value::Float(1.0), &pg), "1.0");
        assert_eq!(literal(&Value::Number("12.50".into()), &pg), "12.50");
        assert_eq!(literal(&Value::Number("1; drop".into()), &pg), "'1; drop'");
        assert_eq!(literal(&Value::Bool(false), &duck), "FALSE");
        assert_eq!(literal(&Value::Bytes(vec![0, 171]), &lite), "X'00ab'");
        assert_eq!(
            literal(&Value::Bytes(vec![0, 171]), &pg),
            "'\\x00ab'::bytea"
        );
        assert_eq!(
            literal(&Value::Bytes(vec![0, 171]), &duck),
            "'\\x00\\xAB'::BLOB"
        );
        assert_eq!(literal(&Value::Null, &duck), "NULL");
    }

    #[test]
    fn changes_are_kept_by_row_and_taken_back() {
        let mut changes = Changes::default();
        let old = Value::Text("a".into());
        changes.set(0, 1, NewValue::Value(Value::Text("b".into())), &old);
        assert_eq!(changes.row(0), RowState::Changed);
        // Back to the value loaded: no change.
        changes.set(0, 1, NewValue::Value(old.clone()), &old);
        assert!(changes.is_empty());
        changes.set(0, 1, NewValue::Value(Value::Null), &old);
        changes.set(2, 0, NewValue::Default, &old);
        changes.insert(5);
        changes.insert(6);
        changes.set(6, 0, NewValue::Value(Value::Int(1)), &Value::Null);
        assert_eq!(changes.count(), 4);
        assert_eq!(changes.rows(), [0, 2, 5, 6]);
        // Deleting a row drops its edits; deleting an added row removes it,
        // and the added rows after it move up.
        assert!(!changes.delete(2));
        assert_eq!(changes.row(2), RowState::Deleted);
        assert_eq!(changes.cell(2, 0), None);
        assert!(changes.delete(5));
        assert_eq!(changes.row(5), RowState::Inserted);
        assert_eq!(changes.cell(5, 0), Some(&NewValue::Value(Value::Int(1))));
        assert_eq!(changes.row(6), RowState::Kept);
        assert!(!changes.revert_row(2));
        assert_eq!(changes.row(2), RowState::Kept);
        changes.revert_cell(0, 1);
        assert_eq!(changes.count(), 1);
        assert!(changes.revert_row(5));
        assert!(changes.is_empty());
    }

    fn items() -> Target {
        let writable = |name: &str, type_name: &str| {
            Some(Writable {
                name: name.into(),
                type_name: type_name.into(),
                default: (name == "price").then(|| "0".into()),
                ..Writable::default()
            })
        };
        Target {
            driver: Driver::Sqlite,
            qualified: "\"main\".\"items\"".into(),
            table: "items".into(),
            columns: vec![
                writable("id", "INTEGER"),
                writable("name", "TEXT"),
                writable("price", "REAL"),
                None,
            ],
            key: vec![0],
        }
    }

    #[test]
    fn each_row_is_one_statement_by_its_key() {
        let target = items();
        let rows = [
            vec![
                Value::Int(1),
                Value::Text("pen".into()),
                Value::Float(1.5),
                Value::Int(0),
            ],
            vec![
                Value::Int(2),
                Value::Text("ink".into()),
                Value::Float(7.),
                Value::Int(0),
            ],
            vec![Value::Null, Value::Null, Value::Null, Value::Null],
        ];
        let mut changes = Changes::default();
        changes.set(
            0,
            1,
            NewValue::Value(Value::Text("it's".into())),
            &rows[0][1],
        );
        changes.set(0, 2, NewValue::Default, &rows[0][2]);
        changes.delete(1);
        changes.insert(2);
        let statements = statements(&target, &changes, |row| rows.get(row).map(Vec::as_slice));
        let texts: Vec<&str> = statements.iter().map(|s| s.sql.as_str()).collect();
        assert_eq!(
            texts,
            [
                "UPDATE \"main\".\"items\" SET \"name\" = 'it''s', \"price\" = (0) WHERE \"id\" = 1 \
                 RETURNING \"id\", \"name\", \"price\"",
                "DELETE FROM \"main\".\"items\" WHERE \"id\" = 2",
                "INSERT INTO \"main\".\"items\" DEFAULT VALUES RETURNING \"id\", \"name\", \"price\"",
            ]
        );
        assert_eq!(statements[0].returns, [0, 1, 2]);
        assert_eq!(
            preview(&statements[1..2]),
            "DELETE FROM \"main\".\"items\" WHERE \"id\" = 2;"
        );
    }

    #[test]
    fn rows_must_be_told_apart() {
        let target = items();
        let row = |id: Value| vec![id, Value::Null, Value::Null, Value::Null];
        assert!(check_rows(&target, &[row(Value::Int(1)), row(Value::Int(2))]).is_ok());
        assert!(
            check_rows(&target, &[row(Value::Int(1)), row(Value::Int(1))])
                .unwrap_err()
                .contains("twice")
        );
        assert!(check_rows(&target, &[row(Value::Null)])
            .unwrap_err()
            .contains("NULL"));
    }
}
