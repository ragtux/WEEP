//! A `.sql` text as statements, for the console: where each statement is,
//! which one the caret is in, what a selection holds, and what kind of
//! statement each is.
//!
//! A hand-written lexer per dialect, not a parser: it knows only what can
//! hide a `;` (strings, quoted names, comments, PostgreSQL's dollar quotes,
//! the bodies of SQLite's triggers and of PostgreSQL's `BEGIN ATOMIC`), so a
//! half-typed text splits as well as a finished one. Positions are char
//! offsets, as everywhere in WEEP's text.

use crate::connections::Driver;
use std::ops::Range;

/// What a dialect's lexer knows besides `'strings'`, `"names"`, `--` and
/// `/* */` comments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Dialect {
    /// `` `name` ``
    backticks: bool,
    /// `[name]`
    brackets: bool,
    /// `/* /* */ */`
    nested_comments: bool,
    /// `$$text$$`, `$tag$text$tag$`
    dollar_quotes: bool,
    /// `E'it\'s'`
    escape_strings: bool,
    /// `$` inside a name (`a$b`), so it starts no dollar quote there.
    dollar_in_names: bool,
    /// `CREATE TRIGGER ... BEGIN ...; END`
    trigger_bodies: bool,
    /// `CREATE FUNCTION ... BEGIN ATOMIC ...; END`
    atomic_bodies: bool,
}

fn dialect(driver: &Driver) -> Dialect {
    match driver {
        Driver::Sqlite => Dialect {
            backticks: true,
            brackets: true,
            trigger_bodies: true,
            ..Dialect::default()
        },
        Driver::Postgresql => Dialect {
            nested_comments: true,
            dollar_quotes: true,
            escape_strings: true,
            dollar_in_names: true,
            atomic_bodies: true,
            ..Dialect::default()
        },
        Driver::Duckdb => Dialect {
            nested_comments: true,
            dollar_quotes: true,
            escape_strings: true,
            ..Dialect::default()
        },
        // Standard SQL's quoting only.
        Driver::Other(_) => Dialect::default(),
    }
}

/// Every form of quoting at once, for reading a statement's words without
/// knowing its dialect ([`kind`], [`control`]).
const ANY: Dialect = Dialect {
    backticks: true,
    brackets: true,
    nested_comments: true,
    dollar_quotes: true,
    escape_strings: true,
    dollar_in_names: false,
    trigger_bodies: true,
    atomic_bodies: true,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    Word,
    Semicolon,
    Comment,
    /// Strings, quoted names, numbers, punctuation.
    Other,
}

#[derive(Clone, Copy, Debug)]
struct Token {
    tok: Tok,
    start: usize,
    end: usize,
}

fn name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn name_char(c: char, dialect: Dialect) -> bool {
    c.is_alphanumeric() || c == '_' || (dialect.dollar_in_names && c == '$')
}

/// The end of a quoted run whose opening mark is before `from`: past the
/// closing `quote`, or the text's end when there is none. A doubled quote is
/// one quote; with `backslash`, a backslash escapes the next char.
fn quoted(chars: &[char], from: usize, quote: char, backslash: bool) -> usize {
    let mut at = from;
    while at < chars.len() {
        let c = chars[at];
        if backslash && c == '\\' {
            at += 2;
        } else if c == quote {
            if chars.get(at + 1) == Some(&quote) {
                at += 2;
            } else {
                return at + 1;
            }
        } else {
            at += 1;
        }
    }
    chars.len()
}

/// The end of a block comment that opens at `from`.
fn block_comment(chars: &[char], from: usize, nested: bool) -> usize {
    let mut depth = 1;
    let mut at = from + 2;
    while at < chars.len() {
        if chars[at] == '*' && chars.get(at + 1) == Some(&'/') {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return at;
            }
        } else if nested && chars[at] == '/' && chars.get(at + 1) == Some(&'*') {
            depth += 1;
            at += 2;
        } else {
            at += 1;
        }
    }
    chars.len()
}

/// The last char of a dollar quote's opening tag at `from` (`$$`, `$tag$`),
/// or none where the `$` opens none (`$1`, a lone `$`).
fn dollar_tag(chars: &[char], from: usize) -> Option<usize> {
    let mut at = from + 1;
    if chars.get(at).is_some_and(|c| name_start(*c)) {
        while chars
            .get(at)
            .is_some_and(|c| c.is_alphanumeric() || *c == '_')
        {
            at += 1;
        }
    }
    (chars.get(at) == Some(&'$')).then_some(at)
}

