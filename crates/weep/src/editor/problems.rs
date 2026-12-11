//! M10, the problems-forms lane: Fleet's forms for a problem's hover card,
//! the problems widget's sort, its expanded card with the fix as a split
//! button, and the quick fixes popup with its preview (`docs/fleet-probe.md`,
//! "M10 forms: problems-forms"). The widget itself is `render_problems` in
//! `editor.rs`; what a server answers comes from `workspace/smart.rs`.

use super::{EditorEvent, EditorView};
use crate::actions::ShowQuickFixesPreview;
use crate::document::{Problem, Severity};
use crate::skin::{self, Cell};
use crate::theme::{to_hsla, Metrics, Theme};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, Bounds, BoxShadow, ElementId, Font, FontFeatures,
    FontStyle, FontWeight, Global, Hsla, Pixels, Point, SharedString, TextRun, Window,
};
use weep_lsp::preview::{Mark, PreviewLine};
use weep_theme::Color;

// ---- colours ---------------------------------------------------------------------

/// A split button's colours (`button.<kind>.*`).
#[derive(Clone, Copy, Debug)]
pub struct SplitColors {
    pub bg: Hsla,
    pub bg_hovered: Hsla,
    pub text: Hsla,
    pub separator: Hsla,
}

/// What the problem cards and the quick fixes paint with, read once with
/// the theme.
#[derive(Clone, Debug)]
pub struct FixColors {
    /// An error's fix: `button.dangerous.*` (`#D73251`, `f-ctrle2.png`).
    pub dangerous: SplitColors,
    /// A warning's: `button.warning.*` (`#9F680C`, `widget2.png`).
    pub warning: SplitColors,
    /// A weak warning's or an info's: `button.secondary.*` (estimate).
    pub secondary: SplitColors,
    /// `diff.added.word`, `diff.deleted.word`, `diff.modified.word` (text
    /// attributes): the preview's washes (`#1C5543` and `#164B86` over the
    /// popup, `f-qf39-*.png`).
    pub added_word: Hsla,
    pub deleted_word: Hsla,
    pub modified_word: Hsla,
}

impl FixColors {
    pub fn from_theme(t: &weep_theme::Theme) -> FixColors {
        let first = |keys: &[&str]| {
            to_hsla(
                keys.iter()
                    .find_map(|k| t.color(k))
                    .unwrap_or(Color::TRANSPARENT),
            )
        };
        let split = |kind: &str| SplitColors {
            bg: first(&[
                &format!("button.{kind}.background.default"),
                "button.primary.background.default",
            ]),
            bg_hovered: first(&[
                &format!("button.{kind}.background.hovered"),
                &format!("button.{kind}.background.default"),
            ]),
            text: first(&[
                &format!("button.{kind}.text.default"),
                "button.primary.text.default",
                "text.primary",
            ]),
            separator: first(&[
                &format!("button.{kind}.separator.default"),
                "popup.separator",
            ]),
        };
        let word = |key: &str, fallback: Color| {
            to_hsla(
                t.attributes(key)
                    .and_then(|a| a.background)
                    .unwrap_or(fallback),
            )
        };
        FixColors {
            dangerous: split("dangerous"),
            warning: split("warning"),
            secondary: split("secondary"),
            added_word: word(
                "diff.added.word",
                Color::rgb(0x14, 0x83, 0x5E).with_alpha(0x80),
            ),
            deleted_word: word(
                "diff.deleted.word",
                Color::rgb(0xD7, 0x32, 0x51).with_alpha(0x80),
            ),
            modified_word: word(
                "diff.modified.word",
                Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x80),
            ),
        }
    }

    pub fn split(&self, severity: Severity) -> SplitColors {
        match severity {
            Severity::Error => self.dangerous,
            Severity::Warning => self.warning,
            Severity::Weak | Severity::Info => self.secondary,
        }
    }

    fn mark(&self, mark: Mark) -> Hsla {
        match mark {
            Mark::Added => self.added_word,
            Mark::Deleted => self.deleted_word,
            Mark::Modified => self.modified_word,
        }
    }
}

// ---- the widget's sort -------------------------------------------------------------

/// The problems widget's order, its sliders menu's "Sort by" (Fleet has no
/// settings key for it: kept for the session, for every editor; estimate).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProblemSort {
    #[default]
    LineNumber,
    Severity,
}

#[derive(Default)]
pub struct ProblemSortSetting(pub ProblemSort);

impl Global for ProblemSortSetting {}

pub fn problem_sort(cx: &App) -> ProblemSort {
    cx.try_global::<ProblemSortSetting>()
        .map(|s| s.0)
        .unwrap_or_default()
}

fn severity_rank(s: Severity) -> u8 {
    match s {
        Severity::Error => 0,
        Severity::Warning => 1,
        Severity::Weak => 2,
        Severity::Info => 3,
    }
}

/// The order the widget lists problems in, as indices into `problems`
/// (each its severity and start): by place, or worst first and by place
/// within a severity (Fleet: the error at 39 over the warning at 34).
/// Ctrl+E keeps going by place either way (Fleet did).
pub fn sorted_order(problems: &[(Severity, usize)], sort: ProblemSort) -> Vec<usize> {
    let mut order: Vec<usize> = (0..problems.len()).collect();
    match sort {
        ProblemSort::LineNumber => order.sort_by_key(|&i| (problems[i].1, i)),
        ProblemSort::Severity => {
            order.sort_by_key(|&i| (severity_rank(problems[i].0), problems[i].1, i))
        }
    }
    order
}

