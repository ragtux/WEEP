//! Vim mode in the workspace (`vimEmulationEnabled`; `crate::vim` holds
//! the plain parts, `editor/vim.rs` the view's):
//!
//! - **The keys**: an interceptor runs before the keymap (gpui tries the
//!   bindings before any element hears a key). With the mode on and an
//!   editor tab focused, `crate::vim::route` decides: the engine first
//!   (what it leaves goes on to the keymap), the keymap (Fleet's chords
//!   outside `weep.vim.ctrlKeys`, a popup's named keys), or the text input
//!   (insert mode's typing, so the IME and auto-pairs work). A chord the
//!   keymap has half typed keeps the next key. With the mode off the
//!   interceptor returns at once.
//! - **The effects**: what the engine asks of the workspace, on its
//!   actions: `:w` saves as `save` does (a copy for `:w {file}`), `:q` and
//!   Ctrl+W c close the tab by the unsaved-changes rules of `closing.rs`
//!   (`:q!` closes the view without asking, the document kept by any other
//!   view), `:wq` writes then closes, `:qa` quits by Fleet's rules (asking
//!   even with `!`), `:e` opens or reloads, `:sp`/`:vs` and Ctrl+W s/v split
//!   down or right, Ctrl+W h/j/k/l the split beside or else the panel on
//!   that side, Ctrl+W w/W the next or previous split, `:only` and Ctrl+W o
//!   join the other splits' tabs into this one, `gt`/`gT` the tabs, `gd` the
//!   declaration (Smart Mode's).
//! - **Panels**: with `weep.vim.lists` on, Ctrl+W in a panel (not in a
//!   field or the terminal) waits for h/j/k/l/w and goes back to the editor
//!   or to the panel on that side.
//! - **The status bar**: the mode pill after the last item, the recording
//!   tag left of it, the pending keys left of the caret's place, the
//!   command line (and `:s///c`'s question) in place of the bar's content,
//!   a message or error in place of the crumbs, and a long message (`:reg`,
//!   `:marks`) in a box over the bar until the next key.

use super::*;
use crate::vim::{self as app, Route};
use gpui::{AnyElement, FontWeight, Global, KeystrokeEvent};
use weep_vim::{Effect, Focus};

/// The keys that move the focus after a panel's Ctrl+W.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelMove {
    Editor,
    Panel(Side),
}

/// Where Ctrl+W then `key` goes from a panel on `side` (`None`: nowhere,
/// the key dropped).
fn panel_move(side: Side, key: char) -> Option<PanelMove> {
    match (side, key) {
        (_, 'w' | 'W' | 'p') => Some(PanelMove::Editor),
        (Side::Left, 'l') | (Side::Right, 'h') | (Side::Bottom, 'k') => Some(PanelMove::Editor),
        (Side::Bottom, 'h') => Some(PanelMove::Panel(Side::Left)),
        (Side::Bottom, 'l') => Some(PanelMove::Panel(Side::Right)),
        (Side::Left | Side::Right, 'j') => Some(PanelMove::Panel(Side::Bottom)),
        _ => None,
    }
}

/// The panel Ctrl+W h/j/k/l reaches from an editor with no split on that
/// side.
fn panel_beside(focus: Focus) -> Option<Side> {
    match focus {
        Focus::Left => Some(Side::Left),
        Focus::Right => Some(Side::Right),
        Focus::Down => Some(Side::Bottom),
        _ => None,
    }
}

