//! What a statement gives back, the same for every driver: values, the
//! result's columns with the table each came from, and an error with the
//! database's own code.

use std::fmt;

/// One value of a result. Numbers a 64-bit type cannot hold exactly, and
/// everything a database has a text form of its own for (dates, intervals,
/// JSON, nested values), come as that text.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// An exact number as text: a decimal, an integer wider than 64 bits.
    Number(String),
    Text(String),
    Bytes(Vec<u8>),
    /// Any other type, in the database's text form.
    Other(String),
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

/// The value as a cell shows it; `Null` is empty (a grid draws its own mark).
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => Ok(()),
            Value::Bool(value) => write!(f, "{value}"),
            Value::Int(value) => write!(f, "{value}"),
            // `1.0`, not `1`: a float stays one to the eye.
            Value::Float(value) => write!(f, "{value:?}"),
            Value::Number(text) | Value::Text(text) | Value::Other(text) => f.write_str(text),
            Value::Bytes(bytes) => {
                f.write_str("\\x")?;
                bytes.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
            }
        }
    }
}

/// The table column a result column is, where the database says so. Editing
/// a result needs it for every column and a key among them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    /// SQLite's database name (`main`), PostgreSQL's schema.
    pub schema: Option<String>,
    pub table: String,
    pub column: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The type's name as the database spells it; empty where it has none
    /// (an expression in SQLite).
    pub type_name: String,
    pub origin: Option<Origin>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
    /// The statement had more rows than were asked for.
    pub more: bool,
}

/// What one statement did.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Rows(ResultSet),
    /// Rows inserted, updated or deleted.
    Changed(u64),
    /// Anything else that worked.
    Done,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ErrorKind {
    /// The server refused the user or the password: forget it and ask again.
    Auth,
    /// The statement was stopped on request.
    Cancelled,
    #[default]
    Other,
}