/// A problem's fixes in the order its card offers them: the server's
/// preferred one first, else its first quick fix, the rest as sent (each
/// `(preferred, quick fix)`). The first is the split button's and the
/// hover's link, the one `apply-primary-quick-fix` applies.
pub fn primary_first(fixes: &[(bool, bool)]) -> Vec<usize> {
    let primary = fixes
        .iter()
        .position(|f| f.0)
        .or_else(|| fixes.iter().position(|f| f.1));
    let mut order: Vec<usize> = Vec::with_capacity(fixes.len());
    order.extend(primary);
    order.extend((0..fixes.len()).filter(|i| Some(*i) != primary));
    order
}

/// A problem's message on one line, as Fleet shows a server's "mismatched
/// types\nexpected `u32`, found `&str`" (`f-widget.png`).
pub fn one_line(message: &str) -> String {
    message
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

// ---- icons -------------------------------------------------------------------------

/// A problem's icon: filled on the hover card, the expanded card and the
/// quick fixes' header, an outline on the widget's other rows (Linux:
/// `f-widget.png`, `f-ctrle2.png`).
pub(crate) fn severity_icon(
    severity: Severity,
    filled: bool,
    theme: &Theme,
    m: &Metrics,
) -> AnyElement {
    let size = m.icon_size;
    let layer = |path: &str, color: Hsla| {
        crate::assets::icon(path, size, color)
            .absolute()
            .left_0()
            .top_0()
    };
    let d = div().size(px(size)).flex_shrink_0().relative();
    match (severity, filled) {
        (Severity::Error, true) => d
            .child(layer("weep/circle", theme.icon_red))
            .child(layer("weep/exclamation", gpui::white())),
        (Severity::Error, false) => d.child(layer("expui/status/errorOutline", theme.icon_red)),
        (Severity::Warning, true) => d.child(layer("weep/warning-filled", theme.icon_yellow)),
        (Severity::Warning, false) => {
            d.child(layer("expui/status/warningOutline", theme.icon_yellow))
        }
        (Severity::Weak, _) => d.child(layer("expui/status/warningOutline", theme.icon_secondary)),
        (Severity::Info, true) => d
            .child(layer("weep/circle", theme.icon_blue))
            .child(layer("weep/exclamation", gpui::white())),
        (Severity::Info, false) => d.child(layer("expui/status/infoOutline", theme.icon_blue)),
    }
    .into_any_element()
}

/// The width of `text` in the UI face.
fn text_width(text: &str, weight: FontWeight, size: f32, theme: &Theme, window: &Window) -> Pixels {
    let font = Font {
        family: theme.ui_font.clone(),
        features: FontFeatures::default(),
        weight,
        style: FontStyle::Normal,
        fallbacks: None,
    };
    let text: SharedString = text.to_string().into();
    let run = TextRun {
        len: text.len(),
        font,
        color: theme.text_primary,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text, px(size), &[run], None)
        .width
}

fn shadow(theme: &Theme, m: &Metrics) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: theme.shadow_medium,
        offset: point(px(0.), px(m.popup_shadow_offset_y)),
        blur_radius: px(m.popup_shadow_blur),
        spread_radius: px(0.),
        inset: false,
    }]
}

// ---- the quick fixes popup ----------------------------------------------------------

/// Whose fixes a popup lists: the actions at the caret (Alt+Enter), or a
/// problem's (its card's chevron, the hover's "All fixes...").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixSource {
    Caret,
    Problem(usize),
    /// A typo's fixes (`editor/spell.rs`), applied by the view itself.
    Spelling,
}

/// Where the popup opens: under a char's row at its left (the caret, a
/// problem's start), or at a point of the element (under the split button).
#[derive(Clone, Copy, Debug)]
pub enum FixAnchor {
    Char(usize),
    At(Point<Pixels>),
}

pub struct QuickFixPopup {
    /// The problem at the caret, as the header shows it.
    header: Option<(Severity, String)>,
    /// Each fix's title and whether it can be applied.
    items: Vec<(String, bool)>,
    selected: usize,
    anchor: FixAnchor,
    pub(super) source: FixSource,
    /// The preview of each item, once the workspace has worked it out
    /// (empty: nothing to show, a command's fix).
    previews: Vec<Option<Vec<PreviewLine>>>,
    asked: Vec<bool>,
}

/// `show-quick-fixes-preview` toggles the preview, shown by default (Fleet's
/// popup opened with it); kept for later popups (estimate).
pub struct QuickFixPreviewHidden(pub bool);

impl Global for QuickFixPreviewHidden {}

fn preview_shown(cx: &App) -> bool {
    !cx.try_global::<QuickFixPreviewHidden>()
        .is_some_and(|h| h.0)
}

