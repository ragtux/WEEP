//! The web pack's step 7 (`docs/web/frameworks.md`): Vue's server asks
//! its client to pass requests on to the TypeScript server, which runs
//! `@vue/typescript-plugin` for it. As plain functions: what the Vue
//! server sends, what vtsls is asked, what goes back.
//!
//! - Vue's server → client, a notification: `tsserver/request` with
//!   `[[id, command, args]]` (one or several triples; a bare triple is
//!   read too).
//! - Client → vtsls: `workspace/executeCommand` with the command
//!   `typescript.tsserverRequest` and `[command, args, {isAsync, lowPriority}]`.
//! - Client → Vue's server, a notification: `tsserver/response` with
//!   `[[id, body]]`, the answer's `body`, `null` when it failed.

use serde_json::{json, Value};

/// The notification Vue's server asks with.
pub const REQUEST: &str = "tsserver/request";
/// The notification it is answered with.
pub const RESPONSE: &str = "tsserver/response";
/// vtsls' command that hands a request to its tsserver.
pub const COMMAND: &str = "typescript.tsserverRequest";

/// One request the Vue server wants passed on.
#[derive(Clone, Debug, PartialEq)]
pub struct Relayed {
    /// Its id, which the answer carries back.
    pub id: Value,
    /// The tsserver command (`_vue:projectInfo`, `_vue:getComponentNames`).
    pub command: String,
    pub args: Value,
}

/// The requests in a `tsserver/request` notification's params.
pub fn requests(params: &Value) -> Vec<Relayed> {
    let triple = |v: &Value| -> Option<Relayed> {
        let items = v.as_array()?;
        Some(Relayed {
            id: items.first()?.clone(),
            command: items.get(1)?.as_str()?.to_string(),
            args: items.get(2).cloned().unwrap_or(Value::Null),
        })
    };
    let Some(items) = params.as_array() else {
        return Vec::new();
    };
    // A bare triple: `[id, "command", args]`.
    if items.get(1).is_some_and(Value::is_string) {
        return triple(params).into_iter().collect();
    }
    items.iter().filter_map(triple).collect()
}

/// The `workspace/executeCommand` params that ask the TypeScript server.
pub fn execute_params(request: &Relayed) -> Value {
    json!({
        "command": COMMAND,
        "arguments": [
            request.command,
            request.args,
            {"isAsync": true, "lowPriority": true},
        ],
    })
}

/// The `tsserver/response` params for the request `id`, from the
/// TypeScript server's answer: its `body`, `null` for an error or an answer
/// without one.
pub fn response_params(id: &Value, answer: Result<&Value, ()>) -> Value {
    let body = answer
        .ok()
        .and_then(|v| v.get("body"))
        .cloned()
        .unwrap_or(Value::Null);
    json!([[id, body]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_in_both_shapes() {
        let wrapped = json!([[7, "_vue:projectInfo", {"file": "/w/App.vue"}]]);
        let read = requests(&wrapped);
        assert_eq!(
            read,
            [Relayed {
                id: json!(7),
                command: "_vue:projectInfo".into(),
                args: json!({"file": "/w/App.vue"}),
            }]
        );
        let bare = json!([8, "_vue:getComponentNames", ["/w/App.vue"]]);
        assert_eq!(requests(&bare)[0].command, "_vue:getComponentNames");
        let two = json!([[1, "a", null], [2, "b", {}]]);
        assert_eq!(requests(&two).len(), 2);
        assert!(requests(&json!(null)).is_empty());
        assert!(requests(&json!([[1]])).is_empty());
    }

    #[test]
    fn the_type_server_is_asked_and_the_body_goes_back() {
        let request = &requests(&json!([[3, "_vue:getElementNames", ["/w/A.vue"]]]))[0];
        assert_eq!(
            execute_params(request),
            json!({
                "command": "typescript.tsserverRequest",
                "arguments": ["_vue:getElementNames", ["/w/A.vue"], {"isAsync": true, "lowPriority": true}]
            })
        );
        let answer = json!({"seq": 0, "type": "response", "body": ["div", "span"]});
        assert_eq!(
            response_params(&request.id, Ok(&answer)),
            json!([[3, ["div", "span"]]])
        );
        assert_eq!(response_params(&request.id, Err(())), json!([[3, null]]));
        assert_eq!(
            response_params(&json!(4), Ok(&json!(null))),
            json!([[4, null]])
        );
    }
}
