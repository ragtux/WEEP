//! A file's links (`textDocument/documentLink`): a style sheet's
//! `@import`, an HTML file's `href` and `src`, a schema's address in a
//! JSON file. Go to declaration on one opens what it names (the web pack,
//! `docs/web/markup.md`): a file of the disk in the editor, anything else
//! handed to the system only on that key, never fetched.

use lsp_types::{DocumentLink, Url};
use lsp_types::{DocumentLinkParams, Position, Range, ServerCapabilities, TextDocumentIdentifier};
use serde_json::Value;
use std::path::PathBuf;

pub use lsp_types::request::DocumentLinkRequest;

/// Whether the server answers `textDocument/documentLink`.
pub fn provided(capabilities: &ServerCapabilities) -> bool {
    capabilities.document_link_provider.is_some()
}

pub fn params(uri: Url) -> DocumentLinkParams {
    DocumentLinkParams {
        text_document: TextDocumentIdentifier { uri },
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    }
}

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A file, with the 0-based line and column a `#L10,4` fragment names
    /// (VS Code's form; the JSON server links a `$ref` so).
    File(PathBuf, Option<(u32, u32)>),
    /// Any other address, as written.
    Address(String),
}

/// One link: where it is written and where it leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub range: Range,
    pub target: Target,
}

/// An answer's links that have a target, in document order.
pub fn links(answer: &Value) -> Vec<Link> {
    let found: Vec<DocumentLink> = serde_json::from_value(answer.clone()).unwrap_or_default();
    let mut out: Vec<Link> = found
        .into_iter()
        .filter_map(|l| {
            Some(Link {
                range: l.range,
                target: target(&l.target?),
            })
        })
        .collect();
    out.sort_by_key(|l| (l.range.start.line, l.range.start.character));
    out
}

fn target(url: &Url) -> Target {
    let Some(path) = crate::path(url) else {
        return Target::Address(url.to_string());
    };
    // `#L12` or `#L12,5` (also `#12`), 1-based.
    let place = url.fragment().and_then(|fragment| {
        let fragment = fragment.strip_prefix('L').unwrap_or(fragment);
        let mut parts = fragment.split(',');
        let line: u32 = parts.next()?.parse().ok()?;
        let column: u32 = parts.next().and_then(|c| c.parse().ok()).unwrap_or(1);
        Some((line.saturating_sub(1), column.saturating_sub(1)))
    });
    Target::File(path, place)
}

/// The link `position` is in (its end included: a caret after the last
/// char is still on it).
pub fn link_at(links: &[Link], position: Position) -> Option<&Link> {
    let key = |p: Position| (p.line, p.character);
    links
        .iter()
        .find(|l| key(l.range.start) <= key(position) && key(position) <= key(l.range.end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(line: u32, from: u32, to: u32) -> Value {
        json!({"start": {"line": line, "character": from}, "end": {"line": line, "character": to}})
    }

    #[test]
    fn a_link_leads_to_a_file_a_place_in_one_or_an_address() {
        let dir = std::env::temp_dir().join("weep-links");
        let file = crate::uri(&dir.join("style.css")).unwrap();
        let answer = json!([
            {"range": at(3, 29, 38), "target": "https://example.org/a.css?x=1"},
            {"range": at(1, 8, 19), "target": file},
            {"range": at(5, 0, 4), "target": format!("{file}#L12,5")},
            {"range": at(6, 0, 4), "target": format!("{file}#7")},
            {"range": at(7, 0, 4)},
        ]);
        let found = links(&answer);
        assert_eq!(found.len(), 4);
        assert_eq!(found[0].target, Target::File(dir.join("style.css"), None));
        assert_eq!(
            found[1].target,
            Target::Address("https://example.org/a.css?x=1".into())
        );
        assert_eq!(
            found[2].target,
            Target::File(dir.join("style.css"), Some((11, 4)))
        );
        assert_eq!(
            found[3].target,
            Target::File(dir.join("style.css"), Some((6, 0)))
        );
        // The caret's link: inside, at either end, not past it.
        let on = |line, character| {
            link_at(&found, Position::new(line, character)).map(|l| l.range.start.line)
        };
        assert_eq!(on(1, 8), Some(1));
        assert_eq!(on(1, 19), Some(1));
        assert_eq!(on(1, 20), None);
        assert_eq!(on(2, 10), None);
        assert!(links(&Value::Null).is_empty());
    }
}
