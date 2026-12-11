//! SQL's outline: the objects a script creates (`CREATE TABLE`, `VIEW`,
//! `MATERIALIZED VIEW`, `INDEX`, `FUNCTION`, `PROCEDURE`, `TRIGGER`,
//! `TYPE`, `SCHEMA`, `SEQUENCE`), a table's columns under it.
//!
//! The grammar is one for every dialect and parses much valid SQL with
//! errors, and an error may swallow the statements after it (DuckDB's
//! `COPY t TO 'x' (FORMAT parquet);` takes the `CREATE VIEW` that follows
//! into its `ERROR` node). So what has an error at a script's top is cut
//! into its statements at the `;`s outside strings, comments and dollar
//! quotes, and each is parsed again on its own (in place: the same bytes
//! and rows); a
//! statement that still fails gives the name after its `CREATE … <kind>`
//! from the tokens the parser kept.

use crate::structure::grammar;
use crate::symbols::{Symbol, SymbolKind};
use crate::Language;
use std::ops::Range;
use tree_sitter::{Node, Parser, Point};

fn text_of(node: Node<'_>, text: &str) -> String {
    text.get(node.byte_range()).unwrap_or("").to_string()
}

fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a `create_*` node makes.
fn create_kind(kind: &str) -> Option<SymbolKind> {
    Some(match kind {
        "create_table" => SymbolKind::Struct,
        "create_view" | "create_materialized_view" => SymbolKind::Type,
        "create_index" => SymbolKind::Key,
        "create_function" | "create_procedure" | "create_trigger" => SymbolKind::Function,
        "create_type" => SymbolKind::Type,
        "create_schema" => SymbolKind::Module,
        "create_sequence" => SymbolKind::Constant,
        _ => return None,
    })
}

/// What the keyword after `CREATE` (and its modifiers) makes, for a
/// statement the grammar could not parse.
fn keyword_kind(kind: &str) -> Option<SymbolKind> {
    Some(match kind {
        "keyword_table" => SymbolKind::Struct,
        "keyword_view" => SymbolKind::Type,
        "keyword_index" => SymbolKind::Key,
        "keyword_function" | "keyword_procedure" | "keyword_trigger" => SymbolKind::Function,
        "keyword_type" => SymbolKind::Type,
        "keyword_schema" => SymbolKind::Module,
        "keyword_sequence" => SymbolKind::Constant,
        _ => return None,
    })
}

#[allow(clippy::too_many_arguments)]
fn push(
    out: &mut Vec<Symbol>,
    name: Node<'_>,
    signature: Option<String>,
    kind: SymbolKind,
    item: Node<'_>,
    depth: usize,
    container: Option<&str>,
    text: &str,
) {
    let name_text = squeeze(&text_of(name, text));
    if name_text.is_empty() {
        return;
    }
    out.push(Symbol {
        signature: signature.unwrap_or_else(|| name_text.clone()),
        name: name_text,
        kind,
        range: name.byte_range(),
        row: item.start_position().row,
        start: item.start_byte(),
        end: item.end_byte(),
        depth,
        container: container.map(str::to_string),
        shows: crate::symbols::Shows::ALL,
        crumb: crate::symbols::Crumb::Name,
    });
}

/// The symbols under `node` (a `program`, or a statement's container).
/// `split`: whether the children with an error here (an `ERROR`, or a
/// statement with one inside: the grammar's recovery may have joined two)
/// are cut into statements, each parsed again on its own.
pub(crate) fn walk(node: Node<'_>, text: &str, split: bool, out: &mut Vec<Symbol>) {
    // The bytes of the run of broken children not yet cut.
    let mut broken: Option<Range<usize>> = None;
    let flush = |broken: &mut Option<Range<usize>>, out: &mut Vec<Symbol>| {
        if let Some(range) = broken.take() {
            for piece in statements(text, range) {
                reparse(text, piece, out);
            }
        }
    };
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let kind = child.kind();
        if matches!(kind, "comment" | "marginalia") {
            continue;
        }
        if split && child.has_error() {
            let range = child.byte_range();
            broken = Some(broken.map_or(range.clone(), |b| b.start..range.end));
            continue;
        }
        flush(&mut broken, out);
        if let Some(symbol_kind) = create_kind(kind) {
            create(child, symbol_kind, text, out);
        } else if matches!(kind, "statement" | "transaction" | "block") {
            walk(child, text, split, out);
        } else if child.is_error() {
            from_tokens(child, text, out);
        }
    }
    flush(&mut broken, out);
}

