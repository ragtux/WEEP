//! WEEP's skins: `fleet`, the default and the reference, and `tui`, a spike of
//! a skin that looks like a terminal program but is drawn as a GUI. In `tui`
//! everything sits on a grid of character cells (the mono font's advance by a
//! fixed line pitch). Box-drawing is painted as geometry on the cell centres,
//! not set as glyphs, so lines join across rows at any line height.
//!
//! Fleet has no such setting, so it is WEEP's own key, `weep.skin` (live
//! reloaded, and a row in Settings > General); `--skin` or `WEEP_SKIN`
//! override it for one run.
//! The design for every element is `docs/tui-skin.md`; the shared pieces
//! (the cell, frames, boxes, rules, scroll bars, buttons) are here.

use crate::settings::AppSettings;
use crate::theme::{Metrics, Theme};
use gpui::{
    canvas, div, point, prelude::*, px, quad, size, AnyElement, App, BorderStyle, Bounds, Div,
    ElementId, Global, Hsla, Pixels, Stateful, Window,
};
use std::cell::Cell as Shared;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Skin {
    #[default]
    Fleet,
    Tui,
}

impl Global for Skin {}

impl Skin {
    pub fn parse(s: &str) -> Option<Skin> {
        match s {
            "fleet" => Some(Skin::Fleet),
            "tui" => Some(Skin::Tui),
            _ => None,
        }
    }

    pub fn current(cx: &App) -> Skin {
        cx.try_global::<Skin>().copied().unwrap_or_default()
    }
}

/// Line pitch over font size: roomier than a terminal's 1.2, which the grid
/// can afford because no box-drawing glyph has to span the gap.
pub const LINE: f32 = 1.5;

/// One character cell, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub w: f32,
    pub h: f32,
    pub font_size: f32,
}

impl Cell {
    /// The grid's cell for the current settings: the mono font's advance at
    /// `editor.fontSize` times the zoom, by `editor.lineSpacing` (else
    /// `LINE`) of it, rounded to whole pixels so rows never drift. One size
    /// for the whole window, as a terminal has: the editor's text sits on
    /// the same grid as the frames, the tree and the status bar.
    pub fn current(cx: &App) -> Cell {
        let m = cx.global::<Metrics>();
        let theme = cx.global::<Theme>();
        let settings = &cx.global::<AppSettings>().settings;
        let font_size = settings.editor_font_size() * m.zoom;
        let spacing = settings.editor_line_spacing().unwrap_or(LINE);
        let text = cx.text_system();
        let id = text.resolve_font(&gpui::font(theme.mono_font.clone()));
        let w = text
            .advance(id, px(font_size), 'W')
            .map(|s| f32::from(s.width))
            .unwrap_or(font_size * 0.6);
        Cell {
            w: w.max(1.),
            h: (font_size * spacing).round().max(1.),
            font_size,
        }
    }

    /// `n` columns, in pixels.
    pub fn cols(&self, n: usize) -> Pixels {
        px(n as f32 * self.w)
    }

    /// `n` rows, in pixels.
    pub fn rows(&self, n: usize) -> Pixels {
        px(n as f32 * self.h)
    }

    /// The columns `text` takes: one per char (no wide glyphs on the grid).
    pub fn text_cols(text: &str) -> usize {
        text.chars().count()
    }

    /// Whole cells in `extent` logical pixels, `w` or `h`. Half a pixel of
    /// slack: an area sized in exact cells may come back a hair short once
    /// layout snaps it to device pixels.
    pub fn fit(extent: Pixels, pitch: f32) -> usize {
        ((f32::from(extent) + 0.5) / pitch).floor().max(0.) as usize
    }
}

/// Asks for another frame once this one is drawn: the grid is read back
/// while painting, and gpui ignores a `refresh` made during a draw (a skin
/// switched by the settings file came up empty until something else redrew).
pub fn redraw(window: &Window) {
    window.on_next_frame(|window, _| window.refresh());
}

/// A stroke for the grid's lines: one device pixel per zoom step, at least one.
pub fn stroke(window: &Window, m: &Metrics) -> f32 {
    let scale = window.scale_factor();
    (m.zoom * scale).round().max(1.) / scale
}

/// `v` on the device-pixel grid, so a 1 px line is never smeared over two.
pub fn snap(window: &Window, v: f32) -> f32 {
    let scale = window.scale_factor();
    (v * scale).round() / scale
}

/// Paints a frame round `cols` x `rows` cells from `origin`: a rounded
/// rectangle through the centres of the outer cells, as `╭─╮ │ ╰─╯` would
/// sit, but drawn; and a `├──┤` rule across the centre of each row in
/// `rules` (counted from the top), joining both sides.
#[allow(clippy::too_many_arguments)]
pub fn paint_frame(
    window: &mut Window,
    origin: gpui::Point<Pixels>,
    cell: Cell,
    cols: usize,
    rows: usize,
    rules: &[usize],
    color: Hsla,
    m: &Metrics,
) {
    if cols < 2 || rows < 2 {
        return;
    }
    let t = stroke(window, m);
    let x = snap(window, f32::from(origin.x) + cell.w / 2.) - t / 2.;
    let y = snap(window, f32::from(origin.y) + cell.h / 2.) - t / 2.;
    let w = snap(window, (cols - 1) as f32 * cell.w) + t;
    let h = snap(window, (rows - 1) as f32 * cell.h) + t;
    window.paint_quad(quad(
        Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
        px(cell.w * 0.75),
        gpui::transparent_black(),
        px(t),
        color,
        BorderStyle::Solid,
    ));
    for &row in rules {
        if row == 0 || row + 1 >= rows {
            continue;
        }
        let ry = snap(
            window,
            f32::from(origin.y) + row as f32 * cell.h + cell.h / 2.,
        ) - t / 2.;
        window.paint_quad(gpui::fill(
            Bounds::new(point(px(x), px(ry)), size(px(w), px(t))),
            color,
        ));
    }
}

