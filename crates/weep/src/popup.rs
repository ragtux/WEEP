//! Small prompt popups under the toolbar: a field (`new-file`,
//! `files/rename`) or a list (`editor/change-line-endings`,
//! `editor/paste-from-history`). Painted from `popup.*`, `inputField.*` and
//! `listItem.*`. Fleet's Goto popup is batch 6 of the probe plan; until it
//! runs, the width, the top offset and the row height are estimates taken
//! from the Run & Debug popup batch 5 caught (687 wide at y 64.7, 24 px
//! rows, a 28 px field with the focus ring).

use crate::actions::{PopupBackspace, PopupCancel, PopupConfirm, PopupDown, PopupUp};
use crate::input::{InputEvent, TextInput};
use crate::list_popup::{tui_cols, tui_input_row, tui_row, tui_scrollbar, tui_top, TuiRow};
use crate::scrollbar::popup_scrollbar;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    deferred, div, point, prelude::*, px, App, BoxShadow, Context, ElementId, Entity, EventEmitter,
    FocusHandle, Focusable, ScrollHandle, SharedString, Window,
};
use std::path::PathBuf;

/// Estimates until batch 6 runs (`docs/fleet-probe.md`).
// 679 wide and 64.5 from the top are Fleet's (the git probe's branch-04:
// "a prompt under the toolbar like Fleet's other prompts", 300.5-979.5).
pub const PROMPT_WIDTH: f32 = 679.;
pub const PROMPT_TOP: f32 = 64.67;
pub const PROMPT_ROW_HEIGHT: f32 = 24.;
pub const PROMPT_FIELD_HEIGHT: f32 = 28.;
pub const PROMPT_MAX_ROWS: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptKind {
    /// A file name, created under `dir` and opened.
    NewFile { dir: PathBuf },
    /// A new name for `path`.
    Rename { path: PathBuf },
    /// A folder name, created under `dir` (`files/new-folder`).
    NewFolder { dir: PathBuf },
    /// LF or CRLF for the active document.
    LineEndings,
    /// One of the recent clipboard texts, pasted into the active editor.
    PasteHistory,
    /// A branch name, created from the branch `from` and checked out
    /// (`git/new-branch`; Fleet's "Create branch and checkout", branch-04).
    NewBranch { from: String },
    /// M10: the folder of a toolchain of `kind` to add ("Add Rust
    /// Toolchain..."; Fleet opens its file chooser, WEEP has none).
    ToolchainFolder { kind: &'static str },
    /// `open` (Ctrl+O): a folder to open as a workspace or a file as a tab
    /// (`open_path.rs`); a relative path starts at `base`. Fleet opens its
    /// own file dialog, WEEP has none.
    OpenPath { base: PathBuf },
    /// `weep/grid/export-csv`: the file a data grid's CSV text is written
    /// to (`workspace/tables.rs`, which holds the text); a relative path
    /// starts at `base`. The prompt stays open over a file that exists.
    ExportPath { base: PathBuf },
}

/// Fleet's branch prompt (branch-04, branch-09), in the prompt's own box
/// (679 x 123, growing by 4 with the error row): the bold title's row, the
/// 28 px field 7.5 in, the hint's 32 px row, then 12 px, or the error's
/// 16 px row with its 12 px red circle.
const BRANCH_PAD: f32 = 7.5;
const BRANCH_TITLE_ROW: f32 = 24.;
const BRANCH_TITLE_GAP: f32 = 12.;
const BRANCH_TEXT_X: f32 = 9.;
const BRANCH_HINT_ROW: f32 = 32.;
const BRANCH_FOOT: f32 = 12.;
const BRANCH_ERROR_ROW: f32 = 16.;
const BRANCH_ERROR_ICON: f32 = 12.;
const BRANCH_ERROR_ICON_X: f32 = 2.;
const BRANCH_ERROR_TEXT_GAP: f32 = 7.;

impl PromptKind {
    fn title(&self) -> &'static str {
        match self {
            PromptKind::NewFile { .. } => "New File",
            PromptKind::Rename { .. } => "Rename",
            PromptKind::NewFolder { .. } => "New Folder",
            PromptKind::LineEndings => "Line Endings",
            PromptKind::PasteHistory => "Paste from History",
            PromptKind::NewBranch { .. } => "Create branch and checkout",
            PromptKind::ToolchainFolder { .. } => "Add Toolchain",
            PromptKind::OpenPath { .. } => "Open",
            PromptKind::ExportPath { .. } => "Export to CSV",
        }
    }

    fn placeholder(&self) -> &'static str {
        match self {
            PromptKind::NewFile { .. } => "File name",
            PromptKind::Rename { .. } => "New name",
            PromptKind::NewFolder { .. } => "Folder name",
            PromptKind::NewBranch { .. } => "Enter branch name",
            PromptKind::ToolchainFolder { .. } => "The toolchain's folder",
            PromptKind::OpenPath { .. } => "Path to a folder or a file",
            PromptKind::ExportPath { .. } => "File name or path",
            _ => "",
        }
    }

    fn has_field(&self) -> bool {
        matches!(
            self,
            PromptKind::NewFile { .. }
                | PromptKind::Rename { .. }
                | PromptKind::NewFolder { .. }
                | PromptKind::NewBranch { .. }
                | PromptKind::ToolchainFolder { .. }
                | PromptKind::OpenPath { .. }
                | PromptKind::ExportPath { .. }
        )
    }
}

