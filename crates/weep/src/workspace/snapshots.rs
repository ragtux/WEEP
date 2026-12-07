//! M10, the history lane: local history in the workspace
//! (`docs/fleet-probe.md`, "Local history and banners").
//!
//! - `local-history/make-snapshot` takes a snapshot of the workspace in
//!   `weep-history`'s store under WEEP's config folder, the open documents'
//!   unsaved text in place of the disk's, on the background executor.
//!   Nothing changed since the last one makes none (Fleet's
//!   `NoUnsavedChanges`), and says so.
//! - The Snapshots tool (`snapshots_tool.rs`, Fleet's
//!   `new-snapshots-tool` and `jump-to-snapshots-tool`) lists them; a
//!   snapshot opens against the workspace in the diff view (one card per
//!   file that differs, the active file's first), restores after Fleet's
//!   kind of question (a confirm dialog naming the files: Fleet has a
//!   `RestoreDialog` listing `FilesToRevert`), or is deleted.
//! - A restore first takes a snapshot labelled "Before restore" (WEEP's
//!   own: so a file restored on disk can be had back), then writes each
//!   file: through its open editor as one undo step, else on disk. Files
//!   added since the snapshot stay.
//! - Fleet takes snapshots on its own only around AI edits (its AI
//!   plugin's `makeAiEditSnapshotIfPossible`), which WEEP has none of; no
//!   setting names local history, so WEEP takes none on save or on a
//!   change on disk.
//! - The devkit's Gallery tool (`gallery_tool.rs`) shows the `banner.*`
//!   bands.

use super::*;
use crate::diff_view::{DiffSource, DiffView};
use crate::gallery_tool::GalleryTool;
use crate::menu::MenuEntry;
use crate::snapshots_tool::{SnapshotsEvent, SnapshotsTool};
use std::collections::HashMap;
use weep_history::{Difference, Made, Options, Store};

/// The two tools' views.
pub(super) struct HistoryState {
    pub(super) snapshots: Entity<SnapshotsTool>,
    pub(super) gallery: Entity<GalleryTool>,
    /// M10: the snapshots shown in a tab, by id, with the tab's view: a
    /// restore reads them again.
    tabs: Vec<(String, Entity<DiffView>)>,
}

impl HistoryState {
    pub(super) fn new(cx: &mut App) -> HistoryState {
        HistoryState {
            snapshots: cx.new(SnapshotsTool::new),
            gallery: cx.new(GalleryTool::new),
            tabs: Vec::new(),
        }
    }
}

pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::snapshots_jump_to_tool))
        .on_action(cx.listener(Workspace::new_snapshots_tool))
        .on_action(cx.listener(Workspace::gallery_jump_to_tool))
        .on_action(cx.listener(Workspace::new_gallery_tool))
}

