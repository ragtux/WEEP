//! The run tool (M6): one tab per started configuration in the bottom panel,
//! as batch 11 caught it: the command line in the secondary colour, the
//! process's output under it in the terminal's mono font (stderr in the
//! terminal's ANSI red, batch 13), and a rerun button at the top right; while
//! the process runs, a stop button joins it on its left in one box (batch
//! 13). The process is `weep_run::Run`; its lines arrive through a channel
//! that wakes this view.
//!
//! M8: a debug session's tab (batch 13: Fleet shows a debugged
//! configuration's build here, under the configuration's name): the
//! session's `output` (the `cargo build` line, the build's text, the
//! adapter's command line, the debuggee's output), each command line after
//! the first opening a block; Stop stops the session, Rerun restarts it.
//!
//! Long lines (batch 13, twenty-first pass): output wraps at the body's
//! width with a hanging indent ([`wrap_hanging`]); a command line does not,
//! it is cut at the body's right padding (Fleet cut both the `cargo build`
//! line and the adapter's at 896 on a 904 island edge).
//!
//! M9 (the cargo lane): a `cargo` row that compiles runs with cargo's JSON
//! messages (`weep_cargo::messages::with_json_messages`). The tool shows
//! each diagnostic's rendered text where cargo would have printed it, hides
//! the other JSON lines, and under a diagnostic with a machine-applicable
//! suggestion adds a row "Apply fix: <the help's text>" in the link colour.
//! A click on it (or `weep/run/apply-fix`, the first one not applied) asks
//! the workspace to apply it ([`RunViewEvent::ApplyFix`]); the row then
//! says how that went. The header keeps the command line as configured.
//!
//! `dependsOn` (the run-port probe, Fleet 1.48): a tab runs its steps (a
//! configuration's dependencies, then itself) one after another, its title
//! the step running, each step's command line opening a block. A step that
//! exits non-zero, cannot start or is ended by a signal ends the chain
//! there, and so does a stop ([`weep_run::next_step`]; the run-gaps lane:
//! the user's departure from Fleet, which goes on past a failure); a row
//! where the next block would be says which step, how, and what did not
//! run ([`weep_run::halt_note`]), the title and badge staying on that step.
//!
//! Links: the URLs and the paths of existing files in every step's rows
//! (`weep_terminal::links`; relative paths against the folder of the step
//! that printed them, cargo's workspace roots, then the workspace's root)
//! show and open as the terminal's do, in both skins.

use crate::assets::icon;
use crate::debugger::{DebugSession, RunLineKind};
use crate::git_tool::tui_list;
use crate::settings::AppSettings;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::StreamExt;
use gpui::{
    div, prelude::*, px, App, ClickEvent, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, Hsla, ModifiersChangedEvent, MouseMoveEvent, Render, ScrollHandle, SharedString,
    Subscription, Task, WeakEntity, Window,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use weep_cargo::messages::{self as cargo_messages, Fix, Message as CargoMessage};
use weep_run::{halt_note, next_step, Command, Event, Run, RunConfig, StepEnd};
use weep_terminal::links::{self, Kind, Link, Resolver, Target};

#[derive(Clone, Debug, PartialEq)]
pub enum RunViewEvent {
    /// The process ended with this code (`None`: a signal).
    Exited(Option<i32>),
    /// M8: Rerun on a debug session's tab: the workspace restarts it.
    DebugRestart(Entity<DebugSession>),
    /// M9: apply a compiler's suggested fix (the workspace edits the files
    /// and answers with [`RunView::fix_done`]).
    ApplyFix(FixRequest),
    /// Rerun on a tab a `dependsOn` start made: the workspace orders the
    /// configuration again from run.json (Fleet's Rerun ran an edited row's
    /// new command) and hands the steps back through [`RunView::set_steps`].
    Rerun {
        config: RunConfig,
        then: Option<Then>,
    },
    /// The dependencies of a configuration to debug or to test have run,
    /// all of them well: the workspace starts its session or its tests.
    DependenciesDone(RunConfig, Then),
    /// A link clicked: a URL for the desktop, a file for the editor.
    OpenLink(Target),
}

/// What starts after a tab's steps, which are then only the
/// configuration's dependencies: its debug session (M8), or its tests in
/// the Tests tool (M9; Fleet, which has no Tests tool, ran a test row's
/// `cargo test` as one more block of the same tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Debug,
    Tests,
}

/// One configuration a run tab runs: its name (the tab's title while it
/// runs), its type (the tab's icon) and its command.
#[derive(Clone, Debug, PartialEq)]
pub struct RunStep {
    pub name: String,
    pub kind: String,
    pub command: Command,
}

/// A fix the tool asks the workspace to apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixRequest {
    pub fix: Fix,
    /// The cargo workspace's root, which rustc's file names are relative to.
    pub root: PathBuf,
    /// The fix's number in the tab, for [`RunView::fix_done`].
    pub index: usize,
    pub view: WeakEntity<RunView>,
}

/// Where a fix stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixState {
    Offered,
    Applying,
    Applied,
    /// Not applied, and why.
    Refused(String),
}

/// A machine-applicable suggestion the output offers.
struct OfferedFix {
    fix: Fix,
    root: PathBuf,
    state: FixState,
}

/// A line of the output: text (stderr's marked), a fix's row, or the
/// command line of a `dependsOn` chain's next configuration (a new block).
#[derive(Clone, Debug, PartialEq)]
enum OutLine {
    Text(SharedString, bool),
    Fix(usize),
    Command(SharedString),
    /// The chain ended early ([`halt_note`]): whether by a failure (else
    /// the user's stop).
    Note(SharedString, bool),
}

/// The text of a fix's row.
pub fn fix_row_text(message: &str, state: &FixState) -> String {
    match state {
        FixState::Offered => format!("Apply fix: {message}"),
        FixState::Applying => format!("Applying fix: {message}"),
        FixState::Applied => format!("Fix applied: {message}"),
        FixState::Refused(why) => format!("Fix not applied: {why}"),
    }
}

/// One row of the tool's text.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    kind: RunLineKind,
    text: SharedString,
    /// M9: the row offers fix `n` (or says how it went).
    fix: Option<usize>,
    /// The step whose output it is (its working directory for the links).
    step: usize,
    /// The chain's end row ([`OutLine::Note`]): whether by a failure.
    note: Option<bool>,
}

