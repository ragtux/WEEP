//! The Terminal tool's place in the workspace (M5): one tab per shell in the
//! bottom panel, opened by `terminal/new-tool`, `terminal/toggle`,
//! `terminal/jump-to-tool`, the `+` chooser and `launchTerminalOnOpen`;
//! closed by `close-tab`, the tab's menu or the shell's exit. The profiles
//! are `terminal.profiles` plus the shells the machine has
//! (`weep_terminal::Profile::discover`), `terminal.profile.default` picking one.
//! M8: a debug adapter's `runInTerminal` opens a tab of its own running the
//! adapter's command line ([`Workspace::run_in_terminal`]).

use super::*;
use crate::menu::MenuEntry;
use crate::terminal::{TerminalEvent, TerminalView};
use weep_terminal::Profile;

impl Workspace {
    /// The profiles on offer: `terminal.profiles`, then the shells found on
    /// this machine that the setting did not already name.
    pub(super) fn terminal_profiles(cx: &App) -> Vec<Profile> {
        let settings = Self::settings(cx);
        let mut profiles = Profile::from_setting(settings.terminal_profiles());
        for found in Profile::discover() {
            if !profiles.iter().any(|p| p.name == found.name) {
                profiles.push(found);
            }
        }
        profiles
    }

    /// `terminal.profile.default` among the profiles, else the first.
    pub(super) fn default_terminal_profile(cx: &App) -> Option<Profile> {
        let profiles = Self::terminal_profiles(cx);
        Profile::default_of(Self::settings(cx).terminal_profile_default(), &profiles).cloned()
    }

    pub(super) fn terminal_view(&self, id: usize) -> Option<&Entity<TerminalView>> {
        self.terminals
            .iter()
            .find(|(tid, _)| *tid == id)
            .map(|(_, view)| view)
    }

    /// A panel tab's label: the tool's name, or the terminal's title.
    pub(super) fn tool_tab_label(&self, tab: ToolTab, cx: &App) -> SharedString {
        match tab.tool {
            Tool::Terminal => self
                .terminal_view(tab.instance)
                .map(|v| v.read(cx).title())
                .unwrap_or_else(|| Tool::Terminal.label().into()),
            Tool::Run => self
                .run_view(tab.instance)
                .map(|v| v.read(cx).name().to_string().into())
                .unwrap_or_else(|| Tool::Run.label().into()),
            // M10: Fleet's Search tab takes the query for its title.
            Tool::Search => self
                .search_tool
                .read(cx)
                .tab_title(cx)
                .unwrap_or_else(|| Tool::Search.label().into()),
            // An editor tab dropped on a panel: the file's name.
            Tool::Docked => self
                .docked_tab(tab.instance)
                .map(|t| t.title(cx).into())
                .unwrap_or_else(|| Tool::Docked.label().into()),
            // The web pack: the build tool's tool by the build tools here.
            other => tool_title(&self.tool_titles(), other).0,
        }
    }

    /// The focus a tool's tab gives: the tree's, the terminal's, the
    /// tool's own; none for a tool without a view.
    pub(super) fn tool_focus(&self, tab: ToolTab, cx: &App) -> Option<FocusHandle> {
        Some(match tab.tool {
            Tool::Files => self.file_tree.read(cx).focus_handle(cx),
            // M10: the Search tool's field, as Fleet's on opening.
            Tool::Search => self.search_tool.read(cx).query.read(cx).focus_handle(cx),
            Tool::Terminal => self.terminal_view(tab.instance)?.read(cx).focus_handle(cx),
            Tool::Run => self.run_view(tab.instance)?.read(cx).focus_handle(cx),
            // M8: the debugger tools take the keys themselves.
            Tool::Debug => self.debug_views.debug.read(cx).focus_handle(cx),
            Tool::Breakpoints => self.debug_views.breakpoints.read(cx).focus_handle(cx),
            Tool::DebuggerConsole => self.debug_views.console.read(cx).focus_handle(cx),
            // The Git tool's commit field (Fleet focuses it on opening), the
            // History tool's search field: never the island with no keys.
            Tool::Git => self.git_tool.read(cx).focus_handle(cx),
            Tool::History => self.history_tool.read(cx).focus_handle(cx),
            // M10: the Snapshots and Gallery tools.
            Tool::Snapshots => self.history.snapshots.read(cx).focus_handle(cx),
            Tool::Gallery => self.history.gallery.read(cx).focus_handle(cx),
            // M12: the Problems tool's list.
            Tool::Problems => self.problems.tool.read(cx).focus_handle(cx),
            Tool::Todo => self.todo.tool.read(cx).focus_handle(cx), // M12
            // M12: the Bookmarks tool.
            Tool::Bookmarks => self.bookmarks.read(cx).focus_handle(cx),
            // The databases pack: the Database tool's tree.
            Tool::Database => self.databases.tool.read(cx).focus_handle(cx),
            // M12: the Symbols in File tool's tree.
            Tool::Structure => self.structure.read(cx).focus_handle(cx),
            Tool::QueryOutput => self.console.output.read(cx).focus_handle(cx),
            // An editor tab dropped on a panel: what it shows.
            Tool::Docked => self.docked_tab(tab.instance)?.focus_handle(cx),
            // M9's tools take the keys themselves too; the rest have no view.
            other => self.rust_tools.focus_handle(other, cx)?,
        })
    }

