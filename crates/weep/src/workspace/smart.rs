//! Smart Mode in the workspace (M7): the language servers behind the
//! toolbar's lightning, fed the open documents and asked on the editors'
//! behalf. Which servers run on a file is the language table's (M11,
//! `weep_lang`): each of its language's rows, started once per root
//! (`weep_lang::Server::root`). A file may have several: every one is told
//! its text, a request goes to the first that answers its method
//! ([`Workspace::serving`]), and their diagnostics and code actions are
//! laid together, as are the usages they find (the web pack's step 7). The servers' answers arrive
//! through a wake channel and [`Workspace::drain_servers`], as a run
//! configuration's output does; each request carries a reply closure that
//! runs with the answer.
//!
//! What runs here: `completion` and `smart-completion`,
//! `show-parameter-info`, `show-documentation`, `go-to-declaration`,
//! `go-to-type-declaration`, `find-usages`, `rename`, `quick-fixes`,
//! `apply-primary-quick-fix`, `reformat-code` and `editor.formatOnSave`,
//! `optimize-imports`, `back` and `forward`; the diagnostics as the
//! documents' problems and the semantic tokens as their highlighting
//! (`editor.semanticHighlighting`).

pub(super) mod flycheck; // M9: the linter's state and control
pub(super) mod hierarchy; // M9: call hierarchy
pub(super) mod marks; // M9: gutter marks, related spans, macro expansion
pub(super) mod runnables;

use super::closing::FormatReply;
use super::*;
use crate::document::{DocumentEvent, Lens, Problem, SemanticSpan, Severity};
use crate::editor::smart::{Candidate, Fix};
use crate::list_popup::{ListPopup, ListPopupEvent, ListRow};
use crate::menu::MenuEntry;
use crate::notifications::Level;
use crate::toolbar::SmartIndicator;
use futures::channel::mpsc::unbounded;
use futures::StreamExt;
use gpui::{AnyElement, Task};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use weep_lsp::client::no_progress;
use weep_lsp::edits::LineIndex;
use weep_lsp::lsp_types as lsp;
use weep_lsp::lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument,
};
use weep_lsp::lsp_types::request::{
    CodeActionRequest, CodeActionResolveRequest, CodeLensRequest, CodeLensResolve,
    Completion as CompletionRequest, ExecuteCommand, Formatting, GotoDefinition,
    GotoTypeDefinition, HoverRequest, PrepareRenameRequest, References, Rename,
    ResolveCompletionItem, SemanticTokensFullRequest, SignatureHelpRequest,
};
use weep_lsp::stale::{is_stale, FileState, Moment, Sent, Source, Versions};
use weep_lsp::sync::{content_change, incremental};
use weep_lsp::{Client, Encoding, Event, RequestId, ResponseError, Rewrite};

mod format; // the web pack's step 2: a reformat's steps, before a save too
mod frameworks; // the web pack's step 7: markers, plugins, the relay, files told of
pub(in crate::workspace) use frameworks::index_languages;
mod inlay;
mod install; // M11: a missing server, and its install on a click
mod markup; // the web pack: schemas, colours, links
mod rename;

type Reply = Box<dyn FnOnce(&mut Workspace, Result<Value, ResponseError>, &mut Context<Workspace>)>;

/// The web pack's step 7: what [`Workspace::ask_in_turn`] hands the
/// answer to, with where it was asked.
type TurnReply =
    Box<dyn FnOnce(&mut Workspace, Located, Result<Value, ResponseError>, &mut Context<Workspace>)>;

/// The web pack's step 7: what [`Workspace::ask_in_turn`] asks each
/// server, made from where it is asked.
type TurnParams<R> = Rc<dyn Fn(&Located) -> <R as lsp::request::Request>::Params>;

/// Whether a server's answer says nothing: `null`, an empty list, a hover
/// without text.
fn answer_is_empty(answer: &Value) -> bool {
    match answer {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::String(text) => text.trim().is_empty(),
        Value::Object(o) => o.get("contents").is_some_and(|c| match c {
            Value::Object(m) => m.get("value").is_none_or(answer_is_empty),
            other => answer_is_empty(other),
        }),
        _ => false,
    }
}

/// A request in flight.
struct Pending {
    /// The document it asked about (its URI), when its params name one.
    about: Option<String>,
    formatting: bool,
    /// The document has another path now: the answer counts as an error.
    moved: bool,
    /// When it was sent, for a command: its `workspace/applyEdit`s come
    /// before its answer.
    command: Option<Moment>,
    /// Answered with an error when the server is gone
    /// ([`replies_when_gone`]): something waits for it.
    when_gone: bool,
    reply: Reply,
}

/// The requests something waits on, answered with an error when their
/// server is gone: a save on its formatting, several servers' answers
/// gathered on each of theirs (`Gather`, `Patient`).
const ANSWERED_WHEN_GONE: [&str; 4] = [
    <Formatting as lsp::request::Request>::METHOD,
    <References as lsp::request::Request>::METHOD,
    <CompletionRequest as lsp::request::Request>::METHOD,
    <CodeActionRequest as lsp::request::Request>::METHOD,
];

impl Pending {
    fn new(method: &str, params: &Value, reply: Reply) -> Pending {
        let uri = params.get("textDocument").and_then(|d| d.get("uri"));
        Pending {
            about: uri.and_then(Value::as_str).map(str::to_string),
            formatting: method == <Formatting as lsp::request::Request>::METHOD,
            moved: false,
            command: None,
            when_gone: ANSWERED_WHEN_GONE.contains(&method),
            reply,
        }
    }

    /// A request relayed for another server (`smart/frameworks.rs`), which
    /// waits for its answer: answered (`null`) also when this one is gone.
    fn relayed(method: &str, params: &Value, reply: Reply) -> Pending {
        Pending {
            when_gone: true,
            ..Pending::new(method, params, reply)
        }
    }

    /// The document at `uri` moved; whether to go on waiting for the answer.
    /// Only for formatting, without using it: a save may wait for it.
    fn keep_after_move(&mut self, uri: &str) -> bool {
        if self.about.as_deref() != Some(uri) {
            return true;
        }
        self.moved = true;
        self.formatting
    }
}

/// The replies of a server that is gone to the requests something waits
/// on (`Pending::when_gone`), in the order they were sent: a save may wait
/// for its formatting, a relaying server for its answer, gathered answers
/// for each server's. The others are dropped.
fn replies_when_gone(pending: HashMap<RequestId, Pending>) -> Vec<(RequestId, Reply)> {
    let waited = pending.into_iter().filter(|(_, p)| p.when_gone);
    let mut replies: Vec<_> = waited.map(|(id, p)| (id, p.reply)).collect();
    replies.sort_by_key(|(id, _)| *id);
    replies
}

/// When the first of the commands in flight was sent: `workspace/applyEdit`
/// does not say whose edit it is.
fn command_in_flight(pending: &HashMap<RequestId, Pending>) -> Option<&Moment> {
    let commands = pending
        .iter()
        .filter_map(|(id, p)| Some((id, p.command.as_ref()?)));
    commands.min_by_key(|(id, _)| **id).map(|(_, sent)| sent)
}

/// The edits of a formatting answer for the text at buffer version `asked`,
/// with the text at `now`: none when it has changed since, nor for an error.
fn formatting_edits(
    answer: Result<Value, ResponseError>,
    asked: u64,
    now: u64,
) -> Vec<lsp::TextEdit> {
    if asked != now {
        return Vec::new();
    }
    answer
        .ok()
        .and_then(|v| serde_json::from_value::<Option<Vec<lsp::TextEdit>>>(v).ok())
        .flatten()
        .unwrap_or_default()
}

/// A char offset in an open document as the position to send its server,
/// which has the same text.
fn sent(buffer: &weep_text::Buffer, offset: usize, enc: Encoding) -> lsp::Position {
    weep_lsp::position_of(&buffer.text(), offset, enc)
}

/// A server's range in an open document, as char offsets.
fn received(buffer: &weep_text::Buffer, range: lsp::Range, enc: Encoding) -> Range<usize> {
    LineIndex::new(&buffer.text()).range(range, enc)
}

/// A server's range in `text`, as char offsets, and its first line.
fn target_in(text: &str, range: lsp::Range, enc: Encoding) -> (Range<usize>, String) {
    let index = LineIndex::new(text);
    let line = index.line(range.start.line as usize).unwrap_or("");
    (index.range(range, enc), line.trim().to_string())
}

/// A target in a file that is not open, whose contents are `text`: its
/// range in the text as opening the file will hold it, and its line.
fn closed_target(text: &str, range: lsp::Range, enc: Encoding) -> (Range<usize>, String) {
    target_in(&weep_text::normalise_endings(text), range, enc)
}

/// What the server was last told about a document: the version number
/// sent (see `weep_lsp::stale`; `opened` is `didOpen`'s) and the text it
/// holds, which positions in its answers refer to.
struct Synced {
    opened: i32,
    version: i32,
    buffer_version: u64,
    text: String,
}

impl Synced {
    /// The `didChange` that gives the server `text`, which this then says
    /// it has: a range in the encoding of an `incremental` server, else the
    /// whole text. None, with nothing changed, when the server has that
    /// version of the buffer or there is no `uri` to send it for.
    fn change(
        &mut self,
        uri: Option<lsp::Url>,
        text: String,
        buffer_version: u64,
        incremental: Option<Encoding>,
        versions: &mut Versions,
    ) -> Option<lsp::DidChangeTextDocumentParams> {
        if self.buffer_version == buffer_version {
            return None;
        }
        let uri = uri?;
        let encoding = incremental.unwrap_or_default();
        let change = content_change(&self.text, &text, incremental.is_some(), encoding);
        self.version = versions.advance();
        self.buffer_version = buffer_version;
        self.text = text;
        Some(lsp::DidChangeTextDocumentParams {
            text_document: lsp::VersionedTextDocumentIdentifier {
                uri,
                version: self.version,
            },
            content_changes: vec![change],
        })
    }
}

pub(super) struct Server {
    client: Client,
    /// M11: the language table's row, and the folder it was started in.
    row: &'static weep_lang::Server,
    root: PathBuf,
    /// The process has ended. The entry keeps its place until the servers
    /// are stopped, so an index a reply holds names the same server.
    exited: bool,
    ready: bool,
    error: Option<String>,
    /// Progress in flight: token, title, message, percentage.
    progress: Vec<(String, String, Option<String>, Option<u32>)>,
    log: VecDeque<String>,
    open: HashMap<PathBuf, Synced>,
    /// What the server last published by itself for each file it named
    /// problems in ([`keep_published`]): a file opened later is shown
    /// them, since a server publishes again only when its list changes.
    published: HashMap<PathBuf, Vec<lsp::Diagnostic>>,
    pending: HashMap<RequestId, Pending>,
    /// The web pack's step 7: for a TypeScript server that loads plugins,
    /// where in its settings they go and those it was given
    /// (`smart/frameworks.rs`).
    plugins: Option<(&'static str, Value)>,
    /// The web pack's step 7: stopped because its reason went away
    /// (`smart/frameworks.rs`): `exited` for everything else, still polled
    /// until its process ends so `exit` follows `shutdown`'s answer.
    stopping: bool,
    _pump: Task<()>,
}

/// Keeps what a server published by itself for `path`: the list replaces
/// its last one there, and an empty one takes it away, as the server
/// means it.
fn keep_published(
    kept: &mut HashMap<PathBuf, Vec<lsp::Diagnostic>>,
    path: &Path,
    diagnostics: &[lsp::Diagnostic],
) {
    if diagnostics.is_empty() {
        kept.remove(path);
    } else {
        kept.insert(path.to_path_buf(), diagnostics.to_vec());
    }
}

/// Where the caret or a char is, as the server wants it.
struct Located {
    server: usize,
    uri: lsp::Url,
    position: lsp::Position,
    version: u64,
    path: PathBuf,
}

pub(super) struct SmartMode {
    pub enabled: bool,
    servers: Vec<Server>,
    versions: Versions,
    /// Servers (their row's id and root) that failed or are missing; not
    /// tried again until the mode is toggled.
    failed: HashMap<(&'static str, PathBuf), String>,
    /// M11: the servers an install is running for (`smart/install.rs`).
    installing: std::collections::HashSet<&'static str>,
    /// The web pack: optional servers (their row's id and root) that are
    /// not on this machine. Not looked for again until the mode is toggled
    /// or the servers restart, and no error (`smart/install.rs`).
    absent: std::collections::HashSet<(&'static str, PathBuf)>,
    /// The web pack: the colours asked for (`smart/markup.rs`).
    colours: markup::ColourRequests,
    /// `back` and `forward`: positions jumped from, and where in them we are
    /// (`history.len()` is the present).
    history: Vec<(PathBuf, usize)>,
    history_ix: usize,
    tokens_epoch: HashMap<PathBuf, u64>,
    /// M11: the same count for the diagnostics a server is asked for.
    pull_epoch: HashMap<PathBuf, u64>,
    /// The buffer version of the tokens last set per file: tokens read off
    /// the main thread may come back out of order, and an older answer
    /// never replaces a newer one.
    tokens_landed: HashMap<PathBuf, u64>,
    /// The same for the code lenses (the code vision rows).
    lens_epoch: HashMap<PathBuf, u64>,
    /// Per file, the number of the last code lens answer asked for and of
    /// the newest one shown: an answer's lenses resolve one by one, so an
    /// older answer (from before the server's workspace had loaded) can end
    /// after a newer one and must not replace it.
    lens_order: HashMap<PathBuf, (u64, u64)>,
    inlay: inlay::InlayRequests,
    /// M9: the gutter marks' requests (`smart/marks.rs`).
    marks: marks::MarkRequests,
    /// The inline rename.
    rename: rename::State,
    /// M9: the server (its row's id and root) that prepared the call
    /// hierarchy shown: its items are that server's to expand.
    hierarchy: Option<(&'static str, PathBuf)>,
    /// M10: the actions behind the open quick fixes popup (Alt+Enter): its
    /// editor and each row's action (resolved once previewed).
    quick_fix: Option<QuickFixActions>,
    list: Option<Entity<ListPopup>>,
    list_targets: Vec<(PathBuf, Range<usize>)>,
    /// The inline usages: the editor they are laid in and the panel.
    usages: Option<(Entity<EditorView>, Entity<crate::usages::UsagesPanel>)>,
    /// The Smart Mode card under the lightning is open, and its focus
    /// handle (made on first use) so Escape closes it.
    pub card_open: bool,
    card_focus: Option<FocusHandle>,
    /// The card's stops for Tab (`focus_cycle.rs`): its button, then each
    /// error's "Try again"; made as they are needed.
    card_stops: Vec<FocusHandle>,
    /// What tells the servers of each document's changes, by document.
    synced: HashMap<EntityId, gpui::Subscription>,
    /// The web pack's step 2: the reformats under way (`smart/format.rs`).
    format: format::FormatState,
    /// The web pack's step 7 (`smart/frameworks.rs`).
    frameworks: frameworks::FrameworkState,
}

impl SmartMode {
    pub fn new(enabled: bool) -> SmartMode {
        SmartMode {
            enabled,
            servers: Vec::new(),
            versions: Versions::default(),
            failed: HashMap::new(),
            installing: Default::default(),
            absent: Default::default(),
            colours: Default::default(),
            history: Vec::new(),
            history_ix: 0,
            tokens_epoch: HashMap::new(),
            pull_epoch: HashMap::new(),
            tokens_landed: HashMap::new(),
            lens_epoch: HashMap::new(),
            lens_order: HashMap::new(),
            inlay: Default::default(),
            marks: Default::default(),
            rename: Default::default(),
            hierarchy: None,
            quick_fix: None,
            list: None,
            list_targets: Vec::new(),
            usages: None,
            card_open: false,
            card_focus: None,
            card_stops: Vec::new(),
            synced: HashMap::new(),
            format: Default::default(),
            frameworks: Default::default(),
        }
    }
}

/// WEEP's own folder for language servers (rule 4 of admission: where an
/// install the user clicked for goes, a folder per server): `servers` in
/// WEEP's config folder.
fn servers_dir() -> Option<PathBuf> {
    Some(weep_settings::weep_config_dir()?.join("servers"))
}

/// The method of a request, for [`Workspace::serving`] and
/// [`Workspace::locate`].
fn method<R: lsp::request::Request>() -> &'static str {
    R::METHOD
}

/// A code lens answer while its lenses resolve: how many are still out,
/// each lens (resolved or as it came), and whether one should be asked
/// again.
struct LensBatch {
    waiting: usize,
    lenses: Vec<Option<lsp::CodeLens>>,
    retry: bool,
}

/// An error that means "ask again later": the content changed under the
/// request (-32801) or the server cancelled it (-32802), as rust-analyzer
/// does while its workspace loads.
fn is_retry(e: &ResponseError) -> bool {
    matches!(e.code, -32801 | -32802)
}

pub(super) fn severity_of(d: &lsp::Diagnostic) -> Severity {
    match d.severity {
        Some(lsp::DiagnosticSeverity::WARNING) => Severity::Warning,
        Some(lsp::DiagnosticSeverity::INFORMATION) => Severity::Info,
        Some(lsp::DiagnosticSeverity::HINT) => Severity::Weak,
        _ => Severity::Error,
    }
}

fn first_chars(strings: Vec<String>) -> Vec<char> {
    strings.iter().filter_map(|s| s.chars().next()).collect()
}

/// The file-type icon of a path (by its name).
fn icon_for(path: &Path) -> &'static str {
    file_icon(path.file_name().and_then(|n| n.to_str()).unwrap_or(""))
}

/// A path under the root as the popups print it (`src/main.rs`).
fn relative_display(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
        .replace('\\', "/")
}

/// One error row of the card under the lightning: the source in bold
/// ("LSP (rust-analyzer)"), a colon and what it said, as Fleet's rows read.
#[derive(Clone, Debug, PartialEq)]
struct CardError {
    lead: String,
    text: String,
    /// The server that did not start (its row's id and root), which "Try
    /// again" starts once more. A running server's own complaint has none,
    /// as Fleet's rust-analyzer row has none.
    retry: Option<(&'static str, PathBuf)>,
}

impl CardError {
    /// The row as one line of text, and how many bytes of it are the lead.
    fn line(&self) -> (String, usize) {
        let lead = format!("{}:", self.lead);
        let len = lead.len();
        (format!("{lead} {}", self.text), len)
    }
}

/// How many lines an error row of the card shows before it is cut with an
/// ellipsis (Fleet cut "Please check your int..." on its second line).
const CARD_ERROR_LINES: usize = 2;

const SMART_DESCRIPTION: &str =
    "Analyzes code to provide completion, error detection, fixes, and refactorings";
const SMART_TROUBLE: &str = "Some of Smart Mode functionality didn't start properly";

/// The card's title and text. With an error the text says so, and the title
/// stays "Enabling Smart Mode..." while something is still starting (seen
/// in Fleet 1.48 with a part that failed and rust-analyzer's complaint).
fn card_words(enabled: bool, starting: bool, errors: bool) -> (&'static str, &'static str) {
    match (enabled, errors, starting) {
        (false, _, _) => ("Smart Mode is off", SMART_DESCRIPTION),
        (true, true, true) => ("Enabling Smart Mode...", SMART_TROUBLE),
        (true, true, false) => ("Smart Mode is partially on", SMART_TROUBLE),
        (true, false, true) => ("Enabling Smart Mode...", SMART_DESCRIPTION),
        (true, false, false) => ("Smart Mode is on", SMART_DESCRIPTION),
    }
}

impl Workspace {
    // ---- the lightning -----------------------------------------------------------

    /// Every error the card lists: the running servers' own, then the
    /// servers that did not start, by name.
    fn smart_card_errors(&self) -> Vec<CardError> {
        if !self.smart.enabled {
            return Vec::new();
        }
        let running = self.smart.servers.iter().filter(|s| !s.exited);
        let mut errors: Vec<CardError> = running
            .filter_map(|s| {
                Some(CardError {
                    lead: format!("LSP ({})", s.client.name()),
                    text: s.error.clone()?,
                    retry: None,
                })
            })
            .collect();
        let mut failed: Vec<_> = self.smart.failed.iter().collect();
        failed.sort_by(|a, b| a.0.cmp(b.0));
        errors.extend(failed.into_iter().map(|((id, root), e)| CardError {
            lead: format!("LSP ({id})"),
            text: e.clone(),
            retry: Some((*id, root.clone())),
        }));
        errors
    }

    /// A server is still coming up or reports progress.
    fn smart_starting(&self) -> bool {
        let mut running = self.smart.servers.iter().filter(|s| !s.exited);
        self.smart.enabled && running.any(|s| !s.ready || !s.progress.is_empty())
    }

    /// "Try again" on a server that did not start: it is forgotten as
    /// failed and the open documents ask for it once more.
    fn retry_server(&mut self, id: &'static str, root: &Path, cx: &mut Context<Self>) {
        self.smart
            .failed
            .retain(|(i, r), _| !(*i == id && r == root));
        let docs = self.documents.clone();
        for doc in docs {
            self.smart_document_opened(&doc, cx);
        }
        self.smart_refresh_editors(cx);
        cx.notify();
    }

    /// The button's state and the tooltip's second line.
    pub(super) fn smart_indicator(&self) -> (SmartIndicator, SharedString) {
        if !self.smart.enabled {
            return (SmartIndicator::Off, "".into());
        }
        let running = || self.smart.servers.iter().filter(|s| !s.exited);
        if let Some(s) = running().find(|s| s.error.is_some()) {
            let e = s.error.clone().unwrap_or_default();
            return (
                SmartIndicator::Error,
                format!("{}: {e}", s.client.name()).into(),
            );
        }
        if let Some(((id, _), e)) = self.smart.failed.iter().next() {
            // Under the name of the language the server is for.
            let row = weep_lang::server(id);
            let language = row.and_then(|r| r.languages().next());
            let name = language.map_or(*id, |l| l.name);
            return (SmartIndicator::Error, format!("{name}: {e}").into());
        }
        let mut details = Vec::new();
        let mut starting = false;
        for s in running() {
            if !s.ready {
                starting = true;
                details.push(format!("{}: starting", s.client.name()));
            } else if let Some((_, title, message, percentage)) = s.progress.last() {
                starting = true;
                let mut d = format!("{}: {title}", s.client.name());
                if let Some(m) = message {
                    d.push_str(&format!(" {m}"));
                }
                if let Some(p) = percentage {
                    d.push_str(&format!(" {p}%"));
                }
                details.push(d);
            } else {
                details.push(s.client.name().to_string());
            }
        }
        let state = if starting {
            SmartIndicator::Starting
        } else {
            SmartIndicator::On
        };
        (state, details.join("\n").into())
    }

