//! Cargo's JSON messages (`--message-format=json`, and
//! `json-diagnostic-rendered-ansi`, the same with ANSI colours in
//! `rendered`): the compiler's diagnostics with their spans, children and
//! suggested replacements, the artifacts, the build's end.
//!
//! A suggestion becomes a [`Fix`]: per file, char-range replacements in the
//! spirit of `weep_lsp::edits::TextChange`. rustc gives byte offsets into
//! the file as it was on disk (a BOM and CRLF endings counted) and, per
//! span, 1-based line numbers, 1-based char columns and the text of each
//! line it covers (CR and BOM left out). A fix is placed by its lines and
//! columns, so it applies to a document as an open buffer holds it (LF
//! endings) as well as to the file on disk, and only where those lines
//! still read as they did when the compiler saw them. On the file itself
//! the byte offsets must agree as well.
//!
//! `weep_run::cargo` parses `compiler-artifact` and `build-finished` for
//! the debugger; [`Artifact`] here reads the same fields and more. The two
//! are worth merging once neither crate is in flight.

use serde::Deserialize;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// rustc's `Applicability` of a suggestion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
pub enum Applicability {
    /// Applies as it is ("Apply fix").
    MachineApplicable,
    /// Probably what is meant, but may not compile or may change meaning.
    MaybeIncorrect,
    /// Has placeholders (`/* value */`) to fill.
    HasPlaceholders,
    Unspecified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
    Note,
    Help,
    FailureNote,
    /// "error: internal compiler error".
    Ice,
    Other(String),
}

impl Level {
    fn parse(s: &str) -> Level {
        match s {
            "error" => Level::Error,
            "warning" => Level::Warning,
            "note" => Level::Note,
            "help" => Level::Help,
            "failure-note" => Level::FailureNote,
            "error: internal compiler error" => Level::Ice,
            other => Level::Other(other.to_string()),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Level::Error | Level::Ice)
    }
}

/// One line of a span, as rustc saw it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SpanLine {
    pub text: String,
    /// 1-based char columns of the highlighted part.
    pub highlight_start: usize,
    pub highlight_end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Span {
    /// As rustc was given it: relative to the workspace root for a member,
    /// absolute otherwise.
    pub file_name: String,
    pub byte_start: usize,
    pub byte_end: usize,
    /// 1-based.
    pub line_start: usize,
    pub line_end: usize,
    /// 1-based, in chars.
    pub column_start: usize,
    pub column_end: usize,
    pub is_primary: bool,
    #[serde(default)]
    pub text: Vec<SpanLine>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub suggested_replacement: Option<String>,
    #[serde(default)]
    pub suggestion_applicability: Option<Applicability>,
    #[serde(default)]
    pub expansion: Option<Box<Expansion>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Expansion {
    pub span: Span,
    pub macro_decl_name: String,
    #[serde(default)]
    pub def_site_span: Option<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub message: String,
    /// `E0308`, `unused_mut`, `clippy::needless_return`.
    pub code: Option<String>,
    pub level: Level,
    pub spans: Vec<Span>,
    pub children: Vec<Diagnostic>,
    /// The whole diagnostic as text (with ANSI colours in the
    /// `json-diagnostic-rendered-ansi` format); `None` on children.
    pub rendered: Option<String>,
}

#[derive(Deserialize)]
struct RawDiagnostic {
    message: String,
    #[serde(default)]
    code: Option<RawCode>,
    level: String,
    #[serde(default)]
    spans: Vec<Span>,
    #[serde(default)]
    children: Vec<RawDiagnostic>,
    #[serde(default)]
    rendered: Option<String>,
}

#[derive(Deserialize)]
struct RawCode {
    code: String,
}

impl From<RawDiagnostic> for Diagnostic {
    fn from(raw: RawDiagnostic) -> Diagnostic {
        Diagnostic {
            message: raw.message,
            code: raw.code.map(|c| c.code),
            level: Level::parse(&raw.level),
            spans: raw.spans,
            children: raw.children.into_iter().map(Diagnostic::from).collect(),
            rendered: raw.rendered,
        }
    }
}

impl Diagnostic {
    /// The span the diagnostic is about; for one raised inside a macro,
    /// the place in the user's code the macro was called from.
    pub fn primary_span(&self) -> Option<&Span> {
        let mut span = self.spans.iter().find(|s| s.is_primary)?;
        while let Some(e) = &span.expansion {
            span = &e.span;
        }
        Some(span)
    }

    /// The message as a build tree's leaf title: capitalised.
    pub fn title(&self) -> String {
        let mut chars = self.message.chars();
        match chars.next() {
            Some(c) => c.to_uppercase().chain(chars).collect(),
            None => String::new(),
        }
    }

    /// Every suggestion: one per child that carries replacements (all of
    /// its spans together), and one for replacements on the diagnostic's
    /// own spans. In rustc's order.
    pub fn fixes(&self) -> Vec<Fix> {
        let mut fixes = Vec::new();
        if let Some(fix) = Fix::from_spans(&self.message, &self.spans) {
            fixes.push(fix);
        }
        for child in &self.children {
            if let Some(fix) = Fix::from_spans(&child.message, &child.spans) {
                fixes.push(fix);
            }
        }
        fixes
    }

    /// The fixes that apply as they are.
    pub fn machine_applicable_fixes(&self) -> Vec<Fix> {
        self.fixes()
            .into_iter()
            .filter(|f| f.applicability == Applicability::MachineApplicable)
            .collect()
    }
}

/// One replacement of a suggestion, where rustc put it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub file_name: String,
    pub bytes: Range<usize>,
    /// 1-based, as rustc gives them.
    pub line_start: usize,
    pub line_end: usize,
    pub column_start: usize,
    pub column_end: usize,
    /// The span's lines as the compiler read them.
    pub lines: Vec<String>,
    pub text: String,
}

