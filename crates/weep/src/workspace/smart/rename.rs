//! `rename` (F2 in an editor): the server says what can be renamed, a field
//! over the name takes the new one (`editor/rename.rs`), and Enter asks for
//! the edit, which `apply_workspace_edit` checks and applies as any other.
//!
//! The edit is only good for the text the server had when `prepareRename`
//! was asked, so the buffer stays as it is until the edit is applied: the
//! new name is the field's alone, and nothing saves, undoes or sends it.
//! The field goes as soon as the file's text or its server is another than
//! then ([`ended`]). That is on top of the checks of the edit itself
//! (`weep_lsp::stale`), which still has the moment `prepareRename` was
//! asked at.

use super::*;
use crate::editor::name_edit::NameEdit;
use crate::editor::rename::{RenameEvent, RenameField};
use futures::channel::oneshot;
use gpui::{Global, Subscription, WeakEntity};
use weep_lsp::lsp_types::request::DocumentHighlightRequest;

#[derive(Default)]
pub(super) struct State {
    /// How often `rename` was asked for: only the last answer opens it.
    asked: u64,
    open: Option<Open>,
}

/// What a rename is of: a position in a text its server has.
struct Target {
    editor: Entity<EditorView>,
    path: PathBuf,
    uri: lsp::Url,
    language: Language,
    position: lsp::Position,
    /// The caret's char offset, which `position` is.
    caret: usize,
    /// The text `position` is in, and when `prepareRename` was sent: the
    /// rename's edit must be for the same.
    text: Sent,
    asked: Moment,
}

/// The rename whose field is open.
struct Open {
    target: Target,
    /// The name as it is.
    name: String,
    field: Entity<RenameField>,
    _subscriptions: [Subscription; 3],
}

/// The field open in any of the windows: there is only one.
struct OpenField(WeakEntity<RenameField>);

impl Global for OpenField {}

/// Why a rename ends without being done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// Escape, a name that is empty or as it was, a click elsewhere, the
    /// focus gone, or another rename.
    Left,
    /// Its editor is not the active one (another tab or split, or closed).
    Hidden,
    /// The text changed: an edit, a reload, a save that formats.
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

/// Whether the answer to `prepareRename` opens the field: only the last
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
            let word = weep_text::analysis::identifier_at(buffer, caret);
            let chars = word.filter(|_| default_behavior)?;
            (chars.clone(), buffer.slice(chars))
        }
    };
    let one_line = |text: &str| !text.trim().is_empty() && !text.contains(['\n', '\r']);
    (one_line(&buffer.slice(chars.clone())) && one_line(&name)).then_some((chars, name))
}

