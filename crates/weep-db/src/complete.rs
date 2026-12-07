//! Completion in a `.sql` file from the catalog of the connection it is
//! attached to (the databases pack, step 8): what the caret is in, the
//! tables in scope of its statement with their aliases, and the items for
//! that place, best first.
//!
//! The tree-sitter grammar is one dialect and fails on much valid SQL
//! (`weep-syntax`'s `sql`), so this reads the statement at the caret from
//! [`crate::script`]'s lexer, per dialect, and a few rules about where a
//! table, a column or a keyword goes. It never panics on half-typed text, it
//! only reads the catalog it is handed (a schema only named gives its name
//! alone), and it never connects or queries.
//!
//! The same reading of a statement serves the inspections
//! ([`crate::inspect`]): the scope at a position and what each table
//! reference resolves to, with whether a miss is certain.

use crate::catalog::{Catalog, Column, RoutineKind, Schema, Table, TableKind};
use crate::connections::Driver;
use crate::script::{self, Tok};
use std::ops::Range;

// ---- tokens ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lex {
    Word,
    /// `"name"`, `` `name` ``, `[name]`.
    Quoted,
    /// `'text'`, `E'text'`, `$$text$$`.
    Str,
    Number,
    Comment,
    /// One char: `.`, `,`, `(`, an operator's char, `;`.
    Punct,
}

#[derive(Clone, Debug)]
pub(crate) struct Token {
    pub lex: Lex,
    pub range: Range<usize>,
    /// A word in upper case, a mark's char; empty otherwise.
    pub up: String,
    /// The name a word or a quoted name stands for.
    pub ident: Option<Ident>,
    /// A string, quoted name or block comment has its closing mark.
    pub closed: bool,
}

impl Token {
    pub(crate) fn is(&self, up: &str) -> bool {
        matches!(self.lex, Lex::Word | Lex::Punct) && self.up == up
    }
}

/// A name as a statement writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ident {
    /// Without its quotes; a doubled quote inside is one.
    pub name: String,
    pub quoted: bool,
}

impl Ident {
    /// Whether this name, as written, names `name` of the catalog: PostgreSQL
    /// folds an unquoted name to lower case and compares a quoted one
    /// exactly; SQLite and DuckDB compare names without case either way.
    pub fn names(&self, name: &str, driver: &Driver) -> bool {
        match (driver, self.quoted) {
            (Driver::Postgresql, true) => self.name == name,
            (Driver::Postgresql, false) => self.name.to_lowercase() == name,
            _ => self.name.to_lowercase() == name.to_lowercase(),
        }
    }

    /// The name the database gives what this names (a result column).
    pub fn folded(&self, driver: &Driver) -> String {
        match (driver, self.quoted) {
            (Driver::Postgresql, false) => self.name.to_lowercase(),
            _ => self.name.clone(),
        }
    }
}

/// The text's tokens, comments included.
pub(crate) fn tokens(chars: &[char], driver: &Driver) -> Vec<Token> {
    script::lex(chars, driver)
        .into_iter()
        .filter(|(range, _)| !range.is_empty())
        .map(|(range, tok)| {
            let text = &chars[range.clone()];
            let n = text.len();
            let (first, last) = (text[0], text[n - 1]);
            let word: String = text.iter().collect();
            let token = |lex, up: String, ident, closed| Token {
                lex,
                range: range.clone(),
                up,
                ident,
                closed,
            };
            match tok {
                Tok::Word => token(
                    Lex::Word,
                    word.to_uppercase(),
                    Some(Ident {
                        name: word,
                        quoted: false,
                    }),
                    true,
                ),
                Tok::Semicolon => token(Lex::Punct, ";".into(), None, true),
                Tok::Comment => {
                    let closed = first == '/' && n >= 4 && text.ends_with(&['*', '/']);
                    token(Lex::Comment, String::new(), None, closed)
                }
                Tok::Other => match first {
                    '\'' => token(Lex::Str, String::new(), None, n >= 2 && last == '\''),
                    'E' | 'e' => token(Lex::Str, String::new(), None, n >= 3 && last == '\''),
                    '"' | '`' | '[' => {
                        let close = if first == '[' { ']' } else { first };
                        let closed = n >= 2 && last == close;
                        let inner: String =
                            text[1..if closed { n - 1 } else { n }].iter().collect();
                        let name = if first == '[' {
                            inner
                        } else {
                            let one = first.to_string();
                            inner.replace(&format!("{first}{first}"), &one)
                        };
                        token(
                            Lex::Quoted,
                            String::new(),
                            Some(Ident { name, quoted: true }),
                            closed,
                        )
                    }
                    '$' if n > 1 => {
                        let tag_end = text[1..]
                            .iter()
                            .position(|c| *c == '$')
                            .map_or(n, |p| p + 2);
                        let closed = n >= 2 * tag_end && text[n - tag_end..] == text[..tag_end];
                        token(Lex::Str, String::new(), None, closed)
                    }
                    // A number goes on with the next digit typed.
                    c if c.is_ascii_digit() => token(Lex::Number, String::new(), None, false),
                    _ => token(Lex::Punct, first.to_string(), None, true),
                },
            }
        })
        .collect()
}

// ---- words ----------------------------------------------------------------------

/// Words that are never a name unquoted (in at least one of the three
/// dialects), so they are no alias and a name spelled so is quoted.
const RESERVED: &[&str] = &[
    "ALL",
    "ALTER",
    "AND",
    "ANY",
    "AS",
    "ASC",
    "BETWEEN",
    "BY",
    "CASE",
    "CAST",
    "CHECK",
    "COLLATE",
    "COLUMN",
    "CONSTRAINT",
    "CREATE",
    "CROSS",
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "CURRENT_USER",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DISTINCT",
    "DO",
    "DROP",
    "ELSE",
    "END",
    "ESCAPE",
    "EXCEPT",
    "EXISTS",
    "FALSE",
    "FETCH",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "GLOB",
    "GRANT",
    "GROUP",
    "HAVING",
    "ILIKE",
    "IN",
    "INDEXED",
    "INNER",
    "INSERT",
    "INTERSECT",
    "INTO",
    "IS",
    "ISNULL",
    "JOIN",
    "LATERAL",
    "LEFT",
    "LIKE",
    "LIMIT",
    "NATURAL",
    "NOT",
    "NOTNULL",
    "NULL",
    "OFFSET",
    "ON",
    "ONLY",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PRIMARY",
    "QUALIFY",
    "REFERENCES",
    "REGEXP",
    "RETURNING",
    "RIGHT",
    "SELECT",
    "SET",
    "SIMILAR",
    "SOME",
    "TABLE",
    "THEN",
    "TO",
    "TRUE",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USER",
    "USING",
    "VALUES",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
];

/// Words that may follow a table's name and are no alias of it.
const AFTER_TABLE: &[&str] = &[
    "ANTI",
    "ASOF",
    "INDEXED",
    "PIVOT",
    "POSITIONAL",
    "SAMPLE",
    "SEMI",
    "TABLESAMPLE",
    "UNPIVOT",
];

pub(crate) fn reserved(up: &str) -> bool {
    RESERVED.contains(&up)
}

/// Words that start a clause, where a backward walk stops.
pub(crate) const CLAUSES: &[&str] = &[
    "SELECT",
    "FROM",
    "JOIN",
    "ON",
    "USING",
    "WHERE",
    "BY",
    "HAVING",
    "SET",
    "INTO",
    "VALUES",
    "UPDATE",
    "RETURNING",
    "LIMIT",
    "OFFSET",
    "WINDOW",
    "QUALIFY",
    "TABLE",
    "DELETE",
    "INSERT",
    "WITH",
    "CREATE",
    "ALTER",
    "DROP",
];

/// Words after which a table's name goes.
const TABLE_INTRO: &[&str] = &[
    "FROM",
    "JOIN",
    "UPDATE",
    "INTO",
    "TABLE",
    "TRUNCATE",
    "REFERENCES",
    "DESCRIBE",
    "SUMMARIZE",
];

pub(crate) const SET_OPERATORS: &[&str] = &["UNION", "INTERSECT", "EXCEPT"];

/// The keywords a statement starts with, per dialect.
fn start_keywords(driver: &Driver) -> Vec<&'static str> {
    let mut words = vec![
        "SELECT",
        "INSERT INTO",
        "UPDATE",
        "DELETE FROM",
        "WITH",
        "CREATE TABLE",
        "CREATE VIEW",
        "CREATE INDEX",
        "ALTER TABLE",
        "DROP TABLE",
        "DROP VIEW",
        "EXPLAIN",
        "VALUES",
        "BEGIN",
        "COMMIT",
        "ROLLBACK",
    ];
    words.extend(match driver {
        Driver::Sqlite => &[
            "PRAGMA",
            "REPLACE INTO",
            "ATTACH DATABASE",
            "VACUUM",
            "ANALYZE",
        ][..],
        Driver::Postgresql => &[
            "TRUNCATE",
            "COPY",
            "SHOW",
            "SET",
            "CREATE SCHEMA",
            "CREATE FUNCTION",
            "VACUUM",
            "ANALYZE",
        ][..],
        Driver::Duckdb => &[
            "FROM",
            "DESCRIBE",
            "SUMMARIZE",
            "SHOW TABLES",
            "COPY",
            "ATTACH",
            "PIVOT",
            "CREATE SCHEMA",
            "CREATE MACRO",
        ][..],
        Driver::Other(_) => &[][..],
    });
    words
}

/// The keywords after a table's name (an alias may go there too).
fn after_table_keywords(driver: &Driver) -> Vec<&'static str> {
    let mut words = vec![
        "AS",
        "WHERE",
        "JOIN",
        "LEFT JOIN",
        "INNER JOIN",
        "CROSS JOIN",
        "RIGHT JOIN",
        "FULL JOIN",
        "NATURAL JOIN",
        "ON",
        "USING",
        "GROUP BY",
        "ORDER BY",
        "HAVING",
        "LIMIT",
        "OFFSET",
        "UNION",
        "UNION ALL",
        "EXCEPT",
        "INTERSECT",
        "SET",
        "VALUES",
        "SELECT",
        "DEFAULT VALUES",
        "WINDOW",
        "RETURNING",
    ];
    words.extend(match driver {
        Driver::Duckdb => &["QUALIFY", "ASOF JOIN", "POSITIONAL JOIN", "USING SAMPLE"][..],
        Driver::Postgresql => &["FOR UPDATE", "TABLESAMPLE", "ON CONFLICT"][..],
        Driver::Sqlite => &["ON CONFLICT", "INDEXED BY", "NOT INDEXED"][..],
        Driver::Other(_) => &[][..],
    });
    words
}