impl EditorView {
    /// Opens the quick fixes popup (`quick-fixes`, a problem card's chevron).
    pub fn show_quick_fixes(
        &mut self,
        header: Option<(Severity, String)>,
        items: Vec<(String, bool)>,
        anchor: FixAnchor,
        source: FixSource,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            self.smart.quick_fixes = None;
            cx.notify();
            return;
        }
        let selected = items.iter().position(|(_, enabled)| *enabled).unwrap_or(0);
        let n = items.len();
        self.smart.completion = None;
        self.smart.hover = None;
        self.smart.quick_fixes = Some(QuickFixPopup {
            header,
            items,
            selected,
            anchor,
            source,
            previews: vec![None; n],
            asked: vec![false; n],
        });
        self.ask_quick_fix_preview(cx);
        cx.notify();
    }

    /// A problem's fixes as the popup, from the titles its card holds.
    pub(super) fn open_problem_fixes(
        &mut self,
        ix: usize,
        anchor: FixAnchor,
        header: bool,
        cx: &mut Context<Self>,
    ) {
        let problems = self.problems(cx);
        let Some(p) = problems.get(ix) else {
            return;
        };
        let titles = self.fix_titles(ix).cloned().unwrap_or_default();
        let header = header.then(|| (p.severity, one_line(&p.message)));
        let items = titles.into_iter().map(|t| (t, true)).collect();
        self.show_quick_fixes(header, items, anchor, FixSource::Problem(ix), cx);
    }

    /// The preview of `item` of the open popup, if it is still the one asked.
    pub fn set_quick_fix_preview(
        &mut self,
        source: FixSource,
        item: usize,
        lines: Vec<PreviewLine>,
        cx: &mut Context<Self>,
    ) {
        if let Some(popup) = self.smart.quick_fixes.as_mut() {
            if popup.source == source && item < popup.previews.len() {
                popup.previews[item] = Some(lines);
                cx.notify();
            }
        }
    }

    pub fn close_quick_fixes(&mut self, cx: &mut Context<Self>) -> bool {
        if self.smart.quick_fixes.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn quick_fixes_open(&self) -> bool {
        self.smart.quick_fixes.is_some()
    }

    fn ask_quick_fix_preview(&mut self, cx: &mut Context<Self>) {
        if !preview_shown(cx) {
            return;
        }
        let Some(popup) = self.smart.quick_fixes.as_mut() else {
            return;
        };
        let item = popup.selected;
        if popup.asked.get(item).copied().unwrap_or(true) {
            return;
        }
        popup.asked[item] = true;
        if popup.source == FixSource::Spelling {
            let lines = self.spelling_preview(item, cx);
            self.set_quick_fix_preview(FixSource::Spelling, item, lines, cx);
            return;
        }
        cx.emit(EditorEvent::QuickFixPreview {
            source: popup.source,
            item,
        });
    }

    /// Up and Down in the popup: the next fix that can be applied.
    pub(super) fn quick_fix_step(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(popup) = self.smart.quick_fixes.as_mut() else {
            return false;
        };
        let n = popup.items.len() as isize;
        let mut at = popup.selected as isize;
        for _ in 0..n {
            at = (at + delta).rem_euclid(n);
            if popup.items[at as usize].1 {
                break;
            }
        }
        popup.selected = at as usize;
        self.ask_quick_fix_preview(cx);
        cx.notify();
        true
    }

    /// Enter: the selected fix is applied.
    pub(super) fn quick_fix_accept(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(popup) = self.smart.quick_fixes.take() else {
            return false;
        };
        self.apply_quick_fix(
            popup.source,
            popup.selected,
            popup.items[popup.selected].1,
            cx,
        );
        true
    }

    fn apply_quick_fix(
        &mut self,
        source: FixSource,
        item: usize,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if !enabled {
            return;
        }
        match source {
            FixSource::Caret => cx.emit(EditorEvent::ApplyQuickFix { item }),
            FixSource::Spelling => self.apply_spelling_fix(item, cx),
            FixSource::Problem(problem) => {
                cx.emit(EditorEvent::ApplyProblemFix { problem, fix: item })
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_quick_fixes_preview(
        &mut self,
        _: &ShowQuickFixesPreview,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hidden = !preview_shown(cx);
        cx.set_global(QuickFixPreviewHidden(!hidden));
        self.ask_quick_fix_preview(cx);
        cx.notify();
    }

    /// The fix titles fetched for problem `ix`, primary first.
    pub(super) fn fix_titles(&self, ix: usize) -> Option<&Vec<String>> {
        self.smart.fix_titles(ix)
    }

    // ---- the Fleet skin ----------------------------------------------------------

    /// The popup's sizes: its width from the widest of the header, the rows
    /// and the footer, and its height.
    fn quick_fix_size(
        &self,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &App,
    ) -> (Pixels, Pixels) {
        let popup = self.smart.quick_fixes.as_ref().expect("open");
        let font = m.ui_font_size;
        let mut width = px(0.);
        if let Some((_, message)) = &popup.header {
            width = width.max(
                px(m.quick_fix_header_pad_left + m.icon_size + m.problem_hover_text_gap)
                    + text_width(message, FontWeight::SEMIBOLD, font, theme, window)
                    + px(m.quick_fix_header_pad_right),
            );
        }
        for (title, _) in &popup.items {
            width = width.max(
                px(2. * m.quick_fix_list_pad_x + 2. * m.quick_fix_row_pad_x)
                    + text_width(title, FontWeight::NORMAL, font, theme, window),
            );
        }
        let footer = self.quick_fix_footer(cx);
        width = width.max(
            px(2. * m.quick_fix_footer_pad_x)
                + text_width(&footer, FontWeight::NORMAL, font, theme, window),
        );
        let width = width + px(2.);
        let header = if popup.header.is_some() {
            m.quick_fix_header_height + 1.
        } else {
            0.
        };
        let height = 2.
            + header
            + 2. * m.quick_fix_list_pad_y
            + popup.items.len() as f32 * m.quick_fix_row
            + m.quick_fix_footer_height;
        (width, px(height))
    }

    fn quick_fix_footer(&self, cx: &App) -> String {
        match crate::keymap::hint_for(cx, "show-quick-fixes-preview") {
            Some(chord) => format!("Preview fix {chord}"),
            None => "Preview fix".to_string(),
        }
    }

    pub(super) fn render_quick_fixes(
        &mut self,
        theme: &Theme,
        m: &Metrics,
        bounds: Bounds<Pixels>,
        lh: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (width, height) = self.quick_fix_size(theme, m, window, cx);
        let anchor = self.smart.quick_fixes.as_ref().expect("open").anchor;
        // Under the row at the char's left; over the row when there is no
        // room under it.
        let (mut x, mut y, row_top) = match anchor {
            FixAnchor::Char(offset) => {
                let b = self.char_bounds(offset, true, window, cx);
                (b.origin.x, b.origin.y + lh, b.origin.y)
            }
            FixAnchor::At(p) => (p.x, p.y, p.y),
        };
        let mut flipped = false;
        if y + height > bounds.size.height && row_top - height >= px(0.) {
            y = row_top - height;
            flipped = true;
        }
        // Inside the window, not only the editor: the chevron's popup ends
        // at the window's edge (`f-chev-menu.png`).
        let right = window.viewport_size().width - bounds.origin.x - px(1.);
        x = x.min(right - width).max(px(0.));
        let beside = matches!(anchor, FixAnchor::At(_));
        let footer: SharedString = self.quick_fix_footer(cx).into();
        let editor_font = theme.mono_font.clone();
        let font_size = self.tm.font_size;
        let shown = preview_shown(cx);
        let entity = cx.entity();
        let popup = self.smart.quick_fixes.as_ref().expect("open");
        let selected = popup.selected;
        let header = popup.header.clone().map(|(severity, message)| {
            div()
                .h(px(m.quick_fix_header_height))
                .flex_shrink_0()
                .flex()
                .items_center()
                .pl(px(m.quick_fix_header_pad_left))
                .pr(px(m.quick_fix_header_pad_right))
                .gap(px(m.problem_hover_text_gap))
                .child(severity_icon(severity, true, theme, m))
                .child(
                    div()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(message)),
                )
        });
        let rows: Vec<AnyElement> = popup
            .items
            .iter()
            .enumerate()
            .map(|(ix, (title, enabled))| {
                let enabled = *enabled;
                let entity = entity.clone();
                div()
                    .id(ElementId::NamedInteger("quick-fix".into(), ix as u64))
                    .h(px(m.quick_fix_row))
                    .flex_shrink_0()
                    .py(px(m.quick_fix_row_inset))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .px(px(m.quick_fix_row_pad_x))
                            .rounded(px(m.popup_row_radius))
                            .whitespace_nowrap()
                            .when(ix == selected, |d| d.bg(theme.list_bg_focused))
                            .when(ix != selected && enabled, |d| {
                                d.hover(|s| s.bg(theme.list_bg_hovered))
                            })
                            .text_color(if enabled {
                                theme.popup_text
                            } else {
                                theme.text_tertiary
                            })
                            .child(SharedString::from(title.clone())),
                    )
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| {
                            if let Some(popup) = this.smart.quick_fixes.take() {
                                this.apply_quick_fix(popup.source, ix, enabled, cx);
                            }
                        });
                    })
                    .into_any_element()
            })
            .collect();
        let preview = popup
            .previews
            .get(selected)
            .cloned()
            .flatten()
            .filter(|lines| shown && !lines.is_empty());
        let card = div()
            .id("quick-fixes")
            .absolute()
            .left(x)
            .top(y)
            .w(width)
            .occlude()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .text_color(theme.popup_text)
            .rounded(px(m.popup_radius))
            .border_1()
            .border_color(theme.popup_border)
            .bg(theme.popup_bg)
            .shadow(shadow(theme, m))
            .overflow_hidden()
            .flex()
            .flex_col()
            .children(header)
            .when(popup.header.is_some(), |d| {
                d.child(div().h(px(1.)).flex_shrink_0().bg(theme.popup_separator))
            })
            .child(
                div()
                    .px(px(m.quick_fix_list_pad_x))
                    .py(px(m.quick_fix_list_pad_y))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .child(
                div()
                    .h(px(m.quick_fix_footer_height))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(m.quick_fix_footer_pad_x))
                    .bg(theme.popup_footer_bg)
                    .text_color(theme.popup_footer_text)
                    .whitespace_nowrap()
                    .child(footer),
            )
            .into_any_element();
        let mut out = vec![card];
        if let Some(lines) = preview {
            let ph = px(2. + 2. * m.quick_fix_preview_pad_y) + lh * lines.len() as f32;
            let gap = px(m.quick_fix_preview_gap);
            // The chevron's popup has its preview at its left, 10 under its
            // top (`f-chev-menu.png`: 190 for a popup at 181; estimate
            // for its width, mostly hidden there under the popup).
            let (px_, py) = if beside && x - width >= px(0.) {
                (x - width, y + gap)
            } else if !flipped && y + height + gap + ph <= bounds.size.height {
                (x, y + height + gap)
            } else {
                (x, (y - gap - ph).max(px(0.)))
            };
            let digits = lines
                .iter()
                .map(|l| l.number.to_string().len())
                .max()
                .unwrap_or(1);
            let number_w = self.space_px * digits as f32;
            let rows: Vec<AnyElement> = lines
                .into_iter()
                .map(|line| {
                    div()
                        .h(lh)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .child(
                            div()
                                .w(number_w)
                                .flex_shrink_0()
                                .text_color(theme.line_number)
                                .child(SharedString::from(line.number.to_string())),
                        )
                        .child(div().w(px(m.quick_fix_preview_number_gap)).flex_shrink_0())
                        .children(preview_segments(&line, theme, lh))
                        .into_any_element()
                })
                .collect();
            out.push(
                div()
                    .id("quick-fix-preview")
                    .absolute()
                    .left(px_)
                    .top(py)
                    .w(width)
                    .occlude()
                    .font_family(editor_font)
                    .text_size(px(font_size))
                    .text_color(theme.text_primary)
                    .rounded(px(m.popup_radius))
                    .border_1()
                    .border_color(theme.popup_border)
                    .bg(theme.popup_bg)
                    .shadow(shadow(theme, m))
                    .overflow_hidden()
                    .px(px(m.quick_fix_preview_pad_x))
                    .py(px(m.quick_fix_preview_pad_y))
                    .flex()
                    .flex_col()
                    .children(rows)
                    .into_any_element(),
            );
        }
        out
    }

    // ---- the tui skin ------------------------------------------------------------

    /// The popup as a box of cells under the caret's row: the problem as its
    /// title, a row per fix (the selected filled), the footer's words on
    /// the bottom edge; the preview a second box under it.
    pub(super) fn render_quick_fixes_tui(
        &mut self,
        theme: &Theme,
        m: Metrics,
        bounds: Bounds<Pixels>,
        cell: Cell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let anchor = self.smart.quick_fixes.as_ref().expect("open").anchor;
        let (ax, ay) = match anchor {
            FixAnchor::Char(offset) => {
                let b = self.char_bounds(offset, true, window, cx);
                (b.origin.x, b.origin.y + px(cell.h))
            }
            FixAnchor::At(p) => (p.x, p.y),
        };
        let footer = self.quick_fix_footer(cx);
        let shown = preview_shown(cx);
        let entity = cx.entity();
        let popup = self.smart.quick_fixes.as_ref().expect("open");
        let all_cols = Cell::fit(bounds.size.width, cell.w);
        let all_rows = Cell::fit(bounds.size.height, cell.h);
        let title = popup
            .header
            .as_ref()
            .map(|(s, msg)| (severity_glyph_text(*s), msg.clone()));
        let widest = popup
            .items
            .iter()
            .map(|(t, _)| Cell::text_cols(t) + 2)
            .chain(
                title
                    .as_ref()
                    .map(|(g, t)| Cell::text_cols(t) + Cell::text_cols(g) + 3),
            )
            .chain(std::iter::once(Cell::text_cols(&footer) + 2))
            .max()
            .unwrap_or(10);
        let cols = (widest + 2).clamp(12, all_cols.max(12));
        let rows = (popup.items.len() + 2).min(all_rows.max(3));
        let x = skin::floor_to(
            ax.min(cell.cols(all_cols.saturating_sub(cols))).max(px(0.)),
            cell.w,
        );
        let mut y = skin::floor_to(ay, cell.h);
        if y + cell.rows(rows) > bounds.size.height {
            y = (ay - px(cell.h) - cell.rows(rows)).max(px(0.));
        }
        let selected = popup.selected;
        let body_rows: Vec<AnyElement> = popup
            .items
            .iter()
            .enumerate()
            .map(|(ix, (t, enabled))| {
                let enabled = *enabled;
                let entity = entity.clone();
                div()
                    .id(ElementId::NamedInteger("quick-fix".into(), ix as u64))
                    .h(px(cell.h))
                    .w_full()
                    .px(px(cell.w))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .when(ix == selected, |d| d.bg(theme.list_bg_focused))
                    .text_color(if enabled {
                        theme.popup_text
                    } else {
                        theme.text_tertiary
                    })
                    .child(SharedString::from(t.clone()))
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| {
                            if let Some(popup) = this.smart.quick_fixes.take() {
                                this.apply_quick_fix(popup.source, ix, enabled, cx);
                            }
                        });
                    })
                    .into_any_element()
            })
            .collect();
        let mut strip = Vec::new();
        if let Some((glyph, msg)) = title {
            strip.push(skin::title(format!("{glyph} {msg}"), theme.popup_text));
        }
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .children(body_rows)
            .into_any_element();
        let b = skin::boxed(
            cell,
            cols,
            rows,
            strip,
            Vec::new(),
            body,
            theme.popup_bg,
            theme.border,
            theme,
            m,
        )
        .child(
            div()
                .absolute()
                .top(cell.rows(rows - 1))
                .left(cell.cols(2))
                .h(px(cell.h))
                .bg(theme.popup_bg)
                .text_color(theme.text_tertiary)
                .whitespace_nowrap()
                .child(SharedString::from(format!(" {footer} "))),
        );
        let mut out = vec![div()
            .id("quick-fixes")
            .absolute()
            .left(x)
            .top(y)
            .occlude()
            .child(b)
            .into_any_element()];
        let preview = popup
            .previews
            .get(selected)
            .cloned()
            .flatten()
            .filter(|l| shown && !l.is_empty());
        if let Some(lines) = preview {
            let digits = lines
                .iter()
                .map(|l| l.number.to_string().len())
                .max()
                .unwrap_or(1);
            let prow = (lines.len() + 2).min(all_rows.max(3));
            let py = if y + cell.rows(rows + prow) <= bounds.size.height {
                y + cell.rows(rows)
            } else {
                (y - cell.rows(prow)).max(px(0.))
            };
            let lh = px(cell.h);
            let rows_el: Vec<AnyElement> = lines
                .iter()
                .map(|line| {
                    div()
                        .h(lh)
                        .px(px(cell.w))
                        .flex()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(
                            div()
                                .w(cell.cols(digits + 1))
                                .flex_shrink_0()
                                .text_color(theme.line_number)
                                .child(SharedString::from(line.number.to_string())),
                        )
                        .children(preview_segments(line, theme, lh))
                        .into_any_element()
                })
                .collect();
            let body = div()
                .size_full()
                .flex()
                .flex_col()
                .children(rows_el)
                .into_any_element();
            out.push(
                div()
                    .absolute()
                    .left(x)
                    .top(py)
                    .occlude()
                    .child(skin::boxed(
                        cell,
                        cols,
                        prow,
                        Vec::new(),
                        Vec::new(),
                        body,
                        theme.popup_bg,
                        theme.border,
                        theme,
                        m,
                    ))
                    .into_any_element(),
            );
        }
        out
    }

    // ---- the hover card ----------------------------------------------------------

    /// The card the pointer resting on a problem shows (Fleet's, not a
    /// tooltip): the icon and the message, with Smart Mode the primary fix
    /// and "All fixes..." as links under it, and the documentation there
    /// under a rule. Its left is the hovered char's, its top the row's
    /// bottom; it keeps inside the editor.
    pub(super) fn render_problem_hover(
        &mut self,
        // None for a typo (`editor/spell.rs`): its fixes are the spelling rows.
        ix: Option<usize>,
        p: &Problem,
        theme: &Theme,
        m: &Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bounds = self.last_bounds;
        let lh = self.line_height();
        let offset = self
            .offset_at_point(self.hover_position, cx)
            .unwrap_or(p.range.start);
        let b = self.char_bounds(offset, false, window, cx);
        let typo_rows = match ix {
            None => self.typo_hover_rows(cx),
            Some(_) => Vec::new(),
        };
        let fixes = match ix {
            Some(ix) => self.fix_titles(ix).cloned().unwrap_or_default(),
            None => typo_rows.clone(),
        };
        let primary = fixes.first().cloned();
        // Fleet's typo card with no suggestion: the dictionary's row alone.
        let all_fixes = ix.is_some() || typo_rows.len() > 1;
        let docs = self
            .smart
            .hover
            .as_ref()
            .filter(|h| h.from_mouse)
            .map(|h| h.lines.clone())
            .filter(|l| !l.is_empty());
        let primary_chord = crate::keymap::hint_for(cx, "apply-primary-quick-fix");
        let all_chord = crate::keymap::hint_for(cx, "quick-fixes");
        let font = m.ui_font_size;
        let message: SharedString = one_line(&p.message).into();
        // The width: the message or the links, whichever is wider.
        let mut content = text_width(
            &one_line(&p.message),
            FontWeight::SEMIBOLD,
            font,
            theme,
            window,
        );
        if let Some(primary) = &primary {
            let mut links = text_width(primary, FontWeight::NORMAL, font, theme, window);
            if all_fixes {
                links += px(m.problem_hover_link_gap)
                    + text_width("All fixes...", FontWeight::NORMAL, font, theme, window);
            }
            let chords = [&primary_chord, if all_fixes { &all_chord } else { &None }];
            for chord in chords.into_iter().flatten() {
                links += px(m.problem_hover_chord_gap)
                    + text_width(chord, FontWeight::NORMAL, font, theme, window);
            }
            content = content.max(links);
        }
        let lead = m.problem_hover_pad_x + m.icon_size + m.problem_hover_text_gap;
        let width = (px(lead + m.problem_hover_pad_x + 2.) + content)
            .max(px(m.problem_hover_min_width))
            .min(px(m.smart_popup_max_width))
            .min(bounds.size.width);
        let x = b.origin.x.min(bounds.size.width - width).max(px(0.));
        let y = b.origin.y + lh;
        let link = |id: &'static str, label: String, chord: Option<String>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(m.problem_hover_chord_gap))
                .cursor_pointer()
                .child(
                    div()
                        .text_color(theme.link)
                        .child(SharedString::from(label)),
                )
                .children(chord.map(|c| {
                    div()
                        .text_color(theme.text_tertiary)
                        .child(SharedString::from(c))
                }))
        };
        let links = primary.map(|title| {
            div()
                .flex()
                .items_center()
                .gap(px(m.problem_hover_link_gap))
                .h(px(m.problem_hover_line))
                .whitespace_nowrap()
                .child(
                    link("hover-fix", title, primary_chord.clone()).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.problem_tooltip_shown = false;
                            match ix {
                                Some(ix) => cx.emit(EditorEvent::ApplyProblemFix {
                                    problem: ix,
                                    fix: 0,
                                }),
                                None => this.apply_hovered_typo_fix(cx),
                            }
                            cx.notify();
                        },
                    )),
                )
                .when(all_fixes, |d| {
                    d.child(
                        link("hover-all-fixes", "All fixes...".into(), all_chord.clone()).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.problem_tooltip_shown = false;
                                match ix {
                                    Some(ix) => {
                                        let start =
                                            this.problems(cx).get(ix).map(|p| p.range.start);
                                        if let Some(start) = start {
                                            this.open_problem_fixes(
                                                ix,
                                                FixAnchor::Char(start),
                                                true,
                                                cx,
                                            );
                                        }
                                    }
                                    None => this.show_hovered_typo_fixes(cx),
                                }
                            }),
                        ),
                    )
                })
        });
        let has_docs = docs.is_some();
        div()
            .id("problem-hover")
            .absolute()
            .left(x)
            .top(y)
            .w(width)
            .occlude()
            .font_family(theme.ui_font.clone())
            .text_size(px(font))
            .text_color(theme.popup_text)
            .rounded(px(m.popup_radius))
            .border_1()
            .border_color(theme.popup_border)
            .bg(theme.popup_bg)
            .shadow(shadow(theme, m))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .pl(px(m.problem_hover_pad_x))
                    .pr(px(m.problem_hover_pad_x))
                    .pt(px(m.problem_hover_pad_y))
                    .pb(px(if has_docs {
                        m.problem_hover_rule_pad
                    } else {
                        m.problem_hover_pad_y
                    }))
                    .gap(px(m.problem_hover_text_gap))
                    .child(
                        div()
                            .h(px(m.problem_hover_line))
                            .flex()
                            .items_center()
                            .child(severity_icon(p.severity, true, theme, m)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .line_height(px(m.problem_hover_line))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(wrapped_words(&message)),
                            )
                            .children(links),
                    ),
            )
            .when_some(docs, |d, lines| {
                d.child(div().h(px(1.)).flex_shrink_0().bg(theme.popup_border))
                    .child(
                        div()
                            .px(px(m.problem_hover_pad_x + 1.))
                            .py(px(m.smart_popup_pad_y))
                            .max_h(px(m.smart_popup_max_height))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(Self::markup_lines(&lines, theme, m)),
                    )
            })
            .into_any_element()
    }

    // ---- the expanded card -------------------------------------------------------

    /// The problem at the caret in the widget: its message wrapped beside the
    /// filled icon, `:line` at the right, and its first fix as a split button
    /// (the chevron lists them all) or "No fixes available".
    pub(super) fn render_expanded_problem(
        &mut self,
        ix: usize,
        p: &Problem,
        (line, first, last): (SharedString, bool, bool),
        theme: &Theme,
        m: &Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (bg, border) = match p.severity {
            Severity::Error => (
                theme.problems_card_error_bg,
                theme.problems_card_error_border,
            ),
            Severity::Warning => (
                theme.problems_card_warning_bg,
                theme.problems_card_warning_border,
            ),
            Severity::Weak | Severity::Info => {
                (theme.problems_card_weak_bg, theme.problems_card_weak_border)
            }
        };
        let fixes = self.fix_titles(ix).cloned().unwrap_or_default();
        let colors = theme.fixes.split(p.severity);
        let text_x = m.problems_row_pad_left + m.icon_size + m.problem_hover_text_gap;
        let message: SharedString = one_line(&p.message).into();
        let below: AnyElement = match fixes.first() {
            Some(first) => {
                let open = self
                    .smart
                    .quick_fixes
                    .as_ref()
                    .is_some_and(|q| q.source == FixSource::Problem(ix));
                let entity = cx.entity();
                let chord =
                    crate::keymap::hint_for(cx, "apply-primary-quick-fix").unwrap_or_default();
                div()
                    .mt(px(m.problems_expanded_button_gap))
                    .ml(px(text_x - m.problems_row_pad_left))
                    .flex()
                    .child(
                        div()
                            .h(px(m.split_button_height))
                            .flex()
                            .items_center()
                            .rounded(px(m.file_status_radius))
                            .bg(colors.bg)
                            .text_color(colors.text)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .id(ElementId::NamedInteger("problem-fix".into(), ix as u64))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .px(px(m.split_button_pad_x))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(colors.bg_hovered))
                                    .tooltip(crate::tooltip::Tooltip::with_shortcut(
                                        "Apply Primary Quick Fix",
                                        chord,
                                    ))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(EditorEvent::ApplyProblemFix {
                                            problem: ix,
                                            fix: 0,
                                        });
                                    }))
                                    .child(SharedString::from(first.clone())),
                            )
                            .child(
                                div()
                                    .w(px(1.))
                                    .h(px(
                                        m.split_button_height - 2. * m.split_button_separator_inset
                                    ))
                                    .flex_shrink_0()
                                    .bg(colors.separator),
                            )
                            .child(
                                div()
                                    .id(ElementId::NamedInteger("problem-fixes".into(), ix as u64))
                                    .w(px(m.split_button_chevron_width))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(colors.bg_hovered))
                                    .tooltip(crate::tooltip::Tooltip::text("All Fixes"))
                                    .on_click(move |_, _, cx| {
                                        entity.update(cx, |this, cx| {
                                            if this.close_quick_fixes(cx) {
                                                return;
                                            }
                                            // Under the chevron, 2 below its box
                                            // (`f-chev-menu.png`: 181 under 179).
                                            let origin = this.last_bounds.origin;
                                            let at = this.smart.chevron.get().map(|b| {
                                                point(
                                                    b.origin.x - origin.x,
                                                    b.origin.y + b.size.height + px(2.) - origin.y,
                                                )
                                            });
                                            if let Some(at) = at {
                                                this.open_problem_fixes(
                                                    ix,
                                                    FixAnchor::At(at),
                                                    false,
                                                    cx,
                                                );
                                            }
                                        });
                                    })
                                    .child({
                                        let store = self.smart.chevron.clone();
                                        gpui::canvas(
                                            move |bounds, _, _| store.set(Some(bounds)),
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .size_full()
                                    })
                                    .relative()
                                    .child(crate::assets::icon(
                                        if open {
                                            "expui/general/chevronUp"
                                        } else {
                                            "expui/general/chevronDown"
                                        },
                                        m.icon_size,
                                        colors.text,
                                    )),
                            ),
                    )
                    .into_any_element()
            }
            None => div()
                .pl(px(text_x - m.problems_row_pad_left))
                .h(px(m.problems_expanded_line))
                .flex()
                .items_center()
                .text_color(theme.problems_card_text_secondary)
                .child("No fixes available")
                .into_any_element(),
        };
        div()
            .id(ElementId::NamedInteger("problem-row".into(), ix as u64))
            // Past the card at the sides; first or last, its border over
            // the card's own (`f-ctrle1/2.png`: 107 on a card at 107.5,
            // 231 on one ending 231), else on the rows' boundary (145).
            .mx(px(-(m.problems_card_pad + m.problems_expanded_overhang)))
            .when(first, |d| d.mt(px(-(m.problems_card_pad + 1.))))
            .when(last, |d| d.mb(px(-(m.problems_card_pad + 1.))))
            .border_1()
            .border_color(border)
            .bg(bg)
            .rounded(px(m.popup_radius))
            .pl(px(
                m.problems_row_pad_left + m.problems_expanded_overhang - 1.
            ))
            .pr(px(m.problems_expanded_line_right - 1.))
            .pt(px(m.problems_expanded_pad_top))
            .pb(px(m.problems_expanded_pad_bottom))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_start()
                    .child(
                        div()
                            .h(px(m.problems_expanded_line))
                            .flex()
                            .items_center()
                            .mr(px(m.problem_hover_text_gap))
                            .child(severity_icon(p.severity, true, theme, m)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_height(px(m.problems_expanded_line))
                            .text_color(theme.problems_card_text)
                            .child(wrapped_words(&message)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .ml(px(m.problem_hover_text_gap))
                            .line_height(px(m.problems_expanded_line))
                            .text_color(theme.problems_card_text_secondary)
                            .child(line),
                    ),
            )
            .child(below)
            .into_any_element()
    }
}

