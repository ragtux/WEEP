//! Debug sessions in the workspace (M8): Fleet debugs a run configuration
//! (`.fleet/run.json`). Which adapter debugs a row, and whether it is
//! built first, the language of the row's `"type"` says (M11, `pack.rs`:
//! the row's `adapter` and `build_tool`; a `command` row and an attach go
//! to the adapter for a program of no known language). A `cargo` row is built first with cargo's JSON
//! messages (`weep-run`'s `cargo` module picks the executable: a
//! `cargo run` row's binary, a `cargo test` row's test executable from
//! `cargo test --no-run`), its build output streamed into the session's run
//! tab (batch 13: a bottom-panel run tool tab named after the
//! configuration, with the adapter's command line after the build); then
//! the executable is launched under lldb-dap with the row's arguments,
//! environment and directory. A `command` row's program is launched
//! directly. The Debug tool opens in the right panel as the session starts
//! (batch 13), wherever the user put it otherwise; a session's first stop
//! opens the frame's file at its line and focuses the Debug tool (batch 13:
//! its tab selectedFocused on the stop).
//!
//! The `debug/*` actions the workspace answers: `debug/debug-in-context`
//! (the configuration at the caret in run.json, or of the source file's run
//! icon on the caret's row, else the last debugged),
//! resume, pause, the steps, restart (`DebugRestart`, WEEP's own: Fleet's
//! Restart button has no known id) and stop on the active session, and the
//! jump-to-tool / new-tool actions of the Debug, Breakpoints and Debugger
//! Console tools. The breakpoint and watch actions belong to the editor
//! and the tools (their key contexts); `debugger/attach-to-process` opens
//! the floating debug panel's attach dialog.
//!
//! `debug/drop-frame` drops the active session's selected frame (the Debug
//! tool's frames list sends Backspace and Delete here), or says why not.
//! An adapter's `runInTerminal` opens a Terminal tool tab running the
//! command it gives (`workspace/terminals.rs`), answered with its pid.
//!
//! Web pack (`docs/web/debug.md`): a row whose adapter takes a
//! configuration of its own (`pack::debug_start`: Fleet's `node`,
//! `nodeAttach` and `browser` rows, for vscode-js-debug) is not resolved
//! to a command; its adapter's module makes the start. An adapter that
//! is missing and comes as a pinned release (`weep_dap::install`) is
//! offered in the notification: a link downloads it into WEEP's own
//! `adapters` folder, on that click only.
//!
//! Ended sessions stay listed (the Debug tool shows the last one's console
//! and state) until a new session of the same configuration starts or the
//! last Debug tool tab closes (estimate: Fleet's rule is unprobed).

use super::*;
use crate::debugger::{DebugSession, DebugSessionEvent, Debugger, SessionState};
use crate::run_icons::Generated;
use gpui::{EntityId, Subscription};
use std::collections::{HashMap, HashSet};
use weep_dap::{LaunchRequest, Start};
use weep_run::RunConfig;

/// The workspace's side of the debugger.
#[derive(Default)]
pub(super) struct DebugState {
    /// The last configuration debugged, for `debug/debug-in-context`.
    last: Option<String>,
    /// The sessions this workspace started, followed for their stops.
    sessions: HashMap<EntityId, Subscription>,
    /// The next id for a `debug/new-tool` tab.
    next_tab: usize,
    /// Sessions whose first stop has focused the Debug tool.
    stopped_once: HashSet<EntityId>,
    /// Adapters being installed from their notification's link.
    installing: HashSet<&'static str>,
}

/// The link's words, when WEEP can fetch a missing adapter (the same as a
/// language server's).
const ADAPTER_INSTALL_LINK: &str = "Install into WEEP's folder";

/// What an install under way says.
fn adapter_installing(release: &weep_dap::install::Release) -> String {
    format!("Installing {} {}...", release.adapter, release.version)
}

