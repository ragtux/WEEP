//! Fleet's confirm dialog (`confirm-dialog`, `alternative-confirm`): a popup
//! centred across the window at the Goto popup's height with a title, a close
//! cross, a message and a row of buttons (`button.primary.*`,
//! `button.secondary.*`, `button.dangerous.*`). The callers list the action
//! first; the row shows it last, Cancel first, as Fleet's Delete Folder and
//! Git Revert dialogs do (M10 pass, `docs/fleet-probe.md`). Enter presses the
//! focused button (the action at first), Escape and the cross cancel, the
//! arrows move between buttons, Tab and Shift+Tab also to the cross and the
//! check box in the keyboard probe's order ([`stops`]), Space presses or
//! ticks what has the focus. Used for a folder's delete, the
//! big-file question, `warn.before.quitting`, unsaved changes, Push and Revert.
//! Git Revert's (and Push's) carries Fleet's "Do not ask again" check box
//! between the message and the buttons (M10 forms, `confirm-revert.png`).

use crate::actions::{PopupBackTab, PopupCancel, PopupConfirm, PopupLeft, PopupRight, PopupTab};
use crate::input::{InputEvent, TextInput};
use crate::theme::{Metrics, Theme};
use gpui::{
    deferred, div, point, prelude::*, px, App, BoxShadow, Context, ElementId, Entity, EventEmitter,
    FocusHandle, Focusable, SharedString, Subscription, Window,
};

/// The dialog's key context beside `Popup`: where Fleet's `confirm-dialog`
/// is bound (`keymap.rs`).
pub const CONTEXT: &str = "Dialog";

gpui::actions!(dialog, [ConfirmDialogAction]);

/// The close cross in the dialog's corner (`popup.closeIcon.default`).
const CLOSE_ICON: &str = "expui/general/close";

/// What holds a dialog's keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// A button by its place in the callers' list (the action is 0).
    Button(usize),
    Close,
    Check,
}

/// Tab's order in a dialog of `buttons` buttons, with or without its close
/// cross and check box (the keyboard probe, §1): the action, the cross,
/// the check box, then the other buttons (Delete Folder: Delete, the
/// cross, Cancel; the trust dialog: Trust and Open, the check box,
/// Preview). The probe saw one more stop with no ring in Delete Folder,
/// between the cross and Cancel; what it is was not found, so WEEP has none.
fn stops(buttons: usize, close: bool, check: bool) -> Vec<Stop> {
    let mut out = Vec::new();
    if buttons > 0 {
        out.push(Stop::Button(0));
    }
    if close {
        out.push(Stop::Close);
    }
    if check {
        out.push(Stop::Check);
    }
    out.extend((1..buttons).map(Stop::Button));
    out
}

/// The stop after (`forward`) or before `at` in `order`, around the ends.
fn step_stop(order: &[Stop], at: Stop, forward: bool) -> Stop {
    let ix = order.iter().position(|s| *s == at);
    crate::list::wrap(ix, order.len(), forward)
        .map(|i| order[i])
        .unwrap_or(at)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    /// Delete Folder and `git/revert` with `git.revert.confirm` (M10 pass).
    Dangerous,
}

#[derive(Clone, Debug)]
pub struct DialogButton {
    pub label: SharedString,
    pub kind: ButtonKind,
}

impl DialogButton {
    pub fn primary(label: impl Into<SharedString>) -> DialogButton {
        DialogButton {
            label: label.into(),
            kind: ButtonKind::Primary,
        }
    }
    pub fn secondary(label: impl Into<SharedString>) -> DialogButton {
        DialogButton {
            label: label.into(),
            kind: ButtonKind::Secondary,
        }
    }
    pub fn dangerous(label: impl Into<SharedString>) -> DialogButton {
        DialogButton {
            label: label.into(),
            kind: ButtonKind::Dangerous,
        }
    }
}

#[derive(Clone, Debug)]
pub enum DialogEvent {
    /// The index of the button pressed.
    Chosen(usize),
    Cancelled,
}

pub struct ConfirmDialog {
    title: SharedString,
    message: Option<SharedString>,
    buttons: Vec<DialogButton>,
    focused: usize,
    /// What Tab has the keys on: a button (then `focused`), the cross or
    /// the check box.
    at: Stop,
    focus_handle: FocusHandle,
    /// A check box's label and whether it is ticked ("Do not ask again").
    check: Option<(SharedString, bool)>,
    /// A labelled field between the title and the buttons (Fleet's "Push
    /// to a New Remote Branch": "Branch name", M10 branch-menu lane).
    field: Option<(SharedString, Entity<TextInput>, Subscription)>,
}