/// A suggestion: replacements that go together (in one or more files).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// The help's text ("remove this `mut`").
    pub message: String,
    /// The weakest of its replacements'.
    pub applicability: Applicability,
    pub replacements: Vec<Replacement>,
}

/// One change in char offsets, as `weep_lsp::edits::TextChange`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub range: Range<usize>,
    pub text: String,
}

/// A fix's changes to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFix {
    pub path: PathBuf,
    /// Sorted, non-overlapping, in chars of the text they were placed in.
    pub changes: Vec<TextChange>,
}

/// Why a fix cannot be placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixError {
    /// The file no longer reads as it did at that line (edited since).
    Stale { file: String, line: usize },
    /// Replacements of the fix overlap.
    Overlap,
    /// The file could not be read or written.
    Io(String),
}

impl std::fmt::Display for FixError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FixError::Stale { file, line } => {
                write!(f, "{file} changed at line {line} since the build")
            }
            FixError::Overlap => write!(f, "the suggestion's parts overlap"),
            FixError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl Fix {
    fn from_spans(message: &str, spans: &[Span]) -> Option<Fix> {
        let replacements: Vec<(&Span, &String)> = spans
            .iter()
            .filter_map(|s| s.suggested_replacement.as_ref().map(|r| (s, r)))
            .collect();
        if replacements.is_empty() {
            return None;
        }
        let applicability = replacements
            .iter()
            .map(|(s, _)| {
                s.suggestion_applicability
                    .unwrap_or(Applicability::Unspecified)
            })
            .max()
            .unwrap_or(Applicability::Unspecified);
        Some(Fix {
            message: message.to_string(),
            applicability,
            replacements: replacements
                .into_iter()
                .map(|(s, text)| Replacement {
                    file_name: s.file_name.clone(),
                    bytes: s.byte_start..s.byte_end,
                    line_start: s.line_start,
                    line_end: s.line_end,
                    column_start: s.column_start,
                    column_end: s.column_end,
                    lines: s.text.iter().map(|l| l.text.clone()).collect(),
                    text: text.clone(),
                })
                .collect(),
        })
    }

    /// The files it changes, as rustc names them, in order of appearance.
    pub fn files(&self) -> Vec<&str> {
        let mut files: Vec<&str> = Vec::new();
        for r in &self.replacements {
            if !files.contains(&r.file_name.as_str()) {
                files.push(&r.file_name);
            }
        }
        files
    }

    /// Its changes to `file` (as rustc names it), placed in `text`: the
    /// file's text, or an open document's (LF endings, a BOM kept as a
    /// char or not). Refused when a line differs from what rustc read.
    pub fn changes_in(&self, file: &str, text: &str) -> Result<Vec<TextChange>, FixError> {
        let lines = Lines::new(text);
        let mut changes = Vec::new();
        for r in self.replacements.iter().filter(|r| r.file_name == file) {
            let stale = || FixError::Stale {
                file: file.to_string(),
                line: r.line_start,
            };
            if r.line_start == 0 || r.line_end < r.line_start {
                return Err(stale());
            }
            // rustc gives every line of the span; check each.
            for (i, expected) in r.lines.iter().enumerate() {
                if lines.text(r.line_start - 1 + i) != Some(expected.as_str()) {
                    return Err(stale());
                }
            }
            let start = lines
                .offset(r.line_start - 1, r.column_start - 1)
                .ok_or_else(stale)?;
            let end = lines
                .offset(r.line_end - 1, r.column_end - 1)
                .ok_or_else(stale)?;
            if end < start {
                return Err(stale());
            }
            changes.push(TextChange {
                range: start..end,
                text: r.text.clone(),
            });
        }
        changes.sort_by_key(|c| (c.range.start, c.range.end));
        if changes
            .windows(2)
            .any(|w| w[1].range.start < w[0].range.end)
        {
            return Err(FixError::Overlap);
        }
        Ok(changes)
    }

    /// Its changes to each file on disk (`file_name` resolved against the
    /// workspace root), checked by lines and by rustc's byte offsets.
    pub fn file_changes(&self, workspace_root: &Path) -> Result<Vec<FileFix>, FixError> {
        self.files()
            .into_iter()
            .map(|file| self.file_change(workspace_root, file))
            .collect()
    }

    /// Its changes to one of its files (as rustc names it) on disk, checked
    /// as [`Fix::file_changes`] checks them.
    pub fn file_change(&self, workspace_root: &Path, file: &str) -> Result<FileFix, FixError> {
        let path = workspace_root.join(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| FixError::Io(format!("Cannot read {}: {e}", path.display())))?;
        let changes = self.changes_in(file, &text)?;
        // The byte offsets must name the same places.
        let replacements = self.replacements.iter().filter(|r| r.file_name == file);
        let mut by_bytes: Vec<Range<usize>> = replacements
            .map(|r| {
                let start = char_offset(&text, r.bytes.start);
                let end = char_offset(&text, r.bytes.end);
                match (start, end) {
                    (Some(s), Some(e)) => Ok(s..e),
                    _ => Err(FixError::Stale {
                        file: file.to_string(),
                        line: r.line_start,
                    }),
                }
            })
            .collect::<Result<_, _>>()?;
        by_bytes.sort_by_key(|r| (r.start, r.end));
        let by_lines: Vec<Range<usize>> = changes.iter().map(|c| c.range.clone()).collect();
        if by_bytes != by_lines {
            return Err(FixError::Stale {
                file: file.to_string(),
                line: self.replacements[0].line_start,
            });
        }
        Ok(FileFix { path, changes })
    }

    /// Places it in every file on disk and writes them. Nothing is written
    /// unless every part could be placed; a failed write stops there and
    /// says which file (those before it stay written).
    pub fn apply_to_files(&self, workspace_root: &Path) -> Result<Vec<PathBuf>, FixError> {
        let fixes = self.file_changes(workspace_root)?;
        let mut written = Vec::new();
        for fix in &fixes {
            let text = std::fs::read_to_string(&fix.path)
                .map_err(|e| FixError::Io(format!("Cannot read {}: {e}", fix.path.display())))?;
            let new = apply(&text, &fix.changes);
            std::fs::write(&fix.path, new)
                .map_err(|e| FixError::Io(format!("Cannot write {}: {e}", fix.path.display())))?;
            written.push(fix.path.clone());
        }
        Ok(written)
    }
}

