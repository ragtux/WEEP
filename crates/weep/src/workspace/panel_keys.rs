//! A panel's tool tabs by keys (WEEP's own ids, `docs/weep-ids.md`: Fleet
//! 1.48 has none for a panel's tab row, and the keyboard probe found no
//! chord that walks it): `weep/next-tool-tab`, `weep/prev-tool-tab` and
//! `weep/close-tool-tab` act on the panel holding the focus, and
//! `show-context-menu` in a panel tool that has no menu of its own opens
//! the active tab's menu under the tab.

use super::*;

/// The tab `forward` or back from `active` among `len`, around the ends.
pub(super) fn next_tab(active: usize, len: usize, forward: bool) -> Option<usize> {
    crate::list::wrap(Some(active), len, forward)
}

impl Workspace {
    /// The open panel whose current half holds the focus, after moving its
    /// `current` to the half that does.
    pub(super) fn focused_panel(&mut self, window: &Window, cx: &App) -> Option<Side> {
        for side in Side::ALL {
            let panel = self.panel(side);
            if !panel.open {
                continue;
            }
            if let Some(h) = panel
                .halves
                .iter()
                .position(|half| half.focus_handle.contains_focused(window, cx))
            {
                self.panel_mut(side).current = h;
                return Some(side);
            }
        }
        None
    }

    fn step_tool_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(side) = self.focused_panel(window, cx) else {
            return;
        };
        let panel = self.panel(side);
        let h = panel.current;
        if let Some(ix) = next_tab(panel.active, panel.tools.len(), forward) {
            self.select_tool_tab(side, h, ix, window, cx);
        }
    }

    pub(super) fn next_tool_tab(
        &mut self,
        _: &NextToolTab,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_tool_tab(true, w, cx);
    }

    pub(super) fn prev_tool_tab(
        &mut self,
        _: &PrevToolTab,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_tool_tab(false, w, cx);
    }

    pub(super) fn close_active_tool_tab(
        &mut self,
        _: &CloseToolTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(side) = self.focused_panel(window, cx) else {
            return;
        };
        let active = self.panel(side).active;
        self.close_tool_tab(side, active, window, cx);
    }

    /// `show-context-menu` in a panel whose tool took no menu: the active
    /// tab's, hung under the tab. False when no panel holds the focus.
    pub(super) fn panel_tab_menu_by_key(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(side) = self.focused_panel(window, cx) else {
            return false;
        };
        let panel = self.panel(side);
        let active = panel.active;
        if panel.tools.is_empty() {
            return false;
        }
        let at = panel
            .slots
            .borrow()
            .iter()
            .find(|(ix, _)| *ix == Some(active))
            .map(|(_, b)| b.bottom_left())
            .unwrap_or_else(|| panel.bounds.get().origin);
        self.panel_tab_menu(side, active, at, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_tabs_go_around() {
        assert_eq!(next_tab(0, 3, true), Some(1));
        assert_eq!(next_tab(2, 3, true), Some(0));
        assert_eq!(next_tab(0, 3, false), Some(2));
        assert_eq!(next_tab(0, 0, true), None);
    }
}
