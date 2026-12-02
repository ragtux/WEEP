//! M10, WEEP's own `weep/insert-live-template` (no chord): the active
//! file's snippets (`crate::snippets::for_file`) as a list in the Goto frame
//! (`GotoMode::Snippets`), filtered as you type; Enter inserts the chosen
//! one at every caret of the editor that was active and starts a session
//! there (`editor/snippet.rs`). It stands for the IDEs' Insert Live
//! Template: Fleet has no snippet list (its `insert-snippet` expands the
//! prefix at the caret, which the editor does). Without an editor the
//! action does nothing.

use super::*;
use crate::goto::GotoMode;
use weep_settings::SnippetDef;

impl Workspace {
    pub(super) fn insert_live_template(
        &mut self,
        _: &InsertLiveTemplate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_editor().is_none() {
            return;
        }
        self.open_goto(GotoMode::Snippets, window, cx);
    }

    /// What the Goto panel lists for `weep/insert-live-template`.
    pub(super) fn snippet_sources(&self, cx: &App) -> Vec<SnippetDef> {
        let path = self.active_editor().and_then(|e| e.read(cx).path(cx));
        crate::snippets::for_file(path.as_deref())
    }

    /// The chosen snippet goes into the active editor.
    pub(super) fn insert_chosen_snippet(
        &mut self,
        snippet: &SnippetDef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_editor_now(window, cx);
        let root = self.root.clone();
        if let Some(editor) = self.active_editor().cloned() {
            editor.update(cx, |e, cx| e.insert_snippet(&snippet.body, Some(root), cx));
        }
    }
}