/// A box of exactly `cols` x `rows` cells on `bg` (whole cells, the frame's
/// own included, as a terminal fills them): the frame in `color`, a rule
/// across each row of `rules`, `strip` set into the top edge from the third
/// column (a title, tabs) and `body` inside, one cell in from every side.
/// The tui skin's popups, menus, dialogs and tooltips are boxes; the caller
/// positions the returned div and adds its handlers.
#[allow(clippy::too_many_arguments)]
pub fn boxed(
    cell: Cell,
    cols: usize,
    rows: usize,
    strip: Vec<AnyElement>,
    rules: Vec<usize>,
    body: AnyElement,
    bg: Hsla,
    color: Hsla,
    theme: &Theme,
    m: Metrics,
) -> Div {
    let paint = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            paint_frame(window, bounds.origin, cell, cols, rows, &rules, color, &m);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    div()
        .relative()
        .flex_shrink_0()
        .w(cell.cols(cols))
        .h(cell.rows(rows))
        .bg(bg)
        .font_family(theme.mono_font.clone())
        .text_size(px(cell.font_size))
        .line_height(px(cell.h))
        .child(
            div()
                .absolute()
                .left(px(cell.w))
                .top(px(cell.h))
                .w(cell.cols(cols.saturating_sub(2)))
                .h(cell.rows(rows.saturating_sub(2)))
                .overflow_hidden()
                .child(body),
        )
        .child(paint)
        .when(cols > 4 && !strip.is_empty(), |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .left(cell.cols(2))
                    .max_w(cell.cols(cols - 4))
                    .h(px(cell.h))
                    .overflow_hidden()
                    .flex()
                    .bg(bg)
                    .children(strip),
            )
        })
}

/// A title set into a frame's top edge: ` text ` on the box's background,
/// so the line stops a cell short of it on either side.
pub fn title(text: impl Into<gpui::SharedString>, color: Hsla) -> AnyElement {
    let text: gpui::SharedString = text.into();
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_color(color)
        .child(gpui::SharedString::from(format!(" {text} ")))
        .into_any_element()
}

/// A row with a `─` line through its centre, `cols` cells long: a
/// separator inside a body (a rule joining a frame is `boxed`'s `rules`).
pub fn rule(cell: Cell, cols: usize, color: Hsla, m: Metrics) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let t = stroke(window, &m);
            let y = snap(window, f32::from(bounds.origin.y) + cell.h / 2.) - t / 2.;
            let x = snap(window, f32::from(bounds.origin.x));
            let w = snap(window, cols as f32 * cell.w);
            window.paint_quad(gpui::fill(
                Bounds::new(point(px(x), px(y)), size(px(w), px(t))),
                color,
            ));
        },
    )
    .w(cell.cols(cols))
    .h(px(cell.h))
    .flex_shrink_0()
}

/// Paints a scroll bar in a column one cell wide (`bounds`, whole rows): a
/// rail through the column's centre and a thumb half a cell wide, both in
/// whole rows (at least one), placed by `offset` over `total - visible`
/// (any unit: rows, pixels). Nothing when everything is visible.
#[allow(clippy::too_many_arguments)]
pub fn paint_scrollbar(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    cell: Cell,
    offset: f32,
    visible: f32,
    total: f32,
    rail: Option<Hsla>,
    thumb: Hsla,
    m: &Metrics,
) {
    let rows = Cell::fit(bounds.size.height, cell.h);
    if rows == 0 || total <= visible || visible <= 0. {
        return;
    }
    let len = ((rows as f32 * visible / total).round() as usize).clamp(1, rows);
    let room = (rows - len) as f32;
    let start = ((offset / (total - visible)).clamp(0., 1.) * room).round() as usize;
    let x0 = f32::from(bounds.origin.x);
    let y0 = f32::from(bounds.origin.y);
    if let Some(rail) = rail {
        let t = stroke(window, m);
        let x = snap(window, x0 + cell.w / 2.) - t / 2.;
        window.paint_quad(gpui::fill(
            Bounds::new(
                point(px(x), px(snap(window, y0 + cell.h / 2.))),
                size(px(t), px(snap(window, (rows - 1) as f32 * cell.h))),
            ),
            rail,
        ));
    }
    let w = snap(window, cell.w / 2.);
    let inset = snap(window, cell.h * 0.15);
    let x = snap(window, x0 + (cell.w - w) / 2.);
    let y = snap(window, y0 + start as f32 * cell.h) + inset;
    let h = snap(window, len as f32 * cell.h) - 2. * inset;
    window.paint_quad(quad(
        Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
        px(w / 2.),
        thumb,
        px(0.),
        gpui::transparent_black(),
        BorderStyle::Solid,
    ));
}

/// A button in the tui skin: `[ Label ]` in whole cells. A primary button
/// is a filled block (reverse video in the accent colour); the others are
/// bracketed text that a hover fills.
pub fn button(
    id: impl Into<ElementId>,
    label: &str,
    primary: bool,
    theme: &Theme,
    cell: Cell,
) -> Stateful<Div> {
    let text = format!("[ {label} ]");
    let cols = Cell::text_cols(&text);
    let d = div()
        .id(id.into())
        .flex_shrink_0()
        .w(cell.cols(cols))
        .h(px(cell.h))
        .whitespace_nowrap()
        .cursor_pointer()
        .child(gpui::SharedString::from(text));
    if primary {
        d.bg(theme.button_primary_bg)
            .text_color(theme.button_primary_text)
            .hover(|s| s.bg(theme.button_primary_bg_hovered))
    } else {
        d.text_color(theme.button_secondary_text)
            .hover(|s| s.bg(theme.button_secondary_bg_hovered))
    }
}