impl EventEmitter<DialogEvent> for ConfirmDialog {}

impl Focusable for ConfirmDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ConfirmDialog {
    pub fn new(
        title: impl Into<SharedString>,
        message: Option<SharedString>,
        buttons: Vec<DialogButton>,
        cx: &mut Context<Self>,
    ) -> Self {
        ConfirmDialog {
            title: title.into(),
            message,
            buttons,
            focused: 0,
            at: Stop::Button(0),
            focus_handle: cx.focus_handle(),
            check: None,
            field: None,
        }
    }

    /// Adds the labelled field holding `text`; Enter in it presses the
    /// focused button, Escape cancels. The caller focuses
    /// [`ConfirmDialog::field_focus`].
    pub fn set_field(
        &mut self,
        label: impl Into<SharedString>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_text_at_end(text, cx);
            input
        });
        let subscription =
            cx.subscribe(
                &input,
                |this: &mut Self, _, event: &InputEvent, cx| match event {
                    InputEvent::Submit { .. } => this.choose(this.focused, cx),
                    InputEvent::Cancel => cx.emit(DialogEvent::Cancelled),
                    InputEvent::Changed | InputEvent::Tab { .. } => {}
                },
            );
        self.field = Some((label.into(), input, subscription));
        cx.notify();
    }

    /// The field's text ("" without one).
    pub fn field_text(&self, cx: &App) -> String {
        self.field
            .as_ref()
            .map(|(_, input, _)| input.read(cx).text().to_string())
            .unwrap_or_default()
    }

    /// The field's focus handle, when there is one.
    pub fn field_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.field
            .as_ref()
            .map(|(_, input, _)| input.read(cx).focus_handle(cx))
    }

    /// Paints the field's chars as bullets (a password's field).
    pub fn mask_field(&mut self, cx: &mut Context<Self>) {
        if let Some((_, input, _)) = &self.field {
            input.update(cx, |input, cx| {
                input.masked = true;
                cx.notify();
            });
        }
    }

    /// Adds the check box row ("Do not ask again"), unticked.
    pub fn set_check(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.check = Some((label.into(), false));
        cx.notify();
    }

    /// Adds the check box row already ticked (what the user's own setting
    /// asks for: a password's "Save in the keyring").
    pub fn set_ticked_check(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.check = Some((label.into(), true));
        cx.notify();
    }

    /// Whether the check box is ticked (false without one).
    pub fn checked(&self) -> bool {
        self.check.as_ref().is_some_and(|(_, on)| *on)
    }

    fn toggle_check(&mut self, cx: &mut Context<Self>) {
        if let Some((_, on)) = &mut self.check {
            *on = !*on;
            cx.notify();
        }
    }

    /// Whether `event` is Escape or the Cancel button.
    pub fn cancels(&self, event: &DialogEvent) -> bool {
        match event {
            DialogEvent::Chosen(ix) => self
                .buttons
                .get(*ix)
                .is_some_and(|b| b.label.as_ref() == "Cancel"),
            DialogEvent::Cancelled => true,
        }
    }

    fn choose(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.buttons.len() {
            cx.emit(DialogEvent::Chosen(ix));
        }
    }

    /// The arrows: from button to button.
    fn move_focus(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.buttons.len() as isize;
        if n > 0 {
            self.focused = ((self.focused as isize + delta).rem_euclid(n)) as usize;
            self.at = Stop::Button(self.focused);
            cx.notify();
        }
    }

    /// Tab and Shift+Tab: through [`stops`] (the tui skin's box has no
    /// cross).
    fn tab_stop(&mut self, forward: bool, cx: &mut Context<Self>) {
        let tui = crate::skin::Skin::current(cx) == crate::skin::Skin::Tui;
        let order = stops(self.buttons.len(), !tui, self.check.is_some());
        self.at = step_stop(&order, self.at, forward);
        if let Stop::Button(ix) = self.at {
            self.focused = ix;
        }
        cx.notify();
    }

    /// Enter or Space on what has the focus.
    fn press(&mut self, cx: &mut Context<Self>) {
        match self.at {
            Stop::Button(ix) => self.choose(ix, cx),
            Stop::Close => cx.emit(DialogEvent::Cancelled),
            Stop::Check => self.toggle_check(cx),
        }
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        // With a field the keys are its: Enter presses the focused button.
        if self.field.is_some() {
            self.choose(self.focused, cx);
        } else {
            self.press(cx);
        }
    }

    /// Space (Fleet's `select` and `toggle`, `focus_cycle::Press`).
    fn space(&mut self, _: &crate::focus_cycle::Press, _: &mut Window, cx: &mut Context<Self>) {
        self.press(cx);
    }
    /// Fleet's `confirm-dialog` (Ctrl+Enter): the dialog's action, whatever
    /// holds the focus, even Cancel (the keyboard probe deleted a folder so).
    fn confirm_dialog(&mut self, _: &ConfirmDialogAction, _: &mut Window, cx: &mut Context<Self>) {
        self.choose(0, cx);
    }
    fn cancel(&mut self, _: &PopupCancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DialogEvent::Cancelled);
    }
    // The row is the list reversed, so Left goes to the next index.
    fn left(&mut self, _: &PopupLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_focus(1, cx);
    }
    fn right(&mut self, _: &PopupRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_focus(-1, cx);
    }
    fn tab(&mut self, _: &PopupTab, _: &mut Window, cx: &mut Context<Self>) {
        self.tab_stop(true, cx);
    }
    fn back_tab(&mut self, _: &PopupBackTab, _: &mut Window, cx: &mut Context<Self>) {
        self.tab_stop(false, cx);
    }

    /// The root's key context: Space presses a stop unless a field has the
    /// keys (`focus_cycle::STOP`'s `Press`).
    fn key_context(&self) -> gpui::KeyContext {
        let stop = if self.field.is_some() {
            ""
        } else {
            crate::focus_cycle::STOP
        };
        gpui::KeyContext::parse(&format!("Popup {CONTEXT} {stop}")).unwrap_or_default()
    }
}