/// The keywords after an expression, the clause's own first.
fn after_expression_keywords(driver: &Driver, clause: &str) -> Vec<&'static str> {
    let mut words = vec![
        "AS",
        "FROM",
        "AND",
        "OR",
        "NOT",
        "IS NULL",
        "IS NOT NULL",
        "IN",
        "LIKE",
        "BETWEEN",
        "WHERE",
        "GROUP BY",
        "ORDER BY",
        "HAVING",
        "LIMIT",
        "ASC",
        "DESC",
        "NULLS FIRST",
        "NULLS LAST",
        "UNION",
        "UNION ALL",
        "COLLATE",
        "OVER",
        "FILTER",
        "WHEN",
        "THEN",
        "ELSE",
        "END",
        "ESCAPE",
    ];
    words.extend(match driver {
        Driver::Sqlite => &["GLOB", "IS NOT"][..],
        Driver::Postgresql => &["ILIKE", "SIMILAR TO", "IS DISTINCT FROM"][..],
        Driver::Duckdb => &["ILIKE", "GLOB", "QUALIFY", "IS DISTINCT FROM"][..],
        Driver::Other(_) => &[][..],
    });
    let first: &[&str] = match clause {
        "SELECT" | "RETURNING" => &["AS", "FROM"],
        "WHERE" | "ON" | "HAVING" | "QUALIFY" => &["AND", "OR"],
        "BY" => &["ASC", "DESC"],
        _ => &[],
    };
    let mut ordered: Vec<&str> = first.to_vec();
    ordered.extend(words.into_iter().filter(|w| !first.contains(w)));
    ordered
}

/// The keywords where an expression goes.
fn expression_keywords(driver: &Driver) -> Vec<&'static str> {
    let mut words = vec![
        "CASE", "NOT", "EXISTS", "NULL", "TRUE", "FALSE", "CAST", "DISTINCT", "SELECT",
    ];
    if *driver == Driver::Postgresql || *driver == Driver::Duckdb {
        words.push("INTERVAL");
    }
    words
}

/// The database's own functions offered where an expression goes, beside
/// the catalog's routines: the common ones of each dialect.
fn builtin_functions(driver: &Driver) -> Vec<&'static str> {
    let mut words = vec![
        "count", "sum", "avg", "min", "max", "coalesce", "nullif", "lower", "upper", "length",
        "abs", "round", "replace", "trim",
    ];
    words.extend(match driver {
        Driver::Sqlite => &[
            "substr",
            "ifnull",
            "instr",
            "printf",
            "date",
            "datetime",
            "strftime",
            "julianday",
            "json_extract",
            "group_concat",
            "total",
            "typeof",
            "random",
        ][..],
        Driver::Postgresql => &[
            "substring",
            "now",
            "date_trunc",
            "extract",
            "to_char",
            "string_agg",
            "array_agg",
            "jsonb_build_object",
            "generate_series",
            "greatest",
            "least",
            "concat",
        ][..],
        Driver::Duckdb => &[
            "substring",
            "now",
            "date_trunc",
            "strftime",
            "string_agg",
            "list",
            "read_csv",
            "read_parquet",
            "generate_series",
            "greatest",
            "least",
            "concat",
            "regexp_matches",
        ][..],
        Driver::Other(_) => &[][..],
    });
    words
}

/// A name as it is written into a statement: quoted only where it needs it
/// (not a plain word, a reserved word, or in PostgreSQL, upper case).
pub fn identifier(name: &str, driver: &Driver) -> String {
    let mut chars = name.chars();
    let plain = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !(*driver == Driver::Postgresql && name.chars().any(|c| c.is_ascii_uppercase()))
        && !reserved(&name.to_ascii_uppercase());
    if plain {
        name.to_string()
    } else {
        crate::catalog::quote(name)
    }
}

// ---- a statement ----------------------------------------------------------------

/// One statement's tokens (no comments) and their brackets.
pub(crate) struct Stmt<'a> {
    pub ts: Vec<Token>,
    pub driver: &'a Driver,
    /// The innermost `(` holding each token; a bracket itself belongs to
    /// the level outside it.
    parent: Vec<Option<usize>>,
}

/// A table in a statement's `FROM`, `JOIN`, `UPDATE`, `INTO` or `USING`.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    /// Its name as written, schema first; empty for a subquery.
    pub parts: Vec<Ident>,
    pub alias: Option<Ident>,
    /// A subquery's `(`.
    pub derived: Option<usize>,
    /// A table function (`read_csv(...)`, `generate_series(...)`).
    pub function: bool,
    /// Its first token.
    pub at: usize,
    /// Its name's tokens.
    pub name_tokens: Range<usize>,
    /// An `INSERT`'s target, whose columns its query does not see.
    pub into: bool,
}

impl Source {
    /// What the statement calls it: its alias, else its own name.
    pub fn called(&self) -> Option<&Ident> {
        self.alias.as_ref().or(self.parts.last())
    }
}

/// A common table expression of a `WITH`.
#[derive(Clone, Debug)]
pub(crate) struct Cte {
    pub name: Ident,
    /// The columns its `(a, b)` names.
    pub columns: Option<Vec<String>>,
    /// Its body's `(`.
    pub body: Option<usize>,
}

/// What a table reference stands for.
#[derive(Clone, Debug)]
pub(crate) enum Resolved<'c> {
    Table(&'c Schema, &'c Table),
    /// A CTE's or a subquery's columns, and whether they are all known.
    Columns(Vec<String>, bool),
    /// Cannot be told: a table function, no catalog, a schema only named.
    Unknown,
    /// Certainly not there: every schema it could be in was read.
    Missing,
}

/// A source in scope, with what it resolved to.
pub(crate) struct InScope<'c> {
    pub source: Source,
    pub resolved: Resolved<'c>,
    /// Of the caret's own query level, not an outer one.
    pub own: bool,
}

/// A column of something in scope.
pub(crate) struct ScopeColumn<'c> {
    pub name: String,
    pub column: Option<&'c Column>,
}

