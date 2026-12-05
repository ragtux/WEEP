//! M10: snippets in the editor, in Fleet's form (the forms probe,
//! `docs/fleet-probe.md` "Snippets"): `insert-snippet` and Tab expand the
//! snippet whose prefix ends at the caret; the file's snippets are rows of
//! the completion popup, with or without a server; WEEP's own
//! `weep/insert-live-template` list inserts one at every caret. Each runs a
//! session (`weep_text::Session`), as a server's snippet completion does.
//! Tab and Shift+Tab move
//! through the tabstops (Fleet's `editor/next-placeholder` and
//! `editor/previous-placeholder` do the same), Escape or
//! `editor/drop-placeholder` ends the session, and so does a caret leaving
//! the snippet's text. A tabstop with choices opens them in the completion
//! popup. The tabstops are framed in `snippet`'s border, the current one in
//! `snippet.selected`'s (the element, `BoxKind::Snippet`).

use super::*;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};
use weep_settings::SnippetDef;
use weep_text::snippet::{self, CaretVars, Clock, Environment, Expansion, Layout};
use weep_text::{Jump, Session};

impl EditorView {
    /// What the snippet variables read for this view: its file, the
    /// workspace root when the caller knows it, the clipboard, the file's
    /// comment marks and the time (UTC: WEEP reads no time zone).
    pub(super) fn snippet_environment(&self, workspace: Option<PathBuf>, cx: &App) -> Environment {
        let file = self.path(cx);
        let language = file.as_deref().and_then(weep_syntax::Language::from_path);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Environment {
            workspace,
            clipboard: cx.read_from_clipboard().and_then(|item| item.text()),
            line_comment: language
                .and_then(|l| l.line_comment())
                .map(|c| c.trim_end().to_string()),
            block_comment: language
                .and_then(|l| l.block_comment())
                .map(|(a, b)| (a.to_string(), b.to_string())),
            clock: Some(Clock::from_unix(now.as_secs() as i64, 0)),
            seed: now.as_nanos() as u64,
            file,
        }
    }

    /// `weep/insert-live-template`: `body` at every caret, one undo step, the carets on
    /// the first tabstop and a session while it has more.
    pub fn insert_snippet(
        &mut self,
        body: &str,
        workspace: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let parsed = snippet::parse(body);
        let env = self.snippet_environment(workspace, cx);
        self.snippet = None;
        let mut session = None;
        self.edit(cx, |c, b| session = c.insert_snippet(b, &parsed, &env));
        self.snippet = session;
        self.after_edit(cx);
        self.offer_snippet_choices(cx);
    }

    /// A completion item's snippet, expanded for the primary caret: a
    /// server's as it wrote it (no re-indenting, as before sessions); a
    /// snippet file's (`indent`) with the line's indentation after each line
    /// break and the indent unit for its tabs, as `insert-snippet` does.
    pub(super) fn expand_completion_snippet(
        &mut self,
        body: &str,
        indent: bool,
        cx: &mut Context<Self>,
    ) -> Expansion {
        let env = self.snippet_environment(None, cx);
        let (caret, layout) = self.with_buffer(cx, |c, b| {
            let range = c.selection.range();
            let point = b.offset_to_point(range.start);
            let line = b.line(point.row);
            let layout = if indent {
                Layout {
                    line_indent: line
                        .chars()
                        .take_while(|c| *c == ' ' || *c == '\t')
                        .collect(),
                    tab: b.indent.unit(),
                }
            } else {
                Layout::default()
            };
            let caret = CaretVars {
                selected: b.slice(range.clone()),
                line: line.trim_end_matches('\n').to_string(),
                word: b.slice(c.word_range_at(b, range.start)),
                row: point.row,
                index: 0,
            };
            (caret, layout)
        });
        snippet::parse(body).expand(&|name| env.resolve(name, &caret), &layout)
    }

    /// How many carets this view has (the status bar shows "N carets").
    pub fn caret_count(&mut self, cx: &App) -> usize {
        self.with_buffer(cx, |c, _| c.selections().len())
    }