/// WEEP's `local-history/` folder (the snapshots `make-snapshot` wrote
/// before M10, one copy per file, stay where they are, unlisted).
fn history_dir() -> Option<PathBuf> {
    weep_settings::weep_config_dir().map(|d| d.join("local-history"))
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The restore dialog's list: a path per line, ten at most.
fn file_list(diffs: &[Difference]) -> String {
    let mut lines: Vec<String> = diffs.iter().take(10).map(|d| d.path.clone()).collect();
    if diffs.len() > 10 {
        lines.push(format!("and {} more", diffs.len() - 10));
    }
    lines.join("\n")
}

impl Workspace {
    pub(super) fn init_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.history.snapshots.clone();
        cx.subscribe_in(&tool, window, Self::on_snapshots_event)
            .detach();
        self.refresh_snapshots(cx);
    }

    fn snapshot_store(&self) -> Option<Store> {
        Some(Store::open(&history_dir()?, &self.root))
    }

    /// Reads the list again into the tool.
    pub(super) fn refresh_snapshots(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.snapshot_store() else {
            return;
        };
        let tool = self.history.snapshots.clone();
        cx.spawn(async move |_, cx| {
            let list = cx.background_spawn(async move { store.list() }).await;
            let list = list.unwrap_or_else(|e| {
                eprintln!("weep: local history: {e:#}");
                Vec::new()
            });
            tool.update(cx, |t, cx| t.set_snapshots(list, cx));
        })
        .detach();
    }

    /// A snapshot's time as its row prints it.
    fn snapshot_time(&self, id: &str, cx: &App) -> String {
        self.history
            .snapshots
            .read(cx)
            .snapshot(id)
            .map(|s| weep_history::format_time(s.time, s.offset))
            .unwrap_or_default()
    }

    /// `local-history/make-snapshot`.
    pub(super) fn make_snapshot(
        &mut self,
        _: &MakeSnapshot,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.take_snapshot(None, cx, |this, made, cx| match made {
            Ok(Made::Snapshot(s)) => this.notify(
                Level::Info,
                "Snapshot saved",
                Some(weep_history::summary(&s)),
                cx,
            ),
            Ok(Made::NoChanges) => {
                this.notify(Level::Info, "No changes since the last snapshot", None, cx)
            }
            Err(e) => this.notify_error("Cannot save snapshot", format!("{e:#}"), cx),
        });
    }

    /// The open documents' unsaved text, by path.
    fn unsaved_texts(&self, cx: &App) -> HashMap<PathBuf, String> {
        self.documents
            .iter()
            .filter_map(|d| {
                let d = d.read(cx);
                let path = d.path.clone()?;
                d.is_dirty().then(|| (path, d.buffer.text_for_file()))
            })
            .collect()
    }

    /// Takes a snapshot on the background executor, then runs `then` with
    /// the answer and refreshes the tool.
    fn take_snapshot(
        &mut self,
        label: Option<String>,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Workspace, anyhow::Result<Made>, &mut Context<Workspace>) + 'static,
    ) {
        let Some(store) = self.snapshot_store() else {
            then(
                self,
                Err(anyhow::anyhow!("WEEP has no config folder on this machine")),
                cx,
            );
            return;
        };
        let documents = self.unsaved_texts(cx);
        let settings = Self::settings(cx);
        let exclude = settings.files_exclude();
        let max_bytes = (settings.local_big_file_minimum_threshold_mb() * 1024. * 1024.) as u64;
        let now = unix_now();
        let offset = weep_history::local_offset(now);
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_spawn(async move {
                    store.make(
                        &documents,
                        &Options {
                            exclude: &exclude,
                            max_bytes,
                            label,
                            now,
                            offset,
                            keep: weep_history::KEEP,
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.refresh_snapshots(cx);
                then(this, made, cx);
            });
        })
        .detach();
    }

    /// The files of snapshot `id` that differ from the workspace now (the
    /// open documents' text, else the disk's), read on the background
    /// executor.
    fn snapshot_differences(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Workspace, Vec<Difference>, &mut Context<Workspace>) + 'static,
    ) {
        let Some(store) = self.snapshot_store() else {
            return;
        };
        let open: HashMap<PathBuf, Vec<u8>> = self
            .documents
            .iter()
            .filter_map(|d| {
                let d = d.read(cx);
                Some((d.path.clone()?, d.buffer.text_for_file().into_bytes()))
            })
            .collect();
        cx.spawn(async move |this, cx| {
            let diffs = cx
                .background_spawn(async move {
                    store.differences(&id, |p| {
                        open.get(p).cloned().or_else(|| std::fs::read(p).ok())
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| match diffs {
                Ok(diffs) => then(this, diffs, cx),
                Err(e) => this.notify_error("Local history", format!("{e:#}"), cx),
            });
        })
        .detach();
    }

    /// The snapshot against the workspace as a diff tab, the active file's
    /// card first.
    pub(super) fn show_snapshot(&mut self, id: String, cx: &mut Context<Self>) {
        self.load_snapshot_tab(id, true, cx);
    }

    /// Where snapshot `id`'s tab is, while one shows it.
    /// Tabs closed since are forgotten.
    fn snapshot_tab(&mut self, id: &str) -> Option<(usize, usize)> {
        let panes = &self.panes;
        let find = |view: EntityId| {
            panes.iter().enumerate().find_map(|(p, pane)| {
                let ix = pane
                    .tabs
                    .iter()
                    .position(|t| matches!(&t.view, TabView::Diff(d) if d.entity_id() == view))?;
                Some((p, ix))
            })
        };
        // One dropped on a panel is kept too (`docked_snapshot` finds it).
        let docked = &self.docked;
        let is_docked = |view: EntityId| {
            docked
                .iter()
                .any(|(_, t)| matches!(&t.view, TabView::Diff(d) if d.entity_id() == view))
        };
        self.history
            .tabs
            .retain(|(_, view)| find(view.entity_id()).is_some() || is_docked(view.entity_id()));
        let view = self
            .history
            .tabs
            .iter()
            .find(|(i, _)| i == id)?
            .1
            .entity_id();
        find(view)
    }

    /// Snapshot `id`'s tab when it was dropped on a panel: its place in
    /// `docked`.
    fn docked_snapshot(&self, id: &str) -> Option<usize> {
        let view = self
            .history
            .tabs
            .iter()
            .find(|(i, _)| i == id)?
            .1
            .entity_id();
        self.docked
            .iter()
            .position(|(_, t)| matches!(&t.view, TabView::Diff(d) if d.entity_id() == view))
    }

    /// Snapshot `id` against the workspace into its tab: a new tab when
    /// `show` (the row clicked), else only a tab already open (after a
    /// restore). M10: a tab whose snapshot no longer differs closes, where it
    /// kept the old diff.
    fn load_snapshot_tab(&mut self, id: String, show: bool, cx: &mut Context<Self>) {
        let time = self.snapshot_time(&id, cx);
        let active = self.active_editor().and_then(|e| e.read(cx).path(cx));
        let root = self.root.clone();
        let key = id.clone();
        self.snapshot_differences(id, cx, move |this, mut diffs, cx| {
            let open = this.snapshot_tab(&key);
            let docked = this.docked_snapshot(&key);
            if diffs.is_empty() {
                if let Some(at) = docked {
                    let tab = this.docked[at].1.id();
                    this.history.tabs.retain(|(i, _)| i != &key);
                    this.remove_docked(tab, cx);
                }
                if show {
                    this.notify(
                        Level::Info,
                        "No differences",
                        Some(format!("The workspace matches the snapshot of {time}")),
                        cx,
                    );
                }
                if let Some((p, ix)) = open {
                    this.history.tabs.retain(|(i, _)| i != &key);
                    this.remove_tab(p, ix, cx);
                    this.focus_active_editor(cx);
                    this.after_activate(cx);
                    cx.notify();
                }
                return;
            }
            if !show && open.is_none() && docked.is_none() {
                return;
            }
            let first = active
                .as_deref()
                .and_then(|p| p.strip_prefix(&root).ok())
                .map(|p| p.to_string_lossy().replace('\\', "/"));
            diffs.sort_by_key(|d| (Some(&d.path) != first.as_ref(), d.path.clone()));
            let sources: Vec<DiffSource> = diffs
                .into_iter()
                .map(|d| {
                    let (folder, name) = match d.path.rsplit_once('/') {
                        Some((dir, name)) => (Some(dir.to_string()), name.to_string()),
                        None => (None, d.path.clone()),
                    };
                    DiffSource {
                        key: d.path.clone(),
                        title: name,
                        folder,
                        path: Some(root.join(&d.path)),
                        entry: None,
                        old: Some(lossy(&d.old)),
                        new: d.now.as_deref().map(lossy),
                    }
                })
                .collect();
            let title = format!("Snapshot {time}");
            let view = cx.new(|cx| DiffView::custom(title, sources, cx));
            this.history.tabs.retain(|(i, _)| i != &key);
            this.history.tabs.push((key, view.clone()));
            // The tab dropped on a panel takes the new diff where it is.
            if let Some(at) = docked {
                let id = view.entity_id();
                this.wire_diff_view(&view, cx);
                this.docked[at].1.view = TabView::Diff(view);
                if show {
                    this.reveal_docked(id, cx);
                }
                cx.notify();
                return;
            }
            match open {
                Some((p, ix)) => this.replace_diff_tab(p, ix, view, show, cx),
                None => this.open_diff_tab(view, cx),
            }
        });
    }

    /// Asks, then restores the snapshot's files that differ.
    fn restore_snapshot(&mut self, id: String, cx: &mut Context<Self>) {
        let time = self.snapshot_time(&id, cx);
        self.snapshot_differences(id, cx, move |this, diffs, cx| {
            if diffs.is_empty() {
                this.notify(
                    Level::Info,
                    "Nothing to restore",
                    Some(format!("The workspace matches the snapshot of {time}")),
                    cx,
                );
                return;
            }
            let title = match diffs.as_slice() {
                [one] => format!(
                    "Restore {} from the snapshot of {time}?",
                    one.path.rsplit('/').next().unwrap_or(&one.path)
                ),
                _ => format!("Restore {} files from the snapshot of {time}?", diffs.len()),
            };
            this.confirm(
                title,
                Some(file_list(&diffs).into()),
                vec![
                    DialogButton::primary("Restore"),
                    DialogButton::secondary("Cancel"),
                ],
                cx,
                move |this, choice, cx| {
                    if choice == 0 {
                        this.do_restore(diffs, cx);
                    }
                },
            );
        });
    }

    /// The workspace as it is goes into a "Before restore" snapshot first;
    /// a failure there stops the restore.
    fn do_restore(&mut self, diffs: Vec<Difference>, cx: &mut Context<Self>) {
        self.take_snapshot(Some("Before restore".into()), cx, move |this, made, cx| {
            if let Err(e) = made {
                this.notify_error("Cannot restore", format!("{e:#}"), cx);
                return;
            }
            this.apply_restore(diffs, cx);
        });
    }

    fn apply_restore(&mut self, diffs: Vec<Difference>, cx: &mut Context<Self>) {
        let mut restored = 0;
        for d in diffs {
            let path = self.root.join(&d.path);
            let editor = self
                .every_tab()
                .filter_map(|t| t.editor().cloned())
                .find(|e| e.read(cx).path(cx).as_deref() == Some(path.as_path()));
            if let Some(editor) = editor {
                let now = editor.read(cx).document.read(cx).buffer.text();
                if let Some((range, text)) = weep_history::restore_edit(&now, &d.old) {
                    editor.update(cx, |e, cx| e.replace_ranges(vec![(range, text)], cx));
                }
                restored += 1;
                continue;
            }
            let written = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|_| std::fs::write(&path, &d.old));
            match written {
                Ok(()) => restored += 1,
                Err(e) => {
                    self.notify_error("Cannot restore", format!("{}: {e}", path.display()), cx)
                }
            }
        }
        self.files_changed(cx);
        // M10: the snapshots' open tabs follow the restored files.
        let shown: Vec<String> = self.history.tabs.iter().map(|(id, _)| id.clone()).collect();
        for id in shown {
            self.load_snapshot_tab(id, false, cx);
        }
        self.notify(
            Level::Info,
            "Snapshot restored",
            Some(format!(
                "{restored} file{} restored",
                if restored == 1 { "" } else { "s" }
            )),
            cx,
        );
    }

    /// Asks, then deletes the snapshot.
    fn delete_snapshot(&mut self, id: String, cx: &mut Context<Self>) {
        let time = self.snapshot_time(&id, cx);
        self.confirm(
            format!("Delete the snapshot of {time}?"),
            Some("The snapshot cannot be restored afterwards.".into()),
            vec![
                DialogButton::dangerous("Delete"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |this, choice, cx| {
                if choice != 0 {
                    return;
                }
                let Some(store) = this.snapshot_store() else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let done = cx.background_spawn(async move { store.delete(&id) }).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Err(e) = done {
                            this.notify_error("Cannot delete snapshot", format!("{e:#}"), cx);
                        }
                        this.refresh_snapshots(cx);
                    });
                })
                .detach();
            },
        );
    }

    /// A row's menu (estimate: Fleet's rows have a menu, its rows unseen).
    fn snapshot_menu(&mut self, id: String, at: Point<Pixels>, cx: &mut Context<Self>) {
        let ws = cx.weak_entity();
        let row = |label: &'static str,
                   run: fn(&mut Workspace, String, &mut Context<Workspace>)| {
            let ws = ws.clone();
            let id = id.clone();
            MenuEntry::custom(label, move |_, cx| {
                let id = id.clone();
                let _ = ws.update(cx, |this, cx| run(this, id, cx));
            })
        };
        let entries = vec![
            row("Show Changes", Self::show_snapshot),
            row("Restore...", Self::restore_snapshot),
            MenuEntry::Separator,
            row("Delete...", Self::delete_snapshot),
        ];
        let focus = self.history.snapshots.read(cx).focus_handle(cx);
        self.open_menu(entries, at, Some(focus), cx);
    }

    fn on_snapshots_event(
        &mut self,
        _: &Entity<SnapshotsTool>,
        event: &SnapshotsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SnapshotsEvent::Open(id) => self.show_snapshot(id.clone(), cx),
            SnapshotsEvent::Restore(id) => self.restore_snapshot(id.clone(), cx),
            SnapshotsEvent::Delete(id) => self.delete_snapshot(id.clone(), cx),
            SnapshotsEvent::Menu(id, at) => self.snapshot_menu(id.clone(), *at, cx),
            SnapshotsEvent::Make => self.make_snapshot(&MakeSnapshot, window, cx),
        }
    }

    /// `jump-to-snapshots-tool`.
    fn snapshots_jump_to_tool(
        &mut self,
        _: &SnapshotsJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Snapshots, window, cx);
        self.refresh_snapshots(cx);
    }

    /// `new-snapshots-tool`: WEEP's tools are one view each, so the same.
    fn new_snapshots_tool(
        &mut self,
        _: &NewSnapshotsTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.snapshots_jump_to_tool(&SnapshotsJumpToTool, window, cx);
    }

    /// `jump-to-gallery-tool`.
    fn gallery_jump_to_tool(
        &mut self,
        _: &GalleryJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Gallery, window, cx);
    }

    /// `new-gallery-tool`: the page again with every banner shown.
    fn new_gallery_tool(
        &mut self,
        _: &NewGalleryTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history.gallery.update(cx, |g, cx| g.reset(cx));
        self.jump_to_tool(Tool::Gallery, window, cx);
    }
}
