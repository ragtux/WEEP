//! The branch tag's menu in Fleet's form (M10, the branch-menu lane;
//! `docs/fleet-probe.md`, "M10 forms: branch-menu"; the shots are the lane's
//! `fleet-shots/branch-menu/` and the git probe's `branch-02`):
//!
//! - "+ Create New Branch...", then the local branches in Fleet's order
//!   (the current one first with its blue dot, then the ones checked out
//!   most recently), each with its "↑n ↓m" in `text.secondary` and, on the
//!   hovered row, the "⋮" button; a row checks its branch out, with the
//!   tooltip "Checkout 'feature'" (not on the current branch, not over the
//!   "⋮");
//! - "Remote Branches ›": a filter submenu headed by Fleet's search row,
//!   "Fetch", then every remote branch, `origin/HEAD` included.
//! - A branch's "⋮": "New Branch from 'x'" (the branch prompt, made from
//!   that branch), "Compare with Current Branch" and "Show Diff with Working
//!   Tree" (grey: they open Fleet's Compare tool, which WEEP lacks, as the
//!   main menu's "Compare with Branch..." is grey), Push (a new remote
//!   branch asks its name first, Fleet's "Push to a New Remote Branch"),
//!   Fetch (grey without an upstream), Delete in red (no question; the
//!   toast's "Restore" brings the branch back).
//! - The current branch's "⋮": Push, Pull, Pull & Push, Fetch (the Git
//!   actions with their chords).

use super::*;
use crate::menu::{MenuEntry, MenuIcon, RowExtra};
use weep_git::BranchRow;

