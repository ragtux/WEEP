//! Implementation relations for the gutter: which traits, trait items and
//! types of a file are implemented somewhere ("is implemented"), and which
//! items of trait impls implement a trait item ("implements"), each with
//! the places to jump to.
//!
//! The source, after trying each candidate on rust-analyzer 2026-06-01:
//!
//! - The file's outline (`textDocument/documentSymbol`, nested because the
//!   client declares `hierarchicalDocumentSymbolSupport`) gives the
//!   candidates with their names' ranges: traits (`INTERFACE`) and their
//!   items, structs and enums, and impl blocks (`OBJECT`, named
//!   `impl Shape for Square`) with their items. One request per file.
//! - `textDocument/implementation` on the name of a trait, a trait item or
//!   a type answers where it is implemented: the impl blocks' self types
//!   for a trait or a type, the implementing items' names for a trait item
//!   (`[]` for a default method nobody overrides, and anywhere but on the
//!   name: the `trait` or `fn` keyword answers `[]`).
//! - `textDocument/declaration` on an impl item's name answers the trait
//!   item it implements; on an item of an inherent impl it answers the item
//!   itself, which [`mark`] reads as no mark.
//! - The code lenses cover traits and types only ("1 implementation", one
//!   lens request and a resolve per lens), so they save nothing: a lens
//!   resolve is a request as an implementation request is.
//!
//! So a file costs one outline request and one request per candidate.
//! Recursion: [`crate::hierarchy::recursive_sites`] from the outgoing
//! calls of an item built from the outline (one request per function); a
//! tree-sitter scan in the app for a call of the function's own name would
//! be cheaper but cannot tell `self.f()` of another type, or a shadowed
//! name, from recursion.

use lsp_types::{
    DocumentSymbol, GotoDefinitionParams, GotoDefinitionResponse, Location, PartialResultParams,
    Range, SymbolKind, TextDocumentIdentifier, TextDocumentPositionParams, Url,
    WorkDoneProgressParams,
};

pub use lsp_types::request::{DocumentSymbolRequest, GotoDeclaration, GotoImplementation};

/// What a candidate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Trait,
    /// A method, constant or type of a trait.
    TraitItem,
    /// A struct, enum or union.
    Type,
    /// An item of a trait impl (`impl Shape for Square { fn area ... }`).
    ImplItem,
}

/// What to ask about a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// `textDocument/implementation` ([`GotoImplementation`]).
    Implementation,
    /// `textDocument/declaration` ([`GotoDeclaration`]).
    Declaration,
}

/// One thing in the file that may get a mark.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub subject: Subject,
    pub name: String,
    /// The whole item.
    pub range: Range,
    /// Its name: the mark's line, and the position asked about.
    pub selection: Range,
}

impl Target {
    pub fn ask(&self) -> Ask {
        match self.subject {
            Subject::ImplItem => Ask::Declaration,
            _ => Ask::Implementation,
        }
    }

    /// The request's params, for [`GotoImplementation`] or
    /// [`GotoDeclaration`] as [`Target::ask`] says.
    pub fn params(&self, uri: &Url) -> GotoDefinitionParams {
        GotoDefinitionParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position: self.selection.start,
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        }
    }
}

/// A gutter mark.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: MarkKind,
    /// The line's item.
    pub selection: Range,
    /// Where it is implemented, or what it implements.
    pub targets: Vec<Location>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// A trait, trait item or type with implementations.
    Implemented,
    /// An impl item implementing a trait item.
    Implements,
}

/// The nested outline a `textDocument/documentSymbol` answered; a flat one
/// (a server that ignored `hierarchicalDocumentSymbolSupport`) or `null`
/// gives none.
pub fn symbols(answer: &serde_json::Value) -> Vec<DocumentSymbol> {
    serde_json::from_value(answer.clone()).unwrap_or_default()
}

/// The candidates of an outline, in its order.
pub fn targets(symbols: &[DocumentSymbol]) -> Vec<Target> {
    let mut out = Vec::new();
    walk(symbols, None, &mut out);
    out
}

fn walk(symbols: &[DocumentSymbol], parent: Option<&DocumentSymbol>, out: &mut Vec<Target>) {
    for s in symbols {
        let subject = match parent.map(|p| p.kind) {
            Some(SymbolKind::INTERFACE) => Some(Subject::TraitItem),
            Some(SymbolKind::OBJECT) if parent.is_some_and(is_trait_impl) => {
                Some(Subject::ImplItem)
            }
            Some(SymbolKind::OBJECT) => None,
            _ => match s.kind {
                SymbolKind::INTERFACE => Some(Subject::Trait),
                SymbolKind::STRUCT | SymbolKind::ENUM => Some(Subject::Type),
                _ => None,
            },
        };
        if let Some(subject) = subject {
            out.push(Target {
                subject,
                name: s.name.clone(),
                range: s.range,
                selection: s.selection_range,
            });
        }
        if let Some(children) = &s.children {
            walk(children, Some(s), out);
        }
    }
}

/// Whether an impl block implements a trait (rust-analyzer names it
/// `impl Trait for Type`, an inherent one `impl Type`).
fn is_trait_impl(symbol: &DocumentSymbol) -> bool {
    symbol.name.starts_with("impl") && symbol.name.contains(" for ")
}

