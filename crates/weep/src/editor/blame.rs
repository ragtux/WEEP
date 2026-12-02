//! The blame column (`git/toggle-blame`), in Fleet's form (M10 git pass,
//! `blame-01`, `blame-02`): each chunk's first row carries its commit's
//! date (`16:21` today, `Jan 1` this year, `Dec 31, 2025` before,
//! `weep_git::blame_date`) right-aligned in a column of the widest date,
//! then the author, both in `text.tertiary`; the column is as wide as its
//! widest date and author, so the gutter and the text move right by that
//! much. The chunk's bar sits past the column in
//! `editor.gitDiff.background.blame`, fading with the commit's age
//! (`weep_git::age_fade`); an uncommitted line's bar is its line status's
//! colour, and the island edge's line-status bar is not drawn meanwhile.
//!
//! The tui skin sets the same words in cells: the dates right-aligned in
//! their cells, two blank cells, the author cut with `…` at
//! `TUI_AUTHOR_COLS`, one blank cell before the gutter; no bar.

use crate::theme::Theme;
use gpui::{px, Font, Hsla, Pixels, ShapedLine, SharedString, TextRun, Window};
use std::collections::HashMap;

/// The longest author the tui column shows before cutting it with `…`.
pub const TUI_AUTHOR_COLS: usize = 16;
/// Blank cells between the tui column's dates and authors, and after them.
const TUI_GAP_COLS: usize = 2;
const TUI_END_COLS: usize = 1;

/// One commit's words, shaped.
pub(super) struct BlameText {
    pub date: ShapedLine,
    pub author: ShapedLine,
    /// The commit's age in seconds, for the bar's fade.
    pub age: i64,
}

/// What a frame lays the blame column out with.
pub(super) struct BlameColumn {
    /// By commit (`short_id`).
    pub commits: HashMap<String, BlameText>,
    /// The column's width, the date column's (its dates end there, from
    /// the text's start), and where the authors start (from the text's start).
    pub width: f32,
    pub date_width: f32,
    pub author_x: f32,
}