impl Workspace {
    /// Debugs a row of run.json, and remembers it. Its `dependsOn` run
    /// first in a run tab, as a run's do (`runs.rs`); the session starts as
    /// they end (Fleet's own debugger could not be run here: estimate).
    pub(super) fn debug_config(&mut self, config: &RunConfig, cx: &mut Context<Self>) {
        // A missing adapter WEEP can fetch: said with the link, before
        // anything of the row runs.
        if let Some(release) = crate::pack::adapter_to_install(&config.kind) {
            self.offer_adapter(release, cx);
            return;
        }
        let started = if config.depends_on.is_empty() {
            self.launch_debug(config, cx)
        } else {
            self.launch_chain(config, Some(crate::run_tool::Then::Debug), cx)
        };
        if started {
            self.remember_run(&config.name);
            self.debug.last = Some(config.name.clone());
            self.run_icons.last_debug = None;
        }
    }

    /// Why `config` cannot be debugged, checked before its dependencies
    /// run: [`Self::launch_debug`]'s refusals, the cargo build's left to it.
    pub(super) fn debug_refusal(&self, config: &RunConfig) -> Option<String> {
        // The adapter is the one the language of the row's type names
        // (`pack.rs`): missing words are an estimate, Fleet ships its own
        // debugger and never shows any.
        crate::pack::adapter(&config.kind, &config.name, &self.present)
            .err()
            .map(|refusal| refusal.words().1)
    }

    /// Debugs a configuration: builds a `cargo` row first, launches a
    /// `command` row's program directly. Whether a session was made; a
    /// notification says why not.
    pub(super) fn launch_debug(&mut self, config: &RunConfig, cx: &mut Context<Self>) -> bool {
        let adapter = match crate::pack::adapter(&config.kind, &config.name, &self.present) {
            Ok(adapter) => adapter,
            Err(refusal) => {
                let (title, text) = refusal.words();
                self.notify_error(title, text, cx);
                return false;
            }
        };
        // A row its adapter's module reads (web pack): no command, the
        // adapter's own configuration.
        if let Some(start_of) = crate::pack::debug_start(&config.kind) {
            let env_file = Self::settings(cx)
                .run_environment_file()
                .map(|f| self.root.join(f));
            let config_dir = weep_settings::weep_config_dir();
            let context = crate::js_debug::Context {
                root: &self.root,
                env_file: env_file.as_deref(),
                config_dir: config_dir.as_deref(),
                skip_dependencies: Self::settings(cx).weep_debugger_skip_dependencies_in_stepping(),
            };
            let start = match start_of(config, &context) {
                Ok(start) => start,
                Err(e) => {
                    self.notify_error("Cannot debug", e, cx);
                    return false;
                }
            };
            let session = self.new_debug_session(config.name.clone(), cx);
            self.start_debug_run_tab(
                session.clone(),
                config.name.clone(),
                config.kind.clone(),
                cx,
            );
            session.update(cx, |s, cx| s.start(&adapter, start, cx));
            self.reveal_debug_tool(cx);
            return true;
        }
        let command = match self.config_command(config, cx) {
            Ok(c) => c,
            Err(e) => {
                self.notify_error("Cannot debug", e, cx);
                return false;
            }
        };
        // A build tool's row is built first, its executable then launched.
        let build = match crate::pack::debug_build(&config.kind) {
            Some(build_of) => match build_of(&command) {
                Ok(b) => Some(b),
                Err(e) => {
                    self.notify_error("Cannot debug", e, cx);
                    return false;
                }
            },
            None => None,
        };
        let session = self.new_debug_session(config.name.clone(), cx);
        self.start_debug_run_tab(
            session.clone(),
            config.name.clone(),
            config.kind.clone(),
            cx,
        );
        match build {
            Some(build) => {
                session.update(cx, |s, cx| s.build_then_start(build, adapter, cx));
            }
            None => {
                // A bare name is looked up on the row's PATH, else the app's.
                let path = command
                    .env
                    .iter()
                    .find(|(k, _)| k == "PATH")
                    .map(|(_, v)| std::ffi::OsString::from(v))
                    .or_else(|| std::env::var_os("PATH"));
                let start = Start::Launch(LaunchRequest {
                    program: command.program_path(path.as_deref()),
                    args: command.args.clone(),
                    cwd: command.cwd.clone(),
                    env: command.env.clone(),
                    stop_on_entry: false,
                    // No language's row: the formatters of one present.
                    rust_formatters: crate::pack::command_formatters(&self.present),
                    // Fleet's run.json has no key for it.
                    run_in_terminal: false,
                });
                session.update(cx, |s, cx| s.start(&adapter, start, cx));
            }
        }
        self.reveal_debug_tool(cx);
        true
    }