    /// A click on the lightning: Smart Mode turns on when it was off, and
    /// the card under the button opens (thirteenth pass: Fleet enables on
    /// the click and shows "Enabling Smart Mode..." with a Disable button).
    pub(super) fn lightning_clicked(&mut self, cx: &mut Context<Self>) {
        if !self.smart.enabled {
            self.toggle_smart_mode(cx);
            self.smart.card_open = true;
        } else {
            self.smart.card_open = !self.smart.card_open;
        }
        if self.smart.card_open {
            let handle = self
                .smart
                .card_focus
                .get_or_insert_with(|| cx.focus_handle())
                .clone();
            self.smart_card_stops(cx);
            self.focus_later(handle, cx);
        }
        cx.notify();
    }

    /// The open card's stops in Tab's order: the button, then each
    /// error's "Try again".
    fn smart_card_stops(&mut self, cx: &mut Context<Self>) -> Vec<FocusHandle> {
        let n = 1 + self
            .smart_card_errors()
            .iter()
            .filter(|e| e.retry.is_some())
            .count();
        while self.smart.card_stops.len() < n {
            self.smart.card_stops.push(cx.focus_handle());
        }
        self.smart.card_stops[..n].to_vec()
    }

    /// Tab and Shift+Tab in the card.
    fn smart_card_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = self.smart_card_stops(cx);
        crate::focus_cycle::step(&stops, forward, window, cx);
        cx.notify();
    }

    /// Stop `ix` of the card with whether it holds the focus.
    fn card_stop(&self, ix: usize, window: &Window) -> Option<(FocusHandle, bool)> {
        let h = self.smart.card_stops.get(ix)?;
        Some((h.clone(), h.is_focused(window)))
    }

    /// The card's button pressed: Smart Mode on or off.
    fn smart_card_pressed(&mut self, cx: &mut Context<Self>) {
        self.toggle_smart_mode(cx);
        if !self.smart.enabled {
            self.close_smart_card(cx);
        }
        cx.notify();
    }

    /// Closes the card. The focus it held goes to the active editor, or
    /// without one to the active tab or the file tree: left on the card's
    /// handle, which is drawn no more, no key and no toolbar button would
    /// reach an action.
    fn close_smart_card(&mut self, cx: &mut Context<Self>) {
        self.smart.card_open = false;
        if let Some(focus) = self.smart.card_focus.clone() {
            self.focus_after(focus, cx);
        }
        cx.notify();
    }

