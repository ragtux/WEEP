//! Bookmarks (M12, the common tools): a file and a line with an optional
//! description, every IDE's anonymous line bookmark. Fleet 1.48 has no
//! bookmarks (no action id, settings key, theme key or icon in its
//! inventory), so the ids are WEEP's own (`docs/weep-ids.md`). The
//! behaviour is what RustRover and WebStorm both do in the live pass
//! (`jetbrains-probe/platform/reports/01-common-tools-live.md`, section 2):
//! a toggle at the caret's line and from the gutter's right-click menu, a
//! gutter mark right of the line number beside a breakpoint, a tool listing
//! them by file as `line: text` or `line: description`, next and previous
//! in line order within the file, wrapping.
//!
//! One store for the whole app, keyed by absolute path, as the breakpoints'
//! (`breakpoints.rs`): a file keeps its bookmarks while closed and every
//! view of a document paints the same ones. They follow their file's
//! edits by the breakpoints' rule ([`Tracked`], called from
//! `Document::edit`, through `breakpoints::moved_through`): lines inserted
//! or deleted above move one and a move-line carries it with its text. A
//! bookmark whose line is deleted is kept as **invalid**, as both IDEs keep
//! it: no gutter mark, its old text greyed in the tool, until undo puts it
//! back on its line as a bookmark again (by its [`Bookmark::id`]) or the
//! user deletes it. A rename through WEEP moves them
//! ([`BookmarkStore::rename_path`]); a delete through WEEP drops them
//! ([`BookmarkStore::remove_under`]). A workspace keeps its bookmarks per
//! user, outside the project, in `layout.json` under `bookmarks`
//! ([`persist`]), as the IDEs keep theirs in their own workspace file.
//! Lines are 0-based.

use crate::breakpoints::{move_files, moved_through, Before, OnLine, Removed};
use crate::layout::Layout;
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use weep_text::Buffer;

/// A bookmark's glyph in the tui skin, in the gutter and the tool (JetBrains
/// Mono has it; `icon.background.yellow`).
pub const GLYPH: &str = "■";

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    /// Unique while WEEP runs (not saved): an undo finds the invalid one
    /// it brings back by it.
    pub id: u64,
    pub line: usize,
    /// The user's words for it; `None` shows the line's code (the IDEs'
    /// default).
    pub description: Option<String>,
}

impl Bookmark {
    pub fn at(line: usize) -> Bookmark {
        Bookmark {
            id: next_id(),
            line,
            description: None,
        }
    }
}

impl OnLine for Bookmark {
    fn line(&self) -> usize {
        self.line
    }

    fn set_line(&mut self, line: usize) {
        self.line = line;
    }
}

/// A bookmark whose line an edit deleted: where it was and the line's text
/// then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalid {
    pub id: u64,
    pub line: usize,
    pub text: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BookmarksEvent {
    /// A file's bookmarks changed (added, removed, renamed, moved).
    Changed(PathBuf),
}

#[derive(Default)]
pub struct BookmarkStore {
    files: BTreeMap<PathBuf, Vec<Bookmark>>,
    invalid: BTreeMap<PathBuf, Vec<Invalid>>,
}

impl EventEmitter<BookmarksEvent> for BookmarkStore {}

struct GlobalBookmarks(Entity<BookmarkStore>);

impl Global for GlobalBookmarks {}

impl BookmarkStore {
    pub fn init(cx: &mut App) {
        let store = cx.new(|_| BookmarkStore::default());
        cx.set_global(GlobalBookmarks(store));
    }

    /// The store, when the app made one (a document outside the app has none).
    pub fn try_global(cx: &App) -> Option<Entity<BookmarkStore>> {
        cx.try_global::<GlobalBookmarks>().map(|g| g.0.clone())
    }

