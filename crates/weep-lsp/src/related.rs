//! A diagnostic's details beyond its range and message: what the editor
//! needs to write the message at the end of the line and a label on each
//! related span ("value moved here"), and to link the error code.
//!
//! What rust-analyzer 2026-06-01 publishes, checked against it on a moved
//! value (`let t = s; println!("{s}")`) and an unneeded `mut`:
//!
//! - Its own analysis: source `rust-analyzer`, a code such as
//!   `unused-variables`, a link to its manual, no related information.
//! - The check's (flycheck): source `rustc` or `clippy`, the code (`E0382`,
//!   `unused_mut`; a clippy lint without its `clippy::`), the link to the
//!   error index or the lint list, `data.rendered` with the compiler's
//!   whole text as `cargo check` prints it, and the message with the
//!   primary span's label as a second line ("borrow of moved value: `s`" /
//!   "value borrowed here after move"). Every secondary span and every
//!   child with a span (helps, notes) is a related entry ("value moved
//!   here", "move occurs because ...", "consider cloning ...: `.clone()`").
//!   An error inside a macro call stands at the exact place, with related
//!   entries "Actual error occurred here" (in the macro's source, often
//!   the standard library's) and "Error originated from macro call here".
//! - Besides the primary, rust-analyzer publishes a hint diagnostic for
//!   each related entry (its message, related back to the primary as
//!   "original diagnostic"), and one at each macro call ("Exact error
//!   occurred here"). They are [`Role::Echo`] and [`Role::MacroCall`]: an
//!   editor that draws the primary's notes itself skips them.

use crate::edits::LineIndex;
use crate::position::Encoding;
use lsp_types::{Diagnostic, DiagnosticSeverity, Location, NumberOrString, Url};
use std::ops::Range;
use std::path::PathBuf;

/// Who found the problem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The server's own analysis, as you type.
    Native,
    /// The compiler, through the check on save.
    Rustc,
    /// Clippy, through the check on save (`check.command` = `clippy`).
    Clippy,
    /// Another source, named as the server named it.
    Other(String),
    /// No source given.
    Unknown,
}

impl Origin {
    pub fn of(source: Option<&str>) -> Origin {
        match source {
            Some("rust-analyzer") => Origin::Native,
            Some("rustc") => Origin::Rustc,
            Some("clippy") => Origin::Clippy,
            Some(other) => Origin::Other(other.to_string()),
            None => Origin::Unknown,
        }
    }

    /// Whether it came from the check (and goes when the check is cleared).
    pub fn is_check(&self) -> bool {
        matches!(self, Origin::Rustc | Origin::Clippy)
    }
}

/// What a diagnostic is among those published for one problem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    /// The problem itself.
    Primary,
    /// A hint repeating one of the primary's related entries; `of` is where
    /// the primary stands.
    Echo { of: Location },
    /// A hint at a macro call the error came out of; `exact` is where the
    /// error is.
    MacroCall { exact: Location },
}

/// What a related entry says about its span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// A label for the span ("value moved here"), a note or a help.
    Label,
    /// Where a macro's expansion put the error, or the call it came from.
    Macro,
    /// The primary, from an echo or a macro-call hint.
    Original,
}

/// One related entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub location: Location,
    /// The file, when the location is one.
    pub path: Option<PathBuf>,
    /// The span as char offsets, when it is in the diagnostic's own file
    /// (the text the [`detail`] was given).
    pub span: Option<Range<usize>>,
    pub message: String,
    pub kind: NoteKind,
}

/// A diagnostic's details, read from what the server sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    /// The message's first line: what the end of the line shows.
    pub headline: String,
    /// The message's other lines (the primary span's label, notes without
    /// a span), if any.
    pub more: Option<String>,
    /// The code as text (`E0382`, `unused_mut`, `unused-variables`).
    pub code: Option<String>,
    /// The code's page (`codeDescription.href`).
    pub link: Option<String>,
    pub origin: Origin,
    /// The compiler's text as `cargo check` prints it (`data.rendered`),
    /// without colour codes.
    pub rendered: Option<String>,
    pub role: Role,
    pub notes: Vec<Note>,
}

