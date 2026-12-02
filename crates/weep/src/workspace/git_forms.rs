//! Fleet's forms for three Git surfaces (M10, the git-forms lane; the M10
//! git pass in `docs/fleet-probe.md`):
//!
//! - **The History tool's chips** (history-01..04): each opens a filter
//!   menu (`ContextMenu::with_filter`) hung under it. The branch chip's
//!   field reads "Branch" over the local and remote branches, a ref at
//!   HEAD's commit written `* main` (`weep_git::HistoryRef`); the path
//!   chip's "Path" over a "Recent" section of the scopes chosen before
//!   (`hunks (git root)` first), typing searching the tracked files; the
//!   author chip's "Author" over "all users", "me" (`user.name`) and each
//!   author listed.
//! - **The main menu's Git rows** (menu-01, -02): Commit..., Sync, Push,
//!   Pull, Fetch / Show History, New Branch..., Branches... / Current File
//!   › (File History, Toggle Git Blame, Compare with Branch..., Compare
//!   with Commit...) / Create Git Repository..., Clone.... Push is grey with
//!   nothing to push and "Create Git Repository..." inside a repository, as
//!   in Fleet; the two Compare rows and Clone... are grey until WEEP has
//!   them (`git/compare-with-branch`, `git/compare-with-commit`,
//!   `git/clone`).
//! - `git/fetch`, `git/pull-and-push` (Sync) and `git/init` ("Create Git
//!   Repository...", `git init` in the workspace's folder), plain git
//!   through `weep-git`.

use super::*;
use crate::actions::{GitFetch, GitInit, GitPullAndPush};
use crate::git_tool::{AuthorFilter, HistoryChip};
use crate::menu::{ContextMenu, MenuEntry, MenuEvent, SearchFn};

/// The most rows the path chip's search lists.
const PATH_RESULTS: usize = 50;

impl Workspace {
    /// The main menu's Git submenu, in Fleet's rows and order.
    pub(super) fn main_git_menu(&self, cx: &App) -> Vec<MenuEntry> {
        let row = |label: &str, id: &str, enabled: bool| -> Option<MenuEntry> {
            let mut entry = MenuEntry::labelled(label.to_string(), id, cx)?;
            if let MenuEntry::Item(item) = &mut entry {
                item.enabled = enabled;
            }
            Some(entry)
        };
        let in_repo = self.repo.is_some();
        let can_push = in_repo && self.git_tool.read(cx).can_push();
        let mut entries: Vec<MenuEntry> = [
            row("Commit...", "git/commit/jump-to-tool", in_repo),
            row("Sync", "git/pull-and-push", in_repo),
            row("Push", "git/push", can_push),
            row("Pull", "git/pull", in_repo),
            row("Fetch", "git/fetch", in_repo),
        ]
        .into_iter()
        .flatten()
        .collect();
        entries.push(MenuEntry::Separator);
        entries.extend(
            [
                row("Show History", "git/history/jump-to-tool", in_repo),
                row("New Branch...", "git/new-branch", in_repo),
                row("Branches...", "git/branches", in_repo),
            ]
            .into_iter()
            .flatten(),
        );
        entries.push(MenuEntry::Separator);
        let mut current_file: Vec<MenuEntry> = [
            row("File History", "git/file-history", in_repo),
            row("Toggle Git Blame", "git/toggle-blame", in_repo),
        ]
        .into_iter()
        .flatten()
        .collect();
        // Not in WEEP yet: Fleet's `git/compare-with-branch` and
        // `git/compare-with-commit`.
        current_file.push(MenuEntry::disabled("Compare with Branch..."));
        current_file.push(MenuEntry::disabled("Compare with Commit..."));
        entries.push(MenuEntry::submenu("Current File", current_file));
        entries.push(MenuEntry::Separator);
        entries.extend(row("Create Git Repository...", "git/init", !in_repo));
        // `git/clone` asks for a URL and goes to the network: not built.
        entries.push(MenuEntry::disabled("Clone..."));
        entries
    }

    /// `git/fetch`: every remote, git's report in a notification.
    pub(super) fn git_fetch(&mut self, _: &GitFetch, _: &mut Window, cx: &mut Context<Self>) {
        self.run_git("Fetch", |repo| repo.fetch_report(), cx);
    }

    /// `git/pull-and-push` (the menu's Sync): a pull, then a push.
    pub(super) fn git_pull_and_push(
        &mut self,
        _: &GitPullAndPush,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_git("Sync", |repo| repo.pull_and_push(), cx);
    }

