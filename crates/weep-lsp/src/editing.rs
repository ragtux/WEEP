//! rust-analyzer's editing extensions, each advertised under the server's
//! `experimental` capabilities (checked with [`offers`]): join lines, move
//! an item up or down, the matching brace, Enter's continuation of a
//! comment, and the external documentation of a symbol.
//!
//! What rust-analyzer 2026-06-01 answers, checked against it:
//!
//! - `experimental/joinLines`: text edits (`{` + newline + indent becomes
//!   a space, a block of one expression loses its braces).
//! - `experimental/moveItem`: snippet edits swapping the item with its
//!   neighbour, `$0` where the caret goes; `[]` when there is none.
//! - `experimental/matchingBrace`: a position per position asked, the
//!   same position where there is no brace.
//! - `experimental/onEnter`: snippet edits inside a comment or doc comment
//!   (`\n// $0`), `null` elsewhere: the editor then inserts its own newline.
//! - `experimental/externalDocs`: with the client's `localDocs` capability
//!   (which WEEP declares) `{"web", "local"}`, each a URL or null; without
//!   it a bare URL string. The local one is the toolchain's rustdoc HTML.
//! - Exit points need nothing new: `textDocument/documentHighlight` on a
//!   `fn` keyword or a `return` answers the `fn` keyword, every `return`
//!   and the tail expression; on `if` it answers `null`.

use crate::edits::{LineIndex, TextChange};
use crate::position::Encoding;
use lsp_types::request::Request;
use lsp_types::{
    InsertTextFormat, Position, Range, ServerCapabilities, TextDocumentIdentifier,
    TextDocumentPositionParams,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Whether the server's experimental capabilities list `name`
/// (`joinLines`, `moveItem`, `matchingBrace`, `onEnter`, `externalDocs`).
pub fn offers(capabilities: &ServerCapabilities, name: &str) -> bool {
    capabilities
        .experimental
        .as_ref()
        .and_then(|e| e.get(name))
        .is_some_and(|v| v == &Value::Bool(true) || v.is_object())
}

/// `experimental/joinLines`.
pub enum JoinLines {}

impl Request for JoinLines {
    type Params = JoinLinesParams;
    type Result = Vec<lsp_types::TextEdit>;
    const METHOD: &'static str = "experimental/joinLines";
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinLinesParams {
    pub text_document: TextDocumentIdentifier,
    /// One per caret or selection.
    pub ranges: Vec<Range>,
}

/// `experimental/moveItem`.
pub enum MoveItem {}

impl Request for MoveItem {
    type Params = MoveItemParams;
    type Result = Vec<SnippetTextEdit>;
    const METHOD: &'static str = "experimental/moveItem";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItemParams {
    pub text_document: TextDocumentIdentifier,
    pub range: Range,
    pub direction: Direction,
}

/// `experimental/matchingBrace`.
pub enum MatchingBrace {}

impl Request for MatchingBrace {
    type Params = MatchingBraceParams;
    type Result = Vec<Position>;
    const METHOD: &'static str = "experimental/matchingBrace";
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchingBraceParams {
    pub text_document: TextDocumentIdentifier,
    /// One per caret; the answer has one per position, in order.
    pub positions: Vec<Position>,
}

/// `experimental/onEnter`.
pub enum OnEnter {}

impl Request for OnEnter {
    type Params = TextDocumentPositionParams;
    type Result = Option<Vec<SnippetTextEdit>>;
    const METHOD: &'static str = "experimental/onEnter";
}

/// `experimental/externalDocs`.
pub enum ExternalDocs {}

impl Request for ExternalDocs {
    type Params = TextDocumentPositionParams;
    type Result = Value;
    const METHOD: &'static str = "experimental/externalDocs";
}

/// A text edit whose new text may be a snippet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnippetTextEdit {
    pub range: Range,
    pub new_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_text_format: Option<InsertTextFormat>,
}

/// The documentation's addresses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Docs {
    /// On docs.rs or doc.rust-lang.org.
    pub web: Option<String>,
    /// The toolchain's or the workspace's rustdoc output (`file:`).
    pub local: Option<String>,
}

/// An `externalDocs` answer, in either shape; `None` when it has neither.
pub fn docs(answer: &Value) -> Option<Docs> {
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string);
    let docs = match answer {
        Value::String(s) => Docs {
            web: Some(s.clone()),
            local: None,
        },
        Value::Object(o) => Docs {
            web: text(o.get("web")),
            local: text(o.get("local")),
        },
        _ => return None,
    };
    (docs.web.is_some() || docs.local.is_some()).then_some(docs)
}