/// The lines of a text as rustc counts them: split at LF, a CR before the
/// LF and a BOM at the start not part of any.
struct Lines<'a> {
    /// (char offset of the line's first char, the line without CR or BOM).
    lines: Vec<(usize, &'a str)>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let mut lines = Vec::new();
        let mut at = 0;
        for (i, raw) in text.split('\n').enumerate() {
            let mut line = raw.strip_suffix('\r').unwrap_or(raw);
            let mut start = at;
            if i == 0 {
                if let Some(rest) = line.strip_prefix('\u{feff}') {
                    line = rest;
                    start += 1;
                }
            }
            lines.push((start, line));
            at += raw.chars().count() + 1;
        }
        Lines { lines }
    }

    fn text(&self, row: usize) -> Option<&'a str> {
        self.lines.get(row).map(|(_, l)| *l)
    }

    /// The char offset of a 0-based char column in a 0-based row; the end
    /// of the line is a column too.
    fn offset(&self, row: usize, column: usize) -> Option<usize> {
        let (start, line) = self.lines.get(row)?;
        (column <= line.chars().count()).then_some(start + column)
    }
}

/// The char offset of a byte offset, `None` past the end or inside a char.
pub fn char_offset(text: &str, byte: usize) -> Option<usize> {
    if byte > text.len() || !text.is_char_boundary(byte) {
        return None;
    }
    Some(text[..byte].chars().count())
}