/// A Fleet button: 24 tall, `button.<kind>.*` colours; holding the keyboard
/// focus, a 1 px `button.<kind>.focusBorder` inside and a 2 px
/// `button.<kind>.focusOutline` ring outside (batch 2 measured the secondary
/// one, the M10 pass the dangerous one: `#18191B` inside a `#D73251` ring).
pub fn button(
    id: impl Into<ElementId>,
    label: SharedString,
    kind: ButtonKind,
    focused: bool,
    theme: &Theme,
    m: &Metrics,
) -> gpui::Stateful<gpui::Div> {
    let (bg, bg_hovered, text, border, focus_border, focus_outline) = match kind {
        ButtonKind::Primary => (
            theme.button_primary_bg,
            theme.button_primary_bg_hovered,
            theme.button_primary_text,
            gpui::transparent_black(),
            theme.button_primary_focus_border,
            theme.button_primary_focus_outline,
        ),
        ButtonKind::Secondary => (
            theme.button_secondary_bg,
            theme.button_secondary_bg_hovered,
            theme.button_secondary_text,
            theme.button_secondary_border,
            theme.button_secondary_focus_border,
            theme.button_secondary_focus_outline,
        ),
        ButtonKind::Dangerous => (
            theme.button_dangerous_bg,
            theme.button_dangerous_bg_hovered,
            theme.button_dangerous_text,
            gpui::transparent_black(),
            theme.button_dangerous_focus_border,
            theme.button_dangerous_focus_outline,
        ),
    };
    div()
        .id(id)
        .h(px(m.button_height))
        .px(px(m.text_button_pad_x + m.button_pad_x))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(m.button_radius))
        .cursor_pointer()
        .bg(bg)
        .text_color(text)
        .border_1()
        .border_color(if focused { focus_border } else { border })
        .when(focused, |d| {
            d.relative().child(focus_ring(
                px(1.),
                m.focus_outline,
                m.button_radius,
                focus_outline,
            ))
        })
        .hover(move |s| s.bg(bg_hovered))
        .whitespace_nowrap()
        .child(label)
}

/// Fleet's check box in a dialog (`confirm-revert.png`): 14 px, radius 3
/// (estimate), `checkbox.off.background.default` inside a 1 px
/// `checkbox.off.border.default`; ticked, `checkbox.on.background.default`
/// with the check in `checkbox.icon.default`.
pub fn check_box(on: bool, theme: &Theme, m: &Metrics) -> gpui::Div {
    div()
        .size(px(m.dialog_checkbox))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3. * m.zoom))
        .map(|d| {
            if on {
                d.bg(theme.checkbox_on_bg).child(crate::assets::icon(
                    "weep/check",
                    m.dialog_checkbox - 2. * m.zoom,
                    theme.checkbox_icon,
                ))
            } else {
                d.bg(theme.checkbox_off_bg)
                    .border_1()
                    .border_color(theme.checkbox_off_border)
            }
        })
}

