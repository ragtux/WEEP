//! Run icons on the tests a file's syntax tree shows (the web pack,
//! `docs/web/tests.md`): `describe` and `it` calls in a JavaScript or
//! TypeScript file get the gutter's run icon, as Rust's tests get theirs
//! from rust-analyzer's runnables (`smart/runnables.rs`). No language's
//! name is here: a document of a language whose row has test runners and
//! whose grammar shows test calls (`weep_syntax::testcalls`) is watched,
//! and the first of the row's runners that claims the file
//! (`Runner::claims_source`) makes each call a configuration in memory
//! (`run_icons.rs`). The gutter, the menu and the clicks are the run
//! icons' own; what an icon starts goes to the Tests tool as any test
//! configuration does (`tests.rs`).
//!
//! Rule 4: a file with no test call touches no disk; a file with some
//! has its project's manifest and the runners' configuration files read
//! when it opens, when it is saved and when its imports change, never at
//! every edit; nothing is started until the user clicks an icon. The
//! icons follow an edit at once (their anchors move through the edit
//! log) and are read anew 250 ms after the last one, as a server's are.

use super::*;
use crate::document::DocumentEvent;
use crate::run_icons::{source_owner, source_rows, RunIcons, SourceOwner};
use gpui::Subscription;
use std::collections::HashMap;
use weep_run::testing::SourceFile;

/// A document whose tests the syntax tree names.
struct Watched {
    _events: Subscription,
    /// The last change's number: only its refresh counts.
    epoch: u64,
    /// What the file imported when its owner was asked for.
    imports: Vec<String>,
    /// The runner that claims the file's tests (`None` inside: none
    /// does); `None` until asked.
    owner: Option<Option<SourceOwner>>,
}

#[derive(Default)]
pub(super) struct State {
    docs: HashMap<EntityId, Watched>,
}

impl Workspace {
    /// A document opened: watched when its language has test runners and
    /// its grammar shows test calls.
    pub(super) fn test_icons_document_opened(
        &mut self,
        doc: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        let watch = {
            let d = doc.read(cx);
            let row = d.path.as_deref().and_then(weep_lang::of_path);
            row.is_some_and(|row| crate::pack::test_runners(row).next().is_some())
                && d.language.is_some_and(weep_syntax::testcalls::reads)
        };
        if !watch {
            return;
        }
        let events = cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| match event {
            DocumentEvent::Changed => this.test_icons_later(&doc, false, cx),
            // The project's files may say something else by now.
            DocumentEvent::Saved => this.test_icons_later(&doc, true, cx),
            DocumentEvent::StatusChanged => {}
        });
        let documents = &self.documents;
        let docs = &mut self.test_icons.docs;
        docs.retain(|id, _| documents.iter().any(|d| d.entity_id() == *id));
        docs.insert(
            doc.entity_id(),
            Watched {
                _events: events,
                epoch: 0,
                imports: Vec::new(),
                owner: None,
            },
        );
        self.test_icons_refresh(doc, cx);
    }

    /// Reads the icons anew 250 ms after the last change; `again` asks
    /// for the file's runner anew too.
    fn test_icons_later(&mut self, doc: &Entity<Document>, again: bool, cx: &mut Context<Self>) {
        let Some(watched) = self.test_icons.docs.get_mut(&doc.entity_id()) else {
            return;
        };
        watched.epoch += 1;
        if again {
            watched.owner = None;
        }
        let epoch = watched.epoch;
        let doc = doc.downgrade();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(doc) = doc.upgrade() else { return };
                let last = this
                    .test_icons
                    .docs
                    .get(&doc.entity_id())
                    .is_some_and(|w| w.epoch == epoch);
                if last {
                    this.test_icons_refresh(&doc, cx);
                }
            });
        })
        .detach();
    }

    /// The document's test calls as its run icons.
    fn test_icons_refresh(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        let id = doc.entity_id();
        let Some(path) = doc.read(cx).path.clone() else {
            return;
        };
        let read = doc.update(cx, |d, _| {
            let text = d.buffer.text();
            let tree = d.syntax()?;
            Some((tree.test_calls(&text), tree.imports(&text)))
        });
        let Some((calls, imports)) = read.filter(|(calls, _)| !calls.is_empty()) else {
            // No test in it: nothing is asked of the disk.
            doc.update(cx, |d, cx| d.set_source_icons(None, cx));
            return;
        };
        let root = self.root.clone();
        let file = SourceFile {
            path: &path,
            root: &root,
            imports: &imports,
        };
        let Some(watched) = self.test_icons.docs.get_mut(&id) else {
            return;
        };
        if watched.owner.is_none() || watched.imports != imports {
            let runners = weep_lang::of_path(&path)
                .into_iter()
                .flat_map(crate::pack::test_runners);
            watched.owner = Some(source_owner(runners, &file));
            watched.imports = imports.clone();
        }
        let Some(Some(owner)) = watched.owner.clone() else {
            doc.update(cx, |d, cx| d.set_source_icons(None, cx));
            return;
        };
        doc.update(cx, |d, cx| {
            let rows = source_rows(&owner, &file, &calls, &d.buffer);
            let icons = RunIcons::from_source(&path, d.buffer.version(), rows);
            d.set_source_icons(Some(icons), cx);
        });
    }
}