/// A check box's three cells: `[x]` or `[ ]`.
pub fn checkbox(on: bool) -> &'static str {
    if on {
        "[x]"
    } else {
        "[ ]"
    }
}

/// What an island sets on its frame besides the top strip.
#[derive(Default)]
pub struct Edges {
    /// Set into the top edge at its right end, two cells in (a badge).
    pub top_end: Vec<AnyElement>,
    /// Set into the bottom edge from the third column (key hints, a summary).
    pub bottom: Vec<AnyElement>,
    /// Laid over the right edge between the corners: one cell wide and
    /// `rows - 2` high, so a scroll bar's thumb sits on the frame line.
    pub right: Option<AnyElement>,
    /// Rules across the frame (`├──┤`), counted up from the bottom edge:
    /// 2 is the centre of the second row above it (a one-row command line
    /// under the rule).
    pub rules_from_bottom: Vec<usize>,
    /// Rules across the frame counted down from the top edge: 2 is the row
    /// under the body's first row.
    pub rules_from_top: Vec<usize>,
    /// Vertical rules `(column, row)` in the frame's cells: from the rule
    /// across `row` (`┬`) down to the bottom edge (`┴`).
    pub vrules: Vec<(usize, usize)>,
}

/// An island in the tui skin: `frame` round its whole cells (`grid`, read
/// back while painting, so a resize settles a frame later), `strip` set into
/// the top edge from the third column (tabs, a title), and `body` inside,
/// one cell in from every side and sized in whole cells.
pub fn framed(
    cell: Cell,
    grid: &Rc<Shared<(usize, usize)>>,
    strip: Vec<gpui::AnyElement>,
    body: gpui::AnyElement,
    theme: &Theme,
    m: Metrics,
    focused: bool,
) -> gpui::AnyElement {
    framed_edges(cell, grid, strip, Edges::default(), body, theme, m, focused)
}

