//! Notifications: what WEEP would otherwise print to stderr (a save that
//! failed, a file that could not be created) shown the way Fleet shows it,
//! as a toast under the toolbar's bell, in the popup's colours and the
//! Notifications popup's width (M10 pass: Fleet's `toast.*` keys colour the
//! `showShortcuts` pill, not this), and as a card in the Notifications popup
//! until cleared. An error's toast stays until closed, as Fleet's did; the
//! others leave after `TOAST_MS` (estimate).
//!
//! M10 forms (the search-forms lane, `notifications-fleet-fade-*`): a card
//! is unread until the popup has been open `NOTIFICATION_READ_MS`: filled
//! with `notification.background.unread` and a 4 px `icon.background.red`
//! dot before its time ("17:08", `notification.text.secondary`); read, it
//! has no fill and no dot, and the bell's count badge goes with it. The
//! header's crossed bell is "Mute All Notifications": the toolbar's bell is
//! then crossed too and no toast shows (WEEP keeps the cards).

use crate::assets::icon;
use crate::skin::{self, Cell, Skin};
use crate::theme::{metrics::TOAST_MS, Metrics, Theme};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, BoxShadow, Context, ElementId, Entity,
    EventEmitter, FocusHandle, FontWeight, SharedString, Window,
};
use std::collections::HashMap;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    /// Fleet's `banner.*` colours ("File has been changed on disk") are an M3
    /// follow-up; nothing raises a warning yet.
    #[allow(dead_code)]
    Warning,
    Error,
    /// Something done, with Fleet's green check ("Checked out feature
    /// successfully", the git probe's branch-11).
    Success,
}

