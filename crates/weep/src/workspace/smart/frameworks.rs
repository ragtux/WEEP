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

#[cfg(test)]
mod tests {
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
