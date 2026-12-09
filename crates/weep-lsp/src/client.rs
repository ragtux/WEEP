//! One language server: spawned on its pipes, taken through `initialize`
//! and `initialized`, asked typed requests whose answers come back through
//! [`Client::poll`] with the id the request was given, and told the
//! documents' changes. The server's own requests are answered here when
//! the answer is WEEP's business (progress tokens, capability registration,
//! `workspace/configuration` from the settings) and handed up otherwise
//! (`workspace/applyEdit`). What the server answers is what its
//! capabilities advertise or it registered since ([`Client::provides`]).
//!
//! Nothing blocks: a request is written to the pipe by the writer thread
//! and its response arrives on the next poll after the reader thread saw
//! it; `wake` tells the owner to poll.

use crate::position::Encoding;
use crate::transport::{self, Incoming, Wake};
use lsp_types::notification::Notification;
use lsp_types::request::Request;
use lsp_types::{
    ApplyWorkspaceEditParams, ClientCapabilities, ClientInfo, CodeActionCapabilityResolveSupport,
    CodeActionClientCapabilities, CodeActionKindLiteralSupport, CodeActionLiteralSupport,
    CodeLensClientCapabilities, CodeLensWorkspaceClientCapabilities, CompletionClientCapabilities,
    CompletionItemCapability, CompletionItemCapabilityResolveSupport, ConfigurationParams,
    DocumentSymbolClientCapabilities, GeneralClientCapabilities, HoverClientCapabilities,
    InitializeParams, InitializeResult, InitializedParams, InlayHintClientCapabilities,
    InlayHintWorkspaceClientCapabilities, LogMessageParams, MarkupKind, MessageType,
    ParameterInformationSettings, ProgressParams, ProgressParamsValue,
    PublishDiagnosticsClientCapabilities, PublishDiagnosticsParams, RenameClientCapabilities,
    SemanticTokenModifier, SemanticTokenType, SemanticTokensClientCapabilities,
    SemanticTokensClientCapabilitiesRequests, SemanticTokensFullOptions, SemanticTokensLegend,
    SemanticTokensServerCapabilities, SemanticTokensWorkspaceClientCapabilities,
    ServerCapabilities, ShowMessageParams, SignatureHelpClientCapabilities,
    SignatureInformationSettings, TextDocumentClientCapabilities,
    TextDocumentSyncClientCapabilities, TokenFormat, Url, WindowClientCapabilities,
    WorkDoneProgress, WorkDoneProgressParams, WorkspaceClientCapabilities, WorkspaceEdit,
    WorkspaceEditClientCapabilities, WorkspaceFolder,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The id of a request WEEP sent; its response carries it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(pub i64);

/// A JSON-RPC error answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResponseError {
    pub code: i64,
    pub message: String,
}