/// `framed`, with `edges` set into the frame as well.
#[allow(clippy::too_many_arguments)]
pub fn framed_edges(
    cell: Cell,
    grid: &Rc<Shared<(usize, usize)>>,
    strip: Vec<gpui::AnyElement>,
    edges: Edges,
    body: gpui::AnyElement,
    theme: &Theme,
    m: Metrics,
    focused: bool,
) -> gpui::AnyElement {
    let (cols, rows) = grid.get();
    let measure = {
        let grid = grid.clone();
        canvas(
            move |bounds, window, _| {
                let fit = (
                    Cell::fit(bounds.size.width, cell.w),
                    Cell::fit(bounds.size.height, cell.h),
                );
                if grid.get() != fit {
                    grid.set(fit);
                    redraw(window);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    };
    let color = if focused {
        theme.border_focused
    } else {
        theme.border
    };
    let rules: Vec<usize> = edges
        .rules_from_bottom
        .iter()
        .filter_map(|k| rows.saturating_sub(1).checked_sub(*k))
        .chain(edges.rules_from_top.iter().copied())
        .collect();
    let vrules: Vec<(usize, usize)> = edges
        .vrules
        .iter()
        .copied()
        .filter(|&(col, row)| col > 0 && col + 1 < cols && row + 1 < rows)
        .collect();
    let paint = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            paint_frame(window, bounds.origin, cell, cols, rows, &rules, color, &m);
            let t = stroke(window, &m);
            let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            for &(col, row) in &vrules {
                let x = snap(window, ox + col as f32 * cell.w + cell.w / 2.) - t / 2.;
                let y0 = snap(window, oy + row as f32 * cell.h + cell.h / 2.) - t / 2.;
                let y1 = snap(window, oy + (rows - 1) as f32 * cell.h + cell.h / 2.) + t / 2.;
                window.paint_quad(gpui::fill(
                    Bounds::new(point(px(x), px(y0)), size(px(t), px(y1 - y0))),
                    color,
                ));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let bg = theme.island_background;
    let Edges {
        top_end,
        bottom,
        right,
        ..
    } = edges;
    gpui::div()
        .size_full()
        .relative()
        .font_family(theme.mono_font.clone())
        .text_size(px(cell.font_size))
        .line_height(px(cell.h))
        .child(measure)
        .child(paint)
        .child(
            gpui::div()
                .absolute()
                .left(px(cell.w))
                .top(px(cell.h))
                .w(px(cols.saturating_sub(2) as f32 * cell.w))
                .h(px(rows.saturating_sub(2) as f32 * cell.h))
                .overflow_hidden()
                .child(body),
        )
        .when(cols > 6, |d| {
            d.child(
                gpui::div()
                    .absolute()
                    .top_0()
                    .left(px(2. * cell.w))
                    .max_w(px((cols - 4) as f32 * cell.w))
                    .overflow_hidden()
                    .flex()
                    .children(strip),
            )
        })
        .when(cols > 6 && !top_end.is_empty(), |d| {
            d.child(
                gpui::div()
                    .absolute()
                    .top_0()
                    .right(px(2. * cell.w))
                    .h(px(cell.h))
                    .flex()
                    .bg(bg)
                    .children(top_end),
            )
        })
        .when(cols > 6 && rows > 1 && !bottom.is_empty(), |d| {
            d.child(
                gpui::div()
                    .absolute()
                    .top(px((rows - 1) as f32 * cell.h))
                    .left(px(2. * cell.w))
                    .max_w(px((cols - 4) as f32 * cell.w))
                    .h(px(cell.h))
                    .overflow_hidden()
                    .flex()
                    .bg(bg)
                    .children(bottom),
            )
        })
        .when_some(right.filter(|_| cols > 1 && rows > 2), |d, right| {
            d.child(
                gpui::div()
                    .absolute()
                    .left(px((cols - 1) as f32 * cell.w))
                    .top(px(cell.h))
                    .w(px(cell.w))
                    .h(px((rows - 2) as f32 * cell.h))
                    .child(right),
            )
        })
        .into_any_element()
}

/// The tree guides of one row, `rails.len() + 1` levels of two cells each:
/// `│ ` where an ancestor has siblings below, then `├─` or `└─` for the row.
pub fn guides(
    cell: Cell,
    rails: Vec<bool>,
    last: bool,
    color: Hsla,
    m: Metrics,
) -> impl gpui::IntoElement {
    let levels = rails.len() + 1;
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let t = stroke(window, &m);
            let top = f32::from(bounds.origin.y);
            let mid = snap(window, top + cell.h / 2.) - t / 2.;
            let x0 = f32::from(bounds.origin.x);
            let scale = window.scale_factor();
            let column = |k: usize| {
                ((x0 + k as f32 * 2. * cell.w + cell.w / 2.) * scale).round() / scale - t / 2.
            };
            let line = |window: &mut Window, x: f32, y: f32, w: f32, h: f32| {
                window.paint_quad(gpui::fill(
                    Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
                    color,
                ));
            };
            for (k, rail) in rails.iter().enumerate() {
                if *rail {
                    line(window, column(k), top, t, cell.h);
                }
            }
            let x = column(levels - 1);
            let down = if last { mid + t - top } else { cell.h };
            line(window, x, top, t, down);
            let end = snap(window, x0 + levels as f32 * 2. * cell.w - cell.w * 0.35);
            line(window, x, mid, end - x, t);
        },
    )
    .w(px(levels as f32 * 2. * cell.w))
    .h(px(cell.h))
    .flex_shrink_0()
}

/// A file's mark in the tui skin: one glyph, coloured by kind, in place of
/// the icon.
pub fn file_glyph(name: &str, theme: &Theme) -> (&'static str, Hsla) {
    match crate::assets::file_language(name) {
        Some("rust") => ("◆", theme.icon_yellow),
        Some("toml") => ("≡", theme.icon_blue),
        Some("json" | "jsonc") => ("{", theme.icon_green),
        Some("markdown") => ("¶", theme.text_secondary),
        // Fleet's yellow "JS" and blue "TS" tiles, its React atom for both
        // JSX and TSX.
        Some("javascript") => ("▲", theme.icon_yellow),
        Some("typescript") => ("▲", theme.icon_blue),
        Some("javascriptreact" | "typescriptreact") => ("⊛", theme.icon_blue),
        // The web pack's markup: a bracket for HTML, a hash for the style
        // sheets, each dialect in a colour of its own.
        Some("html") => ("<", theme.icon_green),
        Some("css") => ("#", theme.icon_blue),
        Some("scss") => ("#", theme.icon_red),
        Some("less") => ("#", theme.icon_yellow),
        // The web pack's step 7: the components, their letter.
        Some("vue") => ("V", theme.icon_green),
        Some("svelte") => ("S", theme.icon_red),
        Some("astro") => ("A", theme.icon_yellow),
        // C and C++: the letter, each in a colour of its own.
        Some("c") => ("C", theme.icon_blue),
        Some("cpp") => ("C", theme.icon_red),
        _ => match crate::assets::extension(name).as_str() {
            "json5" => ("{", theme.icon_green),
            "lock" => ("■", theme.text_tertiary),
            _ => ("·", theme.text_tertiary),
        },
    }
}

/// An element built once the window and the app are at hand: for a render
/// function that is given only the theme and the metrics (the toolbar, the
/// generic scroll bar) and must ask `Skin::current` or `Cell::current`.
pub fn with_window(
    build: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static,
) -> WithWindow {
    WithWindow(Box::new(build))
}

type Build = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;

#[derive(gpui::IntoElement)]
pub struct WithWindow(Build);

impl gpui::RenderOnce for WithWindow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.0)(window, cx)
    }
}