/// `text` with the (sorted, non-overlapping) changes made.
pub fn apply(text: &str, changes: &[TextChange]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for c in changes {
        let start = c.range.start.min(chars.len()).max(at);
        let end = c.range.end.min(chars.len()).max(start);
        out.extend(&chars[at..start]);
        out.push_str(&c.text);
        at = end;
    }
    out.extend(&chars[at..]);
    out
}

/// `text` without ANSI escapes: CSI sequences (colours) and OSC sequences
/// (cargo 1.95's OSC 8 hyperlinks, ended by BEL or ESC \).
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                // Parameters and intermediates, then one final byte.
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    out
}

/// The format the run tool asks a build for: cargo's JSON messages, the
/// diagnostics rendered too (with colours: the tool strips them).
pub const MESSAGE_FORMAT: &str = "--message-format=json-diagnostic-rendered-ansi";

/// The arguments of a `cargo` run with [`MESSAGE_FORMAT`] added after the
/// subcommand, when the subcommand compiles (`build`, `check`, `run`,
/// `test`, `bench`, `clippy`, `rustc`, `doc`, `fix` and their short forms)
/// and no `--message-format` is given; `None` otherwise (the run keeps its
/// arguments). A toolchain (`+nightly`) and flags before the subcommand stay
/// in front.
pub fn with_json_messages(args: &[String]) -> Option<Vec<String>> {
    if args
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "--message-format" || a.starts_with("--message-format="))
    {
        return None;
    }
    // Global flags that take a value, as cargo spells them.
    const VALUE: &[&str] = &["-C", "-Z", "--config", "--color", "--manifest-path"];
    let mut i = 0;
    while i < args.len() && (args[i].starts_with('+') || args[i].starts_with('-')) {
        if VALUE.contains(&args[i].as_str()) {
            i += 1;
        }
        i += 1;
    }
    let sub = args.get(i)?;
    let compiles = matches!(
        sub.as_str(),
        "build"
            | "b"
            | "check"
            | "c"
            | "run"
            | "r"
            | "test"
            | "t"
            | "bench"
            | "clippy"
            | "rustc"
            | "doc"
            | "d"
            | "fix"
    );
    if !compiles {
        return None;
    }
    let mut out = args[..=i].to_vec();
    out.push(MESSAGE_FORMAT.to_string());
    out.extend(args[i + 1..].iter().cloned());
    Some(out)
}

/// The workspace root a package's diagnostics are relative to: the nearest
/// directory at or above the manifest's whose `Cargo.toml` has a
/// `[workspace]` table, else the package's own directory. (rustc runs in
/// the workspace root and names a member's files relative to it.)
pub fn workspace_root_of(manifest_path: &Path) -> PathBuf {
    let package = manifest_path.parent().unwrap_or(Path::new("/"));
    for dir in package.ancestors() {
        let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        if text.lines().any(|l| l.trim() == "[workspace]") {
            return dir.to_path_buf();
        }
    }
    package.to_path_buf()
}

/// A `compiler-artifact` message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub package_id: String,
    pub manifest_path: PathBuf,
    pub target_name: String,
    pub target_kinds: Vec<String>,
    pub src_path: PathBuf,
    /// Built with the test harness.
    pub test: bool,
    pub filenames: Vec<PathBuf>,
    pub executable: Option<PathBuf>,
    /// The features the unit was built with (after unification).
    pub features: Vec<String>,
    /// Up to date: not compiled by this build.
    pub fresh: bool,
}

/// A `compiler-message` message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompilerMessage {
    pub package_id: String,
    pub manifest_path: PathBuf,
    pub target_name: String,
    pub target_kinds: Vec<String>,
    pub diagnostic: Diagnostic,
}

/// A line of cargo's stdout under a JSON message format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Compiler(Box<CompilerMessage>),
    Artifact(Artifact),
    BuildScript {
        package_id: String,
    },
    Finished {
        success: bool,
    },
    /// Another `reason` (cargo adds some now and then).
    Other(String),
    /// Not JSON: a program's own output (`cargo run`, a test binary).
    Text(String),
}