fn tokens(chars: &[char], dialect: Dialect) -> Vec<Token> {
    let mut out = Vec::new();
    let n = chars.len();
    let mut at = 0;
    while at < n {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        let start = at;
        let tok = if c.is_whitespace() {
            at += 1;
            continue;
        } else if c == '-' && next == Some('-') {
            while at < n && chars[at] != '\n' {
                at += 1;
            }
            Tok::Comment
        } else if c == '/' && next == Some('*') {
            at = block_comment(chars, at, dialect.nested_comments);
            Tok::Comment
        } else if c == '\'' {
            at = quoted(chars, at + 1, '\'', false);
            Tok::Other
        } else if dialect.escape_strings && (c == 'E' || c == 'e') && next == Some('\'') {
            at = quoted(chars, at + 2, '\'', true);
            Tok::Other
        } else if c == '"' {
            at = quoted(chars, at + 1, '"', false);
            Tok::Other
        } else if dialect.backticks && c == '`' {
            at = quoted(chars, at + 1, '`', false);
            Tok::Other
        } else if dialect.brackets && c == '[' {
            at = chars[at..]
                .iter()
                .position(|c| *c == ']')
                .map_or(n, |offset| at + offset + 1);
            Tok::Other
        } else if let Some(tag_end) = (dialect.dollar_quotes && c == '$')
            .then(|| dollar_tag(chars, at))
            .flatten()
        {
            let tag = &chars[at..=tag_end];
            at = (tag_end + 1..n)
                .find(|from| chars[*from..].starts_with(tag))
                .map_or(n, |from| from + tag.len());
            Tok::Other
        } else if name_start(c) {
            while at < n && name_char(chars[at], dialect) {
                at += 1;
            }
            Tok::Word
        } else if c.is_ascii_digit() {
            while at < n && (chars[at].is_alphanumeric() || chars[at] == '.' || chars[at] == '_') {
                at += 1;
            }
            Tok::Other
        } else if c == ';' {
            at += 1;
            Tok::Semicolon
        } else {
            at += 1;
            Tok::Other
        };
        out.push(Token {
            tok,
            start,
            end: at,
        });
    }
    out
}

/// A text's tokens in a dialect, for completion and the inspections
/// (`complete`): each one's chars and what it is.
pub(crate) fn lex(chars: &[char], driver: &Driver) -> Vec<(Range<usize>, Tok)> {
    tokens(chars, dialect(driver))
        .into_iter()
        .map(|token| (token.start..token.end, token.tok))
        .collect()
}

fn upper(chars: &[char], token: Token) -> String {
    chars[token.start..token.end]
        .iter()
        .flat_map(|c| c.to_uppercase())
        .collect()
}

/// One statement of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    /// Its chars, without the white space and comments around it and
    /// without the `;` that ends it.
    pub range: Range<usize>,
    /// The same range in bytes, for slicing the text ([`Statement::text`]).
    pub bytes: Range<usize>,
    /// The line `range` starts on, from 0.
    pub line: usize,
    /// The `;` that ends it; none for a last statement without one.
    pub end: Option<usize>,
}

impl Statement {
    /// Its text, as it is sent: without the `;`.
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        source.get(self.bytes.clone()).unwrap_or_default()
    }

    /// Where it stops owning the text after it: past its `;`, or its end.
    pub fn after(&self) -> usize {
        self.end.map_or(self.range.end, |semicolon| semicolon + 1)
    }
}

/// What the splitter knows of the statement it is in.
#[derive(Default)]
struct Current {
    first: Option<usize>,
    last: usize,
    /// The first few words, upper case.
    words: Vec<String>,
    previous: String,
    /// Inside a trigger's or an atomic body: `;` ends no statement.
    depth: usize,
    body_seen: bool,
}

impl Current {
    fn see(&mut self, token: Token) {
        self.first.get_or_insert(token.start);
        self.last = token.end;
    }

    fn word(&mut self, word: String, dialect: Dialect) {
        let is = |index: usize, wanted: &[&str]| {
            self.words
                .get(index)
                .is_some_and(|word| wanted.contains(&word.as_str()))
        };
        let create = is(0, &["CREATE"]);
        let trigger =
            create && (is(1, &["TRIGGER"]) || is(1, &["TEMP", "TEMPORARY"]) && is(2, &["TRIGGER"]));
        if self.depth > 0 {
            match word.as_str() {
                "CASE" => self.depth += 1,
                "END" => self.depth -= 1,
                _ => {}
            }
        } else if !self.body_seen {
            let opens = (dialect.trigger_bodies && trigger && word == "BEGIN")
                || (dialect.atomic_bodies
                    && create
                    && word == "ATOMIC"
                    && self.previous == "BEGIN");
            if opens {
                self.depth = 1;
                self.body_seen = true;
            }
        }
        if self.words.len() < 4 {
            self.words.push(word.clone());
        }
        self.previous = word;
    }
}