    /// The snippets for this view's file (`crate::snippets::for_file`),
    /// read once per path.
    pub(super) fn snippet_defs(&mut self, cx: &App) -> Rc<Vec<SnippetDef>> {
        let path = self.path(cx);
        match &self.snippet_defs {
            Some((p, defs)) if *p == path => defs.clone(),
            _ => {
                let defs = Rc::new(crate::snippets::for_file(path.as_deref()));
                self.snippet_defs = Some((path, defs.clone()));
                defs
            }
        }
    }

    /// Fleet's `insert-snippet`, and Tab after a prefix: the snippet whose
    /// prefix ends at the caret replaces it (at every caret, when all have
    /// it), one undo step back to the prefix, a session on its tabstops.
    /// `false` when no prefix is there (the forms probe: the action is then
    /// disabled), or a caret has a selection.
    pub(super) fn expand_prefix(&mut self, cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        let defs = self.snippet_defs(cx);
        if defs.is_empty() {
            return false;
        }
        let candidates: Vec<(&str, &SnippetDef)> = defs
            .iter()
            .flat_map(|d| d.prefixes.iter().map(move |p| (p.as_str(), d)))
            .collect();
        let prefixes: Vec<&str> = candidates.iter().map(|(p, _)| *p).collect();
        let found = self.with_buffer(cx, |c, b| {
            let sels = c.selections();
            if sels.iter().any(|s| !s.is_empty()) {
                return None;
            }
            let (ix, len) = weep_text::prefix_before(b, c.cursor(), &prefixes)?;
            let one = [prefixes[ix]];
            sels.iter()
                .all(|s| weep_text::prefix_before(b, s.head, &one) == Some((0, len)))
                .then_some((ix, len))
        });
        let Some((ix, len)) = found else {
            return false;
        };
        let parsed = snippet::parse(&candidates[ix].1.body);
        let env = self.snippet_environment(None, cx);
        self.snippet = None;
        self.close_smart_popups(cx);
        let mut session = None;
        self.edit(cx, |c, b| {
            session = c.expand_snippet_prefix(b, &parsed, &env, len)
        });
        self.snippet = session;
        self.after_edit(cx);
        self.offer_snippet_choices(cx);
        true
    }

    /// `insert-snippet` in an editor: the prefix at the caret expands;
    /// without one the chord goes on to the next binding (New File).
    pub(super) fn insert_snippet_at_prefix(
        &mut self,
        _: &InsertSnippet,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.expand_prefix(cx) {
            cx.propagate();
        }
    }

    /// The file's snippets as completion rows, one per prefix: the
    /// snippet's key as the label and its description beside it, matched
    /// by its prefix (the forms probe, `snippets-js-completion-snippet-rows.png`).
    pub(super) fn snippet_candidates(&mut self, cx: &App) -> Vec<smart::Candidate> {
        self.snippet_defs(cx)
            .iter()
            .flat_map(|d| {
                d.prefixes.iter().map(move |p| smart::Candidate {
                    item: weep_lsp::lsp_types::CompletionItem {
                        label: if d.key.is_empty() {
                            p.clone()
                        } else {
                            d.key.clone()
                        },
                        kind: Some(weep_lsp::lsp_types::CompletionItemKind::SNIPPET),
                        detail: (!d.description.is_empty()).then(|| d.description.clone()),
                        filter_text: Some(p.clone()),
                        insert_text: Some(d.body.clone()),
                        insert_text_format: Some(weep_lsp::lsp_types::InsertTextFormat::SNIPPET),
                        data: Some(serde_json::Value::String(smart::SNIPPET_DEF.into())),
                        ..Default::default()
                    },
                    server: None,
                    replace: None,
                    additional: Vec::new(),
                })
            })
            .collect()
    }

