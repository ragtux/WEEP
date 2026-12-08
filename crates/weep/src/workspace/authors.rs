//! M12: the author as code vision (`code_author.rs`): which files' blame
//! is read, and when. Once a second, on the disk poll, the documents shown
//! in an editor (a split's active tab, an editor tab docked in a panel)
//! that lie in the workspace's repository, hold their saved text and have
//! a declaration to show an author over are blamed off the main thread,
//! each only when HEAD's commit or the file's modification time differs
//! from what its last blame was read against (a save, a commit, a branch
//! change). HEAD is read again every fifth tick. Nothing runs while
//! `weep.editor.showCodeAuthor` or `editor.showCodeVision` is off, for a
//! file outside the repository, or while no such file is on screen.

use super::{Tab, Workspace};
use crate::document::{AuthorKey, Document};
use gpui::{AppContext, Context, Entity};
use std::path::PathBuf;

/// HEAD is read again every this many ticks of the disk poll.
const HEAD_EVERY: u32 = 5;

#[derive(Default)]
pub(super) struct Authors {
    /// A blame is being read; the next tick waits for it.
    running: bool,
    /// HEAD's commit as last read (`None` inside: an unborn branch); `None`
    /// before the first read.
    head: Option<Option<String>>,
    /// A document holds a blame, to forget them once the key goes off.
    any: bool,
}

impl Workspace {
    /// The documents on screen that would show an author entry.
    fn author_documents(&self, cx: &mut Context<Self>) -> Vec<Entity<Document>> {
        let editors = self
            .panes
            .iter()
            .filter_map(|pane| pane.active_tab())
            .chain(self.docked.iter().map(|(_, tab)| tab))
            .filter_map(Tab::editor);
        let mut docs: Vec<Entity<Document>> = Vec::new();
        for editor in editors {
            let doc = editor.read(cx).document.clone();
            if !docs.contains(&doc) {
                docs.push(doc);
            }
        }
        docs
    }

    /// Reads the blame of the files that need it again (see the module's
    /// words); called on each tick of the disk poll.
    pub(super) fn refresh_authors(&mut self, cx: &mut Context<Self>) {
        let settings = Self::settings(cx);
        let on = settings.weep_editor_show_code_author() && settings.editor_show_code_vision();
        if !on {
            if std::mem::take(&mut self.authors.any) {
                for doc in self.documents.clone() {
                    doc.update(cx, |d, cx| d.set_author_blame(None, cx));
                }
            }
            return;
        }
        if self.authors.running {
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let mut docs = Vec::new();
        let mut wanted: Vec<(PathBuf, Option<AuthorKey>, u64)> = Vec::new();
        for doc in self.author_documents(cx) {
            let want = doc.update(cx, |d, _| {
                let path = d.path.clone()?;
                let blamable = path.starts_with(&repo.root)
                    && !d.is_dirty()
                    && !d.is_gone()
                    && d.too_big().is_none()
                    && d.has_declarations();
                blamable.then(|| (path, d.author_key().cloned(), d.buffer.version()))
            });
            if let Some(want) = want {
                docs.push(doc);
                wanted.push(want);
            }
        }
        if wanted.is_empty() {
            return;
        }
        let known = self
            .authors
            .head
            .clone()
            .filter(|_| self.disk_ticks % HEAD_EVERY != 0);
        self.authors.running = true;
        cx.spawn(async move |this, cx| {
            let (head, blames) = cx
                .background_spawn(async move {
                    let head = known.unwrap_or_else(|| repo.head_id());
                    let blames: Vec<(usize, AuthorKey, u64, Vec<weep_git::BlameLine>)> = wanted
                        .into_iter()
                        .enumerate()
                        .filter_map(|(ix, (path, key, version))| {
                            let modified = std::fs::metadata(&path).ok()?.modified().ok();
                            let now = (head.clone(), modified);
                            if key.as_ref() == Some(&now) {
                                return None;
                            }
                            // A file git does not track blames to nothing,
                            // kept until HEAD or the file changes.
                            let lines = repo.blame(&path).unwrap_or_default();
                            Some((ix, now, version, lines))
                        })
                        .collect();
                    (head, blames)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.authors.running = false;
                this.authors.head = Some(head);
                for (ix, key, version, lines) in blames {
                    this.authors.any = true;
                    docs[ix].update(cx, |d, cx| {
                        d.set_author_blame(Some((key, version, lines)), cx)
                    });
                }
            });
        })
        .detach();
    }
}