impl Level {
    fn icon(self) -> &'static str {
        match self {
            Level::Info => "expui/status/info",
            Level::Warning => "expui/status/warning",
            Level::Error => "expui/status/error",
            Level::Success => "expui/status/success",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Notification {
    pub id: u64,
    pub level: Level,
    pub title: SharedString,
    pub message: Option<SharedString>,
    pub read: bool,
    /// When it came (unix seconds): the card's time.
    pub time: i64,
    /// A link under the text ("Restore" after a branch's Delete, M10
    /// branch-menu lane); a click runs it and the notification goes.
    pub link: Option<NotificationLink>,
}

/// What a notification's link runs.
pub type LinkFn = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// A notification's link: its words and what it runs.
#[derive(Clone)]
pub struct NotificationLink {
    pub label: SharedString,
    pub run: LinkFn,
}

impl std::fmt::Debug for NotificationLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("NotificationLink")
            .field(&self.label)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub enum NotificationsEvent {
    Changed,
}

pub struct Notifications {
    /// Newest first.
    items: Vec<Notification>,
    /// The ids still showing as toasts.
    toasts: Vec<u64>,
    next_id: u64,
    /// "Mute All Notifications": no toasts (the popup's crossed bell).
    muted: bool,
    /// The Fleet skin's list, in the tool and in the popup.
    scroll: gpui::ScrollHandle,
    /// The cards' stops in the open popup (`focus_cycle.rs`): each card's
    /// link and close cross, by the notification's id and `LINK`/`CLOSE`.
    stops: HashMap<(u64, u8), FocusHandle>,
    /// The popup's own focus: a pressed stop hands it the focus before its
    /// card goes, so the popup stays open (it closes when the focus
    /// leaves it).
    pub home: Option<FocusHandle>,
    /// The popup header's buttons as stops: mute, settings, clear.
    header: Vec<FocusHandle>,
}

/// The popup header's buttons, by their place in [`Notifications::header`].
pub const MUTE: usize = 0;
pub const SETTINGS: usize = 1;
pub const CLEAR: usize = 2;

const LINK: u8 = 0;
const CLOSE: u8 = 1;

impl EventEmitter<NotificationsEvent> for Notifications {}

impl Default for Notifications {
    fn default() -> Self {
        Self::new()
    }
}

impl Notifications {
    pub fn new() -> Self {
        Notifications {
            items: Vec::new(),
            toasts: Vec::new(),
            next_id: 1,
            muted: false,
            scroll: gpui::ScrollHandle::new(),
            stops: HashMap::new(),
            home: None,
            header: Vec::new(),
        }
    }

    /// Adds a notification: a toast for `TOAST_MS`, a row until cleared.
    pub fn push(
        &mut self,
        level: Level,
        title: impl Into<SharedString>,
        message: Option<String>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.items.insert(
            0,
            Notification {
                id,
                level,
                title: title.into(),
                message: message.map(Into::into),
                read: false,
                time: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64),
                link: None,
            },
        );
        if !self.muted {
            self.toasts.push(id);
        }
        if level != Level::Error && !self.muted {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(TOAST_MS))
                    .await;
                let _ = this.update(cx, |this, cx| this.dismiss_toast(id, cx));
            })
            .detach();
        }
        cx.emit(NotificationsEvent::Changed);
        cx.notify();
        id
    }

    /// A notification with a link under its title (Fleet's "Deleted branch
    /// 'x'" with "Restore", `fleet-shots/branch-menu/more-11`).
    pub fn push_with_link(
        &mut self,
        level: Level,
        title: impl Into<SharedString>,
        link: (SharedString, LinkFn),
        cx: &mut Context<Self>,
    ) -> u64 {
        self.push_linked(level, title, None, link, cx)
    }

    /// The same with a text between the title and the link (M11: a missing
    /// language server, what was looked for and the install's link).
    pub fn push_linked(
        &mut self,
        level: Level,
        title: impl Into<SharedString>,
        message: Option<String>,
        link: (SharedString, LinkFn),
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.push(level, title, message, cx);
        if let Some(n) = self.items.iter_mut().find(|n| n.id == id) {
            n.link = Some(NotificationLink {
                label: link.0,
                run: link.1,
            });
        }
        id
    }

    /// The cards' stops in Tab's order, newest card first: its link, then
    /// its close cross. Made on first asking; a gone card's are dropped.
    pub fn card_stops(&mut self, cx: &mut Context<Self>) -> Vec<FocusHandle> {
        let ids: Vec<(u64, bool)> = self
            .items
            .iter()
            .map(|n| (n.id, n.link.is_some()))
            .collect();
        self.stops
            .retain(|(id, _), _| ids.iter().any(|(i, _)| i == id));
        let mut out = Vec::new();
        for (id, link) in ids {
            if link {
                let h = self
                    .stops
                    .entry((id, LINK))
                    .or_insert_with(|| cx.focus_handle());
                out.push(h.clone());
            }
            let h = self
                .stops
                .entry((id, CLOSE))
                .or_insert_with(|| cx.focus_handle());
            out.push(h.clone());
        }
        out
    }

    /// The open popup's stops in Tab's order: the header's buttons (the
    /// tui skin's box has no mute), then the cards'.
    pub fn popup_stops(&mut self, tui: bool, cx: &mut Context<Self>) -> Vec<FocusHandle> {
        self.header_stops(cx);
        let skip = usize::from(tui);
        let mut out: Vec<FocusHandle> = self.header[skip..].to_vec();
        out.extend(self.card_stops(cx));
        out
    }

    fn header_stops(&mut self, cx: &mut Context<Self>) {
        while self.header.len() < 3 {
            self.header.push(cx.focus_handle());
        }
    }

    /// Header button `ix`'s stop with whether it holds the focus.
    pub fn header_stop(&self, ix: usize, window: &Window) -> Option<(FocusHandle, bool)> {
        let handle = self.header.get(ix)?;
        Some((handle.clone(), handle.is_focused(window)))
    }

    /// Card `id`'s stop `kind` with whether it holds the focus.
    fn stop(&self, id: u64, kind: u8, window: &Window) -> Option<(FocusHandle, bool)> {
        let handle = self.stops.get(&(id, kind))?;
        Some((handle.clone(), handle.is_focused(window)))
    }

    /// The toasts go: the open popup shows them as its cards.
    pub fn dismiss_toasts(&mut self, cx: &mut Context<Self>) {
        if !self.toasts.is_empty() {
            self.toasts.clear();
            cx.notify();
        }
    }

    pub fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(ix) = self.toasts.iter().position(|t| *t == id) {
            self.toasts.remove(ix);
            cx.notify();
        }
    }

    pub fn remove(&mut self, id: u64, cx: &mut Context<Self>) {
        self.items.retain(|n| n.id != id);
        self.toasts.retain(|t| *t != id);
        cx.emit(NotificationsEvent::Changed);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.items.clear();
        self.toasts.clear();
        cx.emit(NotificationsEvent::Changed);
        cx.notify();
    }

    /// Opening the tool reads everything.
    pub fn mark_all_read(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        for n in &mut self.items {
            changed |= !n.read;
            n.read = true;
        }
        if changed {
            cx.emit(NotificationsEvent::Changed);
            cx.notify();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    /// The mute as `layout.json` kept it (M10), before anything shows.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// The popup's crossed bell: mute (the toasts showing go) or unmute.
    pub fn toggle_muted(&mut self, cx: &mut Context<Self>) {
        self.muted = !self.muted;
        if self.muted {
            self.toasts.clear();
        }
        cx.emit(NotificationsEvent::Changed);
        cx.notify();
    }

    pub fn unread(&self) -> usize {
        self.items.iter().filter(|n| !n.read).count()
    }

    fn level_color(level: Level, theme: &Theme) -> gpui::Hsla {
        match level {
            Level::Info => theme.icon_secondary,
            Level::Warning => theme.warning,
            Level::Error => theme.icon_red,
            Level::Success => theme.icon_green,
        }
    }

    /// A notification's content as Fleet lays it in a toast and in the
    /// popup's cards (M10 pass): the level's 16 px icon on the first line,
    /// 8 to the text; the title semibold, at most two lines; the message in
    /// the same colour, at most three, on a box reaching 4 px left of and
    /// above the text and 4 under it, to the content's right edge, that the
    /// pointer washes (`notification.moreButton.background.hovered`). Lines
    /// are 18 apart.
    #[allow(clippy::too_many_arguments)]
    fn content(
        n: &Notification,
        theme: &Theme,
        m: &Metrics,
        group: &'static str,
        close: impl IntoElement,
        title_reserve: f32,
        entity: &Entity<Notifications>,
        link_stop: Option<(FocusHandle, bool)>,
    ) -> gpui::Div {
        let hovered = theme.notification_bg_unread;
        // more-11: "Restore" in `link.text.default` at the title's left,
        // its line 10.5 under the title's.
        let link = n.link.clone().map(|link| {
            let id = n.id;
            let run = link.run.clone();
            let el = div()
                .id(ElementId::NamedInteger("notification-link".into(), id))
                .mt(px(m.notification_link_gap))
                .text_color(theme.link)
                .cursor_pointer()
                .child(link.label.clone())
                .on_click({
                    let entity = entity.clone();
                    move |_, window, cx| {
                        (link.run)(window, cx);
                        entity.update(cx, |n, cx| n.remove(id, cx));
                    }
                });
            match link_stop {
                // Enter or Space on the focused link (an Install) runs it.
                Some((handle, focused)) => {
                    let entity = entity.clone();
                    let el = crate::focus_cycle::stop(el, &handle, move |window, cx| {
                        run(window, cx);
                        Self::go_home(&entity, window, cx);
                        entity.update(cx, |n, cx| n.remove(id, cx));
                    });
                    // Its own width, so the ring hugs the words.
                    div()
                        .flex()
                        .child(crate::focus_cycle::ring(
                            el,
                            focused,
                            m.button_radius,
                            theme,
                            m,
                        ))
                        .into_any_element()
                }
                None => el.into_any_element(),
            }
        });
        div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(m.notification_icon_gap))
            .line_height(px(m.notification_line))
            .text_color(theme.notification_text)
            .child(
                div()
                    .h(px(m.notification_line))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .child(icon(
                        n.level.icon(),
                        m.icon_size,
                        Self::level_color(n.level, theme),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .pr(px(title_reserve))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(n.title.clone()),
                    )
                    .children(n.message.clone().map(|msg| {
                        div()
                            .ml(px(-m.notification_message_pad))
                            .mt(px(-m.notification_message_pad))
                            .p(px(m.notification_message_pad))
                            .rounded(px(m.button_radius))
                            .line_clamp(3)
                            .group_hover(group, move |s| s.bg(hovered))
                            .child(msg)
                    }))
                    .children(link),
            )
            .child(div().absolute().top(px(0.)).right(px(0.)).child(close))
    }

    fn close_button(
        id: ElementId,
        group: &'static str,
        theme: &Theme,
        m: &Metrics,
        on: impl Fn(&mut Window, &mut App) + 'static,
        stop: Option<(FocusHandle, bool)>,
    ) -> impl IntoElement {
        let on = std::rc::Rc::new(on);
        let click = on.clone();
        let focused = stop.as_ref().is_some_and(|s| s.1);
        let el = div()
            .id(id)
            .size(px(m.icon_size))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3. * m.zoom))
            .cursor_pointer()
            // Shown under the pointer, and while it holds the focus.
            .when(!focused, |d| d.invisible())
            .group_hover(group, |s| s.visible())
            .hover(|s| s.bg(theme.ghost_hovered))
            .on_click(move |_, window, cx| click(window, cx))
            .child(icon(
                "expui/general/close",
                m.icon_size,
                theme.popup_close_icon,
            ));
        match stop {
            Some((handle, focused)) => {
                let el = crate::focus_cycle::stop(el, &handle, move |window, cx| on(window, cx));
                crate::focus_cycle::ring(el, focused, 3. * m.zoom, theme, m).into_any_element()
            }
            None => el.into_any_element(),
        }
    }

    /// Hands the focus to the popup before a pressed stop's card goes.
    fn go_home(entity: &Entity<Notifications>, window: &mut Window, cx: &mut App) {
        if let Some(home) = entity.read(cx).home.clone() {
            home.focus(window, cx);
        }
    }

    /// A card in the Notifications popup (M10 pass): inset 6 from the popup's
    /// sides and from the header's separator, radius 8 (estimate), the content
    /// as in a toast. Unread, it is filled with `notification.background.unread`
    /// (`#2E2F32` over the popup) and has the red dot; read, neither (M10
    /// forms: the `#2C2D30` the probe pass saw was the fill fading out). The
    /// time is at the right of the title's first line, 6 from the card's
    /// edge, the dot's right edge 42 from it; on hover the close cross takes
    /// their place (estimate).
    fn render_row(
        &self,
        n: &Notification,
        theme: &Theme,
        m: &Metrics,
        entity: &Entity<Notifications>,
        window: &Window,
    ) -> impl IntoElement {
        let id = n.id;
        let removing = entity.clone();
        let close_stop = self.stop(id, CLOSE, window);
        let close_focused = close_stop.as_ref().is_some_and(|s| s.1);
        let close = Self::close_button(
            ElementId::NamedInteger("notification-close".into(), id),
            "notification",
            theme,
            m,
            move |window, cx| {
                Self::go_home(&removing, window, cx);
                removing.update(cx, |this, cx| this.remove(id, cx))
            },
            close_stop,
        );
        let offset = weep_history::local_offset(n.time);
        // The time right-aligned, the dot at a column of its own (it stayed
        // put under times of different widths).
        let meta = |right: f32| {
            div()
                .absolute()
                .top(px(m.notification_card_pad_top))
                .right(px(right))
                .h(px(m.notification_line))
                .flex()
                .items_center()
                .when(close_focused, |d| d.invisible())
                .group_hover("notification", |s| s.invisible())
        };
        let time = meta(m.notification_meta_right).child(
            div()
                .text_size(px(m.notification_time_font))
                .text_color(theme.notification_text_secondary)
                .child(SharedString::from(clock(n.time, offset))),
        );
        let dot = (!n.read).then(|| {
            meta(m.notification_dot_right).child(
                div()
                    .size(px(m.notification_dot))
                    .rounded_full()
                    .bg(theme.icon_red),
            )
        });
        div()
            .id(ElementId::NamedInteger("notification".into(), id))
            .group("notification")
            .flex_shrink_0()
            .relative()
            .flex_shrink_0()
            .mx(px(m.notification_card_inset))
            .mt(px(m.notification_card_inset))
            .pl(px(m.notification_pad_x))
            .pr(px(m.notification_pad_x))
            .pt(px(m.notification_card_pad_top))
            .pb(px(m.notification_pad_bottom))
            .rounded(px(m.notification_radius))
            .when(!n.read, |d| d.bg(theme.notification_bg_unread))
            .child(
                Self::content(
                    n,
                    theme,
                    m,
                    "notification",
                    close,
                    m.notification_meta_width,
                    entity,
                    self.stop(id, LINK, window),
                )
                .relative(),
            )
            .child(time)
            .children(dot)
    }

    /// The toasts, stacked down from under the toolbar's bell, the newest on
    /// top (M10 pass, an error toast on Linux): flush with the toolbar's
    /// bottom and with the Notifications popup's right edge and width, the
    /// popup's fill, border, radius and shadow, 15 px over the content, 12 at
    /// the sides, 9 under it; the close cross shows on hover.
    pub fn render_toasts(
        &self,
        theme: &Theme,
        m: &Metrics,
        entity: &Entity<Notifications>,
        cx: &App,
    ) -> Option<impl IntoElement> {
        if self.toasts.is_empty() {
            return None;
        }
        if Skin::current(cx) == Skin::Tui {
            return Some(self.render_toasts_tui(theme, m, entity, cx));
        }
        let toasts: Vec<_> = self
            .toasts
            .iter()
            .rev()
            .filter_map(|id| self.items.iter().find(|n| n.id == *id))
            .map(|n| {
                let id = n.id;
                let dismissing = entity.clone();
                let close = Self::close_button(
                    ElementId::NamedInteger("toast-close".into(), id),
                    "toast",
                    theme,
                    m,
                    move |_, cx| dismissing.update(cx, |this, cx| this.dismiss_toast(id, cx)),
                    None,
                );
                div()
                    .id(ElementId::NamedInteger("toast".into(), id))
                    .group("toast")
                    .occlude()
                    .w(px(m.notifications_width))
                    .pl(px(m.notification_pad_x))
                    .pr(px(m.notification_pad_x))
                    .pt(px(m.notification_pad_top))
                    .pb(px(m.notification_pad_bottom))
                    .rounded(px(m.popup_radius))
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
                        Self::content(n, theme, m, "toast", close, m.icon_size, entity, None)
                            .relative(),
                    )
            })
            .collect();
        Some(
            div()
                .absolute()
                .right(px(m.notifications_right))
                .top(px(m.toolbar_height + m.notifications_top_gap))
                .flex()
                .flex_col()
                .gap(px(m.toast_gap))
                .font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .children(toasts)
                .into_any_element(),
        )
    }

    /// The toasts in the tui skin: boxes stacked up from above the status
    /// bar at the window's right, on whole cells: a `▌` in the level's colour
    /// before the title, the message wrapped on the grid.
    fn render_toasts_tui(
        &self,
        theme: &Theme,
        m: &Metrics,
        entity: &Entity<Notifications>,
        cx: &App,
    ) -> AnyElement {
        let cell = Cell::current(cx);
        let cols = ((m.toast_width / cell.w).round() as usize).max(16);
        type Toast = (
            Level,
            SharedString,
            Vec<String>,
            Option<(u64, NotificationLink)>,
        );
        let toasts: Vec<Toast> = self
            .toasts
            .iter()
            .rev()
            .filter_map(|id| self.items.iter().find(|n| n.id == *id))
            .map(|n| {
                let lines = n
                    .message
                    .as_ref()
                    .map(|t| skin::wrap(t, cols.saturating_sub(5)))
                    .unwrap_or_default();
                let link = n.link.clone().map(|l| (n.id, l));
                (n.level, n.title.clone(), lines, link)
            })
            .collect();
        let entity = entity.clone();
        let theme = theme.clone();
        let m = *m;
        skin::with_window(move |window, _| {
            let viewport = window.viewport_size();
            let win_cols = Cell::fit(viewport.width, cell.w);
            let win_rows = Cell::fit(viewport.height, cell.h);
            let cols = cols.min(win_cols.saturating_sub(2)).max(6);
            let total: usize = toasts
                .iter()
                .map(|(_, _, l, link)| 3 + l.len() + usize::from(link.is_some()))
                .sum();
            let top = win_rows.saturating_sub(2 + total);
            let boxes = toasts.into_iter().map(|(level, title, lines, link)| {
                let rows = 3 + lines.len() + usize::from(link.is_some());
                // The link on a row of its own under the text, in
                // `link.text.default` (the branch menu's "Restore").
                let link_row = link.map(|(id, link)| {
                    let entity = entity.clone();
                    div()
                        .id(ElementId::NamedInteger("toast-link".into(), id))
                        .h(px(cell.h))
                        .pl(cell.cols(2))
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .text_color(theme.link)
                        .child(link.label.clone())
                        .on_click(move |_, window, cx| {
                            (link.run)(window, cx);
                            entity.update(cx, |n, cx| n.remove(id, cx));
                        })
                });
                let body = div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(cell.h))
                            .flex()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .w(cell.cols(2))
                                    .flex_shrink_0()
                                    .text_color(Self::tui_level_color(level, &theme))
                                    .child("▌"),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.popup_text)
                                    .child(title),
                            ),
                    )
                    .children(lines.into_iter().map(|l| {
                        div()
                            .h(px(cell.h))
                            .pl(cell.cols(2))
                            .whitespace_nowrap()
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(l))
                    }))
                    .children(link_row)
                    .into_any_element();
                skin::boxed(
                    cell,
                    cols,
                    rows,
                    Vec::new(),
                    Vec::new(),
                    body,
                    // M10: the popup's fill, as the Fleet skin's toasts
                    // have: Fleet's `toast.background` is a tint
                    // (`LightTint_69`), so what was under the toast showed
                    // through it (and, laid on the island, it was too light
                    // for the toast's text).
                    theme.popup_bg,
                    theme.border,
                    &theme,
                    m,
                )
            });
            div()
                .absolute()
                .left(cell.cols(win_cols.saturating_sub(cols + 2)))
                .top(cell.rows(top))
                .flex()
                .flex_col()
                .children(boxes)
                .into_any_element()
        })
        .into_any_element()
    }

    /// The tui skin's colour for a level's mark (`docs/tui-skin.md`).
    fn tui_level_color(level: Level, theme: &Theme) -> gpui::Hsla {
        match level {
            Level::Info => theme.icon_blue,
            Level::Warning => theme.warning,
            Level::Error => theme.text_dangerous,
            Level::Success => theme.icon_green,
        }
    }

    /// The Notifications popup in the tui skin: a box of `cols` cells at
    /// `origin` (window coordinates, whole cells), the title set into its top
    /// edge with the settings and clear marks at the edge's right end, then a
    /// group of rows per notification (`● title`, the message wrapped)
    /// separated by rules joining the frame, as many as `max_rows` hold.
    #[allow(clippy::too_many_arguments)]
    pub fn render_popup_tui(
        &self,
        cell: Cell,
        cols: usize,
        max_rows: usize,
        entity: &Entity<Notifications>,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
    ) -> gpui::Div {
        let text_cols = cols.saturating_sub(2 + 2 + 3);
        let mut groups: Vec<AnyElement> = Vec::new();
        let mut rules = Vec::new();
        let mut row = 1;
        for n in &self.items {
            let lines = n
                .message
                .as_ref()
                .map(|t| skin::wrap(t, text_cols))
                .unwrap_or_default();
            let height = 1 + lines.len() + usize::from(n.link.is_some());
            let rule = usize::from(!groups.is_empty());
            if row + rule + height + 1 > max_rows && !groups.is_empty() {
                break;
            }
            if rule == 1 {
                rules.push(row);
                groups.push(div().h(px(cell.h)).flex_shrink_0().into_any_element());
                row += 1;
            }
            row += height;
            let id = n.id;
            let close_stop = self.stop(id, CLOSE, window);
            let close_focused = close_stop.as_ref().is_some_and(|s| s.1);
            // The link on a line of its own under the text, a stop as the
            // Fleet skin's is.
            let link = n.link.clone().map(|link| {
                let stop = self.stop(id, LINK, window);
                let focused = stop.as_ref().is_some_and(|s| s.1);
                let run = link.run.clone();
                let click = entity.clone();
                let el = div()
                    .id(ElementId::NamedInteger("notification-link".into(), id))
                    .text_color(theme.link)
                    .cursor_pointer()
                    .child(link.label.clone())
                    .on_click(move |_, window, cx| {
                        (link.run)(window, cx);
                        click.update(cx, |n, cx| n.remove(id, cx));
                    });
                let el = match stop {
                    Some((handle, _)) => {
                        let entity = entity.clone();
                        crate::focus_cycle::stop(el, &handle, move |window, cx| {
                            run(window, cx);
                            Self::go_home(&entity, window, cx);
                            entity.update(cx, |n, cx| n.remove(id, cx));
                        })
                    }
                    None => el,
                };
                div()
                    .h(px(cell.h))
                    .pl(cell.cols(2))
                    .flex()
                    .whitespace_nowrap()
                    .child(crate::focus_cycle::tui_fill(el, focused, theme))
            });
            let entity = entity.clone();
            let close = div()
                .id(ElementId::NamedInteger("notification-close".into(), id))
                .w(px(cell.w))
                .flex_shrink_0()
                .cursor_pointer()
                .text_color(theme.icon_secondary)
                .when(!close_focused, |d| d.invisible())
                .group_hover("notification", |s| s.visible())
                .hover(|s| s.bg(theme.list_bg_focused))
                .on_click({
                    let entity = entity.clone();
                    move |_, _, cx| {
                        entity.update(cx, |this, cx| this.remove(id, cx));
                    }
                })
                .child("×");
            let close = match close_stop {
                Some((handle, focused)) => {
                    let entity = entity.clone();
                    crate::focus_cycle::tui_fill(
                        crate::focus_cycle::stop(close, &handle, move |window, cx| {
                            Self::go_home(&entity, window, cx);
                            entity.update(cx, |this, cx| this.remove(id, cx));
                        }),
                        focused,
                        theme,
                    )
                }
                None => close,
            };
            groups.push(
                div()
                    .id(ElementId::NamedInteger("notification".into(), id))
                    .group("notification")
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .px(px(cell.w))
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .child(
                        div()
                            .h(px(cell.h))
                            .flex()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .w(cell.cols(2))
                                    .flex_shrink_0()
                                    .text_color(Self::tui_level_color(n.level, theme))
                                    .child(if n.read { "▌" } else { "●" }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .overflow_hidden()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.notification_text)
                                    .child(n.title.clone()),
                            )
                            .child(close),
                    )
                    .children(lines.into_iter().map(|l| {
                        div()
                            .h(px(cell.h))
                            .pl(cell.cols(2))
                            .whitespace_nowrap()
                            .text_color(theme.notification_text_secondary)
                            .child(SharedString::from(l))
                    }))
                    .children(link)
                    .into_any_element(),
            );
        }
        let empty = groups.is_empty();
        let rows = if empty { 5 } else { row + 1 };
        let body = if empty {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .text_color(theme.text_tertiary)
                .child("You don't have any unread notifications")
                .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(groups)
                .into_any_element()
        };
        let mark = |id: &'static str, glyph: &'static str, tip: &'static str, ix: usize| {
            let el = div()
                .id(id)
                .w(cell.cols(3))
                .h(px(cell.h))
                .flex()
                .justify_center()
                .cursor_pointer()
                .text_color(theme.icon_primary)
                .hover(|s| s.bg(theme.list_bg_hovered))
                .tooltip(crate::tooltip::Tooltip::text(tip))
                .child(glyph);
            match self.header_stop(ix, window) {
                Some((handle, focused)) => crate::focus_cycle::tui_fill(
                    crate::focus_cycle::stop(el, &handle, move |window, cx| {
                        let action: Box<dyn gpui::Action> = if ix == CLEAR {
                            Box::new(crate::actions::ClearNotifications)
                        } else {
                            Box::new(crate::actions::OpenSettings)
                        };
                        window.dispatch_action(action, cx)
                    }),
                    focused,
                    theme,
                ),
                None => el,
            }
        };
        skin::boxed(
            cell,
            cols,
            rows,
            vec![skin::title("Notifications", theme.popup_text)],
            rules,
            body,
            theme.popup_bg,
            theme.border,
            theme,
            *m,
        )
        .child(
            div()
                .absolute()
                .top_0()
                .right(cell.cols(2))
                .h(px(cell.h))
                .flex()
                .bg(theme.popup_bg)
                .child(
                    mark("notifications-settings", "≡", "Settings", SETTINGS).on_click(
                        |_, window, cx| {
                            window.dispatch_action(Box::new(crate::actions::OpenSettings), cx)
                        },
                    ),
                )
                .child(
                    mark("notifications-clear", "×", "Clear All", CLEAR).on_click(
                        |_, window, cx| {
                            window.dispatch_action(Box::new(crate::actions::ClearNotifications), cx)
                        },
                    ),
                ),
        )
    }

    /// The Notifications tool's body in the tui skin: rows of whole cells, a
    /// rule between notifications.
    fn render_tui(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let entity = cx.entity();
        let base = div()
            .size_full()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h));
        if self.items.is_empty() {
            return base
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.text_tertiary)
                .child("No notifications")
                .into_any_element();
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for (k, n) in self.items.iter().enumerate() {
            if k > 0 {
                rows.push(full_rule(cell, theme.notification_separator, m).into_any_element());
            }
            let id = n.id;
            let entity = entity.clone();
            rows.push(
                div()
                    .id(ElementId::NamedInteger("notification".into(), id))
                    .group("notification")
                    .flex()
                    .whitespace_nowrap()
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .child(
                        div()
                            .w(cell.cols(2))
                            .flex_shrink_0()
                            .text_color(Self::tui_level_color(n.level, &theme))
                            .child(if n.read { "▌" } else { "●" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.notification_text)
                                    .child(n.title.clone()),
                            )
                            .children(n.message.clone().map(|msg| {
                                div()
                                    .whitespace_normal()
                                    .text_color(theme.notification_text_secondary)
                                    .child(msg)
                            })),
                    )
                    .child(
                        div()
                            .id(ElementId::NamedInteger("notification-close".into(), id))
                            .w(px(cell.w))
                            .flex_shrink_0()
                            .cursor_pointer()
                            .text_color(theme.icon_secondary)
                            .invisible()
                            .group_hover("notification", |s| s.visible())
                            .hover(|s| s.bg(theme.list_bg_focused))
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |this, cx| this.remove(id, cx));
                            })
                            .child("×"),
                    )
                    .into_any_element(),
            );
        }
        base.id("notifications-list")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }
}

