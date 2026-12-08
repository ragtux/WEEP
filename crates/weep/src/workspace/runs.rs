//! Run configurations in the workspace (M6): `.fleet/run.json` read through
//! `weep-run`, the Run & Debug popup (`run-and-debug`), `run/run-in-context`
//! (the configuration at the caret in run.json, or of the source file's run
//! icon on the caret's row, else the last run),
//! `run/rerun`, `stop-run-configurations` and `run/stop`, the gutter's run
//! icons, "Edit Run Configurations..." and `run/delete-configuration`; one
//! run tool tab per started configuration in the bottom panel. The popup's
//! Debug button and Alt+Enter hand a row to `debug.rs` (M8), whose session
//! shows its build and output in a run tab of its own (batch 13).
//!
//! `dependsOn` and `allowParallelRun`, as Fleet 1.48 does them (the
//! run-port probe, `docs/fleet-probe.md`): a start runs the row's
//! dependencies first ([`weep_run::run_order`]) in one run tab, one after
//! another, the row last; a step that fails ends the chain there (WEEP's
//! departure: Fleet goes on; `run_tool`), so a failed dependency of a
//! debugged row starts no session; Stop (`run/stop`, the tab's button,
//! `stop-run-configurations`, closing the tab, the window or the app)
//! starts nothing more; Rerun orders the row again from run.json.
//! A row whose order has a cycle or an unknown name starts nothing and
//! says why (the popup greys it). Starting a row that may not run in
//! parallel while it runs (itself or as anything's dependency) asks "Stop
//! and Rerun", and the running tab takes the new start; a row that may
//! gets a tab of its own. Debugging a row runs its dependencies the same
//! way, then starts the session; a test configuration's run its
//! dependencies the same way, then the Tests tool's run.

use super::*;
use crate::debugger::DebugSession;
use crate::dialog::DialogButton;
use crate::menu::{MenuEntry, MenuIcon};
use crate::run_icons::Generated;
use crate::run_popup::{GutterClick, GutterRunRow, RunPopup, RunPopupEvent};
use crate::run_tool::{RunStep, RunView, RunViewEvent, Then};
use weep_run::{Command, RunConfig, RunFile};

/// A run tab as a start sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TabNow {
    id: usize,
    /// The configuration it runs now, while it runs.
    running: Option<String>,
    /// The name it was started for ([`RunView::start_name`]).
    start_name: String,
}

/// Where a start goes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum StartTab {
    /// Tab `tab` runs `name`, which may not run in parallel: ask "Stop and
    /// Rerun", and on yes the start takes that tab.
    Ask {
        tab: usize,
        name: String,
    },
    /// A finished tab of the start's name.
    Reuse(usize),
    New,
}

/// Where a start of `chain` (the configurations it runs, each with its
/// `allowParallelRun`) goes. Fleet 1.48: `client` started while its
/// dependency `server` (no `allowParallelRun`) ran asked "Stop and Rerun
/// ‘server’" and ran the chain in `server`'s tab; `uses par` started while
/// `par` (`allowParallelRun: true`) ran opened a tab of its own with a
/// second `par`. A finished tab is reused as before (M6), by the
/// configuration's name, unless the target allows parallel runs; `target`
/// is `None` for a start that never reuses one.
fn start_tab(tabs: &[TabNow], chain: &[(&str, bool)], target: Option<(&str, bool)>) -> StartTab {
    for (name, parallel) in chain {
        if *parallel {
            continue;
        }
        if let Some(tab) = tabs.iter().find(|t| t.running.as_deref() == Some(*name)) {
            return StartTab::Ask {
                tab: tab.id,
                name: name.to_string(),
            };
        }
    }
    match target {
        Some((name, false)) => tabs
            .iter()
            .find(|t| t.running.is_none() && t.start_name == name)
            .map_or(StartTab::New, |t| StartTab::Reuse(t.id)),
        _ => StartTab::New,
    }
}

/// Fleet's question before it stops a running configuration that may not
/// run in parallel (its words and quotes, seen in 1.48).
fn stop_and_rerun_question(name: &str) -> (String, String) {
    (
        format!("Stop and Rerun \u{2018}{name}\u{2019}"),
        format!(
            "\u{2018}{name}\u{2019} is not allowed to run in parallel. \
             Do you want to stop the running one?"
        ),
    )
}

/// What `run/rerun` and `run/stop` act on (M9: the Tests tool has a run of
/// its own beside the run tabs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunTarget {
    /// The Tests tool's run.
    Tests,
    /// The run tab the bottom panel shows.
    ShownRun,
    /// The latest run tab, shown or not.
    LastRun,
    /// Nothing that ran: `run/rerun` runs in context instead.
    None,
}