    /// A debug adapter that is not on this machine and comes as a pinned
    /// release: what is missing, with a link that fetches it (rule 4 of
    /// admission: on the click only). The words are estimates.
    fn offer_adapter(
        &mut self,
        release: &'static weep_dap::install::Release,
        cx: &mut Context<Self>,
    ) {
        let text = weep_dap::missing_adapter(release.adapter);
        if self.debug.installing.contains(release.adapter) {
            self.notify(Level::Info, adapter_installing(release), None, cx);
            return;
        }
        let weak = cx.weak_entity();
        let install: crate::notifications::LinkFn = std::rc::Rc::new(move |_, cx| {
            let _ = weak.update(cx, |this, cx| this.install_adapter(release, cx));
        });
        self.notifications.update(cx, |n, cx| {
            let link = (ADAPTER_INSTALL_LINK.into(), install);
            n.push_linked(Level::Error, "No debug adapter found", Some(text), link, cx)
        });
    }

    /// The link's click: the release downloaded, checked and unpacked into
    /// WEEP's own folder, off the main thread. The user then debugs again.
    fn install_adapter(
        &mut self,
        release: &'static weep_dap::install::Release,
        cx: &mut Context<Self>,
    ) {
        let Some(own) = crate::pack::adapters_dir() else {
            return;
        };
        if !self.debug.installing.insert(release.adapter) {
            return;
        }
        self.notify(Level::Info, adapter_installing(release), None, cx);
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_spawn(async move { weep_dap::install::install(release, &own) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.debug.installing.remove(release.adapter);
                let name = format!("{} {}", release.adapter, release.version);
                match done {
                    Ok(_) => this.notify(Level::Success, format!("Installed {name}"), None, cx),
                    Err(e) => this.notify_error(&format!("{name} was not installed"), e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `debugger/attach-to-process`'s answer: a session on a running process.
    fn debug_attach(&mut self, pid: u32, name: String, cx: &mut Context<Self>) {
        // Web pack: a process of a language present whose adapter attaches
        // to its own (Node under js-debug); else the native adapter.
        let own = crate::pack::attach_start(&self.present, &name, pid, &self.root);
        let (adapter, start) = match own {
            Some(found) => found,
            None => match crate::pack::attach_adapter() {
                Ok(adapter) => {
                    // Nobody knows the process's language: the formatters
                    // of one present, as a `command` row's, by the
                    // toolchain chosen for the workspace.
                    let rust_formatters =
                        crate::pack::command_formatters(&self.present).then(|| self.root.clone());
                    let start = Start::Attach {
                        pid,
                        rust_formatters,
                    };
                    (adapter, start)
                }
                Err(refusal) => {
                    let (title, text) = refusal.words();
                    self.notify_error(title, text, cx);
                    return;
                }
            },
        };
        let label = if name.is_empty() {
            format!("pid {pid}")
        } else {
            format!("{name} ({pid})")
        };
        let session = self.new_debug_session(label.clone(), cx);
        self.start_debug_run_tab(session.clone(), label, "attach".into(), cx);
        session.update(cx, |s, cx| s.start(&adapter, start, cx));
        self.reveal_debug_tool(cx);
    }

    /// The callback the attach dialog calls with the chosen process.
    fn debug_attach_callback(
        &self,
        cx: &mut Context<Self>,
    ) -> impl Fn(u32, String, &mut Window, &mut App) + 'static {
        let weak = cx.weak_entity();
        move |pid, name, _window, cx| {
            if let Some(this) = weak.upgrade() {
                this.update(cx, |this, cx| this.debug_attach(pid, name, cx));
            }
        }
    }

    /// A session added to the Debugger (an ended one of the same name gone)
    /// and followed for its stops.
    fn new_debug_session(&mut self, name: String, cx: &mut Context<Self>) -> Entity<DebugSession> {
        let debugger = Debugger::global(cx);
        debugger.update(cx, |d, cx| d.remove_ended(|s| s.name == name, cx));
        let root = self.root.clone();
        let session = cx.new(|_| {
            let mut s = DebugSession::new(name);
            s.set_root(&root);
            s
        });
        self.follow_debug_session(&session, cx);
        session
    }

    /// The session listed by the Debugger and followed for its stops (again,
    /// after the Debug tool's close dropped it, for a restart from its run tab).
    fn follow_debug_session(&mut self, session: &Entity<DebugSession>, cx: &mut Context<Self>) {
        if let std::collections::hash_map::Entry::Vacant(e) =
            self.debug.sessions.entry(session.entity_id())
        {
            e.insert(cx.subscribe(session, Self::on_debug_session_event));
        }
        let debugger = Debugger::global(cx);
        if !debugger.read(cx).sessions().contains(session) {
            debugger.update(cx, |d, cx| d.add(session.clone(), cx));
        }
        cx.notify();
    }

    /// Restarts a session (its run tab's Rerun, `DebugRestart`): stopped and
    /// started again from the same build or launch, the tools on it.
    pub(super) fn restart_debug_session(
        &mut self,
        session: Entity<DebugSession>,
        cx: &mut Context<Self>,
    ) {
        self.follow_debug_session(&session, cx);
        let debugger = Debugger::global(cx);
        debugger.update(cx, |d, cx| {
            if let Some(ix) = d.sessions().iter().position(|s| *s == session) {
                d.set_active(ix, cx);
            }
        });
        // Its next stop focuses the Debug tool again.
        self.debug.stopped_once.remove(&session.entity_id());
        session.update(cx, |s, cx| s.restart(cx));
        self.reveal_debug_tool(cx);
    }

    fn on_debug_session_event(
        &mut self,
        session: Entity<DebugSession>,
        event: &DebugSessionEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DebugSessionEvent::Changed => cx.notify(),
            DebugSessionEvent::Stopped => {
                // The stopped session becomes the one the tools show.
                let debugger = Debugger::global(cx);
                debugger.update(cx, |d, cx| {
                    if let Some(ix) = d.sessions().iter().position(|s| *s == session) {
                        d.set_active(ix, cx);
                    }
                });
                let frame = {
                    let s = session.read(cx);
                    s.frames.get(s.current_frame).cloned()
                };
                let first = self.debug.stopped_once.insert(session.entity_id());
                if let Some(frame) = frame {
                    if let Some(path) = frame.path.filter(|p| p.is_file()) {
                        self.show_stopped_line(path, frame.line, cx);
                    }
                }
                // Batch 13 (twenty-first pass, measured): on the first stop
                // the Debug tool's tab is the focused one (`Debug` in
                // `tab.*.selectedFocused`, as WEEP's); the editor is not (its
                // tab grey, the stopped line's wash over an unfocused current
                // line). Inside the tool Fleet's keyboard is in Variables
                // (`Local` in `listItem.background.focused`, the frame row in
                // `.selected`): the tool's part, debug_tool.rs. Later stops
                // leave the focus where it was (estimate: the steps were
                // pressed in the editor and Fleet's focus stayed there).
                if let Some((side, ix)) = self.reveal_debug_tool(cx) {
                    if first {
                        self.focus_tool_tab_later(side, ix, cx);
                    }
                }
                cx.notify();
            }
            DebugSessionEvent::Failed { title, message } => {
                self.notify_error(title, message.clone(), cx);
            }
            DebugSessionEvent::RunInTerminal(request) => {
                // The terminal needs the window, which a session's event
                // does not carry: on the next turn, through the workspace's.
                let request = request.clone();
                let window = self.window;
                let weak = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let result = this.run_in_terminal(&request, window, cx);
                            session.update(cx, |s, _| s.answer_run_in_terminal(request.id, result));
                        });
                    });
                });
            }
            DebugSessionEvent::Ended => {
                let (name, state) = {
                    let s = session.read(cx);
                    (s.name.clone(), s.state.clone())
                };
                if let SessionState::Failed(message) = state {
                    // estimate: Fleet's wording; the console has the details.
                    self.notify_error(&format!("Debugging '{name}' failed"), message, cx);
                }
                cx.notify();
            }
        }
    }

    /// A stop's file at its line, without the focus: an open tab is made
    /// the active one where it is, and the Files tree keeps its selection
    /// (batch 13: Fleet's tree kept `run.json`, the file debugged from, as
    /// `debuggee.rs` came up; it followed once the editor was clicked). A
    /// file not open yet opens in a tab of its own in the active split, as
    /// any opened file (estimate: no shot had the stop in a closed file).
    /// The caret goes to the line's first column (batch 13: Fleet's status
    /// bar 6:1 where the frame's column is 5).
    fn show_stopped_line(&mut self, path: PathBuf, line: usize, cx: &mut Context<Self>) {
        match self.find_tab(&path, cx) {
            Some((p, ix)) => {
                self.active_pane = p;
                self.panes[p].active = Some(ix);
                self.panes[p].tabs[ix].preview = false;
                self.panes[p].scroll.scroll_to_item(ix);
                self.touch_recent(&path);
            }
            // A big file asks first: no editor of it yet, no caret to move.
            None => self.open_path(path.clone(), false, cx),
        }
        let editor = self
            .active_editor()
            .filter(|e| e.read(cx).path(cx).as_deref() == Some(path.as_path()))
            .cloned();
        if let Some(editor) = editor {
            editor.update(cx, |e, cx| e.goto(line, 0, cx));
        }
        cx.notify();
    }

    /// Shows the Debug tool without taking the focus: in the panel holding
    /// one, else in the right panel (batch 13; Fleet shows it as the
    /// session starts and on a stop). Returns where it is.
    fn reveal_debug_tool(&mut self, cx: &mut Context<Self>) -> Option<(Side, usize)> {
        // Dragged among the editor's tabs: shown there.
        if let Some((p, ix)) = self.hosted_tool(|t| t.tool == Tool::Debug) {
            self.panes[p].active = Some(ix);
            cx.notify();
            return None;
        }
        let side = self
            .side_showing(Tool::Debug)
            .unwrap_or_else(|| workbench::tool_side(Tool::Debug));
        let panel = self.panel_mut(side);
        let ix = match panel.seek(|t| t.tool == Tool::Debug) {
            Some(ix) => ix,
            None => {
                panel.tools.push(ToolTab::single(Tool::Debug));
                panel.tools.len() - 1
            }
        };
        panel.active = ix;
        panel.open = true;
        self.save_layout();
        cx.notify();
        Some((side, ix))
    }

    /// Focuses the Debug tool once the frame is drawn (a session's event
    /// has no window at hand).
    fn focus_tool_tab_later(&mut self, side: Side, ix: usize, cx: &mut Context<Self>) {
        if self.panel(side).tools.get(ix).map(|t| t.tool) != Some(Tool::Debug) {
            return;
        }
        let handle = self.debug_views.debug.read(cx).focus_handle(cx);
        self.focus_later(handle, cx);
    }

    /// A Debug tool tab closed: with none left, the ended sessions go.
    pub(super) fn debug_tab_closed(&mut self, cx: &mut Context<Self>) {
        let any_left = self.side_showing(Tool::Debug).is_some()
            || self.hosted_tool(|t| t.tool == Tool::Debug).is_some();
        if any_left {
            return;
        }
        let debugger = Debugger::global(cx);
        debugger.update(cx, |d, cx| d.remove_ended(|_| true, cx));
        let alive: Vec<EntityId> = debugger
            .read(cx)
            .sessions()
            .iter()
            .map(|s| s.entity_id())
            .collect();
        self.debug.sessions.retain(|id, _| alive.contains(id));
        self.debug.stopped_once.retain(|id| alive.contains(id));
    }

    /// The session the stepping actions act on: the active one when it is
    /// live, else the last live one.
    fn command_session(&self, cx: &App) -> Option<Entity<DebugSession>> {
        let debugger = Debugger::global(cx);
        let d = debugger.read(cx);
        d.active()
            .filter(|s| !s.read(cx).state.is_over())
            .or_else(|| d.live(cx).last().cloned())
    }

    fn with_session(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut DebugSession, &mut Context<DebugSession>),
    ) {
        if let Some(session) = self.command_session(cx) {
            session.update(cx, f);
        }
    }

    // ---- actions -----------------------------------------------------------------

    /// `debug/debug-in-context` (Alt+Shift+R): in run.json the configuration
    /// at the caret, on a source file's run icon row what the icon runs;
    /// elsewhere the last debugged again; with nothing to
    /// debug, the Run & Debug popup.
    pub(super) fn debug_in_context(
        &mut self,
        _: &DebugInContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.run_configuration_at_caret(cx) {
            let configs = self.run_configurations_or_notify(cx);
            if let Some(config) = configs.get(ix).cloned() {
                self.debug_config(&config, cx);
                return;
            }
        }
        if let Some(generated) = self.run_icon_at_caret(cx) {
            self.debug_generated(generated, cx);
            return;
        }
        if let Some(config) = self.run_icons.last_debug.clone() {
            let debug = true;
            self.debug_generated(Generated { config, debug }, cx);
            return;
        }
        if let Some(name) = self.debug.last.clone() {
            let configs = self.run_configurations_or_notify(cx);
            if let Some(config) = configs.into_iter().find(|c| c.name == name) {
                self.debug_config(&config, cx);
                return;
            }
        }
        self.open_run_popup(window, cx);
    }

    /// A gutter icon or the popup asked to debug configuration `ix`.
    pub(super) fn debug_configuration_at(&mut self, ix: usize, cx: &mut Context<Self>) {
        let configs = self.run_configurations_or_notify(cx);
        if let Some(config) = configs.get(ix).cloned() {
            self.debug_config(&config, cx);
        }
    }

    pub(super) fn debug_resume(&mut self, _: &DebugResume, _: &mut Window, cx: &mut Context<Self>) {
        self.with_session(cx, |s, cx| s.resume(cx));
    }

    pub(super) fn debug_pause(&mut self, _: &DebugPause, _: &mut Window, cx: &mut Context<Self>) {
        self.with_session(cx, |s, cx| s.pause(cx));
    }

    pub(super) fn debug_step_over(
        &mut self,
        _: &DebugStepOver,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_session(cx, |s, cx| s.step_over(cx));
    }

    pub(super) fn debug_step_into(
        &mut self,
        _: &DebugStepInto,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_session(cx, |s, cx| s.step_into(cx));
    }

    /// `debug/force-step-into`: lldb has no "my code only" filter to force
    /// past, so it is Step Into.
    pub(super) fn debug_force_step_into(
        &mut self,
        _: &DebugForceStepInto,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_session(cx, |s, cx| s.step_into(cx));
    }

    pub(super) fn debug_step_out(
        &mut self,
        _: &DebugStepOut,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_session(cx, |s, cx| s.step_out(cx));
    }

    pub(super) fn debug_stop(&mut self, _: &DebugStop, _: &mut Window, cx: &mut Context<Self>) {
        self.with_session(cx, |s, cx| s.stop(cx));
    }

    /// `debug/drop-frame`: the active session's selected frame dropped, the
    /// caller on top; a notification says why when it cannot be (estimate:
    /// Fleet's own for Rust is unprobed, its codelldb has no `restartFrame`
    /// either).
    pub(super) fn debug_drop_frame(
        &mut self,
        _: &DebugDropFrame,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.command_session(cx) else {
            self.notify_error(
                "Cannot drop the frame",
                "No debug session is running".into(),
                cx,
            );
            return;
        };
        if let Some(why) = session.read(cx).drop_frame_refusal() {
            self.notify_error("Cannot drop the frame", why, cx);
            return;
        }
        session.update(cx, |s, cx| s.drop_frame(cx));
    }

    /// `DebugRestart` (the Processes row's and the floating panel's Restart,
    /// batch 13): the live session the steps act on, else the active one
    /// even when it has ended.
    pub(super) fn debug_restart(
        &mut self,
        _: &DebugRestart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self
            .command_session(cx)
            .or_else(|| Debugger::global(cx).read(cx).active());
        if let Some(session) = session {
            self.restart_debug_session(session, cx);
        }
    }

    /// `debug/quick-evaluate-expression` (bound in the Editor context, it
    /// bubbles here): the value popup at the active editor's expression.
    pub(super) fn debug_quick_evaluate(
        &mut self,
        _: &DebugQuickEvaluateExpression,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.active_editor().cloned() {
            self.debug_panel
                .update(cx, |p, cx| p.quick_evaluate(&editor, window, cx));
        }
    }

    /// `debugger/attach-to-process`: the attach dialog (agent E's, hosted
    /// by the floating debug panel).
    pub(super) fn debugger_attach_to_process(
        &mut self,
        _: &DebuggerAttachToProcess,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_attach = self.debug_attach_callback(cx);
        self.debug_panel
            .update(cx, |p, cx| p.attach_to_process(on_attach, window, cx));
    }

    /// The jump-to-tool actions: the tool's tab (made when there is none),
    /// shown and focused.
    fn jump_to_debug_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        // `choose_tool` keeps a tab where the user put it.
        self.choose_tool(workbench::tool_side(tool), tool, window, cx);
    }

    /// The new-tool actions: another tab of the tool in its default panel
    /// (the right one for Debug and Breakpoints, batch 13; every tab of a
    /// tool shows the same view).
    fn new_debug_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.debug.next_tab += 1;
        let instance = self.debug.next_tab;
        let side = workbench::tool_side(tool);
        let panel = self.panel_mut(side);
        panel.tools.push(ToolTab { tool, instance });
        panel.active = panel.tools.len() - 1;
        panel.open = true;
        self.chooser = None;
        let ix = self.panel(side).active;
        self.focus_tool_tab(side, ix, window, cx);
        self.save_layout();
        cx.notify();
    }

    pub(super) fn debug_jump_to_tool(
        &mut self,
        _: &DebugJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_debug_tool(Tool::Debug, window, cx);
    }

    pub(super) fn debug_new_tool(
        &mut self,
        _: &DebugNewTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_debug_tool(Tool::Debug, window, cx);
    }

    pub(super) fn debug_breakpoints_jump_to_tool(
        &mut self,
        _: &DebugBreakpointsJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_debug_tool(Tool::Breakpoints, window, cx);
    }

    pub(super) fn new_breakpoints_tool(
        &mut self,
        _: &NewBreakpointsTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_debug_tool(Tool::Breakpoints, window, cx);
    }

    pub(super) fn debug_console_jump_to_tool(
        &mut self,
        _: &DebugConsoleJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_debug_tool(Tool::DebuggerConsole, window, cx);
    }

    pub(super) fn debug_console_new_tool(
        &mut self,
        _: &DebugConsoleNewTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_debug_tool(Tool::DebuggerConsole, window, cx);
    }
}