    /// The card under the lightning, in the Notifications popup's frame: a
    /// title, a line of text, the Disable (or Enable) button, then the
    /// servers' errors when there are any.
    fn render_smart_card(
        &self,
        theme: &Theme,
        m: &Metrics,
        ws: Entity<Workspace>,
        window: &Window,
    ) -> Option<AnyElement> {
        if !self.smart.card_open {
            return None;
        }
        let errors = self.smart_card_errors();
        let (title, text) = card_words(
            self.smart.enabled,
            self.smart_starting(),
            !errors.is_empty(),
        );
        let label: SharedString = if self.smart.enabled {
            "Disable".into()
        } else {
            "Enable".into()
        };
        let close = ws.clone();
        let escape = ws.clone();
        let retry = ws.clone();
        let focus = self.smart.card_focus.clone()?;
        // The stops: the button first, then each "Try again" in turn.
        let mut retry_stops = Vec::new();
        let mut k = 1;
        for e in &errors {
            retry_stops.push(e.retry.as_ref().and_then(|_| {
                k += 1;
                self.card_stop(k - 1, window)
            }));
        }
        let button_stop = self.card_stop(0, window);
        let tui = TuiCard {
            title,
            text,
            errors: errors.clone(),
            label: label.clone(),
            ws: ws.clone(),
            focus: focus.clone(),
            button_stop: button_stop.clone(),
            retry_stops: retry_stops.clone(),
        };
        let (tab, back_tab) = (ws.clone(), ws.clone());
        let button = crate::dialog::button(
            "smart-card-button",
            label,
            crate::dialog::ButtonKind::Secondary,
            button_stop.as_ref().is_some_and(|s| s.1),
            theme,
            m,
        )
        .on_click({
            let ws = ws.clone();
            move |_, _, cx| ws.update(cx, |this, cx| this.smart_card_pressed(cx))
        });
        let button = match &button_stop {
            Some((handle, _)) => {
                let ws = ws.clone();
                crate::focus_cycle::stop(button, handle, move |_, cx| {
                    ws.update(cx, |this, cx| this.smart_card_pressed(cx))
                })
            }
            None => button,
        };
        let fleet = Some(
            deferred(
                div()
                    .id("smart-card")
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
                    }])
                    .track_focus(&focus)
                    .key_context("Popup")
                    .on_action(move |_: &PopupCancel, _, cx| {
                        escape.update(cx, |this, cx| {
                            this.close_smart_card(cx);
                        })
                    })
                    .on_action(move |_: &crate::actions::PopupTab, window, cx| {
                        tab.update(cx, |this, cx| this.smart_card_tab(true, window, cx))
                    })
                    .on_action(move |_: &crate::actions::PopupBackTab, window, cx| {
                        back_tab.update(cx, |this, cx| this.smart_card_tab(false, window, cx))
                    })
                    .on_mouse_down_out(move |_, _, cx| {
                        close.update(cx, |this, cx| {
                            this.close_smart_card(cx);
                        })
                    })
                    .child(
                        div()
                            .px(px(m.smart_card_pad_x))
                            .pt(px(m.smart_card_pad_top))
                            .pb(px(m.smart_card_pad_bottom))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(px(m.smart_popup_line))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_color(theme.text_secondary)
                                    .line_height(px(m.smart_popup_line))
                                    .child(text),
                            )
                            .child(div().mt(px(m.smart_card_button_gap)).flex().child(button)),
                    )
                    .when(!errors.is_empty(), |d| {
                        // The rule keeps the card's padding at both ends, as
                        // in Fleet's card.
                        d.child(
                            div()
                                .mx(px(m.smart_card_pad_x))
                                .h(px(1.))
                                .flex_shrink_0()
                                .bg(theme.popup_separator),
                        )
                        .child(
                            div()
                                .px(px(m.smart_card_pad_x))
                                .py(px(m.smart_card_pad_top))
                                .flex()
                                .flex_col()
                                .gap(px(m.smart_card_button_gap))
                                .children(errors.into_iter().enumerate().map(|(ix, e)| {
                                    div()
                                        .flex()
                                        .items_start()
                                        .gap(px(m.notifications_icon_gap))
                                        .child(
                                            div()
                                                .size(px(m.icon_size))
                                                .flex_shrink_0()
                                                .relative()
                                                .child(
                                                    icon(
                                                        "weep/circle",
                                                        m.icon_size,
                                                        theme.icon_red,
                                                    )
                                                    .absolute()
                                                    .left_0()
                                                    .top_0(),
                                                )
                                                .child(
                                                    icon(
                                                        "weep/exclamation",
                                                        m.icon_size,
                                                        theme.problems_error_tag_text,
                                                    )
                                                    .absolute()
                                                    .left_0()
                                                    .top_0(),
                                                ),
                                        )
                                        .child({
                                            // The source in bold, two
                                            // lines at most.
                                            let (line, lead) = e.line();
                                            let bold = gpui::HighlightStyle {
                                                font_weight: Some(FontWeight::SEMIBOLD),
                                                ..Default::default()
                                            };
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .line_height(px(m.smart_popup_line))
                                                .line_clamp(CARD_ERROR_LINES)
                                                .text_ellipsis()
                                                .child(
                                                    gpui::StyledText::new(SharedString::from(line))
                                                        .with_highlights([(0..lead, bold)]),
                                                )
                                        })
                                        .children(e.retry.clone().map(|(id, root)| {
                                            let ws = retry.clone();
                                            let press = ws.clone();
                                            let again = root.clone();
                                            let el = div()
                                                .id(ElementId::Name(
                                                    format!("smart-card-retry-{ix}").into(),
                                                ))
                                                .flex_shrink_0()
                                                .line_height(px(m.smart_popup_line))
                                                .text_color(theme.link)
                                                .cursor_pointer()
                                                .child("Try again")
                                                .on_click(move |_, _, cx| {
                                                    ws.update(cx, |this, cx| {
                                                        this.retry_server(id, &root, cx)
                                                    })
                                                });
                                            match retry_stops.get(ix).cloned().flatten() {
                                                Some((handle, focused)) => {
                                                    crate::focus_cycle::ring(
                                                        crate::focus_cycle::stop(
                                                            el,
                                                            &handle,
                                                            move |_, cx| {
                                                                press.update(cx, |this, cx| {
                                                                    this.retry_server(
                                                                        id, &again, cx,
                                                                    )
                                                                })
                                                            },
                                                        ),
                                                        focused,
                                                        m.button_radius,
                                                        theme,
                                                        m,
                                                    )
                                                    .into_any_element()
                                                }
                                                None => el.into_any_element(),
                                            }
                                        }))
                                })),
                        )
                    }),
            )
            .into_any_element(),
        );
        // The skin is known once the window is: the card is built there.
        let theme = theme.clone();
        let m = *m;
        let mut fleet = fleet;
        Some(
            crate::skin::with_window(move |window, cx| {
                if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
                    tui.render(&theme, m, window, cx)
                } else {
                    fleet.take().expect("built once").into_any_element()
                }
            })
            .into_any_element(),
        )
    }

    pub(super) fn toggle_smart_mode(&mut self, cx: &mut Context<Self>) {
        self.smart.enabled = !self.smart.enabled;
        self.save_layout();
        if self.smart.enabled {
            self.smart.failed.clear();
            // Turned on by hand: an optional server that is missing is
            // said again.
            self.smart.absent.clear();
            self.smart.frameworks.forget_waiting();
            install::forget_said();
            let docs = self.documents.clone();
            for doc in docs {
                self.smart_document_opened(&doc, cx);
            }
        } else {
            self.stop_servers(cx);
        }
        self.smart_refresh_editors(cx);
        cx.notify();
    }

    /// M10: every server stopped and started again for the open documents
    /// (a toolchain was chosen: the new one's server, cargo and rustc).
    pub(super) fn restart_servers(&mut self, cx: &mut Context<Self>) {
        if !self.smart.enabled {
            return;
        }
        self.stop_servers(cx);
        self.smart.failed.clear();
        self.smart.absent.clear();
        self.smart.frameworks.forget_waiting();
        let docs = self.documents.clone();
        for doc in docs {
            self.smart_document_opened(&doc, cx);
        }
        self.smart_refresh_editors(cx);
        cx.notify();
    }

    pub(super) fn stop_servers(&mut self, cx: &mut Context<Self>) {
        self.smart.hierarchy = None;
        // M12: the Problems tool forgets what the servers published.
        self.problems_servers_stopped(cx);
        let mut pending = Vec::new();
        for mut server in self.smart.servers.drain(..) {
            server.client.shutdown();
            // The exit is not awaited: the client is killed on drop if the
            // server lingers.
            for path in server.open.keys() {
                self.smart.versions.close(path);
            }
            pending.push(server.pending);
        }
        for doc in &self.documents {
            doc.update(cx, |d, cx| d.clear_server_state(cx));
        }
        for pending in pending {
            self.server_gone(pending, cx);
        }
    }

    /// No answer comes any more to a server's `pending` requests: its
    /// formatting failed, so a save that waits for it writes the text as it
    /// is (if it may: see [`FormatReply`]; a closed window's never is); a
    /// request relayed for another server is answered `null` to it; the
    /// gathered answers count it as answered.
    fn server_gone(&mut self, pending: HashMap<RequestId, Pending>, cx: &mut Context<Self>) {
        if self.window_closed {
            return;
        }
        for (_, reply) in replies_when_gone(pending) {
            let stopped = ResponseError::new(0, "the server has stopped");
            reply(self, Err(stopped), cx);
        }
    }

    // ---- servers ------------------------------------------------------------------

    /// The running server of `row` started in `root`.
    fn server_at(&self, row: &weep_lang::Server, root: &Path) -> Option<usize> {
        let mut servers = self.smart.servers.iter();
        servers.position(|s| !s.exited && s.row.id == row.id && s.root == root)
    }

    /// `ix` while the server there still runs.
    fn running(&self, ix: usize) -> Option<usize> {
        let server = self.smart.servers.get(ix)?;
        (!server.exited).then_some(ix)
    }

    /// The running servers of `path`'s language, in the order the language
    /// table asks them.
    pub(in crate::workspace) fn servers_of(&self, path: &Path) -> Vec<usize> {
        let Some(language) = weep_lang::of_path(path) else {
            return Vec::new();
        };
        language
            .servers()
            .filter_map(|row| self.server_at(row, &row.root_on_disk(&self.root, path)))
            .collect()
    }

    /// Those of them that have the file open.
    fn servers_on(&self, path: &Path) -> Vec<usize> {
        let mut on = self.servers_of(path);
        on.retain(|&ix| self.smart.servers[ix].open.contains_key(path));
        on
    }

    /// The server asked `method` about `path`: the file's one server, or of
    /// several the first that answers the method (`Client::provides`), the
    /// first of all when none says so yet.
    fn serving(&self, path: &Path, method: &str) -> Option<usize> {
        let on = self.servers_on(path);
        if on.len() <= 1 {
            return on.first().copied();
        }
        let provides = |ix: &usize| self.smart.servers[*ix].client.provides(method);
        on.iter().copied().find(provides).or(on.first().copied())
    }

    /// The servers for a file, each started when it is not running yet.
    fn ensure_servers(&mut self, path: &Path, cx: &mut Context<Self>) -> Vec<usize> {
        if !self.smart.enabled {
            return Vec::new();
        }
        let Some(language) = weep_lang::of_path(path) else {
            return Vec::new();
        };
        let mut servers = Vec::new();
        for row in language.servers() {
            // A linter only where the project set it up.
            if !self.marker_holds(row, path) {
                continue;
            }
            // A server the language does without (a JSON file's) only for
            // the project's own files: WEEP's settings.json opened from
            // Settings, or the workspace's `.fleet/run.json` from Edit Run
            // Configurations, starts nothing and asks for no install (quiet).
            if row.optional && editors_own(&self.root, path) {
                continue;
            }
            let root = row.root_on_disk(&self.root, path);
            if let Some(ix) = self.server_at(row, &root) {
                servers.push(ix);
            } else if !self.smart.failed.contains_key(&(row.id, root.clone()))
                && !self.smart.absent.contains(&(row.id, root.clone()))
                && !self.smart.frameworks.waits(row.id, &root)
            {
                servers.extend(self.start_server(row, root, cx));
            }
        }
        servers
    }

    /// Starts `row`'s server in `root`.
    fn start_server(
        &mut self,
        row: &'static weep_lang::Server,
        root: PathBuf,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        // M10: the toolchain chosen for the workspace's (`workspace/toolchains.rs`).
        // M11: looked up at the server's own root, as it is started there: a
        // row with `Roots::Marker` gets its project's `node_modules/.bin` and
        // the toolchain chosen for the deepest root holding it.
        let own = servers_dir();
        // Step 7, decision 6: a program the user's own settings name.
        let configured = weep_lsp::servers::configured(row, Self::settings(cx).values());
        let found =
            configured.map_or_else(|| weep_lsp::servers::find(row, &root, own.as_deref()), Ok);
        let mut command = match found {
            Ok(command) => command,
            Err(missing) => {
                self.server_missing(missing, root, cx);
                return None;
            }
        };
        // The workspace's own `.fleet/settings.json` over the user's (M10:
        // the Cargo tool's feature keys are the workspace's), but what
        // downloads is the user's alone (`servers::USER_ONLY`).
        let settings = crate::settings::for_root(cx, &self.root);
        let (mut config, sections) =
            weep_lsp::servers::trusted(row, settings.values(), Self::settings(cx).values());
        // The web pack's step 7: the tsdk, the plugins, the relay's host.
        let plugins = match self.prepare_start(row, &root, &mut command, &mut config, cx) {
            Ok(plugins) => plugins,
            Err(why) => {
                self.start_refused(row, root, why, cx);
                return None;
            }
        };
        // Step 7: the settings at the start too, for a row that takes them
        // there (Svelte's `initializationOptions.configuration`).
        command.set_init_settings(&config, &sections);
        // Decision 3: the `http` section's proxy also in the environment,
        // read before the section is asked for.
        command.set_proxy_env(&sections);
        let (tx, mut rx) = unbounded::<()>();
        let client = match Client::spawn(&command, &root, config, move || {
            let _ = tx.unbounded_send(());
        }) {
            Ok(mut c) => {
                c.set_sections(sections);
                c
            }
            Err(e) => {
                self.smart.failed.insert((row.id, root), e.clone());
                self.notify_error("Smart Mode", format!("{}: {e}", command.name), cx);
                return None;
            }
        };
        let pump = cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                if this.update(cx, |this, cx| this.drain_servers(cx)).is_err() {
                    break;
                }
            }
        });
        self.smart.servers.push(Server {
            client,
            row,
            root,
            exited: false,
            ready: false,
            error: None,
            progress: Vec::new(),
            log: VecDeque::new(),
            open: HashMap::new(),
            published: HashMap::new(),
            pending: HashMap::new(),
            plugins,
            stopping: false,
            _pump: pump,
        });
        let ix = self.smart.servers.len() - 1;
        // Step 7: a server that waited for this one to relay to may start.
        self.host_started(ix, cx);
        cx.notify();
        Some(ix)
    }

    /// Polls every server and acts on what arrived.
    fn drain_servers(&mut self, cx: &mut Context<Self>) {
        // By index: an event may start a server, and none leaves its place.
        let mut ix = 0;
        while ix < self.smart.servers.len() {
            let server = &mut self.smart.servers[ix];
            if server.stopping {
                // Stopped on purpose (`smart/frameworks.rs`): only its end matters.
                if server
                    .client
                    .poll()
                    .iter()
                    .any(|e| matches!(e, Event::Exited(_)))
                {
                    server.stopping = false;
                }
            } else if !server.exited {
                for event in self.smart.servers[ix].client.poll() {
                    if self.server_event(ix, event, cx) {
                        break;
                    }
                }
            }
            ix += 1;
        }
    }

    /// Handles one event; `true` when the server at `ix` is gone.
    fn server_event(&mut self, ix: usize, event: Event, cx: &mut Context<Self>) -> bool {
        match event {
            Event::Ready => {
                self.smart.servers[ix].ready = true;
                let paths: Vec<PathBuf> = self.smart.servers[ix].open.keys().cloned().collect();
                for path in paths {
                    self.request_run_icons(&path, cx);
                    self.request_semantic_tokens(&path, cx);
                    self.request_code_vision(&path, cx);
                    self.request_gutter_marks(&path, cx);
                    self.request_inlay_hints(&path, cx);
                    self.request_colours(&path, cx);
                    self.request_pulled_diagnostics(&path, cx);
                }
                self.smart_refresh_editors(cx);
                cx.notify();
            }
            Event::Failed(e) => {
                let name = self.smart.servers[ix].client.name().to_string();
                self.smart.servers[ix].error = Some(e.clone());
                self.notify_error("Smart Mode", format!("{name}: {e}"), cx);
                cx.notify();
            }
            Event::Response { id, result } => {
                if let Some(pending) = self.smart.servers[ix].pending.remove(&id) {
                    let result = if pending.moved {
                        Err(ResponseError::new(0, "the file has moved".to_string()))
                    } else {
                        result
                    };
                    (pending.reply)(self, result, cx);
                }
            }
            Event::Diagnostics(params) => self.publish_diagnostics(ix, params, false, cx),
            Event::Progress {
                token,
                title,
                message,
                percentage,
                done,
            } => {
                let server = &mut self.smart.servers[ix];
                // M9: a check's progress is the linter's (`Client::flycheck`,
                // `smart/flycheck.rs`), not the indexing the lightning shows.
                if weep_lsp::flycheck::is_flycheck(&token) {
                    cx.notify();
                    return false;
                }
                server.progress.retain(|p| p.0 != token);
                if !done {
                    server.progress.push((token, title, message, percentage));
                }
                cx.notify();
            }
            Event::Message { level, text } => {
                // A message the row says otherwise (`frameworks.rs`).
                let Some(text) = self.server_message(ix, text) else {
                    return false;
                };
                let name = self.smart.servers[ix].client.name().to_string();
                let level = match level {
                    weep_lsp::MessageLevel::Error => Level::Error,
                    weep_lsp::MessageLevel::Warning => Level::Warning,
                    _ => Level::Info,
                };
                self.notify(level, name, Some(text), cx);
            }
            Event::Log(line) => {
                let log = &mut self.smart.servers[ix].log;
                log.push_back(line);
                while log.len() > 200 {
                    log.pop_front();
                }
            }
            Event::ApplyEdit { id, edit, .. } => {
                let command = command_in_flight(&self.smart.servers[ix].pending).cloned();
                let source = Source::Request(command.as_ref());
                let result = self.apply_workspace_edit(ix, &edit, source, cx);
                let server = &mut self.smart.servers[ix];
                if result.is_ok() {
                    // What a command's next edits are for.
                    let files = weep_lsp::workspace_edit_files(&edit);
                    for path in files.iter().filter_map(|f| weep_lsp::path(&f.uri)) {
                        let pending = server.pending.values_mut();
                        for command in pending.filter_map(|p| p.command.as_mut()) {
                            command.applied(&path, &self.smart.versions);
                        }
                    }
                }
                server
                    .client
                    .respond_applied(id, result.is_ok(), result.err());
            }
            Event::RefreshSemanticTokens => {
                let paths: Vec<PathBuf> = self.smart.servers[ix].open.keys().cloned().collect();
                for path in paths {
                    self.request_semantic_tokens(&path, cx);
                }
            }
            // Runnables have no refresh of their own: rust-analyzer's come
            // and go with its lenses, as its workspace loads.
            Event::RefreshCodeLens => {
                let paths: Vec<PathBuf> = self.smart.servers[ix].open.keys().cloned().collect();
                for path in paths {
                    self.request_run_icons(&path, cx);
                    self.request_code_vision(&path, cx);
                    self.request_gutter_marks(&path, cx);
                }
            }
            Event::RefreshInlayHints => {
                let paths: Vec<PathBuf> = self.smart.servers[ix].open.keys().cloned().collect();
                for path in paths {
                    self.request_inlay_hints(&path, cx);
                }
            }
            Event::Content { id, uri } => self.content_requested(ix, id, uri, cx),
            Event::Notification { method, params } => {
                self.server_notification(ix, &method, params, cx)
            }
            Event::Exited(code) => {
                let server = &mut self.smart.servers[ix];
                server.exited = true;
                let open = std::mem::take(&mut server.open);
                let pending = std::mem::take(&mut server.pending);
                let (row, root) = (server.row, server.root.clone());
                // M12: its problems leave the Problems tool.
                self.problems_server_stopped(row.id, &root, cx);
                let server = &mut self.smart.servers[ix];
                let name = server.client.name().to_string();
                let last: Vec<String> = server.log.iter().rev().take(3).cloned().collect();
                for path in open.keys() {
                    self.smart.versions.close(path);
                }
                let message = match code {
                    Some(c) => format!("{name} exited with code {c}"),
                    None => format!("{name} stopped"),
                };
                if self.smart.enabled {
                    self.smart.failed.insert((row.id, root), message.clone());
                    let detail = if last.is_empty() {
                        message
                    } else {
                        format!("{message}\n{}", last.join("\n"))
                    };
                    self.notify_error("Smart Mode", detail, cx);
                }
                let open: Vec<PathBuf> = open.into_keys().collect();
                self.files_left_by(row, &open, cx);
                self.server_gone(pending, cx);
                cx.notify();
                return true;
            }
        }
        false
    }

    /// A server of `row` no longer has `paths` (it exited, was stopped or
    /// closed them): what it gave them goes; another server's on a file
    /// stays.
    fn files_left_by(
        &mut self,
        row: &'static weep_lang::Server,
        paths: &[PathBuf],
        cx: &mut Context<Self>,
    ) {
        for path in paths {
            let Some(doc) = self.document_at(path, cx) else {
                continue;
            };
            let shared = !self.servers_on(path).is_empty();
            doc.update(cx, |d, cx| {
                if !shared || !d.drop_diagnostics_from(row.id, cx) {
                    d.clear_server_state(cx);
                }
            });
        }
        self.smart_refresh_editors(cx);
    }

    fn request<R: lsp::request::Request>(
        &mut self,
        server: usize,
        params: R::Params,
        reply: impl FnOnce(&mut Workspace, Result<Value, ResponseError>, &mut Context<Workspace>)
            + 'static,
    ) where
        R::Params: serde::Serialize,
    {
        let Some(s) = self.smart.servers.get_mut(server).filter(|s| !s.exited) else {
            return;
        };
        let about = serde_json::to_value(&params).unwrap_or_default();
        let mut pending = Pending::new(R::METHOD, &about, Box::new(reply));
        if R::METHOD == <ExecuteCommand as lsp::request::Request>::METHOD {
            pending.command = Some(self.smart.versions.moment());
        }
        let id = s.client.request::<R>(params);
        s.pending.insert(id, pending);
    }

    // ---- documents --------------------------------------------------------------------

    fn document_at(&self, path: &Path, cx: &App) -> Option<Entity<Document>> {
        self.documents
            .iter()
            .find(|d| d.read(cx).path.as_deref() == Some(path))
            .cloned()
    }

    /// An editor showing `path`, the active one when it does.
    fn editor_for_path(&self, path: &Path, cx: &App) -> Option<Entity<EditorView>> {
        if let Some(e) = self.active_editor() {
            if e.read(cx).path(cx).as_deref() == Some(path) {
                return Some(e.clone());
            }
        }
        self.every_tab()
            .filter_map(|t| t.editor())
            .find(|e| e.read(cx).path(cx).as_deref() == Some(path))
            .cloned()
    }

    /// A document opened (or Smart Mode turned on): its server starts if
    /// needed and gets `didOpen`; the document's edits and saves follow.
    pub(super) fn smart_document_opened(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        let (path, buffer_version) = {
            let d = doc.read(cx);
            let Some(path) = d.path.clone() else { return };
            (path, d.buffer.version())
        };
        // Read only for a server that opens it: a document offered again
        // to servers that all have it copies nothing.
        let mut text: Option<String> = None;
        let Some(uri) = weep_lsp::uri(&path) else {
            return;
        };
        let mut opened = Vec::new();
        for ix in self.ensure_servers(&path, cx) {
            if self.smart.servers[ix].open.contains_key(&path) {
                continue;
            }
            let text = text
                .get_or_insert_with(|| doc.read(cx).buffer.text())
                .clone();
            let version = self.smart.versions.advance();
            let server = &mut self.smart.servers[ix];
            server
                .client
                .notify::<DidOpenTextDocument>(lsp::DidOpenTextDocumentParams {
                    text_document: lsp::TextDocumentItem {
                        uri: uri.clone(),
                        language_id: weep_lsp::language_id(&path).to_string(),
                        version,
                        text: text.clone(),
                    },
                });
            server.open.insert(
                path.clone(),
                Synced {
                    opened: version,
                    version,
                    buffer_version,
                    text: text.clone(),
                },
            );
            opened.push(ix);
            // What the server published for the file before it was open
            // here (its check's problems): it says them again only when
            // they change.
            if let Some(diagnostics) = self.smart.servers[ix].published.get(&path).cloned() {
                let params = lsp::PublishDiagnosticsParams {
                    uri: uri.clone(),
                    diagnostics,
                    version: None,
                };
                self.show_diagnostics(ix, doc, &path, params, false, cx);
            }
        }
        if opened.is_empty() {
            return;
        }
        // One each: a document opened again (under a new path) replaces it.
        let subscription = cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| match event {
            DocumentEvent::Changed => this.smart_document_changed(&doc, cx),
            DocumentEvent::Saved => this.smart_document_saved(&doc, cx),
            DocumentEvent::StatusChanged => {}
        });
        let documents = &self.documents;
        let synced = &mut self.smart.synced;
        synced.retain(|id, _| documents.iter().any(|d| d.entity_id() == *id));
        synced.insert(doc.entity_id(), subscription);
        if opened.iter().any(|&ix| self.smart.servers[ix].ready) {
            self.request_run_icons(&path, cx);
            self.request_semantic_tokens(&path, cx);
            self.request_code_vision(&path, cx);
            self.request_gutter_marks(&path, cx);
            self.request_inlay_hints(&path, cx);
            self.request_colours(&path, cx);
            self.request_pulled_diagnostics(&path, cx);
        }
    }

    /// Sends the document's text unless the server has it. Events come late
    /// (after the update that edits): what must not wait for them calls it.
    fn smart_document_changed(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        let (path, buffer_version) = {
            let d = doc.read(cx);
            let Some(path) = d.path.clone() else { return };
            (path, d.buffer.version())
        };
        // Step 7: a script file's unsaved text to the servers told of it
        // (Svelte's), whether or not a server runs on the file itself.
        self.frameworks_changed(&path, buffer_version, cx);
        let on = self.servers_on(&path);
        // M10: a name being renamed in the text stays with the editor until
        // the rename ends (`smart/rename.rs`).
        if on.is_empty() || self.rename_holds(&path) {
            return;
        }
        let text = doc.read(cx).buffer.text();
        // Every server on the file has its own count of what it was sent.
        let mut told = false;
        for ix in on {
            let server = &mut self.smart.servers[ix];
            let Some(synced) = server.open.get_mut(&path) else {
                continue;
            };
            let incremental = incremental(server.client.capabilities());
            if synced.buffer_version != buffer_version && synced.text == text {
                // M10: the text the server has, again (a rename's typing
                // undone on Enter): nothing to send, and its version stays
                // the one a request was asked about.
                synced.buffer_version = buffer_version;
                told = true;
            } else if let Some(params) = synced.change(
                weep_lsp::uri(&path),
                text.clone(),
                buffer_version,
                incremental.then(|| server.client.encoding()),
                &mut self.smart.versions,
            ) {
                server.client.notify::<DidChangeTextDocument>(params);
                told = true;
            }
        }
        if !told {
            return;
        }
        self.request_run_icons(&path, cx);
        self.request_semantic_tokens(&path, cx);
        self.request_code_vision(&path, cx);
        self.request_gutter_marks(&path, cx);
        self.request_inlay_hints(&path, cx);
        self.request_colours(&path, cx);
        self.request_pulled_diagnostics(&path, cx);
    }

    fn smart_document_saved(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        let Some(path) = doc.read(cx).path.clone() else {
            return;
        };
        let Some(uri) = weep_lsp::uri(&path) else {
            return;
        };
        for ix in self.servers_on(&path) {
            self.smart.servers[ix].client.notify::<DidSaveTextDocument>(
                lsp::DidSaveTextDocumentParams {
                    text_document: lsp::TextDocumentIdentifier { uri: uri.clone() },
                    text: None,
                },
            );
        }
        // The web pack's step 7: the servers told of the file, and those
        // that watch files.
        self.frameworks_saved(&path, cx);
        // A linter that runs on save has its answer now.
        self.request_pulled_diagnostics(&path, cx);
    }

    /// The last tab on a file closed: `didClose`.
    pub(super) fn smart_document_closed(&mut self, path: &Path) {
        for server in &mut self.smart.servers {
            if server.open.remove(path).is_some() {
                self.smart.versions.close(path);
                if let Some(uri) = weep_lsp::uri(path) {
                    server
                        .client
                        .notify::<DidCloseTextDocument>(lsp::DidCloseTextDocumentParams {
                            text_document: lsp::TextDocumentIdentifier { uri },
                        });
                }
            }
        }
        self.frameworks_closed(path);
        // M12: what was asked of a server for the file is not taken back by it.
        self.problems_file_closed(path);
        self.run_icons.requests.forget(path);
        self.smart.tokens_epoch.remove(path);
        self.smart.pull_epoch.remove(path);
        self.smart.tokens_landed.remove(path);
        self.smart.lens_epoch.remove(path);
        self.smart.lens_order.remove(path);
        self.smart.inlay.forget(path);
        self.smart.marks.forget(path);
        self.smart.colours.forget(path);
    }

    /// A file or folder moved: the servers hear `didClose` for the open
    /// files' old paths, the answers still to come for those are dropped,
    /// and the navigation history follows. The caller gives the documents
    /// their new paths, then opens them again.
    pub(super) fn smart_path_renamed(&mut self, from: &Path, to: &Path) {
        let open: Vec<PathBuf> = self
            .smart
            .servers
            .iter()
            .flat_map(|server| server.open.keys())
            .filter(|path| path.starts_with(from))
            .cloned()
            .collect();
        for path in open {
            self.smart_document_closed(&path);
            if let Some(uri) = weep_lsp::uri(&path) {
                for server in &mut self.smart.servers {
                    let pending = &mut server.pending;
                    pending.retain(|_, p| p.keep_after_move(uri.as_str()));
                }
            }
        }
        for (path, _) in &mut self.smart.history {
            if let Some(moved) = moved_path(path, from, to) {
                *path = moved;
            }
        }
    }

    /// A new view: told whether its document has a server.
    pub(super) fn smart_editor_created(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) {
        // M9: a Cargo.toml's view is set up by the crates lane.
        if self.manifest_editor_created(editor, cx) {
            return;
        }
        // The databases pack: a SQL file's view completes from the catalog.
        if self.sql_editor_created(editor, cx) {
            return;
        }
        // The servers of the file's language, also before it is opened in
        // them: of several, the first that completes gives the triggers.
        let servers = match editor.read(cx).path(cx) {
            Some(path) => self.servers_of(&path),
            None => Vec::new(),
        };
        let ready = |ix: &&usize| self.smart.servers[**ix].ready;
        let on = self.smart.enabled && servers.iter().any(|ix| ready(&ix));
        let triggers = |method: &str| {
            let provides = |ix: &&usize| self.smart.servers[**ix].client.provides(method);
            let ready = servers.iter().filter(ready);
            ready
                .clone()
                .find(provides)
                .or(ready.clone().next())
                .copied()
        };
        let (ct, st) = if on {
            let completes = triggers(method::<CompletionRequest>());
            let signs = triggers(method::<SignatureHelpRequest>());
            (
                completes.map_or(Vec::new(), |ix| {
                    first_chars(self.smart.servers[ix].client.completion_triggers())
                }),
                signs.map_or(Vec::new(), |ix| {
                    first_chars(self.smart.servers[ix].client.signature_triggers())
                }),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        editor.update(cx, |e, cx| e.set_smart(on, ct, st, cx));
    }

    pub(super) fn smart_refresh_editors(&mut self, cx: &mut Context<Self>) {
        let editors: Vec<Entity<EditorView>> = self
            .every_tab()
            .filter_map(|t| t.editor().cloned())
            .collect();
        for editor in editors {
            self.smart_editor_created(&editor, cx);
        }
    }

    /// A server's diagnostics for a file: what it published, or with
    /// `pulled` its answer to `textDocument/diagnostic`. A server may do
    /// both for one file (rust-analyzer publishes its own diagnostics with
    /// its check's and answers with its own alone), so the two are kept
    /// apart all the way: neither replaces the other.
    fn publish_diagnostics(
        &mut self,
        ix: usize,
        params: lsp::PublishDiagnosticsParams,
        pulled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = weep_lsp::path(&params.uri) else {
            return;
        };
        // M12: the Problems tool keeps what a server says of any file, open
        // or not (`workspace/problems.rs`).
        let server = &mut self.smart.servers[ix];
        if !pulled {
            keep_published(&mut server.published, &path, &params.diagnostics);
        }
        let key = (server.row, server.root.clone());
        self.problems_published(key, pulled, &path, &params, cx);
        let Some(doc) = self.document_at(&path, cx) else {
            return;
        };
        self.show_diagnostics(ix, &doc, &path, params, pulled, cx);
    }

    /// Gives `doc`, open in server `ix`, the server's diagnostics for it.
    fn show_diagnostics(
        &mut self,
        ix: usize,
        doc: &Entity<Document>,
        path: &Path,
        params: lsp::PublishDiagnosticsParams,
        pulled: bool,
        cx: &mut Context<Self>,
    ) {
        let enc = self.smart.servers[ix].client.encoding();
        let Some(synced) = self.smart.servers[ix].open.get(path) else {
            return;
        };
        // Positions refer to the version the server names; an older one
        // is read against the current text as an approximation.
        let buffer_version = synced.buffer_version;
        let index = LineIndex::new(&synced.text);
        // M9: rust-analyzer's echo and macro-call hints are left out, and
        // the related spans become labels (`smart/marks.rs`).
        let (kept, labels) = marks::split_diagnostics(params.diagnostics, &params.uri, &index, enc);
        let problems: Vec<Problem> = kept
            .into_iter()
            .map(
                |marks::Kept {
                     diagnostic: d,
                     range,
                 }| {
                    let tags = d.tags.clone().unwrap_or_default();
                    Problem {
                        range,
                        message: d.message.clone(),
                        severity: severity_of(&d),
                        unused: tags.contains(&lsp::DiagnosticTag::UNNECESSARY),
                        deprecated: tags.contains(&lsp::DiagnosticTag::DEPRECATED),
                        diagnostic: Some(d),
                    }
                },
            )
            .collect();
        // Several servers on a file: each one's problems beside the others',
        // and each one's related spans' labels beside the others'.
        let source = self.smart.servers[ix].row.id;
        doc.update(cx, |d, cx| {
            if pulled {
                d.set_pulled_diagnostics_from(source, buffer_version, problems, cx);
                d.set_pulled_span_labels(source, buffer_version, labels, cx);
            } else {
                d.set_diagnostics_from(source, buffer_version, problems, cx);
                d.set_span_labels(source, buffer_version, labels, cx);
            }
        });
    }

    /// M11: asks the servers that publish nothing by themselves for the
    /// file's diagnostics (`weep_lsp::pull`: ESLint's), 250 ms after the
    /// last change, as the tokens are asked for.
    fn request_pulled_diagnostics(&mut self, path: &Path, cx: &mut Context<Self>) {
        let pulls = |ix: &usize| weep_lsp::pull::pulls(&self.smart.servers[*ix].client);
        if !self.servers_on(path).iter().any(pulls) {
            return;
        }
        let epoch = self.smart.pull_epoch.entry(path.to_path_buf()).or_insert(0);
        *epoch += 1;
        let epoch = *epoch;
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.pull_epoch.get(&path) == Some(&epoch) {
                    this.pull_diagnostics(&path, cx);
                }
            });
        })
        .detach();
    }

    fn pull_diagnostics(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let Some(uri) = weep_lsp::uri(path) else {
            return;
        };
        for ix in self.servers_on(path) {
            let server = &self.smart.servers[ix];
            let pulls = weep_lsp::pull::pulls(&server.client);
            let Some(synced) = server.open.get(path).filter(|_| server.ready && pulls) else {
                continue;
            };
            let asked = synced.buffer_version;
            let (path, answered) = (path.to_path_buf(), uri.clone());
            self.request::<weep_lsp::pull::DocumentDiagnosticRequest>(
                ix,
                weep_lsp::pull::params(uri.clone()),
                move |this, result, cx| {
                    let Some(diagnostics) = result.ok().as_ref().and_then(weep_lsp::pull::items)
                    else {
                        return;
                    };
                    // The text moved on: the next answer is on its way.
                    let open = this.smart.servers.get(ix).and_then(|s| s.open.get(&path));
                    if open.is_none_or(|synced| synced.buffer_version != asked) {
                        return;
                    }
                    let params = lsp::PublishDiagnosticsParams {
                        uri: answered,
                        diagnostics,
                        version: None,
                    };
                    this.publish_diagnostics(ix, params, true, cx);
                },
            );
        }
    }

    /// Asks for the file's semantic tokens 250 ms after the last change
    /// (`editor.semanticHighlighting`).
    fn request_semantic_tokens(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !Self::settings(cx).editor_semantic_highlighting() {
            return;
        }
        let epoch = self
            .smart
            .tokens_epoch
            .entry(path.to_path_buf())
            .or_insert(0);
        *epoch += 1;
        let epoch = *epoch;
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.tokens_epoch.get(&path) == Some(&epoch) {
                    this.send_semantic_tokens_request(&path, cx);
                }
            });
        })
        .detach();
    }

    fn send_semantic_tokens_request(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let Some(ix) = self.serving(path, method::<SemanticTokensFullRequest>()) else {
            return;
        };
        let server = &self.smart.servers[ix];
        if !server.ready || server.client.semantic_tokens_legend().is_none() {
            return;
        }
        let Some(uri) = weep_lsp::uri(path) else {
            return;
        };
        let Some(synced) = server.open.get(path) else {
            return;
        };
        let buffer_version = synced.buffer_version;
        let path = path.to_path_buf();
        self.request::<SemanticTokensFullRequest>(
            ix,
            lsp::SemanticTokensParams {
                work_done_progress_params: no_progress(),
                partial_result_params: Default::default(),
                text_document: lsp::TextDocumentIdentifier { uri },
            },
            move |this, result, cx| {
                let Ok(value) = result else { return };
                let Some(ix) = this.serving(&path, method::<SemanticTokensFullRequest>()) else {
                    return;
                };
                let server = &this.smart.servers[ix];
                let Some(legend) = server.client.semantic_tokens_legend().cloned() else {
                    return;
                };
                let enc = server.client.encoding();
                let Some(synced) = server.open.get(&path) else {
                    return;
                };
                if synced.buffer_version != buffer_version {
                    // The text moved on; the next request is already scheduled.
                    return;
                }
                // Read and mapped onto the text off the main thread: a long
                // file's tokens took 80 ms there, a frame held up.
                let text = synced.text.clone();
                let work = cx.background_spawn(async move {
                    let Ok(Some(tokens)) =
                        serde_json::from_value::<Option<lsp::SemanticTokensResult>>(value)
                    else {
                        return None;
                    };
                    let data = match tokens {
                        lsp::SemanticTokensResult::Tokens(t) => t.data,
                        lsp::SemanticTokensResult::Partial(p) => p.data,
                    };
                    let index = LineIndex::new(&text);
                    let spans: Vec<SemanticSpan> = weep_lsp::semantic::decode(&data, &legend)
                        .into_iter()
                        .filter_map(|t| {
                            let attribute =
                                weep_lsp::semantic::fleet_attribute(&t.kind, &t.modifiers)?;
                            let line = index.line(t.line as usize)?;
                            let start = index.offset(lsp::Position::new(t.line, t.start), enc);
                            let end_col = weep_lsp::column_from_lsp(line, t.start + t.len, enc);
                            let end = index.offset(lsp::Position::new(t.line, 0), enc) + end_col;
                            (end > start).then_some(SemanticSpan {
                                range: start..end,
                                attribute,
                            })
                        })
                        .collect();
                    Some(spans)
                });
                cx.spawn(async move |this, cx| {
                    let Some(spans) = work.await else { return };
                    let _ = this.update(cx, |this, cx| {
                        let landed = this.smart.tokens_landed.entry(path.clone()).or_insert(0);
                        if *landed > buffer_version {
                            return;
                        }
                        *landed = buffer_version;
                        // The spans are of `buffer_version`'s text; the
                        // document moves them through the edits since.
                        if let Some(doc) = this.document_at(&path, cx) {
                            doc.update(cx, |d, cx| d.set_semantic_spans(buffer_version, spans, cx));
                        }
                    });
                })
                .detach();
            },
        );
    }

    /// Asks for the file's code lenses (Fleet's code vision) 250 ms after
    /// the last change; whether they show is `editor.showCodeVision`'s, read
    /// by the views, so the setting applies at once.
    fn request_code_vision(&mut self, path: &Path, cx: &mut Context<Self>) {
        let epoch = self.smart.lens_epoch.entry(path.to_path_buf()).or_insert(0);
        *epoch += 1;
        let epoch = *epoch;
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.lens_epoch.get(&path) == Some(&epoch) {
                    this.send_code_vision_request(&path, cx);
                }
            });
        })
        .detach();
    }

    /// `textDocument/codeLens`, then `codeLens/resolve` for each lens that
    /// came without its command (rust-analyzer's implementations); the
    /// titles land on the document together, runnables left to the gutter.
    fn send_code_vision_request(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let Some(ix) = self.serving(path, method::<CodeLensRequest>()) else {
            return;
        };
        let server = &self.smart.servers[ix];
        let provides = server
            .client
            .capabilities()
            .is_some_and(|c| c.code_lens_provider.is_some());
        if !server.ready || !provides {
            return;
        }
        let Some(uri) = weep_lsp::uri(path) else {
            return;
        };
        let Some(synced) = server.open.get(path) else {
            return;
        };
        let buffer_version = synced.buffer_version;
        let path = path.to_path_buf();
        let order = self.smart.lens_order.entry(path.clone()).or_default();
        order.0 += 1;
        let seq = order.0;
        self.request::<CodeLensRequest>(
            ix,
            lsp::CodeLensParams {
                text_document: lsp::TextDocumentIdentifier { uri },
                work_done_progress_params: no_progress(),
                partial_result_params: Default::default(),
            },
            move |this, result, cx| {
                let value = match result {
                    Ok(value) => value,
                    Err(e) => {
                        // Asked while the server was still loading: again.
                        if is_retry(&e) {
                            this.request_code_vision(&path, cx);
                        }
                        return;
                    }
                };
                let lenses: Vec<lsp::CodeLens> =
                    serde_json::from_value::<Option<Vec<lsp::CodeLens>>>(value)
                        .ok()
                        .flatten()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(weep_lsp::lens::shows)
                        .collect();
                // Each lens resolved (or as it came); the last answer in
                // hands them all to the document.
                let unresolved = lenses.iter().filter(|l| l.command.is_none()).count();
                let slots = Rc::new(RefCell::new(LensBatch {
                    waiting: unresolved,
                    lenses: vec![None; lenses.len()],
                    retry: false,
                }));
                for (i, lens) in lenses.into_iter().enumerate() {
                    if lens.command.is_some() {
                        slots.borrow_mut().lenses[i] = Some(lens);
                        continue;
                    }
                    let slots = slots.clone();
                    let path = path.clone();
                    this.request::<CodeLensResolve>(ix, lens, move |this, result, cx| {
                        let retry = result.as_ref().is_err_and(is_retry);
                        let resolved = result
                            .ok()
                            .and_then(|v| serde_json::from_value::<lsp::CodeLens>(v).ok());
                        let done = {
                            let mut s = slots.borrow_mut();
                            s.lenses[i] = resolved;
                            s.waiting -= 1;
                            s.retry |= retry;
                            s.waiting == 0
                        };
                        if done {
                            let (all, retry) = {
                                let mut s = slots.borrow_mut();
                                (std::mem::take(&mut s.lenses), s.retry)
                            };
                            this.set_code_vision(&path, buffer_version, seq, all, cx);
                            if retry {
                                this.request_code_vision(&path, cx);
                            }
                        }
                    });
                }
                if unresolved == 0 {
                    let all = std::mem::take(&mut slots.borrow_mut().lenses);
                    this.set_code_vision(&path, buffer_version, seq, all, cx);
                }
            },
        );
    }

    /// The resolved lenses as the document's code vision, when the text is
    /// still the one they were asked about (else the next answer will do)
    /// and no newer answer (`seq`) is shown already.
    fn set_code_vision(
        &mut self,
        path: &Path,
        buffer_version: u64,
        seq: u64,
        lenses: Vec<Option<lsp::CodeLens>>,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self
            .serving(path, method::<CodeLensRequest>())
            .map(|ix| &self.smart.servers[ix])
        else {
            return;
        };
        let enc = server.client.encoding();
        let Some(synced) = server.open.get(path) else {
            return;
        };
        if synced.buffer_version != buffer_version {
            return;
        }
        let order = self.smart.lens_order.entry(path.to_path_buf()).or_default();
        if seq < order.1 {
            return;
        }
        order.1 = seq;
        let index = LineIndex::new(&synced.text);
        let lenses: Vec<Lens> = lenses
            .into_iter()
            .flatten()
            .filter_map(|l| {
                let command = l.command?;
                (!weep_lsp::lens::is_runnable(&command)).then(|| Lens {
                    offset: index.offset(l.range.start, enc),
                    title: command.title.clone(),
                    command: std::sync::Arc::new(command),
                })
            })
            .collect();
        if let Some(doc) = self.document_at(path, cx) {
            doc.update(cx, |d, cx| d.set_code_vision(buffer_version, lenses, cx));
        }
    }

    /// A click on a code vision entry: its locations in the inline usages
    /// panel under the line (one is gone to straight away); another
    /// command goes to the server when it says it runs it.
    fn code_vision_clicked(
        &mut self,
        editor: &Entity<EditorView>,
        row: usize,
        lens: &Lens,
        cx: &mut Context<Self>,
    ) {
        // M12: the author's entry toggles the blame column (`authors.rs`).
        if lens.command.command == crate::code_author::COMMAND {
            return self.toggle_blame(editor.clone(), cx);
        }
        let Some(located) = self.locate(editor, Some(lens.offset), method::<CodeLensRequest>(), cx)
        else {
            return;
        };
        let locations = weep_lsp::lens::locations(&lens.command);
        if locations.is_empty() {
            let runs = self.smart.servers[located.server]
                .client
                .capabilities()
                .and_then(|c| c.execute_command_provider.as_ref())
                .is_some_and(|p| p.commands.contains(&lens.command.command));
            if runs {
                self.request::<ExecuteCommand>(
                    located.server,
                    lsp::ExecuteCommandParams {
                        command: lens.command.command.clone(),
                        arguments: lens.command.arguments.clone().unwrap_or_default(),
                        work_done_progress_params: no_progress(),
                    },
                    |_, _, _| {},
                );
            }
            return;
        }
        let enc = self.encoding_of(located.server);
        if let [only] = locations.as_slice() {
            if let Some(path) = weep_lsp::path(&only.uri) {
                let (range, _) = self.target_range(&path, only.range, enc, cx);
                self.record_history(cx);
                self.goto_position(path, range, cx);
            }
            return;
        }
        let files = self.usage_files(locations, enc, cx);
        let title = weep_lsp::lens::heading(&lens.title);
        self.show_usages(editor, row, title, files, cx);
    }

    /// Locations grouped by file for the inline usages panel: the active
    /// file first, then by path and position (estimate), each line trimmed
    /// as the list shows it.
    fn usage_files(
        &self,
        locations: Vec<lsp::Location>,
        enc: Encoding,
        cx: &mut Context<Self>,
    ) -> Vec<crate::usages::UsageFile> {
        let locations = locations.into_iter().map(|l| (l, enc)).collect();
        self.usage_files_of(locations, cx)
    }

    /// [`Workspace::usage_files`] of locations each in its own server's
    /// encoding (several servers' answers laid together); one place two
    /// servers both name is listed once.
    fn usage_files_of(
        &self,
        locations: Vec<(lsp::Location, Encoding)>,
        cx: &mut Context<Self>,
    ) -> Vec<crate::usages::UsageFile> {
        let active = self.active_editor().and_then(|e| e.read(cx).path(cx));
        let mut found: Vec<(PathBuf, lsp::Range, Encoding)> = locations
            .into_iter()
            .filter_map(|(l, enc)| weep_lsp::path(&l.uri).map(|p| (p, l.range, enc)))
            .collect();
        found.sort_by_key(|(path, range, _)| {
            (
                active.as_deref() != Some(path.as_path()),
                path.clone(),
                range.start,
            )
        });
        let mut files: Vec<crate::usages::UsageFile> = Vec::new();
        // Each file's text read and its lines found once (the open
        // document's, else the disk's), not once a usage.
        let mut i = 0;
        while i < found.len() {
            let path = found[i].0.clone();
            let end = i + found[i..].iter().take_while(|(p, _, _)| *p == path).count();
            let open = self.document_at(&path, cx).is_some();
            let text = match self.document_at(&path, cx) {
                Some(doc) => doc.read(cx).buffer.text(),
                None => weep_text::normalise_endings(
                    &std::fs::read_to_string(&path).unwrap_or_default(),
                )
                .into_owned(),
            };
            let index = LineIndex::new(&text);
            // One place two servers name, each in its own encoding, is
            // listed once: by its char range.
            let mut seen: std::collections::HashSet<Range<usize>> = Default::default();
            let mut usages = Vec::new();
            for (_, range, enc) in &found[i..end] {
                let chars = index.range(*range, *enc);
                if !seen.insert(chars.clone()) {
                    continue;
                }
                let line = index.line(range.start.line as usize).unwrap_or("");
                let indent = line.chars().take_while(|c| c.is_whitespace()).count();
                let start_col =
                    weep_lsp::position::column_from_lsp(line, range.start.character, *enc)
                        .saturating_sub(indent);
                usages.push(crate::usages::Usage {
                    hit: start_col..start_col + chars.len(),
                    range: chars,
                    open_row: open.then_some(range.start.line as usize),
                    text: line.chars().skip(indent).collect(),
                });
            }
            files.push(crate::usages::UsageFile {
                dir: crate::usages::dir_of(&self.root, &path),
                path,
                usages,
            });
            i = end;
        }
        files
    }

    // ---- positions ---------------------------------------------------------------------

    /// The caret (or `offset`) of an editor as the server wants it, when
    /// the document has a ready server.
    fn locate(
        &self,
        editor: &Entity<EditorView>,
        offset: Option<usize>,
        method: &str,
        cx: &mut App,
    ) -> Option<Located> {
        let path = editor.read(cx).path(cx)?;
        let server = self.serving(&path, method)?;
        self.locate_at(server, editor, offset, cx)
    }

    /// The caret (or `offset`) of an editor as `server` wants it, when it
    /// is ready.
    fn locate_at(
        &self,
        server: usize,
        editor: &Entity<EditorView>,
        offset: Option<usize>,
        cx: &mut App,
    ) -> Option<Located> {
        let path = editor.read(cx).path(cx)?;
        let s = self.smart.servers.get(server)?;
        // M10: nothing is asked about a text the server does not have yet.
        if !s.ready || self.rename_holds(&path) {
            return None;
        }
        let enc = s.client.encoding();
        let uri = weep_lsp::uri(&path)?;
        let (position, version) = editor.update(cx, |e, cx| {
            let offset = offset.unwrap_or_else(|| e.caret(cx));
            let doc = e.document.read(cx);
            (sent(&doc.buffer, offset, enc), doc.buffer.version())
        });
        Some(Located {
            server,
            uri,
            position,
            version,
            path,
        })
    }

    fn encoding_of(&self, server: usize) -> Encoding {
        self.smart
            .servers
            .get(server)
            .map(|s| s.client.encoding())
            .unwrap_or_default()
    }

    // ---- the editors' events --------------------------------------------------------

    /// The M7 events of a view: each becomes a request whose answer goes
    /// back to the view.
    pub(super) fn on_smart_editor_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &EditorEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::CloseInterline
                if self.smart.usages.as_ref().is_some_and(|(e, _)| e == editor) =>
            {
                self.close_usages(cx);
            }
            EditorEvent::Rename(event) => self.on_rename_event(editor, *event, cx),
            // Typed or asked for (`completion`), the same lanes in the same
            // order ([`completion_lane`]).
            EditorEvent::Completion { explicit } => self.complete(editor, *explicit, cx),
            // M9: a manifest's accepted and resolved completions and its
            // problems' fixes are answered by the manifest help's own
            // subscription (`manifest_editor_event`), so none of them is
            // asked of a server here; but a completion the file's server
            // gave where the help had nothing to say (the web pack's
            // `package.json` beside the JSON server) is the server's.
            EditorEvent::Accepted { .. } | EditorEvent::ResolveCompletion(_)
                if self.manifest_owns(editor) && !self.manifest_served(editor) => {}
            EditorEvent::ProblemFixes(_)
            | EditorEvent::ApplyProblemFix { .. }
            | EditorEvent::QuickFixPreview { .. }
                if self.manifest_owns(editor) => {}
            EditorEvent::Accepted { .. }
            | EditorEvent::ResolveCompletion(_)
            | EditorEvent::ProblemFixes(_)
            | EditorEvent::ApplyProblemFix { .. }
            | EditorEvent::QuickFixPreview { .. }
                if self.sql_owns(editor, cx) =>
            {
                self.sql_editor_event(editor, event, cx)
            }
            EditorEvent::SignatureHelp => self.request_signature(editor, cx),
            // M8: while a debug session is stopped, the pointer's hover is the
            // debug panel's value popup, not the documentation.
            EditorEvent::Hover { mouse: true, .. }
                if crate::debugger::Debugger::global(cx)
                    .read(cx)
                    .active()
                    .is_some_and(|s| s.read(cx).state.is_stopped()) => {}
            EditorEvent::Hover { offset, mouse } => {
                self.request_hover(editor, Some(*offset), *mouse, cx)
            }
            EditorEvent::GoToDefinition { offset } => {
                self.goto_definition(editor, Some(*offset), false, cx)
            }
            EditorEvent::ProblemFixes(ix) => self.request_problem_fixes(editor, *ix, cx),
            // M10: the quick fixes popup.
            EditorEvent::QuickFixPreview { source, item } => {
                self.preview_quick_fix(editor, *source, *item, cx)
            }
            EditorEvent::ApplyQuickFix { item } => {
                let quick_fix = self.smart.quick_fix.as_ref();
                let fixes = quick_fix.filter(|(e, _)| e == editor);
                if let Some(fix) = fixes.and_then(|(_, fixes)| fixes.get(*item).cloned()) {
                    self.apply_fix(fix, cx);
                }
            }
            EditorEvent::ApplyProblemFix { problem, fix } => {
                // The fixes of the problem asked about, while it is still
                // the one at that index (`editor/smart.rs`, `FixKey`).
                let fix = editor.update(cx, |e, cx| e.problem_fix(*problem, *fix, cx));
                if let Some((_, fix)) = fix {
                    // M10: nothing is applied to a text the server lacks.
                    let path = editor.read(cx).path(cx);
                    let ready = self.smart.servers.get(fix.server).is_some_and(|s| s.ready);
                    if ready && path.is_some_and(|p| !self.rename_holds(&p)) {
                        self.apply_fix(fix, cx);
                    }
                }
            }
            EditorEvent::ResolveCompletion(ix) => self.resolve_completion(editor, *ix, cx),
            EditorEvent::CodeVision { row, lens } => {
                self.code_vision_clicked(editor, *row, lens, cx)
            }
            EditorEvent::Accepted {
                command: Some(command),
            } => {
                if command.command.ends_with("triggerParameterHints") {
                    self.request_signature(editor, cx);
                } else if let Some(located) =
                    self.locate(editor, None, method::<CompletionRequest>(), cx)
                {
                    self.request::<ExecuteCommand>(
                        located.server,
                        lsp::ExecuteCommandParams {
                            command: command.command.clone(),
                            arguments: command.arguments.clone().unwrap_or_default(),
                            work_done_progress_params: no_progress(),
                        },
                        |_, _, _| {},
                    );
                }
            }
            _ => {}
        }
    }

    /// Completion at `editor`'s caret, typed (`explicit` false) or asked
    /// for by `completion` and `smart-completion`: the one way into every
    /// lane.
    fn complete(&mut self, editor: &Entity<EditorView>, explicit: bool, cx: &mut Context<Self>) {
        let lane = completion_lane(self.manifest_owns(editor), self.sql_owns(editor, cx));
        match lane {
            CompletionLane::Manifest => {
                // Where the help has nothing to say (outside a `package.json`'s
                // dependencies), a server of the file's language answers, if
                // one runs on it (the JSON server's keys and values).
                let helped = self.manifest_complete(editor, explicit, cx);
                let served = !helped
                    && editor
                        .read(cx)
                        .path(cx)
                        .is_some_and(|p| !self.servers_of(&p).is_empty());
                self.set_manifest_served(editor, served);
                if served {
                    self.request_completion(editor, explicit, cx);
                }
            }
            CompletionLane::Sql => self.sql_completion(editor, explicit, cx),
            CompletionLane::Server => self.request_completion(editor, explicit, cx),
        }
    }

    /// A language server's completion, the file's snippets merged in; with
    /// no server, the snippets alone.
    fn request_completion(
        &mut self,
        editor: &Entity<EditorView>,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        // The web pack's step 7: every server on the file that completes
        // is asked, and their items are shown together in the row's
        // order (a component's TypeScript, its framework's, Tailwind's).
        let located: Vec<Located> = self
            .answering_all(&path, method::<CompletionRequest>())
            .into_iter()
            .filter_map(|server| self.locate_at(server, editor, None, cx))
            .collect();
        if located.is_empty() {
            // M10: no server: the file's snippets alone (`editor/snippet.rs`).
            editor.update(cx, |e, cx| e.show_snippet_completions(explicit, cx));
            return;
        }
        let version = located[0].version;
        let target = editor.clone();
        let show = move |this: &mut Workspace,
                         answers: Vec<(Vec<Candidate>, bool)>,
                         cx: &mut Context<Workspace>| {
            // A manifest's view whose newest completion went to its help
            // since: this late answer would be shown in the help's lane
            // and its items accepted by the help.
            if this.manifest_owns(&target) && !this.manifest_served(&target) {
                return;
            }
            let is_incomplete = answers.iter().any(|(_, incomplete)| *incomplete);
            let candidates: Vec<Candidate> =
                answers.into_iter().flat_map(|(items, _)| items).collect();
            target.update(cx, |e, cx| {
                e.show_completions(candidates, version, is_incomplete, explicit, cx)
            });
        };
        let empty: fn(&(Vec<Candidate>, bool)) -> bool = |(items, _)| items.is_empty();
        let gather = Rc::new(RefCell::new(Gather::new(located.len(), show, empty)));
        // Of several, one that does not answer in time is left out (and its
        // late answer dropped) when another found something, as for the
        // code actions; an empty early answer waits for the rest.
        if located.len() > 1 {
            self.gather_waits(
                gather.clone(),
                |this, (all, show), cx| show(this, all, cx),
                cx,
            );
        }
        for (place, located) in located.into_iter().enumerate() {
            let gather = gather.clone();
            self.request_completion_of(editor, located, explicit, cx, move |this, answer, cx| {
                let all = gather.borrow_mut().answer(place, answer);
                if let Some((all, show)) = all {
                    show(this, all, cx);
                }
            });
        }
    }

    /// One server's completion at `located`: its items as candidates and
    /// whether the list is incomplete.
    fn request_completion_of(
        &mut self,
        editor: &Entity<EditorView>,
        located: Located,
        explicit: bool,
        cx: &mut Context<Self>,
        reply: impl FnOnce(&mut Workspace, (Vec<Candidate>, bool), &mut Context<Workspace>) + 'static,
    ) {
        let enc = self.encoding_of(located.server);
        // The char before the caret, when it is one of the server's triggers.
        let trigger = {
            let e = editor.read(cx);
            let doc = e.document.read(cx);
            let at = lsp::Range::new(located.position, located.position);
            let caret = received(&doc.buffer, at, enc).start;
            caret.checked_sub(1).and_then(|i| doc.buffer.char_at(i))
        }
        .filter(|c| {
            self.smart.servers[located.server]
                .client
                .completion_triggers()
                .iter()
                .any(|t| t.starts_with(*c))
        });
        let context = Some(match (explicit, trigger) {
            (false, Some(c)) => lsp::CompletionContext {
                trigger_kind: lsp::CompletionTriggerKind::TRIGGER_CHARACTER,
                trigger_character: Some(c.to_string()),
            },
            _ => lsp::CompletionContext {
                trigger_kind: lsp::CompletionTriggerKind::INVOKED,
                trigger_character: None,
            },
        });
        let server = located.server;
        let path = located.path.clone();
        self.request::<CompletionRequest>(
            server,
            lsp::CompletionParams {
                text_document_position: lsp::TextDocumentPositionParams {
                    text_document: lsp::TextDocumentIdentifier { uri: located.uri },
                    position: located.position,
                },
                work_done_progress_params: no_progress(),
                partial_result_params: Default::default(),
                context,
            },
            move |this, result, cx| {
                let answer = result
                    .ok()
                    .and_then(|v| serde_json::from_value::<Option<lsp::CompletionResponse>>(v).ok())
                    .flatten();
                let (items, is_incomplete) = match answer {
                    Some(lsp::CompletionResponse::Array(items)) => (items, false),
                    Some(lsp::CompletionResponse::List(list)) => (list.items, list.is_incomplete),
                    None => (Vec::new(), false),
                };
                let candidates = this
                    .smart
                    .servers
                    .get(server)
                    .and_then(|s| Some((s.client.encoding(), s.open.get(&path)?)))
                    .map(|(enc, synced)| {
                        let index = LineIndex::new(&synced.text);
                        items
                            .iter()
                            .map(|item| {
                                let replace = match &item.text_edit {
                                    Some(lsp::CompletionTextEdit::Edit(e)) => {
                                        Some(index.range(e.range, enc))
                                    }
                                    Some(lsp::CompletionTextEdit::InsertAndReplace(e)) => {
                                        Some(index.range(e.replace, enc))
                                    }
                                    None => None,
                                };
                                let additional = item
                                    .additional_text_edits
                                    .as_ref()
                                    .map(|edits| weep_lsp::changes(&synced.text, edits, enc))
                                    .unwrap_or_default();
                                Candidate {
                                    item: item.clone(),
                                    server: Some(server),
                                    replace,
                                    additional,
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                reply(this, (candidates, is_incomplete), cx);
            },
        );
    }

    fn resolve_completion(
        &mut self,
        editor: &Entity<EditorView>,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        // The item of the popup open now, and the server that offered it.
        let Some((serial, candidate)) = editor.read(cx).completion_item(ix) else {
            return;
        };
        let item = candidate.item;
        let editor = editor.clone();
        let finish = move |item: lsp::CompletionItem,
                           editor: &Entity<EditorView>,
                           cx: &mut Context<Self>| {
            let mut md = String::new();
            if let Some(detail) = &item.detail {
                md.push_str("```\n");
                md.push_str(detail);
                md.push_str("\n```\n\n");
            }
            if let Some(doc) = &item.documentation {
                md.push_str(&weep_lsp::markup::documentation_markdown(doc));
            }
            let lines = weep_lsp::markup::lines(&md);
            editor.update(cx, |e, cx| e.set_completion_docs(serial, ix, lines, cx));
        };
        let server = candidate.server.filter(|&s| {
            self.smart
                .servers
                .get(s)
                .is_some_and(|s| s.ready && !s.exited)
        });
        let Some(server) = server.filter(|_| item.documentation.is_none() && item.data.is_some())
        else {
            finish(item, &editor, cx);
            return;
        };
        self.request::<ResolveCompletionItem>(server, item.clone(), move |_, result, cx| {
            let resolved = result
                .ok()
                .and_then(|v| serde_json::from_value::<lsp::CompletionItem>(v).ok())
                .unwrap_or(item);
            finish(resolved, &editor, cx);
        });
    }

    fn request_signature(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let Some(located) = self.locate(editor, None, method::<SignatureHelpRequest>(), cx) else {
            return;
        };
        let editor = editor.clone();
        self.request::<SignatureHelpRequest>(
            located.server,
            lsp::SignatureHelpParams {
                context: None,
                text_document_position_params: lsp::TextDocumentPositionParams {
                    text_document: lsp::TextDocumentIdentifier { uri: located.uri },
                    position: located.position,
                },
                work_done_progress_params: no_progress(),
            },
            move |_, result, cx| {
                let help = result
                    .ok()
                    .and_then(|v| serde_json::from_value::<Option<lsp::SignatureHelp>>(v).ok())
                    .flatten();
                editor.update(cx, |e, cx| e.show_signature(help, cx));
            },
        );
    }

    fn request_hover(
        &mut self,
        editor: &Entity<EditorView>,
        offset: Option<usize>,
        mouse: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        // The web pack's step 7: of several servers, the first in the
        // row's order that has something to say (vtsls in a component's
        // script, Vue's server in its template).
        let servers = self.answering_all(&path, method::<HoverRequest>());
        let anchor = offset.unwrap_or_else(|| editor.update(cx, |e, cx| e.caret(cx)));
        let target = editor.clone();
        self.ask_in_turn::<HoverRequest>(
            editor,
            offset,
            servers.into(),
            Rc::new(|located: &Located| lsp::HoverParams {
                text_document_position_params: lsp::TextDocumentPositionParams {
                    text_document: lsp::TextDocumentIdentifier {
                        uri: located.uri.clone(),
                    },
                    position: located.position,
                },
                work_done_progress_params: no_progress(),
            }),
            Box::new(move |this, located, result, cx| {
                let editor = target;
                let server = located.server;
                let hover = result
                    .ok()
                    .and_then(|v| serde_json::from_value::<Option<lsp::Hover>>(v).ok())
                    .flatten();
                let enc = this.encoding_of(server);
                let (lines, range) = match hover {
                    Some(h) => {
                        let lines = weep_lsp::markup::lines(&weep_lsp::markup::hover_markdown(&h));
                        let range = h.range.map(|r| {
                            let e = editor.read(cx);
                            received(&e.document.read(cx).buffer, r, enc)
                        });
                        (lines, range)
                    }
                    None => (Vec::new(), None),
                };
                editor.update(cx, |e, cx| e.show_hover(lines, anchor, range, mouse, cx));
            }),
            cx,
        );
    }

    // ---- navigation -----------------------------------------------------------------

    fn current_position(&self, cx: &mut App) -> Option<(PathBuf, usize)> {
        let editor = self.active_editor()?.clone();
        editor.update(cx, |e, cx| e.path(cx).map(|p| (p, e.caret(cx))))
    }

    /// Before a jump: the present becomes the newest history entry.
    pub(super) fn record_history(&mut self, cx: &mut App) {
        // M12: the same place is a recent location.
        self.locations_before_jump(cx);
        if let Some(position) = self.current_position(cx) {
            let keep = self.smart.history_ix.min(self.smart.history.len());
            self.smart.history.truncate(keep);
            if self.smart.history.last() != Some(&position) {
                self.smart.history.push(position);
            }
            self.smart.history_ix = self.smart.history.len();
        }
    }

    fn goto_position(&mut self, path: PathBuf, range: Range<usize>, cx: &mut Context<Self>) {
        self.open_path(path, false, cx);
        if let Some(editor) = self.active_editor().cloned() {
            editor.update(cx, |e, cx| e.select_range(range, cx));
        }
        self.focus_active_editor(cx);
    }

    pub(super) fn back(&mut self, _: &Back, _: &mut Window, cx: &mut Context<Self>) {
        if self.smart.history.is_empty() || self.smart.history_ix == 0 {
            return;
        }
        if self.smart.history_ix >= self.smart.history.len() {
            // Leaving the present: remember it so `forward` returns.
            if let Some(position) = self.current_position(cx) {
                if self.smart.history.last() != Some(&position) {
                    self.smart.history.push(position);
                }
            }
            self.smart.history_ix = self.smart.history.len() - 1;
            if self.smart.history_ix == 0 {
                return;
            }
        }
        self.smart.history_ix -= 1;
        let (path, offset) = self.smart.history[self.smart.history_ix].clone();
        self.goto_position(path, offset..offset, cx);
    }

    pub(super) fn forward(&mut self, _: &Forward, _: &mut Window, cx: &mut Context<Self>) {
        if self.smart.history_ix + 1 >= self.smart.history.len() {
            return;
        }
        self.smart.history_ix += 1;
        let (path, offset) = self.smart.history[self.smart.history_ix].clone();
        self.goto_position(path, offset..offset, cx);
    }

    /// `go-to-declaration` and `go-to-type-declaration`: one target opens,
    /// several list in a popup.
    fn goto_definition(
        &mut self,
        editor: &Entity<EditorView>,
        offset: Option<usize>,
        type_def: bool,
        cx: &mut Context<Self>,
    ) {
        let asked = if type_def {
            method::<GotoTypeDefinition>()
        } else {
            method::<GotoDefinition>()
        };
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        // The web pack's step 7: of several servers, the first in the
        // row's order that knows a declaration.
        let servers = self.answering_all(&path, asked);
        let params = Rc::new(|located: &Located| lsp::GotoDefinitionParams {
            text_document_position_params: lsp::TextDocumentPositionParams {
                text_document: lsp::TextDocumentIdentifier {
                    uri: located.uri.clone(),
                },
                position: located.position,
            },
            work_done_progress_params: no_progress(),
            partial_result_params: Default::default(),
        });
        let title = if type_def {
            "Type Declaration"
        } else {
            "Declaration"
        };
        let reply = move |this: &mut Workspace,
                          located: Located,
                          result: Result<Value, ResponseError>,
                          cx: &mut Context<Workspace>| {
            // Asked from the caret on the declaration itself, Fleet lists the
            // usages instead of going nowhere (M10 pass, `declondecl-81.png`).
            let asked =
                (offset.is_none() && !type_def).then(|| (located.uri.clone(), located.position));
            // The web pack: where there is no declaration, a link is followed.
            let link = (!type_def).then(|| (located.path.clone(), located.position));
            let server = located.server;
            let answer = result
                .ok()
                .and_then(|v| serde_json::from_value::<Option<lsp::GotoDefinitionResponse>>(v).ok())
                .flatten();
            let targets: Vec<(lsp::Url, lsp::Range)> = match answer {
                Some(lsp::GotoDefinitionResponse::Scalar(l)) => vec![(l.uri, l.range)],
                Some(lsp::GotoDefinitionResponse::Array(ls)) => {
                    ls.into_iter().map(|l| (l.uri, l.range)).collect()
                }
                Some(lsp::GotoDefinitionResponse::Link(links)) => links
                    .into_iter()
                    .map(|l| (l.target_uri, l.target_selection_range))
                    .collect(),
                None => Vec::new(),
            };
            if let (Some((uri, at)), [(target, range)]) = (&asked, targets.as_slice()) {
                if target == uri && range.start <= *at && *at <= range.end {
                    this.find_usages_at_caret(cx);
                    return;
                }
            }
            if let (Some((path, position)), true) = (link, targets.is_empty()) {
                this.follow_link(path, position, cx);
                return;
            }
            let enc = this.encoding_of(server);
            this.open_targets(title, targets, enc, cx);
        };
        let (servers, reply) = (servers.into(), Box::new(reply));
        if type_def {
            self.ask_in_turn::<GotoTypeDefinition>(editor, offset, servers, params, reply, cx);
        } else {
            self.ask_in_turn::<GotoDefinition>(editor, offset, servers, params, reply, cx);
        }
    }

    /// The web pack's step 7: the servers on `path` that answer `method`,
    /// ready or not, in the row's order; a file's one server is asked
    /// whatever it says it answers, as [`Workspace::serving`] does.
    fn answering_all(&self, path: &Path, method: &str) -> Vec<usize> {
        let on = self.servers_on(path);
        if on.len() <= 1 {
            return on;
        }
        let provides = |ix: &usize| self.smart.servers[*ix].client.provides(method);
        let answering: Vec<usize> = on.iter().copied().filter(provides).collect();
        if answering.is_empty() {
            on[..1].to_vec()
        } else {
            answering
        }
    }

    /// The waits of a question asked of several servers ([`Gather`]): at
    /// [`CODE_ACTIONS_WAIT`] what was found is handed to `hand`, else at
    /// [`ASKED_WAIT`] whatever arrived; an answer in between that finds
    /// something, or the last, is the gathering's own.
    fn gather_waits<T: 'static, W: 'static>(
        &mut self,
        gather: Rc<RefCell<Gather<T, W>>>,
        hand: impl FnOnce(&mut Workspace, (Vec<T>, W), &mut Context<Workspace>) + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CODE_ACTIONS_WAIT).await;
            let arrived = gather.borrow_mut().overdue();
            if let Some(arrived) = arrived {
                let _ = this.update(cx, |this, cx| hand(this, arrived, cx));
                return;
            }
            cx.background_executor()
                .timer(ASKED_WAIT.saturating_sub(CODE_ACTIONS_WAIT))
                .await;
            let arrived = gather.borrow_mut().given_up();
            if let Some(arrived) = arrived {
                let _ = this.update(cx, |this, cx| hand(this, arrived, cx));
            }
        })
        .detach();
    }

    /// The web pack's step 7: asks the first of `servers` that is ready;
    /// an empty answer (`null`, `[]`, a hover with no text) goes on to the
    /// next, and the last answer, empty or not, is `reply`'s.
    fn ask_in_turn<R: lsp::request::Request>(
        &mut self,
        editor: &Entity<EditorView>,
        offset: Option<usize>,
        mut servers: VecDeque<usize>,
        params: TurnParams<R>,
        reply: TurnReply,
        cx: &mut Context<Self>,
    ) where
        R::Params: serde::Serialize,
    {
        while let Some(server) = servers.pop_front() {
            let Some(located) = self.locate_at(server, editor, offset, cx) else {
                continue;
            };
            let asked = params(&located);
            let editor = editor.clone();
            self.request::<R>(server, asked, move |this, result, cx| {
                let empty = result.as_ref().map_or(true, answer_is_empty);
                if empty && !servers.is_empty() {
                    this.ask_in_turn::<R>(&editor, offset, servers, params, reply, cx);
                } else {
                    reply(this, located, result, cx);
                }
            });
            return;
        }
    }

    /// A target's range as char offsets, and its line: through the open
    /// document, else the file on disk.
    fn target_range(
        &self,
        path: &Path,
        range: lsp::Range,
        enc: Encoding,
        cx: &App,
    ) -> (Range<usize>, String) {
        if let Some(doc) = self.document_at(path, cx) {
            return target_in(&doc.read(cx).buffer.text(), range, enc);
        }
        let text = std::fs::read_to_string(path).unwrap_or_default();
        closed_target(&text, range, enc)
    }

    /// Opens the one target, or lists them (M7 estimate: a popup in the
    /// Goto frame).
    fn open_targets(
        &mut self,
        title: &str,
        targets: Vec<(lsp::Url, lsp::Range)>,
        enc: Encoding,
        cx: &mut Context<Self>,
    ) {
        let targets: Vec<(PathBuf, lsp::Range)> = targets
            .into_iter()
            .filter_map(|(uri, range)| weep_lsp::path(&uri).map(|p| (p, range)))
            .collect();
        if targets.is_empty() {
            return;
        }
        if targets.len() == 1 {
            let (path, range) = targets.into_iter().next().expect("one");
            let (chars, _) = self.target_range(&path, range, enc, cx);
            self.record_history(cx);
            self.goto_position(path, chars, cx);
            return;
        }
        let rows: Vec<(ListRow, (PathBuf, Range<usize>))> = targets
            .into_iter()
            .map(|(path, range)| {
                let (chars, line) = self.target_range(&path, range, enc, cx);
                let rel = relative_display(&self.root, &path);
                (
                    ListRow {
                        icon: Some(icon_for(&path)),
                        text: line.into(),
                        detail: None,
                        right: Some(format!("{rel}:{}", range.start.line + 1).into()),
                        dirty: false,
                    },
                    (path, chars),
                )
            })
            .collect();
        self.show_list(title.to_string(), rows, cx);
    }

    /// Fleet's inline usages: the panel laid under `row` in `editor`, focused.
    fn show_usages(
        &mut self,
        editor: &Entity<EditorView>,
        row: usize,
        title: String,
        files: Vec<crate::usages::UsageFile>,
        cx: &mut Context<Self>,
    ) {
        self.close_usages(cx);
        let open_document = self.open_document_fn(cx);
        let panel = cx.new(|cx| crate::usages::UsagesPanel::new(title, files, open_document, cx));
        cx.subscribe(
            &panel,
            |this, panel, event: &crate::usages::UsagesEvent, cx| {
                if this.smart.usages.as_ref().map(|(_, p)| p) != Some(&panel) {
                    return;
                }
                match event {
                    crate::usages::UsagesEvent::Close => {
                        this.close_usages(cx);
                        this.focus_active_editor(cx);
                    }
                    crate::usages::UsagesEvent::Open(path, range) => {
                        let (path, range) = (path.clone(), range.clone());
                        this.close_usages(cx);
                        this.record_history(cx);
                        this.goto_position(path, range, cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
        let view: gpui::AnyView = panel.clone().into();
        editor.update(cx, |e, cx| {
            e.set_interline(Some((row, crate::usages::block_height, view)), cx)
        });
        let handle = panel.read(cx).focus_handle(cx);
        self.smart.usages = Some((editor.clone(), panel));
        self.focus_later(handle, cx);
        cx.notify();
    }

    /// Takes the inline usages out of their editor.
    pub(super) fn close_usages(&mut self, cx: &mut Context<Self>) {
        if let Some((editor, _)) = self.smart.usages.take() {
            editor.update(cx, |e, cx| e.set_interline(None, cx));
        }
    }

    fn show_list(
        &mut self,
        title: String,
        rows: Vec<(ListRow, (PathBuf, Range<usize>))>,
        cx: &mut Context<Self>,
    ) {
        let (list_rows, targets): (Vec<ListRow>, Vec<(PathBuf, Range<usize>)>) =
            rows.into_iter().unzip();
        let popup = cx.new(|cx| ListPopup::new(title, list_rows, cx));
        cx.subscribe(&popup, |this, popup, event: &ListPopupEvent, cx| {
            if this.smart.list.as_ref() != Some(&popup) {
                return;
            }
            match event {
                ListPopupEvent::Open(ix) => {
                    let target = this.smart.list_targets.get(*ix).cloned();
                    this.smart.list = None;
                    if let Some((path, range)) = target {
                        this.record_history(cx);
                        this.goto_position(path, range, cx);
                    } else {
                        this.focus_active_editor(cx);
                    }
                }
                ListPopupEvent::Cancel => {
                    this.smart.list = None;
                    this.focus_active_editor(cx);
                }
                // Only the switcher form has a ×.
                ListPopupEvent::Close(_) => {}
            }
            cx.notify();
        })
        .detach();
        let handle = popup.read(cx).focus_handle(cx);
        self.smart.list = Some(popup);
        self.smart.list_targets = targets;
        self.focus_later(handle, cx);
        cx.notify();
    }

    pub(super) fn smart_overlays(
        &self,
        theme: &Theme,
        m: &Metrics,
        ws: Entity<Workspace>,
        window: &Window,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some(list) = &self.smart.list {
            out.push(list.clone().into_any_element());
        }
        out.extend(self.render_smart_card(theme, m, ws, window));
        out
    }

    // ---- edits ----------------------------------------------------------------------

    /// Applies a server's workspace edit to every file or, when it cannot,
    /// to none: says why, also to the user.
    fn apply_workspace_edit(
        &mut self,
        server: usize,
        edit: &lsp::WorkspaceEdit,
        source: Source,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let result = self.try_workspace_edit(server, edit, source, cx);
        if let Err(reason) = &result {
            self.notify_error("Edit not applied", reason.clone(), cx);
        }
        result
    }

    /// Open documents are edited through their editor in one undo step
    /// each, other files on disk. All that can fail comes before the
    /// documents' edits, and every check before any file is written.
    fn try_workspace_edit(
        &mut self,
        server: usize,
        edit: &lsp::WorkspaceEdit,
        source: Source,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(enc) = self.smart.servers.get(server).map(|s| s.client.encoding()) else {
            return Err("The server has stopped".into());
        };
        if weep_lsp::has_file_operations(edit) {
            return Err("It creates, renames or deletes files, which WEEP does not do".into());
        }
        let mut documents = Vec::new();
        let mut closed = Vec::new();
        for file in weep_lsp::workspace_edit_files(edit) {
            let Some(path) = weep_lsp::path(&file.uri) else {
                return Err(format!("{} is not a file", file.uri));
            };
            let document = self.document_at(&path, cx);
            match &document {
                Some(document) => documents.push((document.clone(), path.clone(), file.edits)),
                None => closed.push(Rewrite::new(&path, &file.edits, enc)?),
            }
            // After the file was read, which a change would come before.
            let state = self.file_state(server, &path, document.as_ref(), cx);
            if is_stale(&path, file.version, source, &self.smart.versions, &state) {
                let path = relative_display(&self.root, &path);
                return Err(format!("{path} has changed since the server read it"));
            }
        }
        weep_lsp::rewrite_files(&closed)?;
        for (document, path, edits) in documents {
            let text = document.read(cx).buffer.text();
            let changes = weep_lsp::changes(&text, &edits, enc);
            if let Some(editor) = self.editor_for_path(&path, cx) {
                let edits: Vec<(Range<usize>, String)> =
                    changes.into_iter().map(|c| (c.range, c.text)).collect();
                editor.update(cx, |e, cx| e.replace_ranges_in_place(edits, cx));
            } else {
                let new_text = weep_lsp::apply(&text, &changes);
                document.update(cx, |d, cx| d.edit(cx, |b| b.set_text(&new_text)));
            }
            // Before the action's command, or the answer to the server.
            self.smart_document_changed(&document, cx);
        }
        Ok(())
    }

    /// What `is_stale` compares an edit of `path` with, `document` being
    /// the one open there.
    fn file_state(
        &self,
        server: usize,
        path: &Path,
        document: Option<&Entity<Document>>,
        cx: &App,
    ) -> FileState {
        let synced = self.smart.servers.get(server);
        let synced = synced.and_then(|s| s.open.get(path));
        let document = document.map(|d| d.read(cx));
        FileState {
            sent: synced.zip(document).map(|(synced, d)| Sent {
                opened: synced.opened,
                version: synced.version,
                current: synced.buffer_version == d.buffer.version(),
            }),
            unsaved: document.is_some_and(|d| d.is_dirty() || d.conflict || d.disk_changed()),
            modified: std::fs::metadata(path).and_then(|m| m.modified()).ok(),
        }
    }

    fn apply_fix(&mut self, fix: Fix, cx: &mut Context<Self>) {
        self.apply_action(fix.server, fix.asked, fix.action, cx);
    }

    /// Applies an action of the answer to a request sent at `asked`.
    fn apply_action(
        &mut self,
        server: usize,
        asked: Moment,
        action: lsp::CodeActionOrCommand,
        cx: &mut Context<Self>,
    ) {
        match action {
            lsp::CodeActionOrCommand::Command(command) => self.run_command(server, command),
            lsp::CodeActionOrCommand::CodeAction(action) => {
                if let Some(edit) = &action.edit {
                    let source = Source::Answer(&asked);
                    if self.apply_workspace_edit(server, edit, source, cx).is_err() {
                        return;
                    }
                    if let Some(command) = action.command {
                        self.run_command(server, command);
                    }
                } else if action.data.is_some() {
                    self.request::<CodeActionResolveRequest>(
                        server,
                        action,
                        move |this, result, cx| {
                            if let Ok(resolved) = result.and_then(|v| {
                                serde_json::from_value::<lsp::CodeAction>(v)
                                    .map_err(|e| ResponseError::new(0, e.to_string()))
                            }) {
                                if let Some(edit) = &resolved.edit {
                                    // Its range is from when it was asked for.
                                    let source = Source::Answer(&asked);
                                    if this.apply_workspace_edit(server, edit, source, cx).is_err()
                                    {
                                        return;
                                    }
                                }
                                if let Some(command) = resolved.command {
                                    this.run_command(server, command);
                                }
                            }
                        },
                    );
                } else if let Some(command) = action.command {
                    self.run_command(server, command);
                }
            }
        }
    }

    fn run_command(&mut self, server: usize, command: lsp::Command) {
        self.request::<ExecuteCommand>(
            server,
            lsp::ExecuteCommandParams {
                command: command.command,
                arguments: command.arguments.unwrap_or_default(),
                work_done_progress_params: no_progress(),
            },
            |_, _, _| {},
        );
    }

    /// Code actions for a range of the active editor, with the problems
    /// there as the context. M11: every server on the file that offers code
    /// actions is asked, and `reply` gets them all at once, in the servers'
    /// order, each with its server and when it was asked for.
    fn request_code_actions(
        &mut self,
        editor: &Entity<EditorView>,
        range: Range<usize>,
        only: Option<Vec<lsp::CodeActionKind>>,
        reply: impl FnOnce(&mut Workspace, Vec<Fix>, &mut Context<Workspace>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        let Some(uri) = weep_lsp::uri(&path) else {
            return;
        };
        let mut servers = self.servers_on(&path);
        let several = servers.len() > 1;
        if several {
            let asked = method::<CodeActionRequest>();
            servers.retain(|&ix| self.smart.servers[ix].client.provides(asked));
        }
        // M10: nothing is asked about a text the server does not have yet.
        servers.retain(|&ix| self.smart.servers[ix].ready);
        if servers.is_empty() || self.rename_holds(&path) {
            return;
        }
        let asked = self.smart.versions.moment();
        let empty: fn(&Vec<Fix>) -> bool = Vec::is_empty;
        let gather = Rc::new(RefCell::new(Gather::new(servers.len(), reply, empty)));
        // Of several, one that does not answer in time is left out (and its
        // late answer dropped) when another offered something; one server
        // alone is waited for as before.
        if servers.len() > 1 {
            self.gather_waits(
                gather.clone(),
                |this, (all, reply), cx| reply(this, fixes_together(all), cx),
                cx,
            );
        }
        for (place, server) in servers.into_iter().enumerate() {
            let enc = self.encoding_of(server);
            let source = self.smart.servers[server].row.id;
            let (start, end, diagnostics) = editor.update(cx, |e, cx| {
                let problems = e.problems(cx);
                let doc = e.document.read(cx);
                let start = sent(&doc.buffer, range.start, enc);
                let end = sent(&doc.buffer, range.end, enc);
                let diagnostics: Vec<lsp::Diagnostic> = problems
                    .iter()
                    .filter(|p| {
                        p.range.start <= range.end
                            && range.start <= p.range.end.max(p.range.start + 1)
                    })
                    .filter_map(|p| p.diagnostic.clone())
                    // Of several servers each is told its own problems.
                    .filter(|d| !several || doc.published_by(source, d))
                    .collect();
                (start, end, diagnostics)
            });
            let (asked, gather) = (asked.clone(), gather.clone());
            self.request::<CodeActionRequest>(
                server,
                lsp::CodeActionParams {
                    text_document: lsp::TextDocumentIdentifier { uri: uri.clone() },
                    range: lsp::Range { start, end },
                    context: lsp::CodeActionContext {
                        diagnostics,
                        only: only.clone(),
                        trigger_kind: Some(lsp::CodeActionTriggerKind::INVOKED),
                    },
                    work_done_progress_params: no_progress(),
                    partial_result_params: Default::default(),
                },
                move |this, result, cx| {
                    let actions = result
                        .ok()
                        .and_then(|v| {
                            serde_json::from_value::<Option<lsp::CodeActionResponse>>(v).ok()
                        })
                        .flatten()
                        .unwrap_or_default();
                    let fixes: Vec<Fix> = actions
                        .into_iter()
                        .map(|action| Fix {
                            server,
                            asked: asked.clone(),
                            action,
                        })
                        .collect();
                    // With the last answer: the reply, and every server's fixes.
                    let all = gather.borrow_mut().answer(place, fixes);
                    if let Some((all, reply)) = all {
                        reply(this, fixes_together(all), cx);
                    }
                },
            );
        }
    }

    fn request_problem_fixes(
        &mut self,
        editor: &Entity<EditorView>,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        // The problem itself, which the answer is checked against.
        let Some(key) = editor.update(cx, |e, cx| e.fix_key(ix, cx)) else {
            return;
        };
        let range = key.range();
        let target = editor.clone();
        // M10: every action at the problem, as Fleet's card and its chevron
        // list them ("Rewrite as raw string", then "Extract into variable"...),
        // the primary one first.
        self.request_code_actions(
            editor,
            range,
            None,
            move |_, fixes, cx| {
                let enabled: Vec<Fix> = fixes.into_iter().filter(Fix::enabled).collect();
                let kinds: Vec<(bool, bool)> =
                    enabled.iter().map(|f| primary_kind(&f.action)).collect();
                let order = crate::editor::problems::primary_first(&kinds);
                let ordered: Vec<Fix> = order.into_iter().map(|i| enabled[i].clone()).collect();
                let titles: Vec<String> = ordered.iter().map(|f| action_title(&f.action)).collect();
                target.update(cx, |e, cx| e.set_server_fixes(key, titles, ordered, cx));
            },
            cx,
        );
    }

    // ---- actions ---------------------------------------------------------------------

    pub(super) fn completion(&mut self, _: &Completion, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.active_editor().cloned() {
            self.complete(&editor, true, cx);
        }
    }

    /// `smart-completion` asks the same way (Fleet's type-aware list is
    /// the backend's; an estimate).
    pub(super) fn smart_completion(
        &mut self,
        _: &SmartCompletion,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.active_editor().cloned() {
            self.complete(&editor, true, cx);
        }
    }

    pub(super) fn show_parameter_info(
        &mut self,
        _: &ShowParameterInfo,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.active_editor().cloned() {
            self.request_signature(&editor, cx);
        }
    }

    /// With the completion popup open: its documentation pane; else the
    /// documentation of the symbol at the caret.
    pub(super) fn show_documentation(
        &mut self,
        _: &ShowDocumentation,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        if editor.update(cx, |e, cx| e.toggle_completion_docs(cx)) {
            return;
        }
        self.request_hover(&editor, None, false, cx);
    }

    pub(super) fn go_to_declaration(
        &mut self,
        _: &GoToDeclaration,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.active_editor().cloned() {
            self.goto_definition(&editor, None, false, cx);
        }
    }

    pub(super) fn go_to_type_declaration(
        &mut self,
        _: &GoToTypeDeclaration,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.active_editor().cloned() {
            self.goto_definition(&editor, None, true, cx);
        }
    }

    pub(super) fn find_usages(&mut self, _: &FindUsages, _: &mut Window, cx: &mut Context<Self>) {
        self.find_usages_at_caret(cx);
    }

    /// The usages of the symbol at the active editor's caret.
    fn find_usages_at_caret(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        let (word, caret_row) = editor.update(cx, |e, cx| {
            let caret = e.caret(cx);
            let doc = e.document.read(cx);
            let range = e.cursor.word_range_at(&doc.buffer, caret);
            (
                doc.buffer.slice(range),
                doc.buffer.offset_to_point(caret).row,
            )
        });
        // The web pack's step 7: of several servers, every one that finds
        // usages is asked and their answers laid together (a component's
        // script and template are one server's, its style another's).
        let located: Vec<Located> = self
            .answering_all(&path, method::<References>())
            .into_iter()
            .filter_map(|server| self.locate_at(server, &editor, None, cx))
            .collect();
        if located.is_empty() {
            return;
        }
        type Found = Vec<(lsp::Location, Encoding)>;
        let names: Vec<String> = located
            .iter()
            .map(|l| self.smart.servers[l.server].client.name().to_string())
            .collect();
        // The panel this question opened, which later answers grow.
        let panel: Rc<RefCell<Option<Entity<crate::usages::UsagesPanel>>>> = Rc::default();
        let land = Rc::new(
            move |this: &mut Workspace, landed: Landed<Found>, cx: &mut Context<Workspace>| {
                let title = if word.is_empty() {
                    "Usages".to_string()
                } else {
                    format!("Usages of {word}")
                };
                match landed {
                    Landed::Wait => {}
                    Landed::Show { answers, .. } => {
                        let locations: Found = answers.into_iter().flatten().collect();
                        if locations.is_empty() {
                            // Every server answered.
                            this.notify(Level::Info, title, Some("No usages found".into()), cx);
                            return;
                        }
                        let files = this.usage_files_of(locations, cx);
                        this.show_usages(&editor, caret_row, "Usages".into(), files, cx);
                        *panel.borrow_mut() = this.smart.usages.as_ref().map(|(_, p)| p.clone());
                    }
                    Landed::Grow { answers, .. } => {
                        // Only into the list still open, as it was opened.
                        let open = this.smart.usages.as_ref().map(|(_, p)| p.clone());
                        let Some(shown) = open.filter(|p| Some(p) == panel.borrow().as_ref())
                        else {
                            return;
                        };
                        let locations: Found = answers.into_iter().flatten().collect();
                        let files = this.usage_files_of(locations, cx);
                        shown.update(cx, |p, cx| p.set_files(files, cx));
                    }
                    Landed::Unanswered(out) => {
                        // Never "none found" while a server has not answered.
                        let out: Vec<&str> = out.iter().map(|&i| names[i].as_str()).collect();
                        let words = format!("{} did not answer", out.join(", "));
                        this.notify(Level::Info, title, Some(words), cx);
                    }
                }
            },
        );
        let empty: fn(&Found) -> bool = Vec::is_empty;
        let patient = Rc::new(RefCell::new(Patient::new(located.len(), empty)));
        // Of several, what was found is shown once the first wait is over
        // and grows with each later answer; every server is waited for up
        // to `ASKED_WAIT` (step 7's review: vtsls answering after the Vue
        // server's empty list).
        if located.len() > 1 {
            let (patient, land) = (patient.clone(), land.clone());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CODE_ACTIONS_WAIT).await;
                let landed = patient.borrow_mut().early();
                let _ = this.update(cx, |this, cx| land(this, landed, cx));
                cx.background_executor()
                    .timer(ASKED_WAIT.saturating_sub(CODE_ACTIONS_WAIT))
                    .await;
                let landed = patient.borrow_mut().given_up();
                let _ = this.update(cx, |this, cx| land(this, landed, cx));
            })
            .detach();
        }
        for (place, located) in located.into_iter().enumerate() {
            let server = located.server;
            let (patient, land) = (patient.clone(), land.clone());
            self.request::<References>(
                server,
                lsp::ReferenceParams {
                    text_document_position: lsp::TextDocumentPositionParams {
                        text_document: lsp::TextDocumentIdentifier { uri: located.uri },
                        position: located.position,
                    },
                    work_done_progress_params: no_progress(),
                    partial_result_params: Default::default(),
                    // Fleet lists the usages without the declaration ("6 in 1
                    // file" for a struct used six times, fifteenth pass).
                    context: lsp::ReferenceContext {
                        include_declaration: false,
                    },
                },
                move |this, result, cx| {
                    let enc = this.encoding_of(server);
                    let locations: Vec<(lsp::Location, Encoding)> = result
                        .ok()
                        .and_then(|v| serde_json::from_value::<Option<Vec<lsp::Location>>>(v).ok())
                        .flatten()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|l| (l, enc))
                        .collect();
                    let landed = patient.borrow_mut().answer(place, locations);
                    land(this, landed, cx);
                },
            );
        }
    }

    /// `quick-fixes` (Alt+Enter): the actions at the caret in Fleet's popup
    /// under it, the problem there as its header (M10).
    pub(super) fn quick_fixes(&mut self, _: &QuickFixes, _: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let range = editor.update(cx, |e, cx| e.selection_range(cx));
        let caret = editor.update(cx, |e, cx| e.caret(cx));
        let header = editor.update(cx, |e, cx| {
            e.problems(cx)
                .into_iter()
                .filter(|p| p.range.start <= caret && caret <= p.range.end.max(p.range.start + 1))
                .min_by_key(|p| match p.severity {
                    Severity::Error => 0,
                    Severity::Warning => 1,
                    Severity::Weak => 2,
                    Severity::Info => 3,
                })
                .map(|p| (p.severity, crate::editor::problems::one_line(&p.message)))
        });
        // Fleet's spellchecker: a typo with no problem over it has its own fixes.
        if header.is_none() && editor.update(cx, |e, cx| e.show_spelling_fixes(cx)) {
            return;
        }
        let target = editor.clone();
        self.request_code_actions(
            &editor,
            range,
            None,
            move |this, fixes, cx| {
                if fixes.is_empty() {
                    this.notify(
                        Level::Info,
                        "Quick Fixes",
                        Some("No fixes available".into()),
                        cx,
                    );
                    return;
                }
                let items: Vec<(String, bool)> = fixes
                    .iter()
                    .map(|f| (action_title(&f.action), f.enabled()))
                    .collect();
                this.smart.quick_fix = Some((target.clone(), fixes));
                target.update(cx, |e, cx| {
                    e.show_quick_fixes(
                        header,
                        items,
                        crate::editor::problems::FixAnchor::Char(caret),
                        crate::editor::problems::FixSource::Caret,
                        cx,
                    )
                });
            },
            cx,
        );
    }

    /// The preview of a fix in the quick fixes popup: its edit of the
    /// editor's document, resolved first when the server sent it without
    /// one (`codeAction/resolve`), as `weep_lsp::preview` lays it out.
    fn preview_quick_fix(
        &mut self,
        editor: &Entity<EditorView>,
        source: crate::editor::problems::FixSource,
        item: usize,
        cx: &mut Context<Self>,
    ) {
        use crate::editor::problems::FixSource;
        // A problem's fix comes with the answer it was taken from, which
        // its resolved form goes back into.
        let found = match source {
            FixSource::Caret => self
                .smart
                .quick_fix
                .as_ref()
                .filter(|(e, _)| e == editor)
                .and_then(|(_, fixes)| fixes.get(item).cloned())
                .map(|fix| (None, fix)),
            FixSource::Problem(problem) => editor
                .update(cx, |e, cx| e.problem_fix(problem, item, cx))
                .map(|(stamp, fix)| (Some(stamp), fix)),
            // The view shows its own.
            FixSource::Spelling => None,
        };
        let Some((
            stamp,
            Fix {
                server,
                asked,
                action,
            },
        )) = found
        else {
            return;
        };
        let lsp::CodeActionOrCommand::CodeAction(action) = action else {
            editor.update(cx, |e, cx| {
                e.set_quick_fix_preview(source, item, Vec::new(), cx)
            });
            return;
        };
        if action.edit.is_some() || action.data.is_none() {
            self.show_fix_preview(editor, server, source, item, &action, cx);
            return;
        }
        let editor = editor.clone();
        self.request::<CodeActionResolveRequest>(server, action, move |this, result, cx| {
            let Ok(resolved) = result.and_then(|v| {
                serde_json::from_value::<lsp::CodeAction>(v)
                    .map_err(|e| ResponseError::new(0, e.to_string()))
            }) else {
                return;
            };
            // Applied later as resolved: no second request.
            let stored = Fix {
                server,
                asked: asked.clone(),
                action: lsp::CodeActionOrCommand::CodeAction(resolved.clone()),
            };
            let kept = match &stamp {
                // Only into the popup it was asked for: the same editor,
                // its row still from this server.
                None => this
                    .smart
                    .quick_fix
                    .as_mut()
                    .filter(|(e, _)| e == &editor)
                    .and_then(|(_, fixes)| fixes.get_mut(item))
                    .filter(|slot| slot.server == server)
                    .map(|slot| *slot = stored)
                    .is_some(),
                Some(stamp) => editor.update(cx, |e, _| e.resolve_problem_fix(stamp, item, stored)),
            };
            if !kept {
                return;
            }
            this.show_fix_preview(&editor, server, source, item, &resolved, cx);
        });
    }

    fn show_fix_preview(
        &mut self,
        editor: &Entity<EditorView>,
        server: usize,
        source: crate::editor::problems::FixSource,
        item: usize,
        action: &lsp::CodeAction,
        cx: &mut Context<Self>,
    ) {
        let enc = self.encoding_of(server);
        let settings = Self::settings(cx);
        let options = weep_lsp::preview::Options {
            context_lines: settings.quick_fixes_preview_context_lines(),
            merge_deletes_inserts: settings.quick_fixes_preview_merge_deletes_inserts(),
        };
        let lines = editor.update(cx, |e, cx| {
            let doc = e.document.read(cx);
            let (Some(path), Some(edit)) = (doc.path.clone(), action.edit.as_ref()) else {
                return Vec::new();
            };
            let text = doc.buffer.text();
            weep_lsp::workspace_edit_files(edit)
                .into_iter()
                .find(|f| weep_lsp::path(&f.uri).as_deref() == Some(path.as_path()))
                .map(|f| {
                    let changes = weep_lsp::changes(&text, &f.edits, enc);
                    weep_lsp::preview::preview(&text, &changes, options)
                })
                .unwrap_or_default()
        });
        editor.update(cx, |e, cx| e.set_quick_fix_preview(source, item, lines, cx));
    }

    /// M10: the problems widget's sliders menu, "Sort by: Line Number,
    /// Severity" with a check at the current order.
    pub(super) fn problems_sort_menu(
        &mut self,
        editor: &Entity<EditorView>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        use crate::editor::problems::{problem_sort, ProblemSort, ProblemSortSetting};
        let current = problem_sort(cx);
        let theme = cx.global::<Theme>().clone();
        let row = |label: &str, sort: ProblemSort| {
            let mut entry = MenuEntry::custom(label.to_string(), move |window, cx| {
                cx.set_global(ProblemSortSetting(sort));
                window.refresh();
            });
            if let MenuEntry::Item(item) = &mut entry {
                let on = current == sort;
                item.icon = Some(crate::menu::MenuIcon {
                    path: "weep/check".into(),
                    color: if on {
                        theme.popup_text
                    } else {
                        gpui::transparent_black()
                    },
                    glyph: if on { "✓" } else { " " },
                });
            }
            entry
        };
        let entries = vec![
            MenuEntry::Header("Sort by".into()),
            row("Line Number", ProblemSort::LineNumber),
            row("Severity", ProblemSort::Severity),
        ];
        let focus = editor.read(cx).focus_handle(cx);
        self.open_menu(entries, at, Some(focus), cx);
    }

    /// `apply-primary-quick-fix`: the preferred action, else the first quick fix.
    pub(super) fn apply_primary_quick_fix(
        &mut self,
        _: &ApplyPrimaryQuickFix,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        // M9: a Cargo.toml's fix is the crates lane's.
        if self.manifest_primary_fix(&editor, cx) {
            return;
        }
        // Fleet's spellchecker: a typo with no problem over it.
        let caret = editor.update(cx, |e, cx| e.caret(cx));
        let on_problem = editor.update(cx, |e, cx| {
            e.problems(cx)
                .iter()
                .any(|p| p.range.start <= caret && caret <= p.range.end.max(p.range.start + 1))
        });
        if !on_problem && editor.update(cx, |e, cx| e.apply_primary_spelling_fix(cx)) {
            return;
        }
        let range = editor.update(cx, |e, cx| e.selection_range(cx));
        self.request_code_actions(
            &editor,
            range,
            None,
            |this, fixes, cx| {
                let enabled: Vec<Fix> = fixes.into_iter().filter(Fix::enabled).collect();
                let preferred = enabled.iter().position(|f| {
                    matches!(&f.action, lsp::CodeActionOrCommand::CodeAction(a) if a.is_preferred == Some(true))
                });
                let quickfix = enabled.iter().position(|f| {
                    matches!(&f.action, lsp::CodeActionOrCommand::CodeAction(a) if a.kind.as_ref().is_some_and(|k| k.as_str().starts_with("quickfix")))
                });
                match preferred.or(quickfix).or((!enabled.is_empty()).then_some(0)) {
                    Some(ix) => this.apply_fix(enabled[ix].clone(), cx),
                    None => this.notify(Level::Info, "Quick Fixes", Some("No fixes available".into()), cx),
                }
            },
            cx,
        );
    }

    /// `optimize-imports`: the `source.organizeImports` action.
    pub(super) fn optimize_imports(
        &mut self,
        _: &OptimizeImports,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let range = editor.update(cx, |e, cx| e.selection_range(cx));
        self.request_code_actions(
            &editor,
            range,
            Some(vec![lsp::CodeActionKind::SOURCE_ORGANIZE_IMPORTS]),
            |this, fixes, cx| match fixes.into_iter().next() {
                Some(fix) => this.apply_fix(fix, cx),
                None => this.notify(
                    Level::Info,
                    "Optimize Imports",
                    Some("Nothing to do".into()),
                    cx,
                ),
            },
            cx,
        );
    }

    /// `reformat-code`: the server's formatting of the whole file, in one
    /// undo step; with the web pack's tools, their steps
    /// (`smart/format.rs`), on the selection where a tool takes a range.
    pub(super) fn reformat_code(
        &mut self,
        _: &ReformatCode,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let range = editor.update(cx, |e, cx| e.selection_range(cx));
        self.reformat(&editor, format::Purpose::Reformat(Some(range)), cx);
    }

    /// Asks the server to format the editor's file. When it answers (also
    /// with nothing to say, or by stopping) and `still` agrees, its edits
    /// are applied, unless the text has changed since, and `then` runs.
    fn format_editor(
        &mut self,
        editor: &Entity<EditorView>,
        still: impl FnOnce(&mut Workspace, &mut Context<Workspace>) -> bool + 'static,
        then: impl FnOnce(&mut Workspace, &mut Context<Workspace>) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        // The text the edits are for: the one at `located.version`.
        let document = editor.read(cx).document.clone();
        self.smart_document_changed(&document, cx);
        let Some(located) = self.locate(editor, None, method::<Formatting>(), cx) else {
            return false;
        };
        let (tab_size, insert_spaces) = {
            let indent = editor.read(cx).document.read(cx).buffer.indent;
            (indent.width as u32, !indent.use_tabs)
        };
        let editor = editor.clone();
        let server = located.server;
        let asked = located.version;
        self.request::<Formatting>(
            server,
            lsp::DocumentFormattingParams {
                text_document: lsp::TextDocumentIdentifier { uri: located.uri },
                options: lsp::FormattingOptions {
                    tab_size,
                    insert_spaces,
                    properties: HashMap::new(),
                    trim_trailing_whitespace: None,
                    insert_final_newline: None,
                    trim_final_newlines: None,
                },
                work_done_progress_params: no_progress(),
            },
            move |this, result, cx| {
                if !still(this, cx) {
                    return;
                }
                let now = document.read(cx).buffer.version();
                let edits = formatting_edits(result, asked, now);
                if !edits.is_empty() {
                    let enc = this.encoding_of(server);
                    let text = document.read(cx).buffer.text();
                    let changes = weep_lsp::changes(&text, &edits, enc);
                    let edits: Vec<(Range<usize>, String)> =
                        changes.into_iter().map(|c| (c.range, c.text)).collect();
                    editor.update(cx, |e, cx| e.replace_ranges_in_place(edits, cx));
                }
                then(this, cx);
            },
        );
        true
    }

    /// `save-file` through Smart Mode: `editor.formatOnSave` reformats
    /// first (the server's formatting and the web pack's tools, each step
    /// dropped once its tabs are closed or while a dialog asks whether to
    /// save it, `workspace/closing.rs`), then the document writes itself.
    pub(super) fn save_editor(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        self.end_rename_for_save(editor, cx);
        let document = editor.read(cx).document.entity_id();
        self.unwritten.save_asked(document);
        if crate::settings::for_root(cx, &self.root).editor_format_on_save() {
            self.reformat(editor, format::Purpose::Save, cx);
            return;
        }
        self.write_editor(editor, cx);
    }

    /// Writes the editor's document as it is, showing a failure; whether it
    /// was written.
    pub(super) fn write_editor(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) -> bool {
        // Nothing left over from a closed window writes its documents.
        if self.window_closed {
            return false;
        }
        self.end_rename_for_save(editor, cx);
        match editor.update(cx, |e, cx| e.save(cx)) {
            Ok(()) => true,
            Err(e) => {
                self.notify_error("Save failed", format!("{e}"), cx);
                false
            }
        }
    }
}

/// The Smart Mode card in the tui skin (`docs/tui-skin.md`, rule 7): a box
/// under the toolbar's right end, its state set into the top edge, the
/// text wrapped on the grid, the button right-aligned, and the servers'
/// errors under a rule joining the frame.
struct TuiCard {
    title: &'static str,
    text: &'static str,
    errors: Vec<CardError>,
    label: SharedString,
    ws: Entity<Workspace>,
    focus: FocusHandle,
    /// The button's and each error's "Try again" stop (`focus_cycle.rs`).
    button_stop: Option<(FocusHandle, bool)>,
    retry_stops: Vec<Option<(FocusHandle, bool)>>,
}

impl TuiCard {
    fn render(self, theme: &Theme, m: Metrics, window: &mut Window, cx: &mut App) -> AnyElement {
        use crate::skin::{self, Cell};
        let cell = Cell::current(cx);
        let all_cols = Cell::fit(window.viewport_size().width, cell.w);
        let cols = ((m.notifications_width / cell.w).round() as usize)
            .clamp(24, all_cols.saturating_sub(2).max(24));
        let inner = cols - 4;
        let text = skin::wrap(self.text, inner);
        // Each error: its lines under a cross, the source's letters bold,
        // then "Try again" on a line of its own where it can be.
        enum Row {
            Text(bool, String, usize),
            Retry(&'static str, PathBuf, Option<(FocusHandle, bool)>),
        }
        let mut errors = Vec::new();
        for (k, e) in self.errors.iter().enumerate() {
            let (line, lead) = e.line();
            let mut bold = line[..lead].chars().count();
            let lines = skin::wrap(&line, inner.saturating_sub(2));
            for (i, l) in lines.into_iter().take(CARD_ERROR_LINES).enumerate() {
                let n = l.chars().count();
                errors.push(Row::Text(i == 0, l, bold.min(n)));
                // The space a wrap ate counts as one of the lead's letters.
                bold = bold.saturating_sub(n + 1);
            }
            if let Some((id, root)) = e.retry.clone() {
                let stop = self.retry_stops.get(k).cloned().flatten();
                errors.push(Row::Retry(id, root, stop));
            }
        }
        let rule = 1 + text.len() + 2;
        let rows = rule
            + 1
            + if errors.is_empty() {
                0
            } else {
                errors.len() + 1
            };
        let ws = self.ws.clone();
        let line = |t: String, color| {
            div()
                .h(px(cell.h))
                .flex_shrink_0()
                .pl(cell.cols(1))
                .whitespace_nowrap()
                .text_color(color)
                .child(SharedString::from(t))
        };
        let body = div()
            .flex()
            .flex_col()
            .children(text.into_iter().map(|t| line(t, theme.text_secondary)))
            .child(div().h(px(cell.h)).flex_shrink_0())
            .child(
                div()
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .pr(cell.cols(1))
                    .child({
                        let click = ws.clone();
                        let button =
                            skin::button("smart-card-button", &self.label, false, theme, cell)
                                .on_click(move |_, _, cx| {
                                    click.update(cx, |this, cx| this.smart_card_pressed(cx))
                                });
                        match self.button_stop.clone() {
                            Some((handle, focused)) => crate::focus_cycle::tui_fill(
                                crate::focus_cycle::stop(button, &handle, move |_, cx| {
                                    ws.update(cx, |this, cx| this.smart_card_pressed(cx))
                                }),
                                focused,
                                theme,
                            ),
                            None => button,
                        }
                    }),
            )
            .when(!errors.is_empty(), |d| {
                d.child(div().h(px(cell.h)).flex_shrink_0()).children(
                    errors.into_iter().enumerate().map(|(ix, row)| {
                        let line = div()
                            .id(ElementId::NamedInteger("smart-card-row".into(), ix as u64))
                            .h(px(cell.h))
                            .flex_shrink_0()
                            .flex()
                            .pl(cell.cols(1))
                            .whitespace_nowrap();
                        match row {
                            Row::Text(first, text, bold) => {
                                let at = text.char_indices().nth(bold).map_or(text.len(), |c| c.0);
                                let (lead, rest) = text.split_at(at);
                                line.child(div().text_color(theme.text_dangerous).child(if first {
                                    "✗ "
                                } else {
                                    "  "
                                }))
                                .child(
                                    div()
                                        .font_weight(FontWeight::BOLD)
                                        .child(SharedString::from(lead.to_string())),
                                )
                                .child(SharedString::from(rest.to_string()))
                            }
                            Row::Retry(id, root, stop) => {
                                let ws = self.ws.clone();
                                let press = ws.clone();
                                let again = root.clone();
                                let el = div()
                                    .id("smart-card-retry")
                                    .text_color(theme.link)
                                    .cursor_pointer()
                                    .child("Try again")
                                    .on_click(move |_, _, cx| {
                                        ws.update(cx, |this, cx| this.retry_server(id, &root, cx))
                                    });
                                let el = match stop {
                                    Some((handle, focused)) => crate::focus_cycle::tui_fill(
                                        crate::focus_cycle::stop(el, &handle, move |_, cx| {
                                            press.update(cx, |this, cx| {
                                                this.retry_server(id, &again, cx)
                                            })
                                        }),
                                        focused,
                                        theme,
                                    ),
                                    None => el,
                                };
                                line.child("  ").child(el)
                            }
                        }
                    }),
                )
            })
            .into_any_element();
        let close = self.ws.clone();
        let escape = self.ws.clone();
        let (tab, back_tab) = (self.ws.clone(), self.ws.clone());
        let top = ((m.toolbar_height + m.notifications_top_gap) / cell.h).ceil() as usize;
        deferred(
            div()
                .id("smart-card")
                .absolute()
                .left(cell.cols(all_cols.saturating_sub(cols + 1)))
                .top(cell.rows(top))
                .track_focus(&self.focus)
                .key_context("Popup")
                .on_action(move |_: &crate::actions::PopupTab, window, cx| {
                    tab.update(cx, |this, cx| this.smart_card_tab(true, window, cx))
                })
                .on_action(move |_: &crate::actions::PopupBackTab, window, cx| {
                    back_tab.update(cx, |this, cx| this.smart_card_tab(false, window, cx))
                })
                .on_action(move |_: &PopupCancel, _, cx| {
                    escape.update(cx, |this, cx| {
                        this.close_smart_card(cx);
                    })
                })
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |this, cx| {
                        this.close_smart_card(cx);
                    })
                })
                .child(
                    skin::boxed(
                        cell,
                        cols,
                        rows,
                        vec![skin::title(self.title, theme.text_primary)],
                        if rows > rule + 1 {
                            vec![rule]
                        } else {
                            Vec::new()
                        },
                        body,
                        theme.popup_bg,
                        theme.border_focused,
                        theme,
                        m,
                    )
                    .occlude(),
                ),
        )
        .into_any_element()
    }
}

/// Which lane answers a view's completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompletionLane {
    /// A `Cargo.toml`'s: the crates lane (`workspace/manifest.rs`).
    Manifest,
    /// A `.sql` file's: its connection's catalog (`workspace/sql_complete.rs`).
    Sql,
    /// Any other file's: its language servers, the snippets merged in (the
    /// snippets alone without one).
    Server,
}