impl Workspace {
    /// Installs the interceptor (once per window, at its start).
    pub(super) fn watch_vim_keys(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let handle = self.window;
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle || !app::enabled(cx) {
                return;
            }
            let taken = weak
                .update(cx, |this, cx| this.vim_keystroke(event, window, cx))
                .unwrap_or(false);
            if taken {
                cx.stop_propagation();
            }
        })
        .detach();
    }

    /// The editor tab with the keyboard focus, if any.
    fn vim_focused_editor(&self, window: &Window, cx: &App) -> Option<Entity<EditorView>> {
        self.every_tab()
            .filter_map(Tab::editor)
            .find(|e| e.read(cx).focus_handle(cx).is_focused(window))
            .cloned()
    }

    /// One key with vim mode on: whether vim took it.
    fn vim_keystroke(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if window.has_pending_keystrokes() {
            return false;
        }
        let keystroke = &event.keystroke;
        let Some(editor) = self.vim_focused_editor(window, cx) else {
            return self.vim_panel_key(event, window, cx);
        };
        let (active, mode, popup) = {
            let e = editor.read(cx);
            (e.vim_active(cx), e.vim_mode(), e.vim_popup_open())
        };
        let chords = app::ctrl_chords(cx);
        if app::route_when(active, keystroke, mode, popup, &chords) != Route::Engine {
            return false;
        }
        let Some(key) = app::key_of(keystroke) else {
            return false;
        };
        let last = editor.read(cx).vim_last_key();
        let clipboard = app::wants_clipboard(key, mode, last)
            .then(|| cx.read_from_clipboard())
            .flatten()
            .and_then(|item| item.text());
        let outcome = editor.update(cx, |e, cx| e.vim_feed(key, clipboard, cx));
        cx.notify();
        outcome.consumed
    }

    /// Ctrl+W in a panel (with `weep.vim.lists`): the next key moves the
    /// focus. Not in a field, the terminal or an editor docked there.
    fn vim_panel_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !app::lists(cx) {
            return false;
        }
        let typing = event
            .context_stack
            .iter()
            .any(|c| c.contains("Input") || c.contains("Terminal") || c.contains("Editor"));
        let side = Side::ALL
            .into_iter()
            .find(|s| self.panel(*s).open && self.panel(*s).contains_focused(window, cx));
        let pending = std::mem::take(&mut cx.default_global::<PanelCtrlW>().0);
        let (Some(side), false) = (side, typing) else {
            return false;
        };
        let k = &event.keystroke;
        if !pending {
            let ctrl_w = k.modifiers.control
                && !k.modifiers.alt
                && !k.modifiers.shift
                && !k.modifiers.platform
                && k.key == "w";
            if ctrl_w {
                cx.default_global::<PanelCtrlW>().0 = true;
            }
            return ctrl_w;
        }
        let key = app::key_of(k).and_then(|k| k.plain());
        match key.and_then(|c| panel_move(side, c)) {
            Some(PanelMove::Editor) => self.focus_editor_now(window, cx),
            Some(PanelMove::Panel(to)) => {
                self.vim_focus_panel(to, window, cx);
            }
            None => {}
        }
        true
    }

    /// The panel on `side`, if open, takes the focus (its active tool's).
    fn vim_focus_panel(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let panel = self.panel(side);
        if !panel.open {
            return false;
        }
        if panel.tools.is_empty() {
            panel.button_focus.focus(window, cx);
        } else {
            let active = panel.active;
            self.focus_tool_tab(side, active, window, cx);
        }
        cx.notify();
        true
    }

    /// What an editor's engine asked of the workspace, done once the event
    /// is over (with the window at hand).
    pub(super) fn vim_effects(
        &mut self,
        editor: &Entity<EditorView>,
        effects: Vec<Effect>,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        let editor = editor.clone();
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    for effect in effects {
                        this.vim_perform(&editor, effect, window, cx);
                    }
                    cx.notify();
                });
            });
        });
    }

    /// A path an ex command names: from the workspace's root unless absolute.
    fn vim_path(&self, path: &str) -> PathBuf {
        let p = PathBuf::from(path);
        if p.is_absolute() {
            p
        } else {
            self.root.join(p)
        }
    }

    fn vim_tab_id(&self, editor: &Entity<EditorView>) -> Option<EntityId> {
        self.every_tab()
            .find(|t| t.editor() == Some(editor))
            .map(|t| t.id())
    }

    fn vim_perform(
        &mut self,
        editor: &Entity<EditorView>,
        effect: Effect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match effect {
            Effect::Write { path: None, .. } => self.save_editor(editor, cx),
            Effect::Write {
                path: Some(path), ..
            } => {
                let target = self.vim_path(&path);
                let text = editor.read(cx).document.read(cx).buffer.text_for_file();
                let said = match std::fs::write(&target, text) {
                    Ok(()) => (format!("\"{path}\" written"), false),
                    Err(e) => (format!("E212: Can't open file for writing: {e}"), true),
                };
                editor.update(cx, |e, cx| e.vim_say(said.0, said.1, cx));
            }
            Effect::WriteAll => self.save_all(&SaveAll, window, cx),
            Effect::Close { force } => self.vim_close(editor, force, window, cx),
            Effect::WriteClose if self.write_editor(editor, cx) => {
                self.vim_close(editor, false, window, cx);
            }
            Effect::QuitAll { write, .. } => {
                if write {
                    self.save_all(&SaveAll, window, cx);
                }
                self.request_quit(cx);
            }
            Effect::Edit {
                path: Some(path), ..
            } => {
                self.open_path(self.vim_path(&path), false, cx);
                self.focus_editor_now(window, cx);
            }
            Effect::Edit { path: None, force } => {
                let document = editor.read(cx).document.clone();
                if !force && document.read(cx).is_dirty() {
                    editor.update(cx, |e, cx| {
                        e.vim_say(
                            "E37: No write since last change (add ! to override)".into(),
                            true,
                            cx,
                        )
                    });
                } else if let Err(e) = document.update(cx, |d, cx| d.reload_from_disk(cx)) {
                    editor.update(cx, |ed, cx| ed.vim_say(format!("E484: {e}"), true, cx));
                }
            }
            Effect::Split { vertical, path } => {
                let edge = if vertical {
                    crate::tiling::Edge::Right
                } else {
                    crate::tiling::Edge::Bottom
                };
                self.vim_split(edge, window, cx);
                if let Some(path) = path {
                    self.open_path(self.vim_path(&path), false, cx);
                    self.focus_editor_now(window, cx);
                }
            }
            Effect::Focus(focus) => self.vim_focus(focus, window, cx),
            Effect::CloseOthers => self.vim_only(window, cx),
            Effect::NextTab(by) => {
                for _ in 0..by.unsigned_abs() {
                    if by > 0 {
                        self.next_tab(&NextTab, window, cx);
                    } else {
                        self.prev_tab(&PrevTab, window, cx);
                    }
                }
            }
            Effect::OpenAt { path, offset } => {
                self.open_path(PathBuf::from(path), false, cx);
                if let Some(e) = self.active_editor().cloned() {
                    e.update(cx, |e, cx| e.select_range(offset..offset, cx));
                }
                self.focus_editor_now(window, cx);
            }
            Effect::GotoDeclaration => self.go_to_declaration(&GoToDeclaration, window, cx),
            // The view's own (`editor/vim.rs`) never come here.
            _ => {}
        }
    }

    /// `:q`, Ctrl+W c: the editor's tab closes as any close does, asking
    /// about unsaved changes; `:q!` closes it without asking.
    fn vim_close(
        &mut self,
        editor: &Entity<EditorView>,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.vim_tab_id(editor) else {
            return;
        };
        match (force, self.tab_place(id)) {
            (true, Some((p, ix))) => {
                self.remove_tab(p, ix, cx);
                self.focus_editor_now(window, cx);
                self.after_activate(cx);
            }
            _ => self.close_tabs(vec![id], window, cx),
        }
    }

    /// `:sp`, `:vs`, Ctrl+W s/v: a second view of the active tab's
    /// document in a new split below or to the right (`split-right`'s way).
    fn vim_split(
        &mut self,
        edge: crate::tiling::Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        let source = self.panes[p]
            .active_tab()
            .and_then(Tab::editor)
            .map(|e| e.read(cx).document.clone());
        let new = self.insert_pane(p, edge, cx);
        if let Some(document) = source {
            let editor = self.new_editor(document, cx);
            let pane = &mut self.panes[new];
            pane.tabs.push(Tab {
                view: TabView::Editor(editor),
                preview: false,
            });
            pane.active = Some(0);
        }
        self.active_pane = new;
        self.focus_editor_now(window, cx);
        cx.notify();
    }

    /// Ctrl+W h/j/k/l: the split beside, else the open panel on that side;
    /// Ctrl+W w/W: the next or previous split.
    fn vim_focus(&mut self, focus: Focus, window: &mut Window, cx: &mut Context<Self>) {
        use crate::tiling::Edge;
        let edge = match focus {
            Focus::Next => return self.focus_next_split(&FocusNextSplit, window, cx),
            Focus::Previous => return self.focus_previous_split(&FocusPreviousSplit, window, cx),
            Focus::Left => Edge::Left,
            Focus::Right => Edge::Right,
            Focus::Up => Edge::Top,
            Focus::Down => Edge::Bottom,
        };
        let id = self.panes[self.active_pane].id;
        if let Some(p) = self
            .splits
            .neighbour(id, edge)
            .and_then(|id| self.pane_index(id))
        {
            self.focus_pane(p, window, cx);
            return;
        }
        if let Some(side) = panel_beside(focus) {
            self.vim_focus_panel(side, window, cx);
        }
    }

    /// `:only`, Ctrl+W o: the other splits go, their tabs joining this one
    /// (a second view of a document this split shows goes with them;
    /// nothing is closed, so nothing unsaved is asked about).
    fn vim_only(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keep = self.panes[self.active_pane].id;
        let others: Vec<_> = self
            .panes
            .iter()
            .map(|p| p.id)
            .filter(|id| *id != keep)
            .collect();
        for id in others {
            let Some(p) = self.pane_index(id) else {
                continue;
            };
            let pane = self.panes.remove(p);
            self.splits.remove(pane.id);
            let Some(k) = self.pane_index(keep) else {
                continue;
            };
            for tab in pane.tabs {
                let shown = tab.editor().is_some_and(|e| {
                    let doc = e.read(cx).document.entity_id();
                    self.panes[k].tabs.iter().any(|t| {
                        t.editor()
                            .is_some_and(|o| o.read(cx).document.entity_id() == doc)
                    })
                });
                if !shown {
                    self.panes[k].tabs.push(tab);
                }
            }
        }
        if let Some(k) = self.pane_index(keep) {
            self.active_pane = k;
        }
        self.focus_editor_now(window, cx);
        self.after_activate(cx);
    }

    // ---- the status bar ---------------------------------------------------

    /// The active editor's vim state for the status bar.
    pub(super) fn vim_bar(&self, cx: &App) -> Option<VimBar> {
        let editor = self.active_editor()?.read(cx);
        let status = editor.vim_status(cx)?;
        let (message, output) = editor.vim_message();
        Some(VimBar {
            status,
            message,
            output,
        })
    }
}