/// `text` broken into lines of at most `cols` cells, at spaces where it can
/// (a word longer than a line is cut); the text's own newlines are kept.
pub fn wrap(text: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(1);
    let mut out = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split(' ') {
            let mut word: Vec<char> = word.chars().collect();
            loop {
                let have = line.chars().count();
                let gap = usize::from(have > 0);
                if have + gap + word.len() <= cols {
                    if gap == 1 {
                        line.push(' ');
                    }
                    line.extend(word.iter());
                    break;
                }
                if have > 0 {
                    out.push(std::mem::take(&mut line));
                    continue;
                }
                let rest = word.split_off(cols);
                out.push(word.iter().collect());
                word = rest;
            }
        }
        out.push(line);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// `v` rounded down onto the grid's `pitch` (a cell's `w` or `h`).
pub fn floor_to(v: Pixels, pitch: f32) -> Pixels {
    px((f32::from(v) / pitch).floor() * pitch)
}

// ---- popups: the boxes over the editor (Goto, lists, prompts, Smart Mode) ----

/// Paints a vertical rule through the centre of column `col` of a box at
/// `origin`, from the centre of row `from` to the centre of row `to`: it
/// joins a rule or a frame edge at both ends (`┬ │ ┴`).
#[allow(clippy::too_many_arguments)]
pub fn paint_vrule(
    window: &mut Window,
    origin: gpui::Point<Pixels>,
    cell: Cell,
    col: usize,
    from: usize,
    to: usize,
    color: Hsla,
    m: &Metrics,
) {
    if to <= from {
        return;
    }
    let t = stroke(window, m);
    let x = snap(
        window,
        f32::from(origin.x) + col as f32 * cell.w + cell.w / 2.,
    ) - t / 2.;
    let y = snap(
        window,
        f32::from(origin.y) + from as f32 * cell.h + cell.h / 2.,
    ) - t / 2.;
    let h = snap(window, (to - from) as f32 * cell.h) + t;
    window.paint_quad(gpui::fill(
        Bounds::new(point(px(x), px(y)), size(px(t), px(h))),
        color,
    ));
}

/// A strip set into row `row` of a box from column `col` (a title on a
/// rule, key hints in the bottom edge): absolute, on `bg` so the line stops
/// a cell short of it; at most `max_cols` cells wide. Add it to the box.
pub fn edge_strip(
    cell: Cell,
    row: usize,
    col: usize,
    max_cols: usize,
    children: Vec<AnyElement>,
    bg: Hsla,
) -> Div {
    div()
        .absolute()
        .top(cell.rows(row))
        .left(cell.cols(col))
        .max_w(cell.cols(max_cols))
        .h(px(cell.h))
        .overflow_hidden()
        .flex()
        .bg(bg)
        .children(children)
}

/// A strip set into row `row` of a box, ending two cells before its right
/// edge (a count, a toggle at the top edge's right end).
pub fn edge_strip_end(cell: Cell, row: usize, children: Vec<AnyElement>, bg: Hsla) -> Div {
    div()
        .absolute()
        .top(cell.rows(row))
        .right(cell.cols(2))
        .h(px(cell.h))
        .flex()
        .bg(bg)
        .children(children)
}

/// Key hints for a box's bottom edge: ` ⏎ open  esc close `, each key in
/// `text_secondary` and its word in `text_tertiary`.
pub fn hints(pairs: &[(&str, &str)], theme: &Theme) -> Vec<AnyElement> {
    let mut out = Vec::new();
    for (i, (key, word)) in pairs.iter().enumerate() {
        let lead = if i == 0 { " " } else { "  " };
        out.push(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_color(theme.text_secondary)
                .child(gpui::SharedString::from(format!("{lead}{key}")))
                .into_any_element(),
        );
        let tail = if i + 1 == pairs.len() { " " } else { "" };
        out.push(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_color(theme.text_tertiary)
                .child(gpui::SharedString::from(format!(" {word}{tail}")))
                .into_any_element(),
        );
    }
    out
}

/// `text` cut to `cols` cells, ending in `…` when cut.
pub fn fit_text(text: &str, cols: usize) -> String {
    let n = text.chars().count();
    if n <= cols {
        return text.to_string();
    }
    if cols == 0 {
        return String::new();
    }
    let mut s: String = text.chars().take(cols - 1).collect();
    s.push('…');
    s
}

/// A box's left edge on the window's grid of columns: centred.
pub fn centred_x(viewport_width: Pixels, cols: usize, cell: Cell) -> Pixels {
    let all = Cell::fit(viewport_width, cell.w);
    cell.cols(all.saturating_sub(cols) / 2)
}

/// The first visible row of a list drawn in whole rows (rule 6): a wheel
/// moves it by rows, and the selection is revealed when it moves.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowScroll {
    pub top: usize,
    /// Pixels the wheel moved short of a whole row.
    acc: f32,
    /// The row last revealed: a selection that moved is brought into view
    /// once, so the wheel can scroll it out of view afterwards.
    revealed: Option<usize>,
}

impl RowScroll {
    /// Brings `row` into the `visible` rows when it is not the one last
    /// revealed, and keeps `top` inside `total`.
    pub fn follow(&mut self, row: usize, total: usize, visible: usize) {
        if self.revealed != Some(row) {
            self.revealed = Some(row);
            if row < self.top {
                self.top = row;
            } else if visible > 0 && row >= self.top + visible {
                self.top = row + 1 - visible;
            }
        }
        self.top = self.top.min(total.saturating_sub(visible));
    }

    /// Back to the first row (a new list).
    pub fn reset(&mut self) {
        *self = RowScroll::default();
    }

    /// A wheel event over the list: whole rows, true when `top` moved.
    pub fn wheel(
        &mut self,
        event: &gpui::ScrollWheelEvent,
        cell: Cell,
        total: usize,
        visible: usize,
    ) -> bool {
        let dy = f32::from(event.delta.pixel_delta(px(cell.h)).y);
        self.acc -= dy;
        let rows = (self.acc / cell.h).trunc();
        if rows == 0. {
            return false;
        }
        self.acc -= rows * cell.h;
        let max = total.saturating_sub(visible) as isize;
        let top = (self.top as isize + rows as isize).clamp(0, max.max(0)) as usize;
        let moved = top != self.top;
        self.top = top;
        moved
    }
}

// ---- the tools' pieces (Search, Git, History, Changed Files, Run) ----------