#[derive(Clone, Debug)]
pub enum PromptEvent {
    /// Enter: the field's text (empty for a list) and the selected row.
    Confirm {
        text: String,
        index: usize,
    },
    Cancel,
}

pub struct Prompt {
    pub kind: PromptKind,
    input: Option<Entity<TextInput>>,
    /// The rows of a list prompt; a field prompt may show hints under the field.
    pub items: Vec<SharedString>,
    pub selected: usize,
    /// What is wrong with what was entered, shown under the field while the
    /// prompt stays open ("Branch 'feature' already exists").
    pub error: Option<SharedString>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
}

impl EventEmitter<PromptEvent> for Prompt {}

impl Focusable for Prompt {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.input {
            Some(input) => input.read(cx).focus_handle(cx),
            None => self.focus_handle.clone(),
        }
    }
}

impl Prompt {
    pub fn new(
        kind: PromptKind,
        initial: &str,
        items: Vec<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = kind.has_field().then(|| {
            let placeholder = kind.placeholder();
            let input = cx.new(|cx| {
                let mut input = TextInput::new(placeholder, cx);
                // The prompt draws its own `›` cell in the tui skin.
                input.tui_prompt = false;
                input
            });
            if matches!(kind, PromptKind::OpenPath { .. }) {
                // The caret after the folder, its entries as the rows.
                input.update(cx, |i, cx| i.set_text_at_end(initial, cx));
            } else if !initial.is_empty() {
                input.update(cx, |i, cx| i.set_text(initial, cx));
            }
            cx.subscribe(&input, Self::on_input).detach();
            input
        });
        let mut prompt = Prompt {
            kind,
            input,
            items,
            selected: 0,
            error: None,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
        };
        prompt.refresh_completions(cx);
        prompt
    }

    /// `open`'s rows: the typed folder's entries that the name typed starts
    /// (`open_path::completions`).
    fn refresh_completions(&mut self, cx: &App) {
        let PromptKind::OpenPath { base } = &self.kind else {
            return;
        };
        let home = crate::open_path::home();
        self.items = crate::open_path::completions(
            &self.text(cx),
            base,
            home.as_deref(),
            crate::open_path::read_folder,
        )
        .into_iter()
        .map(SharedString::from)
        .collect();
        self.selected = 0;
        self.scroll.scroll_to_item(0);
        self.tui_scroll.reset();
    }

    /// Tab, or a click on a row of `open`: the row in place of the name
    /// typed; a file's row is then opened, a folder's lists its entries.
    fn take_row(&mut self, ix: usize, open: bool, cx: &mut Context<Self>) {
        let Some(row) = self.items.get(ix).cloned() else {
            return;
        };
        let Some(input) = self.input.clone() else {
            return;
        };
        let text = crate::open_path::complete(&self.text(cx), &row);
        input.update(cx, |i, cx| i.set_text_at_end(&text, cx));
        self.error = None;
        self.refresh_completions(cx);
        if open && !row.ends_with('/') {
            self.confirm(cx);
        }
        cx.notify();
    }

