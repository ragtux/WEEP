//! The call hierarchy (`textDocument/prepareCallHierarchy`,
//! `callHierarchy/incomingCalls`, `callHierarchy/outgoingCalls`) as plain
//! data for WEEP's Call Hierarchy tool and the recursion mark.
//!
//! What rust-analyzer 2026-06-01 does, checked against it: it advertises
//! `callHierarchyProvider: true` (no client capability needed); prepare
//! answers the function at a position (on its name or a call of it; `[]`
//! elsewhere, a macro call included). Its items carry no `data`, so an item
//! built from a document symbol ([`item_for_symbol`]) is asked about as
//! well as a prepared one. Incoming calls list each caller with the call
//! sites inside it (`fromRanges`, in the caller's file); outgoing calls
//! list each callee with the sites in the asked function's file. A
//! function that calls itself is among its own callers and callees.

use crate::edits::LineIndex;
use crate::position::Encoding;
use lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyIncomingCallsParams, CallHierarchyItem,
    CallHierarchyOutgoingCall, CallHierarchyOutgoingCallsParams, CallHierarchyPrepareParams,
    DocumentSymbol, PartialResultParams, Position, Range, ServerCapabilities, SymbolKind,
    TextDocumentIdentifier, TextDocumentPositionParams, Url, WorkDoneProgressParams,
};
use std::path::PathBuf;

pub use lsp_types::request::{
    CallHierarchyIncomingCalls, CallHierarchyOutgoingCalls, CallHierarchyPrepare,
};

/// Whether the server answers the call hierarchy requests.
pub fn provided(capabilities: &ServerCapabilities) -> bool {
    use lsp_types::CallHierarchyServerCapability as C;
    match &capabilities.call_hierarchy_provider {
        Some(C::Simple(b)) => *b,
        Some(C::Options(_)) => true,
        None => false,
    }
}

/// A function or method in the hierarchy.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub kind: SymbolKind,
    /// The signature (`fn fact(n: u64) -> u64`).
    pub detail: Option<String>,
    pub uri: Url,
    pub path: Option<PathBuf>,
    /// The whole item.
    pub range: Range,
    /// Its name: where to jump.
    pub selection: Range,
    /// The server's item, to ask for the next level with.
    pub raw: CallHierarchyItem,
}

impl Item {
    pub fn new(raw: CallHierarchyItem) -> Item {
        Item {
            name: raw.name.clone(),
            kind: raw.kind,
            detail: raw.detail.clone(),
            path: crate::path(&raw.uri),
            uri: raw.uri.clone(),
            range: raw.range,
            selection: raw.selection_range,
            raw,
        }
    }

    /// Whether `other` is the same function (the same name at the same
    /// place).
    pub fn same(&self, other: &Item) -> bool {
        self.uri == other.uri && self.selection == other.selection
    }
}

/// A caller (incoming) or a callee (outgoing) with the call sites.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub item: Item,
    /// The calls: in the caller's file for an incoming call, in the asked
    /// function's file for an outgoing one.
    pub sites: Vec<Range>,
}

pub fn prepare_params(uri: Url, position: Position) -> CallHierarchyPrepareParams {
    CallHierarchyPrepareParams {
        text_document_position_params: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri },
            position,
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
    }
}

