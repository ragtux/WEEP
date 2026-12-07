//! M12: the Recent Locations list in the Goto frame (`weep/recent-locations`,
//! `weep/recent-changed-locations`; the model is `recent_locations.rs`).
//! Titled as Recent Workspaces is, with a chip row under the field as the
//! Goto tab's filters are: one chip, "Changed", on for the changed places
//! alone. Each place is a row (the file's icon, name and folder; at the
//! right the enclosing symbol and how long ago) over its five lines of code
//! with their numbers, highlighted as the editor highlights them; the
//! preview under the list shows the place. The place the caret is at is
//! left out of the list of all places (in the changed list it stays), as
//! both IDEs do. A query filters by the code or the file's name. The
//! action's chord again, or
//! the chip, switches between all places and the changed ones; Delete with
//! the caret at the field's end, or Backspace in an empty field, removes
//! the selected place.

use super::{file_name, GotoEvent, GotoItem, GotoMode, GotoPanel, GotoTarget, Row};
use crate::assets::file_icon;
use crate::dialog::{button, ButtonKind};
use crate::input::{InputBackspace, InputDelete};
use crate::recent_locations::{code_hits, hidden_here, CodeLine};
use crate::skin::Cell;
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, Context, ElementId, FontStyle, HighlightStyle, SharedString, StyledText,
    Window,
};
use std::ops::Range;
use std::path::PathBuf;
use weep_search::{fuzzy_match, FuzzyMatch};

/// A place as the workspace hands it to the list, its code read and
/// highlighted.
#[derive(Clone, Debug)]
pub struct LocationRow {
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    pub changed: bool,
    /// The byte of the line's first non-blank char: where Enter puts the caret.
    pub column: usize,
    pub lines: Vec<CodeLine>,
    /// The symbols enclosing the place, outermost first (`a > b`), if any.
    pub symbol: Option<String>,
    /// How long ago it was recorded (`recent_locations::relative_time`).
    pub when: String,
}

/// One line of code under a place's row.
#[derive(Clone, Debug)]
pub struct CodeRow {
    /// The index in the panel's rows of the place's own row.
    pub item: usize,
    pub line: CodeLine,
    /// The place's own line (the others are its context).
    pub own: bool,
    /// Byte ranges of the query's hit in the text.
    pub hits: Vec<Range<usize>>,
}

/// The digits a line number column holds (the widest number shown).
fn number_cols(rows: &[Row]) -> usize {
    rows.iter()
        .filter_map(|r| match r {
            Row::Code(c) => Some((c.line.row + 1).to_string().len()),
            _ => None,
        })
        .max()
        .unwrap_or(1)
}

impl GotoPanel {
    /// The list's rows for `query`, and the row to start on (the first).
    pub(super) fn location_rows(&self, query: &str) -> (Vec<Row>, Option<usize>) {
        let root = &self.sources.root;
        let changed_only = self.sources.changed_only;
        let here = self.sources.here.as_ref().map(|(p, l)| (p.as_path(), *l));
        let mut rows = Vec::new();
        for place in self
            .sources
            .locations
            .iter()
            .filter(|p| p.changed || !changed_only)
            .filter(|p| !hidden_here(&p.path, p.line, changed_only, here))
        {
            let name = file_name(&place.path);
            let by_name = fuzzy_match(query, &name);
            let hits = if by_name.is_some() {
                None
            } else {
                Some(code_hits(query, &place.lines))
            };
            let (m, hits) = match (by_name, hits) {
                (Some(m), _) => (m, vec![Vec::new(); place.lines.len()]),
                (None, Some(Some(hits))) => (
                    FuzzyMatch {
                        score: 0,
                        positions: Vec::new(),
                    },
                    hits,
                ),
                _ => continue,
            };
            let folder = place
                .path
                .strip_prefix(root)
                .ok()
                .and_then(|r| r.parent())
                .map(|d| d.to_string_lossy().replace('\\', "/"))
                .filter(|d| !d.is_empty());
            let target = GotoTarget::TextMatch {
                path: place.path.clone(),
                row: place.line,
                range: place.column..place.column,
            };
            let mut item = Self::item(name.clone(), &m, target);
            item.icon = Some(file_icon(&name));
            item.detail = folder.map(Into::into);
            let right: Vec<&str> = place
                .symbol
                .iter()
                .map(String::as_str)
                .chain((!place.when.is_empty()).then_some(place.when.as_str()))
                .collect();
            item.right = (!right.is_empty()).then(|| right.join("  ").into());
            let ix = rows.len();
            rows.push(Row::Item(item));
            for (line, hits) in place.lines.iter().zip(hits) {
                rows.push(Row::Code(CodeRow {
                    item: ix,
                    own: line.row == place.line,
                    line: line.clone(),
                    hits,
                }));
            }
        }
        (rows, None)
    }

