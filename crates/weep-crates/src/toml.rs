//! A tolerant reader for the TOML of a Cargo manifest.
//!
//! It keeps what [`crate::manifest`] and [`crate::context`] need: table headers, key paths and
//! values with byte ranges. It never fails. TOML is line-shaped (a header or a `key = value`
//! per line, single-line strings, inline tables on one line), so a damaged statement is cut off
//! at its line's end and the next line parses as if nothing happened: an unclosed `"1.0` or a
//! half-typed `features = ["de` costs that one entry. Only arrays and `"""` strings may span
//! lines; an unclosed array stops at the next line that looks like a header or a `key =`, an
//! unclosed `"""` at the end of its first line.
//!
//! tree-sitter-toml-ng (which `weep-syntax` highlights with) was tried first: its generic
//! error recovery reaches across lines, so `serde = "1.0` followed by `tokio = "1"` read as
//! `serde = "1"` with tokio gone, and an unclosed array swallowed every later section. A TOML
//! crate (`toml_edit`) is exact on valid text and gives nothing on broken text, which is what a
//! manifest is while someone types in it.

use std::ops::Range;

/// One segment of a key: `serde`, `"serde"`, `'cfg(unix)'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Seg {
    /// The key as TOML reads it (quotes removed, escapes resolved).
    pub name: String,
    /// The name's text, inside the quotes when there are any.
    pub range: Range<usize>,
}

/// A dotted key: `dependencies.serde`, `target.'cfg(unix)'.dependencies`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Key {
    pub segs: Vec<Seg>,
}

impl Key {
    pub fn names(&self) -> Vec<String> {
        self.segs.iter().map(|s| s.name.clone()).collect()
    }
}

/// A string value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Str {
    pub value: String,
    /// The literal with its quotes.
    pub range: Range<usize>,
    /// Inside the quotes; to the line's end when the string is not closed.
    pub content: Range<usize>,
    pub closed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Str(Str),
    Array {
        items: Vec<Value>,
        range: Range<usize>,
    },
    Table {
        pairs: Vec<Pair>,
        range: Range<usize>,
    },
    /// A number, a boolean, a date, or something half typed.
    Other {
        text: String,
        range: Range<usize>,
    },
    /// `key =` with nothing after it yet.
    Missing {
        at: usize,
    },
}

impl Value {
    pub fn range(&self) -> Range<usize> {
        match self {
            Value::Str(s) => s.range.clone(),
            Value::Array { range, .. }
            | Value::Table { range, .. }
            | Value::Other { range, .. } => range.clone(),
            Value::Missing { at } => *at..*at,
        }
    }

    pub fn as_str(&self) -> Option<&Str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Other { text, .. } if text == "true" => Some(true),
            Value::Other { text, .. } if text == "false" => Some(false),
            _ => None,
        }
    }
}

/// `key = value`, or a key typed without its `=` yet (`value` is `None`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pair {
    pub key: Key,
    pub value: Option<Value>,
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    /// `[key]` or `[[key]]`. `range` runs to the closing bracket, or the line's end.
    Header {
        key: Key,
        array: bool,
        range: Range<usize>,
    },
    Pair(Pair),
}

impl Item {
    pub fn range(&self) -> Range<usize> {
        match self {
            Item::Header { range, .. } => range.clone(),
            Item::Pair(p) => p.range.clone(),
        }
    }
}

/// The statements of a document, in order.
pub(crate) fn parse(text: &str) -> Vec<Item> {
    Reader {
        s: text,
        b: text.as_bytes(),
        pos: 0,
    }
    .document()
}

struct Reader<'a> {
    s: &'a str,
    b: &'a [u8],
    pos: usize,
}

