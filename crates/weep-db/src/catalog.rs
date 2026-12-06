//! What a database holds, as its own catalog says: schemas, their tables and
//! views with columns, keys, foreign keys, indexes, checks and triggers,
//! routines and sequences. The same shape for every driver; each fills it
//! from its own catalog (`introspect` in `sqlite`, `duck` and `pg`).
//!
//! A schema is either loaded or only named. Which are loaded is the
//! connection's `schemas` (the per-user file); with none chosen it is every
//! schema of a file database that is not the system's, and for PostgreSQL the
//! ones on the search path (DataGrip selects only `public` there, seen live).
//!
//! The catalog is kept on disk between runs ([`crate::cache`]), so it is
//! plain data with serde on it.

use serde::{Deserialize, Serialize};

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    #[serde(default)]
    pub schemas: Vec<Schema>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    /// The database above the schema where there are both levels: DuckDB's
    /// catalog, PostgreSQL's database. SQLite has one level (`main`, `temp`,
    /// an attached file's name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    pub name: String,
    /// The database's own: `pg_catalog`, `information_schema`, DuckDB's
    /// `system` database.
    #[serde(default, skip_serializing_if = "is_false")]
    pub system: bool,
    /// Where an unqualified name is looked up first.
    #[serde(default, skip_serializing_if = "is_false")]
    pub current: bool,
    /// Its objects were read; otherwise only its name is known.
    #[serde(default, skip_serializing_if = "is_false")]
    pub loaded: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<Table>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routines: Vec<Routine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequences: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TableKind {
    #[default]
    Table,
    View,
    MaterializedView,
    /// SQLite's virtual table.
    Virtual,
    /// PostgreSQL's foreign table.
    Foreign,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    pub name: String,
    #[serde(default)]
    pub kind: TableKind,
    /// The database's own inside a user's schema: SQLite's `sqlite_sequence`,
    /// a virtual table's shadow tables.
    #[serde(default, skip_serializing_if = "is_false")]
    pub system: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<Column>,
    /// The primary key first, then the unique constraints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Key>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub foreign_keys: Vec<ForeignKey>,
    /// The indexes that are no constraint's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indexes: Vec<Index>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<Check>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<Trigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// The statement that made it where the database keeps one (SQLite,
    /// DuckDB), a view's query where it keeps that (PostgreSQL).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The name a row's own id answers to where a table has one that stays:
    /// SQLite's `rowid`, or the alias no column of the table hides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    pub name: String,
    /// As the database spells it; empty where a column has none (SQLite).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub type_name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub not_null: bool,
    /// The default's expression, as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Computed by the database: not something an insert or update sets.
    #[serde(default, skip_serializing_if = "is_false")]
    pub generated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Key {
    /// The constraint's name where it has one a statement can use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub primary: bool,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKey {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub columns: Vec<String>,
    /// The referenced table's schema where the database says it is another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub table: String,
    /// The referenced columns; none means the table's primary key (SQLite
    /// lets a reference leave them out).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<String>,
    /// `CASCADE`, `SET NULL`, ...; nothing for the default, `NO ACTION`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_update: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_delete: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unique: bool,
    /// Column names; an expression as the database prints it, or
    /// [`EXPRESSION`] where it prints none (SQLite; the source has it).
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// An index's part that is no column, where the database gives no text.
pub const EXPRESSION: &str = "<expression>";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub expression: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trigger {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoutineKind {
    #[default]
    Function,
    Procedure,
    Aggregate,
    /// DuckDB's macro; a table macro is one whose `returns` is `TABLE`.
    Macro,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub name: String,
    #[serde(default)]
    pub kind: RoutineKind,
    /// The arguments as the database prints them, without the brackets. Two
    /// routines of one name differ by these.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arguments: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returns: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl Schema {
    /// What the connection's `schemas` knows it by: `database:schema`, or
    /// the schema alone where there is no database above it.
    pub fn key(&self) -> String {
        match &self.database {
            Some(database) => format!("{database}:{}", self.name),
            None => self.name.clone(),
        }
    }

    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|table| table.name == name)
    }
}

impl Table {
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|column| column.name == name)
    }

    pub fn primary_key(&self) -> Option<&Key> {
        self.keys.iter().find(|key| key.primary)
    }
}

impl Catalog {
    pub fn schema(&self, key: &str) -> Option<&Schema> {
        self.schemas.iter().find(|schema| schema.key() == key)
    }

    /// This catalog after a later read of some of its schemas: the list of
    /// schemas is the later one's, and so is every schema that one loaded; a
    /// schema it only names keeps what was known of it. So one schema is
    /// refreshed by reading it alone, and a dropped one goes either way.
    pub fn refreshed(&self, later: Catalog) -> Catalog {
        let schemas = later
            .schemas
            .into_iter()
            .map(|schema| {
                if schema.loaded {
                    return schema;
                }
                match self.schema(&schema.key()) {
                    Some(known) if known.loaded => Schema {
                        system: schema.system,
                        current: schema.current,
                        ..known.clone()
                    },
                    _ => schema,
                }
            })
            .collect();
        Catalog { schemas }
    }
}