/// Snippet edits made plain: the changes in char offsets of `text`, sorted,
/// and where the caret goes in the text they make (the first `$0` or
/// tabstop), if a snippet says.
pub fn snippet_changes(
    text: &str,
    edits: &[SnippetTextEdit],
    encoding: Encoding,
) -> (Vec<TextChange>, Option<usize>) {
    let index = LineIndex::new(text);
    let mut out: Vec<(TextChange, Option<usize>)> = edits
        .iter()
        .map(|e| {
            let start = index.offset(e.range.start, encoding);
            let end = index.offset(e.range.end, encoding).max(start);
            let (new, caret) = if e.insert_text_format == Some(InsertTextFormat::SNIPPET) {
                let plain = crate::snippet::plain(&e.new_text);
                let caret = plain.select.map(|s| s.start);
                (plain.text, caret)
            } else {
                (e.new_text.clone(), None)
            };
            (
                TextChange {
                    range: start..end,
                    text: new,
                },
                caret,
            )
        })
        .collect();
    out.sort_by_key(|(c, _)| (c.range.start, c.range.end));
    let mut kept: Vec<TextChange> = Vec::new();
    let mut caret = None;
    let mut shift: isize = 0;
    for (c, at) in out {
        if kept.last().is_some_and(|k| c.range.start < k.range.end) {
            continue;
        }
        if caret.is_none() {
            if let Some(at) = at {
                caret = Some((c.range.start as isize + shift) as usize + at);
            }
        }
        shift += c.text.chars().count() as isize - (c.range.end - c.range.start) as isize;
        kept.push(c);
    }
    (kept, caret)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn docs_in_both_shapes() {
        assert_eq!(
            docs(&json!("https://docs.rs/x")),
            Some(Docs {
                web: Some("https://docs.rs/x".into()),
                local: None
            })
        );
        let both = docs(&json!({"web": "https://w", "local": "file:///l"})).unwrap();
        assert_eq!(both.local.as_deref(), Some("file:///l"));
        assert_eq!(docs(&json!({"web": null, "local": null})), None);
        assert_eq!(docs(&Value::Null), None);
    }

    #[test]
    fn params_serialize_as_the_server_reads_them() {
        let p = MoveItemParams {
            text_document: TextDocumentIdentifier {
                uri: "file:///a.rs".parse().unwrap(),
            },
            range: Range::default(),
            direction: Direction::Up,
        };
        assert_eq!(serde_json::to_value(&p).unwrap()["direction"], json!("Up"));
    }

    #[test]
    fn a_moved_item_puts_the_caret_on_its_name() {
        // rust-analyzer's answer to moving `helper` above `fact`.
        let text = "fn fact() {\n    1\n}\n\nfn helper() {\n    2\n}\n";
        let edits: Vec<SnippetTextEdit> = serde_json::from_value(json!([
            {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 2, "character": 1}},
             "newText": "fn $0helper() {\n    2\n}", "insertTextFormat": 2},
            {"range": {"start": {"line": 4, "character": 0}, "end": {"line": 6, "character": 1}},
             "newText": "fn fact() {\n    1\n}", "insertTextFormat": 2}
        ]))
        .unwrap();
        let (changes, caret) = snippet_changes(text, &edits, Encoding::Utf32);
        let moved = crate::apply(text, &changes);
        assert_eq!(moved, "fn helper() {\n    2\n}\n\nfn fact() {\n    1\n}\n");
        assert_eq!(caret, Some(3));
    }

    #[test]
    fn a_comment_continues_after_earlier_changes() {
        let text = "ab\n// c\n";
        let edits = vec![
            SnippetTextEdit {
                range: Range::new(Position::new(0, 0), Position::new(0, 0)),
                new_text: "xyz".into(),
                insert_text_format: None,
            },
            SnippetTextEdit {
                range: Range::new(Position::new(1, 4), Position::new(1, 4)),
                new_text: "\n// $0".into(),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
            },
        ];
        let (changes, caret) = snippet_changes(text, &edits, Encoding::Utf32);
        let after = crate::apply(text, &changes);
        assert_eq!(after, "xyzab\n// c\n// \n");
        assert_eq!(caret, Some(after.chars().count() - 1));
    }
}
