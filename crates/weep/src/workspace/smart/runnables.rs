//! The source files' run icons in the workspace: a file's runnables are
//! asked for once its server is ready, and again after each edit and
//! whenever the server has its code lenses asked for again. Their rows and
//! configurations are `run_icons.rs`'s. What an icon starts runs and is
//! debugged as a run.json row is (`workspace/runs.rs`,
//! `workspace/debug.rs`), except that it is remembered here, in memory:
//! `run/run-in-context` and `debug/debug-in-context` can start it again,
//! but the Run & Debug popup and `layout.json` know run.json's rows only.

use super::*;
use crate::run_icons::{Generated, Requests, RunIcons};
use weep_lsp::runnables::{self, Runnables, RunnablesParams};
use weep_run::RunConfig;

#[derive(Default)]
pub(in crate::workspace) struct State {
    pub(in crate::workspace) requests: Requests,
    /// What ran (or was debugged) last, when an icon started it; none when
    /// a run.json row did since.
    pub(in crate::workspace) last_run: Option<RunConfig>,
    /// The same for what was debugged last.
    pub(in crate::workspace) last_debug: Option<RunConfig>,
}

impl Workspace {
    /// Asks for the file's runnables 250 ms after the last change, as for
    /// its code lenses; `editor.renderRunInGutter` is the views' to read.
    pub(super) fn request_run_icons(&mut self, path: &Path, cx: &mut Context<Self>) {
        let number = self.run_icons.requests.begin(path);
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, _| {
                if this.run_icons.requests.is_last(&path, number) {
                    this.send_run_icons_request(path, number);
                }
            });
        })
        .detach();
    }

    fn send_run_icons_request(&mut self, path: PathBuf, number: u64) {
        // rust-analyzer's own request: of a file's servers, the one whose
        // row says it is one.
        let on = self.servers_on(&path);
        let Some(ix) = on
            .into_iter()
            .find(|&ix| self.smart.servers[ix].row.rust_analyzer)
        else {
            return;
        };
        let server = &self.smart.servers[ix];
        if !server.ready
            || !server
                .client
                .capabilities()
                .is_some_and(runnables::supported)
        {
            return;
        }
        let (Some(synced), Some(uri)) = (server.open.get(&path), weep_lsp::uri(&path)) else {
            return;
        };
        let buffer_version = synced.buffer_version;
        self.request::<Runnables>(
            ix,
            RunnablesParams {
                text_document: lsp::TextDocumentIdentifier { uri },
            },
            move |this, result, cx| {
                if !this.run_icons.requests.is_last(&path, number) {
                    return;
                }
                match result {
                    Ok(answer) => this.set_run_icons(&path, buffer_version, &answer, cx),
                    // Asked while the server was still loading: again.
                    Err(e) if is_retry(&e) => this.request_run_icons(&path, cx),
                    Err(_) => {}
                }
            },
        );
    }

    /// The answer as the document's run icons, when the server still has
    /// the text it was asked about (else the next answer will do).
    fn set_run_icons(
        &mut self,
        path: &Path,
        buffer_version: u64,
        answer: &Value,
        cx: &mut Context<Self>,
    ) {
        let servers = &self.smart.servers;
        let Some((server, synced)) = servers
            .iter()
            .filter(|s| s.row.rust_analyzer)
            .find_map(|s| s.open.get(path).map(|synced| (s, synced)))
        else {
            return;
        };
        if synced.buffer_version != buffer_version {
            return;
        }
        let icons = RunIcons::new(
            path,
            buffer_version,
            &synced.text,
            &runnables::parse(answer),
            server.client.encoding(),
        );
        if let Some(doc) = self.document_at(path, cx) {
            doc.update(cx, |d, cx| d.set_run_icons(icons, cx));
        }
    }

    /// What the run icon on the active editor's caret row starts: the
    /// chords in an icon's menu act on it, the click having put the caret
    /// there. Elsewhere in a function they run the last again (estimate).
    pub(in crate::workspace) fn run_icon_at_caret(&self, cx: &App) -> Option<Generated> {
        let editor = self.active_editor()?.read(cx);
        let doc = editor.document.read(cx);
        let row = doc.buffer.offset_to_point(editor.cursor.selection.head).row;
        let rows = doc.run_icon_rows();
        let (_, ix) = rows.into_iter().find(|(r, _)| *r == row)?;
        doc.run_icon(ix).cloned()
    }

    pub(in crate::workspace) fn run_generated(
        &mut self,
        config: RunConfig,
        cx: &mut Context<Self>,
    ) {
        if self.launch_config(&config, cx) {
            self.run_icons.last_run = Some(config);
        }
    }

    pub(in crate::workspace) fn debug_generated(
        &mut self,
        generated: Generated,
        cx: &mut Context<Self>,
    ) {
        let Generated { config, debug } = generated;
        if !debug {
            let why = format!("WEEP cannot debug '{}', only run it", config.name);
            self.notify_error("Cannot debug", why, cx);
        } else if self.launch_debug(&config, cx) {
            self.run_icons.last_run = Some(config.clone());
            self.run_icons.last_debug = Some(config);
        }
    }
}