impl<'c> Resolved<'c> {
    pub fn columns(&self) -> Vec<ScopeColumn<'c>> {
        match self {
            Resolved::Table(_, table) => table
                .columns
                .iter()
                .map(|c| ScopeColumn {
                    name: c.name.clone(),
                    column: Some(c),
                })
                .collect(),
            Resolved::Columns(names, _) => names
                .iter()
                .map(|n| ScopeColumn {
                    name: n.clone(),
                    column: None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// All its columns are known.
    pub fn complete(&self) -> bool {
        match self {
            Resolved::Table(..) => true,
            Resolved::Columns(_, complete) => *complete,
            _ => false,
        }
    }
}

pub(crate) fn is_name(t: &Token) -> bool {
    match t.lex {
        Lex::Quoted => true,
        Lex::Word => !reserved(&t.up),
        _ => false,
    }
}

/// A token that can end an operand: a name, a value, a `)`.
pub(crate) fn ends_operand(t: &Token) -> bool {
    match t.lex {
        Lex::Quoted | Lex::Str | Lex::Number => true,
        Lex::Word => !reserved(&t.up) || matches!(t.up.as_str(), "NULL" | "END" | "TRUE" | "FALSE"),
        Lex::Punct => t.up == ")",
        Lex::Comment => false,
    }
}

impl<'a> Stmt<'a> {
    pub fn new(ts: Vec<Token>, driver: &'a Driver) -> Stmt<'a> {
        let mut parent = Vec::with_capacity(ts.len());
        let mut stack: Vec<usize> = Vec::new();
        for (i, t) in ts.iter().enumerate() {
            if t.is(")") {
                stack.pop();
            }
            parent.push(stack.last().copied());
            if t.is("(") {
                stack.push(i);
            }
        }
        Stmt { ts, driver, parent }
    }

    /// The tokens directly in the group `open` (the statement's top level
    /// for none).
    pub fn level(&self, open: Option<usize>) -> Vec<usize> {
        (0..self.ts.len())
            .filter(|i| self.parent[*i] == open)
            .collect()
    }

    /// The innermost `(` round char `pos`.
    pub fn group_at(&self, pos: usize) -> Option<usize> {
        let last = self.ts.iter().rposition(|t| t.range.start < pos)?;
        if self.ts[last].is("(") {
            Some(last)
        } else {
            self.parent[last]
        }
    }

    pub fn parent_of(&self, i: usize) -> Option<usize> {
        self.parent[i]
    }

    pub(crate) fn ident(&self, i: usize) -> Option<&Ident> {
        self.ts
            .get(i)
            .filter(|t| is_name(t))
            .and_then(|t| t.ident.as_ref())
    }

    /// The part of `lv` (a level's tokens) between set operators that holds
    /// char `pos`, as indices into `lv`.
    pub(crate) fn segment(&self, lv: &[usize], pos: usize) -> Range<usize> {
        let idx = lv
            .iter()
            .position(|i| self.ts[*i].range.start >= pos)
            .unwrap_or(lv.len());
        let is_op = |k: &usize| {
            let t = &self.ts[lv[*k]];
            t.lex == Lex::Word && SET_OPERATORS.contains(&t.up.as_str())
        };
        let start = (0..idx).rev().find(is_op).map_or(0, |k| k + 1);
        let end = (idx..lv.len()).find(is_op).unwrap_or(lv.len());
        start..end
    }

    /// A dotted name starting at `lv[j]`: its parts and the index after it.
    fn dotted(&self, lv: &[usize], mut j: usize) -> (Vec<Ident>, usize) {
        let mut parts = Vec::new();
        while let Some(ident) = lv.get(j).and_then(|i| self.ident(*i)) {
            parts.push(ident.clone());
            j += 1;
            if lv.get(j).is_some_and(|i| self.ts[*i].is(".")) {
                j += 1;
            } else {
                break;
            }
        }
        (parts, j)
    }

    /// An alias at `lv[j]` (`AS x` or `x`), and the index after it.
    fn alias(&self, lv: &[usize], mut j: usize) -> (Option<Ident>, usize) {
        let as_ = lv.get(j).is_some_and(|i| self.ts[*i].is("AS"));
        if as_ {
            j += 1;
        }
        match lv.get(j).map(|i| &self.ts[*i]) {
            Some(t)
                if is_name(t) && !(t.lex == Lex::Word && AFTER_TABLE.contains(&t.up.as_str())) =>
            {
                let ident = t.ident.clone();
                // A column list after the alias: `AS x(a, b)`.
                let mut next = j + 1;
                if lv.get(next).is_some_and(|i| self.ts[*i].is("(")) {
                    next += 2;
                }
                (ident, next)
            }
            _ => (None, j),
        }
    }

    /// The sources of the tokens `lv[seg]`.
    pub(crate) fn sources_in(&self, lv: &[usize], seg: Range<usize>) -> Vec<Source> {
        let mut out = Vec::new();
        let mut j = seg.start;
        let mut delete = false;
        while j < seg.end {
            let t = &self.ts[lv[j]];
            j += 1;
            if t.lex != Lex::Word {
                continue;
            }
            let into = t.up == "INTO";
            let word_before = (j >= 2).then(|| self.ts[lv[j - 2]].up.as_str());
            // `IS DISTINCT FROM x`, `FOR UPDATE OF t`, `DO UPDATE SET`, and
            // PostgreSQL's `SELECT ... INTO new_table` name no table here.
            let other = match t.up.as_str() {
                "FROM" => word_before == Some("DISTINCT"),
                "UPDATE" => matches!(word_before, Some("FOR" | "DO" | "NO")),
                "INTO" => !matches!(
                    word_before,
                    Some("INSERT" | "REPLACE" | "IGNORE" | "ABORT" | "FAIL" | "ROLLBACK" | "MERGE")
                ),
                _ => false,
            };
            if other {
                continue;
            }
            let list = match t.up.as_str() {
                "DELETE" => {
                    delete = true;
                    continue;
                }
                "FROM" => true,
                "USING" if delete => true,
                "JOIN" | "UPDATE" | "INTO" => false,
                _ => continue,
            };
            // `INSERT OR REPLACE INTO`, `UPDATE OR IGNORE t`.
            if t.up == "UPDATE" && lv.get(j).is_some_and(|i| self.ts[*i].is("OR")) {
                j += 2;
            }
            loop {
                while lv
                    .get(j)
                    .is_some_and(|i| self.ts[*i].is("LATERAL") || self.ts[*i].is("ONLY"))
                {
                    j += 1;
                }
                let Some(&first) = lv.get(j) else { break };
                if j >= seg.end {
                    break;
                }
                if self.ts[first].is("(") {
                    // A subquery: `(`, its `)` on this level, an alias.
                    let (alias, next) = self.alias(lv, j + 2);
                    out.push(Source {
                        parts: Vec::new(),
                        alias,
                        derived: Some(first),
                        function: false,
                        at: first,
                        name_tokens: first..first,
                        into,
                    });
                    j = next;
                } else {
                    let (parts, mut next) = self.dotted(lv, j);
                    if parts.is_empty() {
                        break;
                    }
                    let name_tokens = first..lv[next - 1] + 1;
                    let function = !into && lv.get(next).is_some_and(|i| self.ts[*i].is("("));
                    if function {
                        next += 2;
                    }
                    if into && lv.get(next).is_some_and(|i| self.ts[*i].is("(")) {
                        // `INSERT INTO t (a, b)`: the columns.
                        next += 2;
                        out.push(Source {
                            parts,
                            alias: None,
                            derived: None,
                            function,
                            at: first,
                            name_tokens,
                            into,
                        });
                        j = next;
                        break;
                    }
                    let (alias, after) = self.alias(lv, next);
                    out.push(Source {
                        parts,
                        alias,
                        derived: None,
                        function,
                        at: first,
                        name_tokens,
                        into,
                    });
                    j = after;
                }
                if list && lv.get(j).is_some_and(|i| self.ts[*i].is(",")) && j < seg.end {
                    j += 1;
                } else {
                    break;
                }
            }
        }
        out
    }

    /// The CTEs a level's `WITH` defines.
    fn ctes_of(&self, open: Option<usize>) -> Vec<Cte> {
        let lv = self.level(open);
        let mut out = Vec::new();
        if !lv.first().is_some_and(|i| self.ts[*i].is("WITH")) {
            return out;
        }
        let mut j = 1;
        if lv.get(j).is_some_and(|i| self.ts[*i].is("RECURSIVE")) {
            j += 1;
        }
        while let Some(name) = lv.get(j).and_then(|i| self.ident(*i)).cloned() {
            j += 1;
            let mut columns = None;
            if let Some(&open) = lv.get(j).filter(|i| self.ts[**i].is("(")) {
                let names = self
                    .level(Some(open))
                    .into_iter()
                    .filter_map(|i| self.ident(i).map(|id| id.folded(self.driver)))
                    .collect();
                columns = Some(names);
                j += 2;
            }
            if !lv.get(j).is_some_and(|i| self.ts[*i].is("AS")) {
                out.push(Cte {
                    name,
                    columns,
                    body: None,
                });
                break;
            }
            j += 1;
            while lv
                .get(j)
                .is_some_and(|i| self.ts[*i].is("NOT") || self.ts[*i].is("MATERIALIZED"))
            {
                j += 1;
            }
            let body = lv.get(j).copied().filter(|i| self.ts[*i].is("("));
            out.push(Cte {
                name,
                columns,
                body,
            });
            if body.is_none() {
                break;
            }
            j += 2;
            if lv.get(j).is_some_and(|i| self.ts[*i].is(",")) {
                j += 1;
            } else {
                break;
            }
        }
        out
    }

    /// The groups from `pos`'s outward, each with the char position its
    /// segment is chosen by; it stops at a CTE's body or a subquery in a
    /// `FROM`, which see nothing outside them.
    fn chain(
        &self,
        pos: usize,
        sources_of: &dyn Fn(Option<usize>, usize) -> Vec<Source>,
    ) -> Vec<(Option<usize>, usize)> {
        let mut out = Vec::new();
        let mut group = self.group_at(pos);
        let mut at = pos;
        loop {
            out.push((group, at));
            let Some(open) = group else { break };
            let outer = self.parent[open];
            let start = self.ts[open].range.start;
            let walled = self.ctes_of(outer).iter().any(|c| c.body == Some(open))
                || sources_of(outer, start)
                    .iter()
                    .any(|s| s.derived == Some(open));
            if walled {
                // Its CTEs are still seen.
                out.push((outer, usize::MAX));
                break;
            }
            group = outer;
            at = start;
        }
        out
    }

    /// The CTEs seen at `pos`.
    pub fn ctes_at(&self, pos: usize) -> Vec<Cte> {
        let mut groups = vec![self.group_at(pos)];
        while let Some(Some(open)) = groups.last() {
            groups.push(self.parent[*open]);
        }
        groups.into_iter().flat_map(|g| self.ctes_of(g)).collect()
    }

    fn segment_sources(&self, open: Option<usize>, pos: usize) -> Vec<Source> {
        let lv = self.level(open);
        let seg = self.segment(&lv, pos);
        self.sources_in(&lv, seg)
    }

    /// The sources in scope at `pos`, innermost first, resolved.
    pub fn scope<'c>(&self, pos: usize, catalog: Option<&'c Catalog>) -> Vec<InScope<'c>> {
        let ctes = self.ctes_at(pos);
        let of = |open, pos| self.segment_sources(open, pos);
        let mut out = Vec::new();
        // The levels up to the first query's are the caret's own (a
        // function's brackets are no level of their own).
        let mut own = true;
        for (group, at) in self.chain(pos, &of) {
            if at == usize::MAX {
                continue;
            }
            for source in self.segment_sources(group, at) {
                let resolved = self.resolve(&source, &ctes, catalog, 0);
                out.push(InScope {
                    source,
                    resolved,
                    own,
                });
            }
            if self.is_query(group) {
                own = false;
            }
        }
        out
    }

    /// Whether a level is a query's: the statement's, or a bracket that
    /// starts with `SELECT`, `WITH`, `VALUES`, DuckDB's `FROM`, `TABLE`.
    pub(crate) fn is_query(&self, group: Option<usize>) -> bool {
        match group {
            None => true,
            Some(open) => self.ts.get(open + 1).is_some_and(|t| {
                t.lex == Lex::Word
                    && matches!(
                        t.up.as_str(),
                        "SELECT" | "WITH" | "VALUES" | "FROM" | "TABLE"
                    )
                    && self.parent[open + 1] == Some(open)
            }),
        }
    }

    /// What `source` stands for.
    pub fn resolve<'c>(
        &self,
        source: &Source,
        ctes: &[Cte],
        catalog: Option<&'c Catalog>,
        depth: usize,
    ) -> Resolved<'c> {
        if depth > 8 || source.function {
            return Resolved::Unknown;
        }
        if let Some(open) = source.derived {
            let (names, complete) = self.select_columns(Some(open), catalog, depth + 1);
            return Resolved::Columns(names, complete);
        }
        if let [name] = source.parts.as_slice() {
            if let Some(cte) = ctes.iter().find(|c| name_eq(&c.name, name, self.driver)) {
                return match (&cte.columns, cte.body) {
                    (Some(columns), _) => Resolved::Columns(columns.clone(), true),
                    (None, Some(body)) => {
                        let (names, complete) = self.select_columns(Some(body), catalog, depth + 1);
                        Resolved::Columns(names, complete)
                    }
                    (None, None) => Resolved::Unknown,
                };
            }
        }
        match catalog {
            Some(catalog) => lookup(catalog, &source.parts, self.driver),
            None => Resolved::Unknown,
        }
    }

