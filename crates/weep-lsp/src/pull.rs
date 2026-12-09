//! Diagnostics a server gives only when asked (`textDocument/diagnostic`,
//! LSP 3.17): ESLint's server publishes nothing by itself. A server that
//! advertises a diagnostic provider is asked after each text it was sent
//! (M11).
//!
//! WEEP does not declare the client capability: a server that can push
//! (rust-analyzer, a TypeScript server) then goes on pushing, as before.
//! rust-analyzer advertises the provider all the same and answers with its
//! own diagnostics alone, while what it publishes holds its check's too
//! (seen with 2026-06-01). So an answer is a list of its own beside what
//! the server published, never in its place: the app keeps the two apart
//! and shows what both hold once.

use lsp_types::{
    Diagnostic, DocumentDiagnosticParams, ServerCapabilities, TextDocumentIdentifier, Url,
};
use serde_json::Value;

pub use lsp_types::request::DocumentDiagnosticRequest;

/// Whether the server answers `textDocument/diagnostic`.
pub fn provided(capabilities: &ServerCapabilities) -> bool {
    capabilities.diagnostic_provider.is_some()
}

/// Whether the server answers `textDocument/diagnostic`, advertised or
/// registered since (`client/registerCapability`: Vue's server registers
/// it after the handshake, the web pack's step 7).
pub fn pulls(client: &crate::Client) -> bool {
    client.capabilities().is_some_and(provided)
        || client.provides(<DocumentDiagnosticRequest as lsp_types::request::Request>::METHOD)
}

pub fn params(uri: Url) -> DocumentDiagnosticParams {
    DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier { uri },
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    }
}

/// The file's diagnostics in an answer: a full report's items. `None` for
/// an unchanged report (WEEP sends no previous result id, so a server has
/// no reason to send one) and for anything else: what is shown stays.
pub fn items(answer: &Value) -> Option<Vec<Diagnostic>> {
    if answer.get("kind").and_then(Value::as_str) != Some("full") {
        return None;
    }
    serde_json::from_value(answer.get("items")?.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_full_report_is_the_files_diagnostics() {
        let answer = json!({"kind": "full", "items": [{
            "message": "Unexpected var, use let or const instead.",
            "severity": 1,
            "source": "eslint",
            "code": "no-var",
            "range": {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 15}}
        }]});
        let items = items(&answer).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source.as_deref(), Some("eslint"));
        assert_eq!(items[0].range.start.line, 3);
        // No problems is an answer too.
        assert_eq!(
            super::items(&json!({"kind": "full", "items": []})),
            Some(Vec::new())
        );
    }

    #[test]
    fn anything_else_leaves_what_is_shown() {
        assert_eq!(items(&json!({"kind": "unchanged", "resultId": "7"})), None);
        assert_eq!(items(&Value::Null), None);
        assert_eq!(items(&json!({"kind": "full"})), None);
    }

    #[test]
    fn only_a_server_that_says_so_is_asked() {
        let quiet: ServerCapabilities = serde_json::from_value(json!({})).unwrap();
        assert!(!provided(&quiet));
        let eslint: ServerCapabilities = serde_json::from_value(json!({
            "diagnosticProvider": {
                "identifier": "eslint", "interFileDependencies": false, "workspaceDiagnostics": false
            }
        }))
        .unwrap();
        assert!(provided(&eslint));
        let request = serde_json::to_value(params(Url::parse("file:///w/a.js").unwrap())).unwrap();
        assert_eq!(request["textDocument"], json!({"uri": "file:///w/a.js"}));
    }
}