    /// After a completion snippet went in at `start`: a session on its
    /// tabstops when it has some to visit. `false` when it has none (the
    /// caller places the caret).
    pub(super) fn start_completion_snippet(
        &mut self,
        start: usize,
        expansion: Expansion,
        cx: &mut Context<Self>,
    ) -> bool {
        let session = {
            let buffer = &self.document.read(cx).buffer;
            Session::new(buffer, &[(start, expansion)], 0)
        };
        let Some(session) = session else {
            return false;
        };
        let (sels, primary) = session.selections();
        self.go(cx, |c, b| c.set_selections(b, sels, primary));
        self.snippet = Some(session);
        self.offer_snippet_choices(cx);
        true
    }

    /// The session, if it still holds for this view's carets; one that no
    /// longer does is dropped.
    fn live_snippet(&mut self, cx: &App) -> Option<&mut Session> {
        let doc = self.document.read(cx);
        self.cursor.sync(&doc.buffer);
        let holds = match self.snippet.as_mut() {
            Some(s) => {
                s.sync(&doc.buffer);
                s.holds(&doc.buffer, &self.cursor.selections())
            }
            None => return None,
        };
        if !holds {
            self.snippet = None;
        }
        self.snippet.as_mut()
    }

    /// Tab (`forward`) or Shift+Tab while a session runs; `false` without one.
    pub(super) fn snippet_step(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        if self.read_only || self.live_snippet(cx).is_none() {
            return false;
        }
        let Some(mut session) = self.snippet.take() else {
            return false;
        };
        let mut jump = Jump::Stayed;
        self.edit(cx, |c, b| jump = c.snippet_jump(b, &mut session, forward));
        if jump != Jump::Finished {
            self.snippet = Some(session);
        }
        self.close_smart_popups(cx);
        self.after_move(cx);
        self.offer_snippet_choices(cx);
        true
    }

    /// Escape or `editor/drop-placeholder`: the session ends, the carets
    /// stay; `false` when none ran.
    pub(super) fn end_snippet(&mut self, cx: &mut Context<Self>) -> bool {
        if self.live_snippet(cx).is_none() {
            return false;
        }
        self.snippet = None;
        cx.notify();
        true
    }

    /// A choice taken from the popup goes to every occurrence of the current
    /// tabstop, as typing would, the carets after it; `false` without a
    /// session (the popup then inserts it as a completion).
    pub(super) fn accept_snippet_choice(&mut self, choice: &str, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.live_snippet(cx) else {
            return false;
        };
        let (sels, _) = session.selections();
        if sels.is_empty() {
            return false;
        }
        let edits: Vec<(Range<usize>, String)> = sels
            .iter()
            .map(|s| (s.range(), choice.to_string()))
            .collect();
        self.edit(cx, |c, b| c.replace_ranges_in_place(b, edits));
        let doc = self.document.read(cx);
        let Some(session) = self.snippet.as_mut() else {
            return true;
        };
        session.sync(&doc.buffer);
        let (sels, primary) = session.selections();
        let carets: Vec<weep_text::Selection> = sels
            .iter()
            .map(|s| weep_text::Selection::caret(s.range().end))
            .collect();
        self.go(cx, |c, b| c.set_selections(b, carets, primary));
        self.after_edit(cx);
        true
    }

    /// A tabstop with choices lists them in the completion popup.
    fn offer_snippet_choices(&mut self, cx: &mut Context<Self>) {
        if let Some((choices, range)) = self.snippet.as_ref().and_then(|s| s.choices()) {
            self.show_snippet_choices(choices, range, cx);
        }
    }

    /// The tabstops to frame, `true` for the current one's.
    pub(super) fn snippet_boxes(&mut self, cx: &App) -> Vec<(Range<usize>, bool)> {
        self.live_snippet(cx).map(|s| s.boxes()).unwrap_or_default()
    }

    pub(super) fn snippet_outdent(&mut self, a: &Outdent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.snippet_step(false, cx) {
            self.outdent(a, w, cx);
        }
    }

    pub(super) fn next_placeholder(
        &mut self,
        _: &NextPlaceholder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.snippet_step(true, cx);
    }

    pub(super) fn previous_placeholder(
        &mut self,
        _: &PreviousPlaceholder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.snippet_step(false, cx);
    }

    pub(super) fn drop_placeholder(
        &mut self,
        _: &DropPlaceholder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_snippet(cx);
    }
}