    /// The columns a query level gives: its first `SELECT`'s list, with
    /// `*` expanded where its sources are known; and whether every one is
    /// known (an expression without an alias gets a name of the database's
    /// making).
    pub fn select_columns(
        &self,
        open: Option<usize>,
        catalog: Option<&Catalog>,
        depth: usize,
    ) -> (Vec<String>, bool) {
        let lv = self.level(open);
        let Some(select) = lv.iter().position(|i| self.ts[*i].is("SELECT")) else {
            return (Vec::new(), false);
        };
        let pos = self.ts[lv[select]].range.start;
        let seg = self.segment(&lv, pos + 1);
        let mut j = select + 1;
        while lv
            .get(j)
            .is_some_and(|i| self.ts[*i].is("DISTINCT") || self.ts[*i].is("ALL"))
        {
            j += 1;
            if lv.get(j).is_some_and(|i| self.ts[*i].is("ON")) {
                j += 3;
            }
        }
        let end = (j..seg.end)
            .find(|k| {
                let t = &self.ts[lv[*k]];
                t.lex == Lex::Word
                    && t.up != "SELECT"
                    && CLAUSES.contains(&t.up.as_str())
                    && t.up != "ON"
            })
            .unwrap_or(seg.end);
        let mut items: Vec<Vec<usize>> = vec![Vec::new()];
        for &i in &lv[j.min(end)..end] {
            if self.ts[i].is(",") {
                items.push(Vec::new());
            } else {
                items.last_mut().expect("one").push(i);
            }
        }
        let ctes = self.ctes_at(pos + 1);
        let sources = self.sources_in(&lv, seg);
        let mut names = Vec::new();
        let mut complete = true;
        for item in items.iter().filter(|i| !i.is_empty()) {
            let n = item.len();
            let last = &self.ts[item[n - 1]];
            if last.is("*") {
                let wanted = (n >= 3).then(|| self.ident(item[n - 3])).flatten();
                for source in &sources {
                    if let Some(w) = wanted {
                        if !source.called().is_some_and(|c| name_eq(c, w, self.driver)) {
                            continue;
                        }
                    }
                    let resolved = self.resolve(source, &ctes, catalog, depth + 1);
                    complete &= resolved.complete();
                    names.extend(resolved.columns().into_iter().map(|c| c.name));
                }
                continue;
            }
            match last.ident.as_ref().filter(|_| is_name(last)) {
                Some(ident) => {
                    let before = (n >= 2).then(|| &self.ts[item[n - 2]]);
                    let named = n == 1
                        || before.is_some_and(|b| b.is(".") || b.is("AS") || ends_operand(b));
                    if named {
                        names.push(ident.folded(self.driver));
                    } else {
                        complete = false;
                    }
                }
                None => complete = false,
            }
        }
        (names, complete)
    }
}

pub(crate) fn name_eq(a: &Ident, b: &Ident, driver: &Driver) -> bool {
    match driver {
        Driver::Postgresql => a.folded(driver) == b.folded(driver),
        _ => a.name.to_lowercase() == b.name.to_lowercase(),
    }
}

/// The schemas an unqualified name is looked up in, in order: the current
/// ones first, then the rest of the same database, then the others.
pub(crate) fn search_order(catalog: &Catalog) -> Vec<&Schema> {
    let current_db = catalog
        .schemas
        .iter()
        .find(|s| s.current)
        .and_then(|s| s.database.clone());
    let mut schemas: Vec<&Schema> = catalog.schemas.iter().collect();
    schemas.sort_by_key(|s| (!s.current, s.database != current_db, s.system));
    schemas
}

/// A table's name looked up in the catalog.
pub(crate) fn lookup<'c>(catalog: &'c Catalog, parts: &[Ident], driver: &Driver) -> Resolved<'c> {
    let find = |schema: &'c Schema, name: &Ident| {
        schema
            .tables
            .iter()
            .find(|t| name.names(&t.name, driver))
            .map(|t| Resolved::Table(schema, t))
    };
    match parts {
        [name] => {
            let order = search_order(catalog);
            if let Some(found) = order
                .iter()
                .filter(|s| s.loaded)
                .find_map(|s| find(s, name))
            {
                return found;
            }
            // Certain only where every schema of the current database was
            // read, and the name is none of the database's own.
            let current_db = order.first().and_then(|s| s.database.clone());
            let lower = name.name.to_lowercase();
            let own = ["sqlite_", "pg_", "duckdb_", "information_schema"]
                .iter()
                .any(|p| lower.starts_with(p));
            let all_read = order.first().is_some_and(|s| s.current)
                && order
                    .iter()
                    .filter(|s| !s.system && s.database == current_db)
                    .all(|s| s.loaded);
            if all_read && !own {
                Resolved::Missing
            } else {
                Resolved::Unknown
            }
        }
        [qualifier, name] => {
            let current_db = catalog
                .schemas
                .iter()
                .find(|s| s.current)
                .and_then(|s| s.database.clone());
            let mut schemas: Vec<&Schema> = catalog
                .schemas
                .iter()
                .filter(|s| qualifier.names(&s.name, driver))
                .collect();
            schemas.sort_by_key(|s| s.database != current_db);
            if schemas.is_empty() {
                // DuckDB's `database.table`: its default schema.
                schemas = catalog
                    .schemas
                    .iter()
                    .filter(|s| {
                        s.database
                            .as_deref()
                            .is_some_and(|d| qualifier.names(d, driver))
                            && matches!(s.name.as_str(), "main" | "public")
                    })
                    .collect();
            }
            in_schemas(&schemas, name, driver, find)
        }
        [database, schema, name] => {
            let schemas: Vec<&Schema> = catalog
                .schemas
                .iter()
                .filter(|s| {
                    s.database
                        .as_deref()
                        .is_some_and(|d| database.names(d, driver))
                        && schema.names(&s.name, driver)
                })
                .collect();
            in_schemas(&schemas, name, driver, find)
        }
        _ => Resolved::Unknown,
    }
}

fn in_schemas<'c>(
    schemas: &[&'c Schema],
    name: &Ident,
    _driver: &Driver,
    find: impl Fn(&'c Schema, &Ident) -> Option<Resolved<'c>>,
) -> Resolved<'c> {
    let Some(first) = schemas.first() else {
        return Resolved::Unknown;
    };
    if let Some(found) = schemas
        .iter()
        .filter(|s| s.loaded)
        .find_map(|s| find(s, name))
    {
        return found;
    }
    if schemas.len() == 1 && first.loaded {
        Resolved::Missing
    } else {
        Resolved::Unknown
    }
}

/// The statement holding char `pos`, as its tokens (comments left out),
/// and the whole text's tokens.
pub(crate) fn statement_at(
    text: &str,
    pos: usize,
    driver: &Driver,
    all: &[Token],
) -> Option<Vec<Token>> {
    let statements = script::split(text, driver);
    let st = statements.iter().rev().find(|s| s.range.start <= pos)?;
    if st.end.is_some_and(|end| end < pos) {
        return None;
    }
    Some(
        all.iter()
            .filter(|t| {
                t.lex != Lex::Comment
                    && t.range.start >= st.range.start
                    && t.range.end <= st.range.end
            })
            .cloned()
            .collect(),
    )
}

// ---- completion -----------------------------------------------------------------

/// What kind of thing an item is, for its glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Keyword,
    Schema,
    Table,
    View,
    Column,
    Routine,
    /// A table or alias of the statement, to qualify a column with.
    Alias,
    /// A join's condition from a foreign key.
    Join,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    /// What it inserts; a snippet where `snippet` (`$0` the caret's place).
    pub insert: String,
    pub snippet: bool,
    pub kind: ItemKind,
    /// Shown after the label: a routine's arguments.
    pub label_detail: Option<String>,
    /// Shown at the row's right: a column's type, a table's schema.
    pub detail: Option<String>,
    /// What the typed text is matched against.
    pub filter: String,
}

/// Where the caret is, as completion sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In a string or comment, or where a new name goes: nothing is offered.
    Nothing,
    /// A statement's start.
    Start,
    /// After a table's name, an expression, or anything else: keywords.
    Keyword,
    /// A table's name goes here.
    Table,
    /// An expression goes here: columns first.
    Column,
    /// An `INSERT`'s column list.
    InsertColumns,
    /// After `name.`.
    Member,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub place: Place,
    /// The chars the items replace: the name typed so far.
    pub replace: Range<usize>,
    /// Best first.
    pub items: Vec<Item>,
}

