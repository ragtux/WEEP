//! Text edits as WEEP applies them: a `TextEdit`'s positions become a char
//! range in the document, sorted and non-overlapping, so an open document
//! takes them through its cursor in one undo step and a closed file is
//! rewritten on disk.

use crate::position::{column_from_lsp, column_to_lsp, Encoding};
use lsp_types::{
    DocumentChangeOperation, DocumentChanges, OneOf, ResourceOp, TextEdit, Url, WorkspaceEdit,
};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// One replacement in char offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub range: Range<usize>,
    pub text: String,
}

/// The lines of a text as char offsets, for position lookups (built once,
/// then every token or diagnostic of a response resolves in O(1)). Every
/// position sent to a server or received from one is converted here, in
/// the text the server has (an open document's as it was sent, a closed
/// file's as it is on disk).
///
/// Rows are the server's, as rust-analyzer counts them: only an LF ends
/// one, with the one CR right before it. Any other CR, and a form feed, VT,
/// NEL, LS or PS, is a char of its row. A rope breaks its lines at those
/// too, so a server's row is never one of its rows.
pub struct LineIndex<'a> {
    lines: Vec<&'a str>,
    starts: Vec<usize>,
    len: usize,
}

impl<'a> LineIndex<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut lines: Vec<&str> = text.split('\n').collect();
        let mut starts = Vec::with_capacity(lines.len());
        let mut at = 0;
        for line in &lines {
            starts.push(at);
            at += line.chars().count() + 1;
        }
        // The last row ends with the text, whatever its last char.
        let ended = lines.len() - 1;
        for line in &mut lines[..ended] {
            *line = line.strip_suffix('\r').unwrap_or(line);
        }
        LineIndex {
            lines,
            starts,
            len: text.chars().count(),
        }
    }

    /// The char offset of a position (clamped to the text).
    pub fn offset(&self, position: lsp_types::Position, encoding: Encoding) -> usize {
        let row = position.line as usize;
        if row >= self.lines.len() {
            return self.len;
        }
        self.starts[row] + column_from_lsp(self.lines[row], position.character, encoding)
    }

    /// The position of a char offset (clamped to the text; one between a CR
    /// and its LF goes before the CR).
    pub fn position(&self, offset: usize, encoding: Encoding) -> lsp_types::Position {
        let row = self.row_at(offset.min(self.len));
        let column = offset - self.starts[row].min(offset);
        let character = column_to_lsp(self.lines[row], column, encoding);
        lsp_types::Position::new(row as u32, character)
    }

    /// The row a char offset is in.
    fn row_at(&self, offset: usize) -> usize {
        self.starts.partition_point(|start| *start <= offset) - 1
    }

    /// A row's chars, without its break; `None` past the last row.
    pub fn row(&self, row: usize) -> Option<Range<usize>> {
        let start = *self.starts.get(row)?;
        Some(start..start + self.lines[row].chars().count())
    }

    /// A range as char offsets.
    pub fn range(&self, range: lsp_types::Range, encoding: Encoding) -> Range<usize> {
        let start = self.offset(range.start, encoding);
        let end = self.offset(range.end, encoding).max(start);
        start..end
    }

    /// The row's text (without its break), for column conversions.
    pub fn line(&self, row: usize) -> Option<&'a str> {
        self.lines.get(row).copied()
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
}

/// The char offset of an LSP position in `text`.
pub fn offset_of(text: &str, position: lsp_types::Position, encoding: Encoding) -> usize {
    LineIndex::new(text).offset(position, encoding)
}

/// The LSP position of a char offset in `text`.
pub fn position_of(text: &str, offset: usize, encoding: Encoding) -> lsp_types::Position {
    LineIndex::new(text).position(offset, encoding)
}

/// `edits` as char-range changes in `text`, sorted by start; edits that
/// overlap an earlier one are dropped (the protocol forbids them).
pub fn changes(text: &str, edits: &[TextEdit], encoding: Encoding) -> Vec<TextChange> {
    let lines = LineIndex::new(text);
    let mut out: Vec<TextChange> = edits
        .iter()
        .map(|e| {
            let start = lines.offset(e.range.start, encoding);
            let end = lines.offset(e.range.end, encoding).max(start);
            TextChange {
                range: start..end,
                text: e.new_text.clone(),
            }
        })
        .collect();
    out.sort_by_key(|c| (c.range.start, c.range.end));
    let mut kept: Vec<TextChange> = Vec::with_capacity(out.len());
    for c in out {
        if kept.last().is_some_and(|k| c.range.start < k.range.end) {
            continue;
        }
        kept.push(c);
    }
    kept
}