/// The locations a goto answer holds.
pub fn locations(answer: &serde_json::Value) -> Vec<Location> {
    match serde_json::from_value::<Option<GotoDefinitionResponse>>(answer.clone()) {
        Ok(Some(GotoDefinitionResponse::Scalar(l))) => vec![l],
        Ok(Some(GotoDefinitionResponse::Array(ls))) => ls,
        Ok(Some(GotoDefinitionResponse::Link(links))) => links
            .into_iter()
            .map(|l| Location {
                uri: l.target_uri,
                range: l.target_selection_range,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The mark for `target` of the file at `uri` from the answer to its
/// request, `None` when it gets none.
pub fn mark(target: &Target, uri: &Url, answer: &serde_json::Value) -> Option<Mark> {
    let targets: Vec<Location> = locations(answer)
        .into_iter()
        .filter(|l| !(l.uri == *uri && contains(&target.selection, &l.range)))
        .collect();
    if targets.is_empty() {
        return None;
    }
    Some(Mark {
        kind: match target.subject {
            Subject::ImplItem => MarkKind::Implements,
            _ => MarkKind::Implemented,
        },
        selection: target.selection,
        targets,
    })
}

fn contains(outer: &Range, inner: &Range) -> bool {
    let key = |p: lsp_types::Position| (p.line, p.character);
    key(outer.start) <= key(inner.start) && key(inner.end) <= key(outer.end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(l1: u32, c1: u32, l2: u32, c2: u32) -> serde_json::Value {
        json!({"start": {"line": l1, "character": c1}, "end": {"line": l2, "character": c2}})
    }

    /// rust-analyzer 2026-06-01's outline of a trait, a struct, a trait
    /// impl, an inherent impl and a function.
    fn outline() -> serde_json::Value {
        json!([
            {"name": "Shape", "kind": 11, "range": r(0, 0, 5, 1), "selectionRange": r(0, 6, 0, 11),
             "children": [
                {"name": "area", "detail": "fn(&self) -> f64", "kind": 6, "range": r(1, 4, 1, 26), "selectionRange": r(1, 7, 1, 11)},
                {"name": "name", "detail": "fn(&self) -> String", "kind": 6, "range": r(2, 4, 4, 5), "selectionRange": r(2, 7, 2, 11)}]},
            {"name": "Square", "kind": 23, "range": r(7, 0, 7, 19), "selectionRange": r(7, 7, 7, 13)},
            {"name": "impl Shape for Square", "kind": 19, "range": r(9, 0, 13, 1), "selectionRange": r(9, 15, 9, 21),
             "children": [
                {"name": "area", "kind": 6, "range": r(10, 4, 12, 5), "selectionRange": r(10, 7, 10, 11)}]},
            {"name": "impl Square", "kind": 19, "range": r(14, 0, 16, 1), "selectionRange": r(14, 5, 14, 11),
             "children": [
                {"name": "side", "kind": 6, "range": r(15, 4, 15, 30), "selectionRange": r(15, 7, 15, 11)}]},
            {"name": "fact", "kind": 12, "range": r(18, 0, 20, 1), "selectionRange": r(18, 3, 18, 7)}
        ])
    }

    #[test]
    fn candidates_come_from_the_outline() {
        let found = targets(&symbols(&outline()));
        let seen: Vec<(Subject, &str, u32)> = found
            .iter()
            .map(|t| (t.subject, t.name.as_str(), t.selection.start.line))
            .collect();
        assert_eq!(
            seen,
            [
                (Subject::Trait, "Shape", 0),
                (Subject::TraitItem, "area", 1),
                (Subject::TraitItem, "name", 2),
                (Subject::Type, "Square", 7),
                (Subject::ImplItem, "area", 10),
            ]
        );
        assert_eq!(found[4].ask(), Ask::Declaration);
        assert_eq!(found[0].ask(), Ask::Implementation);
        assert_eq!(
            found[1]
                .params(&"file:///a.rs".parse().unwrap())
                .text_document_position_params
                .position,
            lsp_types::Position::new(1, 7)
        );
        // A flat answer gives no outline.
        assert!(symbols(&json!([{"name": "x", "kind": 12, "location":
            {"uri": "file:///a.rs", "range": r(0, 0, 0, 1)}}]))
        .is_empty());
    }

    #[test]
    fn marks_leave_out_the_item_itself() {
        let uri: Url = "file:///w/src/main.rs".parse().unwrap();
        let all = targets(&symbols(&outline()));
        let area = &all[1];
        let got = mark(
            area,
            &uri,
            &json!([{"uri": uri, "range": r(10, 7, 10, 11)}]),
        )
        .unwrap();
        assert_eq!(got.kind, MarkKind::Implemented);
        assert_eq!(got.targets[0].range.start.line, 10);
        assert_eq!(mark(&all[2], &uri, &json!([])), None);
        let impl_area = &all[4];
        let got = mark(
            impl_area,
            &uri,
            &json!([{"uri": uri, "range": r(1, 7, 1, 11)}]),
        )
        .unwrap();
        assert_eq!(got.kind, MarkKind::Implements);
        // An item whose declaration is itself.
        assert_eq!(
            mark(
                impl_area,
                &uri,
                &json!([{"uri": uri, "range": r(10, 7, 10, 11)}])
            ),
            None
        );
        assert_eq!(mark(impl_area, &uri, &serde_json::Value::Null), None);
    }
}