/// Bytes that end a bare key or a bare value.
fn delimiter(c: u8) -> bool {
    matches!(
        c,
        b' ' | b'\t'
            | b'\r'
            | b'\n'
            | b'='
            | b'['
            | b']'
            | b'{'
            | b'}'
            | b','
            | b'.'
            | b'#'
            | b'"'
            | b'\''
    )
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn at(&self, s: &str) -> bool {
        self.b[self.pos..].starts_with(s.as_bytes())
    }

    fn spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    /// Spaces, newlines and comments.
    fn blank(&mut self) {
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\r' | b'\n') => self.pos += 1,
                Some(b'#') => self.line_end(),
                _ => return,
            }
        }
    }

    /// To the end of the line (before the newline).
    fn line_end(&mut self) {
        while let Some(c) = self.peek() {
            if c == b'\n' {
                return;
            }
            self.pos += 1;
        }
    }

    fn end_of_line_from(&self, mut pos: usize) -> usize {
        while pos < self.b.len() && self.b[pos] != b'\n' {
            pos += 1;
        }
        if pos > 0 && pos <= self.b.len() && self.b.get(pos.wrapping_sub(1)) == Some(&b'\r') {
            pos -= 1;
        }
        pos
    }

    fn document(&mut self) -> Vec<Item> {
        let mut items = Vec::new();
        loop {
            self.blank();
            let Some(c) = self.peek() else { break };
            let start = self.pos;
            if c == b'[' {
                items.push(self.header());
            } else if !delimiter(c) || c == b'"' || c == b'\'' || c == b'.' {
                items.push(Item::Pair(self.pair()));
            }
            // Whatever is left on the line is junk.
            self.line_end();
            if self.pos == start {
                self.pos += 1;
            }
        }
        items
    }

    fn header(&mut self) -> Item {
        let start = self.pos;
        let array = self.at("[[");
        self.pos += if array { 2 } else { 1 };
        let key = self.key();
        self.spaces();
        let close = if array { "]]" } else { "]" };
        if self.at(close) {
            self.pos += close.len();
        } else if !array && self.at("]") {
            self.pos += 1;
        } else {
            self.pos = self.end_of_line_from(self.pos);
        }
        Item::Header {
            key,
            array,
            range: start..self.pos,
        }
    }

    /// A dotted key. An empty segment after a dot (`[dependencies.`) is kept, empty, at the
    /// place the next name would go.
    fn key(&mut self) -> Key {
        let mut segs = Vec::new();
        loop {
            self.spaces();
            match self.seg() {
                Some(seg) => segs.push(seg),
                None => {
                    if !segs.is_empty() {
                        segs.push(Seg {
                            name: String::new(),
                            range: self.pos..self.pos,
                        });
                    }
                    break;
                }
            }
            self.spaces();
            if self.peek() == Some(b'.') {
                self.pos += 1;
            } else {
                break;
            }
        }
        Key { segs }
    }

    fn seg(&mut self) -> Option<Seg> {
        match self.peek()? {
            q @ (b'"' | b'\'') => {
                let s = self.single_line_string(q);
                Some(Seg {
                    name: s.value,
                    range: s.content,
                })
            }
            c if !delimiter(c) => {
                let start = self.pos;
                while self.peek().is_some_and(|c| !delimiter(c)) {
                    self.pos += 1;
                }
                Some(Seg {
                    name: self.s[start..self.pos].to_string(),
                    range: start..self.pos,
                })
            }
            _ => None,
        }
    }

    fn pair(&mut self) -> Pair {
        let start = self.pos;
        let key = self.key();
        let key_end = self.trim_end(start, self.pos);
        self.spaces();
        let value = if self.peek() == Some(b'=') {
            self.pos += 1;
            self.spaces();
            Some(self.value())
        } else {
            None
        };
        let end = value
            .as_ref()
            .map_or(key_end, |v| v.range().end.max(key_end));
        Pair {
            key,
            value,
            range: start..end,
        }
    }

    fn value(&mut self) -> Value {
        match self.peek() {
            None | Some(b'\r' | b'\n' | b'#' | b',' | b']' | b'}') => {
                Value::Missing { at: self.pos }
            }
            Some(q @ (b'"' | b'\'')) => {
                let triple = if q == b'"' { "\"\"\"" } else { "'''" };
                if self.at(triple) {
                    Value::Str(self.multi_line_string(q))
                } else {
                    Value::Str(self.single_line_string(q))
                }
            }
            Some(b'[') => self.array(),
            Some(b'{') => self.inline_table(),
            Some(_) => {
                let start = self.pos;
                while self.peek().is_some_and(|c| {
                    !matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}' | b'#')
                }) {
                    self.pos += 1;
                }
                Value::Other {
                    text: self.s[start..self.pos].to_string(),
                    range: start..self.pos,
                }
            }
        }
    }

    fn array(&mut self) -> Value {
        let start = self.pos;
        self.pos += 1;
        let mut items = Vec::new();
        let mut line = self.line_of(self.pos);
        loop {
            self.blank();
            let Some(c) = self.peek() else { break };
            if self.line_of(self.pos) != line {
                line = self.line_of(self.pos);
                if self.statement_line(self.pos) {
                    // Unclosed: it ends with the line its last element is on.
                    let last = items.last().map_or(start + 1, |v: &Value| v.range().end);
                    let end = self.end_of_line_from(last).max(last);
                    self.pos = end;
                    return Value::Array {
                        items,
                        range: start..end,
                    };
                }
            }
            match c {
                b']' => {
                    self.pos += 1;
                    return Value::Array {
                        items,
                        range: start..self.pos,
                    };
                }
                b',' => self.pos += 1,
                b'}' => break,
                _ => {
                    let before = self.pos;
                    let v = self.value();
                    if self.pos == before {
                        self.pos += 1;
                    } else {
                        items.push(v);
                    }
                }
            }
        }
        // Unclosed at the end of the text, or cut by a `}`.
        let end = if self.peek() == Some(b'}') {
            self.pos
        } else {
            let last = items.last().map_or(start + 1, |v| v.range().end);
            self.end_of_line_from(last).max(last)
        };
        Value::Array {
            items,
            range: start..end,
        }
    }

    fn inline_table(&mut self) -> Value {
        let start = self.pos;
        self.pos += 1;
        let mut pairs = Vec::new();
        loop {
            self.spaces();
            match self.peek() {
                None | Some(b'\r' | b'\n' | b'#') => break,
                Some(b'}') => {
                    self.pos += 1;
                    return Value::Table {
                        pairs,
                        range: start..self.pos,
                    };
                }
                Some(b',') => self.pos += 1,
                Some(c) if !delimiter(c) || c == b'"' || c == b'\'' => {
                    let before = self.pos;
                    let p = self.pair();
                    if self.pos == before {
                        self.pos += 1;
                    }
                    pairs.push(p);
                }
                Some(_) => self.pos += 1,
            }
        }
        // Unclosed: it ends with the line (TOML 1.0 keeps inline tables on one line).
        let end = self.pos.max(start + 1);
        Value::Table {
            pairs,
            range: start..end,
        }
    }

    /// The end of `start..end` without trailing spaces.
    fn trim_end(&self, start: usize, mut end: usize) -> usize {
        while end > start && matches!(self.b[end - 1], b' ' | b'\t' | b'\r' | b'\n') {
            end -= 1;
        }
        end
    }

    fn line_of(&self, pos: usize) -> usize {
        self.b[..pos.min(self.b.len())]
            .iter()
            .filter(|&&c| c == b'\n')
            .count()
    }

    /// Whether the line at `pos` (its first non-blank byte) reads as a header or `key =`,
    /// which no array element does.
    fn statement_line(&self, pos: usize) -> bool {
        let end = self.end_of_line_from(pos);
        let line = self.s[pos..end].trim();
        let line = match line.find(" #") {
            Some(i) => line[..i].trim_end(),
            None => line,
        };
        if line.starts_with('[') {
            let inner = line.trim_start_matches('[').trim_end_matches(']');
            return line.ends_with(']')
                && !inner.is_empty()
                && inner
                    .chars()
                    .all(|c| c.is_alphanumeric() || "-_.'\" ()".contains(c))
                && !inner.starts_with('"')
                && !inner.starts_with('\'');
        }
        let key_end = line
            .find(|c: char| !(c.is_alphanumeric() || "-_.'\" ".contains(c)))
            .unwrap_or(line.len());
        key_end > 0 && line[key_end..].starts_with('=')
    }

    fn single_line_string(&mut self, q: u8) -> Str {
        let start = self.pos;
        self.pos += 1;
        let content_start = self.pos;
        let mut value = String::new();
        loop {
            match self.peek() {
                None | Some(b'\n') => {
                    let end = self.end_of_line_from(content_start);
                    self.pos = end;
                    return Str {
                        value,
                        range: start..end,
                        content: content_start..end,
                        closed: false,
                    };
                }
                Some(c) if c == q => {
                    let content = content_start..self.pos;
                    self.pos += 1;
                    return Str {
                        value,
                        range: start..self.pos,
                        content,
                        closed: true,
                    };
                }
                Some(b'\\') if q == b'"' => self.escape(&mut value),
                Some(_) => self.push_char(&mut value),
            }
        }
    }

    fn multi_line_string(&mut self, q: u8) -> Str {
        let start = self.pos;
        let delim = if q == b'"' { "\"\"\"" } else { "'''" };
        self.pos += 3;
        let content_start = self.pos;
        let mut value = String::new();
        if self.at("\r\n") {
            self.pos += 2;
        } else if self.at("\n") {
            self.pos += 1;
        }
        loop {
            if self.pos >= self.b.len() {
                // Unclosed: give back everything after the first line.
                let end = self.end_of_line_from(content_start);
                self.pos = end;
                let value = self.s[content_start..end].to_string();
                return Str {
                    value,
                    range: start..end,
                    content: content_start..end,
                    closed: false,
                };
            }
            if self.at(delim) {
                // Up to two quotes may sit right before the closing three.
                let mut extra = 0;
                while extra < 2 && self.b.get(self.pos + 3 + extra) == Some(&q) {
                    extra += 1;
                }
                for _ in 0..extra {
                    value.push(q as char);
                }
                let content = content_start..self.pos + extra;
                self.pos += 3 + extra;
                return Str {
                    value,
                    range: start..self.pos,
                    content,
                    closed: true,
                };
            }
            if q == b'"' && self.peek() == Some(b'\\') {
                // A line-ending backslash eats the newline and the blanks after it.
                let mut p = self.pos + 1;
                while matches!(self.b.get(p), Some(b' ' | b'\t')) {
                    p += 1;
                }
                if matches!(self.b.get(p), Some(b'\n' | b'\r')) {
                    self.pos = p;
                    while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                        self.pos += 1;
                    }
                    continue;
                }
                self.escape(&mut value);
            } else {
                self.push_char(&mut value);
            }
        }
    }

    fn push_char(&mut self, value: &mut String) {
        let c = self.s[self.pos..].chars().next().unwrap_or('\u{fffd}');
        value.push(c);
        self.pos += c.len_utf8().max(1);
    }

    /// A backslash escape; an unknown one is kept as written.
    fn escape(&mut self, value: &mut String) {
        self.pos += 1;
        let Some(c) = self.peek() else {
            value.push('\\');
            return;
        };
        let simple = match c {
            b'b' => Some('\u{8}'),
            b't' => Some('\t'),
            b'n' => Some('\n'),
            b'f' => Some('\u{c}'),
            b'r' => Some('\r'),
            b'e' => Some('\u{1b}'),
            b'"' => Some('"'),
            b'\\' => Some('\\'),
            _ => None,
        };
        if let Some(ch) = simple {
            value.push(ch);
            self.pos += 1;
            return;
        }
        let digits = match c {
            b'u' => 4,
            b'U' => 8,
            b'x' => 2,
            _ => 0,
        };
        if digits > 0 {
            let hex = self.s.get(self.pos + 1..self.pos + 1 + digits);
            if let Some(ch) = hex
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .and_then(char::from_u32)
            {
                value.push(ch);
                self.pos += 1 + digits;
                return;
            }
        }
        if c == b'\n' {
            return;
        }
        value.push('\\');
    }
}

