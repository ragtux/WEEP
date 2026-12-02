//! rust-analyzer's `rust-analyzer/expandMacro`: the macro call at a
//! position, expanded all the way down (rust-analyzer 2026-06-01 expands
//! recursively and formats the result; `println!` gives
//! `{ std::io::_print(std::format_args_nl!(...)); }`, built-in macros such
//! as `format_args_nl!` staying as calls). Not advertised in the server's
//! capabilities; a position outside any macro call answers `null`.

use lsp_types::request::Request;
use lsp_types::TextDocumentPositionParams;
use serde::{Deserialize, Serialize};

/// `rust-analyzer/expandMacro`; params are a document and a position.
pub enum ExpandMacro {}

impl Request for ExpandMacro {
    type Params = TextDocumentPositionParams;
    type Result = Option<Expanded>;
    const METHOD: &'static str = "rust-analyzer/expandMacro";
}

/// A macro call and what it expands to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expanded {
    /// The macro's name with its `!` (`println!`, `vec!`); a derive's is
    /// the derive's name.
    pub name: String,
    /// The expansion as Rust source, formatted, ending with a newline.
    pub expansion: String,
}

/// The answer, `None` when there is no macro call at the position.
pub fn parse(answer: &serde_json::Value) -> Option<Expanded> {
    serde_json::from_value(answer.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_read() {
        let got = parse(&json!({"name": "vec!", "expansion": "[1]\n"})).unwrap();
        assert_eq!(got.name, "vec!");
        assert_eq!(parse(&serde_json::Value::Null), None);
    }
}