/// The text's statements in order. Empty ones (`;;`, a run of comments)
/// are none.
pub fn split(text: &str, driver: &Driver) -> Vec<Statement> {
    split_in(text, dialect(driver))
}

fn split_in(text: &str, dialect: Dialect) -> Vec<Statement> {
    let chars: Vec<char> = text.chars().collect();
    let mut bytes = Vec::with_capacity(chars.len() + 1);
    bytes.extend(text.char_indices().map(|(byte, _)| byte));
    bytes.push(text.len());

    let mut out = Vec::new();
    let mut current = Current::default();
    let mut finish = |current: &Current, end: Option<usize>| {
        if let Some(first) = current.first {
            out.push(Statement {
                range: first..current.last,
                bytes: bytes[first]..bytes[current.last],
                line: 0,
                end,
            });
        }
    };
    for token in tokens(&chars, dialect) {
        match token.tok {
            Tok::Comment => {}
            Tok::Semicolon if current.depth == 0 => {
                finish(&current, Some(token.start));
                current = Current::default();
            }
            Tok::Word => {
                current.see(token);
                // Only a statement's first words and the few that open or
                // close a body are looked at.
                if current.words.len() < 4 || current.depth > 0 || token.end - token.start <= 6 {
                    current.word(upper(&chars, token), dialect);
                }
            }
            Tok::Semicolon | Tok::Other => current.see(token),
        }
    }
    finish(&current, None);

    let mut line = 0;
    let mut counted = 0;
    for statement in &mut out {
        line += chars[counted..statement.range.start]
            .iter()
            .filter(|c| **c == '\n')
            .count();
        counted = statement.range.start;
        statement.line = line;
    }
    out
}

/// The statement the caret is in, as an index into `statements` (the
/// text's [`split`]):
///
/// 1. the one whose text holds the caret, its ends included;
/// 2. else the one before it, while the caret is on the line its `;` (or
///    its end) is on, or on the next line and that line is blank (DataGrip
///    does both);
/// 3. else the next one (a caret in a statement's leading comment, or in
///    blank lines between two statements);
/// 4. else none: past the last statement and the blank line after it.
pub fn at_caret(text: &str, statements: &[Statement], caret: usize) -> Option<usize> {
    if let Some(index) = statements
        .iter()
        .position(|s| s.range.start <= caret && caret <= s.range.end)
    {
        return Some(index);
    }
    if let Some(index) = statements.iter().rposition(|s| s.after() <= caret) {
        let after = statements[index].after();
        let mut chars = text.chars().skip(after);
        let gap: Vec<char> = chars.by_ref().take(caret - after).collect();
        let newlines = gap.iter().filter(|c| **c == '\n').count();
        let blank_line = || {
            let before = gap.iter().rev().copied().take_while(|c| *c != '\n');
            let rest = chars.clone().take_while(|c| *c != '\n');
            before.chain(rest).all(|c| c.is_whitespace())
        };
        if newlines == 0 || (newlines == 1 && blank_line()) {
            return Some(index);
        }
    }
    statements.iter().position(|s| s.range.start >= caret)
}

/// The statements of a selection, which is run exactly as it is: its text
/// split alone, with every range and line still in the whole text's terms.
pub fn in_selection(text: &str, selection: Range<usize>, driver: &Driver) -> Vec<Statement> {
    let byte = |chars: usize| {
        text.char_indices()
            .nth(chars)
            .map_or(text.len(), |(byte, _)| byte)
    };
    let (start, end) = (
        byte(selection.start),
        byte(selection.end.max(selection.start)),
    );
    let line = text[..start].matches('\n').count();
    let mut statements = split(&text[start..end], driver);
    for statement in &mut statements {
        statement.range =
            statement.range.start + selection.start..statement.range.end + selection.start;
        statement.bytes = statement.bytes.start + start..statement.bytes.end + start;
        statement.line += line;
        statement.end = statement.end.map(|end| end + selection.start);
    }
    statements
}

/// What a statement does, by its first words, for the output log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It gives rows: `SELECT`, `VALUES`, `SHOW`, a `WITH` that only reads.
    Reads,
    /// It changes rows: `INSERT`, `UPDATE`, `DELETE`, a `WITH` round one.
    Writes,
    /// It changes what the database holds: `CREATE`, `ALTER`, `DROP`.
    Definition,
    /// `BEGIN`, `COMMIT`, `ROLLBACK`, savepoints.
    Transaction,
    Other,
}