/// Fleet's focus ring: `width` px of `color` just outside an element's
/// border box, for an element whose border is `border` wide and whose corners
/// are `radius`; put it in the (relatively positioned) element as a child.
/// A box shadow with no blur would say the same, but gpui's wgpu renderer
/// (Linux, Windows) paints such a shadow with no alpha at all: the shader
/// integrates the blur over a range of zero (M10 pass).
pub fn focus_ring(border: gpui::Pixels, width: f32, radius: f32, color: gpui::Hsla) -> gpui::Div {
    div()
        .absolute()
        .top(-border - px(width))
        .left(-border - px(width))
        .right(-border - px(width))
        .bottom(-border - px(width))
        .border(px(width))
        .border_color(color)
        .rounded(px(radius + width))
}

/// A button in the tui skin: `skin::button`'s `[ Label ]`, a dangerous one
/// filled with `button.dangerous.*`, and the one holding the keyboard focus
/// filled as a focused list row (when it is not filled already).
pub fn tui_button(
    id: impl Into<ElementId>,
    label: &str,
    kind: ButtonKind,
    focused: bool,
    theme: &Theme,
    cell: crate::skin::Cell,
) -> gpui::Stateful<gpui::Div> {
    let b = crate::skin::button(id, label, kind == ButtonKind::Primary, theme, cell);
    match kind {
        ButtonKind::Dangerous => {
            let hovered = theme.button_dangerous_bg_hovered;
            b.bg(theme.button_dangerous_bg)
                .text_color(theme.button_dangerous_text)
                .hover(move |s| s.bg(hovered))
        }
        ButtonKind::Secondary if focused => b
            .bg(theme.list_bg_focused)
            .text_color(theme.list_text_focused),
        _ => b,
    }
}

impl ConfirmDialog {
    /// The dialog in the tui skin: a box centred on the window's grid, the
    /// title set into its top edge, the message wrapped on the grid, a blank
    /// row and the buttons right-aligned.
    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        use crate::skin::{self, Cell};
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let entity = cx.entity();
        let viewport = window.viewport_size();
        let win_cols = Cell::fit(viewport.width, cell.w);
        let win_rows = Cell::fit(viewport.height, cell.h);
        let labels: Vec<String> = self.buttons.iter().map(|b| b.label.to_string()).collect();
        let buttons_cols: usize = labels.iter().map(|l| Cell::text_cols(l) + 4).sum::<usize>()
            + labels.len().saturating_sub(1);
        let title_cols = Cell::text_cols(&self.title) + 2;
        let message_cols = self
            .message
            .as_ref()
            .map(|t| t.lines().map(Cell::text_cols).max().unwrap_or(0))
            .unwrap_or(0);
        // Inner: one cell of margin each side of the text and the buttons.
        let want = (buttons_cols.max(title_cols + 2).max(message_cols) + 2).max(40);
        let cols = (want.min(64) + 2).min(win_cols.saturating_sub(2)).max(8);
        let text_cols = cols.saturating_sub(4).max(1);
        let lines: Vec<String> = self
            .message
            .as_ref()
            .map(|t| skin::wrap(t, text_cols))
            .unwrap_or_default();
        // Frame, blank, message, blank, [label, field, blank,] [check,
        // blank,] buttons, frame.
        let rows = 2
            + 1
            + lines.len()
            + usize::from(!lines.is_empty())
            + 3 * usize::from(self.field.is_some())
            + 2 * usize::from(self.check.is_some())
            + 1
            + 1;
        let field_rows = self.field.as_ref().map(|(label, input, _)| {
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(cell.h))
                        .pl(px(cell.w))
                        .whitespace_nowrap()
                        .text_color(theme.text_secondary)
                        .child(label.clone()),
                )
                .child(div().h(px(cell.h)).mx(px(cell.w)).child(input.clone()))
                .child(div().h(px(cell.h)))
        });
        let check_focused = self.at == Stop::Check;
        let check_row = self.check.as_ref().map(|(label, on)| {
            let entity = entity.clone();
            let row = div()
                .id("dialog-check")
                .h(px(cell.h))
                .flex_shrink_0()
                .pl(px(cell.w))
                .whitespace_nowrap()
                .cursor_pointer()
                .text_color(theme.popup_text)
                .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.toggle_check(cx)))
                .child(SharedString::from(format!(
                    "{} {label}",
                    skin::checkbox(*on)
                )));
            crate::focus_cycle::tui_fill(row, check_focused, &theme)
        });
        let left = cell.cols(win_cols.saturating_sub(cols) / 2);
        let top = cell.rows(win_rows.saturating_sub(rows) / 2);
        // Cancel first, the action last, as the Fleet skin's row (and the
        // arrows' direction) has them: the callers' list reversed.
        let buttons = self.buttons.iter().enumerate().rev().map(|(ix, b)| {
            let entity = entity.clone();
            tui_button(
                ElementId::NamedInteger("dialog-button".into(), ix as u64),
                &b.label,
                b.kind,
                self.at == Stop::Button(ix),
                &theme,
                cell,
            )
            .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.choose(ix, cx)))
        });
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().h(px(cell.h)).flex_shrink_0())
            .children(lines.into_iter().map(|l| {
                div()
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .pl(px(cell.w))
                    .whitespace_nowrap()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(l))
            }))
            .when(self.message.is_some(), |d| {
                d.child(div().h(px(cell.h)).flex_shrink_0())
            })
            .children(field_rows)
            .when_some(check_row, |d, row| {
                d.child(row).child(div().h(px(cell.h)).flex_shrink_0())
            })
            .child(
                div()
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .pr(px(cell.w))
                    .flex()
                    .justify_end()
                    .gap(px(cell.w))
                    .children(buttons),
            )
            .into_any_element();
        let frame = skin::boxed(
            cell,
            cols,
            rows,
            vec![skin::title(self.title.clone(), theme.popup_text)],
            Vec::new(),
            body,
            theme.popup_bg,
            theme.border_focused,
            &theme,
            m,
        )
        .absolute()
        .left(left)
        .top(top)
        .text_color(theme.popup_text);
        deferred(
            div()
                .id("confirm-dialog")
                .key_context(self.key_context())
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::space))
                .on_action(cx.listener(Self::confirm_dialog))
                .on_action(cx.listener(Self::confirm))
                .on_action(cx.listener(Self::cancel))
                .on_action(cx.listener(Self::left))
                .on_action(cx.listener(Self::right))
                .on_action(cx.listener(Self::tab))
                .on_action(cx.listener(Self::back_tab))
                .occlude()
                .absolute()
                .inset_0()
                .child(frame),
        )
        .into_any_element()
    }
}