/// What [`complete`] reads besides the text.
#[derive(Clone, Copy)]
pub struct Context<'c> {
    pub driver: &'c Driver,
    /// The connection's catalog (or its cache); none gives keywords only.
    pub catalog: Option<&'c Catalog>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot<'s> {
    Nothing,
    Start,
    AfterTable,
    AfterExpression(&'s str),
    Keyword,
    Table { join: bool },
    Column { on: bool, clause: &'s str },
    InsertColumns(usize),
}

/// The completion at char `caret` of `text`.
pub fn complete(text: &str, caret: usize, cx: Context) -> Completion {
    let driver = cx.driver;
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    let all = tokens(&chars, driver);
    let nothing = |replace| Completion {
        place: Place::Nothing,
        replace,
        items: Vec::new(),
    };
    // In a string, a comment or a number: nothing.
    let inside = all.iter().any(|t| {
        matches!(t.lex, Lex::Comment | Lex::Str | Lex::Number)
            && t.range.start < caret
            && (caret < t.range.end || (caret == t.range.end && !t.closed))
    });
    if inside {
        return nothing(caret..caret);
    }
    let prefix = all.iter().find(|t| {
        matches!(t.lex, Lex::Word | Lex::Quoted) && t.range.start < caret && caret <= t.range.end
    });
    let pos = prefix.map_or(caret, |t| t.range.start);
    let replace = pos..caret;
    let quoted_prefix = prefix.is_some_and(|t| t.lex == Lex::Quoted);
    let typed: String = chars[pos..caret].iter().collect();
    // Keywords in the case of what is typed, else of the last keyword
    // before the caret, else in capitals.
    let lower = if typed.chars().any(|c| c.is_alphabetic()) {
        typed.chars().all(|c| !c.is_uppercase())
    } else {
        all.iter()
            .rev()
            .filter(|t| t.range.end <= pos && t.lex == Lex::Word && reserved(&t.up))
            .find_map(|t| t.ident.as_ref())
            .is_some_and(|w| w.name.chars().all(|c| !c.is_uppercase()))
    };

    let Some(ts) = statement_at(text, pos, driver, &all) else {
        let items = keywords(&start_keywords(driver), lower, quoted_prefix);
        return Completion {
            place: Place::Start,
            replace,
            items,
        };
    };
    let st = Stmt::new(ts, driver);
    let before: Vec<usize> = (0..st.ts.len())
        .filter(|i| st.ts[*i].range.end <= pos)
        .collect();

    // A qualifier: `a.`, `s.t.`.
    let mut quals: Vec<Ident> = Vec::new();
    let mut j = before.len();
    let mut edge = pos;
    while j >= 2 && st.ts[before[j - 1]].is(".") && st.ts[before[j - 1]].range.end == edge {
        let Some(ident) = st.ident(before[j - 2]) else {
            return nothing(replace);
        };
        quals.insert(0, ident.clone());
        edge = st.ts[before[j - 2]].range.start;
        j -= 2;
        if !(j >= 1 && st.ts[before[j - 1]].is(".")) {
            break;
        }
    }
    if quals.is_empty() && j >= 1 && st.ts[before[j - 1]].is(".") {
        return nothing(replace);
    }
    let rest = &before[..j];
    let spot = spot(&st, rest, pos);

    let mut out = Items::new(driver, lower, quoted_prefix);
    let scope = st.scope(pos, cx.catalog);
    let place = if !quals.is_empty() {
        let table_place = matches!(spot, Spot::Table { .. });
        member(&mut out, &quals, &scope, table_place, cx);
        Place::Member
    } else {
        match spot {
            Spot::Nothing => Place::Nothing,
            Spot::Start => {
                out.keywords(&start_keywords(driver));
                Place::Start
            }
            Spot::AfterTable => {
                out.keywords(&after_table_keywords(driver));
                Place::Keyword
            }
            Spot::AfterExpression(clause) => {
                out.keywords(&after_expression_keywords(driver, clause));
                Place::Keyword
            }
            Spot::Keyword => {
                let mut words = after_table_keywords(driver);
                words.extend(start_keywords(driver));
                words.dedup();
                out.keywords(&words);
                Place::Keyword
            }
            Spot::Table { join } => {
                if join {
                    join_tables(&mut out, &st, &scope, pos, cx);
                }
                tables(&mut out, &st.ctes_at(pos), cx);
                Place::Table
            }
            Spot::Column { on, clause } => {
                if on {
                    join_conditions(&mut out, &scope, pos, cx);
                }
                columns(&mut out, &scope, clause, cx);
                Place::Column
            }
            Spot::InsertColumns(at) => {
                let target = scope.iter().find(|s| s.source.at == at);
                if let Some(target) = target {
                    for c in target.resolved.columns() {
                        if c.column.is_some_and(|c| c.generated) {
                            continue;
                        }
                        out.column(&c, None, None);
                    }
                }
                Place::InsertColumns
            }
        }
    };
    Completion {
        place,
        replace,
        items: out.items,
    }
}

/// Where the caret is, from the tokens before it (`rest`, the qualifier
/// left out).
fn spot<'s>(st: &'s Stmt, rest: &[usize], pos: usize) -> Spot<'s> {
    let Some(&p) = rest.last() else {
        return Spot::Start;
    };
    let ts = &st.ts;
    let pt = &ts[p];
    let pu = if matches!(pt.lex, Lex::Word | Lex::Punct) {
        pt.up.as_str()
    } else {
        ""
    };
    let first = ts[0].up.as_str();
    let create = first == "CREATE";
    let group = st.group_at(pos);

    // The clause the caret is in: the last clause word on its level.
    let mut clause: Option<&str> = None;
    for &i in rest.iter().rev() {
        if Some(i) == group {
            break;
        }
        if st.parent[i] != group {
            continue;
        }
        let t = &ts[i];
        if t.lex == Lex::Word && CLAUSES.contains(&t.up.as_str()) {
            clause = Some(t.up.as_str());
            break;
        }
    }

    if create
        && matches!(
            pu,
            "TABLE"
                | "VIEW"
                | "INDEX"
                | "TRIGGER"
                | "EXISTS"
                | "FUNCTION"
                | "PROCEDURE"
                | "SCHEMA"
                | "SEQUENCE"
                | "DATABASE"
                | "TYPE"
                | "MACRO"
        )
    {
        return Spot::Nothing;
    }
    if pu == "AS" {
        let body_follows = create && group.is_none();
        return if body_follows {
            Spot::Start
        } else {
            Spot::Nothing
        };
    }
    if pu == "VIEW" && matches!(first, "DROP" | "ALTER") {
        return Spot::Table { join: false };
    }
    if TABLE_INTRO.contains(&pu) && pt.lex == Lex::Word {
        return Spot::Table { join: pu == "JOIN" };
    }
    if create && pu == "ON" {
        return Spot::Table { join: false };
    }
    if pu == "," && clause == Some("FROM") {
        return Spot::Table { join: false };
    }
    if pu == "," && clause == Some("USING") && group.is_none() {
        return Spot::Table { join: false };
    }

    let expression = |clause: &'s str| {
        let star_ends = pu == "*"
            && rest.len() >= 2
            && (ts[rest[rest.len() - 2]].is("SELECT")
                || ts[rest[rest.len() - 2]].is(",")
                || ts[rest[rest.len() - 2]].is("."));
        if ends_operand(pt) || star_ends {
            Spot::AfterExpression(clause)
        } else {
            Spot::Column {
                on: pu == "ON",
                clause,
            }
        }
    };

    match clause {
        None => match group {
            Some(open) => {
                // An `INSERT INTO t (` list.
                let lv = st.level(st.parent[open]);
                let k = lv.iter().position(|i| *i == open).unwrap_or(0);
                let mut b = k;
                while b >= 1 && (st.ident(lv[b - 1]).is_some() || ts[lv[b - 1]].is(".")) {
                    b -= 1;
                }
                if b < k && b >= 1 && ts[lv[b - 1]].is("INTO") {
                    return Spot::InsertColumns(lv[b]);
                }
                if create && st.parent[open].is_none() {
                    return Spot::Nothing;
                }
                if p == open {
                    let opener = (open >= 1).then(|| ts[open - 1].up.as_str());
                    return match opener {
                        None | Some("AS" | "FROM" | "JOIN" | "EXISTS" | "(") => Spot::Start,
                        _ => Spot::Column {
                            on: false,
                            clause: "",
                        },
                    };
                }
                expression("")
            }
            None => Spot::Keyword,
        },
        Some(c @ ("FROM" | "JOIN" | "UPDATE" | "INTO" | "TABLE" | "USING")) => {
            if c == "USING" && group.is_some() {
                return expression(c);
            }
            if ends_operand(pt) {
                Spot::AfterTable
            } else {
                Spot::Keyword
            }
        }
        Some("WITH") => {
            if pu == ")" {
                Spot::Start
            } else {
                Spot::Nothing
            }
        }
        Some(
            c @ ("SELECT" | "ON" | "WHERE" | "BY" | "HAVING" | "SET" | "RETURNING" | "LIMIT"
            | "OFFSET" | "QUALIFY" | "VALUES" | "WINDOW"),
        ) => expression(c),
        Some("DELETE") => Spot::Keyword,
        Some("INSERT") => Spot::Keyword,
        Some(_) => Spot::Keyword,
    }
}

/// The items gathered, in order, with how names and keywords are written.
struct Items<'d> {
    driver: &'d Driver,
    lower: bool,
    quoted: bool,
    items: Vec<Item>,
}

impl<'d> Items<'d> {
    fn new(driver: &'d Driver, lower: bool, quoted: bool) -> Self {
        Items {
            driver,
            lower,
            quoted,
            items: Vec::new(),
        }
    }

    fn push(&mut self, mut item: Item) {
        if self
            .items
            .iter()
            .any(|i| i.label == item.label && i.insert == item.insert)
        {
            return;
        }
        if self.quoted {
            // A quoted name typed so far: the name quoted, whatever it is.
            if item.kind == ItemKind::Keyword {
                return;
            }
            if !item.insert.starts_with('"') && !item.snippet {
                item.insert = crate::catalog::quote(&item.label);
            }
            item.filter = item.insert.clone();
        }
        self.items.push(item);
    }

    fn name(&self, name: &str) -> String {
        identifier(name, self.driver)
    }

    fn keywords(&mut self, words: &[&str]) {
        for w in words {
            let text = if self.lower {
                w.to_lowercase()
            } else {
                w.to_string()
            };
            self.push(Item {
                label: text.clone(),
                insert: text.clone(),
                snippet: false,
                kind: ItemKind::Keyword,
                label_detail: None,
                detail: None,
                filter: text,
            });
        }
    }

    fn named(&mut self, kind: ItemKind, name: &str, insert: String, detail: Option<String>) {
        self.push(Item {
            label: name.to_string(),
            insert,
            snippet: false,
            kind,
            label_detail: None,
            detail,
            filter: name.to_string(),
        });
    }

    fn column(&mut self, c: &ScopeColumn, qualifier: Option<&str>, source: Option<&str>) {
        let name = self.name(&c.name);
        let insert = match qualifier {
            Some(q) => format!("{q}.{name}"),
            None => name,
        };
        let ty = c
            .column
            .map(|c| c.type_name.clone())
            .filter(|t| !t.is_empty());
        let detail = match (ty, source) {
            (Some(ty), Some(s)) => Some(format!("{ty} ({s})")),
            (Some(ty), None) => Some(ty),
            (None, Some(s)) => Some(format!("({s})")),
            (None, None) => None,
        };
        self.named(ItemKind::Column, &c.name, insert, detail);
    }

    fn table(&mut self, schema: &Schema, table: &Table, qualified: bool) {
        let kind = match table.kind {
            TableKind::View | TableKind::MaterializedView => ItemKind::View,
            _ => ItemKind::Table,
        };
        let insert = if qualified {
            format!("{}.{}", self.name(&schema.name), self.name(&table.name))
        } else {
            self.name(&table.name)
        };
        self.named(kind, &table.name, insert, Some(schema.name.clone()));
    }

    fn routine(&mut self, name: &str, arguments: Option<&str>, returns: Option<&str>) {
        let insert = format!("{}($0)", self.name(name).replace('$', "\\$"));
        let label = name.to_string();
        self.push(Item {
            label: label.clone(),
            insert,
            snippet: true,
            kind: ItemKind::Routine,
            label_detail: Some(format!("({})", arguments.unwrap_or(""))),
            detail: returns.map(str::to_string),
            filter: label,
        });
    }
}