/// Byte offsets to char offsets and back, for one text.
pub(crate) struct Chars {
    /// The byte offset of each char, when the text is not all ASCII.
    starts: Option<Vec<usize>>,
    len: usize,
}

impl Chars {
    pub fn new(text: &str) -> Self {
        let starts = (!text.is_ascii()).then(|| text.char_indices().map(|(i, _)| i).collect());
        Chars {
            starts,
            len: text.len(),
        }
    }

    pub fn char(&self, byte: usize) -> usize {
        match &self.starts {
            None => byte.min(self.len),
            Some(starts) => starts.partition_point(|&b| b < byte),
        }
    }

    pub fn range(&self, r: &Range<usize>) -> Range<usize> {
        self.char(r.start)..self.char(r.end)
    }

    pub fn byte(&self, char: usize) -> usize {
        match &self.starts {
            None => char.min(self.len),
            Some(starts) => starts.get(char).copied().unwrap_or(self.len),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Vec<(Vec<String>, Option<String>)> {
        parse(text)
            .into_iter()
            .map(|i| match i {
                Item::Header { key, array, .. } => {
                    let mut n = key.names();
                    n.insert(0, if array { "[[" } else { "[" }.into());
                    (n, None)
                }
                Item::Pair(p) => (
                    p.key.names(),
                    p.value.map(|v| match v {
                        Value::Str(s) => {
                            format!("{:?}{}", s.value, if s.closed { "" } else { "…" })
                        }
                        Value::Array { items, .. } => format!("[{}]", items.len()),
                        Value::Table { pairs, .. } => format!("{{{}}}", pairs.len()),
                        Value::Other { text, .. } => text,
                        Value::Missing { .. } => "_".into(),
                    }),
                ),
            })
            .collect()
    }

    fn k(parts: &[&str], v: Option<&str>) -> (Vec<String>, Option<String>) {
        (
            parts.iter().map(|s| s.to_string()).collect(),
            v.map(str::to_string),
        )
    }

    #[test]
    fn statements_and_values() {
        let text = "[package]\nname = \"x\" # c\nedition = 2021\n\n[[bin]]\n\
                    [target.'cfg(unix)'.dependencies]\n\"a b\".c = { d = 1, e = [1, 2] }\n";
        assert_eq!(
            keys(text),
            vec![
                k(&["[", "package"], None),
                k(&["name"], Some("\"x\"")),
                k(&["edition"], Some("2021")),
                k(&["[[", "bin"], None),
                k(&["[", "target", "cfg(unix)", "dependencies"], None),
                k(&["a b", "c"], Some("{2}")),
            ]
        );
    }

    #[test]
    fn damage_stays_on_its_line() {
        let text = "[dependencies]\nserde = \"1.0\ntokio = \"1\"\nfoo = { version = \"1\", features = [\"de\nbar = \"2\"\n[dev-dependencies]\nx = \ny\nz = '3'\n";
        assert_eq!(
            keys(text),
            vec![
                k(&["[", "dependencies"], None),
                k(&["serde"], Some("\"1.0\"…")),
                k(&["tokio"], Some("\"1\"")),
                k(&["foo"], Some("{2}")),
                k(&["bar"], Some("\"2\"")),
                k(&["[", "dev-dependencies"], None),
                k(&["x"], Some("_")),
                k(&["y"], None),
                k(&["z"], Some("\"3\"")),
            ]
        );
    }

    #[test]
    fn arrays_span_lines_until_a_statement() {
        let text = "a = [\n  \"x\", # one\n  \"y\",\n]\nb = [\"p\",\nc = 1\n[t]\nd = [\n[u]\n";
        assert_eq!(
            keys(text),
            vec![
                k(&["a"], Some("[2]")),
                k(&["b"], Some("[1]")),
                k(&["c"], Some("1")),
                k(&["[", "t"], None),
                k(&["d"], Some("[0]")),
                k(&["[", "u"], None),
            ]
        );
    }

    #[test]
    fn strings() {
        let text = "a = \"q\\\"\\u00e9\\n\"\nb = 'c:\\x'\nc = \"\"\"\nl1\\\n   l2\"\"\"\"\nd = '''x'''\ne = \"\"\"open\nf = 1\n";
        let items = parse(text);
        let v = |i: usize| match &items[i] {
            Item::Pair(p) => p.value.as_ref().unwrap().as_str().unwrap().clone(),
            _ => panic!(),
        };
        assert_eq!(v(0).value, "q\"é\n");
        assert_eq!(v(1).value, "c:\\x");
        assert_eq!(v(2).value, "l1l2\"");
        assert_eq!(v(3).value, "x");
        assert!(!v(4).closed);
        assert_eq!(v(4).value, "open");
        assert_eq!(keys(text).last().unwrap(), &k(&["f"], Some("1")));
    }

    #[test]
    fn half_typed_headers() {
        assert_eq!(
            keys("[depend\ntokio = \"1\"\n[dependencies.\n[a.b]\n"),
            vec![
                k(&["[", "depend"], None),
                k(&["tokio"], Some("\"1\"")),
                k(&["[", "dependencies", ""], None),
                k(&["[", "a", "b"], None),
            ]
        );
    }

    #[test]
    fn chars_map_both_ways() {
        let c = Chars::new("é = \"ü\"");
        assert_eq!(c.char(0), 0);
        assert_eq!(c.char(2), 1);
        assert_eq!(c.char(9), 7);
        assert_eq!(c.byte(1), 2);
        assert_eq!(c.byte(7), 9);
        let a = Chars::new("abc");
        assert_eq!((a.char(2), a.byte(2)), (2, 2));
    }
}