/// One parsed `CREATE`.
fn create(item: Node<'_>, kind: SymbolKind, text: &str, out: &mut Vec<Symbol>) {
    let mut cursor = item.walk();
    let name = match item.kind() {
        // The index's name is the grammar's `column` field.
        "create_index" => item.child_by_field_name("column"),
        "create_schema" => item
            .named_children(&mut cursor)
            .find(|c| c.kind() == "identifier"),
        _ => item
            .named_children(&mut cursor)
            .find(|c| c.kind() == "object_reference"),
    };
    let Some(name) = name else {
        return;
    };
    let signature = match item.kind() {
        "create_function" | "create_procedure" => {
            let mut cursor = item.walk();
            let arguments = item
                .named_children(&mut cursor)
                .find(|c| c.kind() == "function_arguments")
                .map(|a| squeeze(&text_of(a, text)))
                .unwrap_or_default();
            Some(format!("{}{arguments}", squeeze(&text_of(name, text))))
        }
        _ => None,
    };
    push(out, name, signature, kind, item, 0, None, text);
    if item.kind() != "create_table" {
        return;
    }
    let table = squeeze(&text_of(name, text));
    let mut cursor = item.walk();
    let Some(columns) = item
        .named_children(&mut cursor)
        .find(|c| c.kind() == "column_definitions")
    else {
        return;
    };
    let mut cursor = columns.walk();
    for column in columns.named_children(&mut cursor) {
        if column.kind() != "column_definition" {
            continue;
        }
        let Some(name) = column.child_by_field_name("name") else {
            continue;
        };
        let signature = column
            .child_by_field_name("type")
            .or_else(|| column.child_by_field_name("custom_type"))
            .map(|t| {
                format!(
                    "{} {}",
                    squeeze(&text_of(name, text)),
                    squeeze(&text_of(t, text))
                )
            });
        push(
            out,
            name,
            signature,
            SymbolKind::Field,
            column,
            1,
            Some(&table),
            text,
        );
    }
}