fn keywords(words: &[&str], lower: bool, quoted: bool) -> Vec<Item> {
    let driver = Driver::Sqlite;
    let mut items = Items::new(&driver, lower, quoted);
    items.keywords(words);
    items.items
}

/// The schemas completion offers names from: the current ones first.
fn offered_schemas(catalog: &Catalog) -> Vec<&Schema> {
    search_order(catalog)
        .into_iter()
        .filter(|s| !s.system || s.loaded)
        .collect()
}

/// A table's place: the CTEs, the current schemas' tables, the other
/// schemas' names, then their tables qualified.
fn tables(out: &mut Items, ctes: &[Cte], cx: Context) {
    for cte in ctes {
        let insert = out.name(&cte.name.name);
        out.named(ItemKind::Table, &cte.name.name, insert, Some("WITH".into()));
    }
    let Some(catalog) = cx.catalog else { return };
    let schemas = offered_schemas(catalog);
    for schema in schemas.iter().filter(|s| s.current) {
        for table in schema.tables.iter().filter(|t| !t.system) {
            out.table(schema, table, false);
        }
    }
    for schema in schemas.iter().filter(|s| !s.current) {
        let insert = out.name(&schema.name);
        let detail = schema.database.clone();
        out.named(ItemKind::Schema, &schema.name, insert, detail);
    }
    for schema in schemas.iter().filter(|s| !s.current && !s.system) {
        for table in schema.tables.iter().filter(|t| !t.system) {
            out.table(schema, table, true);
        }
    }
}

/// An expression's place: the columns in scope (the caret's level first),
/// the tables and aliases to qualify one with, the routines, keywords.
fn columns(out: &mut Items, scope: &[InScope], clause: &str, cx: Context) {
    // An insert's target is no table its query reads.
    let kept: Vec<&InScope> = scope.iter().filter(|s| !s.source.into).collect();
    let scope = kept.as_slice();
    let mut seen: Vec<String> = Vec::new();
    let count = |name: &str| {
        scope
            .iter()
            .filter(|s| s.own)
            .filter(|s| {
                s.resolved
                    .columns()
                    .iter()
                    .any(|c| c.name.eq_ignore_ascii_case(name))
            })
            .count()
    };
    let own = scope.iter().filter(|s| s.own).count();
    for s in scope {
        let called = s.source.called().map(|c| out.name(&c.folded(out.driver)));
        for c in s.resolved.columns() {
            let ambiguous = s.own && count(&c.name) > 1;
            let qualifier = if ambiguous { called.as_deref() } else { None };
            let shown = (own > 1 || !s.own).then_some(called.as_deref()).flatten();
            if !ambiguous && seen.contains(&c.name) {
                continue;
            }
            seen.push(c.name.clone());
            out.column(&c, qualifier, shown);
        }
    }
    for s in scope {
        if let Some(called) = s.source.called() {
            let name = called.folded(out.driver);
            let insert = out.name(&name);
            let detail = match &s.resolved {
                Resolved::Table(_, t) if s.source.alias.is_some() => Some(t.name.clone()),
                _ => None,
            };
            out.named(ItemKind::Alias, &name, insert, detail);
        }
    }
    if let Some(catalog) = cx.catalog {
        for schema in offered_schemas(catalog).iter().filter(|s| s.current) {
            for r in &schema.routines {
                if r.kind == RoutineKind::Procedure {
                    continue;
                }
                out.routine(&r.name, Some(&r.arguments), r.returns.as_deref());
            }
        }
    }
    let mut words = expression_keywords(out.driver);
    if clause != "SELECT" {
        words.retain(|w| *w != "DISTINCT");
    }
    out.keywords(&words);
    for f in builtin_functions(out.driver) {
        out.routine(f, None, None);
    }
}

/// After `q.`: a source's columns, a schema's tables, a database's schemas.
fn member(out: &mut Items, quals: &[Ident], scope: &[InScope], table_place: bool, cx: Context) {
    let driver = cx.driver;
    if !table_place && quals.len() == 1 {
        if let Some(s) = scope.iter().find(|s| {
            s.source
                .called()
                .is_some_and(|c| name_eq(c, &quals[0], driver))
        }) {
            for c in s.resolved.columns() {
                out.column(&c, None, None);
            }
            return;
        }
    }
    let Some(catalog) = cx.catalog else { return };
    let schemas: Vec<&Schema> = match quals {
        [q] => {
            let named: Vec<&Schema> = search_order(catalog)
                .into_iter()
                .filter(|s| q.names(&s.name, driver))
                .collect();
            if named.is_empty() {
                // A database: its schemas.
                for s in &catalog.schemas {
                    if s.database.as_deref().is_some_and(|d| q.names(d, driver)) {
                        let insert = out.name(&s.name);
                        out.named(ItemKind::Schema, &s.name, insert, s.database.clone());
                    }
                }
                // DuckDB's `database.table`.
                catalog
                    .schemas
                    .iter()
                    .filter(|s| {
                        s.database.as_deref().is_some_and(|d| q.names(d, driver))
                            && matches!(s.name.as_str(), "main" | "public")
                    })
                    .collect()
            } else {
                named.into_iter().take(1).collect()
            }
        }
        [a, b] => {
            // `schema.table.`: the table's columns.
            if !table_place {
                if let Resolved::Table(_, t) = lookup(catalog, quals, driver) {
                    for c in &t.columns {
                        out.column(
                            &ScopeColumn {
                                name: c.name.clone(),
                                column: Some(c),
                            },
                            None,
                            None,
                        );
                    }
                    return;
                }
            }
            catalog
                .schemas
                .iter()
                .filter(|s| {
                    s.database.as_deref().is_some_and(|d| a.names(d, driver))
                        && b.names(&s.name, driver)
                })
                .collect()
        }
        [_, _, _] if !table_place => {
            if let Resolved::Table(_, t) = lookup(catalog, quals, driver) {
                for c in &t.columns {
                    out.column(
                        &ScopeColumn {
                            name: c.name.clone(),
                            column: Some(c),
                        },
                        None,
                        None,
                    );
                }
            }
            return;
        }
        _ => return,
    };
    for schema in schemas {
        for table in schema.tables.iter().filter(|t| !t.system) {
            out.table(schema, table, false);
        }
        if !table_place {
            for r in &schema.routines {
                if r.kind != RoutineKind::Procedure {
                    out.routine(&r.name, Some(&r.arguments), r.returns.as_deref());
                }
            }
        }
    }
}

/// The pairs of columns a foreign key joins `a` and `b` by, `a`'s first.
fn key_pairs(a: (&Schema, &Table), b: (&Schema, &Table)) -> Vec<Vec<(String, String)>> {
    let mut out = Vec::new();
    // A foreign key with no schema refers to a table of its own table's.
    let refers = |fk: &crate::catalog::ForeignKey, from: &Schema, to: (&Schema, &Table)| {
        fk.table == to.1.name && *fk.schema.as_ref().unwrap_or(&from.name) == to.0.name
    };
    let targets = |fk: &crate::catalog::ForeignKey, to: &Table| -> Vec<String> {
        if fk.to.is_empty() {
            to.primary_key()
                .map(|k| k.columns.clone())
                .unwrap_or_default()
        } else {
            fk.to.clone()
        }
    };
    for fk in a.1.foreign_keys.iter().filter(|fk| refers(fk, a.0, b)) {
        let to = targets(fk, b.1);
        if to.len() == fk.columns.len() {
            out.push(fk.columns.iter().cloned().zip(to).collect());
        }
    }
    for fk in b.1.foreign_keys.iter().filter(|fk| refers(fk, b.0, a)) {
        let to = targets(fk, a.1);
        if to.len() == fk.columns.len() {
            out.push(to.into_iter().zip(fk.columns.iter().cloned()).collect());
        }
    }
    out
}

fn condition(out: &Items, a: &str, b: &str, pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .map(|(x, y)| format!("{a}.{} = {b}.{}", out.name(x), out.name(y)))
        .collect::<Vec<_>>()
        .join(if out.lower { " and " } else { " AND " })
}

/// After `JOIN ... ON`: the conditions foreign keys give between the table
/// just joined and the ones before it.
fn join_conditions(out: &mut Items, scope: &[InScope], pos: usize, _cx: Context) {
    let own: Vec<&InScope> = scope.iter().filter(|s| s.own).collect();
    let Some(last) = own
        .iter()
        .filter(|s| s.source.at < pos)
        .max_by_key(|s| s.source.at)
    else {
        return;
    };
    let Resolved::Table(ls, lt) = last.resolved else {
        return;
    };
    let Some(lname) = last
        .source
        .called()
        .map(|c| out.name(&c.folded(out.driver)))
    else {
        return;
    };
    for other in own.iter().filter(|s| s.source.at < last.source.at) {
        let Resolved::Table(os, ot) = other.resolved else {
            continue;
        };
        let Some(oname) = other
            .source
            .called()
            .map(|c| out.name(&c.folded(out.driver)))
        else {
            continue;
        };
        for pairs in key_pairs((ls, lt), (os, ot)) {
            let text = condition(out, &lname, &oname, &pairs);
            out.push(Item {
                label: text.clone(),
                insert: text.clone(),
                snippet: false,
                kind: ItemKind::Join,
                label_detail: None,
                detail: None,
                filter: text,
            });
        }
    }
}