/// Measures its parent in whole cells into `grid` while painting (laid out
/// absolutely over it): for a body that lays out by columns. A change asks
/// for another frame, as `framed` does.
pub fn measure(cell: Cell, grid: &Rc<Shared<(usize, usize)>>) -> impl IntoElement {
    let grid = grid.clone();
    canvas(
        move |bounds, window, _| {
            let fit = (
                Cell::fit(bounds.size.width, cell.w),
                Cell::fit(bounds.size.height, cell.h),
            );
            if grid.get() != fit {
                grid.set(fit);
                redraw(window);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Paints a vertical line through the centre of the cell column whose left
/// edge is `x`, from `y0` to `y1` (a `│` joining across rows).
#[allow(clippy::too_many_arguments)]
pub fn paint_vline(
    window: &mut Window,
    x: f32,
    y0: f32,
    y1: f32,
    cell: Cell,
    color: Hsla,
    m: &Metrics,
) {
    let t = stroke(window, m);
    let x = snap(window, x + cell.w / 2.) - t / 2.;
    let y0 = snap(window, y0);
    let y1 = snap(window, y1);
    if y1 > y0 {
        window.paint_quad(gpui::fill(
            Bounds::new(point(px(x), px(y0)), size(px(t), px(y1 - y0))),
            color,
        ));
    }
}

/// One cell column `rows` high with a line through its centre: a `│`
/// separator that joins the rows above and below it.
pub fn vrule(cell: Cell, rows: usize, color: Hsla, m: Metrics) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let y = f32::from(bounds.origin.y);
            paint_vline(
                window,
                f32::from(bounds.origin.x),
                y,
                y + rows as f32 * cell.h,
                cell,
                color,
                &m,
            );
        },
    )
    .w(px(cell.w))
    .h(cell.rows(rows))
    .flex_shrink_0()
}

/// A section heading inside a body: a rule `cols` cells long with `strip`
/// set in from the third column on `bg` (`── Changes 3 ──────`).
pub fn section(
    cell: Cell,
    cols: usize,
    strip: Vec<AnyElement>,
    color: Hsla,
    bg: Hsla,
    m: Metrics,
) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .w(cell.cols(cols))
        .h(px(cell.h))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(rule(cell, cols, color, m)),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left(cell.cols(2))
                .max_w(cell.cols(cols.saturating_sub(4)))
                .h(px(cell.h))
                .overflow_hidden()
                .whitespace_nowrap()
                .flex()
                .bg(bg)
                .children(strip),
        )
}

/// An option toggle in whole cells, `[Aa]`: filled when on (reverse video),
/// a hover fills it when off.
pub fn toggle(
    id: impl Into<ElementId>,
    label: &str,
    on: bool,
    theme: &Theme,
    cell: Cell,
) -> Stateful<Div> {
    let text = format!("[{label}]");
    let d = div()
        .id(id.into())
        .flex_shrink_0()
        .w(cell.cols(Cell::text_cols(&text)))
        .h(px(cell.h))
        .whitespace_nowrap()
        .cursor_pointer()
        .child(gpui::SharedString::from(text));
    if on {
        d.bg(theme.toggle_on_bg)
            .text_color(theme.toggle_on_text)
            .hover(|s| s.bg(theme.toggle_on_bg_hovered))
    } else {
        d.text_color(theme.toggle_off_text)
            .hover(|s| s.bg(theme.toggle_off_bg_hovered))
    }
}

// ---- scroll bars on an island's frame ----------------------------------------

/// One list's scroll bar on its island's right frame line: the list's first
/// row, the rows it shows and all its rows, the window `y` of its first row
/// (recorded while prepainting, so the frame paints it in the same frame)
/// and how to move it.
/// Moves a list's first row (a `FrameBar`'s drag or page).
type ScrollTo = Box<dyn Fn(usize, &mut App)>;

struct FrameBar {
    top: usize,
    visible: usize,
    total: usize,
    y: Shared<f32>,
    scroll_to: ScrollTo,
}

impl FrameBar {
    /// The thumb's first row and length, as `paint_scrollbar` places it.
    fn thumb(&self) -> (usize, usize) {
        let rows = self.visible;
        let len = ((rows as f32 * rows as f32 / self.total as f32).round() as usize).clamp(1, rows);
        let room = (rows - len) as f32;
        let max = (self.total - rows) as f32;
        let start = ((self.top as f32 / max).clamp(0., 1.) * room).round() as usize;
        (start, len)
    }
}

/// The scroll bars a view's lists set on its island's right frame line
/// (`Edges.right`), so a tool or tab keeps its lists' bars on the frame
/// as the editor does. The view clears it at the start of each render and
/// each list `add`s its bar; the island paints them with `edge`. A bar
/// drags by whole rows and a click on its rail pages.
#[derive(Clone, Default)]
pub struct FrameBars {
    bars: Rc<std::cell::RefCell<Vec<Rc<FrameBar>>>>,
    /// The bar being dragged and where in its thumb it was grabbed.
    drag: Rc<Shared<Option<(usize, f32)>>>,
}

impl FrameBars {
    /// Forgets the last render's bars.
    pub fn clear(&self) {
        self.bars.borrow_mut().clear();
    }