/// A statement's words in upper case, past comments, strings and quoted
/// names, with whether an `=` was among the rest.
fn words(sql: &str) -> (Vec<String>, bool) {
    let chars: Vec<char> = sql.chars().collect();
    let mut equals = false;
    let words = tokens(&chars, ANY)
        .into_iter()
        .filter(|token| {
            equals |= token.tok == Tok::Other && chars[token.start] == '=';
            token.tok == Tok::Word
        })
        .map(|token| upper(&chars, token))
        .collect();
    (words, equals)
}

/// What the statement does, by its first keyword (a `WITH` by whether a
/// write is in it). Leading comments are passed over.
pub fn kind(sql: &str) -> Kind {
    let (words, equals) = words(sql);
    let first = words.first().map_or("", String::as_str);
    let second = words.get(1).map_or("", String::as_str);
    match first {
        "WITH" => {
            if words
                .iter()
                .any(|word| matches!(word.as_str(), "INSERT" | "UPDATE" | "DELETE" | "MERGE"))
            {
                Kind::Writes
            } else {
                Kind::Reads
            }
        }
        "SELECT" | "TABLE" | "VALUES" | "SHOW" | "EXPLAIN" | "DESCRIBE" | "DESC" | "SUMMARIZE"
        | "FROM" => Kind::Reads,
        // `PRAGMA user_version = 3` sets; `PRAGMA table_info(t)` reads.
        "PRAGMA" if equals => Kind::Other,
        "PRAGMA" => Kind::Reads,
        "INSERT" | "UPDATE" | "DELETE" | "REPLACE" | "MERGE" | "UPSERT" | "TRUNCATE" => {
            Kind::Writes
        }
        "CREATE" | "ALTER" | "DROP" | "COMMENT" | "RENAME" => Kind::Definition,
        "START" if second == "TRANSACTION" => Kind::Transaction,
        "BEGIN" | "COMMIT" | "END" | "ROLLBACK" | "ABORT" | "SAVEPOINT" | "RELEASE" => {
            Kind::Transaction
        }
        _ => Kind::Other,
    }
}

/// Whether the catalog is to be read again after the statement: it changed
/// what the database holds ([`Kind::Definition`]), which databases the
/// session has (`ATTACH`, `DETACH`) or which one is current (`USE`).
pub fn reshapes(sql: &str) -> bool {
    let (words, _) = words(sql);
    let first = words.first().map_or("", String::as_str);
    kind(sql) == Kind::Definition || matches!(first, "ATTACH" | "DETACH" | "USE")
}

/// What a transaction statement does to the transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// `BEGIN`, `START TRANSACTION`.
    Begin,
    /// `COMMIT`, `END`.
    Commit,
    /// `ROLLBACK`, `ABORT`.
    Rollback,
    /// `ROLLBACK TO SAVEPOINT`: the transaction goes on, a failed one too.
    RollbackTo,
    /// `SAVEPOINT`, `RELEASE`, `COMMIT AND CHAIN`: it stays open.
    Within,
}

/// The statement's effect on the transaction, when it is a transaction
/// statement.
pub fn control(sql: &str) -> Option<Control> {
    let (words, _) = words(sql);
    let has = |wanted: &str| words.iter().skip(1).any(|word| word == wanted);
    let chained = has("CHAIN") && !has("NO");
    Some(match words.first()?.as_str() {
        "BEGIN" => Control::Begin,
        "START" if words.get(1).is_some_and(|word| word == "TRANSACTION") => Control::Begin,
        "COMMIT" | "END" if chained => Control::Within,
        "COMMIT" | "END" => Control::Commit,
        "ROLLBACK" | "ABORT" if has("TO") => Control::RollbackTo,
        "ROLLBACK" | "ABORT" if chained => Control::Within,
        "ROLLBACK" | "ABORT" => Control::Rollback,
        "SAVEPOINT" | "RELEASE" => Control::Within,
        _ => return None,
    })
}