/// Ctrl+W pressed in a panel, waiting for its direction.
#[derive(Default)]
struct PanelCtrlW(bool);

impl Global for PanelCtrlW {}

/// What the status bar draws of vim mode.
pub(super) struct VimBar {
    pub status: app::Status,
    pub message: Option<(String, bool)>,
    pub output: Option<Vec<String>>,
}

impl VimBar {
    /// The command line in place of the status bar's content, as Fleet's
    /// plugin draws it: the editor's face at the left, a bar caret.
    pub fn command_line(&self, theme: &Theme, m: &Metrics) -> Option<AnyElement> {
        let (text, caret) = self.status.command_line.clone()?;
        let prompt = caret.is_none();
        let caret = caret.unwrap_or(text.chars().count());
        let before: String = text.chars().take(caret).collect();
        let after: String = text.chars().skip(caret).collect();
        Some(
            div()
                .h(px(m.status_bar_height))
                .flex_shrink_0()
                .flex()
                .items_center()
                .pl(px(m.vim_command_line_x))
                .font_family(theme.mono_font.clone())
                .text_size(px(m.vim_pill_font))
                .text_color(theme.text_primary)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(before)
                .when(!prompt, |d| {
                    d.child(
                        div()
                            .w(px(m.caret_width.max(1.)))
                            .h(px(m.vim_pill_font + 2.))
                            .bg(theme.editor_caret),
                    )
                })
                .child(after)
                .into_any_element(),
        )
    }