/// The lane of a view that is a manifest's (`manifest`) or a SQL file's
/// (`sql`); neither is asked of a server. Typing and `completion`
/// (Ctrl+Space) both decide here.
fn completion_lane(manifest: bool, sql: bool) -> CompletionLane {
    if manifest {
        CompletionLane::Manifest
    } else if sql {
        CompletionLane::Sql
    } else {
        CompletionLane::Server
    }
}

/// Whether `path` is the editor's own file rather than the project's: one
/// outside the workspace's `root` (WEEP's settings.json) or in its `.fleet`
/// folder (Fleet's `run.json` and `settings.json`, which WEEP reads
/// itself). A language's optional server is not asked for them: a Rust
/// workspace's run.json brings no JSON server (the closing pass of the web
/// pack, `docs/web/closing.md`).
fn editors_own(root: &Path, path: &Path) -> bool {
    !path.starts_with(root) || path.starts_with(root.join(".fleet"))
}

#[cfg(test)]
mod editors_own_tests {
    use super::*;

    #[test]
    fn the_editors_own_files_are_outside_the_root_or_in_its_fleet_folder() {
        let root = Path::new("/w");
        for (path, own) in [
            ("/home/u/.config/weep/settings.json", true),
            ("/w/.fleet/run.json", true),
            ("/w/.fleet/settings.json", true),
            ("/w/data/config.json", false),
            ("/w/package.json", false),
            ("/w/.fleetish/a.json", false),
            ("/w/sub/.fleet/run.json", false),
        ] {
            assert_eq!(editors_own(root, Path::new(path)), own, "{path}");
        }
    }
}

