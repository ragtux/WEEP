//! The web pack's step 2 (`docs/web/format.md`): a reformat as a list of
//! steps, one common mechanism with no language's name in it. Fleet runs
//! its "On reformat" tools (Prettier, ESLint, StyleLint, each by its mode
//! and glob) on `reformat-code`, and `editor.formatOnSave` reformats
//! before a save; so here `reformat-code` and a save with that key on run
//! the same steps (`weep_format::plan`): the language server's formatting
//! (unless a tool stands in for it), then each tool's row of
//! `weep_lang::formatters` that runs on the file, in the table's order,
//! each with a timeout, then, for a save, the write.
//!
//! - A command line tool (Prettier, Stylelint) gets the unsaved text and
//!   its answer becomes the smallest edits of it (`weep_format::edit`).
//! - A server's tool (ESLint) is its fix-all code action, applied as it
//!   arrives.
//! - The text changed meanwhile (the user typed): the steps left are
//!   dropped, a CLI tool still running is killed, and a save writes the
//!   text as it is.
//! - Autosave runs none of it: it writes as it is, as it did before
//!   (`workspace/closing.rs`). A reformat under a typing user on a timer's
//!   tick would move the text under the caret.
//! - A failure is said once per tool and file until that tool works on
//!   the file again; a tool the mode wants and nobody installed, once a
//!   workspace; under `Auto` an absent or unconfigured tool says nothing.

use super::*;
use gpui::WeakEntity;
use std::collections::VecDeque;
use std::time::Duration;
use weep_format::{FailureKind, Found, Glob, Lookup, Notices, Outcome, Step};
use weep_lang::formatters::{Formatter, Mode, Runs, FORMATTERS};

/// How long a step may take before the reformat goes on without it
/// (estimate; Prettier answered in about 130 ms on this machine, Stylelint
/// in about 300 ms, `docs/web/format.md`).
const STEP_TIMEOUT: Duration = Duration::from_secs(5);
/// A command line step times out by itself after [`STEP_TIMEOUT`] and says
/// so; the app's own timer for it waits this much longer, for a run that
/// could not end (estimate).
const CLI_GRACE: Duration = Duration::from_secs(1);

/// What a reformat is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    /// `reformat-code`, on the selection's chars when there is one.
    Reformat(Option<Range<usize>>),
    /// A save: the document is written once the steps are done.
    Save,
}

/// A planned step, with the tool found for it.
#[derive(Clone, Debug)]
struct Planned {
    step: Step,
    found: Option<Found>,
}

/// One reformat under way.
struct Run {
    serial: u64,
    /// The step under way, counted from 1: an answer of an earlier one, or
    /// one after its timeout, is dropped.
    step: usize,
    steps: VecDeque<Planned>,
    purpose: Purpose,
    /// A save this run took the place of (`reformat-code` while a save's
    /// steps ran): written once the steps are done, as the save would have.
    then_save: bool,
    editor: WeakEntity<EditorView>,
    path: PathBuf,
    /// Kills the command line tool running for the step.
    cancel: Option<weep_format::Cancel>,
}

impl Run {
    /// Whether the document is written once the steps are done.
    fn saves(&self) -> bool {
        self.purpose == Purpose::Save || self.then_save
    }
}

/// The reformats under way and what was said.
#[derive(Default)]
pub(super) struct FormatState {
    notices: Notices,
    /// By document: a new reformat of it takes the place of the last.
    running: HashMap<EntityId, Run>,
    serial: u64,
    /// The workspace holds a file some tool's row runs on by its default
    /// glob (from the file index): the "On reformat" settings rows show.
    present: bool,
}

/// What a row's settings say for a file.
struct RowSettings {
    mode: Mode,
    glob: Option<Glob>,
    specific: Option<String>,
}

fn row_settings(row: &Formatter, settings: &weep_settings::Settings) -> RowSettings {
    let mode = settings
        .str(row.mode_key)
        .and_then(Mode::parse)
        .unwrap_or(row.mode_default);
    let glob = Glob::new(settings.str(row.glob_key).unwrap_or(row.glob_default));
    let specific = row
        .binary_key
        .and_then(|k| settings.str(k))
        .map(str::to_string);
    RowSettings {
        mode,
        glob,
        specific,
    }
}

impl Workspace {
    /// The file index was built again: whether the tools' settings rows
    /// show (rule 4 of admission).
    pub(in crate::workspace) fn formatting_indexed(&mut self) {
        let entries = self.file_index.entries().iter().map(String::as_str);
        self.smart.format.present = weep_format::present(entries);
    }

