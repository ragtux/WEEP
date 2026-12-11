//! The M3 workbench on the workspace: the Goto panel (with Fleet's Text
//! Search tab), the Search tool, the Files tool's menu and multi-select
//! actions, context menus and the main menu, confirm dialogs, notifications,
//! local-history snapshots, recent workspaces and the quit confirmation. A
//! child module so it reaches the workspace's private state; `workspace.rs`
//! keeps the shell (panels, splits, tabs, the status bar) and M2's editor
//! actions.

use super::closing::Asking;
use super::*;
use crate::actions::{CopyTabIntoNewWindow, MoveTabIntoNewWindow};
use crate::actions::{
    DiffTwoFiles, DiffWithClipboard, GitBranches, GitCommitJumpToTool, GitFileHistory,
    GitHistoryJumpToTool, GitNewBranch, GitPull, GitPush, GitRevert, GitShowDiff, GitToggleBlame,
    NewDiffTab, OpenInSplit, SplitRight,
};
use crate::dialog::{ConfirmDialog, DialogButton, DialogEvent};
use crate::diff_view::{DiffSource, DiffView, DiffViewEvent};
use crate::document::DocumentEvent;
use crate::editor::EditorView;
use crate::git_tool::{GitToolEvent, HistoryToolEvent};
use crate::goto::{GotoEvent, GotoMode, GotoPanel, GotoSources, GotoTarget};
use crate::keymap::{action_for, hint_for, is_editor_action};
use crate::menu::{ContextMenu, MenuEntry, MenuEvent, MenuItem};
use crate::notifications::{Level, Notifications};
use crate::search_tool::{SearchTool, SearchToolEvent};
use crate::settings_view::SettingsView;
use gpui::{deferred, Action, BoxShadow};
use gpui::{AnyElement, ClipboardItem, FocusHandle};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use weep_git::StatusEntry;
use weep_search::{match_chars, FileIndex, GrepQuery};

/// What runs when a confirm dialog's button is pressed: the button's index.
pub(super) type DialogCallback = Box<dyn FnOnce(&mut Workspace, usize, &mut Context<Workspace>)>;

/// The chords for the three panel toggles' tooltips.
pub(super) fn toggle_hints(cx: &App) -> [Option<SharedString>; 3] {
    [
        hint_for(cx, "toggle-left-panel").map(Into::into),
        hint_for(cx, "toggle-bottom-panel").map(Into::into),
        hint_for(cx, "toggle-right-panel").map(Into::into),
    ]
}

/// Which panel a tool opens in when Goto or the toolbar asks for it:
/// Fleet's fresh window puts Files, Search, Git and History on the left;
/// the run-time tools below; the rest on the right (estimate). M8 (batch
/// 13): the Debug tool opens in the right panel, Breakpoints beside it; the
/// Debugger Console below, by the session's run tab. M9's tools: see the arm.
pub(super) fn tool_side(tool: Tool) -> Side {
    match tool {
        Tool::Files | Tool::Search | Tool::Git | Tool::History | Tool::Snapshots => Side::Left,
        // M12: with the Files, as the IDEs keep it (estimate).
        Tool::Bookmarks => Side::Left,
        Tool::Terminal | Tool::Run | Tool::DebuggerConsole | Tool::BuildOutput | Tool::Problems => {
            Side::Bottom
        }
        Tool::Debug | Tool::Breakpoints => Side::Right,
        Tool::Notifications | Tool::Preview => Side::Right,
        // M10: the devkit's Gallery tool, below where its banners have the
        // window's width (estimate: Fleet's place unseen).
        Tool::Gallery => Side::Bottom,
        // M9 (estimates, Fleet has none of these): what a run fills below,
        // by the run tools; what describes the code or the stopped program
        // on the right, by the Debug tool.
        Tool::Tests | Tool::Memory | Tool::Disassembly => Side::Bottom,
        Tool::CallHierarchy | Tool::Cargo | Tool::Coverage | Tool::ParallelStacks => Side::Right,
        // The databases pack (estimate, Fleet has no such tool): what
        // describes a database on the right, the file tree staying in view.
        Tool::Database => Side::Right,
        // What a run gave, below with the run-time tools (estimate).
        Tool::QueryOutput => Side::Bottom,
        // M12: on the left, by Files, as RustRover's Structure opens
        // (estimate: Fleet's place unseen).
        Tool::Structure => Side::Left,
        // M12: below, as the IDEs keep their TODO tool (`../jetbrains-probe`,
        // RustRover's tool windows).
        Tool::Todo => Side::Bottom,
        // Not a tool (an editor tab dropped on a panel); never asked for.
        Tool::Docked => Side::Bottom,
    }
}

/// What the tools take from a new file index, read with the walk off the
/// main thread: each is a pass over every file of the workspace.
struct Indexed {
    present: crate::pack::Present,
    manifests: Vec<crate::pack::Manifests<&'static weep_cargo::BuildTool>>,
    databases: super::databases::DatabaseFiles,
    languages: Vec<&'static weep_lang::Language>,
}

impl Indexed {
    fn of(root: &Path, entries: &[String]) -> Indexed {
        Indexed {
            present: crate::pack::Present::at(root, entries),
            manifests: super::cargo::build_manifests_at(root, entries),
            databases: super::databases::DatabaseFiles::among(root, entries),
            languages: super::smart::index_languages(entries),
        }
    }
}

impl Workspace {
    // ---- setup ----------------------------------------------------------------------

    /// The open documents' unsaved text, read through the workspace when a
    /// search runs (the Search tool's and the Goto panel's Text Search tab).
    /// Weak: the workspace holds the Search tool, which holds this, and a
    /// closed window is let go of.
    pub(super) fn overrides(cx: &mut Context<Self>) -> crate::search_tool::Overrides {
        let ws = cx.weak_entity();
        Rc::new(move |cx| {
            let Some(ws) = ws.upgrade() else {
                return Vec::new();
            };
            ws.read(cx)
                .documents
                .iter()
                .filter_map(|d| {
                    let d = d.read(cx);
                    Some((d.path.clone()?, d.buffer.text()))
                })
                .collect()
        })
    }

    /// The Search tool in the panel (`search/jump-to-tool`).
    pub(super) fn make_search_tool(root: PathBuf, cx: &mut Context<Self>) -> Entity<SearchTool> {
        let overrides = Self::overrides(cx);
        cx.new(|cx| SearchTool::new(root, overrides, cx))
    }

