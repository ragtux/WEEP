//! The workspace menu: a click on the workspace's name in the toolbar
//! (`docs/fleet-probe.md`, "Workspace menu"; Fleet 1.48, `f-wsmenu-*`). Its
//! frame hangs from the name button's left edge at the toolbar's bottom, and
//! its rows are Fleet's:
//!
//! - "Open..." (`open`, Ctrl+O) with the folder icon: WEEP's path prompt;
//! - "Clone from Git..." with the branch icon, grey: Fleet's opens a startup
//!   page form (Source URL, Location, Clone) WEEP has not built, as the main
//!   menu's Git "Clone..." is grey;
//! - (Fleet's "Connect To ›", whose one row is "SSH...", is left out: remote
//!   workspaces are the roadmap's "Later or never", as the startup page
//!   leaves out Connections);
//! - "Rename Workspace..." (`rename-workspace`): Fleet turns the toolbar's
//!   name into a field with the name selected; Enter keeps the name with the
//!   recent workspace (WEEP: `layout.json`'s `workspaceName`), and the
//!   toolbar and this menu show it. An empty name goes back to the folder's;
//! - "Recent workspaces" with the `show-recent-workspaces` chord as a title
//!   row, then the other recent workspaces (Fleet lists no current one):
//!   the name, then the path with `~` for the home in `text.secondary`, cut
//!   with "..." at the frame's width. A row opens its workspace in a window
//!   of its own, as Recent Workspaces in Goto does. With none, the title row
//!   reads "No recent workspaces" and has no chord.

use super::*;
use crate::input::{InputEvent, TextInput};
use crate::menu::{MenuEntry, MenuIcon, MenuItem, RowExtra};
use gpui::Subscription;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// What the workspace keeps for its name and its menu.
pub(super) struct NameState {
    /// The name "Rename Workspace..." gave, None for the folder's.
    pub name: Option<String>,
    /// Where the name's button was laid out last frame.
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The menu this button opened, while it is the workspace's menu.
    pub menu: Option<Entity<ContextMenu>>,
    /// "Rename Workspace..."'s field and what listens to it.
    pub rename: Option<(Entity<TextInput>, Vec<Subscription>)>,
}

impl NameState {
    pub fn load(root: &Path) -> NameState {
        NameState {
            name: Layout::load_workspace_name(root),
            bounds: Rc::new(Cell::new(Bounds::default())),
            menu: None,
            rename: None,
        }
    }
}

/// A recent workspace's row: its name, its path as the menu prints it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct RecentRow {
    pub name: String,
    pub path: String,
    pub root: PathBuf,
}

/// The recent rows: every root but the current one, most recent first,
/// each under the name it was given or its folder's.
pub(super) fn recent_rows(
    recent: &[PathBuf],
    current: &Path,
    names: &HashMap<PathBuf, String>,
    home: Option<&Path>,
) -> Vec<RecentRow> {
    recent
        .iter()
        .filter(|root| root.as_path() != current)
        .map(|root| RecentRow {
            name: names.get(root).cloned().unwrap_or_else(|| {
                root.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| root.display().to_string())
            }),
            path: tilde_path(root, home),
            root: root.clone(),
        })
        .collect()
}

/// `path` with the home folder written `~`, as Fleet's rows print it.
pub(super) fn tilde_path(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home.filter(|h| !h.as_os_str().is_empty()) {
        if path == home {
            return "~".into();
        }
        if let Ok(rest) = path.strip_prefix(home) {
            return format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display());
        }
    }
    path.display().to_string()
}

/// The title row over the recent ones (never selected; its chord shown).
fn title_row(label: &str, shortcut: Option<String>) -> MenuEntry {
    MenuEntry::Item(MenuItem {
        label: label.to_string().into(),
        shortcut: shortcut.map(Into::into),
        action: Box::new(PopupCancel),
        enabled: false,
        on_select: None,
        icon: None,
        extra: RowExtra {
            title: true,
            ..RowExtra::default()
        },
    })
}

impl Workspace {
    /// The name the toolbar shows: the given one, else the folder's.
    pub(super) fn shown_workspace_name(&self, cx: &App) -> String {
        self.name_menu
            .name
            .clone()
            .unwrap_or_else(|| self.file_tree.read(cx).root_name())
    }

    /// Whether the open menu is the workspace menu.
    pub(super) fn workspace_menu_open(&self) -> bool {
        self.menu.is_some() && self.menu == self.name_menu.menu
    }