    /// Whether the "On reformat" settings rows show here.
    pub(in crate::workspace) fn formatting_present(&self) -> bool {
        self.smart.format.present
    }

    /// `reformat-code`, and a save with `editor.formatOnSave` on: the
    /// steps for the editor's file, then, for a save, the write.
    pub(super) fn reformat(
        &mut self,
        editor: &Entity<EditorView>,
        purpose: Purpose,
        cx: &mut Context<Self>,
    ) {
        let document = editor.read(cx).document.entity_id();
        let mut then_save = false;
        if let Some(old) = self.smart.format.running.remove(&document) {
            then_save = old.saves();
            if let Some(cancel) = old.cancel {
                cancel.cancel();
            }
        }
        let saves = then_save || purpose == Purpose::Save;
        // Nothing to run: a save asked for now writes now, as it always
        // did; one carried over from a run replaced goes by the dialogs' rule.
        let at_once = |this: &mut Self, cx: &mut Context<Self>| {
            if purpose == Purpose::Save {
                this.write_editor(editor, cx);
            } else {
                this.reformat_done(editor, saves, cx);
            }
        };
        let Some(path) = editor.read(cx).path(cx) else {
            at_once(self, cx);
            return;
        };
        let range = match &purpose {
            Purpose::Reformat(range) => range.clone().filter(|r| !r.is_empty()),
            Purpose::Save => None,
        };
        let steps = self.format_steps(&path, range.is_some(), cx);
        if steps.is_empty() {
            at_once(self, cx);
            return;
        }
        self.smart.format.serial += 1;
        let run = Run {
            serial: self.smart.format.serial,
            step: 0,
            steps: steps.into(),
            purpose,
            then_save,
            editor: editor.downgrade(),
            path,
            cancel: None,
        };
        self.smart.format.running.insert(document, run);
        self.format_next(document, cx);
    }

    /// The steps for `path`: what each row's settings and the project say.
    fn format_steps(&mut self, path: &Path, range: bool, cx: &mut Context<Self>) -> Vec<Planned> {
        let settings = crate::settings::for_path(cx, path).clone();
        let mut found: HashMap<&'static str, Found> = HashMap::new();
        let mut runs: Vec<&'static str> = Vec::new();
        for row in FORMATTERS {
            let s = row_settings(row, &settings);
            if s.mode == Mode::Disabled || !s.glob.is_some_and(|g| g.matches(&self.root, path)) {
                continue;
            }
            match &row.runs {
                Runs::Cli(cli) => {
                    match weep_format::find(cli, path, s.specific.as_deref(), s.mode) {
                        Lookup::Found(f) => {
                            found.insert(row.id, f);
                            runs.push(row.id);
                        }
                        Lookup::Missing => self.formatter_missing(row, cx),
                        Lookup::NotHere => {}
                    }
                }
                Runs::Server { server, .. } => {
                    if self.fixing_server(path, server).is_some() {
                        runs.push(row.id);
                    }
                }
            }
        }
        let server = self.serving(path, method::<Formatting>()).is_some();
        weep_format::plan(|row| runs.contains(&row.id), server, range)
            .into_iter()
            .map(|step| Planned {
                found: match step {
                    Step::Tool(row) => found.get(row.id).cloned(),
                    Step::Server => None,
                },
                step,
            })
            .collect()
    }

    /// The running, ready server of the row `server` on `path`.
    fn fixing_server(&self, path: &Path, server: &str) -> Option<usize> {
        let on = self.servers_on(path);
        on.into_iter().find(|&ix| {
            let s = &self.smart.servers[ix];
            s.row.id == server && s.ready
        })
    }

    /// A tool the mode wants that is nowhere: said once a workspace, with
    /// the line that installs it.
    fn formatter_missing(&mut self, row: &'static Formatter, cx: &mut Context<Self>) {
        if !self.smart.format.notices.missing(row.id) {
            return;
        }
        let mut text = format!(
            "{} is set to run (\"{}\": \"Enabled\") and was not found in the project, at the path set or on PATH",
            row.name, row.mode_key
        );
        if let Some(install) = &row.install {
            text.push_str(&format!("\nInstall it with: {}", install.line));
        }
        self.notify(
            Level::Warning,
            format!("{} not found", row.name),
            Some(text),
            cx,
        );
    }

    /// Whether the run of `document` is still `serial` at `step`.
    fn format_current(&self, document: EntityId, serial: u64, step: usize) -> bool {
        self.smart
            .format
            .running
            .get(&document)
            .is_some_and(|r| r.serial == serial && r.step == step)
    }

