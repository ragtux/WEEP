//! `rename` (F2 in an editor), in Fleet's form (M10, the rename-forms
//! lane): the server says what can be renamed, the name is edited in the
//! text itself (`editor/rename.rs`, `weep_text::Rename`), and Enter asks
//! for the edit, which `apply_workspace_edit` checks and applies as any
//! other.
//!
//! The edit is only good for the text the server had when `prepareRename`
//! was asked. So the typed name is never sent to it: while the rename runs,
//! the document's changes stay with the editor ([`Workspace::rename_holds`]
//! keeps `didChange` back, and nothing is asked about the file), autosave
//! passes it by, and a save ends the rename first. Enter puts the old name
//! back by undoing the rename's own steps, so the text is again the one
//! the server has, under the same version: nothing is sent, and the
//! rename's edit is checked (`weep_lsp::stale`) against the moment
//! `prepareRename` was asked at, as before. The server's edit is then the
//! rename's single undo step. The rename ends, the typed text kept, on
//! Escape, a click or a caret outside the name, an edit outside it, the
//! focus leaving the editor or another tab or split; its document's changes
//! are then sent. It also ends when the server stops or the file is
//! another to it ([`held_ended`]).
//!
//! Between F2 and the server's answer to `prepareRename` (a few ms when the
//! server is idle, seconds when it is busy) the keys typed in the editor are
//! held, not typed into the document ([`Held`]): Fleet types them into the
//! word and opens its rename on the word with them in it, so what was typed
//! becomes the new name. Here they are typed into the name once the rename
//! opens, Enter after them asks for it, Backspace takes back the last one,
//! Escape gives up; a refusal drops them, which its message says. The wait
//! is bounded ([`RENAME_WAIT`]): past it the rename is given up, said so,
//! and the keys are the editor's again.

use super::*;
use crate::editor::rename::RenameEvent;
use gpui::{Global, Keystroke, Subscription, WeakEntity};
use weep_lsp::lsp_types::request::DocumentHighlightRequest;

/// How long the keys typed after F2 are held for the server's answer
/// (estimate: rust-analyzer answers `prepareRename` in under 10 ms when idle,
/// measured; the walk saw about 2 s while it was busy).
const RENAME_WAIT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct State {
    /// How often `rename` was asked for: only the last answer opens it.
    asked: u64,
    open: Option<Open>,
    /// The keys typed while `prepareRename` is on its way.
    held: Option<Held>,
}

/// The keys typed between F2 and the rename opening, kept from the document.
struct Held {
    /// The `asked` number it waits for.
    number: u64,
    editor: WeakEntity<EditorView>,
    typed: String,
    enter: bool,
    _keys: Subscription,
    _bound: Task<()>,
}

/// What a key typed while the rename waits for the server is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum HeldKey {
    /// Text, typed into the name once it opens.
    Text(String),
    /// Backspace: the last char held taken back.
    Erase,
    /// Enter: the rename asked for once the name is typed.
    Enter,
    /// Escape: the rename given up.
    Escape,
    /// Anything else (the caret keys, chords): dropped, so nothing moves
    /// or changes under the rename about to open.
    Other,
}

fn held_key(k: &Keystroke) -> HeldKey {
    let m = &k.modifiers;
    let chord = m.control || m.alt || m.platform || m.function;
    match k.key.as_str() {
        _ if chord => HeldKey::Other,
        "escape" => HeldKey::Escape,
        "enter" if !m.shift => HeldKey::Enter,
        "backspace" => HeldKey::Erase,
        _ => match &k.key_char {
            Some(text) if !text.is_empty() && !text.chars().any(char::is_control) => {
                HeldKey::Text(text.clone())
            }
            _ => HeldKey::Other,
        },
    }
}

/// `key` applied to what is held; `false` when it gives the rename up.
fn hold(typed: &mut String, enter: &mut bool, key: HeldKey) -> bool {
    match key {
        HeldKey::Escape => return false,
        // Once Enter is in, the name is complete.
        _ if *enter => {}
        HeldKey::Text(text) => typed.push_str(&text),
        HeldKey::Erase => {
            typed.pop();
        }
        HeldKey::Enter => *enter = true,
        HeldKey::Other => {}
    }
    true
}

/// What a rename is of: a position in a text its server has.
struct Target {
    editor: Entity<EditorView>,
    path: PathBuf,
    uri: lsp::Url,
    /// The server asked (M11: of the file's servers, the one that renames).
    server: usize,
    position: lsp::Position,
    /// The caret's char offset, which `position` is.
    caret: usize,
    /// The text `position` is in, and when `prepareRename` was sent: the
    /// rename's edit must be for the same.
    text: Sent,
    asked: Moment,
}

