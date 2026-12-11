//! A one-line label that ends in an ellipsis only when its box is narrower
//! than its text.
//!
//! gpui's own `truncate()` decides by adding up single glyph advances
//! (`LineWrapper::truncate_line`), while a text's box is sized by the shaped
//! line. Kerning makes the shaped line the narrower one ("_v", "y."), so a
//! label in a box sized to its own text lost its end with room to spare:
//! `diff_vi…` in the Files tree and in the Search tool's rows. `fitted`
//! compares the shaped line with the box instead, and asks gpui's truncator
//! only once the text really does not fit.
//!
//! A box that takes the room left in its row (`flex_1`) is safe with
//! `truncate()`; a box as wide as its text takes `fitted`:
//! `div().min_w_0().overflow_hidden().child(fitted(text))`.

use gpui::{
    px, size, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, HighlightStyle,
    InspectorElementId, IntoElement, LayoutId, Pixels, ShapedLine, SharedString, Style, TextAlign,
    TextRun, TextStyle, TruncateFrom, Window,
};
use std::ops::Range;

/// What a box may lack of its text's width before the text counts as cut:
/// layout rounds a box's edges to device pixels.
const SLACK: f32 = 1.;

pub struct Fitted {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    ellipsis: &'static str,
    vanishing: bool,
    middle: bool,
}

/// `text` on one line in the text style it is laid out in.
pub fn fitted(text: impl Into<SharedString>) -> Fitted {
    let text: SharedString = text.into();
    let text = if text.contains('\n') {
        text.replace('\n', " ").into()
    } else {
        text
    };
    Fitted {
        text,
        highlights: Vec::new(),
        ellipsis: "…",
        vanishing: false,
        middle: false,
    }
}

impl Fitted {
    /// Styles over byte ranges of the text, in order and apart, as
    /// `StyledText::with_highlights` takes them.
    pub fn highlights(
        mut self,
        highlights: impl IntoIterator<Item = (Range<usize>, HighlightStyle)>,
    ) -> Self {
        self.highlights = highlights.into_iter().collect();
        self
    }

    /// What a cut text ends in, "…" unless set (Fleet's empty pane cuts
    /// with "...").
    pub fn ellipsis(mut self, ellipsis: &'static str) -> Self {
        self.ellipsis = ellipsis;
        self
    }

    /// Nothing painted when not even the first character and the ellipsis
    /// fit, as Fleet's empty pane tiles go blank in a narrow island.
    pub fn vanishing(mut self) -> Self {
        self.vanishing = true;
        self
    }
}

impl Fitted {
    /// Cut in the middle instead of at the end, as Fleet shortens a path
    /// ("~/bstore2/r...rc/client.rs"): the start and the end kept equally
    /// wide, the ellipsis between them. The highlights go with a cut.
    pub fn middle(mut self) -> Self {
        self.middle = true;
        self
    }
}

/// Where a text cut in its middle keeps its start (`..head`) and its end
/// (`tail..`), each at most `half` wide: `x` is the shaped line's x at a
/// byte index, `total` its width.
fn middle_cut(text: &str, x: impl Fn(usize) -> f32, total: f32, half: f32) -> (usize, usize) {
    let mut head = 0;
    for (ix, c) in text.char_indices() {
        let end = ix + c.len_utf8();
        if x(end) > half {
            break;
        }
        head = end;
    }
    let mut tail = text.len();
    for (ix, _) in text.char_indices().rev() {
        if ix < head || total - x(ix) > half {
            break;
        }
        tail = ix;
    }
    (head, tail)
}

/// Whether a cut text shows at all: a vanishing one needs room for its
/// first character and the ellipsis (`least`), with the label's slack.
fn shows(vanishing: bool, room: f32, least: f32) -> bool {
    !vanishing || room + SLACK >= least
}

pub struct FittedLayout {
    line: ShapedLine,
    runs: Vec<TextRun>,
    style: TextStyle,
    font_size: Pixels,
    line_height: Pixels,
}

fn runs(
    len: usize,
    style: &TextStyle,
    highlights: &[(Range<usize>, HighlightStyle)],
) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut at = 0;
    for (range, highlight) in highlights {
        let (start, end) = (range.start.min(len), range.end.min(len));
        if start < at || end <= start {
            continue;
        }
        if at < start {
            runs.push(style.to_run(start - at));
        }
        runs.push(style.clone().highlight(*highlight).to_run(end - start));
        at = end;
    }
    if at < len {
        runs.push(style.to_run(len - at));
    }
    runs
}

