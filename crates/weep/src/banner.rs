//! Fleet's banner (M10, the history lane; `docs/fleet-probe.md`, "Local
//! history and banners").
//!
//! What Fleet's own files give (`fleet.compose.theme`'s
//! `components.banner` package, and the Banners page of the devkit's
//! Gallery tool, `noria/ui/examples/originalSources/Banners.kt` in
//! `fleet.noria.ui.examples`):
//!
//! - A *floating* banner, rounded with a large shadow, in one of five
//!   styles: Fleet's `PRIMARY`, `DANGEROUS`, `WARNING`, `POSITIVE` and `AI`,
//!   whose colours are `banner.background.{info,dangerous,warning,positive,ai}`
//!   and `banner.border.*`, the text `banner.text`. It holds the text, an
//!   optional icon before it, optional actions after it and an optional
//!   close cross. The actions are buttons (a plain one and one in the
//!   style's colours: `button.primary`, `.dangerous`, `.warning`,
//!   `.positive`, `.ai`) or links.
//! - An *inline* banner (`InlineBanner`): the same parts on
//!   `banner.inline.background` with `banner.inline.border` and
//!   `banner.inline.text`, no shadow; a long text wraps.
//!
//! Fleet's editor messages are not banners: "File has been changed on
//! disk" is a popup-coloured pill (seventh pass, measured; the workspace's
//! `render_banner`), an editor notification. What does use banners in
//! Fleet (AI licensing, Compose previews, the welcome screen's "Customize
//! Fleet" behind `ff.customizeFleetBannerAlwaysVisible`) WEEP does not
//! have, so the banners show in the Gallery tool (`gallery_tool.rs`) until
//! a surface needs one.
//!
//! Sizes are the measured pill's (`metrics::BANNER_*`): its height as the
//! one-line height, its paddings and gaps, its 24 px buttons; the radius
//! and shadow are the popup's. Those are estimates for the banner itself:
//! no shot shows one (the probe steps are in `docs/fleet-probe.md`).
//!
//! The tui skin draws a floating banner as a box framed in the style's
//! border colour on its background, the actions as `[ Label ]` cells (the
//! style's one filled), links in `link`, the cross as `×`; an inline banner
//! is the same rows on `banner.inline.background` with no frame.

use crate::assets::icon;
use crate::skin::{self, Cell};
use crate::theme::{to_hsla, Metrics, Theme};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, BoxShadow, ElementId, Hsla, SharedString, Window,
};
use std::rc::Rc;
use weep_theme::Color;

/// What a click on an action or the cross does.
pub type OnClick = Rc<dyn Fn(&mut Window, &mut App)>;

/// Fleet's `BannerStyle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerStyle {
    /// Fleet's `PRIMARY`; its theme keys say `info`.
    Info,
    Dangerous,
    Warning,
    Positive,
    Ai,
}

impl BannerStyle {
    /// In Fleet's order (`BannerStyle.entries`).
    pub const ALL: [BannerStyle; 5] = [
        BannerStyle::Info,
        BannerStyle::Dangerous,
        BannerStyle::Warning,
        BannerStyle::Positive,
        BannerStyle::Ai,
    ];

    /// The `banner.background.<key>` / `banner.border.<key>` suffix.
    pub fn key(self) -> &'static str {
        match self {
            BannerStyle::Info => "info",
            BannerStyle::Dangerous => "dangerous",
            BannerStyle::Warning => "warning",
            BannerStyle::Positive => "positive",
            BannerStyle::Ai => "ai",
        }
    }

    /// The `button.<key>.*` family of the style's own button.
    pub fn button_key(self) -> &'static str {
        match self {
            BannerStyle::Info => "primary",
            BannerStyle::Dangerous => "dangerous",
            BannerStyle::Warning => "warning",
            BannerStyle::Positive => "positive",
            BannerStyle::Ai => "ai",
        }
    }

    fn index(self) -> usize {
        BannerStyle::ALL
            .iter()
            .position(|s| *s == self)
            .unwrap_or(0)
    }
}

/// One style's colours.
#[derive(Clone, Copy, Debug)]
pub struct StyleColors {
    pub background: Hsla,
    pub border: Hsla,
    pub button_bg: Hsla,
    pub button_bg_hovered: Hsla,
    pub button_text: Hsla,
}

/// `banner.*` and the buttons the banners use, read once with the theme.
#[derive(Clone, Debug)]
pub struct BannerColors {
    /// `banner.text`.
    pub text: Hsla,
    /// `banner.inline.background`, `.border`, `.text`.
    pub inline_bg: Hsla,
    pub inline_border: Hsla,
    pub inline_text: Hsla,
    /// `banner.secondary.background.error`: taken as the plain button's
    /// background on a dangerous banner (estimate).
    pub secondary_error_bg: Hsla,
    /// `button.secondary.*`: the plain button ("Cancel") on the others.
    pub secondary_bg: Hsla,
    pub secondary_bg_hovered: Hsla,
    pub secondary_text: Hsla,
    /// `link.text.default`.
    pub link: Hsla,
    /// `icon.secondary`: the close cross.
    pub close: Hsla,
    styles: [StyleColors; 5],
}

