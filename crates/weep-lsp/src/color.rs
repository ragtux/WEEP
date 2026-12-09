//! The colours a server finds in a file (`textDocument/documentColor`):
//! the CSS server's in a style sheet and in a `<style>` (the HTML server
//! answers for those), a colour value anywhere a server knows one. The
//! editor draws each as a swatch before its text (the web pack,
//! `docs/web/markup.md`).

use lsp_types::{DocumentColorParams, Range, ServerCapabilities, TextDocumentIdentifier, Url};
use serde_json::Value;

pub use lsp_types::request::DocumentColor;

/// Whether the server answers `textDocument/documentColor`.
pub fn provided(capabilities: &ServerCapabilities) -> bool {
    !matches!(
        capabilities.color_provider,
        None | Some(lsp_types::ColorProviderCapability::Simple(false))
    )
}

pub fn params(uri: Url) -> DocumentColorParams {
    DocumentColorParams {
        text_document: TextDocumentIdentifier { uri },
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    }
}

/// One colour in the text: where it is written and what it is, as red,
/// green, blue and alpha bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swatch {
    pub range: Range,
    pub rgba: [u8; 4],
}

impl Swatch {
    /// `#rrggbb`, or `#rrggbbaa` when it is not opaque.
    pub fn hex(&self) -> String {
        let [r, g, b, a] = self.rgba;
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }
}

/// An answer's colours in document order. A component outside 0 to 1, or
/// not a number, is brought into it; an entry without a range is left out.
pub fn swatches(answer: &Value) -> Vec<Swatch> {
    let byte = |color: &Value, key: &str| -> u8 {
        let part = color.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let part = if part.is_nan() { 0.0 } else { part };
        (part.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    let mut out: Vec<Swatch> = answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let range: Range = serde_json::from_value(item.get("range")?.clone()).ok()?;
            let color = item.get("color")?;
            Some(Swatch {
                range,
                rgba: [
                    byte(color, "red"),
                    byte(color, "green"),
                    byte(color, "blue"),
                    byte(color, "alpha"),
                ],
            })
        })
        .collect();
    out.sort_by_key(|s| (s.range.start.line, s.range.start.character));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answers_colours_are_bytes_in_document_order() {
        let at = |line: u32, from: u32, to: u32| json!({"start": {"line": line, "character": from}, "end": {"line": line, "character": to}});
        let answer = json!([
            {"range": at(2, 4, 11), "color": {"red": 0.2, "green": 0.4, "blue": 0.8, "alpha": 1}},
            {"range": at(0, 0, 3), "color": {"red": 1, "green": 0, "blue": 0, "alpha": 0.5}},
            {"range": at(3, 0, 1), "color": {"red": 7, "green": -1, "blue": "x"}},
            {"color": {"red": 1, "green": 1, "blue": 1, "alpha": 1}},
        ]);
        let found = swatches(&answer);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].rgba, [255, 0, 0, 128]);
        assert_eq!(found[0].hex(), "#ff000080");
        assert_eq!(
            (found[1].range.start.line, found[1].rgba),
            (2, [51, 102, 204, 255])
        );
        assert_eq!(found[1].hex(), "#3366cc");
        // Out of range, missing and wrong parts.
        assert_eq!(found[2].rgba, [255, 0, 0, 0]);
        assert!(swatches(&Value::Null).is_empty());
    }
}