/// Which it is. The Tests tool comes first while it has the keyboard and
/// can do what is asked (`tests_focused`); then the shown run tab; then the
/// Tests tool when a panel shows it (`tests_shown`, also only when it can);
/// then the latest run tab, if the action wants one.
fn run_target(tests_focused: bool, run_shown: bool, tests_shown: bool, any_run: bool) -> RunTarget {
    if tests_focused {
        RunTarget::Tests
    } else if run_shown {
        RunTarget::ShownRun
    } else if tests_shown {
        RunTarget::Tests
    } else if any_run {
        RunTarget::LastRun
    } else {
        RunTarget::None
    }
}

/// What a gutter run icon stands for.
#[derive(Clone)]
enum IconTarget {
    /// A configuration of run.json, by its index, read again as it starts.
    Row(usize),
    /// A source file's (M7), as it was when clicked: the icons may change
    /// while the menu is open.
    Source(Box<Generated>),
}

impl Workspace {
    pub(super) fn run_file_path(&self) -> PathBuf {
        self.root.join(".fleet").join("run.json")
    }

    /// The configurations: the open document's text when run.json is open
    /// (unsaved edits count), else the file's. An absent file is an empty list.
    pub(super) fn run_configurations(&self, cx: &App) -> Result<Vec<RunConfig>, String> {
        let path = self.run_file_path();
        let open = self
            .documents
            .iter()
            .find(|d| d.read(cx).path.as_deref() == Some(path.as_path()))
            .map(|d| d.read(cx).buffer.text());
        let text = match open {
            Some(text) => text,
            None => match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) => return Err(e.to_string()),
            },
        };
        RunFile::parse(&text).map(|f| f.configurations)
    }

    pub(super) fn run_configurations_or_notify(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<RunConfig> {
        match self.run_configurations(cx) {
            Ok(configs) => configs,
            Err(e) => {
                self.notify_error("run.json could not be read", e, cx);
                Vec::new()
            }
        }
    }

    pub(super) fn run_view(&self, id: usize) -> Option<&Entity<RunView>> {
        self.runs
            .iter()
            .find(|(rid, _)| *rid == id)
            .map(|(_, view)| view)
    }

    /// The recent runs as indices into `configs`, most recent first.
    fn recent_run_indices(&self, configs: &[RunConfig], cx: &App) -> Vec<usize> {
        let limit = Self::settings(cx).run_recent_configurations_size();
        self.recent_runs
            .iter()
            .filter_map(|name| configs.iter().position(|c| &c.name == name))
            .take(limit)
            .collect()
    }

    pub(super) fn remember_run(&mut self, name: &str) {
        self.recent_runs.retain(|n| n != name);
        self.recent_runs.insert(0, name.to_string());
        self.recent_runs.truncate(20);
        self.run_icons.last_run = None;
        self.save_layout();
    }

    /// Runs a row of run.json, and remembers it.
    pub(super) fn run_config(&mut self, config: &RunConfig, cx: &mut Context<Self>) {
        if self.launch_config(config, cx) {
            self.remember_run(&config.name);
        }
    }

    /// Runs a configuration, its dependencies first (`dependsOn`), in a run
    /// tab ([`start_tab`]). Whether it started or waits on the "Stop and
    /// Rerun" question; a notification says why not.
    pub(super) fn launch_config(&mut self, config: &RunConfig, cx: &mut Context<Self>) -> bool {
        // M9: a test configuration the Tests tool runs itself (the tests
        // lane), after its dependencies (in a run tab, through the chain's
        // gate) when it has any.
        if self.is_test_config(config, cx) {
            if !config.depends_on.is_empty() {
                return self.launch_chain(config, Some(Then::Tests), cx);
            }
            if self.run_as_tests(config, cx) {
                return true;
            }
        }
        self.launch_chain(config, None, cx)
    }

    /// The command of a configuration, `run.environmentFile` read.
    pub(super) fn config_command(&self, config: &RunConfig, cx: &App) -> Result<Command, String> {
        let env_file = Self::settings(cx)
            .run_environment_file()
            .map(|f| self.root.join(f));
        config.command(&self.root, env_file.as_deref())
    }

    /// What a start of `config` runs, in order: its dependencies from
    /// run.json as it is now (the open document's text counts), then
    /// itself. A row without any is itself alone, as a source file's run
    /// icon is (its configuration is in no file).
    fn plan_chain(&self, config: &RunConfig, cx: &App) -> Result<Vec<RunConfig>, String> {
        if config.depends_on.is_empty() {
            return Ok(vec![config.clone()]);
        }
        let mut configs = self.run_configurations(cx)?;
        // The row as the file has it, else (edited meanwhile) by name, else
        // on its own after the file's rows.
        let target = configs
            .iter()
            .position(|c| c == config)
            .or_else(|| configs.iter().position(|c| c.name == config.name))
            .unwrap_or_else(|| {
                configs.push(config.clone());
                configs.len() - 1
            });
        let order = weep_run::run_order(&configs, target).map_err(|e| e.to_string())?;
        Ok(order.into_iter().map(|ix| configs[ix].clone()).collect())
    }

    /// The steps of `chain`, every command resolved before the first starts.
    fn chain_steps(&self, chain: &[RunConfig], cx: &App) -> Result<Vec<RunStep>, String> {
        chain
            .iter()
            .map(|c| {
                self.config_command(c, cx).map(|command| RunStep {
                    name: c.name.clone(),
                    kind: c.kind.clone(),
                    command,
                })
            })
            .collect()
    }

    /// Starts `config` after its dependencies; debugs it or runs its
    /// tests after them when `then` says (its own refusals checked first).
    /// Whether it started.
    pub(super) fn launch_chain(
        &mut self,
        config: &RunConfig,
        then: Option<Then>,
        cx: &mut Context<Self>,
    ) -> bool {
        let debug = then == Some(Then::Debug);
        let title = if debug { "Cannot debug" } else { "Cannot run" };
        let refusal = if debug {
            self.debug_refusal(config)
        } else {
            None
        };
        let planned = match refusal {
            Some(e) => Err(e),
            None => self.plan_chain(config, cx).and_then(|mut chain| {
                if then.is_some() {
                    chain.pop();
                }
                let steps = self.chain_steps(&chain, cx)?;
                Ok((chain, steps))
            }),
        };
        let (chain, steps) = match planned {
            Ok(planned) => planned,
            Err(e) => {
                self.notify_error(title, e, cx);
                return false;
            }
        };
        let replan = (!config.depends_on.is_empty()).then(|| (config.clone(), then));
        let then = then.map(|t| (config.clone(), t));
        let parallel: Vec<(&str, bool)> = chain
            .iter()
            .map(|c| (c.name.as_str(), c.allow_parallel_run))
            .collect();
        let target = (!debug).then_some((config.name.as_str(), config.allow_parallel_run));
        let place = self.start_tab_for(&parallel, target, cx);
        self.start_steps(place, steps, replan, then, cx);
        true
    }

    /// [`start_tab`] on the run tabs as they are.
    fn start_tab_for(
        &self,
        chain: &[(&str, bool)],
        target: Option<(&str, bool)>,
        cx: &App,
    ) -> StartTab {
        let tabs: Vec<TabNow> = self
            .runs
            .iter()
            .map(|(id, v)| {
                let v = v.read(cx);
                TabNow {
                    id: *id,
                    running: v.running(cx).then(|| v.name().to_string()),
                    start_name: v.start_name().to_string(),
                }
            })
            .collect();
        start_tab(&tabs, chain, target)
    }

    /// Runs `steps` where `place` says, after Fleet's question when it asks.
    fn start_steps(
        &mut self,
        place: StartTab,
        steps: Vec<RunStep>,
        replan: Option<(RunConfig, Option<Then>)>,
        then: Option<(RunConfig, Then)>,
        cx: &mut Context<Self>,
    ) {
        match place {
            StartTab::Ask { tab, name } => {
                let (title, message) = stop_and_rerun_question(&name);
                self.confirm(
                    title,
                    Some(message.into()),
                    vec![
                        DialogButton::primary("Stop and Rerun"),
                        DialogButton::secondary("Cancel"),
                    ],
                    cx,
                    move |this, choice, cx| {
                        if choice == 0 {
                            this.put_steps(tab, steps, replan, then, cx);
                        }
                    },
                );
            }
            StartTab::Reuse(id) => self.put_steps(id, steps, replan, then, cx),
            StartTab::New => {
                let view = cx.new(|cx| RunView::with_steps(steps, replan, then, cx));
                self.add_run_tab(view, cx);
            }
        }
    }

    /// Runs `steps` in run tab `id` (stopping what it runs), or in a new tab
    /// when it has closed meanwhile.
    fn put_steps(
        &mut self,
        id: usize,
        steps: Vec<RunStep>,
        replan: Option<(RunConfig, Option<Then>)>,
        then: Option<(RunConfig, Then)>,
        cx: &mut Context<Self>,
    ) {
        if self.window_closed || steps.is_empty() {
            return;
        }
        match self.run_view(id).cloned() {
            Some(view) => {
                view.update(cx, |v, cx| v.set_steps(steps, replan, then, cx));
                self.show_run_tab(id, cx);
            }
            None => self.start_steps(StartTab::New, steps, replan, then, cx),
        }
    }

    /// Rerun on a tab a `dependsOn` start made: the row ordered again from
    /// run.json, in the same tab.
    fn rerun_chain(
        &mut self,
        id: usize,
        config: RunConfig,
        then: Option<Then>,
        cx: &mut Context<Self>,
    ) {
        let planned = self.plan_chain(&config, cx).and_then(|mut chain| {
            if then.is_some() {
                chain.pop();
            }
            self.chain_steps(&chain, cx)
        });
        match planned {
            Ok(steps) => {
                let after = then.map(|t| (config.clone(), t));
                self.put_steps(id, steps, Some((config, then)), after, cx);
            }
            Err(e) => {
                let title = if then == Some(Then::Debug) {
                    "Cannot debug"
                } else {
                    "Cannot run"
                };
                self.notify_error(title, e, cx);
            }
        }
    }

    /// A typed command line from the popup: a tab of its own.
    fn start_run(&mut self, command: Command, name: String, kind: String, cx: &mut Context<Self>) {
        let step = RunStep {
            name,
            kind,
            command,
        };
        self.start_steps(StartTab::New, vec![step], None, None, cx);
    }

    /// A run tab of this name whose process (or debug session) has ended.
    fn idle_run_tab(&self, name: &str, cx: &App) -> Option<(usize, Entity<RunView>)> {
        self.runs
            .iter()
            .find(|(_, v)| v.read(cx).start_name() == name && !v.read(cx).running(cx))
            .map(|(id, v)| (*id, v.clone()))
    }

    /// M8: a debug session's run tab (batch 13: Fleet shows the build and
    /// the adapter's command line in a bottom-panel tab named after the
    /// configuration), reusing an idle tab of the same name; shown and
    /// focused as a run's is.
    pub(super) fn start_debug_run_tab(
        &mut self,
        session: Entity<DebugSession>,
        name: String,
        kind: String,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, view)) = self.idle_run_tab(&name, cx) {
            view.update(cx, |v, cx| v.set_debug(session, cx));
            self.show_run_tab(id, cx);
            return;
        }
        let view = cx.new(|cx| RunView::for_debug(name, kind, session, cx));
        self.add_run_tab(view, cx);
    }

    fn add_run_tab(&mut self, view: Entity<RunView>, cx: &mut Context<Self>) {
        let id = self.next_run;
        self.next_run += 1;
        cx.subscribe(
            &view,
            move |this, view, event: &RunViewEvent, cx| match event {
                RunViewEvent::Exited(_) => {
                    // M12: a build's messages for the Problems tool.
                    this.problems_from_run(&view, cx);
                    cx.notify()
                }
                RunViewEvent::DebugRestart(session) => {
                    this.restart_debug_session(session.clone(), cx)
                }
                // M9: the cargo lane's (`workspace/cargo.rs`).
                RunViewEvent::ApplyFix(request) => this.apply_compiler_fix(request.clone(), cx),
                RunViewEvent::Rerun { config, then } => {
                    this.rerun_chain(id, config.clone(), *then, cx)
                }
                // Nothing starts for a closed window.
                RunViewEvent::DependenciesDone(_, _) if this.window_closed => {}
                RunViewEvent::DependenciesDone(config, Then::Debug) => {
                    this.launch_debug(config, cx);
                }
                RunViewEvent::DependenciesDone(config, Then::Tests) => {
                    // A test plan that cannot be made runs as a plain row.
                    if !this.run_as_tests(config, cx) {
                        let alone = RunConfig {
                            depends_on: Vec::new(),
                            ..config.clone()
                        };
                        this.launch_chain(&alone, None, cx);
                    }
                }
                RunViewEvent::OpenLink(target) => this.open_link(target.clone(), cx),
            },
        )
        .detach();
        let root = self.root.clone();
        view.update(cx, |v, _| v.set_link_root(root));
        self.runs.push((id, view));
        let panel = self.panel_mut(Side::Bottom);
        panel.tools.push(ToolTab {
            tool: Tool::Run,
            instance: id,
        });
        panel.active = panel.tools.len() - 1;
        panel.open = true;
        self.chooser = None;
        self.show_run_tab(id, cx);
    }

    /// Shows run tab `id` in the bottom panel and gives it the focus (batch
    /// 11: the tab turns blue as the run starts).
    fn show_run_tab(&mut self, id: usize, cx: &mut Context<Self>) {
        // The run's tab may have been dragged: among the editor's tabs it
        // is shown there, in another panel or half there.
        let this = |t: &ToolTab| t.tool == Tool::Run && t.instance == id;
        if let Some((p, ix)) = self.hosted_tool(this) {
            self.panes[p].active = Some(ix);
            // Its split takes the focus, as its panel would.
            self.active_pane = p;
            if let Some(view) = self.run_view(id) {
                let handle = view.read(cx).focus_handle(cx);
                self.focus_later(handle, cx);
            }
        }
        let side = Side::ALL
            .into_iter()
            .find(|s| self.panel(*s).all_tools().any(this))
            .unwrap_or(Side::Bottom);
        let panel = self.panel_mut(side);
        if let Some(ix) = panel.seek(this) {
            panel.active = ix;
            panel.open = true;
            self.chooser = None;
            if let Some(view) = self.run_view(id) {
                let handle = view.read(cx).focus_handle(cx);
                self.focus_later(handle, cx);
            }
        }
        self.save_layout();
        cx.notify();
    }

    /// The run tab the bottom panel shows, when it is one.
    fn active_run(&self, cx: &App) -> Option<Entity<RunView>> {
        let panel = self.panel(Side::Bottom);
        let tab = panel.tools.get(panel.active)?;
        if tab.tool != Tool::Run {
            return None;
        }
        let _ = cx;
        self.run_view(tab.instance).cloned()
    }

    /// A gutter run icon was clicked: configuration `ix` of run.json.
    pub(super) fn run_configuration_at(&mut self, ix: usize, cx: &mut Context<Self>) {
        let configs = self.run_configurations_or_notify(cx);
        if let Some(config) = configs.get(ix).cloned() {
            self.run_config(&config, cx);
        }
    }

    /// Runs or debugs what a gutter run icon stands for.
    fn start_icon(&mut self, target: &IconTarget, row: GutterRunRow, cx: &mut Context<Self>) {
        match (target, row) {
            (IconTarget::Row(ix), GutterRunRow::Run) => self.run_configuration_at(*ix, cx),
            (IconTarget::Row(ix), GutterRunRow::Debug) => self.debug_configuration_at(*ix, cx),
            (IconTarget::Source(g), GutterRunRow::Run) => self.run_generated(g.config.clone(), cx),
            (IconTarget::Source(g), GutterRunRow::Debug) => self.debug_generated(*g.clone(), cx),
        }
    }

    /// M8: a left click on gutter run icon `ix` (twenty-fourth pass), a
    /// source file's or run.json's: Shift runs its configuration, Alt debugs
    /// it where WEEP can, a plain click opens the icon's menu at `anchor`
    /// (`run_popup::gutter_click`).
    pub(super) fn run_icon_click(
        &mut self,
        editor: &Entity<EditorView>,
        ix: usize,
        anchor: Point<Pixels>,
        shift: bool,
        alt: bool,
        cx: &mut Context<Self>,
    ) {
        // A SQL file's statement (`workspace/console.rs`).
        if self.run_statement_icon(editor, ix, cx) {
            return;
        }
        let source = editor.read(cx).document.read(cx).run_icon(ix).cloned();
        let (target, name, debug) = match source {
            Some(g) => {
                let (name, debug) = (g.config.name.clone(), g.debug);
                (IconTarget::Source(Box::new(g)), name, debug)
            }
            None => {
                let configs = self.run_configurations_or_notify(cx);
                let Some(config) = configs.get(ix) else {
                    return;
                };
                let debug = crate::run_popup::debuggable(&config.kind);
                (IconTarget::Row(ix), config.name.clone(), debug)
            }
        };
        match crate::run_popup::gutter_click(shift, alt, debug) {
            GutterClick::Run => self.start_icon(&target, GutterRunRow::Run, cx),
            GutterClick::Debug => self.start_icon(&target, GutterRunRow::Debug, cx),
            GutterClick::Menu => self.run_icon_menu(editor, target, &name, debug, anchor, cx),
        }
    }

    /// The run icon's menu: "Run 'name'" and, where WEEP can debug the row,
    /// "Debug 'name'", each with its green icon and its in-context chord,
    /// then Fleet's hint line; Debug starts the session as the popup's
    /// Debug does.
    fn run_icon_menu(
        &mut self,
        editor: &Entity<EditorView>,
        target: IconTarget,
        name: &str,
        debug: bool,
        anchor: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity();
        let green = cx.global::<Theme>().icon_green;
        let mut entries: Vec<MenuEntry> = crate::run_popup::gutter_run_rows(debug)
            .into_iter()
            .map(|row| {
                let entity = entity.clone();
                let target = target.clone();
                let mut entry = MenuEntry::custom(row.label(name), move |_, cx| {
                    entity.update(cx, |this, cx| this.start_icon(&target, row, cx));
                });
                if let MenuEntry::Item(item) = &mut entry {
                    item.shortcut = crate::keymap::hint_for(cx, row.chord_action()).map(Into::into);
                    let (path, glyph) = row.icon();
                    item.icon = Some(MenuIcon {
                        path: path.into(),
                        color: green,
                        glyph,
                    });
                }
                entry
            })
            .collect();
        entries.push(MenuEntry::Hint(
            crate::run_popup::gutter_run_hint(debug, weep_keymap::Platform::current()).into(),
        ));
        let focus = editor.read(cx).focus_handle(cx);
        self.open_menu(entries, anchor, Some(focus), cx);
    }

    // ---- actions -----------------------------------------------------------------

    /// `run-and-debug` (Ctrl+R): the Run & Debug popup.
    pub(super) fn run_and_debug(
        &mut self,
        _: &RunAndDebug,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_run_popup(window, cx);
    }

    pub(super) fn open_run_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(popup) = self.run_popup.clone() {
            popup.read(cx).focus_handle(cx).focus(window, cx);
            return;
        }
        // The configuration at run.json's caret first (batch 13: Fleet
        // listed "debug fixture" first with the caret on it).
        let context = self.run_configuration_at_caret(cx);
        let configs = self.run_configurations_or_notify(cx);
        let recent = self.recent_run_indices(&configs, cx);
        let name = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let popup = cx.new(|cx| RunPopup::new(configs, recent, context, name, cx));
        cx.subscribe_in(&popup, window, Self::on_run_popup_event)
            .detach();
        popup.read(cx).focus_handle(cx).focus(window, cx);
        self.run_popup = Some(popup);
        cx.notify();
    }

    fn close_run_popup(&mut self, cx: &mut Context<Self>) {
        if let Some(popup) = self.run_popup.take() {
            let closed = popup.read(cx).focus_handle(cx);
            self.focus_after(closed, cx);
        }
        cx.notify();
    }

    fn on_run_popup_event(
        &mut self,
        popup: &Entity<RunPopup>,
        event: &RunPopupEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.run_popup.as_ref() != Some(popup) {
            return;
        }
        match event {
            RunPopupEvent::Run(ix) => {
                self.close_run_popup(cx);
                self.run_configuration_at(*ix, cx);
            }
            RunPopupEvent::Debug(ix) => {
                self.close_run_popup(cx);
                self.debug_configuration_at(*ix, cx);
            }
            RunPopupEvent::Command(text) => {
                self.close_run_popup(cx);
                let command = Command::shell(text, &self.root);
                self.start_run(command, text.clone(), "shell".into(), cx);
            }
            RunPopupEvent::Edit(ix) => {
                self.close_run_popup(cx);
                self.edit_run_configurations(*ix, cx);
            }
            RunPopupEvent::Delete(ix) => {
                self.delete_run_configuration(*ix, cx);
                let configs = self.run_configurations_or_notify(cx);
                let recent = self.recent_run_indices(&configs, cx);
                popup.update(cx, |p, cx| p.set_configs(configs, recent, cx));
            }
            RunPopupEvent::More(ix, at) => {
                let ix = *ix;
                let entity = cx.entity();
                let edit_entity = entity.clone();
                let entries = vec![
                    MenuEntry::custom("Edit Configuration", move |_, cx| {
                        edit_entity.update(cx, |this, cx| {
                            this.close_run_popup(cx);
                            this.edit_run_configurations(Some(ix), cx);
                        });
                    }),
                    MenuEntry::custom("Delete Configuration", move |_, cx| {
                        entity.update(cx, |this, cx| {
                            this.delete_run_configuration(ix, cx);
                            if let Some(popup) = this.run_popup.clone() {
                                let configs = this.run_configurations_or_notify(cx);
                                let recent = this.recent_run_indices(&configs, cx);
                                popup.update(cx, |p, cx| p.set_configs(configs, recent, cx));
                            }
                        });
                    }),
                ];
                let focus = popup.read(cx).focus_handle(cx);
                self.open_menu(entries, *at, Some(focus), cx);
            }
            RunPopupEvent::Cancel => self.close_run_popup(cx),
        }
    }

    /// "Edit Run Configurations...": `.fleet/run.json` in a tab, written
    /// with Fleet's template when there is none; the caret on a
    /// configuration's line when one is named.
    pub(super) fn edit_run_configurations(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        let path = self.run_file_path();
        if !path.exists() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = std::fs::write(&path, weep_run::config::TEMPLATE) {
                self.notify_error("Cannot create run.json", e.to_string(), cx);
                return;
            }
            self.files_changed(cx);
        }
        let line = ix.and_then(|ix| self.run_configurations(cx).ok()?.get(ix)?.line);
        self.open_path(path, false, cx);
        if let Some(line) = line {
            if let Some(editor) = self.active_editor().cloned() {
                editor.update(cx, |e, cx| e.goto(line, 0, cx));
            }
        }
        self.focus_active_editor(cx);
    }

    pub(super) fn run_edit_configurations(
        &mut self,
        _: &RunEditConfigurations,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_run_configurations(None, cx);
    }

    /// `run/delete-configuration`: the row goes from run.json, through the
    /// open document when there is one (one undo step), else on disk.
    fn delete_run_configuration(&mut self, ix: usize, cx: &mut Context<Self>) {
        let path = self.run_file_path();
        let open = self
            .documents
            .iter()
            .find(|d| d.read(cx).path.as_deref() == Some(path.as_path()))
            .cloned();
        let text = match &open {
            Some(doc) => doc.read(cx).buffer.text(),
            None => match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    self.notify_error("run.json could not be read", e.to_string(), cx);
                    return;
                }
            },
        };
        let file = match RunFile::parse(&text) {
            Ok(f) => f,
            Err(e) => {
                self.notify_error("run.json could not be read", e, cx);
                return;
            }
        };
        if ix >= file.configurations.len() {
            return;
        }
        let new_text = file.without(ix).to_text();
        match open {
            Some(doc) => doc.update(cx, |d, cx| d.edit(cx, |b| b.set_text(&new_text))),
            None => {
                if let Err(e) = std::fs::write(&path, new_text) {
                    self.notify_error("Cannot write run.json", e.to_string(), cx);
                }
            }
        }
    }

    /// `run/run-in-context` (Ctrl+Shift+R): in run.json the configuration at
    /// the caret, on a source file's run icon row what the icon runs;
    /// elsewhere the last run again; with nothing to run, the popup.
    pub(super) fn run_in_context(
        &mut self,
        _: &RunInContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.run_configuration_at_caret(cx) {
            let configs = self.run_configurations_or_notify(cx);
            if let Some(config) = configs.get(ix).cloned() {
                self.run_config(&config, cx);
                return;
            }
        }
        let at_caret = self.run_icon_at_caret(cx).map(|g| g.config);
        if let Some(config) = at_caret.or_else(|| self.run_icons.last_run.clone()) {
            self.run_generated(config, cx);
            return;
        }
        if let Some(name) = self.recent_runs.first().cloned() {
            let configs = self.run_configurations_or_notify(cx);
            if let Some(config) = configs.into_iter().find(|c| c.name == name) {
                self.run_config(&config, cx);
                return;
            }
        }
        self.open_run_popup(window, cx);
    }

    /// With run.json in the active editor, the configuration the caret is
    /// in (the last one starting at or above its row; the first when the
    /// caret is above them all). `run/run-in-context` and
    /// `debug/debug-in-context` share it.
    pub(super) fn run_configuration_at_caret(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let run_path = self.run_file_path();
        let editor = self.active_editor()?.clone();
        if editor.read(cx).path(cx) != Some(run_path) {
            return None;
        }
        let row = editor.update(cx, |e, cx| {
            let head = e.cursor.selection.head;
            e.document.read(cx).buffer.offset_to_point(head).row
        });
        let configs = self.run_configurations_or_notify(cx);
        configs
            .iter()
            .rposition(|c| c.line.is_some_and(|l| l <= row))
            .or(if configs.is_empty() { None } else { Some(0) })
    }

    /// `run/rerun` (Ctrl+Alt+R): the shown run tab's command again in the
    /// same tab (batch 11), else the last run.
    pub(super) fn rerun(&mut self, _: &Rerun, window: &mut Window, cx: &mut Context<Self>) {
        // M9: the Tests tool's run when that is what the user is at.
        let tests = self.rust_tools.tests.clone();
        let (focused, shown) = self.tests_tool_at(window, cx);
        let can = tests.read(cx).can_rerun();
        let target = run_target(
            focused && can,
            self.active_run(cx).is_some(),
            shown && can,
            !self.runs.is_empty(),
        );
        match target {
            RunTarget::Tests => tests.update(cx, |t, cx| t.rerun(cx)),
            RunTarget::ShownRun => {
                if let Some(view) = self.active_run(cx) {
                    view.update(cx, |v, cx| v.restart(cx));
                    cx.notify();
                }
            }
            RunTarget::LastRun => {
                if let Some((id, view)) = self.runs.last().cloned() {
                    view.update(cx, |v, cx| v.restart(cx));
                    self.show_run_tab(id, cx);
                }
            }
            RunTarget::None => self.run_in_context(&RunInContext, window, cx),
        }
    }

    /// Whether the Tests tool has the keyboard, and whether it is the tab
    /// an open panel shows.
    fn tests_tool_at(&self, window: &Window, cx: &App) -> (bool, bool) {
        let focused = self
            .rust_tools
            .tests
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx);
        let shown = self.panels.iter().any(|p| {
            let shows = |h: &Half| h.tools.get(h.active).map(|t| t.tool) == Some(Tool::Tests);
            p.open && p.halves.iter().any(shows)
        });
        (focused, shown)
    }

    /// `stop-run-configurations`: every running process.
    pub(super) fn stop_run_configurations(
        &mut self,
        _: &StopRunConfigurations,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (_, view) in &self.runs {
            view.update(cx, |v, cx| v.stop(cx));
        }
        // M9: a test run is a running configuration too.
        self.rust_tools.tests.update(cx, |t, cx| t.stop(cx));
        cx.notify();
    }

    /// `run/stop`: the shown run tab's process.
    pub(super) fn run_stop(&mut self, _: &RunStop, window: &mut Window, cx: &mut Context<Self>) {
        // M9: the Tests tool's run when that is what the user is at.
        let tests = self.rust_tools.tests.clone();
        let (focused, shown) = self.tests_tool_at(window, cx);
        let running = tests.read(cx).running();
        let target = run_target(
            focused && running,
            self.active_run(cx).is_some(),
            shown && running,
            false,
        );
        match target {
            RunTarget::Tests => tests.update(cx, |t, cx| t.stop(cx)),
            RunTarget::ShownRun => {
                if let Some(view) = self.active_run(cx) {
                    view.update(cx, |v, cx| v.stop(cx));
                    cx.notify();
                }
            }
            RunTarget::LastRun | RunTarget::None => {}
        }
    }

    /// Closing a run tab stops its process.
    pub(super) fn drop_run(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(view) = self.run_view(id).cloned() {
            view.update(cx, |v, cx| v.stop(cx));
        }
        self.runs.retain(|(rid, _)| *rid != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M9: `run/rerun` and `run/stop` between the Tests tool and the run tabs.
    #[test]
    fn rerun_and_stop_go_to_what_the_user_is_at() {
        // The Tests tool has the keyboard: its run, whatever else shows.
        assert_eq!(run_target(true, true, true, true), RunTarget::Tests);
        // A run tab shows and the Tests tool is elsewhere, unfocused.
        assert_eq!(run_target(false, true, true, true), RunTarget::ShownRun);
        // Only the Tests tool shows (the editor has the keyboard).
        assert_eq!(run_target(false, false, true, true), RunTarget::Tests);
        // Neither shows: the latest run tab, else nothing.
        assert_eq!(run_target(false, false, false, true), RunTarget::LastRun);
        assert_eq!(run_target(false, false, false, false), RunTarget::None);
    }

    fn tab(id: usize, running: Option<&str>, start_name: &str) -> TabNow {
        TabNow {
            id,
            running: running.map(Into::into),
            start_name: start_name.into(),
        }
    }

    /// Fleet 1.48's answers on the probe's run.json.
    #[test]
    fn a_start_asks_reuses_or_opens_a_tab_as_fleet_does() {
        // `client` on `server` while `server` runs: Stop and Rerun 'server',
        // in its tab.
        let tabs = [tab(1, Some("server"), "server")];
        let chain = [("server", false), ("client", false)];
        assert_eq!(
            start_tab(&tabs, &chain, Some(("client", false))),
            StartTab::Ask {
                tab: 1,
                name: "server".into()
            }
        );
        // `server` itself again: the same question.
        assert_eq!(
            start_tab(&tabs, &[("server", false)], Some(("server", false))),
            StartTab::Ask {
                tab: 1,
                name: "server".into()
            }
        );
        // `uses par` while `par` (allowParallelRun) runs: a tab of its own.
        let tabs = [tab(2, Some("par"), "par")];
        let chain = [("par", true), ("uses par", false)];
        assert_eq!(
            start_tab(&tabs, &chain, Some(("uses par", false))),
            StartTab::New
        );
        // A chain tab running its dependency `lint` for `deploy`: starting
        // `deploy` again asks about what runs.
        let tabs = [tab(3, Some("lint"), "deploy")];
        let chain = [("lint", false), ("build", false), ("deploy", false)];
        assert_eq!(
            start_tab(&tabs, &chain, Some(("deploy", false))),
            StartTab::Ask {
                tab: 3,
                name: "lint".into()
            }
        );
        // Finished: the tab of the configuration's name is reused (M6),
        // not for a row that allows parallel runs, nor a debug's
        // dependencies (no target).
        let tabs = [tab(4, None, "build"), tab(5, None, "deploy")];
        assert_eq!(
            start_tab(&tabs, &chain, Some(("deploy", false))),
            StartTab::Reuse(5)
        );
        assert_eq!(
            start_tab(&tabs, &[("deploy", true)], Some(("deploy", true))),
            StartTab::New
        );
        assert_eq!(start_tab(&tabs, &chain[..2], None), StartTab::New);
    }

    #[test]
    fn the_stop_and_rerun_question_in_fleets_words() {
        assert_eq!(
            stop_and_rerun_question("server"),
            (
                "Stop and Rerun \u{2018}server\u{2019}".to_string(),
                "\u{2018}server\u{2019} is not allowed to run in parallel. \
                 Do you want to stop the running one?"
                    .to_string()
            )
        );
    }
}
