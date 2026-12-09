//! The web pack's markup servers in the workspace (`docs/web/markup.md`):
//! what the HTML, CSS and JSON servers use of the protocol that the M7
//! surfaces did not have. None of it names a server: each is asked of
//! whichever server on a file says it answers.
//!
//! - **A schema's address** (`vscode/content`, [`Event::Content`]): the
//!   JSON server asks WEEP for what it does not read itself.
//!   `weep_lsp::schemas` decides: from WEEP's `schemas` folder, fetched off
//!   the main thread when `weep.json.schemaDownload.enable` is on, or
//!   refused. Nothing is fetched otherwise (rule 4 of admission).
//! - **Colours** (`textDocument/documentColor`): asked 250 ms after the
//!   last change, as the tokens are, and kept by the document as
//!   `annotations::ColourSwatch`es, which the editor underlines each in
//!   its own colour.
//! - **Links** (`textDocument/documentLink`): `go-to-declaration` on a
//!   place the server has no declaration for follows the link there, if
//!   there is one: a file opens in the editor, any other address is
//!   handed to the system (on that key only).

use super::*;
use crate::annotations::ColourSwatch;
use weep_lsp::color::DocumentColor;
use weep_lsp::links::{DocumentLinkRequest, Target};
use weep_lsp::schemas::{self, Answer};

/// WEEP's folder for fetched schemas: `schemas` in its config folder.
fn schemas_dir() -> Option<PathBuf> {
    Some(weep_settings::weep_config_dir()?.join("schemas"))
}

/// The requests for colours still waiting, by file: only the last one of a
/// file is sent.
#[derive(Debug, Default)]
pub(super) struct ColourRequests {
    epoch: HashMap<PathBuf, u64>,
    /// The web pack's step 7: each server's colours for a file's text of
    /// a buffer version, laid together (the CSS server's and Tailwind's).
    found: HashMap<PathBuf, (u64, std::collections::BTreeMap<usize, Vec<ColourSwatch>>)>,
}

impl ColourRequests {
    pub(super) fn forget(&mut self, path: &Path) {
        self.epoch.remove(path);
        self.found.remove(path);
    }

    /// `server`'s colours for `version` of the file, and every server's
    /// for that version together, in the servers' order.
    fn land(
        &mut self,
        path: &Path,
        version: u64,
        server: usize,
        swatches: Vec<ColourSwatch>,
    ) -> Vec<ColourSwatch> {
        let entry = self
            .found
            .entry(path.to_path_buf())
            .or_insert_with(|| (version, Default::default()));
        if entry.0 != version {
            *entry = (version, Default::default());
        }
        entry.1.insert(server, swatches);
        entry.1.values().flatten().cloned().collect()
    }
}

impl Workspace {
    /// A server asked for the text at `uri` (a schema's address).
    pub(super) fn content_requested(
        &mut self,
        ix: usize,
        id: Value,
        uri: String,
        cx: &mut Context<Self>,
    ) {
        let cache = schemas_dir();
        let server = &mut self.smart.servers[ix];
        let decided = schemas::decide(
            &uri,
            server.client.config(),
            server.row.defaults,
            cache.as_deref(),
        );
        match decided {
            Answer::Text(text) => server.client.respond(id, Ok(Value::String(text))),
            Answer::Refused(why) => server.client.respond(id, Err(ResponseError::new(1, why))),
            Answer::Fetch => {
                let (row, root) = (server.row.id, server.root.clone());
                cx.spawn(async move |this, cx| {
                    let fetched = cx
                        .background_spawn(async move { schemas::fetch(&uri, cache.as_deref()) })
                        .await;
                    let _ = this.update(cx, |this, _| {
                        // The server that asked, if it still runs.
                        let asked =
                            |s: &&mut Server| !s.exited && s.row.id == row && s.root == root;
                        let Some(server) = this.smart.servers.iter_mut().find(asked) else {
                            return;
                        };
                        let answer = match fetched {
                            Ok(text) => Ok(Value::String(text)),
                            Err(why) => Err(ResponseError::new(1, why)),
                        };
                        server.client.respond(id, answer);
                    });
                })
                .detach();
            }
        }
    }

