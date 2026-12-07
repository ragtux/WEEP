//! Implementation relations for the gutter: which types and members of a
//! file are implemented or overridden somewhere, and which members
//! implement or override another's, each with the places to jump to.
//!
//! M12: for any server. The candidates come from the file's syntax tree
//! (`weep_syntax::relations`, per grammar), not from a server's outline, so
//! nothing here reads a server's way of naming things; each is asked of
//! the first server of the file that says it answers the method:
//!
//! - `textDocument/implementation` on the name of a type or of a member
//!   answers where it is implemented or overridden (the mark "is
//!   implemented"). Checked on rust-analyzer 2026-06-01: the impl blocks'
//!   self types for a trait or a type, the implementing items' names for a
//!   trait item, `[]` for a default method nobody overrides and anywhere
//!   but on the name. Checked on vtsls 0.3.0 (`web.rs`): the implementing
//!   and extending classes for an interface or a class, the members of
//!   those for a member; a class's own member is among the answers and
//!   [`mark`] leaves it out.
//! - What a member implements or overrides (the mark "implements") has no
//!   request of its own in the protocol. A grammar's row says which of
//!   two ways its language goes ([`Ask`]): `textDocument/declaration` on
//!   the member's name where that answers the implemented member (Rust: on
//!   an item of an inherent impl it answers the item itself, which
//!   [`mark`] reads as no mark), or the type hierarchy's supertypes of the
//!   member's type, walked upwards ([`Ancestors`]), and the member of the
//!   same name in the nearest of them, found by the caller in that type's
//!   text ([`nearest`]).
//!
//! So a file costs one request per candidate, and one supertypes request
//! per ancestor of each type that inherits. Recursion:
//! [`crate::hierarchy::recursive_sites`] from the outgoing calls of an item
//! built from a server's outline ([`symbols`]), one request per function;
//! that an item not prepared by the server is answered is rust-analyzer's
//! (its items carry no `data`), so the app asks it only behind that
//! server's row.

use crate::hierarchy::Item;
use lsp_types::{
    DocumentSymbol, GotoDefinitionParams, GotoDefinitionResponse, Location, PartialResultParams,
    Range, TextDocumentIdentifier, TextDocumentPositionParams, Url, WorkDoneProgressParams,
};
use std::collections::VecDeque;

pub use lsp_types::request::{DocumentSymbolRequest, GotoDeclaration, GotoImplementation};

/// What a candidate is (`weep_syntax::relations::Role`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    /// A type others may implement or extend.
    Type,
    /// A member of such a type.
    Member,
    /// A member of a type that implements or extends another.
    Inheriting,
}

/// What to ask about a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// `textDocument/implementation` ([`GotoImplementation`]).
    Implementation,
    /// `textDocument/declaration` ([`GotoDeclaration`]).
    Declaration,
    /// The type hierarchy's supertypes of the member's type
    /// ([`Ancestors`]).
    Supertypes,
}

/// One thing in the file that may get a mark.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub subject: Subject,
    pub name: String,
    /// Its name: the mark's line, and the position asked about.
    pub selection: Range,
    /// Whether it has a body a subtype replaces: it is then overridden
    /// where another is implemented.
    pub concrete: bool,
}

impl Target {
    /// The params of [`GotoImplementation`] or [`GotoDeclaration`] at the
    /// name.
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
    /// A type or a member without a body of its own, with implementations.
    Implemented,
    /// A type or a member with a body, extended or overridden somewhere.
    Overridden,
    /// A member implementing another type's.
    Implements,
    /// A member replacing another type's, which has a body.
    Overrides,
}

