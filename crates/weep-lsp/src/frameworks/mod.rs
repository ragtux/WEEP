//! The web pack's step 7 against the real servers (`docs/web/frameworks.md`):
//! a module per framework, each its lane's. What they share is here: where
//! a server is found and how it is started, as the app starts it.
//!
//! The servers come from a scratch `node_modules` named by
//! `WEEP_TEST_NODE_MODULES` (its `.bin`), else from `PATH`; vtsls and
//! Tailwind's server from `PATH` too (`nix-shell -p vtsls
//! tailwindcss-language-server`). A test whose server is missing says so and
//! passes. Nothing is installed: `npm install --prefix <scratch>
//! @vue/language-server typescript@6` (or the Svelte, Astro and Tailwind
//! packages of their rows' install lines) with a scratch `HOME` and
//! `npm_config_cache` makes one.

mod astro;
mod svelte;
mod tailwind;
mod vue;

use crate::client::no_progress;
use crate::live::Harness;
use crate::servers;
use lsp_types::notification::DidOpenTextDocument;
use lsp_types::request::{Completion, HoverRequest};
use lsp_types::{
    CompletionParams, DidOpenTextDocumentParams, HoverParams, TextDocumentItem,
    TextDocumentPositionParams, Url,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The scratch `node_modules` the tests' servers are in, when one is named.
pub(super) fn node_modules() -> Option<PathBuf> {
    std::env::var_os("WEEP_TEST_NODE_MODULES")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

/// A program of the scratch `node_modules`, else on `PATH`.
pub(super) fn program(name: &str) -> Option<PathBuf> {
    let in_scratch = node_modules()
        .map(|m| m.join(".bin").join(name))
        .filter(|p| p.is_file());
    in_scratch.or_else(|| servers::find_on_path(name))
}

/// A project folder in a temporary folder, with `files` written.
pub(super) fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

/// The row `id`'s server at `program`, started as the app starts it: the
/// TypeScript it is told of (`tsdk`, the scratch `node_modules`' own), the
/// row's settings with nothing of the user's.
pub(super) fn start(id: &str, program: PathBuf, root: &Path) -> Harness {
    start_with(id, program, root, |_| {})
}

/// The row `id`'s command at `program`, with its tsdk where it takes one.
pub(super) fn command_of(id: &str, program: PathBuf, root: &Path) -> crate::ServerCommand {
    let row = weep_lang::server(id).unwrap();
    let args = row.programs[0].args.iter().map(|a| a.to_string()).collect();
    let mut command = crate::ServerCommand {
        name: row.name.into(),
        program: program.clone(),
        args,
        row: Some(row),
        init_patch: None,
        env: Vec::new(),
    };
    if row.tsdk != weep_lang::Tsdk::None {
        let tsdk =
            servers::tsdk(root, Some(&program), None).expect("a TypeScript beside the server");
        command.set_tsdk(&tsdk);
    }
    command
}

/// [`start`], with the settings changed first (`plugins` for vtsls).
pub(super) fn start_with(
    id: &str,
    program: PathBuf,
    root: &Path,
    change: impl FnOnce(&mut Value),
) -> Harness {
    let row = weep_lang::server(id).unwrap();
    let mut command = command_of(id, program, root);
    let none = serde_json::Map::new();
    let (mut config, sections) = servers::trusted(row, &none, &none);
    change(&mut config);
    command.set_init_settings(&config, &sections);
    command.set_proxy_env(&sections);
    Harness::start_command(&command, root, config, sections)
}

/// A listener on 127.0.0.1 answering every request with an empty JSON
/// schema and counting the connections: a file a component names by an
/// `http:` address reaches it only without a proxy.
pub(super) struct Listener {
    pub port: u16,
    seen: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Listener {
    pub(super) fn start() -> Listener {
        use std::io::{Read, Write};
        use std::sync::atomic::Ordering;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = seen.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request);
                let body = "{}";
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Listener { port, seen }
    }

    pub(super) fn count(&self) -> usize {
        self.seen.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// How a Volar server's `http` section stands when it opens its first
/// file (decision 3's race: the files are opened before the server's
/// `workspace/configuration` request for it is answered).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Proxy {
    /// Answered, as once the client has read the request.
    Answered,
    /// Never answered (the section left out of the client's answers), the
    /// process started as the app starts it: its proxy in the environment.
    Unanswered,
    /// Never answered, and nothing in the environment: what the app did
    /// before the review, the control.
    UnansweredBare,
}

/// `command` started as the app starts it, with `user`'s settings as the
/// user's own and the `http` section as `proxy` says.
pub(super) fn start_proxied(
    mut command: crate::ServerCommand,
    root: &Path,
    user: &serde_json::Map<String, Value>,
    proxy: Proxy,
) -> Harness {
    let row = command.row.unwrap();
    let none = serde_json::Map::new();
    let (config, mut sections) = servers::trusted(row, &none, user);
    command.set_init_settings(&config, &sections);
    if proxy != Proxy::UnansweredBare {
        command.set_proxy_env(&sections);
    }
    if proxy != Proxy::Answered {
        sections.retain(|(name, _)| name != "http");
    }
    Harness::start_command(&command, root, config, sections)
}

/// Opens `path` with `text`, by its language's id.
pub(super) fn open(h: &mut Harness, path: &Path, text: &str) -> Url {
    let uri = crate::uri(path).unwrap();
    h.client
        .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: servers::language_id(path).to_string(),
                version: 1,
                text: text.to_string(),
            },
        });
    uri
}

/// The line and UTF-16 column of the first `marker` in `text`, the place
/// right after it.
pub(super) fn after(text: &str, marker: &str) -> (u32, u32) {
    let at = text.find(marker).expect("the marker") + marker.len();
    let line = text[..at].matches('\n').count() as u32;
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    (line, text[start..at].encode_utf16().count() as u32)
}

pub(super) fn position(uri: &Url, (line, character): (u32, u32)) -> TextDocumentPositionParams {
    crate::client::text_position(uri.clone(), line, character)
}

/// The labels of a completion at `at`, asked until some come (a server
/// answers empty while it loads its project).
pub(super) fn labels(h: &mut Harness, uri: &Url, at: (u32, u32), secs: u64) -> Vec<String> {
    let params = || CompletionParams {
        text_document_position: position(uri, at),
        work_done_progress_params: no_progress(),
        partial_result_params: Default::default(),
        context: None,
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        let id = h.client.request::<Completion>(params());
        let answer = h.response(id, secs).unwrap_or(Value::Null);
        let items = answer
            .get("items")
            .or(Some(&answer))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let labels: Vec<String> = items
            .iter()
            .filter_map(|i| i.get("label").and_then(Value::as_str).map(str::to_string))
            .collect();
        if !labels.is_empty() || std::time::Instant::now() >= deadline {
            return labels;
        }
        h.settle(1);
    }
}

/// A hover's text at `at`, `None` when the server has none.
pub(super) fn hover(h: &mut Harness, uri: &Url, at: (u32, u32)) -> Option<String> {
    let id = h.client.request::<HoverRequest>(HoverParams {
        text_document_position_params: position(uri, at),
        work_done_progress_params: no_progress(),
    });
    let answer = h.response(id, 60).ok()?;
    (!answer.is_null()).then(|| answer["contents"].to_string())
}