#[cfg(test)]
mod keep_published_tests {
    use super::*;

    #[test]
    fn a_servers_last_list_for_a_file_is_kept_until_it_clears_it() {
        let diagnostic = |message: &str| lsp::Diagnostic {
            message: message.to_string(),
            ..Default::default()
        };
        let mut kept = HashMap::new();
        let (a, b) = (Path::new("/w/src/a.rs"), Path::new("/w/src/b.rs"));
        keep_published(&mut kept, a, &[diagnostic("unused"), diagnostic("dead")]);
        keep_published(&mut kept, b, &[diagnostic("wrong")]);
        // The next list for a file replaces its last alone.
        keep_published(&mut kept, a, &[diagnostic("dead")]);
        assert_eq!(kept.get(a), Some(&vec![diagnostic("dead")]));
        assert_eq!(kept.get(b), Some(&vec![diagnostic("wrong")]));
        // An empty one takes it away; one for a file never named is nothing.
        keep_published(&mut kept, a, &[]);
        keep_published(&mut kept, Path::new("/w/src/c.rs"), &[]);
        assert_eq!(kept.keys().collect::<Vec<_>>(), [b]);
    }
}

#[cfg(test)]
mod completion_lane_tests {
    use super::*;

    #[test]
    fn a_file_without_a_server_completes_in_its_own_lane() {
        assert_eq!(completion_lane(true, false), CompletionLane::Manifest);
        assert_eq!(completion_lane(false, true), CompletionLane::Sql);
        assert_eq!(completion_lane(false, false), CompletionLane::Server);
        // The manifest's lane is asked first, as typing always did.
        assert_eq!(completion_lane(true, true), CompletionLane::Manifest);
    }
}

