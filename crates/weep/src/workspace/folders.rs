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
//! git-ignored files and hides dotfiles until `toggle-hidden-files`. Neither
//! watches a folder holding a `CACHEDIR.TAG` (`watch::CACHE_TAG`).
//!
//! One walk for the index runs at a time ([`Walks`]); one asked for meanwhile
//! runs after it. The index's folders are always the stamps of the walk
//! whose index Goto has, or later stamps a look took and reported a change
//! in: a look that a walk started during is dropped, as the walk read the
//! disk after it began and its stamps go with its index. No look starts
//! while a walk runs, so WEEP's own create, rename or delete (a
//! `files_changed`, a walk) is not seen again as another program's.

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
    /// The walks for the index.
    pub(super) walks: Walks,
}

impl Default for Folders {
    fn default() -> Self {
        Folders {
            index: Some(Stamps::default()),
            walked: None,
            tree: Some(Stamps::default()),
            due: Instant::now(),
            walks: Walks::default(),
        }
    }
}

/// The walks for the index: one at a time, each with its generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Walks {
    /// The generation of the newest walk started.
    started: u64,
    running: bool,
    /// Another walk was asked for while one ran.
    again: bool,
}

impl Walks {
    /// A walk asked for: its generation when it may start now, None when one
    /// is running (it runs again after that one).
    pub(super) fn start(&mut self) -> Option<u64> {
        if self.running {
            self.again = true;
            return None;
        }
        self.running = true;
        self.started += 1;
        Some(self.started)
    }

    /// The walk `generation` ended: whether its index and stamps are taken
    /// (only the newest walk's are), and whether another is to start.
    pub(super) fn end(&mut self, generation: u64) -> (bool, bool) {
        let newest = generation == self.started;
        if newest {
            self.running = false;
        }
        (newest, newest && std::mem::take(&mut self.again))
    }

    pub(super) fn running(&self) -> bool {
        self.running
    }

    /// The generation of the newest walk started, for a look to tell
    /// whether one started while it looked.
    fn generation(&self) -> u64 {
        self.started
    }
}

/// When the next look is due after `took` was spent on the last look and
/// what it led to: the poll comes a second apart, so a long one skips some
/// of them (`next_look`).
fn due_after(took: Duration) -> Instant {
    Instant::now() + next_look(took) - Duration::from_secs(1)
}

impl Workspace {
    /// A walk for the index ended, `took` long: its folders are the ones
    /// watched for it, replacing any a look took before, and the next look
    /// waits by its time too.
    pub(super) fn folders_walked(&mut self, stamps: Stamps, took: Duration) {
        match self.folders.index.as_mut() {
            Some(index) => *index = stamps,
            None => self.folders.walked = Some(stamps),
        }
        self.folders.due = self.folders.due.max(due_after(took));
    }

    /// On the disk poll: a look at the watched folders when one is due and
    /// neither a look nor a walk is under way.
    pub(super) fn watch_folders(&mut self, cx: &mut Context<Self>) {
        if Instant::now() < self.folders.due || self.folders.walks.running() {
            return;
        }
        let (Some(mut index), Some(mut tree)) =
            (self.folders.index.take(), self.folders.tree.take())
        else {
            return;
        };
        if let Some(walked) = self.folders.walked.take() {
            index = walked;
        }
        tree.follow(self.file_tree.read(cx).watched());
        let generation = self.folders.walks.generation();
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
                // A walk started while this look ran: its stamps, taken
                // with its index, stand instead of the look's (now, or
                // when it ends), and what it missed the next look finds.
                let walked = this.folders.walks.generation() != generation;
                this.folders.index = Some(match this.folders.walked.take() {
                    Some(stamps) if walked => stamps,
                    _ => index,
                });
                this.folders.tree = Some(tree);
                let start = Instant::now();
                if in_index && !walked {
                    this.files_changed(cx);
                } else if in_tree {
                    this.file_tree.update(cx, |tree, cx| tree.reload(cx));
                    this.refresh_git(cx);
                }
                // The walk `files_changed` started counts when it ends.
                this.folders.due = this.folders.due.max(due_after(took + start.elapsed()));
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_walk_runs_at_a_time_and_one_asked_for_meanwhile_runs_after() {
        let mut walks = Walks::default();
        assert_eq!(walks.start(), Some(1));
        assert!(walks.running());
        // Asked for twice while it runs: one more walk, not two.
        assert_eq!(walks.start(), None);
        assert_eq!(walks.start(), None);
        assert_eq!(walks.end(1), (true, true));
        assert!(!walks.running());
        assert_eq!(walks.start(), Some(2));
        assert_eq!(walks.end(2), (true, false));
        assert_eq!(walks.start(), Some(3));
        // An older walk's end is not taken and leaves the newest running.
        assert_eq!(walks.end(2), (false, false));
        assert!(walks.running());
        assert_eq!(walks.end(3), (true, false));
    }
}
