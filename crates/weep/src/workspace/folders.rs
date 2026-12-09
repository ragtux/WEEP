//! Files another program creates, deletes or renames while WEEP runs (a
//! shell, a build, git): the disk poll looks at the folders the file index
//! walked and the folders the Files tool has open (`weep_search::watch`),
//! off the main thread. A change in the index's folders is a change of the
//! workspace's files (`files_changed`: the tree, the index behind Goto, the
//! Search and TODO tools, git); one only in a folder the tree shows and the
//! index skips (git-ignored, as `target/`) reloads the tree alone.
//!
//! Each side keeps the rules it has: the index takes hidden files and
//! leaves out what `.gitignore` and `files.exclude` name, the tree shows
//! git-ignored files and hides dotfiles until `toggle-hidden-files`.

use super::*;
use std::time::{Duration, Instant};
use weep_search::watch::{next_look, Stamps};

/// The folders watched and when the next look is due.
pub(super) struct Folders {
    /// The index's folders, None while a look has them.
    index: Option<Stamps>,
    /// A new walk's folders, waiting for the look that has `index` to end.
    walked: Option<Stamps>,
    /// The tree's open folders as last looked at, None while a look has them.
    tree: Option<Stamps>,
    due: Instant,
}

impl Default for Folders {
    fn default() -> Self {
        Folders {
            index: Some(Stamps::default()),
            walked: None,
            tree: Some(Stamps::default()),
            due: Instant::now(),
        }
    }
}

impl Workspace {
    /// A walk for the index ended: its folders are the ones watched for it.
    pub(super) fn folders_walked(&mut self, stamps: Stamps) {
        match self.folders.index.as_mut() {
            Some(index) => index.follow(stamps),
            None => self.folders.walked = Some(stamps),
        }
    }

    /// On the disk poll: a look at the watched folders when one is due and
    /// none is under way.
    pub(super) fn watch_folders(&mut self, cx: &mut Context<Self>) {
        if Instant::now() < self.folders.due {
            return;
        }
        let (Some(mut index), Some(mut tree)) =
            (self.folders.index.take(), self.folders.tree.take())
        else {
            return;
        };
        if let Some(walked) = self.folders.walked.take() {
            index.follow(walked);
        }
        tree.follow(self.file_tree.read(cx).watched());
        cx.spawn(async move |this, cx| {
            let (index, tree, in_index, in_tree, took) = cx
                .background_spawn(async move {
                    let start = Instant::now();
                    let in_index = !index.check().is_empty();
                    let in_tree = !tree.check().is_empty();
                    (index, tree, in_index, in_tree, start.elapsed())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.folders.index = Some(index);
                this.folders.tree = Some(tree);
                // The poll comes a second apart: a look that took long
                // skips some of them (`next_look`).
                this.folders.due = Instant::now() + next_look(took) - Duration::from_secs(1);
                if in_index {
                    this.files_changed(cx);
                } else if in_tree {
                    this.file_tree.update(cx, |tree, cx| tree.reload(cx));
                    this.refresh_git(cx);
                }
            });
        })
        .detach();
    }
}