    /// Wires the M3 entities once the workspace exists.
    pub(super) fn init_workbench(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // M10: the Notifications popup closes when the focus leaves it.
        cx.on_focus_out(&self.notifications_focus, window, |this, _, window, cx| {
            this.notifications_blurred(window, cx)
        })
        .detach();
        let search_tool = self.search_tool.clone();
        cx.subscribe_in(&search_tool, window, Self::on_search_tool_event)
            .detach();
        // The Search tab's title is the query (M10).
        cx.observe(&search_tool, |_, _, cx| cx.notify()).detach();
        let git_tool = self.git_tool.clone();
        cx.subscribe_in(
            &git_tool,
            window,
            |this, _, event: &GitToolEvent, window, cx| match event {
                GitToolEvent::Changed => {
                    this.refresh_git(cx);
                    this.files_changed(cx);
                }
                GitToolEvent::Diff(path) => this.open_changed_files(Some(path.clone()), cx),
                GitToolEvent::Push => this.git_push(&GitPush, window, cx),
                GitToolEvent::Options(at) => this.show_git_options(*at, cx),
                GitToolEvent::Pull { then_push: false } => this.git_pull(&GitPull, window, cx),
                // "Pull & Push" (tool-02): one after the other, off the main thread.
                GitToolEvent::Pull { then_push: true } => this.run_git(
                    "Pull & Push",
                    |repo| {
                        let pulled = repo.pull()?;
                        let pushed = repo.push()?;
                        Ok([pulled, pushed]
                            .into_iter()
                            .filter(|r| !r.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n"))
                    },
                    cx,
                ),
                GitToolEvent::Branches(at) => this.branches_menu(*at, cx),
                GitToolEvent::OpenFile(path) => {
                    this.open_path(path.clone(), false, cx);
                    this.focus_active_editor(cx);
                }
            },
        )
        .detach();
        let history_tool = self.history_tool.clone();
        cx.subscribe_in(
            &history_tool,
            window,
            |this, _, event: &HistoryToolEvent, window, cx| match event {
                HistoryToolEvent::Chip(which, at) => {
                    this.show_history_chip(*which, *at, window, cx)
                }
            },
        )
        .detach();
        let notifications = self.notifications.clone();
        cx.observe(&notifications, |_, _, cx| cx.notify()).detach();
        self.reindex(cx);
    }

    /// Rebuilds the file list for `goto/file` on the background executor;
    /// one walk at a time, one asked for meanwhile running after it
    /// (`folders.rs`, `Walks`).
    pub(super) fn reindex(&mut self, cx: &mut Context<Self>) {
        let Some(generation) = self.folders.walks.start() else {
            return;
        };
        let root = self.root.clone();
        let exclude = crate::settings::for_root(cx, &root).files_exclude(); // M10
        cx.spawn(async move |this, cx| {
            let (index, stamps, took, found) = cx
                .background_spawn(async move {
                    let start = std::time::Instant::now();
                    let (index, stamps) = FileIndex::build_stamped(&root, &exclude);
                    let took = start.elapsed();
                    // What the tools read from every file, read here too:
                    // over a tree of 277,000 files it took 770 ms, which on
                    // the main thread held the window (`docs/fleet-probe.md`).
                    let found = Indexed::of(&root, index.entries());
                    (index, stamps, took, found)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (take, again) = this.folders.walks.end(generation);
                if again {
                    this.reindex(cx);
                }
                if !take {
                    return;
                }
                let before = std::mem::replace(&mut this.file_index, Arc::new(index));
                // Its folders are looked at for files other programs make,
                // the next look waiting by the walk's time too.
                this.folders_walked(stamps, took);
                // M11: the languages present, for the tools that wait for one.
                this.present = found.present;
                // Web pack: what only a native debugger has is not listed
                // where the languages present are debugged by another.
                let native = this.present.has(crate::pack::Rung::NativeDebug);
                this.debug_views.breakpoints.update(cx, |b, cx| {
                    if b.native != native {
                        b.native = native;
                        cx.notify();
                    }
                });
                // M10: a language's toolchain shows once a file of it is here.
                this.toolchains_indexed(cx);
                // M12: the build tools' manifests below the root are known now.
                this.build_tools_indexed(found.manifests, cx);
                // The databases pack: its tool shows once a file of it is here.
                this.databases.files = found.databases;
                this.databases_indexed(cx);
                // The web pack's step 2: the "On reformat" settings rows.
                this.formatting_indexed();
                // The web pack's step 7: the markers, the plugins, the
                // watched files (`smart/frameworks.rs`).
                this.frameworks_indexed(before.entries(), found.languages, cx);
                // The index replaced is freed off the main thread too.
                cx.background_spawn(async move { drop(before) }).detach();
                cx.notify();
            });
        })
        .detach();
    }

    /// After a file was created, renamed, moved or deleted: the tree, the
    /// file index, the Search tool and an open Text Search follow.
    pub(super) fn files_changed(&mut self, cx: &mut Context<Self>) {
        // M12: the Problems tool forgets the files that are gone.
        self.problems_files_changed(cx);
        self.file_tree.update(cx, |tree, cx| tree.reload(cx));
        self.refresh_git(cx);
        self.reindex(cx);
        // A search reads the open documents' unsaved text through the
        // workspace (`Workspace::overrides`), which cannot be read while it
        // is being updated, as it is here: both searches run again once
        // this update is over.
        let search_tool = self.search_tool.clone();
        let goto = self.goto.clone();
        cx.defer(move |cx| {
            search_tool.update(cx, |tool, cx| tool.refresh(cx));
            if let Some(goto) = goto {
                goto.update(cx, |g, cx| g.refresh(cx));
            }
        });
        self.todo_files_changed(cx); // M12
    }

    pub(super) fn notify(
        &mut self,
        level: Level,
        title: impl Into<SharedString>,
        message: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.notifications
            .update(cx, |n, cx| n.push(level, title, message, cx));
    }

    pub(super) fn notify_error(&mut self, title: &str, message: String, cx: &mut Context<Self>) {
        eprintln!("weep: {title}: {message}");
        self.notify(Level::Error, title.to_string(), Some(message), cx);
    }

    /// Remembers `path` as the most recently shown file.
    pub(super) fn touch_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(50);
    }

    /// Focus moves after the current update, through this workspace's window.
    pub(super) fn focus_later(&self, handle: FocusHandle, cx: &mut Context<Self>) {
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| handle.focus(window, cx));
        });
    }

    /// The files an action on "the current file" means: every selected row
    /// when the tree has the focus (the root row excepted), else the active tab's file.
    pub(super) fn target_files(&self, window: &Window, cx: &App) -> Vec<PathBuf> {
        let tree = self.file_tree.read(cx);
        if tree.focus_handle(cx).contains_focused(window, cx) {
            let root = tree.root_path().to_path_buf();
            return tree
                .selected_paths()
                .into_iter()
                .filter(|p| *p != root)
                .collect();
        }
        self.active_editor()
            .and_then(|e| e.read(cx).path(cx))
            .into_iter()
            .collect()
    }

    // ---- dialogs ----------------------------------------------------------------------

    /// Fleet's confirm dialog; `on` runs with the index of the button pressed.
    pub(super) fn confirm(
        &mut self,
        title: String,
        message: Option<SharedString>,
        buttons: Vec<DialogButton>,
        cx: &mut Context<Self>,
        on: impl FnOnce(&mut Workspace, usize, &mut Context<Workspace>) + 'static,
    ) {
        let asking = Asking::Other;
        self.confirm_holding(asking, Vec::new(), title, message, buttons, cx, on);
    }

    /// `confirm` with Fleet's "Do not ask again" check box: `on` also gets
    /// whether it was ticked.
    pub(super) fn confirm_checked(
        &mut self,
        title: String,
        message: Option<SharedString>,
        buttons: Vec<DialogButton>,
        cx: &mut Context<Self>,
        on: impl FnOnce(&mut Workspace, usize, bool, &mut Context<Workspace>) + 'static,
    ) {
        self.confirm(title, message, buttons, cx, |_, _, _| {});
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        dialog.update(cx, |d, cx| d.set_check("Do not ask again", cx));
        self.dialog_callback = Some(Box::new(move |this, ix, cx| {
            let checked = dialog.read(cx).checked();
            on(this, ix, checked, cx)
        }));
    }

    /// `confirm`, with nothing but the answer writing `documents` while the
    /// dialog is open (`workspace/closing.rs`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn confirm_holding(
        &mut self,
        asking: Asking,
        documents: Vec<EntityId>,
        title: String,
        message: Option<SharedString>,
        buttons: Vec<DialogButton>,
        cx: &mut Context<Self>,
        on: impl FnOnce(&mut Workspace, usize, &mut Context<Workspace>) + 'static,
    ) {
        // A dialog it replaces counts as cancelled.
        let released = self.unwritten.dialog_opens(documents);
        self.let_go(released, cx);
        if self.asking.replace(asking) == Some(Asking::Quit) {
            closing::quit_cancelled(cx);
        }
        let dialog = cx.new(|cx| ConfirmDialog::new(title, message, buttons, cx));
        cx.subscribe(&dialog, |this, dialog, event: &DialogEvent, cx| {
            if this.dialog.as_ref() != Some(&dialog) {
                return;
            }
            this.dialog = None;
            let callback = this.dialog_callback.take();
            // Off before the answer is carried out, which may put up
            // another dialog with its own.
            let documents = this.unwritten.dialog_closes();
            let cancel = dialog.read(cx).cancels(event);
            let asking = this.asking.take();
            if cancel && asking == Some(Asking::Quit) {
                closing::quit_cancelled(cx);
            }
            if let (DialogEvent::Chosen(ix), Some(callback)) = (event, callback) {
                callback(this, *ix, cx);
            }
            let released = this.unwritten.release(documents, cancel);
            this.let_go(released, cx);
            let closed = dialog.read(cx).focus_handle(cx);
            this.focus_after(closed, cx);
            cx.notify();
        })
        .detach();
        let handle = dialog.read(cx).focus_handle(cx);
        self.dialog = Some(dialog);
        self.dialog_callback = Some(Box::new(on));
        self.focus_later(handle, cx);
        cx.notify();
    }

    // ---- menus -------------------------------------------------------------------------

    pub(super) fn open_menu(
        &mut self,
        entries: Vec<MenuEntry>,
        position: Point<Pixels>,
        return_focus: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        if entries.is_empty() {
            return;
        }
        let menu = cx.new(|cx| ContextMenu::new(entries, position, return_focus, cx));
        self.show_menu(menu, cx);
    }

    /// The toolbar button whose popup is open: what a press on that button
    /// closes, so that its click does not open it again (`toolbar::PressedOver`).
    pub(super) fn toolbar_popup(&self, cx: &App) -> Option<crate::toolbar::Button> {
        use crate::toolbar::Button;
        if let Some(button) = self.menu_button.filter(|_| self.menu.is_some()) {
            return Some(button);
        }
        if let Some(goto) = &self.goto {
            return match goto.read(cx).mode() {
                GotoMode::Tools => Some(Button::Tools),
                GotoMode::Everything => Some(Button::Search),
                _ => None,
            };
        }
        if self.run_popup.is_some() {
            return Some(Button::Run);
        }
        self.smart.card_open.then_some(Button::SmartMode)
    }

    /// Shows a menu made elsewhere (a filter menu, `git_forms.rs`).
    pub(super) fn show_menu(&mut self, menu: Entity<ContextMenu>, cx: &mut Context<Self>) {
        cx.set_global(crate::tooltip::MenuShown(true));
        self.menu_button = None;
        cx.subscribe(&menu, |this, menu, _: &MenuEvent, cx| {
            // Activated or dismissed: the menu goes either way.
            if this.menu.as_ref() == Some(&menu) {
                this.menu = None;
                cx.set_global(crate::tooltip::MenuShown(false));
                cx.notify();
            }
        })
        .detach();
        let handle = menu.read(cx).focus_handle(cx);
        // A menu this one replaces is no view to go back to.
        let replaced = self.menu.as_ref().map(|m| m.read(cx).focus_handle(cx));
        self.menu = Some(menu.clone());
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let before = window.focused(cx).filter(|f| Some(f) != replaced.as_ref());
                menu.update(cx, |menu, _| menu.return_focus_or(before));
                handle.focus(window, cx);
            });
        });
        cx.notify();
    }

    /// Rows from Fleet action ids; `"-"` is a separator, `"label...=id"`
    /// a row with its own label (Fleet writes an ellipsis on rows that ask).
    fn entries(specs: &[&str], cx: &App) -> Vec<MenuEntry> {
        specs
            .iter()
            .filter_map(|spec| {
                if *spec == "-" {
                    Some(MenuEntry::Separator)
                } else if let Some((label, id)) = spec.split_once('=') {
                    MenuEntry::labelled(label.to_string(), id, cx)
                } else {
                    MenuEntry::action(spec, cx)
                }
            })
            .collect()
    }

    /// `Open In ›`, as Fleet's tree and tab menus carry it.
    fn open_in_submenu(cx: &App) -> MenuEntry {
        MenuEntry::submenu(
            "Open In",
            Self::entries(
                &[
                    "Associated Application=open-in-associated-application",
                    "File Manager=files/show-in-file-manager",
                ],
                cx,
            ),
        )
    }

    /// The Files tree's menu (batch 7): New File..., New Folder..., Find in
    /// Files..., Open In ›, Rename..., Delete..., Copy Path, Copy Relative
    /// Path. Fleet's Cut, Copy, Paste and Git › rows wait for the file
    /// clipboard and M4.
    fn file_menu(&self, is_dir: bool, cx: &App) -> Vec<MenuEntry> {
        let mut entries = Self::entries(
            &[
                "New File...=new-file",
                "New Folder...=files/new-folder",
                "-",
            ],
            cx,
        );
        // A folder's menu has Find in Files and no Open in Split (ninth pass,
        // seen again on Linux in the M10 pass).
        if is_dir {
            entries.extend(Self::entries(&["Find in Files...=find-in-path"], cx));
        } else {
            entries.extend(MenuEntry::labelled("Open in Split", "open-in-split", cx));
        }
        entries.push(Self::open_in_submenu(cx));
        entries.extend(Self::entries(
            &["-", "Rename...=files/rename", "Delete...=files/delete", "-"],
            cx,
        ));
        // Fleet's file clipboard rows (Cut, Copy, Paste) and Git arrive with M4.
        entries.push(MenuEntry::disabled("Cut"));
        entries.push(MenuEntry::disabled("Copy"));
        entries.extend(Self::entries(&["copy-path", "copy-relative-path"], cx));
        entries.push(MenuEntry::disabled("Paste"));
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::submenu("Git", Self::git_menu(cx)));
        entries
    }

    /// The Git submenu of the tree menu and the main menu (its rows are an
    /// estimate; the ninth pass did not open it).
    fn git_menu(cx: &App) -> Vec<MenuEntry> {
        Self::entries(
            &[
                "Commit...=git/commit/jump-to-tool",
                "git/push",
                "git/pull",
                "-",
                "Show Diff=git/interline-toolbar/show-diff",
                "Revert...=git/revert",
                "-",
                "git/toggle-blame",
                "Show History=git/file-history",
                "new-diff-tab-tool",
            ],
            cx,
        )
    }

    /// The tree menu's "Open in Split" (a row without an action id of its
    /// own in Fleet): a split to the right showing the file.
    pub(super) fn open_in_split(
        &mut self,
        _: &OpenInSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.target_file(window, cx) else {
            return;
        };
        if path.is_dir() {
            return;
        }
        self.split_right(&SplitRight, window, cx);
        self.open_path(path, false, cx);
    }

    /// `showShortcuts` (Fleet: "Make the shortcuts that you are using at the
    /// moment appear on the screen"): every chord with a modifier or a
    /// function key shows in the pill at the window's bottom for a moment.
    /// gpui runs the key bindings before any element listener and a bound
    /// keystroke never reaches them, so the interceptor that runs before the
    /// bindings is the hook (estimate: Fleet shows the chords that ran an
    /// action).
    pub(super) fn watch_shortcuts(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        cx.intercept_keystrokes(move |event, _, cx| {
            let k = &event.keystroke;
            let chord = k.modifiers.control || k.modifiers.alt || k.modifiers.platform;
            let function =
                k.key.len() > 1 && k.key.starts_with('f') && k.key[1..].parse::<u8>().is_ok();
            if !(chord || function) || !Self::settings(cx).show_shortcuts() {
                return;
            }
            let text = crate::keymap::presentable(&k.display(cx.platform_info().os).to_string());
            let _ = weak.update(cx, |this, cx| this.show_shortcut(text.into(), cx));
        })
        .detach();
    }

    fn show_shortcut(&mut self, text: SharedString, cx: &mut Context<Self>) {
        self.shortcut_hint = Some(text);
        self.shortcut_generation = self.shortcut_generation.wrapping_add(1);
        let generation = self.shortcut_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.shortcut_generation == generation {
                    this.shortcut_hint = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn render_shortcut_overlay(&self, theme: &Theme, m: &Metrics) -> Option<AnyElement> {
        let text = self.shortcut_hint.clone()?;
        let tui_theme = theme.clone();
        let tui_text = text.clone();
        let fleet = Self::shortcut_overlay_fleet(text, theme, m);
        Some(
            crate::skin::with_window(move |window, cx| {
                if crate::skin::Skin::current(cx) != crate::skin::Skin::Tui {
                    return fleet;
                }
                // A row of cells on the overlay's colour, a cell of margin each
                // side, centred on the grid a few rows above the status bar.
                let theme = tui_theme;
                let cell = crate::skin::Cell::current(cx);
                let viewport = window.viewport_size();
                let win_cols = crate::skin::Cell::fit(viewport.width, cell.w);
                let win_rows = crate::skin::Cell::fit(viewport.height, cell.h);
                let cols = crate::skin::Cell::text_cols(&tui_text) + 2;
                deferred(
                    div()
                        .absolute()
                        .left(cell.cols(win_cols.saturating_sub(cols) / 2))
                        .top(cell.rows(win_rows.saturating_sub(5)))
                        .w(cell.cols(cols))
                        .h(px(cell.h))
                        .px(px(cell.w))
                        .whitespace_nowrap()
                        .bg(theme.shortcut_overlay_bg)
                        .font_family(theme.mono_font.clone())
                        .text_size(px(cell.font_size))
                        .line_height(px(cell.h))
                        .text_color(theme.shortcut_overlay_text)
                        .child(tui_text),
                )
                .with_priority(100)
                .into_any_element()
            })
            .into_any_element(),
        )
    }

    fn shortcut_overlay_fleet(text: SharedString, theme: &Theme, m: &Metrics) -> AnyElement {
        deferred(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(m.shortcut_overlay_bottom))
                .flex()
                .justify_center()
                .child(
                    div()
                        .h(px(m.shortcut_overlay_height))
                        .px(px(m.shortcut_overlay_pad_x))
                        .flex()
                        .items_center()
                        .rounded(px(m.shortcut_overlay_radius))
                        .bg(theme.shortcut_overlay_bg)
                        .font_family(theme.ui_font.clone())
                        .text_size(px(m.shortcut_overlay_font))
                        .text_color(theme.shortcut_overlay_text)
                        .child(text),
                ),
        )
        .with_priority(100)
        .into_any_element()
    }

    /// Reads the branch and every file's git status again: on open, after
    /// a save or a file operation, and every fifth disk poll. Every `git`
    /// call runs on the background executor: one takes seconds on a network
    /// share, and on the UI thread that froze the window until Windows
    /// offered to close it. A refresh asked for while one is reading runs
    /// after it, so the calls never pile up.
    pub(super) fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.git_refreshing {
            self.git_refresh_again = true;
            return;
        }
        self.git_refreshing = true;
        self.git_tool.update(cx, |t, cx| t.refresh(cx));
        self.history_tool.update(cx, |t, cx| t.refresh(cx));
        // The open files' line status (`editor.showLineStatus`), the Changed
        // Files tabs, and the blame columns that are open.
        let show = Self::settings(cx).editor_show_line_status();
        let docs: Vec<(Entity<Document>, PathBuf)> = self
            .documents
            .iter()
            .filter_map(|doc| Some((doc.clone(), doc.read(cx).path.clone()?)))
            .collect();
        let mut blames: Vec<(Entity<EditorView>, PathBuf)> = Vec::new();
        for p in 0..self.panes.len() {
            for ix in 0..self.panes[p].tabs.len() {
                match &self.panes[p].tabs[ix].view {
                    TabView::Diff(view) => {
                        let view = view.clone();
                        let texts = self.document_texts(cx);
                        view.update(cx, |v, cx| {
                            if v.is_changed_files() {
                                v.set_documents(texts, cx);
                            }
                            v.refresh(cx)
                        });
                    }
                    TabView::Editor(editor) if editor.read(cx).blame_shown() => {
                        if let Some(path) = editor.read(cx).path(cx) {
                            blames.push((editor.clone(), path));
                        }
                    }
                    _ => {}
                }
            }
        }
        let doc_paths: Vec<PathBuf> = docs.iter().map(|(_, p)| p.clone()).collect();
        let blame_paths: Vec<PathBuf> = blames.iter().map(|(_, p)| p.clone()).collect();
        // The statuses shown: the new ones are compared with them, and
        // thrown away, off the main thread. With an untracked build folder
        // git lists every file in it, and comparing and freeing a map of
        // 277,000 paths on the main thread held the window 200 ms every
        // five seconds (`docs/fleet-probe.md`).
        let known = self.file_tree.read(cx).statuses();
        cx.spawn(async move |this, cx| {
            let (branch, statuses, conflicted, hunks, blame_lines) = cx
                .background_spawn(async move {
                    // A stopped merge or rebase names the tag ("Merging",
                    // "Rebasing feature": the git probe's merge-01, rebase-01).
                    let branch = repo
                        .merge_state()
                        .map(|state| state.tag())
                        .or_else(|| repo.branch());
                    let statuses = repo.status();
                    // M10: the files git holds unmerged draw their marker blocks.
                    let conflicted: Vec<bool> = doc_paths
                        .iter()
                        .map(|path| {
                            statuses
                                .as_ref()
                                .is_ok_and(|s| s.get(path) == Some(&weep_git::Status::Conflict))
                        })
                        .collect();
                    // None: the same as shown.
                    let statuses = statuses.map(|s| (s != *known).then(|| Arc::new(s)));
                    drop(known);
                    let hunks: Vec<Vec<weep_git::Hunk>> = doc_paths
                        .iter()
                        .map(|path| {
                            if show {
                                repo.line_status(path).unwrap_or_default()
                            } else {
                                Vec::new()
                            }
                        })
                        .collect();
                    let blame_lines: Vec<Option<Vec<weep_git::BlameLine>>> = blame_paths
                        .iter()
                        .map(|path| repo.blame(path).ok())
                        .collect();
                    (branch, statuses, conflicted, hunks, blame_lines)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let branch = branch.map(SharedString::from);
                if branch != this.branch {
                    this.branch = branch;
                    cx.notify();
                }
                match statuses {
                    Ok(Some(statuses)) => {
                        let old = this
                            .file_tree
                            .update(cx, |tree, cx| tree.set_statuses(statuses, cx));
                        cx.background_spawn(async move { drop(old) }).detach();
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("weep: {e:#}"),
                }
                for (((doc, _), hunks), conflicted) in docs.into_iter().zip(hunks).zip(conflicted) {
                    doc.update(cx, |d, cx| {
                        d.set_hunks(hunks, cx);
                        d.set_merge_conflict(conflicted, cx);
                    });
                }
                for ((editor, _), blame) in blames.into_iter().zip(blame_lines) {
                    editor.update(cx, |e, cx| e.set_blame(blame, cx));
                }
                this.git_refreshing = false;
                if std::mem::take(&mut this.git_refresh_again) {
                    this.refresh_git(cx);
                }
            });
        })
        .detach();
    }

    /// The Changed Files tab when it was dropped on a panel.
    fn docked_changed_files(&self, cx: &App) -> Option<(EntityId, Entity<DiffView>)> {
        self.docked.iter().find_map(|(_, tab)| match &tab.view {
            TabView::Diff(view) if view.read(cx).is_changed_files() => {
                Some((tab.id(), view.clone()))
            }
            _ => None,
        })
    }

    /// The open Changed Files tab, if any (custom diffs are separate tabs).
    fn changed_files_tab(&self, cx: &App) -> Option<(usize, usize, Entity<DiffView>)> {
        for (p, pane) in self.panes.iter().enumerate() {
            for (ix, tab) in pane.tabs.iter().enumerate() {
                if let TabView::Diff(view) = &tab.view {
                    if view.read(cx).is_changed_files() {
                        return Some((p, ix, view.clone()));
                    }
                }
            }
        }
        None
    }

    /// The Changed Files tab (ninth pass), opened or activated, with
    /// `file`'s card open: the Git tool's row, the line-status popup's Diff,
    /// `git/interline-toolbar/show-diff` and `new-diff-tab-tool` all land here.
    pub(super) fn open_changed_files(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        // The tab dropped on a panel is shown there: there is one.
        if let Some((id, view)) = self.docked_changed_files(cx) {
            view.update(cx, |v, cx| {
                v.refresh(cx);
                if let Some(file) = file {
                    v.expand(file, cx);
                }
            });
            self.reveal_docked(id, cx);
            return;
        }
        if let Some((p, ix, view)) = self.changed_files_tab(cx) {
            self.active_pane = p;
            self.panes[p].active = Some(ix);
            self.panes[p].scroll.scroll_to_item(ix);
            view.update(cx, |v, cx| {
                v.refresh(cx);
                if let Some(file) = file {
                    v.expand(file, cx);
                }
            });
            self.focus_later(view.read(cx).focus_handle(cx), cx);
            self.after_activate(cx);
            return;
        }
        let repo = self.repo.clone();
        let view = cx.new(|cx| DiffView::changed_files(repo, cx));
        if let Some(file) = file {
            view.update(cx, |v, cx| v.expand(file, cx));
        }
        self.open_diff_tab(view, cx);
    }

    /// Adds a diff view as a tab of the active split and shows it.
    pub(super) fn open_diff_tab(&mut self, view: Entity<DiffView>, cx: &mut Context<Self>) {
        self.wire_diff_view(&view, cx);
        let p = self.active_pane;
        let pane = &mut self.panes[p];
        pane.tabs.push(Tab {
            view: TabView::Diff(view.clone()),
            preview: false,
        });
        pane.active = Some(pane.tabs.len() - 1);
        pane.scroll.scroll_to_item(pane.tabs.len() - 1);
        self.focus_later(view.read(cx).focus_handle(cx), cx);
        self.after_activate(cx);
    }

    /// M10: a diff view in place of tab `ix` of split `p` (a snapshot's tab
    /// read again), shown when `show`.
    pub(super) fn replace_diff_tab(
        &mut self,
        p: usize,
        ix: usize,
        view: Entity<DiffView>,
        show: bool,
        cx: &mut Context<Self>,
    ) {
        self.wire_diff_view(&view, cx);
        let Some(tab) = self.panes.get_mut(p).and_then(|pane| pane.tabs.get_mut(ix)) else {
            return;
        };
        tab.view = TabView::Diff(view.clone());
        if show {
            self.active_pane = p;
            self.panes[p].active = Some(ix);
            self.panes[p].scroll.scroll_to_item(ix);
            self.focus_later(view.read(cx).focus_handle(cx), cx);
            self.after_activate(cx);
        }
        cx.notify();
    }

    /// What a diff tab's view asks of the workspace.
    pub(super) fn wire_diff_view(&mut self, view: &Entity<DiffView>, cx: &mut Context<Self>) {
        let view = view.clone();
        // A conflicted card asks whether the work tree's file has unsaved
        // edits in an editor before it writes over the file.
        let workspace = cx.entity().downgrade();
        view.update(cx, |v, _| {
            v.set_open_documents(Rc::new(move |path, cx| {
                let workspace = workspace.upgrade()?;
                let workspace = workspace.read(cx);
                workspace
                    .documents
                    .iter()
                    .find(|d| d.read(cx).path.as_deref() == Some(path))
                    .cloned()
            }))
        });
        cx.subscribe(&view, |this, view, event: &DiffViewEvent, cx| match event {
            DiffViewEvent::Changed => {
                this.refresh_git(cx);
                this.files_changed(cx);
            }
            DiffViewEvent::Open(path) => {
                // The pencil had the focus in the diff's tab, which is now
                // behind the editor's: the keys go to the editor (seen on a
                // screen: nothing typed arrived, nor any chord).
                this.open_path(path.clone(), false, cx);
                this.focus_active_editor(cx);
            }
            DiffViewEvent::Revert(entry) => this.revert_entries(vec![entry.clone()], cx),
            DiffViewEvent::RevertChange { path, shown, text } => {
                this.revert_change_in_document(&view, path, shown, text, cx)
            }
            DiffViewEvent::Failed { title, message } => {
                this.notify_error(title, message.clone(), cx)
            }
            DiffViewEvent::MergeMenu {
                position,
                card,
                side,
            } => {
                let card = *card;
                let entries = view
                    .read(cx)
                    .merge_menu(card, *side)
                    .into_iter()
                    .map(|(label, enabled, act)| {
                        if !enabled {
                            return MenuEntry::disabled(label);
                        }
                        let view = view.clone();
                        MenuEntry::custom(label, move |_, cx| {
                            view.update(cx, |v, cx| v.merge_act(card, act, cx))
                        })
                    })
                    .collect();
                this.open_menu(entries, *position, None, cx);
            }
            DiffViewEvent::ContextMenu { position, text } => {
                this.diff_copy_menu(*position, text.clone(), cx)
            }
            DiffViewEvent::EditorMenu { editor, position } => {
                this.editor_context_menu(editor, *position, cx)
            }
        })
        .detach();
    }

    /// A change's "»" in the Changed Files tab: the file's document takes
    /// the reverted text in one edit (one undo step) and is left unsaved,
    /// with no dialog, as Fleet does (the git probe's hunk-05); a file no
    /// tab shows gets a document of its own, kept while it holds the edit.
    /// A document that holds another text than the card was built from is
    /// left alone, and the card follows it.
    fn revert_change_in_document(
        &mut self,
        view: &Entity<DiffView>,
        path: &Path,
        shown: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.document_for(path, cx) else {
            return;
        };
        let editable = {
            let d = doc.read(cx);
            !d.is_read_only() && d.too_big().is_none()
        };
        let same = doc.read(cx).buffer.text() == shown.replace("\r\n", "\n");
        if editable && same {
            doc.update(cx, |d, cx| d.edit(cx, |buffer| buffer.set_text(text)));
        }
        let now = doc.read(cx).buffer.text();
        let path = path.to_path_buf();
        view.update(cx, |v, cx| v.set_document(path, Some(now), cx));
    }

    /// The Changed Files tab follows `doc`'s edits (a card shows the open
    /// document's text, as Fleet's does).
    pub(super) fn diff_follow_document(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| {
            if !matches!(event, DocumentEvent::Changed) {
                return;
            }
            let view = match this.changed_files_tab(cx) {
                Some((_, _, view)) => view,
                None => match this.docked_changed_files(cx) {
                    Some((_, view)) => view,
                    None => return,
                },
            };
            let Some(path) = doc.read(cx).path.clone() else {
                return;
            };
            let text = doc.read(cx).buffer.text();
            view.update(cx, |v, cx| v.set_document(path, Some(text), cx));
        })
        .detach();
    }

    /// The open documents' texts, by path, for the Changed Files tab.
    fn document_texts(&self, cx: &App) -> HashMap<PathBuf, String> {
        self.documents
            .iter()
            .filter_map(|d| {
                let d = d.read(cx);
                Some((d.path.clone()?, d.buffer.text()))
            })
            .collect()
    }

    /// The diff's one-row menu (ninth pass): "Copy Ctrl+C" with the row's text.
    fn diff_copy_menu(&mut self, position: Point<Pixels>, text: String, cx: &mut Context<Self>) {
        let entry = MenuEntry::Item(MenuItem {
            label: "Copy".into(),
            shortcut: hint_for(cx, "copy")
                .or_else(|| Some(crate::keymap::chord_text("Ctrl+C", "cmd-c")))
                .map(Into::into),
            action: Box::new(PopupCancel),
            enabled: true,
            on_select: Some(Rc::new(move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            })),
            icon: None,
            extra: Default::default(),
        });
        self.open_menu(vec![entry], position, None, cx);
    }

    /// `git/interline-toolbar/show-diff`: the Changed Files tab on the active file.
    pub(super) fn git_show_diff(
        &mut self,
        _: &GitShowDiff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file = self.target_file(window, cx);
        self.open_changed_files(file, cx);
    }

    /// `new-diff-tab-tool`: the Changed Files tab.
    pub(super) fn new_diff_tab(&mut self, _: &NewDiffTab, _: &mut Window, cx: &mut Context<Self>) {
        self.open_changed_files(None, cx);
    }

    /// `diff/two-files`: the two files selected in the Files tool, side by side.
    pub(super) fn diff_two_files(
        &mut self,
        _: &DiffTwoFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = self.target_files(window, cx);
        let [a, b] = files.as_slice() else {
            self.notify_error(
                "Compare Two Files",
                "Select two files in the Files tool first.".to_string(),
                cx,
            );
            return;
        };
        let name = |p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        let old = std::fs::read_to_string(a).unwrap_or_default();
        let new = std::fs::read_to_string(b).unwrap_or_default();
        let title = format!("{} vs {}", name(a), name(b));
        let source = DiffSource::texts(title.clone(), Some(b.clone()), old, new);
        let view = cx.new(|cx| DiffView::custom(title, vec![source], cx));
        self.open_diff_tab(view, cx);
    }

    /// `diff/with-clipboard`: the active file against the clipboard's text.
    pub(super) fn diff_with_clipboard(
        &mut self,
        _: &DiffWithClipboard,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(clipboard) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.notify_error(
                "Compare with Clipboard",
                "The clipboard holds no text.".to_string(),
                cx,
            );
            return;
        };
        let (name, text, path) = {
            let doc = editor.read(cx).document.read(cx);
            (doc.title(), doc.buffer.text(), doc.path.clone())
        };
        let title = format!("Clipboard vs {name}");
        let source = DiffSource::texts(title.clone(), path, clipboard, text);
        let view = cx.new(|cx| DiffView::custom(title, vec![source], cx));
        self.open_diff_tab(view, cx);
    }

    /// `git/toggle-blame`: the blame column on the active editor.
    pub(super) fn git_toggle_blame(
        &mut self,
        _: &GitToggleBlame,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        self.toggle_blame(editor, cx);
    }

    /// The blame column on or off on `editor` (`git/toggle-blame`, and
    /// M12's author entry in code vision).
    pub(super) fn toggle_blame(&mut self, editor: Entity<EditorView>, cx: &mut Context<Self>) {
        if editor.read(cx).blame_shown() {
            editor.update(cx, |e, cx| e.set_blame(None, cx));
            return;
        }
        let (Some(repo), Some(path)) = (self.repo.clone(), editor.read(cx).path(cx)) else {
            return;
        };
        match repo.blame(&path) {
            Ok(lines) => editor.update(cx, |e, cx| e.set_blame(Some(lines), cx)),
            Err(e) => self.notify_error("Blame", format!("{e:#}"), cx),
        }
    }

    /// `git/push`, after `git.push.confirm`'s dialog.
    pub(super) fn git_push(&mut self, _: &GitPush, _: &mut Window, cx: &mut Context<Self>) {
        if self.repo.is_none() {
            return;
        }
        if !Self::settings(cx).git_push_confirm() {
            self.run_git("Push", |repo| repo.push(), cx);
            return;
        }
        // Fleet's dialog (M10 git pass): "Git Push" over the question, Push
        // as a dangerous button.
        let question = self.git_tool.read(cx).push_question();
        self.confirm_checked(
            "Git Push".into(),
            Some(question.into()),
            vec![
                DialogButton::dangerous("Push"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            |this, choice, never_ask, cx| {
                if choice == 0 {
                    if never_ask {
                        crate::settings::set_value("git.push.confirm", false.into(), cx);
                    }
                    this.run_git("Push", |repo| repo.push(), cx);
                }
            },
        );
    }

    /// `git/pull`.
    pub(super) fn git_pull(&mut self, _: &GitPull, _: &mut Window, cx: &mut Context<Self>) {
        self.run_git("Pull", |repo| repo.pull(), cx);
    }

    /// Runs a git command off the main thread, then shows its report as a
    /// notification and in the Git tool, and reads git again.
    pub(super) fn run_git(
        &mut self,
        what: &'static str,
        op: impl FnOnce(&weep_git::Repo) -> anyhow::Result<String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { op(&repo).map_err(|e| format!("{e:#}")) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match &result {
                    Ok(report) => {
                        let message = Some(report.clone()).filter(|r| !r.is_empty());
                        this.notify(Level::Info, what, message, cx);
                    }
                    Err(e) => this.notify_error(&format!("{what} failed"), e.clone(), cx),
                }
                this.git_tool.update(cx, |t, cx| t.report(result, cx));
                this.refresh_git(cx);
                this.files_changed(cx);
            });
        })
        .detach();
    }

    /// `git/revert`: the target files' changes, after `git.revert.confirm`'s dialog.
    pub(super) fn git_revert(
        &mut self,
        _: &GitRevert,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let files = self.target_files(window, cx);
        let entries: Vec<StatusEntry> = repo
            .status_entries()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| files.iter().any(|f| e.path == *f || e.path.starts_with(f)))
            .collect();
        self.revert_entries(entries, cx);
    }

    /// Reverts the entries, asking first when `git.revert.confirm` is on:
    /// Fleet's "Git Revert" dialog for one file (M10 pass) with its "Do not
    /// ask again" check box (M10 forms: ticked and confirmed, it turns
    /// `git.revert.confirm` off), the wording for several an estimate.
    pub(super) fn revert_entries(&mut self, entries: Vec<StatusEntry>, cx: &mut Context<Self>) {
        if entries.is_empty() {
            return;
        }
        if !Self::settings(cx).git_revert_confirm() {
            self.do_revert(entries, cx);
            return;
        }
        let question = if entries.len() == 1 {
            let name = entries[0]
                .path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            format!("`{name}`")
        } else {
            format!("{} files", entries.len())
        };
        self.confirm_checked(
            "Git Revert".into(),
            Some(format!("Do you want to revert changes in {question}?").into()),
            vec![
                DialogButton::dangerous("Revert"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |this, choice, never_ask, cx| {
                if choice == 0 {
                    if never_ask {
                        crate::settings::set_value("git.revert.confirm", false.into(), cx);
                    }
                    this.do_revert(entries, cx);
                }
            },
        );
    }

    fn do_revert(&mut self, entries: Vec<StatusEntry>, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        for entry in &entries {
            if let Err(e) = repo.revert(entry) {
                self.notify_error("Revert failed", format!("{e:#}"), cx);
            }
        }
        // A reverted open file takes the disk's text at once.
        for doc in self.documents.clone() {
            let path = doc.read(cx).path.clone();
            if path.is_some_and(|p| entries.iter().any(|e| e.path == p)) {
                doc.update(cx, |d, cx| {
                    if !d.is_dirty() {
                        let _ = d.reload_from_disk(cx);
                    } else {
                        d.note_disk_change(cx);
                    }
                });
            }
        }
        self.refresh_git(cx);
        self.files_changed(cx);
    }

    /// `git/history/jump-to-tool`: the History tool.
    pub(super) fn git_history_jump_to_tool(
        &mut self,
        _: &GitHistoryJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_tool(tool_side(Tool::History), Tool::History, window, cx);
        let handle = self.history_tool.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }

    /// The Git tool's options button (M10 diff forms, Fleet's tool-01,
    /// -03, -04): a secondary "Group by" header, "Directory" and, under a
    /// separator, "Amend Commit", each with a check while on. Fleet keeps
    /// the menu open after a click; WEEP's menu closes (a gap).
    fn show_git_options(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let (grouped, amend) = {
            let options = &self.git_tool.read(cx).options;
            (options.group_by_directory, options.amend)
        };
        let theme = cx.global::<crate::theme::Theme>().clone();
        // A check before a row that is on, the same room left blank when
        // off, so the labels line up (tool-03).
        let check = |on: bool| crate::menu::MenuIcon {
            path: "weep/check".into(),
            color: if on {
                theme.icon_primary
            } else {
                gpui::transparent_black()
            },
            glyph: if on { "✓" } else { " " },
        };
        let row = |label: &'static str, on: bool, f: Box<dyn Fn(&mut App)>| {
            let mut entry = MenuEntry::custom(label, move |_, cx| f(cx));
            if let MenuEntry::Item(item) = &mut entry {
                item.icon = Some(check(on));
            }
            entry
        };
        let tool = self.git_tool.clone();
        let group = row(
            "Directory",
            grouped,
            Box::new(move |cx| tool.update(cx, |t, cx| t.set_group_by_directory(!grouped, cx))),
        );
        let tool = self.git_tool.clone();
        let amend_row = row(
            "Amend Commit",
            amend,
            Box::new(move |cx| tool.update(cx, |t, cx| t.set_amend(!amend, cx))),
        );
        let entries = vec![
            MenuEntry::disabled("Group by"),
            group,
            MenuEntry::Separator,
            amend_row,
        ];
        self.open_menu(entries, at, None, cx);
    }

    /// `git/commit/jump-to-tool`: the Git tool with its message field focused.
    pub(super) fn git_commit_jump_to_tool(
        &mut self,
        _: &GitCommitJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_tool(tool_side(Tool::Git), Tool::Git, window, cx);
        let handle = self.git_tool.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }

    /// `git/file-history`: the History tool filtered to the active file.
    pub(super) fn git_file_history(
        &mut self,
        _: &GitFileHistory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file = self.target_file(window, cx);
        self.history_tool.update(cx, |t, cx| t.set_file(file, cx));
        self.choose_tool(tool_side(Tool::History), Tool::History, window, cx);
    }

    /// The branch tag's menu (ninth pass): "+ Create New Branch..."
    /// (`git/new-branch`), then every local branch, the current one with a
    /// dot and its counts against the upstream; a row checks its branch out.
    pub(super) fn show_branches(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = *cx.global::<Metrics>();
        let position = point(
            at.x - px(m.branch_menu_offset_x),
            px(m.toolbar_height + m.branch_menu_gap),
        );
        self.branches_menu(position, cx);
        self.menu_button = Some(crate::toolbar::Button::Branch);
    }

    /// The branches menu at a position (the Git tool's branch chip opens it
    /// too): Fleet's rows, `workspace/branch_menu.rs`. While a merge or a
    /// rebase is stopped the menu is one row, "Resolve Conflicts..."
    /// (merge-13).
    fn branches_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if repo.operation().is_some() {
            let weak = cx.weak_entity();
            let entry = MenuEntry::custom("Resolve Conflicts...", move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.resolve_conflicts(window, cx));
            });
            self.open_menu(vec![entry], position, None, cx);
            return;
        }
        self.branch_tag_menu(position, cx);
    }

    /// Fleet's toast after a checkout (branch-11): a green check, "Checked
    /// out feature successfully" over git's own line.
    pub(super) fn report_checkout(
        &mut self,
        name: &str,
        result: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(report) => {
                self.branch = Some(name.to_string().into());
                self.notify(
                    Level::Success,
                    format!("Checked out {name} successfully"),
                    Some(report).filter(|r| !r.is_empty()),
                    cx,
                );
            }
            Err(e) => self.notify_error("Cannot check out branch", git_sentence(&e), cx),
        }
        self.refresh_git(cx);
        self.files_changed(cx);
    }

    /// The Merging tag's "Resolve Conflicts...": the Git tool with its
    /// commit field focused, its "Resolve conflicts" rows in view, as
    /// Fleet's row opens it (merge-editor shots `tag-01`, `tag-02`; Fleet
    /// opened a second Git tab for it, WEEP selects its one Git tool).
    fn resolve_conflicts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git_commit_jump_to_tool(&GitCommitJumpToTool, window, cx);
    }

    /// `git/new-branch`, the branch menu's "Create New Branch...": Fleet's
    /// prompt "Create branch and checkout" (branch-04).
    pub(super) fn git_new_branch(
        &mut self,
        _: &GitNewBranch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            self.notify_error(
                "Cannot create branch",
                "This folder is not in a Git repository".to_string(),
                cx,
            );
            return;
        };
        let from = repo.branch().unwrap_or_else(|| "HEAD".to_string());
        self.open_prompt(PromptKind::NewBranch { from }, "", Vec::new(), window, cx);
    }

    /// `git/branches`: the branch tag's menu, under the toolbar's middle
    /// when no click says where the tag is.
    pub(super) fn git_branches(
        &mut self,
        _: &GitBranches,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = *cx.global::<Metrics>();
        let middle = window.viewport_size().width / 2.;
        let position = point(
            middle - px(m.branch_menu_offset_x),
            px(m.toolbar_height + m.branch_menu_gap),
        );
        self.branches_menu(position, cx);
        self.menu_button = Some(crate::toolbar::Button::Branch);
    }

    /// What keeps the branch prompt open: nothing typed, or a name that
    /// exists ("Branch 'feature' already exists", branch-09). A name git
    /// would refuse is not an error in Fleet: it is made into one git
    /// takes ("bad name.." became `bad_name_`, branch-07).
    pub(super) fn branch_name_error(&self, typed: &str) -> Option<String> {
        let repo = self.repo.as_ref()?;
        let name = weep_git::sanitize_branch_name(typed);
        if name.is_empty() {
            // Fleet's answer to an empty field was not shot; the prompt
            // stays as it is.
            return Some("Enter branch name".to_string());
        }
        repo.branch_exists(&name)
            .then(|| format!("Branch '{name}' already exists"))
    }

    /// The prompt's name made a branch from the current one and checked
    /// out; Fleet's toast follows ("Checked out f successfully" over
    /// "Switched to a new branch 'f'"). What git still refuses is a
    /// notification with its sentence. Made from another branch than the
    /// current one ("New Branch from 'x'", M10 branch-menu lane), it starts
    /// at that branch.
    pub(super) fn create_branch(&mut self, name: String, from: String, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let other = repo.branch().is_some_and(|b| b != from) && repo.branch_exists(&from);
        cx.spawn(async move |this, cx| {
            let made = name.clone();
            let result = cx
                .background_spawn(async move {
                    if other {
                        repo.create_branch_from(&made, &from)
                    } else {
                        repo.create_branch(&made)
                    }
                    .map_err(|e| format!("{e:#}"))
                })
                .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(report) => this.report_checkout(&name, Ok(report), cx),
                Err(e) => {
                    this.notify_error("Cannot create branch", git_sentence(&e), cx);
                    this.refresh_git(cx);
                }
            });
        })
        .detach();
    }

    /// `git.autoFetch`: a `git fetch` every `git.fetchInterval` minutes, off
    /// the main thread, counted on the disk poll's seconds.
    fn auto_fetch(&mut self, cx: &mut Context<Self>) {
        let settings = Self::settings(cx);
        if !settings.git_auto_fetch() {
            return;
        }
        let every = (settings.git_fetch_interval_min() * 60.).round().max(1.) as u32;
        if self.disk_ticks % every != 0 {
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        cx.background_spawn(async move {
            if let Err(e) = repo.fetch() {
                eprintln!("weep: {e:#}");
            }
        })
        .detach();
    }

    /// Starts the once-a-second look at the open files' modification times.
    pub(super) fn watch_disk(&mut self, cx: &mut Context<Self>) {
        self.disk_poll = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            if this.update(cx, |ws, cx| ws.check_disk(cx)).is_err() {
                break;
            }
        }));
    }

    /// A file changed under an open document: reloaded when the document is
    /// clean, else the editor shows Fleet's banner with Overwrite and Reload.
    /// Files created, deleted or renamed by another program show in the tree
    /// and Goto (`watch_folders`).
    fn check_disk(&mut self, cx: &mut Context<Self>) {
        self.disk_ticks = self.disk_ticks.wrapping_add(1);
        // A poll that finds the last refresh still reading skips its turn.
        if self.disk_ticks % 5 == 0 && !self.git_refreshing {
            self.refresh_git(cx);
        }
        self.auto_fetch(cx);
        self.watch_folders(cx);
        self.refresh_authors(cx); // M12
        let mut changed = false;
        for doc in self.documents.clone() {
            // M10: gone from disk or back, writable or not (`file_states.rs`).
            changed |= doc.update(cx, |d, cx| d.check_file(cx));
            if doc.read(cx).disk_changed() {
                doc.update(cx, |d, cx| d.note_disk_change(cx));
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// "File has been changed on disk": the pill over the editor, Overwrite
    /// saving the document's text, Reload taking the disk's.
    pub(super) fn render_banner(
        &self,
        editor: Entity<EditorView>,
        theme: &Theme,
        m: &Metrics,
    ) -> impl IntoElement {
        let theme = theme.clone();
        let m = *m;
        crate::skin::with_window(move |_, cx| {
            if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
                Self::banner_tui(editor, &theme, &m, crate::skin::Cell::current(cx))
            } else {
                Self::banner_fleet(editor, &theme, &m).into_any_element()
            }
        })
    }

    fn banner_save(editor: &Entity<EditorView>, cx: &mut App) {
        editor.update(cx, |e, cx| {
            if let Err(err) = e.save(cx) {
                eprintln!("weep: cannot save: {err:#}");
            }
        });
    }

    fn banner_reload(editor: &Entity<EditorView>, cx: &mut App) {
        editor.update(cx, |e, cx| {
            e.document.update(cx, |d, cx| {
                if let Err(err) = d.reload_from_disk(cx) {
                    eprintln!("weep: cannot reload: {err:#}");
                }
            });
        });
    }

    /// The banner in the tui skin: a box of three rows a row under the
    /// island's top edge, the message and two buttons on whole cells.
    fn banner_tui(
        editor: Entity<EditorView>,
        theme: &Theme,
        m: &Metrics,
        cell: crate::skin::Cell,
    ) -> AnyElement {
        const TEXT: &str = "File has been changed on disk";
        let overwrite = editor.clone();
        let reload = editor;
        let cols = 2 + 1 + TEXT.len() + 2 + "[ Overwrite ]".len() + 1 + "[ Reload ]".len() + 1;
        let body = div()
            .size_full()
            .px(px(cell.w))
            .flex()
            .whitespace_nowrap()
            .text_color(theme.text_primary)
            .child(div().flex_1().child(TEXT))
            .child(
                crate::skin::button("banner-overwrite", "Overwrite", true, theme, cell)
                    .on_click(move |_, _, cx| Self::banner_save(&overwrite, cx)),
            )
            .child(div().w(px(cell.w)))
            .child(
                crate::skin::button("banner-reload", "Reload", true, theme, cell)
                    .on_click(move |_, _, cx| Self::banner_reload(&reload, cx)),
            )
            .into_any_element();
        div()
            .absolute()
            .top(px(cell.h))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                crate::skin::boxed(
                    cell,
                    cols,
                    3,
                    Vec::new(),
                    Vec::new(),
                    body,
                    theme.popup_bg,
                    theme.warning,
                    theme,
                    *m,
                )
                .occlude(),
            )
            .into_any_element()
    }

    /// Fleet's banner (the reference).
    fn banner_fleet(editor: Entity<EditorView>, theme: &Theme, m: &Metrics) -> impl IntoElement {
        let overwrite = editor.clone();
        let reload = editor;
        let button = |id: &'static str, label: &'static str| {
            crate::dialog::button(
                id,
                label.into(),
                crate::dialog::ButtonKind::Primary,
                false,
                theme,
                m,
            )
            .h(px(m.banner_button_height))
            .border_0()
            .px(px(m.banner_button_pad_x))
        };
        div()
            .absolute()
            .top(px(m.banner_top))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .h(px(m.banner_height))
                    .pl(px(m.banner_pad_left))
                    .pr(px(m.banner_pad_right))
                    .flex()
                    .items_center()
                    .gap(px(m.banner_gap))
                    .rounded(px(m.popup_radius))
                    .border_1()
                    .border_color(theme.popup_border)
                    .bg(theme.popup_bg)
                    .font_family(theme.ui_font.clone())
                    .text_size(px(m.ui_font_size))
                    .text_color(theme.text_primary)
                    .shadow(vec![BoxShadow {
                        color: theme.shadow_medium,
                        offset: point(px(0.), px(m.popup_shadow_offset_y)),
                        blur_radius: px(m.popup_shadow_blur),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .child("File has been changed on disk")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(m.banner_button_gap))
                            .child(button("banner-overwrite", "Overwrite").on_click(
                                move |_, _, cx| {
                                    overwrite.update(cx, |e, cx| {
                                        if let Err(err) = e.save(cx) {
                                            eprintln!("weep: cannot save: {err:#}");
                                        }
                                    });
                                },
                            ))
                            .child(button("banner-reload", "Reload").on_click(move |_, _, cx| {
                                reload.update(cx, |e, cx| {
                                    e.document.update(cx, |d, cx| {
                                        if let Err(err) = d.reload_from_disk(cx) {
                                            eprintln!("weep: cannot reload: {err:#}");
                                        }
                                    });
                                });
                            })),
                    ),
            )
    }

    /// A tab's menu (batch 7): Close, Close Other Tabs, Close All Tabs, Close
    /// Saved Tabs, Split Right, Open In ›. Fleet's Split Down and Pin wait
    /// for vertical splits and pinned tabs.
    fn tab_menu(cx: &App) -> Vec<MenuEntry> {
        let mut entries = Self::entries(
            &[
                "Close=close-tab",
                "tabs/close-other-tabs",
                "tabs/close-all-tabs",
                "tabs/close-saved-tabs",
                "-",
                "split-right",
                "-",
            ],
            cx,
        );
        entries.push(Self::open_in_submenu(cx));
        entries
    }

    /// The editor's menu (batch 7): Quick Fixes..., then Refactor ›, Go To ›,
    /// Reformat Code, then Git ›, then Cut, Copy, Paste (Fleet's AI Actions
    /// and Plugins rows are out of scope). The Refactor and Go To rows'
    /// contents are estimates (M7).
    fn editor_menu(cx: &App) -> Vec<MenuEntry> {
        let mut entries = Self::entries(&["quick-fixes", "-"], cx);
        entries.push(MenuEntry::submenu(
            "Refactor",
            Self::entries(&["rename", "-", "optimize-imports"], cx),
        ));
        entries.push(MenuEntry::submenu(
            "Go To",
            Self::entries(
                &[
                    "go-to-declaration",
                    "go-to-type-declaration",
                    "find-usages",
                    "-",
                    "goto/line",
                    "goto/file",
                    "goto/symbol",
                    "show-file-symbols",
                    "-",
                    "goto/everything",
                ],
                cx,
            ),
        ));
        entries.extend(Self::entries(&["reformat-code", "-"], cx));
        entries.push(MenuEntry::submenu("Git", Self::git_menu(cx)));
        entries.extend(Self::entries(&["-", "cut", "copy", "paste"], cx));
        entries
    }

    /// macOS: the menu bar as Fleet's, the application menu then the main
    /// menu's nine submenus, set when this window takes the focus (the Git
    /// rows' greying follows the repository then).
    pub(super) fn set_native_menus(&self, cx: &mut App) {
        let mut menus = vec![crate::app_menu()];
        for entry in self.main_menu(cx) {
            if let MenuEntry::Submenu { label, entries, .. } = entry {
                menus.push(gpui::Menu::new(label).items(crate::menu::native_items(&entries)));
            }
        }
        cx.set_menus(menus);
    }

    /// The main menu (batch 7): Fleet's nine submenus; Git's rows are the
    /// M10 git pass's (`git_forms.rs`).
    fn main_menu(&self, cx: &App) -> Vec<MenuEntry> {
        vec![
            MenuEntry::submenu(
                "File",
                Self::entries(
                    &[
                        "New File...=new-file",
                        "New Folder...=files/new-folder",
                        "-",
                        "save-file",
                        "save-all",
                        "-",
                        "close-tab",
                        "close-window",
                        "-",
                        "open-settings",
                        "edit-settings-file",
                        "edit-keymap-file",
                        "-",
                        "Recent Workspaces=show-recent-workspaces",
                        "-",
                        "quit",
                    ],
                    cx,
                ),
            ),
            MenuEntry::submenu(
                "Edit",
                Self::entries(
                    &[
                        "undo",
                        "redo",
                        "-",
                        "cut",
                        "copy",
                        "paste",
                        "editor/paste-from-history",
                        "-",
                        "find",
                        "replace",
                        "find-in-path",
                        "replace-in-path",
                        "-",
                        "select-all",
                        "expand-selection",
                        "shrink-selection",
                        "-",
                        "editor/change-line-endings",
                    ],
                    cx,
                ),
            ),
            MenuEntry::submenu(
                "View",
                Self::entries(
                    &[
                        "toggle-left-panel",
                        "toggle-bottom-panel",
                        "toggle-right-panel",
                        "hide-all-panels",
                        "-",
                        "split-right",
                        "split-down",
                        "unsplit",
                        "-",
                        "zoom-in",
                        "zoom-out",
                        "reset-zoom",
                        "-",
                        "toggle-full-screen",
                        "toggle-hidden-files",
                    ],
                    cx,
                ),
            ),
            MenuEntry::submenu(
                "Goto",
                Self::entries(
                    &[
                        "goto/everything",
                        "goto/file",
                        "goto/symbol",
                        "goto/action",
                        "goto/tool",
                        "-",
                        "goto/line",
                        "show-file-symbols",
                        "-",
                        "goto/go-to-next-tab",
                        "goto/go-to-previous-tab",
                    ],
                    cx,
                ),
            ),
            MenuEntry::submenu(
                "Code",
                Self::entries(
                    &[
                        "completion",
                        "show-parameter-info",
                        "show-documentation",
                        "quick-fixes",
                        "-",
                        "go-to-declaration",
                        "go-to-type-declaration",
                        "find-usages",
                        "back",
                        "forward",
                        "-",
                        "rename",
                        "reformat-code",
                        "optimize-imports",
                        "-",
                        "comment-line",
                        "comment-block",
                        "-",
                        "expand-selection",
                        "shrink-selection",
                        "editor/move-caret-to-matching-bracket",
                        "-",
                        "toggle-case",
                        "join-lines",
                        "editor/duplicate-line",
                        "editor/delete-line",
                        "editor/expand-folding",
                        "editor/collapse-folding",
                    ],
                    cx,
                ),
            ),
            MenuEntry::submenu("Run", {
                // The terminal rows' place in Fleet's menus is an estimate (M5).
                let mut run = vec![MenuEntry::disabled("Run configurations arrive with M6")];
                run.push(MenuEntry::Separator);
                run.extend(Self::entries(
                    &[
                        "terminal/new-tool",
                        "terminal/new-with-profile",
                        "terminal/toggle",
                    ],
                    cx,
                ));
                run
            }),
            MenuEntry::submenu("Git", self.main_git_menu(cx)),
            MenuEntry::submenu(
                "Window",
                Self::entries(
                    &[
                        "minimize-window",
                        "toggle-full-screen",
                        "-",
                        "Recent Workspaces=show-recent-workspaces",
                        "notifications/toggle",
                    ],
                    cx,
                ),
            ),
            MenuEntry::submenu(
                "Help",
                Self::entries(&["edit-keymap-file", "-", "about"], cx),
            ),
        ]
    }

    /// The tree's events beyond opening a file: its menu, and rows moved by drag and drop.
    pub(super) fn on_file_tree_event(&mut self, event: &FileTreeEvent, cx: &mut Context<Self>) {
        match event {
            FileTreeEvent::ContextMenu { is_dir, position } => {
                let entries = self.file_menu(*is_dir, cx);
                let focus = self.file_tree.read(cx).focus_handle(cx);
                self.open_menu(entries, *position, Some(focus), cx);
            }
            FileTreeEvent::Moved { from, to } => self.path_renamed(from, to.clone(), cx),
            FileTreeEvent::Renamed { from, to } => {
                self.path_renamed(from, to.clone(), cx);
                let handle = self.file_tree.read(cx).focus_handle(cx);
                self.focus_later(handle, cx);
            }
            FileTreeEvent::Open { .. } => {}
        }
    }

    /// A right click on a tab: the tab becomes active, then its menu opens.
    pub(super) fn tab_context_menu(
        &mut self,
        p: usize,
        ix: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_tab(p, ix, window, cx);
        let focus = self.active_editor().map(|e| e.read(cx).focus_handle(cx));
        let entries = Self::tab_menu(cx);
        self.open_menu(entries, position, focus, cx);
    }

    /// A right click on a split's tab row past its last tab (WEEP's own, at
    /// the owner's ask: VS Code's menu there; Fleet's row has none). The
    /// split becomes the active one, so that its rows act on it.
    pub(super) fn tab_row_context_menu(
        &mut self,
        p: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.panes.get(p).and_then(|pane| pane.active) {
            Some(ix) => self.activate_tab(p, ix, window, cx),
            None if p < self.panes.len() => {
                self.active_pane = p;
                let handle = self.panes[p].focus_handle.clone();
                handle.focus(window, cx);
            }
            None => return,
        }
        let movable = !self.pane_movable_tabs(cx).is_empty();
        let focus = self.active_editor().map(|e| e.read(cx).focus_handle(cx));
        let entries = Self::tab_row_menu(movable, cx);
        self.open_menu(entries, position, focus, cx);
    }

    /// The tab row's menu: a new file, Goto's file list, a terminal, the
    /// two splits, the split's file tabs in a new window (greyed when none
    /// of its tabs shows a file a window can open).
    fn tab_row_menu(movable: bool, cx: &App) -> Vec<MenuEntry> {
        let mut entries = Self::entries(
            &[
                "New Text File=new-file",
                "Open File...=goto/file",
                "-",
                "terminal/new-tool",
                "-",
                "split-right",
                "split-down",
                "-",
                "weep/move-tab-into-new-window",
                "weep/copy-tab-into-new-window",
            ],
            cx,
        );
        for entry in &mut entries {
            if let MenuEntry::Item(item) = entry {
                if item.action.partial_eq(&MoveTabIntoNewWindow)
                    || item.action.partial_eq(&CopyTabIntoNewWindow)
                {
                    item.enabled = movable;
                }
            }
        }
        entries
    }

    /// A right click in an editor.
    pub(super) fn editor_context_menu(
        &mut self,
        editor: &Entity<EditorView>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let focus = editor.read(cx).focus_handle(cx);
        // A typo under the click (the click put the caret there): its fixes
        // first, as Windows Notepad lists them (the owner's ask; Fleet's
        // menu has no spelling rows), then the menu.
        let mut entries = Vec::new();
        if let Some((range, word, suggestions)) = editor.update(cx, |e, cx| e.typo_at_caret(cx)) {
            for (title, action) in crate::editor::spell::rows(&word, &suggestions) {
                let editor = editor.downgrade();
                let (range, word) = (range.clone(), word.clone());
                entries.push(MenuEntry::custom(title, move |_, cx| {
                    let (range, word, action) = (range.clone(), word.clone(), action.clone());
                    editor
                        .update(cx, |e, cx| {
                            e.apply_spelling_action(range, &word, action, cx)
                        })
                        .ok();
                }));
            }
            entries.push(MenuEntry::Separator);
        }
        entries.extend(Self::editor_menu(cx));
        self.open_menu(entries, position, Some(focus), cx);
    }

    /// M8: a right click on a breakpoint in an editor's gutter opens Fleet's
    /// breakpoint menu at the pointer (batch 13; `breakpoints::gutter_menu`).
    pub(super) fn breakpoint_context_menu(
        &mut self,
        editor: &Entity<EditorView>,
        position: Point<Pixels>,
        path: &std::path::Path,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        let focus = editor.read(cx).focus_handle(cx);
        let entries = crate::breakpoints::gutter_menu(path, line, cx);
        self.open_menu(entries, position, Some(focus), cx);
    }

    // ---- the Goto panel -------------------------------------------------------------------

    fn goto_sources(&mut self, cx: &mut Context<Self>) -> GotoSources {
        let (show_shortcuts, symbols_first, exclude, search_big_files) = {
            let s = Self::settings(cx);
            (
                s.goto_panel_show_shortcuts(),
                s.ff_preview_file_symbols_in_goto(),
                s.files_exclude(),
                s.ff_search_in_big_unindexed_files(),
            )
        };
        let active = self.active_editor().map(|e| e.read(cx).document.clone());
        let mut docs: Vec<Entity<Document>> = self.documents.clone();
        if let Some(active) = &active {
            docs.retain(|d| d != active);
            docs.insert(0, active.clone());
        }
        let outline = active
            .as_ref()
            .map(|d| d.update(cx, |d, _| d.outline_symbols().to_vec()))
            .unwrap_or_default();
        let symbols = docs
            .iter()
            .filter_map(|d| {
                d.update(cx, |d, _| {
                    let path = d.path.clone()?;
                    let symbols = d.symbols().to_vec();
                    Some((path, symbols))
                })
            })
            .collect();
        let active_tools: Vec<Tool> = self
            .panels
            .iter()
            .flat_map(|p| p.all_tools().map(|t| t.tool))
            .collect();
        // Each open file's caret for its preview: the active tab's, then
        // the first tab's in `find_tab`'s order.
        let mut file_carets = HashMap::new();
        let pane = &self.panes[self.active_pane];
        let active_tab = pane.active.and_then(|ix| pane.tabs.get(ix));
        let tabs = active_tab.into_iter().chain(self.every_tab());
        for editor in tabs.filter_map(Tab::editor) {
            let caret = editor.update(cx, |e, cx| Some((e.path(cx)?, e.cursor_position(cx))));
            if let Some((path, caret)) = caret {
                file_carets.entry(path).or_insert(caret);
            }
        }
        GotoSources {
            root: self.root.clone(),
            files: self.file_index.clone(),
            recent: self.recent.clone(),
            file_carets,
            symbols,
            outline,
            tools: self.offered_tools(),
            tool_titles: self.tool_titles(),
            action_titles: self.tool_action_titles(),
            active_tools,
            workspaces: Layout::recent_workspaces(),
            snippets: self.snippet_sources(cx),
            has_editor: self.active_editor().is_some(),
            runs: self.goto_run_rows(cx),
            repo: self.repo.clone(),
            snapshots: self.goto_snapshots(cx),
            preview_hidden: self.goto_preview_hidden,
            show_shortcuts,
            symbols_first,
            overrides: Self::overrides(cx),
            exclude,
            search_big_files,
            hidden_actions: [self.goto_hidden_actions(), self.hidden_test_actions()].concat(),
            // Filled by `open_goto`, which has the window to ask.
            unavailable_actions: Default::default(),
            // M12: filled by `open_recent_locations` for its list alone.
            locations: Vec::new(),
            changed_only: false,
            here: None,
        }
    }

    /// The actions nothing would take from where the focus is now (asked
    /// before the Goto panel takes it): no listener on the focused
    /// element's path nor a global one, or an editor's action with no
    /// editor. The Actions list greys them (Fleet's does; seen).
    fn unavailable_actions(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> std::collections::HashSet<&'static str> {
        let no_editor = self.active_editor().is_none();
        crate::keymap::ACTION_IDS
            .iter()
            .copied()
            .filter(|id| match action_for(id) {
                None => true,
                Some(action) => {
                    (no_editor && is_editor_action(id))
                        || !(window.is_action_available(&*action, cx)
                            || cx.is_action_available(&*action))
                }
            })
            .collect()
    }

    /// Opens the Goto panel in `mode`. While it is open, the chord of the
    /// list it shows closes it and another list's chord switches to that
    /// list with an empty field (`goto::Reopen`; batch 13). The field
    /// starts with the editor's one-line selection when
    /// `editor.useSelectionForSearch` is on.
    pub(super) fn open_goto(
        &mut self,
        mode: GotoMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(goto) = self.goto.clone() {
            match goto.read(cx).mode().reopen(mode) {
                crate::goto::Reopen::Close => {
                    self.goto = None;
                    self.leave_goto(window, cx);
                    cx.notify();
                }
                crate::goto::Reopen::Switch => {
                    goto.update(cx, |g, cx| g.switch_to(mode, cx));
                    goto.read(cx).focus_handle(cx).focus(window, cx);
                }
            }
            return;
        }
        let use_selection = Self::settings(cx).editor_use_selection_for_search();
        // A snippet takes the selection as `TM_SELECTED_TEXT`, not as a query.
        let initial = if use_selection
            && mode != GotoMode::Workspaces
            && mode != GotoMode::Snippets
            && mode != GotoMode::RecentLocations
        {
            self.active_editor()
                .cloned()
                .map(|e| e.update(cx, |e, cx| e.selected_text(cx)))
                .filter(|t| !t.is_empty() && !t.contains('\n'))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let mut sources = self.goto_sources(cx);
        sources.unavailable_actions = self.unavailable_actions(window, cx);
        let open_document = self.open_document_fn(cx);
        let goto = cx.new(|cx| GotoPanel::new(mode, sources, &initial, open_document, cx));
        cx.subscribe_in(&goto, window, Self::on_goto_event).detach();
        self.goto_return = window.focused(cx);
        goto.read(cx).focus_handle(cx).focus(window, cx);
        self.goto = Some(goto);
        self.jump_to = None;
        cx.notify();
    }

    /// Goto closed: the focus goes back where it was opened from (the
    /// keyboard probe, §6), or to the editor.
    fn leave_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.goto_return.take() {
            Some(handle) => handle.focus(window, cx),
            None => self.focus_editor_now(window, cx),
        }
    }

    /// How a preview (Goto's, the inline usages') reads a file: an open
    /// document, else the file from disk (never a big one); a fresh document
    /// stays the preview's own and goes with it.
    pub(super) fn open_document_fn(&self, cx: &App) -> crate::goto::OpenDocument {
        let threshold = Self::settings(cx).local_big_file_minimum_threshold_mb();
        let documents = self.documents.clone();
        Rc::new(move |path, cx| {
            if let Some(d) = documents
                .iter()
                .find(|d| d.read(cx).path.as_deref() == Some(path))
            {
                return Some(d.clone());
            }
            let size = std::fs::metadata(path).ok()?.len() as f64 / 1024. / 1024.;
            if size >= threshold {
                return None;
            }
            let text = String::from_utf8(std::fs::read(path).ok()?).ok()?;
            Some(cx.new(|cx| {
                let settings = &cx.global::<AppSettings>().settings;
                Document::new(Some(path.to_path_buf()), &text, settings)
            }))
        })
    }

    /// `find-in-path` / `replace-in-path`: the Text Search tab.
    fn open_text_search(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        // The other of find/replace-in-path on the Text Search tab turns
        // the Replace field on or off, keeping the query.
        if let Some(goto) = self.goto.clone() {
            let g = goto.read(cx);
            if g.mode() == GotoMode::TextSearch && g.replace_mode() != replace {
                goto.update(cx, |g, cx| g.set_replace_mode(replace, cx));
                goto.read(cx).focus_handle(cx).focus(window, cx);
                return;
            }
        }
        self.open_goto(GotoMode::TextSearch, window, cx);
        if replace {
            if let Some(goto) = self.goto.clone() {
                goto.update(cx, |g, cx| g.set_replace_mode(true, cx));
            }
        }
    }

    fn on_goto_event(
        &mut self,
        goto: &Entity<GotoPanel>,
        event: &GotoEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.goto.as_ref() != Some(goto) {
            return;
        }
        match event {
            GotoEvent::Open { target, split } => {
                self.goto = None;
                self.open_goto_target(target.clone(), *split, window, cx);
            }
            GotoEvent::Cancel => {
                self.goto = None;
                self.leave_goto(window, cx);
            }
            GotoEvent::RemoveLocation { path, line } => self.forget_location(path, *line),
            GotoEvent::PreviewToggled(hidden) => {
                self.goto_preview_hidden = *hidden;
                self.save_layout();
            }
            GotoEvent::ReplaceAll {
                query,
                replacement,
                files,
            } => self.apply_replace_all(query, replacement, files, cx),
            GotoEvent::ReplaceOne {
                query,
                path,
                row,
                range,
                replacement,
            } => {
                self.open_path(path.clone(), false, cx);
                // Not when another file stayed active (a big file asks
                // first), nor when the text there no longer matches.
                if let Some(editor) = self
                    .active_editor()
                    .filter(|e| e.read(cx).path(cx).as_deref() == Some(path.as_path()))
                    .cloned()
                {
                    editor.update(cx, |e, cx| {
                        let text = e.document.read(cx).buffer.text();
                        if let Some((range, with)) =
                            query.replace_one(&text, *row, range, replacement)
                        {
                            e.replace_range(range, &with, cx);
                        }
                    });
                }
                self.files_changed(cx);
                goto.read(cx).focus_handle(cx).focus(window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn open_goto_target(
        &mut self,
        target: GotoTarget,
        split: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            GotoTarget::File(path) => {
                if split {
                    self.split_right(&SplitRight, window, cx);
                }
                self.open_path(path, false, cx);
                self.focus_editor_now(window, cx);
            }
            GotoTarget::Symbol { path, range } => {
                if split {
                    self.split_right(&SplitRight, window, cx);
                }
                self.open_path(path, false, cx);
                if let Some(editor) = self.active_editor().cloned() {
                    editor.update(cx, |e, cx| e.select_bytes(range, cx));
                }
                self.focus_editor_now(window, cx);
            }
            GotoTarget::TextMatch { path, row, range } => {
                if split {
                    self.split_right(&SplitRight, window, cx);
                }
                self.open_path(path, false, cx);
                if let Some(editor) = self.active_editor().cloned() {
                    editor.update(cx, |e, cx| {
                        let text = e.document.read(cx).buffer.text();
                        e.select_range(match_chars(&text, row, &range), cx);
                    });
                }
                self.focus_editor_now(window, cx);
            }
            GotoTarget::Action(id) => {
                // An editor's action runs in the editor; any other where
                // Goto was opened from (a panel's tool tab keys need the
                // panel's focus), as Fleet's do.
                if is_editor_action(&id) {
                    self.goto_return = None;
                    self.focus_editor_now(window, cx);
                } else {
                    self.leave_goto(window, cx);
                }
                if let Some(action) = action_for(&id) {
                    if is_editor_action(&id) && self.active_editor().is_none() {
                        return;
                    }
                    window.dispatch_action(action, cx);
                }
            }
            GotoTarget::Tool(Tool::Notifications) => {
                self.focus_editor_now(window, cx);
                if !self.notifications_open {
                    self.toggle_notifications(&ToggleNotifications, window, cx);
                }
            }
            GotoTarget::Tool(tool) => self.choose_tool(tool_side(tool), tool, window, cx),
            GotoTarget::Workspace(root) => {
                self.focus_editor_now(window, cx);
                crate::open_workspace_window(root, Vec::new(), false, (1280., 800.), cx);
            }
            GotoTarget::Snippet(snippet) => self.insert_chosen_snippet(&snippet, window, cx),
            // M12 (`workspace/goto_kinds.rs`).
            GotoTarget::Run { name, debug, .. } => {
                self.focus_editor_now(window, cx);
                self.goto_run(&name, debug, cx);
            }
            GotoTarget::Branch(name) => self.goto_branch(name, window, cx),
            GotoTarget::Commit { id, index } => self.goto_commit(id, index, window, cx),
            GotoTarget::Snapshot(id) => self.goto_snapshot(id, window, cx),
        }
    }

    // ---- actions ------------------------------------------------------------------------

    pub(super) fn goto_everything(
        &mut self,
        _: &GotoEverything,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_goto(GotoMode::Everything, window, cx);
    }
    pub(super) fn goto_file(&mut self, _: &GotoFile, window: &mut Window, cx: &mut Context<Self>) {
        self.open_goto(GotoMode::Files, window, cx);
    }
    pub(super) fn goto_symbol(
        &mut self,
        _: &GotoSymbol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_goto(GotoMode::Symbols, window, cx);
    }
    pub(super) fn goto_action(
        &mut self,
        _: &GotoAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_goto(GotoMode::Actions, window, cx);
    }
    pub(super) fn goto_tool(&mut self, _: &GotoTool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_goto(GotoMode::Tools, window, cx);
    }
    pub(super) fn goto_recent_file(
        &mut self,
        _: &GotoRecentFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_goto(GotoMode::Files, window, cx);
    }
    /// `show-file-symbols`: the Symbols in File list for the active file.
    pub(super) fn show_file_symbols(
        &mut self,
        _: &ShowFileSymbols,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_editor().is_none() {
            return;
        }
        self.open_goto(GotoMode::SymbolsInFile, window, cx);
    }
    pub(super) fn toggle_goto_preview(
        &mut self,
        _: &ToggleGotoPreview,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.goto.clone() {
            Some(goto) => goto.update(cx, |g, cx| g.toggle_preview(cx)),
            None => {
                self.goto_preview_hidden = !self.goto_preview_hidden;
                self.save_layout();
            }
        }
    }
    /// `open` (Ctrl+O): the path prompt, on the workspace's folder.
    pub(super) fn open_path_prompt(
        &mut self,
        _: &OpenPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let base = self.root.clone();
        let initial = crate::open_path::initial_text(&base);
        self.open_prompt(
            PromptKind::OpenPath { base },
            &initial,
            Vec::new(),
            window,
            cx,
        );
    }

    /// The path entered: a folder opens as a workspace in a new window (this
    /// one stays, as Fleet's), a file as a tab here; None when nothing is
    /// there (the prompt stays open and says so).
    pub(super) fn open_entered_path(
        &mut self,
        base: &Path,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let home = crate::open_path::home();
        match crate::open_path::target(text, base, home.as_deref()) {
            crate::open_path::Target::Folder(root) => {
                // The size `show-recent-workspaces` opens one at.
                cx.defer(move |cx| {
                    crate::open_workspace_window(root, Vec::new(), false, (1280., 800.), cx)
                });
                true
            }
            crate::open_path::Target::File(path) => {
                self.open_path(path, false, cx);
                true
            }
            crate::open_path::Target::Missing => false,
        }
    }

    pub(super) fn show_recent_workspaces(
        &mut self,
        _: &ShowRecentWorkspaces,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_goto(GotoMode::Workspaces, window, cx);
    }
    pub(super) fn find_in_path(
        &mut self,
        _: &FindInPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // From the Files tool on one folder (its menu's "Find in Files..."
        // row): Fleet opens Text Search with that folder in "In folder".
        let folder = match self.target_files(window, cx).as_slice() {
            [one] if one.is_dir() => Some(one.clone()),
            _ => None,
        };
        self.open_text_search(false, window, cx);
        if let (Some(folder), Some(goto)) = (folder, self.goto.clone()) {
            goto.update(cx, |g, cx| g.set_folder(&folder, cx));
        }
    }
    pub(super) fn replace_in_path(
        &mut self,
        _: &ReplaceInPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_search(true, window, cx);
    }
    /// `search/jump-to-tool`: the Search tool in its panel with the field focused.
    pub(super) fn search_jump_to_tool(
        &mut self,
        _: &SearchJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_tool(Side::Left, Tool::Search, window, cx);
        self.search_tool
            .update(cx, |tool, cx| tool.show(false, None, window, cx));
    }
    pub(super) fn files_jump_to_tool(
        &mut self,
        _: &FilesJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_tool(Side::Left, Tool::Files, window, cx);
    }

    pub(super) fn new_folder(
        &mut self,
        _: &NewFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = self.target_dir(window, cx);
        self.open_prompt(PromptKind::NewFolder { dir }, "", Vec::new(), window, cx);
    }
    pub(super) fn toggle_hidden_files(
        &mut self,
        _: &ToggleHiddenFiles,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_tree.update(cx, |tree, cx| tree.toggle_hidden(cx));
    }
    pub(super) fn open_in_associated_application(
        &mut self,
        _: &OpenInAssociatedApplication,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in self.target_files(window, cx) {
            cx.open_with_system(&path);
        }
    }
    pub(super) fn show_in_file_manager(
        &mut self,
        _: &ShowInFileManager,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.target_files(window, cx).first() {
            cx.reveal_path(path);
        }
    }
    pub(super) fn copy_path(&mut self, _: &CopyPath, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.target_files(window, cx);
        if paths.is_empty() {
            return;
        }
        let text = paths
            .iter()
            .map(|p| display_path(p))
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
    pub(super) fn copy_relative_path(
        &mut self,
        _: &CopyRelativePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = self.root.clone();
        let paths = self.target_files(window, cx);
        if paths.is_empty() {
            return;
        }
        let text = paths
            .iter()
            .map(|p| display_path(p.strip_prefix(&root).unwrap_or(p)))
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
    /// `tabs/close-all-tabs`: every tab of the active split.
    pub(super) fn close_all_tabs(
        &mut self,
        _: &CloseAllTabs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        let tabs = self.tab_ids(p, |_, _| true);
        self.close_tabs(tabs, window, cx);
    }
    pub(super) fn about(&mut self, _: &About, _: &mut Window, cx: &mut Context<Self>) {
        self.notify(
            Level::Info,
            format!("WEEP {}", env!("CARGO_PKG_VERSION")),
            Some("A native code editor in the shape of JetBrains Fleet.".into()),
            cx,
        );
    }

    /// `show-context-menu` from the keyboard: the focused view's menu by its
    /// row, caret or tab.
    pub(super) fn show_context_menu(
        &mut self,
        _: &ShowContextMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = window.mouse_position();
        // The Run & Debug popup: its selected row's "…" menu.
        if let Some(popup) = self.run_popup.clone() {
            if popup.read(cx).focus_handle(cx).contains_focused(window, cx) {
                popup.update(cx, |p, cx| p.more_selected(window, cx));
                return;
            }
        }
        let tree = self.file_tree.clone();
        if tree.read(cx).focus_handle(cx).contains_focused(window, cx) {
            tree.update(cx, |tree, cx| tree.request_context_menu(position, cx));
            return;
        }
        // The focused view's own menu, not the editor's under another view
        // (the sweep saw the editor's open over the Git tool). A list's
        // own menu went first (`list::ContextMenu`); here are the editor's,
        // a tab's, a panel tab's.
        if let Some(editor) = self.active_editor().cloned() {
            if editor
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
            {
                // Under the caret, not at the pointer (the keyboard probe:
                // by the row, nothing highlighted).
                let position = editor.update(cx, |e, cx| {
                    let caret = e.caret(cx);
                    e.eval_char_window_bounds(caret, window, cx).bottom_left()
                });
                self.editor_context_menu(&editor, position, cx);
                return;
            }
        }
        // A tool in a panel with no menu of its own: its tab's.
        if self.panel_tab_menu_by_key(window, cx) {
            return;
        }
        // A tab that is no editor (Settings, Changed Files, a preview):
        // the tab's menu, under the tab.
        let Some(p) = self
            .panes
            .iter()
            .position(|pane| pane.focus_handle.contains_focused(window, cx))
        else {
            return;
        };
        let Some(ix) = self.panes[p].active else {
            return;
        };
        let at = self.panes[p]
            .slots
            .borrow()
            .iter()
            .find(|(i, _)| *i == Some(ix))
            .map(|(_, b)| b.bottom_left())
            .unwrap_or(position);
        self.tab_context_menu(p, ix, at, window, cx);
    }
    /// The main menu, under the toolbar's menu button (batch 7: its left edge
    /// on the button's, 2 px below the toolbar).
    pub(super) fn show_main_menu(
        &mut self,
        _: &ShowMainMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = *cx.global::<Metrics>();
        let position = if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            // Under the bar, from the first column the bar's marks use.
            let cell = crate::skin::Cell::current(cx);
            let lead = if cfg!(target_os = "macos") && !window.is_fullscreen() {
                (crate::theme::metrics::TRAFFIC_LIGHTS_WIDTH / cell.w).ceil() as usize
            } else {
                1
            };
            point(cell.cols(lead), crate::toolbar::tui_height(window, cx))
        } else {
            point(
                px(m.toolbar_pad_x + m.toolbar_button + m.toolbar_gap),
                px(m.toolbar_height + m.popup_offset_y),
            )
        };
        let focus = window.focused(cx);
        let entries = self.main_menu(cx);
        self.open_menu(entries, position, focus, cx);
        self.menu_button = Some(crate::toolbar::Button::MainMenu);
    }
    /// `open-settings`: the Settings tool as a tab in the active split (one
    /// per workspace; an open one is activated).
    pub(super) fn open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The Settings tab dropped on a panel is shown there: there is one.
        let docked = self
            .docked
            .iter()
            .find_map(|(_, tab)| matches!(tab.view, TabView::Settings(_)).then(|| tab.id()));
        if let Some(id) = docked {
            if self.reveal_docked(id, cx) {
                return;
            }
        }
        for p in 0..self.panes.len() {
            if let Some(ix) = self.panes[p]
                .tabs
                .iter()
                .position(|t| matches!(t.view, TabView::Settings(_)))
            {
                self.activate_tab(p, ix, window, cx);
                return;
            }
        }
        let root_name = self.file_tree.read(cx).root_name();
        // M10: the workspace scope's toolchain rows come from this
        // workspace, asked at each frame; its links open its file.
        let rows: crate::settings_view::ToolchainRows = {
            let this = cx.weak_entity();
            std::rc::Rc::new(move |cx: &App| {
                this.upgrade()
                    .map(|w| w.read(cx).toolchain_rows(cx))
                    .unwrap_or_default()
            })
        };
        let root = self.root.clone();
        // The web pack's step 2: the "On reformat" rows, where a tool may run.
        let formatting: std::rc::Rc<dyn Fn(&App) -> bool> = {
            let this = cx.weak_entity();
            std::rc::Rc::new(move |cx: &App| {
                this.upgrade()
                    .is_some_and(|w| w.read(cx).formatting_present())
            })
        };
        // The registry lookups' rows, where their build tool is.
        let lookups: crate::settings_view::LookupsPresent = {
            let this = cx.weak_entity();
            std::rc::Rc::new(move |cx: &App| {
                this.upgrade()
                    .map(|w| w.read(cx).present.lookups_keys())
                    .unwrap_or_default()
            })
        };
        let view = cx.new(|cx| {
            SettingsView::new(root_name, root, Some(rows), cx)
                .with_formatting(formatting)
                .with_lookups(lookups)
        });
        cx.subscribe(
            &view,
            |this, _, event: &crate::settings_view::SettingsViewEvent, cx| {
                let crate::settings_view::SettingsViewEvent::EditWorkspaceFile(key) = event;
                this.edit_workspace_settings(*key, cx);
            },
        )
        .detach();
        let p = self.active_pane;
        let pane = &mut self.panes[p];
        pane.tabs.push(Tab {
            view: TabView::Settings(view),
            preview: false,
        });
        pane.active = Some(pane.tabs.len() - 1);
        pane.scroll.scroll_to_item(pane.tabs.len() - 1);
        self.focus_editor_now(window, cx);
        self.after_activate(cx);
    }
    /// `notifications/toggle`: Fleet's Notifications popup under the toolbar's
    /// bell (batch 7); what it shows reads once it has been open
    /// `NOTIFICATION_READ_MS` (M10 forms: the cards' fill, their dots and the
    /// bell's badge go then, not on opening).
    ///
    /// M10: as Fleet's (`fixes/f10-bell.png` to `f16.png`), the open popup
    /// holds the focus: Escape closes it and the focus goes back where it
    /// was; a click anywhere else, the bell included, only closes it. WEEP
    /// also closes it when another popup takes the focus (Fleet ignores
    /// Goto's chord while it is open).
    pub(super) fn toggle_notifications(
        &mut self,
        _: &ToggleNotifications,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.notifications_open {
            self.close_notifications(window, cx);
            return;
        }
        self.notifications_open = true;
        {
            self.notifications_return = window.focused(cx);
            self.notifications_focus.focus(window, cx);
            // Its buttons are stops for Tab from the start (`focus_cycle.rs`),
            // and the toasts go: the cards show them, with their buttons.
            let home = self.notifications_focus.clone();
            let tui = crate::skin::Skin::current(cx) == crate::skin::Skin::Tui;
            self.notifications.update(cx, |n, cx| {
                n.home = Some(home);
                n.dismiss_toasts(cx);
                n.popup_stops(tui, cx);
            });
            self.notifications_opened += 1;
            let opened = self.notifications_opened;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(
                        crate::theme::metrics::NOTIFICATION_READ_MS,
                    ))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.notifications_open && this.notifications_opened == opened {
                        this.notifications.update(cx, |n, cx| n.mark_all_read(cx));
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Closes the Notifications popup, the focus going back to what had it
    /// when it opened (or the editor) unless it has already moved on.
    pub(super) fn close_notifications(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.notifications_open {
            return;
        }
        self.notifications_open = false;
        let back = self.notifications_return.take();
        if self.notifications_focus.is_focused(window) {
            match back {
                Some(handle) => handle.focus(window, cx),
                None => self.focus_editor_now(window, cx),
            }
        }
        cx.notify();
    }

    /// The focus left the open popup for something else (another popup, a
    /// click that focused a view): it closes.
    pub(super) fn notifications_blurred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notifications_open && !self.notifications_focus.contains_focused(window, cx) {
            self.notifications_return = None;
            self.close_notifications(window, cx);
        }
    }

    /// The Notifications popup: a 32 px header (title, two icon buttons), a
    /// separator, then the rows or the empty state.
    fn render_notifications_popup(
        &self,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            return self.render_notifications_popup_tui(theme, m);
        }
        let empty = self.notifications.read(cx).is_empty();
        // A header button as a stop with Fleet's ring while it has the focus.
        let header_stop = |el: gpui::Stateful<gpui::Div>,
                           ix: usize,
                           press: crate::notifications::LinkFn|
         -> AnyElement {
            match self.notifications.read(cx).header_stop(ix, window) {
                Some((handle, focused)) => crate::focus_cycle::ring(
                    crate::focus_cycle::stop(el, &handle, move |w, cx| press(w, cx)),
                    focused,
                    m.button_radius,
                    theme,
                    m,
                )
                .into_any_element(),
                None => el.into_any_element(),
            }
        };
        let icon_button =
            |id: &'static str, path: &'static str, action: fn() -> Box<dyn Action>, ix: usize| {
                let el = div()
                    .id(id)
                    .size(px(m.goto_icon_button))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(m.button_radius))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.ghost_hovered))
                    .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
                    .child(icon(path, m.icon_size, theme.icon_primary));
                header_stop(
                    el,
                    ix,
                    Rc::new(move |window, cx| window.dispatch_action(action(), cx)),
                )
            };
        let header = div()
            .h(px(m.notifications_header - 1.))
            .flex_shrink_0()
            .pl(px(m.notifications_pad_x))
            .pr(px(m.notifications_icon_gap))
            .flex()
            .items_center()
            .gap(px(m.notifications_icon_gap))
            // Regular weight, as Fleet's (M10 pass).
            .child(div().flex_1().child("Notifications"))
            // M10 forms: the crossed bell mutes and unmutes.
            .child({
                let notifications = self.notifications.clone();
                let root = self.root.clone();
                let muted = self.notifications.read(cx).muted();
                let toggle: crate::notifications::LinkFn = Rc::new(move |_, cx| {
                    notifications.update(cx, |n, cx| n.toggle_muted(cx));
                    // M10: kept across a restart.
                    let muted = notifications.read(cx).muted();
                    crate::layout::Layout::save_notifications_muted(&root, muted);
                });
                let click = toggle.clone();
                let el = div()
                    .id("notifications-mute")
                    .size(px(m.goto_icon_button))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(m.button_radius))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.ghost_hovered))
                    .tooltip(crate::tooltip::Tooltip::text(if muted {
                        "Unmute All Notifications"
                    } else {
                        "Mute All Notifications"
                    }))
                    .on_click(move |_, window, cx| click(window, cx))
                    .child(icon(
                        "weep/notifications-off",
                        m.icon_size,
                        theme.icon_primary,
                    ));
                header_stop(el, crate::notifications::MUTE, toggle)
            })
            .child(icon_button(
                "notifications-settings",
                "weep/sliders-outline",
                || Box::new(OpenSettings),
                crate::notifications::SETTINGS,
            ))
            .child(icon_button(
                "notifications-clear",
                "expui/general/delete",
                || Box::new(ClearNotifications),
                crate::notifications::CLEAR,
            ));
        let body: AnyElement = if empty {
            div()
                .h(px(m.notifications_empty_height))
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.text_secondary)
                .child("You don't have any unread notifications")
                .into_any_element()
        } else {
            div()
                .max_h(px(m.goto_max_height / 2.))
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.notifications.clone())
                .into_any_element()
        };
        notifications_backdrop(
            &self.notifications_focus,
            &self.notifications,
            false,
            div()
                .id("notifications-popup")
                .occlude()
                .absolute()
                .right(px(m.notifications_right))
                .top(px(m.toolbar_height + m.notifications_top_gap))
                .w(px(m.notifications_width))
                .flex()
                .flex_col()
                .rounded(px(m.popup_radius))
                .border_1()
                .border_color(theme.popup_border)
                .bg(theme.popup_bg)
                .font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .text_color(theme.popup_text)
                .shadow(vec![BoxShadow {
                    color: theme.shadow_medium,
                    offset: point(px(0.), px(m.popup_shadow_offset_y)),
                    blur_radius: px(m.popup_shadow_blur),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .child(header)
                .child(div().h(px(1.)).flex_shrink_0().bg(theme.popup_separator))
                .child(body),
        )
    }
    /// The Notifications popup in the tui skin: a box under the toolbar's
    /// mark, its right frame a cell in from the window's right edge.
    fn render_notifications_popup_tui(&self, theme: &Theme, m: &Metrics) -> AnyElement {
        let notifications = self.notifications.clone();
        let focus = self.notifications_focus.clone();
        let theme = theme.clone();
        let m = *m;
        crate::skin::with_window(move |window, cx| {
            let cell = crate::skin::Cell::current(cx);
            let viewport = window.viewport_size();
            let win_cols = crate::skin::Cell::fit(viewport.width, cell.w);
            let win_rows = crate::skin::Cell::fit(viewport.height, cell.h);
            let top = crate::toolbar::tui_height(window, cx);
            let top_rows = crate::skin::Cell::fit(top, cell.h) + 1;
            let cols = ((m.notifications_width / cell.w).round() as usize)
                .max(30)
                .min(win_cols.saturating_sub(2));
            let max_rows = win_rows.saturating_sub(top_rows + 2).max(5);
            let popup = notifications.read(cx).render_popup_tui(
                cell,
                cols,
                max_rows,
                &notifications,
                &theme,
                &m,
                window,
            );
            notifications_backdrop(
                &focus,
                &notifications,
                true,
                popup
                    .id("notifications-popup")
                    .occlude()
                    .absolute()
                    .left(cell.cols(win_cols.saturating_sub(cols + 2)))
                    .top(cell.rows(top_rows))
                    .text_color(theme.popup_text),
            )
        })
        .into_any_element()
    }

    pub(super) fn clear_notifications(
        &mut self,
        _: &ClearNotifications,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notifications.update(cx, |n, cx| n.clear(cx));
    }

    // ---- the Search tool's events ------------------------------------------------------

    fn on_search_tool_event(
        &mut self,
        _: &Entity<SearchTool>,
        event: &SearchToolEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SearchToolEvent::OpenMatch {
                path,
                row,
                range,
                split: _,
                preview: true,
            } => {
                // In the preview tab; the results keep the focus.
                self.open_path(path.clone(), true, cx);
                if let Some(editor) = self.active_editor().cloned() {
                    editor.update(cx, |e, cx| {
                        let text = e.document.read(cx).buffer.text();
                        e.select_range(match_chars(&text, *row, range), cx);
                    });
                }
            }
            SearchToolEvent::OpenMatch {
                path,
                row,
                range,
                split,
                preview: false,
            } => {
                self.open_goto_target(
                    GotoTarget::TextMatch {
                        path: path.clone(),
                        row: *row,
                        range: range.clone(),
                    },
                    *split,
                    window,
                    cx,
                );
            }
            SearchToolEvent::ReplaceAll {
                query,
                replacement,
                files,
            } => self.apply_replace_all(query, replacement, files, cx),
        }
    }

    /// `replace-in-path`: open documents are edited (one undo step each),
    /// the rest rewritten on disk.
    fn apply_replace_all(
        &mut self,
        query: &GrepQuery,
        replacement: &str,
        files: &[PathBuf],
        cx: &mut Context<Self>,
    ) {
        let mut files_changed = 0;
        let mut count = 0;
        for path in files {
            let view = self
                .panes
                .iter()
                .flat_map(|p| p.tabs.iter().filter_map(|t| t.editor().cloned()))
                .find(|e| e.read(cx).path(cx).as_deref() == Some(path.as_path()));
            if let Some(editor) = view {
                let text = editor.read(cx).document.read(cx).buffer.text();
                let edits = query.replacements(&text, replacement);
                if edits.is_empty() {
                    continue;
                }
                count += edits.len();
                files_changed += 1;
                editor.update(cx, |e, cx| e.replace_ranges(edits, cx));
            } else {
                let Ok(text) = std::fs::read_to_string(path) else {
                    continue;
                };
                let Some(new_text) = query.replace_in_text(&text, replacement) else {
                    continue;
                };
                count += query
                    .search_text(&text)
                    .iter()
                    .map(|l| l.ranges.len())
                    .sum::<usize>();
                files_changed += 1;
                if let Err(e) = std::fs::write(path, new_text) {
                    self.notify_error("Cannot write", format!("{}: {e}", path.display()), cx);
                }
            }
        }
        self.files_changed(cx);
        self.notify(
            Level::Info,
            "Replace in Files",
            Some(format!(
                "Replaced {count} occurrence{} in {files_changed} file{}",
                if count == 1 { "" } else { "s" },
                if files_changed == 1 { "" } else { "s" }
            )),
            cx,
        );
    }

    // ---- rendering -----------------------------------------------------------------------

    /// The popups over the window: the Goto panel, a menu, a dialog, the toasts.
    pub(super) fn render_workbench_overlays(
        &self,
        theme: &Theme,
        m: &Metrics,
        self_entity: Entity<Workspace>,
        window: &Window,
        cx: &App,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some(goto) = &self.goto {
            out.push(goto.clone().into_any_element());
        }
        if let Some(popup) = &self.run_popup {
            out.push(popup.clone().into_any_element());
        }
        out.extend(self.smart_overlays(theme, m, self_entity.clone(), window));
        out.extend(self.toolchain_overlays()); // M10: the toolchain list
        out.extend(self.console_overlays()); // a SQL file's connection list
        if let Some(menu) = &self.menu {
            out.push(menu.clone().into_any_element());
        }
        if let Some(dialog) = &self.dialog {
            out.push(dialog.clone().into_any_element());
        }
        let notifications = self.notifications.clone();
        if let Some(toasts) =
            self.notifications
                .read(cx)
                .render_toasts(theme, m, &notifications, cx)
        {
            out.push(toasts.into_any_element());
        }
        if self.notifications_open {
            out.push(self.render_notifications_popup(theme, m, window, cx));
        }
        out.extend(self.render_shortcut_overlay(theme, m));
        out.extend(debug_tooltips());
        out
    }

    /// `Notifications` is the tool's own view; the panel shows it directly.
    pub(super) fn notifications_view(&self) -> Entity<Notifications> {
        self.notifications.clone()
    }
}