/// A preview line's text in runs, the marked ones washed (the line's
/// height, the chars' width).
fn preview_segments(line: &PreviewLine, theme: &Theme, lh: Pixels) -> Vec<AnyElement> {
    let chars: Vec<char> = line.text.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    let piece = |from: usize, to: usize, wash: Option<Hsla>| {
        let text: String = chars[from..to].iter().collect();
        div()
            .h(lh)
            .flex()
            .items_center()
            .flex_shrink_0()
            .when_some(wash, |d, c| d.bg(c))
            .child(SharedString::from(text))
            .into_any_element()
    };
    for (range, mark) in &line.spans {
        let (start, end) = (range.start.min(chars.len()), range.end.min(chars.len()));
        if start > at {
            out.push(piece(at, start, None));
        }
        if end > start {
            out.push(piece(start, end, Some(theme.fixes.mark(*mark))));
        }
        at = end.max(at);
    }
    if at < chars.len() {
        out.push(piece(at, chars.len(), None));
    }
    out
}

/// A message laid out to wrap between words only, as Fleet wraps it
/// ("found" / "`&str`", `f-ctrle2.png`), where gpui's own wrapping
/// would break before a backtick.
fn wrapped_words(text: &str) -> gpui::Div {
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    let last = words.len().saturating_sub(1);
    div()
        .flex()
        .flex_wrap()
        .children(words.into_iter().enumerate().map(|(i, w)| {
            div()
                .whitespace_nowrap()
                .child(SharedString::from(if i < last {
                    format!("{w} ")
                } else {
                    w.to_string()
                }))
        }))
}