/// Now, in unix seconds.
pub(super) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `author` in at most `cols` chars, cut with `…`.
pub(super) fn fit_author(author: &str, cols: usize) -> String {
    if author.chars().count() <= cols {
        return author.to_string();
    }
    let mut cut: String = author.chars().take(cols.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// `date` right-aligned in `cols` cells.
pub(super) fn pad_date(date: &str, cols: usize) -> String {
    format!("{date:>cols$}")
}

/// Where the fade leaves the bar's colour for a commit `age` seconds old.
pub(super) fn bar_color(base: Hsla, age: i64, span_days: f32, floor: f32) -> Hsla {
    let fade = weep_git::age_fade(age, span_days, floor);
    Hsla {
        a: base.a * fade,
        ..base
    }
}

/// How the column's text is set.
pub(super) struct Setting {
    pub font: Font,
    pub size: Pixels,
    pub color: Hsla,
    /// The tui grid's cell width, when the column is in cells.
    pub cell_w: Option<f32>,
    /// The text's inset from the column's left, and the gap between the
    /// dates and the authors (Fleet's skin).
    pub text_x: f32,
    pub author_gap: f32,
    pub text_end: f32,
}

/// Shapes every commit's date and author once and sizes the column after
/// the widest of each.
pub(super) fn column(
    lines: &[weep_git::BlameLine],
    now: i64,
    setting: &Setting,
    window: &mut Window,
) -> BlameColumn {
    // The words per commit, in the order first seen.
    let mut words: Vec<(String, String, String, i64)> = Vec::new();
    for line in lines.iter().filter(|l| !l.uncommitted) {
        if words.iter().any(|w| w.0 == line.short_id) {
            continue;
        }
        let date = line.date_label(now).unwrap_or_default();
        let age = if line.time > 0 { now - line.time } else { 0 };
        words.push((line.short_id.clone(), date, line.author.clone(), age));
    }
    let shape = |text: String, window: &mut Window| {
        let text = SharedString::from(text);
        window.text_system().shape_line(
            text.clone(),
            setting.size,
            &[TextRun {
                len: text.len(),
                font: setting.font.clone(),
                color: setting.color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        )
    };
    let mut commits = HashMap::new();
    match setting.cell_w {
        Some(w) => {
            let date_cols = words.iter().map(|w| w.1.chars().count()).max().unwrap_or(0);
            let authors: Vec<String> = words
                .iter()
                .map(|w| fit_author(&w.2, TUI_AUTHOR_COLS))
                .collect();
            let author_cols = authors.iter().map(|a| a.chars().count()).max().unwrap_or(0);
            for ((id, date, _, age), author) in words.into_iter().zip(authors) {
                let date = shape(pad_date(&date, date_cols), window);
                let author = shape(author, window);
                commits.insert(id, BlameText { date, author, age });
            }
            let cols = if commits.is_empty() {
                0
            } else {
                date_cols + TUI_GAP_COLS + author_cols + TUI_END_COLS
            };
            BlameColumn {
                commits,
                width: cols as f32 * w,
                date_width: date_cols as f32 * w,
                author_x: (date_cols + TUI_GAP_COLS) as f32 * w,
            }
        }
        None => {
            let mut date_width = px(0.);
            let mut author_width = px(0.);
            for (id, date, author, age) in words {
                let date = shape(date, window);
                let author = shape(author, window);
                date_width = date_width.max(date.width);
                author_width = author_width.max(author.width);
                commits.insert(id, BlameText { date, author, age });
            }
            let (date_width, author_width) = (f32::from(date_width), f32::from(author_width));
            let author_x = setting.text_x + date_width + setting.author_gap;
            BlameColumn {
                commits,
                width: author_x + author_width + setting.text_end,
                date_width: setting.text_x + date_width,
                author_x,
            }
        }
    }
}

/// Whether `row` starts a chunk (its words go there): its commit differs
/// from the last committed row above it. An uncommitted row starts none and
/// ends none (blame-01: line 4 changed, line 5 carries no label).
pub(super) fn chunk_head(lines: &[weep_git::BlameLine], row: usize) -> bool {
    let Some(line) = lines.get(row) else {
        return false;
    };
    if line.uncommitted {
        return false;
    }
    lines[..row]
        .iter()
        .rev()
        .find(|l| !l.uncommitted)
        .is_none_or(|prev| prev.short_id != line.short_id)
}

/// The bar's colour for an uncommitted row: its line status's.
pub(super) fn uncommitted_color(kind: Option<weep_git::HunkKind>, theme: &Theme) -> Hsla {
    match kind {
        Some(weep_git::HunkKind::Modified) => theme.git_modified_bg,
        Some(weep_git::HunkKind::Deleted) => theme.git_deleted_bg,
        _ => theme.git_added_bg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tui_words_fit_their_cells() {
        assert_eq!(fit_author("Probe", 16), "Probe");
        assert_eq!(fit_author("A Very Long Author Name", 8), "A Very …");
        assert_eq!(fit_author("", 4), "");
        assert_eq!(pad_date("Jan 1", 12), "       Jan 1");
        assert_eq!(pad_date("16:21", 5), "16:21");
    }

    #[test]
    fn uncommitted_rows_do_not_split_a_chunk() {
        let line = |id: &str, uncommitted: bool| weep_git::BlameLine {
            short_id: id.into(),
            author: "Probe".into(),
            date: "2026-01-01T00:00".into(),
            tz: "+0000".into(),
            summary: String::new(),
            uncommitted,
            time: 0,
        };
        let lines = [
            line("a", false),
            line("a", false),
            line("0000000", true),
            line("a", false),
            line("b", false),
            line("0000000", true),
            line("a", false),
        ];
        let heads: Vec<usize> = (0..lines.len())
            .filter(|&r| chunk_head(&lines, r))
            .collect();
        assert_eq!(heads, [0, 4, 6]);
        assert!(!chunk_head(&lines, 99));
    }

    #[test]
    fn bars_fade_by_age() {
        let base = Hsla {
            h: 0.1,
            s: 0.8,
            l: 0.3,
            a: 1.,
        };
        assert_eq!(bar_color(base, 0, 330., 0.25).a, 1.);
        assert_eq!(bar_color(base, 400 * 86_400, 330., 0.25).a, 0.25);
        assert_eq!(bar_color(base, 400 * 86_400, 330., 0.25).h, 0.1);
    }
}