    pub fn text(&self, cx: &App) -> String {
        self.input
            .as_ref()
            .map(|i| i.read(cx).text().to_string())
            .unwrap_or_default()
    }

    fn on_input(&mut self, _: Entity<TextInput>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Submit { .. } => self.confirm(cx),
            InputEvent::Cancel => cx.emit(PromptEvent::Cancel),
            InputEvent::Changed if matches!(self.kind, PromptKind::OpenPath { .. }) => {
                self.error = None;
                self.refresh_completions(cx);
                cx.notify();
            }
            InputEvent::Tab { .. } if matches!(self.kind, PromptKind::OpenPath { .. }) => {
                self.take_row(self.selected, false, cx)
            }
            InputEvent::Changed | InputEvent::Tab { .. } => {}
        }
    }

    pub fn set_error(&mut self, error: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        cx.notify();
    }

    /// The secondary line under the field (Fleet's "Branch will be created
    /// from 'main'").
    fn hint(&self) -> Option<SharedString> {
        match &self.kind {
            PromptKind::NewBranch { from } => {
                Some(format!("Branch will be created from '{from}'").into())
            }
            _ => None,
        }
    }

    fn click_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        if matches!(self.kind, PromptKind::OpenPath { .. }) {
            self.take_row(ix, true, cx);
        } else {
            self.confirm(cx);
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        cx.emit(PromptEvent::Confirm {
            text,
            index: self.selected,
        });
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.selected.saturating_sub(1);
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }
    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        if !self.items.is_empty() {
            self.selected = (self.selected + 1).min(self.items.len() - 1);
            self.scroll.scroll_to_item(self.selected);
        }
        cx.notify();
    }
    fn confirm_action(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        self.confirm(cx);
    }
    fn cancel(&mut self, _: &PopupCancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(PromptEvent::Cancel);
    }
    fn backspace(&mut self, _: &PopupBackspace, _: &mut Window, _: &mut Context<Self>) {}
}

