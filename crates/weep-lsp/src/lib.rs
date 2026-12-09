//! A language server client, free of gpui: what Fleet's Smart Mode is when
//! the IntelliJ backend is replaced by a server speaking the Language Server
//! Protocol (`docs/roadmap.md`, M7). The app owns one [`Client`] per server
//! (rust-analyzer first), feeds it the open documents and asks it for
//! completions, hovers, definitions, references, renames, formatting, code
//! actions and semantic tokens; the answers arrive through [`Client::poll`]
//! as [`Event`]s, like a run configuration's output does in `weep-run`.
//!
//! - `transport`: JSON-RPC 2.0 framed with `Content-Length` over the
//!   server's pipes, on two threads.
//! - `client`: the handshake, the request ids, the server's own requests
//!   (progress, configuration, `workspace/applyEdit`), shutdown.
//! - `position`: LSP positions (UTF-8, UTF-16 or UTF-32 columns, as the
//!   server negotiated) against WEEP's char offsets.
//! - `edits`: text edits and workspace edits as char-range replacements.
//! - `stale`: the versions sent, and whether an edit still fits a file.
//! - `sync`: the change `didChange` sends, a range where the server takes one.
//! - `snippet`: an LSP snippet as plain text with the first tabstop.
//! - `semantic`: semantic tokens decoded and mapped onto Fleet's
//!   `textAttributes` keys.
//! - `servers`: which server runs for which language, and where it is.
//! - `markup`: Markdown from hovers and documentation as plain lines.
//! - `lens`: code lenses as Fleet's code vision rows (runnables left out).
//! - `inlay`: inlay hints as labels at char offsets.
//! - `runnables`: rust-analyzer's runnables, the gutter's run icons.
//! - `related`: a diagnostic's details (code and link, the check's or the
//!   server's own, the compiler's rendered text, related spans as labels).
//! - `flycheck`: rust-analyzer's check on save (`cargo check` or clippy):
//!   run, cancel, clear, its settings, its progress as a status.
//! - `expand`: a macro call's recursive expansion.
//! - `hierarchy`: the call hierarchy (callers, callees, call sites) and the
//!   recursion mark.
//! - `impls`: the gutter's implemented and implementing marks, from the
//!   outline and goto requests.
//! - `editing`: rust-analyzer's join lines, move item, matching brace,
//!   on-enter and external documentation.
//! - `pull`: diagnostics a server gives only when asked (M11: ESLint's).
//! - `preview`: what a quick fix's edit changes, as Fleet's quick fixes
//!   preview lays it out (M10).
//! - `color`: the colours a server finds in a file (`textDocument/
//!   documentColor`), the editor's swatches (the web pack).
//! - `links`: a file's links (`textDocument/documentLink`) and where each
//!   leads.
//! - `relay`: Vue's server's requests to the TypeScript server, passed on
//!   by the client (the web pack's step 7).
//! - `schemas`: a JSON schema the JSON server asks the client for:
//!   answered from WEEP's cache, fetched when a `weep.` key allows it, or
//!   refused.

pub mod checker;
pub mod client;
pub mod color;
pub mod editing;
pub mod edits;
pub mod expand;
pub mod flycheck;
pub mod hierarchy;
pub mod impls;
pub mod inlay;
pub mod lens;
pub mod links;
pub mod markup;
pub mod position;
pub mod preview;
pub mod pull;
pub mod related;
pub mod relay;
pub mod runnables;
pub mod schemas;
pub mod semantic;
pub mod servers;
pub mod snippet;
pub mod stale;
pub mod sync;
pub mod transport;

pub use client::{Client, Event, MessageLevel, RequestId, ResponseError};
pub use edits::{
    apply, changes, has_file_operations, position_of, rewrite_files, workspace_edit_files,
    FileEdits, Rewrite, TextChange,
};
pub use lsp_types;
pub use position::{column_from_lsp, column_to_lsp, Encoding};
pub use servers::{language_id, ServerCommand};

use std::path::{Path, PathBuf};

/// The `file:` URI of an absolute path (a relative one is made absolute
/// against the current directory, as a server would not know it).
pub fn uri(path: &Path) -> Option<lsp_types::Url> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    let mut url = lsp_types::Url::from_file_path(absolute).ok()?;
    if let Some(lowered) = lower_drive(url.path()) {
        url.set_path(&lowered);
    }
    Some(url)
}

/// A URI path that starts with an upper case Windows drive (`/C:/…`) with
/// the letter in lower case, `None` for any other. That is how VS Code
/// writes a drive and how rust-analyzer answers whatever it was sent, so
/// only a URI made this way equals the one a server names the same file by.
fn lower_drive(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_uppercase()
        && bytes[2] == b':'
        && matches!(bytes.get(3), None | Some(b'/'));
    drive.then(|| format!("/{}{}", bytes[1].to_ascii_lowercase() as char, &path[2..]))
}

/// The path of a `file:` URI, or `None` for any other scheme.
pub fn path(url: &lsp_types::Url) -> Option<PathBuf> {
    url.to_file_path().ok()
}

#[cfg(test)]
mod live;

#[cfg(test)]
mod web;

#[cfg(test)]
mod web_markup;

// The web pack's step 7: the frameworks' servers, a module each.
#[cfg(test)]
mod frameworks;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_round_trip() {
        let dir = std::env::temp_dir()
            .join("weep-lsp uri test")
            .join("main.rs");
        let url = uri(&dir).expect("a file uri");
        assert!(url.as_str().starts_with("file://"));
        assert_eq!(path(&url).as_deref(), Some(dir.as_path()));
    }

    #[test]
    fn a_drive_letter_is_written_in_lower_case() {
        assert_eq!(
            lower_drive("/C:/Users/me/a.rs").as_deref(),
            Some("/c:/Users/me/a.rs")
        );
        assert_eq!(lower_drive("/Z:").as_deref(), Some("/z:"));
        assert_eq!(lower_drive("/c:/Users/me/a.rs"), None);
        // Not a drive: a folder named so, a longer name, a path without one.
        assert_eq!(lower_drive("/C:x/a.rs"), None);
        assert_eq!(lower_drive("/CD:/a.rs"), None);
        assert_eq!(lower_drive("/home/me/a.rs"), None);
        assert_eq!(lower_drive(""), None);
        // The same file still, whichever way its drive is written.
        #[cfg(windows)]
        {
            let url = uri(Path::new(r"C:\Users\me\a.rs")).unwrap();
            assert_eq!(url.as_str(), "file:///c:/Users/me/a.rs");
            assert_eq!(path(&url).as_deref(), Some(Path::new(r"C:\Users\me\a.rs")));
        }
    }
}