pub struct RunView {
    /// What the tab runs, one after another: a configuration's
    /// dependencies, then itself (`dependsOn`); one step for most.
    steps: Vec<RunStep>,
    /// The step running (or the last one run).
    at: usize,
    /// Stopped: no further step starts (Stop, closing, quitting, or the
    /// chain ended at a failed step).
    stopped: std::cell::Cell<bool>,
    /// A step ended well and the next one starts once this update is over.
    pending: bool,
    /// The configuration a `dependsOn` start was for, and what starts
    /// after its dependencies, for Rerun.
    replan: Option<(RunConfig, Option<Then>)>,
    /// The configuration to debug or test once the steps (its
    /// dependencies) end well.
    then: Option<(RunConfig, Then)>,
    run: Option<Run>,
    /// The output, stderr's lines marked, and the fixes' rows.
    lines: Vec<OutLine>,
    /// M9: the run prints cargo's JSON messages.
    json: bool,
    /// M9: the fixes the output offers.
    fixes: Vec<OfferedFix>,
    /// M9: rendered diagnostics already shown (a lib and its tests report
    /// the same warning).
    seen_diagnostics: HashSet<String>,
    /// M9: each package manifest's workspace root.
    roots: HashMap<PathBuf, PathBuf>,
    /// M12: the compiler's messages of this run, each with its workspace
    /// root, for the Problems tool; `None` while no step printed any in
    /// JSON (the run was no build).
    compiler: Option<Vec<(PathBuf, cargo_messages::Diagnostic)>>,
    exit: Option<Option<i32>>,
    error: Option<String>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    _pump: Option<Task<()>>,
    /// M8: the debug session this tab shows, in place of a process.
    debug: Option<Entity<DebugSession>>,
    _debug_observer: Option<Subscription>,
    /// The tui skin's body in whole cells, as last laid out.
    tui_grid: std::rc::Rc<std::cell::Cell<(usize, usize)>>,
    /// The lists' scroll bars on the island's frame (the tui skin).
    tui_bars: crate::skin::FrameBars,
    /// The tui skin's first visible output row (rule 6: whole rows).
    tui_scroll: RowScroll,
    /// The tool's width as last laid out (less the padding, the Fleet
    /// skin's wrap width); 0 before the first frame.
    width: std::rc::Rc<std::cell::Cell<f32>>,
    /// The links of each row shown, read when the row first showed (or
    /// changed): its text, its step and its links.
    links: Vec<(SharedString, usize, Rc<Vec<Link>>)>,
    /// The workspace's root: where relative paths are looked for after the
    /// step's working directory and cargo's workspace roots.
    link_root: Option<PathBuf>,
    /// The link under the pointer (its row and its index there), and
    /// whether Ctrl (Cmd) is held.
    hover_link: Option<(usize, usize)>,
    link_mods: bool,
}

impl EventEmitter<RunViewEvent> for RunView {}

impl Focusable for RunView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RunView {
    /// A tab running `steps` one after another (`dependsOn`: the
    /// dependencies, then the configuration, or only the dependencies of
    /// `then`'s); `replan` is what Rerun orders again.
    pub fn with_steps(
        steps: Vec<RunStep>,
        replan: Option<(RunConfig, Option<Then>)>,
        then: Option<(RunConfig, Then)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::empty(steps, cx);
        view.replan = replan;
        view.then = then;
        view.start(cx);
        view
    }

    fn empty(steps: Vec<RunStep>, cx: &mut Context<Self>) -> Self {
        RunView {
            steps,
            at: 0,
            stopped: Default::default(),
            pending: false,
            replan: None,
            then: None,
            run: None,
            lines: Vec::new(),
            json: false,
            fixes: Vec::new(),
            seen_diagnostics: HashSet::new(),
            roots: HashMap::new(),
            compiler: None,
            exit: None,
            error: None,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _pump: None,
            debug: None,
            _debug_observer: None,
            tui_grid: Default::default(),
            tui_bars: Default::default(),
            tui_scroll: RowScroll::default(),
            width: Default::default(),
            links: Vec::new(),
            link_root: None,
            hover_link: None,
            link_mods: false,
        }
    }

    /// M8: a debug session's tab.
    pub fn for_debug(
        name: String,
        kind: String,
        session: Entity<DebugSession>,
        cx: &mut Context<Self>,
    ) -> Self {
        let step = RunStep {
            name,
            kind,
            command: Command::shell("", std::path::Path::new(".")),
        };
        let mut view = Self::empty(vec![step], cx);
        view.set_debug(session, cx);
        view
    }

    /// Shows `session` in this tab (a debug run reusing a finished tab of
    /// the same name).
    pub fn set_debug(&mut self, session: Entity<DebugSession>, cx: &mut Context<Self>) {
        self.stop_process();
        self.run = None;
        self._pump = None;
        self.clear_output();
        self.exit = None;
        self.error = None;
        self.replan = None;
        self.then = None;
        self.pending = false;
        self._debug_observer = Some(cx.observe(&session, |_, _, cx| cx.notify()));
        self.debug = Some(session);
        cx.notify();
    }

    /// The tab's title: the configuration running now (Fleet's chain tab
    /// read `lint`, then `build`, then `deploy`), else the last one run.
    pub fn name(&self) -> &str {
        &self.steps[self.at].name
    }

    /// The workspace's root, for the links' relative paths.
    pub fn set_link_root(&mut self, root: PathBuf) {
        self.link_root = Some(root);
    }

    /// Where relative paths in step `step`'s output are looked for: that
    /// step's working directory (a dependency may have its own), cargo's
    /// workspace roots (rustc's paths are relative to them), then the
    /// workspace's root.
    fn link_bases(&self, step: usize) -> Vec<PathBuf> {
        let mut bases = Vec::new();
        if self.debug.is_none() {
            bases.extend(self.steps.get(step).map(|s| s.command.cwd.clone()));
        }
        let mut roots: Vec<&PathBuf> = self.roots.values().collect();
        roots.sort();
        for root in roots.into_iter().chain(self.link_root.as_ref()) {
            if !bases.contains(root) {
                bases.push(root.clone());
            }
        }
        bases
    }