    /// A list of `total` rows showing `visible` from `top`: returns the
    /// element to lay over the list (absolute, at its first row) that
    /// tells the frame where the list is. Nothing when it all fits.
    pub fn add(
        &self,
        top: usize,
        visible: usize,
        total: usize,
        scroll_to: impl Fn(usize, &mut App) + 'static,
    ) -> AnyElement {
        if visible == 0 || total <= visible {
            return div().into_any_element();
        }
        let bar = Rc::new(FrameBar {
            top,
            visible,
            total,
            y: Shared::new(f32::NAN),
            scroll_to: Box::new(scroll_to),
        });
        self.bars.borrow_mut().push(bar.clone());
        canvas(
            move |bounds, _, _| bar.y.set(f32::from(bounds.origin.y)),
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    /// The island's right edge (`Edges.right`): each bar beside its list,
    /// on the frame line, with its drag and paging.
    pub fn edge(&self, cell: Cell, thumb: Hsla, m: Metrics) -> AnyElement {
        let bars = self.bars.clone();
        let drag = self.drag.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let bars: Vec<Rc<FrameBar>> = bars.borrow().clone();
                let x = bounds.origin.x;
                for bar in &bars {
                    if bar.y.get().is_nan() {
                        continue;
                    }
                    let b = Bounds::new(
                        point(x, px(bar.y.get())),
                        size(px(cell.w), cell.rows(bar.visible)),
                    );
                    paint_scrollbar(
                        window,
                        b,
                        cell,
                        bar.top as f32,
                        bar.visible as f32,
                        bar.total as f32,
                        None,
                        thumb,
                        &m,
                    );
                }
                let hit = {
                    let bars = bars.clone();
                    move |p: gpui::Point<Pixels>| {
                        if p.x < x || p.x >= x + px(cell.w) {
                            return None;
                        }
                        bars.iter().position(|b| {
                            let y = b.y.get();
                            !y.is_nan()
                                && f32::from(p.y) >= y
                                && f32::from(p.y) < y + b.visible as f32 * cell.h
                        })
                    }
                };
                let (down_bars, down_drag) = (bars.clone(), drag.clone());
                window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, _, cx| {
                    if !phase.bubble() || e.button != gpui::MouseButton::Left {
                        return;
                    }
                    let Some(i) = hit(e.position) else {
                        return;
                    };
                    let bar = &down_bars[i];
                    let (start, len) = bar.thumb();
                    let rel = f32::from(e.position.y) - bar.y.get();
                    let row = (rel / cell.h).floor() as usize;
                    if row < start {
                        (bar.scroll_to)(bar.top.saturating_sub(bar.visible), cx);
                    } else if row >= start + len {
                        let max = bar.total - bar.visible;
                        (bar.scroll_to)((bar.top + bar.visible).min(max), cx);
                    } else {
                        down_drag.set(Some((i, rel - start as f32 * cell.h)));
                    }
                    cx.stop_propagation();
                });
                let (move_bars, move_drag) = (bars, drag.clone());
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                    let Some((i, grab)) = move_drag.get() else {
                        return;
                    };
                    if !phase.bubble() {
                        return;
                    }
                    let Some(bar) = move_bars.get(i).filter(|_| e.dragging()) else {
                        move_drag.set(None);
                        return;
                    };
                    let (_, len) = bar.thumb();
                    let room = (bar.visible - len) as f32 * cell.h;
                    if room <= 0. {
                        return;
                    }
                    let y = f32::from(e.position.y) - bar.y.get() - grab;
                    let max = (bar.total - bar.visible) as f32;
                    let to = ((y / room).clamp(0., 1.) * max).round() as usize;
                    if to != bar.top {
                        (bar.scroll_to)(to, cx);
                    }
                });
                let up_drag = drag.clone();
                window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, _| {
                    up_drag.set(None);
                });
            },
        )
        .size_full()
        .into_any_element()
    }
}

/// Rule 3 (`docs/tui-skin.md`): every glyph the tui skin sets is the mono
/// font's. The bundled JetBrains Mono is read here through its `cmap`
/// table (no font crate: the few lines below suffice), and every char
/// beyond ASCII in a string or char literal of this crate's code outside
/// its tests is looked up in the Regular and the Bold. That covers the tui
/// skin's tables (file glyphs, kind marks, empty tools, hints, buttons)
/// and, more strictly than needed, the Fleet skin's words too, which
/// today use no char the mono font lacks.
#[cfg(test)]
mod glyph_tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    fn u16_at(b: &[u8], at: usize) -> u32 {
        u16::from_be_bytes([b[at], b[at + 1]]) as u32
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    /// Whether the font maps `c` to a glyph, by its Unicode `cmap`
    /// subtable: format 12 when there is one, else format 4.
    struct Cmap {
        font: Vec<u8>,
        format12: Option<usize>,
        format4: Option<usize>,
    }

    impl Cmap {
        fn read(path: &Path) -> Cmap {
            let font = std::fs::read(path).unwrap();
            let tables = u16_at(&font, 4) as usize;
            let cmap = (0..tables)
                .map(|i| 12 + 16 * i)
                .find(|&r| &font[r..r + 4] == b"cmap")
                .map(|r| u32_at(&font, r + 8) as usize)
                .expect("a cmap table");
            let (mut format12, mut format4) = (None, None);
            for i in 0..u16_at(&font, cmap + 2) as usize {
                let rec = cmap + 4 + 8 * i;
                let (platform, encoding) = (u16_at(&font, rec), u16_at(&font, rec + 2));
                let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
                let at = cmap + u32_at(&font, rec + 4) as usize;
                match u16_at(&font, at) {
                    12 if unicode => format12 = Some(at),
                    4 if unicode => format4 = Some(at),
                    _ => {}
                }
            }
            Cmap {
                font,
                format12,
                format4,
            }
        }

        fn has(&self, c: char) -> bool {
            let c = c as u32;
            let b = &self.font;
            if let Some(at) = self.format12 {
                return (0..u32_at(b, at + 12) as usize).any(|g| {
                    let g = at + 16 + 12 * g;
                    let (start, end, glyph) = (u32_at(b, g), u32_at(b, g + 4), u32_at(b, g + 8));
                    start <= c && c <= end && glyph + (c - start) != 0
                });
            }
            let at = self.format4.expect("a Unicode cmap subtable");
            if c > 0xFFFF {
                return false;
            }
            let segs = u16_at(b, at + 6) as usize / 2;
            let ends = at + 14;
            let starts = ends + 2 * segs + 2;
            let deltas = starts + 2 * segs;
            let offsets = deltas + 2 * segs;
            (0..segs).any(|i| {
                let (start, end) = (u16_at(b, starts + 2 * i), u16_at(b, ends + 2 * i));
                if c < start || c > end {
                    return false;
                }
                let (delta, offset) = (u16_at(b, deltas + 2 * i), u16_at(b, offsets + 2 * i));
                let glyph = if offset == 0 {
                    c + delta
                } else {
                    let g = u16_at(
                        b,
                        offsets + 2 * i + offset as usize + 2 * (c - start) as usize,
                    );
                    if g == 0 {
                        0
                    } else {
                        g + delta
                    }
                };
                glyph & 0xFFFF != 0
            })
        }
    }