    /// One file's bookmarks, sorted by line.
    pub fn in_file(&self, path: &Path) -> &[Bookmark] {
        self.files.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    /// One file's invalid bookmarks, in the order their lines went.
    pub fn invalid_in(&self, path: &Path) -> &[Invalid] {
        self.invalid.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn at(&self, path: &Path, line: usize) -> Option<&Bookmark> {
        self.in_file(path).iter().find(|b| b.line == line)
    }

    /// Every file under `root` with bookmarks, valid or invalid, in path
    /// order.
    pub fn listed(&self, root: &Path) -> Vec<FileBookmarks> {
        let mut paths: Vec<&PathBuf> = self
            .files
            .iter()
            .filter(|(_, l)| !l.is_empty())
            .map(|(p, _)| p)
            .chain(
                self.invalid
                    .iter()
                    .filter(|(_, l)| !l.is_empty())
                    .map(|(p, _)| p),
            )
            .filter(|p| p.starts_with(root))
            .collect();
        paths.sort();
        paths.dedup();
        paths
            .into_iter()
            .map(|p| FileBookmarks {
                path: p.clone(),
                valid: self.in_file(p).to_vec(),
                invalid: self.invalid_in(p).to_vec(),
            })
            .collect()
    }

    /// Any bookmark, valid or invalid, under `root`.
    pub fn any_under(&self, root: &Path) -> bool {
        !self.listed(root).is_empty()
    }

    fn changed(&self, path: &Path, cx: &mut Context<Self>) {
        cx.emit(BookmarksEvent::Changed(path.to_path_buf()));
        cx.notify();
    }

    /// `weep/toggle-bookmark` on `lines` (every caret's): adds one on each
    /// line without one, removes each one there.
    pub fn toggle(&mut self, path: &Path, lines: &[usize], cx: &mut Context<Self>) {
        if lines.is_empty() {
            return;
        }
        let list = self.files.entry(path.to_path_buf()).or_default();
        for &line in lines {
            toggle_line(list, line);
        }
        self.changed(path, cx);
    }

    /// The tool's Delete: the bookmark with this id, valid or invalid.
    pub fn remove(&mut self, path: &Path, id: u64, cx: &mut Context<Self>) {
        let mut gone = false;
        if let Some(list) = self.files.get_mut(path) {
            let before = list.len();
            list.retain(|b| b.id != id);
            gone |= list.len() != before;
        }
        if let Some(list) = self.invalid.get_mut(path) {
            let before = list.len();
            list.retain(|b| b.id != id);
            gone |= list.len() != before;
        }
        if gone {
            self.changed(path, cx);
        }
    }

    /// The tool's rename: the description as typed (blank clears it).
    pub fn set_description(&mut self, path: &Path, id: u64, text: &str, cx: &mut Context<Self>) {
        let description = description_field(text);
        let slot = match self
            .files
            .get_mut(path)
            .and_then(|l| l.iter_mut().find(|b| b.id == id))
        {
            Some(b) => Some(&mut b.description),
            None => self
                .invalid
                .get_mut(path)
                .and_then(|l| l.iter_mut().find(|b| b.id == id))
                .map(|b| &mut b.description),
        };
        if let Some(slot) = slot {
            if *slot != description {
                *slot = description;
                self.changed(path, cx);
            }
        }
    }

    /// The description of the bookmark with this id, valid or invalid.
    pub fn description(&self, path: &Path, id: u64) -> Option<Option<String>> {
        self.in_file(path)
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.description.clone())
            .or_else(|| {
                self.invalid_in(path)
                    .iter()
                    .find(|b| b.id == id)
                    .map(|b| b.description.clone())
            })
    }

    /// Replaces a file's whole list (edits moved its lines, or a workspace's
    /// saved bookmarks were loaded).
    pub fn set_file(&mut self, path: &Path, list: Vec<Bookmark>, cx: &mut Context<Self>) {
        let list = normalized(list);
        if self.in_file(path) != list.as_slice() {
            self.files.insert(path.to_path_buf(), list);
            self.changed(path, cx);
        }
    }

    /// An edit's outcome ([`Tracked`]): the moved list, the bookmarks whose
    /// lines went, and the invalid ones the moved list holds again.
    fn after_edit(
        &mut self,
        path: &Path,
        moved: Vec<Bookmark>,
        gone: Vec<Invalid>,
        cx: &mut Context<Self>,
    ) {
        let invalid = self.invalid.entry(path.to_path_buf()).or_default();
        let before = invalid.clone();
        invalid.retain(|i| !moved.iter().any(|b| b.id == i.id));
        invalid.extend(gone);
        let invalid_changed = *invalid != before;
        let list = normalized(moved);
        let changed = self.in_file(path) != list.as_slice();
        if changed {
            self.files.insert(path.to_path_buf(), list);
        }
        if changed || invalid_changed {
            self.changed(path, cx);
        }
    }

    /// The file or folder moved through WEEP: its bookmarks, and those of
    /// every file in the folder, go with it.
    pub fn rename_path(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        move_files(&mut self.invalid, from, to);
        for (old, new) in move_files(&mut self.files, from, to) {
            self.changed(&old, cx);
            self.changed(&new, cx);
        }
    }

    /// The file or folder was deleted through WEEP: its bookmarks go.
    pub fn remove_under(&mut self, path: &Path, cx: &mut Context<Self>) {
        let mut gone = drop_under(&mut self.files, path);
        gone.extend(drop_under(&mut self.invalid, path));
        gone.sort();
        gone.dedup();
        for p in gone {
            self.changed(&p, cx);
        }
    }

    fn load(&mut self, saved: Saved, cx: &mut Context<Self>) {
        for (path, list) in saved.valid {
            if self.in_file(&path).is_empty() && self.invalid_in(&path).is_empty() {
                self.set_file(&path, list, cx);
            }
        }
        for (path, list) in saved.invalid {
            if self.invalid_in(&path).is_empty() {
                self.invalid.insert(path.clone(), list);
                self.changed(&path, cx);
            }
        }
    }
}

/// A file's bookmarks for the tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileBookmarks {
    pub path: PathBuf,
    pub valid: Vec<Bookmark>,
    pub invalid: Vec<Invalid>,
}