    /// Reads the links of the rows not read yet or changed since (a fix's
    /// row, a rerun, the next step). Command lines and fixes' rows have none.
    fn refresh_links(&mut self, rows: &[Row]) {
        self.links.truncate(rows.len());
        let same = |links: &[(SharedString, usize, Rc<Vec<Link>>)], i: usize| {
            links
                .get(i)
                .is_some_and(|(t, step, _)| *t == rows[i].text && *step == rows[i].step)
        };
        let Some(from) = (0..rows.len()).find(|&i| !same(&self.links, i)) else {
            return;
        };
        self.hover_link = None;
        let home = links::home_dir();
        let mut bases: Option<(usize, Vec<PathBuf>)> = None;
        for (i, row) in rows.iter().enumerate().skip(from) {
            if same(&self.links, i) {
                continue;
            }
            let found =
                if row.kind == RunLineKind::Command || row.fix.is_some() || row.note.is_some() {
                    Vec::new()
                } else {
                    if bases.as_ref().is_none_or(|(step, _)| *step != row.step) {
                        bases = Some((row.step, self.link_bases(row.step)));
                    }
                    let resolver = Resolver {
                        bases: bases.as_ref().map_or(&[][..], |(_, b)| b.as_slice()),
                        home: home.as_deref(),
                        is_file: &Resolver::disk,
                    };
                    links::find_links(&row.text, &resolver)
                };
            let entry = (row.text.clone(), row.step, Rc::new(found));
            if i < self.links.len() {
                self.links[i] = entry;
            } else {
                self.links.push(entry);
            }
        }
    }

    fn set_link_mods(&mut self, held: bool, cx: &mut Context<Self>) {
        if self.link_mods != held {
            self.link_mods = held;
            if self.hover_link.is_some() {
                cx.notify();
            }
        }
    }