impl Workspace {
    /// The menu at `position` (the tag's click, the Git tool's chip,
    /// `git/branches`).
    pub(super) fn branch_tag_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let theme = cx.global::<Theme>().clone();
        let mut entries: Vec<MenuEntry> =
            MenuEntry::labelled("Create New Branch...", "git/new-branch", cx)
                .into_iter()
                .collect();
        if let Some(MenuEntry::Item(item)) = entries.first_mut() {
            item.icon = Some(MenuIcon {
                path: "expui/general/add".into(),
                color: theme.icon_primary,
                glyph: "+",
            });
        }
        let rows = repo.branch_rows().unwrap_or_else(|e| {
            eprintln!("weep: {e:#}");
            Vec::new()
        });
        for row in &rows {
            let mut entry = MenuEntry::custom(row.name.clone(), self.checkout_fn(&row.name, cx));
            if let Some(extra) = entry.extra_mut() {
                *extra = RowExtra {
                    detail: Some(row.counts_text().into()),
                    dot: row.current.then_some(theme.icon_blue),
                    icon_room: true,
                    color: None,
                    more: Some(Rc::new(self.branch_more_rows(row, cx))),
                    tooltip: (!row.current).then(|| format!("Checkout '{}'", row.name).into()),
                    title: false,
                };
            }
            entries.push(entry);
        }
        // "Remote Branches ›": Fetch, then each remote branch with the
        // counts of the local branch tracking it (estimate: Fleet's "↑0
        // ↓0" there were all zero).
        let mut remote: Vec<MenuEntry> = Vec::new();
        let weak = cx.weak_entity();
        remote.push(MenuEntry::custom("Fetch", move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.run_git("Fetch", |repo| repo.fetch_report(), cx)
            });
        }));
        let remotes = repo.remote_branch_rows();
        if !remotes.is_empty() {
            remote.push(MenuEntry::Separator);
        }
        for branch in remotes {
            let counts = rows
                .iter()
                .find(|r| r.upstream.as_deref() == Some(branch.name.as_str()))
                .map(BranchRow::counts_text)
                .unwrap_or_else(|| "↑0 ↓0".to_string());
            let local = branch.local_name().to_string();
            let mut entry = MenuEntry::custom(branch.name.clone(), self.checkout_fn(&local, cx));
            if let Some(extra) = entry.extra_mut() {
                extra.detail = Some(counts.into());
            }
            remote.push(entry);
        }
        entries.push(MenuEntry::filtered_submenu(
            "Remote Branches",
            "Search",
            remote,
        ));
        self.open_menu(entries, position, None, cx);
    }

    /// What a branch row's click runs: `git checkout`, then Fleet's toast.
    fn checkout_fn(
        &self,
        name: &str,
        cx: &mut Context<Self>,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let repo = self.repo.clone();
        let weak = cx.weak_entity();
        let name = name.to_string();
        move |_: &mut Window, cx: &mut App| {
            let Some(repo) = repo.as_ref() else {
                return;
            };
            let result = repo.checkout_report(&name);
            let name = name.clone();
            let _ = weak.update(cx, |this, cx| {
                this.report_checkout(&name, result.map_err(|e| format!("{e:#}")), cx)
            });
        }
    }

    /// A branch's "⋮" rows (more-03, more-07, more-10).
    fn branch_more_rows(&self, row: &BranchRow, cx: &mut Context<Self>) -> Vec<MenuEntry> {
        let theme = cx.global::<Theme>().clone();
        if row.current {
            let action = |label: &str, id: &str, enabled: bool| {
                let mut entry = MenuEntry::labelled(label.to_string(), id, cx)?;
                if let MenuEntry::Item(item) = &mut entry {
                    item.enabled = enabled;
                }
                Some(entry)
            };
            return [
                action("Push", "git/push", row.can_push()),
                action("Pull", "git/pull", true),
                action("Pull & Push", "git/pull-and-push", true),
                action("Fetch", "git/fetch", true),
            ]
            .into_iter()
            .flatten()
            .collect();
        }
        let weak = cx.weak_entity();
        let from = row.name.clone();
        let mut rows = vec![MenuEntry::custom(
            format!("New Branch from '{}'", row.name),
            move |window, cx| {
                let from = from.clone();
                let _ = weak.update(cx, |this, cx| {
                    this.open_prompt(PromptKind::NewBranch { from }, "", Vec::new(), window, cx)
                });
            },
        )];
        // Fleet opens its Compare tool for both (more-13); WEEP has none.
        rows.push(MenuEntry::disabled("Compare with Current Branch"));
        rows.push(MenuEntry::disabled("Show Diff with Working Tree"));
        rows.push(MenuEntry::Separator);
        let weak = cx.weak_entity();
        let pushed = row.clone();
        let mut push = MenuEntry::custom("Push", move |_, cx| {
            let row = pushed.clone();
            let _ = weak.update(cx, |this, cx| this.push_branch_row(row, cx));
        });
        if let MenuEntry::Item(item) = &mut push {
            item.enabled = row.can_push();
        }
        rows.push(push);
        let weak = cx.weak_entity();
        let fetched = row.clone();
        let mut fetch = MenuEntry::custom("Fetch", move |_, cx| {
            let row = fetched.clone();
            let _ = weak.update(cx, |this, cx| {
                this.run_git("Fetch", move |repo| repo.fetch_branch(&row), cx)
            });
        });
        if let MenuEntry::Item(item) = &mut fetch {
            item.enabled = row.can_fetch();
        }
        rows.push(fetch);
        rows.push(MenuEntry::Separator);
        let weak = cx.weak_entity();
        let name = row.name.clone();
        let mut delete = MenuEntry::custom("Delete", move |_, cx| {
            let name = name.clone();
            let _ = weak.update(cx, |this, cx| this.delete_branch(name, cx));
        });
        if let Some(extra) = delete.extra_mut() {
            // more-03: `#D73251`, `button.dangerous.background.default`'s
            // value (the key is an estimate: Fleet's theme has no menu key
            // for it).
            extra.color = Some(theme.button_dangerous_bg);
        }
        rows.push(delete);
        rows
    }

    /// A branch's Push: to its upstream at once; without one, Fleet's "Push
    /// to a New Remote Branch" asks the remote branch's name first (more-05).
    fn push_branch_row(&mut self, row: BranchRow, cx: &mut Context<Self>) {
        if row.remote.is_some() {
            self.run_git("Push", move |repo| repo.push_branch(&row, &row.name), cx);
            return;
        }
        let name = row.name.clone();
        self.confirm_with_field(
            "Push to a New Remote Branch".into(),
            "Branch name".into(),
            &name,
            vec![
                DialogButton::primary("Push"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |this, choice, remote_name, cx| {
                let remote_name = remote_name.trim().to_string();
                if choice == 0 && !remote_name.is_empty() {
                    this.run_git("Push", move |repo| repo.push_branch(&row, &remote_name), cx);
                }
            },
        );
    }

    /// `confirm` with a labelled field holding `text`, focused: `on` gets
    /// the button pressed and the field's text.
    #[allow(clippy::too_many_arguments)]
    fn confirm_with_field(
        &mut self,
        title: String,
        label: SharedString,
        text: &str,
        buttons: Vec<DialogButton>,
        cx: &mut Context<Self>,
        on: impl FnOnce(&mut Workspace, usize, String, &mut Context<Workspace>) + 'static,
    ) {
        self.confirm(title, None, buttons, cx, |_, _, _| {});
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        dialog.update(cx, |d, cx| d.set_field(label, text, cx));
        if let Some(handle) = dialog.read(cx).field_focus(cx) {
            self.focus_later(handle, cx);
        }
        self.dialog_callback = Some(Box::new(move |this, ix, cx| {
            let text = dialog.read(cx).field_text(cx);
            on(this, ix, text, cx)
        }));
    }

    /// A branch's Delete: `git branch -D`, no question (more-04), and the
    /// toast "Deleted branch 'x'" with "Restore" (more-11, more-12).
    fn delete_branch(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let deleted = name.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    repo.delete_branch(&deleted).map_err(|e| format!("{e:#}"))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(commit) => this.notify_deleted_branch(name, commit, cx),
                    Err(e) => this.notify_error("Cannot delete branch", e, cx),
                }
                this.refresh_git(cx);
            });
        })
        .detach();
    }

    fn notify_deleted_branch(&mut self, name: String, commit: String, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let title = format!("Deleted branch '{name}'");
        let weak = cx.weak_entity();
        let restore: crate::notifications::LinkFn = Rc::new(move |_, cx| {
            let result = repo.restore_branch(&name, &commit);
            let _ = weak.update(cx, |this, cx| {
                if let Err(e) = result {
                    this.notify_error("Cannot restore branch", format!("{e:#}"), cx);
                }
                this.refresh_git(cx);
            });
        });
        self.notifications.update(cx, |n, cx| {
            n.push_with_link(Level::Success, title, ("Restore".into(), restore), cx)
        });
    }
}