/// Whether a schema is to be loaded: one of those chosen, or, with none
/// chosen, the driver's default for it.
pub fn chosen(keys: &[String], schema: &Schema, default: bool) -> bool {
    if keys.is_empty() {
        default
    } else {
        keys.contains(&schema.key())
    }
}

/// A name as an identifier in a statement, for the three databases alike.
pub fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// One row of a catalog query, every value as text.
pub(crate) type Row = Vec<Option<String>>;

pub(crate) fn text(row: &Row, index: usize) -> Option<String> {
    row.get(index).cloned().flatten()
}

/// The text, an empty one for null.
pub(crate) fn name(row: &Row, index: usize) -> String {
    text(row, index).unwrap_or_default()
}

/// A flag as the three databases write one: `1`, `t`, `true`.
pub(crate) fn flag(row: &Row, index: usize) -> bool {
    matches!(
        row.get(index).and_then(|value| value.as_deref()),
        Some("1" | "t" | "true")
    )
}

/// A result's rows as catalog rows.
pub(crate) fn rows(outcome: crate::value::Outcome) -> Vec<Row> {
    let crate::value::Outcome::Rows(result) = outcome else {
        return Vec::new();
    };
    result
        .rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|value| (!value.is_null()).then(|| value.to_string()))
                .collect()
        })
        .collect()
}

/// A referential action as a catalog keeps it, `NO ACTION` being nothing.
pub(crate) fn action(text: Option<String>) -> Option<String> {
    text.map(|text| text.to_ascii_uppercase())
        .filter(|text| !text.is_empty() && text != "NO ACTION")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(database: Option<&str>, name: &str, tables: &[&str], loaded: bool) -> Schema {
        Schema {
            database: database.map(str::to_string),
            name: name.to_string(),
            loaded,
            tables: tables
                .iter()
                .map(|name| Table {
                    name: name.to_string(),
                    ..Table::default()
                })
                .collect(),
            ..Schema::default()
        }
    }

    #[test]
    fn a_schema_is_known_by_its_database_too() {
        assert_eq!(schema(None, "main", &[], true).key(), "main");
        assert_eq!(
            schema(Some("shop"), "public", &[], true).key(),
            "shop:public"
        );
    }

    #[test]
    fn chosen_schemas_win_over_the_default() {
        let public = schema(Some("shop"), "public", &[], false);
        let audit = schema(Some("shop"), "audit", &[], false);
        assert!(chosen(&[], &public, true));
        assert!(!chosen(&[], &audit, false));
        let keys = ["shop:audit".to_string()];
        assert!(!chosen(&keys, &public, true));
        assert!(chosen(&keys, &audit, false));
    }

    #[test]
    fn a_later_read_replaces_what_it_loaded_and_keeps_the_rest() {
        let known = Catalog {
            schemas: vec![
                schema(None, "main", &["a", "b"], true),
                schema(None, "other", &["x"], true),
                schema(None, "gone", &["y"], true),
            ],
        };
        // `other` alone was read again; `gone` was detached meanwhile and
        // `new` attached.
        let later = Catalog {
            schemas: vec![
                schema(None, "main", &[], false),
                schema(None, "other", &["x", "z"], true),
                schema(None, "new", &[], false),
            ],
        };
        let now = known.refreshed(later);
        let names: Vec<(String, usize, bool)> = now
            .schemas
            .iter()
            .map(|schema| (schema.key(), schema.tables.len(), schema.loaded))
            .collect();
        assert_eq!(
            names,
            [
                ("main".to_string(), 2, true),
                ("other".to_string(), 2, true),
                ("new".to_string(), 0, false),
            ]
        );
    }

    #[test]
    fn a_catalog_is_written_without_what_says_nothing() {
        let catalog = Catalog {
            schemas: vec![Schema {
                tables: vec![Table {
                    name: "t".to_string(),
                    columns: vec![Column {
                        name: "id".to_string(),
                        type_name: "integer".to_string(),
                        not_null: true,
                        ..Column::default()
                    }],
                    keys: vec![Key {
                        primary: true,
                        columns: vec!["id".to_string()],
                        ..Key::default()
                    }],
                    ..Table::default()
                }],
                ..schema(None, "main", &[], true)
            }],
        };
        let text = serde_json::to_string(&catalog).unwrap();
        assert_eq!(
            text,
            r#"{"schemas":[{"name":"main","loaded":true,"tables":[{"name":"t","kind":"table","columns":[{"name":"id","typeName":"integer","notNull":true}],"keys":[{"primary":true,"columns":["id"]}]}]}]}"#
        );
        assert_eq!(serde_json::from_str::<Catalog>(&text).unwrap(), catalog);
    }

    #[test]
    fn names_are_quoted_and_actions_read() {
        assert_eq!(quote("order"), "\"order\"");
        assert_eq!(quote("a\"b"), "\"a\"\"b\"");
        assert_eq!(
            action(Some("cascade".to_string())).as_deref(),
            Some("CASCADE")
        );
        assert_eq!(action(Some("NO ACTION".to_string())), None);
        assert_eq!(action(None), None);
    }
}
