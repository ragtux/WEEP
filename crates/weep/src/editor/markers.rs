//! M10 (merge-editor lane): a file git holds unmerged, opened in an
//! ordinary editor, as Fleet draws it (merge-20, merge-21, merge-29,
//! merge-30): each of git's marker blocks has its "ours" part (the
//! `<<<<<<<` line and our lines) and its "theirs" part (their lines and the
//! `>>>>>>>` line) washed `diff.conflict`, the `=======` line not; a bar in
//! `editor.gitDiff.background.conflict` where the line status stands
//! beside the washed rows; and chips after the marker text, "Accept Yours"
//! and "Accept Both" on the opening line, "Accept Theirs" on the closing
//! one, solid `editor.gitDiff.background.conflict` with the label in
//! `text.primary` at half strength over it. A chip replaces the block with
//! that side's lines (both: ours, then theirs) as one undo step, the caret
//! at the block's start, unsaved, as Fleet's.
//!
//! The blocks are `weep_git::marker_blocks` of the text, read again per
//! buffer version and only while the document is unmerged
//! (`Document::merge_conflict`).

use super::*;
use gpui::AnyElement;
use weep_git::{MarkerBlock, MarkerChoice};

/// The rows a block washes (ours, then theirs).
pub(super) fn washed_rows(blocks: &[MarkerBlock]) -> Vec<usize> {
    let mut rows: Vec<usize> = blocks
        .iter()
        .flat_map(|b| b.ours_rows().chain(b.theirs_rows()))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// Every row of the blocks, the `=======` lines included: no git line
/// status shows beside them (merge-20).
pub(super) fn block_rows(blocks: &[MarkerBlock]) -> Vec<usize> {
    let mut rows: Vec<usize> = blocks.iter().flat_map(|b| b.start..b.end + 1).collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// The text a chip puts in place of the block's rows, and the char range
/// it replaces in `text` (the block's lines, with the closing line's
/// ending).
pub(super) fn accept_edit(
    text: &str,
    block: &MarkerBlock,
    choice: MarkerChoice,
) -> (Range<usize>, String) {
    let lines: Vec<&str> = text.split('\n').collect();
    let taken = block.take(&lines, choice);
    let start: usize = lines[..block.start]
        .iter()
        .map(|l| l.chars().count() + 1)
        .sum();
    let mut end: usize = start
        + lines[block.start..=block.end]
            .iter()
            .map(|l| l.chars().count() + 1)
            .sum::<usize>();
    let total = text.chars().count();
    let mut replacement: String = taken.iter().map(|l| format!("{l}\n")).collect();
    if end > total {
        // The closing marker is the last line, without an ending.
        end = total;
        if replacement.ends_with('\n') {
            replacement.pop();
        }
    }
    (start..end, replacement)
}

impl EditorView {
    /// The document's marker blocks while git holds it unmerged.
    pub(super) fn marker_blocks(&mut self, cx: &App) -> Vec<MarkerBlock> {
        let doc = self.document.read(cx);
        if !doc.merge_conflict || self.embed.is_some() {
            self.markers = None;
            return Vec::new();
        }
        let version = doc.buffer.version();
        if let Some((v, blocks)) = &self.markers {
            if *v == version {
                return blocks.clone();
            }
        }
        let text = doc.buffer.text();
        let lines: Vec<&str> = text.split('\n').collect();
        let blocks = weep_git::marker_blocks(&lines);
        self.markers = Some((version, blocks.clone()));
        blocks
    }

    /// A chip's click: the block becomes `choice`'s lines, one undo step.
    fn accept_marker_block(&mut self, start: usize, choice: MarkerChoice, cx: &mut Context<Self>) {
        let Some(block) = self
            .marker_blocks(cx)
            .into_iter()
            .find(|b| b.start == start)
        else {
            return;
        };
        let text = self.document.read(cx).buffer.text();
        let (range, replacement) = accept_edit(&text, &block, choice);
        let at = range.start;
        self.edit(cx, |cursor, buffer| {
            cursor.replace_range(buffer, range, &replacement);
            cursor.set_cursor(buffer, at);
        });
        self.after_edit(cx);
    }

    /// The chips on the marker lines in view, each placed after its line's
    /// text.
    pub(super) fn render_marker_chips(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let blocks = self.marker_blocks(cx);
        if blocks.is_empty() {
            return Vec::new();
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let tui = self.tm.cell;
        let lh = self.line_height();
        let height = self.last_bounds.size.height;
        let mut chips = Vec::new();
        for block in blocks {
            for (row, choices) in [
                (block.start, &[MarkerChoice::Yours, MarkerChoice::Both][..]),
                (block.end, &[MarkerChoice::Theirs][..]),
            ] {
                let end = {
                    let buffer = &self.document.read(cx).buffer;
                    if row >= buffer.line_count() {
                        continue;
                    }
                    buffer.line_to_char(row) + buffer.line_len(row)
                };
                let caret = self.char_bounds(end, true, window, cx);
                if caret.origin.y + lh < px(0.) || (height > px(0.) && caret.origin.y > height) {
                    continue;
                }
                let mut x = caret.origin.x
                    + match tui {
                        Some(cell) => px(cell.w),
                        None => px(m.marker_chip_gap),
                    };
                for &choice in choices {
                    let label = choice.label();
                    let entity = cx.entity();
                    let start = block.start;
                    let chip = match tui {
                        Some(cell) => {
                            // The tui skin: `[ Accept Yours ]` on the row's cells.
                            let text = format!("[ {label} ]");
                            let cols = text.chars().count();
                            let chip = div()
                                .id(ElementId::NamedInteger(
                                    format!("marker-chip-{}", label).into(),
                                    row as u64,
                                ))
                                .absolute()
                                .left(x)
                                .top(caret.origin.y)
                                .h(px(cell.h))
                                .w(cell.cols(cols))
                                .whitespace_nowrap()
                                .text_color(theme.text_primary)
                                .bg(theme.git_conflict_bg)
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.diff_conflict_bg))
                                .child(text);
                            x += cell.cols(cols + 1);
                            chip
                        }
                        None => {
                            let width = chip_width(label, &theme, &m, window);
                            let chip = div()
                                .id(ElementId::NamedInteger(
                                    format!("marker-chip-{}", label).into(),
                                    row as u64,
                                ))
                                .absolute()
                                .left(x)
                                .top(caret.origin.y + px(m.marker_chip_inset))
                                .h(lh - px(2. * m.marker_chip_inset))
                                .w(width)
                                .px(px(m.marker_chip_pad))
                                .flex()
                                .items_center()
                                .rounded(px(m.marker_chip_radius))
                                .bg(theme.git_conflict_bg)
                                .hover(|s| s.bg(theme.git_conflict_bg.opacity(0.4)))
                                .cursor_pointer()
                                .font_family(theme.ui_font.clone())
                                .text_size(px(m.marker_chip_font))
                                .whitespace_nowrap()
                                .text_color(
                                    theme.git_conflict_bg.blend(theme.text_primary.opacity(0.5)),
                                )
                                .child(label);
                            x += width + px(m.marker_chip_spacing);
                            chip
                        }
                    }
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        entity.update(cx, |this, cx| this.accept_marker_block(start, choice, cx));
                    });
                    chips.push(chip.into_any_element());
                }
            }
        }
        chips
    }
}

