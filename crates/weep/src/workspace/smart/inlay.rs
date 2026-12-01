//! The open files' inlay hints: asked for when their server is ready, when
//! it says so, and after each edit. Whether they show is
//! `editor.showInlayHints`'s, read by the views, so the setting applies at
//! once.

use super::*;
use weep_lsp::inlay;
use weep_lsp::lsp_types::request::InlayHintRequest;

/// A file's requests: the last one put off, the last one sent and the
/// newest one answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Order {
    waiting: u64,
    sent: u64,
    answered: u64,
}

/// Which request of each file is the one to send, and which answers are
/// too old. The numbers are never used again, so a file closed and opened
/// again does not take an answer meant for it before.
#[derive(Debug, Default)]
pub(super) struct InlayRequests {
    files: HashMap<PathBuf, Order>,
    last: u64,
}

impl InlayRequests {
    /// The file's requests; a file new here takes no answer to an earlier
    /// request.
    fn order(&mut self, path: &Path) -> &mut Order {
        let answered = self.last;
        let new = Order {
            answered,
            ..Default::default()
        };
        self.files.entry(path.to_path_buf()).or_insert(new)
    }

    /// Another request is put off; only the last one is sent.
    fn wait(&mut self, path: &Path) -> u64 {
        let number = self.last + 1;
        self.order(path).waiting = number;
        self.last = number;
        number
    }

    fn is_last(&self, path: &Path, number: u64) -> bool {
        self.files.get(path).is_some_and(|o| o.waiting == number)
    }

    /// The number of the request being sent.
    fn send(&mut self, path: &Path) -> u64 {
        let number = self.last + 1;
        self.order(path).sent = number;
        self.last = number;
        number
    }

    /// Whether the answer to request `number` is newer than those so far.
    fn answer(&mut self, path: &Path, number: u64) -> bool {
        match self.files.get_mut(path) {
            Some(order) if number > order.answered && number <= order.sent => {
                order.answered = number;
                true
            }
            _ => false,
        }
    }

    pub(super) fn forget(&mut self, path: &Path) {
        self.files.remove(path);
    }
}

impl Workspace {
    /// Asks for the file's inlay hints 250 ms after the last change, as for
    /// the semantic tokens and the code lenses.
    pub(super) fn request_inlay_hints(&mut self, path: &Path, cx: &mut Context<Self>) {
        let number = self.smart.inlay.wait(path);
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.inlay.is_last(&path, number) {
                    this.send_inlay_request(&path, cx);
                }
            });
        })
        .detach();
    }

    /// `textDocument/inlayHint` for the whole file, when its server is
    /// ready and has hints.
    fn send_inlay_request(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let servers = &self.smart.servers;
        let Some(ix) = servers.iter().position(|s| s.open.contains_key(path)) else {
            return;
        };
        let server = &servers[ix];
        if !server.ready || !server.client.capabilities().is_some_and(inlay::provided) {
            return;
        }
        let (Some(uri), Some(synced)) = (weep_lsp::uri(path), server.open.get(path)) else {
            return;
        };
        let buffer_version = synced.buffer_version;
        let range = inlay::whole(&LineIndex::new(&synced.text), server.client.encoding());
        let number = self.smart.inlay.send(path);
        let path = path.to_path_buf();
        self.request::<InlayHintRequest>(
            ix,
            lsp::InlayHintParams {
                work_done_progress_params: no_progress(),
                text_document: lsp::TextDocumentIdentifier { uri },
                range,
            },
            move |this, result, cx| match result {
                Ok(value) => this.set_inlay_hints(&path, buffer_version, number, value, cx),
                // Asked while the server was still loading: again.
                Err(e) if is_retry(&e) && this.smart.inlay.answer(&path, number) => {
                    this.request_inlay_hints(&path, cx)
                }
                Err(_) => {}
            },
        );
    }

    /// The answer as the document's hints, when the text is still the one
    /// it was asked about (else the next answer will do) and no newer
    /// answer came before it.
    fn set_inlay_hints(
        &mut self,
        path: &Path,
        buffer_version: u64,
        number: u64,
        answer: Value,
        cx: &mut Context<Self>,
    ) {
        let Ok(answer) = serde_json::from_value::<Option<Vec<lsp::InlayHint>>>(answer) else {
            return;
        };
        let servers = &self.smart.servers;
        let Some(server) = servers.iter().find(|s| s.open.contains_key(path)) else {
            return;
        };
        let Some(synced) = server.open.get(path) else {
            return;
        };
        if synced.buffer_version != buffer_version || !self.smart.inlay.answer(path, number) {
            return;
        }
        let index = LineIndex::new(&synced.text);
        let hints = inlay::hints(answer.unwrap_or_default(), &index, server.client.encoding());
        if let Some(doc) = self.document_at(path, cx) {
            doc.update(cx, |d, cx| d.set_inlay_hints(buffer_version, hints, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_request_put_off_is_sent() {
        let mut requests = InlayRequests::default();
        let (a, b) = (Path::new("a.rs"), Path::new("b.rs"));
        let first = requests.wait(a);
        let second = requests.wait(a);
        let other = requests.wait(b);
        assert!(!requests.is_last(a, first));
        assert!(requests.is_last(a, second));
        assert!(requests.is_last(b, other));
    }

    #[test]
    fn an_older_answer_never_follows_a_newer_one() {
        let mut requests = InlayRequests::default();
        let path = Path::new("a.rs");
        let first = requests.send(path);
        let second = requests.send(path);
        assert!(requests.answer(path, second));
        assert!(!requests.answer(path, first));
        assert!(!requests.answer(path, second));
        let third = requests.send(path);
        assert!(requests.answer(path, third));
    }

    #[test]
    fn a_closed_files_requests_are_not_its_next_ones() {
        let mut requests = InlayRequests::default();
        let path = Path::new("a.rs");
        let waiting = requests.wait(path);
        let sent = requests.send(path);
        requests.forget(path);
        assert!(!requests.is_last(path, waiting));
        assert!(!requests.answer(path, sent));
        // Opened again.
        let next = requests.wait(path);
        assert_ne!(next, waiting);
        assert!(!requests.is_last(path, waiting));
        let resent = requests.send(path);
        assert!(!requests.answer(path, sent));
        assert!(requests.answer(path, resent));
    }
}
