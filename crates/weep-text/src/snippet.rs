//! Snippets in the TextMate syntax that VS Code, the LSP and Fleet share:
//! Fleet's `snippets.json` bodies (`fleet.plugins.*.frontend/snippets/`) and
//! the `.code-snippets` files of the bundles it ships use it, and a language
//! server's completion item with `InsertTextFormat::SNIPPET` too, so one
//! parser serves all three.
//!
//! - `$1`, `${1}`: a tabstop; `$0` is the final one.
//! - `${1:text}`: a placeholder, whose text may hold other snippets
//!   (`${1:a ${2:b}}`).
//! - `${1|one,two|}`: a choice; the first is inserted.
//! - `$NAME`, `${NAME}`, `${NAME:default}`: a variable (see [`Environment`]).
//! - `${1/regex/format/flags}`, `${NAME/regex/format/flags}`: a transform,
//!   with `$n`, `${n}`, `${n:/upcase}` (`downcase`, `capitalize`,
//!   `camelcase`, `pascalcase`), `${n:+if}`, `${n:?if:else}`, `${n:-else}`
//!   and `${n:else}` in the format.
//! - `\$`, `\}` and `\\` escape; in a choice also `\,` and `\|`. Any other
//!   backslash is itself, and a `$` that starts nothing is text.
//!
//! [`Snippet::expand`] turns the tree into the text to insert and the
//! ranges of its tabstops; [`crate::Session`] keeps those ranges right
//! while the user edits.

use regex::{Captures, RegexBuilder};
use std::ops::Range;
use std::path::PathBuf;