    /// Whether an answer for a save may still be used (the closing
    /// dialogs' rule, `FormatReply`); a reformat's always may while its
    /// editor is open. A save that may not is dropped here (an owed one is
    /// written when its dialog lets it go, as it is).
    fn format_may_go_on(&mut self, document: EntityId, cx: &mut Context<Self>) -> bool {
        let Some(run) = self.smart.format.running.get(&document) else {
            return false;
        };
        let alive = run.editor.upgrade().is_some();
        let go = alive
            && match run.purpose {
                Purpose::Save => self.format_arrived(document, cx) == FormatReply::Save,
                Purpose::Reformat(_) => true,
            };
        if !go {
            self.smart.format.running.remove(&document);
        }
        go
    }

    /// Starts the next step of `document`'s reformat, or ends it.
    fn format_next(&mut self, document: EntityId, cx: &mut Context<Self>) {
        let Some(run) = self.smart.format.running.get_mut(&document) else {
            return;
        };
        run.cancel = None;
        let Some(planned) = run.steps.pop_front() else {
            let run = self.smart.format.running.remove(&document).unwrap();
            if let Some(editor) = run.editor.upgrade() {
                self.reformat_done(&editor, run.saves(), cx);
            }
            return;
        };
        run.step += 1;
        let (serial, step) = (run.serial, run.step);
        let Some(editor) = run.editor.upgrade() else {
            self.smart.format.running.remove(&document);
            return;
        };
        let range = match &run.purpose {
            Purpose::Reformat(range) => range.clone().filter(|r| !r.is_empty()),
            Purpose::Save => None,
        };
        let path = run.path.clone();
        match planned.step {
            Step::Server => {
                let started = self.format_editor(
                    &editor,
                    move |this, cx| {
                        this.format_current(document, serial, step)
                            && this.format_may_go_on(document, cx)
                    },
                    move |this, cx| {
                        if this.format_current(document, serial, step) {
                            this.format_next(document, cx);
                        }
                    },
                    cx,
                );
                if !started {
                    self.format_next(document, cx);
                    return;
                }
                self.format_timeout(document, serial, step, None, STEP_TIMEOUT, cx);
            }
            Step::Tool(row) => match &row.runs {
                Runs::Cli(cli) => {
                    let Some(found) = planned.found else {
                        self.format_next(document, cx);
                        return;
                    };
                    self.format_cli(
                        &editor,
                        document,
                        (serial, step),
                        row,
                        cli,
                        found,
                        range,
                        cx,
                    );
                }
                Runs::Server { server, kind } => {
                    self.format_fix_all(&editor, document, (serial, step), &path, server, kind, cx);
                }
            },
        }
    }