    /// The tui skin's command line: one row of cells.
    pub fn command_line_tui(
        &self,
        cell: crate::skin::Cell,
        cols: usize,
        theme: &Theme,
    ) -> Option<AnyElement> {
        let (text, caret) = self.status.command_line.clone()?;
        let at = caret
            .unwrap_or(text.chars().count())
            .min(text.chars().count());
        let before: String = text.chars().take(at).collect();
        let under: String = text.chars().nth(at).map(String::from).unwrap_or(" ".into());
        let after: String = text.chars().skip(at + 1).collect();
        let cells = |n: usize| px(n as f32 * cell.w);
        let seg = |t: String| {
            div()
                .w(cells(t.chars().count()))
                .h(px(cell.h))
                .flex_shrink_0()
                .whitespace_nowrap()
                .child(t)
        };
        Some(
            div()
                .w(cells(cols))
                .h(px(cell.h))
                .flex()
                .font_family(theme.mono_font.clone())
                .text_size(px(cell.font_size))
                .line_height(px(cell.h))
                .text_color(theme.text_primary)
                .child(seg(before))
                .child(
                    seg(under)
                        .bg(theme.editor_caret)
                        .text_color(theme.island_background),
                )
                .child(seg(after))
                .into_any_element(),
        )
    }

    /// The recording tag and the mode pill (Fleet's skin), for the status
    /// bar's right end.
    pub fn pill(&self, theme: &Theme, m: &Metrics) -> AnyElement {
        let colors = theme.vim.for_mode(self.status.mode);
        let tag = self.status.recording.map(|register| {
            let r = theme.vim.recording;
            div()
                .w(px(m.vim_tag_width))
                .h(px(m.vim_pill_height))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(px(m.vim_tag_pad))
                .gap(px(m.vim_tag_pad))
                .rounded(px(m.vim_pill_radius))
                .border_1()
                .border_color(r.border)
                .bg(r.background)
                .text_color(r.text)
                .text_size(px(m.vim_pill_font))
                .font_weight(FontWeight::MEDIUM)
                // The record icon: a ring round a dot, the expui set having
                // none (WEEP's own drawing).
                .child(
                    div()
                        .size(px(m.vim_tag_icon))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(theme.text_dangerous)
                        .child(
                            div()
                                .size(px(m.vim_tag_icon / 2.))
                                .rounded_full()
                                .bg(theme.text_dangerous),
                        ),
                )
                .child(register.to_string())
        });
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .ml(px(m.vim_pill_gap))
            .mr(px(-m.status_pad_right))
            .gap(px(m.vim_tag_gap))
            .children(tag)
            .child(
                div()
                    .w(px(m.vim_pill_width))
                    .h(px(m.vim_pill_height))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(m.vim_pill_radius))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .text_color(colors.text)
                    .text_size(px(m.vim_pill_font))
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .child(self.status.mode),
            )
            .into_any_element()
    }

    /// The tui skin's tag and pill: cells in the mode's colours, ` NORMAL `
    /// and ` ●A `.
    pub fn pill_tui(&self, cell: crate::skin::Cell, theme: &Theme) -> Vec<AnyElement> {
        let cells = |n: usize| px(n as f32 * cell.w);
        let seg = |t: String, c: crate::theme::PillColors| {
            div()
                .w(cells(t.chars().count()))
                .h(px(cell.h))
                .flex_shrink_0()
                .whitespace_nowrap()
                .bg(c.background)
                .text_color(c.text)
                .font_weight(FontWeight::BOLD)
                .child(t)
                .into_any_element()
        };
        let mut out = Vec::new();
        if let Some(register) = self.status.recording {
            out.push(seg(format!(" ●{register} "), theme.vim.recording));
            out.push(div().w(cells(1)).flex_shrink_0().into_any_element());
        }
        out.push(seg(
            format!(" {} ", self.status.mode),
            theme.vim.for_mode(self.status.mode),
        ));
        out
    }

    /// A message of several lines over the status bar's left end, until
    /// the next key.
    pub fn output(
        &self,
        theme: &Theme,
        m: &Metrics,
        tui: Option<crate::skin::Cell>,
    ) -> Option<AnyElement> {
        let lines = self.output.clone()?;
        let (size, pad) = match tui {
            Some(cell) => (cell.font_size, cell.w),
            None => (m.vim_pill_font, m.popup_pad),
        };
        Some(
            div()
                .absolute()
                .left(px(m.island_margin))
                .bottom(px(m.status_bar_height))
                .max_h(px(size * 2. * 30.))
                .overflow_hidden()
                .p(px(pad))
                .when(tui.is_none(), |d| d.rounded(px(m.popup_radius)))
                .border_1()
                .border_color(theme.popup_border)
                .bg(theme.popup_bg)
                .text_color(theme.popup_text)
                .font_family(theme.mono_font.clone())
                .text_size(px(size))
                .children(lines.into_iter().map(|l| {
                    div()
                        .whitespace_nowrap()
                        .child(if l.is_empty() { " ".to_string() } else { l })
                }))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_w_from_a_panel() {
        assert_eq!(panel_move(Side::Left, 'l'), Some(PanelMove::Editor));
        assert_eq!(panel_move(Side::Right, 'h'), Some(PanelMove::Editor));
        assert_eq!(panel_move(Side::Bottom, 'k'), Some(PanelMove::Editor));
        assert_eq!(panel_move(Side::Bottom, 'w'), Some(PanelMove::Editor));
        assert_eq!(
            panel_move(Side::Bottom, 'h'),
            Some(PanelMove::Panel(Side::Left))
        );
        assert_eq!(
            panel_move(Side::Left, 'j'),
            Some(PanelMove::Panel(Side::Bottom))
        );
        assert_eq!(panel_move(Side::Left, 'h'), None);
        assert_eq!(panel_move(Side::Bottom, 'j'), None);
    }

    #[test]
    fn ctrl_w_from_an_editor_reaches_the_panels() {
        assert_eq!(panel_beside(Focus::Left), Some(Side::Left));
        assert_eq!(panel_beside(Focus::Right), Some(Side::Right));
        assert_eq!(panel_beside(Focus::Down), Some(Side::Bottom));
        assert_eq!(panel_beside(Focus::Up), None);
        assert_eq!(panel_beside(Focus::Next), None);
    }
}