impl BannerColors {
    /// From the theme's keys; a theme without them falls back on the
    /// popup's colours and the primary button's, never a literal colour.
    pub fn from_theme(t: &weep_theme::Theme) -> BannerColors {
        let first = |keys: &[&str]| {
            to_hsla(
                keys.iter()
                    .find_map(|k| t.color(k))
                    .unwrap_or(Color::TRANSPARENT),
            )
        };
        let style = |s: BannerStyle| {
            let bg = format!("banner.background.{}", s.key());
            let border = format!("banner.border.{}", s.key());
            let b = s.button_key();
            StyleColors {
                background: first(&[&bg, "popup.background"]),
                border: first(&[&border, "popup.border"]),
                button_bg: first(&[
                    &format!("button.{b}.background.default"),
                    "button.primary.background.default",
                ]),
                button_bg_hovered: first(&[
                    &format!("button.{b}.background.hovered"),
                    &format!("button.{b}.background.default"),
                    "button.primary.background.hovered",
                ]),
                button_text: first(&[
                    &format!("button.{b}.text.default"),
                    "button.primary.text.default",
                ]),
            }
        };
        BannerColors {
            text: first(&["banner.text", "text.primary"]),
            // `banner.background.inline` sits beside it in the themes (equal in
            // the dark ones, `DarkTint_9` against `DarkTint_6` in the light);
            // what draws with it is unknown, so it is only the fallback.
            inline_bg: first(&["banner.inline.background", "banner.background.inline"]),
            inline_border: first(&["banner.inline.border"]),
            inline_text: first(&["banner.inline.text", "banner.text", "text.primary"]),
            secondary_error_bg: first(&[
                "banner.secondary.background.error",
                "button.secondary.background.default",
            ]),
            secondary_bg: first(&["button.secondary.background.default"]),
            secondary_bg_hovered: first(&[
                "button.secondary.background.hovered",
                "button.secondary.background.default",
            ]),
            secondary_text: first(&["button.secondary.text.default", "text.primary"]),
            link: first(&["link.text.default", "text.primary"]),
            close: first(&["icon.secondary", "icon.primary", "text.primary"]),
            styles: BannerStyle::ALL.map(style),
        }
    }

    pub fn style(&self, s: BannerStyle) -> StyleColors {
        self.styles[s.index()]
    }
}

/// One of a banner's actions.
pub enum BannerAction {
    /// Fleet's plain `Button`.
    Button(SharedString, OnClick),
    /// The button in the banner's style (`PrimaryButton`, `DangerousButton`,
    /// ...); on an inline banner, the primary one.
    Styled(SharedString, OnClick),
    /// A `Link`.
    Link(SharedString, OnClick),
}

/// Floating in a style, or inline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Floating(BannerStyle),
    Inline,
}

/// A banner, built and then drawn with [`Banner::render`].
pub struct Banner {
    pub id: SharedString,
    pub kind: BannerKind,
    pub text: SharedString,
    /// An `assets::icon` path and the tui skin's glyph for it.
    pub icon: Option<(&'static str, &'static str)>,
    pub actions: Vec<BannerAction>,
    /// The close cross, when there is one.
    pub on_close: Option<OnClick>,
}

/// The colours one banner draws with.
struct Look {
    bg: Hsla,
    border: Hsla,
    text: Hsla,
    styled: StyleColors,
    plain_bg: Hsla,
    plain_bg_hovered: Hsla,
    plain_text: Hsla,
    shadow: bool,
}

impl Banner {
    pub fn new(
        id: impl Into<SharedString>,
        kind: BannerKind,
        text: impl Into<SharedString>,
    ) -> Self {
        Banner {
            id: id.into(),
            kind,
            text: text.into(),
            icon: None,
            actions: Vec::new(),
            on_close: None,
        }
    }

    pub fn icon(mut self, path: &'static str, glyph: &'static str) -> Self {
        self.icon = Some((path, glyph));
        self
    }

    pub fn action(mut self, action: BannerAction) -> Self {
        self.actions.push(action);
        self
    }

    pub fn closable(mut self, on_close: OnClick) -> Self {
        self.on_close = Some(on_close);
        self
    }