#[cfg(test)]
mod target_tests {
    use super::*;
    use weep_text::{Buffer, Point};

    fn at(start: (u32, u32), end: (u32, u32)) -> lsp::Range {
        let position = |(line, character)| lsp::Position { line, character };
        lsp::Range::new(position(start), position(end))
    }

    #[test]
    fn a_target_in_a_closed_file_is_where_it_opens() {
        for (text, range, chars, found) in [
            ("\r\nfoo", at((1, 0), (1, 3)), 1..4, "foo"),
            ("a\r\nb\r\nfoo", at((2, 0), (2, 3)), 4..7, "foo"),
            ("\u{c}\nfoo", at((1, 0), (1, 3)), 2..5, "foo"),
            ("a\rb\r\nfoo", at((1, 0), (1, 3)), 4..7, "foo"),
            ("a\u{2028}b\r\nfoo", at((1, 0), (1, 3)), 4..7, "foo"),
            // The emoji is two units of UTF-16.
            ("\u{1F600}\r\n\u{1F600}foo", at((1, 2), (1, 5)), 3..6, "foo"),
            ("a\r\nfoo\r\nbar", at((1, 1), (2, 2)), 3..8, "oo\nba"),
        ] {
            let (range, line) = closed_target(text, range, Encoding::Utf16);
            assert_eq!(range, chars, "{text:?}");
            assert!(line.contains("foo"), "{text:?}: {line:?}");
            // Opening the file finds the same text there.
            assert_eq!(Buffer::new(text).slice(range), found, "{text:?}");
        }
    }

