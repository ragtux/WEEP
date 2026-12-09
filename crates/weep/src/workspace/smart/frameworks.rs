//! The web pack's step 7 in the workspace (`docs/web/frameworks.md`): what
//! the frameworks' servers need of Smart Mode beside what every server
//! has. Nothing here names a framework: each thing is a field of a row of
//! the language table.
//!
//! - **Markers against the index** (`weep_lang::Marker`): a server that
//!   runs only where the project uses its tool (Tailwind's: a dependency, a
//!   configuration file, a style sheet's text) is asked about with the
//!   workspace's file index; the answer is kept until the index changes.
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
//!   (`Server::watched_files`): a save, and the files the index gained or
//!   lost, sent to the servers that want them.

use super::*;
use std::collections::HashSet;
use weep_lsp::relay;

/// What the workspace keeps for the frameworks' servers.
#[derive(Default)]
pub(in crate::workspace) struct FrameworkState {
    /// A marker's answer per row and file folder, until the index changes.
    markers: HashMap<(&'static str, PathBuf), bool>,
    /// Rows whose server could not start beside the TypeScript server
    /// running, said once a session.
    said: HashSet<&'static str>,
    /// The files whose unsaved text the servers told of their language
    /// were sent (Svelte's: `$/onDidChangeTsOrJsFile` with the text), by
    /// the buffer's version sent; a save or a close sends them back to the
    /// disk.
    told: HashMap<PathBuf, u64>,
    /// The servers' messages said in WEEP's words (`Server::messages`),
    /// each once a session: by row and the message's start.
    reworded: HashSet<(&'static str, &'static str)>,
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

    fn files(&self) -> Vec<String> {
        self.files.to_vec()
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

/// The `workspace/didChangeWatchedFiles` kinds.
const CREATED: u32 = 1;
const CHANGED: u32 = 2;
const DELETED: u32 = 3;

/// How long after a watched file's change a server's colours are asked
/// again (an estimate, `docs/fleet-probe.md`: Tailwind's server rebuilt a
/// version 4 project in about 0.5 s on a usual machine).
const REBUILT_AFTER: Duration = Duration::from_millis(1500);

impl Workspace {
    /// Whether `row`'s server is wanted for `path` (its marker), kept per
    /// folder until the index changes.
    pub(super) fn marker_holds(&mut self, row: &'static weep_lang::Server, path: &Path) -> bool {
        if !row.marker.reads_index() {
            return row.wanted(&self.root, path, &weep_lang::Disk);
        }
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        if let Some(known) = self.smart.frameworks.markers.get(&(row.id, folder.clone())) {
            return *known;
        }
        let files = self.file_index.entries();
        let project = Indexed {
            root: &self.root,
            files,
        };
        let holds = row.wanted(&self.root, path, &project);
        // Before the index is built its answer would be kept wrong.
        if !files.is_empty() {
            self.smart
                .frameworks
                .markers
                .insert((row.id, folder), holds);
        }
        holds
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
        // The index, and the open documents: before the index is built the
        // file being opened is what says a framework is here.
        let open: Vec<String> = self
            .documents
            .iter()
            .filter_map(|d| d.read(cx).path.as_ref().map(|p| p.display().to_string()))
            .collect();
        let entries = self.file_index.entries().iter().chain(&open);
        let present = weep_lang::present(entries.map(String::as_str));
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
    /// once a session, not tried again until Smart Mode is toggled.
    pub(super) fn start_refused(
        &mut self,
        row: &'static weep_lang::Server,
        root: PathBuf,
        why: String,
        cx: &mut Context<Self>,
    ) {
        self.smart.absent.insert((row.id, root));
        if self.smart.frameworks.said.insert(row.id) {
            self.notify(Level::Info, "Smart Mode", Some(why), cx);
        }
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
    /// `null` at once.
    fn relay(&mut self, from: usize, params: &Value) {
        let host = self.plugin_host();
        for request in relay::requests(params) {
            let Some(host) = host else {
                let back = relay::response_params(&request.id, Err(()));
                self.smart.servers[from]
                    .client
                    .notify_raw(relay::RESPONSE, back);
                continue;
            };
            let asked = relay::execute_params(&request);
            let id = request.id.clone();
            let reply: Reply = Box::new(move |this, result, _cx| {
                let back = relay::response_params(&id, result.as_ref().map_err(|_| ()));
                if let Some(server) = this.smart.servers.get_mut(from).filter(|s| !s.exited) {
                    server.client.notify_raw(relay::RESPONSE, back);
                }
            });
            let server = &mut self.smart.servers[host];
            let pending = Pending::new("workspace/executeCommand", &asked, reply);
            let id = server.client.request_raw("workspace/executeCommand", asked);
            server.pending.insert(id, pending);
        }
    }

    /// The plugins again in a TypeScript server's settings after a change
    /// (they are no user's key): `config` as `trusted` made it.
    pub(super) fn keep_plugins(server: &Server, config: &mut Value) {
        if let Some((at, plugins)) = &server.plugins {
            if plugins.as_array().is_some_and(|p| !p.is_empty()) {
                weep_lsp::servers::set_plugins(config, at, plugins.clone());
            }
        }
    }

    /// A file edited and not saved: the servers told of its language get
    /// its text (Svelte's server reads a script file a component imports
    /// from the disk otherwise: `docs/web/svelte.md`). Once a version.
    pub(super) fn frameworks_changed(&mut self, path: &Path, text: &str, version: u64) {
        let language = weep_lsp::language_id(path);
        let told: Vec<usize> = (0..self.smart.servers.len())
            .filter(|&ix| {
                let server = &self.smart.servers[ix];
                !server.exited && server.row.is_told_of(language)
            })
            .collect();
        if told.is_empty() || self.smart.frameworks.told.get(path) == Some(&version) {
            return;
        }
        let Some(uri) = weep_lsp::uri(path) else {
            return;
        };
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
        if self.smart.frameworks.told.remove(path).is_some() {
            self.tell_of(path);
        }
    }

    /// A file saved: the servers told of its language hear of it, and the
    /// servers that watch files.
    pub(super) fn frameworks_saved(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.smart.frameworks.told.remove(path);
        self.tell_of(path);
        self.files_watched(vec![(path.to_path_buf(), CHANGED)], cx);
    }

    /// The servers told of `path`'s language: read it from the disk.
    fn tell_of(&mut self, path: &Path) {
        let Some(uri) = weep_lsp::uri(path) else {
            return;
        };
        let language = weep_lsp::language_id(path);
        for server in self.smart.servers.iter_mut().filter(|s| !s.exited) {
            if let Some(told) = &server.row.told_of {
                if server.row.is_told_of(language) {
                    server
                        .client
                        .notify_raw(told.method, serde_json::json!({ "uri": uri }));
                }
            }
        }
    }

    /// The index was built again (`reindex`): what it gained and lost goes
    /// to the servers that watch files, the markers are asked again, and
    /// the open documents get the servers that are wanted now.
    pub(in crate::workspace) fn frameworks_indexed(
        &mut self,
        before: &[String],
        cx: &mut Context<Self>,
    ) {
        self.smart.frameworks.markers.clear();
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
        if self.smart.enabled {
            for doc in self.documents.clone() {
                self.smart_document_opened(&doc, cx);
            }
        }
    }

    /// `workspace/didChangeWatchedFiles` to the servers that watch files,
    /// each for the files under its root. A server whose colours follow
    /// its project (`Server::colours_again`) is asked for them again a
    /// while later: Tailwind's rebuilds its project on a style sheet's
    /// change and says nothing when done.
    fn files_watched(&mut self, changes: Vec<(PathBuf, u32)>, cx: &mut Context<Self>) {
        if changes.is_empty() {
            return;
        }
        let mut told = Vec::new();
        for (ix, server) in self.smart.servers.iter_mut().enumerate() {
            if server.exited || !server.row.watched_files {
                continue;
            }
            let events: Vec<Value> = changes
                .iter()
                .filter(|(p, _)| p.starts_with(&server.root))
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