#[derive(Deserialize)]
struct RawTarget {
    name: String,
    #[serde(default)]
    kind: Vec<String>,
    #[serde(default)]
    src_path: PathBuf,
}

#[derive(Deserialize)]
struct RawProfile {
    #[serde(default)]
    test: bool,
}

#[derive(Deserialize)]
struct RawLine {
    reason: String,
    #[serde(default)]
    package_id: String,
    #[serde(default)]
    manifest_path: PathBuf,
    #[serde(default)]
    target: Option<RawTarget>,
    #[serde(default)]
    message: Option<RawDiagnostic>,
    #[serde(default)]
    profile: Option<RawProfile>,
    #[serde(default)]
    filenames: Vec<PathBuf>,
    #[serde(default)]
    executable: Option<PathBuf>,
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    fresh: bool,
    #[serde(default)]
    success: bool,
}

/// One line of cargo's stdout.
pub fn parse_line(line: &str) -> Message {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return Message::Text(line.to_string());
    }
    let Ok(raw) = serde_json::from_str::<RawLine>(trimmed) else {
        return Message::Text(line.to_string());
    };
    let (target_name, target_kinds, src_path) = match raw.target {
        Some(t) => (t.name, t.kind, t.src_path),
        None => Default::default(),
    };
    match raw.reason.as_str() {
        "compiler-message" => match raw.message {
            Some(m) => Message::Compiler(Box::new(CompilerMessage {
                package_id: raw.package_id,
                manifest_path: raw.manifest_path,
                target_name,
                target_kinds,
                diagnostic: m.into(),
            })),
            None => Message::Other(raw.reason),
        },
        "compiler-artifact" => Message::Artifact(Artifact {
            package_id: raw.package_id,
            manifest_path: raw.manifest_path,
            target_name,
            target_kinds,
            src_path,
            test: raw.profile.is_some_and(|p| p.test),
            filenames: raw.filenames,
            executable: raw.executable,
            features: raw.features,
            fresh: raw.fresh,
        }),
        "build-script-executed" => Message::BuildScript {
            package_id: raw.package_id,
        },
        "build-finished" => Message::Finished {
            success: raw.success,
        },
        _ => Message::Other(raw.reason),
    }
}

/// A file (as rustc names it) and its diagnostics.
pub type FileGroup<'a> = (&'a str, Vec<&'a Diagnostic>);
/// A package id and its files.
pub type PackageGroup<'a> = (&'a str, Vec<FileGroup<'a>>);

/// A build's messages as a build tree needs them: the diagnostics (each
/// once: a lib and its test build report the same warning), the counts,
/// the units compiled, the end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildLog {
    pub diagnostics: Vec<CompilerMessage>,
    pub errors: usize,
    pub warnings: usize,
    pub artifacts: Vec<Artifact>,
    /// `None` until `build-finished`.
    pub success: Option<bool>,
    /// The lines that were not JSON.
    pub text: Vec<String>,
}

impl BuildLog {
    /// Takes in a line of stdout; returns the message it was.
    pub fn push(&mut self, line: &str) -> Message {
        let message = parse_line(line);
        match &message {
            Message::Compiler(m) => {
                let d = &m.diagnostic;
                // "aborting due to ..." summaries carry no span.
                let summary = d.spans.is_empty()
                    && (d.message.starts_with("aborting due to")
                        || d.message.ends_with("warnings emitted")
                        || d.message.ends_with("warning emitted"));
                let seen = self
                    .diagnostics
                    .iter()
                    .any(|x| x.package_id == m.package_id && x.diagnostic.rendered == d.rendered);
                if !summary && !seen {
                    if d.level.is_error() {
                        self.errors += 1;
                    } else if d.level == Level::Warning {
                        self.warnings += 1;
                    }
                    self.diagnostics.push((**m).clone());
                }
            }
            Message::Artifact(a) => self.artifacts.push(a.clone()),
            Message::Finished { success } => self.success = Some(*success),
            Message::Text(t) => self.text.push(t.clone()),
            Message::BuildScript { .. } | Message::Other(_) => {}
        }
        message
    }