impl ResponseError {
    pub fn new(code: i64, message: impl Into<String>) -> ResponseError {
        ResponseError {
            code,
            message: message.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageLevel {
    Error,
    Warning,
    Info,
    Log,
}

impl MessageLevel {
    fn from(typ: MessageType) -> MessageLevel {
        match typ {
            MessageType::ERROR => MessageLevel::Error,
            MessageType::WARNING => MessageLevel::Warning,
            MessageType::INFO => MessageLevel::Info,
            _ => MessageLevel::Log,
        }
    }
}

/// What the server sent, in order.
#[derive(Clone, Debug)]
pub enum Event {
    /// `initialize` answered and `initialized` sent: requests go through.
    Ready,
    /// `initialize` failed; the server is of no use.
    Failed(String),
    Response {
        id: RequestId,
        result: Result<Value, ResponseError>,
    },
    Diagnostics(PublishDiagnosticsParams),
    /// `$/progress`: the title arrives with the first report of a token,
    /// `done` with the last.
    Progress {
        token: String,
        title: String,
        message: Option<String>,
        percentage: Option<u32>,
        done: bool,
    },
    /// `window/showMessage`.
    Message {
        level: MessageLevel,
        text: String,
    },
    /// `window/logMessage` and the server's stderr.
    Log(String),
    /// `workspace/applyEdit`: the owner applies it and answers with
    /// [`Client::respond_applied`].
    ApplyEdit {
        id: Value,
        label: Option<String>,
        edit: WorkspaceEdit,
    },
    /// `workspace/semanticTokens/refresh`: every open document asks again.
    RefreshSemanticTokens,
    /// `workspace/codeLens/refresh`.
    RefreshCodeLens,
    /// `workspace/inlayHint/refresh`.
    RefreshInlayHints,
    /// `vscode/content` (the web pack): the JSON server asks for the text
    /// at an address it does not read itself, a schema's `https:` one. The
    /// owner answers with [`Client::respond`]: the text as a string, or an
    /// error whose message the server shows (`crate::schemas` decides).
    Content {
        id: Value,
        uri: String,
    },
    /// The web pack's step 7: a notification of the server's own that
    /// the client does not read itself (Vue's `tsserver/request`,
    /// Tailwind's `@/tailwindCSS/*`), for the owner to act on.
    Notification {
        method: String,
        params: Value,
    },
    /// The server's stdout closed; its exit code when it had exited.
    Exited(Option<i32>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Starting,
    Ready,
    Failed,
    Exited,
}

/// How long a server whose output ended may take to exit by itself.
const EXIT_GRACE: Duration = Duration::from_millis(100);

pub struct Client {
    name: String,
    /// The section of `workspace/configuration` that is the server's own.
    section: String,
    child: Child,
    out: Sender<Vec<u8>>,
    incoming: Receiver<Incoming>,
    stderr: Receiver<String>,
    next_id: i64,
    init_id: RequestId,
    shutdown_id: Option<RequestId>,
    state: State,
    /// Frames to send once `initialized` went out.
    queued: Vec<Vec<u8>>,
    capabilities: Option<ServerCapabilities>,
    /// M12: `typeHierarchyProvider` of the capabilities, which
    /// `lsp_types`' struct has no field for.
    type_hierarchy: bool,
    encoding: Encoding,
    /// The settings subtree the server's `workspace/configuration` reads
    /// (Fleet's `rust-analyzer.*` keys, nested).
    config: Value,
    /// M11: the further sections the server asks for, by name (the
    /// language table's `Server::more_sections`).
    sections: Vec<(String, Value)>,
    /// The web pack: the settings are pushed, after the handshake and at
    /// every change (the language table's `Server::push_settings`).
    push_settings: bool,
    /// The web pack's step 7: a change of settings is sent whole, never
    /// `null` (the language table's `Server::settings_in_change`).
    settings_in_change: bool,
    /// Methods the server registered through `client/registerCapability`,
    /// by registration id.
    registered: HashMap<String, String>,
    /// The web pack's step 7: the files the server asked to hear of through
    /// a registration of `workspace/didChangeWatchedFiles`, by registration
    /// id ([`Client::file_watchers`]).
    watchers: HashMap<String, Vec<lsp_types::FileSystemWatcher>>,
    /// The workspace folders sent with `initialize`, the answer to
    /// `workspace/workspaceFolders`.
    folders: Value,
    /// Progress titles by token, for the reports that carry none.
    progress: HashMap<String, String>,
    /// The checks rust-analyzer runs, from their progress.
    flycheck: crate::flycheck::Status,
    exit_reported: bool,
}

impl Client {
    /// Starts `command` for the workspace at `root` and sends `initialize`;
    /// `config` is the server's settings subtree (also its
    /// `initializationOptions`). `wake` runs on a worker thread whenever
    /// something arrived, so the owner knows to [`Client::poll`].
    pub fn spawn(
        command: &crate::ServerCommand,
        root: &Path,
        config: Value,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Client, String> {
        let wake: Wake = Arc::new(wake);
        // M10: under the toolchain chosen for the workspace (rust-analyzer
        // takes cargo and rustc from `CARGO` and `RUSTC`).
        let mut cmd = weep_toolchain::command(&command.program, &command.args, root);
        cmd.current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Step 7: the proxy Volar's servers read before their settings.
        for (name, value) in &command.env {
            match value {
                Some(value) => cmd.env(name, value),
                None => cmd.env_remove(name),
            };
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(crate::servers::CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", command.program.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let (out_tx, out_rx) = channel::<Vec<u8>>();
        let (in_tx, in_rx) = channel::<Incoming>();
        let (err_tx, err_rx) = channel::<String>();
        transport::spawn_writer(Box::new(stdin), out_rx);
        transport::spawn_reader(Box::new(stdout), in_tx, wake.clone());
        transport::spawn_stderr(Box::new(stderr), err_tx, wake);
        let mut client = Client {
            name: command.name.clone(),
            section: command.section().to_string(),
            child,
            out: out_tx,
            incoming: in_rx,
            stderr: err_rx,
            next_id: 1,
            init_id: RequestId(0),
            shutdown_id: None,
            state: State::Starting,
            queued: Vec::new(),
            capabilities: None,
            type_hierarchy: false,
            encoding: Encoding::Utf16,
            config,
            sections: Vec::new(),
            push_settings: command.push_settings(),
            settings_in_change: command.settings_in_change(),
            registered: HashMap::new(),
            watchers: HashMap::new(),
            folders: Value::Null,
            progress: HashMap::new(),
            flycheck: Default::default(),
            exit_reported: false,
        };
        let root_uri = crate::uri(root);
        // `rootUri` is deprecated in favour of the folders, but rust-analyzer
        // still reads it when the folders are absent elsewhere; both are sent.
        #[allow(deprecated)]
        let params = InitializeParams {
            process_id: Some(std::process::id()),
            root_uri: root_uri.clone(),
            initialization_options: if command.init_from_settings() {
                Some(client.config.clone())
            } else {
                command.init_options()
            },
            capabilities: {
                let mut capabilities = client_capabilities(command.rust_analyzer());
                if command.watched_files() {
                    watches_files(&mut capabilities);
                }
                capabilities
            },
            workspace_folders: root_uri.map(|uri| {
                vec![WorkspaceFolder {
                    name: root
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    uri,
                }]
            }),
            client_info: Some(ClientInfo {
                name: "WEEP".into(),
                version: Some(env!("CARGO_PKG_VERSION").into()),
            }),
            ..Default::default()
        };
        client.folders = serde_json::to_value(&params.workspace_folders).unwrap_or_default();
        let id = client.allocate();
        client.init_id = id;
        client.send_now(&request_body(
            id,
            lsp_types::request::Initialize::METHOD,
            &params,
        ));
        Ok(client)
    }

    /// The server's process id.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_ready(&self) -> bool {
        self.state == State::Ready
    }

    pub fn has_exited(&self) -> bool {
        self.state == State::Exited
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn capabilities(&self) -> Option<&ServerCapabilities> {
        self.capabilities.as_ref()
    }

    /// The web pack's step 7: every watcher the server registered for
    /// `workspace/didChangeWatchedFiles` (Tailwind's: its configuration
    /// files, lock files, style sheets, then each project's own files).
    /// None before it registers any: it wants to hear of nothing yet.
    pub fn file_watchers(&self) -> impl Iterator<Item = &lsp_types::FileSystemWatcher> {
        self.watchers.values().flatten()
    }

    /// Whether the server answers `method`: advertised in its capabilities
    /// ([`advertises`]) or registered since through
    /// `client/registerCapability`. A server that did not say it answers
    /// is not asked (M11: several servers on a file, each asked for what it
    /// does).
    pub fn provides(&self, method: &str) -> bool {
        self.registered.values().any(|m| m == method)
            || (self.type_hierarchy
                && method == <crate::hierarchy::TypeHierarchyPrepare as Request>::METHOD)
            || self
                .capabilities
                .as_ref()
                .is_some_and(|c| advertises(c, method))
    }

    /// M11: the further sections `workspace/configuration` answers beside
    /// the server's own, each a settings subtree under its name.
    pub fn set_sections(&mut self, sections: Vec<(String, Value)>) {
        self.sections = sections;
    }

    /// The further sections, as they were set.
    pub fn sections(&self) -> &[(String, Value)] {
        &self.sections
    }

    /// The semantic tokens legend, when the server provides tokens.
    pub fn semantic_tokens_legend(&self) -> Option<&SemanticTokensLegend> {
        match self
            .capabilities
            .as_ref()?
            .semantic_tokens_provider
            .as_ref()?
        {
            SemanticTokensServerCapabilities::SemanticTokensOptions(o) => Some(&o.legend),
            SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(o) => {
                Some(&o.semantic_tokens_options.legend)
            }
        }
    }

    /// The characters after which the server wants a completion request
    /// without a prefix (`.` and `:` for rust-analyzer).
    pub fn completion_triggers(&self) -> Vec<String> {
        self.capabilities
            .as_ref()
            .and_then(|c| c.completion_provider.as_ref())
            .and_then(|c| c.trigger_characters.clone())
            .unwrap_or_default()
    }

    /// The characters after which the server wants a signature help request.
    pub fn signature_triggers(&self) -> Vec<String> {
        self.capabilities
            .as_ref()
            .and_then(|c| c.signature_help_provider.as_ref())
            .and_then(|c| c.trigger_characters.clone())
            .unwrap_or_default()
    }

    /// The settings subtree the server reads.
    pub fn config(&self) -> &Value {
        &self.config
    }

    /// Replaces the settings subtree and tells the server
    /// (`workspace/didChangeConfiguration` with no settings): rust-analyzer
    /// asks `workspace/configuration` again and takes the new values
    /// without a restart (`check.command`, `checkOnSave` included). A
    /// server whose settings are pushed is sent them whole.
    pub fn set_config(&mut self, config: Value) {
        self.config = config;
        // vtsls takes the notification's settings as all of its own: a
        // `null` would drop the frameworks' plugins (step 7).
        let whole = self
            .settings_in_change
            .then(|| configuration(&self.config, &self.section, &self.sections, None));
        let settings = self.pushed_settings().or(whole).unwrap_or(Value::Null);
        self.notify::<lsp_types::notification::DidChangeConfiguration>(
            lsp_types::DidChangeConfigurationParams { settings },
        );
    }

    /// What a server that takes its settings pushed is sent: its own
    /// section and the further ones, each under its name. `None` for a
    /// server that asks.
    fn pushed_settings(&self) -> Option<Value> {
        self.push_settings
            .then(|| pushed(&self.config, &self.section, &self.sections))
    }

    /// What the server's checks (`cargo check`, `cargo clippy`) are doing,
    /// kept from their progress; read it when an [`Event::Progress`]
    /// arrives.
    pub fn flycheck(&self) -> &crate::flycheck::Status {
        &self.flycheck
    }

    fn allocate(&mut self) -> RequestId {
        let id = RequestId(self.next_id);
        self.next_id += 1;
        id
    }

    fn send_now(&self, body: &str) {
        let _ = self.out.send(transport::frame(body));
    }

    fn send(&mut self, body: String) {
        match self.state {
            State::Ready => self.send_now(&body),
            State::Starting => self.queued.push(transport::frame(&body)),
            State::Failed | State::Exited => {}
        }
    }

    /// Sends a request; its answer comes back as [`Event::Response`] with
    /// the id. Before the server is ready the request waits in a queue.
    pub fn request<R: Request>(&mut self, params: R::Params) -> RequestId
    where
        R::Params: Serialize,
    {
        let id = self.allocate();
        self.send(request_body(id, R::METHOD, &params));
        id
    }

    pub fn notify<N: Notification>(&mut self, params: N::Params)
    where
        N::Params: Serialize,
    {
        self.send(notification_body(N::METHOD, &params));
    }

    /// The web pack's step 7: a notification of a method no type names
    /// (Vue's `tsserver/response`, Svelte's `$/onDidChangeTsOrJsFile`).
    pub fn notify_raw(&mut self, method: &str, params: Value) {
        self.send(notification_body(method, &params));
    }

    /// The web pack's step 7: a request of a method no type names; its
    /// answer comes back as [`Event::Response`].
    pub fn request_raw(&mut self, method: &str, params: Value) -> RequestId {
        let id = self.allocate();
        self.send(request_body(id, method, &params));
        id
    }

    /// Answers one of the server's requests ([`Event::ApplyEdit`]).
    pub fn respond(&mut self, id: Value, result: Result<Value, ResponseError>) {
        let body = match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(e) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": e.code, "message": e.message}})
            }
        };
        self.send_now(&body.to_string());
    }

    /// Answers `workspace/applyEdit`.
    pub fn respond_applied(&mut self, id: Value, applied: bool, reason: Option<String>) {
        self.respond(id, Ok(json!({"applied": applied, "failureReason": reason})));
    }

    /// Asks the server to shut down; `exit` follows its answer (or a kill
    /// when it never answers: the owner keeps polling and may [`Client::kill`]).
    pub fn shutdown(&mut self) {
        if self.state != State::Ready {
            self.kill();
            return;
        }
        let id = self.allocate();
        self.shutdown_id = Some(id);
        self.send_now(&request_body(id, lsp_types::request::Shutdown::METHOD, &()));
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.state = State::Exited;
    }

    /// The exit code of a server whose output ended. One that is exiting
    /// gets [`EXIT_GRACE`] to finish; one still running then (its output
    /// was not the protocol, say, and it waits for input) is of no more
    /// use and is killed: the owner polls on its UI thread, so this must
    /// not wait for a server that may never exit.
    fn end_child(&mut self) -> Option<i32> {
        let deadline = Instant::now() + EXIT_GRACE;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return status.code(),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => break,
            }
        }
        self.child.kill().ok()?;
        self.child.wait().ok()?.code()
    }

    /// Everything that arrived since the last poll.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(line) = self.stderr.try_recv() {
            events.push(Event::Log(line));
        }
        let mut closed = false;
        loop {
            match self.incoming.try_recv() {
                Ok(message) => self.handle(message, &mut events),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        if closed && !self.exit_reported {
            self.exit_reported = true;
            let code = self.end_child();
            if self.state == State::Starting {
                events.push(Event::Failed(format!(
                    "{} exited before it was initialized",
                    self.name
                )));
            }
            self.state = State::Exited;
            self.flycheck.reset();
            events.push(Event::Exited(code));
        }
        events
    }

    fn handle(&mut self, message: Incoming, events: &mut Vec<Event>) {
        match message {
            Incoming::Response { id, result, error } => {
                let Some(id) = id.as_i64().map(RequestId) else {
                    return;
                };
                if id == self.init_id {
                    self.finish_initialize(result, error, events);
                } else if Some(id) == self.shutdown_id {
                    self.send_now(&notification_body(
                        lsp_types::notification::Exit::METHOD,
                        &(),
                    ));
                    self.shutdown_id = None;
                } else {
                    let result = match error {
                        Some(e) => Err(ResponseError {
                            code: e.get("code").and_then(Value::as_i64).unwrap_or(0),
                            message: e
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        }),
                        None => Ok(result.unwrap_or(Value::Null)),
                    };
                    events.push(Event::Response { id, result });
                }
            }
            Incoming::Notification { method, params } => self.notification(&method, params, events),
            Incoming::Request { id, method, params } => {
                self.server_request(id, &method, params, events)
            }
        }
    }

    fn finish_initialize(
        &mut self,
        result: Option<Value>,
        error: Option<Value>,
        events: &mut Vec<Event>,
    ) {
        if let Some(e) = error {
            self.state = State::Failed;
            let message = e
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("initialize failed")
                .to_string();
            events.push(Event::Failed(message));
            return;
        }
        let result = result.unwrap_or(Value::Null);
        self.type_hierarchy = result
            .get("capabilities")
            .is_some_and(crate::hierarchy::types_provided);
        let parsed: Result<InitializeResult, _> = serde_json::from_value(result);
        match parsed {
            Ok(init) => {
                self.encoding = Encoding::from_kind(init.capabilities.position_encoding.as_ref());
                self.capabilities = Some(init.capabilities);
                self.state = State::Ready;
                self.send_now(&notification_body(
                    lsp_types::notification::Initialized::METHOD,
                    &InitializedParams {},
                ));
                // Before anything queued: the server reads its files by
                // the settings.
                if let Some(settings) = self.pushed_settings() {
                    self.send_now(&notification_body(
                        lsp_types::notification::DidChangeConfiguration::METHOD,
                        &lsp_types::DidChangeConfigurationParams { settings },
                    ));
                }
                for frame in std::mem::take(&mut self.queued) {
                    let _ = self.out.send(frame);
                }
                events.push(Event::Ready);
            }
            Err(e) => {
                self.state = State::Failed;
                events.push(Event::Failed(format!("initialize result: {e}")));
            }
        }
    }

    fn notification(&mut self, method: &str, params: Value, events: &mut Vec<Event>) {
        match method {
            "textDocument/publishDiagnostics" => {
                if let Ok(p) = serde_json::from_value::<PublishDiagnosticsParams>(params) {
                    events.push(Event::Diagnostics(p));
                }
            }
            "$/progress" => {
                let Ok(p) = serde_json::from_value::<ProgressParams>(params) else {
                    return;
                };
                let token = match p.token {
                    lsp_types::NumberOrString::Number(n) => n.to_string(),
                    lsp_types::NumberOrString::String(s) => s,
                };
                let ProgressParamsValue::WorkDone(progress) = p.value;
                let (title, message, percentage, done) = match progress {
                    WorkDoneProgress::Begin(b) => {
                        self.progress.insert(token.clone(), b.title.clone());
                        (b.title, b.message, b.percentage, false)
                    }
                    WorkDoneProgress::Report(r) => (
                        self.progress.get(&token).cloned().unwrap_or_default(),
                        r.message,
                        r.percentage,
                        false,
                    ),
                    WorkDoneProgress::End(e) => (
                        self.progress.remove(&token).unwrap_or_default(),
                        e.message,
                        None,
                        true,
                    ),
                };
                self.flycheck
                    .progress(&token, &title, message.as_deref(), done);
                events.push(Event::Progress {
                    token,
                    title,
                    message,
                    percentage,
                    done,
                });
            }
            "window/showMessage" => {
                if let Ok(p) = serde_json::from_value::<ShowMessageParams>(params) {
                    events.push(Event::Message {
                        level: MessageLevel::from(p.typ),
                        text: p.message,
                    });
                }
            }
            "window/logMessage" => {
                if let Ok(p) = serde_json::from_value::<LogMessageParams>(params) {
                    events.push(Event::Log(p.message));
                }
            }
            // LSP's own that nothing reads ($/logTrace, telemetry) stay
            // here; a server's own go to the owner.
            method if method.starts_with("$/") || method.starts_with("telemetry/") => {}
            method => events.push(Event::Notification {
                method: method.to_string(),
                params,
            }),
        }
    }

    fn server_request(&mut self, id: Value, method: &str, params: Value, events: &mut Vec<Event>) {
        match method {
            "client/registerCapability" => {
                if let Ok(p) = serde_json::from_value::<lsp_types::RegistrationParams>(params) {
                    for r in p.registrations {
                        if r.method == lsp_types::notification::DidChangeWatchedFiles::METHOD {
                            let options = r.register_options.clone().and_then(|o| {
                                serde_json::from_value::<
                                    lsp_types::DidChangeWatchedFilesRegistrationOptions,
                                >(o)
                                .ok()
                            });
                            let watchers = options.map(|o| o.watchers).unwrap_or_default();
                            self.watchers.insert(r.id.clone(), watchers);
                        }
                        self.registered.insert(r.id, r.method);
                    }
                }
                self.respond(id, Ok(Value::Null));
            }
            "client/unregisterCapability" => {
                if let Ok(p) = serde_json::from_value::<lsp_types::UnregistrationParams>(params) {
                    for r in p.unregisterations {
                        self.watchers.remove(&r.id);
                        self.registered.remove(&r.id);
                    }
                }
                self.respond(id, Ok(Value::Null));
            }
            "window/workDoneProgress/create"
            | "window/showMessageRequest"
            | "workspace/diagnostic/refresh" => self.respond(id, Ok(Value::Null)),
            "workspace/semanticTokens/refresh" => {
                self.respond(id, Ok(Value::Null));
                events.push(Event::RefreshSemanticTokens);
            }
            "workspace/codeLens/refresh" => {
                self.respond(id, Ok(Value::Null));
                events.push(Event::RefreshCodeLens);
            }
            "workspace/inlayHint/refresh" => {
                self.respond(id, Ok(Value::Null));
                events.push(Event::RefreshInlayHints);
            }
            "workspace/configuration" => {
                let items = serde_json::from_value::<ConfigurationParams>(params)
                    .map(|p| p.items)
                    .unwrap_or_default();
                let answer: Vec<Value> = items
                    .iter()
                    .map(|item| self.configuration(item.section.as_deref()))
                    .collect();
                self.respond(id, Ok(Value::Array(answer)));
            }
            "workspace/applyEdit" => {
                match serde_json::from_value::<ApplyWorkspaceEditParams>(params) {
                    Ok(p) => events.push(Event::ApplyEdit {
                        id,
                        label: p.label,
                        edit: p.edit,
                    }),
                    Err(e) => self.respond(id, Err(ResponseError::new(-32602, e.to_string()))),
                }
            }
            "workspace/workspaceFolders" => {
                let folders = self.folders.clone();
                self.respond(id, Ok(folders));
            }
            // The JSON server sends the address alone, in a list.
            "vscode/content" => {
                let uri = match &params {
                    Value::Array(items) => items.first().and_then(Value::as_str),
                    other => other.as_str().or(other.get("uri").and_then(Value::as_str)),
                };
                match uri {
                    Some(uri) => events.push(Event::Content {
                        id,
                        uri: uri.to_string(),
                    }),
                    None => self.respond(id, Err(ResponseError::new(-32602, "no address"))),
                }
            }
            _ => self.respond(
                id,
                Err(ResponseError::new(
                    -32601,
                    format!("{method} is not handled"),
                )),
            ),
        }
    }

    fn configuration(&self, section: Option<&str>) -> Value {
        configuration(&self.config, &self.section, &self.sections, section)
    }
}

/// The settings subtree a `workspace/configuration` item asks for, of a
/// server whose own section `own` holds `config` and which has the further
/// `sections`: the whole config for its own section; for none or an empty
/// one the same, or every section by its name where there are further
/// ones (vtsls asks for all of them at once); a further section's tree or
/// the dotted path into it; else the dotted path into the server's own.
/// The settings a server that takes them pushed is sent: its own section
/// (`config`, named `own`) and the further ones, each under its name.
pub(crate) fn pushed(config: &Value, own: &str, sections: &[(String, Value)]) -> Value {
    let all = configuration(config, own, sections, None);
    if sections.is_empty() && !own.is_empty() {
        json!({ own: all })
    } else {
        all
    }
}

fn configuration(
    config: &Value,
    own: &str,
    sections: &[(String, Value)],
    section: Option<&str>,
) -> Value {
    let Some(section) = section.filter(|s| !s.is_empty()) else {
        if sections.is_empty() {
            return config.clone();
        }
        let mut all = serde_json::Map::new();
        if !own.is_empty() {
            all.insert(own.to_string(), config.clone());
        }
        for (name, tree) in sections {
            all.insert(name.clone(), tree.clone());
        }
        return Value::Object(all);
    };
    if section == own {
        return config.clone();
    }
    let further = sections.iter().find_map(|(name, tree)| {
        let rest = section.strip_prefix(name.as_str())?;
        match rest.strip_prefix('.') {
            Some(path) => Some((tree, path)),
            None => rest.is_empty().then_some((tree, "")),
        }
    });
    let (mut at, path) = further.unwrap_or((config, section));
    for part in path.split('.').filter(|p| !p.is_empty()) {
        match at.get(part) {
            Some(v) => at = v,
            None => return Value::Null,
        }
    }
    at.clone()
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.state != State::Exited {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Whether a server's capabilities say it answers `method`. Methods this
/// does not know (rust-analyzer's `experimental/*`, checked by their own
/// callers) count as answered.
pub fn advertises(c: &ServerCapabilities, method: &str) -> bool {
    use lsp_types::{
        CodeActionProviderCapability as CodeAction, HoverProviderCapability as Hover, OneOf,
        TypeDefinitionProviderCapability as TypeDefinition,
    };
    fn one_of<T>(p: &Option<OneOf<bool, T>>) -> bool {
        !matches!(p, None | Some(OneOf::Left(false)))
    }
    match method {
        "textDocument/completion" => c.completion_provider.is_some(),
        "completionItem/resolve" => c
            .completion_provider
            .as_ref()
            .is_some_and(|p| p.resolve_provider == Some(true)),
        "textDocument/signatureHelp" => c.signature_help_provider.is_some(),
        "textDocument/hover" => !matches!(c.hover_provider, None | Some(Hover::Simple(false))),
        "textDocument/definition" => one_of(&c.definition_provider),
        "textDocument/typeDefinition" => !matches!(
            c.type_definition_provider,
            None | Some(TypeDefinition::Simple(false))
        ),
        "textDocument/references" => one_of(&c.references_provider),
        "textDocument/documentHighlight" => one_of(&c.document_highlight_provider),
        "textDocument/documentSymbol" => one_of(&c.document_symbol_provider),
        "textDocument/rename" => one_of(&c.rename_provider),
        "textDocument/prepareRename" => matches!(
            &c.rename_provider,
            Some(OneOf::Right(o)) if o.prepare_provider == Some(true)
        ),
        "textDocument/codeAction" => !matches!(
            c.code_action_provider,
            None | Some(CodeAction::Simple(false))
        ),
        "codeAction/resolve" => matches!(
            &c.code_action_provider,
            Some(CodeAction::Options(o)) if o.resolve_provider == Some(true)
        ),
        "textDocument/formatting" => one_of(&c.document_formatting_provider),
        // The web pack: asked of the first server on a file that answers.
        "textDocument/documentColor" => crate::color::provided(c),
        "textDocument/documentLink" => crate::links::provided(c),
        "textDocument/semanticTokens/full" => match &c.semantic_tokens_provider {
            None => false,
            Some(SemanticTokensServerCapabilities::SemanticTokensOptions(o)) => {
                !matches!(o.full, None | Some(SemanticTokensFullOptions::Bool(false)))
            }
            Some(SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(o)) => {
                !matches!(
                    o.semantic_tokens_options.full,
                    None | Some(SemanticTokensFullOptions::Bool(false))
                )
            }
        },
        "textDocument/codeLens" => c.code_lens_provider.is_some(),
        "codeLens/resolve" => c
            .code_lens_provider
            .as_ref()
            .is_some_and(|p| p.resolve_provider == Some(true)),
        "textDocument/inlayHint" => crate::inlay::provided(c),
        "textDocument/prepareCallHierarchy" => crate::hierarchy::provided(c),
        // M12: the gutter marks' requests, asked of any server.
        "textDocument/implementation" => !matches!(
            c.implementation_provider,
            None | Some(lsp_types::ImplementationProviderCapability::Simple(false))
        ),
        "textDocument/declaration" => !matches!(
            c.declaration_provider,
            None | Some(lsp_types::DeclarationCapability::Simple(false))
        ),
        // `lsp_types` has no field for `typeHierarchyProvider`:
        // `Client::provides` reads it from the answer itself.
        "textDocument/prepareTypeHierarchy" => false,
        "workspace/executeCommand" => c.execute_command_provider.is_some(),
        _ => true,
    }
}

fn request_body(id: RequestId, method: &str, params: &impl Serialize) -> String {
    json!({"jsonrpc": "2.0", "id": id.0, "method": method, "params": params}).to_string()
}

fn notification_body(method: &str, params: &impl Serialize) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

/// The settings for one server out of Fleet's flat keys: every
/// `<prefix>.a.b` becomes `{"a": {"b": value}}` (what rust-analyzer reads
/// as its `initializationOptions` and `workspace/configuration`).
pub fn config_from_settings(prefix: &str, settings: &serde_json::Map<String, Value>) -> Value {
    let mut root = serde_json::Map::new();
    let dotted = format!("{prefix}.");
    for (key, value) in settings {
        let Some(rest) = key.strip_prefix(&dotted) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('.').collect();
        let mut node = &mut root;
        for (i, part) in parts.iter().enumerate() {
            if i + 1 == parts.len() {
                node.insert(part.to_string(), value.clone());
            } else {
                let entry = node
                    .entry(part.to_string())
                    .or_insert_with(|| Value::Object(serde_json::Map::new()));
                if !entry.is_object() {
                    *entry = Value::Object(serde_json::Map::new());
                }
                node = entry.as_object_mut().expect("an object");
            }
        }
    }
    Value::Object(root)
}

/// The web pack's step 7: `capabilities` say WEEP reports the files a
/// server registers watchers for (`workspace/didChangeWatchedFiles` with
/// dynamic registration), for a row with `watched_files` only: Tailwind's
/// server then registers its watchers and reads WEEP's notifications
/// instead of watching the workspace itself (`@parcel/watcher`, which
/// first runs `sh -c "watchman … get-sockname"`). rust-analyzer and the
/// others keep their own watching.
pub fn watches_files(capabilities: &mut ClientCapabilities) {
    let workspace = capabilities.workspace.get_or_insert_with(Default::default);
    workspace.did_change_watched_files = Some(lsp_types::DidChangeWatchedFilesClientCapabilities {
        dynamic_registration: Some(true),
        relative_pattern_support: Some(false),
    });
}

/// What WEEP can do with a server's answers, as the handshake declares it;
/// `rust_analyzer` adds the experimental capabilities only that server
/// reads (the language table's `Server::rust_analyzer`).
pub fn client_capabilities(rust_analyzer: bool) -> ClientCapabilities {
    let formats = vec![MarkupKind::Markdown, MarkupKind::PlainText];
    ClientCapabilities {
        workspace: Some(WorkspaceClientCapabilities {
            apply_edit: Some(true),
            workspace_edit: Some(WorkspaceEditClientCapabilities {
                document_changes: Some(true),
                ..Default::default()
            }),
            configuration: Some(true),
            workspace_folders: Some(true),
            semantic_tokens: Some(SemanticTokensWorkspaceClientCapabilities {
                refresh_support: Some(true),
            }),
            code_lens: Some(CodeLensWorkspaceClientCapabilities {
                refresh_support: Some(true),
            }),
            inlay_hint: Some(InlayHintWorkspaceClientCapabilities {
                refresh_support: Some(true),
            }),
            ..Default::default()
        }),
        text_document: Some(TextDocumentClientCapabilities {
            synchronization: Some(TextDocumentSyncClientCapabilities {
                did_save: Some(true),
                ..Default::default()
            }),
            completion: Some(CompletionClientCapabilities {
                completion_item: Some(CompletionItemCapability {
                    snippet_support: Some(true),
                    documentation_format: Some(formats.clone()),
                    deprecated_support: Some(true),
                    preselect_support: Some(true),
                    insert_replace_support: Some(true),
                    resolve_support: Some(CompletionItemCapabilityResolveSupport {
                        properties: vec![
                            "documentation".into(),
                            "detail".into(),
                            "additionalTextEdits".into(),
                        ],
                    }),
                    label_details_support: Some(true),
                    ..Default::default()
                }),
                context_support: Some(true),
                ..Default::default()
            }),
            hover: Some(HoverClientCapabilities {
                content_format: Some(formats.clone()),
                ..Default::default()
            }),
            signature_help: Some(SignatureHelpClientCapabilities {
                signature_information: Some(SignatureInformationSettings {
                    documentation_format: Some(formats),
                    parameter_information: Some(ParameterInformationSettings {
                        label_offset_support: Some(true),
                    }),
                    active_parameter_support: Some(true),
                }),
                context_support: Some(true),
                ..Default::default()
            }),
            publish_diagnostics: Some(PublishDiagnosticsClientCapabilities {
                related_information: Some(true),
                version_support: Some(true),
                code_description_support: Some(true),
                data_support: Some(true),
                ..Default::default()
            }),
            // The nested outline: names' ranges and parents, for the
            // implementation marks (`impls`).
            document_symbol: Some(DocumentSymbolClientCapabilities {
                hierarchical_document_symbol_support: Some(true),
                ..Default::default()
            }),
            rename: Some(RenameClientCapabilities {
                prepare_support: Some(true),
                ..Default::default()
            }),
            code_action: Some(CodeActionClientCapabilities {
                code_action_literal_support: Some(CodeActionLiteralSupport {
                    code_action_kind: CodeActionKindLiteralSupport {
                        value_set: vec![
                            "".into(),
                            "quickfix".into(),
                            "refactor".into(),
                            "refactor.extract".into(),
                            "refactor.inline".into(),
                            "refactor.rewrite".into(),
                            "source".into(),
                            "source.organizeImports".into(),
                        ],
                    },
                }),
                is_preferred_support: Some(true),
                data_support: Some(true),
                resolve_support: Some(CodeActionCapabilityResolveSupport {
                    properties: vec!["edit".into()],
                }),
                ..Default::default()
            }),
            // M12: the Hierarchy tool's two trees. A server may hold its
            // provider back from a client that does not say this.
            call_hierarchy: Some(lsp_types::CallHierarchyClientCapabilities {
                dynamic_registration: Some(false),
            }),
            type_hierarchy: Some(lsp_types::TypeHierarchyClientCapabilities {
                dynamic_registration: Some(false),
            }),
            // Fleet's code vision (`editor.showCodeVision`).
            code_lens: Some(CodeLensClientCapabilities {
                dynamic_registration: Some(false),
            }),
            // The web pack: colour swatches and links, each asked whole.
            color_provider: Some(lsp_types::DocumentColorClientCapabilities {
                dynamic_registration: Some(false),
            }),
            document_link: Some(lsp_types::DocumentLinkClientCapabilities {
                dynamic_registration: Some(false),
                tooltip_support: Some(false),
            }),
            // `editor.showInlayHints`; nothing is resolved later, so a
            // label comes whole.
            inlay_hint: Some(InlayHintClientCapabilities {
                dynamic_registration: Some(false),
                resolve_support: None,
            }),
            semantic_tokens: Some(SemanticTokensClientCapabilities {
                requests: SemanticTokensClientCapabilitiesRequests {
                    range: Some(false),
                    full: Some(SemanticTokensFullOptions::Bool(true)),
                },
                token_types: vec![
                    SemanticTokenType::NAMESPACE,
                    SemanticTokenType::TYPE,
                    SemanticTokenType::CLASS,
                    SemanticTokenType::ENUM,
                    SemanticTokenType::INTERFACE,
                    SemanticTokenType::STRUCT,
                    SemanticTokenType::TYPE_PARAMETER,
                    SemanticTokenType::PARAMETER,
                    SemanticTokenType::VARIABLE,
                    SemanticTokenType::PROPERTY,
                    SemanticTokenType::ENUM_MEMBER,
                    SemanticTokenType::FUNCTION,
                    SemanticTokenType::METHOD,
                    SemanticTokenType::MACRO,
                    SemanticTokenType::KEYWORD,
                    SemanticTokenType::COMMENT,
                    SemanticTokenType::STRING,
                    SemanticTokenType::NUMBER,
                    SemanticTokenType::OPERATOR,
                    SemanticTokenType::DECORATOR,
                ],
                token_modifiers: vec![
                    SemanticTokenModifier::DECLARATION,
                    SemanticTokenModifier::DEFINITION,
                    SemanticTokenModifier::READONLY,
                    SemanticTokenModifier::STATIC,
                    SemanticTokenModifier::DEPRECATED,
                    SemanticTokenModifier::ABSTRACT,
                    SemanticTokenModifier::ASYNC,
                    SemanticTokenModifier::MODIFICATION,
                    SemanticTokenModifier::DOCUMENTATION,
                    SemanticTokenModifier::DEFAULT_LIBRARY,
                ],
                formats: vec![TokenFormat::RELATIVE],
                overlapping_token_support: Some(false),
                multiline_token_support: Some(false),
                ..Default::default()
            }),
            ..Default::default()
        }),
        window: Some(WindowClientCapabilities {
            work_done_progress: Some(true),
            ..Default::default()
        }),
        general: Some(GeneralClientCapabilities {
            position_encodings: Some(Encoding::offered()),
            ..Default::default()
        }),
        // rust-analyzer sends a lens only for a command the client says it
        // handles: `showReferences` is the code vision row's click (the
        // runnables, not claimed, are the gutter's run icons instead).
        // `localDocs`: external documentation answers with the local
        // rustdoc page as well as the web one (`editing::docs`).
        experimental: rust_analyzer.then(|| {
            json!({
                "commands": {"commands": ["rust-analyzer.showReferences"]},
                "localDocs": true
            })
        }),
    }
}

/// Positions a request needs, built from WEEP's row and LSP column.
pub fn text_position(uri: Url, line: u32, character: u32) -> lsp_types::TextDocumentPositionParams {
    lsp_types::TextDocumentPositionParams {
        text_document: lsp_types::TextDocumentIdentifier { uri },
        position: lsp_types::Position { line, character },
    }
}

pub fn no_progress() -> WorkDoneProgressParams {
    WorkDoneProgressParams::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::notification::{DidChangeTextDocument, DidOpenTextDocument};
    use lsp_types::request::{
        CodeLensRequest, CodeLensResolve, Completion, GotoDefinition, HoverRequest,
        InlayHintRequest, Rename, SemanticTokensFullRequest,
    };
    use lsp_types::{
        CodeLens, CodeLensParams, CompletionParams, CompletionResponse, CompletionTextEdit,
        DidChangeTextDocumentParams, DidOpenTextDocumentParams, GotoDefinitionParams,
        GotoDefinitionResponse, Hover, HoverParams, InlayHint, InlayHintParams,
        PartialResultParams, RenameParams, SemanticTokensParams, SemanticTokensResult,
        TextDocumentContentChangeEvent, TextDocumentItem, VersionedTextDocumentIdentifier,
        WorkspaceEdit,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The output ends (no `Content-Length`) while the process runs on,
    /// its stdin still open.
    #[cfg(unix)]
    #[test]
    fn a_server_that_outlives_its_output_does_not_block_poll() {
        let command = crate::ServerCommand {
            name: "banner".into(),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "printf 'banner\\n\\n'; exec sleep 30".into()],
            row: None,
            init_patch: None,
            env: Vec::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let mut client = Client::spawn(&command, dir.path(), Value::Null, || {}).unwrap();
        let start = Instant::now();
        let mut events = Vec::new();
        while !events.iter().any(|e| matches!(e, Event::Exited(_))) {
            assert!(start.elapsed() < Duration::from_secs(10), "{events:?}");
            std::thread::sleep(Duration::from_millis(5));
            events.extend(client.poll());
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(events.iter().any(|e| matches!(e, Event::Failed(_))));
    }

    #[test]
    fn settings_nest_by_dots() {
        let mut settings = serde_json::Map::new();
        settings.insert("rust-analyzer.completion.limit".into(), json!(20));
        settings.insert("rust-analyzer.imports.prefix".into(), json!("crate"));
        settings.insert("editor.fontSize".into(), json!(13));
        let config = config_from_settings("rust-analyzer", &settings);
        assert_eq!(
            config,
            json!({"completion": {"limit": 20}, "imports": {"prefix": "crate"}})
        );
    }

    #[test]
    fn a_configuration_item_gets_the_section_it_names() {
        let own = json!({"check": {"command": "clippy"}});
        // One section (rust-analyzer): itself, named or not, and paths into it.
        let ask = |section| configuration(&own, "rust-analyzer", &[], section);
        assert_eq!(ask(None), own);
        assert_eq!(ask(Some("")), own);
        assert_eq!(ask(Some("rust-analyzer")), own);
        assert_eq!(ask(Some("check.command")), json!("clippy"));
        assert_eq!(ask(Some("files")), Value::Null);
        // Further sections (a TypeScript server): each by its name, a path
        // into one, and all of them for a request that names none.
        let vtsls = json!({"autoUseWorkspaceTsdk": true});
        let typescript =
            json!({"disableAutomaticTypeAcquisition": true, "format": {"enable": false}});
        let sections = [
            ("typescript".to_string(), typescript.clone()),
            ("javascript".to_string(), json!({})),
        ];
        let ask = |section| configuration(&vtsls, "vtsls", &sections, section);
        assert_eq!(ask(Some("typescript")), typescript);
        assert_eq!(ask(Some("typescript.format.enable")), json!(false));
        assert_eq!(ask(Some("javascript")), json!({}));
        assert_eq!(ask(Some("vtsls")), vtsls);
        // "typescriptreact" is no path into "typescript".
        assert_eq!(ask(Some("typescriptreact")), Value::Null);
        assert_eq!(
            ask(Some("")),
            json!({"vtsls": vtsls, "typescript": typescript, "javascript": {}})
        );
        // A server whose own section has no name (ESLint) gets its settings.
        let eslint = json!({"validate": "on"});
        assert_eq!(configuration(&eslint, "", &[], Some("")), eslint);
        assert_eq!(configuration(&eslint, "", &[], None), eslint);
    }

    #[test]
    fn capabilities_serialize() {
        let v = serde_json::to_value(client_capabilities(true)).unwrap();
        assert_eq!(v["general"]["positionEncodings"][0], json!("utf-32"));
        assert_eq!(
            v["textDocument"]["completion"]["completionItem"]["snippetSupport"],
            json!(true)
        );
        assert_eq!(v["workspace"]["inlayHint"]["refreshSupport"], json!(true));
        assert_eq!(
            v["textDocument"]["inlayHint"],
            json!({"dynamicRegistration": false})
        );
        // No server is told WEEP watches files for it, but one whose row
        // asks (Tailwind's: step 7).
        assert!(v["workspace"].get("didChangeWatchedFiles").is_none());
        let mut caps = client_capabilities(false);
        watches_files(&mut caps);
        let v = serde_json::to_value(caps).unwrap();
        assert_eq!(
            v["workspace"]["didChangeWatchedFiles"],
            json!({"dynamicRegistration": true, "relativePatternSupport": false})
        );
    }

    /// A tiny Cargo project for rust-analyzer.
    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("src/main.rs"),
            "fn helper(amount: u32) -> u32 {\n    amount + 1\n}\n\nfn main() {\n    let total = helper(41);\n    println!(\"{total}\");\n}\n\nstruct Probe;\n\nimpl Clone for Probe {\n    fn clone(&self) -> Probe {\n        Probe\n    }\n}\n",
        )
        .unwrap();
        dir
    }

    struct Harness {
        client: Client,
        events: Vec<Event>,
    }

    impl Harness {
        fn pump(&mut self) {
            self.events.extend(self.client.poll());
        }

        /// Polls until `found` picks something out of the events, within `secs`.
        fn wait<T>(&mut self, secs: u64, mut found: impl FnMut(&Event) -> Option<T>) -> Option<T> {
            let deadline = Instant::now() + Duration::from_secs(secs);
            let mut seen = 0;
            while Instant::now() < deadline {
                self.pump();
                for e in &self.events[seen..] {
                    if let Some(t) = found(e) {
                        return Some(t);
                    }
                }
                seen = self.events.len();
                if self.client.has_exited() {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            None
        }

        fn response<T: serde::de::DeserializeOwned>(
            &mut self,
            id: RequestId,
            secs: u64,
        ) -> Result<T, ResponseError> {
            let result = self
                .wait(secs, |e| match e {
                    Event::Response { id: got, result } if *got == id => Some(result.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no answer to request {id:?} in {secs} s"));
            match result {
                Ok(v) => match serde_json::from_value(v.clone()) {
                    Ok(t) => Ok(t),
                    Err(e) => panic!("cannot read the answer {v}: {e}"),
                },
                Err(e) => Err(e),
            }
        }

        /// Asks until the server has an answer: while its workspace loads it
        /// answers `null` or "content modified" (-32801) and must be asked again.
        fn ask<R: Request, T: serde::de::DeserializeOwned>(
            &mut self,
            secs: u64,
            params: impl Fn() -> R::Params,
        ) -> Option<T>
        where
            R::Params: Serialize,
        {
            let deadline = Instant::now() + Duration::from_secs(secs);
            while Instant::now() < deadline {
                let id = self.client.request::<R>(params());
                match self.response::<Option<T>>(id, 60) {
                    Ok(Some(t)) => return Some(t),
                    Ok(None) => {}
                    Err(e) if e.code == -32801 => {}
                    Err(e) => panic!("{} answered an error: {e:?}", self.client.name()),
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            None
        }
    }

    #[test]
    fn rust_analyzer_round_trip() {
        let Some(command) = crate::servers::rust_analyzer() else {
            eprintln!("rust-analyzer is not installed; skipping");
            return;
        };
        let dir = project();
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        // No `cargo check` on save: the test needs the server's own analysis only.
        let config = json!({"checkOnSave": false, "cachePriming": {"enable": false}});
        let client = Client::spawn(&command, dir.path(), config, move || {
            w.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        let mut h = Harness {
            client,
            events: Vec::new(),
        };
        assert!(
            h.wait(60, |e| matches!(e, Event::Ready).then_some(()))
                .is_some(),
            "the server did not become ready: {:?}",
            h.events
        );
        assert!(wakes.load(Ordering::SeqCst) >= 1);
        // rust-analyzer takes the first encoding it supports from the offered list.
        assert_ne!(h.client.encoding(), Encoding::Utf16);
        assert!(h.client.semantic_tokens_legend().is_some());
        assert!(h.client.completion_triggers().contains(&".".to_string()));

        let path = dir.path().join("src/main.rs");
        let uri = crate::uri(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        h.client
            .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: uri.clone(),
                    language_id: "rust".into(),
                    version: 1,
                    text: text.clone(),
                },
            });
        // The workspace loads in the background, reported as progress
        // (Fetching, Roots Scanned, Indexing...); the answers below need it.
        let deadline = Instant::now() + Duration::from_secs(180);
        let mut in_flight: std::collections::HashSet<String> = Default::default();
        let mut begun = false;
        let mut seen = 0;
        while Instant::now() < deadline {
            h.pump();
            for e in &h.events[seen..] {
                if let Event::Progress { token, done, .. } = e {
                    begun = true;
                    if *done {
                        in_flight.remove(token);
                    } else {
                        in_flight.insert(token.clone());
                    }
                }
            }
            seen = h.events.len();
            if begun && in_flight.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(begun, "no progress was reported while loading");
        // The report after the last `Indexing` end still settles for a moment.
        std::thread::sleep(Duration::from_millis(500));

        let hover: Option<Hover> = h.ask::<HoverRequest, _>(120, || HoverParams {
            text_document_position_params: text_position(uri.clone(), 5, 17),
            work_done_progress_params: no_progress(),
        });
        let hover = hover.expect("a hover over `helper`");
        assert!(crate::markup::hover_markdown(&hover).contains("fn helper"));

        let def: Option<GotoDefinitionResponse> =
            h.ask::<GotoDefinition, _>(120, || GotoDefinitionParams {
                text_document_position_params: text_position(uri.clone(), 5, 17),
                work_done_progress_params: no_progress(),
                partial_result_params: PartialResultParams::default(),
            });
        match def.expect("a definition") {
            GotoDefinitionResponse::Link(links) => {
                assert_eq!(links[0].target_selection_range.start.line, 0);
            }
            GotoDefinitionResponse::Scalar(l) => assert_eq!(l.range.start.line, 0),
            GotoDefinitionResponse::Array(ls) => assert_eq!(ls[0].range.start.line, 0),
        }

        // Type `total.` on a new line and complete after the dot.
        let changed = text.replace("    println!", "    total.\n    println!");
        h.client
            .notify::<DidChangeTextDocument>(DidChangeTextDocumentParams {
                text_document: VersionedTextDocumentIdentifier {
                    uri: uri.clone(),
                    version: 2,
                },
                content_changes: vec![TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: changed,
                }],
            });
        // The progress ends can come before the standard library is loaded:
        // until it is, the list holds only the postfix snippets (`ref`,
        // `refm`, ...), so ask again until `u32`'s methods are there.
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let left = deadline.saturating_duration_since(Instant::now()).as_secs();
            let completion: Option<CompletionResponse> =
                h.ask::<Completion, _>(left.max(1), || CompletionParams {
                    text_document_position: text_position(uri.clone(), 6, 10),
                    work_done_progress_params: no_progress(),
                    partial_result_params: PartialResultParams::default(),
                    context: None,
                });
            let items = match completion.expect("completions") {
                CompletionResponse::Array(items) => items,
                CompletionResponse::List(list) => list.items,
            };
            if items.iter().any(|i| i.label.starts_with("pow")) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "u32 methods expected, got {:?}",
                items.iter().map(|i| &i.label).take(10).collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(500));
        }

        let tokens: Option<SemanticTokensResult> =
            h.ask::<SemanticTokensFullRequest, _>(120, || SemanticTokensParams {
                work_done_progress_params: no_progress(),
                partial_result_params: PartialResultParams::default(),
                text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
            });
        let data = match tokens.expect("semantic tokens") {
            SemanticTokensResult::Tokens(t) => t.data,
            SemanticTokensResult::Partial(p) => p.data,
        };
        let legend = h.client.semantic_tokens_legend().unwrap().clone();
        let decoded = crate::semantic::decode(&data, &legend);
        assert!(decoded.iter().any(|t| t.line == 0
            && t.kind == "function"
            && t.modifiers.iter().any(|m| m == "declaration")));

        // Code vision: the struct's implementations lens, resolved to a
        // title and its locations; `main`'s runnables are the gutter's.
        let lenses: Option<Vec<CodeLens>> = h.ask::<CodeLensRequest, _>(120, || CodeLensParams {
            text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: no_progress(),
            partial_result_params: PartialResultParams::default(),
        });
        let lenses = lenses.expect("code lenses");
        let probe = lenses
            .iter()
            .find(|l| l.range.start.line == 10 && crate::lens::shows(l))
            .unwrap_or_else(|| panic!("a lens on `struct Probe`: {lenses:?}"))
            .clone();
        let resolved: CodeLens = if probe.command.is_some() {
            probe
        } else {
            let id = h.client.request::<CodeLensResolve>(probe);
            h.response(id, 60).expect("a resolved lens")
        };
        let command = resolved.command.expect("a resolved lens has a command");
        assert_eq!(command.title, "1 implementation");
        let found = crate::lens::locations(&command);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].range.start.line, 12);
        assert!(lenses
            .iter()
            .filter(|l| l.range.start.line == 4)
            .all(|l| !crate::lens::shows(l)));

        // Those come as runnables: `main`'s is the binary, on its name.
        use crate::runnables::{self, RunnableCommand, Runnables, RunnablesParams};
        assert!(runnables::supported(h.client.capabilities().unwrap()));
        let deadline = Instant::now() + Duration::from_secs(120);
        let main = loop {
            let answer: Value = h
                .ask::<Runnables, _>(120, || RunnablesParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                })
                .expect("runnables");
            let found = runnables::parse(&answer)
                .into_iter()
                .find(|r| r.label == "run probe");
            if let Some(main) = found {
                break main;
            }
            assert!(Instant::now() < deadline, "no `run probe` in {answer}");
            std::thread::sleep(Duration::from_millis(500));
        };
        let location = main.location.expect("a location");
        assert_eq!(location.uri, uri);
        assert_eq!(
            (location.range.start.line, location.range.start.character),
            (4, 3)
        );
        assert!(main.cwd.is_some());
        let RunnableCommand::Cargo {
            cargo_args,
            executable_args,
            override_cargo,
        } = main.command
        else {
            panic!("a cargo runnable, got {:?}", main.command);
        };
        assert_eq!(cargo_args, ["run", "--package", "probe", "--bin", "probe"]);
        assert!(executable_args.is_empty() && override_cargo.is_none());

        // Inlay hints: `total`'s type after it, `helper`'s parameter before
        // its argument.
        assert!(crate::inlay::provided(h.client.capabilities().unwrap()));
        let encoding = h.client.encoding();
        let now = text.replace("    println!", "    total.\n    println!");
        let index = crate::edits::LineIndex::new(&now);
        let answer: Vec<InlayHint> = h
            .ask::<InlayHintRequest, _>(120, || InlayHintParams {
                work_done_progress_params: no_progress(),
                text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                range: crate::inlay::whole(&index, encoding),
            })
            .expect("inlay hints");
        let hints = crate::inlay::hints(answer, &index, encoding);
        let find = |label: &str| {
            hints
                .iter()
                .find(|hint| hint.label == label)
                .unwrap_or_else(|| panic!("{label:?} in {hints:?}"))
        };
        let total = find(": u32");
        assert_eq!(total.offset, now.find("total").unwrap() + "total".len());
        assert_eq!(total.side, crate::inlay::Side::Previous);
        let amount = find("amount:");
        assert_eq!(amount.offset, now.find("41").unwrap());
        assert_eq!(amount.side, crate::inlay::Side::Next);
        assert!(amount.padding_right);

        // Rows end at an LF alone: the symbol at the offset is the one
        // renamed and completed, whatever breaks a rope's lines above it.
        let encoding = h.client.encoding();
        let mut version = 1;
        for c in [
            "\u{c}", "\u{b}", "\r", "\u{85}", "\u{2028}", "\u{2029}", "\n", "\r\n",
        ] {
            let mut change = |h: &mut Harness, text: &str| {
                // The app's versions count every document: they skip some.
                version += 3;
                h.client
                    .notify::<DidChangeTextDocument>(DidChangeTextDocumentParams {
                        text_document: VersionedTextDocumentIdentifier {
                            uri: uri.clone(),
                            version,
                        },
                        content_changes: vec![TextDocumentContentChangeEvent {
                            range: None,
                            range_length: None,
                            text: text.into(),
                        }],
                    });
                version
            };
            let text = format!("{c}struct A;\nstruct B;\nfn main() {{}}\n");
            let sent = change(&mut h, &text);
            let at = text.chars().position(|c| c == 'A').unwrap();
            let edit: WorkspaceEdit = h
                .ask::<Rename, _>(60, || RenameParams {
                    text_document_position: lsp_types::TextDocumentPositionParams {
                        text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                        position: crate::position_of(&text, at, encoding),
                    },
                    new_name: "C".into(),
                    work_done_progress_params: no_progress(),
                })
                .expect("a rename");
            let files = crate::workspace_edit_files(&edit);
            assert_eq!(files.len(), 1, "{c:?}");
            assert_eq!(files[0].version, Some(sent), "{c:?}");
            let renamed = crate::apply(&text, &crate::changes(&text, &files[0].edits, encoding));
            assert_eq!(renamed, text.replace('A', "C"), "{c:?}");

            let text = format!(
                "struct Abcd;{c}fn p() {{}}\nfn f() {{ Abc }}\nfn g() {{ Abc }}\nfn main() {{}}\n"
            );
            change(&mut h, &text);
            let caret = text[..text.find("f() { Abc").unwrap()].chars().count() + 9;
            let items: CompletionResponse = h
                .ask::<Completion, _>(60, || CompletionParams {
                    text_document_position: lsp_types::TextDocumentPositionParams {
                        text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                        position: crate::position_of(&text, caret, encoding),
                    },
                    work_done_progress_params: no_progress(),
                    partial_result_params: PartialResultParams::default(),
                    context: None,
                })
                .expect("completions");
            let items = match items {
                CompletionResponse::Array(items) => items,
                CompletionResponse::List(list) => list.items,
            };
            let item = items.iter().find(|i| i.label == "Abcd").expect("Abcd");
            let range = match item.text_edit.as_ref().expect("an edit") {
                CompletionTextEdit::Edit(e) => e.range,
                CompletionTextEdit::InsertAndReplace(e) => e.replace,
            };
            let range = crate::edits::LineIndex::new(&text).range(range, encoding);
            assert_eq!(range, caret - 3..caret, "{c:?}");
        }

        // Changes as ranges: a rename asked for at the last use (after the
        // emoji, once it is there) is for the text they make.
        assert!(crate::sync::incremental(h.client.capabilities()));
        let mut held: Option<String> = None;
        for (name, text, ranged) in [
            ("Abcd", "struct Abcd;\nfn f(_: Abcd) {}\n", false),
            ("Abcd", "struct Abcd;\n/* é😀 */ fn f(_: Abcd) {}\n", true),
            // After non-ASCII text on the same line.
            ("Abcd", "struct Abcd;\n/* é😀 */ fn f(_: &Abcd) {}\n", true),
            (
                "Abcd",
                "struct Abcd;\n/* é😀 */ fn f(_: &Abcd, _: Abcd) {}\n",
                true,
            ),
            // Two edits, on both lines.
            (
                "Efgh",
                "struct Efgh;\n/* é😀 */ fn f(_: &Abcd, _: Efgh) {}\n",
                true,
            ),
            // A CRLF is joined, then split by a space; with that lone CR
            // before the change, the whole text is sent.
            ("Efgh", "struct Efgh;\r\n/* é😀 */ fn f(_: Efgh) {}\n", true),
            (
                "Efgh",
                "struct Efgh;\r \n/* é😀 */ fn f(_: Efgh) {}\n",
                true,
            ),
            (
                "Efgh",
                "struct Efgh;\r \n/* é😀 */ fn f(_: &Efgh) {}\n",
                false,
            ),
        ] {
            let change = crate::sync::content_change(
                held.as_deref().unwrap_or_default(),
                text,
                held.is_some(),
                encoding,
            );
            assert_eq!(change.range.is_some(), ranged, "{text:?}");
            version += 3;
            h.client
                .notify::<DidChangeTextDocument>(DidChangeTextDocumentParams {
                    text_document: VersionedTextDocumentIdentifier {
                        uri: uri.clone(),
                        version,
                    },
                    content_changes: vec![change],
                });
            held = Some(text.into());
            let at = text[..text.rfind(name).unwrap()].chars().count();
            let edit: WorkspaceEdit = h
                .ask::<Rename, _>(60, || RenameParams {
                    text_document_position: lsp_types::TextDocumentPositionParams {
                        text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                        position: crate::position_of(text, at, encoding),
                    },
                    new_name: "Renamed".into(),
                    work_done_progress_params: no_progress(),
                })
                .expect("a rename");
            let files = crate::workspace_edit_files(&edit);
            assert_eq!(files.len(), 1, "{text:?}");
            assert_eq!(files[0].version, Some(version), "{text:?}");
            let renamed = crate::apply(text, &crate::changes(text, &files[0].edits, encoding));
            assert_eq!(renamed, text.replace(name, "Renamed"));
        }

        h.client.shutdown();
        let exited = h.wait(20, |e| matches!(e, Event::Exited(_)).then_some(()));
        assert!(exited.is_some(), "the server did not exit after shutdown");
    }

    #[test]
    fn capabilities_say_what_is_asked() {
        let caps: ServerCapabilities = serde_json::from_value(json!({
            "hoverProvider": true,
            "definitionProvider": false,
            "renameProvider": {"prepareProvider": true},
            "codeActionProvider": {"codeActionKinds": ["quickfix"]},
            "completionProvider": {"triggerCharacters": ["."]},
            "documentFormattingProvider": true,
        }))
        .unwrap();
        assert!(advertises(&caps, "textDocument/hover"));
        assert!(!advertises(&caps, "textDocument/definition"));
        assert!(!advertises(&caps, "textDocument/typeDefinition"));
        assert!(!advertises(&caps, "textDocument/references"));
        assert!(advertises(&caps, "textDocument/rename"));
        assert!(advertises(&caps, "textDocument/prepareRename"));
        assert!(advertises(&caps, "textDocument/codeAction"));
        assert!(!advertises(&caps, "codeAction/resolve"));
        assert!(advertises(&caps, "textDocument/completion"));
        assert!(!advertises(&caps, "completionItem/resolve"));
        assert!(advertises(&caps, "textDocument/formatting"));
        assert!(!advertises(&caps, "textDocument/semanticTokens/full"));
        assert!(!advertises(&caps, "textDocument/codeLens"));
        assert!(!advertises(&caps, "textDocument/inlayHint"));
        assert!(!advertises(&caps, "textDocument/prepareCallHierarchy"));
        assert!(!advertises(&caps, "textDocument/implementation"));
        assert!(!advertises(&caps, "textDocument/declaration"));
        assert!(!advertises(&caps, "textDocument/prepareTypeHierarchy"));
        let goes: ServerCapabilities = serde_json::from_value(json!({
            "implementationProvider": true,
            "declarationProvider": {},
        }))
        .unwrap();
        assert!(advertises(&goes, "textDocument/implementation"));
        assert!(advertises(&goes, "textDocument/declaration"));
        assert!(!advertises(&caps, "textDocument/signatureHelp"));
        // rust-analyzer's own are checked by their callers.
        assert!(advertises(&caps, "experimental/runnables"));
        let plain: ServerCapabilities =
            serde_json::from_value(json!({"renameProvider": true})).unwrap();
        assert!(advertises(&plain, "textDocument/rename"));
        assert!(!advertises(&plain, "textDocument/prepareRename"));
    }

    /// A scripted server: it answers `initialize` with hover alone, then
    /// registers formatting and rename, unregisters rename and asks for the
    /// workspace folders; what the client wrote back is in `in.log`.
    #[cfg(unix)]
    #[test]
    fn registrations_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("in.log");
        let script = r#"log=$1
msg() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
exec 3<&0
cat <&3 > "$log" &
msg '{"jsonrpc":"2.0","id":1,"result":{"capabilities":{"hoverProvider":true}}}'
msg '{"jsonrpc":"2.0","id":7,"method":"client/registerCapability","params":{"registrations":[{"id":"f","method":"textDocument/formatting"},{"id":"r","method":"textDocument/rename"}]}}'
msg '{"jsonrpc":"2.0","id":5,"method":"client/registerCapability","params":{"registrations":[{"id":"w1","method":"workspace/didChangeWatchedFiles","registerOptions":{"watchers":[{"globPattern":"**/*.css"},{"globPattern":"**/package.json","kind":2}]}},{"id":"w2","method":"workspace/didChangeWatchedFiles","registerOptions":{"watchers":[{"globPattern":"**/*.ts"}]}}]}}'
msg '{"jsonrpc":"2.0","id":6,"method":"client/unregisterCapability","params":{"unregisterations":[{"id":"w2","method":"workspace/didChangeWatchedFiles"}]}}'
msg '{"jsonrpc":"2.0","id":8,"method":"client/unregisterCapability","params":{"unregisterations":[{"id":"r","method":"textDocument/rename"}]}}'
msg '{"jsonrpc":"2.0","id":9,"method":"workspace/workspaceFolders"}'
exec sleep 30
"#;
        let command = crate::ServerCommand {
            name: "scripted".into(),
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                script.into(),
                "sh".into(),
                log.display().to_string(),
            ],
            row: None,
            init_patch: None,
            env: Vec::new(),
        };
        let client = Client::spawn(&command, dir.path(), Value::Null, || {}).unwrap();
        let mut h = Harness {
            client,
            events: Vec::new(),
        };
        assert!(h
            .wait(10, |e| matches!(e, Event::Ready).then_some(()))
            .is_some());
        let deadline = Instant::now() + Duration::from_secs(10);
        let answered = loop {
            h.pump();
            let written = std::fs::read_to_string(&log).unwrap_or_default();
            if written.contains(r#""id":9"#) {
                break written;
            }
            assert!(Instant::now() < deadline, "no answer to id 9: {written}");
            std::thread::sleep(Duration::from_millis(25));
        };
        assert!(h.client.provides("textDocument/hover"));
        assert!(h.client.provides("textDocument/formatting"));
        assert!(!h.client.provides("textDocument/rename"));
        assert!(!h.client.provides("textDocument/definition"));
        // Step 7: the watchers of the registration still held, with their kinds.
        let watchers: Vec<String> = h
            .client
            .file_watchers()
            .map(|w| serde_json::to_string(w).unwrap())
            .collect();
        assert_eq!(
            watchers,
            [
                r#"{"globPattern":"**/*.css"}"#,
                r#"{"globPattern":"**/package.json","kind":2}"#
            ]
        );
        assert!(h.client.provides("workspace/didChangeWatchedFiles"));
        let uri = crate::uri(dir.path()).unwrap();
        let body = answered
            .split("Content-Length")
            .find(|m| m.contains(r#""id":9"#))
            .unwrap();
        let body: Value = serde_json::from_str(&body[body.find('{').unwrap()..]).unwrap();
        assert_eq!(body["result"][0]["uri"], json!(uri.as_str()));
    }

    /// M12, the type hierarchy's shapes with a scripted server: it says
    /// `typeHierarchyProvider` (which `lsp_types`' capabilities do not
    /// hold), answers a prepare with an item carrying `data`, the
    /// supertypes with one type and the subtypes with `null`. Each answer
    /// waits for its request, whose id it reads from what the client wrote.
    #[cfg(unix)]
    #[test]
    fn type_hierarchy_with_a_scripted_server() {
        use crate::hierarchy as h;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("in.log");
        let script = r#"log=$1
msg() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
asked() { until grep -q "$1" "$log" 2>/dev/null; do sleep 0.05; done; }
id() { grep -o "\"id\":[0-9]*,\"method\":\"$1\"" "$log" | grep -o '[0-9]*' | head -n 1; }
exec 3<&0
cat <&3 > "$log" &
msg '{"jsonrpc":"2.0","id":1,"result":{"capabilities":{"typeHierarchyProvider":true}}}'
shape='{"name":"Shape","kind":11,"uri":"file:///w/shapes.ts","range":{"start":{"line":0,"character":0},"end":{"line":3,"character":1}},"selectionRange":{"start":{"line":0,"character":17},"end":{"line":0,"character":22}}}'
asked textDocument/prepareTypeHierarchy
msg '{"jsonrpc":"2.0","id":'"$(id textDocument/prepareTypeHierarchy)"',"result":[{"name":"Square","kind":5,"detail":"shapes","data":{"key":"sq"},"uri":"file:///w/shapes.ts","range":{"start":{"line":5,"character":0},"end":{"line":9,"character":1}},"selectionRange":{"start":{"line":5,"character":13},"end":{"line":5,"character":19}}}]}'
asked typeHierarchy/supertypes
msg '{"jsonrpc":"2.0","id":'"$(id typeHierarchy/supertypes)"',"result":['"$shape"']}'
asked typeHierarchy/subtypes
msg '{"jsonrpc":"2.0","id":'"$(id typeHierarchy/subtypes)"',"result":null}'
exec sleep 30
"#;
        let command = crate::ServerCommand {
            name: "scripted".into(),
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                script.into(),
                "sh".into(),
                log.display().to_string(),
            ],
            row: None,
            init_patch: None,
            env: Vec::new(),
        };
        let client = Client::spawn(&command, dir.path(), Value::Null, || {}).unwrap();
        let mut harness = Harness {
            client,
            events: Vec::new(),
        };
        assert!(harness
            .wait(10, |e| matches!(e, Event::Ready).then_some(()))
            .is_some());
        assert!(harness.client.provides(h::TypeHierarchyPrepare::METHOD));
        assert!(!harness.client.provides(h::CallHierarchyPrepare::METHOD));
        assert!(!harness.client.provides("textDocument/implementation"));
        let uri: Url = "file:///w/shapes.ts".parse().unwrap();
        let id = harness
            .client
            .request::<h::TypeHierarchyPrepare>(h::type_prepare_params(
                uri,
                lsp_types::Position::new(5, 14),
            ));
        let prepared = h::types(&harness.response::<Value>(id, 10).unwrap());
        assert_eq!(prepared.len(), 1);
        let square = &prepared[0];
        assert_eq!(square.name, "Square");
        assert_eq!(square.detail.as_deref(), Some("shapes"));
        let id = harness
            .client
            .request::<h::TypeHierarchySupertypes>(h::supertypes_params(square));
        let supers = h::type_rows(&harness.response::<Value>(id, 10).unwrap());
        assert_eq!(supers.len(), 1);
        assert_eq!(supers[0].item.name, "Shape");
        assert_eq!(supers[0].item.selection.start.character, 17);
        let id = harness
            .client
            .request::<h::TypeHierarchySubtypes>(h::subtypes_params(square));
        assert!(h::type_rows(&harness.response::<Value>(id, 10).unwrap()).is_empty());
        // The item went back as it came, with the server's `data`.
        let written = std::fs::read_to_string(&log).unwrap();
        let sent = written
            .split("Content-Length")
            .find(|m| m.contains("typeHierarchy/supertypes"))
            .unwrap();
        let sent: Value = serde_json::from_str(&sent[sent.find('{').unwrap()..]).unwrap();
        assert_eq!(sent["params"]["item"]["data"], json!({"key": "sq"}));
        assert_eq!(sent["params"]["item"]["name"], "Square");
        // And the client told the server it reads type hierarchies.
        let init = written
            .split("Content-Length")
            .find(|m| m.contains("\"initialize\""))
            .unwrap();
        let init: Value = serde_json::from_str(&init[init.find('{').unwrap()..]).unwrap();
        let declared = &init["params"]["capabilities"]["textDocument"];
        assert!(declared["typeHierarchy"].is_object(), "{declared}");
        assert!(declared["callHierarchy"].is_object(), "{declared}");
    }

    /// gopls, the one server besides rust-analyzer this was tried on:
    /// a client written against rust-analyzer goes through its handshake,
    /// its `workspace/configuration` and its dynamic registrations, gets
    /// its diagnostic and a hover. Skipped when gopls is not installed.
    #[test]
    fn gopls_round_trip() {
        let Some(program) = crate::servers::find_on_path("gopls") else {
            eprintln!("gopls is not installed; skipping");
            return;
        };
        let command = crate::ServerCommand {
            name: "gopls".into(),
            program,
            args: Vec::new(),
            row: None,
            init_patch: None,
            env: Vec::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let text = "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tvar total int = \"one\"\n\tfmt.Println(total)\n}\n";
        std::fs::write(dir.path().join("go.mod"), "module probe\n\ngo 1.21\n").unwrap();
        let path = dir.path().join("main.go");
        std::fs::write(&path, text).unwrap();
        let client = Client::spawn(&command, dir.path(), json!({}), || {}).unwrap();
        let mut h = Harness {
            client,
            events: Vec::new(),
        };
        assert!(
            h.wait(60, |e| matches!(e, Event::Ready).then_some(()))
                .is_some(),
            "gopls did not become ready: {:?}",
            h.events
        );
        let uri = crate::uri(&path).unwrap();
        h.client
            .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: uri.clone(),
                    language_id: "go".into(),
                    version: 1,
                    text: text.into(),
                },
            });
        let found = h.wait(120, |e| match e {
            Event::Diagnostics(p) if p.uri == uri => p
                .diagnostics
                .iter()
                .find(|d| d.message.contains("cannot use"))
                .cloned(),
            _ => None,
        });
        assert!(found.is_some(), "no diagnostic: {:?}", h.events);
        assert!(h.client.provides("textDocument/hover"));
        assert!(h.client.provides("textDocument/completion"));
        let hover: Option<Hover> = h.ask::<HoverRequest, _>(60, || HoverParams {
            text_document_position_params: text_position(uri.clone(), 6, 6),
            work_done_progress_params: no_progress(),
        });
        let text = crate::markup::hover_markdown(&hover.expect("a hover"));
        assert!(text.contains("Println"), "{text:?}");
        h.client.shutdown();
        let exited = h.wait(20, |e| matches!(e, Event::Exited(_)).then_some(()));
        assert!(exited.is_some(), "gopls did not exit after shutdown");
    }

    /// M12: the type hierarchy against a real server that has one. gopls
    /// is the one on this machine (rust-analyzer 2026-06-01 and vtsls
    /// 0.3.0 both say they have none): a struct's supertypes are the
    /// interfaces it satisfies, an interface's subtypes the types that
    /// do, and `textDocument/implementation` on the interface answers the
    /// same types. Skipped when gopls is not installed.
    #[test]
    fn gopls_type_hierarchy() {
        use crate::hierarchy as h;
        let Some(program) = crate::servers::find_on_path("gopls") else {
            eprintln!("gopls is not installed; skipping");
            return;
        };
        let command = crate::ServerCommand {
            name: "gopls".into(),
            program,
            args: Vec::new(),
            row: None,
            init_patch: None,
            env: Vec::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let text = "package main\n\ntype Shape interface {\n\tArea() float64\n}\n\ntype Named interface {\n\tName() string\n}\n\ntype Square struct{ side float64 }\n\nfunc (s Square) Area() float64 { return s.side * s.side }\nfunc (s Square) Name() string  { return \"square\" }\n\ntype Circle struct{}\n\nfunc (c Circle) Area() float64 { return 3 }\n\nfunc main() {\n\tvar _ Shape = Square{}\n\tvar _ Shape = Circle{}\n}\n";
        std::fs::write(dir.path().join("go.mod"), "module probe\n\ngo 1.21\n").unwrap();
        let path = dir.path().join("main.go");
        std::fs::write(&path, text).unwrap();
        let client = Client::spawn(&command, dir.path(), json!({}), || {}).unwrap();
        let mut harness = Harness {
            client,
            events: Vec::new(),
        };
        assert!(
            harness
                .wait(60, |e| matches!(e, Event::Ready).then_some(()))
                .is_some(),
            "gopls did not become ready: {:?}",
            harness.events
        );
        assert!(harness.client.provides(h::TypeHierarchyPrepare::METHOD));
        assert!(harness.client.provides("textDocument/implementation"));
        let uri = crate::uri(&path).unwrap();
        harness
            .client
            .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: uri.clone(),
                    language_id: "go".into(),
                    version: 1,
                    text: text.into(),
                },
            });
        let line_of =
            |needle: &str| text[..text.find(needle).unwrap()].matches('\n').count() as u32;
        let prepare = |harness: &mut Harness, line: u32| -> Vec<h::Item> {
            let answer: Option<Value> = harness.ask::<h::TypeHierarchyPrepare, _>(120, || {
                h::type_prepare_params(uri.clone(), lsp_types::Position::new(line, 6))
            });
            h::types(&answer.expect("a prepared type"))
        };
        let square = prepare(&mut harness, line_of("type Square"));
        assert_eq!(square.len(), 1, "{square:?}");
        assert_eq!(square[0].name, "Square");
        let id = harness
            .client
            .request::<h::TypeHierarchySupertypes>(h::supertypes_params(&square[0]));
        let supers = h::types(&harness.response::<Value>(id, 60).unwrap());
        let mut names: Vec<&str> = supers.iter().map(|i| i.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Named", "Shape"]);
        let shape = supers.iter().find(|i| i.name == "Shape").unwrap();
        assert_eq!(shape.selection.start.line, line_of("type Shape"));
        assert_eq!(shape.uri, uri);
        // Downwards from the interface, with the item a supertypes answer gave.
        let id = harness
            .client
            .request::<h::TypeHierarchySubtypes>(h::subtypes_params(shape));
        let subs = h::type_rows(&harness.response::<Value>(id, 60).unwrap());
        let mut names: Vec<&str> = subs.iter().map(|c| c.item.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Circle", "Square"]);
        // The gutter mark's request on the interface: the same two.
        let target = crate::impls::Target {
            subject: crate::impls::Subject::Type,
            name: "Shape".into(),
            selection: shape.selection,
            concrete: false,
        };
        let id = harness
            .client
            .request::<crate::impls::GotoImplementation>(target.params(&uri));
        let answer = harness.response::<Value>(id, 60).unwrap();
        let mark = crate::impls::mark(&target, &uri, &answer).expect("Shape is implemented");
        let mut lines: Vec<u32> = mark.targets.iter().map(|l| l.range.start.line).collect();
        lines.sort();
        assert_eq!(lines, [line_of("type Square"), line_of("type Circle")]);
        harness.client.shutdown();
        let exited = harness.wait(20, |e| matches!(e, Event::Exited(_)).then_some(()));
        assert!(exited.is_some(), "gopls did not exit after shutdown");
    }
}
