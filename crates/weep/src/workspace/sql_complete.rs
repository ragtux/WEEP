//! The databases pack, step 8: completion in a `.sql` file from the
//! catalog of the connection it is attached to (`weep-db::complete`). No
//! language server serves SQL, so this answers the editor's completion
//! requests itself, as the crates lane does for a manifest
//! (`workspace/manifest.rs`), in the same popup.
//!
//! The hooks the shared files call (`workspace/smart.rs`):
//!
//! - `Workspace::sql_editor_created`, from `smart_editor_created`: a SQL
//!   file's view gets the completion popup, with `.` as its trigger char.
//! - `Workspace::sql_completion`, from `Workspace::complete` when
//!   `completion_lane` says SQL (typed or Ctrl+Space): a SQL file's
//!   completion is answered here, no server asked.
//! - `Workspace::sql_owns` and `sql_editor_event`: its other requests (an
//!   accepted or resolved item, a problem card's fixes) go to no server.
//!
//! The catalog is the store's for the file's connection (the one the
//! console runs it on, `workspace/console.rs`): the one last read, or the
//! cache's before a connect. With no connection chosen, or none read and
//! none cached, keywords only. Nothing here connects or queries.
//!
//! The first inspections (`weep-db::inspect`) go the same way: from
//! `document_for` (`workspace.rs`), `sql_document_opened` watches a SQL
//! file's document and, after each edit has rested and whenever a
//! connection's catalog changes, sets its problems under their own source
//! (`Document::set_diagnostics_from`), beside the console's error marks.

use super::*;
use crate::database_store::StoreEvent;
use crate::document::{DocumentEvent, Problem, Severity};
use crate::editor::smart::Candidate;
use gpui::{Subscription, WeakEntity};
use std::sync::atomic::{AtomicU64, Ordering};
use weep_db::complete::{self, ItemKind};
use weep_db::inspect;
use weep_db::Driver;
use weep_lsp::lsp_types::{
    self as lsp, CompletionItem, CompletionItemKind, CompletionItemLabelDetails,
};

/// The chars after which a SQL file's view asks for completion by itself
/// (beside a word typed): a qualifier's dot.
const TRIGGERS: [char; 1] = ['.'];

/// Bumped by each request; a slower answer to an older one is dropped.
static EPOCH: AtomicU64 = AtomicU64::new(0);

/// The document's diagnostic source the inspections write.
pub(super) const INSPECTIONS: &str = "weep-sql-inspections";
/// How long after the last edit a SQL file is inspected again.
const INSPECT_DELAY: Duration = Duration::from_millis(500);

/// The SQL files' documents watched for the inspections.
#[derive(Default)]
pub(super) struct SqlState {
    docs: Vec<(WeakEntity<Document>, Subscription)>,
    store: Option<Subscription>,
}

fn problem(f: &inspect::Finding) -> Problem {
    Problem {
        range: f.range.clone(),
        message: f.message.clone(),
        severity: match f.severity {
            inspect::Severity::Error => Severity::Error,
            inspect::Severity::Weak => Severity::Weak,
        },
        unused: false,
        deprecated: false,
        diagnostic: None,
    }
}

fn kind(kind: ItemKind) -> CompletionItemKind {
    match kind {
        ItemKind::Keyword => CompletionItemKind::KEYWORD,
        ItemKind::Schema => CompletionItemKind::MODULE,
        ItemKind::Table => CompletionItemKind::STRUCT,
        ItemKind::View => CompletionItemKind::INTERFACE,
        ItemKind::Column => CompletionItemKind::FIELD,
        ItemKind::Routine => CompletionItemKind::FUNCTION,
        ItemKind::Alias => CompletionItemKind::VARIABLE,
        ItemKind::Join => CompletionItemKind::SNIPPET,
    }
}

/// The editor's candidates for the items, in their order on equal scores.
fn candidates(completion: complete::Completion) -> Vec<Candidate> {
    let replace = completion.replace;
    completion
        .items
        .into_iter()
        .enumerate()
        .map(|(i, it)| Candidate {
            item: CompletionItem {
                label: it.label,
                kind: Some(kind(it.kind)),
                label_details: (it.label_detail.is_some() || it.detail.is_some()).then(|| {
                    CompletionItemLabelDetails {
                        detail: it.label_detail,
                        description: it.detail,
                    }
                }),
                sort_text: Some(format!("{i:05}")),
                filter_text: Some(it.filter),
                insert_text: Some(it.insert),
                insert_text_format: Some(if it.snippet {
                    lsp::InsertTextFormat::SNIPPET
                } else {
                    lsp::InsertTextFormat::PLAIN_TEXT
                }),
                ..Default::default()
            },
            server: None,
            replace: Some(replace.clone()),
            additional: Vec::new(),
        })
        .collect()
}