/// A chip's width: its label in the UI font and the padding both sides.
fn chip_width(label: &str, theme: &Theme, m: &Metrics, window: &mut Window) -> Pixels {
    let text = SharedString::from(label.to_string());
    let run = TextRun {
        len: text.len(),
        font: Font {
            family: theme.ui_font.clone(),
            features: Default::default(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        },
        color: theme.text_primary,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(text, px(m.marker_chip_font), &[run], None);
    shaped.width + px(2. * m.marker_chip_pad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_replaces_the_block_with_its_side() {
        let text = "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> f\nz\n";
        let lines: Vec<&str> = text.split('\n').collect();
        let blocks = weep_git::marker_blocks(&lines);
        assert_eq!(washed_rows(&blocks), vec![1, 2, 4, 5]);
        assert_eq!(block_rows(&blocks), vec![1, 2, 3, 4, 5]);
        let apply = |choice| {
            let (range, with) = accept_edit(text, &blocks[0], choice);
            let mut chars: Vec<char> = text.chars().collect();
            chars.splice(range, with.chars());
            chars.into_iter().collect::<String>()
        };
        assert_eq!(apply(MarkerChoice::Yours), "a\nours\nz\n");
        assert_eq!(apply(MarkerChoice::Theirs), "a\ntheirs\nz\n");
        assert_eq!(apply(MarkerChoice::Both), "a\nours\ntheirs\nz\n");
        // The closing marker on the last line, without an ending.
        let text = "<<<<<<< HEAD\no\n=======\nt\n>>>>>>> f";
        let lines: Vec<&str> = text.split('\n').collect();
        let blocks = weep_git::marker_blocks(&lines);
        let (range, with) = accept_edit(text, &blocks[0], MarkerChoice::Theirs);
        assert_eq!(range, 0..text.chars().count());
        assert_eq!(with, "t");
    }
}