/// The toolbar bell's count badge (M10 forms, `notifications-fleet-fade-bell`):
/// a 14 px disc of `icon.background.blue` on the button's top edge, its right
/// 1.5 past the button's, the count in `text.bright`.
pub fn bell_badge(count: usize, theme: &Theme, m: &Metrics) -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .right(px(-m.notification_badge_overhang))
        .h(px(m.notification_badge))
        .min_w(px(m.notification_badge))
        .px(px(m.notification_badge / 7.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.icon_blue)
        .text_color(theme.text_bright)
        .text_size(px(m.notification_badge_font))
        .font_weight(FontWeight::SEMIBOLD)
        .child(SharedString::from(badge_text(count)))
}

/// The badge's words: the count, "99+" past it (estimate).
pub fn badge_text(count: usize) -> String {
    if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    }
}

/// A card's time as Fleet prints it ("16:28"): the local hour and minute of
/// `time` (unix seconds) at `offset` seconds east of UTC.
pub fn clock(time: i64, offset: i32) -> String {
    let local = time + offset as i64;
    let minutes = local.div_euclid(60);
    let (h, m) = (
        minutes.div_euclid(60).rem_euclid(24),
        minutes.rem_euclid(60),
    );
    format!("{h:02}:{m:02}")
}

/// A row with a line through its centre across its whole width.
fn full_rule(cell: Cell, color: gpui::Hsla, m: Metrics) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds: gpui::Bounds<gpui::Pixels>, _, window, _| {
            let t = skin::stroke(window, &m);
            let y = skin::snap(window, f32::from(bounds.origin.y) + cell.h / 2.) - t / 2.;
            window.paint_quad(gpui::fill(
                gpui::Bounds::new(
                    gpui::point(bounds.origin.x, px(y)),
                    gpui::size(bounds.size.width, px(t)),
                ),
                color,
            ));
        },
    )
    .w_full()
    .h(px(cell.h))
    .flex_shrink_0()
}