impl Render for ConfirmDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The keys of a dialog with a field are the field's. A click beside
        // it (the check box, the dialog's own ground) gave the focus to the
        // dialog: typing went nowhere and Enter sent the field as it was.
        if let Some(field) = self.field_focus(cx) {
            if self.focus_handle.is_focused(window) {
                field.focus(window, cx);
            }
        }
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        // Cancel first, the action last: the callers' list reversed.
        let buttons = self.buttons.iter().enumerate().rev().map(|(ix, b)| {
            let entity = entity.clone();
            // With a field the keys are in it: no button shows the focus
            // (more-05), though Enter presses the action.
            let focused = self.at == Stop::Button(ix) && self.field.is_none();
            button(
                ElementId::NamedInteger("dialog-button".into(), ix as u64),
                b.label.clone(),
                b.kind,
                focused,
                &theme,
                &m,
            )
            .px(px(m.dialog_button_pad_x))
            .min_w(px(m.dialog_button_min_width))
            .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.choose(ix, cx)))
        });
        let closing = entity.clone();
        let close_focused = self.at == Stop::Close && self.field.is_none();
        let check_focused = self.at == Stop::Check && self.field.is_none();
        let close = div()
            .id("dialog-close")
            .size(px(m.dialog_close_box))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(move |_, _, cx| closing.update(cx, |_, cx| cx.emit(DialogEvent::Cancelled)))
            .child(crate::assets::icon(
                CLOSE_ICON,
                m.icon_size,
                theme.popup_close_icon,
            ));
        // The cross's place is its holder's, so the ring's own place
        // (relative) leaves it where it is.
        let close = div()
            .absolute()
            .top(px(m.dialog_pad))
            .right(px(m.dialog_pad))
            .child(crate::focus_cycle::ring(
                close,
                close_focused,
                m.button_radius,
                &theme,
                &m,
            ));
        deferred(
            div()
                .id("confirm-dialog")
                .key_context(self.key_context())
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::space))
                .on_action(cx.listener(Self::confirm_dialog))
                .on_action(cx.listener(Self::confirm))
                .on_action(cx.listener(Self::cancel))
                .on_action(cx.listener(Self::left))
                .on_action(cx.listener(Self::right))
                .on_action(cx.listener(Self::tab))
                .on_action(cx.listener(Self::back_tab))
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_start()
                .justify_center()
                .pt(px(m.dialog_top))
                .font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .text_color(theme.popup_text)
                .child(
                    div()
                        .relative()
                        .w(px(m.dialog_width))
                        .p(px(m.dialog_pad))
                        .flex()
                        .flex_col()
                        .rounded(px(m.dialog_radius))
                        .border_1()
                        .border_color(theme.popup_border)
                        .bg(theme.popup_bg)
                        .shadow(vec![BoxShadow {
                            color: theme.shadow_medium,
                            offset: point(px(0.), px(m.popup_shadow_offset_y)),
                            blur_radius: px(m.popup_shadow_blur),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                        .child(
                            div()
                                .h(px(m.dialog_title_line))
                                .flex()
                                .items_center()
                                .pr(px(m.dialog_close_box))
                                .text_size(px(m.dialog_title_font))
                                .child(self.title.clone()),
                        )
                        .child(close)
                        .children(self.message.clone().map(|message| {
                            div()
                                .mt(px(m.dialog_title_gap))
                                .line_height(px(m.dialog_message_line))
                                .child(message)
                        }))
                        .children(self.field.as_ref().map(|(label, input, _)| {
                            // more-05: "Branch name" 11 under the title on a
                            // 16 px line, the 24 px field 8 under it with the
                            // focus border and outline of Fleet's fields.
                            div()
                                .mt(px(m.dialog_title_gap))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .line_height(px(m.dialog_message_line))
                                        .child(label.clone()),
                                )
                                .child(
                                    div()
                                        .mt(px(m.dialog_field_gap - m.focus_outline))
                                        .mx(px(-m.focus_outline))
                                        .p(px(m.focus_outline))
                                        .rounded(px(m.input_radius + m.focus_outline))
                                        .bg(theme.input_focus_outline)
                                        .child(
                                            div()
                                                .h(px(m.popup_field_height))
                                                .px(px(m.filter_menu_field_pad_x))
                                                .flex()
                                                .items_center()
                                                .rounded(px(m.input_radius))
                                                .bg(theme.popup_bg.blend(theme.input_bg))
                                                .border_1()
                                                .border_color(theme.input_focus_border)
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .h_full()
                                                        .child(input.clone()),
                                                ),
                                        ),
                                )
                        }))
                        .children(self.check.clone().map(|(label, on)| {
                            let entity = entity.clone();
                            div()
                                .id("dialog-check")
                                .mt(px(m.dialog_check_top))
                                .h(px(m.dialog_check_row))
                                .flex()
                                .items_center()
                                .gap(px(m.dialog_check_gap))
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    entity.update(cx, |this, cx| this.toggle_check(cx))
                                })
                                .child(crate::focus_cycle::check_ring(
                                    check_box(on, &theme, &m),
                                    check_focused,
                                    on,
                                    3. * m.zoom,
                                    &theme,
                                    &m,
                                ))
                                .child(label)
                        }))
                        .child(
                            div()
                                .mt(px(m.dialog_buttons_gap))
                                .flex()
                                .justify_end()
                                .gap(px(m.dialog_button_gap))
                                .children(buttons),
                        ),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_goes_as_the_probe_saw() {
        // Delete Folder: Delete, the cross, Cancel, around.
        let order = stops(2, true, false);
        assert_eq!(order, vec![Stop::Button(0), Stop::Close, Stop::Button(1)]);
        assert_eq!(step_stop(&order, Stop::Button(0), true), Stop::Close);
        assert_eq!(step_stop(&order, Stop::Close, true), Stop::Button(1));
        assert_eq!(step_stop(&order, Stop::Button(1), true), Stop::Button(0));
        assert_eq!(step_stop(&order, Stop::Button(0), false), Stop::Button(1));
        // The trust dialog: the action, the check box, the other button.
        let order = stops(2, false, true);
        assert_eq!(order, vec![Stop::Button(0), Stop::Check, Stop::Button(1)]);
        // Both.
        assert_eq!(
            stops(3, true, true),
            vec![
                Stop::Button(0),
                Stop::Close,
                Stop::Check,
                Stop::Button(1),
                Stop::Button(2)
            ]
        );
    }
}