    /// A shown row: `piece.text`, its links' parts as their own spans, as
    /// the terminal shows links (Fleet's terminal form: an underlined link
    /// in the row's colour opened by a click, a path in `link`'s opened by
    /// Ctrl+click, the hovered one with Ctrl as `link.hovered`).
    fn line_element(&self, piece: &Piece, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let links = self
            .links
            .get(piece.source)
            .map(|(_, _, l)| l.clone())
            .unwrap_or_default();
        let parts = link_parts(&links, piece.pad, &piece.span);
        if parts.is_empty() {
            return div().child(piece.text.clone());
        }
        let chars: Vec<char> = piece.text.chars().collect();
        let text = |r: Range<usize>| -> SharedString {
            chars[r.start.min(chars.len())..r.end.min(chars.len())]
                .iter()
                .collect::<String>()
                .into()
        };
        let mut children: Vec<gpui::AnyElement> = Vec::new();
        let mut at = 0;
        for (k, (local, ix)) in parts.into_iter().enumerate() {
            if local.start > at {
                children.push(
                    div()
                        .flex_shrink_0()
                        .child(text(at..local.start))
                        .into_any_element(),
                );
            }
            at = local.end;
            let key = (piece.source, ix);
            let kind = links[ix].kind;
            let hovered = self.link_mods && self.hover_link == Some(key);
            let target = links[ix].target.clone();
            children.push(
                div()
                    .flex_shrink_0()
                    .id(ElementId::NamedInteger(
                        SharedString::from(format!("run-link-{}-{}", piece.source, ix)),
                        k as u64,
                    ))
                    .when(hovered, |d| {
                        d.text_color(theme.link)
                            .underline()
                            .text_decoration_color(theme.link_underline)
                    })
                    .when(!hovered && kind == Kind::Underlined, |d| d.underline())
                    .when(!hovered && kind == Kind::Path, |d| d.text_color(theme.link))
                    .when(hovered || kind == Kind::Underlined, |d| d.cursor_pointer())
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        let before = this.hover_link;
                        if *hovered {
                            this.hover_link = Some(key);
                        } else if this.hover_link == Some(key) {
                            this.hover_link = None;
                        }
                        if before != this.hover_link && this.link_mods {
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                        if kind == Kind::Underlined || event.modifiers().secondary(cx) {
                            cx.emit(RunViewEvent::OpenLink(target.clone()));
                        }
                    }))
                    .child(text(local))
                    .into_any_element(),
            );
        }
        if at < chars.len() {
            children.push(
                div()
                    .flex_shrink_0()
                    .child(text(at..chars.len()))
                    .into_any_element(),
            );
        }
        div().flex().children(children)
    }

    pub fn kind(&self) -> &str {
        &self.steps[self.at].kind
    }

    /// The name a later start of the same configuration looks for to reuse
    /// a finished tab: the configuration a `dependsOn` start was for.
    pub fn start_name(&self) -> &str {
        match &self.replan {
            Some((config, None | Some(Then::Tests))) => &config.name,
            _ => self.name(),
        }
    }

    /// The tab runs, or will start its next step.
    pub fn running(&self, cx: &App) -> bool {
        match &self.debug {
            Some(session) => !session.read(cx).state.is_over(),
            None => {
                self.run.as_ref().is_some_and(|r| !r.exited())
                    || (self.pending && !self.stopped.get())
            }
        }
    }

    /// More may start after the step running now: a step, or the session
    /// of the configuration whose dependencies these are.
    pub fn chain_pending(&self) -> bool {
        self.debug.is_none() && !self.stopped.get() && self.at + 1 < self.chain_len()
    }

    /// The chain's steps, the session it debugs after them counted as one.
    fn chain_len(&self) -> usize {
        self.steps.len() + usize::from(self.then.is_some())
    }

    /// The process ended with a non-zero code or could not start (a debug
    /// session: [`DebugSession::failed`]): the tab's icon takes the error
    /// badge. In a chain, the last step run's (Fleet's `after fail` tab had
    /// no badge while its own command exited 0).
    pub fn failed(&self, cx: &App) -> bool {
        match &self.debug {
            Some(session) => session.read(cx).failed(),
            None => self.error.is_some() || matches!(self.exit, Some(code) if code != Some(0)),
        }
    }

    /// Starts the tab over (`run/rerun`, the button): a debug session's tab
    /// asks the workspace to restart the session, a `dependsOn` start's
    /// asks it to order the configuration again; otherwise the same steps.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.debug.clone() {
            cx.emit(RunViewEvent::DebugRestart(session));
            return;
        }
        if let Some((config, then)) = self.replan.clone() {
            cx.emit(RunViewEvent::Rerun { config, then });
            return;
        }
        let steps = std::mem::take(&mut self.steps);
        self.set_steps(steps, None, None, cx);
    }

    /// Runs `steps` in this tab from the first, over whatever it ran.
    pub fn set_steps(
        &mut self,
        steps: Vec<RunStep>,
        replan: Option<(RunConfig, Option<Then>)>,
        then: Option<(RunConfig, Then)>,
        cx: &mut Context<Self>,
    ) {
        self.stop(cx);
        self.debug = None;
        self._debug_observer = None;
        self.steps = steps;
        self.at = 0;
        self.stopped.set(false);
        self.pending = false;
        self.replan = replan;
        self.then = then;
        self.clear_output();
        self.exit = None;
        self.error = None;
        self.start(cx);
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        match self.debug.clone() {
            Some(session) => session.update(cx, |s, cx| s.stop(cx)),
            None => self.stop_process(),
        }
    }

    /// Stops the tab's process, if it has one (not a debug session), and
    /// whatever was to start after it.
    pub fn stop_process(&self) {
        self.stopped.set(true);
        if let Some(run) = &self.run {
            run.kill();
        }
    }

    /// Hands the tab's process over as its window closes; nothing starts
    /// after it.
    pub fn take_run(&mut self) -> Option<Run> {
        self.stopped.set(true);
        self._pump = None;
        self.run.take()
    }

    /// The rows the tool shows: a process's command line, its start error
    /// and output; or a debug session's `output`.
    fn rows(&self, cx: &App) -> Vec<Row> {
        if let Some(session) = &self.debug {
            return session
                .read(cx)
                .output
                .iter()
                .map(|l| Row {
                    kind: l.kind,
                    text: l.text.clone(),
                    fix: None,
                    step: 0,
                    note: None,
                })
                .collect();
        }
        let mut rows = vec![Row {
            kind: RunLineKind::Command,
            text: self.steps[0].command.display.clone().into(),
            fix: None,
            step: 0,
            note: None,
        }];
        // Each step's command line opens its block: the rows under it are
        // that step's.
        let mut step = 0;
        rows.extend(self.lines.iter().map(|line| match line {
            OutLine::Command(text) => {
                step += 1;
                Row {
                    kind: RunLineKind::Command,
                    text: text.clone(),
                    fix: None,
                    step,
                    note: None,
                }
            }
            OutLine::Text(text, err) => Row {
                kind: if *err {
                    RunLineKind::Stderr
                } else {
                    RunLineKind::Stdout
                },
                text: text.clone(),
                fix: None,
                step,
                note: None,
            },
            OutLine::Fix(ix) => {
                let f = &self.fixes[*ix];
                Row {
                    kind: RunLineKind::Stdout,
                    text: fix_row_text(&f.fix.message, &f.state).into(),
                    fix: Some(*ix),
                    step,
                    note: None,
                }
            }
            OutLine::Note(text, failed) => Row {
                kind: RunLineKind::Stdout,
                text: text.clone(),
                fix: None,
                step,
                note: Some(*failed),
            },
        }));
        rows
    }

    fn clear_output(&mut self) {
        self.lines.clear();
        self.fixes.clear();
        self.seen_diagnostics.clear();
        self.compiler = None;
    }

    /// M12: what the compiler said in this run, each message with the
    /// folder its file names are under; `None` for a run that built
    /// nothing under JSON messages.
    pub fn compiler_messages(&self) -> Option<&[(PathBuf, cargo_messages::Diagnostic)]> {
        self.compiler.as_deref()
    }

    /// M9: a line of stdout under cargo's JSON messages: a diagnostic's
    /// text and its fixes' rows, nothing for cargo's other messages, the
    /// line itself for a program's own output.
    fn json_line(&mut self, line: String) {
        match cargo_messages::parse_line(&line) {
            CargoMessage::Compiler(m) => {
                let d = &m.diagnostic;
                let Some(rendered) = d.rendered.as_ref() else {
                    return;
                };
                if !self.seen_diagnostics.insert(rendered.clone()) {
                    return;
                }
                let text = cargo_messages::strip_ansi(rendered);
                for l in text.trim_end_matches('\n').split('\n') {
                    self.lines.push(OutLine::Text(l.to_string().into(), true));
                }
                let root = self
                    .roots
                    .entry(m.manifest_path.clone())
                    .or_insert_with(|| cargo_messages::workspace_root_of(&m.manifest_path))
                    .clone();
                if let Some(seen) = &mut self.compiler {
                    seen.push((root.clone(), d.clone()));
                }
                for fix in d.machine_applicable_fixes() {
                    self.lines.push(OutLine::Fix(self.fixes.len()));
                    self.fixes.push(OfferedFix {
                        fix,
                        root: root.clone(),
                        state: FixState::Offered,
                    });
                }
            }
            CargoMessage::Text(text) => self.lines.push(OutLine::Text(text.into(), false)),
            _ => {}
        }
    }

    /// M9: asks the workspace to apply fix `ix` (a click on its row).
    fn request_fix(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(f) = self.fixes.get_mut(ix) else {
            return;
        };
        if f.state != FixState::Offered {
            return;
        }
        f.state = FixState::Applying;
        let request = FixRequest {
            fix: f.fix.clone(),
            root: f.root.clone(),
            index: ix,
            view: cx.entity().downgrade(),
        };
        cx.emit(RunViewEvent::ApplyFix(request));
        cx.notify();
    }

    /// M9: `weep/run/apply-fix`: the first fix the output still offers.
    /// Whether there was one.
    pub fn apply_first_fix(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.fixes.iter().position(|f| f.state == FixState::Offered) else {
            return false;
        };
        self.request_fix(ix, cx);
        true
    }

    /// M9: the workspace's answer to [`RunViewEvent::ApplyFix`].
    pub fn fix_done(&mut self, index: usize, result: Result<(), String>, cx: &mut Context<Self>) {
        if let Some(f) = self.fixes.get_mut(index) {
            f.state = match result {
                Ok(()) => FixState::Applied,
                Err(why) => FixState::Refused(why),
            };
            cx.notify();
        }
    }

    /// M9: a fix row's colour: the link while offered.
    fn fix_color(&self, ix: usize, theme: &Theme) -> Hsla {
        match self.fixes.get(ix).map(|f| &f.state) {
            Some(FixState::Offered) => theme.link,
            Some(FixState::Applied) => theme.text_positive,
            Some(FixState::Refused(_)) => theme.text_dangerous,
            _ => theme.text_secondary,
        }
    }

    /// A row's colour: command lines in `text.secondary`, stderr in the
    /// terminal's ANSI red (batch 13: cargo's "Finished" measured (209, 73,
    /// 79), `terminal.ansiColors.foreground.ansiRed` as WEEP's own shots
    /// render it), the rest in `text.primary`. The chain's end row (WEEP's,
    /// an estimate): a failure's in `text.dangerous`, a stop's in
    /// `text.secondary`.
    fn row_color(kind: RunLineKind, note: Option<bool>, theme: &Theme) -> Hsla {
        match (note, kind) {
            (Some(true), _) => theme.text_dangerous,
            (Some(false), _) => theme.text_secondary,
            (None, RunLineKind::Command) => theme.text_secondary,
            (None, RunLineKind::Stdout) => theme.text_primary,
            (None, RunLineKind::Stderr) => theme.terminal_fg[1],
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = unbounded::<()>();
        let wake = move || {
            let _ = tx.unbounded_send(());
        };
        // M9: a cargo build prints its JSON messages, for the fixes. M11:
        // whose rows the step's type is, the language table says.
        let step = &self.steps[self.at];
        let mut command = step.command.clone();
        self.json = false;
        if let Some(tool) = crate::pack::build_tool_of_run_type(&step.kind) {
            if let Some(args) = (tool.with_messages)(&command.args) {
                command.args = args;
                self.json = true;
                self.compiler.get_or_insert_with(Vec::new);
            }
        }
        // M10: through the chosen toolchain, a dependency's step too.
        match Run::spawn(&command, wake) {
            Ok(run) => {
                self.run = Some(run);
                self._pump = Some(Self::pump(rx, cx));
            }
            Err(e) => {
                self.run = None;
                self._pump = None;
                self.lines
                    .push(OutLine::Text(format!("Could not start: {e}").into(), true));
                self.error = Some(e);
                self.ended(None, cx);
            }
        }
        cx.notify();
    }

    /// The step's process ended (or could not start): after an exit 0 the
    /// next step starts once this update is over, unless the tab is
    /// stopped by then; any other end ends the chain here.
    fn ended(&mut self, code: Option<i32>, cx: &mut Context<Self>) {
        self.exit = Some(code);
        cx.emit(RunViewEvent::Exited(code));
        if self.debug.is_some() {
            return;
        }
        let end = StepEnd::of(self.stopped.get(), self.error.is_none(), code);
        if next_step(self.at, self.chain_len(), end).is_none() {
            self.halt(end);
            return;
        }
        self.pending = true;
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = this.update(cx, |view, cx| view.advance(cx));
        });
    }

    /// The chain ended at its step `at` as `end`: when anything was left to
    /// start, a row says which step ended it, how, and what did not run;
    /// the tab's title and badge stay on that step.
    fn halt(&mut self, end: StepEnd) {
        self.pending = false;
        let mut not_run: Vec<&str> = self
            .steps
            .get(self.at + 1..)
            .unwrap_or_default()
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        let mut not_debugged = None;
        match &self.then {
            Some((config, Then::Debug)) => not_debugged = Some(config.name.as_str()),
            Some((config, Then::Tests)) => not_run.push(&config.name),
            None => {}
        }
        if let Some(text) = halt_note(&self.steps[self.at].name, end, &not_run, not_debugged) {
            let failed = end != StepEnd::Stopped;
            self.lines.push(OutLine::Note(text.into(), failed));
        }
        self.then = None;
        self.stopped.set(true);
    }

    /// Starts the chain's next step in this tab (its command line opening
    /// a block under the last one's output, as Fleet's tab showed it), or,
    /// past the last, asks for the session or the tests the dependencies
    /// were for; a
    /// stop meanwhile ends the chain.
    fn advance(&mut self, cx: &mut Context<Self>) {
        if !self.pending || self.run.as_ref().is_some_and(|r| !r.exited()) {
            return;
        }
        self.pending = false;
        if self.stopped.get() {
            self.halt(StepEnd::Stopped);
            cx.notify();
            return;
        }
        let next = self.at + 1;
        if next < self.steps.len() {
            self.at = next;
            self.exit = None;
            self.error = None;
            let line = self.steps[next].command.display.clone();
            self.lines.push(OutLine::Command(line.into()));
            self.start(cx);
        } else if let Some((config, then)) = self.then.take() {
            cx.emit(RunViewEvent::DependenciesDone(config, then));
        }
        cx.notify();
    }

    /// Drains the process's events whenever its threads wake the view.
    fn pump(mut rx: UnboundedReceiver<()>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                let go_on = this.update(cx, |view, cx| view.drain(cx));
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        })
    }

    fn drain(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(run) = &mut self.run else {
            return false;
        };
        let events = run.poll();
        if events.is_empty() {
            return true;
        }
        let mut go_on = true;
        for event in events {
            match event {
                Event::Line(line) if self.json => self.json_line(line),
                Event::Line(line) => self.lines.push(OutLine::Text(line.into(), false)),
                Event::Stderr(line) => self.lines.push(OutLine::Text(line.into(), true)),
                Event::Exited(code) => {
                    self.ended(code, cx);
                    go_on = false;
                }
            }
        }
        cx.notify();
        go_on
    }
}

