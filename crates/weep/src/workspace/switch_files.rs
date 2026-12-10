//! Ctrl+Tab's "Switch Files" in the workspace (`switcher.rs` holds its
//! rules): the order the files were shown in, the list over the active
//! split, the file opened in its tab.

use super::*;
use crate::list_popup::{ListPopup, ListPopupEvent, ListRow};

/// Ctrl+Tab's "Switch Files" while it shows.
pub(super) struct SwitchFiles {
    pub(super) popup: Entity<ListPopup>,
    /// Its rows' documents.
    targets: Vec<EntityId>,
}

impl Workspace {
    /// The file shown is the first in the order of use (none while the
    /// list itself shows, as the order is what it lists).
    pub(super) fn follow_switch_order(&mut self, cx: &App) {
        if self.switcher.is_some() {
            return;
        }
        if let Some(editor) = self.active_editor() {
            let doc = editor.read(cx).document.entity_id();
            crate::switcher::touch(&mut self.switch_used, doc);
        }
    }

    pub(super) fn switch_to_next_file(
        &mut self,
        _: &SwitchToNextFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_file(true, window, cx);
    }

    pub(super) fn switch_to_previous_file(
        &mut self,
        _: &SwitchToPreviousFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_file(false, window, cx);
    }

    /// Opens the list on the next file (or the last, going back), or moves
    /// its selection on while it shows.
    fn switch_file(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(SwitchFiles { popup, .. }) = &self.switcher {
            popup.update(cx, |p, cx| p.step_selection(forward, cx));
            return;
        }
        // Every editor tab of the splits, keyed by its document.
        let tabs: Vec<(usize, &Tab, EntityId)> = self
            .panes
            .iter()
            .enumerate()
            .flat_map(|(p, pane)| pane.tabs.iter().map(move |t| (p, t)))
            .filter_map(|(p, t)| t.editor().map(|e| (p, t, e.read(cx).document.entity_id())))
            .collect();
        if tabs.is_empty() {
            return;
        }
        let keys: Vec<EntityId> = tabs.iter().map(|t| t.2).collect();
        let order = crate::switcher::order(&keys, &self.switch_used);
        let rows: Vec<ListRow> = order
            .iter()
            .map(|&ix| ListRow {
                icon: tabs[ix].1.icon(cx),
                text: tabs[ix].1.title(cx).into(),
                detail: None,
                right: None,
                dirty: tabs[ix].1.is_dirty(cx),
            })
            .collect();
        let targets: Vec<EntityId> = order.iter().map(|&ix| keys[ix]).collect();
        let hold = crate::switcher::held(&window.modifiers());
        let selected = crate::switcher::first_selection(rows.len(), forward);
        let popup = cx.new(|cx| ListPopup::new("Switch Files", rows, cx).switcher(hold, selected));
        cx.subscribe_in(
            &popup,
            window,
            |this, popup, event: &ListPopupEvent, window, cx| {
                if this.switcher.as_ref().map(|s| &s.popup) != Some(popup) {
                    return;
                }
                let target = match event {
                    ListPopupEvent::Open(ix) => this
                        .switcher
                        .as_ref()
                        .and_then(|s| s.targets.get(*ix).copied()),
                    ListPopupEvent::Cancel => None,
                    ListPopupEvent::Close(ix) => {
                        this.switcher_close(*ix, window, cx);
                        return;
                    }
                };
                this.switcher = None;
                match target.and_then(|doc| this.tab_of_document(doc, cx)) {
                    Some((p, ix)) => this.activate_tab(p, ix, window, cx),
                    None => this.focus_editor_now(window, cx),
                }
                cx.notify();
            },
        )
        .detach();
        let handle = popup.read(cx).focus_handle(cx);
        self.switcher = Some(SwitchFiles { popup, targets });
        handle.focus(window, cx);
        cx.notify();
    }

    /// Row `ix`'s × (or Delete): every tab of its file closes and the row
    /// goes, the list staying with the focus. A file with unsaved changes
    /// is asked about as any closed tab is, the list making way for the
    /// question.
    fn switcher_close(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((popup, doc)) = self
            .switcher
            .as_ref()
            .and_then(|s| Some((s.popup.clone(), *s.targets.get(ix)?)))
        else {
            return;
        };
        let tabs: Vec<&Tab> = self
            .panes
            .iter()
            .flat_map(|pane| pane.tabs.iter())
            .filter(|t| {
                t.editor()
                    .is_some_and(|e| e.read(cx).document.entity_id() == doc)
            })
            .collect();
        let dirty = tabs.iter().any(|t| t.is_dirty(cx));
        let ids: Vec<EntityId> = tabs.iter().map(|t| t.id()).collect();
        if dirty {
            self.switcher = None;
            self.close_tabs(ids, window, cx);
            cx.notify();
            return;
        }
        self.close_tabs(ids, window, cx);
        if self.tab_of_document(doc, cx).is_none() {
            self.switch_used.retain(|d| *d != doc);
            if let Some(s) = &mut self.switcher {
                s.targets.remove(ix);
            }
            popup.update(cx, |p, cx| p.remove_row(ix, cx));
        }
        if popup.read(cx).is_empty() {
            self.switcher = None;
            self.focus_editor_now(window, cx);
        } else {
            // Closing a tab hands the focus to the next one's editor; the
            // list keeps it, to hear Ctrl let go.
            let handle = popup.read(cx).focus_handle(cx);
            handle.focus(window, cx);
            self.focus_later(handle, cx);
        }
        cx.notify();
    }

    /// The tab showing `doc`: the active split's if it has one, else the
    /// first split's that does.
    fn tab_of_document(&self, doc: EntityId, cx: &App) -> Option<(usize, usize)> {
        let in_pane = |p: usize| {
            self.panes[p].tabs.iter().position(|t| {
                t.editor()
                    .is_some_and(|e| e.read(cx).document.entity_id() == doc)
            })
        };
        if let Some(ix) = in_pane(self.active_pane) {
            return Some((self.active_pane, ix));
        }
        (0..self.panes.len()).find_map(|p| in_pane(p).map(|ix| (p, ix)))
    }
}