impl Detail {
    /// The notes to draw as labels on spans of the diagnostic's own file.
    pub fn labels(&self) -> impl Iterator<Item = (&Range<usize>, &str)> {
        self.notes
            .iter()
            .filter(|n| n.kind == NoteKind::Label)
            .filter_map(|n| Some((n.span.as_ref()?, n.message.as_str())))
    }
}

/// The message rust-analyzer gives a related entry pointing back at the
/// primary.
const ORIGINAL: &str = "original diagnostic";
const EXACT: &str = "Exact error occurred here";
const MACRO_NOTES: [&str; 2] = [
    "Actual error occurred here",
    "Error originated from macro call here",
];

/// The details of `diagnostic`, published for `uri` whose text `index`
/// holds (spans elsewhere keep only their location).
pub fn detail(diagnostic: &Diagnostic, uri: &Url, index: &LineIndex, encoding: Encoding) -> Detail {
    let mut lines = diagnostic.message.splitn(2, '\n');
    let headline = lines.next().unwrap_or_default().to_string();
    let more = lines
        .next()
        .map(str::to_string)
        .filter(|m| !m.trim().is_empty());
    let related = diagnostic
        .related_information
        .as_deref()
        .unwrap_or_default();
    let hint = diagnostic.severity == Some(DiagnosticSeverity::HINT);
    let role = match related {
        [one] if hint && one.message == ORIGINAL => Role::Echo {
            of: one.location.clone(),
        },
        [one] if hint && one.message == EXACT => Role::MacroCall {
            exact: one.location.clone(),
        },
        _ => Role::Primary,
    };
    let notes = related
        .iter()
        .map(|r| {
            let kind = if r.message == ORIGINAL || r.message == EXACT {
                NoteKind::Original
            } else if MACRO_NOTES.contains(&r.message.as_str()) {
                NoteKind::Macro
            } else {
                NoteKind::Label
            };
            Note {
                path: crate::path(&r.location.uri),
                span: (r.location.uri == *uri).then(|| index.range(r.location.range, encoding)),
                location: r.location.clone(),
                message: r.message.clone(),
                kind,
            }
        })
        .collect();
    Detail {
        headline,
        more,
        code: diagnostic.code.as_ref().map(|c| match c {
            NumberOrString::Number(n) => n.to_string(),
            NumberOrString::String(s) => s.clone(),
        }),
        link: diagnostic
            .code_description
            .as_ref()
            .map(|d| d.href.to_string()),
        origin: Origin::of(diagnostic.source.as_deref()),
        rendered: diagnostic
            .data
            .as_ref()
            .and_then(|d| d.get("rendered"))
            .and_then(|r| r.as_str())
            .map(strip_ansi),
        role,
        notes,
    }
}