/// The rename running in an editor.
struct Open {
    target: Target,
    document: Entity<Document>,
    /// The name as it was.
    name: String,
    _subscriptions: [Subscription; 2],
}

/// The editor a rename runs in, in any of the windows: there is only one.
struct OpenRename(WeakEntity<EditorView>);

impl Global for OpenRename {}

/// Why a rename ends without being done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// Escape, a name that is empty or as it was, a click elsewhere, the
    /// focus gone, an edit outside the name, a save, or another rename.
    Left,
    /// Its editor is not the active one (another tab or split, or closed).
    Hidden,
    /// The text is not the one asked about: a reload, an edit the rename
    /// lost track of.
    Changed,
    /// The server stopped, or the file has moved and is another to it.
    NotServed,
}

impl Why {
    /// What the user is told, when it is not their own doing.
    fn message(self) -> Option<&'static str> {
        match self {
            Why::Left | Why::Hidden => None,
            Why::Changed => Some("Cancelled: the file has changed since"),
            Why::NotServed => Some("Cancelled: the language server no longer has the file"),
        }
    }
}

/// Whether a rename of the text `then` has to end with the text at `now`
/// (`None` when no server has the file) and its editor `shown` or not.
/// Version numbers are never used twice (`weep_lsp::stale`), so the same
/// ones are the same text at the same run of the server.
fn ended(then: Sent, now: Option<Sent>, shown: bool) -> Option<Why> {
    match now {
        _ if !shown => Some(Why::Hidden),
        Some(now) if now.opened == then.opened => {
            (now != then || !now.current).then_some(Why::Changed)
        }
        _ => Some(Why::NotServed),
    }
}

/// [`ended`] while the rename runs: the buffer is ahead of the server by
/// the typed name, which is held back, so only what the server has counts.
fn held_ended(then: Sent, now: Option<Sent>, shown: bool) -> Option<Why> {
    let now = now.map(|now| Sent {
        current: true,
        ..now
    });
    ended(then, now, shown)
}

/// Whether the answer to `prepareRename` starts the rename: only the last
/// one's does (`newest`), with the text as it was (`ended`), and never from
/// under a question or while the user is doing something else (`free`).
fn opens(newest: bool, free: bool, ended: Option<Why>) -> Result<(), Why> {
    if !newest || !free {
        return Err(Why::Left);
    }
    ended.map_or(Ok(()), Err)
}

/// What Enter does with `typed` for `name`: the new name, or why there is
/// none. The state of the text goes first.
fn confirmed(name: &str, typed: &str, ended: Option<Why>) -> Result<String, Why> {
    if let Some(why) = ended {
        return Err(why);
    }
    let new = typed.trim();
    if new.is_empty() || new == name {
        return Err(Why::Left);
    }
    Ok(new.to_string())
}

/// The answer to `prepareRename` WEEP gives itself for a server that does
/// not answer it: the client's default behaviour ([`name_at`]).
static DEFAULT_BEHAVIOUR: std::sync::LazyLock<Value> =
    std::sync::LazyLock::new(|| serde_json::json!({ "defaultBehavior": true }));

/// The name at `caret` where the server leaves it to the client: the word
/// round it, hyphens included, since the servers that leave it are those of
/// languages whose names hold them (`--accent`, `my-element`), and a name
/// cut at a hyphen would be renamed whole by the server's edit.
fn name_at(buffer: &weep_text::Buffer, caret: usize) -> Option<Range<usize>> {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    let len = buffer.len_chars();
    let at = if caret < len && buffer.char_at(caret).is_some_and(part) {
        caret
    } else if caret > 0 && buffer.char_at(caret - 1).is_some_and(part) {
        caret - 1
    } else {
        return None;
    };
    let mut start = at;
    while start > 0 && buffer.char_at(start - 1).is_some_and(part) {
        start -= 1;
    }
    let mut end = at + 1;
    while end < len && buffer.char_at(end).is_some_and(part) {
        end += 1;
    }
    Some(start..end)
}

