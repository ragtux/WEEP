//! The Gallery tool (M10, the history lane): Fleet's devkit tool of the
//! same name (`jump-to-gallery-tool`, `new-gallery-tool`;
//! `fleet.plugins.devkit.frontend`'s documentation.yaml) shows its UI
//! components page by page. WEEP's has the one page it has the component
//! for, Banners (`banner.rs`), with Fleet's three examples from that page
//! (`Banners.kt` in `fleet.noria.ui.examples`): "Floating Banners" (each
//! style with an icon, the close cross, a plain button and the style's
//! own), "Inline Banners" (one line, then a long text that wraps) and
//! "Banner Variations" (text only, the cross, an icon, buttons, links, the
//! shortest and the longest text), each variation labelled at its left.
//!
//! The words are the page's. The layout is the page's spacing where it
//! says one (`GAP` between examples, a `LABEL`-wide label column and
//! `LABEL_GAP` after it), the rest the panel's (`panel_pad_x`) and the
//! empty tool's title size; the tui skin stacks the same banners on whole
//! rows with a blank row between. A cross hides its banner until the tool
//! is opened again; the buttons and links do nothing, as on Fleet's page.

use crate::banner::{Banner, BannerAction, BannerKind, BannerStyle, OnClick};
use crate::rust_tools::ToolShell;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, FocusHandle, Focusable, FontWeight,
    ScrollHandle, SharedString, WeakEntity, Window,
};
use std::collections::HashSet;
use std::rc::Rc;

/// The page's spacing (`Banners.kt`): 20 between examples, the variations'
/// label 76 wide and 24 from its banner. At zoom 1.0; scaled by the zoom.
const GAP: f32 = 20.;
const LABEL: f32 = 76.;
const LABEL_GAP: f32 = 24.;

const TEXT: &str = "File has been changed on disk";
const LONG: &str = "Multiline banner with long long long long long long long long long long long long long long long long long long long long long long long long text";
const MAX: &str = "Max width max width max width max width max width max width max width max width max width max width max width link max width max width max width max width max width max width max width max width max width max width link";
/// Fleet's examples use `icons.link`; WEEP has no link icon, so this mark.
const ICON: (&str, &str) = ("weep/exclamation", "!");

pub struct GalleryTool {
    shell: ToolShell,
    /// The banners whose cross was clicked.
    closed: HashSet<SharedString>,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
}

impl Focusable for GalleryTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

/// One entry of the page.
enum Item {
    Heading(&'static str),
    Banner(Option<&'static str>, Banner),
}

impl GalleryTool {
    pub fn new(cx: &mut Context<Self>) -> Self {
        GalleryTool {
            shell: ToolShell::new(cx),
            closed: HashSet::new(),
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
        }
    }

    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// Opened again: every banner shows.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.closed.clear();
        cx.notify();
    }

    fn items(&self, this: WeakEntity<Self>) -> Vec<Item> {
        let nothing: OnClick = Rc::new(|_, _| {});
        let close = |id: &'static str| -> OnClick {
            let this = this.clone();
            Rc::new(move |_, cx| {
                let _ = this.update(cx, |g, cx| {
                    g.closed.insert(id.into());
                    cx.notify();
                });
            })
        };
        let button = |l: &'static str| BannerAction::Button(l.into(), nothing.clone());
        let styled = |l: &'static str| BannerAction::Styled(l.into(), nothing.clone());
        let link = |l: &'static str| BannerAction::Link(l.into(), nothing.clone());
        let mut items = vec![Item::Heading("Floating Banners")];
        for (style, id) in BannerStyle::ALL.into_iter().zip([
            "gallery-primary",
            "gallery-dangerous",
            "gallery-warning",
            "gallery-positive",
            "gallery-ai",
        ]) {
            items.push(Item::Banner(
                None,
                Banner::new(id, BannerKind::Floating(style), TEXT)
                    .icon(ICON.0, ICON.1)
                    .closable(close(id))
                    .action(button("Cancel"))
                    .action(styled("Reload")),
            ));
        }
        items.push(Item::Heading("Inline Banners"));
        items.push(Item::Banner(
            None,
            Banner::new("gallery-inline", BannerKind::Inline, TEXT)
                .icon(ICON.0, ICON.1)
                .action(button("Cancel"))
                .action(styled("Reload")),
        ));
        items.push(Item::Banner(
            None,
            Banner::new("gallery-inline-long", BannerKind::Inline, LONG)
                .icon(ICON.0, ICON.1)
                .action(button("Cancel"))
                .action(BannerAction::Styled("Reload".into(), nothing.clone())),
        ));
        items.push(Item::Heading("Banner Variations"));
        let primary = BannerKind::Floating(BannerStyle::Info);
        items.push(Item::Banner(
            Some("Just text"),
            Banner::new("gallery-text", primary, TEXT),
        ));
        items.push(Item::Banner(
            Some("Close button"),
            Banner::new("gallery-close", primary, TEXT).closable(close("gallery-close")),
        ));
        items.push(Item::Banner(
            Some("With icon"),
            Banner::new("gallery-icon", primary, TEXT).icon(ICON.0, ICON.1),
        ));
        items.push(Item::Banner(
            Some("With buttons"),
            Banner::new("gallery-buttons", primary, TEXT)
                .icon(ICON.0, ICON.1)
                .action(button("Cancel"))
                .action(styled("Reload")),
        ));
        items.push(Item::Banner(
            Some("With links"),
            Banner::new("gallery-links", primary, TEXT)
                .icon(ICON.0, ICON.1)
                .action(link("link"))
                .action(link("link")),
        ));
        items.push(Item::Banner(
            Some("Min width"),
            Banner::new("gallery-min", primary, "Min width"),
        ));
        items.push(Item::Banner(
            Some("Max width"),
            Banner::new("gallery-max", primary, MAX),
        ));
        items
            .into_iter()
            .filter(|i| match i {
                Item::Banner(_, b) => !self.closed.contains(&b.id),
                Item::Heading(_) => true,
            })
            .collect()
    }