    /// Asks for the file's colours 250 ms after the last change, when a
    /// server on it finds colours at all.
    pub(super) fn request_colours(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.answering(path, method::<DocumentColor>()).is_none() {
            return;
        }
        let epoch = self
            .smart
            .colours
            .epoch
            .entry(path.to_path_buf())
            .or_insert(0);
        *epoch += 1;
        let epoch = *epoch;
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.colours.epoch.get(&path) == Some(&epoch) {
                    this.send_colours_request(&path, cx);
                }
            });
        })
        .detach();
    }

    fn send_colours_request(&mut self, path: &Path, cx: &mut Context<Self>) {
        // The web pack's step 7: every server that finds colours is asked.
        let servers: Vec<usize> = self
            .servers_on(path)
            .into_iter()
            .filter(|&ix| {
                let s = &self.smart.servers[ix];
                s.ready && !s.exited && s.client.provides(method::<DocumentColor>())
            })
            .collect();
        for ix in servers {
            self.send_colours_request_to(ix, path, cx);
        }
    }

    pub(super) fn send_colours_request_to(
        &mut self,
        ix: usize,
        path: &Path,
        _cx: &mut Context<Self>,
    ) {
        let Some(uri) = weep_lsp::uri(path) else {
            return;
        };
        let Some(synced) = self.smart.servers[ix].open.get(path) else {
            return;
        };
        let asked = synced.buffer_version;
        let path = path.to_path_buf();
        self.request::<DocumentColor>(ix, weep_lsp::color::params(uri), move |this, result, cx| {
            let Ok(answer) = result else {
                return;
            };
            // The text moved on: the next answer is on its way.
            let open = this.smart.servers.get(ix).and_then(|s| s.open.get(&path));
            if open.is_none_or(|synced| synced.buffer_version != asked) {
                return;
            }
            let enc = this.encoding_of(ix);
            let Some(doc) = this.document_at(&path, cx) else {
                return;
            };
            doc.update(cx, |doc, cx| {
                if doc.buffer.version() != asked {
                    return;
                }
                let swatches = weep_lsp::color::swatches(&answer)
                    .into_iter()
                    .map(|s| ColourSwatch {
                        range: received(&doc.buffer, s.range, enc),
                        rgba: s.rgba,
                    })
                    .filter(|s| !s.range.is_empty())
                    .collect();
                let all = this.smart.colours.land(&path, asked, ix, swatches);
                doc.set_colour_swatches(asked, all, cx);
            });
        });
    }

    /// `go-to-declaration` found none at `position` of `path`: the link
    /// there is followed, if a server on the file knows one.
    pub(super) fn follow_link(
        &mut self,
        path: PathBuf,
        position: lsp::Position,
        _cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.answering(&path, method::<DocumentLinkRequest>()) else {
            return;
        };
        let Some(uri) = weep_lsp::uri(&path) else {
            return;
        };
        let enc = self.encoding_of(ix);
        self.request::<DocumentLinkRequest>(
            ix,
            weep_lsp::links::params(uri),
            move |this, result, cx| {
                let Ok(answer) = result else {
                    return;
                };
                let links = weep_lsp::links::links(&answer);
                let Some(link) = weep_lsp::links::link_at(&links, position) else {
                    return;
                };
                match &link.target {
                    Target::File(file, place) if file.is_file() => {
                        let (line, character) = place.unwrap_or_default();
                        let at = lsp::Position::new(line, character);
                        let (range, _) = this.target_range(file, lsp::Range::new(at, at), enc, cx);
                        this.record_history(cx);
                        this.goto_position(file.clone(), range, cx);
                    }
                    Target::File(..) => {}
                    Target::Address(address) if opens_outside(address) => cx.open_url(address),
                    Target::Address(_) => {}
                }
            },
        );
    }
}

/// Whether an address is handed to the system: the web's and mail's, never
/// a program's or a file's of another scheme.
fn opens_outside(address: &str) -> bool {
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| address.starts_with(scheme))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_addresses_leave_weep() {
        assert!(opens_outside("https://example.org/a.css"));
        assert!(opens_outside("http://example.org"));
        assert!(opens_outside("mailto:a@example.org"));
        for address in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "vscode://x",
            "data:text/html,x",
            "",
        ] {
            assert!(!opens_outside(address), "{address}");
        }
    }
}