/// After `JOIN`: the tables a foreign key ties to one already in scope,
/// with their condition. A table of a schema that is not a current one is
/// written with its schema, as a statement has to name it (PostgreSQL's
/// tables outside the search path).
fn join_tables(out: &mut Items, _st: &Stmt, scope: &[InScope], pos: usize, cx: Context) {
    let Some(catalog) = cx.catalog else { return };
    let on = if out.lower { "on" } else { "ON" };
    for s in scope.iter().filter(|s| s.own && s.source.at < pos) {
        let Resolved::Table(ss, st) = s.resolved else {
            continue;
        };
        let Some(sname) = s.source.called().map(|c| out.name(&c.folded(out.driver))) else {
            continue;
        };
        for schema in offered_schemas(catalog) {
            for t in schema.tables.iter().filter(|t| !t.system) {
                let tname = if schema.current {
                    out.name(&t.name)
                } else {
                    format!("{}.{}", out.name(&schema.name), out.name(&t.name))
                };
                for pairs in key_pairs((schema, t), (ss, st)) {
                    let text = format!("{tname} {on} {}", condition(out, &tname, &sname, &pairs));
                    out.push(Item {
                        label: text.clone(),
                        insert: text.clone(),
                        snippet: false,
                        kind: ItemKind::Join,
                        label_detail: None,
                        detail: None,
                        filter: t.name.clone(),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{ForeignKey, Key, Routine};

    fn col(name: &str, ty: &str) -> Column {
        Column {
            name: name.into(),
            type_name: ty.into(),
            ..Column::default()
        }
    }

    fn shop() -> Catalog {
        let customers = Table {
            name: "customers".into(),
            columns: vec![
                col("id", "INTEGER"),
                col("name", "TEXT"),
                col("email", "TEXT"),
            ],
            keys: vec![Key {
                name: None,
                primary: true,
                columns: vec!["id".into()],
            }],
            ..Table::default()
        };
        let orders = Table {
            name: "orders".into(),
            columns: vec![
                col("id", "INTEGER"),
                col("customer_id", "INTEGER"),
                col("total", "DECIMAL"),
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
                ..ForeignKey::default()
            }],
            ..Table::default()
        };
        let big = Table {
            name: "Big Table".into(),
            kind: TableKind::View,
            columns: vec![col("Value", "TEXT")],
            ..Table::default()
        };
        Catalog {
            schemas: vec![
                Schema {
                    name: "main".into(),
                    current: true,
                    loaded: true,
                    tables: vec![customers, orders, big],
                    routines: vec![Routine {
                        name: "tax".into(),
                        arguments: "amount DECIMAL".into(),
                        returns: Some("DECIMAL".into()),
                        ..Routine::default()
                    }],
                    ..Schema::default()
                },
                Schema {
                    name: "archive".into(),
                    loaded: true,
                    tables: vec![Table {
                        name: "old_orders".into(),
                        columns: vec![col("id", "INTEGER")],
                        ..Table::default()
                    }],
                    ..Schema::default()
                },
                Schema {
                    name: "later".into(),
                    ..Schema::default()
                },
            ],
        }
    }

    /// The completion where `|` is.
    fn at(text: &str, driver: &Driver, catalog: Option<&Catalog>) -> Completion {
        let caret = text.chars().position(|c| c == '|').expect("a caret");
        let text = text.replacen('|', "", 1);
        complete(&text, caret, Context { driver, catalog })
    }

    fn labels(c: &Completion) -> Vec<&str> {
        c.items.iter().map(|i| i.label.as_str()).collect()
    }

    fn inserts(c: &Completion) -> Vec<&str> {
        c.items.iter().map(|i| i.insert.as_str()).collect()
    }

    fn of_kind(c: &Completion, kind: ItemKind) -> Vec<&str> {
        c.items
            .iter()
            .filter(|i| i.kind == kind)
            .map(|i| i.label.as_str())
            .collect()
    }

    const SQLITE: Driver = Driver::Sqlite;

    #[test]
    fn a_statement_starts_with_its_dialect_s_keywords() {
        let c = at("|", &SQLITE, None);
        assert_eq!(c.place, Place::Start);
        assert!(labels(&c).contains(&"SELECT"));
        assert!(labels(&c).contains(&"PRAGMA"));
        let pg = at("select 1;\nsel|", &Driver::Postgresql, None);
        assert_eq!(pg.place, Place::Start);
        assert_eq!(pg.replace, 10..13);
        // Typed in lower case, written in lower case.
        assert!(inserts(&pg).contains(&"select"));
        // Nothing typed: the case of the keywords before.
        let c = at("select * from orders o where |", &SQLITE, None);
        assert!(labels(&c).contains(&"case"));
        let c = at("SELECT * FROM orders o WHERE |", &SQLITE, None);
        assert!(labels(&c).contains(&"CASE"));
        assert!(!labels(&pg).contains(&"PRAGMA"));
        assert!(labels(&at("|", &Driver::Duckdb, None)).contains(&"SUMMARIZE"));
    }

    #[test]
    fn nothing_in_a_string_or_a_comment() {
        let cat = shop();
        for text in [
            "select '|",
            "select 'a|b' from customers",
            "select 1 -- fro|",
            "select /* fr| */ 1",
            "/* open |",
            "select 12|",
        ] {
            let c = at(text, &SQLITE, Some(&cat));
            assert_eq!(c.place, Place::Nothing, "{text}");
            assert!(c.items.is_empty(), "{text}");
        }
        // After a closed comment or string, completion is back.
        assert_eq!(
            at("select 'a' |", &SQLITE, Some(&cat)).place,
            Place::Keyword
        );
        assert_eq!(at("/* x */ |", &SQLITE, Some(&cat)).place, Place::Start);
        // A dollar quote in PostgreSQL is a string, in SQLite no quote.
        let pg = at("select $$ fr|", &Driver::Postgresql, Some(&cat));
        assert_eq!(pg.place, Place::Nothing);
    }

    #[test]
    fn tables_after_from_join_into_update() {
        let cat = shop();
        for text in [
            "select * from |",
            "select * from customers c join |",
            "insert into |",
            "update |",
            "delete from |",
            "select * from customers, |",
            "select * from cu|",
            "drop table |",
        ] {
            let c = at(text, &SQLITE, Some(&cat));
            assert_eq!(c.place, Place::Table, "{text}");
            assert!(labels(&c).contains(&"customers"), "{text}");
            assert!(labels(&c).contains(&"Big Table"), "{text}");
        }
        let c = at("select * from |", &SQLITE, Some(&cat));
        // The current schema's first, then the others' names, then their
        // tables qualified; a schema only named gives its name alone.
        let names = labels(&c);
        let customers = names.iter().position(|n| *n == "customers").unwrap();
        let archive = names.iter().position(|n| *n == "archive").unwrap();
        let old = names.iter().position(|n| *n == "old_orders").unwrap();
        assert!(customers < archive && archive < old);
        assert!(names.contains(&"later"));
        assert!(inserts(&c).contains(&"archive.old_orders"));
        assert!(inserts(&c).contains(&"\"Big Table\""));
        assert_eq!(
            c.items
                .iter()
                .find(|i| i.label == "Big Table")
                .unwrap()
                .kind,
            ItemKind::View
        );
        // A new table's name is nobody's.
        assert_eq!(
            at("create table |", &SQLITE, Some(&cat)).place,
            Place::Nothing
        );
        assert_eq!(
            at("create table if not exists |", &SQLITE, Some(&cat)).place,
            Place::Nothing
        );
        assert_eq!(
            at("create index i on |", &SQLITE, Some(&cat)).place,
            Place::Table
        );
    }

    #[test]
    fn columns_of_the_tables_in_scope_first() {
        let cat = shop();
        let c = at("select | from orders", &SQLITE, Some(&cat));
        assert_eq!(c.place, Place::Column);
        let names = labels(&c);
        assert_eq!(&names[..3], &["id", "customer_id", "total"]);
        assert_eq!(c.items[2].detail.as_deref(), Some("DECIMAL"));
        assert!(names.contains(&"orders"));
        assert!(names.contains(&"tax"));
        assert!(names.contains(&"case"));
        // Customers' columns are not in scope.
        assert!(!names.contains(&"email"));
        for text in [
            "select * from orders where |",
            "select * from orders where total > 1 and |",
            "select * from orders order by |",
            "select * from orders group by id having |",
            "update orders set |",
            "select count(|) from orders",
            "select * from orders where total = |",
        ] {
            let c = at(text, &SQLITE, Some(&cat));
            assert_eq!(c.place, Place::Column, "{text}");
            assert_eq!(c.items[0].label, "id", "{text}");
        }
    }

    #[test]
    fn a_column_two_tables_have_is_written_with_its_table() {
        let cat = shop();
        let c = at(
            "select | from orders o join customers c on o.customer_id = c.id",
            &SQLITE,
            Some(&cat),
        );
        let ins = inserts(&c);
        assert!(ins.contains(&"o.id"));
        assert!(ins.contains(&"c.id"));
        assert!(ins.contains(&"total"));
        assert!(ins.contains(&"email"));
        let email = c.items.iter().find(|i| i.label == "email").unwrap();
        assert_eq!(email.detail.as_deref(), Some("TEXT (c)"));
        assert!(of_kind(&c, ItemKind::Alias).contains(&"o"));
    }

    #[test]
    fn after_a_qualifier_its_columns() {
        let cat = shop();
        let c = at("select o.| from orders o", &SQLITE, Some(&cat));
        assert_eq!(c.place, Place::Member);
        assert_eq!(labels(&c), ["id", "customer_id", "total"]);
        let c = at("select o.cu| from orders as o", &SQLITE, Some(&cat));
        assert_eq!(c.replace, 9..11);
        assert_eq!(labels(&c)[1], "customer_id");
        // The table's own name, when it has no alias.
        let c = at("select * from orders where orders.|", &SQLITE, Some(&cat));
        assert_eq!(labels(&c), ["id", "customer_id", "total"]);
        // A schema: its tables; `schema.table.`: the columns.
        let c = at("select * from archive.|", &SQLITE, Some(&cat));
        assert_eq!(labels(&c), ["old_orders"]);
        assert_eq!(inserts(&c), ["old_orders"]);
        let c = at(
            "select archive.old_orders.| from archive.old_orders",
            &SQLITE,
            Some(&cat),
        );
        assert_eq!(labels(&c), ["id"]);
        // A schema only named: nothing to offer, and no connection made.
        assert!(at("select * from later.|", &SQLITE, Some(&cat))
            .items
            .is_empty());
        // An unknown qualifier gives nothing.
        assert!(at("select x.| from orders", &SQLITE, Some(&cat))
            .items
            .is_empty());
    }

    #[test]
    fn ctes_and_subqueries_are_in_scope_with_their_columns() {
        let cat = shop();
        let text = "with big(cid, n) as (select customer_id, count(*) from orders group by 1) \
                    select | from big";
        let c = at(text, &SQLITE, Some(&cat));
        assert_eq!(&labels(&c)[..2], &["cid", "n"]);
        let text =
            "with t as (select id, total as amount, total * 2 from orders) select t.| from t";
        let c = at(text, &SQLITE, Some(&cat));
        assert_eq!(labels(&c), ["id", "amount"]);
        let text = "select s.| from (select c.*, 1 as one from customers c) s";
        let c = at(text, &SQLITE, Some(&cat));
        assert_eq!(labels(&c), ["id", "name", "email", "one"]);
        // A CTE's name where a table goes, first.
        let c = at(
            "with recent as (select 1) select * from |",
            &SQLITE,
            Some(&cat),
        );
        assert_eq!(labels(&c)[0], "recent");
        // Inside a subquery its own table first, the outer one after.
        let text = "select * from customers c where exists (select 1 from orders o where |)";
        let c = at(text, &SQLITE, Some(&cat));
        assert_eq!(&labels(&c)[..3], &["id", "customer_id", "total"]);
        assert!(labels(&c).contains(&"email"));
        // A CTE's body does not see the query after it.
        let text = "with x as (select | from orders) select * from customers";
        let c = at(text, &SQLITE, Some(&cat));
        assert!(!labels(&c).contains(&"email"));
    }

    #[test]
    fn an_insert_s_column_list_has_the_target_s_columns() {
        let cat = shop();
        let c = at("insert into orders (|", &SQLITE, Some(&cat));
        assert_eq!(c.place, Place::InsertColumns);
        assert_eq!(labels(&c), ["id", "customer_id", "total"]);
        let c = at(
            "insert into orders (id, |) values (1, 2)",
            &SQLITE,
            Some(&cat),
        );
        assert_eq!(c.place, Place::InsertColumns);
    }

    #[test]
    fn keywords_after_a_table_or_an_expression() {
        let cat = shop();
        let c = at("select * from orders |", &SQLITE, Some(&cat));
        assert_eq!(c.place, Place::Keyword);
        assert_eq!(labels(&c)[..2], ["as", "where"]);
        let c = at("select * from orders o w|", &SQLITE, Some(&cat));
        assert!(labels(&c).contains(&"where"));
        let c = at("select id |", &SQLITE, Some(&cat));
        assert_eq!(labels(&c)[..2], ["as", "from"]);
        let c = at("select * from orders where id = 1 |", &SQLITE, Some(&cat));
        assert_eq!(labels(&c)[..2], ["and", "or"]);
        let c = at("select * from orders order by id |", &SQLITE, Some(&cat));
        assert_eq!(labels(&c)[..2], ["asc", "desc"]);
        // Naming an alias: nothing.
        assert_eq!(
            at("select id as |", &SQLITE, Some(&cat)).place,
            Place::Nothing
        );
        // A view's body starts a query.
        assert_eq!(
            at("create view v as |", &SQLITE, Some(&cat)).place,
            Place::Start
        );
    }

    #[test]
    fn a_join_s_condition_from_a_foreign_key() {
        let cat = shop();
        let c = at(
            "select * from orders o join customers c on |",
            &SQLITE,
            Some(&cat),
        );
        assert_eq!(c.items[0].label, "c.id = o.customer_id");
        assert_eq!(c.items[0].kind, ItemKind::Join);
        let c = at("select * from customers join |", &SQLITE, Some(&cat));
        assert_eq!(
            c.items[0].insert,
            "orders on orders.customer_id = customers.id"
        );
        assert_eq!(c.items[0].filter, "orders");
        let c = at("select * from customers join or|", &SQLITE, Some(&cat));
        assert_eq!(
            c.items[0].insert,
            "orders on orders.customer_id = customers.id"
        );
    }

    #[test]
    fn a_join_offers_a_table_outside_the_search_path_with_its_schema() {
        // PostgreSQL: `shop` is loaded and not on the search path.
        let mut cat = shop();
        cat.schemas[0].name = "shop".into();
        cat.schemas[0].current = false;
        for fk in &mut cat.schemas[0].tables[1].foreign_keys {
            fk.schema = Some("shop".into());
        }
        cat.schemas.push(Schema {
            name: "public".into(),
            current: true,
            loaded: true,
            ..Schema::default()
        });
        let pg = Driver::Postgresql;
        let c = at("select * from shop.orders o join |", &pg, Some(&cat));
        assert_eq!(
            of_kind(&c, ItemKind::Join),
            ["shop.customers on shop.customers.id = o.customer_id"]
        );
        let c = at("select * from shop.customers c join ord|", &pg, Some(&cat));
        assert_eq!(
            c.items[0].insert,
            "shop.orders on shop.orders.customer_id = c.id"
        );
        // A table of another schema that only shares the name is not tied:
        // a key that names no schema means its own table's.
        cat.schemas[0].tables[1].foreign_keys[0].schema = None;
        cat.schemas[1].tables.push(Table {
            name: "customers".into(),
            columns: vec![col("id", "INTEGER")],
            ..Table::default()
        });
        let c = at("select * from shop.orders o join |", &pg, Some(&cat));
        assert_eq!(
            of_kind(&c, ItemKind::Join),
            ["shop.customers on shop.customers.id = o.customer_id"]
        );
    }

    #[test]
    fn names_are_quoted_only_where_they_need_it() {
        assert_eq!(identifier("orders", &SQLITE), "orders");
        assert_eq!(identifier("Orders", &SQLITE), "Orders");
        assert_eq!(identifier("Orders", &Driver::Postgresql), "\"Orders\"");
        assert_eq!(identifier("order", &SQLITE), "\"order\"");
        assert_eq!(identifier("big table", &SQLITE), "\"big table\"");
        assert_eq!(identifier("a\"b", &SQLITE), "\"a\"\"b\"");
        assert_eq!(identifier("1st", &Driver::Duckdb), "\"1st\"");
        // A quoted name typed so far: the names quoted, no keywords.
        let cat = shop();
        let c = at("select * from \"Bi|", &SQLITE, Some(&cat));
        assert_eq!(c.replace, 14..17);
        assert!(inserts(&c).contains(&"\"Big Table\""));
        assert!(inserts(&c).contains(&"\"customers\""));
        assert!(of_kind(&c, ItemKind::Keyword).is_empty());
        assert_eq!(
            c.items
                .iter()
                .find(|i| i.label == "Big Table")
                .unwrap()
                .filter,
            "\"Big Table\""
        );
    }

    #[test]
    fn postgresql_folds_unquoted_names() {
        let mut cat = shop();
        cat.schemas[0].name = "public".into();
        cat.schemas[0].tables[0].name = "Customers".into();
        let pg = Driver::Postgresql;
        // `customers` is not `"Customers"` in PostgreSQL ...
        let c = at("select c.| from customers c", &pg, Some(&cat));
        assert!(c.items.is_empty());
        let c = at("select c.| from \"Customers\" c", &pg, Some(&cat));
        assert_eq!(labels(&c), ["id", "name", "email"]);
        // ... and is in SQLite.
        let c = at("select c.| from customers c", &SQLITE, Some(&cat));
        assert_eq!(labels(&c), ["id", "name", "email"]);
        // An alias written in capitals is the same alias.
        let c = at("select C.| from orders c", &pg, Some(&cat));
        assert_eq!(labels(&c), ["id", "customer_id", "total"]);
    }

    #[test]
    fn without_a_catalog_keywords_and_the_text_s_own_names() {
        let c = at("select * from |", &SQLITE, None);
        assert_eq!(c.place, Place::Table);
        assert!(c.items.is_empty());
        let c = at(
            "with t(a, b) as (select 1, 2) select | from t",
            &SQLITE,
            None,
        );
        assert_eq!(&labels(&c)[..2], &["a", "b"]);
        assert!(labels(&c).contains(&"case"));
    }

    #[test]
    fn the_statement_at_the_caret_alone() {
        let cat = shop();
        let text = "select * from customers;\nselect | from orders;\nselect 1 from x";
        let c = at(text, &SQLITE, Some(&cat));
        assert_eq!(&labels(&c)[..3], &["id", "customer_id", "total"]);
        assert!(!labels(&c).contains(&"email"));
        // Right after a `;`: a new statement.
        assert_eq!(at("select 1;|", &SQLITE, Some(&cat)).place, Place::Start);
        assert_eq!(at("select 1; |", &SQLITE, Some(&cat)).place, Place::Start);
    }

    #[test]
    fn duckdb_names_a_database_s_table_by_two_parts() {
        let cat = Catalog {
            schemas: vec![
                Schema {
                    database: Some("memory".into()),
                    name: "main".into(),
                    current: true,
                    loaded: true,
                    tables: vec![Table {
                        name: "t".into(),
                        columns: vec![col("a", "INTEGER")],
                        ..Table::default()
                    }],
                    ..Schema::default()
                },
                Schema {
                    database: Some("shop".into()),
                    name: "main".into(),
                    loaded: true,
                    tables: vec![Table {
                        name: "items".into(),
                        columns: vec![col("sku", "VARCHAR")],
                        ..Table::default()
                    }],
                    ..Schema::default()
                },
            ],
        };
        let duck = Driver::Duckdb;
        let c = at("select * from shop.|", &duck, Some(&cat));
        assert!(labels(&c).contains(&"items"));
        let c = at("select i.| from shop.items i", &duck, Some(&cat));
        assert_eq!(labels(&c), ["sku"]);
        let c = at("select i.| from shop.main.items i", &duck, Some(&cat));
        assert_eq!(labels(&c), ["sku"]);
    }

    #[test]
    fn half_typed_text_never_panics() {
        let cat = shop();
        let text = "with a as (select * from orders o join customers c on o.customer_id = c.id \
                    where \"x' and [y or `z) select a.* , (select 1 from \"Big Table\" b) \
                    from a, archive.old_orders x where x.id in (1,2,$$q$$) order by 1; \
                    insert into orders (id, total) values (1, 2) returning *; update orders set ";
        for driver in [Driver::Sqlite, Driver::Postgresql, Driver::Duckdb] {
            for caret in 0..=text.chars().count() {
                let _ = complete(
                    text,
                    caret,
                    Context {
                        driver: &driver,
                        catalog: Some(&cat),
                    },
                );
            }
        }
    }
}
