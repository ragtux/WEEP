//! Inlay hints (`textDocument/inlayHint`): the parameter names and types
//! Fleet draws inside a line (`editor.showInlayHints`). A server's answer
//! becomes [`Hint`]s at char offsets, in the order they are drawn.

use crate::edits::LineIndex;
use crate::position::Encoding;
use lsp_types::{
    InlayHint, InlayHintKind, InlayHintLabel, OneOf, Position, Range, ServerCapabilities,
};

/// The text a hint belongs to. A caret at the hint's offset stays beside
/// that text, and so does what is typed there: `x|: i32`, `k: |1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// The text before it (a type).
    Previous,
    /// The text after it (a parameter's name).
    Next,
}

/// One hint: a char offset, its label on one line, and whether the server
/// wants space around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub offset: usize,
    pub label: String,
    pub side: Side,
    pub padding_left: bool,
    pub padding_right: bool,
}

/// Whether the server answers `textDocument/inlayHint`.
pub fn provided(capabilities: &ServerCapabilities) -> bool {
    match &capabilities.inlay_hint_provider {
        Some(OneOf::Left(provided)) => *provided,
        Some(OneOf::Right(_)) => true,
        None => false,
    }
}

/// The whole text as the range a request asks about.
pub fn whole(index: &LineIndex, encoding: Encoding) -> Range {
    Range::new(Position::new(0, 0), index.position(usize::MAX, encoding))
}

/// A label on one line: its parts joined, with a space for each char that
/// would break the line or has no width of its own (a tab, a control char).
fn label_text(label: &InlayHintLabel) -> String {
    let clean = |c: char| match c {
        '\u{2028}' | '\u{2029}' => ' ',
        c if c.is_control() => ' ',
        c => c,
    };
    match label {
        InlayHintLabel::String(s) => s.chars().map(clean).collect(),
        InlayHintLabel::LabelParts(parts) => parts
            .iter()
            .flat_map(|p| p.value.chars())
            .map(clean)
            .collect(),
    }
}

/// Types go with the text before them, parameter names with the text
/// after. A hint of no kind goes with the text before it when the server
/// sets it apart there only, as it does a type at a line's end (a closing
/// brace's item is such a hint), else with the text after it.
fn side(kind: Option<InlayHintKind>, padding_left: bool, padding_right: bool) -> Side {
    match kind {
        Some(InlayHintKind::TYPE) => Side::Previous,
        Some(InlayHintKind::PARAMETER) => Side::Next,
        _ if padding_left && !padding_right => Side::Previous,
        _ => Side::Next,
    }
}