    #[test]
    fn an_open_documents_rows_are_the_servers() {
        for c in [
            "\u{c}", "\u{b}", "\r", "\u{85}", "\u{2028}", "\u{2029}", "\n",
        ] {
            let text =
                format!("fn aaa() {{}}{c}fn bbb() {{}}\n\u{1F600}fn ccc() {{}}\nfn ddd() {{}}\n");
            let buffer = Buffer::new(&text);
            let row = if c == "\n" { 2 } else { 1 };
            let at = text.chars().collect::<String>().find("ccc").unwrap();
            let at = text[..at].chars().count();
            for (enc, column) in [
                (Encoding::Utf16, 5),
                (Encoding::Utf8, 7),
                (Encoding::Utf32, 4),
            ] {
                let start = lsp::Position::new(row, column);
                assert_eq!(sent(&buffer, at, enc), start, "{c:?} {enc:?}");
                let range = lsp::Range::new(start, lsp::Position::new(row, column + 3));
                assert_eq!(received(&buffer, range, enc), at..at + 3, "{c:?} {enc:?}");
            }
            // Both ends of a range, as a code action's.
            let end = sent(&buffer, buffer.len_chars(), Encoding::Utf16);
            assert_eq!(end, lsp::Position::new(row + 2, 0), "{c:?}");
        }
    }

    #[test]
    fn a_target_in_an_open_document_is_the_servers() {
        // A jump's, a hover's and a usage's range, with the line shown.
        for c in ["\u{c}", "\u{b}", "\r", "\u{85}", "\u{2028}", "\u{2029}"] {
            let buffer = Buffer::new(&format!("x{c}y\n  foo{c}bar\nbaz"));
            let (range, line) = target_in(&buffer.text(), at((1, 2), (1, 9)), Encoding::Utf16);
            assert_eq!(buffer.slice(range), format!("foo{c}bar"));
            assert_eq!(line, format!("foo{c}bar"));
        }
        // Opened from `a\r\r\n`, whose one CR more is in the text.
        let text = Buffer::new("a\r\r\nfoo").text();
        assert_eq!(text, "a\r\nfoo");
        let (range, line) = target_in(&text, at((0, 0), (0, 9)), Encoding::Utf16);
        assert_eq!((range, line.as_str()), (0..1, "a"));
    }

    #[test]
    fn edits_to_a_closed_file_keep_its_other_bytes() {
        let file = std::env::temp_dir().join(format!("weep-closed-{}", std::process::id()));
        // rust-analyzer's rename of `Shut`, asked for in another file, and
        // an edit up to the end of the row with a CR before its break.
        let text = "// c\r\r\npub struct Other;// e\u{e9}\r\r\n/*\r*/pub struct Shut;\r\nfn f(_: Shut) {} // end\r";
        let edit = |range, new: &str| lsp::TextEdit::new(range, new.into());
        let edits = [
            edit(at((2, 16), (2, 20)), "NEW"),
            edit(at((3, 8), (3, 12)), "NEW"),
            edit(at((0, 3), (0, 5)), "d"),
            edit(at((3, 24), (3, 24)), "!"),
        ];
        std::fs::write(&file, text).unwrap();
        let result = Rewrite::new(&file, &edits, Encoding::Utf16)
            .and_then(|edited| weep_lsp::rewrite_files(&[edited]));
        let written = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(result.is_ok());
        let expected = "// d\r\npub struct Other;// e\u{e9}\r\r\n/*\r*/pub struct NEW;\r\nfn f(_: NEW) {} // end\r!";
        assert_eq!(String::from_utf8(written).unwrap(), expected);
    }

    #[test]
    fn a_rename_changes_the_symbol_at_the_caret() {
        // rust-analyzer's answer for the row it was asked about: it renames
        // what it has there (row 0 is A's, row 1 B's).
        let text = "\u{c}struct A;\nstruct B;\n";
        let buffer = Buffer::new(text);
        let at = text.find('A').unwrap();
        let asked = sent(&buffer, at, Encoding::Utf16);
        let column = if asked.line == 0 { 8 } else { 7 };
        let range = lsp::Range::new(
            lsp::Position::new(asked.line, column),
            lsp::Position::new(asked.line, column + 1),
        );
        let edit = lsp::TextEdit::new(range, "C".into());
        let changes = weep_lsp::changes(text, &[edit], Encoding::Utf16);
        assert_eq!(
            weep_lsp::apply(text, &changes),
            "\u{c}struct C;\nstruct B;\n"
        );
        // The prompt shows what is renamed.
        let shown = received(&buffer, range, Encoding::Utf16);
        assert_eq!(buffer.slice(shown), "A");
    }

    #[test]
    fn a_preview_row_past_the_end_is_the_end_of_the_text() {
        let offset = |text: &str, row, range: Range<usize>| {
            let buffer = Buffer::new(text);
            let caret = crate::usages::caret(&buffer, Some(row), &range);
            buffer.point_to_offset(caret)
        };
        for row in [2, 3, 9] {
            for start in [0, 2, 40] {
                assert_eq!(offset("a\nb", row, start..start + 1), 3);
            }
        }
        // `foo` was found on row 4; one to four rows above it are deleted,
        // or all of them (also by a reload from disk).
        for (text, caret) in [
            ("b\nc\nd\nfoo\n", 10),
            ("c\nd\nfoo\n", 8),
            ("d\nfoo\n", 6),
            ("foo\n", 4),
            ("", 0),
        ] {
            assert_eq!(offset(text, 4, 8..11), caret, "{text:?}");
        }
        // Up to the last row as ever, wherever the range starts (also past
        // the end of the text); `old` is that calculation.
        for text in ["", "a\nb", "a\nbc\n", "\n\n", "ab\n\u{1F600}c\nd\n"] {
            let buffer = Buffer::new(text);
            for row in 0..buffer.line_count() {
                for start in 0..buffer.len_chars() + 4 {
                    let column = start.saturating_sub(buffer.line_to_char(row));
                    let old = buffer.point_to_offset(Point::new(row, column));
                    let new = offset(text, row, start..start + 1);
                    assert_eq!(new, old, "{text:?} row {row} from {start}");
                }
            }
        }
        // Rows are the server's: the form feed starts none.
        assert_eq!(offset("\u{c}\nfoo", 1, 2..5), 2);
        assert_eq!(offset("a\rb\n foo", 1, 5..8), 5);
    }

    #[test]
    fn the_previews_caret_is_at_the_range() {
        for (text, offset) in [("\u{c}\nfoo", 2), ("a\u{2028}\r\n foo", 4)] {
            let buffer = Buffer::new(text);
            let caret: Point = crate::usages::caret(&buffer, None, &(offset..offset + 3));
            assert_eq!(buffer.point_to_offset(caret), offset, "{text:?}");
        }
        // Past the end of a file that got shorter since.
        let buffer = Buffer::new("ab");
        let caret = crate::usages::caret(&buffer, None, &(7..9));
        assert_eq!(buffer.point_to_offset(caret), 2);
    }