/// A parsed snippet body.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snippet {
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Text(String),
    Tabstop {
        index: u32,
        kind: StopKind,
    },
    Variable {
        name: String,
        default: Option<Vec<Node>>,
        transform: Option<Transform>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum StopKind {
    /// `$1`: takes the text of the same tabstop's placeholder, if any.
    Plain,
    Placeholder(Vec<Node>),
    Choice(Vec<String>),
    /// `${1/…/…/}`: a mirror of tabstop 1, rewritten.
    Transform(Transform),
}

/// `/regex/format/flags`.
#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    pub regex: String,
    pub format: Vec<FormatItem>,
    pub flags: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FormatItem {
    Text(String),
    Group(usize),
    Case(usize, Case),
    /// `${n:?if:else}`; `${n:+if}` has no else, `${n:-else}` no if.
    Conditional {
        group: usize,
        then: String,
        otherwise: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Upcase,
    Downcase,
    Capitalize,
    Camelcase,
    Pascalcase,
}

/// The snippet's text once expanded, and where its tabstops are in it
/// (char offsets from its start), in the order they appear.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Expansion {
    pub text: String,
    pub stops: Vec<ExpandedStop>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExpandedStop {
    pub index: u32,
    pub range: Range<usize>,
    /// A choice's options (the first is in the text).
    pub choices: Vec<String>,
    /// A transformed mirror: rewritten from the tabstop's text when the
    /// session leaves that tabstop, never selected itself.
    pub transform: Option<Transform>,
    /// The placeholders it sits in, outermost first: they grow with it.
    pub parents: Vec<u32>,
}

impl Expansion {
    /// The range a single caret or selection takes when no session runs:
    /// the first tabstop's (the lowest above 0), else `$0`'s, else none.
    pub fn first_stop(&self) -> Option<Range<usize>> {
        let editable = |s: &&ExpandedStop| s.transform.is_none();
        self.stops
            .iter()
            .filter(editable)
            .filter(|s| s.index > 0)
            .min_by_key(|s| s.index)
            .or_else(|| self.stops.iter().filter(editable).find(|s| s.index == 0))
            .map(|s| s.range.clone())
    }
}

// ---- the environment -------------------------------------------------------

/// A moment as the date variables print it, in some offset from UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub year: i64,
    /// 1 to 12.
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// 0 is Sunday.
    pub weekday: u32,
    pub unix: i64,
    /// Seconds east of UTC.
    pub offset: i32,
}

impl Clock {
    /// `unix` seconds seen from `offset` seconds east of UTC.
    pub fn from_unix(unix: i64, offset: i32) -> Clock {
        let local = unix + offset as i64;
        let days = local.div_euclid(86_400);
        let secs = local.rem_euclid(86_400) as u32;
        // Howard Hinnant's civil_from_days.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = yoe + era * 400 + i64::from(month <= 2);
        Clock {
            year,
            month,
            day,
            hour: secs / 3600,
            minute: secs / 60 % 60,
            second: secs % 60,
            // 1970-01-01 was a Thursday.
            weekday: (days + 4).rem_euclid(7) as u32,
            unix,
            offset,
        }
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// What the variables that do not depend on the caret are read from: the
/// file, the workspace, the clipboard, the language's comments, the time.
/// Whatever is `None` leaves its variables unknown (their name is inserted,
/// as VS Code does).
#[derive(Clone, Debug, Default)]
pub struct Environment {
    pub file: Option<PathBuf>,
    pub workspace: Option<PathBuf>,
    pub clipboard: Option<String>,
    pub line_comment: Option<String>,
    pub block_comment: Option<(String, String)>,
    pub clock: Option<Clock>,
    /// Seeds `RANDOM`, `RANDOM_HEX` and `UUID`.
    pub seed: u64,
}

/// What one caret gives its variables: the selection's text, the line it
/// is on, the word at it, its row, and its place among the carets.
#[derive(Clone, Debug, Default)]
pub struct CaretVars {
    pub selected: String,
    pub line: String,
    pub word: String,
    pub row: usize,
    pub index: usize,
}

impl Environment {
    /// A variable's value: `None` for a name the format does not define or
    /// one this environment cannot fill; `Some("")` for one that is known
    /// and empty (no selection), so its default applies.
    pub fn resolve(&self, name: &str, caret: &CaretVars) -> Option<String> {
        let file = self.file.as_ref();
        let name_of = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_string());
        let clock = self.clock.as_ref();
        let two = |n: u32| format!("{n:02}");
        Some(match name {
            "TM_SELECTED_TEXT" | "SELECTION" => caret.selected.clone(),
            "TM_CURRENT_LINE" => caret.line.clone(),
            "TM_CURRENT_WORD" => caret.word.clone(),
            "TM_LINE_INDEX" => caret.row.to_string(),
            "TM_LINE_NUMBER" => (caret.row + 1).to_string(),
            "CURSOR_INDEX" => caret.index.to_string(),
            "CURSOR_NUMBER" => (caret.index + 1).to_string(),
            "TM_FILENAME" => name_of(file?)?,
            "TM_FILENAME_BASE" => {
                let n = name_of(file?)?;
                match n.split_once('.') {
                    Some((base, _)) if !base.is_empty() => base.to_string(),
                    _ => n,
                }
            }
            "TM_DIRECTORY" => file?.parent()?.display().to_string(),
            "TM_FILEPATH" => file?.display().to_string(),
            "RELATIVE_FILEPATH" => {
                let f = file?;
                match self.workspace.as_ref().and_then(|w| f.strip_prefix(w).ok()) {
                    Some(rel) => rel.display().to_string(),
                    None => f.display().to_string(),
                }
            }
            "WORKSPACE_NAME" => name_of(self.workspace.as_ref()?)?,
            "WORKSPACE_FOLDER" => self.workspace.as_ref()?.display().to_string(),
            "CLIPBOARD" => self.clipboard.clone().unwrap_or_default(),
            "LINE_COMMENT" => self.line_comment.clone()?,
            "BLOCK_COMMENT_START" => self.block_comment.as_ref()?.0.clone(),
            "BLOCK_COMMENT_END" => self.block_comment.as_ref()?.1.clone(),
            "CURRENT_YEAR" => clock?.year.to_string(),
            "CURRENT_YEAR_SHORT" => format!("{:02}", clock?.year.rem_euclid(100)),
            "CURRENT_MONTH" => two(clock?.month),
            "CURRENT_MONTH_NAME" => MONTHS[clock?.month as usize - 1].to_string(),
            "CURRENT_MONTH_NAME_SHORT" => MONTHS[clock?.month as usize - 1][..3].to_string(),
            "CURRENT_DATE" => two(clock?.day),
            "CURRENT_DAY_NAME" => DAYS[clock?.weekday as usize].to_string(),
            "CURRENT_DAY_NAME_SHORT" => DAYS[clock?.weekday as usize][..3].to_string(),
            "CURRENT_HOUR" => two(clock?.hour),
            "CURRENT_MINUTE" => two(clock?.minute),
            "CURRENT_SECOND" => two(clock?.second),
            "CURRENT_SECONDS_UNIX" => clock?.unix.to_string(),
            "CURRENT_TIMEZONE_OFFSET" => {
                let o = clock?.offset;
                let sign = if o < 0 { '-' } else { '+' };
                let o = o.unsigned_abs();
                format!("{sign}{:02}:{:02}", o / 3600, o / 60 % 60)
            }
            "RANDOM" => format!("{:06}", random(self.seed, caret.index, 0) % 1_000_000),
            "RANDOM_HEX" => format!("{:06x}", random(self.seed, caret.index, 1) & 0xFF_FFFF),
            "UUID" => uuid(self.seed, caret.index),
            _ => return None,
        })
    }
}

/// SplitMix64 over the seed, the caret and what is asked for.
fn random(seed: u64, caret: usize, salt: u64) -> u64 {
    let mut z = seed
        .wrapping_add((caret as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(salt.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A version 4 UUID from the seed.
fn uuid(seed: u64, caret: usize) -> String {
    let a = random(seed, caret, 2);
    let b = random(seed, caret, 3);
    let a = (a & !0xF000) | 0x4000; // version 4 in the third group
    let b = (b & !(0xC << 60)) | (0x8 << 60); // the RFC 4122 variant
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xFFFF,
        a & 0xFFFF,
        b >> 48,
        b & 0xFFFF_FFFF_FFFF
    )
}

// ---- parsing ---------------------------------------------------------------

/// Parses a snippet body. Never fails: what is not snippet syntax is text.
pub fn parse(src: &str) -> Snippet {
    let mut p = Parser {
        chars: src.chars().collect(),
        pos: 0,
    };
    Snippet {
        nodes: p.nodes(false),
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.pos + ahead).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// Nodes up to the end, or inside a placeholder up to its `}`.
    fn nodes(&mut self, nested: bool) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::new();
        let mut text = String::new();
        while let Some(c) = self.peek() {
            if nested && c == '}' {
                break;
            }
            if c == '\\' {
                if let Some(next @ ('$' | '}' | '\\')) = self.peek_at(1) {
                    text.push(next);
                    self.pos += 2;
                    continue;
                }
            }
            if c == '$' {
                let start = self.pos;
                if let Some(node) = self.dollar() {
                    if !text.is_empty() {
                        out.push(Node::Text(std::mem::take(&mut text)));
                    }
                    out.push(node);
                    continue;
                }
                self.pos = start;
            }
            text.push(c);
            self.pos += 1;
        }
        if !text.is_empty() {
            out.push(Node::Text(text));
        }
        out
    }

    fn int(&mut self) -> Option<u32> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        self.chars[start..self.pos]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }

    fn var_name(&mut self) -> Option<String> {
        let start = self.pos;
        if !self
            .peek()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        {
            return None;
        }
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.pos += 1;
        }
        Some(self.chars[start..self.pos].iter().collect())
    }

    /// At a `$`: a tabstop, placeholder, choice or variable, else `None`
    /// (the caller rewinds and takes the `$` as text).
    fn dollar(&mut self) -> Option<Node> {
        self.pos += 1;
        if let Some(index) = self.int() {
            return Some(Node::Tabstop {
                index,
                kind: StopKind::Plain,
            });
        }
        if let Some(name) = self.var_name() {
            return Some(Node::Variable {
                name,
                default: None,
                transform: None,
            });
        }
        if !self.eat('{') {
            return None;
        }
        if let Some(index) = self.int() {
            let kind = if self.eat('}') {
                StopKind::Plain
            } else if self.eat(':') {
                let nodes = self.nodes(true);
                if !self.eat('}') {
                    return None;
                }
                StopKind::Placeholder(nodes)
            } else if self.eat('|') {
                StopKind::Choice(self.choices()?)
            } else if self.eat('/') {
                let t = self.transform()?;
                StopKind::Transform(t)
            } else {
                return None;
            };
            return Some(Node::Tabstop { index, kind });
        }
        let name = self.var_name()?;
        if self.eat('}') {
            return Some(Node::Variable {
                name,
                default: None,
                transform: None,
            });
        }
        if self.eat(':') {
            let nodes = self.nodes(true);
            if !self.eat('}') {
                return None;
            }
            return Some(Node::Variable {
                name,
                default: Some(nodes),
                transform: None,
            });
        }
        if self.eat('/') {
            let t = self.transform()?;
            return Some(Node::Variable {
                name,
                default: None,
                transform: Some(t),
            });
        }
        None
    }

    /// After `${1|`: the options up to `|}`.
    fn choices(&mut self) -> Option<Vec<String>> {
        let mut out = Vec::new();
        let mut cur = String::new();
        loop {
            let c = self.peek()?;
            match c {
                '\\' => match self.peek_at(1) {
                    Some(n @ ('$' | '}' | '\\' | ',' | '|')) => {
                        cur.push(n);
                        self.pos += 2;
                    }
                    _ => {
                        cur.push('\\');
                        self.pos += 1;
                    }
                },
                ',' => {
                    out.push(std::mem::take(&mut cur));
                    self.pos += 1;
                }
                '|' => {
                    self.pos += 1;
                    if !self.eat('}') {
                        return None;
                    }
                    out.push(cur);
                    return Some(out);
                }
                _ => {
                    cur.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    /// After the first `/`: `regex/format/flags}`, the `}` eaten.
    fn transform(&mut self) -> Option<Transform> {
        let mut regex = String::new();
        loop {
            let c = self.peek()?;
            self.pos += 1;
            match c {
                '\\' if self.peek() == Some('/') => {
                    regex.push('/');
                    self.pos += 1;
                }
                '\\' => {
                    regex.push('\\');
                    if let Some(n) = self.peek() {
                        regex.push(n);
                        self.pos += 1;
                    }
                }
                '/' => break,
                _ => regex.push(c),
            }
        }
        let format = self.format()?;
        let mut flags = String::new();
        loop {
            let c = self.peek()?;
            self.pos += 1;
            if c == '}' {
                break;
            }
            flags.push(c);
        }
        Some(Transform {
            regex,
            format,
            flags,
        })
    }

    /// The format up to its closing `/`, eaten.
    fn format(&mut self) -> Option<Vec<FormatItem>> {
        let mut out = Vec::new();
        let mut text = String::new();
        loop {
            let c = self.peek()?;
            match c {
                '/' => {
                    self.pos += 1;
                    break;
                }
                '\\' => {
                    match self.peek_at(1) {
                        Some(n @ ('/' | '$' | '\\' | '}')) => {
                            text.push(n);
                            self.pos += 2;
                        }
                        Some('n') => {
                            text.push('\n');
                            self.pos += 2;
                        }
                        Some('t') => {
                            text.push('\t');
                            self.pos += 2;
                        }
                        _ => {
                            text.push('\\');
                            self.pos += 1;
                        }
                    }
                    continue;
                }
                '$' => {
                    let start = self.pos;
                    if let Some(item) = self.format_item() {
                        if !text.is_empty() {
                            out.push(FormatItem::Text(std::mem::take(&mut text)));
                        }
                        out.push(item);
                        continue;
                    }
                    self.pos = start + 1;
                    text.push('$');
                }
                _ => {
                    text.push(c);
                    self.pos += 1;
                }
            }
        }
        if !text.is_empty() {
            out.push(FormatItem::Text(text));
        }
        Some(out)
    }

    fn format_item(&mut self) -> Option<FormatItem> {
        self.pos += 1;
        if let Some(n) = self.int() {
            return Some(FormatItem::Group(n as usize));
        }
        if !self.eat('{') {
            return None;
        }
        let group = self.int()? as usize;
        if self.eat('}') {
            return Some(FormatItem::Group(group));
        }
        if !self.eat(':') {
            return None;
        }
        if self.eat('/') {
            let name = self.var_name()?;
            if !self.eat('}') {
                return None;
            }
            let case = match name.as_str() {
                "upcase" => Case::Upcase,
                "downcase" => Case::Downcase,
                "capitalize" => Case::Capitalize,
                "camelcase" => Case::Camelcase,
                "pascalcase" => Case::Pascalcase,
                _ => return None,
            };
            return Some(FormatItem::Case(group, case));
        }
        let (then, otherwise) = if self.eat('+') {
            (self.format_text(&['}'])?, String::new())
        } else if self.eat('?') {
            let then = self.format_text(&[':'])?;
            self.pos += 1;
            (then, self.format_text(&['}'])?)
        } else {
            self.eat('-');
            (String::new(), self.format_text(&['}'])?)
        };
        if !self.eat('}') {
            return None;
        }
        Some(FormatItem::Conditional {
            group,
            then,
            otherwise,
        })
    }

    /// Text inside a conditional, up to (not eating) one of `stops`.
    fn format_text(&mut self, stops: &[char]) -> Option<String> {
        let mut out = String::new();
        loop {
            let c = self.peek()?;
            if stops.contains(&c) {
                return Some(out);
            }
            if c == '\\' {
                if let Some(n) = self.peek_at(1) {
                    out.push(n);
                    self.pos += 2;
                    continue;
                }
            }
            out.push(c);
            self.pos += 1;
        }
    }
}

// ---- transforms ------------------------------------------------------------

impl Transform {
    /// `text` with the regex's first match (every match with the `g` flag)
    /// replaced by the format; `text` itself when the regex does not compile.
    pub fn apply(&self, text: &str) -> String {
        let re = match RegexBuilder::new(&self.regex)
            .case_insensitive(self.flags.contains('i'))
            .multi_line(self.flags.contains('m'))
            .dot_matches_new_line(self.flags.contains('s'))
            .build()
        {
            Ok(re) => re,
            Err(_) => return text.to_string(),
        };
        let format = |caps: &Captures| -> String {
            let mut out = String::new();
            for item in &self.format {
                let group = |n: usize| caps.get(n).map(|m| m.as_str()).unwrap_or("");
                match item {
                    FormatItem::Text(t) => out.push_str(t),
                    FormatItem::Group(n) => out.push_str(group(*n)),
                    FormatItem::Case(n, case) => out.push_str(&change_case(group(*n), *case)),
                    FormatItem::Conditional {
                        group: n,
                        then,
                        otherwise,
                    } => {
                        if group(*n).is_empty() {
                            out.push_str(otherwise)
                        } else {
                            out.push_str(then)
                        }
                    }
                }
            }
            out
        };
        if self.flags.contains('g') {
            re.replace_all(text, |c: &Captures| format(c)).into_owned()
        } else {
            re.replace(text, |c: &Captures| format(c)).into_owned()
        }
    }
}

fn change_case(s: &str, case: Case) -> String {
    let first_up = |s: &str| {
        let mut cs = s.chars();
        match cs.next() {
            Some(f) => f.to_uppercase().chain(cs).collect::<String>(),
            None => String::new(),
        }
    };
    match case {
        Case::Upcase => s.to_uppercase(),
        Case::Downcase => s.to_lowercase(),
        Case::Capitalize => first_up(s),
        Case::Camelcase | Case::Pascalcase => {
            let words: Vec<&str> = s
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect();
            let mut out = String::new();
            for (i, w) in words.iter().enumerate() {
                if i == 0 && case == Case::Camelcase {
                    out.push_str(&w.to_lowercase());
                } else {
                    out.push_str(&first_up(&w.to_lowercase()));
                }
            }
            out
        }
    }
}

// ---- expansion -------------------------------------------------------------

/// How the text goes into the line: each line break is followed by the
/// caret line's own indentation, and each tab in the body's text becomes
/// the document's indent unit, as Fleet's `enableIndenter` describes for
/// "inserting a snippet" (the exact rule is an estimate).
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub line_indent: String,
    pub tab: String,
}

impl Snippet {
    /// The text and its tabstops, variables resolved through `resolve`
    /// (`None` for an unknown name, whose name is inserted).
    pub fn expand(&self, resolve: &dyn Fn(&str) -> Option<String>, layout: &Layout) -> Expansion {
        let mut defaults: Vec<(u32, &[Node])> = Vec::new();
        let mut choices: Vec<(u32, &str)> = Vec::new();
        collect_defaults(&self.nodes, &mut defaults, &mut choices);
        let mut x = Expander {
            out: Expansion::default(),
            len: 0,
            resolve,
            layout,
            defaults,
            choices,
            depth: 0,
            parents: Vec::new(),
        };
        x.nodes(&self.nodes);
        x.out
    }

    /// The text with every tabstop at its default and every variable at
    /// its default or empty: a server's snippet where no session runs.
    pub fn plain(&self) -> Expansion {
        self.expand(&|_| Some(String::new()), &Layout::default())
    }
}

/// The first placeholder or choice of each tabstop: its other plain
/// occurrences show the same text.
fn collect_defaults<'a>(
    nodes: &'a [Node],
    defaults: &mut Vec<(u32, &'a [Node])>,
    choices: &mut Vec<(u32, &'a str)>,
) {
    for node in nodes {
        match node {
            Node::Tabstop {
                index,
                kind: StopKind::Placeholder(inner),
            } => {
                if !defaults.iter().any(|(i, _)| i == index) {
                    defaults.push((*index, inner));
                }
                collect_defaults(inner, defaults, choices);
            }
            Node::Tabstop {
                index,
                kind: StopKind::Choice(options),
            } if !choices.iter().any(|(i, _)| i == index) => {
                if let Some(first) = options.first() {
                    choices.push((*index, first));
                }
            }
            Node::Variable {
                default: Some(inner),
                ..
            } => collect_defaults(inner, defaults, choices),
            _ => {}
        }
    }
}

struct Expander<'a> {
    out: Expansion,
    len: usize,
    resolve: &'a dyn Fn(&str) -> Option<String>,
    layout: &'a Layout,
    defaults: Vec<(u32, &'a [Node])>,
    choices: Vec<(u32, &'a str)>,
    depth: usize,
    /// The placeholders being expanded, outermost first.
    parents: Vec<u32>,
}

impl<'a> Expander<'a> {
    fn push_raw(&mut self, s: &str) {
        self.out.text.push_str(s);
        self.len += s.chars().count();
    }

    /// Body text: line breaks take the line's indentation, tabs the unit.
    fn push_body(&mut self, s: &str) {
        for c in s.chars() {
            match c {
                '\n' => {
                    self.push_raw("\n");
                    let indent = self.layout.line_indent.clone();
                    self.push_raw(&indent);
                }
                '\t' if !self.layout.tab.is_empty() => {
                    let tab = self.layout.tab.clone();
                    self.push_raw(&tab);
                }
                c => {
                    self.out.text.push(c);
                    self.len += 1;
                }
            }
        }
    }

    /// The text a tabstop's plain occurrence or a transform starts from.
    fn default_text(&mut self, index: u32) -> String {
        if let Some((_, nodes)) = self.defaults.iter().find(|(i, _)| *i == index) {
            let nodes: &'a [Node] = nodes;
            // Expanded on the side: nested tabstops inside a mirror are not stops.
            let mut side = Expander {
                out: Expansion::default(),
                len: 0,
                resolve: self.resolve,
                layout: self.layout,
                defaults: self.defaults.clone(),
                choices: self.choices.clone(),
                depth: self.depth + 1,
                parents: Vec::new(),
            };
            if side.depth < 8 {
                side.nodes(nodes);
            }
            return side.out.text;
        }
        if let Some((_, first)) = self.choices.iter().find(|(i, _)| *i == index) {
            return first.to_string();
        }
        String::new()
    }

    fn stop(
        &mut self,
        index: u32,
        start: usize,
        choices: Vec<String>,
        transform: Option<Transform>,
    ) {
        self.out.stops.push(ExpandedStop {
            index,
            range: start..self.len,
            choices,
            transform,
            parents: self.parents.clone(),
        });
    }

    fn nodes(&mut self, nodes: &'a [Node]) {
        for node in nodes {
            match node {
                Node::Text(t) => self.push_body(t),
                Node::Tabstop { index, kind } => {
                    let start = self.len;
                    match kind {
                        StopKind::Plain => {
                            let text = self.default_text(*index);
                            self.push_raw(&text);
                            self.stop(*index, start, Vec::new(), None);
                        }
                        StopKind::Placeholder(inner) => {
                            // The stop goes in before its nested ones.
                            let at = self.out.stops.len();
                            self.parents.push(*index);
                            self.nodes(inner);
                            self.parents.pop();
                            self.out.stops.insert(
                                at,
                                ExpandedStop {
                                    index: *index,
                                    range: start..self.len,
                                    choices: Vec::new(),
                                    transform: None,
                                    parents: self.parents.clone(),
                                },
                            );
                        }
                        StopKind::Choice(options) => {
                            if let Some(first) = options.first() {
                                self.push_raw(first);
                            }
                            self.stop(*index, start, options.clone(), None);
                        }
                        StopKind::Transform(t) => {
                            let text = t.apply(&self.default_text(*index));
                            self.push_raw(&text);
                            self.stop(*index, start, Vec::new(), Some(t.clone()));
                        }
                    }
                }
                Node::Variable {
                    name,
                    default,
                    transform,
                } => match (self.resolve)(name) {
                    Some(value) if !value.is_empty() => {
                        let value = match transform {
                            Some(t) => t.apply(&value),
                            None => value,
                        };
                        self.push_raw(&value);
                    }
                    known => match default {
                        Some(inner) => self.nodes(inner),
                        None if known.is_none() => {
                            let name = name.clone();
                            self.push_raw(&name);
                        }
                        None => {}
                    },
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(s: &str) -> Expansion {
        parse(s).plain()
    }

    fn stops(e: &Expansion) -> Vec<(u32, Range<usize>)> {
        e.stops.iter().map(|s| (s.index, s.range.clone())).collect()
    }

    #[test]
    fn tabstops_placeholders_and_final() {
        let e = plain("fn ${1:name}($2) {\n    $0\n}");
        assert_eq!(e.text, "fn name() {\n    \n}");
        assert_eq!(stops(&e), vec![(1, 3..7), (2, 8..8), (0, 16..16)]);
        assert_eq!(e.first_stop(), Some(3..7));
        assert_eq!(plain("foo($0)").first_stop(), Some(4..4));
        assert_eq!(plain("plain").first_stop(), None);
    }

    #[test]
    fn nested_placeholders_come_parent_first() {
        let e = plain("${1:a ${2:b} c}");
        assert_eq!(e.text, "a b c");
        assert_eq!(stops(&e), vec![(1, 0..5), (2, 2..3)]);
    }

    #[test]
    fn mirrors_take_the_placeholder_text() {
        let e = plain("${1:x} = $1 + ${2|one,two|} $2");
        assert_eq!(e.text, "x = x + one one");
        assert_eq!(
            stops(&e),
            vec![(1, 0..1), (1, 4..5), (2, 8..11), (2, 12..15)]
        );
        assert_eq!(e.stops[2].choices, vec!["one", "two"]);
    }

    #[test]
    fn escapes_and_stray_dollars() {
        assert_eq!(plain("\\$1 \\\\ \\} $ ${ a}").text, "$1 \\ } $ ${ a}");
        assert_eq!(plain("a\\b").text, "a\\b");
        assert_eq!(plain("}").text, "}");
        assert_eq!(plain("${1:a\\}b}").text, "a}b");
        assert_eq!(plain("${1|a\\,b,c\\|d|}").text, "a,b");
        assert_eq!(plain("${1:unclosed").text, "${1:unclosed");
    }

    #[test]
    fn variables() {
        let caret = CaretVars {
            selected: "sel".into(),
            line: "the line".into(),
            word: "word".into(),
            row: 4,
            index: 1,
        };
        let env = Environment {
            file: Some(PathBuf::from("/w/src/main.test.rs")),
            workspace: Some(PathBuf::from("/w")),
            line_comment: Some("//".into()),
            clock: Some(Clock::from_unix(1_764_633_600 + 3723, 0)),
            ..Default::default()
        };
        let r = |n: &str| env.resolve(n, &caret);
        let e = parse(
            "$TM_SELECTED_TEXT|$TM_LINE_NUMBER|$TM_FILENAME|$TM_FILENAME_BASE|$RELATIVE_FILEPATH|$WORKSPACE_NAME|$LINE_COMMENT|$CURSOR_NUMBER|$NOPE|${BLOCK_COMMENT_START:/*}",
        )
        .expand(&r, &Layout::default());
        assert_eq!(
            e.text,
            "sel|5|main.test.rs|main|src/main.test.rs|w|//|2|NOPE|/*"
        );
        // 2025-12-02 01:02:03 UTC, a Tuesday.
        let e = parse("$CURRENT_YEAR-$CURRENT_MONTH-$CURRENT_DATE $CURRENT_HOUR:$CURRENT_MINUTE:$CURRENT_SECOND $CURRENT_DAY_NAME_SHORT $CURRENT_MONTH_NAME")
            .expand(&r, &Layout::default());
        assert_eq!(e.text, "2025-12-02 01:02:03 Tue December");
        // An empty known variable takes its default, whose tabstops count.
        let none = CaretVars::default();
        let r = |n: &str| env.resolve(n, &none);
        let e = parse("dbg!(${TM_SELECTED_TEXT:${1:expr}})").expand(&r, &Layout::default());
        assert_eq!(e.text, "dbg!(expr)");
        assert_eq!(stops(&e), vec![(1, 5..9)]);
        let u = env.resolve("UUID", &none).unwrap();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
    }

    #[test]
    fn clock_from_unix() {
        let c = Clock::from_unix(0, 0);
        assert_eq!((c.year, c.month, c.day, c.weekday), (1970, 1, 1, 4));
        let c = Clock::from_unix(951_782_400, 0); // 2000-02-29
        assert_eq!((c.year, c.month, c.day), (2000, 2, 29));
        let c = Clock::from_unix(0, -3600);
        assert_eq!((c.year, c.month, c.day, c.hour), (1969, 12, 31, 23));
    }

    #[test]
    fn transforms() {
        let e = plain("${1:hello world} ${1/(\\w+) (\\w+)/${2:/upcase}-${1:/capitalize}/}");
        assert_eq!(e.text, "hello world WORLD-Hello");
        assert!(e.stops[1].transform.is_some());
        let t = |s: &str, input: &str| match &parse(s).nodes[0] {
            Node::Tabstop {
                kind: StopKind::Transform(t),
                ..
            } => t.apply(input),
            other => panic!("{other:?}"),
        };
        assert_eq!(t("${1/a/b/g}", "banana"), "bbnbnb");
        assert_eq!(t("${1/a/b/}", "banana"), "bbnana");
        assert_eq!(t("${1/A/b/gi}", "aA"), "bb");
        assert_eq!(t("${1/(x)?y/${1:?X:no}/}", "y"), "no");
        assert_eq!(t("${1/(x)?y/${1:+X}/}", "xy"), "X");
        assert_eq!(t("${1/(x)?y/${1:-none}/}", "y"), "none");
        assert_eq!(t("${1/(.*)/${1:/camelcase}/}", "foo_bar baz"), "fooBarBaz");
        assert_eq!(t("${1/(.*)/${1:/pascalcase}/}", "foo_bar"), "FooBar");
        assert_eq!(t("${1/(.*)/a\\/b$1/}", "x"), "a/bx");
        assert_eq!(t("${1/([/x/}", "abc"), "abc");
        let v = parse("${TM_FILENAME/(.*)\\..*/${1:/upcase}/}")
            .expand(&|_| Some("main.rs".into()), &Layout::default());
        assert_eq!(v.text, "MAIN");
    }

    #[test]
    fn layout_indents_new_lines_and_tabs() {
        let layout = Layout {
            line_indent: "  ".into(),
            tab: "    ".into(),
        };
        let e = parse("{\n\t${1:x}\n}").expand(&|_| None, &layout);
        assert_eq!(e.text, "{\n      x\n  }");
        assert_eq!(stops(&e), vec![(1, 8..9)]);
    }
}