    /// The diagnostics grouped by package id, then by the primary span's
    /// file, in the order they came.
    pub fn grouped(&self) -> Vec<PackageGroup<'_>> {
        let mut out: Vec<PackageGroup<'_>> = Vec::new();
        for m in &self.diagnostics {
            let file = m
                .diagnostic
                .primary_span()
                .map(|s| s.file_name.as_str())
                .unwrap_or("");
            let ix = match out.iter().position(|(p, _)| *p == m.package_id) {
                Some(ix) => ix,
                None => {
                    out.push((&m.package_id, Vec::new()));
                    out.len() - 1
                }
            };
            let files = &mut out[ix].1;
            match files.iter_mut().find(|(f, _)| *f == file) {
                Some((_, list)) => list.push(&m.diagnostic),
                None => files.push((file, vec![&m.diagnostic])),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_and_hyperlinks_come_off() {
        let text = "\u{1b}[1m\u{1b}[33mwarning\u{1b}[0m: x \u{1b}]8;;https://doc.rust-lang.org/\u{1b}\\`dev` profile\u{1b}]8;;\u{1b}\\ done\u{1b}]8;;u\u{7}!";
        assert_eq!(strip_ansi(text), "warning: x `dev` profile done!");
        assert_eq!(strip_ansi("plain é"), "plain é");
    }

    #[test]
    fn builds_ask_for_json_messages() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            with_json_messages(&s(&["build", "--release"])),
            Some(s(&["build", MESSAGE_FORMAT, "--release"]))
        );
        assert_eq!(
            with_json_messages(&s(&[
                "+nightly",
                "-C",
                "w",
                "t",
                "x",
                "--",
                "--message-format"
            ])),
            Some(s(&[
                "+nightly",
                "-C",
                "w",
                "t",
                MESSAGE_FORMAT,
                "x",
                "--",
                "--message-format"
            ]))
        );
        assert_eq!(with_json_messages(&s(&["fmt"])), None);
        assert_eq!(with_json_messages(&s(&["nextest", "run"])), None);
        assert_eq!(
            with_json_messages(&s(&["build", "--message-format=short"])),
            None
        );
        assert_eq!(with_json_messages(&[]), None);
    }

    #[test]
    fn diagnostics_are_relative_to_the_workspace_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"a/b\"]\n",
        )
        .unwrap();
        std::fs::write(root.join("a/b/Cargo.toml"), "[package]\nname = \"b\"\n").unwrap();
        assert_eq!(workspace_root_of(&root.join("a/b/Cargo.toml")), root);
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"r\"\n").unwrap();
        assert_eq!(
            workspace_root_of(&root.join("a/b/Cargo.toml")),
            root.join("a/b")
        );
    }

    #[test]
    fn byte_offsets_become_char_offsets() {
        let text = "\u{feff}é😀a";
        assert_eq!(char_offset(text, 0), Some(0));
        assert_eq!(char_offset(text, 3), Some(1));
        assert_eq!(char_offset(text, 5), Some(2));
        assert_eq!(char_offset(text, 6), None);
        assert_eq!(char_offset(text, 9), Some(3));
        assert_eq!(char_offset(text, 10), Some(4));
        assert_eq!(char_offset(text, 11), None);
    }

    #[test]
    fn lines_leave_out_cr_and_bom() {
        let l = Lines::new("\u{feff}ab\r\ncé\n");
        assert_eq!(l.text(0), Some("ab"));
        assert_eq!(l.text(1), Some("cé"));
        assert_eq!(l.text(2), Some(""));
        assert_eq!(l.offset(0, 0), Some(1));
        assert_eq!(l.offset(0, 2), Some(3));
        assert_eq!(l.offset(0, 3), None);
        assert_eq!(l.offset(1, 2), Some(7));
        assert_eq!(l.offset(3, 0), None);
    }

    #[test]
    fn changes_apply_in_chars() {
        let changes = vec![
            TextChange {
                range: 1..2,
                text: "E".into(),
            },
            TextChange {
                range: 3..3,
                text: "+".into(),
            },
        ];
        assert_eq!(apply("aébc", &changes), "aEb+c");
    }

    #[test]
    fn text_and_unknown_lines_are_kept_apart() {
        assert_eq!(parse_line("hello"), Message::Text("hello".into()));
        assert_eq!(parse_line("{oops"), Message::Text("{oops".into()));
        assert_eq!(
            parse_line(r#"{"reason":"something-new"}"#),
            Message::Other("something-new".into())
        );
        assert_eq!(
            parse_line(r#"{"reason":"build-finished","success":false}"#),
            Message::Finished { success: false }
        );
    }
}