/// A driver's error in the database's own words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    /// PostgreSQL's SQLSTATE, SQLite's result code name.
    pub code: Option<String>,
    /// Where in the statement, as a 0-based char offset, when the database
    /// says.
    pub position: Option<usize>,
    pub kind: ErrorKind,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Error {
        Error {
            message: message.into(),
            ..Error::default()
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.code {
            Some(code) => write!(f, "[{code}] {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for Error {}

/// A message the server sends beside a statement's result: PostgreSQL's
/// `NOTICE` and `WARNING` (`RAISE NOTICE` among them).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    /// The server's word for it (`NOTICE`, `WARNING`, `INFO`, `DEBUG`).
    pub severity: String,
    pub message: String,
    /// PostgreSQL's SQLSTATE.
    pub code: Option<String>,
    pub detail: Option<String>,
    pub hint: Option<String>,
}

/// The statement's first word in lower case, past white space and comments.
pub fn first_word(sql: &str) -> String {
    let mut rest = sql;
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("--") {
            rest = after.split_once('\n').map_or("", |(_, after)| after);
        } else if let Some(after) = rest.strip_prefix("/*") {
            rest = after.split_once("*/").map_or("", |(_, after)| after);
        } else {
            break;
        }
    }
    rest.chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Whether the statement is one whose row count is "rows changed".
pub fn changes_rows(sql: &str) -> bool {
    matches!(
        first_word(sql).as_str(),
        "insert" | "update" | "delete" | "replace" | "merge"
    )
}

/// Whether the statement only reads, by its first word: one a driver may
/// stop early once it has the rows asked for. A `WITH` may hide a write, so
/// it is not among them.
pub fn only_reads(sql: &str) -> bool {
    matches!(
        first_word(sql).as_str(),
        "select" | "table" | "values" | "show" | "explain" | "describe" | "pragma"
    )
}

/// A day count from 1970-01-01 as `YYYY-MM-DD` (the proleptic Gregorian
/// calendar; a year before 1 as PostgreSQL and DuckDB write it, with ` BC`).
pub fn date(days: i64) -> String {
    // Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    if year > 0 {
        format!("{year:04}-{month:02}-{day:02}")
    } else {
        format!("{:04}-{month:02}-{day:02} BC", 1 - year)
    }
}

/// Nanoseconds since midnight as `HH:MM:SS`, with the fraction only as far
/// as it is not zero.
pub fn time(nanos: i64) -> String {
    let seconds = nanos.div_euclid(1_000_000_000);
    let fraction = nanos.rem_euclid(1_000_000_000);
    let mut text = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    if fraction != 0 {
        let digits = format!("{fraction:09}");
        text.push('.');
        text.push_str(digits.trim_end_matches('0'));
    }
    text
}

/// A count of `per_second` units since 1970-01-01 00:00 as `date time`.
pub fn timestamp(count: i64, per_second: i64) -> String {
    let per_day = 86_400 * per_second;
    let days = count.div_euclid(per_day);
    let in_day = count.rem_euclid(per_day);
    format!(
        "{} {}",
        date(days),
        time(in_day * (1_000_000_000 / per_second))
    )
}

/// An interval as DuckDB and PostgreSQL write one: `1 year 2 mons 3 days
/// 04:05:06`.
pub fn interval(months: i32, days: i32, nanos: i64) -> String {
    let mut parts = Vec::new();
    let plural = |n: i32, unit: &str| format!("{n} {unit}{}", if n.abs() == 1 { "" } else { "s" });
    let (years, months) = (months / 12, months % 12);
    if years != 0 {
        parts.push(plural(years, "year"));
    }
    if months != 0 {
        parts.push(plural(months, "mon"));
    }
    if days != 0 {
        parts.push(plural(days, "day"));
    }
    if nanos != 0 || parts.is_empty() {
        let sign = if nanos < 0 { "-" } else { "" };
        parts.push(format!("{sign}{}", time(nanos.abs())));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_reads_as_a_cell_shows_it() {
        assert_eq!(Value::Null.to_string(), "");
        assert_eq!(Value::Bool(true).to_string(), "true");
        assert_eq!(Value::Int(-7).to_string(), "-7");
        assert_eq!(Value::Float(1.0).to_string(), "1.0");
        assert_eq!(Value::Float(0.1).to_string(), "0.1");
        assert_eq!(Value::Number("12.50".to_string()).to_string(), "12.50");
        assert_eq!(Value::Bytes(vec![0, 255, 16]).to_string(), "\\x00ff10");
    }

    #[test]
    fn an_error_leads_with_its_code() {
        let mut error = Error::new("relation \"t\" does not exist");
        assert_eq!(error.to_string(), "relation \"t\" does not exist");
        error.code = Some("42P01".to_string());
        assert_eq!(error.to_string(), "[42P01] relation \"t\" does not exist");
    }

    #[test]
    fn the_first_word_is_found_past_comments() {
        assert_eq!(first_word("  SELECT 1"), "select");
        assert_eq!(
            first_word("-- note\n/* more\n */ Update t set a = 1"),
            "update"
        );
        assert_eq!(first_word("-- only a comment"), "");
        assert!(changes_rows("\n insert into t values (1)"));
        assert!(!changes_rows("create table t (a int)"));
        assert!(only_reads("/* page */ select * from t"));
        assert!(!only_reads(
            "with x as (delete from t returning *) select * from x"
        ));
    }

    #[test]
    fn dates_come_out_of_day_counts() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(-1), "1969-12-31");
        assert_eq!(date(19_782), "2024-02-29");
        assert_eq!(date(20_790), "2026-12-03");
        assert_eq!(date(-719_162), "0001-01-01");
        assert_eq!(date(-719_163), "0001-12-31 BC");
    }

    #[test]
    fn times_keep_only_the_fraction_they_have() {
        assert_eq!(time(0), "00:00:00");
        assert_eq!(time(45_296_000_000_000), "12:34:56");
        assert_eq!(time(45_296_120_000_000), "12:34:56.12");
        assert_eq!(time(1), "00:00:00.000000001");
        assert_eq!(
            timestamp(1_796_300_645_500_000, 1_000_000),
            "2026-12-03 12:24:05.5"
        );
        assert_eq!(timestamp(-1, 1), "1969-12-31 23:59:59");
        assert_eq!(timestamp(86_400_000, 1_000), "1970-01-02 00:00:00");
    }

    #[test]
    fn intervals_name_their_parts() {
        assert_eq!(
            interval(14, 3, 14_706_000_000_000),
            "1 year 2 mons 3 days 04:05:06"
        );
        assert_eq!(interval(0, 1, 0), "1 day");
        assert_eq!(interval(0, 0, 0), "00:00:00");
        assert_eq!(interval(0, 0, -1_500_000_000), "-00:00:01.5");
    }
}