/// An output line in rows of at most `cols` columns, as Fleet's run tool
/// wraps it (batch 13, debug-fleet-stopped: cargo's `    Finished `dev`
/// profile [unoptimized + debuginfo] target(s) in 0.08s` on a 65-column body
/// ends its first row at `in` and puts `0.08s` on the next at column 5).
/// The break is the editor's soft wrap's (`editor.rs` `wrap_points`): a
/// blank that crosses the limit starts the next row, else the row ends
/// after its last blank, else at the limit. Each row after the first starts
/// with the line's own leading blanks, the hanging indent: the 4 of cargo's
/// right-aligned verb plus the kept blank put `0.08s` at column 5 (a fixed
/// indent of 5 would read the same in that one line: an estimate). An
/// indent past half the row is dropped (estimate) so a row keeps room.
/// One column per char, a tab included (estimate: the output seen had none).
/// The tool lays out [`wrap_spans`], the same rows as parts of the line.
pub fn wrap_hanging(text: &str, cols: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    wrap_spans(text, cols)
        .into_iter()
        .map(|(pad, span)| {
            std::iter::repeat_n(' ', pad)
                .chain(chars[span].iter().copied())
                .collect()
        })
        .collect()
}

/// [`wrap_hanging`]'s rows as the blanks each starts with and the chars of
/// the line it shows after them.
fn wrap_spans(text: &str, cols: usize) -> Vec<(usize, Range<usize>)> {
    let cols = cols.max(1);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= cols {
        return vec![(0, 0..chars.len())];
    }
    let blank = |c: char| c == ' ' || c == '\t';
    let lead = chars.iter().take_while(|c| blank(**c)).count();
    let indent = if lead * 2 > cols { 0 } else { lead };
    let mut rows = Vec::new();
    let mut start = 0;
    let mut width = cols;
    loop {
        let row = |end: usize| (if start == 0 { 0 } else { indent }, start..end);
        if chars.len() - start <= width {
            rows.push(row(chars.len()));
            return rows;
        }
        let limit = start + width;
        // The first row's own indent is no place to break.
        let from = if start == 0 { lead.max(1) } else { start + 1 };
        let at = if blank(chars[limit]) {
            limit
        } else {
            match (from..limit).rev().find(|&i| blank(chars[i])) {
                Some(b) => b + 1,
                None => limit,
            }
        };
        rows.push(row(at));
        start = at;
        width = cols - indent;
    }
}