/// `text` with the (sorted, non-overlapping) `changes` applied.
pub fn apply(text: &str, changes: &[TextChange]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for c in changes {
        let start = c.range.start.min(chars.len());
        let end = c.range.end.min(chars.len()).max(start);
        if start < at {
            continue;
        }
        out.extend(chars[at..start].iter());
        out.push_str(&c.text);
        at = end;
    }
    out.extend(chars[at..].iter());
    out
}

/// A file that is not open, with its edits made but not written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewrite {
    path: PathBuf,
    old: String,
    new: String,
}

impl Rewrite {
    /// Reads `path` and makes `edits`. Says why when it cannot be read (one
    /// that is not there, as for a late answer about a path that moved, is
    /// not created) or opened for writing.
    pub fn new(path: &Path, edits: &[TextEdit], encoding: Encoding) -> Result<Rewrite, String> {
        let old = std::fs::read_to_string(path)
            .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| cannot_write(path, &e))?;
        let new = apply(&old, &changes(&old, edits, encoding));
        Ok(Rewrite {
            path: path.to_path_buf(),
            old,
            new,
        })
    }
}

fn cannot_write(path: &Path, e: &io::Error) -> String {
    format!("Cannot write {}: {e}", path.display())
}

/// Over a file that is still there.
fn overwrite(path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).truncate(true).open(path)?;
    file.write_all(text.as_bytes())
}

/// Writes all of `files`. When one fails, those written get their old text
/// back; says what failed, and which did not get it.
pub fn rewrite_files(files: &[Rewrite]) -> Result<(), String> {
    for (ix, file) in files.iter().enumerate() {
        let Err(e) = overwrite(&file.path, &file.new) else {
            continue;
        };
        let mut reason = cannot_write(&file.path, &e);
        // This one too: it may be written in part.
        for file in &files[..=ix] {
            let left = |text: Vec<u8>| text != file.old.as_bytes();
            if overwrite(&file.path, &file.old).is_err()
                && std::fs::read(&file.path).is_ok_and(left)
            {
                reason.push_str(&format!("; {} was left changed", file.path.display()));
            }
        }
        return Err(reason);
    }
    Ok(())
}

/// Whether a workspace edit also creates, renames or deletes files. A
/// `create` that keeps an existing file (`ignoreIfExists`, not
/// `overwrite`) of a file that is on the disk does nothing and does not
/// count: a TypeScript server puts one before the text edits of every
/// refactoring, for the file it edits.
pub fn has_file_operations(edit: &WorkspaceEdit) -> bool {
    file_operations(edit, &|uri| crate::path(uri).is_some_and(|p| p.exists()))
}

fn file_operations(edit: &WorkspaceEdit, exists: &dyn Fn(&Url) -> bool) -> bool {
    let idle = |op: &ResourceOp| match op {
        ResourceOp::Create(create) => {
            let options = create.options.as_ref();
            let keeps = options
                .is_some_and(|o| o.ignore_if_exists == Some(true) && o.overwrite != Some(true));
            keeps && exists(&create.uri)
        }
        _ => false,
    };
    match &edit.document_changes {
        Some(DocumentChanges::Operations(ops)) => ops
            .iter()
            .any(|op| matches!(op, DocumentChangeOperation::Op(op) if !idle(op))),
        _ => false,
    }
}

/// A file's edits out of a workspace edit.
#[derive(Clone, Debug, PartialEq)]
pub struct FileEdits {
    pub uri: Url,
    /// The version of the document they are for, when the server names
    /// one: the oldest, should it name several.
    pub version: Option<i32>,
    pub edits: Vec<TextEdit>,
}