/// Whether manual transaction mode opens a transaction before the
/// statement: not for a transaction statement, nor for one the database
/// refuses inside a transaction (`VACUUM`; SQLite's `ATTACH` and `DETACH`;
/// PostgreSQL's `CREATE DATABASE`, `ALTER SYSTEM`, anything `CONCURRENTLY`).
pub fn needs_transaction(sql: &str, driver: &Driver) -> bool {
    let (words, _) = words(sql);
    let first = words.first().map_or("", String::as_str);
    let second = words.get(1).map_or("", String::as_str);
    if first.is_empty() || kind(sql) == Kind::Transaction || first == "VACUUM" {
        return false;
    }
    match driver {
        Driver::Sqlite => !matches!(first, "ATTACH" | "DETACH"),
        Driver::Postgresql => {
            let outside = matches!(
                (first, second),
                ("CREATE" | "DROP", "DATABASE" | "TABLESPACE")
                    | ("ALTER", "SYSTEM")
                    | ("REINDEX", "DATABASE" | "SYSTEM")
            );
            !outside && !words.iter().any(|word| word == "CONCURRENTLY")
        }
        _ => true,
    }
}

/// Which way a PostgreSQL `COPY` moves its data through the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientCopy {
    /// `COPY ... FROM STDIN`: the server waits for the rows after the
    /// statement.
    In,
    /// `COPY ... TO STDOUT`: the server answers with the rows as copy data.
    Out,
}