/// A shown row of the tool: a row of the output or a part of it when
/// wrapped, with the row's index among the tool's rows (`source`), and the
/// chars of the row it shows (`span`) after `pad` blanks.
struct Piece {
    kind: RunLineKind,
    text: SharedString,
    source: usize,
    pad: usize,
    span: Range<usize>,
    fix: Option<usize>,
    note: Option<bool>,
}

/// Whether `row` opens a block (a gap above it when it is not the first
/// row): a command line (a chain's next step, a debug session's adapter)
/// or the chain's end row, which stands where the next block would have.
fn block_starts(row: &Row) -> bool {
    row.kind == RunLineKind::Command || row.note.is_some()
}

/// A row's shown pieces: wrapped at `cols` when given, else whole.
fn pieces(source: usize, row: &Row, cols: Option<usize>) -> Vec<Piece> {
    let Some(cols) = cols else {
        return vec![Piece {
            kind: row.kind,
            text: row.text.clone(),
            source,
            pad: 0,
            span: 0..row.text.chars().count(),
            fix: row.fix,
            note: row.note,
        }];
    };
    let chars: Vec<char> = row.text.chars().collect();
    wrap_spans(&row.text, cols)
        .into_iter()
        .map(|(pad, span)| Piece {
            kind: row.kind,
            text: std::iter::repeat_n(' ', pad)
                .chain(chars[span.clone()].iter().copied())
                .collect::<String>()
                .into(),
            source,
            pad,
            span,
            fix: None,
            note: row.note,
        })
        .collect()
}

/// The parts of `links` (chars of a whole row) on a piece showing the
/// row's chars `span` after `pad` blanks: each as the piece's own chars
/// and the link's index, in order.
fn link_parts(links: &[Link], pad: usize, span: &Range<usize>) -> Vec<(Range<usize>, usize)> {
    links
        .iter()
        .enumerate()
        .filter_map(|(ix, link)| {
            let start = link.range.start.max(span.start);
            let end = link.range.end.min(span.end);
            (start < end).then(|| (pad + start - span.start..pad + end - span.start, ix))
        })
        .collect()
}

/// The columns of `width` px at `advance` px a column, half a pixel of
/// slack for layout's snapping to device pixels; `None` before the first
/// layout.
fn wrap_cols(width: f32, advance: f32) -> Option<usize> {
    (width > 0. && advance > 0.).then(|| (((width + 0.5) / advance).floor() as usize).max(1))
}

impl Render for RunView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let (font_size, line_height) = m.terminal_text(&cx.global::<AppSettings>().settings);
        let running = self.running(cx);
        let rows = self.rows(cx);
        self.refresh_links(&rows);
        let cell = |id: &'static str| {
            div()
                .id(id)
                .size(px(m.run_tool_button))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(m.button_radius))
                .cursor_pointer()
                .hover(|s| s.bg(theme.ghost_hovered))
        };
        // Batch 13: while the process runs, Stop (`icon.background.red`) and
        // Rerun share one 56 x 28 box at batch 11's place; Rerun alone after.
        let buttons = div()
            .absolute()
            .top(px(m.run_tool_button_top))
            .right(px(m.run_tool_button_right))
            .h(px(m.run_tool_button))
            .flex()
            .rounded(px(m.button_radius))
            .border_1()
            .border_color(theme.popup_border)
            .bg(theme.popup_bg)
            .when(running, |d| {
                d.child(
                    cell("run-stop")
                        .tooltip(Tooltip::text("Stop"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.stop(cx);
                            cx.notify();
                        }))
                        .child(icon("expui/run/stop", m.icon_size, theme.icon_red)),
                )
            })
            .child(
                cell("run-button")
                    .tooltip(Tooltip::text("Rerun"))
                    .on_click(cx.listener(|this, _, _, cx| this.restart(cx)))
                    .child(icon("expui/run/rerun", m.icon_size, theme.icon_primary)),
            );
        // The wrap width: the body inside its padding, in the mono font's
        // columns (batch 13: 512 px on a 528 island, 65 columns of 7.8).
        let advance = {
            let text = cx.text_system();
            let id = text.resolve_font(&gpui::font(theme.mono_font.clone()));
            text.advance(id, px(font_size), 'W')
                .map(|s| f32::from(s.width))
                .unwrap_or(font_size * 0.6)
        };
        let cols = wrap_cols(self.width.get() - 2. * m.run_tool_pad_x, advance);
        let measure = {
            let width = self.width.clone();
            gpui::canvas(
                move |bounds, window, _| {
                    let w = f32::from(bounds.size.width);
                    if (width.get() - w).abs() > 0.01 {
                        width.set(w);
                        skin::redraw(window);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let mut body: Vec<gpui::AnyElement> = Vec::new();
        let mut after_command = false;
        for (ix, row) in rows.into_iter().enumerate() {
            let command = row.kind == RunLineKind::Command;
            // The chain's end row stands where the next block would have:
            // the same gap above it (an estimate).
            if block_starts(&row) && ix > 0 {
                // A new block (batch 13: the adapter's command line 54 under
                // the build's last row; a `dependsOn` chain's next
                // configuration closer, as Fleet's chain tab).
                let gap = if self.debug.is_some() {
                    m.run_tool_block_gap
                } else {
                    m.run_tool_step_gap
                };
                body.push(div().h(px(gap)).flex_shrink_0().into_any_element());
            } else if !command && after_command {
                body.push(
                    div()
                        .h(px(m.run_tool_output_gap))
                        .flex_shrink_0()
                        .into_any_element(),
                );
            }
            after_command = command;
            // M9: a fix's row, cut at the padding, a click applying it.
            if let Some(fix) = row.fix {
                body.push(
                    self.fix_row(fix, row.text, &theme, cx)
                        .w_full()
                        .into_any_element(),
                );
                continue;
            }
            let color = Self::row_color(row.kind, row.note, &theme);
            // Each row cut at the body's right padding.
            for piece in pieces(ix, &row, cols.filter(|_| !command)) {
                let line = self
                    .line_element(&piece, &theme, cx)
                    .flex_shrink_0()
                    .w_full()
                    .overflow_hidden()
                    .text_color(color)
                    .whitespace_nowrap()
                    .into_any_element();
                body.push(line);
            }
        }
        // The output scrolls by Fleet's list keys while the tool has the
        // focus (the sweep: nothing moved it).
        let scroll = crate::list::scroll_handle(self.scroll.clone(), line_height);
        div()
            .id("run-tool")
            .key_context(crate::list::context("RunTool"))
            .track_focus(&self.focus_handle)
            .map(|d| crate::list::scroll_keys(d, None, scroll))
            .size_full()
            .relative()
            .overflow_hidden()
            .font_family(theme.mono_font.clone())
            .text_size(px(font_size))
            .line_height(px(line_height))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.set_link_mods(event.modifiers.secondary(cx), cx)
            }))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                this.set_link_mods(event.modifiers.secondary(cx), cx)
            }))
            .child(measure)
            .child(
                div()
                    .id("run-output")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(m.run_tool_pad_x))
                    .pt(px(m.run_tool_command_top))
                    .flex()
                    .flex_col()
                    .children(body),
            )
            .child(buttons)
            .into_any_element()
    }
}