// ---- plain logic -----------------------------------------------------------------

/// Adds a bookmark on `line` to a sorted list, or removes the one there;
/// true when it added.
pub fn toggle_line(list: &mut Vec<Bookmark>, line: usize) -> bool {
    match list.iter().position(|b| b.line == line) {
        Some(ix) => {
            list.remove(ix);
            false
        }
        None => {
            let ix = list.partition_point(|b| b.line < line);
            list.insert(ix, Bookmark::at(line));
            true
        }
    }
}

/// A list sorted by line with one bookmark per line: where two land on one
/// line (an edit joined their lines) the first keeps its place, taking the
/// other's description when it has none.
pub fn normalized(mut list: Vec<Bookmark>) -> Vec<Bookmark> {
    list.sort_by_key(|b| b.line);
    let mut out: Vec<Bookmark> = Vec::with_capacity(list.len());
    for b in list {
        match out.last_mut() {
            Some(last) if last.line == b.line => {
                if last.description.is_none() {
                    last.description = b.description;
                }
            }
            _ => out.push(b),
        }
    }
    out
}

/// A description field's text as a description: blank is none.
pub fn description_field(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// What a bookmark's row says, as both IDEs' tools: `line: description`, or
/// `line: text` (the line's code without its indent), the line 1-based.
pub fn row_text(line: usize, description: Option<&str>, line_text: Option<&str>) -> String {
    let words = match description {
        Some(d) => d,
        None => line_text.unwrap_or_default().trim(),
    };
    format!("{}: {words}", line + 1)
}

/// `weep/next-bookmark` (`back` false) and `weep/previous-bookmark` from
/// `line`: the next of the file's bookmarked `lines` (sorted) in line
/// order, wrapping within the file, as both IDEs go; `None` when there is
/// none to go to (no bookmarks, or only the one on the caret's line).
pub fn step(lines: &[usize], line: usize, back: bool) -> Option<usize> {
    let found = if back {
        lines
            .iter()
            .rev()
            .find(|&&l| l < line)
            .or_else(|| lines.last())
    } else {
        lines.iter().find(|&&l| l > line).or_else(|| lines.first())
    };
    found.copied().filter(|&l| l != line)
}

/// Drops the entries at and under `path` (by whole components); the files
/// that had any.
fn drop_under<T>(files: &mut BTreeMap<PathBuf, Vec<T>>, path: &Path) -> Vec<PathBuf> {
    let gone: Vec<PathBuf> = files
        .keys()
        .filter(|p| p.starts_with(path))
        .cloned()
        .collect();
    gone.into_iter()
        .filter(|p| files.remove(p).is_some_and(|l| !l.is_empty()))
        .collect()
}

/// The bookmarks of `before` (with their lines' texts before the edit) that
/// `moved` no longer holds: their lines went.
fn gone_lines(before: &[(Bookmark, String)], moved: &[Bookmark]) -> Vec<Invalid> {
    before
        .iter()
        .filter(|(b, _)| !moved.iter().any(|m| m.id == b.id))
        .map(|(b, text)| Invalid {
            id: b.id,
            line: b.line,
            text: text.clone(),
            description: b.description.clone(),
        })
        .collect()
}

// ---- following the edits ---------------------------------------------------------

/// A document's bookmarks taken before an edit (`Document::edit`), to be
/// moved through it afterwards, as `breakpoints::Tracked` does.
pub struct Tracked {
    store: Entity<BookmarkStore>,
    path: PathBuf,
    before: Before<Bookmark>,
    texts: Vec<(Bookmark, String)>,
}

impl Tracked {
    /// `None` for a file without any, live or deleted (or no path).
    pub fn before_edit(
        path: Option<&Path>,
        buffer: &Buffer,
        removed: &Removed<Bookmark>,
        cx: &App,
    ) -> Option<Tracked> {
        let path = path?;
        let store = BookmarkStore::try_global(cx)?;
        let list = store.read(cx).in_file(path).to_vec();
        if list.is_empty() && removed.is_empty() {
            return None;
        }
        let rows = buffer.line_count();
        let texts = list
            .iter()
            .map(|b| {
                let text = if b.line < rows {
                    buffer.line(b.line)
                } else {
                    String::new()
                };
                (b.clone(), text)
            })
            .collect();
        Some(Tracked {
            store,
            path: path.to_path_buf(),
            before: Before::take(list, buffer),
            texts,
        })
    }

    pub fn after_edit(self, buffer: &Buffer, removed: &mut Removed<Bookmark>, cx: &mut App) {
        let moved = moved_through(self.before, buffer, removed);
        let gone = gone_lines(&self.texts, &moved);
        let path = self.path;
        self.store
            .update(cx, |store, cx| store.after_edit(&path, moved, gone, cx));
    }
}

// ---- kept with the workspace -------------------------------------------------------

/// What `layout.json` holds, by absolute path.
#[derive(Debug, Default)]
pub struct Saved {
    pub valid: BTreeMap<PathBuf, Vec<Bookmark>>,
    pub invalid: BTreeMap<PathBuf, Vec<Invalid>>,
}

/// The bookmarks under `root` as `layout.json`'s `bookmarks` array: the file
/// relative to the root, the 0-based line, the description when there is
/// one; an invalid one with `"invalid": true` and its line's old `text`.
pub fn to_json(root: &Path, files: &[FileBookmarks]) -> Value {
    let mut rows = Vec::new();
    for f in files {
        let Ok(rel) = f.path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        for b in &f.valid {
            let mut row = json!({"path": rel, "line": b.line});
            if let Some(d) = &b.description {
                row["description"] = Value::String(d.clone());
            }
            rows.push(row);
        }
        for b in &f.invalid {
            let mut row = json!({"path": rel, "line": b.line, "invalid": true, "text": b.text});
            if let Some(d) = &b.description {
                row["description"] = Value::String(d.clone());
            }
            rows.push(row);
        }
    }
    Value::Array(rows)
}

/// `layout.json`'s array as the store's lists; unreadable rows are skipped.
pub fn from_json(root: &Path, value: Option<&Value>) -> Saved {
    let mut saved = Saved::default();
    for row in value.and_then(Value::as_array).into_iter().flatten() {
        let (Some(path), Some(line)) = (
            row.get("path").and_then(Value::as_str),
            row.get("line").and_then(Value::as_u64),
        ) else {
            continue;
        };
        let description = row
            .get("description")
            .and_then(Value::as_str)
            .and_then(description_field);
        let line = line as usize;
        if row.get("invalid").and_then(Value::as_bool) == Some(true) {
            saved
                .invalid
                .entry(root.join(path))
                .or_default()
                .push(Invalid {
                    id: next_id(),
                    line,
                    text: row
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    description,
                });
        } else {
            saved
                .valid
                .entry(root.join(path))
                .or_default()
                .push(Bookmark {
                    id: next_id(),
                    line,
                    description,
                });
        }
    }
    saved
}

/// A workspace's bookmarks across launches: loads the ones `layout.json`
/// holds for `root` into the store (a file another window already has some
/// for keeps its own), then writes them back whenever one under `root`
/// changes. Lives as long as `cx`'s entity (the workspace).
pub fn persist<T: 'static>(root: PathBuf, cx: &mut Context<T>) {
    let Some(store) = BookmarkStore::try_global(cx) else {
        return;
    };
    let saved = from_json(&root, Layout::load_bookmarks(&root).as_ref());
    store.update(cx, |store, cx| store.load(saved, cx));
    cx.subscribe(&store, move |_, store, event: &BookmarksEvent, cx| {
        let BookmarksEvent::Changed(path) = event;
        if path.starts_with(&root) {
            let value = to_json(&root, &store.read(cx).listed(&root));
            Layout::save_bookmarks(&root, value);
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(list: &[Bookmark]) -> Vec<usize> {
        list.iter().map(|b| b.line).collect()
    }

    fn with(line: usize, description: &str) -> Bookmark {
        Bookmark {
            description: Some(description.into()),
            ..Bookmark::at(line)
        }
    }

    #[test]
    fn a_toggle_adds_in_order_and_removes() {
        let mut list = Vec::new();
        assert!(toggle_line(&mut list, 5));
        assert!(toggle_line(&mut list, 2));
        assert!(toggle_line(&mut list, 9));
        assert_eq!(lines(&list), [2, 5, 9]);
        assert!(!toggle_line(&mut list, 5));
        assert_eq!(lines(&list), [2, 9]);
        // Each has its own id.
        assert_ne!(list[0].id, list[1].id);
    }

    #[test]
    fn two_on_one_line_become_one_keeping_a_description() {
        let list = normalized(vec![Bookmark::at(4), Bookmark::at(1), with(4, "parse")]);
        assert_eq!(lines(&list), [1, 4]);
        assert_eq!(list[1].description.as_deref(), Some("parse"));
        // The first's own description stays.
        let list = normalized(vec![with(2, "a"), with(2, "b")]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].description.as_deref(), Some("a"));
    }

    #[test]
    fn a_row_reads_line_colon_text_or_description() {
        assert_eq!(row_text(0, None, Some("    let x = 1;")), "1: let x = 1;");
        assert_eq!(row_text(11, None, None), "12: ");
        assert_eq!(
            row_text(2, Some("entry point"), Some("fn main() {")),
            "3: entry point"
        );
        assert_eq!(
            description_field("  entry point "),
            Some("entry point".into())
        );
        assert_eq!(description_field("   "), None);
    }

    #[test]
    fn next_and_previous_go_in_line_order_and_wrap_within_the_file() {
        // The live pass: 3 -> 15 -> 19 -> 15 going on from 19 wraps to 3.
        let marks = [2, 14, 18];
        assert_eq!(step(&marks, 0, false), Some(2));
        assert_eq!(step(&marks, 2, false), Some(14));
        assert_eq!(step(&marks, 14, false), Some(18));
        assert_eq!(step(&marks, 18, false), Some(2));
        assert_eq!(step(&marks, 30, false), Some(2));
        assert_eq!(step(&marks, 14, true), Some(2));
        assert_eq!(step(&marks, 2, true), Some(18));
        assert_eq!(step(&marks, 10, true), Some(2));
    }

    #[test]
    fn nothing_to_step_to() {
        assert_eq!(step(&[], 0, false), None);
        assert_eq!(step(&[3], 3, false), None);
        assert_eq!(step(&[3], 3, true), None);
        assert_eq!(step(&[3], 0, true), Some(3));
    }

    #[test]
    fn a_rename_moves_and_a_delete_drops_by_whole_components() {
        let path = PathBuf::from;
        let mut files = BTreeMap::from([
            (path("/w/src/a.rs"), vec![Bookmark::at(1)]),
            (path("/w/src/in/b.rs"), vec![Bookmark::at(2)]),
            (path("/w/srcx/c.rs"), vec![Bookmark::at(3)]),
        ]);
        let moved = move_files(&mut files, Path::new("/w/src"), Path::new("/w/lib"));
        assert_eq!(moved.len(), 2);
        assert!(files.contains_key(&path("/w/lib/in/b.rs")));
        let gone = drop_under(&mut files, Path::new("/w/lib"));
        assert_eq!(gone, vec![path("/w/lib/a.rs"), path("/w/lib/in/b.rs")]);
        let keys: Vec<PathBuf> = files.keys().cloned().collect();
        assert_eq!(keys, vec![path("/w/srcx/c.rs")]);
        // One file.
        assert_eq!(drop_under(&mut files, Path::new("/w/srcx/c.rs")).len(), 1);
        assert!(files.is_empty());
    }

    #[test]
    fn layout_round_trip_relative_to_the_root() {
        let root = Path::new("/w");
        let files = vec![
            FileBookmarks {
                path: PathBuf::from("/w/src/a.rs"),
                valid: vec![Bookmark::at(1), with(8, "the loop")],
                invalid: vec![Invalid {
                    id: 99,
                    line: 4,
                    text: "    gone();".into(),
                    description: None,
                }],
            },
            FileBookmarks {
                path: PathBuf::from("/elsewhere/x.rs"),
                valid: vec![Bookmark::at(0)],
                invalid: Vec::new(),
            },
        ];
        let json = to_json(root, &files);
        assert_eq!(
            json,
            json!([
                {"path": "src/a.rs", "line": 1},
                {"path": "src/a.rs", "line": 8, "description": "the loop"},
                {"path": "src/a.rs", "line": 4, "invalid": true, "text": "    gone();"},
            ])
        );
        let back = from_json(root, Some(&json));
        assert_eq!(back.valid.len(), 1);
        let a = &back.valid[&PathBuf::from("/w/src/a.rs")];
        assert_eq!(lines(a), [1, 8]);
        assert_eq!(a[1].description.as_deref(), Some("the loop"));
        let gone = &back.invalid[&PathBuf::from("/w/src/a.rs")];
        assert_eq!((gone[0].line, gone[0].text.as_str()), (4, "    gone();"));
        // Unreadable rows are skipped.
        let bad = json!([{"path": "a.rs"}, {"line": 2}, 3, {"path": "b.rs", "line": 0}]);
        assert_eq!(from_json(root, Some(&bad)).valid.len(), 1);
        assert!(from_json(root, None).valid.is_empty());
    }

    /// A document driven as `Document::edit` drives it: the bookmarks moved
    /// through each edit with the document's removed list, the invalid ones
    /// kept as the store keeps them.
    struct Doc {
        buffer: Buffer,
        cursor: weep_text::Cursor,
        list: Vec<Bookmark>,
        invalid: Vec<Invalid>,
        removed: Removed<Bookmark>,
    }

    impl Doc {
        fn new(text: &str, at: &[usize]) -> Doc {
            let buffer = Buffer::new(text);
            let cursor = weep_text::Cursor::new(&buffer);
            Doc {
                buffer,
                cursor,
                list: at.iter().map(|&l| Bookmark::at(l)).collect(),
                invalid: Vec::new(),
                removed: Removed::default(),
            }
        }

        fn edit(&mut self, f: impl FnOnce(&mut weep_text::Cursor, &mut Buffer)) {
            let texts: Vec<(Bookmark, String)> = self
                .list
                .iter()
                .map(|b| (b.clone(), self.buffer.line(b.line)))
                .collect();
            let before = Before::take(self.list.clone(), &self.buffer);
            f(&mut self.cursor, &mut self.buffer);
            let moved = moved_through(before, &self.buffer, &mut self.removed);
            let gone = gone_lines(&texts, &moved);
            self.invalid.retain(|i| !moved.iter().any(|b| b.id == i.id));
            self.invalid.extend(gone);
            self.list = normalized(moved);
        }
    }

    const CODE: &str = "fn main() {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n}\n";

    #[test]
    fn bookmarks_follow_typing_and_move_line() {
        let mut d = Doc::new(CODE, &[2]);
        d.list[0].description = Some("b".into());
        // Two lines typed above move it down.
        d.edit(|c, b| {
            c.goto(b, 0, 0);
            c.insert(b, "// one\n// two\n")
        });
        assert_eq!(lines(&d.list), [4]);
        // Move-line carries it with its text, description and all.
        d.edit(|c, b| {
            c.goto(b, 4, 4);
            c.move_line(b, true)
        });
        assert_eq!(d.buffer.line(3), "    let b = 2;");
        assert_eq!(lines(&d.list), [3]);
        assert_eq!(d.list[0].description.as_deref(), Some("b"));
    }

    #[test]
    fn a_deleted_line_leaves_it_invalid_until_undo() {
        let mut d = Doc::new(CODE, &[2]);
        let id = d.list[0].id;
        d.edit(|c, b| {
            c.goto(b, 2, 0);
            c.delete_line(b)
        });
        assert!(d.list.is_empty());
        assert_eq!(d.invalid.len(), 1);
        assert_eq!(
            (
                d.invalid[0].id,
                d.invalid[0].line,
                d.invalid[0].text.as_str()
            ),
            (id, 2, "    let b = 2;")
        );
        // Undo: a bookmark again on its line, no longer invalid.
        d.edit(|c, b| c.undo(b));
        assert_eq!(lines(&d.list), [2]);
        assert_eq!(d.list[0].id, id);
        assert!(d.invalid.is_empty());
        // Redo: invalid again.
        d.edit(|c, b| c.redo(b));
        assert!(d.list.is_empty());
        assert_eq!(d.invalid.len(), 1);
    }
}