/// Text without ANSI escape sequences (a client that asks for
/// `colorDiagnosticOutput` gets them in `rendered`; WEEP does not ask).
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The standard library's file in the fixture, as this platform spells
    /// an absolute path: a file URI has no path on Windows without a drive.
    const STD: &str = if cfg!(windows) {
        "C:/rust/library/std/src/macros.rs"
    } else {
        "/rust/library/std/src/macros.rs"
    };

    /// The shape rust-analyzer 2026-06-01 published for a moved value.
    fn moved(uri: &str) -> Vec<Diagnostic> {
        let r = |l1: u32, c1: u32, l2: u32, c2: u32| json!({"start": {"line": l1, "character": c1}, "end": {"line": l2, "character": c2}});
        let at = |l1, c1, l2, c2| json!({"uri": uri, "range": r(l1, c1, l2, c2)});
        let std = format!("file:///{}", STD.trim_start_matches('/'));
        serde_json::from_value(json!([
            {"range": r(2, 4, 2, 23), "severity": 4, "code": "E0382",
             "codeDescription": {"href": "https://doc.rust-lang.org/error-index.html#E0382"},
             "source": "rustc",
             "message": "borrow of moved value: `s`\nvalue borrowed here after move",
             "relatedInformation": [{"location": at(2, 15, 2, 16), "message": EXACT}],
             "data": {"rendered": "error[E0382]: borrow of moved value: `s`\n"}},
            {"range": r(2, 15, 2, 16), "severity": 1, "code": "E0382",
             "codeDescription": {"href": "https://doc.rust-lang.org/error-index.html#E0382"},
             "source": "rustc",
             "message": "borrow of moved value: `s`\nvalue borrowed here after move",
             "relatedInformation": [
                {"location": {"uri": std, "range": r(142, 27, 142, 60)}, "message": "Actual error occurred here"},
                {"location": at(2, 4, 2, 23), "message": "Error originated from macro call here"},
                {"location": at(1, 12, 1, 13), "message": "value moved here"},
                {"location": at(0, 8, 0, 9), "message": "move occurs because `s` has type `String`, which does not implement the `Copy` trait"}
             ],
             "data": {"rendered": "\u{1b}[0m\u{1b}[1m\u{1b}[38;5;9merror[E0382]\u{1b}[0m: borrow of moved value: `s`\n"}},
            {"range": r(1, 12, 1, 13), "severity": 4, "code": "E0382", "source": "rustc",
             "message": "value moved here",
             "relatedInformation": [{"location": at(2, 15, 2, 16), "message": ORIGINAL}]},
            {"range": r(3, 4, 3, 5), "severity": 2, "code": "unused-variables",
             "codeDescription": {"href": "https://rust-analyzer.github.io/book/diagnostics.html#unused-variables"},
             "source": "rust-analyzer", "message": "unused variable"}
        ]))
        .unwrap()
    }

    #[test]
    fn a_moved_value_reads_as_notes() {
        let text =
            "    let s = String::from(\"x\");\n    let t = s;\n    println!(\"{s} {t}\");\n    x\n";
        let main = if cfg!(windows) { "C:/w" } else { "w" };
        let uri: Url = format!("file:///{main}/src/main.rs").parse().unwrap();
        let index = LineIndex::new(text);
        let all = moved(uri.as_str());
        let details: Vec<Detail> = all
            .iter()
            .map(|d| detail(d, &uri, &index, Encoding::Utf32))
            .collect();
        assert!(matches!(details[0].role, Role::MacroCall { .. }));
        assert!(matches!(details[2].role, Role::Echo { .. }));
        let primary = &details[1];
        assert_eq!(primary.role, Role::Primary);
        assert_eq!(primary.headline, "borrow of moved value: `s`");
        assert_eq!(
            primary.more.as_deref(),
            Some("value borrowed here after move")
        );
        assert_eq!(primary.code.as_deref(), Some("E0382"));
        assert_eq!(
            primary.link.as_deref(),
            Some("https://doc.rust-lang.org/error-index.html#E0382")
        );
        assert_eq!(primary.origin, Origin::Rustc);
        assert!(primary.origin.is_check());
        assert_eq!(
            primary.rendered.as_deref(),
            Some("error[E0382]: borrow of moved value: `s`\n")
        );
        let labels: Vec<(Range<usize>, &str)> =
            primary.labels().map(|(r, m)| (r.clone(), m)).collect();
        let moved_at = text.find("s;").unwrap();
        assert_eq!(labels[0], (moved_at..moved_at + 1, "value moved here"));
        assert_eq!(labels[1].0, 8..9);
        assert_eq!(labels.len(), 2);
        let std = &primary.notes[0];
        assert_eq!(std.kind, NoteKind::Macro);
        assert_eq!(std.span, None);
        assert_eq!(std.path.as_deref(), Some(std::path::Path::new(STD)));
        let native = &details[3];
        assert_eq!(native.origin, Origin::Native);
        assert!(!native.origin.is_check());
        assert_eq!(native.code.as_deref(), Some("unused-variables"));
        assert!(native.notes.is_empty() && native.rendered.is_none() && native.more.is_none());
    }

    #[test]
    fn ansi_is_stripped() {
        assert_eq!(strip_ansi("\u{1b}[1;31merror\u{1b}[0m: x"), "error: x");
        assert_eq!(strip_ansi("plain [text]"), "plain [text]");
    }
}