/// An answer's hints in the text it was asked about: positions past a
/// row's or the text's end are clamped to it, blank labels dropped. Sorted
/// by offset; those at one offset by side (the ones that go with the text
/// before come first), else in the server's order.
pub fn hints(answer: Vec<InlayHint>, index: &LineIndex, encoding: Encoding) -> Vec<Hint> {
    let mut out: Vec<Hint> = answer
        .iter()
        .filter_map(|hint| {
            let label = label_text(&hint.label);
            let padding_left = hint.padding_left.unwrap_or(false);
            let padding_right = hint.padding_right.unwrap_or(false);
            (!label.trim().is_empty()).then(|| Hint {
                offset: index.offset(hint.position, encoding),
                label,
                side: side(hint.kind, padding_left, padding_right),
                padding_left,
                padding_right,
            })
        })
        .collect();
    out.sort_by_key(|h| (h.offset, h.side));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn found(answer: Value, text: &str, encoding: Encoding) -> Vec<Hint> {
        let answer = serde_json::from_value(answer).unwrap();
        hints(answer, &LineIndex::new(text), encoding)
    }

    fn at(line: u32, character: u32, label: &str) -> Value {
        json!({"position": {"line": line, "character": character}, "label": label})
    }

    #[test]
    fn labels_are_strings_or_parts() {
        let answer = json!([
            {"position": {"line": 0, "character": 5}, "label": ": i32", "kind": 1,
             "paddingLeft": false, "paddingRight": true},
            {"position": {"line": 0, "character": 9}, "kind": 2, "paddingLeft": true,
             "label": [{"value": "k"}, {"value": ":", "tooltip": "a key"}]},
        ]);
        assert_eq!(
            found(answer, "let x = f(1);\n", Encoding::Utf16),
            vec![
                Hint {
                    offset: 5,
                    label: ": i32".into(),
                    side: Side::Previous,
                    padding_left: false,
                    padding_right: true,
                },
                Hint {
                    offset: 9,
                    label: "k:".into(),
                    side: Side::Next,
                    padding_left: true,
                    padding_right: false,
                },
            ]
        );
    }

    #[test]
    fn labels_stay_on_one_line_and_blank_ones_are_dropped() {
        let answer = json!([
            at(0, 0, "a\r\nb\tc\u{2028}d"),
            at(0, 1, ""),
            at(0, 1, " \n"),
            {"position": {"line": 0, "character": 1}, "label": []},
        ]);
        let found = found(answer, "xyz", Encoding::Utf8);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "a  b c d");
    }

    #[test]
    fn a_hint_of_no_kind_goes_by_its_padding() {
        assert_eq!(side(None, false, false), Side::Next);
        assert_eq!(side(None, true, true), Side::Next);
        assert_eq!(side(None, false, true), Side::Next);
        assert_eq!(side(None, true, false), Side::Previous);
        assert_eq!(side(Some(InlayHintKind::TYPE), false, true), Side::Previous);
        assert_eq!(
            side(Some(InlayHintKind::PARAMETER), true, false),
            Side::Next
        );
    }

    #[test]
    fn positions_follow_the_encoding() {
        // "é" is 2 bytes and 1 UTF-16 unit, "😀" 4 bytes and 2 units.
        for (encoding, character) in [
            (Encoding::Utf8, 6),
            (Encoding::Utf16, 3),
            (Encoding::Utf32, 2),
        ] {
            let found = found(json!([at(1, character, "h")]), "a\né😀x\n", encoding);
            assert_eq!(found[0].offset, 4, "{encoding:?}");
        }
    }

    #[test]
    fn positions_out_of_range_are_clamped() {
        let answer = json!([at(9, 0, "c"), at(0, 99, "a"), at(1, 99, "b")]);
        let found_in = found(answer, "ab\r\ncd", Encoding::Utf16);
        let found_in: Vec<(usize, &str)> = found_in
            .iter()
            .map(|h| (h.offset, h.label.as_str()))
            .collect();
        // The first row ends before its CR; the other two end the text.
        assert_eq!(found_in, vec![(2, "a"), (6, "c"), (6, "b")]);
        assert_eq!(
            found(json!([at(3, 3, "h")]), "", Encoding::Utf8)[0].offset,
            0
        );
    }

    #[test]
    fn hints_are_in_the_order_they_are_drawn() {
        let mut answer = json!([
            at(0, 4, "d"),
            at(0, 2, "name:"),
            at(0, 2, ": T"),
            at(0, 2, "b")
        ]);
        answer[2]["kind"] = json!(1);
        let found = found(answer, "abcdef", Encoding::Utf8);
        let labels: Vec<&str> = found.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(labels, vec![": T", "name:", "b", "d"]);
    }

    #[test]
    fn a_server_may_not_provide_them() {
        let caps = |v: Value| -> ServerCapabilities {
            serde_json::from_value(json!({ "inlayHintProvider": v })).unwrap()
        };
        assert!(!provided(&ServerCapabilities::default()));
        assert!(!provided(&caps(json!(false))));
        assert!(provided(&caps(json!(true))));
        assert!(provided(&caps(json!({"resolveProvider": true}))));
        assert!(provided(&caps(json!({}))));
    }

    #[test]
    fn a_request_covers_the_whole_text() {
        let end = |text: &str, encoding| whole(&LineIndex::new(text), encoding).end;
        assert_eq!(end("", Encoding::Utf8), Position::new(0, 0));
        assert_eq!(end("a\n", Encoding::Utf8), Position::new(1, 0));
        assert_eq!(end("a\né😀", Encoding::Utf16), Position::new(1, 3));
        assert_eq!(end("a\né😀", Encoding::Utf8), Position::new(1, 6));
    }
}