impl IntoElement for Fitted {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Fitted {
    type RequestLayoutState = FittedLayout;
    type PrepaintState = ();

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
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height_in_pixels(window.rem_size());
        let runs = runs(self.text.len(), &style, &self.highlights);
        let line = window
            .text_system()
            .shape_line(self.text.clone(), font_size, &runs, None);
        let width = line.width.ceil();
        let id = window.request_measured_layout(Style::default(), move |known, available, _, _| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(room) => width.min(room),
                _ => width,
            });
            size(width, line_height)
        });
        (
            id,
            FittedLayout {
                line,
                runs,
                style,
                font_size,
                line_height,
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let room = bounds.size.width;
        if layout.line.width <= room + px(SLACK) {
            let _ = layout.line.paint(
                bounds.origin,
                layout.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
            return;
        }
        if self.vanishing {
            let first = self.text.chars().next().map_or(0, char::len_utf8);
            let least: SharedString = format!("{}{}", &self.text[..first], self.ellipsis).into();
            let runs = runs(least.len(), &layout.style, &[]);
            let least = window
                .text_system()
                .shape_line(least, layout.font_size, &runs, None)
                .width;
            if !shows(true, f32::from(room), f32::from(least)) {
                return;
            }
        }
        if self.middle {
            let ellipsis = window
                .text_system()
                .shape_line(
                    self.ellipsis.into(),
                    layout.font_size,
                    &runs(self.ellipsis.len(), &layout.style, &[]),
                    None,
                )
                .width;
            let half = (f32::from(room) - f32::from(ellipsis)) / 2.;
            let line = &layout.line;
            let (head, tail) = middle_cut(
                &self.text,
                |ix| f32::from(line.x_for_index(ix)),
                f32::from(line.width),
                half,
            );
            let text: SharedString = format!(
                "{}{}{}",
                &self.text[..head],
                self.ellipsis,
                &self.text[tail..]
            )
            .into();
            let runs = runs(text.len(), &layout.style, &[]);
            let line = window
                .text_system()
                .shape_line(text, layout.font_size, &runs, None);
            let _ = line.paint(
                bounds.origin,
                layout.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
            return;
        }
        let mut wrapper = cx
            .text_system()
            .line_wrapper(layout.style.font(), layout.font_size);
        let (text, runs) = wrapper.truncate_line(
            self.text.clone(),
            room,
            self.ellipsis,
            &layout.runs,
            TruncateFrom::End,
        );
        let line = window
            .text_system()
            .shape_line(text, layout.font_size, &runs, None);
        let _ = line.paint(
            bounds.origin,
            layout.line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_cover_the_text_once() {
        let style = TextStyle::default();
        let bold = HighlightStyle {
            font_weight: Some(gpui::FontWeight::BOLD),
            ..Default::default()
        };
        let lens = |h: &[(Range<usize>, HighlightStyle)]| {
            runs(10, &style, h)
                .iter()
                .map(|r| r.len)
                .collect::<Vec<_>>()
        };
        assert_eq!(lens(&[]), [10]);
        assert_eq!(lens(&[(2..5, bold)]), [2, 3, 5]);
        assert_eq!(lens(&[(0..10, bold)]), [10]);
        // Past the end, empty or overlapping ranges leave no gap and no excess.
        assert_eq!(lens(&[(8..14, bold)]), [8, 2]);
        assert_eq!(lens(&[(3..3, bold), (2..6, bold), (4..7, bold)]), [2, 4, 4]);
    }

    #[test]
    fn a_middle_cut_keeps_both_ends_equally_wide() {
        // Ten wide a byte, as a monospace line.
        fn cut(text: &str, half: f32) -> (&str, &str) {
            let (head, tail) =
                middle_cut(text, |ix| ix as f32 * 10., text.len() as f32 * 10., half);
            (&text[..head], &text[tail..])
        }
        assert_eq!(cut("~/bstore2/README.md", 30.), ("~/b", ".md"));
        assert_eq!(cut("~/bstore2/README.md", 35.), ("~/b", ".md"));
        assert_eq!(cut("~/bstore2/README.md", 5.), ("", ""));
        assert_eq!(cut("abcdef", 30.), ("abc", "def"));
        // Never the same character twice.
        assert_eq!(cut("abcde", 30.), ("abc", "de"));
        // Two-byte characters cut at their boundaries.
        let (head, tail) = middle_cut("ñaña", |ix| ix as f32 * 10., 60., 25.);
        assert_eq!((head, tail), (2, 5));
    }

    #[test]
    fn a_vanishing_label_needs_its_first_char_and_the_ellipsis() {
        assert!(shows(false, 0., 20.));
        assert!(shows(true, 19., 20.));
        assert!(!shows(true, 18.9, 20.));
        assert!(shows(true, 30., 20.));
    }
}
