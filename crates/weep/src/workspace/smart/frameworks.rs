//! The web pack's step 7 in the workspace (`docs/web/frameworks.md`): what
//! the frameworks' servers need of Smart Mode beside what every server
//! has. Nothing here names a framework: each thing is a field of a row of
//! the language table.
//!
//! - **Markers** (`weep_lang::Marker`): a server that runs only where the
//!   project uses its tool (Tailwind's: a dependency, a configuration
//!   file, a style sheet's text) is asked about in two parts. The part
//!   that reads the index is the same for every file: it is read once an
//!   index, off the main thread, and kept by row. The part that reads a
//!   file's folder (a manifest's dependencies) is kept by row and folder.
//!   A save of a file a marker reads (a manifest, a style sheet) asks
//!   again; so does a new index. Then each open document gets the servers
//!   wanted for it now and leaves those no longer wanted, and a server
//!   whose reason went away (its marker, the last file of its languages)
//!   is stopped.
//! - **Plugins in the TypeScript server**: a program that loads plugins
//!   (`Program::plugins_at`, vtsls) is started with those of every row
//!   whose language is in the workspace and whose plugin is found
//!   (`servers::plugin_location`); a settings change sends them again.
//! - **The tsdk**: a server told which TypeScript to load gets the
//!   project's, else the one beside it (`servers::tsdk`).
//! - **The relay** (`weep_lsp::relay`): a server that asks the TypeScript
//!   server through its client (Vue's) is passed on to the one running
//!   with plugins, and runs only beside one (decision 7: said once).
//! - **Files told of** (`Server::told_of`) and **watched files**
//!   (`Server::watched_files`): a script file's unsaved text a while after
//!   the typing stops, a save, and the files the index gained or lost,
//!   each sent to the servers that want them: under their root, and for
//!   watched files only those their registered watchers name.

use super::*;
use std::collections::HashSet;
use weep_format::find::Glob;
use weep_lsp::relay;

/// What the workspace keeps for the frameworks' servers.
#[derive(Default)]
pub(in crate::workspace) struct FrameworkState {
    /// The part of each marker that reads the index
    /// (`weep_lang::Marker::in_index`), by row, from the last index; `None`
    /// before the first answer.
    indexed: Option<HashMap<&'static str, bool>>,
    /// The languages of the index's files outside `node_modules`
    /// ([`index_languages`]), read with the walk off the main thread.
    languages: Vec<&'static weep_lang::Language>,
    /// The number of the last asking of `indexed`: an older answer that
    /// lands later is dropped.
    asked: u64,
    /// The part that reads a file's folder
    /// (`weep_lang::Marker::holds_beside`), by row and folder, until a
    /// manifest is saved or the index is built again.
    beside: HashMap<(&'static str, PathBuf), bool>,
    /// Rows whose server could not start beside the TypeScript server
    /// running, said once a session.
    said: HashSet<&'static str>,
    /// The files whose unsaved text the servers told of their language
    /// were sent (Svelte's: `$/onDidChangeTsOrJsFile` with the text), by
    /// the buffer's version sent; a save or a close sends them back to the
    /// disk.
    told: HashMap<PathBuf, u64>,
    /// The files whose text waits to be told ([`TOLD_AFTER`]), by the
    /// number of their last edit.
    telling: HashMap<PathBuf, u64>,
    edits: u64,
    /// The servers' messages said in WEEP's words (`Server::messages`),
    /// each once a session: by row and the message's start.
    reworded: HashSet<(&'static str, &'static str)>,
    /// Servers (their row's id and root) not started for want of a
    /// TypeScript server that loads their plugin (decision 7): tried again
    /// once one starts ([`FrameworkState::host_started`]), unlike a server
    /// that is missing (`SmartMode::absent`).
    waiting: HashSet<(&'static str, PathBuf)>,
}

impl FrameworkState {
    /// `row`'s server at `root` refused (`waits`: for a plugin host);
    /// whether to say why, once a session per row.
    fn refused(&mut self, row: &'static str, root: PathBuf, waits: bool) -> bool {
        if waits {
            self.waiting.insert((row, root));
        }
        self.said.insert(row)
    }

    /// Whether `row`'s server at `root` waits for a plugin host.
    pub(super) fn waits(&self, row: &'static str, root: &Path) -> bool {
        self.waiting.contains(&(row, root.to_path_buf()))
    }

    /// A TypeScript server that loads plugins started: the servers that
    /// waited for it may start. Whether any did.
    fn host_started(&mut self) -> bool {
        let any = !self.waiting.is_empty();
        self.waiting.clear();
        any
    }

    /// Smart Mode turned on again or the servers restarted: nothing waits.
    pub(super) fn forget_waiting(&mut self) {
        self.waiting.clear();
    }
}

/// The request a relayed `tsserver/request` is passed on as.
const EXECUTE: &str = "workspace/executeCommand";

/// What becomes of one request a server relays ([`relay_steps`]).
#[derive(Debug, PartialEq)]
enum RelayStep {
    /// Answered at once with these `tsserver/response` params.
    Answer(Value),
    /// Asked of the TypeScript server with these `workspace/executeCommand`
    /// params; its answer goes back under `id`.
    Ask { id: Value, params: Value },
}

/// The requests of a `tsserver/request` notification: each asked of the
/// TypeScript server when one runs with plugins (`host`), else answered
/// `null` at once, so the relaying server waits for nothing.
fn relay_steps(params: &Value, host: bool) -> Vec<RelayStep> {
    relay::requests(params)
        .into_iter()
        .map(|request| {
            if host {
                RelayStep::Ask {
                    params: relay::execute_params(&request),
                    id: request.id,
                }
            } else {
                RelayStep::Answer(relay::response_params(&request.id, Err(())))
            }
        })
        .collect()
}

/// A TypeScript server's settings `config` (as `trusted` made them, the
/// user's own plugins in them) with the plugins WEEP gave it at its start
/// (`plugins`: where they go, and the list) added again.
fn plugins_kept(plugins: Option<&(&'static str, Value)>, config: &mut Value) {
    if let Some((at, plugins)) = plugins {
        if plugins.as_array().is_some_and(|p| !p.is_empty()) {
            weep_lsp::servers::set_plugins(config, at, plugins.clone());
        }
    }
}

/// The workspace's index and disk, as a marker reads them.
struct Indexed<'a> {
    root: &'a Path,
    files: &'a [String],
}

impl weep_lang::Project for Indexed<'_> {
    fn holds(&self, folder: &Path, name: &str) -> bool {
        folder.join(name).exists()
    }

    fn dependencies(&self, manifest: &Path) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(manifest).ok()?;
        let json: Value = serde_json::from_str(&text).ok()?;
        let names = ["dependencies", "devDependencies", "peerDependencies"]
            .iter()
            .filter_map(|key| json.get(key)?.as_object())
            .flat_map(|deps| deps.keys().cloned())
            .collect();
        Some(names)
    }