    /// The click on the name: the menu under it.
    pub(super) fn show_workspace_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.name_menu.rename.is_some() {
            return;
        }
        let m = *cx.global::<Metrics>();
        let theme = cx.global::<Theme>().clone();
        let mut entries: Vec<MenuEntry> = Vec::new();
        if let Some(mut open) = MenuEntry::action("open", cx) {
            if let MenuEntry::Item(item) = &mut open {
                item.icon = Some(MenuIcon {
                    path: "weep/folder".into(),
                    color: theme.icon_primary,
                    glyph: "□",
                });
            }
            entries.push(open);
        }
        let mut clone = MenuEntry::disabled("Clone from Git...");
        if let MenuEntry::Item(item) = &mut clone {
            item.icon = Some(MenuIcon {
                path: "weep/git-branch".into(),
                color: theme.text_disabled,
                // Powerline's branch sign, which the bundled font has.
                glyph: "",
            });
        }
        entries.push(clone);
        entries.push(MenuEntry::Separator);
        entries.extend(MenuEntry::labelled(
            "Rename Workspace...",
            "rename-workspace",
            cx,
        ));
        entries.push(MenuEntry::Separator);
        let home = crate::open_path::home();
        let rows = recent_rows(
            &Layout::recent_workspaces(),
            &self.root,
            &Layout::workspace_names(),
            home.as_deref(),
        );
        if rows.is_empty() {
            entries.push(title_row("No recent workspaces", None));
        } else {
            entries.push(title_row(
                "Recent workspaces",
                crate::keymap::hint_for(cx, "show-recent-workspaces").map(|h| h.to_string()),
            ));
        }
        for row in rows {
            let root = row.root.clone();
            let mut entry = MenuEntry::custom(row.name, move |_, cx| {
                let root = root.clone();
                // The size `show-recent-workspaces` opens one at.
                cx.defer(move |cx| {
                    crate::open_workspace_window(root, Vec::new(), false, (1280., 800.), cx)
                });
            });
            if let Some(extra) = entry.extra_mut() {
                extra.detail = Some(row.path.into());
            }
            entries.push(entry);
        }
        let bounds = self.name_menu.bounds.get();
        let position = point(bounds.origin.x, px(m.toolbar_height));
        let return_focus = window.focused(cx);
        let menu = cx.new(|cx| {
            ContextMenu::new(entries, position, return_focus, cx)
                .with_max_width(crate::theme::metrics::WORKSPACE_MENU_MAX_WIDTH)
        });
        self.name_menu.menu = Some(menu.clone());
        self.show_menu(menu, cx);
        self.menu_button = Some(crate::toolbar::Button::WorkspaceName);
    }

    /// `rename-workspace`: the name becomes a field with its text selected.
    pub(super) fn rename_workspace(
        &mut self,
        _: &RenameWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.name_menu.rename.is_some() {
            return;
        }
        let name = self.shown_workspace_name(cx);
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_text(&name, cx);
            input.select_all(cx);
            input
        });
        let events =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Submit { .. } => this.finish_rename(true, window, cx),
                    InputEvent::Cancel => this.finish_rename(false, window, cx),
                    _ => {}
                },
            );
        // A click elsewhere leaves the name as it was (Fleet's not seen).
        let handle = input.read(cx).focus_handle(cx);
        let blur = cx.on_blur(&handle, window, |this, window, cx| {
            this.finish_rename(false, window, cx)
        });
        self.name_menu.rename = Some((input, vec![events, blur]));
        cx.defer_in(window, move |_, window, cx| handle.focus(window, cx));
        cx.notify();
    }

    fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _subscriptions)) = self.name_menu.rename.take() else {
            return;
        };
        if keep {
            let text = input.read(cx).text().trim().to_string();
            let folder = self.file_tree.read(cx).root_name();
            // The folder's own name, or none, is no name of its own.
            let name = Some(text).filter(|t| !t.is_empty() && *t != folder);
            Layout::save_workspace_name(&self.root, name.as_deref());
            self.name_menu.name = name;
        }
        self.focus_editor_now(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_under_the_home_start_with_a_tilde() {
        let home = PathBuf::from("/home/u");
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            tilde_path(&home.join("Downloads").join("paper-01"), Some(&home)),
            format!("~{sep}Downloads{sep}paper-01")
        );
        assert_eq!(tilde_path(&home, Some(&home)), "~");
        // A sibling whose name starts like the home is not under it.
        let other = PathBuf::from("/home/user2/x");
        assert_eq!(tilde_path(&other, Some(&home)), other.display().to_string());
        assert_eq!(tilde_path(&other, None), other.display().to_string());
    }

    #[test]
    fn the_recent_rows_leave_out_the_current_workspace() {
        let home = PathBuf::from("/home/u");
        let a = home.join("a");
        let b = home.join("repos").join("b");
        let c = PathBuf::from("/tmp/c");
        let mut names = HashMap::new();
        names.insert(c.clone(), "scratch".to_string());
        let rows = recent_rows(&[a.clone(), b.clone(), c.clone()], &a, &names, Some(&home));
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            rows,
            vec![
                RecentRow {
                    name: "b".into(),
                    path: format!("~{sep}repos{sep}b"),
                    root: b,
                },
                RecentRow {
                    name: "scratch".into(),
                    path: c.display().to_string(),
                    root: c,
                },
            ]
        );
        assert!(recent_rows(&[a.clone()], &a, &HashMap::new(), None).is_empty());
    }
}
