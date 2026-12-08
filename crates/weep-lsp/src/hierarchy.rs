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
//!
//! M12: the type hierarchy (`textDocument/prepareTypeHierarchy`,
//! `typeHierarchy/supertypes`, `typeHierarchy/subtypes`) in the same
//! [`Item`], whose wire form is the call hierarchy's field for field. A
//! server says it answers with `typeHierarchyProvider`
//! ([`types_provided`], on the raw capabilities: `lsp_types` 0.95 has no
//! field for it) or by registering the prepare request; asked through
//! `Client::provides`. What the real servers do is in `web.rs`'s and
//! `client.rs`'s tests.

use crate::edits::LineIndex;
use crate::position::Encoding;
use lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyIncomingCallsParams, CallHierarchyItem,
    CallHierarchyOutgoingCall, CallHierarchyOutgoingCallsParams, CallHierarchyPrepareParams,
    DocumentSymbol, PartialResultParams, Position, Range, ServerCapabilities, SymbolKind,
    TextDocumentIdentifier, TextDocumentPositionParams, TypeHierarchyPrepareParams, Url,
    WorkDoneProgressParams,
};
use std::path::PathBuf;

pub use lsp_types::request::{
    CallHierarchyIncomingCalls, CallHierarchyOutgoingCalls, CallHierarchyPrepare,
    TypeHierarchyPrepare,
};

/// The params of `typeHierarchy/supertypes` and `typeHierarchy/subtypes`:
/// an item and the progress tokens, as the call hierarchy's are.
/// `lsp_types` 0.95 reads a type hierarchy item's `tags` as one tag where
/// the protocol has a list, so an item with tags would not read; its wire
/// form is otherwise the call hierarchy item's, which is used for both.
pub type TypeHierarchyParams = CallHierarchyIncomingCallsParams;

/// `typeHierarchy/supertypes`.
pub enum TypeHierarchySupertypes {}

impl lsp_types::request::Request for TypeHierarchySupertypes {
    type Params = TypeHierarchyParams;
    type Result = Option<Vec<CallHierarchyItem>>;
    const METHOD: &'static str = "typeHierarchy/supertypes";
}

/// `typeHierarchy/subtypes`.
pub enum TypeHierarchySubtypes {}

impl lsp_types::request::Request for TypeHierarchySubtypes {
    type Params = TypeHierarchyParams;
    type Result = Option<Vec<CallHierarchyItem>>;
    const METHOD: &'static str = "typeHierarchy/subtypes";
}

/// Whether the server answers the call hierarchy requests.
pub fn provided(capabilities: &ServerCapabilities) -> bool {
    use lsp_types::CallHierarchyServerCapability as C;
    match &capabilities.call_hierarchy_provider {
        Some(C::Simple(b)) => *b,
        Some(C::Options(_)) => true,
        None => false,
    }
}

/// Whether a server's capabilities, as `initialize` answered them, say it
/// answers the type hierarchy requests (`typeHierarchyProvider`: `true`
/// or its options).
pub fn types_provided(capabilities: &serde_json::Value) -> bool {
    match capabilities.get("typeHierarchyProvider") {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Object(_)) => true,
        _ => false,
    }
}

/// A function or method in the call hierarchy, a type in the type
/// hierarchy.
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
    /// The server's own fields, sent back when the next level is asked.
    pub tags: Option<Vec<lsp_types::SymbolTag>>,
    pub data: Option<serde_json::Value>,
}

impl Item {
    pub fn new(raw: CallHierarchyItem) -> Item {
        Item {
            name: raw.name,
            kind: raw.kind,
            detail: raw.detail,
            path: crate::path(&raw.uri),
            uri: raw.uri,
            range: raw.range,
            selection: raw.selection_range,
            tags: raw.tags,
            data: raw.data,
        }
    }