pub(crate) fn severity_glyph_text(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "✗",
        Severity::Warning => "▲",
        Severity::Weak => "△",
        Severity::Info => "●",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_sort_puts_the_worst_first_and_keeps_places_within() {
        let p = [
            (Severity::Warning, 34),
            (Severity::Error, 39),
            (Severity::Info, 2),
            (Severity::Error, 5),
        ];
        assert_eq!(sorted_order(&p, ProblemSort::LineNumber), vec![2, 3, 0, 1]);
        assert_eq!(sorted_order(&p, ProblemSort::Severity), vec![3, 1, 0, 2]);
    }

    #[test]
    fn a_message_is_shown_on_one_line() {
        assert_eq!(
            one_line("mismatched types\nexpected `u32`, found `&str`"),
            "mismatched types expected `u32`, found `&str`"
        );
        assert_eq!(one_line("one"), "one");
    }

    #[test]
    fn the_primary_fix_comes_first() {
        // (preferred, quick fix)
        assert_eq!(
            primary_first(&[(false, false), (false, true), (true, true)]),
            vec![2, 0, 1]
        );
        assert_eq!(primary_first(&[(false, false), (false, true)]), vec![1, 0]);
        assert_eq!(primary_first(&[(false, false), (false, false)]), vec![0, 1]);
        assert!(primary_first(&[]).is_empty());
    }
}