/// Every file a workspace edit touches with its text edits, in the order
/// the server gave them. Resource operations (create, rename, delete) are
/// left out: WEEP applies text only.
pub fn workspace_edit_files(edit: &WorkspaceEdit) -> Vec<FileEdits> {
    let mut out: Vec<FileEdits> = Vec::new();
    let mut push = |uri: &Url, version: Option<i32>, edits: Vec<TextEdit>| {
        if let Some(existing) = out.iter_mut().find(|f| &f.uri == uri) {
            existing.version = match (existing.version, version) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            existing.edits.extend(edits);
        } else {
            out.push(FileEdits {
                uri: uri.clone(),
                version,
                edits,
            });
        }
    };
    if let Some(changes) = &edit.document_changes {
        let edits: Vec<&lsp_types::TextDocumentEdit> = match changes {
            DocumentChanges::Edits(edits) => edits.iter().collect(),
            DocumentChanges::Operations(ops) => ops
                .iter()
                .filter_map(|op| match op {
                    DocumentChangeOperation::Edit(e) => Some(e),
                    DocumentChangeOperation::Op(_) => None,
                })
                .collect(),
        };
        for doc in edits {
            let text_edits = doc
                .edits
                .iter()
                .map(|e| match e {
                    OneOf::Left(e) => e.clone(),
                    OneOf::Right(a) => a.text_edit.clone(),
                })
                .collect();
            let document = &doc.text_document;
            push(&document.uri, document.version, text_edits);
        }
    } else if let Some(changes) = &edit.changes {
        let mut uris: Vec<&Url> = changes.keys().collect();
        uris.sort_by_key(|u| u.as_str().to_string());
        for uri in uris {
            push(uri, None, changes[uri].clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{Position, Range as LspRange};

    fn edit(sl: u32, sc: u32, el: u32, ec: u32, text: &str) -> TextEdit {
        TextEdit {
            range: LspRange::new(Position::new(sl, sc), Position::new(el, ec)),
            new_text: text.into(),
        }
    }

    #[test]
    fn edits_become_char_ranges_and_apply_in_order() {
        let text = "fn main() {\n    let x = 1;\n}\n";
        let edits = vec![
            edit(1, 12, 1, 13, "2"),
            edit(0, 3, 0, 7, "start"),
            edit(2, 1, 2, 1, "\n"),
        ];
        let changes = changes(text, &edits, Encoding::Utf16);
        assert_eq!(changes[0].range, 3..7);
        assert_eq!(changes[1].range, 24..25);
        assert_eq!(changes[2].range, 28..28);
        assert_eq!(apply(text, &changes), "fn start() {\n    let x = 2;\n}\n\n");
    }

    #[test]
    fn positions_past_the_end_clamp() {
        let text = "ab\ncd";
        assert_eq!(offset_of(text, Position::new(9, 0), Encoding::Utf8), 5);
        assert_eq!(offset_of(text, Position::new(1, 9), Encoding::Utf8), 5);
        assert_eq!(offset_of(text, Position::new(0, 9), Encoding::Utf8), 2);
    }

    #[test]
    fn a_row_ends_before_its_break() {
        // What rust-analyzer 2026-06-01 answers for a `//` comment's end.
        for (text, row, end, column) in [
            ("// end\r", 0, 7, 7),
            ("// c\r\r\nx", 0, 5, 5),
            ("// c\r\r\r\nx", 0, 6, 6),
            ("// c\r\nx", 0, 4, 4),
            ("// c\nx", 0, 4, 4),
            ("\u{1F600}\r\r\nx", 0, 2, 3),
            ("a\n\u{1F600}\r", 1, 4, 3),
        ] {
            let offset = |character| {
                let position = Position::new(row, character);
                offset_of(text, position, Encoding::Utf16)
            };
            assert_eq!(offset(column), end, "{text:?}");
            // Past the end of the row, its end.
            assert_eq!(offset(99), end, "{text:?}");
            let index = LineIndex::new(text);
            assert_eq!(index.row(row as usize).map(|r| r.end), Some(end));
            assert_eq!(
                index.position(end, Encoding::Utf16),
                Position::new(row, column)
            );
        }
        // Between a CR and its LF: before the CR.
        for (text, offset, expected) in [("ab\r\nc", 3, 2), ("ab\r\r\nc", 4, 3)] {
            let position = position_of(text, offset, Encoding::Utf8);
            assert_eq!(position, Position::new(0, expected), "{text:?}");
        }
        // The whole first row replaced: only its break stays.
        let edits = [edit(0, 0, 0, 5, "x")];
        let text = "// c\r\r\nb\r\n";
        let changed = apply(text, &changes(text, &edits, Encoding::Utf8));
        assert_eq!(changed, "x\r\nb\r\n");
    }

    #[test]
    fn every_valid_position_comes_back() {
        let alphabet = [
            'a',
            '\n',
            '\r',
            '\u{c}',
            '\u{b}',
            '\u{85}',
            '\u{2028}',
            '\u{2029}',
            '\u{e9}',
            '\u{1F600}',
        ];
        for n in 0..10usize.pow(4) {
            let text: String = (0..4).map(|i| alphabet[n / 10usize.pow(i) % 10]).collect();
            let index = LineIndex::new(&text);
            assert_eq!(index.line_count(), text.matches('\n').count() + 1);
            let chars: Vec<char> = text.chars().collect();
            for offset in 0..=chars.len() {
                let in_crlf = offset > 0 && chars[offset - 1..].starts_with(&['\r', '\n']);
                let expected = offset - usize::from(in_crlf);
                for encoding in [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32] {
                    let position = index.position(offset, encoding);
                    let row = chars[..offset].iter().filter(|c| **c == '\n').count();
                    assert_eq!(position.line as usize, row, "{text:?} {offset}");
                    let back = index.offset(position, encoding);
                    assert_eq!(back, expected, "{text:?} {offset} {encoding:?}");
                }
            }
            // Past the end of the text.
            let end = index.position(chars.len(), Encoding::Utf16);
            assert_eq!(index.position(99, Encoding::Utf16), end);
        }
    }

    #[test]
    fn encodings_apply_to_columns() {
        let text = "é = 1";
        let e = edit(0, 4, 0, 5, "2");
        assert_eq!(
            changes(text, std::slice::from_ref(&e), Encoding::Utf8)[0].range,
            3..4
        );
        assert_eq!(changes(text, &[e], Encoding::Utf16)[0].range, 4..5);
    }

    #[test]
    fn overlapping_edits_are_dropped() {
        let text = "abcdef";
        let edits = vec![edit(0, 1, 0, 4, "X"), edit(0, 2, 0, 5, "Y")];
        let changes = changes(text, &edits, Encoding::Utf8);
        assert_eq!(changes.len(), 1);
        assert_eq!(apply(text, &changes), "aXef");
    }

    #[test]
    fn workspace_edit_flattens_both_shapes() {
        let uri = Url::parse("file:///tmp/a.rs").unwrap();
        let mut map = std::collections::HashMap::new();
        map.insert(uri.clone(), vec![edit(0, 0, 0, 1, "z")]);
        let by_changes = WorkspaceEdit {
            changes: Some(map),
            document_changes: None,
            change_annotations: None,
        };
        let files = workspace_edit_files(&by_changes);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].edits[0].new_text, "z");

        let by_docs = WorkspaceEdit {
            changes: None,
            document_changes: Some(DocumentChanges::Edits(vec![lsp_types::TextDocumentEdit {
                text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                    uri: uri.clone(),
                    version: None,
                },
                edits: vec![OneOf::Left(edit(0, 0, 0, 1, "q"))],
            }])),
            change_annotations: None,
        };
        let files = workspace_edit_files(&by_docs);
        assert_eq!(files[0].uri, uri);
        assert_eq!(files[0].edits[0].new_text, "q");
    }

    #[test]
    fn a_files_edits_keep_the_version_they_are_for() {
        let versions = |versions: &[Option<i32>]| {
            let edits: Vec<_> = versions
                .iter()
                .map(|v| {
                    serde_json::json!({
                        "textDocument": {"uri": "file:///tmp/a.rs", "version": v},
                        "edits": [],
                    })
                })
                .collect();
            let edit = serde_json::json!({ "documentChanges": edits });
            let edit: WorkspaceEdit = serde_json::from_value(edit).unwrap();
            assert!(!has_file_operations(&edit));
            let files = workspace_edit_files(&edit);
            assert_eq!(files.len(), 1);
            files[0].version
        };
        assert_eq!(versions(&[None]), None);
        assert_eq!(versions(&[Some(3)]), Some(3));
        assert_eq!(versions(&[None, Some(3), None]), Some(3));
        assert_eq!(versions(&[Some(4), Some(3), Some(5)]), Some(3));
    }

    #[test]
    fn file_operations_are_noticed() {
        let uri = "file:///tmp/a.rs";
        for op in [
            serde_json::json!({"kind": "create", "uri": uri}),
            serde_json::json!({"kind": "rename", "oldUri": uri, "newUri": uri}),
            serde_json::json!({"kind": "delete", "uri": uri}),
        ] {
            let edit = serde_json::json!({"documentChanges": [
                {"textDocument": {"uri": uri, "version": 1}, "edits": []},
                op,
            ]});
            assert!(has_file_operations(&serde_json::from_value(edit).unwrap()));
        }
        let edit = serde_json::json!({"changes": {uri: []}});
        assert!(!has_file_operations(&serde_json::from_value(edit).unwrap()));
    }

    #[test]
    fn a_create_that_keeps_an_existing_file_is_no_file_operation() {
        // What vtsls sends for "Inline variable": a create of the file it
        // then edits.
        use serde_json::{json, Value};
        let edit = |options: Value| -> WorkspaceEdit {
            serde_json::from_value(json!({"documentChanges": [
                {"kind": "create", "uri": "file:///w/app.js", "options": options},
                {"textDocument": {"uri": "file:///w/app.js", "version": null},
                 "edits": [{"range": {"start": {"line": 3, "character": 0},
                                      "end": {"line": 4, "character": 0}}, "newText": ""}]}
            ]}))
            .unwrap()
        };
        let there = |_: &Url| true;
        let missing = |_: &Url| false;
        let keep = edit(json!({"ignoreIfExists": true}));
        assert!(!file_operations(&keep, &there));
        // Its text edits are the file's all the same.
        assert_eq!(workspace_edit_files(&keep)[0].edits.len(), 1);
        // The file is not there: it would be created.
        assert!(file_operations(&keep, &missing));
        // Anything that may replace the file counts.
        assert!(file_operations(
            &edit(json!({"overwrite": true, "ignoreIfExists": true})),
            &there
        ));
        assert!(file_operations(&edit(json!({})), &there));
        assert!(file_operations(&edit(Value::Null), &there));
    }

    #[test]
    fn files_are_rewritten_together_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = ["a", "b", "c"].iter().map(|n| dir.path().join(n)).collect();
        let edits = [edit(0, 0, 0, 3, "two")];
        let rewrites = || -> Result<Vec<Rewrite>, String> {
            let new = |p: &PathBuf| Rewrite::new(p, &edits, Encoding::Utf8);
            paths.iter().map(new).collect()
        };
        let texts = || -> Vec<String> {
            let read = |p: &PathBuf| std::fs::read_to_string(p).unwrap_or("gone".into());
            paths.iter().map(read).collect()
        };
        for path in &paths[..2] {
            std::fs::write(path, "one\r\n").unwrap();
        }
        // One cannot be read: there is nothing to write.
        let reason = rewrites().unwrap_err();
        assert!(reason.starts_with("Cannot read"), "{reason}");
        std::fs::write(&paths[2], b"\xff").unwrap();
        assert!(rewrites().unwrap_err().starts_with("Cannot read"));
        std::fs::write(&paths[2], "one\r\n").unwrap();

        // Made, but not written yet; then the last one goes.
        let files = rewrites().unwrap();
        assert_eq!(texts(), ["one\r\n"; 3]);
        std::fs::remove_file(&paths[2]).unwrap();
        let reason = rewrite_files(&files).unwrap_err();
        assert!(reason.starts_with("Cannot write"), "{reason}");
        assert!(!reason.contains("left changed"), "{reason}");
        assert_eq!(texts(), ["one\r\n", "one\r\n", "gone"]);

        std::fs::write(&paths[2], "one\r\n").unwrap();
        assert_eq!(rewrite_files(&files), Ok(()));
        assert_eq!(texts(), ["two\r\n"; 3]);

        // A read-only file is refused before any is written (root writes
        // it all the same).
        let mut permissions = std::fs::metadata(&paths[1]).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&paths[1], permissions.clone()).unwrap();
        if OpenOptions::new().write(true).open(&paths[1]).is_err() {
            assert!(rewrites().unwrap_err().starts_with("Cannot write"));
            assert_eq!(texts(), ["two\r\n"; 3]);
        }
    }
}