    fn files(&self) -> &[String] {
        self.files
    }

    fn head(&self, file: &str, bytes: usize) -> Option<String> {
        use std::io::Read;
        let mut head = Vec::with_capacity(bytes.min(64 * 1024));
        std::fs::File::open(self.root.join(file))
            .ok()?
            .take(bytes as u64)
            .read_to_end(&mut head)
            .ok()?;
        Some(String::from_utf8_lossy(&head).into_owned())
    }
}

/// The languages of `files` outside `node_modules`: a dependency's own
/// files say nothing of the project, and outside git the index holds them.
/// Over the index it is a pass over every file, so the walk's thread runs
/// it (`Workspace::reindex`).
pub(in crate::workspace) fn index_languages(files: &[String]) -> Vec<&'static weep_lang::Language> {
    weep_lang::present(
        files
            .iter()
            .map(String::as_str)
            .filter(|p| !weep_lang::in_node_modules(p)),
    )
}

/// The index part of every marker that reads the index, by row: what
/// [`Workspace::ask_index_markers`] runs off the main thread.
fn index_markers(root: &Path, files: &[String]) -> HashMap<&'static str, bool> {
    weep_lang::markers_in_index(&Indexed { root, files })
        .into_iter()
        .collect()
}

/// The `workspace/didChangeWatchedFiles` kinds.
const CREATED: u32 = 1;
const CHANGED: u32 = 2;
const DELETED: u32 = 3;

/// How long after a watched file's change a server's colours are asked
/// again (an estimate, `docs/fleet-probe.md`: Tailwind's server rebuilt a
/// version 4 project in about 0.5 s on a usual machine).
const REBUILT_AFTER: Duration = Duration::from_millis(1500);

/// How long after the last edit of a script file its unsaved text is told
/// to the servers that want it (Svelte's): typing sends the text once a
/// pause, not once a keystroke. An estimate (`docs/fleet-probe.md`;
/// measured cost in `docs/web/svelte.md`).
const TOLD_AFTER: Duration = Duration::from_millis(300);

/// How long a server stopped because its reason went away has to answer
/// `shutdown` and exit before it is killed (an estimate).
const STOP_GRACE: Duration = Duration::from_secs(5);

/// What an open document and a server whose marker reads the project do
/// after the marker was asked again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    /// The server is wanted for the file and does not have it: the file is
    /// offered (the server starts if it does not run).
    Offer,
    /// The server has the file and is not wanted for it now: `didClose`.
    Close,
    /// Nothing changed.
    Keep,
}

/// [`Follow`] from the marker's answer for the file (`wanted`), whether
/// the server has the file open (`on`), and whether the server failed or
/// is missing at that root (`tried`: not tried again until the mode is
/// toggled).
fn follow(wanted: bool, on: bool, tried: bool) -> Follow {
    match (wanted, on) {
        (true, false) if !tried => Follow::Offer,
        (false, true) => Follow::Close,
        _ => Follow::Keep,
    }
}

/// Whether a server of `row` still has a reason to run: one of its
/// languages is present (`present`, from the index outside `node_modules`
/// and the open documents), and for a row whose marker reads the project,
/// the marker holds for a file it has open or at its root (`marker`).
fn has_reason(
    row: &weep_lang::Server,
    present: &[&'static weep_lang::Language],
    marker: bool,
) -> bool {
    let serves = present.iter().any(|l| l.servers().any(|s| s.id == row.id));
    serves && (!row.marker.reads_index() || marker)
}

/// The watchers a server registered for `workspace/didChangeWatchedFiles`,
/// compiled: which changes it asked to hear of.
struct Watchers {
    globs: Vec<(Option<PathBuf>, Glob, u8)>,
}

impl Watchers {
    fn new<'a>(watchers: impl IntoIterator<Item = &'a lsp::FileSystemWatcher>) -> Watchers {
        let globs = watchers
            .into_iter()
            .filter_map(|w| {
                let (base, pattern) = match &w.glob_pattern {
                    lsp::GlobPattern::String(p) => (None, p.as_str()),
                    lsp::GlobPattern::Relative(r) => {
                        let base = match &r.base_uri {
                            lsp::OneOf::Left(folder) => &folder.uri,
                            lsp::OneOf::Right(uri) => uri,
                        };
                        (Some(base.to_file_path().ok()?), r.pattern.as_str())
                    }
                };
                // Create, change and delete when it names none.
                let kinds = w.kind.map_or(7, |k| k.bits());
                Some((base, Glob::new(pattern)?, kinds))
            })
            .collect();
        Watchers { globs }
    }

    /// Whether a change of `kind` ([`CREATED`], [`CHANGED`], [`DELETED`])
    /// to `path` is one a watcher asked for: a string pattern against the
    /// whole path, a relative one against the path under its base.
    fn take(&self, path: &Path, kind: u32) -> bool {
        let bit = match kind {
            CREATED => 1,
            CHANGED => 2,
            _ => 4,
        };
        self.globs.iter().any(|(base, glob, kinds)| {
            kinds & bit != 0
                && match base {
                    None => glob.matches(Path::new(""), path),
                    Some(base) => path.starts_with(base) && glob.matches(base, path),
                }
        })
    }
}