/// The char in the name that the field's caret starts at, when the name is
/// not preselected: where the editor's is, else the name's end.
fn caret_in(name: &Range<usize>, caret: usize, text: &str) -> usize {
    let len = text.chars().count();
    if len == name.len() && (name.start..=name.end).contains(&caret) {
        caret - name.start
    } else {
        len
    }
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
        ended(
            target.text,
            now,
            self.active_editor() == Some(&target.editor),
        )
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
        // The position must be in the text the server has: an edit's event
        // may still be on its way.
        let document = editor.read(cx).document.clone();
        self.smart_document_changed(&document, cx);
        let located = self.locate(&editor, None, cx);
        let language = editor.read(cx).language(cx);
        let (Some(located), Some(language)) = (located, language) else {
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
            language,
            position: located.position,
            text,
            asked: self.smart.versions.moment(),
        };
        self.smart.rename.asked += 1;
        let number = self.smart.rename.asked;
        self.request::<PrepareRenameRequest>(
            located.server,
            lsp::TextDocumentPositionParams {
                text_document: lsp::TextDocumentIdentifier { uri: located.uri },
                position: located.position,
            },
            move |this, answer, cx| {
                // Once this update is over, with the window, for the focus.
                let (window, workspace) = (this.window, cx.entity());
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        workspace.update(cx, |this, cx| {
                            this.rename_prepared(number, target, answer, window, cx)
                        })
                    });
                });
            },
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

    /// The answer to `prepareRename`: opens the field, when it still can.
    fn rename_prepared(
        &mut self,
        number: u64,
        target: Target,
        answer: Result<Value, ResponseError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let newest = number == self.smart.rename.asked;
        let free = self.free_to_rename(&target.editor, window, cx);
        if let Err(why) = opens(newest, free, self.rename_ended(&target, cx)) {
            self.tell_rename_ended(why, cx);
            return;
        }
        let document = target.editor.read(cx).document.clone();
        let enc = self
            .server_for(target.language)
            .map(|server| self.encoding_of(server))
            .unwrap_or_default();
        let name = prepared(answer, &document.read(cx).buffer, target.caret, enc);
        let Some((chars, name)) = name else {
            let nothing = Some("Nothing to rename here".into());
            self.notify(Level::Info, "Rename", nothing, cx);
            return;
        };

        self.end_rename(Why::Left, cx);
        let preselect = Self::settings(cx).rename_select_on_rename();
        let caret = (!preselect).then(|| caret_in(&chars, target.caret, &name));
        let field = cx.new(|cx| RenameField::new(NameEdit::new(&name, caret), cx));
        // One in another window goes.
        let before = cx.try_global::<OpenField>().and_then(|f| f.0.upgrade());
        if let Some(before) = before {
            before.update(cx, |_, cx| cx.emit(RenameEvent::Left));
        }
        cx.set_global(OpenField(field.downgrade()));
        // The answer may come once one of these is open.
        self.jump_to = None;
        self.goto = None;
        self.prompt = None;
        self.smart.list = None;

        target
            .editor
            .update(cx, |e, cx| e.start_rename(field.clone(), chars.clone(), cx));
        let handle = field.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let subscriptions = [
            cx.subscribe(&field, Self::on_rename_event),
            cx.subscribe(&document, |this, _, _: &DocumentEvent, cx| {
                this.check_rename(cx)
            }),
            // What else it depends on tells the workspace's own observers:
            // the tabs, the splits and the servers.
            cx.observe_self(Self::check_rename),
        ];
        self.smart.rename.open = Some(Open {
            target,
            name,
            field,
            _subscriptions: subscriptions,
        });
        self.request_rename_entries(chars, cx);
        cx.notify();
    }

    fn on_rename_event(
        &mut self,
        field: Entity<RenameField>,
        event: &RenameEvent,
        cx: &mut Context<Self>,
    ) {
        let open = &self.smart.rename.open;
        if open.as_ref().is_none_or(|open| open.field != field) {
            return;
        }
        match event {
            RenameEvent::Edited => {}
            RenameEvent::Confirm => self.confirm_rename(cx),
            RenameEvent::Cancel | RenameEvent::Left => self.end_rename(Why::Left, cx),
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

    /// Takes the field away, with the name typed in it.
    fn end_rename(&mut self, why: Why, cx: &mut Context<Self>) {
        if let Some(open) = self.close_rename(cx) {
            drop(open);
            self.tell_rename_ended(why, cx);
        }
    }

    /// Takes the field away. The focus goes back, if the field still has
    /// it: what a click or a key moved it to keeps it.
    fn close_rename(&mut self, cx: &mut Context<Self>) -> Option<Open> {
        let open = self.smart.rename.open.take()?;
        open.target.editor.update(cx, |e, cx| e.end_rename(cx));
        let from = open.field.read(cx).focus_handle(cx);
        let to = self.active_focus_handle(cx);
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                if from.is_focused(window) {
                    to.focus(window, cx);
                }
            });
        });
        cx.notify();
        Some(open)
    }

    /// Enter: asks for the rename's edit, for the text as it was all along.
    fn confirm_rename(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.smart.rename.open else {
            return;
        };
        // Now, whatever events are still on their way.
        let ended = self.rename_ended(&open.target, cx);
        let new_name = match confirmed(&open.name, open.field.read(cx).text(), ended) {
            Ok(new_name) => new_name,
            Err(why) => return self.end_rename(why, cx),
        };
        let Some(Open { target, .. }) = self.close_rename(cx) else {
            return;
        };
        let Some(server) = self.server_for(target.language) else {
            return self.tell_rename_ended(Why::NotServed, cx);
        };
        // A reply is dropped when no answer can come any more (the server
        // stopped, the file moved), and this with it.
        let (answered, answer) = oneshot::channel::<()>();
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
            language,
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
                // Another server's exit may have moved this one.
                match (edit_of(answer), this.server_for(language)) {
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
    /// its name at `chars` is being edited. Without an answer none are.
    fn request_rename_entries(&mut self, chars: Range<usize>, _: &mut Context<Self>) {
        let Some(Open { target, field, .. }) = &self.smart.rename.open else {
            return;
        };
        let Some(server) = self.server_for(target.language) else {
            return;
        };
        let capabilities = self.smart.servers[server].client.capabilities();
        let provider = capabilities.and_then(|c| c.document_highlight_provider.as_ref());
        if provider.is_none_or(|p| matches!(p, lsp::OneOf::Left(false))) {
            return;
        }
        let enc = self.encoding_of(server);
        let field = field.clone();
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
            let Some(open) = open.filter(|open| open.field == field) else {
                return;
            };
            if this.rename_ended(&open.target, cx).is_some() {
                return;
            }
            let found = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<Vec<lsp::DocumentHighlight>>>(v).ok())
                .flatten()
                .unwrap_or_default();
            open.target.editor.update(cx, |e, cx| {
                let buffer = &e.document.read(cx).buffer;
                let text = buffer.text();
                let index = LineIndex::new(&text);
                let found = found.iter().map(|h| index.range(h.range, enc)).collect();
                let others = others(found, &chars, buffer);
                e.set_rename_entries(&field, others, cx);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn the_caret_stays_where_it_is_in_the_name() {
        assert_eq!(caret_in(&(4..9), 6, "größe"), 2);
        assert_eq!(caret_in(&(4..9), 4, "größe"), 0);
        assert_eq!(caret_in(&(4..9), 9, "größe"), 5);
        assert_eq!(caret_in(&(4..9), 2, "größe"), 5);
        // A placeholder that is not the text.
        assert_eq!(caret_in(&(4..9), 6, "gross_"), 6);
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
}