    fn look(&self, theme: &Theme) -> Look {
        let c = &theme.banner;
        match self.kind {
            BannerKind::Floating(style) => {
                let s = c.style(style);
                Look {
                    bg: s.background,
                    border: s.border,
                    text: c.text,
                    styled: s,
                    plain_bg: if style == BannerStyle::Dangerous {
                        c.secondary_error_bg
                    } else {
                        c.secondary_bg
                    },
                    plain_bg_hovered: c.secondary_bg_hovered,
                    plain_text: c.secondary_text,
                    shadow: true,
                }
            }
            BannerKind::Inline => Look {
                bg: c.inline_bg,
                border: c.inline_border,
                text: c.inline_text,
                styled: c.style(BannerStyle::Info),
                plain_bg: c.secondary_bg,
                plain_bg_hovered: c.secondary_bg_hovered,
                plain_text: c.secondary_text,
                shadow: false,
            },
        }
    }

    /// Fleet's skin: as wide as its content, up to its parent's width,
    /// the text wrapping past that.
    pub fn fleet(self, theme: &Theme, m: &Metrics) -> AnyElement {
        let look = self.look(theme);
        let id = self.id.clone();
        let button = |ix: usize, label: SharedString, bg: Hsla, hovered: Hsla, text: Hsla| {
            div()
                .id(ElementId::NamedInteger(
                    format!("{id}-action").into(),
                    ix as u64,
                ))
                .flex_shrink_0()
                .h(px(m.banner_button_height))
                .px(px(m.banner_button_pad_x))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .rounded(px(m.button_radius))
                .bg(bg)
                .text_color(text)
                .cursor_pointer()
                .hover(move |s| s.bg(hovered))
                .child(label)
        };
        let actions: Vec<AnyElement> = self
            .actions
            .into_iter()
            .enumerate()
            .map(|(ix, a)| match a {
                BannerAction::Button(label, f) => button(
                    ix,
                    label,
                    look.plain_bg,
                    look.plain_bg_hovered,
                    look.plain_text,
                )
                .on_click(move |_, window, cx| f(window, cx))
                .into_any_element(),
                BannerAction::Styled(label, f) => button(
                    ix,
                    label,
                    look.styled.button_bg,
                    look.styled.button_bg_hovered,
                    look.styled.button_text,
                )
                .on_click(move |_, window, cx| f(window, cx))
                .into_any_element(),
                BannerAction::Link(label, f) => div()
                    .id(ElementId::NamedInteger(
                        format!("{id}-action").into(),
                        ix as u64,
                    ))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_color(theme.banner.link)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .child(label)
                    .on_click(move |_, window, cx| f(window, cx))
                    .into_any_element(),
            })
            .collect();
        let close = self.on_close.map(|f| {
            div()
                .id(ElementId::Name(format!("{id}-close").into()))
                .flex_shrink_0()
                .size(px(m.banner_button_height))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(m.button_radius))
                .cursor_pointer()
                .hover(|s| s.bg(theme.ghost_hovered))
                .child(icon(
                    "expui/general/closeSmall",
                    m.icon_size,
                    theme.banner.close,
                ))
                .on_click(move |_, window, cx| f(window, cx))
        });
        // The one-line height is the pill's; a wrapped text adds rows.
        let pad_y = ((m.banner_height - m.banner_button_height) / 2.).max(0.);
        div()
            .id(ElementId::Name(self.id.clone()))
            .max_w_full()
            .min_h(px(m.banner_height))
            .py(px(pad_y))
            .pl(px(m.banner_pad_left))
            .pr(px(m.banner_pad_right))
            .flex()
            .items_center()
            .gap(px(m.banner_gap))
            .rounded(px(m.popup_radius))
            .border_1()
            .border_color(look.border)
            .bg(look.bg)
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .text_color(look.text)
            .when(look.shadow, |d| {
                d.shadow(vec![BoxShadow {
                    color: theme.shadow_medium,
                    offset: point(px(0.), px(m.popup_shadow_offset_y)),
                    blur_radius: px(m.popup_shadow_blur),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
            .when_some(self.icon, |d, (path, _)| {
                d.child(icon(path, m.icon_size, look.text))
            })
            .child(div().min_w_0().flex_shrink(1.).child(self.text))
            .when(!actions.is_empty(), |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(m.banner_button_gap))
                        .children(actions),
                )
            })
            .when_some(close, |d, c| d.child(c))
            .into_any_element()
    }

    /// The cells the actions and the cross take on the first row.
    fn tui_tail_cols(&self) -> usize {
        let mut n = 0;
        for a in &self.actions {
            n += 1 + match a {
                BannerAction::Button(l, _) | BannerAction::Styled(l, _) => {
                    Cell::text_cols(&format!("[ {l} ]"))
                }
                BannerAction::Link(l, _) => Cell::text_cols(l),
            };
        }
        if self.on_close.is_some() {
            n += 2;
        }
        n
    }

    /// The rows the banner takes in the tui skin at `cols` cells wide.
    pub fn tui_rows(&self, cols: usize) -> usize {
        let lines = skin::wrap(&self.text, self.tui_text_cols(cols))
            .len()
            .max(1);
        match self.kind {
            BannerKind::Floating(_) => lines + 2,
            BannerKind::Inline => lines,
        }
    }

    fn tui_text_cols(&self, cols: usize) -> usize {
        let frame = match self.kind {
            BannerKind::Floating(_) => 2,
            BannerKind::Inline => 0,
        };
        let glyph = if self.icon.is_some() { 2 } else { 0 };
        cols.saturating_sub(frame + 2 + glyph + self.tui_tail_cols())
            .max(8)
    }

    /// The tui skin: `cols` cells wide, [`Banner::tui_rows`] high.
    pub fn tui(self, theme: &Theme, m: Metrics, cell: Cell, cols: usize) -> AnyElement {
        let look = self.look(theme);
        let text_cols = self.tui_text_cols(cols);
        let lines = skin::wrap(&self.text, text_cols);
        let id = self.id.clone();
        let mut tail: Vec<AnyElement> = Vec::new();
        for (ix, a) in self.actions.into_iter().enumerate() {
            tail.push(div().w(px(cell.w)).flex_shrink_0().into_any_element());
            let aid = ElementId::NamedInteger(format!("{id}-action").into(), ix as u64);
            tail.push(match a {
                BannerAction::Button(label, f) => {
                    let text = format!("[ {label} ]");
                    div()
                        .id(aid)
                        .flex_shrink_0()
                        .w(cell.cols(Cell::text_cols(&text)))
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .text_color(look.plain_text)
                        .hover(move |s| s.bg(look.plain_bg_hovered))
                        .child(SharedString::from(text))
                        .on_click(move |_, window, cx| f(window, cx))
                        .into_any_element()
                }
                BannerAction::Styled(label, f) => {
                    let text = format!("[ {label} ]");
                    div()
                        .id(aid)
                        .flex_shrink_0()
                        .w(cell.cols(Cell::text_cols(&text)))
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .bg(look.styled.button_bg)
                        .text_color(look.styled.button_text)
                        .hover(move |s| s.bg(look.styled.button_bg_hovered))
                        .child(SharedString::from(text))
                        .on_click(move |_, window, cx| f(window, cx))
                        .into_any_element()
                }
                BannerAction::Link(label, f) => div()
                    .id(aid)
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_color(theme.banner.link)
                    .hover(|s| s.underline())
                    .child(label)
                    .on_click(move |_, window, cx| f(window, cx))
                    .into_any_element(),
            });
        }
        if let Some(f) = self.on_close {
            tail.push(div().w(px(cell.w)).flex_shrink_0().into_any_element());
            tail.push(
                div()
                    .id(ElementId::Name(format!("{id}-close").into()))
                    .w(px(cell.w))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_color(theme.banner.close)
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .child("×")
                    .on_click(move |_, window, cx| f(window, cx))
                    .into_any_element(),
            );
        }
        let glyph = self.icon.map(|(_, g)| g);
        let rows: Vec<AnyElement> = lines
            .into_iter()
            .enumerate()
            .map(|(row, line)| {
                div()
                    .h(px(cell.h))
                    .flex()
                    .whitespace_nowrap()
                    .child(div().w(px(cell.w)).flex_shrink_0())
                    .when_some(glyph, |d, g| {
                        d.child(div().w(cell.cols(2)).flex_shrink_0().child(if row == 0 {
                            g
                        } else {
                            ""
                        }))
                    })
                    .child(
                        div()
                            .w(cell.cols(text_cols))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(SharedString::from(line)),
                    )
                    .into_any_element()
            })
            .collect();
        let n = rows.len().max(1);
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .text_color(look.text)
            .children(rows)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right(px(cell.w))
                    .h(px(cell.h))
                    .flex()
                    .whitespace_nowrap()
                    .children(tail),
            );
        match self.kind {
            BannerKind::Floating(_) => skin::boxed(
                cell,
                cols,
                n + 2,
                Vec::new(),
                Vec::new(),
                body.size_full().into_any_element(),
                look.bg,
                look.border,
                theme,
                m,
            )
            .id(ElementId::Name(id))
            .into_any_element(),
            BannerKind::Inline => div()
                .id(ElementId::Name(id))
                .w(cell.cols(cols))
                .h(cell.rows(n))
                .flex_shrink_0()
                .bg(look.bg)
                .font_family(theme.mono_font.clone())
                .text_size(px(cell.font_size))
                .line_height(px(cell.h))
                .child(body)
                .into_any_element(),
        }
    }
}
