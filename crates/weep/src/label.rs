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
        let mut wrapper = cx
            .text_system()
            .line_wrapper(layout.style.font(), layout.font_size);
        let (text, runs) = wrapper.truncate_line(
            self.text.clone(),
            room,
            "…",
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
}