impl Render for Prompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        let width = px(PROMPT_WIDTH * m.zoom);
        let viewport = window.viewport_size();
        let left = (viewport.width - width) / 2.;
        let field_focused = self
            .input
            .as_ref()
            .is_some_and(|i| i.read(cx).is_focused(window));
        let rows = self.items.iter().enumerate().map(|(ix, item)| {
            let selected = ix == self.selected;
            let entity = entity.clone();
            div()
                .id(ElementId::NamedInteger("prompt-row".into(), ix as u64))
                .h(px(PROMPT_ROW_HEIGHT * m.zoom))
                .px(px(m.popup_row_pad_x))
                .flex_shrink_0()
                .flex()
                .items_center()
                .rounded(px(m.popup_row_radius))
                .cursor_pointer()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(theme.popup_text)
                .when(selected, |d| {
                    d.bg(theme.list_bg_focused)
                        .text_color(theme.list_text_focused)
                })
                .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.click_row(ix, cx)))
                .child(item.clone())
        });
        let close = entity.clone();
        let list_height =
            px(PROMPT_ROW_HEIGHT * m.zoom) * self.items.len().min(PROMPT_MAX_ROWS) as f32;
        let branch = matches!(self.kind, PromptKind::NewBranch { .. });
        let z = m.zoom;
        let hint = self.hint();
        let error = self.error.clone();
        deferred(
            div()
                .id("prompt")
                .key_context("Popup")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::up))
                .on_action(cx.listener(Self::down))
                .on_action(cx.listener(Self::confirm_action))
                .on_action(cx.listener(Self::cancel))
                .on_action(cx.listener(Self::backspace))
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |_, cx| cx.emit(PromptEvent::Cancel));
                })
                .occlude()
                .absolute()
                .left(left)
                .top(px(PROMPT_TOP * m.zoom))
                .w(width)
                .max_h((viewport.height - px(PROMPT_TOP * m.zoom + m.island_margin)).max(px(0.)))
                .flex()
                .flex_col()
                .map(|d| {
                    if branch {
                        d.p(px(BRANCH_PAD * z))
                    } else {
                        d.p(px(m.popup_pad)).gap(px(m.popup_pad))
                    }
                })
                .rounded(px(m.popup_radius))
                .border_1()
                .border_color(theme.popup_border)
                .bg(theme.popup_bg)
                .font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .text_color(theme.popup_text)
                .shadow(vec![BoxShadow {
                    color: theme.shadow_medium,
                    offset: point(px(0.), px(m.popup_shadow_offset_y)),
                    blur_radius: px(m.popup_shadow_blur),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .child(if branch {
                    div()
                        .h(px(BRANCH_TITLE_ROW * z))
                        .mb(px(BRANCH_TITLE_GAP * z))
                        .flex_shrink_0()
                        .pl(px(BRANCH_TEXT_X * z))
                        .flex()
                        .items_center()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(self.kind.title())
                } else {
                    div()
                        .px(px(m.popup_row_pad_x))
                        .text_color(theme.text_secondary)
                        .child(self.kind.title())
                })
                .children(self.input.clone().map(|input| {
                    div()
                        .h(px(PROMPT_FIELD_HEIGHT * m.zoom))
                        .flex_shrink_0()
                        .px(px(m.find_bar_pad_left))
                        .flex()
                        .items_center()
                        .rounded(px(m.input_radius))
                        .bg(theme.input_bg)
                        .map(|d| {
                            if field_focused {
                                // The ring as a border outside the field's (a
                                // 0-blur shadow paints nothing under wgpu).
                                let border =
                                    crate::theme::device_line(window, m.input_focus_border);
                                d.relative()
                                    .border(border)
                                    .border_color(theme.input_focus_border)
                                    .child(crate::dialog::focus_ring(
                                        border,
                                        m.focus_outline,
                                        m.input_radius,
                                        theme.input_focus_outline,
                                    ))
                            } else {
                                d.border(px(1.)).border_color(theme.input_border)
                            }
                        })
                        .child(div().flex_1().min_w_0().h_full().child(input))
                }))
                .children(hint.map(|hint| {
                    div()
                        .h(px(BRANCH_HINT_ROW * z))
                        .flex_shrink_0()
                        .pl(px(BRANCH_TEXT_X * z))
                        .flex()
                        .items_center()
                        .text_color(theme.text_secondary)
                        .child(hint)
                }))
                .when(branch || error.is_some(), |d| match error {
                    None => d.child(div().h(px(BRANCH_FOOT * z)).flex_shrink_0()),
                    // What is wrong with what was entered (the branch's
                    // name, `open`'s path), Fleet's red circle before it.
                    Some(error) => d.child(
                        div()
                            .h(px(BRANCH_ERROR_ROW * z))
                            .flex_shrink_0()
                            .pl(px(BRANCH_ERROR_ICON_X * z))
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .size(px(BRANCH_ERROR_ICON * z))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(theme.icon_red)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(9. * z))
                                    .line_height(px(BRANCH_ERROR_ICON * z))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(gpui::white())
                                    .child("!"),
                            )
                            .child(
                                div()
                                    .ml(px(BRANCH_ERROR_TEXT_GAP * z))
                                    .text_color(theme.text_primary)
                                    .child(error),
                            ),
                    ),
                })
                .when(!self.items.is_empty(), |d| {
                    d.child(
                        // Ten rows at most, fewer in a window too low for them.
                        div()
                            .relative()
                            .h(list_height)
                            .min_h_0()
                            .child(
                                div()
                                    .id("prompt-list")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .flex()
                                    .flex_col()
                                    .children(rows),
                            )
                            .child(popup_scrollbar(
                                "prompt-scrollbar",
                                &self.scroll,
                                &theme,
                                &m,
                            )),
                    )
                }),
        )
        .into_any_element()
    }
}

// ---- the tui skin ---------------------------------------------------------------