impl Workspace {
    /// A document was made: a SQL file's is inspected now and after edits.
    pub(super) fn sql_document_opened(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        if !doc.read(cx).path.as_deref().is_some_and(console::is_sql) {
            return;
        }
        if self.sql.store.is_none() {
            // A catalog read or a connection's change: every file again.
            let store = self.databases.store.clone();
            let sub = cx.subscribe(&store, |this, _, event: &StoreEvent, cx| {
                if matches!(event, StoreEvent::Connection(_) | StoreEvent::Connections) {
                    let docs: Vec<Entity<Document>> = this
                        .sql
                        .docs
                        .iter()
                        .filter_map(|(d, _)| d.upgrade())
                        .collect();
                    for doc in docs {
                        this.sql_inspect(&doc, Duration::ZERO, cx);
                    }
                }
            });
            self.sql.store = Some(sub);
        }
        let events = cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| {
            if matches!(event, DocumentEvent::Changed) {
                this.sql_inspect(&doc, INSPECT_DELAY, cx);
            }
        });
        self.sql.docs.retain(|(d, _)| d.upgrade().is_some());
        self.sql.docs.push((doc.downgrade(), events));
        self.sql_inspect(doc, Duration::ZERO, cx);
    }

    /// A file was given another connection: what its names mean has
    /// changed with the catalog they are looked up in, so it is inspected
    /// again now and not only at its next edit.
    pub(super) fn sql_connection_chosen(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let docs: Vec<Entity<Document>> = self
            .sql
            .docs
            .iter()
            .filter_map(|(d, _)| d.upgrade())
            .filter(|d| d.read(cx).path.as_deref() == Some(path))
            .collect();
        for doc in docs {
            self.sql_inspect(&doc, Duration::ZERO, cx);
        }
    }

    /// Inspects a SQL file after `delay`, unless it was edited meanwhile
    /// (that edit's own turn comes after it).
    fn sql_inspect(&mut self, doc: &Entity<Document>, delay: Duration, cx: &mut Context<Self>) {
        let Some(path) = doc.read(cx).path.clone() else {
            return;
        };
        let version = doc.read(cx).buffer.version();
        let doc = doc.clone();
        cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let Ok(Some((text, driver, catalog))) = this.update(cx, |this, cx| {
                let d = doc.read(cx);
                if d.buffer.version() != version {
                    return None;
                }
                let (driver, catalog) = match this.console_connection(&path, cx) {
                    Some(info) => (info.driver, info.catalog),
                    None => (Driver::Other(String::new()), None),
                };
                Some((d.buffer.text(), driver, catalog))
            }) else {
                return;
            };
            let findings = cx
                .background_spawn(
                    async move { inspect::inspect(&text, &driver, catalog.as_deref()) },
                )
                .await;
            let _ = this.update(cx, |_, cx| {
                doc.update(cx, |d, cx| {
                    if d.buffer.version() == version {
                        let problems = findings.iter().map(problem).collect();
                        d.set_diagnostics_from(INSPECTIONS, version, problems, cx);
                    }
                })
            });
        })
        .detach();
    }

    fn is_sql_editor(editor: &Entity<EditorView>, cx: &App) -> bool {
        editor
            .read(cx)
            .path(cx)
            .is_some_and(|p| console::is_sql(&p))
    }

    /// Whether `editor` shows a SQL file, set up here for completion.
    pub(super) fn sql_editor_created(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !Self::is_sql_editor(editor, cx) {
            return false;
        }
        editor.update(cx, |e, cx| {
            e.set_smart(true, TRIGGERS.to_vec(), Vec::new(), cx)
        });
        true
    }

    /// A SQL file's view: its requests go to no server.
    pub(super) fn sql_owns(&self, editor: &Entity<EditorView>, cx: &App) -> bool {
        Self::is_sql_editor(editor, cx)
    }

    /// A SQL file's requests other than completion: a problem card's fixes
    /// are none (the console's error marks have none); the rest is dropped.
    pub(super) fn sql_editor_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &EditorEvent,
        cx: &mut Context<Self>,
    ) {
        if let EditorEvent::ProblemFixes(ix) = event {
            editor.update(cx, |e, cx| e.set_fixes(*ix, Vec::new(), cx));
        }
    }

    /// Completion at the caret of a SQL file's view, worked out in the
    /// background from the attached connection's catalog. Nothing where the
    /// view is no SQL file's.
    pub(super) fn sql_completion(
        &mut self,
        editor: &Entity<EditorView>,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = editor.read(cx).path(cx).filter(|p| console::is_sql(p)) else {
            return;
        };
        let (text, caret, version) = editor.update(cx, |e, cx| {
            let caret = e.caret(cx);
            let b = &e.document.read(cx).buffer;
            (b.text(), caret, b.version())
        });
        // The popup comes by itself only after a name's char or a dot: an
        // auto popup that waited past a `;` or a space would open on keywords
        // with nothing typed, and the next Enter would take one.
        let before = text[..text
            .char_indices()
            .nth(caret)
            .map_or(text.len(), |(b, _)| b)]
            .chars()
            .next_back();
        let typed = before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '"'));
        if !explicit && !typed {
            return;
        }
        let (driver, catalog) = match self.console_connection(&path, cx) {
            Some(info) => (info.driver, info.catalog),
            // No connection: standard SQL's keywords alone.
            None => (Driver::Other(String::new()), None),
        };
        let epoch = EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
        let editor = editor.clone();
        cx.spawn(async move |this, cx| {
            let completion = cx
                .background_spawn(async move {
                    complete::complete(
                        &text,
                        caret,
                        complete::Context {
                            driver: &driver,
                            catalog: catalog.as_deref(),
                        },
                    )
                })
                .await;
            if EPOCH.load(Ordering::SeqCst) != epoch {
                return;
            }
            let candidates = candidates(completion);
            let _ = this.update(cx, |_, cx| {
                editor.update(cx, |e, cx| {
                    e.show_completions(candidates, version, false, explicit, cx)
                })
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_keep_their_order_and_replace_the_typed_name() {
        let completion = complete::complete(
            "select * from orders o where o.",
            31,
            complete::Context {
                driver: &Driver::Sqlite,
                catalog: None,
            },
        );
        assert!(candidates(completion).is_empty());
        let completion = complete::complete(
            "sel",
            3,
            complete::Context {
                driver: &Driver::Sqlite,
                catalog: None,
            },
        );
        let c = candidates(completion);
        assert_eq!(c[0].item.label, "select");
        assert_eq!(c[0].item.sort_text.as_deref(), Some("00000"));
        assert_eq!(c[0].item.kind, Some(CompletionItemKind::KEYWORD));
        assert_eq!(c[0].replace, Some(0..3));
    }
}