pub fn incoming_params(item: &Item) -> CallHierarchyIncomingCallsParams {
    CallHierarchyIncomingCallsParams {
        item: item.raw.clone(),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

pub fn outgoing_params(item: &Item) -> CallHierarchyOutgoingCallsParams {
    CallHierarchyOutgoingCallsParams {
        item: item.raw.clone(),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

/// The items a prepare answered (none for `null`).
pub fn items(answer: &serde_json::Value) -> Vec<Item> {
    serde_json::from_value::<Option<Vec<CallHierarchyItem>>>(answer.clone())
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(Item::new)
        .collect()
}

/// The callers an incoming-calls request answered.
pub fn incoming(answer: &serde_json::Value) -> Vec<Call> {
    serde_json::from_value::<Option<Vec<CallHierarchyIncomingCall>>>(answer.clone())
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(|c| Call {
            item: Item::new(c.from),
            sites: c.from_ranges,
        })
        .collect()
}

/// The callees an outgoing-calls request answered.
pub fn outgoing(answer: &serde_json::Value) -> Vec<Call> {
    serde_json::from_value::<Option<Vec<CallHierarchyOutgoingCall>>>(answer.clone())
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(|c| Call {
            item: Item::new(c.to),
            sites: c.from_ranges,
        })
        .collect()
}

/// An item for a function or method of a document's symbols, asked about
/// without a prepare (one request less per function for the recursion
/// mark). `None` for a symbol that is not a function.
pub fn item_for_symbol(uri: &Url, symbol: &DocumentSymbol) -> Option<Item> {
    if !matches!(
        symbol.kind,
        SymbolKind::FUNCTION | SymbolKind::METHOD | SymbolKind::CONSTRUCTOR
    ) {
        return None;
    }
    Some(Item::new(CallHierarchyItem {
        name: symbol.name.clone(),
        kind: symbol.kind,
        tags: None,
        detail: symbol.detail.clone(),
        uri: uri.clone(),
        range: symbol.range,
        selection_range: symbol.selection_range,
        data: None,
    }))
}

/// Where `item` calls itself, from its outgoing calls: the recursion
/// mark's lines.
pub fn recursive_sites(item: &Item, outgoing: &[Call]) -> Vec<Range> {
    outgoing
        .iter()
        .filter(|c| c.item.same(item))
        .flat_map(|c| c.sites.iter().copied())
        .collect()
}

/// Call sites as char ranges of the text `index` holds (the file they are
/// in, see [`Call::sites`]).
pub fn spans(
    sites: &[Range],
    index: &LineIndex,
    encoding: Encoding,
) -> Vec<std::ops::Range<usize>> {
    sites.iter().map(|r| index.range(*r, encoding)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(l1: u32, c1: u32, l2: u32, c2: u32) -> serde_json::Value {
        json!({"start": {"line": l1, "character": c1}, "end": {"line": l2, "character": c2}})
    }

    #[test]
    fn answers_read_and_recursion_is_found() {
        // A file URI has no path on Windows without a drive.
        let main = if cfg!(windows) {
            "C:/w/src/main.rs"
        } else {
            "/w/src/main.rs"
        };
        let uri = format!("file:///{}", main.trim_start_matches('/'));
        let fact = json!({"name": "fact", "kind": 12, "detail": "fn fact(n: u64) -> u64",
            "uri": uri, "range": r(15, 0, 20, 1), "selectionRange": r(15, 3, 15, 7)});
        let helper = json!({"name": "helper", "kind": 12, "detail": "fn helper() -> u64",
            "uri": uri, "range": r(22, 0, 24, 1), "selectionRange": r(22, 3, 22, 9)});
        let prepared = items(&json!([fact]));
        assert_eq!(prepared.len(), 1);
        let item = &prepared[0];
        assert_eq!(item.detail.as_deref(), Some("fn fact(n: u64) -> u64"));
        assert_eq!(item.path.as_deref(), Some(std::path::Path::new(main)));
        let callers = incoming(&json!([
            {"from": fact, "fromRanges": [r(19, 8, 19, 12)]},
            {"from": helper, "fromRanges": [r(23, 4, 23, 8)]}
        ]));
        assert_eq!(callers[1].item.name, "helper");
        let callees = outgoing(&json!([{"to": fact, "fromRanges": [r(19, 8, 19, 12)]}]));
        let sites = recursive_sites(item, &callees);
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].start.line, 19);
        assert!(recursive_sites(&callers[1].item, &callees).is_empty());
        assert!(items(&serde_json::Value::Null).is_empty());
    }
}