    #[test]
    fn an_open_files_caret_stays_on_the_row_it_was_found_on() {
        // Found at row 1, then two lines put above it: row 1 still (as far
        // past its start as the old offset is, up to its end).
        let found = Buffer::new("one\nfoo\n");
        assert_eq!(
            crate::usages::caret(&found, Some(1), &(4..7)),
            Point::new(1, 0)
        );
        for (text, column) in [("a\nb\none\nfoo\n", 1), ("a\nbcd\none\nfoo\n", 2)] {
            let caret = crate::usages::caret(&Buffer::new(text), Some(1), &(4..7));
            assert_eq!(caret, Point::new(1, column));
        }
        // A row taken out above it.
        let edited = Buffer::new("foo\nbar\n");
        assert_eq!(
            crate::usages::caret(&edited, Some(1), &(4..7)),
            Point::new(1, 0)
        );
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;

    #[test]
    fn the_card_keeps_enabling_while_something_starts_beside_an_error() {
        assert_eq!(card_words(false, true, true).0, "Smart Mode is off");
        assert_eq!(
            card_words(true, true, false),
            ("Enabling Smart Mode...", SMART_DESCRIPTION)
        );
        assert_eq!(
            card_words(true, false, false),
            ("Smart Mode is on", SMART_DESCRIPTION)
        );
        // Fleet's card with a part that failed while the rest came up.
        assert_eq!(
            card_words(true, true, true),
            ("Enabling Smart Mode...", SMART_TROUBLE)
        );
        assert_eq!(
            card_words(true, false, true),
            ("Smart Mode is partially on", SMART_TROUBLE)
        );
    }

    #[test]
    fn an_error_row_leads_with_its_source() {
        let row = CardError {
            lead: "LSP (rust-analyzer)".into(),
            text: "Failed to run build scripts of some packages.".into(),
            retry: None,
        };
        let (line, lead) = row.line();
        assert_eq!(&line[..lead], "LSP (rust-analyzer):");
        assert_eq!(
            &line[lead..],
            " Failed to run build scripts of some packages."
        );
    }

    const A: &str = "file:///w/a.rs";

    fn fix(server: usize, title: &str, kind: Option<&str>) -> Fix {
        let action = serde_json::from_value(serde_json::json!({"title": title, "kind": kind}));
        Fix {
            server,
            asked: Versions::default().moment(),
            action: lsp::CodeActionOrCommand::CodeAction(action.unwrap()),
        }
    }

    #[test]
    fn several_servers_quick_fixes_come_before_their_other_actions() {
        let titles = |fixes: Vec<Fix>| -> Vec<(usize, String)> {
            let titled = fixes.iter().map(|f| (f.server, action_title(&f.action)));
            titled.collect()
        };
        let types = vec![
            fix(0, "Inline variable", Some("refactor.inline.variable")),
            fix(0, "Add missing import", Some("quickfix")),
        ];
        let lint = vec![
            fix(1, "Fix this no-var problem", Some("quickfix")),
            fix(
                1,
                "Fix all auto-fixable problems",
                Some("source.fixAll.eslint"),
            ),
            fix(1, "Disable no-var", Some("quickfix.suppress")),
        ];
        let got = titles(fixes_together(vec![types.clone(), lint]));
        let want = [
            (0, "Add missing import"),
            (1, "Fix this no-var problem"),
            (1, "Disable no-var"),
            (0, "Inline variable"),
            (1, "Fix all auto-fixable problems"),
        ];
        let want: Vec<(usize, String)> = want.iter().map(|(s, t)| (*s, t.to_string())).collect();
        assert_eq!(got, want);
        // One server's order is its own.
        let alone = titles(fixes_together(vec![types]));
        assert_eq!(alone[0].1, "Inline variable");
    }

    /// An answer that found nothing, for the gatherings' tests.
    fn blank(answer: &&str) -> bool {
        answer.is_empty()
    }

    #[test]
    fn several_servers_answers_come_together_in_the_servers_order() {
        // What waits is handed over once, with the last answer: an earlier
        // answer must not take it (the quick fixes popup never opened on a
        // file with two servers).
        let mut gather = Gather::new(3, "reply", blank);
        assert_eq!(gather.answer(2, "c"), None);
        assert_eq!(gather.answer(0, "a"), None);
        assert_eq!(gather.answer(1, "b"), Some((vec!["a", "b", "c"], "reply")));
        assert_eq!(gather.answer(1, "again"), None);
        // One server alone is answered at once, empty or not.
        let none = |_: &i32| false;
        assert_eq!(Gather::new(1, (), none).answer(0, 7), Some((vec![7], ())));
        let mut alone = Gather::new(1, (), blank);
        assert_eq!(alone.answer(0, ""), Some((vec![""], ())));
        // An answer for no place is dropped.
        assert_eq!(Gather::new(1, (), none).answer(4, 7), None);
    }

    #[test]
    fn a_server_that_does_not_answer_in_time_holds_the_others_back_no_longer() {
        // The wait ends with two of three answers in: those two, in the
        // servers' order, and the third's late answer is dropped.
        let mut gather = Gather::new(3, "reply", blank);
        assert_eq!(gather.answer(2, "c"), None);
        assert_eq!(gather.answer(0, "a"), None);
        assert_eq!(gather.overdue(), Some((vec!["a", "c"], "reply")));
        assert_eq!(gather.answer(1, "b"), None);
        assert_eq!(gather.overdue(), None);
        assert_eq!(gather.given_up(), None);
        // With no answer in when the wait ends, the first to come is
        // handed over at once, alone; the others' are dropped.
        let mut gather = Gather::new(2, "reply", blank);
        assert_eq!(gather.overdue(), None);
        assert_eq!(gather.answer(1, "b"), Some((vec!["b"], "reply")));
        assert_eq!(gather.answer(0, "a"), None);
        // All in before the wait ends: the wait ending changes nothing.
        let mut gather = Gather::new(2, "reply", blank);
        assert_eq!(gather.answer(0, "a"), None);
        assert_eq!(gather.answer(1, "b"), Some((vec!["a", "b"], "reply")));
        assert_eq!(gather.overdue(), None);
    }

    /// Step 7's review: an empty answer that came first (Vue's server's)
    /// never wins over a server still out (vtsls loading its project).
    #[test]
    fn an_empty_early_answer_waits_for_the_others() {
        let mut gather = Gather::new(2, "reply", blank);
        assert_eq!(gather.answer(0, ""), None);
        // The wait is over with only the empty answer in: still waiting.
        assert_eq!(gather.overdue(), None);
        // Another empty answer that is not the last: still waiting.
        let mut three = Gather::new(3, "reply", blank);
        assert_eq!(three.answer(0, ""), None);
        assert_eq!(three.overdue(), None);
        assert_eq!(three.answer(2, ""), None);
        // The one that finds something is handed over with the rest.
        assert_eq!(three.answer(1, "b"), Some((vec!["", "b", ""], "reply")));
        // Found late, after the wait: at once, without waiting for others.
        assert_eq!(gather.answer(1, "b"), Some((vec!["", "b"], "reply")));
        // All empty and all in: handed over (nothing found, truly).
        let mut gather = Gather::new(2, "reply", blank);
        assert_eq!(gather.overdue(), None);
        assert_eq!(gather.answer(1, ""), None);
        assert_eq!(gather.answer(0, ""), Some((vec!["", ""], "reply")));
        // Given up with a server still out: what arrived, once.
        let mut gather = Gather::new(2, "reply", blank);
        assert_eq!(gather.answer(0, ""), None);
        assert_eq!(gather.overdue(), None);
        assert_eq!(gather.given_up(), Some((vec![""], "reply")));
        assert_eq!(gather.answer(1, "late"), None);
    }

    /// Find usages of several servers: never "none found" while a server
    /// is out; what was found shown once the first wait is over, and grown
    /// by later answers that find something.
    #[test]
    fn usages_wait_for_every_server_and_grow() {
        let empty: fn(&&str) -> bool = |s| s.is_empty();
        let show = |answers: &[&'static str], complete| Landed::Show {
            answers: answers.to_vec(),
            complete,
        };
        let grow = |answers: &[&'static str], complete| Landed::Grow {
            answers: answers.to_vec(),
            complete,
        };
        // The trace of the review: Vue's server answers `[]` at once, vtsls
        // seconds later with the usages.
        let mut p = Patient::new(2, empty);
        assert_eq!(p.answer(1, ""), Landed::Wait);
        assert_eq!(p.early(), Landed::Wait);
        assert_eq!(p.answer(0, "usages"), show(&["usages", ""], true));
        assert_eq!(p.given_up(), Landed::Wait);
        // Something found early: shown, then grown, then complete.
        let mut p = Patient::new(3, empty);
        assert_eq!(p.answer(2, "c"), Landed::Wait);
        assert_eq!(p.early(), show(&["c"], false));
        assert_eq!(p.early(), Landed::Wait);
        assert_eq!(p.answer(0, "a"), grow(&["a", "c"], false));
        assert_eq!(p.answer(1, ""), grow(&["a", "", "c"], true));
        assert_eq!(p.answer(1, "again"), Landed::Wait);
        // Shown, a late empty answer that is not the last changes nothing.
        let mut p = Patient::new(3, empty);
        p.answer(0, "a");
        p.early();
        assert_eq!(p.answer(1, ""), Landed::Wait);
        // Every server answered empty: shown empty (none found, truly).
        let mut p = Patient::new(2, empty);
        assert_eq!(p.answer(0, ""), Landed::Wait);
        assert_eq!(p.answer(1, ""), show(&["", ""], true));
        // Given up with nothing found: the servers out, never "none found";
        // a later answer is dropped.
        let mut p = Patient::new(3, empty);
        p.answer(1, "");
        assert_eq!(p.early(), Landed::Wait);
        assert_eq!(p.given_up(), Landed::Unanswered(vec![0, 2]));
        assert_eq!(p.answer(0, "late"), Landed::Wait);
        // Given up after a list was shown: it stays, later answers dropped.
        let mut p = Patient::new(2, empty);
        p.answer(0, "a");
        p.early();
        assert_eq!(p.given_up(), Landed::Wait);
        assert_eq!(p.answer(1, "b"), Landed::Wait);
        // One server alone: its answer at once.
        let mut p = Patient::new(1, empty);
        assert_eq!(p.answer(0, ""), show(&[""], true));
    }

    fn pending(method: &str, params: Value) -> Pending {
        Pending::new(method, &params, Box::new(|_, _, _| {}))
    }

    #[test]
    fn synced_is_what_was_sent() {
        let mut versions = Versions::default();
        let opened = versions.advance();
        let mut synced = Synced {
            opened,
            version: opened,
            buffer_version: 7,
            text: "one\n".into(),
        };
        let state = |s: &Synced| (s.opened, s.version, s.buffer_version, s.text.clone());
        let uri = || Some(A.parse().unwrap());
        let before = state(&synced);

        // The server has it, or there is nothing to send it for: no
        // version is used.
        let enc = Some(Encoding::Utf16);
        let same = synced.change(uri(), "one\n".into(), 7, enc, &mut versions);
        assert!(same.is_none());
        let lost = synced.change(None, "ones\n".into(), 8, enc, &mut versions);
        assert!(lost.is_none());
        assert_eq!(state(&synced), before);

        // A range, then nothing new in a new version of the buffer, the
        // whole text (a server that is not ready, say) and a range again.
        let mut version = opened;
        for (text, buffer_version, incremental, sent, ranged) in [
            ("ones\n", 8, enc, "s", true),
            ("ones\n", 10, enc, "", true),
            ("two\n", 11, None, "two\n", false),
            ("two!\n", 12, enc, "!", true),
        ] {
            let params = synced
                .change(
                    uri(),
                    text.into(),
                    buffer_version,
                    incremental,
                    &mut versions,
                )
                .unwrap();
            version += 1;
            assert_eq!(params.text_document.uri.as_str(), A);
            assert_eq!(params.text_document.version, version);
            let [change] = params.content_changes.as_slice() else {
                panic!("one change, got {:?}", params.content_changes);
            };
            assert_eq!(change.text, sent);
            assert_eq!(change.range.is_some(), ranged);
            let now = (opened, version, buffer_version, text.to_string());
            assert_eq!(state(&synced), now);
        }
        assert_eq!(versions.advance(), version + 1);
    }

    #[test]
    fn a_move_drops_the_answers_for_the_old_path() {
        let about = |uri: &str| serde_json::json!({"textDocument": {"uri": uri}});
        assert!(!pending("textDocument/hover", about(A)).keep_after_move(A));
        assert!(!pending("textDocument/rename", about(A)).keep_after_move(A));
        let mut other = pending("textDocument/hover", about("file:///w/b.rs"));
        assert!(other.keep_after_move(A) && !other.moved);
        let resolve = serde_json::json!({"label": "x"});
        let mut resolve = pending("completionItem/resolve", resolve);
        assert!(resolve.keep_after_move(A) && !resolve.moved);
        // A save may wait for its formatting, which is not used any more,
        // also when the file moves back.
        let mut format = pending("textDocument/formatting", about(A));
        assert!(format.keep_after_move("file:///w/b.rs") && !format.moved);
        assert!(format.keep_after_move(A) && format.moved);
        assert!(format.keep_after_move("file:///w/b.rs") && format.moved);
    }

    #[test]
    fn formatting_is_used_for_the_text_it_was_asked_for_only() {
        let edit = lsp::TextEdit::new(lsp::Range::default(), " ".into());
        let answer = || Ok(serde_json::json!([edit]));
        assert_eq!(formatting_edits(answer(), 7, 7).len(), 1);
        // Typed or undone since, or formatted by an earlier answer.
        for now in [6, 8] {
            assert!(formatting_edits(answer(), 7, now).is_empty());
        }
        assert!(formatting_edits(Ok(Value::Null), 7, 7).is_empty());
        let error = ResponseError::new(0, "the server has stopped");
        assert!(formatting_edits(Err(error), 7, 7).is_empty());
    }

    #[test]
    fn what_waits_is_answered_for_a_server_that_is_gone() {
        let about = || serde_json::json!({"textDocument": {"uri": A}});
        let mut all = HashMap::new();
        for id in 0..24 {
            let p = match id % 6 {
                0 => pending("textDocument/formatting", about()),
                1 => pending("textDocument/rename", about()),
                // Step 7's review: a request relayed for Vue's server,
                // which waits for its answer, is answered too.
                2 => Pending::relayed(
                    "workspace/executeCommand",
                    &serde_json::json!({"command": "typescript.tsserverRequest"}),
                    Box::new(|_, _, _| {}),
                ),
                3 => pending("workspace/executeCommand", Value::Null),
                // Gathered answers: find usages, completion, code actions.
                4 => pending("textDocument/references", about()),
                _ => pending("textDocument/hover", about()),
            };
            all.insert(RequestId(id), p);
        }
        // Also for a file that moved meanwhile.
        for p in all.values_mut() {
            p.keep_after_move(A);
        }
        let replies = replies_when_gone(all).into_iter();
        let answered: Vec<i64> = replies.map(|(id, _)| id.0).collect();
        let want: Vec<i64> = (0..24).filter(|id| [0, 2, 4].contains(&(id % 6))).collect();
        assert_eq!(answered, want);
        assert!(pending("textDocument/completion", Value::Null).when_gone);
        assert!(pending("textDocument/codeAction", Value::Null).when_gone);
    }

    #[test]
    fn an_edit_may_be_the_first_commands_in_flight() {
        let mut versions = Versions::default();
        let mut all = HashMap::new();
        let mut add = |id, command: bool| {
            let mut p = pending("", Value::Null);
            versions.advance();
            p.command = command.then(|| versions.moment());
            all.insert(RequestId(id), p);
        };
        add(1, false);
        add(2, false);
        assert!(command_in_flight(&HashMap::new()).is_none());
        for (id, command) in [(3, true), (4, false), (5, true)] {
            add(id, command);
        }
        let first = command_in_flight(&all).unwrap();
        let path = Path::new("/w/a.rs");
        let file = |version| FileState {
            sent: Some(Sent {
                opened: 1,
                version,
                current: true,
            }),
            unsaved: false,
            modified: None,
        };
        let stale = |version| {
            let source = Source::Request(Some(first));
            is_stale(path, None, source, &versions, &file(version))
        };
        // Sent third: before it, and after.
        assert!(!stale(3));
        assert!(stale(4));
    }

    #[test]
    fn a_late_edit_does_not_bring_the_old_path_back() {
        let dir = std::env::temp_dir().join(format!("weep-late-edit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (old, new) = (dir.join("a.rs"), dir.join("b.rs"));
        std::fs::write(&old, "one\n").unwrap();
        std::fs::rename(&old, &new).unwrap();
        // A resolved code action that creates and edits the old path.
        let uri = weep_lsp::uri(&old).unwrap();
        let edit: lsp::WorkspaceEdit = serde_json::from_value(serde_json::json!({
            "documentChanges": [
                {"kind": "create", "uri": uri},
                {"textDocument": {"uri": uri, "version": null}, "edits": [{
                    "range": {
                        "start": {"line": 0, "character": 0},
                        "end": {"line": 0, "character": 3},
                    },
                    "newText": "two",
                }]},
            ],
        }))
        .unwrap();
        let files = weep_lsp::workspace_edit_files(&edit);
        assert_eq!(files.len(), 1);
        let path = weep_lsp::path(&files[0].uri).unwrap();
        let edit_file = |path: &Path| {
            Rewrite::new(path, &files[0].edits, Encoding::Utf16)
                .and_then(|edited| weep_lsp::rewrite_files(&[edited]))
        };
        let result = edit_file(&path);
        let old_exists = old.exists();
        let kept = std::fs::read_to_string(&new).unwrap();
        // The same edit on a file that is there.
        let edited = edit_file(&new);
        let text = std::fs::read_to_string(&new).unwrap();
        std::fs::remove_file(&new).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        assert!(result.unwrap_err().starts_with("Cannot read"));
        assert!(!old_exists);
        assert_eq!(kept, "one\n");
        assert!(edited.is_ok());
        assert_eq!(text, "two\n");
    }
}

/// The open quick fixes popup's editor, server and actions.
type QuickFixActions = (Entity<EditorView>, Vec<Fix>);

impl Fix {
    fn enabled(&self) -> bool {
        match &self.action {
            lsp::CodeActionOrCommand::CodeAction(a) => a.disabled.is_none(),
            lsp::CodeActionOrCommand::Command(_) => true,
        }
    }

    /// An action of kind `quickfix` (or below it).
    fn is_quick_fix(&self) -> bool {
        match &self.action {
            lsp::CodeActionOrCommand::CodeAction(a) => {
                let kind = a.kind.as_ref().map(|k| k.as_str());
                kind.is_some_and(|k| k == "quickfix" || k.starts_with("quickfix."))
            }
            lsp::CodeActionOrCommand::Command(_) => false,
        }
    }
}

/// The fixes of every server asked, as one list. One server's are left as
/// it ordered them. Several servers': the quick fixes of all first, then
/// the rest, each group in the servers' order, so that a linter's fix for
/// the problem at the caret is not below a type server's refactorings.
fn fixes_together(answers: Vec<Vec<Fix>>) -> Vec<Fix> {
    let several = answers.len() > 1;
    let mut fixes: Vec<Fix> = answers.into_iter().flatten().collect();
    if several {
        // Stable: within a group the order stays.
        fixes.sort_by_key(|f| !f.is_quick_fix());
    }
    fixes
}

/// How long several servers' code actions are waited for before those
/// that arrived are shown without the rest (M11; WEEP's own estimate,
/// `docs/fleet-probe.md`, "M11"). A server that never answers (busy, or
/// gone) then holds the others' back no longer.
const CODE_ACTIONS_WAIT: Duration = Duration::from_millis(1500);

/// How long a question asked of several servers waits for one that has
/// not answered when nothing else found anything: after it the question
/// is given up ([`Gather::given_up`], [`Patient::given_up`]). Step 7's
/// review: vtsls loading a project answers find usages in a Vue component
/// seconds after the Vue server's empty answer. WEEP's own estimate,
/// `docs/fleet-probe.md`, "The web pack, step 7".
const ASKED_WAIT: Duration = Duration::from_secs(20);

/// The answers to one question asked of several servers, each landing in
/// the place of its server, and what waits for them (`then`: the reply).
/// The last answer to arrive gets them all, in the servers' order, with
/// what waited; no answer before it takes that. Once the wait is over
/// ([`Gather::overdue`]) what has arrived is handed over without the rest
/// if any of it is not empty (`empty`), else the first answer that is not,
/// or all once all are in; an answer after that is dropped. An empty
/// answer that came first never wins over one still out: only when the
/// question is given up ([`Gather::given_up`]) is nothing handed over.
struct Gather<T, W> {
    answers: Vec<Option<T>>,
    then: Option<W>,
    overdue: bool,
    empty: fn(&T) -> bool,
}

impl<T, W> Gather<T, W> {
    fn new(asked: usize, then: W, empty: fn(&T) -> bool) -> Gather<T, W> {
        Gather {
            answers: (0..asked).map(|_| None).collect(),
            then: Some(then),
            overdue: false,
            empty,
        }
    }

    fn answer(&mut self, place: usize, answer: T) -> Option<(Vec<T>, W)> {
        let found = !(self.empty)(&answer);
        *self.answers.get_mut(place)? = Some(answer);
        let all_in = self.answers.iter().all(Option::is_some);
        if all_in || (self.overdue && found) {
            return self.hand_over();
        }
        None
    }

    /// The wait is over: the answers that arrived, in the servers' order,
    /// with what waited, if any found something. Else the first that does
    /// is handed over when it comes.
    fn overdue(&mut self) -> Option<(Vec<T>, W)> {
        self.overdue = true;
        let empty = self.empty;
        if !self.answers.iter().flatten().any(|a| !empty(a)) {
            return None;
        }
        self.hand_over()
    }

    /// The question is given up: what arrived, empty or not, if it was not
    /// handed over yet.
    fn given_up(&mut self) -> Option<(Vec<T>, W)> {
        self.hand_over()
    }

    fn hand_over(&mut self) -> Option<(Vec<T>, W)> {
        let then = self.then.take()?;
        Some((self.answers.drain(..).flatten().collect(), then))
    }
}

/// The answers to a question the user asked of several servers whose list
/// can grow (find usages): every server waited for, up to [`ASKED_WAIT`].
/// Once [`CODE_ACTIONS_WAIT`] is over, what has been found is shown
/// ([`Patient::early`]) and each later answer that finds something grows
/// the list; "none found" is said only when every server has answered.
struct Patient<T> {
    answers: Vec<Option<T>>,
    empty: fn(&T) -> bool,
    shown: bool,
    done: bool,
}

/// What to do with a [`Patient`]'s answers.
#[derive(Debug, PartialEq)]
enum Landed<T> {
    Wait,
    /// Show these answers, in the servers' order; `complete` when every
    /// server answered (with all empty: none found).
    Show {
        answers: Vec<T>,
        complete: bool,
    },
    /// Shown already: the list is now these answers.
    Grow {
        answers: Vec<T>,
        complete: bool,
    },
    /// Given up with nothing found: the servers that did not answer, by
    /// their place.
    Unanswered(Vec<usize>),
}

impl<T: Clone> Patient<T> {
    fn new(asked: usize, empty: fn(&T) -> bool) -> Patient<T> {
        Patient {
            answers: (0..asked).map(|_| None).collect(),
            empty,
            shown: false,
            done: false,
        }
    }

    fn arrived(&self) -> Vec<T> {
        self.answers.iter().flatten().cloned().collect()
    }

    fn found(&self) -> bool {
        let empty = self.empty;
        self.answers.iter().flatten().any(|a| !empty(a))
    }

    fn answer(&mut self, place: usize, answer: T) -> Landed<T> {
        if self.done {
            return Landed::Wait;
        }
        let found = !(self.empty)(&answer);
        let Some(slot) = self.answers.get_mut(place) else {
            return Landed::Wait;
        };
        if slot.is_some() {
            return Landed::Wait;
        }
        *slot = Some(answer);
        let complete = self.answers.iter().all(Option::is_some);
        self.done = complete;
        let answers = self.arrived();
        match (self.shown, complete) {
            (false, true) => {
                self.shown = true;
                Landed::Show { answers, complete }
            }
            (true, _) if found || complete => Landed::Grow { answers, complete },
            _ => Landed::Wait,
        }
    }

    /// The first wait is over: what was found is shown, if anything was.
    fn early(&mut self) -> Landed<T> {
        if self.done || self.shown || !self.found() {
            return Landed::Wait;
        }
        self.shown = true;
        Landed::Show {
            answers: self.arrived(),
            complete: false,
        }
    }

    /// The question is given up: later answers are dropped. Shown already,
    /// the list stays; else what was found, or the servers still out.
    fn given_up(&mut self) -> Landed<T> {
        if self.done {
            return Landed::Wait;
        }
        self.done = true;
        if self.shown {
            return Landed::Wait;
        }
        if self.found() {
            self.shown = true;
            return Landed::Show {
                answers: self.arrived(),
                complete: false,
            };
        }
        let out = self.answers.iter().enumerate();
        Landed::Unanswered(out.filter(|(_, a)| a.is_none()).map(|(i, _)| i).collect())
    }
}

/// A code action's or command's title.
fn action_title(a: &lsp::CodeActionOrCommand) -> String {
    match a {
        lsp::CodeActionOrCommand::CodeAction(a) => a.title.clone(),
        lsp::CodeActionOrCommand::Command(c) => c.title.clone(),
    }
}

/// Whether an action is the server's preferred one and whether it is a
/// quick fix (`editor::problems::primary_first`).
fn primary_kind(a: &lsp::CodeActionOrCommand) -> (bool, bool) {
    match a {
        lsp::CodeActionOrCommand::CodeAction(a) => (
            a.is_preferred == Some(true),
            a.kind
                .as_ref()
                .is_some_and(|k| k.as_str().starts_with("quickfix")),
        ),
        lsp::CodeActionOrCommand::Command(_) => (false, false),
    }
}