/// `path` as the markers read it: under the workspace's root, `/` between
/// parts; a file outside it whole.
fn marker_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

impl Workspace {
    /// Whether `row`'s server is wanted for `path` (its marker): the index
    /// part as last read, else the folder part, kept per folder.
    pub(super) fn marker_holds(&mut self, row: &'static weep_lang::Server, path: &Path) -> bool {
        if !row.marker.reads_index() {
            return row.wanted(&self.root, path, &weep_lang::Disk);
        }
        let frameworks = &mut self.smart.frameworks;
        if frameworks
            .indexed
            .as_ref()
            .and_then(|known| known.get(row.id))
            .copied()
            .unwrap_or(false)
        {
            return true;
        }
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        if let Some(known) = frameworks.beside.get(&(row.id, folder.clone())) {
            return *known;
        }
        // The folder part reads manifests, never the index.
        let project = Indexed {
            root: &self.root,
            files: &[],
        };
        let holds = row
            .marker
            .holds_beside(row.root_markers, &self.root, path, &project);
        frameworks.beside.insert((row.id, folder), holds);
        holds
    }

    /// The index part of the markers asked again off the main thread, on
    /// the index as it is; [`Workspace::markers_landed`] takes the answer.
    fn ask_index_markers(&mut self, cx: &mut Context<Self>) {
        let frameworks = &mut self.smart.frameworks;
        frameworks.asked += 1;
        let asked = frameworks.asked;
        let index = self.file_index.clone();
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let answers = cx
                .background_spawn(async move { index_markers(&root, index.entries()) })
                .await;
            let _ = this.update(cx, |this, cx| this.markers_landed(asked, answers, cx));
        })
        .detach();
    }

    /// The index part of the markers arrived: the open documents and the
    /// servers follow what changed.
    fn markers_landed(
        &mut self,
        asked: u64,
        answers: HashMap<&'static str, bool>,
        cx: &mut Context<Self>,
    ) {
        if asked != self.smart.frameworks.asked {
            return;
        }
        self.smart.frameworks.indexed = Some(answers);
        self.markers_again(cx);
    }

    /// The markers' answers again for every open document: a server now
    /// wanted for it gets it (started if need be), one no longer wanted
    /// for it hears `didClose`, and a server left without a reason stops.
    /// A document whose answers did not change is not offered again.
    fn markers_again(&mut self, cx: &mut Context<Self>) {
        if !self.smart.enabled {
            return;
        }
        for doc in self.documents.clone() {
            let Some(path) = doc.read(cx).path.clone() else {
                continue;
            };
            let Some(language) = weep_lang::of_path(&path) else {
                continue;
            };
            let mut offer = false;
            for row in language.servers().filter(|r| r.marker.reads_index()) {
                let root = row.root_on_disk(&self.root, &path);
                let wanted = self.marker_holds(row, &path);
                let running = self.server_at(row, &root);
                let on = running.is_some_and(|ix| self.smart.servers[ix].open.contains_key(&path));
                let key = (row.id, root);
                let tried =
                    self.smart.failed.contains_key(&key) || self.smart.absent.contains(&key);
                match follow(wanted, on, tried) {
                    Follow::Offer => offer = true,
                    Follow::Close => {
                        if let Some(ix) = running {
                            self.close_on(ix, &path, cx);
                        }
                    }
                    Follow::Keep => {}
                }
            }
            if offer {
                self.smart_document_opened(&doc, cx);
            }
        }
        self.stop_unwanted(cx);
    }

    /// `didClose` for `path` to the server at `ix` alone; what it gave the
    /// file goes.
    fn close_on(&mut self, ix: usize, path: &Path, cx: &mut Context<Self>) {
        let server = &mut self.smart.servers[ix];
        if server.open.remove(path).is_none() {
            return;
        }
        self.smart.versions.close(path);
        if let Some(uri) = weep_lsp::uri(path) {
            server
                .client
                .notify::<DidCloseTextDocument>(lsp::DidCloseTextDocumentParams {
                    text_document: lsp::TextDocumentIdentifier { uri },
                });
        }
        let row = server.row;
        self.files_left_by(row, &[path.to_path_buf()], cx);
    }

    /// The languages present: the index's files outside `node_modules`
    /// (a dependency's own files say nothing of the project, and outside
    /// git the index holds them) and the open documents (before the index
    /// is built, the file being opened is what says a language is here).
    fn languages_present(&self, cx: &App) -> Vec<&'static weep_lang::Language> {
        let open: Vec<String> = self
            .documents
            .iter()
            .filter_map(|d| d.read(cx).path.as_ref().map(|p| p.display().to_string()))
            .collect();
        let open = index_languages(&open);
        let indexed = &self.smart.frameworks.languages;
        weep_lang::LANGUAGES
            .iter()
            .filter(|l| {
                let is = |found: &Vec<&'static weep_lang::Language>| {
                    found.iter().any(|f| std::ptr::eq(*f, *l))
                };
                is(indexed) || is(&open)
            })
            .collect()
    }

    /// Every running server that has no reason left ([`has_reason`])
    /// stopped: its marker no longer holds, or the last file of its
    /// languages is gone. A TypeScript server's plugins follow the index
    /// as before (`frameworks_indexed`).
    fn stop_unwanted(&mut self, cx: &mut Context<Self>) {
        let present = self.languages_present(cx);
        for ix in 0..self.smart.servers.len() {
            let server = &self.smart.servers[ix];
            if server.exited {
                continue;
            }
            let row = server.row;
            let marker = !row.marker.reads_index() || {
                let mut files: Vec<PathBuf> = server.open.keys().cloned().collect();
                // At its root, for a server left with no file open.
                files.push(server.root.join(row.root_markers.first().unwrap_or(&"_")));
                files.iter().any(|f| self.marker_holds(row, f))
            };
            if !has_reason(row, &present, marker) {
                self.stop_server(ix, cx);
            }
        }
    }

    /// Stops the server at `ix` as Smart Mode's toggle does (`shutdown`,
    /// then `exit` on its answer), keeping its place so the indexes
    /// replies hold still name the same servers. It is polled until it
    /// exits, and killed after [`STOP_GRACE`]; what it gave its files
    /// goes. Its start is not refused: a reason that comes back starts
    /// another.
    fn stop_server(&mut self, ix: usize, cx: &mut Context<Self>) {
        let server = &mut self.smart.servers[ix];
        if server.exited {
            return;
        }
        server.exited = true;
        server.stopping = true;
        server.client.shutdown();
        let pid = server.client.pid();
        let open: Vec<PathBuf> = std::mem::take(&mut server.open).into_keys().collect();
        let pending = std::mem::take(&mut server.pending);
        let (row, root) = (server.row, server.root.clone());
        eprintln!(
            "weep: Smart Mode: {} stopped: no file of the workspace wants it now",
            row.name
        );
        for path in &open {
            self.smart.versions.close(path);
        }
        self.problems_server_stopped(row.id, &root, cx);
        self.files_left_by(row, &open, cx);
        self.server_gone(pending, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STOP_GRACE).await;
            let _ = this.update(cx, |this, _| {
                let server = this.smart.servers.get_mut(ix);
                if let Some(server) = server.filter(|s| s.stopping && s.client.pid() == pid) {
                    server.client.kill();
                    server.stopping = false;
                }
            });
        })
        .detach();
        cx.notify();
    }
    /// What a server's start needs beyond its row's settings: the
    /// TypeScript it is told of, the plugins of a TypeScript server, and
    /// for a server that relays, the TypeScript server it relays to. `Err`
    /// with the words why it does not start.
    pub(super) fn prepare_start(
        &mut self,
        row: &'static weep_lang::Server,
        root: &Path,
        command: &mut weep_lsp::ServerCommand,
        config: &mut Value,
        cx: &App,
    ) -> Result<Option<(&'static str, Value)>, String> {
        let own = servers_dir();
        if row.type_server_relay && self.plugin_host().is_none() {
            return Err(format!(
                "{} needs vtsls as the TypeScript server, which loads its plugin; \
                 it was not started",
                row.name
            ));
        }
        if row.tsdk != weep_lang::Tsdk::None {
            let own = own
                .as_deref()
                .map(|o| weep_lsp::servers::own_folder(o, row));
            match weep_lsp::servers::tsdk(root, Some(&command.program), own.as_deref()) {
                Some(tsdk) => command.set_tsdk(&tsdk),
                None => {
                    return Err(format!(
                        "{} needs TypeScript 6 or older: none was found in the project's \
                         node_modules or beside the server ({})",
                        row.name,
                        row.install.as_ref().map_or("", |i| i.line)
                    ))
                }
            }
        }
        let Some(at) = command.program_row().and_then(|p| p.plugins_at) else {
            return Ok(None);
        };
        let plugins = self.plugins_for(root, own.as_deref(), cx);
        if plugins.as_array().is_some_and(|p| !p.is_empty()) {
            weep_lsp::servers::set_plugins(config, at, plugins.clone());
        }
        Ok(Some((at, plugins)))
    }

    /// The plugins a TypeScript server at `root` is started with: those of
    /// the rows whose languages are in the workspace, each where it is
    /// found (the project's, beside its server, WEEP's folder). None in a
    /// workspace without a framework's file (the quiet rule).
    fn plugins_for(&self, root: &Path, own: Option<&Path>, cx: &App) -> Value {
        // The index outside `node_modules`, and the open documents.
        let present = self.languages_present(cx);
        let mut found = Vec::new();
        for row in weep_lsp::servers::plugin_rows(&present) {
            let Some(plugin) = &row.ts_plugin else {
                continue;
            };
            let program = weep_lsp::servers::find(row, root, own)
                .ok()
                .map(|c| c.program);
            let own = own.map(|o| weep_lsp::servers::own_folder(o, row));
            let location = weep_lsp::servers::plugin_location(
                plugin.name,
                root,
                program.as_deref(),
                own.as_deref(),
            );
            if let Some(location) = location {
                found.push((plugin, location));
            }
        }
        weep_lsp::servers::global_plugins(&found)
    }

    /// The running server that loads plugins (vtsls).
    fn plugin_host(&self) -> Option<usize> {
        self.smart
            .servers
            .iter()
            .position(|s| !s.exited && s.plugins.is_some())
    }

    /// A server's start was refused by [`Workspace::prepare_start`]: said
    /// once a session. One that relays waits for a TypeScript server that
    /// loads plugins and starts with the next ([`Workspace::host_started`]);
    /// any other is not tried again until Smart Mode is toggled or an
    /// install brings what it lacked (`SmartMode::absent`).
    pub(super) fn start_refused(
        &mut self,
        row: &'static weep_lang::Server,
        root: PathBuf,
        why: String,
        cx: &mut Context<Self>,
    ) {
        let waits = row.type_server_relay && self.plugin_host().is_none();
        if !waits {
            self.smart.absent.insert((row.id, root.clone()));
        }
        if self.smart.frameworks.refused(row.id, root, waits) {
            self.notify(Level::Info, "Smart Mode", Some(why), cx);
        }
    }

    /// The server at `ix` started; when it loads plugins, the servers that
    /// waited for one are offered the open documents again (after this
    /// start's own document is opened on it).
    pub(super) fn host_started(&mut self, ix: usize, cx: &mut Context<Self>) {
        let hosts = self.smart.servers[ix].plugins.is_some();
        if !hosts || !self.smart.frameworks.host_started() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                if this.smart.enabled {
                    for doc in this.documents.clone() {
                        this.smart_document_opened(&doc, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// A server's `window/showMessage`: the text to say, `None` to say
    /// nothing. A message its row says otherwise (`Server::messages`,
    /// Astro's warnings of a missing Astro or Prettier, which its server
    /// repeats at every start and for every root) is said in WEEP's words
    /// once a session, or dropped; any other as it came.
    pub(super) fn server_message(&mut self, ix: usize, text: String) -> Option<String> {
        let row = self.smart.servers[ix].row;
        let Some(reworded) = row.messages.iter().find(|m| text.starts_with(m.starts)) else {
            return Some(text);
        };
        let first = self
            .smart
            .frameworks
            .reworded
            .insert((row.id, reworded.starts));
        first.then_some(reworded.says?.to_string())
    }

    /// A server's own notification ([`Event::Notification`]).
    pub(super) fn server_notification(
        &mut self,
        ix: usize,
        method: &str,
        params: Value,
        cx: &mut Context<Self>,
    ) {
        if method == relay::REQUEST && self.smart.servers[ix].row.type_server_relay {
            self.relay(ix, &params);
        }
        if self.smart.servers[ix].row.colours_again.contains(&method) {
            self.colours_again(ix, cx);
        }
    }

    /// The colours of every file open on the server at `ix` asked of it
    /// again (its project was built or changed: `Server::colours_again`).
    fn colours_again(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(server) = self.smart.servers.get(ix).filter(|s| !s.exited) else {
            return;
        };
        let paths: Vec<PathBuf> = server.open.keys().cloned().collect();
        for path in paths {
            self.send_colours_request_to(ix, &path, cx);
        }
    }

    /// Passes the requests of the server at `from` to the TypeScript
    /// server and its answers back; with none running, each is answered
    /// `null` at once. A request in flight when the TypeScript server
    /// exits is answered `null` then (`Pending::relayed`).
    fn relay(&mut self, from: usize, params: &Value) {
        let host = self.plugin_host();
        for step in relay_steps(params, host.is_some()) {
            let (id, asked) = match step {
                RelayStep::Answer(back) => {
                    self.smart.servers[from]
                        .client
                        .notify_raw(relay::RESPONSE, back);
                    continue;
                }
                RelayStep::Ask { id, params } => (id, params),
            };
            let Some(host) = host else {
                continue;
            };
            let reply: Reply = Box::new(move |this, result, _cx| {
                let back = relay::response_params(&id, result.as_ref().map_err(|_| ()));
                if let Some(server) = this.smart.servers.get_mut(from).filter(|s| !s.exited) {
                    server.client.notify_raw(relay::RESPONSE, back);
                }
            });
            let server = &mut self.smart.servers[host];
            let pending = Pending::relayed(EXECUTE, &asked, reply);
            let id = server.client.request_raw(EXECUTE, asked);
            server.pending.insert(id, pending);
        }
    }

    /// The plugins again in a TypeScript server's settings after a change
    /// (they are no user's key): `config` as `trusted` made it.
    pub(super) fn keep_plugins(server: &Server, config: &mut Value) {
        plugins_kept(server.plugins.as_ref(), config);
    }

    /// The running servers told of the files of `path`'s language
    /// (`Server::told_of`) whose root holds it.
    fn told_to(&self, path: &Path) -> Vec<usize> {
        let language = weep_lsp::language_id(path);
        (0..self.smart.servers.len())
            .filter(|&ix| {
                let server = &self.smart.servers[ix];
                !server.exited && server.row.is_told_of(language) && path.starts_with(&server.root)
            })
            .collect()
    }

    /// A file edited and not saved: the servers told of its language get
    /// its text (Svelte's server reads a script file a component imports
    /// from the disk otherwise: `docs/web/svelte.md`), [`TOLD_AFTER`] after
    /// the last edit, so typing sends it once a pause.
    pub(super) fn frameworks_changed(&mut self, path: &Path, version: u64, cx: &mut Context<Self>) {
        if self.smart.frameworks.told.get(path) == Some(&version) || self.told_to(path).is_empty() {
            return;
        }
        let frameworks = &mut self.smart.frameworks;
        frameworks.edits += 1;
        let edit = frameworks.edits;
        frameworks.telling.insert(path.to_path_buf(), edit);
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOLD_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.frameworks.telling.get(&path) == Some(&edit) {
                    this.smart.frameworks.telling.remove(&path);
                    this.tell_text(&path, cx);
                }
            });
        })
        .detach();
    }

    /// The open text of `path` to the servers told of it, once a version.
    fn tell_text(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(doc) = self.document_at(path, cx) else {
            return;
        };
        let version = doc.read(cx).buffer.version();
        let told = self.told_to(path);
        if told.is_empty() || self.smart.frameworks.told.get(path) == Some(&version) {
            return;
        }
        let Some(uri) = weep_lsp::uri(path) else {
            return;
        };
        let text = doc.read(cx).buffer.text();
        self.smart
            .frameworks
            .told
            .insert(path.to_path_buf(), version);
        for ix in told {
            let server = &mut self.smart.servers[ix];
            if let Some(told) = &server.row.told_of {
                server.client.notify_raw(
                    told.method,
                    serde_json::json!({ "uri": uri, "changes": [{ "text": text }] }),
                );
            }
        }
    }

    /// A file closed: if its unsaved text was told, the servers read it
    /// from the disk again (its edits may have been dropped).
    pub(super) fn frameworks_closed(&mut self, path: &Path) {
        self.smart.frameworks.telling.remove(path);
        if self.smart.frameworks.told.remove(path).is_some() {
            self.tell_of(path);
        }
    }

    /// A file saved: the servers told of its language hear of it, and the
    /// servers that watch it.
    pub(super) fn frameworks_saved(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.smart.frameworks.telling.remove(path);
        self.smart.frameworks.told.remove(path);
        self.tell_of(path);
        self.files_watched(vec![(path.to_path_buf(), CHANGED)], cx);
    }

    /// The servers told of `path`'s language: read it from the disk.
    fn tell_of(&mut self, path: &Path) {
        let Some(uri) = weep_lsp::uri(path) else {
            return;
        };
        for ix in self.told_to(path) {
            let server = &mut self.smart.servers[ix];
            if let Some(told) = &server.row.told_of {
                server
                    .client
                    .notify_raw(told.method, serde_json::json!({ "uri": uri }));
            }
        }
    }

    /// A document opened: when a marker reads its text (a manifest, a
    /// style sheet), its saves ask the marker again, whatever server runs
    /// on it (none may: a `package.json` without the JSON server).
    pub(in crate::workspace) fn frameworks_document_opened(
        &mut self,
        doc: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = doc.read(cx).path.clone() else {
            return;
        };
        let file = marker_path(&self.root, &path);
        let read = weep_lang::SERVERS
            .iter()
            .any(|row| row.marker.reads_text_of(&file).is_some());
        if !read {
            return;
        }
        // A reload from the disk (another program wrote the file while it
        // was open) is a save too.
        cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| {
            if matches!(event, DocumentEvent::Saved) {
                if let Some(path) = doc.read(cx).path.clone() {
                    this.marker_text_saved(&path, cx);
                }
            }
        })
        .detach();
    }

    /// A file a marker reads was saved: the part of the answer it feeds is
    /// forgotten and asked again (a manifest's at once, the index's off the
    /// main thread), then the documents and servers follow.
    fn marker_text_saved(&mut self, path: &Path, cx: &mut Context<Self>) {
        let file = marker_path(&self.root, path);
        let (mut manifest, mut index) = (false, false);
        for row in weep_lang::SERVERS {
            match row.marker.reads_text_of(&file) {
                Some(weep_lang::Reads::Manifest) => {
                    self.smart
                        .frameworks
                        .beside
                        .retain(|(id, _), _| *id != row.id);
                    manifest = true;
                }
                Some(weep_lang::Reads::Index) => index = true,
                None => {}
            }
        }
        if index {
            self.ask_index_markers(cx);
        } else if manifest {
            self.markers_again(cx);
        }
    }

    /// The index was built again (`reindex`): what it gained and lost goes
    /// to the servers that watch it, the markers are asked again (the
    /// answer then moves the documents and servers), and a TypeScript
    /// server's plugins follow. The folder part of the markers is
    /// forgotten too: a package manager's install renames its lock file
    /// into the manifest's folder, which the folder watcher sees and
    /// rebuilds the index for (a manifest changed by another program
    /// reaches WEEP only so, or as a save of its open document).
    pub(in crate::workspace) fn frameworks_indexed(
        &mut self,
        before: &[String],
        languages: Vec<&'static weep_lang::Language>,
        cx: &mut Context<Self>,
    ) {
        self.smart.frameworks.languages = languages;
        self.smart.frameworks.beside.clear();
        // A framework's file came or went: the TypeScript server's plugins
        // follow, sent whole with its settings.
        if let Some(host) = self.plugin_host() {
            let root = self.smart.servers[host].root.clone();
            let plugins = self.plugins_for(&root, servers_dir().as_deref(), cx);
            if let Some((_, given)) = &mut self.smart.servers[host].plugins {
                if *given != plugins {
                    *given = plugins;
                    self.server_config_changed(cx);
                }
            }
        }
        let watching = self
            .smart
            .servers
            .iter()
            .any(|s| !s.exited && s.row.watched_files);
        if watching && !before.is_empty() {
            let after = self.file_index.entries();
            let old: HashSet<&String> = before.iter().collect();
            let new: HashSet<&String> = after.iter().collect();
            let mut changes: Vec<(PathBuf, u32)> = after
                .iter()
                .filter(|f| !old.contains(f))
                .map(|f| (self.root.join(f), CREATED))
                .collect();
            changes.extend(
                before
                    .iter()
                    .filter(|f| !new.contains(f))
                    .map(|f| (self.root.join(f), DELETED)),
            );
            self.files_watched(changes, cx);
        }
        self.ask_index_markers(cx);
    }

    /// `workspace/didChangeWatchedFiles` to the servers that watch files,
    /// each for the files under its root its registered watchers name. A
    /// server whose colours follow its project (`Server::colours_again`)
    /// is asked for them again a while later, when it was told of a
    /// change: Tailwind's rebuilds its project on a style sheet's change
    /// and says nothing when done.
    fn files_watched(&mut self, changes: Vec<(PathBuf, u32)>, cx: &mut Context<Self>) {
        if changes.is_empty() {
            return;
        }
        let mut told = Vec::new();
        for (ix, server) in self.smart.servers.iter_mut().enumerate() {
            if server.exited || !server.row.watched_files {
                continue;
            }
            let watchers = Watchers::new(server.client.file_watchers());
            let events: Vec<Value> = changes
                .iter()
                .filter(|(p, kind)| p.starts_with(&server.root) && watchers.take(p, *kind))
                .filter_map(|(p, kind)| {
                    let uri = weep_lsp::uri(p)?;
                    Some(serde_json::json!({ "uri": uri, "type": kind }))
                })
                .collect();
            if !events.is_empty() {
                server.client.notify_raw(
                    "workspace/didChangeWatchedFiles",
                    serde_json::json!({ "changes": events }),
                );
                if !server.row.colours_again.is_empty() {
                    told.push((ix, server.client.pid()));
                }
            }
        }
        for (ix, pid) in told {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REBUILT_AFTER).await;
                let _ = this.update(cx, |this, cx| {
                    // The same server, still running.
                    let same = this.smart.servers.get(ix).map(|s| s.client.pid());
                    if same == Some(pid) {
                        this.colours_again(ix, cx);
                    }
                });
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_follows_the_markers_answer() {
        // Wanted now and not open on the server: offered, unless the
        // server failed or is missing there.
        assert_eq!(follow(true, false, false), Follow::Offer);
        assert_eq!(follow(true, false, true), Follow::Keep);
        // Open and still wanted: nothing (no text copied, nothing sent).
        assert_eq!(follow(true, true, false), Follow::Keep);
        // Open and no longer wanted: closed on that server.
        assert_eq!(follow(false, true, false), Follow::Close);
        assert_eq!(follow(false, false, false), Follow::Keep);
    }

    #[test]
    fn a_server_runs_while_its_reason_holds() {
        let row = |id| weep_lang::server(id).unwrap();
        let present = |files: &[&str]| weep_lang::present(files.iter().copied());
        // A framework's server: while a file of its language is here.
        let svelte = present(&["src/App.svelte", "src/main.ts"]);
        assert!(has_reason(row("svelte"), &svelte, true));
        let gone = present(&["src/main.ts"]);
        assert!(!has_reason(row("svelte"), &gone, true));
        assert!(!has_reason(row("vue"), &gone, true));
        assert!(!has_reason(row("astro"), &gone, true));
        // The TypeScript server stays for the script files.
        assert!(has_reason(row("typescript"), &gone, true));
        // Tailwind: a host file present and its marker holding.
        let page = present(&["index.html", "site.less"]);
        assert!(has_reason(row("tailwind"), &page, true));
        assert!(!has_reason(row("tailwind"), &page, false));
        assert!(!has_reason(row("tailwind"), &present(&["a.rs"]), true));
        // rust-analyzer by its manifest alone.
        assert!(has_reason(
            row("rust-analyzer"),
            &present(&["Cargo.toml"]),
            true
        ));
    }

    fn watchers(json: Value) -> Watchers {
        let list: Vec<lsp::FileSystemWatcher> = serde_json::from_value(json).unwrap();
        Watchers::new(&list)
    }

    /// Tailwind's own first registration (its server's source: the
    /// configuration files, lock files, style sheets and `tsconfig`s
    /// anywhere), then a project's own files and a relative pattern.
    #[test]
    fn a_watched_file_is_one_a_watcher_names() {
        let w = watchers(serde_json::json!([
            {"globPattern": "**/{tailwind,tailwind.config,tailwind.*.config,tailwind.config.*}.{js,cjs,ts,mjs,mts,cts}"},
            {"globPattern": "**/{package-lock.json,yarn.lock,pnpm-lock.yaml}"},
            {"globPattern": "**/*.{css,scss,sass,less,pcss}"},
            {"globPattern": "**/{tsconfig,tsconfig.*,jsconfig,jsconfig.*}.json"},
        ]));
        let p = |s: &str| PathBuf::from(s);
        for yes in [
            "/w/src/app.css",
            "/w/a/b/theme.scss",
            "/w/tailwind.config.ts",
            "/w/web/tailwind.site.config.mjs",
            "/w/package-lock.json",
            "/w/tsconfig.app.json",
        ] {
            for kind in [CREATED, CHANGED, DELETED] {
                assert!(w.take(&p(yes), kind), "{yes}");
            }
        }
        for no in [
            "/w/src/main.ts",
            "/w/README.md",
            "/w/src/App.vue",
            "/w/package.json",
            "/w/src/app.css.map",
        ] {
            assert!(!w.take(&p(no), CHANGED), "{no}");
        }
        // A kind of its own: only changes.
        let changes = watchers(serde_json::json!([{"globPattern": "**/package.json", "kind": 2}]));
        assert!(changes.take(&p("/w/package.json"), CHANGED));
        assert!(!changes.take(&p("/w/package.json"), CREATED));
        assert!(!changes.take(&p("/w/package.json"), DELETED));
        // A relative pattern: under its base alone. On Windows a `file:`
        // URI is a path only with a drive, so the base and the files have one.
        let (base, drive) = if cfg!(windows) {
            ("file:///C:/w/app", "C:")
        } else {
            ("file:///w/app", "")
        };
        let relative = watchers(serde_json::json!([{
            "globPattern": {"baseUri": base, "pattern": "src/**/*.html"}
        }]));
        let d = |s: &str| PathBuf::from(format!("{drive}{s}"));
        assert!(relative.take(&d("/w/app/src/a/index.html"), CHANGED));
        assert!(!relative.take(&d("/w/other/src/index.html"), CHANGED));
        assert!(!relative.take(&d("/w/app/index.html"), CHANGED));
        // A project's own, as Tailwind 0.16 registers them: its style sheet
        // and folders by their whole path, each that path alone (as VS Code
        // reads a pattern without a wildcard).
        let project = watchers(serde_json::json!([
            {"globPattern": "/w/src/app.css"},
            {"globPattern": "/w/src"},
        ]));
        assert!(project.take(&p("/w/src/app.css"), CHANGED));
        assert!(project.take(&p("/w/src"), DELETED));
        assert!(!project.take(&p("/w/src/index.html"), CREATED));
        // None registered: nothing is sent.
        let none = watchers(serde_json::json!([]));
        assert!(!none.take(&p("/w/src/app.css"), CHANGED));
    }

    /// The index part of the markers, read from a real folder as the
    /// workspace reads it off its main thread: a Less project whose
    /// variables are named as Tailwind's at-rules holds nothing; a style
    /// sheet importing Tailwind holds.
    #[test]
    fn the_index_part_is_read_once_for_every_row() {
        let dir = std::env::temp_dir().join(format!("weep-markers-{}", std::process::id()));
        let root = dir.as_path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/site.less"),
            "@theme: dark;\n@plugin \"p\";\n/* x@apply.dev */\n",
        )
        .unwrap();
        let mut files = vec!["src/site.less".to_string()];
        assert_eq!(index_markers(root, &files).get("tailwind"), Some(&false));
        std::fs::write(root.join("src/app.css"), "@import \"tailwindcss\";\n").unwrap();
        files.push("src/app.css".to_string());
        assert_eq!(index_markers(root, &files).get("tailwind"), Some(&true));
        // Only the rows whose marker reads the index.
        assert!(index_markers(root, &files)
            .keys()
            .all(|id| { weep_lang::server(id).is_some_and(|row| row.marker.reads_index()) }));
        assert_eq!(marker_path(root, &root.join("src/app.css")), "src/app.css");
        assert_eq!(
            marker_path(root, Path::new("/x/package.json")),
            "/x/package.json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod relay_tests {
    use super::*;
    use serde_json::json;

    /// With no TypeScript server running with plugins, every request a
    /// server relays is answered `null` at once, under its own id; with
    /// one, each is asked of it.
    #[test]
    fn a_relay_without_a_host_is_answered_null_at_once() {
        let params = json!([
            [7, "_vue:projectInfo", {"file": "/p/App.vue"}],
            [8, "_vue:getComponentNames", {"file": "/p/App.vue"}]
        ]);
        assert_eq!(
            relay_steps(&params, false),
            [
                RelayStep::Answer(json!([[7, null]])),
                RelayStep::Answer(json!([[8, null]]))
            ]
        );
        let asked = relay_steps(&params, true);
        assert_eq!(asked.len(), 2);
        let RelayStep::Ask { id, params } = &asked[1] else {
            panic!("{asked:?}");
        };
        assert_eq!(id, &json!(8));
        assert_eq!(params["command"], json!(relay::COMMAND));
        assert_eq!(params["arguments"][0], json!("_vue:getComponentNames"));
        // Nothing to relay, nothing done.
        assert!(relay_steps(&json!(null), false).is_empty());
    }

    /// Decision 7's refusal waits for a TypeScript server that loads
    /// plugins: once one starts, the server may start (the review's vtsls
    /// installed on a click). Said once a row, however often refused.
    #[test]
    fn a_relaying_server_refused_starts_with_the_next_plugin_host() {
        let mut state = FrameworkState::default();
        let root = PathBuf::from("/p");
        assert!(state.refused("vue", root.clone(), true));
        assert!(state.waits("vue", &root));
        assert!(!state.waits("vue", Path::new("/q")));
        // Refused again (another component opened): not said again.
        assert!(!state.refused("vue", root.clone(), true));
        assert!(state.host_started());
        assert!(!state.waits("vue", &root));
        // A host starting with nothing waiting changes nothing.
        assert!(!state.host_started());
        // A refusal for another reason (no TypeScript beside the server)
        // does not wait here: it is `SmartMode::absent`'s.
        assert!(state.refused("astro", root.clone(), false));
        assert!(!state.waits("astro", &root));
        // Smart Mode turned on again forgets what waited.
        state.refused("vue", root.clone(), true);
        state.forget_waiting();
        assert!(!state.waits("vue", &root));
    }

    /// The plugins WEEP gave a TypeScript server go back into its settings
    /// after a change, beside the user's own; none given, none added.
    #[test]
    fn the_plugins_are_kept_beside_the_users_own_after_a_change() {
        let at = "/tsserver/globalPlugins";
        let given = (
            at,
            json!([{"name": "@vue/typescript-plugin", "location": "/own/vue"}]),
        );
        let mut config =
            json!({"tsserver": {"globalPlugins": [{"name": "mine", "location": "/home/me"}]}});
        plugins_kept(Some(&given), &mut config);
        assert_eq!(
            config.pointer(at),
            Some(&json!([
                {"name": "mine", "location": "/home/me"},
                {"name": "@vue/typescript-plugin", "location": "/own/vue"}
            ]))
        );
        let mut config = json!({"experimental": {}});
        plugins_kept(Some(&(at, json!([]))), &mut config);
        plugins_kept(None, &mut config);
        assert_eq!(config, json!({"experimental": {}}));
    }
}