    fn render_fleet(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let z = m.zoom;
        let items = self.items(cx.weak_entity());
        let children: Vec<AnyElement> = items
            .into_iter()
            .map(|item| match item {
                Item::Heading(title) => div()
                    .mt(px(GAP * z))
                    .text_size(px(m.empty_tool_title_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title)
                    .into_any_element(),
                Item::Banner(label, banner) => div()
                    .mt(px(GAP * z))
                    .flex()
                    .items_center()
                    .when_some(label, |d, l| {
                        d.child(
                            div()
                                .w(px(LABEL * z))
                                .mr(px(LABEL_GAP * z))
                                .flex_shrink_0()
                                .text_color(theme.text_primary)
                                .child(l),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_shrink()
                            .flex()
                            .child(banner.fleet(&theme, &m)),
                    )
                    .into_any_element(),
            })
            .collect();
        div()
            .id("gallery")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(m.panel_pad_x * 2.))
            .pb(px(GAP * z))
            .flex()
            .flex_col()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .child(
                div()
                    .mt(px(m.panel_pad_x * 2.))
                    .text_size(px(m.empty_tool_title_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Banners"),
            )
            .children(children)
            .into_any_element()
    }

    fn render_tui(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let (cols, rows) = self.shell.tui_grid();
        let items = self.items(cx.weak_entity());
        let width = cols.saturating_sub(2).max(1);
        let mut total = 1;
        let mut blocks: Vec<AnyElement> = vec![div()
            .h(px(cell.h))
            .text_color(theme.text_primary)
            .child(" Banners")
            .into_any_element()];
        for item in items {
            match item {
                Item::Heading(title) => {
                    blocks.push(div().h(px(cell.h)).into_any_element());
                    blocks.push(
                        skin::section(
                            cell,
                            cols,
                            vec![skin::title(title, theme.text_secondary)],
                            theme.border,
                            theme.island_background,
                            m,
                        )
                        .into_any_element(),
                    );
                    total += 2;
                }
                Item::Banner(label, banner) => {
                    let label_cols = if label.is_some() { 14 } else { 0 };
                    let room = width.saturating_sub(label_cols);
                    let h = banner.tui_rows(room);
                    blocks.push(div().h(px(cell.h)).into_any_element());
                    blocks.push(
                        div()
                            .h(cell.rows(h))
                            .flex()
                            .child(div().w(px(cell.w)).flex_shrink_0())
                            .when_some(label, |d, l| {
                                d.child(
                                    div()
                                        .w(cell.cols(label_cols))
                                        .flex_shrink_0()
                                        .text_color(theme.text_primary)
                                        .child(SharedString::from(skin::fit_text(
                                            l,
                                            label_cols - 1,
                                        ))),
                                )
                            })
                            .child(banner.tui(&theme, m, cell, room))
                            .into_any_element(),
                    );
                    total += 1 + h;
                }
            }
        }
        let top = self.tui_scroll.top.min(total.saturating_sub(rows));
        self.tui_scroll.top = top;
        let entity = cx.entity();
        div()
            .id("gallery")
            .w(cell.cols(cols))
            .h(cell.rows(rows))
            .overflow_hidden()
            .on_scroll_wheel(move |e, _, cx| {
                entity.update(cx, |g, cx| {
                    if g.tui_scroll.wheel(e, cell, total, rows) {
                        cx.notify();
                    }
                });
            })
            .child(div().flex().flex_col().mt(-cell.rows(top)).children(blocks))
            .into_any_element()
    }
}

impl Render for GalleryTool {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self.shell.root("GalleryTool", cx);
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(cx)
        } else {
            self.render_fleet(cx)
        };
        root.child(body)
    }
}