    /// The row a code line belongs to, for a click or the pointer on it.
    fn location_item(&self, ix: usize) -> usize {
        match self.rows.get(ix) {
            Some(Row::Code(c)) => c.item,
            _ => ix,
        }
    }

    /// The last row of the place whose row is `ix` (its last code line).
    pub(super) fn location_end(&self, ix: usize) -> usize {
        let mut end = ix;
        while matches!(self.rows.get(end + 1), Some(Row::Code(c)) if c.item == ix) {
            end += 1;
        }
        end
    }

    /// The workspace's places, which list (all or the changed), and where
    /// the caret is.
    pub fn set_locations(
        &mut self,
        rows: Vec<LocationRow>,
        changed_only: bool,
        here: Option<(PathBuf, usize)>,
        cx: &mut Context<Self>,
    ) {
        self.sources.locations = rows;
        self.sources.changed_only = changed_only;
        self.sources.here = here;
        self.refilter(cx);
    }

    /// The chip, or the action's chord with the list open: all places, or
    /// the changed ones alone.
    pub fn set_changed_only(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.sources.changed_only != on {
            self.sources.changed_only = on;
            self.refilter(cx);
        }
    }

    pub fn changed_only(&self) -> bool {
        self.sources.changed_only
    }

    /// The field takes the keyboard back after a click on the chip.
    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable;
        self.input.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn remove_selected_location(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Row::Item(GotoItem {
            target: GotoTarget::TextMatch { path, row, .. },
            ..
        })) = self.rows.get(self.selected)
        else {
            return false;
        };
        let (path, line) = (path.clone(), *row);
        self.sources
            .locations
            .retain(|p| !(p.path == path && p.line == line));
        cx.emit(GotoEvent::RemoveLocation { path, line });
        // The row after it takes the selection (the one before at the end).
        let position = self
            .item_indices()
            .iter()
            .position(|&i| i == self.selected)
            .unwrap_or(0);
        let query = self.query(cx);
        let (rows, _) = self.location_rows(query.trim());
        self.rows = rows;
        let items = self.item_indices();
        self.selected = items
            .get(position.min(items.len().saturating_sub(1)))
            .copied()
            .unwrap_or(0);
        self.preview_place.chosen();
        self.scroll.scroll_to_item(self.selected);
        self.update_preview(cx);
        cx.notify();
        true
    }

    /// Delete with nothing after the field's caret removes the place.
    pub(super) fn location_delete(
        &mut self,
        _: &InputDelete,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = window;
        if self.mode == GotoMode::RecentLocations
            && self.input.read(cx).caret_at_end()
            && self.remove_selected_location(cx)
        {
            cx.stop_propagation();
        }
    }

    /// Backspace in an empty field removes the place.
    pub(super) fn location_backspace(
        &mut self,
        _: &InputBackspace,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == GotoMode::RecentLocations
            && self.input.read(cx).text().is_empty()
            && self.remove_selected_location(cx)
        {
            cx.stop_propagation();
        }
    }

    // ---- drawing -----------------------------------------------------------------

    /// Under the field: the one chip.
    pub(super) fn render_location_chips(
        &self,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let on = self.sources.changed_only;
        div()
            .mt(px(m.goto_chip_top_gap + m.focus_outline))
            .px(px(m.goto_pad - 1.))
            .h(px(m.goto_chip_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(
                button(
                    "goto-locations-changed",
                    "Changed".into(),
                    if on {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                    false,
                    theme,
                    m,
                )
                .on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| {
                        this.set_changed_only(!on, cx);
                        this.focus(window, cx);
                    })
                }),
            )
    }

    /// The tui skin's chip, as the Goto tab's filters are drawn there.
    pub(super) fn render_tui_location_chips(
        &self,
        theme: &Theme,
        cell: Cell,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let on = self.sources.changed_only;
        let entity = cx.entity();
        let text = " Changed ";
        div()
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .pl(cell.cols(1))
            .child(
                div()
                    .id("goto-locations-changed")
                    .flex_shrink_0()
                    .w(cell.cols(Cell::text_cols(text)))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .map(|d| {
                        if on {
                            d.bg(theme.toggle_on_bg).text_color(theme.toggle_on_text)
                        } else {
                            d.text_color(theme.text_secondary)
                                .hover(|s| s.bg(theme.list_bg_hovered))
                        }
                    })
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| {
                            this.set_changed_only(!on, cx);
                            this.focus(window, cx);
                        })
                    })
                    .child(SharedString::from(text)),
            )
    }

    /// A code line's text with the editor's colours, the query's hit over them.
    fn code_text(code: &CodeRow, theme: &Theme, max: usize) -> StyledText {
        let text: String = code.line.text.chars().take(max).collect();
        let len = text.len();
        let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        for (range, key) in &code.line.spans {
            let range = range.start.min(len)..range.end.min(len);
            if range.is_empty() {
                continue;
            }
            let Some(style) = theme.syntax(key) else {
                continue;
            };
            highlights.push((
                range,
                HighlightStyle {
                    // A translucent colour (a comment's `#FFFFFF85`) laid over the
                    // list's background: a highlight run drops the alpha.
                    color: style.color.map(|c| theme.popup_goto_bg.blend(c)),
                    font_weight: Some(style.weight),
                    font_style: style.italic.then_some(FontStyle::Italic),
                    ..Default::default()
                },
            ));
        }
        // The hits are painted over the colours: cut the spans around them.
        let hits: Vec<Range<usize>> = code
            .hits
            .iter()
            .filter(|r| {
                r.end <= len && text.is_char_boundary(r.start) && text.is_char_boundary(r.end)
            })
            .cloned()
            .collect();
        if !hits.is_empty() {
            let mut cut = Vec::new();
            for (range, style) in highlights {
                let mut pieces = vec![range];
                for hit in &hits {
                    pieces = pieces
                        .into_iter()
                        .flat_map(|r| {
                            let mut out = Vec::new();
                            if r.start < hit.start.min(r.end) {
                                out.push(r.start..hit.start.min(r.end));
                            }
                            if hit.end.max(r.start) < r.end {
                                out.push(hit.end.max(r.start)..r.end);
                            }
                            out
                        })
                        .collect();
                }
                cut.extend(pieces.into_iter().map(|r| (r, style)));
            }
            cut.extend(hits.into_iter().map(|r| {
                (
                    r,
                    HighlightStyle {
                        color: Some(theme.search_match_text),
                        background_color: Some(theme.search_match_bg),
                        ..Default::default()
                    },
                )
            }));
            highlights = cut;
        }
        highlights.retain(|(r, _)| text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        highlights.sort_by_key(|(r, _)| r.start);
        StyledText::new(SharedString::from(text)).with_highlights(highlights)
    }

    /// A code line under its place's row: the line number in the editor's
    /// gutter colour under the icon, the code in the editor's font after it.
    pub(super) fn render_code_row(
        &self,
        ix: usize,
        code: &CodeRow,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let item = code.item;
        let digits = number_cols(&self.rows) as f32;
        let entity = cx.entity();
        let hover = entity.clone();
        div()
            .id(ElementId::NamedInteger("goto-code".into(), ix as u64))
            .h(px(m.goto_code_row_pitch))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(m.popup_row_pad_x))
            .pr(px(m.popup_row_pad_x))
            .gap(px(m.popup_row_icon_gap))
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor_pointer()
            .font_family(theme.mono_font.clone())
            .on_mouse_move(move |_, _, cx| hover.update(cx, |this, cx| this.hover(item, cx)))
            .on_click(move |event, _, cx| {
                let shift = event.modifiers().shift;
                entity.update(cx, |this, cx| {
                    this.selected = this.location_item(item);
                    this.open_selected(shift, cx);
                })
            })
            .child(
                div()
                    .flex_shrink_0()
                    .min_w(px(m.icon_size))
                    .w(px(digits * m.ui_font_size * 0.62))
                    .flex()
                    .justify_end()
                    .text_color(if code.own {
                        theme.line_number_current
                    } else {
                        theme.line_number
                    })
                    .child(SharedString::from((code.line.row + 1).to_string())),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_color(theme.editor_text)
                    .child(Self::code_text(code, theme, 300)),
            )
            .into_any_element()
    }

    /// The tui skin's code line: the number right-aligned in its cells, a
    /// cell, the code cut to the row.
    pub(super) fn render_tui_code_row(
        &self,
        ix: usize,
        code: &CodeRow,
        cols: usize,
        theme: &Theme,
        cell: Cell,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let item = code.item;
        let digits = number_cols(&self.rows);
        let number = format!("{:>digits$}", code.line.row + 1);
        // One cell of margin, the glyph's two, the number, a cell.
        let lead = 1 + digits + 1;
        let room = cols.saturating_sub(lead + 1);
        let entity = cx.entity();
        let hover = entity.clone();
        div()
            .id(ElementId::NamedInteger("goto-code".into(), ix as u64))
            .flex_shrink_0()
            .w(cell.cols(cols))
            .h(px(cell.h))
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_move(move |_, _, cx| {
                hover.update(cx, |this, cx| {
                    if this.selected != item {
                        this.select(item, cx);
                    }
                })
            })
            .on_click(move |event, _, cx| {
                let shift = event.modifiers().shift;
                entity.update(cx, |this, cx| {
                    this.selected = item;
                    this.open_selected(shift, cx);
                })
            })
            .child(div().w(cell.cols(1)).flex_shrink_0())
            .child(
                div()
                    .w(cell.cols(digits + 1))
                    .flex_shrink_0()
                    .text_color(if code.own {
                        theme.line_number_current
                    } else {
                        theme.line_number
                    })
                    .child(SharedString::from(number)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(theme.editor_text)
                    .child(Self::code_text(code, theme, room)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(path: &str, line: usize, changed: bool, code: &[&str]) -> LocationRow {
        LocationRow {
            path: PathBuf::from(path),
            line,
            changed,
            column: 0,
            symbol: None,
            when: String::new(),
            lines: code
                .iter()
                .enumerate()
                .map(|(i, t)| CodeLine {
                    row: line + i,
                    text: t.to_string(),
                    spans: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn code_line_number_width_is_the_widest_number() {
        let rows = vec![
            Row::Code(CodeRow {
                item: 0,
                line: place("/w/a.rs", 8, false, &["x"]).lines[0].clone(),
                own: true,
                hits: Vec::new(),
            }),
            Row::Code(CodeRow {
                item: 0,
                line: place("/w/a.rs", 120, false, &["x"]).lines[0].clone(),
                own: false,
                hits: Vec::new(),
            }),
        ];
        assert_eq!(number_cols(&rows), 3);
        assert_eq!(number_cols(&[]), 1);
    }
}
