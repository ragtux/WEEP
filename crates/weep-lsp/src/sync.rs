//! What `textDocument/didChange` says: the change from the text a server
//! has to the one it is to have.
//!
//! It is found by comparing the two texts, not from the buffer's edits:
//! their log holds no text and forgets, and positions would have to be
//! found in each text between two edits. What the texts have in common at
//! both ends stays, and the rest is one replacement, which is right
//! whatever happened in between. It costs a pass over the texts. Edits far
//! apart (several carets, a rename) send what is between them as well.

use crate::edits::LineIndex;
use crate::position::Encoding;
use lsp_types::{
    Range, ServerCapabilities, TextDocumentContentChangeEvent, TextDocumentSyncCapability,
    TextDocumentSyncKind,
};

/// Whether a server takes changes as ranges; not before it is ready, when
/// neither this nor its encoding is known (`capabilities` is `None`). Any
/// other server is sent the whole text.
pub fn incremental(capabilities: Option<&ServerCapabilities>) -> bool {
    let sync = capabilities.and_then(|c| c.text_document_sync.as_ref());
    let kind = match sync {
        Some(TextDocumentSyncCapability::Kind(kind)) => Some(*kind),
        Some(TextDocumentSyncCapability::Options(options)) => options.change,
        None => None,
    };
    kind == Some(TextDocumentSyncKind::INCREMENTAL)
}

/// The one change that makes a server's text `old` into `new`, also when
/// they are the same: a range of `old` for an `incremental` server when
/// there is a sound one, else the whole text.
pub fn content_change(
    old: &str,
    new: &str,
    incremental: bool,
    encoding: Encoding,
) -> TextDocumentContentChangeEvent {
    let replacement = incremental.then(|| replacement(old, new, encoding));
    let (range, text) = match replacement.flatten() {
        Some((range, text)) => (Some(range), text),
        None => (None, new),
    };
    TextDocumentContentChangeEvent {
        range,
        range_length: None,
        text: text.to_string(),
    }
}

/// The range of `old` to replace and the part of `new` to put there. None
/// when a lone CR comes before the range's end: it ends a row for the
/// protocol but not for rust-analyzer (see [`LineIndex`]), so the server
/// may count other rows.
///
/// Neither end is inside a char, nor between a CR and its LF: no position
/// points there in `old`, and in `new` a server that only looks for rows
/// in the inserted text would take the pair for two breaks.
fn replacement<'a>(old: &str, new: &'a str, encoding: Encoding) -> Option<(Range, &'a str)> {
    let common = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b);
    let mut start = common.count();
    while !old.is_char_boundary(start) || splits_crlf(old, start) || splits_crlf(new, start) {
        start -= 1;
    }
    // Only what is after `start`, so that the two do not overlap.
    let ends = old[start..].bytes().rev().zip(new[start..].bytes().rev());
    let mut kept = ends.take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - kept)
        || splits_crlf(old, old.len() - kept)
        || splits_crlf(new, new.len() - kept)
    {
        kept -= 1;
    }
    let (end, new_end) = (old.len() - kept, new.len() - kept);

    let mut after_crs = old[..end].split('\r').skip(1);
    if after_crs.any(|after| !after.starts_with('\n')) {
        return None;
    }
    // Only the rows of the range need an index.
    let above = old[..start].bytes().filter(|b| *b == b'\n').count();
    let row = old[..start].rfind('\n').map_or(0, |lf| lf + 1);
    let index = LineIndex::new(&old[row..end]);
    let position = |at: usize| {
        let mut position = index.position(old[row..at].chars().count(), encoding);
        position.line += above as u32;
        position
    };
    let range = Range::new(position(start), position(end));
    Some((range, &new[start..new_end]))
}