    /// `git/init` ("Create Git Repository..."): `git init` in the
    /// workspace's folder, then every Git view reads the new repository.
    pub(super) fn git_init(&mut self, _: &GitInit, _: &mut Window, cx: &mut Context<Self>) {
        if self.repo.is_some() {
            return;
        }
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_spawn(async move {
                    weep_git::Repo::init(&root).map_err(|e| format!("{e:#}"))
                })
                .await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(repo) => {
                    this.repo = Some(repo.clone());
                    let tool_repo = Some(repo.clone());
                    this.git_tool.update(cx, |t, cx| t.set_repo(tool_repo, cx));
                    this.history_tool
                        .update(cx, |t, cx| t.set_repo(Some(repo), cx));
                    this.refresh_git(cx);
                    this.files_changed(cx);
                }
                Err(e) => this.notify_error("Create Git Repository failed", e, cx),
            });
        })
        .detach();
    }

    /// A History tool chip's filter menu, hung at `at` (under the chip).
    pub(super) fn show_history_chip(
        &mut self,
        which: HistoryChip,
        at: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let tool = self.history_tool.clone();
        let (entries, placeholder, search): (Vec<MenuEntry>, &str, Option<SearchFn>) = match which {
            HistoryChip::Branch => {
                let entries = repo
                    .history_refs()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|r| {
                        let tool = tool.clone();
                        let name = r.name.clone();
                        MenuEntry::custom(r.label(), move |_, cx| {
                            let chosen = Some(name.clone());
                            tool.update(cx, |t, cx| t.set_branch(chosen, cx));
                        })
                    })
                    .collect();
                (entries, "Branch", None)
            }
            HistoryChip::Scope => {
                let scope_row = |scope: Option<PathBuf>| {
                    let label = match &scope {
                        Some(path) => path
                            .strip_prefix(&repo.root)
                            .unwrap_or(path)
                            .to_string_lossy()
                            .replace('\\', "/"),
                        None => crate::git_tool::git_root_label(&repo.root),
                    };
                    let tool = tool.clone();
                    MenuEntry::custom(label, move |_, cx| {
                        let scope = scope.clone();
                        tool.update(cx, |t, cx| t.set_file(scope, cx));
                    })
                };
                let mut entries = vec![MenuEntry::Section("Recent".into())];
                entries.extend(
                    tool.read(cx)
                        .recent_scopes()
                        .iter()
                        .cloned()
                        .map(&scope_row),
                );
                // Typing searches the tracked files, read once as the menu opens.
                let files = Rc::new(repo.tracked_files().unwrap_or_default());
                let root = repo.root.clone();
                let search_tool = tool.clone();
                let search: SearchFn = Rc::new(move |query: &str| {
                    let query = query.trim().to_lowercase();
                    files
                        .iter()
                        .filter(|f| f.to_lowercase().contains(&query))
                        .take(PATH_RESULTS)
                        .map(|f| {
                            let path = root.join(f);
                            let tool = search_tool.clone();
                            MenuEntry::custom(f.clone(), move |_, cx| {
                                let file = Some(path.clone());
                                tool.update(cx, |t, cx| t.set_file(file, cx));
                            })
                        })
                        .collect()
                });
                (entries, "Path", Some(search))
            }
            HistoryChip::Author => {
                let all = tool.clone();
                let mut entries = vec![MenuEntry::custom("all users", move |_, cx| {
                    all.update(cx, |t, cx| t.set_author(None, cx));
                })];
                if let Some(me) = repo.user_name() {
                    let tool = tool.clone();
                    entries.push(MenuEntry::custom("me", move |_, cx| {
                        let me = Some(AuthorFilter::Me(me.clone()));
                        tool.update(cx, |t, cx| t.set_author(me, cx));
                    }));
                }
                for author in tool.read(cx).authors() {
                    let tool = tool.clone();
                    let name = author.clone();
                    entries.push(MenuEntry::custom(author, move |_, cx| {
                        let author = Some(AuthorFilter::Named(name.clone()));
                        tool.update(cx, |t, cx| t.set_author(author, cx));
                    }));
                }
                (entries, "Author", None)
            }
        };
        let menu =
            cx.new(|cx| ContextMenu::with_filter(entries, placeholder, search, at, None, cx));
        // The chip shows its menu open until the menu goes.
        tool.update(cx, |t, cx| t.set_open_chip(Some(which), cx));
        let closed = tool.clone();
        cx.subscribe(&menu, move |_, _, _: &MenuEvent, cx| {
            closed.update(cx, |t, cx| t.set_open_chip(None, cx));
        })
        .detach();
        let released = tool.clone();
        cx.observe_release(&menu, move |_, _, cx| {
            released.update(cx, |t, cx| t.set_open_chip(None, cx));
        })
        .detach();
        self.show_menu(menu, cx);
    }
}