/// M10: the open Notifications popup over a window-wide backdrop that takes
/// any click outside it and only closes the popup (Fleet's: a click on the
/// bell or on the toolbar's search icon closed it and did nothing else,
/// `fixes/f12-bell-twice.png`, `f16.png`); the popup holds `focus`, where
/// Escape closes it. Tab and Shift+Tab walk its buttons and its cards'
/// links and crosses (`focus_cycle.rs`), Enter and Space press them.
fn notifications_backdrop(
    focus: &FocusHandle,
    notifications: &Entity<Notifications>,
    tui: bool,
    popup: impl IntoElement,
) -> AnyElement {
    let (next, prev) = (notifications.clone(), notifications.clone());
    let step =
        move |n: &Entity<Notifications>, forward: bool, window: &mut Window, cx: &mut App| {
            let stops = n.update(cx, |n, cx| n.popup_stops(tui, cx));
            crate::focus_cycle::step(&stops, forward, window, cx);
        };
    deferred(
        div()
            .id("notifications-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .track_focus(focus)
            .key_context("Popup")
            .on_action(move |_: &crate::actions::PopupTab, window, cx| {
                step(&next, true, window, cx)
            })
            .on_action(move |_: &crate::actions::PopupBackTab, window, cx| {
                step(&prev, false, window, cx)
            })
            .on_action(|_: &crate::actions::PopupCancel, window, cx| {
                window.dispatch_action(Box::new(ToggleNotifications), cx)
            })
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                window.dispatch_action(Box::new(ToggleNotifications), cx)
            })
            .on_mouse_down(MouseButton::Right, |_, window, cx| {
                cx.stop_propagation();
                window.dispatch_action(Box::new(ToggleNotifications), cx)
            })
            .child(popup),
    )
    .into_any_element()
}