/// The nested outline a `textDocument/documentSymbol` answered; a flat one
/// (a server that ignored `hierarchicalDocumentSymbolSupport`) or `null`
/// gives none.
pub fn symbols(answer: &serde_json::Value) -> Vec<DocumentSymbol> {
    serde_json::from_value(answer.clone()).unwrap_or_default()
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
/// implementation or declaration request, `None` when it gets none: the
/// answers but the target itself (a server may answer a whole declaration
/// holding the name, or the name).
pub fn mark(target: &Target, uri: &Url, answer: &serde_json::Value) -> Option<Mark> {
    let targets: Vec<Location> = locations(answer)
        .into_iter()
        .filter(|l| {
            !(l.uri == *uri
                && (contains(&target.selection, &l.range) || contains(&l.range, &target.selection)))
        })
        .collect();
    if targets.is_empty() {
        return None;
    }
    Some(Mark {
        kind: match (target.subject, target.concrete) {
            (Subject::Inheriting, _) => MarkKind::Implements,
            (_, true) => MarkKind::Overridden,
            (_, false) => MarkKind::Implemented,
        },
        selection: target.selection,
        targets,
    })
}

/// The mark of an inheriting member whose implemented or overridden member
/// was found at `location` ([`nearest`]); `concrete` is that member's.
pub fn inherited_mark(target: &Target, found: &Super) -> Mark {
    Mark {
        kind: if found.concrete {
            MarkKind::Overrides
        } else {
            MarkKind::Implements
        },
        selection: target.selection,
        targets: vec![found.location.clone()],
    }
}

fn contains(outer: &Range, inner: &Range) -> bool {
    let key = |p: lsp_types::Position| (p.line, p.character);
    key(outer.start) <= key(inner.start) && key(inner.end) <= key(outer.end)
}

/// Supertypes asked about at most, per type (a hierarchy deeper or wider
/// than this is cut; an estimate).
pub const MAX_ANCESTORS: usize = 24;

/// The supertypes of a type, all the way up, asked level by level:
/// [`Ancestors::next_type`] is the type to ask `typeHierarchy/supertypes` about,
/// [`Ancestors::answered`] takes the answer. Nearest first; a type reached
/// twice (a diamond, or a server's cycle) is kept once.
#[derive(Clone, Debug)]
pub struct Ancestors {
    start: Item,
    queue: VecDeque<Item>,
    found: Vec<Item>,
}

impl Ancestors {
    pub fn new(start: Item) -> Ancestors {
        Ancestors {
            queue: VecDeque::from([start.clone()]),
            start,
            found: Vec::new(),
        }
    }

    /// The next type whose supertypes are to be asked; `None` when all
    /// are known.
    pub fn next_type(&mut self) -> Option<Item> {
        self.queue.pop_front()
    }

    /// The supertypes of the type [`Ancestors::next_type`] gave.
    pub fn answered(&mut self, supertypes: Vec<Item>) {
        for item in supertypes {
            if self.found.len() >= MAX_ANCESTORS {
                self.queue.clear();
                return;
            }
            if item.same(&self.start) || self.found.iter().any(|f| f.same(&item)) {
                continue;
            }
            self.found.push(item.clone());
            self.queue.push_back(item);
        }
    }

    /// The supertypes found, nearest first.
    pub fn found(self) -> Vec<Item> {
        self.found
    }
}

/// The member a subtype's member implements or overrides.
#[derive(Clone, Debug, PartialEq)]
pub struct Super {
    /// Its name.
    pub location: Location,
    /// Whether it has a body (the subtype's member then overrides it).
    pub concrete: bool,
}

/// The member in the nearest of `ancestors` (nearest first) that has one:
/// `member` looks in one type's text for the member's name.
pub fn nearest(ancestors: &[Item], member: impl FnMut(&Item) -> Option<Super>) -> Option<Super> {
    ancestors.iter().find_map(member)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(l1: u32, c1: u32, l2: u32, c2: u32) -> serde_json::Value {
        json!({"start": {"line": l1, "character": c1}, "end": {"line": l2, "character": c2}})
    }

    fn range(l1: u32, c1: u32, l2: u32, c2: u32) -> Range {
        serde_json::from_value(r(l1, c1, l2, c2)).unwrap()
    }

    fn target(subject: Subject, name: &str, selection: Range, concrete: bool) -> Target {
        Target {
            subject,
            name: name.into(),
            selection,
            concrete,
        }
    }

    #[test]
    fn marks_leave_out_the_item_itself() {
        let uri: Url = "file:///w/src/main.rs".parse().unwrap();
        let area = target(Subject::Member, "area", range(1, 7, 1, 11), false);
        assert_eq!(
            area.params(&uri).text_document_position_params.position,
            lsp_types::Position::new(1, 7)
        );
        let got = mark(
            &area,
            &uri,
            &json!([{"uri": uri, "range": r(10, 7, 10, 11)}]),
        )
        .unwrap();
        assert_eq!(got.kind, MarkKind::Implemented);
        assert_eq!(got.targets[0].range.start.line, 10);
        assert_eq!(mark(&area, &uri, &json!([])), None);
        let impl_area = target(Subject::Inheriting, "area", range(10, 7, 10, 11), false);
        let got = mark(
            &impl_area,
            &uri,
            &json!([{"uri": uri, "range": r(1, 7, 1, 11)}]),
        )
        .unwrap();
        assert_eq!(got.kind, MarkKind::Implements);
        // An item whose declaration is itself.
        assert_eq!(
            mark(
                &impl_area,
                &uri,
                &json!([{"uri": uri, "range": r(10, 7, 10, 11)}])
            ),
            None
        );
        assert_eq!(mark(&impl_area, &uri, &serde_json::Value::Null), None);
        // A member with a body is overridden; the server's answer holding
        // the member itself (its whole declaration, as a link's target
        // may be) is not an override of it.
        let describe = target(Subject::Member, "describe", range(7, 2, 7, 10), true);
        let got = mark(
            &describe,
            &uri,
            &json!([{"uri": uri, "range": r(7, 2, 7, 40)},
                {"uri": "file:///w/src/other.ts", "range": r(7, 2, 7, 10)}]),
        )
        .unwrap();
        assert_eq!(got.kind, MarkKind::Overridden);
        assert_eq!(got.targets.len(), 1);
        // A flat outline gives none.
        assert!(symbols(&json!([{"name": "x", "kind": 12, "location":
            {"uri": "file:///a.rs", "range": r(0, 0, 0, 1)}}]))
        .is_empty());
    }

    fn ty(name: &str, line: u32) -> Item {
        crate::hierarchy::types(&json!([{"name": name, "kind": 5, "uri": "file:///w/a.ts",
            "range": r(line, 0, line + 3, 1), "selectionRange": r(line, 6, line, 10)}]))
        .remove(0)
    }

    #[test]
    fn ancestors_are_walked_nearest_first_and_once() {
        let (square, base, shape, object) = (
            ty("Square", 20),
            ty("Base", 10),
            ty("Shape", 0),
            ty("Object", 40),
        );
        let mut walk = Ancestors::new(square.clone());
        assert_eq!(walk.next_type().unwrap().name, "Square");
        walk.answered(vec![base.clone(), shape.clone()]);
        assert_eq!(walk.next_type().unwrap().name, "Base");
        // Base implements Shape too (kept once), and a server's cycle back
        // to the start is not followed.
        walk.answered(vec![shape.clone(), object.clone(), square.clone()]);
        assert_eq!(walk.next_type().unwrap().name, "Shape");
        walk.answered(Vec::new());
        assert_eq!(walk.next_type().unwrap().name, "Object");
        walk.answered(Vec::new());
        assert!(walk.next_type().is_none());
        let found = walk.found();
        let names: Vec<&str> = found.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Base", "Shape", "Object"]);

        // The nearest ancestor with the member wins; its body says which
        // mark the subtype's member gets.
        let in_shape = |item: &Item| {
            (item.name != "Base").then(|| Super {
                location: Location {
                    uri: item.uri.clone(),
                    range: item.selection,
                },
                concrete: item.name == "Object",
            })
        };
        let got = nearest(&found, in_shape).unwrap();
        assert_eq!(got.location.range.start.line, 0);
        let area = target(Subject::Inheriting, "area", range(21, 2, 21, 6), true);
        let made = inherited_mark(&area, &got);
        assert_eq!(made.kind, MarkKind::Implements);
        assert_eq!(made.targets[0].range.start.line, 0);
        let concrete = Super {
            concrete: true,
            ..got
        };
        assert_eq!(inherited_mark(&area, &concrete).kind, MarkKind::Overrides);
        assert_eq!(nearest(&found, |_| None), None);

        // A hierarchy wider than the cap is cut.
        let mut walk = Ancestors::new(square);
        walk.next_type();
        walk.answered(
            (0..2 * MAX_ANCESTORS as u32)
                .map(|i| ty("T", 100 + 10 * i))
                .collect(),
        );
        assert_eq!(walk.found().len(), MAX_ANCESTORS);
    }
}