/// Whether the byte offset `at` is between a CR and its LF.
fn splits_crlf(text: &str, at: usize) -> bool {
    let bytes = text.as_bytes();
    at > 0 && bytes[at - 1] == b'\r' && bytes.get(at) == Some(&b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{Position, TextDocumentSyncOptions};

    const ENCODINGS: [Encoding; 3] = [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32];

    /// Where the test server's rows end. It shares no code with the diff
    /// or with the positions.
    #[derive(Clone, Copy, Debug)]
    enum Rows {
        /// At LF, CRLF and CR.
        Protocol,
        /// At LF alone: a CR is a char of its row.
        LfOnly,
    }

    /// The byte offset of a position. It must be there: nothing is clamped
    /// or rounded.
    fn byte_at(text: &str, position: Position, rows: Rows, encoding: Encoding) -> usize {
        let (mut row, mut column) = (0, 0);
        let mut chars = text.char_indices().peekable();
        loop {
            let next = chars.next();
            if (row, column) == (position.line, position.character) {
                return next.map_or(text.len(), |(at, _)| at);
            }
            let (_, c) = next.unwrap_or_else(|| panic!("{position:?} is not in {text:?}"));
            let ends = match rows {
                Rows::Protocol => {
                    if c == '\r' {
                        chars.next_if(|(_, c)| *c == '\n');
                    }
                    c == '\n' || c == '\r'
                }
                Rows::LfOnly => c == '\n',
            };
            if ends {
                (row, column) = (row + 1, 0);
            } else {
                column += match encoding {
                    Encoding::Utf8 => c.len_utf8() as u32,
                    Encoding::Utf16 => c.len_utf16() as u32,
                    Encoding::Utf32 => 1,
                };
            }
        }
    }

    /// What the test server makes of `old`. No end of the change may be
    /// inside a CRLF, before or after it.
    fn apply(
        old: &str,
        change: &TextDocumentContentChangeEvent,
        rows: Rows,
        encoding: Encoding,
    ) -> String {
        let Some(range) = change.range else {
            return change.text.clone();
        };
        let start = byte_at(old, range.start, rows, encoding);
        let end = byte_at(old, range.end, rows, encoding);
        let (before, after) = (&old[..start], &old[end..]);
        let whole = |a: &str, b: &str| !(a.ends_with('\r') && b.starts_with('\n'));
        assert!(whole(before, &old[start..]), "{old:?} {change:?}");
        assert!(whole(&old[..end], after), "{old:?} {change:?}");
        let inserted = format!("{}{after}", change.text);
        assert!(whole(before, &inserted), "{old:?} {change:?}");
        let inserted = format!("{before}{}", change.text);
        assert!(whole(&inserted, after), "{old:?} {change:?}");
        inserted + after
    }

    /// Every text of up to `len` of the `alphabet`'s chars.
    fn texts(alphabet: &str, len: usize) -> Vec<String> {
        let mut all = vec![String::new()];
        let mut from = 0;
        for _ in 0..len {
            let to = all.len();
            for ix in from..to {
                for c in alphabet.chars() {
                    let text = format!("{}{c}", all[ix]);
                    all.push(text);
                }
            }
            from = to;
        }
        all
    }

    /// From each text to each text; how many changes had a range.
    fn check_all(texts: &[String]) -> usize {
        let mut ranges = 0;
        for old in texts {
            for new in texts {
                for encoding in ENCODINGS {
                    let change = content_change(old, new, true, encoding);
                    ranges += change.range.is_some() as usize;
                    for rows in [Rows::Protocol, Rows::LfOnly] {
                        let made = apply(old, &change, rows, encoding);
                        assert_eq!(made, *new, "{old:?} {change:?} {rows:?} {encoding:?}");
                    }
                }
            }
        }
        ranges
    }

    #[test]
    fn a_server_gets_the_new_text_whatever_the_change() {
        let all = texts("a\r\n\u{e9}\u{1F600}", 4);
        assert_eq!(all.len(), 781);
        let ranges = check_all(&all);
        // Any text without a CR, at least, is changed by a range.
        let without = all.iter().filter(|text| !text.contains('\r')).count();
        assert!(ranges > without * all.len() * ENCODINGS.len());
    }

    #[test]
    fn chars_that_share_bytes_stay_whole() {
        // C3 A9, C3 A8 and C4 A9; F0 9F 98 80, F0 9F 98 81 and F0 9F 99 80.
        let all = texts("\u{e9}\u{e8}\u{129}\u{1F600}\u{1F601}\u{1F640}", 3);
        let ranges = check_all(&all);
        assert_eq!(ranges, all.len() * all.len() * ENCODINGS.len());
    }

    type Change = Option<((u32, u32), (u32, u32), String)>;

    /// The range from `old` to `new` in UTF-16, and its text.
    fn change(old: &str, new: &str) -> Change {
        let change = content_change(old, new, true, Encoding::Utf16);
        let at = |p: Position| (p.line, p.character);
        let range = change.range?;
        Some((at(range.start), at(range.end), change.text))
    }

    fn replaced(start: (u32, u32), end: (u32, u32), text: &str) -> Change {
        Some((start, end, text.to_string()))
    }

    #[test]
    fn only_what_changed_is_sent() {
        for (old, new, expected) in [
            ("one\ntwo\n", "one\ntwos\n", replaced((1, 3), (1, 3), "s")),
            ("one\ntwo\n", "one\n", replaced((1, 0), (2, 0), "")),
            ("one", "one\ntwo", replaced((0, 3), (0, 3), "\ntwo")),
            ("", "one", replaced((0, 0), (0, 0), "one")),
            ("one\n", "", replaced((0, 0), (1, 0), "")),
            // Nothing (an undo, say) is an empty change.
            ("one\n", "one\n", replaced((1, 0), (1, 0), "")),
            // Both ends could keep the same chars.
            ("a\naa", "a\naaa", replaced((1, 2), (1, 2), "a")),
            ("a\naaa", "a\naa", replaced((1, 2), (1, 3), "")),
            ("\u{1F600}a", "\u{1F600}b", replaced((0, 2), (0, 3), "b")),
            // Two edits, with what is between them.
            (
                "a\nb\nc\nd",
                "a\nB\nc\nD",
                replaced((1, 0), (3, 1), "B\nc\nD"),
            ),
        ] {
            assert_eq!(change(old, new), expected, "{old:?} {new:?}");
        }
        let line = "let x = \"\u{e9}\u{1F600}\";\n";
        let long = line.repeat(10_000);
        let at = 5_000 * line.len() + line.find(';').unwrap();
        let typed = format!("{}!{}", &long[..at], &long[at..]);
        for (encoding, column) in ENCODINGS.into_iter().zip([16, 13, 12]) {
            let change = content_change(&long, &typed, true, encoding);
            let position = Position::new(5_000, column);
            assert_eq!(change.range, Some(Range::new(position, position)));
            assert_eq!(change.text, "!");
        }
    }

    #[test]
    fn a_crlf_pair_is_replaced_whole() {
        for (old, new, expected) in [
            // Split, and each char taken out.
            ("a\r\nb", "a\rx\nb", replaced((0, 1), (1, 0), "\rx\n")),
            ("a\r\nb", "a\nb", replaced((0, 1), (1, 0), "\n")),
            ("a\r\nb", "a\rb", replaced((0, 1), (1, 0), "\r")),
            // Joined by a CR; by an LF, the CR was a lone one.
            ("a\nb", "a\r\nb", replaced((0, 1), (1, 0), "\r\n")),
            ("a\rb", "a\r\nb", None),
            ("a\rx\nb", "a\r\nb", None),
            // Beside one.
            ("a\r\nb", "ax\r\nb", replaced((0, 1), (0, 1), "x")),
            ("a\r\nb", "a\r\nxb", replaced((1, 0), (1, 0), "x")),
            ("a\r\n\r\nb", "a\r\nb", replaced((1, 0), (2, 0), "")),
        ] {
            assert_eq!(change(old, new), expected, "{old:?} {new:?}");
        }
    }

    #[test]
    fn a_lone_cr_before_the_end_of_the_change_sends_the_text() {
        for (old, new) in [
            ("a\rb\nc", "a\rb\ncd"),
            ("a\r", "a\rb"),
            ("a\rb", "ab"),
            ("a\r\r\nb", "a\r\r\nbc"),
        ] {
            for encoding in ENCODINGS {
                let change = content_change(old, new, true, encoding);
                assert_eq!((change.range, change.text.as_str()), (None, new));
            }
        }
        // Not one after it, nor in the new text.
        assert!(change("a\nb\r", "ax\nb\r").is_some());
        assert!(change("a\nb", "a\n\rb").is_some());
    }

    #[test]
    fn only_an_incremental_server_gets_ranges() {
        let of = |sync| {
            incremental(Some(&ServerCapabilities {
                text_document_sync: sync,
                ..Default::default()
            }))
        };
        let read = |json: &str| of(serde_json::from_str(json).unwrap());
        assert!(read("2"));
        assert!(read(r#"{"openClose": true, "change": 2, "save": {}}"#));
        for json in ["0", "1", r#"{"change": 0}"#, r#"{"change": 1}"#, "{}"] {
            assert!(!read(json), "{json}");
        }
        assert!(!of(Some(TextDocumentSyncOptions::default().into())));
        assert!(!of(None));
        // Before `initialize` is answered.
        assert!(!incremental(None));

        for encoding in ENCODINGS {
            let change = content_change("one", "ones", false, encoding);
            assert_eq!((change.range, change.text.as_str()), (None, "ones"));
        }
    }
}