/// The name an answer to `prepareRename` at `caret` is about, which is on
/// one line: its chars in the text it was asked for, and the name to edit.
fn prepared(
    answer: Result<Value, ResponseError>,
    buffer: &weep_text::Buffer,
    caret: usize,
    enc: Encoding,
) -> Option<(Range<usize>, String)> {
    let answer = serde_json::from_value::<Option<lsp::PrepareRenameResponse>>(answer.ok()?);
    let (chars, name) = match answer.ok()?? {
        lsp::PrepareRenameResponse::Range(range) => {
            let chars = received(buffer, range, enc);
            (chars.clone(), buffer.slice(chars))
        }
        lsp::PrepareRenameResponse::RangeWithPlaceholder { range, placeholder } => {
            (received(buffer, range, enc), placeholder)
        }
        lsp::PrepareRenameResponse::DefaultBehavior { default_behavior } => {
            let word = name_at(buffer, caret);
            let chars = word.filter(|_| default_behavior)?;
            (chars.clone(), buffer.slice(chars))
        }
    };
    let one_line = |text: &str| !text.trim().is_empty() && !text.contains(['\n', '\r']);
    (one_line(&buffer.slice(chars.clone())) && one_line(&name)).then_some((chars, name))
}

/// The symbol's other occurrences among those the server `found`: each
/// once, in order, and only where the text is the name.
fn others(
    found: Vec<Range<usize>>,
    name: &Range<usize>,
    buffer: &weep_text::Buffer,
) -> Vec<Range<usize>> {
    let text = buffer.slice(name.clone());
    let mut others: Vec<Range<usize>> = found
        .into_iter()
        .filter(|r| r.end <= name.start || name.end <= r.start)
        .filter(|r| buffer.slice(r.clone()) == text)
        .collect();
    others.sort_unstable_by_key(|r| (r.start, r.end));
    others.dedup();
    others
}

/// The edit in the answer to a rename, or what to tell the user.
fn edit_of(answer: Result<Value, ResponseError>) -> Result<lsp::WorkspaceEdit, String> {
    let value = answer.map_err(|e| e.message)?;
    let edit = serde_json::from_value::<Option<lsp::WorkspaceEdit>>(value)
        .map_err(|e| format!("The server's answer cannot be read: {e}"))?;
    edit.ok_or_else(|| "The server has nothing to rename".to_string())
}

impl Workspace {
    /// The text a server has of `path` beside the one open here, as
    /// `file_state` has it.
    fn sent_text(&self, path: &Path, cx: &App) -> Option<Sent> {
        let mut servers = self.smart.servers.iter();
        let synced = servers.find_map(|s| s.open.get(path))?;
        let document = self.document_at(path, cx)?;
        Some(Sent {
            opened: synced.opened,
            version: synced.version,
            current: synced.buffer_version == document.read(cx).buffer.version(),
        })
    }

    fn rename_ended(&self, target: &Target, cx: &App) -> Option<Why> {
        let now = self.sent_text(&target.path, cx);
        let shown = self.active_editor() == Some(&target.editor);
        held_ended(target.text, now, shown)
    }

    /// Whether a rename runs on the file at `path`: its changes are kept
    /// from the server meanwhile, and nothing is asked about it.
    pub(super) fn rename_holds(&self, path: &Path) -> bool {
        let open = self.smart.rename.open.as_ref();
        open.is_some_and(|open| open.target.path == path)
    }

    /// Whether a rename runs on `document`: autosave passes it by.
    pub(in crate::workspace) fn rename_holds_document(&self, document: EntityId, _: &App) -> bool {
        let open = self.smart.rename.open.as_ref();
        open.is_some_and(|open| open.document.entity_id() == document)
    }

    /// A save of `editor`'s document ends a rename in it first, the typed
    /// text kept and sent, so what is written and formatted is the text
    /// the server has.
    pub(super) fn end_rename_for_save(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) {
        let document = editor.read(cx).document.entity_id();
        if self.rename_holds_document(document, cx) {
            self.end_rename(Why::Left, cx);
        }
    }

