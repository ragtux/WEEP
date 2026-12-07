//! M10: an editor hosted inside another surface at its full height, as
//! the result pane of a conflicted file's card (`diff_view/merge.rs`,
//! Fleet's merge-03..08: the middle pane is a real editor). The host lays
//! the view out as tall as its rows and scrolls it with everything else,
//! so the view never scrolls vertically itself; its gutter is the host's
//! (the numbers' right edge and the text's start); and empty rows lie
//! between lines where the host aligns the view with its neighbours (the
//! filler rows, as the display map's interline blocks).

use super::*;

/// What the host sets on a hosted view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Embed {
    /// The numbers' right edge and the text's left edge, from the view's
    /// left (the tui skin: in cells, whole).
    pub number_right: f32,
    pub text_x: f32,
    /// Empty display rows after buffer rows: (row, rows), sorted by row.
    pub fillers: Vec<(usize, usize)>,
}

impl EditorView {
    /// Hosts the view (or, with None, gives it back its own scrolling and
    /// gutter). A preview's other limits come with `bare`, which the host
    /// sets too.
    pub fn set_embed(&mut self, embed: Option<Embed>, cx: &mut Context<Self>) {
        if self.embed != embed {
            self.embed = embed;
            self.map.version = None;
            self.scroll_y = px(0.);
            cx.notify();
        }
    }
}

impl EditorView {
    /// The caret row a hosted view's last caret move asked to show (its top
    /// and bottom in window coordinates), once: the host scrolls to it.
    pub fn take_embed_reveal(&self) -> Option<(Pixels, Pixels)> {
        self.embed_reveal.take()
    }
}

/// Scrolls `scroll` just enough for `top..bottom` (window coordinates) to
/// show, `margin` inside its edges.
pub fn follow_in(scroll: &gpui::ScrollHandle, top: Pixels, bottom: Pixels, margin: Pixels) {
    let view = scroll.bounds();
    if view.size.height <= px(0.) {
        return;
    }
    let mut offset = scroll.offset();
    if top - margin < view.top() {
        offset.y += view.top() - (top - margin);
    } else if bottom + margin > view.bottom() {
        offset.y -= bottom + margin - view.bottom();
    } else {
        return;
    }
    offset.y = offset.y.min(px(0.)).max(-scroll.max_offset().y);
    scroll.set_offset(offset);
}

/// The interline blocks with the host's fillers added: one entry per row,
/// a row's counts summed.
pub(super) fn with_fillers(
    mut blocks: Vec<(usize, usize)>,
    fillers: &[(usize, usize)],
) -> Vec<(usize, usize)> {
    for &(row, n) in fillers {
        if n == 0 {
            continue;
        }
        match blocks.iter_mut().find(|b| b.0 == row) {
            Some(b) => b.1 += n,
            None => blocks.push((row, n)),
        }
    }
    blocks.sort_unstable();
    blocks
}

/// What a hosted view turns off whatever the settings say: anything that
/// would add, fold, wrap or hide rows (the host aligns them), and what
/// belongs to a file's own editor.
pub(super) fn embed_options(options: &mut ViewOptions) {
    options.foldings = false;
    options.soft_wrap = false;
    options.sticky_lines = false;
    options.distraction_free = false;
    options.centered = false;
    options.code_vision = false;
    options.inlay_hints = false;
    options.show_breakpoints = false;
    options.run_in_gutter = false;
    options.scrollbar_marks = false;
    options.file_status = false;
    options.inline_problems = false;
    options.gutter_marks = false;
    options.coverage = false;
    options.bookmarks = false;
}

/// The host's gutter in place of the editor's.
pub(super) fn embed_metrics(mut tm: TextMetrics, embed: &Embed) -> TextMetrics {
    tm.gutter_number_right = embed.number_right;
    tm.gutter_width = embed.text_x;
    tm.wrap_reserve = 0.;
    // No thumb: the host scrolls (and the view is as tall as its rows).
    tm.scrollbar_thumb = 0.;
    tm.sticky_shadow = 0.;
    // No bar of the editor's own: the host draws the result's line status.
    tm.line_status_width = 0.;
    tm.line_status_hover_width = 0.;
    tm.line_status_active_width = 0.;
    tm.line_status_hit = 0.;
    tm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fillers_join_the_interline_blocks() {
        assert_eq!(
            with_fillers(vec![(4, 2)], &[(1, 1), (4, 1), (7, 0)]),
            vec![(1, 1), (4, 3)]
        );
        let mut map = DisplayMap {
            blocks: with_fillers(Vec::new(), &[(0, 1), (2, 2)]),
            lh: 22.,
            lens_h: 22.,
            ..Default::default()
        };
        map.rebuild(&Buffer::new("a\nb\nc\nd"), None);
        // a, a filler, b, c, two fillers, d.
        assert_eq!(map.total, 7);
        assert!(map.is_gap(1) && map.is_gap(4) && map.is_gap(5));
        assert!(!map.is_gap(2) && !map.is_gap(6));
    }
}