    /// Gives a panel tab the focus: the tree, the terminal, or the island.
    pub(super) fn focus_tool_tab(
        &mut self,
        side: Side,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.panel(side).tools.get(ix).copied() else {
            return;
        };
        match self.tool_focus(tab, cx) {
            Some(handle) => handle.focus(window, cx),
            None => self.panel(side).focus_handle.focus(window, cx),
        }
    }

    /// A tool's tab is gone (closed in its panel, or among the editor's
    /// tabs): a terminal's shell and a run go with it.
    pub(super) fn tool_tab_gone(&mut self, tab: ToolTab, cx: &mut Context<Self>) {
        if tab.tool == Tool::Terminal {
            self.terminals.retain(|(id, _)| *id != tab.instance);
        }
        if tab.tool == Tool::Run {
            self.drop_run(tab.instance, cx);
        }
        // M8: the last Debug tab takes the ended debug sessions with it.
        if tab.tool == Tool::Debug {
            self.debug_tab_closed(cx);
        }
    }

    /// Opens a shell with `profile` (the default when none) as a new tab in
    /// the bottom panel, and gives it the focus when asked.
    pub(super) fn new_terminal(
        &mut self,
        profile: Option<Profile>,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = profile.or_else(|| Self::default_terminal_profile(cx)) else {
            self.notify_error(
                "No shell found",
                "Add one to terminal.profiles in settings.json".to_string(),
                cx,
            );
            return;
        };
        let root = self.root.clone();
        let view = cx.new(|cx| TerminalView::new(profile, root, cx));
        cx.subscribe_in(&view, window, Self::on_terminal_event)
            .detach();
        let id = self.next_terminal;
        self.next_terminal += 1;
        self.terminals.push((id, view.clone()));
        let panel = self.panel_mut(Side::Bottom);
        panel.tools.push(ToolTab {
            tool: Tool::Terminal,
            instance: id,
        });
        panel.active = panel.tools.len() - 1;
        panel.open = true;
        self.chooser = None;
        if focus {
            let handle = view.read(cx).focus_handle(cx);
            handle.focus(window, cx);
        }
        self.save_layout();
        cx.notify();
    }