/// Whether one of the text's statements is a PostgreSQL `COPY` to or from
/// the client (`FROM STDIN`, `TO STDOUT`), the first that is. Such a
/// statement turns the connection to the copy protocol, which a session that
/// only sends statements cannot speak: the server would wait for rows that
/// never come. A `COPY` to or from a file or a program on the server is not
/// one, nor is `stdin` as a name inside a bracketed query.
pub fn client_copy(sql: &str) -> Option<ClientCopy> {
    let driver = Driver::Postgresql;
    split(sql, &driver).iter().find_map(|statement| {
        let chars: Vec<char> = statement.text(sql).chars().collect();
        let mut tokens = tokens(&chars, dialect(&driver))
            .into_iter()
            .filter(|token| token.tok != Tok::Comment);
        let first = tokens.next()?;
        if first.tok != Tok::Word || upper(&chars, first) != "COPY" {
            return None;
        }
        let mut depth = 0usize;
        let mut before = String::new();
        for token in tokens {
            match token.tok {
                Tok::Word if depth == 0 => {
                    let word = upper(&chars, token);
                    match (before.as_str(), word.as_str()) {
                        ("FROM", "STDIN") => return Some(ClientCopy::In),
                        ("TO", "STDOUT") => return Some(ClientCopy::Out),
                        _ => before = word,
                    }
                }
                Tok::Other => {
                    match chars[token.start] {
                        '(' => depth += 1,
                        ')' => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                    before.clear();
                }
                _ => {}
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_through_the_client_is_told_from_one_on_the_server() {
        assert_eq!(client_copy("copy t from stdin"), Some(ClientCopy::In));
        assert_eq!(
            client_copy("COPY shop.t (a, b) FROM STDIN WITH (FORMAT csv)"),
            Some(ClientCopy::In)
        );
        assert_eq!(client_copy("copy t to stdout"), Some(ClientCopy::Out));
        assert_eq!(
            client_copy("/* dump */ copy (select a from t) TO\n  STDOUT with csv header;"),
            Some(ClientCopy::Out)
        );
        // Among other statements.
        assert_eq!(
            client_copy("set search_path = shop; copy t to stdout; select 1"),
            Some(ClientCopy::Out)
        );
        // A file or a program on the server is the server's own business.
        assert_eq!(client_copy("copy t from '/tmp/stdin'"), None);
        assert_eq!(client_copy("copy t to program 'gzip > stdout'"), None);
        // Names and strings that only look like it.
        assert_eq!(
            client_copy("copy (select a from stdin) to '/tmp/out'"),
            None
        );
        assert_eq!(client_copy("copy t from \"stdin\""), None);
        assert_eq!(client_copy("select 'copy t from stdin'"), None);
        assert_eq!(client_copy("select stdin from copy"), None);
        assert_eq!(client_copy("do $$ begin copy t from stdin; end $$"), None);
        assert_eq!(client_copy(""), None);
        assert_eq!(client_copy("copy"), None);
    }

    fn texts(text: &str, driver: &Driver) -> Vec<String> {
        split(text, driver)
            .iter()
            .map(|s| s.text(text).to_string())
            .collect()
    }

    const ALL: [Driver; 3] = [Driver::Sqlite, Driver::Postgresql, Driver::Duckdb];

    #[test]
    fn a_semicolon_ends_a_statement() {
        for driver in &ALL {
            assert_eq!(
                texts("select 1; select 2;\n\nselect 3", driver),
                ["select 1", "select 2", "select 3"]
            );
            assert_eq!(texts(";;  ;\n", driver), Vec::<String>::new());
            assert_eq!(texts("", driver), Vec::<String>::new());
        }
    }

    #[test]
    fn a_statement_is_trimmed_of_comments_and_space_round_it() {
        let text = "-- first\n/* note */  select 1 -- why\n ;\n-- trailing\n";
        let statements = split(text, &Driver::Sqlite);
        assert_eq!(statements.len(), 1);
        assert_eq!(statements[0].text(text), "select 1");
        assert_eq!(statements[0].line, 1);
        assert_eq!(statements[0].end, Some(text.find(';').unwrap()));
        // A comment inside stays.
        assert_eq!(
            texts("select /* a; b */ 1;", &Driver::Sqlite),
            ["select /* a; b */ 1"]
        );
    }

    #[test]
    fn ranges_are_chars_and_bytes_are_bytes() {
        let text = "select 'ü€';\nselect 2";
        let statements = split(text, &Driver::Postgresql);
        assert_eq!(statements[0].range, 0..11);
        assert_eq!(statements[0].bytes, 0..14);
        assert_eq!(statements[0].end, Some(11));
        assert_eq!(statements[1].range, 13..21);
        assert_eq!(statements[1].line, 1);
        assert_eq!(statements[1].text(text), "select 2");
    }

    #[test]
    fn strings_and_quoted_names_hide_semicolons() {
        for driver in &ALL {
            assert_eq!(
                texts("select 'a;b', 'it''s;', \"x;y\"; select 2", driver),
                ["select 'a;b', 'it''s;', \"x;y\"", "select 2"]
            );
        }
        assert_eq!(
            texts("select `a;b`, [c;d]; select 2", &Driver::Sqlite),
            ["select `a;b`, [c;d]", "select 2"]
        );
        // PostgreSQL has no bracketed names: `[` is a subscript.
        assert_eq!(
            texts("select a[1]; select ']'", &Driver::Postgresql),
            ["select a[1]", "select ']'"]
        );
    }

    #[test]
    fn escape_strings_take_backslashes() {
        let text = r"select E'it\'s; here'; select 'a\'; select 3";
        assert_eq!(
            texts(text, &Driver::Postgresql),
            [r"select E'it\'s; here'", r"select 'a\'", "select 3"]
        );
        // SQLite has none: `E` is a name and the backslash is plain.
        assert_eq!(
            texts(r"select e'a\'; select 2", &Driver::Sqlite),
            [r"select e'a\'", "select 2"]
        );
        // A name ending in e is no escape string's start.
        assert_eq!(
            texts(r"select type'\'; select 2", &Driver::Postgresql),
            [r"select type'\'", "select 2"]
        );
    }

    #[test]
    fn comments_hide_semicolons_and_nest_where_the_dialect_nests_them() {
        let text = "select 1 /* a /* b; */ c; */; select 2";
        assert_eq!(texts(text, &Driver::Postgresql), ["select 1", "select 2"]);
        assert_eq!(texts(text, &Driver::Duckdb), ["select 1", "select 2"]);
        // SQLite's ends at the first `*/`.
        assert_eq!(
            texts(text, &Driver::Sqlite),
            ["select 1 /* a /* b; */ c", "*/", "select 2"]
        );
        assert_eq!(
            texts("select 1 -- a; b\n; select 2", &Driver::Sqlite),
            ["select 1", "select 2"]
        );
    }

    #[test]
    fn dollar_quotes_hide_semicolons() {
        let text =
            "create function f() returns int as $$ begin; return 1; end $$ language plpgsql;\n\
                    do $body$ begin raise notice 'x;$$'; end $body$;\n\
                    select $1, a$b from t; select 2";
        assert_eq!(
            texts(text, &Driver::Postgresql),
            [
                "create function f() returns int as $$ begin; return 1; end $$ language plpgsql",
                "do $body$ begin raise notice 'x;$$'; end $body$",
                "select $1, a$b from t",
                "select 2"
            ]
        );
        assert_eq!(
            texts("select $$a;b$$; select 2", &Driver::Duckdb),
            ["select $$a;b$$", "select 2"]
        );
    }

    #[test]
    fn a_sqlite_trigger_keeps_its_body() {
        let text = "CREATE TRIGGER t AFTER INSERT ON a BEGIN\n\
                    \x20 INSERT INTO log VALUES (new.id);\n\
                    \x20 UPDATE a SET n = CASE WHEN n > 1 THEN 0 ELSE n END;\n\
                    END;\n\
                    create temp trigger u before delete on a begin select 1; end; select 2";
        let statements = texts(text, &Driver::Sqlite);
        assert_eq!(statements.len(), 3, "{statements:?}");
        assert!(
            statements[0].ends_with("ELSE n END;\nEND"),
            "{statements:?}"
        );
        assert_eq!(
            statements[1],
            "create temp trigger u before delete on a begin select 1; end"
        );
        assert_eq!(statements[2], "select 2");
        // A transaction's BEGIN is no body.
        assert_eq!(
            texts("begin; insert into a values (1); end;", &Driver::Sqlite),
            ["begin", "insert into a values (1)", "end"]
        );
    }

    #[test]
    fn a_postgres_atomic_body_is_one_statement() {
        let text = "create function f() returns int language sql begin atomic select 1; select 2; end; select 3";
        assert_eq!(
            texts(text, &Driver::Postgresql),
            [
                "create function f() returns int language sql begin atomic select 1; select 2; end",
                "select 3"
            ]
        );
    }

    #[test]
    fn the_caret_finds_its_statement() {
        // Lines: 0 `select 1;  -- one`, 1 blank, 2 blank, 3 `-- next`,
        // 4 `select 2;`, 5 blank, 6 blank.
        let text = "select 1;  -- one\n\n\n-- next\nselect 2;\n\n";
        let statements = split(text, &Driver::Sqlite);
        let at = |caret| at_caret(text, &statements, caret);
        let offset = |needle: &str| text.find(needle).unwrap();
        // Inside, at either end, after the `;` on the same line.
        assert_eq!(at(0), Some(0));
        assert_eq!(at(8), Some(0));
        assert_eq!(at(9), Some(0));
        assert_eq!(at(offset("-- one") + 3), Some(0));
        // The blank line right after it.
        assert_eq!(at(offset("\n\n") + 1), Some(0));
        // The second blank line: the next statement.
        assert_eq!(at(offset("\n\n") + 2), Some(1));
        // In the next statement's leading comment.
        assert_eq!(at(offset("-- next") + 2), Some(1));
        assert_eq!(at(offset("select 2")), Some(1));
        // After the last one: its line, then the blank line after it.
        assert_eq!(at(offset("select 2") + 9), Some(1));
        assert_eq!(at(text.len() - 1), Some(1));
        // A line later, nothing.
        assert_eq!(at(text.len()), None);
        // Two statements on a line: the one after its `;` wins its start.
        let text = "select 1;select 2";
        let statements = split(text, &Driver::Sqlite);
        assert_eq!(at_caret(text, &statements, 9), Some(1));
        assert_eq!(at_caret(text, &statements, 8), Some(0));
        // Before the first.
        let text = "\n\n  select 1";
        let statements = split(text, &Driver::Sqlite);
        assert_eq!(at_caret(text, &statements, 0), Some(0));
        assert_eq!(at_caret("", &[], 0), None);
    }

    #[test]
    fn a_selection_is_split_alone_in_the_whole_texts_terms() {
        let text = "select 0;\nselect 'é'; select 2; select 3";
        let start = text.chars().position(|c| c == 'é').unwrap() + 3;
        let end = text.chars().count() - 7;
        let statements = in_selection(text, start..end, &Driver::Sqlite);
        let texts: Vec<&str> = statements.iter().map(|s| s.text(text)).collect();
        assert_eq!(texts, ["select 2", "s"]);
        assert_eq!(statements[0].line, 1);
        let chars: Vec<char> = text.chars().collect();
        let range = statements[0].range.clone();
        assert_eq!(chars[range].iter().collect::<String>(), "select 2");
        // An empty or reversed one holds nothing.
        assert!(in_selection(text, 4..4, &Driver::Sqlite).is_empty());
        #[allow(clippy::reversed_empty_ranges)]
        let reversed = 6..2;
        assert!(in_selection(text, reversed, &Driver::Sqlite).is_empty());
        assert_eq!(in_selection(text, 0..1000, &Driver::Sqlite).len(), 4);
    }

    #[test]
    fn a_statement_is_known_by_its_first_words() {
        assert_eq!(kind("-- c\n/* d */ SELECT 1"), Kind::Reads);
        assert_eq!(kind("with x as (select 1) select * from x"), Kind::Reads);
        assert_eq!(
            kind("WITH gone AS (DELETE FROM t RETURNING *) SELECT * FROM gone"),
            Kind::Writes
        );
        assert_eq!(kind("with x as (select 'delete') select 1"), Kind::Reads);
        assert_eq!(kind("from 'a.csv'"), Kind::Reads);
        assert_eq!(kind("pragma table_info(t)"), Kind::Reads);
        assert_eq!(kind("pragma user_version = 3"), Kind::Other);
        assert_eq!(kind("insert into t values (1)"), Kind::Writes);
        assert_eq!(kind("Create table t (a int)"), Kind::Definition);
        assert_eq!(kind("begin"), Kind::Transaction);
        assert_eq!(kind("start transaction"), Kind::Transaction);
        assert_eq!(kind("set search_path = app"), Kind::Other);
        assert_eq!(kind(""), Kind::Other);
        assert_eq!(kind("-- nothing"), Kind::Other);
    }

    #[test]
    fn the_catalog_is_read_again_after_what_reshapes_it() {
        for sql in [
            "create table t (a int)",
            "DROP VIEW v",
            "alter table t add column b int",
            "ATTACH 'other.duckdb' AS other",
            "-- gone\ndetach other",
            "use other.main",
        ] {
            assert!(reshapes(sql), "{sql}");
        }
        for sql in [
            "select 'attach'",
            "insert into t values (1)",
            "set search_path = app",
            "begin",
            "",
        ] {
            assert!(!reshapes(sql), "{sql}");
        }
    }

    #[test]
    fn transaction_statements_say_what_they_do() {
        assert_eq!(control("BEGIN IMMEDIATE"), Some(Control::Begin));
        assert_eq!(control("start transaction read only"), Some(Control::Begin));
        assert_eq!(control("commit"), Some(Control::Commit));
        assert_eq!(control("end transaction"), Some(Control::Commit));
        assert_eq!(control("rollback"), Some(Control::Rollback));
        assert_eq!(control("abort"), Some(Control::Rollback));
        assert_eq!(
            control("rollback to savepoint a"),
            Some(Control::RollbackTo)
        );
        assert_eq!(control("commit and chain"), Some(Control::Within));
        assert_eq!(control("commit and no chain"), Some(Control::Commit));
        assert_eq!(control("savepoint a"), Some(Control::Within));
        assert_eq!(control("release a"), Some(Control::Within));
        assert_eq!(control("select 1"), None);
        assert_eq!(control("start"), None);
    }

    #[test]
    fn some_statements_run_outside_a_transaction() {
        assert!(needs_transaction("select 1", &Driver::Sqlite));
        assert!(!needs_transaction("commit", &Driver::Sqlite));
        assert!(!needs_transaction("vacuum", &Driver::Duckdb));
        assert!(!needs_transaction("attach 'x.db' as x", &Driver::Sqlite));
        assert!(needs_transaction("attach 'x.db' as x", &Driver::Duckdb));
        assert!(!needs_transaction("create database d", &Driver::Postgresql));
        assert!(!needs_transaction(
            "create index concurrently i on t (a)",
            &Driver::Postgresql
        ));
        assert!(needs_transaction(
            "create index i on t (a)",
            &Driver::Postgresql
        ));
        assert!(!needs_transaction("-- nothing", &Driver::Postgresql));
    }

    /// Every prefix of every text splits, finds a caret's statement and
    /// classifies without a panic, and its statements stay in order inside
    /// the text.
    #[test]
    fn half_typed_text_never_panics() {
        let texts = [
            "select 'it''s; é', \"q;\" from t where a = $1; -- end\n",
            "create function f() as $tag$ begin; end $tag$; select E'\\'';",
            "/* a /* b */ select [x;] , `y;` ; create trigger t begin select case when 1 then 2 end; end;",
            "begin atomic; create function g() begin atomic select 1; end; $$ $ $a $a$ ",
            "with x as (delete from t returning *) select * from x; pragma a = 1",
            "€'\"`[$/*--;\n",
        ];
        for text in texts {
            let chars: Vec<char> = text.chars().collect();
            for cut in 0..=chars.len() {
                let prefix: String = chars[..cut].iter().collect();
                for driver in ALL.iter().chain([&Driver::Other("x".to_string())]) {
                    let statements = split(&prefix, driver);
                    let mut last = 0;
                    for statement in &statements {
                        assert!(statement.range.start >= last && statement.range.end <= cut);
                        assert!(statement.range.start < statement.range.end);
                        last = statement.after();
                        let _ = kind(statement.text(&prefix));
                        let _ = control(statement.text(&prefix));
                        let _ = needs_transaction(statement.text(&prefix), driver);
                    }
                    for caret in 0..=cut + 1 {
                        if let Some(index) = at_caret(&prefix, &statements, caret) {
                            assert!(index < statements.len());
                        }
                        let _ = in_selection(&prefix, caret..cut + 2, driver);
                    }
                }
            }
        }
    }
}
