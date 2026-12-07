//! M12, WEEP's own `weep/recent-locations` and `weep/recent-changed-locations`:
//! the IDEs' Recent Locations in the Goto frame (`goto/locations.rs`), on
//! the model in `crate::recent_locations`. Places are recorded where the
//! navigation history records (before a jump, `smart.rs`), where an editor
//! is left for another (`after_activate`), when the list opens, and where
//! a document is edited; they are kept per workspace in `layout.json`
//! (`recentLocations`) as the recent files are. No language, no server.

use super::*;
use crate::document::DocumentEvent;
use crate::goto::{GotoMode, LocationRow};
use crate::recent_locations::{
    dedent, relative_time, snippet_rows, Place, RecentLocations as Places,
};
use std::collections::HashMap;

impl Workspace {
    /// The places `layout.json` kept for `root`, by absolute path.
    pub(super) fn load_locations(root: &Path) -> Places {
        let saved = Layout::load_recent_locations(root)
            .into_iter()
            .map(|p| Place {
                path: root.join(&p.path),
                ..p
            })
            .collect();
        Places::new(saved)
    }

    /// Writes the places when they changed since the last write (with the
    /// rest of the layout).
    pub(super) fn save_locations(&self) {
        if self.locations.take_dirty() {
            Layout::save_recent_locations(&self.root, &self.locations.saved_under(&self.root));
        }
    }

    /// `editor`'s caret is a place.
    fn locations_visit(&mut self, editor: &Entity<EditorView>, cx: &mut App) {
        let Some((path, document, caret)) = editor.update(cx, |e, cx| {
            Some((e.path(cx)?, e.document.clone(), e.caret(cx)))
        }) else {
            return;
        };
        let document = document.read(cx);
        self.locations.visit(&path, &document.buffer, caret);
    }

    /// Before a jump (where the navigation history records): the active
    /// editor's caret.
    pub(super) fn locations_before_jump(&mut self, cx: &mut App) {
        if let Some(editor) = self.active_editor().cloned() {
            self.locations_visit(&editor, cx);
        }
    }

    /// Another editor became the active one: the caret of the one left.
    pub(super) fn locations_activated(&mut self, cx: &mut App) {
        let now = self.active_editor().cloned();
        let left = self.locations_left.take().and_then(|w| w.upgrade());
        if let Some(left) = left.filter(|l| Some(l) != now.as_ref()) {
            self.locations_visit(&left, cx);
        }
        self.locations_left = now.map(|e| e.downgrade());
    }

    /// A document opened: its places follow its edits, and its edits are
    /// changed places.
    pub(super) fn locations_follow_document(
        &mut self,
        doc: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        {
            let d = doc.read(cx);
            if let Some(path) = d.path.clone() {
                self.locations.opened(&path, &d.buffer);
            }
        }
        cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| {
            if !matches!(event, DocumentEvent::Changed) {
                return;
            }
            let d = doc.read(cx);
            if let Some(path) = d.path.clone() {
                this.locations.edited(&path, &d.buffer);
            }
        })
        .detach();
    }

    /// The list's rows: each place with its lines of code, highlighted as
    /// the editor highlights them (an open document's, else the file read
    /// for the purpose as the preview reads it). Files gone are left out.
    fn location_rows(&self, cx: &mut App) -> Vec<LocationRow> {
        let open = self.open_document_fn(cx);
        let mut documents: HashMap<PathBuf, Option<Entity<Document>>> = HashMap::new();
        let mut rows = Vec::new();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        for place in self.locations.places() {
            if !place.path.is_file() {
                continue;
            }
            let document = documents
                .entry(place.path.clone())
                .or_insert_with(|| open(&place.path, cx))
                .clone();
            let mut row = LocationRow {
                path: place.path.clone(),
                line: place.line,
                changed: place.changed,
                column: 0,
                lines: Vec::new(),
                symbol: None,
                when: relative_time(place.at, now),
            };
            if let Some(document) = document {
                document.update(cx, |d, _| {
                    let count = d.buffer.line_count();
                    if count == 0 {
                        return;
                    }
                    row.line = place.line.min(count - 1);
                    let shown =
                        snippet_rows(row.line, count, |r| d.buffer.line(r).trim().is_empty());
                    let texts: Vec<(usize, usize, String)> = shown
                        .into_iter()
                        .map(|r| (r, d.buffer.line_to_byte(r), d.buffer.line(r)))
                        .collect();
                    let own = d.buffer.line(row.line);
                    row.column = own.len() - own.trim_start().len();
                    // The snippet highlighted as one run, as the editor does
                    // the rows in view, then cut into its lines.
                    let run = match (texts.first(), texts.last()) {
                        (Some((_, a, _)), Some((_, b, t))) => *a..b + t.len(),
                        _ => 0..0,
                    };
                    let all = d.spans_of(run);
                    let lines = texts
                        .into_iter()
                        .map(|(r, start, text)| {
                            let end = start + text.len();
                            let spans = all
                                .iter()
                                .filter(|s| s.range.start < end && s.range.end > start)
                                .map(|s| {
                                    (
                                        s.range.start.max(start) - start
                                            ..s.range.end.min(end) - start,
                                        s.attribute,
                                    )
                                })
                                .collect();
                            (r, text, spans)
                        })
                        .collect();
                    row.lines = dedent(lines);
                    let chain = d.symbol_chain(row.line);
                    row.symbol = (!chain.is_empty()).then(|| chain.join(" > "));
                });
            }
            rows.push(row);
        }
        rows
    }

    pub(super) fn recent_locations(
        &mut self,
        _: &RecentLocations,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_recent_locations(false, window, cx);
    }

    pub(super) fn recent_changed_locations(
        &mut self,
        _: &RecentChangedLocations,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_recent_locations(true, window, cx);
    }

    /// Opens the list, all places or the changed ones; with the list open,
    /// either action switches between the two (as the IDEs' chord does).
    fn open_recent_locations(
        &mut self,
        changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(goto) = self.goto.clone() {
            if goto.read(cx).mode() == GotoMode::RecentLocations {
                goto.update(cx, |g, cx| {
                    let on = !g.changed_only();
                    g.set_changed_only(on, cx);
                });
                goto.read(cx).focus_handle(cx).focus(window, cx);
                return;
            }
        }
        self.locations_before_jump(cx);
        let here = self
            .active_editor()
            .cloned()
            .and_then(|e| e.update(cx, |e, cx| Some((e.path(cx)?, e.cursor_position(cx).row))));
        // Files deleted since take their places with them.
        self.locations.retain_existing(|p| p.is_file());
        let rows = self.location_rows(cx);
        self.open_goto(GotoMode::RecentLocations, window, cx);
        if let Some(goto) = self.goto.clone() {
            goto.update(cx, |g, cx| g.set_locations(rows, changed, here, cx));
        }
    }

    /// Delete on a row of the list.
    pub(super) fn forget_location(&mut self, path: &Path, line: usize) {
        self.locations.remove(path, line);
        self.save_locations();
    }
}