    /// A step that has not answered in `after` is left behind; a command
    /// line tool still running is killed.
    fn format_timeout(
        &mut self,
        document: EntityId,
        serial: u64,
        step: usize,
        name: Option<&'static str>,
        after: Duration,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |this, cx| {
                if !this.format_current(document, serial, step) {
                    return;
                }
                if let Some(name) = name {
                    eprintln!("weep: {name}: no answer in {} ms", after.as_millis());
                }
                if let Some(cancel) = this
                    .smart
                    .format
                    .running
                    .get_mut(&document)
                    .and_then(|r| r.cancel.take())
                {
                    cancel.cancel();
                }
                this.format_next(document, cx);
            });
        })
        .detach();
    }

    /// A command line tool's step: the text on its standard input, its
    /// answer as the smallest edits.
    #[allow(clippy::too_many_arguments)]
    fn format_cli(
        &mut self,
        editor: &Entity<EditorView>,
        document: EntityId,
        (serial, step): (u64, usize),
        row: &'static Formatter,
        cli: &'static weep_lang::formatters::Cli,
        found: Found,
        range: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = editor.read(cx).path(cx) else {
            self.format_next(document, cx);
            return;
        };
        let (text, version) = {
            let doc = editor.read(cx).document.read(cx);
            (doc.buffer.text(), doc.buffer.version())
        };
        // The workspace's Node.js (chosen or pinned), with its `PATH`.
        let runtime = weep_format::node_runtime(&self.root);
        let (node, env) = match runtime {
            Some(r) => (Some(r.node), r.env),
            None => (None, Vec::new()),
        };
        let Some(request) =
            weep_format::Request::new(cli, &found, node, &path, text.clone(), range, STEP_TIMEOUT)
                .map(|r| r.with_env(env))
        else {
            // A script, and no `node` to run it.
            if self.smart.format.notices.missing("node") {
                let message = format!(
                    "{} is a Node.js script, and no node program was found on PATH",
                    row.name
                );
                self.notify(Level::Warning, "Node.js not found", Some(message), cx);
            }
            self.format_next(document, cx);
            return;
        };
        let cancel = weep_format::Cancel::default();
        if let Some(run) = self.smart.format.running.get_mut(&document) {
            run.cancel = Some(cancel.clone());
        }
        let work = cx.background_spawn(async move {
            let outcome = weep_format::run::run(&request, &cancel);
            // The buffer is LF: a CRLF answer becomes the file's ending,
            // not carriage returns in the text.
            let (edits, crlf) = match &outcome {
                Outcome::Text(new) => {
                    let (new, crlf) = weep_format::tool_text(new);
                    (weep_format::minimal_edits(&text, &new), crlf)
                }
                _ => (Vec::new(), false),
            };
            (outcome, edits, crlf)
        });
        self.format_timeout(
            document,
            serial,
            step,
            Some(row.name),
            STEP_TIMEOUT + CLI_GRACE,
            cx,
        );
        let editor = editor.downgrade();
        cx.spawn(async move |this, cx| {
            let (outcome, edits, crlf) = work.await;
            let _ = this.update(cx, |this, cx| {
                if !this.format_current(document, serial, step)
                    || !this.format_may_go_on(document, cx)
                {
                    return;
                }
                let Some(editor) = editor.upgrade() else {
                    return;
                };
                let now = editor.read(cx).document.read(cx).buffer.version();
                if now != version {
                    // Typed meanwhile: the rest is dropped, a save writes.
                    if let Some(run) = this.smart.format.running.get_mut(&document) {
                        run.steps.clear();
                    }
                    this.format_next(document, cx);
                    return;
                }
                this.format_outcome(row, &path, outcome, cx);
                if !edits.is_empty() {
                    editor.update(cx, |e, cx| e.replace_ranges_in_place(edits, cx));
                }
                if crlf {
                    editor.update(cx, |e, cx| e.set_crlf(true, cx));
                }
                this.format_next(document, cx);
            });
        })
        .detach();
    }

    /// What a command line tool's outcome says to the user: a failure
    /// once, until the tool works on the file again.
    fn format_outcome(
        &mut self,
        row: &'static Formatter,
        path: &Path,
        outcome: Outcome,
        cx: &mut Context<Self>,
    ) {
        let failure = match outcome {
            Outcome::Text(_) | Outcome::Unchanged => {
                self.smart.format.notices.succeeded(row.id, path);
                return;
            }
            Outcome::Failed(failure) => failure,
        };
        let quiet = match failure.kind {
            FailureKind::Cancelled => true,
            // The project has not set it up: `Auto` asks nothing more.
            FailureKind::Unconfigured => {
                let settings = crate::settings::for_path(cx, path);
                row_settings(row, settings).mode == Mode::Auto
            }
            _ => false,
        };
        if quiet {
            return;
        }
        eprintln!("weep: {}: {}", row.name, failure.message);
        if !self.smart.format.notices.failed(row.id, path) {
            return;
        }
        let file = relative_display(&self.root, path);
        let what = match failure.kind {
            FailureKind::NotStarted => format!("{} could not be started", row.name),
            FailureKind::TimedOut => format!("{} did not answer in time", row.name),
            _ => format!("{} could not format {file}", row.name),
        };
        let message = if failure.message.is_empty() {
            what
        } else {
            format!("{what}\n{}", failure.message)
        };
        self.notify(Level::Warning, row.name, Some(message), cx);
    }

    /// A server tool's step: its fix-all code action for the whole text,
    /// applied as it arrives.
    #[allow(clippy::too_many_arguments)]
    fn format_fix_all(
        &mut self,
        editor: &Entity<EditorView>,
        document: EntityId,
        (serial, step): (u64, usize),
        path: &Path,
        server: &'static str,
        kind: &'static str,
        cx: &mut Context<Self>,
    ) {
        let doc = editor.read(cx).document.clone();
        self.smart_document_changed(&doc, cx);
        let located = self
            .fixing_server(path, server)
            .and_then(|ix| self.locate_at(ix, editor, Some(0), cx));
        let Some(located) = located else {
            self.format_next(document, cx);
            return;
        };
        let ix = located.server;
        let enc = self.encoding_of(ix);
        let end = {
            let doc = doc.read(cx);
            sent(&doc.buffer, doc.buffer.len_chars(), enc)
        };
        let asked = self.smart.versions.moment();
        let path = path.to_path_buf();
        self.request::<CodeActionRequest>(
            ix,
            lsp::CodeActionParams {
                text_document: lsp::TextDocumentIdentifier { uri: located.uri },
                range: lsp::Range {
                    start: lsp::Position::new(0, 0),
                    end,
                },
                context: lsp::CodeActionContext {
                    diagnostics: Vec::new(),
                    only: Some(vec![lsp::CodeActionKind::from(kind.to_string())]),
                    trigger_kind: Some(lsp::CodeActionTriggerKind::AUTOMATIC),
                },
                work_done_progress_params: no_progress(),
                partial_result_params: Default::default(),
            },
            move |this, result, cx| {
                if !this.format_current(document, serial, step)
                    || !this.format_may_go_on(document, cx)
                {
                    return;
                }
                let actions = result
                    .ok()
                    .and_then(|v| serde_json::from_value::<Option<lsp::CodeActionResponse>>(v).ok())
                    .flatten()
                    .unwrap_or_default();
                let edit = actions.into_iter().find_map(|a| match a {
                    lsp::CodeActionOrCommand::CodeAction(a)
                        if a.kind.as_ref().is_some_and(|k| k.as_str() == kind) =>
                    {
                        a.edit
                    }
                    _ => None,
                });
                if let Some(edit) = edit {
                    let source = Source::Answer(&asked);
                    let row = weep_lang::formatters::FORMATTERS
                        .iter()
                        .find(|f| matches!(f.runs, Runs::Server { server: s, .. } if s == server));
                    match this.try_workspace_edit(ix, &edit, source, cx) {
                        Ok(()) => {
                            if let Some(row) = row {
                                this.smart.format.notices.succeeded(row.id, &path);
                            }
                        }
                        Err(reason) => {
                            eprintln!("weep: {server}: {reason}");
                            // Typed meanwhile, as a CLI step's: the rest is dropped.
                            if let Some(run) = this.smart.format.running.get_mut(&document) {
                                run.steps.clear();
                            }
                        }
                    }
                }
                this.format_next(document, cx);
            },
        );
        self.format_timeout(document, serial, step, Some(server), STEP_TIMEOUT, cx);
    }

    /// The steps are done (answered, timed out or dropped): a save writes,
    /// by the closing dialogs' rule as an answer's step goes on by it: not
    /// while a "Save changes?" dialog asks about the document (the save is
    /// owed and written by the answer), nor once its tabs are closed or its
    /// edits discarded.
    fn reformat_done(&mut self, editor: &Entity<EditorView>, save: bool, cx: &mut Context<Self>) {
        if !save {
            return;
        }
        let document = editor.read(cx).document.entity_id();
        if self.format_arrived(document, cx) == FormatReply::Save {
            self.write_editor(editor, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(json: serde_json::Value) -> weep_settings::Settings {
        weep_settings::Settings::parse(&json.to_string()).unwrap()
    }

    #[test]
    fn a_rows_settings_are_fleets_keys_with_its_defaults() {
        let prettier = weep_lang::formatters::formatter("prettier").unwrap();
        let eslint = weep_lang::formatters::formatter("eslint").unwrap();
        let none = settings(serde_json::json!({}));
        // WEEP's default for Prettier is Auto (decision 5); ESLint's is Fleet's.
        assert_eq!(row_settings(prettier, &none).mode, Mode::Auto);
        assert_eq!(row_settings(eslint, &none).mode, Mode::Auto);
        let root = Path::new("/w");
        let glob = row_settings(prettier, &none).glob.unwrap();
        assert!(glob.matches(root, Path::new("/w/src/a.tsx")));
        assert!(!glob.matches(root, Path::new("/w/a.css")));
        let set = settings(serde_json::json!({
            "prettier.mode": "Disabled",
            "prettier.applicableFilesGlob": "**/*.{ts,css}",
            "prettier.specificBinary": "/opt/prettier",
        }));
        let s = row_settings(prettier, &set);
        assert_eq!(s.mode, Mode::Disabled);
        assert!(s.glob.unwrap().matches(root, Path::new("/w/a.css")));
        assert_eq!(s.specific.as_deref(), Some("/opt/prettier"));
        // A value Fleet does not have leaves the default.
        let odd = settings(serde_json::json!({"prettier.mode": "Sometimes"}));
        assert_eq!(row_settings(prettier, &odd).mode, Mode::Auto);
    }
}