    /// The item as the requests send it, with what the server gave.
    pub fn call_item(&self) -> CallHierarchyItem {
        CallHierarchyItem {
            name: self.name.clone(),
            kind: self.kind,
            tags: self.tags.clone(),
            detail: self.detail.clone(),
            uri: self.uri.clone(),
            range: self.range,
            selection_range: self.selection,
            data: self.data.clone(),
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
        item: item.call_item(),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

pub fn outgoing_params(item: &Item) -> CallHierarchyOutgoingCallsParams {
    CallHierarchyOutgoingCallsParams {
        item: item.call_item(),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

/// The type hierarchy's prepare request at a position.
pub fn type_prepare_params(uri: Url, position: Position) -> TypeHierarchyPrepareParams {
    TypeHierarchyPrepareParams {
        text_document_position_params: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri },
            position,
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
    }
}

pub fn supertypes_params(item: &Item) -> TypeHierarchyParams {
    TypeHierarchyParams {
        item: item.call_item(),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

pub fn subtypes_params(item: &Item) -> TypeHierarchyParams {
    TypeHierarchyParams {
        item: item.call_item(),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

/// The types a type hierarchy request answered: the prepare's, the
/// supertypes' and the subtypes' answers have one shape (none for
/// `null`). An item that does not read is left out, not the whole answer.
pub fn types(answer: &serde_json::Value) -> Vec<Item> {
    let Some(list) = answer.as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|v| serde_json::from_value::<CallHierarchyItem>(v.clone()).ok())
        .map(Item::new)
        .collect()
}

/// The types of an answer as the tree's rows: a type has no call sites.
pub fn type_rows(answer: &serde_json::Value) -> Vec<Call> {
    types(answer)
        .into_iter()
        .map(|item| Call {
            item,
            sites: Vec::new(),
        })
        .collect()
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
        // What the server sent goes back to it.
        let with_data = items(
            &json!([{"name": "f", "kind": 12, "tags": [1], "data": {"id": 7},
            "uri": uri, "range": r(1, 0, 2, 1), "selectionRange": r(1, 3, 1, 4)}]),
        );
        let sent = serde_json::to_value(outgoing_params(&with_data[0])).unwrap();
        assert_eq!(sent["item"]["data"], json!({"id": 7}));
        assert_eq!(sent["item"]["tags"], json!([1]));
        assert_eq!(sent["item"]["selectionRange"], r(1, 3, 1, 4));
    }

    #[test]
    fn type_hierarchy_shapes() {
        assert!(types_provided(&json!({"typeHierarchyProvider": true})));
        assert!(types_provided(&json!({"typeHierarchyProvider": {}})));
        assert!(!types_provided(&json!({"typeHierarchyProvider": false})));
        assert!(!types_provided(&json!({"callHierarchyProvider": true})));
        let uri = if cfg!(windows) {
            "file:///C:/w/shapes.ts"
        } else {
            "file:///w/shapes.ts"
        };
        let shape = json!({"name": "Shape", "kind": 11, "uri": uri, "data": {"k": 1}, "tags": [1],
            "range": r(0, 0, 3, 1), "selectionRange": r(0, 17, 0, 22)});
        let square = json!({"name": "Square", "kind": 5, "detail": "shapes", "uri": uri,
            "range": r(5, 0, 9, 1), "selectionRange": r(5, 13, 5, 19)});
        let prepared = types(&json!([shape]));
        assert_eq!(prepared.len(), 1);
        assert_eq!(prepared[0].name, "Shape");
        assert_eq!(prepared[0].kind, SymbolKind::INTERFACE);
        let sent = serde_json::to_value(subtypes_params(&prepared[0])).unwrap();
        assert_eq!(sent["item"]["data"], json!({"k": 1}));
        assert_eq!(sent["item"]["name"], "Shape");
        assert_eq!(sent["item"]["tags"], json!([1]));
        let sent = serde_json::to_value(supertypes_params(&prepared[0])).unwrap();
        assert_eq!(sent["item"]["uri"], uri);
        // One bad item does not lose the others; `null` is none.
        let rows = type_rows(&json!([square, {"name": "broken"}]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].item.detail.as_deref(), Some("shapes"));
        assert!(rows[0].sites.is_empty());
        assert!(types(&serde_json::Value::Null).is_empty());
        let at = type_prepare_params(uri.parse().unwrap(), Position::new(0, 18));
        let sent = serde_json::to_value(at).unwrap();
        assert_eq!(sent["position"], json!({"line": 0, "character": 18}));
    }
}
