//! The code editor: an [`EditorView`] entity holding a cursor (one or more
//! carets) and a scroll position on a shared [`Document`], and the
//! [`EditorElement`] that lays its visible lines out and paints them,
//! Fleet-style: a gutter of right-aligned line numbers and fold chevrons, the
//! current line washed across the whole width, the caret two pixels wide, a
//! thin scrollbar on the right with marks. Two views on one document (a file
//! in two splits) edit the same buffer; each keeps its own cursor, folds and
//! scroll, which follow the other's edits.
//!
//! Buffer rows map to display rows through a [`DisplayMap`]: a folded block
//! hides its rows, a soft-wrapped line takes several. Text is painted a
//! display row at a time through gpui's shaper; only the rows in view are
//! shaped each frame, so the cost is the viewport, not the file. Inlay
//! hints are in the text the shaper gets, never in the buffer (`inlay`).

mod annotate; // M9: line-end notes, gutter marks, coverage stripes
mod blame; // M10: the blame column in Fleet's form
mod bookmarks; // M12: the toggle, the gutter mark
pub mod debug; // M8: quick evaluate (agent E)
mod embed; // M10: a view hosted at its full height (the merge card's result)
mod expansion; // M9: the macro expansion popup
mod inlay;
mod markers; // M10: a conflicted file's marker blocks and their chips
pub mod problems; // M10: the problem cards, their sort and the quick fixes popup
mod read_only; // M10: the read-only card and the big-file empty state
pub mod rename;
mod selection_shape; // a selection's outline over its rows, as Fleet's
pub mod smart;
pub use embed::{follow_in, Embed};
mod snippet;
pub mod spell; // the spellchecker's autocorrect, rows and fixes
mod vim; // vim mode in the view (`vimEmulationEnabled`; `crate::vim` holds the rest)
mod wheel; // the wheel's glide (`smoothScrolling`) // M10: snippet sessions (`insert-snippet`, completion snippets)

use crate::actions::*;
use crate::breakpoints::{BreakpointStore, Look};
use crate::debugger::Debugger;
use crate::document::{Document, DocumentEvent, Problem, Severity};
use crate::settings::AppSettings;
use crate::skin::{self, Cell, Skin};
use crate::theme::{
    metrics::{
        CARET_BLINK_MS, EDITOR_OVERSCROLL_LINES, EDITOR_SCROLL_MARGIN_BOTTOM_LINES,
        EDITOR_SCROLL_MARGIN_COLUMNS, EDITOR_SCROLL_MARGIN_TOP_LINES, INLAY_HINT_MAX_CHARS,
    },
    Metrics, Theme,
};
use crate::tooltip::Tooltip;
use gpui::{
    deferred, div, fill, point, prelude::*, px, relative, size, App, Bounds, BoxShadow,
    ClipboardItem, ContentMask, Context, Corners, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font,
    FontFeatures, FontStyle, FontWeight, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollWheelEvent, ShapedLine, SharedString, Style, Task, TextAlign, TextRun,
    UTF16Selection, Window,
};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use weep_settings::{CaretShape, LineNumbers, Settings};
use weep_syntax::{enclosing_heads, Fold, Language};
use weep_text::analysis;
use weep_text::{Buffer, Cursor, Edit, Point as TextPoint, Selection};

/// What the view tells the workspace: the document changed under it (so a
/// preview tab is promoted), was saved, or text went to the clipboard.
#[derive(Clone, Debug)]
pub enum EditorEvent {
    Changed,
    Saved,
    Copied(String),
    /// A right click at this window position: the workspace opens the editor menu.
    ContextMenu(Point<Pixels>),
    /// M8: a right click on the breakpoint on `line` of `path` in the gutter:
    /// the workspace opens its menu at `position` (`breakpoints::gutter_menu`).
    BreakpointMenu {
        position: Point<Pixels>,
        path: PathBuf,
        line: usize,
    },
    /// M12: a right click elsewhere in the gutter, on `line` of `path`: the
    /// workspace opens the gutter's menu (Add or Remove Bookmark).
    GutterMenu {
        position: Point<Pixels>,
        path: PathBuf,
        line: usize,
    },
    /// The line-status popup's Diff button: the workspace opens the Changed
    /// Files tab on this file.
    ShowDiff,
    /// A left click on a run icon: `config` is the configuration's index in
    /// `.fleet/run.json`, or a source file's icon (`Document::run_icon`).
    /// With the click's Shift and Alt, the workspace opens the icon's menu
    /// with its top-left corner at `anchor`, or runs or debugs it straight away
    /// (`run_popup::gutter_click`; twenty-fourth pass).
    RunIcon {
        config: usize,
        anchor: Point<Pixels>,
        shift: bool,
        alt: bool,
    },
    /// Escape in the editor while an interline view (the inline usages) is
    /// open: the workspace closes it.
    CloseInterline,
    /// M10: the inline rename's Enter, end or settings mark
    /// (`editor/rename.rs`).
    Rename(rename::RenameEvent),
    /// M9: a click on a gutter mark (`annotations::GutterMark`, as
    /// `Document::gutter_marks` gave it), the pointer at `anchor` in the
    /// window: the workspace asks the server what it leads to
    /// (`workspace/smart/marks.rs`).
    GutterMark {
        mark: crate::annotations::GutterMark,
        anchor: Point<Pixels>,
    },
    /// A click on a code vision entry (`editor.showCodeVision`): the lens
    /// above buffer row `row`; the workspace runs its command.
    CodeVision {
        row: usize,
        lens: crate::document::Lens,
    },
    /// M7: what the view asks the workspace to ask the document's language
    /// server. `Completion` after a typed char or `completion`;
    /// `SignatureHelp` after `(` or `show-parameter-info`; `Hover` for the
    /// documentation at a char offset (`show-documentation`, or the pointer
    /// resting there); `GoToDefinition` for a Ctrl+click; `ProblemFixes`
    /// when a problem's card expands; `ApplyProblemFix` on one of its rows;
    /// `ResolveCompletion` for an item's documentation; `Accepted` after a
    /// completion with the item's command, if any.
    Completion {
        explicit: bool,
    },
    SignatureHelp,
    Hover {
        offset: usize,
        mouse: bool,
    },
    GoToDefinition {
        offset: usize,
    },
    ProblemFixes(usize),
    ApplyProblemFix {
        problem: usize,
        fix: usize,
    },
    ResolveCompletion(usize),
    Accepted {
        command: Option<weep_lsp::lsp_types::Command>,
    },
    /// M10 (`editor/problems.rs`): the quick fixes popup asks for the
    /// preview of one of its fixes, or applies one of the fixes at the caret
    /// (a problem's own go through `ApplyProblemFix`); the problems widget's
    /// sliders button asks for its "Sort by" menu at a window point.
    QuickFixPreview {
        source: problems::FixSource,
        item: usize,
    },
    ApplyQuickFix {
        item: usize,
    },
    ProblemsSortMenu {
        at: Point<Pixels>,
    },
    /// Vim mode: what the engine asked that only the workspace can do
    /// (write, close, split, focus, open, go to the declaration;
    /// `workspace/vim.rs`).
    Vim(Vec<weep_vim::Effect>),
}

/// The editor's sizes at the current zoom and settings: `editor.fontSize`,
/// `editor.lineSpacing` and the measured gutter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextMetrics {
    pub font_size: f32,
    pub line_height: f32,
    pub gutter_width: f32,
    pub gutter_number_right: f32,
    /// Where the line numbers' column starts (`with_line_count`).
    pub gutter_number_left: f32,
    pub caret_width: f32,
    pub scrollbar_thumb: f32,
    pub scrollbar_thumb_min: f32,
    pub selection_radius: f32,
    pub selection_empty_line_width: f32,
    pub occurrence_inset: f32,
    pub occurrence_radius: f32,
    pub scrollbar_mark_width: f32,
    pub scrollbar_mark_height: f32,
    pub fold_chevron_x: f32,
    pub breakpoint_hint_x: f32,
    pub breakpoint_hint_size: f32,
    /// M8, batch 13: where the current line's wash starts from the island's
    /// edge, and its left corners' radius.
    pub current_line_left: f32,
    pub current_line_radius: f32,
    pub run_icon_x: f32,
    /// M9: a coverage stripe's left edge from the island's and its width
    /// (the right third of the line-status cell on the tui grid).
    pub coverage_x: f32,
    pub coverage_width: f32,
    pub problem_underline: f32,
    pub problem_underline_bottom: f32,
    /// Fleet's spellchecker: a typo's line and how far above the row's bottom it ends.
    pub typo_underline: f32,
    pub typo_underline_bottom: f32,
    pub line_status_x: f32,
    pub line_status_width: f32,
    pub line_status_hover_width: f32,
    pub line_status_active_width: f32,
    pub line_status_hit: f32,
    pub line_status_popup_above: f32,
    pub line_status_popup_left: f32,
    pub line_status_popup_width: f32,
    pub line_status_popup_height: f32,
    /// The blame column (`editor/blame.rs`): its width, where its dates
    /// end and its authors start, all laid out per frame from its text.
    pub blame_width: f32,
    pub blame_date_width: f32,
    pub blame_author_x: f32,
    pub blame_text_x: f32,
    pub blame_author_gap: f32,
    pub blame_text_end: f32,
    pub blame_bar_x: f32,
    pub blame_bar_width: f32,
    pub blame_wash_gap: f32,
    pub icon_size: f32,
    pub folded_mark_cells: f32,
    pub folded_mark_radius: f32,
    /// A code vision row's height, its text's size, its baseline below the
    /// row's top and the gap between two lenses on it (a cell row, the
    /// cell's font and one cell on the tui grid, which paints the text in
    /// its cells as a line's).
    pub code_vision_height: f32,
    pub code_vision_font: f32,
    pub code_vision_baseline: f32,
    pub code_vision_gap: f32,
    /// The rule between two lenses: its top under the row's and its height.
    pub code_vision_separator_top: f32,
    pub code_vision_separator_height: f32,
    /// The pixels beside an inlay hint past its cells (`inlay::Pads`): before
    /// and after a hint of the text before it, after a parameter's name. None
    /// on the tui grid, where a hint is whole cells.
    pub inlay_hint_gap_before: f32,
    pub inlay_hint_gap_after: f32,
    pub inlay_hint_gap_parameter: f32,
    /// A rendered space's dot (Fleet's skin; the tui skin draws `·`).
    pub whitespace_dot: f32,
    pub sticky_shadow: f32,
    pub wrap_indent: f32,
    /// Soft wrap's free width at the text area's right.
    pub wrap_reserve: f32,
    pub centered_columns: f32,
    /// The tui skin's cell while that skin is on: the editor then sits on
    /// its grid (`on_grid`), and this is the frame's cached skin.
    pub cell: Option<Cell>,
}

/// The tui gutter, in cells from the left: the run icon (1), the line
/// numbers (`digits`), the line status (1), the fold mark (1) and a space.
const TUI_GUTTER_EXTRA: usize = 4;

/// The gutter's digit columns: the last line number's digits, at least
/// 3 (so a file growing past 99 lines keeps its gutter); none without
/// line numbers (the tui's; Fleet's gutter keeps its width without them).
fn gutter_digits(line_count: usize, numbers: bool) -> usize {
    if !numbers {
        return 0;
    }
    line_count.max(1).to_string().len().max(3)
}

/// `v` on a whole multiple of `pitch` (a row or a column).
/// The run icons of a SQL text attached to a connection: the line each
/// statement starts on with its index in `weep_db::script::split`, the
/// first of a line's statements alone.
fn statement_rows(text: &str, driver: &weep_db::Driver) -> Vec<(usize, usize)> {
    let mut rows: Vec<(usize, usize)> = Vec::new();
    for (ix, statement) in weep_db::script::split(text, driver).iter().enumerate() {
        let empty = statement.text(text).trim().is_empty();
        if !empty && rows.last().is_none_or(|(row, _)| *row != statement.line) {
            rows.push((statement.line, ix));
        }
    }
    rows
}

/// The sideways scroll that shows a caret `caret` px into its line in a
/// text area `view` wide: `prev` while the caret is `margin` inside both
/// edges, else moved only as far as that needs to the right, and to the
/// left as far as that needs or, where the caret shows from there, to the
/// line's start. A view too narrow for the margins gives them up.
fn scroll_x_to_show(prev: f32, caret: f32, view: f32, margin: f32) -> f32 {
    if view <= 0. {
        return prev;
    }
    let margin = margin.min(view / 4.);
    let mut x = prev;
    if caret + margin > x + view {
        x = caret + margin - view;
    }
    if caret - margin < x {
        // Back at the line's start whenever the caret shows from there
        // (Home on an indented line shows its indent too).
        x = if caret + margin <= view {
            0.
        } else {
            caret - margin
        };
    }
    x.max(0.)
}

fn snap_to(v: f32, pitch: f32) -> f32 {
    if pitch <= 0. {
        return v;
    }
    (v / pitch).round() * pitch
}

/// What the tui frame's right edge paints for the view: the scroll bar in
/// rows (offset, visible, total with the overscroll) and its marks as
/// display rows over `rows` display rows, with their colours.
#[derive(Clone, Debug, Default)]
struct TuiBar {
    offset: f32,
    visible: f32,
    total: f32,
    rows: usize,
    marks: Vec<(usize, Hsla)>,
}

/// What the find marks' rows were placed for: the result and the layout.
type SearchMarksKey = (u64, u64);

/// What a find bar has found in this view's document, for painting: every
/// match and the one the bar is on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    pub matches: Vec<Range<usize>>,
    pub current: Option<usize>,
}

/// The `editor.*` settings the view paints by, read once per frame.
#[derive(Clone, Debug, PartialEq)]
struct ViewOptions {
    active_line: bool,
    indent_guides: bool,
    foldings: bool,
    scrollbar_marks: bool,
    line_numbers: LineNumbers,
    caret_shape: CaretShape,
    caret_blink: bool,
    smooth_caret: bool,
    whitespace: bool,
    guides: Vec<usize>,
    show_guides: bool,
    soft_wrap: bool,
    wrap_by_guide: bool,
    sticky_lines: bool,
    sticky_max: usize,
    distraction_free: bool,
    centered: bool,
    font_weight: f32,
    font_features: Vec<String>,
    ligatures: bool,
    indenter: bool,
    camel_humps: bool,
    /// M6: `editor.renderRunInGutter`, `ff.runIconsAfterLineNumbers`,
    /// `editor.markupWithoutSmartMode`, `editor.showFileStatus`,
    /// `editor.showTooltipOnHover`.
    run_in_gutter: bool,
    run_after_numbers: bool,
    markup: bool,
    file_status: bool,
    problem_tooltip: bool,
    /// M7: `editor.showCodeVision`.
    code_vision: bool,
    /// M7: `editor.showInlayHints`.
    inlay_hints: bool,
    /// M8: `editor.showBreakpoints`.
    show_breakpoints: bool,
    /// M9, WEEP's own: `weep.editor.showInlineProblems`,
    /// `weep.editor.showGutterMarks`, `weep.coverage.showInGutter`.
    inline_problems: bool,
    gutter_marks: bool,
    coverage: bool,
    /// M12: bookmarks (no setting: off only in a hosted view).
    bookmarks: bool,
}

/// Whether a file in `language` soft-wraps whatever `editor.softWrapEnabled`
/// says. Fleet 1.48 wraps a Markdown editor with the key unset, false or
/// true, with its preview shown or hidden, and has no key for it (none in its
/// settings list or the Markdown plugin's documentation); plain text and
/// Rust wrap only with the key on (docs/fleet-probe.md, "Leftover gaps:
/// editor-gaps").
fn always_wraps(language: Option<Language>) -> bool {
    language == Some(Language::Markdown)
}

impl ViewOptions {
    /// `settings`, with the wrap a file of `language` always has.
    fn for_file(settings: &Settings, language: Option<Language>) -> ViewOptions {
        let mut options = ViewOptions::from(settings);
        options.soft_wrap |= always_wraps(language);
        options
    }

    fn from(settings: &Settings) -> ViewOptions {
        ViewOptions {
            active_line: settings.editor_active_line_highlight_enabled(),
            indent_guides: settings.editor_show_indent_guides(),
            foldings: settings.editor_show_foldings(),
            scrollbar_marks: settings.editor_show_scrollbar_marks(),
            line_numbers: settings.editor_line_numbers(),
            caret_shape: settings.editor_caret_shape(),
            caret_blink: settings.editor_caret_blinking_enabled(),
            smooth_caret: settings.editor_caret_smooth_animation(),
            whitespace: settings.editor_render_whitespace(),
            guides: settings.editor_guides(),
            show_guides: settings.editor_show_visual_guides(),
            soft_wrap: settings.editor_soft_wrap_enabled(),
            wrap_by_guide: settings.editor_guide_to_soft_wrap_by(),
            sticky_lines: settings.editor_show_sticky_lines(),
            sticky_max: settings.editor_sticky_lines_max_count(),
            distraction_free: settings.editor_distraction_free_mode(),
            centered: settings.editor_center_editor_horizontally(),
            font_weight: settings.editor_font_weight(),
            font_features: settings.editor_font_features(),
            ligatures: settings.editor_ligatures(),
            indenter: settings.enable_indenter(),
            camel_humps: settings.editor_honor_camel_humps(),
            run_in_gutter: settings.editor_render_run_in_gutter(),
            run_after_numbers: settings.ff_run_icons_after_line_numbers(),
            markup: settings.editor_markup_without_smart_mode(),
            file_status: settings.editor_show_file_status(),
            problem_tooltip: settings.editor_show_tooltip_on_hover(),
            code_vision: settings.editor_show_code_vision(),
            inlay_hints: settings.editor_show_inlay_hints(),
            show_breakpoints: settings.editor_show_breakpoints(),
            inline_problems: settings.weep_editor_show_inline_problems(),
            gutter_marks: settings.weep_editor_show_gutter_marks(),
            coverage: settings.weep_coverage_show_in_gutter(),
            bookmarks: true,
        }
    }

    /// The editor's font: `editor.fontWeight`, `editor.fontFeatures` and
    /// `editor.ligatures` (off: `calt` and `liga` disabled).
    fn font_features(&self) -> FontFeatures {
        let mut tags: Vec<(String, u32)> =
            self.font_features.iter().map(|t| (t.clone(), 1)).collect();
        if !self.ligatures {
            tags.push(("calt".into(), 0));
            tags.push(("liga".into(), 0));
        }
        FontFeatures(Arc::new(tags))
    }
}

impl TextMetrics {
    pub fn current(cx: &App) -> TextMetrics {
        TextMetrics::zoomed(cx, 1.)
    }

    /// `current` with a split's own zoom of the text (`zoom.rs`); the tui
    /// skin's text is the grid's cell, whatever the zoom.
    pub fn zoomed(cx: &App, zoom: f32) -> TextMetrics {
        let m = cx.global::<Metrics>();
        let (font_size, line_height) = m.editor_text_at(&cx.global::<AppSettings>().settings, zoom);
        let tm = TextMetrics::fleet(m, font_size, line_height);
        if Skin::current(cx) == Skin::Tui {
            tm.on_grid(Cell::current(cx), 3)
        } else {
            tm
        }
    }

    /// The Fleet skin's metrics at `m`'s zoom for this font size and line height.
    fn fleet(m: &Metrics, font_size: f32, line_height: f32) -> TextMetrics {
        TextMetrics {
            font_size,
            line_height,
            gutter_width: m.gutter_width,
            gutter_number_right: m.gutter_number_right,
            gutter_number_left: m.gutter_number_left,
            caret_width: m.caret_width,
            scrollbar_thumb: m.scrollbar_thumb,
            scrollbar_thumb_min: m.scrollbar_thumb_min,
            selection_radius: m.selection_radius,
            selection_empty_line_width: m.selection_empty_line_width,
            occurrence_inset: m.occurrence_inset,
            occurrence_radius: m.occurrence_radius,
            scrollbar_mark_width: m.scrollbar_mark_width,
            scrollbar_mark_height: m.scrollbar_mark_height,
            fold_chevron_x: m.fold_chevron_x,
            breakpoint_hint_x: m.breakpoint_hint_x,
            breakpoint_hint_size: m.breakpoint_hint_size,
            current_line_left: m.current_line_left,
            current_line_radius: m.current_line_radius,
            run_icon_x: m.run_icon_x,
            coverage_x: m.coverage_stripe_x,
            coverage_width: m.coverage_stripe_width,
            problem_underline: m.problem_underline,
            problem_underline_bottom: m.problem_underline_bottom,
            typo_underline: m.typo_underline,
            typo_underline_bottom: m.typo_underline_bottom,
            line_status_x: m.line_status_x,
            line_status_width: m.line_status_width,
            line_status_hover_width: m.line_status_hover_width,
            line_status_active_width: m.line_status_active_width,
            line_status_hit: m.line_status_hit,
            line_status_popup_above: m.line_status_popup_above,
            line_status_popup_left: m.line_status_popup_left,
            line_status_popup_width: m.line_status_popup_width,
            line_status_popup_height: m.line_status_popup_height,
            blame_width: 0.,
            blame_date_width: 0.,
            blame_author_x: 0.,
            blame_text_x: m.blame_text_x,
            blame_author_gap: m.blame_author_gap,
            blame_text_end: m.blame_text_end,
            blame_bar_x: m.blame_bar_x,
            blame_bar_width: m.blame_bar_width,
            blame_wash_gap: m.blame_wash_gap,
            icon_size: m.icon_size,
            folded_mark_cells: m.folded_mark_cells,
            folded_mark_radius: m.folded_mark_radius,
            code_vision_height: m.code_vision_height,
            code_vision_font: m.code_vision_font,
            code_vision_baseline: m.code_vision_baseline,
            code_vision_gap: m.code_vision_gap,
            code_vision_separator_top: m.code_vision_separator_top,
            code_vision_separator_height: m.code_vision_separator_height,
            inlay_hint_gap_before: m.inlay_hint_gap_before,
            inlay_hint_gap_after: m.inlay_hint_gap_after,
            inlay_hint_gap_parameter: m.inlay_hint_gap_parameter,
            whitespace_dot: m.whitespace_dot,
            sticky_shadow: m.sticky_shadow,
            wrap_indent: m.wrap_indent,
            wrap_reserve: m.wrap_reserve,
            centered_columns: m.centered_columns,
            cell: None,
        }
    }

    /// The tui gutter for `digits` line-number columns (from the line
    /// count, `gutter_digits`); the Fleet metrics are left as they are.
    pub fn with_digits(self, digits: usize) -> TextMetrics {
        match self.cell {
            Some(cell) => self.on_grid(cell, digits),
            None => self,
        }
    }

    /// Fleet's gutter for `digits` columns of `advance` (a space's width in
    /// the editor font): the numbers' column starts `gutter_number_left` in,
    /// and when it reaches past `gutter_number_right` it moves the numbers'
    /// right edge, the fold chevron and the text right by as much.
    pub fn with_number_column(mut self, digits: usize, advance: f32) -> TextMetrics {
        let right = self.gutter_number_left + digits as f32 * advance;
        let shift = (right - self.gutter_number_right).max(0.);
        self.gutter_number_right += shift;
        self.fold_chevron_x += shift;
        self.coverage_x += shift;
        self.gutter_width += shift;
        self
    }

    /// The editor on the tui skin's grid: the line height is a cell's,
    /// the gutter's parts are whole cells (`TUI_GUTTER_EXTRA`), and boxes
    /// have no radius or inset. Idempotent, so it may run twice a frame.
    fn on_grid(mut self, cell: Cell, digits: usize) -> TextMetrics {
        let w = cell.w;
        let col = |n: usize| n as f32 * w;
        self.font_size = cell.font_size;
        self.line_height = cell.h;
        self.run_icon_x = 0.;
        self.breakpoint_hint_x = 0.;
        self.breakpoint_hint_size = w;
        self.gutter_number_right = col(1 + digits);
        self.line_status_x = col(1 + digits);
        self.line_status_width = w / 3.;
        self.line_status_hover_width = w;
        self.line_status_active_width = w;
        self.line_status_hit = 0.;
        self.coverage_x = col(1 + digits) + w * 2. / 3.;
        self.coverage_width = w / 3.;
        self.fold_chevron_x = col(2 + digits);
        self.gutter_width = col(digits + TUI_GUTTER_EXTRA);
        self.icon_size = w;
        self.scrollbar_thumb = 0.;
        self.scrollbar_thumb_min = cell.h;
        self.selection_radius = 0.;
        self.current_line_left = 0.;
        self.current_line_radius = 0.;
        self.selection_empty_line_width = w;
        self.occurrence_inset = 0.;
        self.occurrence_radius = 0.;
        self.folded_mark_cells = 1.;
        self.folded_mark_radius = 0.;
        self.code_vision_height = cell.h;
        self.code_vision_font = cell.font_size;
        // Two entries a blank cell, a cell with the separator's line
        // through its centre and a blank cell apart (Fleet's rule between
        // two lenses, as the Query Output's tabs part theirs).
        self.code_vision_gap = w * 3.;
        self.inlay_hint_gap_before = 0.;
        self.inlay_hint_gap_after = 0.;
        self.inlay_hint_gap_parameter = 0.;
        self.sticky_shadow = 0.;
        self.wrap_indent = snap_to(self.wrap_indent, w);
        self.wrap_reserve = 0.;
        self.blame_text_x = 0.;
        self.blame_author_gap = 0.;
        self.blame_text_end = 0.;
        self.blame_bar_x = 0.;
        self.blame_bar_width = 0.;
        self.cell = Some(cell);
        self
    }
}

// ---- the display map ---------------------------------------------------------

/// A block this view has folded: its head row keeps the text around `inner`
/// (char offsets), the rows after it up to `end_row` are hidden.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Folded {
    start_row: usize,
    end_row: usize,
    inner: Range<usize>,
}

impl Folded {
    fn from_fold(fold: &Fold, buffer: &Buffer) -> Folded {
        Folded {
            start_row: fold.start_row,
            end_row: fold.end_row,
            inner: buffer.byte_to_char(fold.inner.start)..buffer.byte_to_char(fold.inner.end),
        }
    }
}

/// The height an interline view wants at the current zoom (its display rows
/// are the nearest whole number of them).
pub type InterlineHeight = fn(&Metrics) -> f32;

/// Per buffer row: where it starts in display rows and how its characters
/// split into wrapped segments.
#[derive(Clone, Debug, Default)]
struct RowInfo {
    /// The first display row of the row's text; a code vision row, when
    /// the row has one, is the display row before it.
    display_start: usize,
    /// The char column each segment starts at; `[0]` for an unwrapped row.
    /// Empty for a hidden row.
    segments: Vec<usize>,
    /// Display rows after the segments that show no text: an interline
    /// block (Fleet's inline usages) lies over them.
    block: usize,
}

/// Buffer rows to display rows: folded blocks collapse to their head, a
/// soft-wrapped line takes one display row per segment, and a row with
/// code vision gets a short display row above it.
///
/// Display rows are `lh` tall except the code vision rows (`lens_h`), so
/// a row's place is [`DisplayMap::top`] and the row under a point
/// [`DisplayMap::row_at`]; rows past the end (the overscroll) are `lh`.
#[derive(Clone, Debug, Default)]
struct DisplayMap {
    version: Option<u64>,
    wrap_cols: Option<usize>,
    folds: Vec<Folded>,
    /// Interline blocks: (buffer row, display rows) after that row.
    blocks: Vec<(usize, usize)>,
    /// Buffer rows with code vision above them (sorted).
    lenses: Vec<usize>,
    /// The inlay hints, and what they were laid out for: the document's
    /// generation, the buffer's version, the wrap width and the pixel gaps
    /// (`inlay::Pads`, as bits) (none: off).
    hints: inlay::Hints,
    hints_for: Option<(u64, u64, Option<usize>, [u32; 4])>,
    rows: Vec<RowInfo>,
    /// Counts the rebuilds: what is kept per layout of the rows (the find
    /// matches' scrollbar marks) is kept per generation.
    generation: u64,
    /// What the rows' wraps were made for: the buffer version, the wrap
    /// width, the tab width and the hints; a rebuild keeps the wraps of
    /// the rows no edit since touched.
    wrapped: Option<(u64, Option<usize>, usize, inlay::Hints)>,
    /// The display rows that are code vision rows (sorted).
    lens_rows: Vec<usize>,
    total: usize,
    /// A text row's height and a code vision row's, in pixels.
    lh: f32,
    lens_h: f32,
}

/// Where a line breaks when soft-wrapped at `cols` display columns: a blank
/// that would cross the limit starts the next row; any other character breaks
/// after the last blank on the row, else hard at the limit (`line` is the row's
/// text with tabs expanded, as the shaper sees it). Fleet's rule, from the
/// sixteenth pass's `wrap` scene: at 104 columns `col001 … col015` filled the
/// first row exactly and the second began with the space before `col016`.
/// `hints` is what each char has beside it on its row, in columns
/// (`inlay::cells_by_char`; empty: nothing).
fn wrap_points(line: &str, tab_width: usize, cols: usize, hints: &[usize]) -> Vec<usize> {
    let cols = cols.max(1);
    let mut starts = vec![0];
    let mut seg_start_char = 0;
    let mut column = 0;
    let mut hinted = 0;
    let mut last_blank: Option<usize> = None;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let width = if c == '\t' {
            tab_width - column % tab_width
        } else {
            1
        };
        let beside = hints.get(i).copied().unwrap_or(0);
        if column + hinted + width + beside > cols && i > seg_start_char {
            let at = match last_blank {
                _ if c == ' ' || c == '\t' => i,
                Some(b) if b > seg_start_char => b + 1,
                _ => i,
            };
            starts.push(at);
            seg_start_char = at;
            column = 0;
            hinted = 0;
            last_blank = None;
            i = at;
            continue;
        }
        if c == ' ' || c == '\t' {
            last_blank = Some(i);
        }
        column += width;
        hinted += beside;
        i += 1;
    }
    starts
}

/// The rows a run of edits left as they were: those before the first
/// edited row keep their index, those after the last move by the change
/// in the number of rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct UnchangedRows {
    /// The first row (of the new text) an edit touched.
    first: usize,
    /// The last row of the new text an edit touched.
    last: usize,
    /// Rows now less rows then.
    shift: isize,
}

impl UnchangedRows {
    /// For `edits` (oldest first) that made `buffer`'s text out of one of
    /// `old_rows` rows. The text before the earliest place any edit
    /// touched, and after the latest, is the same in both texts.
    fn new(edits: &[Edit], buffer: &Buffer, old_rows: usize) -> Option<UnchangedRows> {
        let len = buffer.len_chars();
        let mut head = len;
        let mut tail = len;
        // The text's length after each edit, last to first.
        let mut after = len;
        for e in edits.iter().rev() {
            head = head.min(e.offset);
            tail = tail.min(after.checked_sub(e.offset + e.new_len)?);
            after = after + e.old_len - e.new_len;
        }
        let first = buffer.offset_to_point(head.min(len)).row;
        let last = buffer.offset_to_point(len - tail.min(len)).row;
        let shift = buffer.line_count() as isize - old_rows as isize;
        Some(UnchangedRows { first, last, shift })
    }

    /// The old text's row that new row `row` is, when no edit touched it.
    fn old_row(&self, row: usize) -> Option<usize> {
        if row < self.first {
            Some(row)
        } else if row > self.last {
            usize::try_from(row as isize - self.shift).ok()
        } else {
            None
        }
    }
}

impl DisplayMap {
    /// Folds move with the text: keeps the ones still spanning rows.
    fn move_folds(&mut self, buffer: &Buffer) {
        let Some(old) = self.version else {
            return;
        };
        if let Some(edits) = buffer.edits_since(old) {
            for fold in &mut self.folds {
                for edit in &edits {
                    fold.inner = edit.adjust(fold.inner.start)..edit.adjust(fold.inner.end);
                }
            }
        } else {
            self.folds.clear();
        }
        let len = buffer.len_chars();
        for fold in &mut self.folds {
            fold.inner.start = fold.inner.start.min(len);
            fold.inner.end = fold.inner.end.min(len);
            fold.start_row = buffer.offset_to_point(fold.inner.start).row;
            fold.end_row = buffer.offset_to_point(fold.inner.end).row;
        }
        self.folds
            .retain(|f| f.end_row > f.start_row && !f.inner.is_empty());
        self.folds.sort_by_key(|f| f.start_row);
        self.folds.dedup_by_key(|f| f.start_row);
    }

    fn rebuild(&mut self, buffer: &Buffer, wrap_cols: Option<usize>) {
        let line_count = buffer.line_count();
        let unchanged = self.unchanged_rows(buffer, wrap_cols);
        let mut old_rows = std::mem::take(&mut self.rows);
        let old_hints = self.wrapped.take().map(|(_, _, _, hints)| hints);
        let mut rows = Vec::with_capacity(line_count);
        let mut next = 0;
        let mut fold_ix = 0;
        let mut hidden_until: Option<usize> = None;
        let folds = &self.folds;
        let blocks = &self.blocks;
        let mut lens_ix = 0;
        let mut lens_rows = Vec::new();
        for row in 0..line_count {
            if hidden_until.is_some_and(|end| row <= end) {
                rows.push(RowInfo {
                    display_start: next,
                    segments: Vec::new(),
                    block: 0,
                });
                continue;
            }
            hidden_until = None;
            while fold_ix < folds.len() && folds[fold_ix].start_row < row {
                fold_ix += 1;
            }
            if fold_ix < folds.len() && folds[fold_ix].start_row == row {
                hidden_until = Some(folds[fold_ix].end_row);
            }
            let segments = match wrap_cols {
                Some(cols) if hidden_until.is_none() => {
                    // The old row's wrap when its text and hints are the same.
                    let kept = unchanged
                        .as_ref()
                        .and_then(|u| u.old_row(row))
                        .and_then(|old| {
                            let info = old_rows.get_mut(old)?;
                            if info.segments.is_empty() {
                                return None;
                            }
                            let before = old_hints.as_ref().map_or(&[][..], |h| h.row(old));
                            let now = self.hints.row(row);
                            let same = (before.is_empty() && now.is_empty()) || {
                                let len = buffer.line_len(row);
                                inlay::cells_by_char(before, len) == inlay::cells_by_char(now, len)
                            };
                            same.then(|| std::mem::take(&mut info.segments))
                        });
                    kept.unwrap_or_else(|| {
                        let line = buffer.line(row);
                        let hints = match self.hints.row(row) {
                            [] => Vec::new(),
                            hints => inlay::cells_by_char(hints, line.chars().count()),
                        };
                        wrap_points(&line, buffer.indent.width, cols, &hints)
                    })
                }
                _ => vec![0],
            };
            let block = blocks
                .iter()
                .find(|(r, _)| *r == row)
                .map_or(0, |(_, n)| *n);
            while lens_ix < self.lenses.len() && self.lenses[lens_ix] < row {
                lens_ix += 1;
            }
            if self.lenses.get(lens_ix) == Some(&row) {
                lens_rows.push(next);
                next += 1;
            }
            rows.push(RowInfo {
                display_start: next,
                block,
                segments,
            });
            let info = rows.last().expect("pushed");
            next += info.segments.len() + info.block;
        }
        self.rows = rows;
        self.lens_rows = lens_rows;
        self.total = next;
        self.generation += 1;
        self.version = Some(buffer.version());
        self.wrap_cols = wrap_cols;
        self.wrapped = Some((
            buffer.version(),
            wrap_cols,
            buffer.indent.width,
            self.hints.clone(),
        ));
    }

    /// Which rows of the last wrap still hold the same text, when the
    /// wraps were made at this width and tab width and the edit log
    /// reaches back to them.
    fn unchanged_rows(&self, buffer: &Buffer, wrap_cols: Option<usize>) -> Option<UnchangedRows> {
        let (version, cols, tab, _) = self.wrapped.as_ref()?;
        if *cols != wrap_cols || *tab != buffer.indent.width || wrap_cols.is_none() {
            return None;
        }
        let edits = buffer.edits_since(*version)?;
        UnchangedRows::new(&edits, buffer, self.rows.len())
    }

    fn is_identity(&self) -> bool {
        self.folds.is_empty()
            && self.wrap_cols.is_none()
            && self.blocks.is_empty()
            && self.lens_rows.is_empty()
    }

    /// Whether display row `d` shows no text: one of an interline block's
    /// rows or a code vision row.
    fn is_gap(&self, d: usize) -> bool {
        if self.is_lens(d) {
            return true;
        }
        if self.blocks.is_empty() || d >= self.total {
            return false;
        }
        let (row, _) = self.at(d);
        let r = &self.rows[row];
        d >= r.display_start + r.segments.len()
    }

    /// Whether display row `d` is a code vision row.
    fn is_lens(&self, d: usize) -> bool {
        self.lens_rows.binary_search(&d).is_ok()
    }

    /// The buffer row whose code vision row is display row `d`.
    fn lens_at(&self, d: usize) -> Option<usize> {
        if !self.is_lens(d) {
            return None;
        }
        let row = self.rows.partition_point(|r| r.display_start <= d);
        (row < self.rows.len()).then_some(row)
    }

    /// The code vision row above buffer row `row`, when it has one.
    fn lens_row(&self, row: usize) -> Option<usize> {
        let d = self.rows.get(row)?.display_start.checked_sub(1)?;
        self.is_lens(d).then_some(d)
    }

    /// The top of display row `d`, from the top of the first.
    fn top(&self, d: usize) -> Pixels {
        let short = self.lens_rows.partition_point(|l| *l < d);
        px(d as f32 * self.lh - short as f32 * (self.lh - self.lens_h))
    }

    /// Display row `d`'s height.
    fn height(&self, d: usize) -> Pixels {
        px(if self.is_lens(d) {
            self.lens_h
        } else {
            self.lh
        })
    }

    /// The display row under `y` (from the top of the first); rows past the
    /// end continue at the text's height.
    fn row_at(&self, y: Pixels) -> usize {
        let y = f32::from(y).max(0.);
        if self.lh <= 0. {
            return 0;
        }
        if self.lens_rows.is_empty() || self.lens_h == self.lh {
            return (y / self.lh).floor() as usize;
        }
        // The rows are no taller than `lh`, so the answer is at least
        // `y / lh`; and no shorter than the shortest row.
        let shortest = self.lh.min(self.lens_h).max(0.5);
        let mut lo = (y / self.lh).floor() as usize;
        let mut hi = (y / shortest).floor() as usize + 1;
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if f32::from(self.top(mid)) <= y {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// The first display row of the block after buffer row `row`.
    fn block_start(&self, row: usize) -> Option<usize> {
        self.rows
            .get(row)
            .filter(|r| r.block > 0)
            .map(|r| r.display_start + r.segments.len())
    }

    fn is_hidden(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|r| r.segments.is_empty())
    }

    /// The segment of `row` holding `column`.
    fn segment_of(&self, row: usize, column: usize) -> usize {
        match self.rows.get(row) {
            Some(r) if !r.segments.is_empty() => r
                .segments
                .partition_point(|s| *s <= column)
                .saturating_sub(1),
            _ => 0,
        }
    }

    fn display_row(&self, row: usize, column: usize) -> usize {
        match self.rows.get(row) {
            Some(r) => r.display_start + self.segment_of(row, column),
            None => self.total,
        }
    }

    /// The buffer row and segment shown at display row `d`.
    fn at(&self, d: usize) -> (usize, usize) {
        if self.rows.is_empty() {
            return (0, 0);
        }
        let d = d.min(self.total.saturating_sub(1));
        let ix = self
            .rows
            .partition_point(|r| r.display_start <= d)
            .saturating_sub(1);
        // Hidden rows share the start of the row after them; back up to the
        // visible row that owns `d`.
        let mut row = ix;
        while row > 0 && self.rows[row].segments.is_empty() {
            row -= 1;
        }
        let seg = d
            .saturating_sub(self.rows[row].display_start)
            .min(self.rows[row].segments.len().saturating_sub(1));
        (row, seg)
    }

    /// The char columns a segment spans.
    fn segment_range(&self, buffer: &Buffer, row: usize, seg: usize) -> Range<usize> {
        let info = &self.rows[row];
        let start = info.segments.get(seg).copied().unwrap_or(0);
        let end = info
            .segments
            .get(seg + 1)
            .copied()
            .unwrap_or_else(|| buffer.line_len(row));
        start..end
    }

    fn fold_at_head(&self, row: usize) -> Option<&Folded> {
        self.folds.iter().find(|f| f.start_row == row)
    }
}

// ---- the view ------------------------------------------------------------------

pub struct EditorView {
    pub document: Entity<Document>,
    /// This view's carets and selections on the document.
    pub cursor: Cursor,
    /// Scroll offsets in pixels; `scroll_y` is over display rows.
    scroll_y: Pixels,
    scroll_x: Pixels,
    /// The bounds the text area last painted into, for page sizes and hit tests.
    last_bounds: Bounds<Pixels>,
    /// The sizes the last frame painted with (zoom and settings).
    tm: TextMetrics,
    /// The split's own zoom of the text (`zoom.rs`), 1 for none: the font
    /// and its line, on top of the window's zoom.
    text_zoom: f32,
    options: ViewOptions,
    focus_handle: FocusHandle,
    dragging: bool,
    marked: Option<Range<usize>>,
    /// The find bar's matches, when one is open on this view.
    pub search: Option<Search>,
    /// Counts the find bar's results set here, and the display rows of
    /// their scrollbar marks for a result and a layout of the rows (a
    /// one-letter query has tens of thousands of matches in a long file:
    /// 16 ms a frame to place them).
    search_generation: u64,
    search_marks: Option<(SearchMarksKey, Rc<Vec<usize>>)>,
    /// The identifier at the caret and where else it occurs, for the buffer
    /// version and word it was computed for.
    occurrences: Option<(u64, String, Vec<Range<usize>>)>,
    map: DisplayMap,
    /// A view laid between two lines (`set_interline`): the buffer row it
    /// follows, the display rows it takes, and the view.
    interline: Option<(usize, InterlineHeight, gpui::AnyView)>,
    /// What the cursor's goal columns count.
    goals: inlay::Goals,
    /// `expand-selection` steps, so `shrink-selection` retraces them.
    expand_history: Vec<Selection>,
    expand_last: Option<Selection>,
    /// The pointer is over the gutter: fold chevrons show.
    gutter_hovered: bool,
    hovered_row: Option<usize>,
    /// M8: the breakpoint whose menu a right click opened; its tooltip stays
    /// away until the pointer leaves its spot, so it never covers the menu.
    breakpoint_menu_row: Option<usize>,
    /// Code vision: each entry the last frame laid out (the buffer row it
    /// is above, its index there, its span from the text's left at no
    /// scroll), and the one under the pointer.
    lens_boxes: Vec<(usize, usize, Range<Pixels>)>,
    lens_hovered: Option<(usize, usize)>,
    /// The rows with inlay hints as the last frame drew them.
    hinted_rows: Vec<inlay::HintedRow>,
    /// The git line-status bar under the pointer, and the one whose popup
    /// (↓ ↑ Revert Diff ×) is open, as indices into the document's hunks.
    status_hovered: Option<usize>,
    status_popup: Option<usize>,
    /// `git/toggle-blame`: one entry per line of the file on disk, shown in
    /// a column at the island's left while set.
    blame: Option<Vec<weep_git::BlameLine>>,
    /// The caret's blink: shown, and the epoch of the running timer.
    caret_visible: bool,
    blink_epoch: u64,
    blink_task: Option<Task<()>>,
    /// Where the sticky lines were last painted, for clicks on them.
    sticky_rows: Vec<usize>,
    /// One space's measured advance (the wrap width and the guides use it).
    space_px: Pixels,
    /// A preview (the Goto panel's): no edit changes the buffer.
    pub read_only: bool,
    /// M10: Fleet's read-only card is up, shown when the caret was here
    /// (`editor/read_only.rs`); it goes when the caret moves.
    read_only_hint: Option<usize>,
    /// Paints the caret's line in this colour instead of the current line's
    /// (the inline usages' preview washes the usage's line).
    pub line_wash: Option<Hsla>,
    /// No status badge and no scroll bar marks: a preview inside another
    /// surface (the inline usages').
    pub bare: bool,
    /// `goto` asked to centre before the view had a size: centred on the
    /// first layout.
    center_pending: bool,
    /// The caret moved: the next frame scrolls sideways to show it (the
    /// caret's x is known only from a shaped line, so in prepaint).
    reveal_x: bool,
    /// M6: the rows of `.fleet/run.json`'s configurations (row, index) for
    /// the gutter's run icons, per buffer version.
    run_rows: Option<(u64, Vec<(usize, usize)>)>,
    /// A SQL file attached to a connection of this driver: a run icon per
    /// statement (`workspace/console.rs`), the index the statement's in
    /// `weep_db::script::split`.
    sql_driver: Option<weep_db::Driver>,
    /// The problems widget is open; the problem whose card is expanded.
    pub problems_open: bool,
    problem_expanded: Option<usize>,
    /// The problem under the pointer, where the pointer is, and whether the
    /// hover delay has passed (`editor.showTooltipOnHover`).
    problem_hovered: Option<usize>,
    /// Fleet's spellchecker: the typo under the pointer (where no problem
    /// is), its card shown by the same delay.
    typo_hovered: Option<Range<usize>>,
    hover_position: Point<Pixels>,
    problem_tooltip_shown: bool,
    hover_epoch: u64,
    hover_task: Option<Task<()>>,
    /// M7: Smart Mode's popups (completion, parameter info, documentation)
    /// and what the workspace told the view about its server.
    smart: smart::SmartState,
    /// The tui skin: the wheel's remainder short of a whole row or column,
    /// the scroll bar and its marks for the frame's right edge, a drag on
    /// it, the problem counts the frame's badge shows (errors, warnings,
    /// all) and the pointer over the blame column.
    scroll_rest: Point<Pixels>,
    /// A wheel notch's glide under way (`editor/wheel.rs`).
    wheel: Option<wheel::WheelGlide>,
    tui_bar: TuiBar,
    tui_bar_drag: bool,
    /// The Fleet skin's scroll bar: its drag and fades (`scrollbar.rs`), and
    /// whether the pointer is on it.
    bar: crate::scrollbar::BarState,
    bar_hovered: bool,
    /// The bar along the view's bottom, there while a line is longer than
    /// the text area (never with soft wrap): its drag and fades, whether
    /// the pointer is on it, and the longest line's chars at a buffer
    /// version (counted once an edit).
    hbar: crate::scrollbar::BarState,
    hbar_hovered: bool,
    longest: Option<(u64, usize)>,
    badge: (usize, usize, usize),
    blame_hovered: bool,
    /// How far below the editor's top the status badge sits: under the find
    /// bar's band while the bar is open (`FindBar`).
    status_top: Pixels,
    /// A Markdown preview to the right of this editor, as wide as it, with
    /// this gap between: Fleet's status badge (and the problems widget it
    /// opens) sits at the preview's top right then (`workspace/markdown.rs`).
    status_beside: std::cell::Cell<Option<Pixels>>,
    /// `editor.caretSmoothAnimation`: the caret's glide to where it went,
    /// in the text's own coordinates (x in the row, y from the first line).
    caret_glide: Option<Glide>,
    /// The room the find bar adds above the first line while it is open
    /// (Fleet's 52, 86 with the replace row): the view may scroll this far
    /// above the text, and the bar covers that much of the view's top.
    top_inset: Pixels,
    /// M8: the active debug session, observed for its execution point.
    debug_watch: Option<gpui::Subscription>,
    /// M7: the inline rename, while its field is open here.
    rename: Option<rename::Renaming>,
    /// M9: the macro expansion on show (`editor/expansion.rs`).
    macro_expansion: Option<expansion::Expansion>,
    /// M9: the gutter marks as last laid out, by buffer row (rows with a
    /// run icon have none), for clicks and tooltips.
    gutter_marks: Vec<(usize, crate::annotations::GutterMark)>,
    /// M10: the snippet session running in this view (`editor/snippet.rs`).
    snippet: Option<weep_text::Session>,
    /// M10: the snippets for this view's file, read once per path.
    snippet_defs: Option<(Option<PathBuf>, std::rc::Rc<Vec<weep_settings::SnippetDef>>)>,
    /// M10: hosted inside another surface (`editor/embed.rs`).
    embed: Option<Embed>,
    /// A hosted view's caret row to bring into view, in window
    /// coordinates: the host scrolls (`take_embed_reveal`).
    embed_reveal: std::cell::Cell<Option<(Pixels, Pixels)>>,
    /// M10: git's marker blocks of an unmerged file, per buffer version
    /// (`editor/markers.rs`).
    markers: Option<(u64, Vec<weep_git::MarkerBlock>)>,
    /// Vim mode's state in this view, while the mode is on (`editor/vim.rs`).
    vim: Option<vim::VimState>,
}

impl EventEmitter<EditorEvent> for EditorView {}

impl Focusable for EditorView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn bind_keys(cx: &mut App) {
    // Fallbacks for the keys every editor has; the Fleet keymap in
    // `keymap.rs` binds the rest and may override these.
    use gpui::KeyBinding;
    let ctx = Some("Editor");
    cx.bind_keys([
        KeyBinding::new("up", MoveUp, ctx),
        KeyBinding::new("down", MoveDown, ctx),
        KeyBinding::new("left", MoveLeft, ctx),
        KeyBinding::new("right", MoveRight, ctx),
        KeyBinding::new("shift-up", SelectUp, ctx),
        KeyBinding::new("shift-down", SelectDown, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
        KeyBinding::new("home", Home, ctx),
        KeyBinding::new("end", End, ctx),
        KeyBinding::new("shift-home", SelectHome, ctx),
        KeyBinding::new("shift-end", SelectEnd, ctx),
        KeyBinding::new("pageup", PageUp, ctx),
        KeyBinding::new("pagedown", PageDown, ctx),
        KeyBinding::new("shift-pageup", SelectPageUp, ctx),
        KeyBinding::new("shift-pagedown", SelectPageDown, ctx),
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("shift-backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new("enter", Newline, ctx),
        KeyBinding::new("tab", Tab, ctx),
        KeyBinding::new("shift-tab", Outdent, ctx),
        KeyBinding::new("escape", Cancel, ctx),
    ]);
}

impl EditorView {
    pub fn new(document: Entity<Document>, cx: &mut Context<Self>) -> Self {
        let cursor = Cursor::new(&document.read(cx).buffer);
        // A shown document parses off the main thread from the start, so
        // nothing drawn with the first frame (the crumbs, the folds) parses
        // a long file on it.
        document.update(cx, |doc, cx| doc.schedule_parse(cx));
        // Any view's edit repaints this one, and tells the workspace.
        cx.subscribe(&document, |_, _doc, event: &DocumentEvent, cx| {
            match event {
                DocumentEvent::Changed => cx.emit(EditorEvent::Changed),
                DocumentEvent::Saved => cx.emit(EditorEvent::Saved),
                DocumentEvent::StatusChanged => {}
            }
            cx.notify();
        })
        .detach();
        let language = document.read(cx).language;
        let options = ViewOptions::for_file(&cx.global::<AppSettings>().settings, language);
        // M8: breakpoints and the execution point repaint the gutter.
        if let Some(store) = BreakpointStore::try_global(cx) {
            cx.observe(&store, |_, _, cx| cx.notify()).detach();
        }
        let debugger = Debugger::global(cx);
        cx.observe(&debugger, |this, _, cx| {
            this.watch_debugger(cx);
            cx.notify();
        })
        .detach();
        let mut view = EditorView {
            document,
            cursor,
            scroll_y: px(0.),
            scroll_x: px(0.),
            last_bounds: Bounds::default(),
            tm: TextMetrics::current(cx),
            text_zoom: 1.,
            options,
            focus_handle: cx.focus_handle(),
            dragging: false,
            marked: None,
            search: None,
            search_generation: 0,
            search_marks: None,
            occurrences: None,
            map: DisplayMap::default(),
            interline: None,
            line_wash: None,
            bare: false,
            center_pending: false,
            reveal_x: false,
            goals: inlay::Goals::default(),
            expand_history: Vec::new(),
            expand_last: None,
            gutter_hovered: false,
            breakpoint_menu_row: None,
            lens_boxes: Vec::new(),
            hinted_rows: Vec::new(),
            lens_hovered: None,
            hovered_row: None,
            status_hovered: None,
            status_popup: None,
            blame: None,
            caret_visible: true,
            blink_epoch: 0,
            blink_task: None,
            sticky_rows: Vec::new(),
            space_px: px(0.),
            read_only: false,
            read_only_hint: None,
            run_rows: None,
            sql_driver: None,
            problems_open: false,
            problem_expanded: None,
            problem_hovered: None,
            typo_hovered: None,
            hover_position: Point::default(),
            problem_tooltip_shown: false,
            hover_epoch: 0,
            hover_task: None,
            smart: smart::SmartState::default(),
            scroll_rest: Point::default(),
            wheel: None,
            tui_bar: TuiBar::default(),
            tui_bar_drag: false,
            bar: crate::scrollbar::BarState::default(),
            bar_hovered: false,
            hbar: crate::scrollbar::BarState::default(),
            hbar_hovered: false,
            longest: None,
            badge: (0, 0, 0),
            status_top: px(0.),
            status_beside: std::cell::Cell::new(None),
            top_inset: px(0.),
            caret_glide: None,
            blame_hovered: false,
            debug_watch: None,
            rename: None,
            macro_expansion: None,
            gutter_marks: Vec::new(),
            snippet: None,
            snippet_defs: None,
            embed: None,
            embed_reveal: std::cell::Cell::new(None),
            markers: None,
            vim: None,
        };
        view.watch_debugger(cx);
        view.watch_coverage(cx);
        view.watch_bookmarks(cx);
        view
    }

    // ---- M6: run icons and problems ---------------------------------------------

    /// A SQL file's connection driver (the databases pack): with one, the
    /// gutter has a run icon per statement; `None` takes them away.
    pub fn set_sql_driver(&mut self, driver: Option<weep_db::Driver>, cx: &mut Context<Self>) {
        if self.sql_driver != driver {
            self.sql_driver = driver;
            self.run_rows = None;
            cx.notify();
        }
    }

    /// The rows of the gutter's run icons with their index: those of
    /// `.fleet/run.json`'s configurations, or of a source file's runnables
    /// (M7; none in a bare view, a preview).
    fn run_rows(&mut self, cx: &App) -> Vec<(usize, usize)> {
        let doc = self.document.read(cx);
        let is_run_file = doc.path.as_deref().is_some_and(|p| {
            p.file_name().is_some_and(|n| n == "run.json")
                && p.parent()
                    .and_then(|d| d.file_name())
                    .is_some_and(|n| n == ".fleet")
        });
        if let (Some(driver), false, false) = (&self.sql_driver, is_run_file, self.bare) {
            let version = doc.buffer.version();
            if let Some((v, rows)) = &self.run_rows {
                if *v == version {
                    return rows.clone();
                }
            }
            let rows = statement_rows(&doc.buffer.text(), driver);
            self.run_rows = Some((version, rows.clone()));
            return rows;
        }
        if !is_run_file {
            return if self.bare {
                Vec::new()
            } else {
                doc.run_icon_rows()
            };
        }
        let version = doc.buffer.version();
        if let Some((v, rows)) = &self.run_rows {
            if *v == version {
                return rows.clone();
            }
        }
        let rows: Vec<(usize, usize)> = weep_run::config::config_lines(&doc.buffer.text())
            .into_iter()
            .enumerate()
            .filter_map(|(i, l)| l.map(|l| (l, i)))
            .collect();
        self.run_rows = Some((version, rows.clone()));
        rows
    }

    /// The document's syntax errors, while `editor.markupWithoutSmartMode`
    /// shows them.
    pub fn problems(&self, cx: &mut App) -> Vec<Problem> {
        let markup = self.options.markup;
        self.document.update(cx, |d, _| d.problems(markup).to_vec())
    }

    /// Moves the caret to the problem after (or before) it, wrapping, and
    /// opens the problems widget on it (`editor/go-to-next-problem`,
    /// `editor/go-to-previous-problem`; Fleet's tooltip calls the first
    /// "Open Problems").
    fn go_to_problem(&mut self, forward: bool, cx: &mut Context<Self>) {
        let problems = self.problems(cx);
        if problems.is_empty() {
            return;
        }
        let head = self.with_buffer(cx, |c, _| c.selection.head);
        let ix = if forward {
            problems
                .iter()
                .position(|p| p.range.start > head)
                .unwrap_or(0)
        } else {
            problems
                .iter()
                .rposition(|p| p.range.start < head)
                .unwrap_or(problems.len() - 1)
        };
        self.show_problem(ix, &problems, cx);
    }

    fn show_problem(&mut self, ix: usize, problems: &[Problem], cx: &mut Context<Self>) {
        let Some(problem) = problems.get(ix) else {
            return;
        };
        let point = self
            .document
            .read(cx)
            .buffer
            .offset_to_point(problem.range.start);
        self.goto(point.row, point.column, cx);
        self.problems_open = true;
        self.problem_expanded = Some(ix);
        cx.notify();
    }

    fn go_to_next_problem(&mut self, _: &GoToNextProblem, _: &mut Window, cx: &mut Context<Self>) {
        self.go_to_problem(true, cx);
    }

    fn go_to_previous_problem(
        &mut self,
        _: &GoToPreviousProblem,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to_problem(false, cx);
    }

    /// The status badge's click: the widget opens on the problem at the
    /// caret (the first otherwise), or closes.
    pub fn toggle_problems(&mut self, cx: &mut Context<Self>) {
        if self.problems_open {
            self.problems_open = false;
        } else {
            let problems = self.problems(cx);
            if problems.is_empty() {
                return;
            }
            let head = self.with_buffer(cx, |c, _| c.selection.head);
            self.problem_expanded = problems
                .iter()
                .position(|p| p.range.start <= head && head <= p.range.end.max(p.range.start + 1));
            self.problems_open = true;
        }
        cx.notify();
    }

    /// Closes the widget; whether it was open (Escape's first job).
    pub fn close_problems(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.problems_open {
            return false;
        }
        self.problems_open = false;
        cx.notify();
        true
    }

    /// The problem under the pointer, from the row and a monospace column
    /// (an estimate on a wrapped row).
    fn problem_at(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let offset = self.char_under_pointer(position, cx)?;
        self.document
            .read(cx)
            .cached_problems()
            .iter()
            .position(|p| p.range.start <= offset && offset < p.range.end.max(p.range.start + 1))
    }

    /// The char under the pointer, as `problem_at` finds it.
    fn char_under_pointer(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let bounds = self.last_bounds;
        if !bounds.contains(&position) {
            return None;
        }
        let y = position.y - bounds.origin.y + self.scroll_y;
        let d = self.map.row_at(y);
        if self.map.is_gap(d) {
            return None;
        }
        let (row, seg) = self.map.at(d);
        if seg > 0 {
            return None;
        }
        let x = position.x - bounds.origin.x - self.text_offset() - px(self.tm.gutter_width)
            + self.scroll_x;
        if x < px(0.) {
            return None;
        }
        let col = self.column_under(row, x)?;
        let doc = self.document.read(cx);
        if row >= doc.buffer.line_count() {
            return None;
        }
        let line_start = doc.buffer.line_to_char(row);
        let line_len = doc.buffer.line(row).chars().count();
        Some(line_start + col.min(line_len))
    }

    /// Tracks the problem under the pointer; its tooltip shows after
    /// `editor.hoverTooltipDelayMs`.
    fn hover_problem(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let hovered = if self.options.problem_tooltip && self.options.markup {
            self.problem_at(position, cx)
        } else {
            None
        };
        let typo = match (hovered, self.options.problem_tooltip) {
            (None, true) => self.char_under_pointer(position, cx).and_then(|offset| {
                self.document
                    .update(cx, |d, cx| d.misspelling_at(offset, cx))
                    .map(|(r, _)| r)
                    .filter(|r| offset < r.end)
            }),
            _ => None,
        };
        if hovered == self.problem_hovered && typo == self.typo_hovered {
            return;
        }
        self.problem_hovered = hovered;
        self.typo_hovered = typo.clone();
        self.hover_position = position;
        self.problem_tooltip_shown = false;
        self.hover_epoch += 1;
        self.hover_task = None;
        if hovered.is_none() && typo.is_none() {
            cx.notify();
            return;
        }
        let epoch = self.hover_epoch;
        let delay = cx
            .global::<AppSettings>()
            .settings
            .editor_hover_tooltip_delay_ms();
        self.hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.hover_epoch == epoch
                    && (this.problem_hovered.is_some() || this.typo_hovered.is_some())
                {
                    this.problem_tooltip_shown = true;
                    cx.notify();
                }
            });
        }));
    }

    /// The file status badge, the problems widget over the editor's top
    /// right, and the hovered problem's tooltip (batch 11, twelfth pass).
    fn render_problems(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut out = Vec::new();
        if !self.options.file_status {
            return out;
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let problems = self.problems(cx);
        let count = problems.len();
        let next_chord = crate::keymap::hint_for(cx, "editor/go-to-next-problem");
        let prev_chord = crate::keymap::hint_for(cx, "editor/go-to-previous-problem");
        let ui = |d: gpui::Div| {
            d.font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .text_color(theme.popup_text)
        };
        // The badge or the widget's header sits on an island-coloured margin
        // that cuts the current line's wash around it (batch 11).
        // M8 (agent E): under the floating debug panel when it covers this editor.
        // Over a Markdown preview to the right the find bar is not above it.
        let status_top = match self.status_beside.get() {
            Some(_) => px(0.),
            None => self.status_top,
        }
        .max(crate::debug_panel::status_top_under_panel(cx.entity_id(), cx).unwrap_or(px(0.)));
        let shift = self
            .status_beside
            .get()
            .map_or(px(0.), |gap| self.last_bounds.size.width + gap);
        // The box in the middle of the first line (`file_status_top`).
        let box_top = file_status_top(m.file_status_size, self.tm.line_height);
        let cutout = |d: gpui::Div| {
            d.absolute()
                .top(status_top)
                .right(px(m.file_status_right - m.file_status_margin) - shift)
                .pt(px(box_top))
                .px(px(m.file_status_margin))
                .pb(px(m.file_status_margin))
                .bg(theme.island_background)
                .flex()
                .items_center()
        };
        let box_20 = |d: gpui::Stateful<gpui::Div>| {
            d.h(px(m.file_status_size))
                .min_w(px(m.file_status_size))
                .rounded(px(m.file_status_radius))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
        };
        // The tag's colours follow the worst problem: errors red, warnings
        // yellow, weak warnings and infos grey (M7; the warning and weak
        // states are estimates, batch 12 has not caught them).
        let errors = problems
            .iter()
            .filter(|p| p.severity == Severity::Error)
            .count();
        let warnings = problems
            .iter()
            .filter(|p| p.severity == Severity::Warning)
            .count();
        let (tag_bg, tag_bg_hovered, tag_text) = if errors > 0 {
            (
                theme.problems_error_tag_bg,
                theme.problems_error_tag_bg_hovered,
                theme.problems_error_tag_text,
            )
        } else if warnings > 0 {
            (
                theme.problems_warning_tag_bg,
                theme.problems_warning_tag_bg_hovered,
                theme.problems_warning_tag_text,
            )
        } else {
            (
                theme.problems_weak_tag_bg,
                theme.problems_weak_tag_bg,
                theme.problems_weak_tag_text,
            )
        };
        let badge_count = if errors > 0 {
            errors
        } else if warnings > 0 {
            warnings
        } else {
            count
        };
        if !self.problems_open || count == 0 {
            let title = if count == 0 {
                "No problems found"
            } else {
                "Open Problems"
            };
            // Its margin's lower corners are rounded as the badge's (M10 pass, `wrap`:
            // the wash of a wrapped line shows round them).
            let badge = cutout(ui(div()))
                .rounded_b(px(m.file_status_radius))
                .child(
                    box_20(div().id("file-status"))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_problems(cx)))
                        .map(|d| {
                            if count == 0 {
                                d.bg(theme.problems_success_bg)
                                    .tooltip(Tooltip::text(title))
                                    .child(crate::assets::icon(
                                        "weep/check",
                                        m.icon_size,
                                        theme.problems_success_fg,
                                    ))
                            } else {
                                d.bg(tag_bg)
                                    .hover(move |s| s.bg(tag_bg_hovered))
                                    .px(px(m.file_status_tag_pad_x))
                                    .text_color(tag_text)
                                    .map(|d| match next_chord.clone() {
                                        Some(chord) => {
                                            d.tooltip(Tooltip::with_shortcut(title, chord))
                                        }
                                        None => d.tooltip(Tooltip::text(title)),
                                    })
                                    .child(badge_count.to_string())
                            }
                        }),
                )
                .into_any_element();
            out.push(badge);
        } else {
            let head = self.with_buffer(cx, |c, _| c.selection.head);
            let at_caret = problems
                .iter()
                .position(|p| p.range.start <= head && head <= p.range.end.max(p.range.start + 1));
            let expanded = at_caret.or(self.problem_expanded.filter(|ix| *ix < count));
            // "2 errors", "1 warning"; infos and weak warnings count as
            // problems. M10: errors and warnings together are two tags, each
            // in its colours, 4 apart (`f-widget.png`: 1079.5-1133.5 and
            // 1137.5-1201).
            let plural = |n: usize, word: &str| {
                if n == 1 {
                    format!("1 {word}")
                } else {
                    format!("{n} {word}s")
                }
            };
            let others = count - errors - warnings;
            let mut parts: Vec<(String, (Hsla, Hsla, Hsla))> = Vec::new();
            if errors > 0 {
                parts.push((
                    plural(errors, "error"),
                    (
                        theme.problems_error_tag_bg,
                        theme.problems_error_tag_bg_hovered,
                        theme.problems_error_tag_text,
                    ),
                ));
            }
            if warnings > 0 {
                parts.push((
                    plural(warnings, "warning"),
                    (
                        theme.problems_warning_tag_bg,
                        theme.problems_warning_tag_bg_hovered,
                        theme.problems_warning_tag_text,
                    ),
                ));
            }
            if others > 0 && parts.is_empty() {
                parts.push((
                    plural(others, "problem"),
                    (tag_bg, tag_bg_hovered, tag_text),
                ));
            }
            let tags = parts.len();
            let header =
                cutout(ui(div()))
                    .children(parts.into_iter().enumerate().map(
                        |(i, (label, (bg, hovered, text)))| {
                            box_20(
                                div().id(ElementId::NamedInteger("problems-tag".into(), i as u64)),
                            )
                            .mr(px(if i + 1 == tags {
                                m.problems_header_gap
                            } else {
                                m.problems_tag_gap
                            }))
                            .px(px(m.file_status_tag_pad_x))
                            .bg(bg)
                            .hover(move |s| s.bg(hovered))
                            .text_color(text)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_problems(cx)))
                            .child(SharedString::from(label))
                        },
                    ))
                    .child(
                        box_20(div().id("problems-filter"))
                            .mr(px(m.problems_button_gap))
                            .hover(|s| s.bg(theme.ghost_hovered))
                            // M10: Fleet's sliders open "Sort by" (no tooltip
                            // in 1.2 s on Linux).
                            .on_click(cx.listener(move |this, _, _, cx| {
                                // The menu's right edge 4 inside the island's,
                                // 3.5 under the button (`problems-sliders-menu.png`:
                                // 1128.5-1268 x 105 under a button ending 101.5).
                                let b = this.last_bounds;
                                let top = b.origin.y
                                    + status_top
                                    + px(box_top + m.file_status_size + 3.5);
                                let right = b.origin.x + b.size.width + shift - px(4.);
                                let left = right - px(m.menu_min_width);
                                cx.emit(EditorEvent::ProblemsSortMenu {
                                    at: point(left, top),
                                });
                            }))
                            .child(crate::assets::icon(
                                "weep/sliders",
                                m.icon_size,
                                theme.icon_secondary,
                            )),
                    )
                    .child(
                        box_20(div().id("problems-close"))
                            .hover(|s| s.bg(theme.ghost_hovered))
                            .tooltip(Tooltip::with_shortcut("Close Problems", "Escape"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_problems(cx);
                            }))
                            .child(crate::assets::icon(
                                "expui/general/close",
                                m.icon_size,
                                theme.icon_secondary,
                            )),
                    )
                    .into_any_element();
            out.push(header);
            let card_top = box_top + m.file_status_size + m.problems_card_gap;
            // M10: the sliders menu's order ("Sort by"), the problems keep
            // their indices.
            let order = problems::sorted_order(
                &problems
                    .iter()
                    .map(|p| (p.severity, p.range.start))
                    .collect::<Vec<_>>(),
                problems::problem_sort(cx),
            );
            let lines: Vec<SharedString> = {
                let doc = self.document.read(cx);
                problems
                    .iter()
                    .map(|p| {
                        format!(":{}", doc.buffer.offset_to_point(p.range.start).row + 1).into()
                    })
                    .collect()
            };
            let mut rows: Vec<gpui::AnyElement> = Vec::with_capacity(count);
            let n = order.len();
            for (at, ix) in order.into_iter().enumerate() {
                let p = &problems[ix];
                let line = lines[ix].clone();
                if expanded == Some(ix) {
                    let place = (line, at == 0, at + 1 == n);
                    rows.push(self.render_expanded_problem(ix, p, place, &theme, &m, cx));
                    continue;
                }
                let message: SharedString = problems::one_line(&p.message).into();
                rows.push(
                    div()
                        .h(px(m.problems_row_height))
                        .flex()
                        .items_center()
                        .pl(px(m.problems_row_pad_left))
                        .pr(px(m.problems_row_pad_right))
                        .child(
                            div()
                                .flex_shrink_0()
                                .mr(px(m.problems_row_text_x
                                    - m.problems_row_pad_left
                                    - m.icon_size))
                                // M10: the other rows' icons are outlines
                                // on Linux (`f-widget.png`).
                                .child(problems::severity_icon(p.severity, false, &theme, &m)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.problems_card_text)
                                .child(message),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .ml(px(m.problems_row_line_gap))
                                .text_color(theme.problems_card_text_secondary)
                                .child(line),
                        )
                        .id(ElementId::NamedInteger("problem-row".into(), ix as u64))
                        .rounded(px(m.popup_row_radius))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.list_bg_hovered))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let problems = this.problems(cx);
                            this.show_problem(ix, &problems, cx);
                        }))
                        .into_any_element(),
                );
            }
            let card = div()
                .id("problems-card")
                .w(px(m.problems_card_width))
                .occlude()
                .child(
                    div()
                        .w_full()
                        .p(px(m.problems_card_pad))
                        .rounded(px(m.popup_radius))
                        .border_1()
                        .border_color(theme.popup_border)
                        .bg(theme.popup_bg)
                        .shadow(vec![BoxShadow {
                            color: theme.shadow_medium,
                            offset: point(px(0.), px(m.popup_shadow_offset_y)),
                            blur_radius: px(m.popup_shadow_blur),
                            spread_radius: px(0.),
                        }])
                        .flex()
                        .flex_col()
                        .children(rows),
                );
            let hint = |label: &'static str, chord: Option<String>| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.problems_hint_chord_gap))
                    .child(div().text_color(theme.text_secondary).child(label))
                    .children(chord.map(|c| div().text_color(theme.text_primary).child(c)))
            };
            let hints = div()
                .mt(px(m.problems_hint_top))
                .mr(px(m.problems_hint_right))
                .flex()
                .items_center()
                .gap(px(m.problems_hint_gap))
                .text_size(px(m.problems_hint_font))
                .whitespace_nowrap()
                .child(hint("Next Problem", next_chord))
                .child(hint("Previous Problem", prev_chord));
            // M10: the card and the hints under it in one column (the
            // expanded card's height follows its wrapped message).
            out.push(
                div()
                    .absolute()
                    .top(px(card_top))
                    .right(px(m.problems_card_right) - shift)
                    .flex()
                    .flex_col()
                    .items_end()
                    .font_family(theme.ui_font.clone())
                    .text_size(px(m.ui_font_size))
                    .text_color(theme.popup_text)
                    .child(card)
                    .child(hints)
                    .into_any_element(),
            );
        }
        if self.problem_tooltip_shown {
            if let Some(ix) = self.problem_hovered.filter(|ix| *ix < problems.len()) {
                // M10: Fleet's card, not a tooltip.
                let p = problems[ix].clone();
                out.push(self.render_problem_hover(Some(ix), &p, &theme, &m, window, cx));
            } else if let Some(p) = self.typo_problem(cx) {
                out.push(self.render_problem_hover(None, &p, &theme, &m, window, cx));
            }
        }
        out
    }

    /// The whole-word occurrences of the identifier under the caret (its own
    /// included), cached per buffer version and word.
    fn occurrences(&mut self, cx: &App) -> Vec<Range<usize>> {
        let doc = self.document.read(cx);
        self.cursor.sync(&doc.buffer);
        if !self.cursor.selection.is_empty() || self.cursor.has_multiple() {
            return Vec::new();
        }
        let Some(range) = analysis::identifier_at(&doc.buffer, self.cursor.selection.head) else {
            return Vec::new();
        };
        // Fleet boxes identifiers in code only: none in a plain-text file, none
        // on a keyword (M10 editor forms: `col015` in `wide.txt`, `use` in `main.rs`).
        if doc.language.is_none() || {
            let byte = doc.buffer.char_to_byte(range.start);
            doc.attribute_at(byte)
                .is_some_and(|a| a.starts_with("keyword"))
        } {
            return Vec::new();
        }
        let word = doc.buffer.slice(range);
        let version = doc.buffer.version();
        match &self.occurrences {
            Some((v, w, found)) if *v == version && *w == word => found.clone(),
            _ => {
                let found = analysis::whole_word_occurrences(&doc.buffer, &word);
                self.occurrences = Some((version, word, found.clone()));
                found
            }
        }
    }

    pub fn path(&self, cx: &App) -> Option<PathBuf> {
        self.document.read(cx).path.clone()
    }

    pub fn title(&self, cx: &App) -> String {
        self.document.read(cx).title()
    }

    pub fn text_zoom(&self) -> f32 {
        self.text_zoom
    }

    /// The split's zoom of the text (`zoom.rs`), drawn from the next frame.
    pub fn set_text_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        if self.text_zoom != zoom {
            self.text_zoom = zoom;
            cx.notify();
        }
    }

    pub fn is_dirty(&self, cx: &App) -> bool {
        self.document.read(cx).is_dirty()
    }

    pub fn language(&self, cx: &App) -> Option<Language> {
        self.document.read(cx).language
    }

    pub fn uses_crlf(&self, cx: &App) -> bool {
        self.document.read(cx).buffer.uses_crlf()
    }

    /// The caret's row and column, after catching up with other views' edits.
    pub fn cursor_position(&mut self, cx: &App) -> TextPoint {
        let doc = self.document.read(cx);
        self.cursor.sync(&doc.buffer);
        self.cursor.cursor_point(&doc.buffer)
    }

    pub fn caret(&mut self, cx: &App) -> usize {
        self.with_buffer(cx, |c, _| c.selection.head)
    }

    pub fn selection_range(&mut self, cx: &App) -> Range<usize> {
        self.with_buffer(cx, |c, _| c.selection.range())
    }

    pub fn selected_text(&mut self, cx: &App) -> String {
        self.with_buffer(cx, |c, b| c.selected_text(b))
    }

    pub fn version(&self, cx: &App) -> u64 {
        self.document.read(cx).buffer.version()
    }

    /// The buffer row at the top of the view, as the last frame laid it out
    /// (the Markdown preview follows it).
    pub fn top_row(&self) -> usize {
        self.map.at(self.map.row_at(self.scroll_y)).0
    }

    /// Every selection's range, in text order (the `markdown/*` edits run
    /// on each).
    pub fn selection_ranges(&mut self, cx: &App) -> Vec<Range<usize>> {
        self.with_buffer(cx, |c, _| {
            c.selections().iter().map(|s| s.range()).collect()
        })
    }

    /// Replacements made together (one undo step), then `selections` in
    /// their place, the last the primary.
    pub fn replace_and_select(
        &mut self,
        edits: Vec<(Range<usize>, String)>,
        selections: Vec<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        self.edit(cx, |c, b| {
            c.replace_ranges(b, edits);
            let last = selections.len().saturating_sub(1);
            let selections = selections
                .into_iter()
                .map(|r| weep_text::Selection {
                    anchor: r.start,
                    head: r.end,
                })
                .collect();
            c.set_selections(b, selections, last);
        });
        self.after_edit(cx);
    }

    /// `range`, taken at buffer `version`, moved past the edits since.
    pub fn adjust_range(&self, range: Range<usize>, version: u64, cx: &App) -> Range<usize> {
        let buffer = &self.document.read(cx).buffer;
        let mut range = range;
        if let Some(edits) = buffer.edits_since(version) {
            for edit in edits {
                range = edit.adjust(range.start)..edit.adjust(range.end);
            }
        }
        let len = buffer.len_chars();
        range.start.min(len)..range.end.min(len)
    }

    /// `save-file`: through the document, which trims and writes.
    pub fn save(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let caret_rows: Vec<usize> = self.with_buffer(cx, |c, b| {
            c.selections()
                .iter()
                .map(|s| b.offset_to_point(s.head).row)
                .collect()
        });
        let settings = cx.global::<AppSettings>().settings.clone();
        self.document
            .update(cx, |doc, cx| doc.save(&caret_rows, &settings, cx))
    }

    pub fn set_crlf(&mut self, crlf: bool, cx: &mut Context<Self>) {
        self.document.update(cx, |doc, cx| doc.set_crlf(crlf, cx));
    }

    /// Runs a command on this view's cursor and the shared buffer; the
    /// document tells every view, this one included, to repaint.
    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Cursor, &mut Buffer)) {
        if self.read_only || self.refuse_edit(cx) {
            return;
        }
        let cursor = &mut self.cursor;
        self.document.update(cx, |doc, cx| {
            cursor.sync(&doc.buffer);
            doc.edit(cx, |buffer| f(cursor, buffer));
        });
    }

    /// Moves this view's cursor; nothing in the buffer changes.
    fn go(&mut self, cx: &App, f: impl FnOnce(&mut Cursor, &Buffer)) {
        let doc = self.document.read(cx);
        self.cursor.sync(&doc.buffer);
        f(&mut self.cursor, &doc.buffer);
    }

    fn with_buffer<R>(&mut self, cx: &App, f: impl FnOnce(&Cursor, &Buffer) -> R) -> R {
        let doc = self.document.read(cx);
        self.cursor.sync(&doc.buffer);
        f(&self.cursor, &doc.buffer)
    }

    fn line_height(&self) -> Pixels {
        px(self.tm.line_height)
    }

    fn rows_per_page(&self) -> usize {
        page_rows(
            f32::from(self.last_bounds.size.height),
            f32::from(self.line_height()),
        )
    }

    // ---- folds and the map ----------------------------------------------------

    /// Brings the map up to date with the buffer and the wrap width.
    fn sync_map(&mut self, cx: &App) {
        // An interline block takes the whole display rows nearest its height,
        // so a zoom or a skin (the tui grid's rows) resizes it.
        let blocks: Vec<(usize, usize)> = match &self.interline {
            Some((row, height, _)) => {
                let lh = f32::from(self.line_height());
                let want = height(cx.global::<Metrics>());
                let rows = if lh > 0. {
                    (want / lh).round().max(1.) as usize
                } else {
                    1
                };
                vec![(*row, rows)]
            }
            None => Vec::new(),
        };
        let blocks = match &self.embed {
            Some(embed) => embed::with_fillers(blocks, &embed.fillers),
            None => blocks,
        };
        if self.map.blocks != blocks {
            self.map.blocks = blocks;
            self.map.version = None;
        }
        // Code vision rows (`editor.showCodeVision`) above the rows the
        // server's lenses are on; none in a bare view (a preview).
        let lenses: Vec<usize> = if self.options.code_vision && !self.bare {
            self.document
                .read(cx)
                .code_vision()
                .iter()
                .map(|(row, _)| *row)
                .collect()
        } else {
            Vec::new()
        };
        if self.map.lenses != lenses {
            self.map.lenses = lenses;
            self.map.version = None;
        }
        self.map.lh = self.tm.line_height;
        self.map.lens_h = self.tm.code_vision_height;
        let doc = self.document.read(cx);
        let buffer = &doc.buffer;
        let version = buffer.version();
        if self.map.version != Some(version) {
            self.map.move_folds(buffer);
        }
        let wrap_cols = self.wrap_columns();
        // The inlay hints (`editor.showInlayHints`); none in a bare view.
        let shown = self.options.inlay_hints && !self.bare;
        let theme = cx.global::<Theme>();
        // Fleet's hints are in `editor.interline.text.default`, as its code
        // vision (M10 pass: `#68696A` on the editor's `#18191B`).
        let color = if Skin::current(cx) == Skin::Tui {
            theme.text_tertiary
        } else {
            theme.interline_text
        };
        // Fleet's pixel gaps beside the hints, counted in the editor's cell;
        // none on the tui grid (`TextMetrics::on_grid`).
        let pads = inlay::Pads {
            before: self.tm.inlay_hint_gap_before,
            after: self.tm.inlay_hint_gap_after,
            parameter: self.tm.inlay_hint_gap_parameter,
            cell: f32::from(self.space_width()),
        };
        let hints_for = shown.then(|| {
            let key = [pads.before, pads.after, pads.parameter, pads.cell].map(f32::to_bits);
            (doc.inlay_generation(), version, wrap_cols, key)
        });
        let mut rewrap = false;
        if self.map.hints_for != hints_for {
            let hints = if shown { doc.inlay_hints() } else { &[] };
            let hints = inlay::Hints::new(hints, buffer, wrap_cols, pads, color);
            rewrap = wrap_cols.is_some() && self.map.hints != hints;
            self.map.hints = hints;
            self.map.hints_for = hints_for;
        }
        self.map.hints.set_color(color);
        if self.map.version != Some(version) || self.map.wrap_cols != wrap_cols || rewrap {
            self.map.rebuild(buffer, wrap_cols);
        }
    }

    /// `editor.softWrapEnabled`: the columns a row wraps at, from the view's
    /// width (or the first `editor.guides` entry with `guideToSoftWrapBy`).
    fn wrap_columns(&self) -> Option<usize> {
        if !self.options.soft_wrap {
            return None;
        }
        if self.options.wrap_by_guide {
            if let Some(g) = self.options.guides.first() {
                return Some((*g).max(1));
            }
        }
        let space = self.space_width();
        if space <= px(0.) {
            return None;
        }
        let width = self.last_bounds.size.width
            - px(self.tm.gutter_width)
            - px(self.tm.wrap_reserve)
            - self.text_offset();
        Some(((width / space).floor() as usize).max(8))
    }

    /// One space's advance: measured in prepaint; before the first frame,
    /// JetBrains Mono's 0.6 em.
    fn space_width(&self) -> Pixels {
        if self.space_px > px(0.) {
            self.space_px
        } else {
            px((self.tm.font_size * 0.6).round())
        }
    }

    /// `editor.centerEditorHorizontally` / `distractionFreeMode`: the editor
    /// area (gutter and text) shifts right to sit centred when the view is
    /// wider; the blame column, when shown, pushes it right by its width.
    fn text_offset(&self) -> Pixels {
        let blame = if self.blame.is_some() {
            px(self.tm.blame_width)
        } else {
            px(0.)
        };
        if !(self.options.centered || self.options.distraction_free) {
            return blame;
        }
        let area = px(self.tm.gutter_width) + self.space_width() * self.tm.centered_columns;
        let centered = ((self.last_bounds.size.width - area) / 2.).max(px(0.));
        match self.tm.cell {
            // On the tui grid the shift is whole columns.
            Some(cell) => px((f32::from(centered) / cell.w).floor() * cell.w) + blame,
            None => centered + blame,
        }
    }

    /// The tui skin: the hunk a row's line-status cell shows. A deletion
    /// (no rows, sitting before its row) is marked on the bottom edge of the
    /// row above it, or on the first row's top when nothing is above.
    fn tui_hunk_at(&self, row: usize, cx: &App) -> Option<usize> {
        let hunks = &self.document.read(cx).hunks;
        hunks
            .iter()
            .position(|h| h.rows > 0 && hunk_covers(h, row))
            .or_else(|| hunks.iter().position(|h| tui_deletion_on(h, row)))
    }

    /// The tui skin: whether `x_in` (from the text offset) is in the
    /// line-status cell.
    fn in_status_cell(&self, x_in: Pixels) -> bool {
        self.tm.cell.is_some_and(|cell| {
            x_in >= px(self.tm.line_status_x) && x_in < px(self.tm.line_status_x + cell.w)
        })
    }

    /// `git/toggle-blame`: shows or hides the blame column.
    pub fn set_blame(&mut self, blame: Option<Vec<weep_git::BlameLine>>, cx: &mut Context<Self>) {
        self.blame = blame;
        cx.notify();
    }

    pub fn blame_shown(&self) -> bool {
        self.blame.is_some()
    }

    fn rebuild_map(&mut self, cx: &App) {
        self.map.version = None;
        self.sync_map(cx);
    }

    /// Folds the block whose head is `row`.
    fn fold_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if self.embed.is_some() {
            return;
        }
        let fold = self.document.update(cx, |doc, _| {
            doc.exact_folds()
                .iter()
                .filter(|f| f.start_row == row)
                .max_by_key(|f| f.end_row)
                .cloned()
        });
        let Some(fold) = fold else {
            return;
        };
        let folded = Folded::from_fold(&fold, &self.document.read(cx).buffer);
        if self.map.folds.iter().any(|f| f.start_row == row) {
            return;
        }
        self.map.folds.push(folded);
        self.map.folds.sort_by_key(|f| f.start_row);
        self.rebuild_map(cx);
        // A caret inside the block moves to its head.
        let buffer_rows: Vec<usize> = self.with_buffer(cx, |c, b| {
            c.selections()
                .iter()
                .map(|s| b.offset_to_point(s.head).row)
                .collect()
        });
        if buffer_rows
            .iter()
            .any(|r| *r > fold.start_row && *r <= fold.end_row)
        {
            let at = self
                .map
                .folds
                .iter()
                .find(|f| f.start_row == row)
                .map(|f| f.inner.start);
            if let Some(at) = at {
                self.go(cx, |c, b| c.set_cursor(b, at));
            }
        }
        cx.notify();
    }

    fn unfold_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let before = self.map.folds.len();
        self.map.folds.retain(|f| f.start_row != row);
        if self.map.folds.len() != before {
            self.rebuild_map(cx);
            cx.notify();
        }
    }

    /// Unfolds every block hiding `offset` (so a caret put there shows).
    fn reveal(&mut self, offset: usize, cx: &App) {
        let row = self.document.read(cx).buffer.offset_to_point(offset).row;
        let before = self.map.folds.len();
        self.map
            .folds
            .retain(|f| !(row > f.start_row && row <= f.end_row));
        if self.map.folds.len() != before {
            self.rebuild_map(cx);
        }
    }

    fn reveal_carets(&mut self, cx: &App) {
        let heads: Vec<usize> =
            self.with_buffer(cx, |c, _| c.selections().iter().map(|s| s.head).collect());
        for head in heads {
            self.reveal(head, cx);
        }
    }

    // ---- scrolling ------------------------------------------------------------

    /// Scrolls just enough for the caret's display row to be on screen.
    fn scroll_to_cursor(&mut self, cx: &App) {
        self.sync_map(cx);
        self.reveal_x = true;
        let lh = self.line_height();
        let point = self.cursor_position(cx);
        let row = self.map.display_row(point.row, point.column);
        // A row's code vision comes into view with it.
        let top = self.map.top(
            self.map
                .lens_row(point.row)
                .filter(|_| self.map.segment_of(point.row, point.column) == 0)
                .unwrap_or(row),
        );
        let bottom = self.map.top(row) + lh;
        if self.embed.is_some() {
            // A hosted view never scrolls itself: its host follows the caret
            // (the conflict card's result did not, M10 walkthrough).
            let y = self.last_bounds.origin.y;
            self.embed_reveal.set(Some((y + top, y + bottom)));
            return;
        }
        let height = self.last_bounds.size.height;
        if height <= px(0.) {
            return;
        }
        // Sticky lines cover the top rows; keep the caret below them, and Fleet's
        // margins of whole rows above and below it where the view has room for them.
        // Only the sticky headers above the caret's line can stick over it (the
        // last frame's may belong to a scope the caret has left: Page Up from the
        // end of `main.rs` to line 5 keeps Fleet's one row of margin, M10).
        let sticky = lh * self.sticky_rows.iter().filter(|r| **r < point.row).count() as f32;
        let (above, below) = if height
            >= lh * (EDITOR_SCROLL_MARGIN_TOP_LINES + EDITOR_SCROLL_MARGIN_BOTTOM_LINES + 1.)
                + sticky
        {
            (
                lh * EDITOR_SCROLL_MARGIN_TOP_LINES,
                lh * EDITOR_SCROLL_MARGIN_BOTTOM_LINES,
            )
        } else {
            (px(0.), px(0.))
        };
        // The find bar's band covers the view's top as sticky lines do.
        let covered = sticky + self.top_inset;
        if top < self.scroll_y + covered + above {
            self.scroll_y = (top - covered - above).max(self.min_scroll_y());
        } else if bottom + below > self.scroll_y + height {
            let max = self.max_scroll_y(cx);
            self.scroll_y = (bottom + below - height).min(max.max(bottom - height));
        }
    }

    /// Sideways, without soft wrap: scrolls just enough for the caret to be
    /// in the text area with `EDITOR_SCROLL_MARGIN_COLUMNS` beside it, so
    /// what is typed at a long line's end stays in view.
    fn reveal_caret_x(&mut self, window: &mut Window, cx: &App) {
        let at = self.cursor_position(cx);
        let doc = self.document.read(cx);
        let theme = cx.global::<Theme>();
        let (line, column) = self.map.display_line_at(&doc.buffer, at);
        let shaped =
            shape_display_line(&line, &[], theme, self.tm.font_size, &self.options, window);
        let x = shaped.x_for_index(line.display_byte_for_char(column));
        let view = self.last_bounds.size.width
            - self.text_offset()
            - px(self.tm.gutter_width)
            - px(self.tm.wrap_reserve);
        let margin = self.space_width() * EDITOR_SCROLL_MARGIN_COLUMNS;
        self.scroll_x = px(scroll_x_to_show(
            f32::from(self.scroll_x),
            f32::from(x),
            f32::from(view),
            f32::from(margin),
        ));
    }

    /// Scrolls the caret's row to the middle of the view (a jump: goto, find).
    /// Scrolls the caret's row to the middle of the view, visible or not.
    fn center_cursor_always(&mut self, cx: &App) {
        self.sync_map(cx);
        self.reveal_x = true;
        let height = self.last_bounds.size.height;
        if height <= px(0.) {
            self.center_pending = true;
            return;
        }
        let lh = self.line_height();
        let point = self.cursor_position(cx);
        let row = self.map.display_row(point.row, point.column);
        let max = self.max_scroll_y(cx);
        self.scroll_y = (self.map.top(row) - (height - lh) / 2.).clamp(self.min_scroll_y(), max);
    }

    fn center_cursor(&mut self, cx: &App) {
        self.sync_map(cx);
        self.reveal_x = true;
        let lh = self.line_height();
        let point = self.cursor_position(cx);
        let row = self.map.display_row(point.row, point.column);
        let height = self.last_bounds.size.height;
        if height <= px(0.) {
            // A view not laid out yet (a file Goto opened at a line, M10
            // walkthrough): centred at its first frame.
            self.center_pending = true;
            return;
        }
        let top = self.map.top(row);
        // A row under the find bar's band is out of view (Fleet scrolls a
        // match there into the band's room, M10 editor forms).
        if top < self.scroll_y + self.top_inset || top + lh > self.scroll_y + height {
            let max = self.max_scroll_y(cx);
            self.scroll_y = (top - height / 2.).clamp(self.min_scroll_y(), max);
        }
    }

    /// The scrollable extent: the display rows plus Fleet's overscroll past the end.
    fn content_height(&self) -> Pixels {
        if self.embed.is_some() {
            // A hosted view is as tall as its rows (`editor/embed.rs`).
            return self.map.top(self.map.total);
        }
        self.map.top(self.map.total) + self.line_height() * EDITOR_OVERSCROLL_LINES
    }

    fn max_scroll_y(&mut self, cx: &App) -> Pixels {
        self.sync_map(cx);
        if self.embed.is_some() {
            return px(0.);
        }
        (self.content_height() - self.last_bounds.size.height).max(px(0.))
    }

    fn after_edit(&mut self, cx: &mut Context<Self>) {
        self.expand_last = None;
        self.reveal_carets(cx);
        self.scroll_to_cursor(cx);
        self.restart_blink(cx);
        self.smart_after_edit(cx);
        cx.notify();
    }

    fn after_move(&mut self, cx: &mut Context<Self>) {
        // Fleet hides the hovered row's breakpoint hint once the caret moves,
        // until the pointer moves again (M10 editor forms, `fold`, `folded-caret`).
        self.hovered_row = None;
        self.confine_rename(cx);
        self.reveal_carets(cx);
        self.scroll_to_cursor(cx);
        self.restart_blink(cx);
        self.smart_after_move(cx);
        cx.notify();
    }

    /// `editor.caretBlinkingEnabled`: the caret shows for `CARET_BLINK_MS`,
    /// hides as long, while the view has the focus; any key or click shows it.
    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.blink_epoch += 1;
        if !self.options.caret_blink {
            self.blink_task = None;
            return;
        }
        let epoch = self.blink_epoch;
        self.blink_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(CARET_BLINK_MS))
                .await;
            let go_on = this.update(cx, |this, cx| {
                if this.blink_epoch != epoch {
                    return false;
                }
                this.caret_visible = !this.caret_visible;
                cx.notify();
                true
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
        }));
    }

    // ---- vertical movement through the map -------------------------------------

    /// Up or down by display rows (a wrapped line's segments, past folded
    /// blocks), each caret keeping its display column, inlay hints counted.
    fn move_vertical(&mut self, delta: isize, select: bool, cx: &App) {
        self.sync_map(cx);
        let buffer = &self.document.read(cx).buffer;
        self.cursor.sync(buffer);
        self.map
            .move_carets(&mut self.cursor, &mut self.goals, buffer, delta, select);
    }

    /// Home or End (`end`) by the display row, then the line, as Fleet's
    /// go where lines wrap (`DisplayMap::home_end`).
    fn home_end(&mut self, end: bool, select: bool, cx: &App) {
        self.sync_map(cx);
        let buffer = &self.document.read(cx).buffer;
        self.cursor.sync(buffer);
        self.map.home_end(&mut self.cursor, buffer, end, select);
    }

    // ---- actions --------------------------------------------------------

    fn move_up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(-1, false, cx);
        self.after_move(cx);
    }
    fn move_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(1, false, cx);
        self.after_move(cx);
    }
    fn move_left(&mut self, _: &MoveLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_left(b, false));
        self.after_move(cx);
    }
    fn move_right(&mut self, _: &MoveRight, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_right(b, false));
        self.after_move(cx);
    }
    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(-1, true, cx);
        self.after_move(cx);
    }
    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(1, true, cx);
        self.after_move(cx);
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_left(b, true));
        self.after_move(cx);
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_right(b, true));
        self.after_move(cx);
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.home_end(false, false, cx);
        self.after_move(cx);
    }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.home_end(true, false, cx);
        self.after_move(cx);
    }
    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.home_end(false, true, cx);
        self.after_move(cx);
    }
    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.home_end(true, true, cx);
        self.after_move(cx);
    }
    // Fleet's Page Up and Page Down move the caret a page and scroll only as
    // far as the caret's margins need (M10 editor forms, `scroll`: from line 1
    // the caret goes to 33 and the view to lines 4-35).
    fn page_up(&mut self, _: &PageUp, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows_per_page();
        self.move_vertical(-(rows as isize), false, cx);
        self.after_move(cx);
    }
    fn page_down(&mut self, _: &PageDown, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows_per_page();
        self.move_vertical(rows as isize, false, cx);
        self.after_move(cx);
    }
    fn select_page_up(&mut self, _: &SelectPageUp, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows_per_page();
        self.move_vertical(-(rows as isize), true, cx);
        self.after_move(cx);
    }
    fn select_page_down(&mut self, _: &SelectPageDown, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows_per_page();
        self.move_vertical(rows as isize, true, cx);
        self.after_move(cx);
    }
    fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_doc_start(b, false));
        self.after_move(cx);
    }
    fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_doc_end(b, false));
        self.after_move(cx);
    }
    fn select_doc_start(&mut self, _: &SelectDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_doc_start(b, true));
        self.after_move(cx);
    }
    fn select_doc_end(&mut self, _: &SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_doc_end(b, true));
        self.after_move(cx);
    }
    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_word_left(b, false));
        self.after_move(cx);
    }
    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_word_right(b, false));
        self.after_move(cx);
    }
    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_word_left(b, true));
        self.after_move(cx);
    }
    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.move_word_right(b, true));
        self.after_move(cx);
    }
    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        let pairs = self.language(cx).is_some_and(Language::auto_pairs);
        self.edit(cx, |c, b| c.backspace_with(b, pairs));
        self.after_edit(cx);
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.delete(b));
        self.after_edit(cx);
    }
    fn delete_word_backward(
        &mut self,
        _: &DeleteWordBackward,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(cx, |c, b| c.delete_word_backward(b));
        self.after_edit(cx);
    }
    fn delete_word_forward(
        &mut self,
        _: &DeleteWordForward,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(cx, |c, b| c.delete_word_forward(b));
        self.after_edit(cx);
    }
    fn delete_to_line_start(
        &mut self,
        _: &DeleteToLineStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(cx, |c, b| c.delete_to_line_start(b));
        self.after_edit(cx);
    }
    fn delete_to_line_end(&mut self, _: &DeleteToLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.delete_to_line_end(b));
        self.after_edit(cx);
    }
    fn next_symbol(&mut self, _: &NextSymbol, _: &mut Window, cx: &mut Context<Self>) {
        self.step_symbol(true, cx);
    }
    fn previous_symbol(&mut self, _: &PreviousSymbol, _: &mut Window, cx: &mut Context<Self>) {
        self.step_symbol(false, cx);
    }

    /// `editor/move-caret-to-next-symbol` and its previous: the caret to
    /// the next item of the file's structure (`weep_syntax::symbols::
    /// caret_stops`), a single caret with no selection; past the last or
    /// the first, and in a file with no structure, it stays.
    fn step_symbol(&mut self, forward: bool, cx: &mut Context<Self>) {
        let head = self.caret(cx);
        let to = self.document.update(cx, |doc, _| {
            let stops = {
                let outline = doc.outline_symbols().to_vec();
                let rope = doc.buffer.rope();
                weep_syntax::symbols::caret_stops(&outline, |b| {
                    (b < rope.len_bytes()).then(|| rope.byte(b))
                })
            };
            let byte = doc.buffer.char_to_byte(head.min(doc.buffer.len_chars()));
            let end = doc.buffer.rope().len_bytes();
            weep_syntax::symbols::step_stop(&stops, byte, forward)
                .map(|b| doc.buffer.byte_to_char(b.min(end)))
        });
        let Some(to) = to else {
            return;
        };
        self.go(cx, |c, b| c.set_cursor(b, to));
        self.after_move(cx);
    }
    fn delete_line(&mut self, _: &DeleteLine, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.delete_line(b));
        self.after_edit(cx);
    }
    fn duplicate_line(&mut self, _: &DuplicateLine, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.duplicate_line(b));
        self.after_edit(cx);
    }
    fn move_line_up(&mut self, _: &MoveLineUp, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.move_line(b, true));
        self.after_edit(cx);
    }
    fn move_line_down(&mut self, _: &MoveLineDown, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.move_line(b, false));
        self.after_edit(cx);
    }
    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        let indenter = self.options.indenter;
        self.edit(cx, |c, b| c.newline_with(b, indenter));
        self.after_edit(cx);
    }
    fn newline_below(&mut self, _: &NewlineBelow, _: &mut Window, cx: &mut Context<Self>) {
        let indenter = self.options.indenter;
        self.edit(cx, |c, b| {
            c.move_line_end(b, false);
            c.newline_with(b, indenter);
        });
        self.after_edit(cx);
    }
    fn newline_above(&mut self, _: &NewlineAbove, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| {
            if c.cursor_point(b).row == 0 {
                c.set_cursor(b, 0);
                c.newline(b);
                c.move_up(b, false);
            } else {
                c.move_up(b, false);
                c.move_line_end(b, false);
                c.newline(b);
            }
        });
        self.after_edit(cx);
    }
    fn tab(&mut self, _: &Tab, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.tab(b));
        self.after_edit(cx);
    }
    fn outdent(&mut self, _: &Outdent, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.outdent(b));
        self.after_edit(cx);
    }
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.smart_after_history();
        self.edit(cx, |c, b| c.undo(b));
        self.after_edit(cx);
    }
    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.smart_after_history();
        self.edit(cx, |c, b| c.redo(b));
        self.after_edit(cx);
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.selected_or_line(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        cx.emit(EditorEvent::Copied(text));
    }
    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.selected_or_line(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        cx.emit(EditorEvent::Copied(text));
        self.edit(cx, |c, b| {
            if c.selection.is_empty() && !c.has_multiple() {
                c.delete_line(b);
            } else {
                c.delete(b);
            }
        });
        self.after_edit(cx);
    }
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_text(&text, cx);
        }
    }
    /// Pastes `text` (`paste`, `editor/paste-from-history`): with as many
    /// carets as lines, one line each.
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.replace("\r\n", "\n");
        self.edit(cx, |c, b| {
            c.commit();
            c.paste(b, &text);
            c.commit();
        });
        self.after_edit(cx);
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.select_all(b));
        cx.notify();
    }
    /// The language a comment toggle takes its marks from (the web pack),
    /// as its row of the language table: the one the first selection's
    /// text starts in, which inside a file with embedded languages is the
    /// embedded range's own (a `<style>`'s CSS, a `<script>`'s JavaScript
    /// inside HTML: `weep_syntax::SyntaxTree::language_at`), else the
    /// file's own row (two languages may share a grammar: JSON, and JSON
    /// with comments). A bare caret goes by its line's first char that is
    /// not white space.
    fn comment_language(&mut self, cx: &mut Context<Self>) -> Option<&'static weep_lang::Language> {
        let document = self.document.clone();
        let cursor = &mut self.cursor;
        document.update(cx, |doc, _| {
            let language = doc.language?;
            cursor.sync(&doc.buffer);
            let first = cursor.selections().into_iter().map(|s| s.range()).next()?;
            let from = if first.is_empty() {
                doc.buffer
                    .line_to_char(doc.buffer.offset_to_point(first.start).row)
            } else {
                first.start
            };
            let blank = doc.buffer.slice(from..doc.buffer.len_chars());
            let blank = blank.chars().take_while(|c| *c == ' ' || *c == '\t');
            let byte = doc.buffer.char_to_byte(from + blank.count());
            let at = doc.syntax().map_or(language, |t| t.language_at(byte));
            if at != language {
                return Some(at.row());
            }
            let own = doc.path.as_deref().and_then(weep_lang::of_path);
            Some(own.unwrap_or(language.row()))
        })
    }
    fn comment_line(&mut self, _: &CommentLine, _: &mut Window, cx: &mut Context<Self>) {
        let language = self.comment_language(cx);
        if let Some(prefix) = language.and_then(|l| l.line_comment) {
            self.edit(cx, |c, b| c.toggle_line_comment(b, prefix));
        } else if let Some((open, close)) = language.and_then(|l| l.block_comment) {
            // A language with block comments alone (CSS, HTML): the line
            // is set between its marks.
            self.edit(cx, |c, b| c.toggle_block_comment(b, open, close));
        } else {
            return;
        }
        self.after_edit(cx);
    }
    fn comment_block(&mut self, _: &CommentBlock, _: &mut Window, cx: &mut Context<Self>) {
        let language = self.comment_language(cx);
        let Some((open, close)) = language.and_then(|l| l.block_comment) else {
            return;
        };
        self.edit(cx, |c, b| c.toggle_block_comment(b, open, close));
        self.after_edit(cx);
    }
    fn join_lines(&mut self, _: &JoinLines, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| {
            let row = c.cursor_point(b).row;
            if row + 1 >= b.line_count() {
                return;
            }
            let end = b.line_to_char(row) + b.line_len(row);
            let next = b.line(row + 1);
            let lead = next.chars().take_while(|ch| ch.is_whitespace()).count();
            let glue = if next.trim().is_empty() { "" } else { " " };
            c.replace_range(b, end..end + 1 + lead, glue);
        });
        self.after_edit(cx);
    }
    /// `complete-statement`: the statement at every caret finished
    /// (`weep_syntax::complete_statement`), one undo step.
    fn complete_statement(
        &mut self,
        _: &CompleteStatement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let Some(language) = self.language(cx) else {
            // A file no grammar reads (plain text): the line below, as in
            // Markdown.
            self.newline_below(&NewlineBelow, window, cx);
            return;
        };
        let (heads, primary) = self.with_buffer(cx, |c, _| {
            let heads: Vec<usize> = c.selections().iter().map(|s| s.head).collect();
            let primary = heads.iter().position(|&h| h == c.selection.head);
            (heads, primary.unwrap_or(0))
        });
        let planned = self.document.update(cx, |doc, _| {
            let text = doc.buffer.text();
            let unit = doc.buffer.indent.unit();
            let bytes: Vec<usize> = heads.iter().map(|&h| doc.buffer.char_to_byte(h)).collect();
            let tree = doc.syntax();
            let planned: Vec<Option<weep_syntax::StatementEdit>> = bytes
                .iter()
                .map(|&at| weep_syntax::complete_statement(language, &text, tree, at, &unit))
                .collect();
            if planned.iter().all(Option::is_none) {
                return None;
            }
            // A caret in a string or a comment stays where it is.
            let planned = planned.into_iter().zip(&bytes).map(|(e, &at)| {
                e.unwrap_or(weep_syntax::StatementEdit {
                    range: at..at,
                    text: String::new(),
                    caret: 0,
                })
            });
            // Carets on one line make the same edit: it goes once.
            let mut edits: Vec<(Range<usize>, String, usize)> = Vec::new();
            let mut primary_edit = 0;
            for (i, e) in planned.enumerate() {
                let start = doc.buffer.byte_to_char(e.range.start);
                let end = doc.buffer.byte_to_char(e.range.end);
                let caret = e.text[..e.caret].chars().count();
                let same = edits
                    .iter()
                    .position(|(r, t, _)| *r == (start..end) && *t == e.text);
                let ix = same.unwrap_or_else(|| {
                    edits.push((start..end, e.text, caret));
                    edits.len() - 1
                });
                if i == primary {
                    primary_edit = ix;
                }
            }
            Some((edits, primary_edit))
        });
        // Every caret inside a string or a comment: nothing to finish.
        let Some((edits, primary)) = planned else {
            return;
        };
        self.edit(cx, |c, b| {
            c.commit();
            c.replace_ranges_with_carets(b, edits, primary);
        });
        self.after_edit(cx);
    }
    fn toggle_case(&mut self, _: &ToggleCase, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.toggle_case(b));
        self.after_edit(cx);
    }
    /// Escape: back to one empty caret.
    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        if self.close_problems(cx) {
            return;
        }
        self.go(cx, |c, b| {
            let head = c.selection.head;
            c.clear_extra();
            c.set_cursor(b, head);
        });
        self.expand_last = None;
        cx.notify();
    }

    // ---- multiple carets ------------------------------------------------------

    /// Above (-1) or below (1), under the carets there: the inlay hints of
    /// a row move its columns.
    fn add_caret_row(&mut self, delta: isize, cx: &App) {
        self.sync_map(cx);
        let buffer = &self.document.read(cx).buffer;
        self.cursor.sync(buffer);
        self.map
            .add_caret(&mut self.cursor, &mut self.goals, buffer, delta);
    }

    fn add_caret_above(&mut self, _: &AddCaretAbove, _: &mut Window, cx: &mut Context<Self>) {
        self.add_caret_row(-1, cx);
        self.after_move(cx);
    }
    fn add_caret_below(&mut self, _: &AddCaretBelow, _: &mut Window, cx: &mut Context<Self>) {
        self.add_caret_row(1, cx);
        self.after_move(cx);
    }
    fn add_carets_to_line_ends(
        &mut self,
        _: &AddCaretsToLineEnds,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(cx, |c, b| c.add_carets_to_ends_of_selected_lines(b));
        self.after_move(cx);
    }
    fn select_next_occurrence(
        &mut self,
        _: &SelectNextOccurrence,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(cx, |c, b| c.select_next_occurrence(b));
        self.after_move(cx);
    }
    fn select_all_occurrences(
        &mut self,
        _: &SelectAllOccurrences,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(cx, |c, b| c.select_all_occurrences(b));
        self.after_move(cx);
    }
    fn unselect_occurrence(
        &mut self,
        _: &UnselectOccurrence,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(cx, |c, b| c.unselect_occurrence(b));
        self.after_move(cx);
    }

    // ---- structure: expand, shrink, brackets, folds -----------------------------

    /// `expand-selection`: the word (its camel hump first with
    /// `editor.honorCamelHumps`), then the enclosing syntax nodes outwards.
    fn expand_selection(&mut self, _: &ExpandSelection, _: &mut Window, cx: &mut Context<Self>) {
        let before = self.with_buffer(cx, |c, _| c.selection);
        if self.expand_last != Some(before) {
            self.expand_history.clear();
        }
        let camel = self.options.camel_humps;
        let mut changed = false;
        if before.is_empty() {
            changed = self.with_cursor_mut(cx, |c, b| c.expand_to_word(b, camel));
        }
        if !changed {
            let after = self.document.update(cx, |doc, _| {
                let range = before.range();
                let start = doc.buffer.char_to_byte(range.start);
                let end = doc.buffer.char_to_byte(range.end);
                let node = doc.syntax().and_then(|t| t.expand(start..end))?;
                Some(doc.buffer.byte_to_char(node.start)..doc.buffer.byte_to_char(node.end))
            });
            if let Some(range) = after {
                self.go(cx, |c, b| c.select(b, range.start, range.end));
                changed = true;
            } else if !before.is_empty() {
                let len = self.document.read(cx).buffer.len_chars();
                if before.range() != (0..len) {
                    self.go(cx, |c, b| c.select(b, 0, len));
                    changed = true;
                }
            }
        }
        if changed {
            self.expand_history.push(before);
            self.expand_last = Some(self.with_buffer(cx, |c, _| c.selection));
            self.after_move(cx);
        }
    }

    /// `shrink-selection`: back one `expand-selection` step, else into the
    /// largest child node at the caret.
    fn shrink_selection(&mut self, _: &ShrinkSelection, _: &mut Window, cx: &mut Context<Self>) {
        let current = self.with_buffer(cx, |c, _| c.selection);
        if self.expand_last == Some(current) {
            if let Some(previous) = self.expand_history.pop() {
                self.go(cx, |c, b| c.select(b, previous.anchor, previous.head));
                self.expand_last = Some(previous);
                self.after_move(cx);
                return;
            }
        }
        self.expand_history.clear();
        if current.is_empty() {
            return;
        }
        let inner = self.document.update(cx, |doc, _| {
            let range = current.range();
            let start = doc.buffer.char_to_byte(range.start);
            let end = doc.buffer.char_to_byte(range.end);
            let caret = doc.buffer.char_to_byte(current.head);
            let node = doc.syntax().and_then(|t| t.shrink(start..end, caret))?;
            Some(doc.buffer.byte_to_char(node.start)..doc.buffer.byte_to_char(node.end))
        });
        match inner {
            Some(range) => self.go(cx, |c, b| c.select(b, range.start, range.end)),
            None => self.go(cx, |c, b| {
                let head = c.selection.head;
                c.set_cursor(b, head);
            }),
        }
        self.expand_last = Some(self.with_buffer(cx, |c, _| c.selection));
        self.after_move(cx);
    }

    /// The bracket pair at the caret: the grammar's, else the text scan's.
    fn bracket_pair(&mut self, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let caret = self.caret(cx);
        self.document.update(cx, |doc, _| {
            let byte = doc.buffer.char_to_byte(caret);
            if let Some(tree) = doc.syntax() {
                if let Some((open, close)) = tree.matching_bracket(byte) {
                    return Some((
                        doc.buffer.byte_to_char(open),
                        doc.buffer.byte_to_char(close),
                    ));
                }
                // A plain-text fallback only where the grammar has no answer
                // because the caret is not on a bracket token at all.
            }
            analysis::matching_bracket(&doc.buffer, caret)
        })
    }

    fn move_to_matching_bracket(
        &mut self,
        _: &MoveToMatchingBracket,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let caret = self.caret(cx);
        let Some((open, close)) = self.bracket_pair(cx) else {
            return;
        };
        // From the opener to after the closer, from the closer to the opener.
        let to = if caret == open || caret == open + 1 {
            close + 1
        } else {
            open
        };
        self.go(cx, |c, b| c.set_cursor(b, to));
        self.after_move(cx);
    }

    /// `editor/collapse-folding`: the innermost block around the caret.
    fn collapse_folding(&mut self, _: &CollapseFolding, _: &mut Window, cx: &mut Context<Self>) {
        let row = self.cursor_position(cx).row;
        let head = self.document.update(cx, |doc, _| {
            doc.exact_folds()
                .iter()
                .filter(|f| f.start_row <= row && row <= f.end_row)
                .max_by_key(|f| f.start_row)
                .map(|f| f.start_row)
        });
        if let Some(head) = head {
            self.fold_row(head, cx);
            self.scroll_to_cursor(cx);
        }
    }

    /// `editor/expand-folding`: the folded block the caret is on or in.
    fn expand_folding(&mut self, _: &ExpandFolding, _: &mut Window, cx: &mut Context<Self>) {
        let row = self.cursor_position(cx).row;
        let head = self
            .map
            .folds
            .iter()
            .filter(|f| f.start_row <= row && row <= f.end_row)
            .max_by_key(|f| f.start_row)
            .map(|f| f.start_row);
        if let Some(head) = head {
            self.unfold_row(head, cx);
        }
    }

    fn with_cursor_mut<R>(&mut self, cx: &App, f: impl FnOnce(&mut Cursor, &Buffer) -> R) -> R {
        let doc = self.document.read(cx);
        self.cursor.sync(&doc.buffer);
        f(&mut self.cursor, &doc.buffer)
    }

    // ---- what the find bar and the workspace drive ------------------------------

    /// A Markdown preview to the right (`Some(gap)`): the status badge moves
    /// to its top right, as Fleet's does.
    /// Set while the workspace lays out the tab, before this view renders.
    pub fn set_status_beside(&self, gap: Option<Pixels>) {
        self.status_beside.set(gap);
    }

    /// How far below the top the status badge sits (the find bar's band).
    pub fn status_top(&self) -> Pixels {
        self.status_top
    }

    /// Fleet keeps the status badge under the find bar (seventeenth pass).
    pub fn set_status_top(&mut self, top: Pixels, cx: &mut Context<Self>) {
        if self.status_top != top {
            self.status_top = top;
            cx.notify();
        }
    }

    /// The find bar's band (`top_inset`): opening it leaves the view where it
    /// was and adds the band to the scroll range above the text, as Fleet's
    /// thumb shows (M10 editor forms, `find`); closing it takes the band away.
    pub fn set_top_inset(&mut self, inset: Pixels, cx: &mut Context<Self>) {
        if self.top_inset != inset {
            self.top_inset = inset;
            self.scroll_y = self.scroll_y.max(-inset);
            cx.notify();
        }
    }

    /// The top of the scroll range: the find bar's band above the first line.
    fn min_scroll_y(&self) -> Pixels {
        -self.top_inset
    }

    pub fn set_search(&mut self, search: Option<Search>, cx: &mut Context<Self>) {
        if self.search != search {
            self.search = search;
            self.search_generation += 1;
            cx.notify();
        }
    }

    /// The display rows the find matches mark on the scrollbar, sorted.
    fn search_mark_rows(&mut self, cx: &App) -> Rc<Vec<usize>> {
        let Some(search) = &self.search else {
            return Rc::default();
        };
        let key = (self.search_generation, self.map.generation);
        if let Some((kept, rows)) = &self.search_marks {
            if *kept == key {
                return rows.clone();
            }
        }
        let buffer = &self.document.read(cx).buffer;
        let mut rows: Vec<usize> = search
            .matches
            .iter()
            .map(|m| {
                let p = buffer.offset_to_point(m.start);
                self.map.display_row(p.row, p.column)
            })
            .collect();
        rows.sort_unstable();
        rows.dedup();
        let rows = Rc::new(rows);
        self.search_marks = Some((key, rows.clone()));
        rows
    }

    /// `select_range` for a byte range (a symbol's name from the syntax tree).
    pub fn select_bytes(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let (start, end) = {
            let b = &self.document.read(cx).buffer;
            (b.byte_to_char(range.start), b.byte_to_char(range.end))
        };
        self.select_range(start..end, cx);
    }

    /// A right click: the caret moves there unless the click lands in the
    /// selection (estimate: what most editors do), then the menu opens.
    fn right_click(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        let hit = self.hit(event.position, window, cx);
        // M8: on a breakpoint, its own menu (batch 13); the caret stays
        // (estimate: Fleet's caret was on the line already). A right click
        // on the bare hint keeps the editor's menu (estimate).
        if let Hit::Breakpoint(row) = hit {
            let path = self.document.read(cx).path.clone();
            if let Some(path) = path.filter(|_| self.breakpoint_rows(cx).contains(&row)) {
                self.breakpoint_menu_row = Some(row);
                cx.notify();
                cx.emit(EditorEvent::BreakpointMenu {
                    position: event.position,
                    path,
                    line: row,
                });
                return;
            }
        }
        // A right click on a run icon does nothing (twenty-fourth pass:
        // Fleet opens its menu on the left click).
        if let Hit::RunIcon(_) = hit {
            return;
        }
        // M12: elsewhere on a row's gutter, the gutter's menu (both IDEs
        // add a bookmark from it, the live pass).
        if let Hit::Bookmark(row) | Hit::Chevron(row) | Hit::Breakpoint(row) = hit {
            if let Some(path) = self
                .document
                .read(cx)
                .path
                .clone()
                .filter(|_| self.options.bookmarks)
            {
                cx.emit(EditorEvent::GutterMenu {
                    position: event.position,
                    path,
                    line: row,
                });
                return;
            }
        }
        if let Hit::Text(offset) = hit {
            let inside = self.with_buffer(cx, |c, _| {
                c.selections().iter().any(|s| s.range().contains(&offset))
            });
            if !inside {
                self.go(cx, |c, b| c.set_cursor(b, offset));
                cx.notify();
            }
        }
        cx.emit(EditorEvent::ContextMenu(event.position));
    }

    /// Selects `range` (the caret at its end), unfolding and scrolling to it.
    pub fn select_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.select(b, range.start, range.end));
        self.reveal_carets(cx);
        self.center_cursor(cx);
        self.restart_blink(cx);
        cx.notify();
    }

    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.replace_range(b, range, text));
        self.after_edit(cx);
    }

    /// Several replacements as one undo step (`replace-all`).
    pub fn replace_ranges(&mut self, edits: Vec<(Range<usize>, String)>, cx: &mut Context<Self>) {
        self.edit(cx, |c, b| c.replace_ranges(b, edits));
        self.after_edit(cx);
    }

    /// A server's edit (a rename, a quick fix, a reformat): the carets stay
    /// where they were in the text.
    pub fn replace_ranges_in_place(
        &mut self,
        edits: Vec<(Range<usize>, String)>,
        cx: &mut Context<Self>,
    ) {
        self.edit(cx, |c, b| c.replace_ranges_in_place(b, edits));
        self.after_edit(cx);
    }

    /// Lays `view` between buffer row `row` and the next over `rows` display
    /// rows that show no text, scrolling with the text (Fleet's interline:
    /// the inline usages); `None` removes it.
    pub fn set_interline(
        &mut self,
        at: Option<(usize, InterlineHeight, gpui::AnyView)>,
        cx: &mut Context<Self>,
    ) {
        let row = at.as_ref().map(|(row, _, _)| *row);
        self.interline = at;
        // Fleet scrolls the block into view with two rows of text under it.
        self.sync_map(cx);
        if let Some((row, rows)) =
            row.and_then(|r| self.map.blocks.iter().find(|b| b.0 == r).copied())
        {
            let height = self.last_bounds.size.height;
            if let Some(start) = self.map.block_start(row) {
                let end = self.map.top(start + rows + 2);
                if height > px(0.) && end > self.scroll_y + height {
                    let max = self.max_scroll_y(cx);
                    let line_top = self.map.top(start.saturating_sub(1));
                    self.scroll_y = (end - height).min(line_top).clamp(self.min_scroll_y(), max);
                }
            }
        }
        cx.notify();
    }

    /// The interline view, placed over its block's rows and clipped to the view.
    fn render_interline(&mut self, cx: &App) -> Option<gpui::AnyElement> {
        let (row, _, view) = self.interline.clone()?;
        self.sync_map(cx);
        let start = self.map.block_start(row)?;
        let rows = self.map.rows.get(row).map_or(0, |r| r.block);
        let lh = self.line_height();
        let top = self.map.top(start) - self.scroll_y;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(top)
                        .h(lh * rows as f32)
                        .child(view),
                )
                .into_any_element(),
        )
    }

    /// `goto/line`: one caret at the 0-based row and column, centred.
    pub fn goto(&mut self, row: usize, column: usize, cx: &mut Context<Self>) {
        self.go(cx, |c, b| c.goto(b, row, column));
        self.reveal_carets(cx);
        // Fleet centres the line even when it was already in view (fifteenth
        // pass, the `smart` scene's jump to 29:5).
        self.center_cursor_always(cx);
        self.restart_blink(cx);
        cx.notify();
    }

    /// The selection, or the whole current line when there is none (what
    /// Fleet copies on a bare Ctrl+C). Several carets copy their selections
    /// joined by newlines.
    fn selected_or_line(&mut self, cx: &App) -> String {
        self.with_buffer(cx, |c, b| {
            let selections = c.selections();
            if selections.len() > 1 {
                return selections
                    .iter()
                    .map(|s| {
                        if s.is_empty() {
                            b.line(b.offset_to_point(s.head).row)
                        } else {
                            b.slice(s.range())
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            if c.selection.is_empty() {
                let row = c.cursor_point(b).row;
                let mut line = b.line(row);
                line.push('\n');
                line
            } else {
                c.selected_text(b)
            }
        })
    }

    // ---- mouse ----------------------------------------------------------

    /// The run icon's box's left edge, from the gutter's left. The tui
    /// gutter keeps the run icon in its own first cell.
    fn run_icon_left(&self) -> Pixels {
        if self.options.run_after_numbers && self.tm.cell.is_none() {
            px(self.tm.gutter_number_right + 4.)
        } else {
            px(self.tm.run_icon_x)
        }
    }

    /// Where the menu of the run icon clicked at `position` goes, in window
    /// coordinates: its top-left corner `run_icon_menu_dx` left of the
    /// icon's 16 px box and `run_icon_menu_dy` under it (twenty-fourth
    /// pass); in the tui skin the box's frame on the icon's cell column,
    /// on the row under the icon's.
    fn run_icon_menu_anchor(&self, position: Point<Pixels>, cx: &App) -> Point<Pixels> {
        let bounds = self.last_bounds;
        let lh = self.line_height();
        let d = self
            .map
            .row_at(position.y - bounds.origin.y + self.scroll_y);
        let row_top = bounds.origin.y + self.map.top(d) - self.scroll_y;
        let left = bounds.origin.x + self.text_offset() + self.run_icon_left();
        if self.tm.cell.is_some() {
            return point(left, row_top + lh);
        }
        let m = cx.global::<Metrics>();
        let icon = px(self.tm.icon_size);
        point(
            left - px(m.run_icon_menu_dx),
            row_top + (lh + icon) / 2. + px(m.run_icon_menu_dy),
        )
    }

    /// What a window point lands on: a text offset, a fold chevron, a folded
    /// mark, or a sticky line.
    fn hit(&mut self, position: Point<Pixels>, window: &mut Window, cx: &App) -> Hit {
        self.sync_map(cx);
        let bounds = self.last_bounds;
        let lh = self.line_height();
        let y_in = position.y - bounds.origin.y;
        if y_in >= px(0.) {
            let sticky = (y_in / lh).floor() as usize;
            if sticky < self.sticky_rows.len() {
                return Hit::Sticky(self.sticky_rows[sticky]);
            }
        }
        let y = y_in + self.scroll_y;
        let d = self.map.row_at(y);
        if let Some(row) = self.map.lens_at(d) {
            return match self.lens_hit(row, position) {
                Some(ix) => Hit::CodeVision(row, ix),
                None => Hit::Gap,
            };
        }
        let (row, seg) = self.map.at(d);
        if position.x - bounds.origin.x < px(self.tm.line_status_hit) {
            if let Some(ix) = self.hunk_at(row, cx) {
                return Hit::LineStatus(ix);
            }
        }
        let x_in = position.x - bounds.origin.x - self.text_offset();
        if self.in_status_cell(x_in) && seg == 0 {
            if let Some(ix) = self.tui_hunk_at(row, cx) {
                return Hit::LineStatus(ix);
            }
        }
        // M8: the breakpoint spot, where the hint shows. A row with a
        // breakpoint gives it the click; elsewhere a run icon keeps its own.
        let on_spot = seg == 0 && self.on_breakpoint_spot(x_in, cx);
        if on_spot && self.breakpoint_rows(cx).contains(&row) {
            return Hit::Breakpoint(row);
        }
        let run_left = self.run_icon_left();
        if self.options.run_in_gutter
            && seg == 0
            && x_in >= run_left
            && x_in < run_left + px(self.tm.icon_size)
        {
            if let Some((_, ix)) = self.run_rows(cx).iter().find(|(r, _)| *r == row) {
                return Hit::RunIcon(*ix);
            }
        }
        // M9: a gutter mark, in the run icon's place.
        if self.options.gutter_marks
            && seg == 0
            && x_in >= run_left
            && x_in < run_left + px(self.tm.icon_size)
        {
            if let Some(ix) = self.gutter_marks.iter().position(|(r, _)| *r == row) {
                return Hit::GutterMark(ix);
            }
        }
        if on_spot {
            return Hit::Breakpoint(row);
        }
        let chevron_left = px(self.tm.fold_chevron_x);
        if x_in >= chevron_left && x_in < chevron_left + px(self.tm.icon_size) && seg == 0 {
            if self.map.fold_at_head(row).is_some() {
                return Hit::Chevron(row);
            }
            let foldable = self.document.update_folds(cx, row);
            if foldable {
                return Hit::Chevron(row);
            }
            // M12: a bookmark where no chevron is.
            if self.bookmark_in_fold_column(row, cx) {
                return Hit::Bookmark(row);
            }
        }
        let buffer = &self.document.read(cx).buffer;
        let range = self.map.segment_range(buffer, row, seg);
        let mut x = x_in - px(self.tm.gutter_width) + self.scroll_x;
        if seg > 0 {
            x -= px(self.tm.wrap_indent);
        }
        let theme = cx.global::<Theme>();
        let fold = self.map.fold_at_head(row).cloned();
        let line_text = buffer.line(row);
        if let Some(fold) = fold {
            let head = self.map.shown_cols(buffer, row, seg);
            let line = self.map.display_line(buffer, row, &line_text, &head);
            let shaped =
                shape_display_line(&line, &[], theme, self.tm.font_size, &self.options, window);
            let mark_left = shaped.width;
            let mark_right = mark_left + self.space_width() * self.tm.folded_mark_cells;
            if x >= mark_left && x < mark_right {
                return Hit::FoldedMark(row);
            }
            if x >= mark_right {
                let tail_col = fold.inner.end - buffer.line_to_char(fold.end_row);
                let end_text = buffer.line(fold.end_row);
                let tail_line = self
                    .map
                    .display_tail(buffer, fold.end_row, &end_text, tail_col);
                let tail = shape_display_line(
                    &tail_line,
                    &[],
                    theme,
                    self.tm.font_size,
                    &self.options,
                    window,
                );
                let disp = tail.closest_index_for_x(x - mark_right);
                let col = tail_col + tail_line.char_for_display_byte(disp);
                return Hit::Text(buffer.point_to_offset(TextPoint::new(fold.end_row, col)));
            }
            let disp_byte = shaped.closest_index_for_x(x.max(px(0.)));
            let column = line.char_for_display_byte(disp_byte);
            return Hit::Text(buffer.point_to_offset(TextPoint::new(row, column)));
        }
        let line = self.map.display_line(buffer, row, &line_text, &range);
        let shaped =
            shape_display_line(&line, &[], theme, self.tm.font_size, &self.options, window);
        let disp_byte = shaped.closest_index_for_x(x.max(px(0.)));
        let continues = self.map.continues(row, seg);
        let column = line.clicked_column(disp_byte, &range, continues);
        Hit::Text(buffer.point_to_offset(TextPoint::new(row, column)))
    }

    /// The Fleet skin's scroll bar: its thumb along the view's height, None
    /// when everything shows or the view has no bar (the tui skin's is the
    /// frame's edge, a hosted view's is its host's).
    fn bar_thumb(&mut self, cx: &App) -> Option<crate::scrollbar::Thumb> {
        if self.tm.cell.is_some() || self.tm.scrollbar_thumb <= 0. || self.embed.is_some() {
            return None;
        }
        self.sync_map(cx);
        let track = f32::from(self.last_bounds.size.height);
        crate::scrollbar::thumb(
            f32::from(self.scroll_y + self.top_inset),
            f32::from(self.content_height() + self.top_inset),
            track,
            track,
            self.tm.scrollbar_thumb_min,
        )
    }

    /// The text area: from the gutter's end to where a wrapped line would
    /// end. Its left edge from the view's, and its width.
    fn text_area(&self) -> (Pixels, Pixels) {
        let left = self.text_offset() + px(self.tm.gutter_width);
        let width = self.last_bounds.size.width - left - px(self.tm.wrap_reserve);
        (left, width.max(px(0.)))
    }

    /// How wide the text is taken to be: the longest line's chars at one
    /// space each with the caret's margin after them (an estimate: a tab or
    /// a wide char is more than a space), and never less than what the view
    /// is scrolled to, so the bar's thumb always has a place.
    fn content_width(&mut self, cx: &App) -> Pixels {
        let buffer = &self.document.read(cx).buffer;
        let version = buffer.version();
        let chars = match self.longest {
            Some((v, chars)) if v == version => chars,
            _ => {
                let chars = buffer.longest_line();
                self.longest = Some((version, chars));
                chars
            }
        };
        let text = self.space_width() * (chars as f32 + EDITOR_SCROLL_MARGIN_COLUMNS);
        text.max(self.scroll_x + self.text_area().1)
    }

    /// The bar along the bottom: its thumb along the text area's width,
    /// None when every line fits, with soft wrap, or where the view has no
    /// bar (the tui skin, a hosted view).
    fn hbar_thumb(&mut self, cx: &App) -> Option<crate::scrollbar::Thumb> {
        if self.tm.cell.is_some()
            || self.tm.scrollbar_thumb <= 0.
            || self.embed.is_some()
            || self.options.soft_wrap
        {
            return None;
        }
        let view = f32::from(self.text_area().1);
        crate::scrollbar::thumb(
            f32::from(self.scroll_x),
            f32::from(self.content_width(cx)),
            view,
            view,
            self.tm.scrollbar_thumb_min,
        )
    }

    /// Whether `position` is on the bottom bar: the zone at the view's
    /// bottom edge, along the text area. The corner is the upright bar's.
    fn on_hbar(&mut self, position: Point<Pixels>, cx: &App) -> bool {
        let bounds = self.last_bounds;
        let zone = crate::scrollbar::zone(self.tm.scrollbar_thumb, cx.global::<Metrics>());
        let across = f32::from(bounds.origin.y + bounds.size.height - position.y);
        let (left, width) = self.text_area();
        let along = position.x - bounds.origin.x - left;
        bounds.contains(&position)
            && crate::scrollbar::in_zone(across, zone)
            && along >= px(0.)
            && along < width
            && !self.on_bar(position, cx)
            && self.hbar_thumb(cx).is_some()
    }

    /// A press on the bottom bar holds its thumb, or brings it under the
    /// pointer first; false for a press anywhere else.
    fn press_hbar(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.on_hbar(event.position, cx) {
            return false;
        }
        let Some(thumb) = self.hbar_thumb(cx) else {
            return false;
        };
        let at = f32::from(event.position.x - self.last_bounds.origin.x - self.text_area().0);
        let (grab, jump) = thumb.press(at);
        self.hbar.drag = Some(grab);
        if let Some(scroll) = jump {
            self.scroll_x = px(scroll).max(px(0.));
        }
        cx.notify();
        true
    }

    /// Whether `position` is on the scroll bar: the zone at the view's right edge.
    fn on_bar(&mut self, position: Point<Pixels>, cx: &App) -> bool {
        let bounds = self.last_bounds;
        let zone = crate::scrollbar::zone(self.tm.scrollbar_thumb, cx.global::<Metrics>());
        let across = f32::from(bounds.origin.x + bounds.size.width - position.x);
        bounds.contains(&position)
            && crate::scrollbar::in_zone(across, zone)
            && self.bar_thumb(cx).is_some()
    }

    /// The bar's scroll (from the top of the find bar's band) as the view's.
    fn bar_scroll_to(&mut self, scroll: f32, cx: &mut Context<Self>) {
        let max = self.max_scroll_y(cx);
        self.scroll_y = (px(scroll) - self.top_inset).clamp(self.min_scroll_y(), max);
        cx.notify();
    }

    /// A press on the scroll bar holds the thumb, or brings it under the
    /// pointer first; false for a press anywhere else. Apart from the view's
    /// own presses it serves a host that keeps every other press from the
    /// view (Goto's preview), which the drag and the release then reach as
    /// they do here.
    pub(crate) fn press_bar(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.on_bar(event.position, cx) {
            return false;
        }
        let Some(thumb) = self.bar_thumb(cx) else {
            return false;
        };
        let at = f32::from(event.position.y - self.last_bounds.origin.y);
        let (grab, jump) = thumb.press(at);
        self.bar.drag = Some(grab);
        if let Some(scroll) = jump {
            self.bar_scroll_to(scroll, cx);
        }
        cx.notify();
        true
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        if self.press_bar(event, cx) || self.press_hbar(event, cx) {
            return;
        }
        // M9: a click in the text closes the macro expansion.
        self.close_macro_expansion(cx);
        let hit = self.hit(event.position, window, cx);
        let shift = event.modifiers.shift;
        let alt = event.modifiers.alt;
        let clicks = event.click_count;
        if !matches!(hit, Hit::LineStatus(_)) && self.status_popup.take().is_some() {
            cx.notify();
        }
        match hit {
            Hit::LineStatus(ix) => {
                self.status_popup = if self.status_popup == Some(ix) {
                    None
                } else {
                    Some(ix)
                };
                cx.notify();
            }
            Hit::Chevron(row) => {
                if self.map.fold_at_head(row).is_some() {
                    self.unfold_row(row, cx);
                } else {
                    self.fold_row(row, cx);
                }
            }
            Hit::FoldedMark(row) => {
                // Fleet unfolds and puts the caret at the start of the block's
                // inside, just after its opening bracket (sixteenth pass: 7:20 on
                // `pub struct Record {`).
                let at = self.map.fold_at_head(row).map(|f| f.inner.start);
                self.unfold_row(row, cx);
                if let Some(at) = at {
                    self.go(cx, |c, b| c.set_cursor(b, at));
                    self.restart_blink(cx);
                }
            }
            Hit::RunIcon(config) => {
                // The caret goes to the icon's line (unless it is on it), so
                // the chords the menu's rows show (`run/run-in-context`,
                // `debug/debug-in-context`) act on the same configuration.
                let row = self
                    .run_rows(cx)
                    .iter()
                    .find(|(_, ix)| *ix == config)
                    .map(|(r, _)| *r);
                if let Some(row) = row {
                    let on_row = self.with_buffer(cx, |c, b| c.cursor_point(b).row == row);
                    if !on_row {
                        self.go(cx, |c, b| {
                            let at = b.line_to_char(row);
                            c.set_cursor(b, at)
                        });
                        cx.notify();
                    }
                }
                let anchor = self.run_icon_menu_anchor(event.position, cx);
                cx.emit(EditorEvent::RunIcon {
                    config,
                    anchor,
                    shift,
                    alt,
                });
            }
            Hit::Breakpoint(row) => self.toggle_breakpoints(&[row], cx),
            Hit::Bookmark(row) => self.toggle_bookmarks(&[row], cx),
            // M9: the workspace asks the server where the mark leads; a
            // list opens where a run icon's menu does.
            Hit::GutterMark(ix) => {
                if let Some((_, mark)) = self.gutter_marks.get(ix).cloned() {
                    let anchor = self.run_icon_menu_anchor(event.position, cx);
                    cx.emit(EditorEvent::GutterMark { mark, anchor });
                }
            }
            Hit::CodeVision(row, ix) => {
                let lens = self
                    .document
                    .read(cx)
                    .code_vision()
                    .iter()
                    .find(|(r, _)| *r == row)
                    .and_then(|(_, lenses)| lenses.get(ix).cloned());
                if let Some(lens) = lens {
                    cx.emit(EditorEvent::CodeVision { row, lens });
                }
            }
            Hit::Gap => {}
            Hit::Sticky(row) => {
                // A sticky line scrolls its block head to the top.
                let d = self.map.display_row(row, 0);
                self.scroll_y = self.map.top(self.map.lens_row(row).unwrap_or(d));
                cx.notify();
            }
            Hit::Text(offset) => {
                // Ctrl+click (Cmd on macOS) goes to the declaration (M7).
                if event.modifiers.secondary() && clicks < 2 && self.smart.on {
                    self.go(cx, |c, b| c.set_cursor(b, offset));
                    self.restart_blink(cx);
                    cx.emit(EditorEvent::GoToDefinition { offset });
                    cx.notify();
                    return;
                }
                self.go(cx, |c, b| match clicks {
                    2 => {
                        let range = c.word_range_at(b, offset);
                        c.select(b, range.start, range.end);
                    }
                    n if n >= 3 => {
                        let row = b.offset_to_point(offset).row;
                        let range = c.line_range(b, row);
                        c.select(b, range.start, range.end);
                    }
                    _ => {
                        if shift {
                            let anchor = c.selection.anchor;
                            c.select(b, anchor, offset);
                        } else if alt {
                            // Alt+click: another caret (kept as the primary),
                            // also while a debug session is stopped (Fleet
                            // has no quick evaluate on a click; twenty-fourth
                            // pass).
                            c.add_caret_at(b, offset);
                        } else {
                            c.set_cursor(b, offset);
                        }
                    }
                });
                if clicks < 2 {
                    self.dragging = true;
                }
                self.expand_last = None;
                self.restart_blink(cx);
                cx.notify();
            }
        }
    }

    fn mouse_drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(grab) = self.bar.drag {
            // Where the release finds the pointer is where the bar's look goes back to.
            self.bar_hovered = self.on_bar(event.position, cx);
            if let Some(thumb) = self.bar_thumb(cx) {
                let at = f32::from(event.position.y - self.last_bounds.origin.y);
                self.bar_scroll_to(thumb.drag(at, grab), cx);
            }
            return;
        }
        if let Some(grab) = self.hbar.drag {
            self.hbar_hovered = self.on_hbar(event.position, cx);
            if let Some(thumb) = self.hbar_thumb(cx) {
                let at =
                    f32::from(event.position.x - self.last_bounds.origin.x - self.text_area().0);
                self.scroll_x = px(thumb.drag(at, grab)).max(px(0.));
                cx.notify();
            }
            return;
        }
        if !self.dragging {
            return;
        }
        if let Hit::Text(offset) = self.hit(event.position, window, cx) {
            self.go(cx, |c, b| {
                let anchor = c.selection.anchor;
                c.select(b, anchor, offset);
            });
            cx.notify();
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, cx: &mut Context<Self>) {
        self.bar.drag = None;
        self.hbar.drag = None;
        self.dragging = false;
        // Vim mode: a drag's selection is visual mode, a click normal mode.
        self.vim_observe(cx);
        cx.notify();
    }

    /// Hovering the gutter shows the fold chevrons (batch 5).
    fn mouse_hover(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        // No button is down: a bar drag whose release was lost is over.
        let on_bar = self.on_bar(position, cx);
        if on_bar != self.bar_hovered || self.bar.drag.is_some() {
            self.bar_hovered = on_bar;
            self.bar.drag = None;
            cx.notify();
        }
        let on_hbar = self.on_hbar(position, cx);
        if on_hbar != self.hbar_hovered || self.hbar.drag.is_some() {
            self.hbar_hovered = on_hbar;
            self.hbar.drag = None;
            cx.notify();
        }
        let bounds = self.last_bounds;
        let x_in = position.x - bounds.origin.x - self.text_offset();
        let in_gutter = bounds.contains(&position) && x_in < px(self.tm.gutter_width);
        let mut lens = None;
        let menu_row = self.breakpoint_menu_row;
        let row = if bounds.contains(&position) {
            let y = position.y - bounds.origin.y + self.scroll_y;
            let d = self.map.row_at(y);
            match self.map.lens_at(d) {
                // A code vision row is no line's: no breakpoint hint on it.
                Some(row) => {
                    lens = self.lens_hit(row, position).map(|ix| (row, ix));
                    None
                }
                None => Some(self.map.at(d).0),
            }
        } else {
            None
        };
        if lens != self.lens_hovered {
            self.lens_hovered = lens;
            cx.notify();
        }
        let status = match row {
            Some(r) if self.in_status_cell(x_in) => self.tui_hunk_at(r, cx),
            Some(r) if position.x - bounds.origin.x < px(self.tm.line_status_hit) => {
                self.hunk_at(r, cx)
            }
            _ => None,
        };
        let blame_hovered = self.tm.cell.is_some()
            && self.blame.is_some()
            && bounds.contains(&position)
            && x_in < px(0.)
            && x_in >= -px(self.tm.blame_width);
        if in_gutter != self.gutter_hovered
            || row != self.hovered_row
            || status != self.status_hovered
            || blame_hovered != self.blame_hovered
        {
            self.gutter_hovered = in_gutter;
            self.hovered_row = row;
            self.status_hovered = status;
            self.blame_hovered = blame_hovered;
            cx.notify();
        }
        // M8: the right-clicked breakpoint's tooltip comes back once the
        // pointer has left its spot.
        if menu_row.is_some() && (row != menu_row || !self.on_breakpoint_spot(x_in, cx)) {
            self.breakpoint_menu_row = None;
            cx.notify();
        }
        self.hover_problem(position, cx);
        self.smart_track_pointer(position, cx);
    }

    /// The code vision entry above buffer row `row` under a window point,
    /// from the boxes the last frame laid out.
    fn lens_hit(&self, row: usize, position: Point<Pixels>) -> Option<usize> {
        let x =
            position.x - self.last_bounds.origin.x - self.text_offset() - px(self.tm.gutter_width)
                + self.scroll_x;
        self.lens_boxes
            .iter()
            .find(|(r, _, span)| *r == row && span.contains(&x))
            .map(|(_, ix, _)| *ix)
    }

    /// The hunk whose rows hold `row` (a deletion sits on its row).
    fn hunk_at(&self, row: usize, cx: &App) -> Option<usize> {
        self.document
            .read(cx)
            .hunks
            .iter()
            .position(|h| hunk_covers(h, row))
    }

    /// The line-status popup: ↓ and ↑ step through the hunks, Revert puts
    /// HEAD's lines back, Diff opens the Changed Files tab (M4, later), ×
    /// closes (ninth pass: a 198 × 35.33 popup-coloured pill 39.33 above the
    /// hunk, 6 inside the island).
    fn render_status_popup(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let ix = self.status_popup?;
        let (row, count) = {
            let doc = self.document.read(cx);
            (doc.hunks.get(ix)?.row, doc.hunks.len())
        };
        let theme = cx.global::<Theme>().clone();
        let tm = self.tm;
        let d = self.map.display_row(row, 0);
        let top = self.map.top(d) - self.scroll_y - px(tm.line_status_popup_above);
        let m = *cx.global::<Metrics>();
        let button = |id: &'static str, label: &'static str, enabled: bool| {
            div()
                .id(id)
                .h_full()
                .px(px(m.popup_row_pad_x))
                .flex()
                .items_center()
                .rounded(px(m.popup_row_radius))
                .text_color(if enabled {
                    theme.popup_text
                } else {
                    theme.text_secondary
                })
                .when(enabled, |d| {
                    d.cursor_pointer().hover(|s| s.bg(theme.list_bg_hovered))
                })
                .child(label)
        };
        let separator = || {
            div()
                .w(px(1.))
                .h(px(m.find_bar_separator_height))
                .mx(px(m.find_bar_separator_gap_left))
                .bg(theme.separator)
        };
        Some(
            deferred(
                div()
                    .id("line-status-popup")
                    .occlude()
                    .absolute()
                    .top(top)
                    .left(px(tm.line_status_popup_left))
                    .w(px(tm.line_status_popup_width))
                    .h(px(tm.line_status_popup_height))
                    .px(px(m.popup_pad))
                    .flex()
                    .items_center()
                    .rounded(px(m.popup_radius))
                    .border_1()
                    .border_color(theme.popup_border)
                    .bg(theme.popup_bg)
                    .font_family(theme.ui_font.clone())
                    .text_size(px(m.ui_font_size))
                    .shadow(vec![BoxShadow {
                        color: theme.shadow_medium,
                        offset: point(px(0.), px(m.popup_shadow_offset_y)),
                        blur_radius: px(m.popup_shadow_blur),
                        spread_radius: px(0.),
                    }])
                    .child(
                        button("status-next", "↓", ix + 1 < count).on_click(
                            cx.listener(move |this, _, _, cx| this.step_status_popup(1, cx)),
                        ),
                    )
                    .child(button("status-prev", "↑", ix > 0).on_click(
                        cx.listener(move |this, _, _, cx| this.step_status_popup(-1, cx)),
                    ))
                    .child(separator())
                    .child(
                        button("status-revert", "Revert", true).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.document.update(cx, |d, cx| d.revert_hunk(ix, cx));
                                this.status_popup = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        button("status-diff", "Diff", true)
                            .tooltip(crate::tooltip::Tooltip::text("Show Diff"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.status_popup = None;
                                cx.emit(EditorEvent::ShowDiff);
                                cx.notify();
                            })),
                    )
                    .child(separator())
                    .child(button("status-close", "×", true).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.status_popup = None;
                            cx.notify();
                        },
                    ))),
            )
            .into_any_element(),
        )
    }

    fn step_status_popup(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(ix) = self.status_popup else {
            return;
        };
        let next = ix as isize + by;
        let (row, count) = {
            let doc = self.document.read(cx);
            let Some(h) = doc.hunks.get(next.max(0) as usize) else {
                return;
            };
            (h.row, doc.hunks.len())
        };
        if next < 0 || next as usize >= count {
            return;
        }
        self.status_popup = Some(next as usize);
        let offset = self.document.read(cx).buffer.line_to_char(row);
        self.reveal(offset, cx);
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let mut delta = crate::wheel::pixels(event, self.line_height(), cx);
        if self.embed.is_some() {
            // The host scrolls a hosted view up and down.
            delta.y = px(0.);
        }
        if let Some(cell) = self.tm.cell {
            // The tui grid: a trackpad's deltas gather until they make a
            // whole row (or column), and the view moves by those.
            let (rows, rest_y) = whole_steps(self.scroll_rest.y, delta.y, cell.h);
            let (cols, rest_x) = whole_steps(self.scroll_rest.x, delta.x, cell.w);
            self.scroll_rest = Point {
                x: rest_x,
                y: rest_y,
            };
            let max = self.max_scroll_y(cx);
            let max_rows = (max / px(cell.h)).ceil();
            let row = (self.scroll_y / px(cell.h)).round();
            self.scroll_y = px(cell.h) * (row - rows).clamp(0., max_rows.max(0.));
            if self.options.soft_wrap {
                self.scroll_x = px(0.);
            } else {
                let col = (self.scroll_x / px(cell.w)).round();
                self.scroll_x = px(cell.w) * (col - cols).max(0.);
            }
            cx.notify();
            return;
        }
        // A notch glides there, a touchpad's delta is there at once.
        let max = self.max_scroll_y(cx);
        self.wheel_scroll(event, delta, max, cx);
        cx.notify();
    }

    // ---- utf16 bridging for the platform's text input --------------------

    fn char_to_utf16(&self, offset: usize, cx: &App) -> usize {
        let rope = self.document.read(cx).buffer.rope();
        rope.char_to_utf16_cu(offset.min(rope.len_chars()))
    }

    fn utf16_to_char(&self, utf16: usize, cx: &App) -> usize {
        let rope = self.document.read(cx).buffer.rope();
        rope.utf16_cu_to_char(utf16.min(rope.len_utf16_cu()))
    }

    fn selection(&mut self, cx: &App) -> Selection {
        self.with_buffer(cx, |c, _| c.selection)
    }
}

// ---- the tui skin: the frame's edges and the editor's boxes -------------------

/// A problem's mark in the tui skin's rows: a glyph and its colour.
fn severity_glyph(severity: Severity, theme: &Theme) -> (&'static str, Hsla) {
    match severity {
        Severity::Error => ("✗", theme.problem_error_underline),
        Severity::Warning => ("▲", theme.problem_warning_underline),
        Severity::Weak => ("△", theme.problem_weak_underline),
        Severity::Info => ("●", theme.problem_info_underline),
    }
}

impl EditorView {
    /// What the tui skin sets into the editor island's frame: the problems
    /// badge at the top edge's right end (` ✓ `, or ` ✗ 3  ▲ 1 `; a click
    /// toggles the problems widget, as Fleet's badge does) and the scroll
    /// bar on the right edge (the frame line is its rail; the marks are
    /// ticks on it; a click or a drag scrolls).
    pub fn tui_edges(editor: &Entity<EditorView>, cell: Cell, cx: &App) -> skin::Edges {
        let this = editor.read(cx);
        let theme = cx.global::<Theme>();
        let mut edges = skin::Edges::default();
        if this.options.file_status {
            let (errors, warnings, count) = this.badge;
            let mut parts: Vec<(String, Hsla)> = Vec::new();
            if count == 0 {
                parts.push(("✓".into(), theme.text_positive));
            } else {
                if errors > 0 {
                    parts.push((format!("✗ {errors}"), theme.problem_error_underline));
                }
                if warnings > 0 {
                    parts.push((format!("▲ {warnings}"), theme.problem_warning_underline));
                }
                if errors + warnings == 0 {
                    parts.push((format!("△ {count}"), theme.problem_weak_underline));
                }
            }
            let mut children: Vec<gpui::AnyElement> = Vec::new();
            for (i, (text, color)) in parts.into_iter().enumerate() {
                let gap = if i == 0 { " " } else { "  " };
                children.push(div().child(gap).into_any_element());
                children.push(
                    div()
                        .text_color(color)
                        .child(SharedString::from(text))
                        .into_any_element(),
                );
            }
            children.push(div().child(" ").into_any_element());
            let open = this.problems_open;
            let e = editor.clone();
            edges.top_end.push(
                div()
                    .id("tui-problems-badge")
                    .flex()
                    .flex_shrink_0()
                    .h(px(cell.h))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .when(open, |d| d.bg(theme.list_bg_selected))
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .on_click(move |_, _, cx| e.update(cx, |e, cx| e.toggle_problems(cx)))
                    .children(children)
                    .into_any_element(),
            );
        }
        let e = editor.clone();
        let bar = gpui::canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                let m = *cx.global::<Metrics>();
                let theme = cx.global::<Theme>().clone();
                let (bar, dragging) = {
                    let ed = e.read(cx);
                    (ed.tui_bar.clone(), ed.tui_bar_drag)
                };
                let thumb = if dragging {
                    theme.scrollbar_thumb_pressed
                } else if hitbox.is_hovered(window) {
                    theme.scrollbar_thumb_hovered
                } else {
                    theme.scrollbar_thumb
                };
                skin::paint_scrollbar(
                    window,
                    bounds,
                    cell,
                    bar.offset,
                    bar.visible,
                    bar.total,
                    None,
                    thumb,
                    &m,
                );
                // The marks: a tick across the centre of the cell their row
                // scales to.
                let rows = Cell::fit(bounds.size.height, cell.h);
                if rows > 0 && bar.total > 0. {
                    let t = px(skin::stroke(window, &m));
                    for (row, color) in &bar.marks {
                        let r = ((*row as f32 / bar.total) * rows as f32)
                            .floor()
                            .min((rows - 1) as f32);
                        let y = px(skin::snap(
                            window,
                            f32::from(bounds.origin.y) + (r + 0.5) * cell.h,
                        )) - t;
                        fill_cells(
                            window,
                            bounds.origin.x + px(cell.w * 0.2),
                            bounds.origin.x + px(cell.w * 0.8),
                            y,
                            t * 2.,
                            *color,
                        );
                    }
                }
                let _ = bar.rows;
                if bar.total <= bar.visible {
                    return;
                }
                let (down, moved, up) = (e.clone(), e.clone(), e.clone());
                let hb = hitbox.clone();
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && ev.button == MouseButton::Left
                        && hb.is_hovered(window)
                    {
                        down.update(cx, |ed, cx| {
                            ed.tui_bar_drag = true;
                            ed.scroll_bar_to(ev.position.y, bounds, cx);
                        });
                    }
                });
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && ev.pressed_button == Some(MouseButton::Left)
                        && moved.read(cx).tui_bar_drag
                    {
                        moved.update(cx, |ed, cx| ed.scroll_bar_to(ev.position.y, bounds, cx));
                    }
                });
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && ev.button == MouseButton::Left
                        && up.read(cx).tui_bar_drag
                    {
                        up.update(cx, |ed, cx| {
                            ed.tui_bar_drag = false;
                            cx.notify();
                        });
                    }
                });
            },
        )
        .size_full();
        edges.right = Some(bar.into_any_element());
        edges
    }

    /// A click or drag at window `y` on the tui scroll bar (`bounds`): the
    /// thumb centres there, on a whole row.
    fn scroll_bar_to(&mut self, y: Pixels, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let bar = self.tui_bar.clone();
        if bounds.size.height <= px(0.) {
            return;
        }
        let frac = ((y - bounds.origin.y) / bounds.size.height).clamp(0., 1.);
        let top = frac * bar.total - bar.visible / 2.;
        let lh = self.line_height();
        let max_rows = (self.max_scroll_y(cx) / lh).ceil().max(0.);
        self.scroll_y = lh * top.round().clamp(0., max_rows);
        cx.notify();
    }

    /// The tui skin's problems: the counts for the frame's badge, the
    /// widget as a box under it (one row per problem, `✗ 12:5  message`, the
    /// one at the caret filled with its fixes under it) and the hovered
    /// problem's tooltip as a row of cells (a box when it has several lines).
    fn render_problems_tui(
        &mut self,
        cell: Cell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut out = Vec::new();
        let problems = self.problems(cx);
        let count = problems.len();
        let errors = problems
            .iter()
            .filter(|p| p.severity == Severity::Error)
            .count();
        let warnings = problems
            .iter()
            .filter(|p| p.severity == Severity::Warning)
            .count();
        if self.badge != (errors, warnings, count) {
            // The frame drew the old counts this frame.
            self.badge = (errors, warnings, count);
            skin::redraw(window);
        }
        if !self.options.file_status {
            return out;
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let w = px(cell.w);
        let body_cols = Cell::fit(self.last_bounds.size.width, cell.w);
        let body_rows = Cell::fit(self.last_bounds.size.height, cell.h);
        if self.problems_open && count > 0 && body_cols >= 16 && body_rows >= 4 {
            let head = self.with_buffer(cx, |c, _| c.selection.head);
            let at_caret = problems
                .iter()
                .position(|p| p.range.start <= head && head <= p.range.end.max(p.range.start + 1));
            let expanded = at_caret.or(self.problem_expanded.filter(|ix| *ix < count));
            let fixes: Vec<String> = expanded
                .and_then(|ix| self.fix_titles(ix).cloned())
                .unwrap_or_default();
            // M10: in the sliders menu's order.
            let order = problems::sorted_order(
                &problems
                    .iter()
                    .map(|p| (p.severity, p.range.start))
                    .collect::<Vec<_>>(),
                problems::problem_sort(cx),
            );
            let doc = self.document.read(cx);
            let mut widest = 0;
            let mut lines: Vec<gpui::AnyElement> = Vec::new();
            for ix in order {
                let p = &problems[ix];
                let at = doc.buffer.offset_to_point(p.range.start);
                let loc = format!("{}:{}", at.row + 1, at.column + 1);
                let message = p.message.lines().next().unwrap_or("").to_string();
                let (glyph, color) = severity_glyph(p.severity, &theme);
                widest = widest.max(2 + loc.chars().count() + 2 + message.chars().count());
                let selected = expanded == Some(ix);
                lines.push(
                    div()
                        .id(ElementId::NamedInteger("problem-row".into(), ix as u64))
                        .flex()
                        .flex_shrink_0()
                        .h(px(cell.h))
                        .px(w)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .cursor_pointer()
                        .when(selected, |d| d.bg(theme.list_bg_selected))
                        .hover(|s| s.bg(theme.list_bg_hovered))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let problems = this.problems(cx);
                            this.show_problem(ix, &problems, cx);
                        }))
                        .child(div().w(w).flex_shrink_0().text_color(color).child(glyph))
                        .child(div().w(w).flex_shrink_0())
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(theme.text_secondary)
                                .child(SharedString::from(loc)),
                        )
                        .child(div().w(w * 2.).flex_shrink_0())
                        .child(
                            div()
                                .text_color(theme.popup_text)
                                .child(SharedString::from(message)),
                        )
                        .into_any_element(),
                );
                if selected {
                    // The server's quick fixes, one row each under it.
                    let row = |text: String, color: Hsla| {
                        div()
                            .flex_shrink_0()
                            .h(px(cell.h))
                            .pl(w * 3.)
                            .pr(w)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(color)
                            .child(SharedString::from(text))
                    };
                    if fixes.is_empty() {
                        lines.push(
                            row("No fixes available".into(), theme.text_tertiary)
                                .into_any_element(),
                        );
                        widest = widest.max(2 + 18);
                    }
                    for (fix, title) in fixes.iter().enumerate() {
                        widest = widest.max(4 + title.chars().count());
                        lines.push(
                            row(format!("↪ {title}"), theme.link)
                                .id(ElementId::NamedInteger(
                                    "problem-fix".into(),
                                    (ix * 1000 + fix) as u64,
                                ))
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.list_bg_hovered))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(EditorEvent::ApplyProblemFix { problem: ix, fix });
                                }))
                                .into_any_element(),
                        );
                    }
                }
            }
            let rows = (lines.len() + 2).min(body_rows);
            let cols = (widest + 4).clamp(24, body_cols);
            let plural = |n: usize, word: &str| {
                if n == 1 {
                    format!("1 {word}")
                } else {
                    format!("{n} {word}s")
                }
            };
            let mut parts = Vec::new();
            if errors > 0 {
                parts.push(plural(errors, "error"));
            }
            if warnings > 0 {
                parts.push(plural(warnings, "warning"));
            }
            if parts.is_empty() {
                parts.push(plural(count, "problem"));
            }
            let hints: Vec<String> = [
                ("editor/go-to-next-problem", "next"),
                ("editor/go-to-previous-problem", "prev"),
            ]
            .iter()
            .filter_map(|(action, word)| {
                crate::keymap::hint_for(cx, action).map(|c| format!("{c} {word}"))
            })
            .collect();
            let body = div()
                .size_full()
                .flex()
                .flex_col()
                .children(lines)
                .into_any_element();
            // M10: Fleet's sliders as a ` ≡ ` on the frame, its "Sort by"
            // menu under it.
            let sort = div()
                .id("problems-sort")
                .flex_shrink_0()
                .cursor_pointer()
                .text_color(theme.text_secondary)
                .hover(|s| s.bg(theme.list_bg_hovered))
                .child(" ≡ ")
                .on_click(cx.listener(|_, e: &gpui::ClickEvent, _, cx| {
                    let at = e.position();
                    cx.emit(EditorEvent::ProblemsSortMenu {
                        at: point(at.x, at.y + px(Cell::current(cx).h)),
                    });
                }))
                .into_any_element();
            let mut b = skin::boxed(
                cell,
                cols,
                rows,
                vec![skin::title(parts.join(", "), theme.popup_text), sort],
                Vec::new(),
                body,
                theme.popup_bg,
                theme.border,
                &theme,
                m,
            );
            if !hints.is_empty() && rows > 2 && cols > 6 {
                b = b.child(
                    div()
                        .absolute()
                        .top(cell.rows(rows - 1))
                        .left(cell.cols(2))
                        .max_w(cell.cols(cols - 4))
                        .h(px(cell.h))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .bg(theme.popup_bg)
                        .text_color(theme.text_tertiary)
                        .child(SharedString::from(format!(" {} ", hints.join("  ")))),
                );
            }
            out.push(
                b.id("problems-card")
                    .occlude()
                    .absolute()
                    .top_0()
                    .right_0()
                    .into_any_element(),
            );
        }
        if self.problem_tooltip_shown {
            let typo = self.typo_problem(cx);
            if let Some(p) = self
                .problem_hovered
                .and_then(|ix| problems.get(ix))
                .or(typo.as_ref())
            {
                let at = self.hover_position - self.last_bounds.origin;
                let col = (at.x / w).floor().max(0.) as usize;
                let row = (at.y / px(cell.h)).floor().max(0.) as usize + 1;
                let lines: Vec<&str> = p.message.lines().take(12).collect();
                let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
                let tip = if lines.len() <= 1 {
                    // One line: a row of cells, a cell of margin each side.
                    let cols = longest + 2;
                    div()
                        .h(px(cell.h))
                        .w(cell.cols(cols))
                        .bg(theme.tooltip_bg)
                        .text_color(theme.tooltip_text)
                        .font_family(theme.mono_font.clone())
                        .text_size(px(cell.font_size))
                        .line_height(px(cell.h))
                        .whitespace_nowrap()
                        .child(SharedString::from(format!(" {} ", p.message.trim())))
                        .into_any_element()
                } else {
                    let cols = (longest + 4).min(body_cols.max(8));
                    let body = div()
                        .flex()
                        .flex_col()
                        .px(w)
                        .text_color(theme.tooltip_text)
                        .children(lines.iter().map(|l| {
                            div()
                                .h(px(cell.h))
                                .whitespace_nowrap()
                                .child(SharedString::from(l.to_string()))
                        }))
                        .into_any_element();
                    skin::boxed(
                        cell,
                        cols,
                        lines.len() + 2,
                        Vec::new(),
                        Vec::new(),
                        body,
                        theme.tooltip_bg,
                        theme.border,
                        &theme,
                        m,
                    )
                    .into_any_element()
                };
                let cols = if lines.len() <= 1 {
                    longest + 2
                } else {
                    longest + 4
                };
                let col = col.min(body_cols.saturating_sub(cols));
                out.push(
                    div()
                        .absolute()
                        .left(cell.cols(col))
                        .top(cell.rows(row))
                        .child(tip)
                        .into_any_element(),
                );
            }
        }
        out
    }

    /// The tui skin's line-status popup: a one-row box above the hunk (under
    /// it at the top), ` ↓  ↑   Revert  Diff   × `, its buttons filling on
    /// hover.
    fn render_status_popup_tui(
        &mut self,
        cell: Cell,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let ix = self.status_popup?;
        let (row, count) = {
            let doc = self.document.read(cx);
            (doc.hunks.get(ix)?.row, doc.hunks.len())
        };
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let d = self.map.display_row(row, 0) as isize;
        let first = (self.scroll_y / px(cell.h)).round() as isize;
        let rel = d - first;
        let top = if rel >= 3 { rel - 3 } else { rel + 1 }.max(0) as usize;
        let button = |id: &'static str, label: &'static str, enabled: bool| {
            div()
                .id(id)
                .flex_shrink_0()
                .h(px(cell.h))
                .w(cell.cols(Cell::text_cols(label)))
                .whitespace_nowrap()
                .text_color(if enabled {
                    theme.popup_text
                } else {
                    theme.text_secondary
                })
                .when(enabled, |d| {
                    d.cursor_pointer().hover(|s| s.bg(theme.list_bg_hovered))
                })
                .child(label)
        };
        let gap = |n: usize| div().flex_shrink_0().w(cell.cols(n));
        let row_el = div()
            .flex()
            .child(
                button("status-next", " ↓ ", ix + 1 < count)
                    .on_click(cx.listener(move |this, _, _, cx| this.step_status_popup(1, cx))),
            )
            .child(
                button("status-prev", " ↑ ", ix > 0)
                    .on_click(cx.listener(move |this, _, _, cx| this.step_status_popup(-1, cx))),
            )
            .child(gap(1))
            .child(
                button("status-revert", " Revert ", true).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.document.update(cx, |d, cx| d.revert_hunk(ix, cx));
                        this.status_popup = None;
                        cx.notify();
                    },
                )),
            )
            .child(
                button("status-diff", " Diff ", true).on_click(cx.listener(|this, _, _, cx| {
                    this.status_popup = None;
                    cx.emit(EditorEvent::ShowDiff);
                    cx.notify();
                })),
            )
            .child(gap(1))
            .child(
                button("status-close", " × ", true).on_click(cx.listener(|this, _, _, cx| {
                    this.status_popup = None;
                    cx.notify();
                })),
            )
            .into_any_element();
        // ↓ ↑, a gap, Revert Diff, a gap, ×: 3 + 3 + 1 + 8 + 6 + 1 + 3.
        let inner = 25;
        Some(
            deferred(
                skin::boxed(
                    cell,
                    inner + 2,
                    3,
                    Vec::new(),
                    Vec::new(),
                    row_el,
                    theme.popup_bg,
                    theme.border,
                    &theme,
                    m,
                )
                .id("line-status-popup")
                .occlude()
                .absolute()
                .top(cell.rows(top))
                .left(self.text_offset()),
            )
            .into_any_element(),
        )
    }
}

/// What a point in the view lands on.
enum Hit {
    Text(usize),
    Chevron(usize),
    FoldedMark(usize),
    Sticky(usize),
    /// A git line-status bar on the island's edge (the hunk's index).
    LineStatus(usize),
    /// A run icon (its index, as in `EditorEvent::RunIcon`).
    RunIcon(usize),
    /// A code vision entry: the buffer row it is above and its index there.
    CodeVision(usize, usize),
    /// A code vision row away from its entries: nothing to do.
    Gap,
    /// M8: the breakpoint spot of a buffer row's gutter (the hint's place).
    Breakpoint(usize),
    /// M9: a gutter mark (its index in `EditorView::gutter_marks`).
    GutterMark(usize),
    /// M12: a bookmark in the fold column (its buffer row).
    Bookmark(usize),
}

/// Whether a hunk's rows hold `row`; a deletion sits on the row after it.
fn hunk_covers(hunk: &weep_git::Hunk, row: usize) -> bool {
    if hunk.rows == 0 {
        hunk.row == row
    } else {
        row >= hunk.row && row < hunk.row + hunk.rows
    }
}

/// A wheel delta gathered onto `rest`, in whole steps of `pitch`: the steps
/// it makes (signed, as the delta: positive scrolls back) and what is left.
/// A turn the other way drops what was gathered.
fn whole_steps(rest: Pixels, delta: Pixels, pitch: f32) -> (f32, Pixels) {
    let rest = if f32::from(rest) * f32::from(delta) < 0. {
        px(0.)
    } else {
        rest
    };
    let total = f32::from(rest + delta);
    let steps = (total / pitch.max(1.)).trunc();
    (steps, px(total - steps * pitch.max(1.)))
}

/// The tui skin: whether a deletion's mark sits on `row` (on its bottom
/// edge; on row 0's top for a deletion before the first row).
fn tui_deletion_on(hunk: &weep_git::Hunk, row: usize) -> bool {
    hunk.rows == 0 && (hunk.row == row + 1 || (hunk.row == 0 && row == 0))
}

/// Whether `row` heads a foldable block, asked of the document.
trait FoldQuery {
    fn update_folds(&self, cx: &App, row: usize) -> bool;
}

impl FoldQuery for Entity<Document> {
    fn update_folds(&self, cx: &App, row: usize) -> bool {
        // `folds()` needs `&mut Document`; without a mutable context the
        // cached folds are read when fresh, else nothing is foldable here.
        let doc = self.read(cx);
        doc.cached_folds().iter().any(|f| f.start_row == row)
    }
}

/// The byte offset of char column `col` in `line`.
fn byte_of_col(line: &str, col: usize) -> usize {
    line.char_indices()
        .nth(col)
        .map(|(b, _)| b)
        .unwrap_or(line.len())
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let start = self.utf16_to_char(range.start, cx);
        let end = self.utf16_to_char(range.end, cx);
        *adjusted_range = Some(self.char_to_utf16(start, cx)..self.char_to_utf16(end, cx));
        Some(self.document.read(cx).buffer.slice(start..end))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let selection = self.selection(cx);
        let range = selection.range();
        Some(UTF16Selection {
            range: self.char_to_utf16(range.start, cx)..self.char_to_utf16(range.end, cx),
            reversed: selection.head < selection.anchor,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked
            .clone()
            .map(|r| self.char_to_utf16(r.start, cx)..self.char_to_utf16(r.end, cx))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked = None;
    }

    /// Typed text. One character goes through `type_char` (auto-pairs and the
    /// indenter); anything longer (a paste through the IME, a dead-key
    /// composition) is inserted as it is.
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(range) = range.or_else(|| {
            self.marked
                .clone()
                .map(|r| self.char_to_utf16(r.start, cx)..self.char_to_utf16(r.end, cx))
        }) {
            let start = self.utf16_to_char(range.start, cx);
            let end = self.utf16_to_char(range.end, cx);
            self.go(cx, |c, b| {
                if (start..end) != c.selection.range() {
                    c.select(b, start, end);
                }
            });
        }
        // Vim mode: typing goes through the engine (`editor/vim.rs`).
        if self.vim_typed(text, cx) {
            return;
        }
        self.marked = None;
        let pairs = self.language(cx).is_some_and(Language::auto_pairs);
        let indenter = self.options.indenter;
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => {
                self.edit(cx, |cur, b| cur.type_char(b, c, pairs, indenter));
                // WEEP's autocorrect (`editor/spell.rs`).
                self.autocorrect_typed(c, cx);
            }
            _ => self.edit(cx, |c, b| c.insert(b, text)),
        }
        self.after_edit(cx);
        self.smart_typed(text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = match range.or_else(|| {
            self.marked
                .clone()
                .map(|r| self.char_to_utf16(r.start, cx)..self.char_to_utf16(r.end, cx))
        }) {
            Some(range) => {
                let start = self.utf16_to_char(range.start, cx);
                let end = self.utf16_to_char(range.end, cx);
                self.go(cx, |c, b| c.select(b, start, end));
                start
            }
            None => self.selection(cx).range().start,
        };
        self.edit(cx, |c, b| c.insert(b, new_text));
        let len = new_text.chars().count();
        self.marked = Some(start..start + len);
        if let Some(sel) = new_selected_range {
            let a = start + new_text[..new_text.len().min(sel.start)].chars().count();
            let e = start + new_text[..new_text.len().min(sel.end)].chars().count();
            self.go(cx, |c, b| c.select(b, a, e));
        }
        self.after_edit(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let offset = self.utf16_to_char(range_utf16.start, cx);
        self.sync_map(cx);
        let doc = self.document.read(cx);
        let at = doc.buffer.offset_to_point(offset);
        let theme = cx.global::<Theme>();
        let (line, column) = self.map.display_line_at(&doc.buffer, at);
        let shaped =
            shape_display_line(&line, &[], theme, self.tm.font_size, &self.options, window);
        let x = shaped.x_for_index(line.display_byte_for_char(column));
        let lh = self.line_height();
        let d = self.map.display_row(at.row, at.column);
        Some(Bounds::new(
            point(
                element_bounds.origin.x + self.text_offset() + px(self.tm.gutter_width) + x
                    - self.scroll_x,
                element_bounds.origin.y + self.map.top(d) - self.scroll_y,
            ),
            size(px(self.tm.caret_width), lh),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        match self.hit(point, window, cx) {
            Hit::Text(offset) => Some(self.char_to_utf16(offset, cx)),
            _ => None,
        }
    }
}

// ---- M8: breakpoints and the execution point -------------------------------------

/// The breakpoint spot of the gutter, from the island's left: the hint's
/// circle widened to an icon box around its centre (estimate: Fleet's hit
/// area unmeasured; the tui skin's is the first cell). The left edge and
/// the width.
fn breakpoint_spot(tm: &TextMetrics) -> (Pixels, Pixels) {
    let width = tm.icon_size.max(tm.breakpoint_hint_size);
    let centre = tm.breakpoint_hint_x + tm.breakpoint_hint_size / 2.;
    (px(centre - width / 2.), px(width))
}

/// The breakpoints in view (row, form) and the execution point (row, top frame).
type DebugMarks = (Vec<(usize, Look)>, Option<(usize, bool)>);

/// The same file, also when one path came through a symlink (the adapter
/// reports the source paths it was built with); only paths with the same
/// file name reach the disk.
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b
        || a.file_name() == b.file_name()
            && matches!(
                (std::fs::canonicalize(a), std::fs::canonicalize(b)),
                (Ok(x), Ok(y)) if x == y
            )
}

impl EditorView {
    /// Observes the active debug session, whose execution point the gutter
    /// paints; called again whenever the sessions change.
    fn watch_debugger(&mut self, cx: &mut Context<Self>) {
        let active = Debugger::global(cx).read(cx).active();
        self.debug_watch = active.map(|s| cx.observe(&s, |_, _, cx| cx.notify()));
    }

    /// The rows of the file's breakpoints, in order.
    fn breakpoint_rows(&self, cx: &App) -> Vec<usize> {
        let Some(path) = self.document.read(cx).path.as_deref() else {
            return Vec::new();
        };
        BreakpointStore::global(cx)
            .read(cx)
            .in_file(path)
            .iter()
            .map(|b| b.line)
            .collect()
    }

    /// The gutter's debug marks for a frame: each breakpoint's row and form
    /// (none while `editor.showBreakpoints` is off), and the execution
    /// point's row in this file with whether it is the top frame.
    fn debug_marks(&self, show: bool, cx: &App) -> DebugMarks {
        let Some(path) = self.document.read(cx).path.as_deref() else {
            return (Vec::new(), None);
        };
        let breakpoints = if show {
            BreakpointStore::global(cx)
                .read(cx)
                .in_file(path)
                .iter()
                .map(|b| (b.line, b.look()))
                .collect()
        } else {
            Vec::new()
        };
        let execution = Debugger::global(cx)
            .read(cx)
            .execution_point(cx)
            .filter(|p| same_file(&p.path, path))
            .map(|p| (p.line, p.top));
        (breakpoints, execution)
    }

    /// Whether `x_in` (from the island's left) is on the breakpoint spot
    /// of a view that takes breakpoints: a file's, not a preview's.
    fn on_breakpoint_spot(&self, x_in: Pixels, cx: &App) -> bool {
        let (left, width) = breakpoint_spot(&self.tm);
        self.options.show_breakpoints
            && !self.read_only
            && self.document.read(cx).path.is_some()
            && x_in >= left
            && x_in < left + width
    }

    /// The rows holding a caret, each once.
    fn caret_rows(&mut self, cx: &App) -> Vec<usize> {
        let mut rows: Vec<usize> = self.with_buffer(cx, |c, b| {
            c.selections()
                .iter()
                .map(|s| b.offset_to_point(s.head).row)
                .collect()
        });
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    /// Runs `f` on the store for the file's path and each of `rows`.
    fn on_breakpoints(
        &mut self,
        rows: &[usize],
        cx: &mut Context<Self>,
        f: impl Fn(&mut BreakpointStore, &std::path::Path, usize, &mut Context<BreakpointStore>),
    ) {
        if self.read_only {
            return;
        }
        let Some(path) = self.document.read(cx).path.clone() else {
            return;
        };
        BreakpointStore::global(cx).update(cx, |store, cx| {
            for &row in rows {
                f(store, &path, row, cx);
            }
        });
    }

    /// Adds a breakpoint on each row without one, removes each one there.
    fn toggle_breakpoints(&mut self, rows: &[usize], cx: &mut Context<Self>) {
        self.on_breakpoints(rows, cx, |s, p, row, cx| s.toggle(p, row, cx));
    }

    /// `debug/toggle-breakpoint`: on every caret's line.
    fn debug_toggle_breakpoint(
        &mut self,
        _: &DebugToggleBreakpoint,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.caret_rows(cx);
        self.toggle_breakpoints(&rows, cx);
    }

    /// `debug/toggle-enabled-breakpoint`: disables or enables the caret
    /// lines' breakpoints.
    fn debug_toggle_enabled_breakpoint(
        &mut self,
        _: &DebugToggleEnabledBreakpoint,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.caret_rows(cx);
        self.on_breakpoints(&rows, cx, |s, p, row, cx| s.toggle_enabled(p, row, cx));
    }

    /// `debug/remove-breakpoint`: removes the caret lines' breakpoints.
    fn debug_remove_breakpoint(
        &mut self,
        _: &DebugRemoveBreakpoint,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.caret_rows(cx);
        self.on_breakpoints(&rows, cx, |s, p, row, cx| s.remove(p, row, cx));
    }

    /// A hover box over each breakpoint in view, carrying its tooltip
    /// ("Line breakpoint", its condition under it).
    fn render_breakpoint_tips(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        if !self.options.show_breakpoints {
            return Vec::new();
        }
        let Some(path) = self.document.read(cx).path.clone() else {
            return Vec::new();
        };
        let list = BreakpointStore::global(cx).read(cx).in_file(&path).to_vec();
        let (left, width) = breakpoint_spot(&self.tm);
        let lh = self.line_height();
        let height = self.last_bounds.size.height;
        let sticky = lh * self.sticky_rows.len() as f32;
        let x = self.text_offset() + left;
        let menu_row = self.breakpoint_menu_row;
        list.into_iter()
            .filter(|b| Some(b.line) != menu_row)
            .filter(|b| {
                self.map
                    .rows
                    .get(b.line)
                    .is_some_and(|r| !r.segments.is_empty())
            })
            .filter_map(|b| {
                let y = self.map.top(self.map.display_row(b.line, 0)) - self.scroll_y;
                if y < sticky || y + lh > height {
                    return None;
                }
                let (title, detail) = b.tooltip();
                let tip = div()
                    .id(("breakpoint-tip", b.line))
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(width)
                    .h(lh);
                Some(
                    match detail {
                        Some(detail) => tip.tooltip(Tooltip::with_detail(title, detail)),
                        None => tip.tooltip(Tooltip::text(title)),
                    }
                    .into_any_element(),
                )
            })
            .collect()
    }
}

/// A breakpoint in the Fleet gutter, a `d` circle at `centre`: filled when
/// enabled, grey when the session could not bind it, a ring when disabled
/// (its stroke 15 % of the circle, 1.5 px at 10: estimate).
fn paint_breakpoint(
    window: &mut Window,
    centre: Point<Pixels>,
    d: Pixels,
    look: Look,
    theme: &Theme,
) {
    let bounds = Bounds::new(centre - point(d / 2., d / 2.), size(d, d));
    let quad = match look {
        Look::Enabled => fill(bounds, theme.breakpoint),
        Look::Unverified => fill(bounds, theme.breakpoint_unverified),
        Look::Disabled => fill(bounds, gpui::transparent_black())
            .border_widths(d * 0.15)
            .border_color(theme.breakpoint),
    };
    window.paint_quad(quad.corner_radii(Corners::all(d / 2.)));
}

/// A line's wash on the Fleet skin (the current line, the execution
/// point): from `current_line_left` in from the island's edge `left` to
/// `right`, its left corners rounded (batch 13).
/// How long the caret glides (`editor.caretSmoothAnimation`): Fleet's Outline
/// caret was 97.6 % of its way 44 ms after its first moved frame and home
/// 44 ms later (M10 editor forms, frames 44 ms apart); an estimate.
const CARET_GLIDE_MS: f32 = 60.;

/// A caret's glide: where it left from, where it goes, since when.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    from: (f32, f32),
    to: (f32, f32),
    start: std::time::Instant,
}

/// Fleet's ease out: fast at first, settling at the end.
fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    1. - (1. - t).powi(3)
}

/// Where the caret shows at `now` on its way to `target`, and the glide to
/// keep: a new target starts a glide from where the caret shows; the first
/// target (no glide yet) and an arrival show it in place.
fn glide_step(
    glide: Option<Glide>,
    target: (f32, f32),
    now: std::time::Instant,
) -> (Option<Glide>, (f32, f32)) {
    let at = |g: &Glide| {
        let t = now.saturating_duration_since(g.start).as_secs_f32() * 1000. / CARET_GLIDE_MS;
        let k = ease_out(t);
        (
            g.from.0 + (g.to.0 - g.from.0) * k,
            g.from.1 + (g.to.1 - g.from.1) * k,
        )
    };
    match glide {
        None => (
            Some(Glide {
                from: target,
                to: target,
                start: now,
            }),
            target,
        ),
        Some(g) if g.to == target => {
            let shown = at(&g);
            (Some(g), shown)
        }
        Some(g) => {
            let from = at(&g);
            (
                Some(Glide {
                    from,
                    to: target,
                    start: now,
                }),
                from,
            )
        }
    }
}

/// The rows Page Up and Page Down move the caret: the view's rows, a part
/// row counted (Fleet: 32 in a 696 px view of 22 px rows, M10 editor forms).
fn page_rows(height: f32, line_height: f32) -> usize {
    if line_height <= 0. {
        return 1;
    }
    ((height / line_height - 0.01).ceil() as usize).max(1)
}

/// The file status badge's box under the editor's top: in the middle of the
/// first line, so the current line's wash shows as much of the box's margin
/// above it as below (WEEP's own; Fleet's box is 6 under the top, off the
/// line's middle). A line lower than the box has it at the top.
fn file_status_top(size: f32, line_height: f32) -> f32 {
    ((line_height - size) / 2.).max(0.)
}

fn line_wash(
    left: Pixels,
    right: Pixels,
    y: Pixels,
    lh: Pixels,
    tm: &TextMetrics,
) -> (Bounds<Pixels>, Corners<Pixels>) {
    let x = left + px(tm.current_line_left);
    let r = px(tm.current_line_radius);
    (
        Bounds::new(point(x, y), size((right - x).max(px(0.)), lh)),
        Corners {
            top_left: r,
            top_right: px(0.),
            bottom_right: px(0.),
            bottom_left: r,
        },
    )
}

/// The execution point line's wash: `debug.currentFrame`, at half strength
/// for a caller frame (estimate).
fn execution_wash(theme: &Theme, top: bool) -> Hsla {
    if top {
        theme.debug_current_frame
    } else {
        theme.debug_current_frame.opacity(0.5)
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.watch_smart_blur(window, cx);
        // M10: a file too big to read shows Fleet's empty state instead.
        if let Some(state) = self.render_big_file(window, cx) {
            return div().relative().size_full().child(state);
        }
        // M10: a running rename catches its keys first (`editor/rename.rs`).
        let editor = div()
            .relative()
            .size_full()
            .child(self.render_editor(window, cx));
        self.wrap_for_rename(editor, cx)
    }
}

impl EditorView {
    fn render_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tui = (Skin::current(cx) == Skin::Tui).then(|| Cell::current(cx));
        let (status_popup, problems) = match tui {
            Some(cell) => (
                self.render_status_popup_tui(cell, cx),
                self.render_problems_tui(cell, window, cx),
            ),
            None => (
                self.render_status_popup(cx),
                self.render_problems(window, cx),
            ),
        };
        let smart = match self.rename {
            Some(_) => Vec::new(),
            None => self.render_smart(window, cx),
        };
        let breakpoint_tips = self.render_breakpoint_tips(cx);
        let mark_tips = self.render_mark_tips(cx);
        let bookmark_tips = self.render_bookmark_tips(cx);
        let expansion = self.render_macro_expansion(window, cx);
        let read_only_card = self.render_read_only_hint(window, cx);
        let marker_chips = self.render_marker_chips(window, cx);
        // The badge, the widget and the hover tooltip come after the
        // element, so they paint over its washes.
        div()
            .relative()
            .children(status_popup)
            .key_context(if self.quick_fixes_open() {
                "Editor QuickFixes"
            } else {
                "Editor"
            })
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_quick_fixes_preview))
            .on_action(cx.listener(Self::go_to_next_problem))
            .on_action(cx.listener(Self::go_to_previous_problem))
            .on_action(cx.listener(Self::smart_move_up))
            .on_action(cx.listener(Self::smart_move_down))
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::smart_page_up))
            .on_action(cx.listener(Self::smart_page_down))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::select_doc_start))
            .on_action(cx.listener(Self::select_doc_end))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_backward))
            .on_action(cx.listener(Self::delete_word_forward))
            .on_action(cx.listener(Self::delete_to_line_start))
            .on_action(cx.listener(Self::delete_to_line_end))
            .on_action(cx.listener(Self::next_symbol))
            .on_action(cx.listener(Self::previous_symbol))
            .on_action(cx.listener(Self::delete_line))
            .on_action(cx.listener(Self::duplicate_line))
            .on_action(cx.listener(Self::move_line_up))
            .on_action(cx.listener(Self::move_line_down))
            .on_action(cx.listener(Self::smart_newline))
            .on_action(cx.listener(Self::newline_below))
            .on_action(cx.listener(Self::newline_above))
            .on_action(cx.listener(Self::smart_tab))
            .on_action(cx.listener(Self::snippet_outdent))
            .on_action(cx.listener(Self::next_placeholder))
            .on_action(cx.listener(Self::previous_placeholder))
            .on_action(cx.listener(Self::drop_placeholder))
            .on_action(cx.listener(Self::insert_snippet_at_prefix))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::comment_line))
            .on_action(cx.listener(Self::complete_statement))
            .on_action(cx.listener(Self::comment_block))
            .on_action(cx.listener(Self::join_lines))
            .on_action(cx.listener(Self::toggle_case))
            .on_action(cx.listener(Self::smart_cancel))
            .on_action(cx.listener(Self::add_caret_above))
            .on_action(cx.listener(Self::add_caret_below))
            .on_action(cx.listener(Self::add_carets_to_line_ends))
            .on_action(cx.listener(Self::select_next_occurrence))
            .on_action(cx.listener(Self::select_all_occurrences))
            .on_action(cx.listener(Self::unselect_occurrence))
            .on_action(cx.listener(Self::expand_selection))
            .on_action(cx.listener(Self::shrink_selection))
            .on_action(cx.listener(Self::move_to_matching_bracket))
            .on_action(cx.listener(Self::collapse_folding))
            .on_action(cx.listener(Self::expand_folding))
            .on_action(cx.listener(Self::debug_toggle_breakpoint))
            .on_action(cx.listener(Self::debug_toggle_enabled_breakpoint))
            .on_action(cx.listener(Self::debug_remove_breakpoint))
            .on_action(cx.listener(Self::toggle_bookmark))
            .size_full()
            .child(EditorElement {
                editor: cx.entity(),
            })
            .children(self.render_interline(cx))
            .children(breakpoint_tips)
            .children(mark_tips)
            .children(bookmark_tips)
            .children(problems)
            .children(smart)
            .children(expansion)
            .children(read_only_card)
            .children(marker_chips)
    }
}

// ---- line display ---------------------------------------------------------

/// A source line (or a wrapped segment of one) made ready for the shaper:
/// tabs expanded to spaces, with the maps between source chars and display
/// bytes both ways. Inlay hints are in the text too (see `inlay`); every
/// map is plain without them.
#[derive(Clone)]
struct DisplayLine {
    text: String,
    /// Display byte offset of each source char, plus one past the end
    /// (after the hints there).
    char_to_display: Vec<usize>,
    /// Source byte offset of each source char, plus one past the end.
    char_to_source: Vec<usize>,
    /// Display byte ranges of the tabs, for the whitespace glyphs.
    tabs: Vec<Range<usize>>,
    hints: Vec<inlay::HintSpan>,
    hint_color: Hsla,
}

impl DisplayLine {
    fn new(source: &str) -> Self {
        DisplayLine::with_start_column(source, 0, weep_text::TAB_WIDTH)
    }

    /// `source` starts at display column `start_column` (a wrapped segment),
    /// so its tabs expand to the right stops.
    fn with_start_column(source: &str, start_column: usize, tab_width: usize) -> Self {
        DisplayLine::with_hints(source, start_column, tab_width, &[], 0)
    }

    /// With `hints` (sorted) at their chars, `source`'s first being `first`
    /// of its row. Tabs are as wide as without them.
    fn with_hints(
        source: &str,
        start_column: usize,
        tab_width: usize,
        mut hints: &[inlay::LineHint],
        first: usize,
    ) -> Self {
        let tab_width = tab_width.max(1);
        let mut text = String::with_capacity(source.len());
        let mut char_to_display = Vec::with_capacity(source.len() + 1);
        let mut char_to_source = Vec::with_capacity(source.len() + 1);
        let mut tabs = Vec::new();
        let mut spans = Vec::new();
        let mut column = start_column;
        for (byte, c) in source.char_indices() {
            if !hints.is_empty() {
                let at = first + char_to_display.len();
                inlay::put_hints(&mut text, &mut spans, &mut hints, at, first);
            }
            char_to_display.push(text.len());
            char_to_source.push(byte);
            if c == '\t' {
                let width = tab_width - column % tab_width;
                let start = text.len();
                text.extend(std::iter::repeat_n(' ', width));
                tabs.push(start..text.len());
                column += width;
            } else {
                text.push(c);
                column += 1;
            }
        }
        let end = first + char_to_display.len();
        inlay::put_hints(&mut text, &mut spans, &mut hints, end, first);
        char_to_display.push(text.len());
        char_to_source.push(source.len());
        DisplayLine {
            text,
            char_to_display,
            char_to_source,
            tabs,
            hints: spans,
            hint_color: Hsla::default(),
        }
    }

    /// Where the caret before a char is (with hints there, `inlay`).
    fn display_byte_for_char(&self, column: usize) -> usize {
        let column = column.min(self.char_to_display.len() - 1);
        self.caret_by_hints(column)
            .unwrap_or(self.char_to_display[column])
    }

    /// The char at a display byte; a hint, its ends too, is the one it is at.
    fn char_for_display_byte(&self, byte: usize) -> usize {
        if let Some(column) = self.column_by_hints(byte) {
            return column;
        }
        match self.char_to_display.binary_search(&byte) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }

    fn display_byte_for_source_byte(&self, source_byte: usize) -> usize {
        match self.char_to_source.binary_search(&source_byte) {
            Ok(i) => self.char_to_display[i],
            Err(i) => self.char_to_display[i.min(self.char_to_display.len() - 1)],
        }
    }
}

fn editor_font(weight: FontWeight, italic: bool, theme: &Theme, options: &ViewOptions) -> Font {
    Font {
        family: theme.mono_font.clone(),
        features: options.font_features(),
        fallbacks: None,
        weight,
        style: if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
    }
}

/// A source line as a view outside the editor element draws it (the Changed
/// Files tab): tabs expanded, with the highlight runs for `spans` (in source
/// bytes relative to the line's start).
pub fn styled_line(
    source: &str,
    spans: &[(Range<usize>, &'static str)],
    theme: &Theme,
    cx: &App,
) -> (String, Vec<TextRun>) {
    let options = ViewOptions::from(&cx.global::<AppSettings>().settings);
    let line = DisplayLine::new(source);
    let runs = line_runs(&line, spans, theme, &options);
    (line.text, runs)
}

/// Shapes one display line. `spans` are the highlight spans that overlap
/// the line, in source bytes relative to the line's start. Its hints'
/// pixel gaps are in the glyphs' places (`inlay::pad_layout`), so every x
/// read from it has them.
fn shape_display_line(
    line: &DisplayLine,
    spans: &[(Range<usize>, &'static str)],
    theme: &Theme,
    font_size: f32,
    options: &ViewOptions,
    window: &mut Window,
) -> ShapedLine {
    let runs = line_runs(line, spans, theme, options);
    let mut shaped = window.text_system().shape_line(
        SharedString::from(line.text.clone()),
        px(font_size),
        &runs,
        None,
    );
    inlay::pad_layout(&mut shaped, line);
    shaped
}

/// The text runs of a display line: the plain editor font, with each
/// highlight span's colour, weight, style and underline.
fn line_runs(
    line: &DisplayLine,
    spans: &[(Range<usize>, &'static str)],
    theme: &Theme,
    options: &ViewOptions,
) -> Vec<TextRun> {
    let base_weight = FontWeight(options.font_weight);
    let plain = editor_font(base_weight, false, theme, options);
    let mut runs: Vec<TextRun> = Vec::new();
    let mut cursor = 0;
    let push =
        |runs: &mut Vec<TextRun>, len: usize, font: Font, color: Hsla, underline: Option<Hsla>| {
            if len == 0 {
                return;
            }
            runs.push(TextRun {
                len,
                font,
                color,
                background_color: None,
                underline: underline.map(|color| gpui::UnderlineStyle {
                    thickness: px(1.),
                    color: Some(color),
                    wavy: false,
                }),
                strikethrough: None,
            });
        };
    for (range, attribute) in spans {
        let start = line.display_byte_for_source_byte(range.start).max(cursor);
        let end = line
            .display_byte_for_source_byte(range.end)
            .min(line.text.len());
        if end <= start {
            continue;
        }
        push(
            &mut runs,
            start - cursor,
            plain.clone(),
            theme.editor_text,
            None,
        );
        let style = theme.syntax(attribute);
        let color = style.and_then(|s| s.color).unwrap_or(theme.editor_text);
        let font = match style {
            Some(s) => {
                let weight = if s.weight == FontWeight::NORMAL {
                    base_weight
                } else {
                    s.weight
                };
                editor_font(weight, s.italic, theme, options)
            }
            None => plain.clone(),
        };
        push(
            &mut runs,
            end - start,
            font,
            color,
            style.and_then(|s| s.underline),
        );
        cursor = end;
    }
    push(
        &mut runs,
        line.text.len() - cursor,
        plain.clone(),
        theme.editor_text,
        None,
    );
    if runs.is_empty() {
        runs.push(TextRun {
            len: 0,
            font: plain,
            color: theme.editor_text,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    if line.hints.is_empty() {
        return runs;
    }
    // Italic in both skins: another font, so a hint and the text beside it
    // never join in a ligature.
    inlay::style_hints(runs, &line.hints, |len| TextRun {
        len,
        font: editor_font(base_weight, true, theme, options),
        color: line.hint_color,
        background_color: None,
        underline: None,
        strikethrough: None,
    })
}

/// A glyph painted on its own (the whitespace dots and arrows, the folded mark).
fn shape_glyph(
    text: &str,
    color: Hsla,
    theme: &Theme,
    font_size: f32,
    options: &ViewOptions,
    window: &mut Window,
) -> ShapedLine {
    let text = SharedString::from(text.to_string());
    window.text_system().shape_line(
        text.clone(),
        px(font_size),
        &[TextRun {
            len: text.len(),
            font: editor_font(FontWeight(options.font_weight), false, theme, options),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    )
}

// ---- the element -------------------------------------------------------------

pub struct EditorElement {
    editor: Entity<EditorView>,
}

/// The highlight spans overlapping one row, in source bytes from its start.
type LineSpans = Vec<(Range<usize>, &'static str)>;

/// The bytes of the buffer rows display rows `displayed` show, as sorted
/// runs of whole rows (line breaks included): consecutive rows join, a
/// folded block's hidden rows split them.
fn shown_byte_runs(
    map: &DisplayMap,
    buffer: &Buffer,
    displayed: Range<usize>,
) -> Vec<Range<usize>> {
    let lines = buffer.line_count();
    let row_bytes = |row: usize| {
        let start = buffer.line_to_byte(row);
        let end = if row + 1 < lines {
            buffer.line_to_byte(row + 1)
        } else {
            buffer.rope().len_bytes()
        };
        start..end
    };
    let mut runs: Vec<Range<usize>> = Vec::new();
    let mut last_row = None;
    for d in displayed {
        let (row, _) = map.at(d);
        if row >= lines || last_row == Some(row) {
            continue;
        }
        last_row = Some(row);
        let bytes = row_bytes(row);
        match runs.last_mut() {
            Some(run) if run.end == bytes.start => run.end = bytes.end,
            Some(run) if run.end > bytes.start => {}
            _ => runs.push(bytes),
        }
    }
    runs
}

/// A highlighted stretch of a row, in display bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoxKind {
    Occurrence,
    /// Another occurrence of the symbol being renamed, as the server has it.
    RenameEntry,
    Bracket,
    SearchMatch,
    /// A problem's underline (`problem.error`, `.warning`, `.warning.weak`, `.info`).
    Problem(Severity),
    /// M9: a span related to a problem (`annotations::SpanLabel`): a thin
    /// underline in its severity's colour, dotted on the tui grid.
    Related(Severity),
    /// M10: a snippet session's tabstop, framed; `true` for the current one.
    Snippet(bool),
    /// M10: the name being renamed, framed over the rows
    /// (`rename::paint_rename`).
    Rename,
    /// The web pack: a colour written in the text
    /// (`annotations::ColourSwatch`), underlined in itself: red, green,
    /// blue and alpha.
    Colour([u8; 4]),
    /// A misspelled word (Fleet's spellchecker): `problem.info`'s 1 px
    /// line, lower than a problem's.
    Typo,
}

/// A swatch's bytes as the colour it is painted in.
fn swatch_color(rgba: [u8; 4]) -> Hsla {
    let [r, g, b, a] = rgba.map(|part| f32::from(part) / 255.);
    Hsla::from(gpui::Rgba { r, g, b, a })
}

/// The folded mark on a head row: the display byte it sits after, and the
/// tail of the block's last row shaped after it.
struct FoldedMarkLayout {
    at: usize,
    mark: ShapedLine,
    tail: ShapedLine,
}

struct LaidOutRow {
    row: usize,
    /// The display row it is painted on (an interline block's rows have none).
    display: usize,
    /// The chars of the row this display row shows.
    cols: Range<usize>,
    line: DisplayLine,
    shaped: ShapedLine,
    number: Option<ShapedLine>,
    boxes: Vec<(Range<usize>, BoxKind)>,
    /// Indent-guide columns, and whether each is the caret block's.
    guides: Vec<(f32, bool)>,
    /// A fold chevron: open, or folded.
    chevron: Option<bool>,
    /// The row carries a run icon (`run_rows`).
    run_icon: bool,
    /// M9: the row's gutter mark (none beside a run icon), the notes after
    /// its last glyph with their x from the row's text start, and its
    /// coverage stripe (`editor/annotate.rs`).
    mark: Option<crate::annotations::MarkKind>,
    /// M12: the row carries a bookmark (first segment only).
    bookmark: bool,
    end_note: Option<(Pixels, ShapedLine)>,
    coverage: Option<crate::annotations::Covered>,
    folded: Option<FoldedMarkLayout>,
    /// Display byte offsets of the spaces, for the whitespace dots.
    spaces: Vec<usize>,
    continuation: bool,
    /// The row goes on on the next display row.
    continues: bool,
    /// The blame column's bar colour for this row and, on a chunk's first
    /// row, its label.
    blame: Option<BlameLayout>,
}

struct BlameLayout {
    date: Option<ShapedLine>,
    author: Option<ShapedLine>,
    color: Hsla,
}

/// One sticky line: a block head pinned to the top.
struct StickyLayout {
    row: usize,
    shaped: ShapedLine,
    number: Option<ShapedLine>,
}

pub struct Prepaint {
    hitbox: Hitbox,
    line_wash: Option<Hsla>,
    rows: Vec<LaidOutRow>,
    scroll_y: Pixels,
    scroll_x: Pixels,
    /// Every selection, its head's point first.
    selections: Vec<(Selection, TextPoint)>,
    cursor: TextPoint,
    focused: bool,
    caret_visible: bool,
    total_rows: usize,
    tm: TextMetrics,
    options: ViewOptions,
    /// One space's advance, for guide columns past a line's end.
    space_width: Pixels,
    /// Rows that get a scrollbar mark: search matches, and the problems'.
    mark_rows: Vec<usize>,
    caret_mark_rows: Vec<usize>,
    problem_mark_rows: Vec<(usize, Severity)>,
    text_offset: Pixels,
    sticky: Vec<StickyLayout>,
    space_glyph: Option<ShapedLine>,
    tab_glyph: Option<ShapedLine>,
    hovered_row: Option<usize>,
    gutter_hovered: bool,
    /// The display map the rows were laid out by (their places).
    map: DisplayMap,
    lenses: Vec<LensLayout>,
    /// M8: the file's breakpoints (row, form) and the execution point's
    /// row with whether it is the top frame.
    breakpoints: Vec<(usize, Look)>,
    execution: Option<(usize, bool)>,
    /// M10: the inline rename's pill.
    rename_pill: Option<rename::Pill>,
}

impl Prepaint {
    /// The breakpoint on a row's first segment.
    fn breakpoint_on(&self, laid: &LaidOutRow) -> Option<Look> {
        if laid.continuation {
            return None;
        }
        self.breakpoints
            .iter()
            .find(|(r, _)| *r == laid.row)
            .map(|(_, look)| *look)
    }

    /// The execution point on a row (any segment), and whether it is the
    /// top frame.
    fn execution_on(&self, laid: &LaidOutRow) -> Option<bool> {
        self.execution
            .filter(|(r, _)| *r == laid.row)
            .map(|(_, top)| top)
    }
}

/// A code vision row in view: its display row and each lens's title with
/// its x from the text's left (the line's first non-blank column on).
struct LensLayout {
    display: usize,
    entries: Vec<(Pixels, ShapedLine)>,
}

impl IntoElement for EditorElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let theme = cx.global::<Theme>().clone();
        // M10: a file's view follows its workspace's settings (its
        // `.fleet/settings.json` over the user's).
        let path = self.editor.read(cx).path(cx);
        let language = self.editor.read(cx).language(cx);
        let mut options = ViewOptions::for_file(
            match &path {
                Some(path) => crate::settings::for_path(cx, path),
                None => &cx.global::<AppSettings>().settings,
            },
            language,
        );
        if self.editor.read(cx).bare {
            options.file_status = false;
            options.scrollbar_marks = false;
            options.inline_problems = false;
            options.gutter_marks = false;
            options.coverage = false;
        }
        let embed = self.editor.read(cx).embed.clone();
        if embed.is_some() {
            embed::embed_options(&mut options);
        }
        let mut tm = TextMetrics::zoomed(cx, self.editor.read(cx).text_zoom);
        let lines = self.editor.read(cx).document.read(cx).buffer.line_count();
        if tm.cell.is_some() {
            // The tui gutter is sized by the line count's digits.
            tm = tm.with_digits(gutter_digits(
                lines,
                options.line_numbers != LineNumbers::Off,
            ));
        }
        let space_width = match tm.cell {
            // A column of the tui grid is the cell, exactly.
            Some(cell) => px(cell.w),
            None => {
                shape_display_line(
                    &DisplayLine::new(" "),
                    &[],
                    &theme,
                    tm.font_size,
                    &options,
                    window,
                )
                .width
            }
        };
        if tm.cell.is_none() {
            // Fleet's gutter holds the line count's digits in the editor font.
            tm = tm.with_number_column(gutter_digits(lines, true), f32::from(space_width));
        }
        if let Some(embed) = &embed {
            tm = embed::embed_metrics(tm, embed);
        }
        // The blame column follows its text (M10 git pass): laid out before
        // the view reads its text offset.
        let blame_now = blame::now();
        let blame_column = self.editor.read(cx).blame.clone().map(|lines| {
            let ui = cx.global::<Metrics>();
            let setting = match tm.cell {
                Some(cell) => blame::Setting {
                    font: editor_font(FontWeight(options.font_weight), false, &theme, &options),
                    size: px(cell.font_size),
                    color: theme.text_tertiary,
                    cell_w: Some(cell.w),
                    text_x: 0.,
                    author_gap: 0.,
                    text_end: 0.,
                },
                None => blame::Setting {
                    font: Font {
                        family: theme.ui_font.clone(),
                        features: FontFeatures::default(),
                        fallbacks: None,
                        weight: FontWeight::NORMAL,
                        style: FontStyle::Normal,
                    },
                    size: px(ui.ui_font_size),
                    color: theme.text_tertiary,
                    cell_w: None,
                    text_x: tm.blame_text_x,
                    author_gap: tm.blame_author_gap,
                    text_end: tm.blame_text_end,
                },
            };
            blame::column(&lines, blame_now, &setting, window)
        });
        if let Some(column) = &blame_column {
            tm.blame_width = column.width;
            tm.blame_date_width = column.date_width;
            tm.blame_author_x = column.author_x;
        }
        let settings = cx.global::<AppSettings>().settings.clone();
        let lh = px(tm.line_height);
        let focused = self.editor.read(cx).focus_handle.is_focused(window);
        if embed.is_some() && !focused {
            // Fleet's result pane shows the caret's line only while it has
            // the focus (merge-03 against merge-08).
            options.active_line = false;
        }
        // Vim mode: the mode's caret (`editor/vim.rs`).
        if let Some((shape, blink)) = self.editor.read(cx).vim_caret(options.caret_blink, cx) {
            options.caret_shape = shape;
            options.caret_blink = blink;
        }
        let line_wash = self.editor.read(cx).line_wash;
        let (
            document,
            selections,
            cursor,
            scroll_y,
            scroll_x,
            occurrences,
            search,
            search_marks,
            folds,
            caret_visible,
            text_offset,
            hovered,
            gutter_hovered,
        ) = self.editor.update(cx, |editor, cx| {
            // A zoom or font change keeps the same first line in view.
            if editor.tm != tm {
                // A new view's map has no rows' height yet (and the gutter
                // its line count gives can differ from `new`'s). Scrolled
                // into the find bar's band, the band's offset stays as it is.
                let above = editor.scroll_y.min(px(0.));
                let first = editor.map.row_at(editor.scroll_y);
                let height = editor.map.height(first);
                let into = if height > px(0.) {
                    (editor.scroll_y - editor.map.top(first)) / height
                } else {
                    0.
                };
                editor.tm = tm;
                editor.map.lh = tm.line_height;
                editor.map.lens_h = tm.code_vision_height;
                editor.scroll_y = if above < px(0.) {
                    above
                } else {
                    editor.map.top(first) + editor.map.height(first) * into
                };
            }
            editor.space_px = space_width;
            editor.vim_frame(cx);
            if editor.options != options {
                let blink_changed = editor.options.caret_blink != options.caret_blink;
                editor.options = options.clone();
                if blink_changed {
                    editor.restart_blink(cx);
                }
            }
            editor.last_bounds = bounds;
            if editor.center_pending && bounds.size.height > px(0.) {
                editor.center_pending = false;
                editor.center_cursor_always(cx);
            }
            editor
                .document
                .update(cx, |doc, _| doc.refresh_indent(&settings));
            editor.sync_map(cx);
            let max = editor.max_scroll_y(cx);
            // A wheel notch's glide moves on by this frame's time, and asks
            // for the next while it is under way.
            if editor.wheel_advance(max, cx) {
                window.request_animation_frame();
            }
            if editor.scroll_y > max {
                editor.scroll_y = max;
            }
            let reveal_x = std::mem::take(&mut editor.reveal_x);
            if options.soft_wrap {
                editor.scroll_x = px(0.);
            } else if reveal_x && bounds.size.width > px(0.) {
                editor.reveal_caret_x(window, cx);
            }
            if let Some(cell) = tm.cell {
                // The tui grid scrolls by whole rows and columns, whatever
                // moved it (the caret, a jump, a page).
                let max_rows = (max / px(cell.h)).ceil();
                let row = (editor.scroll_y / px(cell.h)).round().min(max_rows);
                editor.scroll_y = px(cell.h) * row.max(0.);
                editor.scroll_x = px(snap_to(f32::from(editor.scroll_x), cell.w));
            }
            let (cursor, selections) = editor.with_buffer(cx, |c, b| {
                (
                    c.cursor_point(b),
                    c.selections()
                        .into_iter()
                        .map(|s| (s, b.offset_to_point(s.head)))
                        .collect::<Vec<_>>(),
                )
            });
            // Vim's visual mode: the block carets on the chars they cover.
            let selections = match editor.vim_caret_offsets(cx) {
                Some(carets) if !carets.is_empty() => {
                    let b = &editor.document.read(cx).buffer;
                    selections
                        .into_iter()
                        .enumerate()
                        .map(|(i, (s, _))| (s, b.offset_to_point(carets[i.min(carets.len() - 1)])))
                        .collect()
                }
                _ => selections,
            };
            // A rename shows the server's occurrences, not the text's.
            let occurrences = match editor.rename_entries(cx) {
                Some(entries) => (entries, BoxKind::RenameEntry),
                None => (editor.occurrences(cx), BoxKind::Occurrence),
            };
            (
                editor.document.clone(),
                selections,
                cursor,
                editor.scroll_y,
                editor.scroll_x,
                occurrences,
                editor.search.clone(),
                editor.search_mark_rows(cx),
                editor.map.clone(),
                editor.caret_visible,
                editor.text_offset(),
                editor.hovered_row,
                editor.gutter_hovered,
            )
        });
        let run_rows: Vec<(usize, usize)> = self.editor.update(cx, |e, cx| e.run_rows(cx));
        // Vim mode's search highlight (`hlsearch`, incsearch, `:s///c`).
        let vim_boxes = self.editor.update(cx, |e, cx| e.vim_boxes(cx));
        // M10: a snippet session's tabstops.
        let snippet_boxes = self.editor.update(cx, |e, cx| e.snippet_boxes(cx));
        // M10: the marker lines' chips stand where a line-end note would.
        let chip_rows: Vec<usize> = self.editor.update(cx, |e, cx| {
            e.marker_blocks(cx)
                .iter()
                .flat_map(|b| [b.start, b.end])
                .collect()
        });
        // M10: the name being renamed, framed, and the pill after its line.
        let rename_name = self
            .editor
            .update(cx, |e, cx| e.rename_boxes(cx).map(|(name, _)| name));
        let rename_pill = self.editor.read(cx).rename_pill(&tm, window, cx);
        // M9: a coverage run this document has not looked at yet: the
        // store's generation and this file's lines in it.
        let new_coverage = options
            .coverage
            .then(|| annotate::new_coverage(&document, cx))
            .flatten();
        let mut gutter_marks: Vec<(usize, crate::annotations::GutterMark)> = Vec::new();
        let (breakpoints, execution) = self
            .editor
            .read(cx)
            .debug_marks(options.show_breakpoints, cx);
        // M12: the file's bookmarked rows, sorted.
        let bookmark_rows = self.editor.read(cx).bookmark_rows(cx);
        let lens_hovered = self.editor.read(cx).lens_hovered;
        let mut lenses: Vec<LensLayout> = Vec::new();
        let mut lens_boxes: Vec<(usize, usize, Range<Pixels>)> = Vec::new();
        let mut hinted_rows: Vec<inlay::HintedRow> = Vec::new();
        let map = folds;
        let mut rows = Vec::new();
        let mut mark_rows = Vec::new();
        let mut problem_mark_rows = Vec::new();
        let mut sticky = Vec::new();
        let total_rows = map.total;
        // The blame column (`editor/blame.rs`), its words laid out above.
        let blame_lines = self.editor.read(cx).blame.clone();
        let blame_hunks = blame_lines
            .as_ref()
            .map(|_| document.read(cx).hunks.clone())
            .unwrap_or_default();
        let ui_font = Font {
            family: theme.ui_font.clone(),
            features: FontFeatures::default(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let number_font = editor_font(FontWeight(options.font_weight), false, &theme, &options);
        let shape_number = |text: String, color: Hsla, window: &mut Window| {
            let text = SharedString::from(text);
            window.text_system().shape_line(
                text.clone(),
                px(tm.font_size),
                &[TextRun {
                    len: text.len(),
                    font: number_font.clone(),
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
        };
        // Code vision titles: UI text (`editor.interline.text.*`), or the
        // grid's cells in the tui skin.
        let shape_lens = |text: &str, color: Hsla, window: &mut Window| match tm.cell {
            Some(_) => shape_glyph(text, color, &theme, tm.code_vision_font, &options, window),
            None => {
                let text = SharedString::from(text.to_string());
                window.text_system().shape_line(
                    text.clone(),
                    px(tm.code_vision_font),
                    &[TextRun {
                        len: text.len(),
                        font: ui_font.clone(),
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                )
            }
        };
        let space_glyph = options.whitespace.then(|| {
            shape_glyph(
                "·",
                theme.whitespace_indicator,
                &theme,
                tm.font_size,
                &options,
                window,
            )
        });
        let tab_glyph = options.whitespace.then(|| {
            shape_glyph(
                "→",
                theme.whitespace_indicator,
                &theme,
                tm.font_size,
                &options,
                window,
            )
        });
        document.update(cx, |doc, cx| {
            // A parse of a changed (or new) text starts off the main thread.
            doc.schedule_parse(cx);
            let line_count = doc.buffer.line_count();
            let first_display = map.row_at(scroll_y);
            let last_display = (map.row_at(scroll_y + bounds.size.height) + 1).min(total_rows);
            let (first_row, _) = map.at(first_display);
            let doc_folds: Vec<Fold> = doc.folds().to_vec();
            // Spans are sorted by start; walk them once for the visible window.
            let first_byte = doc.buffer.line_to_byte(first_row.min(line_count - 1));
            // Only the rows in view are highlighted: their runs of bytes,
            // a folded block's hidden rows left out.
            let shown_bytes = shown_byte_runs(&map, &doc.buffer, first_display..last_display);
            let spans = doc.spans_in(&shown_bytes).to_vec();
            let mut span_ix = spans.partition_point(|s| s.range.end <= first_byte);
            // The boxes: occurrences, the bracket pair and the find matches, as
            // char ranges in the whole buffer.
            let caret = doc.buffer.point_to_offset(cursor);
            // The chars of the rows in view, for the boxes worth placing.
            let shown_chars = match (shown_bytes.first(), shown_bytes.last()) {
                (Some(first), Some(last)) => {
                    doc.buffer.byte_to_char(first.start)..doc.buffer.byte_to_char(last.end)
                }
                _ => 0..0,
            };
            let (occurrences, occurrence_kind) = &occurrences;
            let mut boxes: Vec<(Range<usize>, BoxKind)> = occurrences
                .iter()
                .filter(|r| r.end >= shown_chars.start && r.start <= shown_chars.end)
                .map(|r| (r.clone(), *occurrence_kind))
                .collect();
            boxes.extend(
                snippet_boxes
                    .iter()
                    .map(|(r, current)| (r.clone(), BoxKind::Snippet(*current))),
            );
            boxes.extend(rename_name.clone().map(|r| (r, BoxKind::Rename)));
            if selections.len() == 1 && selections[0].0.is_empty() {
                let byte = doc.buffer.char_to_byte(caret);
                let pair = doc
                    .edited_tree()
                    .and_then(|t| t.matching_bracket(byte))
                    .map(|(o, c)| (doc.buffer.byte_to_char(o), doc.buffer.byte_to_char(c)))
                    .or_else(|| analysis::matching_bracket(&doc.buffer, caret));
                if let Some((open, close)) = pair {
                    boxes.push((open..open + 1, BoxKind::Bracket));
                    boxes.push((close..close + 1, BoxKind::Bracket));
                }
            }
            // Only the matches in view are boxed; the marks are kept.
            let in_view = |ranges: &[Range<usize>]| {
                let first = ranges.partition_point(|r| r.end < shown_chars.start);
                let last = ranges.partition_point(|r| r.start <= shown_chars.end);
                first..last.max(first)
            };
            if let Some(search) = &search {
                for m in &search.matches[in_view(&search.matches)] {
                    boxes.push((m.clone(), BoxKind::SearchMatch));
                }
            }
            boxes.extend(vim_boxes.iter().map(|m| (m.clone(), BoxKind::SearchMatch)));
            mark_rows.extend(search_marks.iter().copied());
            // The web pack: the colours a server found in the text, each
            // underlined in itself (before the problems, whose underline
            // lies over a colour's on the same text).
            for swatch in doc.colour_swatches() {
                if swatch.range.start <= shown_chars.end && shown_chars.start <= swatch.range.end {
                    boxes.push((swatch.range, BoxKind::Colour(swatch.rgba)));
                }
            }
            // The problems (M6, M7): a 2 px underline under each, one cell
            // wide when the parser's missing token has no width, and a mark
            // on the scrollbar; the server's diagnostics once it published,
            // else the parser's errors while `editor.markupWithoutSmartMode`.
            let problems = doc.problems(options.markup).to_vec();
            // M9 (`editor/annotate.rs`): the notes after each row's end, the
            // related spans' underlines, the gutter marks, the coverage.
            let len_chars = doc.buffer.len_chars();
            let notes = if options.inline_problems {
                let row_of = |offset: usize| doc.buffer.offset_to_point(offset.min(len_chars)).row;
                let labels = doc.span_labels();
                for label in labels.iter().filter(|l| !l.range.is_empty()) {
                    boxes.push((label.range.clone(), BoxKind::Related(label.severity)));
                }
                let rows = |items: Vec<(usize, Severity, &str)>| -> Vec<(usize, Severity, String)> {
                    items
                        .into_iter()
                        .map(|(o, s, t)| (row_of(o), s, t.to_string()))
                        .collect()
                };
                annotate::row_notes(
                    &rows(
                        problems
                            .iter()
                            .map(|p| (p.range.start, p.severity, p.message.as_str()))
                            .collect(),
                    ),
                    &rows(
                        labels
                            .iter()
                            .map(|l| (l.range.start, l.severity, l.text.as_str()))
                            .collect(),
                    ),
                )
            } else {
                Default::default()
            };
            let mut notes = notes;
            for row in &chip_rows {
                notes.remove(row);
            }
            if options.gutter_marks {
                let placed: Vec<(usize, crate::annotations::GutterMark)> = doc
                    .gutter_marks()
                    .into_iter()
                    .map(|m| (doc.buffer.offset_to_point(m.offset.min(len_chars)).row, m))
                    .filter(|(row, _)| {
                        !(options.run_in_gutter && run_rows.iter().any(|(r, _)| r == row))
                    })
                    .collect();
                gutter_marks = annotate::row_marks(placed);
            }
            if let Some((generation, file)) = &new_coverage {
                doc.set_coverage(*generation, file.as_ref());
            }
            let coverage = if options.coverage {
                doc.coverage_rows().to_vec()
            } else {
                Vec::new()
            };
            for p in problems {
                let range = if p.range.is_empty() {
                    p.range.start..p.range.start + 1
                } else {
                    p.range.clone()
                };
                boxes.push((range, BoxKind::Problem(p.severity)));
                let pt = doc.buffer.offset_to_point(p.range.start);
                problem_mark_rows.push((map.display_row(pt.row, pt.column), p.severity));
            }
            // Fleet's spellchecker: each typo's underline and its row's mark in
            // `problem.info`. A word that ends at the caret is being typed:
            // it waits for a space or a move.
            let typing = Some(caret);
            for typo in doc.misspellings(cx).to_vec() {
                if typing == Some(typo.end) {
                    continue;
                }
                let pt = doc.buffer.offset_to_point(typo.start);
                problem_mark_rows.push((map.display_row(pt.row, pt.column), Severity::Info));
                if typo.start <= shown_chars.end && shown_chars.start <= typo.end {
                    boxes.push((typo, BoxKind::Typo));
                }
            }
            // The worst severity of a row marks it.
            problem_mark_rows.sort_unstable();
            problem_mark_rows.dedup_by_key(|(row, _)| *row);
            let current_block = analysis::current_block(&doc.buffer, cursor.row);
            let tab_width = doc.buffer.indent.width;
            let mut shaped_rows: Vec<(usize, LineSpans)> = Vec::new();
            let mut d = first_display;
            let mut row_cache: Option<(usize, String)> = None;
            while d < last_display {
                if map.is_gap(d) {
                    // An interline block's rows: its view lies over them.
                    d += 1;
                    continue;
                }
                let (row, seg) = map.at(d);
                let source = match &row_cache {
                    Some((r, s)) if *r == row => s.clone(),
                    _ => {
                        let s = doc.buffer.line(row);
                        row_cache = Some((row, s.clone()));
                        s
                    }
                };
                let line_start = doc.buffer.line_to_byte(row);
                let line_end = line_start + source.len();
                let line_spans: Vec<(Range<usize>, &'static str)> = match shaped_rows.last() {
                    Some((r, s)) if *r == row => s.clone(),
                    _ => {
                        let mut line_spans = Vec::new();
                        let mut i = span_ix;
                        while i < spans.len() && spans[i].range.start < line_end {
                            let s = &spans[i];
                            if s.range.end > line_start {
                                let a = s.range.start.max(line_start) - line_start;
                                let b = s.range.end.min(line_end) - line_start;
                                if b > a {
                                    line_spans.push((a..b, s.attribute));
                                }
                            }
                            if s.range.end <= line_end {
                                span_ix = i + 1;
                            }
                            i += 1;
                        }
                        shaped_rows.push((row, line_spans.clone()));
                        line_spans
                    }
                };
                let cols = map.segment_range(&doc.buffer, row, seg);
                let fold = map.fold_at_head(row).cloned();
                let char_start = doc.buffer.line_to_char(row);
                // A folded head shows its text up to the fold, then the mark.
                let seg_cols = map.shown_cols(&doc.buffer, row, seg);
                let folded = fold.as_ref();
                let seg_source = &source
                    [byte_of_col(&source, seg_cols.start)..byte_of_col(&source, seg_cols.end)];
                let seg_byte_start = byte_of_col(&source, seg_cols.start);
                let seg_spans: Vec<(Range<usize>, &'static str)> = line_spans
                    .iter()
                    .filter(|(r, _)| {
                        r.start < seg_byte_start + seg_source.len() && r.end > seg_byte_start
                    })
                    .map(|(r, a)| {
                        (
                            r.start.max(seg_byte_start) - seg_byte_start
                                ..r.end.min(seg_byte_start + seg_source.len()) - seg_byte_start,
                            *a,
                        )
                    })
                    .collect();
                let line = map.display_line(&doc.buffer, row, &source, &seg_cols);
                let shaped =
                    shape_display_line(&line, &seg_spans, &theme, tm.font_size, &options, window);
                let folded_layout = folded.map(|f| {
                    // Fleet writes three periods across the mark's three cells
                    // (fifteenth pass), not an ellipsis glyph.
                    let mark = shape_glyph(
                        if tm.cell.is_some() { "⋯" } else { "..." },
                        theme.folded_mark_text,
                        &theme,
                        tm.font_size,
                        &options,
                        window,
                    );
                    let end_source = doc.buffer.line(f.end_row);
                    let end_line_start = doc.buffer.line_to_char(f.end_row);
                    let tail_col = f
                        .inner
                        .end
                        .saturating_sub(end_line_start)
                        .min(end_source.chars().count());
                    let tail_line = map.display_tail(&doc.buffer, f.end_row, &end_source, tail_col);
                    let tail =
                        shape_display_line(&tail_line, &[], &theme, tm.font_size, &options, window);
                    FoldedMarkLayout {
                        at: line.text.len(),
                        mark,
                        tail,
                    }
                });
                let run_index = if seg == 0 && options.run_in_gutter {
                    run_rows.iter().find(|(r, _)| *r == row).map(|(_, i)| *i)
                } else {
                    None
                };
                let mark = (seg == 0)
                    .then(|| gutter_marks.iter().find(|(r, _)| *r == row))
                    .flatten()
                    .map(|(_, m)| m.kind);
                let show_number = seg == 0
                    && options.line_numbers != LineNumbers::Off
                    && ((run_index.is_none() && mark.is_none())
                        || options.run_after_numbers
                        || tm.cell.is_some());
                // The notes go after the row's last glyph (the folded
                // block's tail on a folded head), cut at the view's right edge.
                let end_note = notes
                    .get(&row)
                    .filter(|_| !map.continues(row, seg))
                    .and_then(|row_notes| {
                        let end_x = shaped.width
                            + folded_layout.as_ref().map_or(px(0.), |f| {
                                space_width * tm.folded_mark_cells + f.tail.width
                            });
                        let indent = if seg > 0 { tm.wrap_indent } else { 0. };
                        let left = text_offset + px(tm.gutter_width + indent) + end_x - scroll_x;
                        let room = bounds.size.width - px(tm.scrollbar_thumb) - left;
                        let cols = (room / space_width).floor().max(0.) as usize;
                        let pieces = annotate::clip_notes(row_notes, cols);
                        if pieces.is_empty() {
                            return None;
                        }
                        let runs: Vec<TextRun> = pieces
                            .iter()
                            .map(|(text, severity)| TextRun {
                                len: text.len(),
                                font: number_font.clone(),
                                color: annotate::note_color(*severity, &theme),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            })
                            .collect();
                        let text: String = pieces.into_iter().map(|(text, _)| text).collect();
                        let note = window.text_system().shape_line(
                            SharedString::from(text),
                            px(tm.font_size),
                            &runs,
                            None,
                        );
                        Some((end_x, note))
                    });
                let row_coverage = coverage
                    .binary_search_by_key(&row, |l| l.line)
                    .ok()
                    .map(|ix| coverage[ix].covered);
                let number = show_number.then(|| {
                    let color = if row == cursor.row {
                        theme.line_number_current
                    } else {
                        theme.line_number
                    };
                    let text = match options.line_numbers {
                        LineNumbers::Relative if row != cursor.row => {
                            row.abs_diff(cursor.row).to_string()
                        }
                        _ => (row + 1).to_string(),
                    };
                    shape_number(text, color, window)
                });
                let blame = blame_lines.as_ref().and_then(|lines| {
                    let line = lines.get(row)?;
                    let words = blame_column
                        .as_ref()
                        .and_then(|c| c.commits.get(&line.short_id))
                        .filter(|_| !line.uncommitted);
                    // An uncommitted row's bar is its line status's colour;
                    // a commit's fades with its age.
                    let color = match words {
                        Some(words) => blame::bar_color(
                            theme.git_blame_bg,
                            words.age,
                            crate::theme::metrics::BLAME_FADE_DAYS,
                            crate::theme::metrics::BLAME_FADE_FLOOR,
                        ),
                        None => blame::uncommitted_color(
                            blame_hunks
                                .iter()
                                .find(|h| h.rows > 0 && hunk_covers(h, row))
                                .map(|h| h.kind),
                            &theme,
                        ),
                    };
                    // A chunk is a run of rows from one commit; its first row
                    // carries the date and the author.
                    let head = seg == 0 && blame::chunk_head(lines, row);
                    let (date, author) = match words.filter(|_| head) {
                        Some(w) => (Some(w.date.clone()), Some(w.author.clone())),
                        None => (None, None),
                    };
                    Some(BlameLayout {
                        date,
                        author,
                        color,
                    })
                });
                let char_end = char_start + seg_cols.end;
                let seg_char_start = char_start + seg_cols.start;
                let last_seg = seg_cols.end == cols.end && fold.is_none();
                let row_boxes = boxes
                    .iter()
                    .filter(|(r, kind)| {
                        let at_end =
                            matches!(kind, BoxKind::Problem(_)) && last_seg && r.start == char_end;
                        // M10: an empty tabstop shows where it is, ends included.
                        let empty_stop = matches!(kind, BoxKind::Snippet(_) | BoxKind::Rename)
                            && r.is_empty()
                            && (seg_char_start..=char_end).contains(&r.start);
                        empty_stop || ((r.start < char_end || at_end) && r.end > seg_char_start)
                    })
                    .map(|(r, kind)| {
                        let a = r.start.clamp(seg_char_start, char_end) - seg_char_start;
                        let b = r.end.min(char_end) - seg_char_start;
                        (line.display_range(a, b), *kind)
                    })
                    .collect();
                let guides = if options.indent_guides && seg == 0 {
                    let indent = analysis::effective_indent(&doc.buffer, row);
                    (0..indent)
                        .step_by(tab_width.max(1))
                        .map(|col| {
                            let current = current_block
                                .as_ref()
                                .is_some_and(|(c, rows)| *c == col && rows.contains(&row));
                            (line.drawn_column(col, true), current)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let chevron = if options.foldings && seg == 0 {
                    if fold.is_some() {
                        Some(true)
                    } else if gutter_hovered && doc_folds.iter().any(|f| f.start_row == row) {
                        Some(false)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let spaces = if options.whitespace {
                    line.text
                        .char_indices()
                        .filter(|(b, c)| *c == ' ' && !line.tabs.iter().any(|t| t.contains(b)))
                        .filter(|(b, _)| line.hint_at(*b).is_none())
                        .map(|(b, _)| b)
                        .collect()
                } else {
                    Vec::new()
                };
                if seg == 0 && !line.hints.is_empty() {
                    hinted_rows.push(inlay::HintedRow {
                        row,
                        line: line.clone(),
                        shaped: shaped.clone(),
                    });
                }
                rows.push(LaidOutRow {
                    display: d,
                    row,
                    cols: seg_cols,
                    line,
                    shaped,
                    number,
                    boxes: row_boxes,
                    guides,
                    chevron,
                    run_icon: run_index.is_some(),
                    mark,
                    bookmark: seg == 0 && bookmark_rows.binary_search(&row).is_ok(),
                    end_note,
                    coverage: row_coverage,
                    folded: folded_layout,
                    spaces,
                    continuation: seg > 0,
                    continues: map.continues(row, seg),
                    blame,
                });
                d += 1;
            }
            // Code vision rows in view: each lens's title from the line's
            // first non-blank column, `editor.interline.text.default` and
            // `.hovered` under the pointer.
            if !map.lens_rows.is_empty() {
                let vision = doc.code_vision();
                let in_view = map
                    .lens_rows
                    .iter()
                    .copied()
                    .filter(|d| (first_display..last_display).contains(d));
                for d in in_view {
                    let Some(row) = map.lens_at(d) else { continue };
                    let Some((_, row_lenses)) = vision.iter().find(|(r, _)| *r == row) else {
                        continue;
                    };
                    let mut indent = 0;
                    for c in doc.buffer.line(row).chars() {
                        match c {
                            ' ' => indent += 1,
                            '\t' => indent += tab_width - indent % tab_width.max(1),
                            _ => break,
                        }
                    }
                    let mut column = indent as f32;
                    if !map.hints.row(row).is_empty() {
                        let source = doc.buffer.line(row);
                        let cols = map.shown_cols(&doc.buffer, row, 0);
                        let line = map.display_line(&doc.buffer, row, &source, &cols);
                        column = line.drawn_column(indent, false);
                    }
                    let mut x = space_width * column;
                    let mut entries = Vec::new();
                    for (ix, lens) in row_lenses.iter().enumerate() {
                        let color = if lens_hovered == Some((row, ix)) {
                            theme.interline_text_hovered
                        } else {
                            theme.interline_text
                        };
                        let shaped = shape_lens(&lens.title, color, window);
                        let width = shaped.width;
                        lens_boxes.push((row, ix, x..x + width));
                        entries.push((x, shaped));
                        x += width + px(tm.code_vision_gap);
                    }
                    lenses.push(LensLayout {
                        display: d,
                        entries,
                    });
                }
            }
            // Sticky lines: the heads of the blocks enclosing the first visible row.
            if options.sticky_lines && first_display > 0 {
                let heads = enclosing_heads(&doc_folds, first_row);
                let heads: Vec<usize> = heads
                    .into_iter()
                    .filter(|h| !map.is_hidden(*h))
                    .take(options.sticky_max)
                    .collect();
                for head in heads {
                    let source = doc.buffer.line(head);
                    let cols = 0..doc.buffer.line_len(head);
                    let line = map.display_line(&doc.buffer, head, &source, &cols);
                    let line_start = doc.buffer.line_to_byte(head);
                    let line_end = line_start + source.len();
                    // A head is above the rows in view: its own spans.
                    let head_spans: Vec<(Range<usize>, &'static str)> = doc
                        .spans_of(line_start..line_end)
                        .iter()
                        .filter(|s| s.range.start < line_end && s.range.end > line_start)
                        .map(|s| {
                            (
                                s.range.start.max(line_start) - line_start
                                    ..s.range.end.min(line_end) - line_start,
                                s.attribute,
                            )
                        })
                        .collect();
                    let shaped = shape_display_line(
                        &line,
                        &head_spans,
                        &theme,
                        tm.font_size,
                        &options,
                        window,
                    );
                    let number = (options.line_numbers != LineNumbers::Off)
                        .then(|| shape_number((head + 1).to_string(), theme.line_number, window));
                    sticky.push(StickyLayout {
                        row: head,
                        shaped,
                        number,
                    });
                }
            }
        });
        let caret_mark_rows: Vec<usize> = selections
            .iter()
            .map(|(_, p)| map.display_row(p.row, p.column))
            .collect();
        self.editor.update(cx, |editor, _| {
            editor.sticky_rows = sticky.iter().map(|s| s.row).collect();
            editor.lens_boxes = lens_boxes;
            editor.hinted_rows = hinted_rows;
            editor.gutter_marks = gutter_marks;
            if tm.cell.is_some() {
                // What the tui frame's right edge paints: the bar in rows and
                // the marks Fleet's scrollbar carries.
                let mut marks = Vec::new();
                if options.scrollbar_marks {
                    marks.extend(mark_rows.iter().map(|r| (*r, theme.search_result_mark)));
                    marks.extend(
                        caret_mark_rows
                            .iter()
                            .map(|r| (*r, theme.current_line_mark)),
                    );
                    marks.extend(problem_mark_rows.iter().map(|(r, severity)| {
                        let color = match severity {
                            Severity::Error => theme.problem_error_mark,
                            Severity::Warning => theme.problem_warning_mark,
                            Severity::Weak => theme.problem_weak_mark,
                            Severity::Info => theme.problem_info_underline,
                        };
                        (*r, color)
                    }));
                }
                editor.tui_bar = TuiBar {
                    offset: scroll_y / lh,
                    visible: bounds.size.height / lh,
                    total: total_rows as f32 + EDITOR_OVERSCROLL_LINES,
                    rows: total_rows,
                    marks,
                };
            }
        });
        Prepaint {
            hitbox,
            rows,
            scroll_y,
            scroll_x,
            selections,
            cursor,
            focused,
            line_wash,
            caret_visible,
            total_rows,
            tm,
            options,
            space_width,
            mark_rows,
            caret_mark_rows,
            problem_mark_rows,
            text_offset,
            sticky,
            space_glyph,
            tab_glyph,
            hovered_row: hovered,
            gutter_hovered,
            map,
            lenses,
            breakpoints,
            execution,
            rename_pill,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.global::<Theme>().clone();
        let tm = prepaint.tm;
        let options = prepaint.options.clone();
        let lh = px(tm.line_height);
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        window.set_cursor_style(CursorStyle::IBeam, &prepaint.hitbox);

        let origin_x = bounds.origin.x + prepaint.text_offset;
        let text_x = origin_x + px(tm.gutter_width) - prepaint.scroll_x;
        let number_right = origin_x + px(tm.gutter_number_right);
        let right = bounds.origin.x + bounds.size.width;
        // The current line's wash starts past the blame column's bar while
        // the column is shown (M10 git pass), at the island's edge else.
        let wash_left = |laid: &LaidOutRow| {
            if laid.blame.is_some() && tm.cell.is_none() {
                origin_x
                    + px(tm.blame_bar_x + tm.blame_bar_width + tm.blame_wash_gap
                        - tm.current_line_left)
            } else {
                bounds.origin.x
            }
        };
        let buffer_rows: Vec<(usize, usize)> = {
            let document = self.editor.read(cx).document.read(cx);
            prepaint
                .rows
                .iter()
                .map(|r| {
                    let start = document.buffer.line_to_char(r.row);
                    (start + r.cols.start, start + r.cols.end)
                })
                .collect()
        };
        let caret_rows: Vec<usize> = prepaint.selections.iter().map(|(_, p)| p.row).collect();
        // The selections as Fleet draws them: one shape over their rows, each
        // row painting its piece (`editor/selection_shape.rs`).
        let selection_pieces = if tm.cell.is_none() {
            selection_pieces(prepaint, &buffer_rows, text_x, &tm)
        } else {
            Vec::new()
        };
        // `editor.caretSmoothAnimation`: one caret glides to its new place (the
        // block caret, which Fleet moves at once, does not).
        let glide_offset = {
            let target = (options.smooth_caret
                && tm.cell.is_none()
                && options.caret_shape != CaretShape::Block
                && prepaint.selections.len() == 1)
                .then(|| {
                    let (_, p) = &prepaint.selections[0];
                    prepaint.rows.iter().find_map(|laid| {
                        let on_row = p.row == laid.row
                            && (laid.cols.contains(&p.column)
                                || (p.column == laid.cols.end
                                    && !next_segment_owns(prepaint, laid, p.column)));
                        on_row.then(|| {
                            let x = laid.shaped.x_for_index(
                                laid.line.display_byte_for_char(p.column - laid.cols.start),
                            );
                            let indent = if laid.continuation {
                                tm.wrap_indent
                            } else {
                                0.
                            };
                            (
                                f32::from(x) + indent,
                                f32::from(prepaint.map.top(laid.display)),
                            )
                        })
                    })
                })
                .flatten();
            let now = std::time::Instant::now();
            let shown = self.editor.update(cx, |e, _| match target {
                Some(target) => {
                    let glide = e.caret_glide.take();
                    let (glide, shown) = glide_step(glide, target, now);
                    e.caret_glide = glide;
                    shown
                }
                None => {
                    e.caret_glide = None;
                    (0., 0.)
                }
            });
            match target {
                Some(target) if shown != target => {
                    window.request_animation_frame();
                    point(px(shown.0 - target.0), px(shown.1 - target.1))
                }
                _ => point(px(0.), px(0.)),
            }
        };
        let device_px = px(1. / window.scale_factor());
        let sticky_count = prepaint.sticky.len();
        // M10: an unmerged file's marker blocks (`editor/markers.rs`).
        let (marker_rows, marker_block_rows) = self.editor.update(cx, |e, cx| {
            let blocks = e.marker_blocks(cx);
            (markers::washed_rows(&blocks), markers::block_rows(&blocks))
        });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(cell) = tm.cell {
                paint_tui(
                    &self.editor,
                    cell,
                    bounds,
                    prepaint,
                    &buffer_rows,
                    window,
                    cx,
                );
                return;
            }
            // What belongs to the text is clipped at the gutter's right edge,
            // so a line scrolled sideways passes under the gutter; the
            // gutter's own marks and the row washes are not.
            let text_left = origin_x + px(tm.gutter_width);
            let text_mask = ContentMask {
                bounds: Bounds::from_corners(
                    point(text_left, bounds.origin.y),
                    bounds.bottom_right(),
                ),
            };
            // `editor.guides`: the rulers, behind everything.
            if options.show_guides {
                window.with_content_mask(Some(text_mask), |window| {
                    // 1 px on whole device pixels, centred on the column's edge, in
                    // `editor.indentGuide` at half strength (M10 editor forms, `wrap`:
                    // Fleet's 1061.5-1062.5, `#262729`, the key's white at 0x21 halved).
                    let width = crate::theme::device_line(window, 1.);
                    for col in &options.guides {
                        let x = text_x + prepaint.space_width * *col as f32 - width / 2.;
                        window.paint_quad(fill(
                            Bounds::new(point(x, bounds.origin.y), size(width, bounds.size.height)),
                            theme.indent_guide.opacity(0.5),
                        ));
                    }
                });
            }
            let (hunks, status_popup, status_hovered) = {
                let e = self.editor.read(cx);
                (
                    e.document.read(cx).hunks.clone(),
                    e.status_popup,
                    e.status_hovered,
                )
            };
            for (ix, laid) in prepaint.rows.iter().enumerate() {
                let y = bounds.origin.y + prepaint.map.top(laid.display) - prepaint.scroll_y;
                let row_text_x = if laid.continuation {
                    text_x + px(tm.wrap_indent)
                } else {
                    text_x
                };
                // M10: a marker block's rows, washed `diff.conflict` past
                // the bar in `editor.gitDiff.background.conflict` that
                // stands where the line status does (merge-20).
                if marker_rows.binary_search(&laid.row).is_ok() {
                    let bar_x = bounds.origin.x + px(tm.line_status_x);
                    let bar_w = px(tm.line_status_width);
                    window.paint_quad(fill(
                        Bounds::from_corners(point(bar_x + bar_w, y), point(right, y + lh)),
                        theme.diff_conflict_bg,
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(bar_x, y), size(bar_w, lh)),
                        theme.git_conflict_bg,
                    ));
                }
                // The current line's wash, across gutter and text alike, under
                // everything else on the row (it stays under a selection).
                if (options.active_line || prepaint.line_wash.is_some())
                    && caret_rows.contains(&laid.row)
                {
                    let color = if let Some(wash) = prepaint.line_wash {
                        wash
                    // M10: Fleet washes the line of a rename as unfocused
                    // (`#28292B`, `rename-open-81.png`).
                    } else if prepaint.focused && prepaint.rename_pill.is_none() {
                        theme.current_line_focused
                    } else {
                        theme.current_line
                    };
                    let (mut wash, mut corners) =
                        line_wash(wash_left(laid), bounds.right(), y, lh, &tm);
                    // Soft-wrapped, Fleet washes the line as one box over its display
                    // rows, clear of the scrollbar and rounded at both ends (M10 pass,
                    // `wrap`: 382-1266 x 98-164 for a line of three rows).
                    if options.soft_wrap {
                        let continued = prepaint
                            .rows
                            .get(ix + 1)
                            .is_some_and(|next| next.row == laid.row && next.continuation);
                        let r = px(tm.current_line_radius);
                        wash.size.width = (wash.size.width - px(tm.scrollbar_thumb)).max(px(0.));
                        corners = Corners {
                            top_left: if laid.continuation { px(0.) } else { r },
                            top_right: if laid.continuation { px(0.) } else { r },
                            bottom_right: if continued { px(0.) } else { r },
                            bottom_left: if continued { px(0.) } else { r },
                        };
                    }
                    window.paint_quad(fill(wash, color).corner_radii(corners));
                }
                // M8: the execution point's line, over the current line's wash
                // and in its shape (batch 13: Fleet's row is `debug.currentFrame`
                // over the current line when the caret is on it).
                if let Some(top) = prepaint.execution_on(laid) {
                    let (wash, corners) = line_wash(wash_left(laid), bounds.right(), y, lh, &tm);
                    window
                        .paint_quad(fill(wash, execution_wash(&theme, top)).corner_radii(corners));
                }
                // The git line status (ninth pass): a bar on the island's edge for
                // each changed run, wider under the pointer and with its popup
                // open; the open hunk's rows wash across the text.
                for (ix, hunk) in hunks.iter().enumerate() {
                    // A marker block's rows show its own bar instead (merge-20).
                    if !hunk_covers(hunk, laid.row)
                        || marker_block_rows.binary_search(&laid.row).is_ok()
                    {
                        continue;
                    }
                    if status_popup == Some(ix) {
                        let left =
                            bounds.origin.x + px(tm.line_status_x + tm.line_status_active_width);
                        window.paint_quad(fill(
                            Bounds::new(point(left, y), size(right - left, lh)),
                            theme.git_hunk_wash,
                        ));
                    }
                    // With the blame column shown the line status is its
                    // bar's colour on uncommitted rows (M10 git pass).
                    if laid.blame.is_some() {
                        continue;
                    }
                    let width = if status_popup == Some(ix) {
                        tm.line_status_active_width
                    } else if status_hovered == Some(ix) {
                        tm.line_status_hover_width
                    } else {
                        tm.line_status_width
                    };
                    let color = match hunk.kind {
                        weep_git::HunkKind::Added => theme.git_added_bg,
                        weep_git::HunkKind::Modified => theme.git_modified_bg,
                        weep_git::HunkKind::Deleted => theme.git_deleted_bg,
                    };
                    // A deletion has no rows: a short mark on the boundary (estimate).
                    let (top, height) = if hunk.rows == 0 {
                        (y - px(1.33), px(2.67))
                    } else {
                        (y, lh)
                    };
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.origin.x + px(tm.line_status_x), top),
                            size(px(width), height),
                        ),
                        color,
                    ));
                }
                // M9: the coverage stripe at the gutter's right edge.
                if let Some(covered) = laid.coverage {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(origin_x + px(tm.coverage_x), y),
                            size(px(tm.coverage_width), lh),
                        ),
                        annotate::coverage_color(covered, &theme),
                    ));
                }
                window.with_content_mask(Some(text_mask), |window| {
                    // Occurrences, the bracket pair and the find matches.
                    for (range, kind) in &laid.boxes {
                        let x0 = laid.shaped.x_for_index(range.start);
                        let x1 = laid.shaped.x_for_index(range.end);
                        // The web pack: a colour's underline, a problem's
                        // thickness and place.
                        if *kind == BoxKind::Typo {
                            let thickness = px(tm.typo_underline);
                            let top = y + lh - thickness - px(tm.typo_underline_bottom);
                            window.paint_quad(fill(
                                Bounds::new(point(row_text_x + x0, top), size(x1 - x0, thickness)),
                                theme.problem_info_underline,
                            ));
                            continue;
                        }
                        if let BoxKind::Colour(rgba) = kind {
                            let thickness = px(tm.problem_underline);
                            let top = y + lh - thickness - px(tm.problem_underline_bottom);
                            window.paint_quad(fill(
                                Bounds::new(point(row_text_x + x0, top), size(x1 - x0, thickness)),
                                swatch_color(*rgba),
                            ));
                            continue;
                        }
                        let underline = match kind {
                            BoxKind::Problem(severity) => Some((severity, false)),
                            BoxKind::Related(severity) => Some((severity, true)),
                            _ => None,
                        };
                        if let Some((severity, related)) = underline {
                            let x1 = if x1 <= x0 {
                                x0 + prepaint.space_width
                            } else {
                                x1
                            };
                            let (color, thickness) = match severity {
                                Severity::Error => {
                                    (theme.problem_error_underline, tm.problem_underline)
                                }
                                Severity::Warning => {
                                    (theme.problem_warning_underline, tm.problem_underline)
                                }
                                Severity::Weak => {
                                    (theme.problem_weak_underline, tm.problem_underline)
                                }
                                // `problem.info` is 1 px thick in Fleet's theme.
                                Severity::Info => {
                                    (theme.problem_info_underline, tm.problem_underline / 2.)
                                }
                            };
                            // M9: a related span's is half as thick.
                            let thickness = px(if related {
                                tm.problem_underline / 2.
                            } else {
                                thickness
                            });
                            let top = y + lh - thickness - px(tm.problem_underline_bottom);
                            window.paint_quad(fill(
                                Bounds::new(point(row_text_x + x0, top), size(x1 - x0, thickness)),
                                color,
                            ));
                            continue;
                        }
                        // M10: a tabstop's frame as Fleet draws it (the
                        // forms probe, `snippets-rust-test-expanded.png`): a
                        // 1 px line with square corners, the line's full
                        // height, from 1 px left of the first glyph to the
                        // end of the last; an empty tabstop or `$0` one cell
                        // wide. `snippet.selected` for the active one,
                        // `snippet` for the others.
                        if *kind == BoxKind::Rename {
                            continue;
                        }
                        if let BoxKind::Snippet(current) = kind {
                            let zoom = cx.global::<Metrics>().zoom;
                            let line = crate::theme::device_line(
                                window,
                                crate::theme::metrics::SNIPPET_BORDER * zoom,
                            );
                            let left = px(crate::theme::metrics::SNIPPET_LEFT_OUTSET * zoom);
                            let color = if *current {
                                theme.snippet_selected_border
                            } else {
                                theme.snippet_border
                            };
                            let (a, b) = if x1 <= x0 {
                                (x0, x0 + prepaint.space_width)
                            } else {
                                (x0 - left, x1)
                            };
                            window.paint_quad(gpui::quad(
                                Bounds::from_corners(
                                    point(row_text_x + a, y),
                                    point(row_text_x + b, y + lh),
                                ),
                                Corners::all(px(0.)),
                                gpui::transparent_black(),
                                line,
                                color,
                                gpui::BorderStyle::Solid,
                            ));
                            continue;
                        }
                        let (color, inset, radius) = match kind {
                            BoxKind::Occurrence => (
                                theme.occurrence_bg,
                                px(tm.occurrence_inset),
                                px(tm.occurrence_radius),
                            ),
                            // Fleet washes the other entries as it does the
                            // word under the caret (`#363739`, M10 pass), not
                            // in `editor.rename.entries`.
                            BoxKind::RenameEntry => (
                                theme.occurrence_bg,
                                px(tm.occurrence_inset),
                                px(tm.occurrence_radius),
                            ),
                            BoxKind::Bracket => (theme.brace_match_bg, px(0.), px(0.)),
                            BoxKind::SearchMatch => (theme.search_result_bg, px(0.), px(0.)),
                            BoxKind::Problem(_)
                            | BoxKind::Related(_)
                            | BoxKind::Snippet(_)
                            | BoxKind::Rename
                            | BoxKind::Colour(_)
                            | BoxKind::Typo => unreachable!(),
                        };
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(row_text_x + x0, y + inset),
                                    size((x1 - x0).max(px(0.)), lh - inset * 2.),
                                ),
                                color,
                            )
                            .corner_radii(Corners::all(radius)),
                        );
                    }
                    // The selections' pieces on this row: one shape per selection
                    // over its rows, ending at each row's last character; an empty
                    // row shows a short stub.
                    let color = if prepaint.focused {
                        theme.selection_focused
                    } else {
                        theme.selection
                    };
                    for piece in selection_pieces.get(ix).into_iter().flatten() {
                        paint_selection_piece(piece, y, lh, color, window);
                    }
                    // Indent guides: one device pixel at each tab stop before the
                    // indent; the caret block's guide gets its colour painted over.
                    for (col, current) in &laid.guides {
                        let x = text_x + prepaint.space_width * *col;
                        let guide = Bounds::new(point(x, y), size(device_px, lh));
                        window.paint_quad(fill(guide, theme.indent_guide));
                        if *current {
                            window.paint_quad(fill(guide, theme.indent_guide_current));
                        }
                    }
                    // A block caret sits under the glyph.
                    if prepaint.focused
                        && prepaint.caret_visible
                        && options.caret_shape == CaretShape::Block
                    {
                        for (_, p) in &prepaint.selections {
                            let on_row = p.row == laid.row
                                && (laid.cols.contains(&p.column)
                                    || (p.column == laid.cols.end
                                        && !next_segment_owns(prepaint, laid, p.column)));
                            if on_row {
                                let x = laid.shaped.x_for_index(
                                    laid.line.display_byte_for_char(p.column - laid.cols.start),
                                );
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(row_text_x + x, y),
                                        size(prepaint.space_width, lh),
                                    ),
                                    theme.editor_caret.opacity(0.5),
                                ));
                            }
                        }
                    }
                });
                // The blame column (M10 git pass): the chunk's bar past the
                // column on every row, its date (right-aligned) and author
                // on the first.
                if let Some(blame) = &laid.blame {
                    let column_x = origin_x - px(tm.blame_width);
                    window.paint_quad(fill(
                        Bounds::new(
                            point(origin_x + px(tm.blame_bar_x), y),
                            size(px(tm.blame_bar_width), lh),
                        ),
                        blame.color,
                    ));
                    if let Some(date) = &blame.date {
                        let x = column_x + px(tm.blame_date_width) - date.width;
                        let _ = date.paint(point(x, y), lh, TextAlign::Left, None, window, cx);
                    }
                    if let Some(author) = &blame.author {
                        let x = column_x + px(tm.blame_author_x);
                        let _ = author.paint(point(x, y), lh, TextAlign::Left, None, window, cx);
                    }
                }
                // Line number, right-aligned in the gutter. The hovered row
                // shows the breakpoint hint in its place: Fleet leaves the
                // number out there (fifteenth pass, the `fold` scene).
                // M8: a breakpoint takes the number's place the same way
                // (batch 13). Fleet draws no execution arrow.
                // M9: not over a gutter mark, which takes the click there.
                // Once a line: a wrapped line's later rows show no hint.
                let hinted = !laid.continuation
                    && options.show_breakpoints
                    && prepaint.gutter_hovered
                    && prepaint.hovered_row == Some(laid.row)
                    && laid.mark.is_none();
                let breakpoint = prepaint.breakpoint_on(laid);
                let marked = breakpoint.is_some();
                // M12: the bookmark, in the fold column or over the number.
                let bookmark_spot = laid
                    .bookmark
                    .then(|| {
                        bookmarks::spot(
                            laid.chevron.is_some() || (laid.run_icon && options.run_after_numbers),
                            marked
                                || hinted
                                || laid.mark.is_some()
                                || (laid.run_icon && !options.run_after_numbers),
                        )
                    })
                    .flatten();
                let over_number = bookmark_spot == Some(bookmarks::Spot::Icon);
                if let Some(number) = laid
                    .number
                    .as_ref()
                    .filter(|_| !hinted && !marked && !over_number)
                {
                    let _ = number.paint(
                        point(number_right - number.width, y),
                        lh,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
                // The run icon (M6, batch 11): `icon.background.green` in a 16 px
                // box in place of the number, or after it (`ff.runIconsAfterLineNumbers`).
                // A breakpoint in the same place hides it (M8).
                if laid.run_icon && (options.run_after_numbers || !marked) {
                    let x = if options.run_after_numbers {
                        number_right + px(4.)
                    } else {
                        origin_x + px(tm.run_icon_x)
                    };
                    let icon_bounds = Bounds::new(
                        point(x, y + (lh - px(tm.icon_size)) / 2.),
                        size(px(tm.icon_size), px(tm.icon_size)),
                    );
                    let _ = window.paint_svg(
                        icon_bounds,
                        "icons/weep/run-gutter.svg".into(),
                        None,
                        gpui::TransformationMatrix::unit(),
                        theme.icon_green,
                        cx,
                    );
                }
                // M9: the gutter mark in the run icon's place (a row with a
                // run icon has none; a breakpoint hides it).
                if let Some(kind) = laid.mark.filter(|_| !marked) {
                    let x = if options.run_after_numbers {
                        number_right + px(4.)
                    } else {
                        origin_x + px(tm.run_icon_x)
                    };
                    let (path, _, color) = annotate::mark_look(kind, &theme);
                    let _ = window.paint_svg(
                        Bounds::new(
                            point(x, y + (lh - px(tm.icon_size)) / 2.),
                            size(px(tm.icon_size), px(tm.icon_size)),
                        ),
                        path.into(),
                        None,
                        gpui::TransformationMatrix::unit(),
                        color,
                        cx,
                    );
                }
                // The hovered row shows the breakpoint hint: a filled circle at
                // 21.3 (batch 5; the `fold` scene showed no wash under the chevron).
                // M8: a breakpoint is drawn in the hint's place and size
                // (batch 13: 11.2 across, its centre 27 in); on the execution
                // point's row it stays, with no arrow over it.
                let d = px(tm.breakpoint_hint_size);
                let spot = point(origin_x + px(tm.breakpoint_hint_x) + d / 2., y + lh / 2.);
                if let Some(look) = breakpoint {
                    paint_breakpoint(window, spot, d, look, &theme);
                } else if hinted {
                    let hint = Bounds::new(
                        point(origin_x + px(tm.breakpoint_hint_x), y + (lh - d) / 2.),
                        size(d, d),
                    );
                    window.paint_quad(
                        fill(hint, theme.breakpoint_hint).corner_radii(Corners::all(d / 2.)),
                    );
                }
                if let Some(spot) = bookmark_spot {
                    let x = match spot {
                        bookmarks::Spot::Fold => origin_x + px(tm.fold_chevron_x),
                        bookmarks::Spot::Icon => origin_x + px(tm.run_icon_x),
                    };
                    let _ = window.paint_svg(
                        Bounds::new(
                            point(x, y + (lh - px(tm.icon_size)) / 2.),
                            size(px(tm.icon_size), px(tm.icon_size)),
                        ),
                        bookmarks::ICON.into(),
                        None,
                        gpui::TransformationMatrix::unit(),
                        theme.icon_yellow,
                        cx,
                    );
                }
                // The fold chevron in its 16 px box (batch 5).
                if let Some(folded) = laid.chevron {
                    let box_origin = point(
                        origin_x + px(tm.fold_chevron_x),
                        y + (lh - px(tm.icon_size)) / 2.,
                    );
                    let chevron_bounds =
                        Bounds::new(box_origin, size(px(tm.icon_size), px(tm.icon_size)));
                    let path: SharedString = if folded {
                        "icons/expui/general/chevronRight.svg".into()
                    } else {
                        "icons/expui/general/chevronDown.svg".into()
                    };
                    let _ = window.paint_svg(
                        chevron_bounds,
                        path,
                        None,
                        gpui::TransformationMatrix::unit(),
                        theme.fold_icon,
                        cx,
                    );
                }
                window.with_content_mask(Some(text_mask), |window| {
                    // Whitespace marks under the text: a dot centred in each
                    // space's cell.
                    if prepaint.space_glyph.is_some() {
                        let d = px(tm.whitespace_dot);
                        for b in &laid.spaces {
                            let x0 = laid.shaped.x_for_index(*b);
                            let x1 = laid.shaped.x_for_index(*b + 1);
                            let centre = point(row_text_x + (x0 + x1) / 2., y + lh / 2.);
                            window.paint_quad(
                                fill(
                                    Bounds::new(centre - point(d / 2., d / 2.), size(d, d)),
                                    theme.whitespace_indicator,
                                )
                                .corner_radii(d / 2.),
                            );
                        }
                    }
                    if let Some(arrow) = &prepaint.tab_glyph {
                        for t in &laid.line.tabs {
                            let x = laid.shaped.x_for_index(t.start);
                            let _ = arrow.paint(
                                point(row_text_x + x, y),
                                lh,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                    }
                    let _ = laid.shaped.paint(
                        point(row_text_x, y),
                        lh,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    // The folded mark and the block's last row after it.
                    if let Some(folded) = &laid.folded {
                        let x = row_text_x + laid.shaped.x_for_index(folded.at);
                        let w = prepaint.space_width * tm.folded_mark_cells;
                        window.paint_quad(
                            fill(Bounds::new(point(x, y), size(w, lh)), theme.folded_mark_bg)
                                .corner_radii(Corners::all(px(tm.folded_mark_radius))),
                        );
                        let _ = folded.mark.paint(
                            point(x + (w - folded.mark.width) / 2., y),
                            lh,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                        let _ = folded.tail.paint(
                            point(x + w, y),
                            lh,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                    // M9: the row's notes after its last glyph.
                    if let Some((x, note)) = &laid.end_note {
                        let _ = note.paint(
                            point(row_text_x + *x, y),
                            lh,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                    // The carets.
                    if prepaint.focused && prepaint.caret_visible {
                        for (_, p) in &prepaint.selections {
                            let on_row = p.row == laid.row
                                && (laid.cols.contains(&p.column)
                                    || (p.column == laid.cols.end
                                        && !next_segment_owns(prepaint, laid, p.column)));
                            if !on_row {
                                continue;
                            }
                            let x = laid.shaped.x_for_index(
                                laid.line.display_byte_for_char(p.column - laid.cols.start),
                            ) + glide_offset.x;
                            let y = y + glide_offset.y;
                            match options.caret_shape {
                                CaretShape::Line => window.paint_quad(fill(
                                    Bounds::new(
                                        point(row_text_x + x, y),
                                        size(px(tm.caret_width), lh),
                                    ),
                                    theme.editor_caret,
                                )),
                                CaretShape::Underline => window.paint_quad(fill(
                                    Bounds::new(
                                        point(row_text_x + x, y + lh - px(tm.caret_width)),
                                        size(prepaint.space_width, px(tm.caret_width)),
                                    ),
                                    theme.editor_caret,
                                )),
                                // 1 px on whole device pixels: 2 at 200 % (M10 pass).
                                CaretShape::Thin => window.paint_quad(fill(
                                    Bounds::new(
                                        point(row_text_x + x, y),
                                        size(crate::theme::device_line(window, 1.), lh),
                                    ),
                                    theme.editor_caret,
                                )),
                                // A frame round the cell, the full line tall (M10 pass:
                                // 461.5-469.5 x 120-142 on line 3, 2 device px strokes).
                                CaretShape::Outline => {
                                    let stroke = crate::theme::device_line(window, 1.);
                                    window.paint_quad(
                                        gpui::outline(
                                            Bounds::new(
                                                point(row_text_x + x, y),
                                                size(prepaint.space_width, lh),
                                            ),
                                            theme.editor_caret,
                                            gpui::BorderStyle::Solid,
                                        )
                                        .border_widths(stroke),
                                    );
                                }
                                CaretShape::Block => {}
                            }
                        }
                    }
                });
            }
            // M10: the rename's frame and pill, over the rows.
            rename::paint_rename(
                &self.editor,
                prepaint,
                bounds,
                text_x,
                text_mask,
                window,
                cx,
            );
            // Code vision rows: the titles with their baseline Fleet's distance
            // below the row's top (gpui centres a line's ascent and descent).
            // Scrolled sideways, they stop at the gutter.
            window.with_content_mask(Some(text_mask), |window| {
                for lens in &prepaint.lenses {
                    let y = bounds.origin.y + prepaint.map.top(lens.display) - prepaint.scroll_y;
                    let h = prepaint.map.height(lens.display);
                    for (ix, (x, shaped)) in lens.entries.iter().enumerate() {
                        if ix > 0 {
                            // The rule between two lenses, in the middle of their gap.
                            let gap = px(tm.code_vision_gap);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(
                                        text_x + *x - (gap + px(1.)) / 2.,
                                        y + px(tm.code_vision_separator_top),
                                    ),
                                    size(px(1.), px(tm.code_vision_separator_height)),
                                ),
                                theme.interline_separator,
                            ));
                        }
                        let centred = (h - shaped.ascent - shaped.descent) / 2. + shaped.ascent;
                        let dy = px(tm.code_vision_baseline) - centred;
                        let _ = shaped.paint(
                            point(text_x + *x, y + dy),
                            h,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            });
            // Sticky lines over the top rows: the island's background, the row,
            // a 1 device px border under the last and a shadow fading below.
            if sticky_count > 0 {
                let height = lh * sticky_count as f32;
                window.paint_quad(fill(
                    Bounds::new(bounds.origin, size(bounds.size.width, height)),
                    theme.island_background,
                ));
                for (i, s) in prepaint.sticky.iter().enumerate() {
                    let y = bounds.origin.y + lh * i as f32;
                    if let Some(number) = &s.number {
                        let _ = number.paint(
                            point(number_right - number.width, y),
                            lh,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                    window.with_content_mask(Some(text_mask), |window| {
                        let _ =
                            s.shaped
                                .paint(point(text_x, y), lh, TextAlign::Left, None, window, cx);
                    });
                }
                let line_y = bounds.origin.y + height;
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.origin.x, line_y),
                        size(bounds.size.width, device_px),
                    ),
                    theme.border,
                ));
                let steps = (tm.sticky_shadow / f32::from(device_px)).round().max(1.) as usize;
                for i in 0..steps {
                    let alpha = 0.25 * (1. - i as f32 / steps as f32);
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.origin.x, line_y + device_px * (i as f32 + 1.)),
                            size(bounds.size.width, device_px),
                        ),
                        theme.shadow_medium.opacity(alpha),
                    ));
                }
            }
            // The scrollbar: a thumb proportional to the view, no track. Fleet's thumb
            // starts at the text area's top and sits flush with the island's right edge;
            // the content it measures includes the overscroll past the last line.
            // While the find bar is open its band is part of the range (Fleet's thumb
            // for `main.rs` shrinks from 522.5 to 495 and starts at 113, M10).
            let inset = self.editor.read(cx).top_inset;
            let total =
                prepaint.map.top(prepaint.total_rows) + lh * EDITOR_OVERSCROLL_LINES + inset;
            let track_h = bounds.size.height;
            // Under the pointer, or held, the thumb is wider on a track, the colours
            // fading in (`scrollbar.rs`); the track goes under the marks.
            let bar = crate::scrollbar::thumb(
                f32::from(prepaint.scroll_y + inset),
                f32::from(total),
                f32::from(track_h),
                f32::from(track_h),
                tm.scrollbar_thumb_min,
            )
            .filter(|_| tm.scrollbar_thumb > 0.);
            let bar = bar.map(|thumb| {
                let now = std::time::Instant::now();
                let over = prepaint.hitbox.is_hovered(window);
                let (look, animating) = self.editor.update(cx, |e, _| {
                    let hovered = e.bar_hovered && over;
                    let look = e.bar.frame(hovered, thumb.start, true, now);
                    (look, e.bar.animating(true, now))
                });
                if animating {
                    window.request_animation_frame();
                }
                let m = cx.global::<Metrics>();
                let wide = crate::scrollbar::wide(tm.scrollbar_thumb, m);
                let short = m.scrollbar_track_end;
                crate::scrollbar::paint_track(
                    window,
                    bounds,
                    gpui::Axis::Vertical,
                    &look,
                    (wide, short),
                    &theme,
                );
                (thumb, look, wide)
            });
            // Marks on the scrollbar: a row's place is its top scaled by track over
            // content (batch 5: line 7 at 178 in a 696 px track over 41 + 4 lines).
            if options.scrollbar_marks {
                let mark = |window: &mut Window, row: usize, color: Hsla| {
                    let scale = if total > track_h { track_h / total } else { 1. };
                    let y = bounds.origin.y + (inset + prepaint.map.top(row)) * scale;
                    window.paint_quad(fill(
                        Bounds::new(
                            point(right - px(tm.scrollbar_mark_width), y),
                            size(px(tm.scrollbar_mark_width), px(tm.scrollbar_mark_height)),
                        ),
                        color,
                    ));
                };
                for row in &prepaint.mark_rows {
                    mark(window, *row, theme.search_result_mark);
                }
                for row in &prepaint.caret_mark_rows {
                    mark(window, *row, theme.current_line_mark);
                }
                for (row, severity) in &prepaint.problem_mark_rows {
                    let color = match severity {
                        Severity::Error => theme.problem_error_mark,
                        Severity::Warning => theme.problem_warning_mark,
                        Severity::Weak => theme.problem_weak_mark,
                        Severity::Info => theme.problem_info_underline,
                    };
                    mark(window, *row, color);
                }
            }
            // The thumb goes over the marks: Fleet's translucent thumb lightens a mark
            // under it (`#D49550` shows as `#DAA367`, M10 pass, `find`).
            if let Some((thumb, look, wide)) = bar {
                crate::scrollbar::paint_thumb(
                    window,
                    bounds,
                    gpui::Axis::Vertical,
                    &thumb,
                    &look,
                    (tm.scrollbar_thumb, wide),
                    &theme,
                );
            }
            // The bar along the bottom, while a line is longer than the text
            // area: the same thumb and track, along the text area's width.
            let level = self.editor.update(cx, |e, cx| {
                let thumb = e.hbar_thumb(cx)?;
                let now = std::time::Instant::now();
                let hovered = e.hbar_hovered && prepaint.hitbox.is_hovered(window);
                let look = e.hbar.frame(hovered, thumb.start, true, now);
                Some((thumb, look, e.hbar.animating(true, now), e.text_area()))
            });
            if let Some((thumb, look, animating, (left, width))) = level {
                if animating {
                    window.request_animation_frame();
                }
                let m = cx.global::<Metrics>();
                let wide = crate::scrollbar::wide(tm.scrollbar_thumb, m);
                let area = Bounds::new(
                    point(bounds.origin.x + left, bounds.origin.y),
                    size(width, bounds.size.height),
                );
                crate::scrollbar::paint_track(
                    window,
                    area,
                    gpui::Axis::Horizontal,
                    &look,
                    (wide, 0.),
                    &theme,
                );
                crate::scrollbar::paint_thumb(
                    window,
                    area,
                    gpui::Axis::Horizontal,
                    &thumb,
                    &look,
                    (tm.scrollbar_thumb, wide),
                    &theme,
                );
            }
        });

        let _ = prepaint.cursor;
        let hitbox = prepaint.hitbox.clone();
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble
                && hitbox.is_hovered(window)
                && event.button == MouseButton::Left
            {
                editor.update(cx, |editor, cx| editor.mouse_down(event, window, cx));
            } else if phase == DispatchPhase::Bubble
                && hitbox.is_hovered(window)
                && event.button == MouseButton::Right
            {
                editor.update(cx, |editor, cx| editor.right_click(event, window, cx));
            }
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            if event.pressed_button == Some(MouseButton::Left) {
                editor.update(cx, |editor, cx| editor.mouse_drag(event, window, cx));
            } else {
                editor.update(cx, |editor, cx| editor.mouse_hover(event.position, cx));
            }
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                editor.update(cx, |editor, cx| editor.mouse_up(event, cx));
            }
        });
        let hitbox = prepaint.hitbox.clone();
        let editor = self.editor.clone();
        // The editor glides its own scroll; a hosted one leaves the wheel
        // to its host's list.
        if self.editor.read(cx).embed.is_none() {
            crate::wheel::raw(&hitbox, window, cx);
        }
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                editor.update(cx, |editor, cx| editor.scroll(event, cx));
            }
        });
    }
}

/// Fills whole cells from `x0` to `x1`, `h` high from `y`, with both edges
/// on device pixels so neighbouring rows meet without a seam.
fn fill_cells(window: &mut Window, x0: Pixels, x1: Pixels, y: Pixels, h: Pixels, color: Hsla) {
    let sn = |window: &Window, v: Pixels| px(skin::snap(window, f32::from(v)));
    let (a, b) = (sn(window, x0), sn(window, x1));
    let (top, bottom) = (sn(window, y), sn(window, y + h));
    if b > a && bottom > top {
        window.paint_quad(fill(
            Bounds::from_corners(point(a, top), point(b, bottom)),
            color,
        ));
    }
}

/// A problem's underline in the tui skin: a stroke along the bottom of its
/// cells, straight for errors, dashed for warnings (a cell on, half off)
/// and dotted for weak warnings and infos.
#[allow(clippy::too_many_arguments)]
fn paint_underline(
    window: &mut Window,
    x0: Pixels,
    x1: Pixels,
    y: Pixels,
    cell: Cell,
    t: Pixels,
    severity: Severity,
    color: Hsla,
) {
    let (on, period) = match severity {
        Severity::Error => (x1 - x0, x1 - x0),
        Severity::Warning => (px(cell.w), px(cell.w * 1.5)),
        Severity::Weak | Severity::Info => (t * 2., t * 4.),
    };
    if period <= px(0.) {
        return;
    }
    let mut x = x0;
    while x < x1 {
        fill_cells(window, x, (x + on).min(x1), y, t, color);
        x += period;
    }
}

/// The tui skin's paint: the Fleet branch's layers on the cell grid. The
/// gutter is whole cells (`▶`/`○`, the numbers, the line-status cell, `▾ ▸`
/// or `↪`), every wash and box fills whole cells without radius or inset,
/// the guides run through cell centres, the carets are drawn on cells, and
/// the sticky lines end in a rule instead of a shadow. The scroll bar and
/// its marks are the frame's right edge (`EditorView::tui_edges`).
fn paint_tui(
    editor: &Entity<EditorView>,
    cell: Cell,
    bounds: Bounds<Pixels>,
    prepaint: &Prepaint,
    buffer_rows: &[(usize, usize)],
    window: &mut Window,
    cx: &mut App,
) {
    let theme = cx.global::<Theme>().clone();
    let m = *cx.global::<Metrics>();
    let tm = prepaint.tm;
    let options = &prepaint.options;
    let lh = px(cell.h);
    let (marker_rows, marker_block_rows) = editor.update(cx, |e, cx| {
        let blocks = e.marker_blocks(cx);
        (markers::washed_rows(&blocks), markers::block_rows(&blocks))
    });
    let w = px(cell.w);
    let t = px(skin::stroke(window, &m));
    let sn = |window: &Window, v: Pixels| px(skin::snap(window, f32::from(v)));
    let origin_x = bounds.origin.x + prepaint.text_offset;
    let text_left = origin_x + px(tm.gutter_width);
    let text_x = text_left - prepaint.scroll_x;
    let right = bounds.origin.x + bounds.size.width;
    let number_right = origin_x + px(tm.gutter_number_right);
    let status_x = origin_x + px(tm.line_status_x);
    let fold_x = origin_x + px(tm.fold_chevron_x);
    // Text scrolled sideways never runs under the gutter.
    let text_mask = ContentMask {
        bounds: Bounds::from_corners(point(text_left, bounds.origin.y), bounds.bottom_right()),
    };
    let glyph = |text: &str, color: Hsla, window: &mut Window| {
        shape_glyph(text, color, &theme, cell.font_size, options, window)
    };
    let run_glyph = glyph("▶", theme.icon_green, window);
    let hint_glyph = glyph("○", theme.breakpoint_hint, window);
    // M8: breakpoints `●` (grey when unbound) and `○` disabled; no
    // execution arrow (Fleet draws none, batch 13).
    let breakpoint_glyph = glyph("●", theme.breakpoint, window);
    let disabled_glyph = glyph("○", theme.breakpoint, window);
    let unverified_glyph = glyph("●", theme.breakpoint_unverified, window);
    let open_glyph = glyph("▾", theme.fold_icon, window);
    let folded_glyph = glyph("▸", theme.fold_icon, window);
    let wrap_glyph = glyph("↪", theme.text_tertiary, window);
    // M12: a bookmark, `■` in the bookmark's yellow.
    let bookmark_glyph = glyph(bookmarks::GLYPH, theme.icon_yellow, window);
    let in_cell = |g: &ShapedLine, x: Pixels| x + ((w - g.width) / 2.).max(px(0.));
    let (hunks, status_popup, status_hovered, commit_rows) = {
        let e = editor.read(cx);
        let hovered = e
            .blame
            .as_ref()
            .filter(|_| e.blame_hovered)
            .and_then(|lines| lines.get(e.hovered_row?))
            .filter(|l| !l.uncommitted)
            .map(|l| l.short_id.clone());
        let commit_rows: Vec<bool> = prepaint
            .rows
            .iter()
            .map(|r| {
                hovered.as_ref().is_some_and(|id| {
                    e.blame
                        .as_ref()
                        .and_then(|lines| lines.get(r.row))
                        .is_some_and(|l| l.short_id == *id)
                })
            })
            .collect();
        (
            e.document.read(cx).hunks.clone(),
            e.status_popup,
            e.status_hovered,
            commit_rows,
        )
    };
    let caret_rows: Vec<usize> = prepaint.selections.iter().map(|(_, p)| p.row).collect();
    let caret_on = |laid: &LaidOutRow, column: usize, row: usize| {
        row == laid.row
            && (laid.cols.contains(&column)
                || (column == laid.cols.end && !next_segment_owns(prepaint, laid, column)))
    };
    let show_caret = prepaint.focused && prepaint.caret_visible;
    // `editor.guides`: the rulers on their columns' left edges.
    if options.show_guides {
        window.with_content_mask(Some(text_mask), |window| {
            for col in &options.guides {
                let x = sn(window, text_x + w * *col as f32);
                fill_cells(
                    window,
                    x,
                    x + t,
                    bounds.origin.y,
                    bounds.size.height,
                    theme.indent_guide,
                );
            }
        });
    }
    for (i, (laid, (line_start, line_end))) in prepaint
        .rows
        .iter()
        .zip(buffer_rows.iter().copied())
        .enumerate()
    {
        let y = bounds.origin.y + prepaint.map.top(laid.display) - prepaint.scroll_y;
        let row_text_x = if laid.continuation {
            text_x + px(tm.wrap_indent)
        } else {
            text_x
        };
        // M10: a marker block's rows fill their cells `diff.conflict`.
        if marker_rows.binary_search(&laid.row).is_ok() {
            fill_cells(
                window,
                bounds.origin.x,
                right,
                y,
                lh,
                theme.diff_conflict_bg,
            );
        }
        // The current line: the row's whole cells, gutter included.
        if options.active_line && caret_rows.contains(&laid.row) {
            let color = if prepaint.focused {
                theme.current_line_focused
            } else {
                theme.current_line
            };
            fill_cells(window, bounds.origin.x, right, y, lh, color);
        }
        // M8: the execution point's line, its whole row of cells.
        if let Some(top) = prepaint.execution_on(laid) {
            fill_cells(
                window,
                bounds.origin.x,
                right,
                y,
                lh,
                execution_wash(&theme, top),
            );
        }
        // The open hunk's rows wash across the text.
        if let Some(hunk) = status_popup.and_then(|ix| hunks.get(ix)) {
            if hunk.rows > 0 && hunk_covers(hunk, laid.row) {
                fill_cells(window, text_left, right, y, lh, theme.git_hunk_wash);
            }
        }
        window.with_content_mask(Some(text_mask), |window| {
            // Occurrences, the bracket pair and the find matches.
            for (range, kind) in &laid.boxes {
                let color = match kind {
                    BoxKind::Occurrence => theme.occurrence_bg,
                    BoxKind::RenameEntry => theme.rename_entries_bg,
                    BoxKind::Bracket => theme.brace_match_bg,
                    BoxKind::SearchMatch => theme.search_result_bg,
                    BoxKind::Problem(_)
                    | BoxKind::Related(_)
                    | BoxKind::Snippet(_)
                    | BoxKind::Rename
                    | BoxKind::Colour(_)
                    | BoxKind::Typo => continue,
                };
                let x0 = laid.shaped.x_for_index(range.start);
                let x1 = laid.shaped.x_for_index(range.end);
                fill_cells(window, row_text_x + x0, row_text_x + x1, y, lh, color);
            }
            // M10: a snippet's tabstops, a stroke along the bottom of their
            // cells as the inline rename's field has (an empty one a cell
            // wide), in `snippet`'s or `snippet.selected`'s border colour.
            for (range, kind) in &laid.boxes {
                let BoxKind::Snippet(current) = kind else {
                    continue;
                };
                let x0 = laid.shaped.x_for_index(range.start);
                let x1 = laid.shaped.x_for_index(range.end);
                let x1 = if x1 <= x0 { x0 + w } else { x1 };
                let color = if *current {
                    theme.snippet_selected_border
                } else {
                    theme.snippet_border
                };
                let line_y = sn(window, y + lh) - t;
                fill_cells(window, row_text_x + x0, row_text_x + x1, line_y, t, color);
            }
            // The selections: whole cells to the last char, one cell more
            // when the line break is selected (the only cell of an empty row).
            for (sel, _) in &prepaint.selections {
                let chars = line_start..line_end;
                let sel = inlay::selection_on_row(&sel.range(), &chars, laid.continues);
                let Some(sel) = sel else {
                    continue;
                };
                let bytes = laid.line.selected_bytes(&sel);
                let x0 = laid.shaped.x_for_index(bytes.start);
                let mut x1 = laid.shaped.x_for_index(bytes.end);
                if sel.after && laid.folded.is_none() {
                    x1 += w;
                }
                let color = if prepaint.focused {
                    theme.selection_focused
                } else {
                    theme.selection
                };
                fill_cells(window, row_text_x + x0, row_text_x + x1, y, lh, color);
            }
            // Indent guides through the centre of each level's first cell.
            for (col, current) in &laid.guides {
                let x = sn(window, text_x + w * *col + w / 2.) - t / 2.;
                let color = if *current {
                    theme.indent_guide_current
                } else {
                    theme.indent_guide
                };
                fill_cells(window, x, x + t, y, lh, color);
            }
        });
        // The blame column: the hovered commit's rows filled, the label on
        // each chunk's first row.
        if let Some(blame) = &laid.blame {
            let column_x = origin_x - px(tm.blame_width);
            if commit_rows.get(i).copied().unwrap_or(false) {
                fill_cells(window, column_x, origin_x - w, y, lh, theme.git_blame_bg);
            }
            if let Some(date) = &blame.date {
                let _ = date.paint(point(column_x, y), lh, TextAlign::Left, None, window, cx);
            }
            if let Some(author) = &blame.author {
                let x = column_x + px(tm.blame_author_x);
                let _ = author.paint(point(x, y), lh, TextAlign::Left, None, window, cx);
            }
        }
        if let Some(number) = &laid.number {
            let _ = number.paint(
                point(number_right - number.width, y),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        // The first cell: a breakpoint, the run icon, else the breakpoint
        // hint on hover.
        let first = match prepaint.breakpoint_on(laid) {
            Some(Look::Enabled) => Some(&breakpoint_glyph),
            Some(Look::Disabled) => Some(&disabled_glyph),
            Some(Look::Unverified) => Some(&unverified_glyph),
            None => None,
        };
        // M12: the bookmark in the fold cell, else in the first cell when
        // that holds nothing but the hint.
        let bookmark_spot = laid
            .bookmark
            .then(|| {
                bookmarks::spot(
                    laid.chevron.is_some(),
                    first.is_some() || laid.run_icon || laid.mark.is_some(),
                )
            })
            .flatten();
        if let Some(g) = first {
            let _ = g.paint(
                point(in_cell(g, origin_x), y),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        } else if laid.run_icon {
            let _ = run_glyph.paint(
                point(in_cell(&run_glyph, origin_x), y),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        } else if let Some(kind) = laid.mark {
            // M9: the gutter mark, `↓`, `↑` or `∞`.
            let (_, text, color) = annotate::mark_look(kind, &theme);
            let g = glyph(text, color, window);
            let _ = g.paint(
                point(in_cell(&g, origin_x), y),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        } else if bookmark_spot == Some(bookmarks::Spot::Icon) {
            let _ = bookmark_glyph.paint(
                point(in_cell(&bookmark_glyph, origin_x), y),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        } else if !laid.continuation
            && options.show_breakpoints
            && prepaint.gutter_hovered
            && prepaint.hovered_row == Some(laid.row)
        {
            let _ = hint_glyph.paint(
                point(in_cell(&hint_glyph, origin_x), y),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        // M9: the coverage stripe, the line-status cell's right third
        // (under the cell-wide bar of a hovered or open hunk).
        if let Some(covered) = laid.coverage {
            let x = origin_x + px(tm.coverage_x);
            fill_cells(
                window,
                x,
                x + px(tm.coverage_width),
                y,
                lh,
                annotate::coverage_color(covered, &theme),
            );
        }
        // The line-status cell: a third of it for added and modified rows
        // (all of it under the pointer or with its popup open), a wedge on
        // the bottom edge where lines were deleted.
        // M10: a marker block's rows have the conflict's cell instead.
        if marker_rows.binary_search(&laid.row).is_ok() {
            fill_cells(
                window,
                status_x,
                status_x + w / 3.,
                y,
                lh,
                theme.git_conflict_bg,
            );
        }
        for (ix, hunk) in hunks.iter().enumerate() {
            if marker_block_rows.binary_search(&laid.row).is_ok() {
                break;
            }
            let color = match hunk.kind {
                weep_git::HunkKind::Added => theme.git_added_bg,
                weep_git::HunkKind::Modified => theme.git_modified_bg,
                weep_git::HunkKind::Deleted => theme.git_deleted_bg,
            };
            let wide = status_popup == Some(ix) || status_hovered == Some(ix);
            if hunk.rows > 0 && hunk_covers(hunk, laid.row) {
                let width = if wide { w } else { w / 3. };
                fill_cells(window, status_x, status_x + width, y, lh, color);
            } else if tui_deletion_on(hunk, laid.row) && !laid.continuation {
                let h = sn(window, if wide { lh / 4. } else { lh / 8. }).max(t * 2.);
                let top = if hunk.row == 0 { y } else { y + lh - h };
                fill_cells(window, status_x, status_x + w, top, h, color);
            }
        }
        // The fold cell: `▾` open (on hover), `▸` folded; `↪` on a wrapped
        // line's continuation rows.
        let fold_mark = match laid.chevron {
            Some(true) => Some(&folded_glyph),
            Some(false) => Some(&open_glyph),
            None if laid.continuation => Some(&wrap_glyph),
            None if bookmark_spot == Some(bookmarks::Spot::Fold) => Some(&bookmark_glyph),
            None => None,
        };
        if let Some(g) = fold_mark {
            let _ = g.paint(
                point(in_cell(g, fold_x), y),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        window.with_content_mask(Some(text_mask), |window| {
            if let Some(dot) = &prepaint.space_glyph {
                for b in &laid.spaces {
                    let x = laid.shaped.x_for_index(*b);
                    let _ = dot.paint(
                        point(row_text_x + x, y),
                        lh,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
            if let Some(arrow) = &prepaint.tab_glyph {
                for tab in &laid.line.tabs {
                    let x = laid.shaped.x_for_index(tab.start);
                    let _ = arrow.paint(
                        point(row_text_x + x, y),
                        lh,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
            let _ = laid
                .shaped
                .paint(point(row_text_x, y), lh, TextAlign::Left, None, window, cx);
            // The folded block: `⋯` in one filled cell, then the block's tail.
            if let Some(folded) = &laid.folded {
                let x = row_text_x + laid.shaped.x_for_index(folded.at);
                fill_cells(window, x, x + w, y, lh, theme.folded_mark_bg);
                let _ = folded.mark.paint(
                    point(in_cell(&folded.mark, x), y),
                    lh,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                let _ = folded
                    .tail
                    .paint(point(x + w, y), lh, TextAlign::Left, None, window, cx);
            }
            // M9: the row's notes after its last glyph.
            if let Some((x, note)) = &laid.end_note {
                let _ = note.paint(
                    point(row_text_x + *x, y),
                    lh,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            // The web pack: a colour's stroke along the bottom of its cells,
            // in the colour itself, under a problem's on the same cells.
            for (range, kind) in &laid.boxes {
                let BoxKind::Colour(rgba) = kind else {
                    continue;
                };
                let x0 = laid.shaped.x_for_index(range.start);
                let x1 = laid.shaped.x_for_index(range.end);
                let line_y = sn(window, y + lh) - t;
                paint_underline(
                    window,
                    row_text_x + x0,
                    row_text_x + x1,
                    line_y,
                    cell,
                    t,
                    Severity::Error,
                    swatch_color(*rgba),
                );
            }
            // Problems: a stroke along the bottom of their cells; a related
            // span's (M9) dotted, whatever its severity.
            for (range, kind) in &laid.boxes {
                let (severity, related) = match kind {
                    BoxKind::Problem(severity) => (severity, false),
                    BoxKind::Related(severity) => (severity, true),
                    // Fleet's spellchecker: `problem.info`'s line.
                    BoxKind::Typo => (&Severity::Info, false),
                    _ => continue,
                };
                let x0 = laid.shaped.x_for_index(range.start);
                let x1 = laid.shaped.x_for_index(range.end);
                let x1 = if x1 <= x0 { x0 + w } else { x1 };
                let color = match severity {
                    Severity::Error => theme.problem_error_underline,
                    Severity::Warning => theme.problem_warning_underline,
                    Severity::Weak => theme.problem_weak_underline,
                    Severity::Info => theme.problem_info_underline,
                };
                let line_y = sn(window, y + lh) - t;
                paint_underline(
                    window,
                    row_text_x + x0,
                    row_text_x + x1,
                    line_y,
                    cell,
                    t,
                    if related { Severity::Info } else { *severity },
                    color,
                );
            }
            // The carets, on cells: a bar of two strokes at the cell's left
            // edge, the cell filled with its char redrawn in the background
            // colour, or the cell's bottom fifth.
            if !show_caret {
                return;
            }
            for (_, p) in &prepaint.selections {
                if !caret_on(laid, p.column, p.row) {
                    continue;
                }
                let byte = laid.line.display_byte_for_char(p.column - laid.cols.start);
                let x = row_text_x + laid.shaped.x_for_index(byte);
                match options.caret_shape {
                    CaretShape::Line | CaretShape::Thin => {
                        let x = sn(window, x);
                        fill_cells(window, x, x + t * 2., y, lh, theme.editor_caret);
                    }
                    CaretShape::Underline => {
                        let h = sn(window, lh / 5.).max(t);
                        fill_cells(window, x, x + w, y + lh - h, h, theme.editor_caret);
                    }
                    CaretShape::Block | CaretShape::Outline => {
                        fill_cells(window, x, x + w, y, lh, theme.editor_caret);
                        let ch = laid.line.text[byte.min(laid.line.text.len())..]
                            .chars()
                            .next()
                            .filter(|c| !c.is_whitespace() && laid.folded.is_none());
                        if let Some(ch) = ch {
                            let g = shape_glyph(
                                &ch.to_string(),
                                theme.island_background,
                                &theme,
                                cell.font_size,
                                options,
                                window,
                            );
                            let _ = g.paint(point(x, y), lh, TextAlign::Left, None, window, cx);
                        }
                    }
                }
            }
        });
    }
    // Code vision rows: a whole row of cells, the titles in the line's
    // columns from its first non-blank one (`docs/tui-skin.md`); between
    // two entries, a server's or the author's, a line through the centre
    // of the middle one of the three cells that part them, the row's height
    // (Fleet's rule between two lenses, in `editor.interline.separator`).
    window.with_content_mask(Some(text_mask), |window| {
        for lens in &prepaint.lenses {
            let y = bounds.origin.y + prepaint.map.top(lens.display) - prepaint.scroll_y;
            for (ix, (x, shaped)) in lens.entries.iter().enumerate() {
                if ix > 0 {
                    let cell_x = text_x + *x - w * 2.;
                    skin::paint_vline(
                        window,
                        f32::from(cell_x),
                        f32::from(y),
                        f32::from(y + lh),
                        cell,
                        theme.interline_separator,
                        &m,
                    );
                }
                let _ = shaped.paint(point(text_x + *x, y), lh, TextAlign::Left, None, window, cx);
            }
        }
    });
    // Sticky lines: the top rows on the editor's background, a rule along
    // the last one's bottom edge, no shadow.
    // M10: the rename's stroke and pill, over the rows.
    rename::paint_rename(editor, prepaint, bounds, text_x, text_mask, window, cx);
    let sticky = prepaint.sticky.len();
    if sticky > 0 {
        let height = lh * sticky as f32;
        fill_cells(
            window,
            bounds.origin.x,
            right,
            bounds.origin.y,
            height,
            theme.island_background,
        );
        for (i, s) in prepaint.sticky.iter().enumerate() {
            let y = bounds.origin.y + lh * i as f32;
            if let Some(number) = &s.number {
                let _ = number.paint(
                    point(number_right - number.width, y),
                    lh,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            window.with_content_mask(Some(text_mask), |window| {
                let _ = s
                    .shaped
                    .paint(point(text_x, y), lh, TextAlign::Left, None, window, cx);
            });
        }
        let line_y = sn(window, bounds.origin.y + height) - t;
        fill_cells(window, bounds.origin.x, right, line_y, t, theme.border);
    }
}

/// Each laid-out row's pieces of the selections (`selection_shape`): what
/// every selection covers of each row, in x from the window's left (past the
/// wrap indent and the sideways scroll), joined into one outline per
/// selection over rows that touch.
fn selection_pieces(
    prepaint: &Prepaint,
    buffer_rows: &[(usize, usize)],
    text_x: Pixels,
    tm: &TextMetrics,
) -> Vec<Vec<selection_shape::Piece>> {
    let rows = &prepaint.rows;
    let mut out: Vec<Vec<selection_shape::Piece>> = vec![Vec::new(); rows.len()];
    let (Some(first), Some(last)) = (buffer_rows.first(), buffer_rows.last()) else {
        return out;
    };
    // Display rows next to each other: nothing laid between them.
    let joins: Vec<bool> = (0..rows.len())
        .map(|i| i > 0 && rows[i].display == rows[i - 1].display + 1)
        .collect();
    for (sel, _) in &prepaint.selections {
        let range = sel.range();
        if range.is_empty() {
            continue;
        }
        let spans: Vec<Option<selection_shape::Span>> = rows
            .iter()
            .zip(buffer_rows)
            .map(|(laid, &(line_start, line_end))| {
                let row = inlay::selection_on_row(&range, &(line_start..line_end), laid.continues)?;
                let bytes = laid.line.selected_bytes(&row);
                let x0 = laid.shaped.x_for_index(bytes.start);
                let mut x1 = laid.shaped.x_for_index(bytes.end);
                if row.after && laid.folded.is_none() {
                    // The selection runs past the line break: one character
                    // cell more, or a short stub on an empty row.
                    x1 += if line_end == line_start {
                        px(tm.selection_empty_line_width)
                    } else {
                        prepaint.space_width
                    };
                }
                let row_x = if laid.continuation {
                    text_x + px(tm.wrap_indent)
                } else {
                    text_x
                };
                (x1 > x0).then(|| selection_shape::Span {
                    left: f32::from(row_x + x0),
                    right: f32::from(row_x + x1),
                })
            })
            .collect();
        // The selection goes on past the rows laid out.
        let open = (range.start < first.0, range.end > last.1);
        let pieces =
            selection_shape::pieces(&spans, &joins, open, tm.selection_radius, tm.line_height);
        for (ix, piece) in pieces.into_iter().enumerate() {
            out[ix].extend(piece);
        }
    }
    out
}

/// One row's piece of a selection, from `y` for `lh`: a single path, so the
/// row's rectangle and the fillets beside it leave no seam between them.
fn paint_selection_piece(
    piece: &selection_shape::Piece,
    y: Pixels,
    lh: Pixels,
    color: Hsla,
    window: &mut Window,
) {
    let p = |(x, y): (f32, f32)| point(px(x), px(y));
    // Rows meet on a whole device pixel: an edge between two pixel rows is
    // antialiased in both pieces and leaves a thin line between them (seen
    // where the line height is not a whole number of device pixels).
    let top = crate::skin::snap(window, f32::from(y));
    let bottom = crate::skin::snap(window, f32::from(y + lh));
    let (start, steps) = selection_shape::outline(piece, top, bottom);
    let mut path = gpui::PathBuilder::fill();
    path.move_to(p(start));
    let mut at = start;
    for step in steps {
        match step {
            selection_shape::Step::Line { to } => {
                path.line_to(p(to));
                at = to;
            }
            selection_shape::Step::Arc { corner, to } => {
                let (a, b) = selection_shape::arc_controls(at, corner, to);
                path.cubic_bezier_to(p(to), p(a), p(b));
                at = to;
            }
        }
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// A caret at the boundary between two wrapped segments belongs to the
/// later one (the start of the next display row), as Fleet shows it.
fn next_segment_owns(prepaint: &Prepaint, laid: &LaidOutRow, column: usize) -> bool {
    prepaint
        .rows
        .iter()
        .any(|r| r.row == laid.row && r.continuation && r.cols.start == column)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_badge_sits_in_the_middle_of_the_first_line() {
        assert_eq!(file_status_top(20., 22.), 1.);
        assert_eq!(file_status_top(20., 30.), 5.);
        // A line lower than the box: at the top.
        assert_eq!(file_status_top(20., 16.), 0.);
    }

    #[test]
    fn the_view_scrolls_sideways_only_as_far_as_the_caret_needs() {
        // In view with its margins: nothing moves.
        assert_eq!(scroll_x_to_show(0., 100., 400., 30.), 0.);
        assert_eq!(scroll_x_to_show(50., 200., 400., 30.), 50.);
        // Typed past the right edge: the caret keeps the margin there.
        assert_eq!(scroll_x_to_show(0., 390., 400., 30.), 20.);
        assert_eq!(scroll_x_to_show(0., 1000., 400., 30.), 630.);
        // Back to the left: the margin on that side, the line's start at most.
        assert_eq!(scroll_x_to_show(630., 500., 400., 30.), 470.);
        assert_eq!(scroll_x_to_show(630., 10., 400., 30.), 0.);
        assert_eq!(scroll_x_to_show(630., 200., 400., 30.), 0.);
        // A view narrower than its margins still shows the caret.
        assert_eq!(scroll_x_to_show(0., 100., 40., 30.), 70.);
        assert_eq!(scroll_x_to_show(0., 100., 0., 30.), 0.);
    }

    #[test]
    fn a_sql_statement_has_a_run_icon_on_its_first_line() {
        let text =
            "-- report\nselect 1;\n\nselect *\nfrom t; select 2;\n  \ninsert into t values (1)";
        let rows = statement_rows(text, &weep_db::Driver::Sqlite);
        // Each statement's first line, one starting where the last ends
        // included.
        assert_eq!(rows, [(1, 0), (3, 1), (4, 2), (6, 3)]);
        // Two starting on one line give one icon, the first's.
        let text = "select 1; select 2;\nselect 3";
        let rows = statement_rows(text, &weep_db::Driver::Sqlite);
        assert_eq!(rows, [(0, 0), (1, 2)]);
        assert!(statement_rows("  \n-- nothing\n", &weep_db::Driver::Sqlite).is_empty());
    }

    #[test]
    fn markdown_wraps_whatever_the_setting_says() {
        let off = Settings::default();
        assert!(!off.editor_soft_wrap_enabled());
        assert!(ViewOptions::for_file(&off, Some(Language::Markdown)).soft_wrap);
        assert!(!ViewOptions::for_file(&off, Some(Language::Rust)).soft_wrap);
        assert!(!ViewOptions::for_file(&off, None).soft_wrap);
        assert!(!always_wraps(Some(Language::Toml)) && !always_wraps(Some(Language::Json)));
    }

    #[test]
    fn wrap_breaks_like_fleet() {
        // The fixture's wide.txt line: `col001 col002 … col043`.
        let line: String = (1..=43)
            .map(|n| format!("col{n:03}"))
            .collect::<Vec<_>>()
            .join(" ");
        // Fleet at 104 columns: the first row ends with col015 exactly, the
        // second starts at the space before col016 and keeps its trailing
        // space, the third starts at col030.
        assert_eq!(wrap_points(&line, 4, 104, &[]), vec![0, 104, 203]);
        // A word longer than the row breaks hard; blanks after a full row of
        // text start the next one.
        assert_eq!(wrap_points("abcdefghij", 4, 4, &[]), vec![0, 4, 8]);
        assert_eq!(wrap_points("abcd  ef", 4, 4, &[]), vec![0, 4]);
    }

    #[test]
    fn interline_blocks_take_display_rows_after_their_row() {
        let buffer = Buffer::new("a\nb\nc");
        let mut map = DisplayMap {
            blocks: vec![(0, 3)],
            ..Default::default()
        };
        map.rebuild(&buffer, None);
        assert!(!map.is_identity());
        assert_eq!(map.total, 6);
        assert_eq!(map.block_start(0), Some(1));
        assert_eq!(map.block_start(1), None);
        assert_eq!(map.display_row(1, 0), 4);
        assert_eq!(map.display_row(2, 0), 5);
        assert!(!map.is_gap(0));
        assert!((1..=3).all(|d| map.is_gap(d)));
        assert!(!map.is_gap(4));
        // A block row belongs to the row above it; text resumes after it.
        assert_eq!(map.at(2), (0, 0));
        assert_eq!(map.at(4), (1, 0));
    }

    #[test]
    fn code_vision_rows_sit_above_their_row_and_are_short() {
        // Fleet's 22 px lines with an 18.5 px code vision row above rows 0
        // and 2 (the second under an interline block after row 1).
        let buffer = Buffer::new("a\nb\nc\nd");
        let mut map = DisplayMap {
            lenses: vec![0, 2],
            blocks: vec![(1, 2)],
            lh: 22.,
            lens_h: 18.5,
            ..Default::default()
        };
        map.rebuild(&buffer, None);
        assert!(!map.is_identity());
        // 0: lens, 1: a, 2: b, 3-4: block, 5: lens, 6: c, 7: d.
        assert_eq!(map.total, 8);
        assert_eq!(map.lens_rows, vec![0, 5]);
        assert_eq!(map.display_row(0, 0), 1);
        assert_eq!(map.display_row(2, 0), 6);
        assert_eq!(map.lens_at(0), Some(0));
        assert_eq!(map.lens_at(5), Some(2));
        assert_eq!(map.lens_at(1), None);
        assert_eq!(map.lens_row(2), Some(5));
        assert_eq!(map.lens_row(1), None);
        assert!(map.is_gap(0) && map.is_gap(3) && map.is_gap(5));
        assert!(!map.is_gap(1) && !map.is_gap(6));
        // A code vision row above the first line belongs to no line before it.
        assert_eq!(map.at(0), (0, 0));
        // Places: the short rows shift what follows them.
        assert_eq!(map.top(0), px(0.));
        assert_eq!(map.top(1), px(18.5));
        assert_eq!(map.top(5), px(18.5 + 4. * 22.));
        assert_eq!(map.top(6), px(2. * 18.5 + 4. * 22.));
        assert_eq!(map.height(5), px(18.5));
        assert_eq!(map.height(6), px(22.));
        for d in 0..12 {
            let top = map.top(d);
            assert_eq!(map.row_at(top), d, "the top of {d}");
            assert_eq!(
                map.row_at(top + map.height(d) - px(0.25)),
                d,
                "the bottom of {d}"
            );
        }
        // Past the end the rows go on at the text's height (the overscroll).
        assert_eq!(map.top(9) - map.top(8), px(22.));
    }

    #[test]
    fn the_caret_glides_and_arrives() {
        let t0 = std::time::Instant::now();
        let ms = |n: u64| t0 + std::time::Duration::from_millis(n);
        // The first place: no glide.
        let (g, shown) = glide_step(None, (10., 0.), t0);
        assert_eq!(shown, (10., 0.));
        // A move starts from where the caret shows.
        let (g, shown) = glide_step(g, (110., 22.), ms(5));
        assert_eq!(shown, (10., 0.));
        // Half the time is well over half the way (ease out).
        let (g, shown) = glide_step(g, (110., 22.), ms(35));
        assert!(shown.0 > 80. && shown.0 < 110.);
        // At the end it is home.
        let (g, shown) = glide_step(g, (110., 22.), ms(70));
        assert_eq!(shown, (110., 22.));
        // A new target mid-way starts from the place it shows.
        let (g, _) = glide_step(g, (0., 0.), ms(80));
        let (_, shown) = glide_step(g, (0., 0.), ms(80));
        assert_eq!(shown, (110., 22.));
        assert_eq!(ease_out(0.), 0.);
        assert_eq!(ease_out(1.), 1.);
    }

    #[test]
    fn a_page_is_the_views_rows_a_part_row_counted() {
        assert_eq!(page_rows(696., 22.), 32);
        assert_eq!(page_rows(660., 22.), 30);
        assert_eq!(page_rows(10., 22.), 1);
        assert_eq!(page_rows(100., 0.), 1);
    }

    #[test]
    fn line_wash_and_breakpoint_sit_where_fleet_draws_them() {
        // Batch 13 at 2x: the editor island from 376, the stopped line's and
        // the current line's wash from 382 to the island's right, its left
        // end rounded 4; the breakpoint 11.2 across, its centre at 403.
        let tm = TextMetrics::fleet(&Metrics::at(1.), 13., 22.);
        let (wash, corners) = line_wash(px(376.), px(904.), px(187.), px(22.), &tm);
        assert_eq!(wash.origin, point(px(382.), px(187.)));
        assert_eq!(wash.right(), px(904.));
        assert_eq!(wash.size.height, px(22.));
        assert_eq!((corners.top_left, corners.bottom_left), (px(4.), px(4.)));
        assert_eq!((corners.top_right, corners.bottom_right), (px(0.), px(0.)));
        let (left, width) = breakpoint_spot(&tm);
        assert!((f32::from(left + width / 2.) - 26.9).abs() < 0.01);
        assert_eq!(tm.breakpoint_hint_size, 11.2);
        // At zoom 2 everything doubles.
        let tm2 = TextMetrics::fleet(&Metrics::at(2.), 26., 44.);
        let (wash, _) = line_wash(px(0.), px(100.), px(0.), px(44.), &tm2);
        assert_eq!(wash.origin.x, px(12.));
    }

    #[test]
    fn fleet_gutter_holds_the_line_count() {
        // The eighteenth pass: numbers' right edge and text start from the
        // island's edge, for a font size's advance and a digit count.
        let at = |size: f32, digits: usize| {
            let tm = TextMetrics::fleet(&Metrics::at(1.), size, 22.);
            let tm = tm.with_number_column(digits, size * 0.6);
            (tm.gutter_number_right, tm.gutter_width, tm.fold_chevron_x)
        };
        assert_eq!(at(13., 3), (36., 62., 40.));
        assert_eq!(at(10., 4), (36., 62., 40.));
        let close = |(a, b, c): (f32, f32, f32), (x, y, z): (f32, f32, f32)| {
            assert!((a - x).abs() < 0.01 && (b - y).abs() < 0.01 && (c - z).abs() < 0.01);
        };
        close(at(13., 4), (43.2, 69.2, 47.2));
        close(at(16., 3), (40.8, 66.8, 44.8));
        close(at(16., 4), (50.4, 76.4, 54.4));
        close(at(20., 3), (48., 74., 52.));
        close(at(24., 4), (69.6, 95.6, 73.6));
    }

    #[test]
    fn tui_gutter_digits() {
        assert_eq!(gutter_digits(0, true), 3);
        assert_eq!(gutter_digits(99, true), 3);
        assert_eq!(gutter_digits(999, true), 3);
        assert_eq!(gutter_digits(1000, true), 4);
        assert_eq!(gutter_digits(123_456, true), 6);
        assert_eq!(gutter_digits(5000, false), 0);
    }

    #[test]
    fn snapping_lands_on_whole_steps() {
        assert_eq!(snap_to(0., 20.), 0.);
        assert_eq!(snap_to(29., 20.), 20.);
        assert_eq!(snap_to(31., 20.), 40.);
        assert_eq!(snap_to(7., 0.), 7.);
    }

    #[test]
    fn wheel_deltas_gather_into_rows() {
        // A trackpad's small deltas make a row once they add up to one.
        let (steps, rest) = whole_steps(px(0.), px(8.), 20.);
        assert_eq!((steps, rest), (0., px(8.)));
        let (steps, rest) = whole_steps(rest, px(15.), 20.);
        assert_eq!((steps, rest), (1., px(3.)));
        // Backwards drops what was gathered the other way.
        let (steps, rest) = whole_steps(px(15.), px(-45.), 20.);
        assert_eq!((steps, rest), (-2., px(-5.)));
        // A mouse wheel's lines are whole rows already.
        assert_eq!(whole_steps(px(0.), px(-60.), 20.), (-3., px(0.)));
    }

    /// A rewrap after edits keeps the wraps of the rows they left and
    /// makes the same map a wrap of every row does: random typing,
    /// deleting, line breaks, several carets, undo and redo, a replaced
    /// text, with a fold closed.
    #[test]
    fn a_rewrap_after_edits_equals_a_whole_wrap() {
        let mut seed: u64 = 0x0a11_ce55_7a11_0001;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let words = [
            "a ",
            "bb ",
            "ccc",
            "\n",
            "\t",
            "é ",
            "longwordwithoutbreak",
            "  ",
        ];
        let mut text = String::new();
        for i in 0..400 {
            text.push_str(words[i * 7 % words.len()]);
        }
        let mut buffer = Buffer::new(&text);
        let mut cursor = Cursor::new(&buffer);
        let mut map = DisplayMap::default();
        map.folds.push(Folded {
            start_row: 3,
            end_row: 5,
            inner: buffer.line_to_char(3) + 1..buffer.line_to_char(5),
        });
        map.rebuild(&buffer, Some(12));
        let segments = |m: &DisplayMap| -> Vec<(usize, Vec<usize>)> {
            m.rows
                .iter()
                .map(|r| (r.display_start, r.segments.clone()))
                .collect()
        };
        for step in 0..300 {
            let len = buffer.len_chars();
            match next(8) {
                0 => cursor.undo(&mut buffer),
                1 => cursor.redo(&mut buffer),
                2 => {
                    cursor.set_cursor(&buffer, next(len + 1));
                    cursor.add_caret_at(&buffer, next(len + 1));
                    cursor.insert(&mut buffer, words[next(words.len())]);
                }
                3 => {
                    cursor.set_cursor(&buffer, next(len + 1));
                    cursor.backspace(&mut buffer);
                }
                4 => {
                    let mut t = buffer.text();
                    t.push_str(" tail words here\n");
                    buffer.set_text(&t);
                }
                _ => {
                    cursor.set_cursor(&buffer, next(len + 1));
                    cursor.insert(&mut buffer, words[next(words.len())]);
                }
            }
            map.move_folds(&buffer);
            map.rebuild(&buffer, Some(12));
            let mut whole = DisplayMap {
                folds: map.folds.clone(),
                ..DisplayMap::default()
            };
            whole.rebuild(&buffer, Some(12));
            assert_eq!(segments(&map), segments(&whole), "step {step}");
            assert_eq!(map.total, whole.total, "step {step}");
        }
    }

    #[test]
    fn unchanged_rows_are_those_no_edit_touched() {
        let mut buffer = Buffer::new("a\nb\nc\nd\ne\n");
        let v = buffer.version();
        let mut cursor = Cursor::new(&buffer);
        cursor.set_cursor(&buffer, 4);
        cursor.insert(&mut buffer, "x\ny");
        let u = UnchangedRows::new(&buffer.edits_since(v).unwrap(), &buffer, 6).unwrap();
        // Rows 0 and 1 stay, rows 2 and 3 are the edit's, row 4 was row 3.
        assert_eq!((u.first, u.last, u.shift), (2, 3, 1));
        assert_eq!(
            (0..6).map(|r| u.old_row(r)).collect::<Vec<_>>(),
            [Some(0), Some(1), None, None, Some(3), Some(4)]
        );
    }

    #[test]
    fn deletions_mark_the_row_above() {
        let deletion = |row| weep_git::Hunk {
            row,
            rows: 0,
            kind: weep_git::HunkKind::Deleted,
            old: vec!["gone".into()],
        };
        assert!(tui_deletion_on(&deletion(5), 4));
        assert!(!tui_deletion_on(&deletion(5), 5));
        assert!(tui_deletion_on(&deletion(0), 0));
    }

    /// What a view shows with `heads` folded: the foldable rows, the hidden
    /// ones, each closed fold's rows, text before the mark and tail, and the
    /// sticky rows for each first row.
    type Shown = (
        Vec<(usize, usize)>,
        Vec<usize>,
        Vec<(usize, usize, String, String)>,
        Vec<Vec<usize>>,
    );

    fn shown(doc: &mut Document, map: &mut DisplayMap) -> Shown {
        let folds = doc.folds().to_vec();
        let buffer = &doc.buffer;
        let count = buffer.line_count();
        map.move_folds(buffer);
        map.rebuild(buffer, None);
        let closed = map.folds.iter().map(|f| {
            // A line's text keeps the character that ends it, but not an LF.
            let line = |row| {
                let ends = ['\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
                buffer.line(row).trim_end_matches(ends).to_string()
            };
            let (head, tail) = (line(f.start_row), line(f.end_row));
            let at = f.inner.start - buffer.line_to_char(f.start_row);
            let rest = f.inner.end - buffer.line_to_char(f.end_row);
            (
                f.start_row,
                f.end_row,
                head.chars().take(at).collect(),
                tail.chars().skip(rest).collect(),
            )
        });
        (
            folds.iter().map(|f| (f.start_row, f.end_row)).collect(),
            (0..count).filter(|r| map.is_hidden(*r)).collect(),
            closed.collect(),
            (0..count).map(|r| enclosing_heads(&folds, r)).collect(),
        )
    }

    fn fold_heads(doc: &mut Document, map: &mut DisplayMap, heads: &[usize]) {
        for row in heads {
            let folds = doc.folds().to_vec();
            let fold = folds
                .iter()
                .filter(|f| f.start_row == *row)
                .max_by_key(|f| f.end_row);
            let fold = fold.unwrap_or_else(|| panic!("no fold on {row}"));
            map.folds.push(Folded::from_fold(fold, &doc.buffer));
        }
        map.folds.sort_by_key(|f| f.start_row);
    }

    fn rust_document(text: &str) -> Document {
        let settings = Settings::parse("{}").unwrap();
        let path = std::path::PathBuf::from("/nowhere/w2.rs");
        Document::new(Some(path), text, &settings)
    }

    #[test]
    fn a_fold_sits_on_the_rows_the_editor_shows() {
        let mut doc = rust_document("a\u{c}fn f() {\n x\n}\n");
        let mut map = DisplayMap::default();
        fold_heads(&mut doc, &mut map, &[1]);
        let (folds, hidden, closed, _) = shown(&mut doc, &mut map);
        assert_eq!(folds, vec![(1, 3)]);
        assert_eq!(hidden, vec![2, 3], "as in the control");
        assert_eq!(closed, vec![(1, 3, "fn f() {".into(), "}".into())]);
    }

    #[test]
    fn folds_are_those_of_the_same_rows_ended_by_lfs() {
        // Each `^` is the character; the control has an LF there.
        let shapes: [(&str, &[&[usize]]); 6] = [
            ("a^fn f() {| x|}|", &[&[1]]),
            ("^^fn f() {| x|}^fn g() {| y|}^z|", &[&[2], &[5], &[2, 5]]),
            ("fn f() {| x^ y^|}^z|", &[&[0]]),
            (
                "^mod m {| fn f() {| \u{1F600}^|^ }| fn g() {| }|}|",
                &[&[1], &[2], &[1, 2]],
            ),
            (
                "/* a^ b| c */^fn f(| a: u8^|) {| x|}|",
                &[&[0], &[3], &[0, 3]],
            ),
            ("struct S {^ a: u8,| b: [u8;^ 2|],|}^", &[&[0]]),
        ];
        for c in ["\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
            for (shape, heads) in shapes {
                // One character with every choice, the rest with the last.
                let from = if c == "\u{c}" { 0 } else { heads.len() - 1 };
                for heads in &heads[from..] {
                    // A CRLF is an LF in the buffer.
                    let lf = if c == "\u{c}" { "\r\n" } else { "\n" };
                    let text = shape.replace('^', c).replace('|', lf);
                    // A CR and an LF together end one row.
                    if c == "\r" && shape.contains("^|") {
                        continue;
                    }
                    let mut special = rust_document(&text);
                    let mut control = rust_document(&shape.replace(['^', '|'], "\n"));
                    let mut maps = [DisplayMap::default(), DisplayMap::default()];
                    for (doc, map) in [&mut special, &mut control].into_iter().zip(&mut maps) {
                        fold_heads(doc, map, heads);
                    }
                    assert_eq!(special.buffer.line_count(), control.buffer.line_count());
                    // Nothing, before the folds, inside the last closed
                    // one (a break too), and all of it undone.
                    let inside = maps[1].folds.last().unwrap().inner.start + 2;
                    let edits = [
                        (0, ""),
                        (0, "q"),
                        (0, "q\n"),
                        (inside + 3, "w"),
                        (inside + 3, "\n"),
                    ];
                    let mut cursors = [Cursor::new(&special.buffer), Cursor::new(&control.buffer)];
                    for (at, new) in edits
                        .into_iter()
                        .map(|(a, n)| (a, Some(n)))
                        .chain([(0, None); 5])
                    {
                        let mut seen = Vec::new();
                        for ((doc, map), cursor) in [&mut special, &mut control]
                            .into_iter()
                            .zip(&mut maps)
                            .zip(&mut cursors)
                        {
                            match new {
                                Some("") => {}
                                Some(new) => {
                                    cursor.set_cursor(&doc.buffer, at);
                                    cursor.insert(&mut doc.buffer, new);
                                }
                                None => {
                                    cursor.undo(&mut doc.buffer);
                                }
                            }
                            seen.push(shown(doc, map));
                        }
                        assert_eq!(seen[0], seen[1], "{text:?} {heads:?} {new:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_fold_whose_opener_is_lines_below_its_start_stays_put() {
        // The tree's own rows: the node starts on the row above its bracket.
        let settings = Settings::parse("{}").unwrap();
        for (name, text) in [("w2.md", "t\n[]"), ("w2.toml", "[\n{}d")] {
            let path = std::path::PathBuf::from("/nowhere").join(name);
            let mut doc = Document::new(Some(path), text, &settings);
            let mut map = DisplayMap::default();
            fold_heads(&mut doc, &mut map, &[0]);
            let before = shown_rows(&mut doc, &mut map);
            assert_eq!(before, (vec![(0, 1)], vec![(0, 1)], vec![1]), "{text:?}");
            // Nothing is inside it, so an edit elsewhere unfolds it.
            let mut cursor = Cursor::new(&doc.buffer);
            cursor.set_cursor(&doc.buffer, 0);
            cursor.insert(&mut doc.buffer, " ");
            let (_, closed, hidden) = shown_rows(&mut doc, &mut map);
            assert_eq!((closed, hidden), (vec![], vec![]), "{text:?}");
        }
    }

    /// The foldable rows, the closed folds' and the hidden ones.
    #[allow(clippy::type_complexity)]
    fn shown_rows(
        doc: &mut Document,
        map: &mut DisplayMap,
    ) -> (Vec<(usize, usize)>, Vec<(usize, usize)>, Vec<usize>) {
        let rows = doc.folds().iter().map(|f| (f.start_row, f.end_row));
        let rows = rows.collect();
        map.move_folds(&doc.buffer);
        map.rebuild(&doc.buffer, None);
        (
            rows,
            map.folds.iter().map(|f| (f.start_row, f.end_row)).collect(),
            (0..doc.buffer.line_count())
                .filter(|r| map.is_hidden(*r))
                .collect(),
        )
    }

    #[test]
    fn a_fold_starts_on_the_row_its_hidden_text_does() {
        let settings = Settings::parse("{}").unwrap();
        for (name, text, folded) in [
            ("w2.md", "# T\u{c}x\nb\n", (1, 2, "x", "")),
            ("w2.toml", "[a]\u{b}\n] # c\nd = 1\n", (1, 3, "", "")),
        ] {
            let path = std::path::PathBuf::from("/nowhere").join(name);
            let mut doc = Document::new(Some(path), text, &settings);
            let mut map = DisplayMap::default();
            let folds = doc.folds().to_vec();
            assert_eq!(
                (folds[0].start_row, folds[0].end_row),
                (folded.0, folded.1),
                "{text:?}"
            );
            fold_heads(&mut doc, &mut map, &[folded.0]);
            let before = shown(&mut doc, &mut map);
            assert_eq!(before.1, (folded.0 + 1..=folded.1).collect::<Vec<_>>());
            assert_eq!(
                before.2,
                vec![(folded.0, folded.1, folded.2.into(), folded.3.into())]
            );
            // An edit elsewhere leaves a closed fold where it is.
            let mut cursor = Cursor::new(&doc.buffer);
            let end = doc.buffer.len_chars();
            cursor.set_cursor(&doc.buffer, end);
            cursor.insert(&mut doc.buffer, "q");
            let after = shown(&mut doc, &mut map);
            assert_eq!((after.1, after.2), (before.1, before.2), "{text:?}");
        }
    }
}