    /// M8: a debug adapter's `runInTerminal` (lldb-dap's launcher, which
    /// starts the debuggee once the adapter attached): its command line in a
    /// new Terminal tab of the bottom panel, shown without the focus, with
    /// the adapter's environment over WEEP's (a variable it unsets is left
    /// as it is: the PTY's options only add). The tab stays when the program
    /// ends, its output kept (estimate: Fleet runs no debuggee in a
    /// terminal, its run.json has no key for it). Returns the pid.
    pub(super) fn run_in_terminal(
        &mut self,
        request: &weep_dap::RunInTerminalRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<u32, String> {
        let Some((program, args)) = request.args.split_first() else {
            return Err("no command to run".into());
        };
        let name = request
            .title
            .clone()
            .unwrap_or_else(|| weep_terminal::profile::program_name(program));
        let profile = Profile::new(name, program.clone(), args.to_vec());
        let cwd = if request.cwd.as_os_str().is_empty() {
            self.root.clone()
        } else {
            request.cwd.clone()
        };
        let env: Vec<(String, String)> = request
            .env
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.clone()?)))
            .collect();
        let view = cx.new(|cx| TerminalView::with_env(profile, cwd, &env, cx));
        let pid = match view.read(cx).pid() {
            Some(pid) => pid,
            None => {
                return Err(view
                    .read(cx)
                    .spawn_error()
                    .unwrap_or("the terminal gave no process id")
                    .to_string())
            }
        };
        cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
            // The debuggee's output stays to be read.
            TerminalEvent::Exited => {}
            _ => this.on_terminal_event(view, event, window, cx),
        })
        .detach();
        let id = self.next_terminal;
        self.next_terminal += 1;
        self.terminals.push((id, view));
        let panel = self.panel_mut(Side::Bottom);
        panel.tools.push(ToolTab {
            tool: Tool::Terminal,
            instance: id,
        });
        panel.active = panel.tools.len() - 1;
        panel.open = true;
        self.save_layout();
        cx.notify();
        Ok(pid)
    }

    fn on_terminal_event(
        &mut self,
        view: &Entity<TerminalView>,
        event: &TerminalEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalEvent::Exited => {
                if let Some(id) = self
                    .terminals
                    .iter()
                    .find(|(_, v)| v == view)
                    .map(|(id, _)| *id)
                {
                    self.close_terminal(id, window, cx);
                }
            }
            TerminalEvent::FocusEditor => self.focus_editor_now(window, cx),
            TerminalEvent::ContextMenu(position) => {
                self.terminal_context_menu(view.clone(), *position, cx)
            }
            TerminalEvent::OpenLink(target) => self.open_link(target.clone(), cx),
        }
    }

    /// A link clicked in the terminal or the run tool: a URL goes to the
    /// desktop's handler, a file opens in a preview tab with the caret at the
    /// printed line and column (1-based), centred as Goto centres it; Fleet
    /// opened `lib/mod.rs:1:4` so (terminal-port lane).
    pub(super) fn open_link(
        &mut self,
        target: weep_terminal::links::Target,
        cx: &mut Context<Self>,
    ) {
        use weep_terminal::links::Target;
        match target {
            Target::Url(url) => cx.open_url(&url),
            Target::File { path, position } => {
                self.open_path(path.clone(), true, cx);
                // A big file asks first: no editor of it yet, no caret to move.
                let editor = self
                    .active_editor()
                    .filter(|e| e.read(cx).path(cx).as_deref() == Some(path.as_path()))
                    .cloned();
                if let (Some(editor), Some((line, column))) = (editor, position) {
                    editor.update(cx, |e, cx| {
                        e.goto(line.saturating_sub(1), column.saturating_sub(1), cx)
                    });
                }
                self.focus_active_editor(cx);
            }
        }
    }

    /// The terminal's right-click menu, as batch 9 caught it: New Terminal,
    /// New Terminal With Profile..., Find, Copy (greyed without a
    /// selection), Paste, Select All, Clear, then Page Up, Page Down, Line
    /// Up and Line Down with their chords. Fleet's two AI rows are left
    /// out. Find is Fleet's `find`, which a focused terminal answers with
    /// its search bar; the separators are estimates.
    fn terminal_context_menu(
        &mut self,
        view: Entity<TerminalView>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let has_selection = view.read(cx).has_selection();
        let mut entries: Vec<MenuEntry> = Vec::new();
        entries.extend(MenuEntry::action("terminal/new-tool", cx));
        entries.extend(MenuEntry::action("terminal/new-with-profile", cx));
        entries.push(MenuEntry::Separator);
        entries.extend(MenuEntry::action("find", cx));
        if let Some(mut copy) = MenuEntry::action("terminal/copy", cx) {
            if let MenuEntry::Item(item) = &mut copy {
                item.enabled = has_selection;
            }
            entries.push(copy);
        }
        entries.extend(MenuEntry::action("terminal/paste", cx));
        entries.extend(MenuEntry::action("select-all-terminal", cx));
        entries.extend(MenuEntry::action("terminal/clear", cx));
        entries.push(MenuEntry::Separator);
        let text = crate::keymap::chord_text;
        let scroll = |label: &str, chord: &str, key: &'static str, lines: bool| {
            let view = view.clone();
            let mut entry = MenuEntry::custom(label.to_string(), move |_, cx| {
                view.update(cx, |v, cx| v.scroll_by_key(key, lines, cx));
            });
            if let MenuEntry::Item(item) = &mut entry {
                item.shortcut = Some(chord.to_string().into());
            }
            entry
        };
        entries.push(scroll(
            "Page Up",
            &text("Shift+Page Up", "shift-pageup"),
            "pageup",
            false,
        ));
        entries.push(scroll(
            "Page Down",
            &text("Shift+Page Down", "shift-pagedown"),
            "pagedown",
            false,
        ));
        entries.push(scroll("Line Up", &text("Alt+Up", "alt-up"), "up", true));
        entries.push(scroll(
            "Line Down",
            &text("Alt+Down", "alt-down"),
            "down",
            true,
        ));
        let handle = view.read(cx).focus_handle(cx);
        self.open_menu(entries, position, Some(handle), cx);
    }

    /// Closes the tab of terminal `id` and drops its shell.
    pub(super) fn close_terminal(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = |t: &ToolTab| t.tool == Tool::Terminal && t.instance == id;
        // Among the editor's tabs: the tab closes there.
        if let Some((p, ix)) = self.hosted_tool(this) {
            self.remove_tab(p, ix, cx);
            self.focus_editor_now(window, cx);
            self.after_activate(cx);
            return;
        }
        for side in Side::ALL {
            if let Some(ix) = self.panel_mut(side).seek(this) {
                self.close_tool_tab(side, ix, window, cx);
                return;
            }
        }
        self.terminals.retain(|(tid, _)| *tid != id);
    }

    /// Removes a panel tab; a terminal's shell goes with it. The next tab
    /// takes its place, and the editor the focus if the tab had it.
    pub(super) fn close_tool_tab(
        &mut self,
        side: Side,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let had_focus = self.panel(side).focus_handle.contains_focused(window, cx);
        // An editor tab dropped here closes as an editor tab does, asking
        // first when that would lose unsaved edits.
        if let Some(ToolTab {
            tool: Tool::Docked,
            instance,
        }) = self.panel(side).tools.get(ix).copied()
        {
            if let Some(id) = self.docked_tab(instance).map(Tab::id) {
                self.close_tabs(vec![id], window, cx);
            }
            return;
        }
        let panel = self.panel_mut(side);
        if ix >= panel.tools.len() {
            return;
        }
        let tab = panel.tools.remove(ix);
        if panel.active >= panel.tools.len() {
            panel.active = panel.tools.len().saturating_sub(1);
        } else if panel.active > ix {
            panel.active -= 1;
        }
        self.tool_tab_gone(tab, cx);
        if had_focus {
            if self.panel(side).tools.is_empty() {
                self.focus_editor_now(window, cx);
            } else {
                let active = self.panel(side).active;
                self.focus_tool_tab(side, active, window, cx);
            }
        }
        self.save_layout();
        cx.notify();
    }

    /// The panel tab's right-click menu (estimate): Close.
    pub(super) fn panel_tab_menu(
        &mut self,
        side: Side,
        ix: usize,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity();
        let entries = vec![MenuEntry::custom("Close", move |window, cx| {
            entity.update(cx, |this, cx| this.close_tool_tab(side, ix, window, cx));
        })];
        self.open_menu(entries, position, None, cx);
    }

    /// `close-tab` while a terminal has the focus closes that terminal.
    pub(super) fn close_focused_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        for side in Side::ALL {
            let panel = self.panel(side);
            // The half holding the focus is the current one (`sync_islands`).
            if !panel.open || !panel.focus_handle.contains_focused(window, cx) {
                continue;
            }
            if let Some(tab) = panel.tools.get(panel.active).copied() {
                if matches!(tab.tool, Tool::Terminal | Tool::Run) {
                    let ix = panel.active;
                    self.close_tool_tab(side, ix, window, cx);
                    return true;
                }
            }
        }
        false
    }

    /// `terminal/new-tool`: a new shell with the default profile.
    pub(super) fn terminal_new_tool(
        &mut self,
        _: &TerminalNewTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_terminal(None, true, window, cx);
    }

    /// `terminal/jump-to-tool`: shows the last terminal (a new one when there
    /// is none) and moves the focus there.
    pub(super) fn terminal_jump_to_tool(
        &mut self,
        _: &TerminalJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A terminal in the bottom panel's other half counts too.
        let terminal = |t: &ToolTab| t.tool == Tool::Terminal;
        if !self.panel(Side::Bottom).tools.iter().any(terminal) {
            self.panel_mut(Side::Bottom).seek(terminal);
        }
        // None in the bottom panel, one dragged among the editor's tabs:
        // that one is shown (not a new shell).
        if !self.panel(Side::Bottom).tools.iter().any(terminal) {
            if let Some((p, ix)) = self.hosted_tool(terminal) {
                self.chooser = None;
                self.activate_tab(p, ix, window, cx);
                return;
            }
        }
        let panel = self.panel(Side::Bottom);
        let ix = panel
            .tools
            .get(panel.active)
            .filter(|t| t.tool == Tool::Terminal)
            .map(|_| panel.active)
            .or_else(|| panel.tools.iter().rposition(|t| t.tool == Tool::Terminal));
        match ix {
            Some(ix) => {
                let panel = self.panel_mut(Side::Bottom);
                panel.active = ix;
                panel.open = true;
                self.chooser = None;
                self.focus_tool_tab(Side::Bottom, ix, window, cx);
                self.save_layout();
                cx.notify();
            }
            None => self.new_terminal(None, true, window, cx),
        }
    }

    /// `terminal/toggle`: hides the bottom panel when a terminal in it has
    /// the focus, else shows one and focuses it.
    pub(super) fn terminal_toggle(
        &mut self,
        _: &TerminalToggle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.panel(Side::Bottom);
        let showing = panel.open
            && panel
                .tools
                .get(panel.active)
                .is_some_and(|t| t.tool == Tool::Terminal)
            && panel.focus_handle.contains_focused(window, cx);
        if showing {
            self.panel_mut(Side::Bottom).open = false;
            self.focus_editor_now(window, cx);
            self.save_layout();
            cx.notify();
        } else {
            self.terminal_jump_to_tool(&TerminalJumpToTool, window, cx);
        }
    }

    /// `terminal/new-with-profile`: a popup listing the profiles (estimate: a
    /// menu under the bottom panel's tab row, or under the toolbar).
    pub(super) fn terminal_new_with_profile(
        &mut self,
        _: &TerminalNewWithProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profiles = Self::terminal_profiles(cx);
        if profiles.is_empty() {
            self.notify_error(
                "No shell found",
                "Add one to terminal.profiles in settings.json".to_string(),
                cx,
            );
            return;
        }
        let default = Self::settings(cx)
            .terminal_profile_default()
            .map(str::to_string);
        let entity = cx.entity();
        let entries: Vec<MenuEntry> = profiles
            .into_iter()
            .map(|profile| {
                let label = if default
                    .as_deref()
                    .is_some_and(|d| d.eq_ignore_ascii_case(&profile.name))
                {
                    format!("{} (default)", profile.name)
                } else {
                    profile.name.clone()
                };
                let entity = entity.clone();
                MenuEntry::custom(label, move |window, cx| {
                    let profile = profile.clone();
                    entity.update(cx, |this, cx| {
                        this.new_terminal(Some(profile), true, window, cx)
                    });
                })
            })
            .collect();
        let m = *cx.global::<Metrics>();
        let panel = self.panel(Side::Bottom);
        let position = if panel.open {
            let anchor = panel.plus_anchor.get();
            point(anchor.origin.x, anchor.origin.y + anchor.size.height)
        } else {
            let viewport = window.viewport_size();
            point(viewport.width / 2., px(m.toolbar_height))
        };
        self.open_menu(entries, position, None, cx);
    }

    /// `terminal/select-default-profile`: the Settings tool at its Terminal group.
    pub(super) fn terminal_select_default_profile(
        &mut self,
        _: &TerminalSelectDefaultProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(&OpenSettings, window, cx);
        for pane in &self.panes {
            for tab in &pane.tabs {
                if let TabView::Settings(view) = &tab.view {
                    view.update(cx, |view, cx| view.show_group("Terminal", cx));
                }
            }
        }
    }

    /// `terminal/edit-profiles`: `settings.json`, where `terminal.profiles` lives.
    pub(super) fn terminal_edit_profiles(
        &mut self,
        _: &TerminalEditProfiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_settings_file(&EditSettingsFile, window, cx);
    }
}