impl RunView {
    /// M9: a fix's row in either skin: its text in [`RunView::fix_color`],
    /// clickable while the fix is offered.
    fn fix_row(
        &self,
        fix: usize,
        text: SharedString,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let offered = self
            .fixes
            .get(fix)
            .is_some_and(|f| f.state == FixState::Offered);
        div()
            .id(ElementId::NamedInteger("run-fix".into(), fix as u64))
            .flex_shrink_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(self.fix_color(fix, theme))
            .child(text)
            .when(offered, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme.ghost_hovered))
                    .tooltip(Tooltip::text("Apply the compiler's suggestion"))
                    .on_click(cx.listener(move |this, _, _, cx| this.request_fix(fix, cx)))
            })
    }

    /// The tool in the tui skin: row 1 is the command line in the secondary
    /// colour with `[ ▶ Rerun ] [ ■ Stop ]` at its right end, a rule with
    /// the state set in (`running`, `exit 0`), then the output on the grid.
    /// The scroll bars this view's lists set on its island's frame.
    pub fn tui_bars(&self) -> crate::skin::FrameBars {
        self.tui_bars.clone()
    }

    fn render_tui(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.tui_bars.clear();
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let cols = self.tui_grid.get().0;
        let running = self.running(cx);
        let debug_state = self.debug.as_ref().map(|s| s.read(cx).state.clone());
        let (state, state_color) = match (running, self.exit, &self.error) {
            (true, _, _) => ("running".to_string(), theme.text_secondary),
            // M8: a debug session's end.
            (false, _, _) if debug_state.is_some() => match debug_state {
                Some(crate::debugger::SessionState::Exited(Some(0))) => {
                    ("exit 0".to_string(), theme.text_positive)
                }
                Some(crate::debugger::SessionState::Exited(Some(code))) => {
                    (format!("exit {code}"), theme.text_dangerous)
                }
                Some(crate::debugger::SessionState::Failed(_)) => {
                    ("failed".to_string(), theme.text_dangerous)
                }
                _ => ("stopped".to_string(), theme.text_dangerous),
            },
            (_, _, Some(_)) => ("could not start".to_string(), theme.text_dangerous),
            (_, Some(Some(0)), _) => ("exit 0".to_string(), theme.text_positive),
            (_, Some(Some(code)), _) => (format!("exit {code}"), theme.text_dangerous),
            (_, Some(None), _) => ("killed".to_string(), theme.text_dangerous),
            (false, None, None) => (String::new(), theme.text_secondary),
        };
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        let rerun = skin::button("run-rerun", "▶ Rerun", false, &theme, cell)
            .when(running, |d| d.text_color(theme.text_disabled))
            .on_click(cx.listener(|this, _, _, cx| this.restart(cx)));
        let stop = skin::button("run-stop", "■ Stop", false, &theme, cell)
            .when(!running, |d| d.text_color(theme.text_disabled))
            .on_click(cx.listener(|this, _, _, cx| {
                this.stop(cx);
                cx.notify();
            }));
        // The first command line heads the tool; the rest of the rows (a
        // debug session's further command lines among them) run under the rule.
        let mut rows_all = self.rows(cx);
        self.refresh_links(&rows_all);
        // The rows' indices below count the first command line taken off.
        let skipped = usize::from(
            rows_all
                .first()
                .is_some_and(|r| r.kind == RunLineKind::Command),
        );
        let command_text = if rows_all
            .first()
            .is_some_and(|r| r.kind == RunLineKind::Command)
        {
            rows_all.remove(0).text
        } else {
            SharedString::default()
        };
        let command = div()
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_color(theme.text_secondary)
                    .child(command_text),
            )
            .child(gap())
            .child(rerun)
            .child(gap())
            .child(stop);
        // The output in whole rows under the command line and the rule.
        // Output wrapped on the grid's columns with the hanging indent, as
        // the Fleet skin wraps it; command lines cut at the frame.
        // Each piece keeps its row's index among all the rows, for the links.
        // A blank row opens each further block (a chain's next step, a
        // debug session's adapter) and the chain's end row: the tui form of
        // the Fleet skin's gap.
        let rows_all: Vec<Piece> = rows_all
            .iter()
            .enumerate()
            .flat_map(|(ix, row)| {
                let wrap = (row.kind != RunLineKind::Command && cols > 0 && row.fix.is_none())
                    .then_some(cols);
                let gap = (block_starts(row) && ix + skipped > 0).then(|| Piece {
                    kind: RunLineKind::Stdout,
                    text: SharedString::default(),
                    source: ix + skipped,
                    pad: 0,
                    span: 0..0,
                    fix: None,
                    note: None,
                });
                gap.into_iter().chain(pieces(ix + skipped, row, wrap))
            })
            .collect();
        let visible = self.tui_grid.get().1.saturating_sub(2);
        let total = rows_all.len();
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        let rows: Vec<gpui::AnyElement> = rows_all
            .iter()
            .skip(top)
            .take(visible)
            .map(|piece| {
                if let Some(fix) = piece.fix {
                    return self
                        .fix_row(fix, piece.text.clone(), &theme, cx)
                        .h(px(cell.h))
                        .into_any_element();
                }
                self.line_element(piece, &theme, cx)
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_color(Self::row_color(piece.kind, piece.note, &theme))
                    .whitespace_nowrap()
                    .into_any_element()
            })
            .collect();
        let output = tui_list(
            "run-output",
            &cx.entity(),
            |this: &mut RunView| &mut this.tui_scroll,
            top,
            total,
            cols,
            visible,
            div().flex().flex_col().children(rows).into_any_element(),
            cell,
            &self.tui_bars,
        );
        let entity = cx.entity();
        div()
            .id("run-tool")
            .key_context(crate::list::context("RunTool"))
            .track_focus(&self.focus_handle)
            .map(|d| {
                crate::list::scroll_keys(d, None, move |mv, _, cx| {
                    entity.update(cx, |this, cx| {
                        let top = this.tui_scroll.top;
                        this.tui_scroll.top = crate::list::rows_scrolled(top, total, visible, mv);
                        cx.notify();
                    })
                })
            })
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.set_link_mods(event.modifiers.secondary(cx), cx)
            }))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                this.set_link_mods(event.modifiers.secondary(cx), cx)
            }))
            .child(skin::measure(cell, &self.tui_grid))
            .child(command)
            .child(skin::section(
                cell,
                cols,
                if state.is_empty() {
                    Vec::new()
                } else {
                    vec![skin::title(state, state_color)]
                },
                theme.border,
                theme.island_background,
                m,
            ))
            .child(output)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_and_the_end_row_open_blocks() {
        let row = |kind, note| Row {
            kind,
            text: "x".into(),
            fix: None,
            step: 0,
            note,
        };
        assert!(block_starts(&row(RunLineKind::Command, None)));
        assert!(block_starts(&row(RunLineKind::Stdout, Some(true))));
        assert!(block_starts(&row(RunLineKind::Stdout, Some(false))));
        assert!(!block_starts(&row(RunLineKind::Stdout, None)));
        assert!(!block_starts(&row(RunLineKind::Stderr, None)));
    }

    /// Batch 13's line on Fleet's 65-column body: the row ends at `in`, the
    /// blank that crossed the limit starts the next row after cargo's
    /// 4-blank indent, so `0.08s` sits at column 5.
    #[test]
    fn cargos_finished_line_wraps_as_fleet_wrapped_it() {
        let line = "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.08s";
        let rows = wrap_hanging(line, 65);
        assert_eq!(
            rows,
            vec![
                "    Finished `dev` profile [unoptimized + debuginfo] target(s) in".to_string(),
                "     0.08s".to_string(),
            ]
        );
        assert_eq!(rows[1].find('0'), Some(5));
        // Wide enough: one row, untouched.
        assert_eq!(wrap_hanging(line, 71), vec![line.to_string()]);
    }

    #[test]
    fn rows_break_after_the_last_blank_and_keep_the_indent() {
        // No indent: the next row starts at column 0.
        assert_eq!(
            wrap_hanging("alpha beta gamma delta", 12),
            vec!["alpha beta ", "gamma delta"]
        );
        // Continuation rows are `cols - indent` wide after the indent.
        let rows = wrap_hanging("  aa bb cc dd ee ff", 8);
        assert_eq!(rows, vec!["  aa bb ", "  cc dd ", "  ee ff"]);
        assert!(rows.iter().all(|r| r.chars().count() <= 8));
        // A blank right at the limit starts the next row.
        assert_eq!(wrap_hanging("abcd efgh", 4), vec!["abcd", " efg", "h"]);
    }

    #[test]
    fn a_word_longer_than_the_row_is_cut_at_the_limit() {
        assert_eq!(
            wrap_hanging("0123456789abcdef", 6),
            vec!["012345", "6789ab", "cdef"]
        );
        // The first row's own indent is no place to break.
        assert_eq!(
            wrap_hanging("  0123456789", 6),
            vec!["  0123", "  4567", "  89"]
        );
    }

    #[test]
    fn an_indent_past_half_the_row_is_dropped() {
        assert_eq!(wrap_hanging("      abc def", 8), vec!["      ab", "c def"]);
        // One column: one char a row, never an empty one.
        assert_eq!(wrap_hanging("ab c", 1), vec!["a", "b", " ", "c"]);
        assert_eq!(wrap_hanging("", 10), vec![String::new()]);
    }

    #[test]
    fn a_link_wrapped_over_two_rows_is_a_part_on_each() {
        let link = |range: Range<usize>| Link {
            range,
            target: Target::Url(String::new()),
            kind: Kind::Underlined,
        };
        // "  --> src/main.rs:3:1 x" at 12 columns.
        let line = "  --> src/main.rs:3:1 x";
        let spans = wrap_spans(line, 12);
        assert_eq!(spans, vec![(0, 0..6), (2, 6..16), (2, 16..23)]);
        let links = [link(6..21)];
        assert_eq!(link_parts(&links, spans[0].0, &spans[0].1), vec![]);
        assert_eq!(
            link_parts(&links, spans[1].0, &spans[1].1),
            vec![(2..12, 0)]
        );
        assert_eq!(link_parts(&links, spans[2].0, &spans[2].1), vec![(2..7, 0)]);
        // Unwrapped: the link's own chars.
        assert_eq!(link_parts(&links, 0, &(0..23)), vec![(6..21, 0)]);
        let row = Row {
            kind: RunLineKind::Stdout,
            text: line.into(),
            fix: None,
            step: 0,
            note: None,
        };
        let shown: Vec<String> = pieces(4, &row, Some(12))
            .iter()
            .map(|p| p.text.to_string())
            .collect();
        assert_eq!(shown, wrap_hanging(line, 12));
    }

    #[test]
    fn the_wrap_width_in_columns() {
        // Batch 13: 512 px of body at 7.8 a column.
        assert_eq!(wrap_cols(512., 7.8), Some(65));
        // Half a pixel short of a column still counts it.
        assert_eq!(wrap_cols(7.8 * 10. - 0.4, 7.8), Some(10));
        assert_eq!(wrap_cols(0., 7.8), None);
        assert_eq!(wrap_cols(-16., 7.8), None);
    }
}