    /// `rename`: without a server for the file, the file's rename.
    pub(in crate::workspace) fn rename_symbol(
        &mut self,
        _: &RenameSymbol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        // Fleet: F2 during a rename does nothing.
        if editor.read(cx).is_renaming() {
            return;
        }
        // The position must be in the text the server has: an edit's event
        // may still be on its way.
        let document = editor.read(cx).document.clone();
        self.smart_document_changed(&document, cx);
        let located = self.locate(&editor, None, method::<Rename>(), cx);
        let Some(located) = located else {
            self.rename_file(&RenameFile, window, cx);
            return;
        };
        let Some(text) = self.sent_text(&located.path, cx) else {
            return;
        };
        let target = Target {
            caret: editor.update(cx, |e, cx| e.caret(cx)),
            editor,
            path: located.path,
            uri: located.uri.clone(),
            server: located.server,
            position: located.position,
            text,
            asked: self.smart.versions.moment(),
        };
        self.smart.rename.asked += 1;
        let number = self.smart.rename.asked;
        self.hold_keys(number, &target.editor, cx);
        let prepares = self
            .smart
            .servers
            .get(located.server)
            .is_some_and(|s| !s.exited && s.client.provides(method::<PrepareRenameRequest>()));
        let reply = move |this: &mut Workspace,
                          answer: Result<Value, ResponseError>,
                          cx: &mut Context<Workspace>| {
            // Once this update is over, with the window, for the focus.
            let (window, workspace) = (this.window, cx.entity());
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    workspace.update(cx, |this, cx| {
                        this.rename_prepared(number, target, answer, window, cx)
                    })
                });
            });
        };
        // A server that renames without `prepareRename` (the HTML and CSS
        // servers): the name is the word at the caret, as LSP's default
        // behaviour has it, and the server is asked for the edit alone.
        if !prepares {
            reply(self, Ok(DEFAULT_BEHAVIOUR.clone()), cx);
            return;
        }
        self.request::<PrepareRenameRequest>(
            located.server,
            lsp::TextDocumentPositionParams {
                text_document: lsp::TextDocumentIdentifier { uri: located.uri },
                position: located.position,
            },
            reply,
        );
    }

    /// Whether the user is still in the editor, or in one of the popups
    /// that the rename takes the place of.
    fn free_to_rename(&self, editor: &Entity<EditorView>, window: &Window, cx: &App) -> bool {
        let popup = self.jump_to.is_some()
            || self.goto.is_some()
            || self.prompt.is_some()
            || self.smart.list.is_some();
        let in_editor = editor.read(cx).focus_handle(cx).is_focused(window);
        !self.window_closed && self.dialog.is_none() && (popup || in_editor)
    }

    /// The answer to `prepareRename`: starts the rename, when it still can.
    fn rename_prepared(
        &mut self,
        number: u64,
        target: Target,
        answer: Result<Value, ResponseError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The keys held for this answer: typed into the name, or dropped
        // with the refusal.
        let held = self.smart.rename.held.take_if(|h| h.number == number);
        let newest = number == self.smart.rename.asked;
        let free = self.free_to_rename(&target.editor, window, cx);
        let now = self.sent_text(&target.path, cx);
        let shown = self.active_editor() == Some(&target.editor);
        if let Err(why) = opens(newest, free, ended(target.text, now, shown)) {
            self.tell_rename_ended(why, cx);
            return;
        }
        let document = target.editor.read(cx).document.clone();
        let enc = self
            .running(target.server)
            .map(|server| self.encoding_of(server))
            .unwrap_or_default();
        let name = prepared(answer, &document.read(cx).buffer, target.caret, enc);
        let Some((chars, name)) = name else {
            let nothing = Some("Nothing to rename here".into());
            self.notify(Level::Info, "Rename", nothing, cx);
            return;
        };

        self.end_rename(Why::Left, cx);
        // One in another window ends.
        let before = cx.try_global::<OpenRename>().and_then(|r| r.0.upgrade());
        if let Some(before) = before.filter(|b| *b != target.editor) {
            before.update(cx, |e, cx| e.leave_rename(cx));
        }
        cx.set_global(OpenRename(target.editor.downgrade()));
        // The answer may come once one of these is open.
        self.jump_to = None;
        self.goto = None;
        self.prompt = None;
        self.smart.list = None;

        let handle = target.editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let preselect = Self::settings(cx).rename_select_on_rename();
        target.editor.update(cx, |e, cx| {
            e.start_rename(chars.clone(), preselect, window, cx)
        });
        let subscriptions = [
            cx.subscribe(&document, |this, _, _: &DocumentEvent, cx| {
                this.check_rename(cx)
            }),
            // What else it depends on tells the workspace's own observers:
            // the tabs, the splits and the servers.
            cx.observe_self(Self::check_rename),
        ];
        self.smart.rename.open = Some(Open {
            target,
            document,
            name,
            _subscriptions: subscriptions,
        });
        self.request_rename_entries(chars, cx);
        if let Some(held) = held.filter(|h| !h.typed.is_empty() || h.enter) {
            let editor = self
                .smart
                .rename
                .open
                .as_ref()
                .map(|o| o.target.editor.clone());
            if let Some(editor) = editor {
                editor.update(cx, |e, cx| {
                    e.type_into_rename(&held.typed, held.enter, window, cx)
                });
            }
        }
        cx.notify();
    }

    /// From F2 to the answer, the keys typed in `editor` are held
    /// ([`Held`]), for [`RENAME_WAIT`] at most.
    fn hold_keys(&mut self, number: u64, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let workspace = cx.weak_entity();
        let handle = self.window;
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            let held = workspace
                .update(cx, |this, cx| {
                    this.held_keystroke(&event.keystroke, window, cx)
                })
                .unwrap_or(false);
            if held {
                cx.stop_propagation();
            }
        });
        let bound = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RENAME_WAIT).await;
            let _ = this.update(cx, |this, cx| this.rename_wait_over(number, cx));
        });
        self.smart.rename.held = Some(Held {
            number,
            editor: editor.downgrade(),
            typed: String::new(),
            enter: false,
            _keys: keys,
            _bound: bound,
        });
    }

    /// A key while the rename waits: held when its editor has the focus
    /// (`true`); with the focus gone the wait ends and keys go on as usual.
    fn held_keystroke(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(held) = self.smart.rename.held.as_mut() else {
            return false;
        };
        let focused = held
            .editor
            .upgrade()
            .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window));
        if !focused {
            self.smart.rename.held = None;
            return false;
        }
        if !hold(&mut held.typed, &mut held.enter, held_key(keystroke)) {
            // Escape: its answer opens nothing.
            self.smart.rename.held = None;
            self.smart.rename.asked += 1;
        }
        true
    }

    /// The server has not answered within [`RENAME_WAIT`]: the rename is
    /// given up (a late answer opens nothing), what was held dropped.
    fn rename_wait_over(&mut self, number: u64, cx: &mut Context<Self>) {
        if self
            .smart
            .rename
            .held
            .take_if(|h| h.number == number)
            .is_none()
        {
            return;
        }
        if self.smart.rename.asked == number {
            self.smart.rename.asked += 1;
        }
        let message = "Not renamed: the language server did not answer in time";
        self.notify(Level::Info, "Rename", Some(message.into()), cx);
    }

    /// What the editor of the running rename says.
    pub(super) fn on_rename_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: RenameEvent,
        cx: &mut Context<Self>,
    ) {
        let open = &self.smart.rename.open;
        if open
            .as_ref()
            .is_none_or(|open| open.target.editor != *editor)
        {
            return;
        }
        match event {
            RenameEvent::Confirm => self.confirm_rename(cx),
            RenameEvent::Ended => self.end_rename(Why::Left, cx),
            // Fleet opens its Settings tab (`rename-pill-mark-opens-settings.png`),
            // which takes the focus, so the rename ends.
            RenameEvent::OpenSettings => {
                let window = self.window;
                let workspace = cx.entity();
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        workspace
                            .update(cx, |this, cx| this.open_settings(&OpenSettings, window, cx))
                    });
                });
            }
        }
    }

    /// Ends the rename once it cannot be done any more.
    fn check_rename(&mut self, cx: &mut Context<Self>) {
        let open = self.smart.rename.open.as_ref();
        if let Some(why) = open.and_then(|open| self.rename_ended(&open.target, cx)) {
            self.end_rename(why, cx);
        }
    }

    fn tell_rename_ended(&mut self, why: Why, cx: &mut Context<Self>) {
        if let Some(message) = why.message() {
            self.notify(Level::Info, "Rename", Some(message.into()), cx);
        }
    }

    /// Ends the rename with the text as it is, which then goes to the
    /// server.
    fn end_rename(&mut self, why: Why, cx: &mut Context<Self>) {
        let Some(open) = self.smart.rename.open.take() else {
            return;
        };
        open.target.editor.update(cx, |e, cx| e.end_rename(cx));
        self.smart_document_changed(&open.document, cx);
        self.tell_rename_ended(why, cx);
        cx.notify();
    }

    /// Enter: the old name back, so the text is the one the server has,
    /// then the rename's edit is asked for.
    fn confirm_rename(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.smart.rename.open else {
            return;
        };
        // Now, whatever events are still on their way.
        if let Some(why) = self.rename_ended(&open.target, cx) {
            return self.end_rename(why, cx);
        }
        let Some(Open {
            target,
            document,
            name,
            ..
        }) = self.smart.rename.open.take()
        else {
            return;
        };
        let typed = target.editor.update(cx, |e, cx| e.restore_rename(cx));
        // The same text as the server's: nothing is sent, its version stays.
        self.smart_document_changed(&document, cx);
        let Some(typed) = typed else {
            return self.tell_rename_ended(Why::Changed, cx);
        };
        let now = self.sent_text(&target.path, cx);
        let shown = self.active_editor() == Some(&target.editor);
        let new_name = match confirmed(&name, &typed, ended(target.text, now, shown)) {
            Ok(new_name) => new_name,
            Err(why) => return self.tell_rename_ended(why, cx),
        };
        let Some(server) = self.running(target.server) else {
            return self.tell_rename_ended(Why::NotServed, cx);
        };
        // A reply is dropped when no answer can come any more (the server
        // stopped, the file moved), and this with it.
        let (answered, answer) = futures::channel::oneshot::channel::<()>();
        cx.spawn(async move |this, cx| {
            if answer.await.is_err() {
                let _ = this.update(cx, |this, cx| {
                    let message = "Not renamed: the language server did not answer";
                    this.notify_error("Rename", message.into(), cx);
                });
            }
        })
        .detach();
        let Target {
            uri,
            position,
            asked,
            ..
        } = target;
        self.request::<Rename>(
            server,
            lsp::RenameParams {
                text_document_position: lsp::TextDocumentPositionParams {
                    text_document: lsp::TextDocumentIdentifier { uri },
                    position,
                },
                new_name,
                work_done_progress_params: no_progress(),
            },
            move |this, answer, cx| {
                let _ = answered.send(());
                match (edit_of(answer), this.running(server)) {
                    (Ok(edit), Some(server)) => {
                        // It tells the user itself when it refuses.
                        let source = Source::Answer(&asked);
                        let _ = this.apply_workspace_edit(server, &edit, source, cx);
                    }
                    (Ok(_), None) => {
                        this.notify_error("Rename", "The server has stopped".into(), cx)
                    }
                    (Err(message), _) => this.notify_error("Rename", message, cx),
                }
            },
        );
    }

    /// Asks for the symbol's occurrences in the file, to show them while
    /// its name at `chars` is being edited (the pill counts them). Without
    /// an answer none are.
    fn request_rename_entries(&mut self, chars: Range<usize>, _: &mut Context<Self>) {
        let Some(Open { target, .. }) = &self.smart.rename.open else {
            return;
        };
        let Some(server) = self.running(target.server) else {
            return;
        };
        let capabilities = self.smart.servers[server].client.capabilities();
        let provider = capabilities.and_then(|c| c.document_highlight_provider.as_ref());
        if provider.is_none_or(|p| matches!(p, lsp::OneOf::Left(false))) {
            return;
        }
        let enc = self.encoding_of(server);
        let editor = target.editor.clone();
        let number = self.smart.rename.asked;
        let params = lsp::DocumentHighlightParams {
            text_document_position_params: lsp::TextDocumentPositionParams {
                text_document: lsp::TextDocumentIdentifier {
                    uri: target.uri.clone(),
                },
                position: target.position,
            },
            work_done_progress_params: no_progress(),
            partial_result_params: Default::default(),
        };
        self.request::<DocumentHighlightRequest>(server, params, move |this, answer, cx| {
            let open = this.smart.rename.open.as_ref();
            let same = number == this.smart.rename.asked;
            let Some(open) = open.filter(|open| same && open.target.editor == editor) else {
                return;
            };
            if this.rename_ended(&open.target, cx).is_some() {
                return;
            }
            // The answer is about the text the server has, which is the one
            // the rename started on: the typed name is not in it.
            let mut servers = this.smart.servers.iter();
            let Some(synced) = servers.find_map(|s| s.open.get(&open.target.path)) else {
                return;
            };
            let found = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<Vec<lsp::DocumentHighlight>>>(v).ok())
                .flatten()
                .unwrap_or_default();
            let index = LineIndex::new(&synced.text);
            let found = found.iter().map(|h| index.range(h.range, enc)).collect();
            let others = others(found, &chars, &weep_text::Buffer::new(&synced.text));
            editor.update(cx, |e, cx| e.set_rename_entries(others, cx));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_the_server_leaves_to_weep_takes_its_hyphens() {
        let buffer = weep_text::Buffer::new("  --accent: red;\n<my-el>");
        assert_eq!(name_at(&buffer, 4), Some(2..10));
        assert_eq!(name_at(&buffer, 10), Some(2..10));
        assert_eq!(name_at(&buffer, 0), None);
        assert_eq!(name_at(&buffer, 20), Some(18..23));
        let answer = prepared(Ok(DEFAULT_BEHAVIOUR.clone()), &buffer, 4, Encoding::Utf16);
        assert_eq!(answer, Some((2..10, "--accent".to_string())));
    }
    use serde_json::json;
    use weep_text::Buffer;

    const THEN: Sent = Sent {
        opened: 3,
        version: 7,
        current: true,
    };

    #[test]
    fn it_ends_with_any_other_text_or_run_of_the_server() {
        assert_eq!(ended(THEN, Some(THEN), true), None);
        // An edit that is sent, or one that is not yet; typed and undone
        // is another version too.
        let sent = Sent { version: 9, ..THEN };
        let unsent = Sent {
            current: false,
            ..THEN
        };
        for now in [sent, unsent] {
            assert_eq!(ended(THEN, Some(now), true), Some(Why::Changed));
        }
        // Opened again (by another server, under another path), or gone.
        let reopened = Sent {
            opened: 8,
            version: 8,
            ..THEN
        };
        for now in [Some(reopened), None] {
            assert_eq!(ended(THEN, now, true), Some(Why::NotServed));
        }
        // It must have started with the text the server had.
        assert_eq!(ended(unsent, Some(unsent), true), Some(Why::Changed));
    }

    #[test]
    fn it_ends_quietly_when_its_editor_is_hidden() {
        for now in [Some(THEN), None] {
            assert_eq!(ended(THEN, now, false), Some(Why::Hidden));
        }
        for (why, told) in [
            (Why::Left, false),
            (Why::Hidden, false),
            (Why::Changed, true),
            (Why::NotServed, true),
        ] {
            assert_eq!(why.message().is_some(), told, "{why:?}");
        }
    }

    #[test]
    fn only_the_last_answer_opens_and_never_over_something_else() {
        assert_eq!(opens(true, true, None), Ok(()));
        for (newest, free) in [(false, true), (true, false), (false, false)] {
            for now in [None, Some(Why::Changed)] {
                assert_eq!(opens(newest, free, now), Err(Why::Left));
            }
        }
        for why in [Why::Hidden, Why::Changed, Why::NotServed] {
            assert_eq!(opens(true, true, Some(why)), Err(why));
        }
    }

    #[test]
    fn enter_needs_a_new_name_and_the_same_text() {
        assert_eq!(confirmed("old", "new", None), Ok("new".to_string()));
        assert_eq!(confirmed("old", " größe ", None), Ok("größe".to_string()));
        for typed in ["", "  ", "old", " old "] {
            assert_eq!(confirmed("old", typed, None), Err(Why::Left));
        }
        for why in [Why::Hidden, Why::Changed, Why::NotServed] {
            assert_eq!(confirmed("old", "new", Some(why)), Err(why));
            assert_eq!(confirmed("old", "", Some(why)), Err(why));
        }
    }

    fn prepare(answer: Value, enc: Encoding) -> Option<(Range<usize>, String)> {
        let buffer = Buffer::new("a\n😀 größe + 1\n");
        prepared(Ok(answer), &buffer, 6, enc)
    }

    fn range(from: (u32, u32), to: (u32, u32)) -> Value {
        json!({
            "start": {"line": from.0, "character": from.1},
            "end": {"line": to.0, "character": to.1},
        })
    }

    #[test]
    fn the_name_comes_from_the_servers_answer() {
        let name = || Some((4..9, "größe".to_string()));
        let utf16 = range((1, 3), (1, 8));
        assert_eq!(prepare(utf16.clone(), Encoding::Utf16), name());
        let utf8 = range((1, 5), (1, 12));
        assert_eq!(prepare(utf8, Encoding::Utf8), name());
        let placeholder = json!({"range": utf16, "placeholder": "gross"});
        assert_eq!(
            prepare(placeholder, Encoding::Utf16),
            Some((4..9, "gross".to_string()))
        );
        let word = |default| prepare(json!({ "defaultBehavior": default }), Encoding::Utf16);
        assert_eq!(word(true), name());
        assert_eq!(word(false), None);
    }

    #[test]
    fn without_a_name_on_one_line_nothing_opens() {
        for answer in [
            Value::Null,
            json!("?"),
            range((1, 3), (1, 3)),
            range((1, 2), (1, 3)),
            range((0, 0), (1, 8)),
            json!({"range": range((1, 3), (1, 8)), "placeholder": ""}),
            json!({"range": range((1, 3), (1, 8)), "placeholder": "a\nb"}),
        ] {
            assert_eq!(prepare(answer.clone(), Encoding::Utf16), None, "{answer}");
        }
        let error = Err(ResponseError::new(-32602, "No references found"));
        let buffer = Buffer::new("a");
        assert_eq!(prepared(error, &buffer, 0, Encoding::Utf16), None);
        // No word at the caret either.
        let word = Ok(json!({"defaultBehavior": true}));
        let buffer = Buffer::new(" + ");
        assert_eq!(prepared(word, &buffer, 1, Encoding::Utf16), None);
    }

    #[test]
    fn while_held_only_what_the_server_has_counts() {
        // The typed name is in the buffer and not sent: still the same.
        let typed = Sent {
            current: false,
            ..THEN
        };
        assert_eq!(held_ended(THEN, Some(typed), true), None);
        // Something else was sent, or the server is another.
        let sent = Sent { version: 9, ..THEN };
        assert_eq!(held_ended(THEN, Some(sent), true), Some(Why::Changed));
        let reopened = Sent {
            opened: 8,
            version: 8,
            ..THEN
        };
        assert_eq!(held_ended(THEN, Some(reopened), true), Some(Why::NotServed));
        assert_eq!(held_ended(THEN, None, true), Some(Why::NotServed));
        assert_eq!(held_ended(THEN, Some(THEN), false), Some(Why::Hidden));
    }

    #[test]
    fn only_the_servers_occurrences_of_the_name_are_shown() {
        // Two are found, out of order and one of them twice. The others of
        // the same text (another symbol, a comment) are not.
        let buffer = Buffer::new("x = x + x; xy // x");
        let found = vec![8..9, 0..1, 4..5, 8..9];
        assert_eq!(others(found, &(4..5), &buffer), [0..1, 8..9]);
        // Nor what the server marks that is not the name.
        assert!(others(vec![11..13, 2..3, 3..6], &(4..5), &buffer).is_empty());
        assert!(others(Vec::new(), &(4..5), &buffer).is_empty());
    }

    #[test]
    fn a_rename_that_fails_says_why() {
        let edit = edit_of(Ok(json!({"changes": {}})));
        assert!(edit.is_ok_and(|e| e.changes.is_some()));
        let refused = edit_of(Err(ResponseError::new(-32602, "Invalid name")));
        assert_eq!(refused.unwrap_err(), "Invalid name");
        assert!(edit_of(Ok(Value::Null)).is_err());
        assert!(edit_of(Ok(json!("?"))).is_err());
    }

    fn stroke(key: &str, key_char: Option<&str>, mods: gpui::Modifiers) -> Keystroke {
        Keystroke {
            modifiers: mods,
            key: key.into(),
            key_char: key_char.map(Into::into),
        }
    }

    #[test]
    fn keys_typed_before_the_rename_opens_are_held_for_its_name() {
        let none = gpui::Modifiers::default();
        let shift = gpui::Modifiers::shift();
        let ctrl = gpui::Modifiers::control();
        assert_eq!(
            held_key(&stroke("a", Some("a"), none)),
            HeldKey::Text("a".into())
        );
        assert_eq!(
            held_key(&stroke("a", Some("A"), shift)),
            HeldKey::Text("A".into())
        );
        assert_eq!(
            held_key(&stroke("space", Some(" "), none)),
            HeldKey::Text(" ".into())
        );
        assert_eq!(held_key(&stroke("enter", None, none)), HeldKey::Enter);
        assert_eq!(held_key(&stroke("backspace", None, none)), HeldKey::Erase);
        assert_eq!(held_key(&stroke("escape", None, none)), HeldKey::Escape);
        // Ctrl+A (the walk: it selected the whole file) and the caret keys
        // move nothing under the rename about to open.
        assert_eq!(held_key(&stroke("a", None, ctrl)), HeldKey::Other);
        assert_eq!(held_key(&stroke("left", None, none)), HeldKey::Other);
        assert_eq!(held_key(&stroke("tab", Some("\t"), none)), HeldKey::Other);
        assert_eq!(held_key(&stroke("enter", None, shift)), HeldKey::Other);

        let (mut typed, mut enter) = (String::new(), false);
        for key in ["N", "e", "x"] {
            assert!(hold(&mut typed, &mut enter, HeldKey::Text(key.into())));
        }
        assert!(hold(&mut typed, &mut enter, HeldKey::Erase));
        assert!(hold(&mut typed, &mut enter, HeldKey::Other));
        assert!(hold(&mut typed, &mut enter, HeldKey::Text("w".into())));
        assert!(hold(&mut typed, &mut enter, HeldKey::Enter));
        // After Enter the name is complete.
        assert!(hold(&mut typed, &mut enter, HeldKey::Text("z".into())));
        assert_eq!((typed.as_str(), enter), ("New", true));
        assert!(!hold(&mut typed, &mut enter, HeldKey::Escape));
        let (mut typed, mut enter) = (String::new(), false);
        assert!(hold(&mut typed, &mut enter, HeldKey::Erase));
        assert_eq!(typed, "");
    }
}