/// The Notifications tool's body: the rows, newest first, or an empty state.
impl Render for Notifications {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.header_stops(cx);
        self.card_stops(cx);
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        if self.items.is_empty() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.text_secondary)
                .child("No notifications")
                .into_any_element();
        }
        let rows: Vec<_> = self
            .items
            .iter()
            .map(|n| self.render_row(n, &theme, &m, &entity, window))
            .collect();
        // As tall as its rows up to its host's height (the tool's island, the
        // popup's cap), scrolling from there with the bar at its edge.
        div()
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(crate::focus_cycle::scrolls(&self.scroll))
            .child(
                div()
                    .id("notifications-list")
                    .min_h_0()
                    .pb(px(m.notification_card_inset))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .child(crate::focus_cycle::scrolls_end())
            .child(crate::scrollbar::scrollbar(
                "notifications-scrollbar",
                &self.scroll,
                m.scrollbar_thumb,
                &theme,
                &m,
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_print_as_fleets_cards() {
        // 2026-01-01 16:28:59 UTC.
        let t = 1_767_284_939;
        assert_eq!(clock(t, 0), "16:28");
        assert_eq!(clock(t, 3600), "17:28");
        assert_eq!(clock(t, -17 * 3600), "23:28");
        assert_eq!(clock(0, 0), "00:00");
        assert_eq!(clock(-60, 0), "23:59");
    }

    #[test]
    fn the_badge_counts() {
        assert_eq!(badge_text(1), "1");
        assert_eq!(badge_text(99), "99");
        assert_eq!(badge_text(140), "99+");
    }
}