    fn fonts() -> Vec<(&'static str, Cmap)> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts");
        ["JetBrainsMono-Regular.ttf", "JetBrainsMono-Bold.ttf"]
            .into_iter()
            .map(|name| (name, Cmap::read(&dir.join(name))))
            .collect()
    }

    /// The chars beyond ASCII in the string and char literals of `src`,
    /// leaving out comments and every item under `#[cfg(test)]` (test data
    /// has CJK and emoji on purpose).
    fn literal_chars(src: &str) -> Vec<(char, usize)> {
        let s: Vec<char> = src.chars().collect();
        let mut out = Vec::new();
        let (mut i, mut line) = (0, 1);
        // `Some(depth)` while inside an item under `#[cfg(test)]`; `Some(0)`
        // between the attribute and the item's opening brace.
        let mut skip: Option<usize> = None;
        let mut pending = false;
        let starts = |i: usize, pat: &str| {
            pat.chars()
                .enumerate()
                .all(|(k, p)| s.get(i + k) == Some(&p))
        };
        while i < s.len() {
            let c = s[i];
            if c == '\n' {
                line += 1;
                i += 1;
            } else if starts(i, "//") {
                while i < s.len() && s[i] != '\n' {
                    i += 1;
                }
            } else if starts(i, "/*") {
                while i < s.len() && !starts(i, "*/") {
                    line += (s[i] == '\n') as usize;
                    i += 1;
                }
                i += 2;
            } else if starts(i, "#[cfg(test)]") {
                if skip.is_none() {
                    pending = true;
                }
                i += 12;
            } else if c == '{' {
                if pending {
                    pending = false;
                    skip = Some(1);
                } else if let Some(d) = skip.as_mut() {
                    *d += 1;
                }
                i += 1;
            } else if c == '}' {
                if let Some(d) = skip.as_mut() {
                    *d -= 1;
                    if *d == 0 {
                        skip = None;
                    }
                }
                i += 1;
            } else if c == ';' && pending {
                // `#[cfg(test)] mod name;` or a `use`: nothing braced follows.
                pending = false;
                i += 1;
            } else if c == '"' || (c == 'r' && matches!(s.get(i + 1), Some('"') | Some('#'))) {
                // A string, raw (`r"…"`, `r#"…"#`) or not.
                let raw = c == 'r';
                let mut hashes = 0;
                if raw {
                    i += 1;
                    while s.get(i) == Some(&'#') {
                        hashes += 1;
                        i += 1;
                    }
                    if s.get(i) != Some(&'"') {
                        continue;
                    }
                }
                i += 1;
                while i < s.len() {
                    let d = s[i];
                    if !raw && d == '\\' {
                        line += (s.get(i + 1) == Some(&'\n')) as usize;
                        i += 2;
                        continue;
                    }
                    if d == '"' && (0..hashes).all(|k| s.get(i + 1 + k) == Some(&'#')) {
                        i += 1 + hashes;
                        break;
                    }
                    if d == '\n' {
                        line += 1;
                    } else if !d.is_ascii() && skip.is_none() {
                        out.push((d, line));
                    }
                    i += 1;
                }
            } else if c == '\'' {
                // A char literal (`'x'`, `'\n'`, `'"'`), else a lifetime.
                let close = if s.get(i + 1) == Some(&'\\') {
                    (i + 3..(i + 12).min(s.len())).find(|&k| s[k] == '\'')
                } else {
                    (s.get(i + 2) == Some(&'\'')).then_some(i + 2)
                };
                match close {
                    Some(end) => {
                        for &d in &s[i + 1..end] {
                            if !d.is_ascii() && skip.is_none() {
                                out.push((d, line));
                            }
                        }
                        i = end + 1;
                    }
                    None => i += 1,
                }
            } else {
                i += 1;
            }
        }
        out
    }

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn the_font_table_reads_as_it_should() {
        for (name, font) in fonts() {
            for c in ['a', '◆', '▾', '…', '⏎', '↩', '↪', '⊡', '⌸', '⋮'] {
                assert!(font.has(c), "{name} has {c}");
            }
            for c in ['↵', '↳', '⌕', '▣', '▤', '▦', '⫶', '☐', '↻', '◷'] {
                assert!(!font.has(c), "{name} lacks {c}");
            }
        }
    }

    #[test]
    fn the_literals_are_read_and_tests_left_out() {
        let src = "let a = \"◆ x\"; // ↵ in a comment\n\
                   let b = '▾'; let c: &'static str = r#\"⏎\"#;\n\
                   /* ⌕ */ let d = \"http://x\";\n\
                   #[cfg(test)]\nmod tests { fn f() { let e = \"↵ {\"; let f = '}'; } }\n\
                   let g = \"…\";";
        let found: Vec<(char, usize)> = literal_chars(src);
        assert_eq!(found, vec![('◆', 1), ('▾', 2), ('⏎', 2), ('…', 6)]);
    }

    #[test]
    fn every_glyph_the_code_sets_is_in_the_bundled_mono_font() {
        let fonts = fonts();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        files.sort();
        let mut missing: BTreeMap<(char, &str), Vec<String>> = BTreeMap::new();
        for file in &files {
            let text = std::fs::read_to_string(file).unwrap();
            for (c, line) in literal_chars(&text) {
                for (name, font) in &fonts {
                    if !font.has(c) {
                        let at = file.strip_prefix(&root).unwrap().display();
                        missing
                            .entry((c, name))
                            .or_default()
                            .push(format!("{at}:{line}"));
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "chars the bundled JetBrains Mono lacks (rule 3 of docs/tui-skin.md): {missing:?}"
        );
    }
}