/// A statement the grammar could not parse: the name after `CREATE`, its
/// modifiers (`OR REPLACE`, `TEMP`, `UNIQUE`, `VIRTUAL`, …) and its kind's
/// keyword, from the tokens the parser kept in the `ERROR` node.
fn from_tokens(error: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    // `CREATE` seen, then the kind once its keyword is.
    let mut at: Option<(Node<'_>, Option<SymbolKind>)> = None;
    let mut cursor = error.walk();
    for token in error.named_children(&mut cursor) {
        let kind = token.kind();
        if kind == "keyword_create" {
            at = Some((token, None));
            continue;
        }
        let Some((create, made)) = at else {
            if token.is_error() {
                from_tokens(token, text, out);
            }
            continue;
        };
        match made {
            // A word the grammar does not know (`VIRTUAL`) is an `ERROR`.
            None if token.is_error() => {}
            None if kind.starts_with("keyword_") => {
                // `IF NOT EXISTS` and the modifiers come before or after
                // the kind's keyword; `ON` (an index without a name) ends it.
                at = Some((create, keyword_kind(kind)));
            }
            Some(_) if kind.starts_with("keyword_") && kind != "keyword_on" => {}
            Some(made) if matches!(kind, "object_reference" | "identifier" | "column") => {
                out.push(Symbol {
                    signature: squeeze(&text_of(token, text)),
                    name: squeeze(&text_of(token, text)),
                    kind: made,
                    range: token.byte_range(),
                    row: create.start_position().row,
                    start: create.start_byte(),
                    end: create.end_byte(),
                    depth: 0,
                    container: None,
                    shows: crate::symbols::Shows::ALL,
                    crumb: crate::symbols::Crumb::Name,
                });
                at = None;
            }
            _ => at = None,
        }
    }
}

/// `range` of `text` parsed again on its own, its bytes and rows where
/// they are in `text`.
fn reparse(text: &str, range: Range<usize>, out: &mut Vec<Symbol>) {
    let mut parser = Parser::new();
    let Some(grammar) = grammar(Language::Sql) else {
        return;
    };
    if parser.set_language(&grammar).is_err() {
        return;
    }
    let included = tree_sitter::Range {
        start_byte: range.start,
        end_byte: range.end,
        start_point: point(text, range.start),
        end_point: point(text, range.end),
    };
    if parser.set_included_ranges(&[included]).is_err() {
        return;
    }
    if let Some(tree) = parser.parse(text, None) {
        walk(tree.root_node(), text, false, out);
    }
}

fn point(text: &str, byte: usize) -> Point {
    let line = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    Point::new(text[..byte].matches('\n').count(), byte - line)
}

/// The statements in `range` of `text`: cut after each `;` outside a
/// string (`'…'`), a quoted name (`"…"`), a comment (`--`, `/* */`) and a
/// dollar-quoted body (`$$ … $$`, `$tag$ … $tag$`), blank ones left out.
pub(crate) fn statements(text: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut start = range.start;
    let mut i = range.start;
    let cut = |from: usize, to: usize, out: &mut Vec<Range<usize>>| {
        if !text[from..to].trim().is_empty() {
            out.push(from..to);
        }
    };
    // From byte `from`, the end of `close` (or of the range).
    let past = |from: usize, close: &str| -> usize {
        text[from..range.end]
            .find(close)
            .map_or(range.end, |e| from + e + close.len())
    };
    while i < range.end {
        let rest = &text[i..range.end];
        i = match bytes[i] {
            b'\'' => past(i + 1, "'"),
            b'"' => past(i + 1, "\""),
            b'-' if rest.starts_with("--") => past(i + 2, "\n"),
            b'/' if rest.starts_with("/*") => past(i + 2, "*/"),
            b'$' => match dollar_tag(rest) {
                // Not after a name's char: `a$b$` is a name.
                Some(tag) if i == 0 || !is_word(bytes[i - 1]) => past(i + tag.len(), tag),
                _ => i + 1,
            },
            b';' => {
                cut(start, i + 1, &mut out);
                start = i + 1;
                i + 1
            }
            _ => i + 1,
        };
    }
    cut(start, range.end, &mut out);
    out
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// The `$tag$` `rest` starts with (`$$` too); not `$1`, a parameter.
fn dollar_tag(rest: &str) -> Option<&str> {
    let body = &rest[1..];
    let end = body.find('$')?;
    let tag = &body[..end];
    let first = tag.bytes().next();
    let ok = first.is_none_or(|b| b.is_ascii_alphabetic() || b == b'_')
        && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    ok.then(|| &rest[..end + 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(text: &str) -> Vec<&str> {
        statements(text, 0..text.len())
            .into_iter()
            .map(|r| text[r].trim())
            .collect()
    }

    #[test]
    fn a_script_is_cut_at_the_semicolons_outside_quotes_and_comments() {
        assert_eq!(
            pieces("SELECT 1; SELECT ';' -- ;\n; /* ; */ SELECT \"a;b\";\n\n"),
            ["SELECT 1;", "SELECT ';' -- ;\n;", "/* ; */ SELECT \"a;b\";"]
        );
        let body = "CREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql;";
        assert_eq!(pieces(&format!("{body}\nSELECT 2")), [body, "SELECT 2"]);
        let tagged = "DO $x$ BEGIN PERFORM 1; END $x$;";
        assert_eq!(pieces(tagged), [tagged]);
        // A parameter is no dollar quote.
        assert_eq!(
            pieces("SELECT $1; SELECT $2;"),
            ["SELECT $1;", "SELECT $2;"]
        );
        // Left open, a quote runs to the end.
        assert_eq!(pieces("SELECT 'a; b"), ["SELECT 'a; b"]);
        assert_eq!(dollar_tag("$$ x"), Some("$$"));
        assert_eq!(dollar_tag("$body$ x"), Some("$body$"));
        assert_eq!(dollar_tag("$1 x"), None);
    }
}

// The grammar's own reading: only where it is compiled in.
#[cfg(all(test, feature = "sql"))]
mod corpus {
    use crate::{Language, SyntaxTree};

    /// Valid SQL of the three dialects the database tools speak, and
    /// whether the grammar parses each without an error (tree-sitter-sequel
    /// 0.3.13). What fails is why SQL's syntax errors are not problems
    /// ([`Language::reports_syntax_errors`]); a grammar update that changes
    /// a row shows here.
    pub(crate) const CORPUS: &[(&str, &str, bool)] = &[
        ("any", "SELECT 1;", true),
        ("any", "WITH c AS (SELECT id FROM t) SELECT * FROM c ORDER BY id DESC LIMIT 10;", true),
        ("any", "UPDATE t SET a = 1 WHERE b IS NULL;", true),
        ("any", "DELETE FROM t WHERE a IN (1, 2);", true),
        ("any", "ALTER TABLE t ADD COLUMN c text;", true),
        ("any", "DROP TABLE IF EXISTS t;", true),
        ("any", "CREATE TABLE users (\n  id integer PRIMARY KEY,\n  name text NOT NULL\n);", true),
        ("any", "CREATE VIEW v AS SELECT * FROM users;", true),
        ("any", "CREATE UNIQUE INDEX IF NOT EXISTS i2 ON s.users (name);", true),
        ("any", "SELECT CASE WHEN a > 1 THEN 'x' ELSE 'y' END FROM t;", true),
        ("any", "BEGIN; COMMIT;", true),
        ("postgres", "CREATE FUNCTION add(a integer, b integer) RETURNS integer AS $$\n  SELECT a + b;\n$$ LANGUAGE sql;", true),
        ("postgres", "CREATE OR REPLACE FUNCTION f() RETURNS trigger AS $body$\nBEGIN\n  NEW.updated := now();\n  RETURN NEW;\nEND;\n$body$ LANGUAGE plpgsql;", false),
        ("postgres", "SELECT '1'::int, x::text FROM t;", true),
        ("postgres", "SELECT data->>'name', tags[1] FROM t WHERE name ILIKE 'a%';", true),
        ("postgres", "CREATE TABLE p (id serial PRIMARY KEY, j jsonb DEFAULT '{}'::jsonb, created timestamptz DEFAULT now());", true),
        ("postgres", "INSERT INTO t (a, b) VALUES (1, 'x') ON CONFLICT (a) DO UPDATE SET b = excluded.b RETURNING id;", false),
        ("postgres", "DO $$ BEGIN RAISE NOTICE 'hi'; END $$;", false),
        ("postgres", "CREATE TYPE mood AS ENUM ('sad', 'ok');", true),
        ("postgres", "CREATE MATERIALIZED VIEW mv AS SELECT 1;", true),
        ("postgres", "CREATE TRIGGER tr BEFORE INSERT ON users FOR EACH ROW EXECUTE FUNCTION f();", true),
        ("postgres", "COPY t FROM STDIN WITH CSV HEADER;", false),
        ("postgres", "EXPLAIN ANALYZE SELECT * FROM t;", true),
        ("sqlite", "PRAGMA foreign_keys = ON;", false),
        ("sqlite", "PRAGMA table_info(users);", false),
        ("sqlite", "CREATE TRIGGER t_upd AFTER UPDATE ON users\nBEGIN\n  UPDATE log SET n = n + 1 WHERE id = NEW.id;\nEND;", false),
        ("sqlite", "INSERT OR REPLACE INTO t VALUES (1);", false),
        ("sqlite", "CREATE TABLE s (id INTEGER PRIMARY KEY AUTOINCREMENT, x TEXT) WITHOUT ROWID;", false),
        ("sqlite", "CREATE VIRTUAL TABLE f USING fts5(body);", false),
        ("sqlite", "ATTACH DATABASE 'other.db' AS other;", false),
        ("sqlite", "VACUUM;", false),
        ("sqlite", "CREATE TEMP TABLE x (a);", false),
        ("duckdb", "FROM users;", false),
        ("duckdb", "FROM users SELECT name WHERE id > 1;", false),
        ("duckdb", "COPY users TO 'out.parquet' (FORMAT parquet);", false),
        ("duckdb", "COPY users FROM 'in.csv' (FORMAT csv, HEADER true);", false),
        ("duckdb", "SELECT * EXCLUDE (a) FROM t;", true),
        ("duckdb", "SELECT * FROM read_parquet('x.parquet');", true),
        ("duckdb", "SELECT * FROM 'data.csv';", false),
        ("duckdb", "CREATE TABLE t AS FROM 'x.csv';", false),
        ("duckdb", "SELECT [1, 2, 3] AS l, {'a': 1} AS s;", false),
        ("duckdb", "INSTALL httpfs; LOAD httpfs;", false),
        ("duckdb", "DESCRIBE t;", false),
        ("duckdb", "SUMMARIZE t;", false),
        ("duckdb", "SELECT a FROM t GROUP BY ALL;", true),
    ];

    #[test]
    fn which_valid_sql_the_grammar_parses_with_errors() {
        let mut wrong = Vec::new();
        for (dialect, sql, clean) in CORPUS {
            let tree = SyntaxTree::parse(Language::Sql, sql).unwrap();
            if tree.tree().root_node().has_error() == *clean {
                wrong.push(format!("{dialect}: {sql}"));
            }
            // Whatever the grammar made of it, no problem is reported.
            assert!(tree.problems().is_empty(), "{sql}");
            assert!(tree.errors().is_empty(), "{sql}");
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        let failing = CORPUS.iter().filter(|(_, _, clean)| !clean).count();
        assert_eq!((failing, CORPUS.len()), (23, 45));
    }

    /// The grammar's errors are still there to be read: only their report
    /// is left out, for SQL and (the web pack, for the same reason: its
    /// corpus is in `markup.rs`) the four markup grammars.
    #[test]
    fn broken_sql_has_errors_in_the_tree_but_no_problems() {
        let tree = SyntaxTree::parse(Language::Sql, "SELECT FROM WHERE (;").unwrap();
        assert!(tree.tree().root_node().has_error());
        assert!(tree.problems().is_empty());
        assert!(!Language::Sql.reports_syntax_errors());
        for language in Language::all() {
            let silent = matches!(
                language,
                Language::Sql
                    | Language::C
                    | Language::Cpp
                    | Language::Html
                    | Language::Css
                    | Language::Scss
                    | Language::Less
                    | Language::Vue
                    | Language::Svelte
                    | Language::Astro
            );
            assert_eq!(language.reports_syntax_errors(), !silent);
        }
    }
}