impl Prompt {
    /// A box under the toolbar (`docs/tui-skin.md`, Prompts): the title set
    /// into the top edge, the field as a `›` row, a rule joining the frame,
    /// the rows, and the keys in the bottom edge.
    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let bg = theme.popup_bg;
        let cols = tui_cols(PROMPT_WIDTH * m.zoom, cell, window);
        let total = self.items.len();
        let visible = total.min(PROMPT_MAX_ROWS);
        self.tui_scroll.follow(self.selected, total, visible);
        let top = self.tui_scroll.top;
        let field = self.input.clone();
        let field_rows = usize::from(field.is_some());
        // The rule between the field and the rows.
        let rule = field.is_some() && visible > 0;
        // The lines under the field: the hint, and what is wrong with the
        // name entered (a red `!` before it, for Fleet's red circle).
        let mut notes: Vec<gpui::AnyElement> = Vec::new();
        let note = || div().h(px(cell.h)).flex_shrink_0().pl(cell.cols(2)).flex();
        if let Some(hint) = self.hint() {
            notes.push(
                note()
                    .text_color(theme.text_secondary)
                    .child(hint)
                    .into_any_element(),
            );
        }
        if let Some(error) = self.error.clone() {
            notes.push(
                note()
                    .child(div().text_color(theme.icon_red).child("! "))
                    .child(div().text_color(theme.text_primary).child(error))
                    .into_any_element(),
            );
        }
        let rows = 2 + field_rows + usize::from(rule) + visible + notes.len();
        let entity = cx.entity();
        let items: Vec<gpui::AnyElement> = self
            .items
            .iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, item)| {
                let entity = entity.clone();
                tui_row(
                    ElementId::NamedInteger("prompt-row".into(), ix as u64),
                    TuiRow::text(item.clone()),
                    cols - 2,
                    ix == self.selected,
                    cell,
                    &theme,
                )
                .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.click_row(ix, cx)))
                .into_any_element()
            })
            .collect();
        let focused = field
            .as_ref()
            .is_some_and(|i| i.read(cx).is_focused(window));
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .children(
                field.map(|input| tui_input_row("›", focused, input, Vec::new(), &theme, cell)),
            )
            .children(notes)
            .when(rule, |d| d.child(div().h(px(cell.h)).flex_shrink_0()))
            .child(
                div()
                    .id("prompt-list")
                    .flex()
                    .flex_col()
                    .on_scroll(cx.listener(move |this, e, _, cx| {
                        if this.tui_scroll.wheel(e, cell, total, visible) {
                            cx.notify();
                        }
                    }))
                    .children(items),
            )
            .into_any_element();
        let hints: &[(&str, &str)] = if matches!(self.kind, PromptKind::OpenPath { .. }) {
            &[("⏎", "open"), ("⇥", "complete"), ("esc", "cancel")]
        } else if self.kind.has_field() {
            &[("⏎", "ok"), ("esc", "cancel")]
        } else {
            &[("⏎", "choose"), ("esc", "cancel")]
        };
        let close = entity.clone();
        let list_top = 1 + field_rows + usize::from(rule);
        deferred(
            div()
                .id("prompt")
                .key_context("Popup")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::up))
                .on_action(cx.listener(Self::down))
                .on_action(cx.listener(Self::confirm_action))
                .on_action(cx.listener(Self::cancel))
                .on_action(cx.listener(Self::backspace))
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |_, cx| cx.emit(PromptEvent::Cancel));
                })
                .absolute()
                .left(skin::centred_x(window.viewport_size().width, cols, cell))
                .top(cell.rows(tui_top(cell, &m)))
                .child(
                    skin::boxed(
                        cell,
                        cols,
                        rows,
                        vec![skin::title(self.kind.title(), theme.text_primary)],
                        if rule {
                            vec![1 + field_rows]
                        } else {
                            Vec::new()
                        },
                        body,
                        bg,
                        theme.border_focused,
                        &theme,
                        m,
                    )
                    .occlude()
                    .child(skin::edge_strip(
                        cell,
                        rows - 1,
                        2,
                        cols.saturating_sub(4),
                        skin::hints(hints, &theme),
                        bg,
                    ))
                    .when(visible > 0, |d| {
                        d.child(tui_scrollbar(
                            cell,
                            cols - 1,
                            list_top,
                            rows - 1,
                            top,
                            visible,
                            total,
                            &theme,
                            m,
                        ))
                    }),
                ),
        )
        .into_any_element()
    }
}