/// Debug builds: `WEEP_DEBUG_TOOLTIPS=1` pins a one-line and a two-line
/// tooltip over the window, for screenshots of a state only a hover reaches.
#[cfg(debug_assertions)]
fn debug_tooltips() -> Option<AnyElement> {
    std::env::var_os("WEEP_DEBUG_TOOLTIPS")?;
    Some(
        crate::skin::with_window(|window, cx| {
            let one = crate::tooltip::Tooltip::with_shortcut("Open Problems", "⌘E")(window, cx);
            let two = crate::tooltip::Tooltip::with_detail("Toggle Left Panel", "⌘B")(window, cx);
            deferred(
                div()
                    .absolute()
                    .left(px(300.))
                    .top(px(300.))
                    .flex()
                    .gap(px(80.))
                    .child(one)
                    .child(two),
            )
            .with_priority(200)
            .into_any_element()
        })
        .into_any_element(),
    )
}

#[cfg(not(debug_assertions))]
fn debug_tooltips() -> Option<AnyElement> {
    None
}

/// What git said, without the command line `weep-git` puts before it and
/// without git's "error:" or "fatal:" (a notification reads as a sentence).
fn git_sentence(error: &str) -> String {
    let text = error
        .rsplit("fatal: ")
        .next()
        .unwrap_or(error)
        .rsplit("error: ")
        .next()
        .unwrap_or(error)
        .trim();
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => error.to_string(),
    }
}
