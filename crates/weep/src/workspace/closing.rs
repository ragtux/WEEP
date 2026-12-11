//! Closing tabs and windows and quitting, with unsaved changes: which edits
//! would be lost, the dialog that asks about them (one for all windows when
//! quitting), and what keeps from writing while it is open (autosave, and a
//! save waiting for the server's formatting). The decisions are plain
//! functions; the workspaces, and the app across its windows
//! ([`OpenWindows`]), carry them out. A quit also stops the runs, those of
//! windows closed before it too: closing a window leaves its runs going.
//! Its terminals close with it, as its workspace is let go of; a program
//! that ignores its terminal closing can run on.
//!
//! macOS: the Dock's Quit ends the app without asking, and unsaved edits
//! are lost: gpui only hears that the app will end, and cannot refuse it
//! (its app delegate has no `applicationShouldTerminate:`). Nothing in it
//! tells a logout apart either. Read in gpui's source, not tried.

use super::*;
use crate::dialog::DialogButton;
use crate::start_page::{session_after, SessionChange};
// `super::*` brings in the `Copy` action.
use gpui::{Global, WeakEntity, WindowId};
use std::marker::Copy;
use weep_run::LeftRuns;

/// One open tab: its view, the document it shows, and whether that has
/// unsaved edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OpenTab<Id> {
    tab: Id,
    document: Option<Id>,
    dirty: bool,
}

/// The documents whose unsaved edits go when `tabs` close: the dirty ones
/// no other tab shows, in tab order.
fn would_lose<Id: Copy + PartialEq>(open: &[OpenTab<Id>], tabs: &[Id]) -> Vec<Id> {
    let mut lost = Vec::new();
    for tab in open.iter().filter(|t| t.dirty && tabs.contains(&t.tab)) {
        let Some(document) = tab.document else {
            continue;
        };
        let elsewhere = open
            .iter()
            .any(|t| t.document == tab.document && !tabs.contains(&t.tab));
        if !elsewhere && !lost.contains(&document) {
            lost.push(document);
        }
    }
    lost
}

/// Tabs the user asked to close, and the documents the dialog asks about.
/// Both are kept by identity: the tabs may move or go before the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Close<Id> {
    tabs: Vec<Id>,
    asked: Vec<Id>,
}

impl<Id: Copy + PartialEq> Close<Id> {
    fn new(open: &[OpenTab<Id>], tabs: Vec<Id>) -> Close<Id> {
        let asked = would_lose(open, &tabs);
        Close { tabs, asked }
    }

    /// What Save (All) writes, by the tabs open when the answer arrives:
    /// the dirty documents asked about, also when another tab shows them
    /// now, and any other whose edits the close would lose by now.
    fn to_save(&self, open: &[OpenTab<Id>]) -> Vec<Id> {
        let lost = would_lose(open, &self.tabs);
        let mut out = Vec::new();
        for tab in open.iter().filter(|t| t.dirty) {
            if let Some(d) = tab.document {
                if (self.asked.contains(&d) || lost.contains(&d)) && !out.contains(&d) {
                    out.push(d);
                }
            }
        }
        out
    }

    /// The tabs that still close once the answer was carried out (for Save,
    /// after every file was written): the ones still open, except those of
    /// documents not asked about whose edits would go.
    fn to_close(&self, open: &[OpenTab<Id>]) -> Vec<Id> {
        let mut kept = would_lose(open, &self.tabs);
        kept.retain(|d| !self.asked.contains(d));
        self.tabs
            .iter()
            .copied()
            .filter(|id| {
                open.iter()
                    .find(|t| t.tab == *id)
                    .is_some_and(|t| !t.document.is_some_and(|d| kept.contains(&d)))
            })
            .collect()
    }
}

/// What to do when the formatting for a save arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FormatReply {
    Save,
    /// A dialog asks about the document: the save is owed.
    Owed,
    /// No tab shows the document any more, or its edits were discarded.
    Drop,
}

/// What keeps autosave and late formatting from writing a window's
/// documents: the "Save changes before closing?" dialogs that ask about
/// them, which nothing writes but the answer and an explicit save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Unwritten<Id> {
    /// What the window's own dialog asks about.
    dialog: Vec<Id>,
    /// What the quit dialog asks about, whichever window shows it.
    quit: Vec<Id>,
    /// Those with a save that came due meanwhile (its formatting arrived).
    owed: Vec<Id>,
    /// Discarded by Don't Save on quit or on closing the window, with the
    /// text's version: nothing writes them on the way out. An edit makes a
    /// new version, and with it the mark no longer counts, should the
    /// window still be open.
    discarded: Vec<(Id, u64)>,
}

/// Documents no dialog asks about any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Released<Id> {
    /// Autosave applies to these again.
    documents: Vec<Id>,
    /// These are written now.
    owed: Vec<Id>,
}

impl<Id> Default for Unwritten<Id> {
    fn default() -> Self {
        Unwritten {
            dialog: Vec::new(),
            quit: Vec::new(),
            owed: Vec::new(),
            discarded: Vec::new(),
        }
    }
}

impl<Id: Copy + PartialEq> Unwritten<Id> {
    fn held(&self, document: Id) -> bool {
        self.dialog.contains(&document) || self.quit.contains(&document)
    }

    /// The window's dialog opens and asks about `documents` (none for any
    /// other dialog). One it replaces counts as cancelled; what both ask
    /// about stays held, its owed saves too.
    pub(super) fn dialog_opens(&mut self, documents: Vec<Id>) -> Released<Id> {
        let replaced = std::mem::replace(&mut self.dialog, documents);
        self.release(replaced, true)
    }

    /// The window's dialog was answered. Its documents, for
    /// [`Unwritten::release`] once the answer was carried out.
    pub(super) fn dialog_closes(&mut self) -> Vec<Id> {
        std::mem::take(&mut self.dialog)
    }

    /// `dialog_opens` for the quit dialog.
    fn quit_opens(&mut self, documents: Vec<Id>) -> Released<Id> {
        let replaced = std::mem::replace(&mut self.quit, documents);
        self.release(replaced, true)
    }

    /// `dialog_closes` for the quit dialog.
    fn quit_closes(&mut self) -> Vec<Id> {
        std::mem::take(&mut self.quit)
    }

    /// A dialog that asked about `documents` is gone. An answer other than
    /// Cancel clears their owed saves. Those that no other dialog asks
    /// about are let go.
    pub(super) fn release(&mut self, documents: Vec<Id>, cancelled: bool) -> Released<Id> {
        if !cancelled {
            self.owed.retain(|d| !documents.contains(d));
        }
        let mut documents = documents;
        documents.retain(|d| !self.held(*d));
        let owed = |d: &Id| documents.contains(d);
        let due = self.owed.iter().copied().filter(owed).collect();
        self.owed.retain(|d| !owed(d));
        Released {
            documents,
            owed: due,
        }
    }

    fn discard(&mut self, documents: Vec<(Id, u64)>) {
        for (document, _) in &documents {
            self.save_asked(*document);
        }
        self.discarded.extend(documents);
    }

    /// An explicit save of `document` is always carried out.
    pub(super) fn save_asked(&mut self, document: Id) {
        self.discarded.retain(|(d, _)| *d != document);
    }

    /// Save or Don't Save was chosen for `documents`: no save is owed.
    fn answered(&mut self, documents: &[Id]) {
        self.owed.retain(|d| !documents.contains(d));
    }

    /// `document` was saved through another window's document.
    fn saved(&mut self, document: Id) {
        self.answered(&[document]);
        self.save_asked(document);
    }

    fn is_discarded(&self, document: Id, version: u64) -> bool {
        self.discarded.contains(&(document, version))
    }

    /// Whether autosave writes `document`, whose text is at `version`.
    fn autosaves(&self, document: Id, version: u64) -> bool {
        !self.held(document) && !self.is_discarded(document, version)
    }

    /// Decides what a save's formatting does when it arrives, and notes the
    /// save that is owed. `shown` says whether any tab shows `document`.
    fn format_reply(&mut self, document: Id, version: u64, shown: bool) -> FormatReply {
        if !shown || self.is_discarded(document, version) {
            return FormatReply::Drop;
        }
        if !self.held(document) {
            return FormatReply::Save;
        }
        if !self.owed.contains(&document) {
            self.owed.push(document);
        }
        FormatReply::Owed
    }
}

/// What a window's open dialog asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asking {
    /// Whether to save before closing the window.
    Close,
    /// Whether to save before quitting, for every window.
    Quit,
    /// Anything else (tabs to close, a big file).
    Other,
}

/// What a request to close a window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseRequest {
    Close,
    Ask,
    /// The question is already there.
    Nothing,
}

fn close_request(unsaved: bool, asking: Option<Asking>) -> CloseRequest {
    match (asking, unsaved) {
        (Some(Asking::Close), _) => CloseRequest::Nothing,
        (_, true) => CloseRequest::Ask,
        (_, false) => CloseRequest::Close,
    }
}

/// What a request to quit does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuitRequest<Window> {
    Quit,
    /// Ask about the unsaved documents in this window.
    Ask(Window),
    /// Ask `warn.before.quitting`'s question in this window.
    Warn(Window),
    /// The question is there already; its window comes to the front.
    Show(Window),
    Nothing,
}

/// `asked`: the window showing the quit dialog. `from`: the one Quit was
/// used in. `open`: every window in order; `active`: the one in front.
fn quit_request<Window: Copy + PartialEq>(
    asked: Option<Window>,
    from: Option<Window>,
    active: Option<Window>,
    open: &[Window],
    unsaved: bool,
    warn: bool,
) -> QuitRequest<Window> {
    if let Some(asked) = asked.filter(|w| open.contains(w)) {
        return if from == Some(asked) {
            QuitRequest::Nothing
        } else {
            QuitRequest::Show(asked)
        };
    }
    let is_open = |w: &Window| open.contains(w);
    let host = from
        .filter(is_open)
        .or(active.filter(is_open))
        .or(open.first().copied());
    match host {
        Some(host) if unsaved => QuitRequest::Ask(host),
        Some(host) if warn => QuitRequest::Warn(host),
        _ => QuitRequest::Quit,
    }
}

/// How Save All writes one file.
#[derive(Clone, Debug, PartialEq, Eq)]
enum FileSave<Id> {
    /// Write the first document; the others hold the same unsaved text of
    /// the same file and take over what was written.
    Write(Id, Vec<Id>),
    /// These hold different unsaved text of one file: none is written.
    Differ(Vec<Id>),
}

/// Save All of `targets`. `unsaved` is every unsaved document of every
/// window with its file's canonical path (none when untitled): documents
/// for one file are written once when their texts are the `same`, and not
/// at all when they differ, so none overwrites another.
fn save_plan<Id: Copy + PartialEq>(
    unsaved: &[(Id, Option<PathBuf>)],
    targets: &[Id],
    same: impl Fn(Id, Id) -> bool,
) -> Vec<FileSave<Id>> {
    let mut plan: Vec<FileSave<Id>> = Vec::new();
    let mut done: Vec<Id> = Vec::new();
    for (first, file) in unsaved.iter().filter(|(d, _)| targets.contains(d)) {
        if done.contains(first) {
            continue;
        }
        let others: Vec<Id> = unsaved
            .iter()
            .filter(|(d, other)| d != first && file.is_some() && other == file)
            .map(|(d, _)| *d)
            .collect();
        done.push(*first);
        done.extend(&others);
        plan.push(if others.iter().all(|d| same(*first, *d)) {
            FileSave::Write(*first, others)
        } else {
            FileSave::Differ(std::iter::once(*first).chain(others).collect())
        });
    }
    plan
}

/// `path` with its links resolved; for a file that is not there, those of
/// its folder.
fn canonical(path: &Path) -> PathBuf {
    path.canonicalize()
        .or_else(|_| {
            let name = path.file_name().unwrap_or_default();
            let folder = path.parent().unwrap_or(path);
            folder.canonicalize().map(|folder| folder.join(name))
        })
        .unwrap_or_else(|_| path.to_path_buf())
}

/// The dialog's answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Save,
    Discard,
}

impl Workspace {
    fn open_tabs(&self, cx: &App) -> Vec<OpenTab<EntityId>> {
        self.every_tab()
            .map(|tab| OpenTab {
                tab: tab.id(),
                document: tab.editor().map(|e| e.read(cx).document.entity_id()),
                dirty: tab.is_dirty(cx),
            })
            .collect()
    }

    pub(super) fn tab_place(&self, id: EntityId) -> Option<(usize, usize)> {
        self.panes
            .iter()
            .enumerate()
            .find_map(|(p, pane)| Some((p, pane.tabs.iter().position(|t| t.id() == id)?)))
    }

    /// Closes `tabs` in order, asking once first when that would lose
    /// unsaved edits. Every way the user closes tabs comes through here.
    pub(super) fn close_tabs(
        &mut self,
        tabs: Vec<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let close = Close::new(&self.open_tabs(cx), tabs);
        if close.asked.is_empty() {
            for id in close.tabs {
                if let Some((p, ix)) = self.tab_place(id) {
                    self.remove_tab(p, ix, cx);
                    self.focus_editor_now(window, cx);
                    self.after_activate(cx);
                } else {
                    // An editor tab dropped on a panel.
                    self.remove_docked(id, cx);
                }
            }
            return;
        }
        let (message, save) = match close.tabs.as_slice() {
            [tab] => {
                let title = self
                    .every_tab()
                    .find(|t| t.id() == *tab)
                    .map(|t| t.title(cx))
                    .unwrap_or_default();
                (format!("{title} has unsaved changes."), "Save")
            }
            _ => (SOME_UNSAVED.into(), "Save All"),
        };
        self.confirm_unsaved(
            Asking::Other,
            message,
            save,
            close.asked.clone(),
            cx,
            move |this, answer, cx| {
                if answer == Answer::Save {
                    let documents = close.to_save(&this.open_tabs(cx));
                    if !this.save_documents(&documents, cx) {
                        return;
                    }
                }
                for id in close.to_close(&this.open_tabs(cx)) {
                    if let Some((p, ix)) = this.tab_place(id) {
                        this.remove_tab(p, ix, cx);
                    } else {
                        this.remove_docked(id, cx);
                    }
                }
                this.after_activate(cx);
            },
        );
    }

    /// The window's close button (or Alt+F4, or the desktop) asks whether
    /// it may close. Nothing is shown from here: gpui may be in the middle
    /// of an event (on X11 it would panic), so the question comes after it.
    pub(super) fn should_close(&mut self, cx: &mut Context<Self>) -> bool {
        match close_request(self.has_unsaved(cx), self.asking) {
            // The databases pack: a transaction is open, and closing rolls
            // it back (`workspace/console.rs` asks).
            // The same for a result grid's pending changes
            // (`workspace/grid_edits.rs`).
            CloseRequest::Close if self.transactions_hold(cx) || self.grid_edits_hold(cx) => {
                cx.spawn(async move |this, cx| {
                    let _ = this.update(cx, |this, cx| this.request_close(cx));
                })
                .detach();
                false
            }
            CloseRequest::Close => true,
            CloseRequest::Nothing => false,
            CloseRequest::Ask => {
                cx.spawn(async move |this, cx| {
                    let _ = this.update(cx, |this, cx| this.request_close(cx));
                })
                .detach();
                false
            }
        }
    }

    /// Closes this window, asking first about its unsaved documents.
    pub(super) fn request_close(&mut self, cx: &mut Context<Self>) {
        // An open transaction is asked about first (in the place of any
        // dialog that is up, as the unsaved question takes it); a yes comes
        // back here.
        if self.ask_about_transactions(cx, |this, cx| this.request_close(cx))
            || self.ask_about_grid_edits(cx, |this, cx| this.request_close(cx))
        {
            return;
        }
        match close_request(self.has_unsaved(cx), self.asking) {
            CloseRequest::Close => self.close_now(cx),
            CloseRequest::Ask => self.ask_close(cx),
            CloseRequest::Nothing => {}
        }
    }

    /// `close-window`: as the close button, but `warn.before.quitting` asks
    /// when closing the last window quits the app.
    pub(super) fn close_window_command(&mut self, cx: &mut Context<Self>) {
        let request = close_request(self.has_unsaved(cx), self.asking);
        let quits = closing_last_quits(cx) && open_windows(cx).len() == 1;
        if request == CloseRequest::Close && quits && Self::settings(cx).warn_before_quitting() {
            // Once this dialog has given the focus back: the next one may
            // take it.
            self.confirm_quit(cx, |_, cx| {
                let this = cx.entity();
                cx.defer(move |cx| this.update(cx, |this, cx| this.request_close(cx)));
            });
        } else {
            self.request_close(cx);
        }
    }

    fn close_now(&self, cx: &mut Context<Self>) {
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        });
    }

    fn ask_close(&mut self, cx: &mut Context<Self>) {
        let asked = self.unsaved_documents(cx);
        let window = self.window.window_id();
        self.confirm_unsaved(
            Asking::Close,
            SOME_UNSAVED.into(),
            "Save All",
            asked.clone(),
            cx,
            // Once this window is not in the middle of an update: the
            // answer looks at the others too.
            move |_, answer, cx| cx.defer(move |cx| close_answered(window, &asked, answer, cx)),
        );
    }

    /// The question of `warn.before.quitting`.
    fn confirm_quit(
        &mut self,
        cx: &mut Context<Self>,
        on: impl FnOnce(&mut Workspace, &mut Context<Workspace>) + 'static,
    ) {
        self.confirm(
            "Quit WEEP?".into(),
            None,
            vec![
                DialogButton::primary("Quit"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            |this, choice, cx| {
                if choice == 0 {
                    on(this, cx);
                }
            },
        );
    }

    /// `quit`, used in this window.
    pub(super) fn request_quit(&mut self, cx: &mut Context<Self>) {
        let window = self.window.window_id();
        cx.defer(move |cx| quit(Some(window), cx));
    }

    fn ask_quit(&mut self, cx: &mut Context<Self>) {
        self.confirm_unsaved(
            Asking::Quit,
            SOME_UNSAVED.into(),
            "Save All",
            Vec::new(),
            cx,
            |_, answer, cx| cx.defer(move |cx| quit_answered(answer, cx)),
        );
    }

    fn unsaved_documents(&self, cx: &App) -> Vec<EntityId> {
        let unsaved = self.documents.iter().filter(|d| d.read(cx).is_dirty());
        unsaved.map(Entity::entity_id).collect()
    }

    fn has_unsaved(&self, cx: &App) -> bool {
        !self.unsaved_documents(cx).is_empty()
    }

    /// Don't Save: nothing writes these as they are now.
    fn discard(&mut self, documents: &[EntityId], cx: &App) {
        let discarded = self
            .unsaved_documents(cx)
            .into_iter()
            .filter(|d| documents.contains(d))
            .map(|d| (d, self.version_of(d, cx)))
            .collect();
        self.unwritten.discard(discarded);
    }

    /// The "Save changes before closing?" dialog, holding `documents` while
    /// it is open; `on` runs unless the user cancels.
    fn confirm_unsaved(
        &mut self,
        asking: Asking,
        message: String,
        save: &'static str,
        documents: Vec<EntityId>,
        cx: &mut Context<Self>,
        on: impl FnOnce(&mut Workspace, Answer, &mut Context<Workspace>) + 'static,
    ) {
        self.confirm_holding(
            asking,
            documents,
            "Save changes before closing?".into(),
            Some(message.into()),
            vec![
                DialogButton::primary(save),
                DialogButton::secondary("Don't Save"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |this, choice, cx| match choice {
                0 => on(this, Answer::Save, cx),
                1 => on(this, Answer::Discard, cx),
                _ => {}
            },
        );
    }

    /// No dialog asks about these any more: writes the saves that are owed,
    /// and autosave applies to them again after a fresh delay.
    pub(super) fn let_go(&mut self, released: Released<EntityId>, cx: &mut Context<Self>) {
        self.save_documents(&released.owed, cx);
        let waiting = self
            .unsaved_documents(cx)
            .iter()
            .any(|d| released.documents.contains(d));
        if waiting {
            self.schedule_autosave(cx);
        }
    }

    /// Writes the dirty ones of `documents` that a tab shows, as they are
    /// (nothing is formatted), but none over a change on disk: that takes
    /// the banner's Overwrite or a save of the file itself. Every one is
    /// tried and each failure shown; false when any of them still has
    /// unsaved edits.
    fn save_documents(&mut self, documents: &[EntityId], cx: &mut Context<Self>) -> bool {
        let mut saved = true;
        for id in documents {
            let editor = self.editor_of(*id, cx).filter(|e| e.read(cx).is_dirty(cx));
            let Some(editor) = editor else {
                continue;
            };
            let document = editor.read(cx).document.clone();
            if document.update(cx, |d, cx| d.would_overwrite(cx)) {
                saved = false;
                let path = document.read(cx).path.clone().unwrap_or_default();
                let message = format!("{} has been changed on disk", path.display());
                self.notify_error("Save failed", message, cx);
                cx.notify();
                continue;
            }
            saved &= self.write_editor(&editor, cx) && !editor.read(cx).is_dirty(cx);
        }
        saved
    }

    fn editor_of(&self, document: EntityId, cx: &App) -> Option<Entity<EditorView>> {
        let mut editors = self.every_tab();
        editors
            .find_map(|t| {
                t.editor()
                    .filter(|e| e.read(cx).document.entity_id() == document)
            })
            .cloned()
    }

    /// `autoSave`: every dirty document in a tab, but for those a dialog
    /// asks about and those changed on disk, whose banner says so; each
    /// failure is shown.
    pub(super) fn autosave(&mut self, cx: &mut Context<Self>) {
        let mut documents = self.dirty_documents(cx);
        documents.retain(|d| self.unwritten.autosaves(*d, self.version_of(*d, cx)));
        // M10: not while a name is being renamed in it (`smart/rename.rs`).
        documents.retain(|d| !self.rename_holds_document(*d, cx));
        for document in self.documents.clone() {
            let id = document.entity_id();
            if documents.contains(&id) && document.update(cx, |d, cx| d.would_overwrite(cx)) {
                documents.retain(|d| *d != id);
                cx.notify();
            }
        }
        self.save_documents(&documents, cx);
        self.autosave_unshown(cx);
    }

    /// The dirty documents no tab shows (a change reverted from the Changed
    /// Files tab), written as they are; the next prune lets them go.
    fn autosave_unshown(&mut self, cx: &mut Context<Self>) {
        let shown = self.open_tabs(cx);
        let unshown: Vec<Entity<Document>> = self
            .documents
            .iter()
            .filter(|d| d.read(cx).is_dirty())
            .filter(|d| !shown.iter().any(|t| t.document == Some(d.entity_id())))
            .cloned()
            .collect();
        if unshown.is_empty() {
            return;
        }
        let settings = Self::settings(cx).clone();
        for document in unshown {
            if document.update(cx, |d, cx| d.would_overwrite(cx)) {
                continue;
            }
            if let Err(e) = document.update(cx, |d, cx| d.save(&[], &settings, cx)) {
                self.notify_error("Save failed", format!("{e:#}"), cx);
            }
        }
        self.refresh_git(cx);
        self.files_changed(cx);
    }

    fn dirty_documents(&self, cx: &App) -> Vec<EntityId> {
        let mut documents = Vec::new();
        for tab in self.open_tabs(cx).iter().filter(|t| t.dirty) {
            if let Some(d) = tab.document.filter(|d| !documents.contains(d)) {
                documents.push(d);
            }
        }
        documents
    }

    /// The formatting for a save of `document` arrived (see [`FormatReply`]).
    pub(super) fn format_arrived(&mut self, document: EntityId, cx: &App) -> FormatReply {
        let shown = self
            .open_tabs(cx)
            .iter()
            .any(|t| t.document == Some(document));
        let version = self.version_of(document, cx);
        self.unwritten.format_reply(document, version, shown)
    }

    fn version_of(&self, document: EntityId, cx: &App) -> u64 {
        let document = self.documents.iter().find(|d| d.entity_id() == document);
        document.map_or(0, |d| d.read(cx).buffer.version())
    }
}

// ---- across the windows ------------------------------------------------------

const SOME_UNSAVED: &str = "Some files have unsaved changes.";

/// Whether closing the last workspace window now quits the app: the
/// platform's default, unless the startup page takes its place or another
/// window (a startup page) stays open (M10).
fn closing_last_quits(cx: &App) -> bool {
    use crate::start_page::{after_last, AfterLast, LAST_WINDOW_QUITS};
    let show = Workspace::settings(cx).show_empty_state_on_last_closed_window();
    let others = cx.windows().len().saturating_sub(1);
    after_last(show, others, LAST_WINDOW_QUITS) == AfterLast::Quit
}

/// The app's open windows in the order they opened, and the quit dialog.
/// A window leaves when it closes: something may keep its workspace alive.
#[derive(Default)]
struct OpenWindows {
    windows: Vec<(AnyWindowHandle, WeakEntity<Workspace>)>,
    /// Each open window's root, in the order they opened, for the session
    /// (kept here: a workspace may be in an update when another opens).
    roots: Vec<(WindowId, PathBuf)>,
    /// The window that shows the quit dialog, and what it asks about.
    quit: Option<(WindowId, Vec<EntityId>)>,
    /// The closed windows' runs, for the quit to stop.
    left_runs: LeftRuns,
    /// The session was written for good: by the last window closing into
    /// a quit, or by the quit itself (its windows' closing writes nothing).
    session_saved: bool,
    /// M10: where the last workspace window was, for the startup page.
    last_bounds: Option<gpui::Bounds<gpui::Pixels>>,
}

impl Global for OpenWindows {}

/// Watches the windows close and the app end.
pub fn init(cx: &mut App) {
    cx.set_global(OpenWindows::default());
    cx.on_window_closed(window_closed).detach();
    // Once the quit is certain: gpui calls this as the app ends, before it
    // lets go of the windows.
    cx.on_app_quit(|cx| {
        // M10: the workspaces open now are the session
        // `restoreWorkspacesOnStartup` reopens.
        save_session(SessionChange::Quit, None, cx);
        for (_, workspace) in open_windows(cx) {
            // The recent files shown since the last panel change (the
            // empty pane lists them at the next opening).
            workspace.read(cx).save_layout();
            workspace.read(cx).stop_runs(cx);
        }
        cx.global::<OpenWindows>().left_runs.stop();
        async {}
    })
    .detach();
}

/// Writes `session.json` after `change` (`start_page::session_after`) with
/// the roots of the workspace windows open; `closed`: the closed one's.
fn save_session(change: SessionChange, closed: Option<PathBuf>, cx: &mut App) {
    let windows = cx.global::<OpenWindows>();
    let open: Vec<PathBuf> = windows.roots.iter().map(|(_, r)| r.clone()).collect();
    let settled = windows.session_saved;
    if let Some((roots, settles)) = session_after(change, open, closed, settled) {
        crate::layout::Layout::save_session(&roots);
        cx.global_mut::<OpenWindows>().session_saved = settles;
    }
}

fn open_windows(cx: &App) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
    let windows = &cx.global::<OpenWindows>().windows;
    windows
        .iter()
        .filter_map(|(window, workspace)| Some((*window, workspace.upgrade()?)))
        .collect()
}

impl Workspace {
    /// A new window: counted, and asked before it closes.
    pub(super) fn window_opened(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let entry = (self.window, this.clone());
        let windows = cx.global_mut::<OpenWindows>();
        windows.windows.push(entry);
        windows
            .roots
            .push((self.window.window_id(), self.root.clone()));
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| this.should_close(cx))
                .unwrap_or(true)
        });
        crate::settings::register_workspace(&self.root, cx); // M10: its own settings
                                                             // M10: a workspace is recent from its opening (Fleet's startup page
                                                             // lists it at once), and the startup page that may replace the
                                                             // window opens where it was.
        self.save_layout();
        let id = self.window.window_id();
        // The session follows every window, so a kill reopens them.
        save_session(SessionChange::Opened, None, cx);
        cx.global_mut::<OpenWindows>().last_bounds = Some(window.bounds());
        cx.observe_window_bounds(window, move |_, window, cx| {
            if window.window_handle().window_id() == id {
                cx.global_mut::<OpenWindows>().last_bounds = Some(window.bounds());
            }
        })
        .detach();
    }

    /// Stops every run of the Run tool still going, as its Stop does (debug
    /// sessions and terminals end by themselves).
    fn stop_runs(&self, cx: &App) {
        for (_, run) in &self.runs {
            run.read(cx).stop_process();
        }
        // M9: the Tests tool's run too.
        self.rust_tools.tests.read(cx).stop_process();
    }
}

/// Whether a run tab's process is left going as its window closes (the
/// quit stops it later): yes for a configuration's own run; no for a
/// `dependsOn` step with more to start after it (`chain_pending`), which
/// only ran for what can no longer start, so it is stopped and nothing
/// after it starts. A quit stops every run and starts nothing either
/// (`RunView::stop_process`). WEEP's rule: Fleet's close was not probed.
fn left_going(chain_pending: bool) -> bool {
    !chain_pending
}

fn window_closed(cx: &mut App, id: WindowId) {
    let windows = &mut cx.global_mut::<OpenWindows>().windows;
    let Some(ix) = windows.iter().position(|(w, _)| w.window_id() == id) else {
        return;
    };
    let (_, workspace) = windows.remove(ix);
    let last = windows.is_empty();
    let roots = &mut cx.global_mut::<OpenWindows>().roots;
    let root = roots
        .iter()
        .position(|(w, _)| *w == id)
        .map(|ix| roots.remove(ix).1);
    // The closed window is gone from `cx.windows()` already.
    let quits = last && {
        use crate::start_page::{after_last, AfterLast, LAST_WINDOW_QUITS};
        let show = Workspace::settings(cx).show_empty_state_on_last_closed_window();
        after_last(show, cx.windows().len(), LAST_WINDOW_QUITS) == AfterLast::Quit
    };
    // M10: when the quit follows, this window is the session (the quit
    // finds no window to write); else what is left open is.
    save_session(SessionChange::Closed { quits }, root, cx);
    if let Some(workspace) = workspace.upgrade() {
        workspace.read(cx).save_layout();
        if quits {
            workspace.read(cx).stop_runs(cx);
        } else {
            let left = cx.global::<OpenWindows>().left_runs.clone();
            for (_, run) in workspace.read(cx).runs.clone() {
                if !left_going(run.read(cx).chain_pending()) {
                    run.read(cx).stop_process();
                    continue;
                }
                if let Some(run) = run.update(cx, |view, _| view.take_run()) {
                    left.take(run);
                }
            }
            // M9: a test run is not left going as a run tab's is: its
            // results had only this window's Tests tool to go to.
            workspace.read(cx).rust_tools.tests.read(cx).stop_process();
        }
        workspace.update(cx, |this, cx| {
            // Whatever still runs for it writes nothing more.
            this.window_closed = true;
            this.stop_servers(cx);
        });
    }
    let quit = &cx.global::<OpenWindows>().quit;
    if quit.as_ref().is_some_and(|(host, _)| *host == id) {
        quit_cancelled(cx);
    }
    // M10: the startup page, a quit, or (macOS) nothing.
    if last {
        let bounds = cx.global::<OpenWindows>().last_bounds;
        crate::start_page::last_workspace_closed(bounds, cx);
    }
}

/// `quit`: one question about the unsaved documents of every window, shown
/// in `from` (else in the active window, else the first). Without any,
/// `warn.before.quitting` may ask.
pub fn quit(from: Option<WindowId>, cx: &mut App) {
    let open = open_windows(cx);
    // The databases pack: a window with a transaction open asks first
    // (quitting rolls it back); its yes asks to quit again.
    let holds = |(_, w): &&(AnyWindowHandle, Entity<Workspace>)| w.read(cx).transactions_hold(cx);
    if let Some((window, workspace)) = open.iter().find(holds) {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        workspace.update(cx, |this, cx| {
            this.ask_about_transactions(cx, |this, cx| this.request_quit(cx));
        });
        return;
    }
    // The same for a result grid's pending changes (`workspace/grid_edits.rs`).
    let edits = |(_, w): &&(AnyWindowHandle, Entity<Workspace>)| w.read(cx).grid_edits_hold(cx);
    if let Some((window, workspace)) = open.iter().find(edits) {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        workspace.update(cx, |this, cx| {
            this.ask_about_grid_edits(cx, |this, cx| this.request_quit(cx));
        });
        return;
    }
    let ids: Vec<WindowId> = open.iter().map(|(w, _)| w.window_id()).collect();
    let asked = cx.global::<OpenWindows>().quit.as_ref().map(|(w, _)| *w);
    let active = cx.active_window().map(|w| w.window_id());
    let unsaved = open.iter().any(|(_, w)| w.read(cx).has_unsaved(cx));
    let warn = Workspace::settings(cx).warn_before_quitting();
    let find = |id| open.iter().find(|(w, _)| w.window_id() == id);
    match quit_request(asked, from, active, &ids, unsaved, warn) {
        QuitRequest::Quit => cx.quit(),
        QuitRequest::Ask(host) => ask_quit(host, cx),
        QuitRequest::Warn(host) => {
            if let Some((_, workspace)) = find(host) {
                workspace.update(cx, |this, cx| {
                    this.confirm_quit(cx, move |_, cx| {
                        cx.defer(move |cx| quit_warned(host, cx));
                    });
                });
            }
        }
        QuitRequest::Show(host) => {
            if let Some((window, _)) = find(host) {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
        }
        QuitRequest::Nothing => {}
    }
}

/// `warn.before.quitting` was answered with Quit: something may be unsaved
/// by now.
fn quit_warned(host: WindowId, cx: &mut App) {
    if open_windows(cx)
        .iter()
        .any(|(_, w)| w.read(cx).has_unsaved(cx))
    {
        quit(Some(host), cx);
    } else {
        cx.quit();
    }
}

/// Asks in `host` about every window's unsaved documents.
fn ask_quit(host: WindowId, cx: &mut App) {
    let open = open_windows(cx);
    let mut asked = Vec::new();
    // Held before the dialog takes another's place: nothing is let go in
    // between.
    for (_, workspace) in &open {
        let documents = workspace.read(cx).unsaved_documents(cx);
        asked.extend(&documents);
        workspace.update(cx, |this, cx| {
            let released = this.unwritten.quit_opens(documents);
            this.let_go(released, cx);
        });
    }
    if let Some((_, workspace)) = open.iter().find(|(w, _)| w.window_id() == host) {
        workspace.update(cx, |this, cx| this.ask_quit(cx));
        cx.global_mut::<OpenWindows>().quit = Some((host, asked));
    }
}

/// The quit dialog was cancelled or replaced, or its window closed.
pub(super) fn quit_cancelled(cx: &mut App) {
    cx.global_mut::<OpenWindows>().quit = None;
    // Not in the middle of a window's update.
    cx.defer(|cx| end_quit(true, cx));
}

/// Ends the quit dialog's hold in every window.
fn end_quit(cancelled: bool, cx: &mut App) {
    for (_, workspace) in open_windows(cx) {
        workspace.update(cx, |this, cx| {
            let documents = this.unwritten.quit_closes();
            let released = this.unwritten.release(documents, cancelled);
            this.let_go(released, cx);
        });
    }
}

fn quit_answered(answer: Answer, cx: &mut App) {
    let Some((host, asked)) = cx.global_mut::<OpenWindows>().quit.take() else {
        return;
    };
    let open = open_windows(cx);
    let unsaved = |cx: &App| -> Vec<EntityId> {
        let windows = open.iter();
        windows
            .flat_map(|(_, w)| w.read(cx).unsaved_documents(cx))
            .collect()
    };
    match answer {
        Answer::Save => {
            let saved = save_files(&unsaved(cx), cx);
            end_quit(false, cx);
            if saved && unsaved(cx).is_empty() {
                cx.quit();
            }
        }
        Answer::Discard if unsaved(cx).iter().all(|d| asked.contains(d)) => {
            for (_, workspace) in &open {
                workspace.update(cx, |this, cx| this.discard(&asked, cx));
            }
            end_quit(false, cx);
            cx.quit();
        }
        Answer::Discard => {
            // One became unsaved meanwhile: nothing is discarded, and the
            // new question is about all of them.
            for (_, workspace) in &open {
                workspace.update(cx, |this, _| this.unwritten.answered(&asked));
            }
            ask_quit(host, cx);
        }
    }
}

fn close_answered(window: WindowId, asked: &[EntityId], answer: Answer, cx: &mut App) {
    let open = open_windows(cx);
    let Some((_, workspace)) = open.iter().find(|(w, _)| w.window_id() == window) else {
        return;
    };
    let unsaved = workspace.read(cx).unsaved_documents(cx);
    let close = match answer {
        Answer::Save => save_files(&unsaved, cx) && !workspace.read(cx).has_unsaved(cx),
        Answer::Discard => unsaved.iter().all(|d| asked.contains(d)),
    };
    workspace.update(cx, |this, cx| match (answer, close) {
        (Answer::Save, false) => {}
        // One became unsaved meanwhile: asked about all of them.
        (Answer::Discard, false) => this.ask_close(cx),
        (Answer::Save, true) => this.close_now(cx),
        (Answer::Discard, true) => {
            this.discard(asked, cx);
            this.close_now(cx);
        }
    });
}

/// Save All of `targets`, directly and without formatting (see
/// [`save_plan`]). Each failure is shown in its document's window; true
/// when all were written.
fn save_files(targets: &[EntityId], cx: &mut App) -> bool {
    let mut unsaved: Vec<(Entity<Document>, Entity<Workspace>)> = Vec::new();
    for (_, workspace) in open_windows(cx) {
        for document in &workspace.read(cx).documents {
            if document.read(cx).is_dirty() {
                unsaved.push((document.clone(), workspace.clone()));
            }
        }
    }
    let files: Vec<(EntityId, Option<PathBuf>)> = unsaved
        .iter()
        .map(|(d, _)| (d.entity_id(), d.read(cx).path.as_deref().map(canonical)))
        .collect();
    let find = |id: EntityId| unsaved.iter().find(|(d, _)| d.entity_id() == id);
    let plan = {
        let contents = |id| {
            let buffer = &find(id)?.0.read(cx).buffer;
            Some((buffer.uses_crlf(), buffer.text()))
        };
        save_plan(&files, targets, |a, b| contents(a) == contents(b))
    };
    let mut saved = true;
    for file in plan {
        match file {
            FileSave::Write(first, others) => {
                let Some((document, workspace)) = find(first) else {
                    continue;
                };
                let written = workspace.update(cx, |this, cx| this.save_documents(&[first], cx));
                if !written || document.read(cx).is_dirty() {
                    saved = false;
                    continue;
                }
                let (text, crlf) = {
                    let buffer = &document.read(cx).buffer;
                    (buffer.text(), buffer.uses_crlf())
                };
                for (document, workspace) in others.into_iter().filter_map(find) {
                    document.update(cx, |d, cx| d.saved_as(&text, crlf, cx));
                    let id = document.entity_id();
                    workspace.update(cx, |this, _| this.unwritten.saved(id));
                }
            }
            FileSave::Differ(documents) => {
                saved = false;
                let mut told: Vec<EntityId> = Vec::new();
                for (document, workspace) in documents.into_iter().filter_map(find) {
                    let target = targets.contains(&document.entity_id());
                    if !target || told.contains(&workspace.entity_id()) {
                        continue;
                    }
                    told.push(workspace.entity_id());
                    let path = document.read(cx).path.clone().unwrap_or_default();
                    let why = "is open more than once with different unsaved changes";
                    workspace.update(cx, |this, cx| {
                        let message = format!("{} {why}", path.display());
                        this.notify_error("Save failed", message, cx);
                    });
                }
            }
        }
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tab `tab` showing `document`, dirty or not; document 0 is none.
    fn tab(tab: u32, document: u32, dirty: bool) -> OpenTab<u32> {
        OpenTab {
            tab,
            document: (document != 0).then_some(document),
            dirty,
        }
    }

    #[test]
    fn only_dirty_documents_no_other_tab_shows_are_asked_about() {
        let open = [
            tab(1, 10, true),
            tab(2, 20, false),
            tab(3, 30, true),
            tab(4, 30, true),
            tab(5, 0, false),
        ];
        let asked = |tabs: &[u32]| Close::new(&open, tabs.to_vec()).asked;
        assert_eq!(asked(&[1]), vec![10]);
        assert!(asked(&[2]).is_empty());
        assert!(asked(&[5]).is_empty());
        // Shown in another split: closing one view loses nothing, closing
        // both does, and asks about it once.
        assert!(asked(&[3]).is_empty());
        assert_eq!(asked(&[3, 4]), vec![30]);
        assert_eq!(asked(&[5, 4, 3, 2, 1]), vec![10, 30]);
        assert!(asked(&[9]).is_empty());
    }

    #[test]
    fn save_goes_by_the_tabs_open_at_the_answer() {
        let close = Close::new(&[tab(1, 10, true), tab(2, 20, false)], vec![1, 2]);
        assert_eq!(close.asked, vec![10]);
        // 20 became dirty; 10 is shown by another tab now, and saved anyway.
        let open = [
            tab(2, 20, true),
            tab(1, 10, true),
            tab(3, 10, true),
            tab(4, 40, true),
        ];
        assert_eq!(close.to_save(&open), vec![20, 10]);
        // 20's other tab closed meanwhile.
        let both = [tab(1, 10, true), tab(2, 20, true), tab(3, 20, true)];
        let close = Close::new(&both, vec![1, 2]);
        assert_eq!(close.asked, vec![10]);
        assert_eq!(close.to_save(&both[..2]), vec![10, 20]);
        // Saved meanwhile: nothing to write, and the tabs close.
        let clean = [tab(2, 20, false), tab(1, 10, false)];
        assert!(close.to_save(&clean).is_empty());
        assert_eq!(close.to_close(&clean), vec![1, 2]);
    }

    #[test]
    fn dont_save_discards_only_what_was_asked_about() {
        let close = Close::new(&[tab(1, 10, true), tab(2, 20, false)], vec![2, 1]);
        // Moved between splits: found by identity; 20 became dirty: kept.
        let open = [tab(3, 30, true), tab(1, 10, true), tab(2, 20, true)];
        assert_eq!(close.to_close(&open), vec![1]);
        // Kept only when its edits would go: another tab shows it here.
        let open = [tab(1, 10, true), tab(2, 20, true), tab(3, 20, true)];
        assert_eq!(close.to_close(&open), vec![2, 1]);
        // A tab that is gone is skipped.
        assert_eq!(close.to_close(&[tab(2, 20, false)]), vec![2]);
        assert!(close.to_close(&[]).is_empty());
    }

    fn released(documents: &[u32], owed: &[u32]) -> Released<u32> {
        Released {
            documents: documents.to_vec(),
            owed: owed.to_vec(),
        }
    }

    #[test]
    fn autosave_skips_what_a_dialog_asks_about() {
        let mut unwritten = Unwritten::default();
        assert!(unwritten.autosaves(10, 1));
        assert_eq!(unwritten.dialog_opens(vec![10, 20]), released(&[], &[]));
        assert!(!unwritten.autosaves(10, 1));
        assert!(!unwritten.autosaves(20, 1));
        assert!(unwritten.autosaves(30, 1));
        // Edited meanwhile, still held.
        assert!(!unwritten.autosaves(10, 2));
        let documents = unwritten.dialog_closes();
        assert_eq!(unwritten.release(documents, true), released(&[10, 20], &[]));
        assert!(unwritten.autosaves(10, 2));
        assert!(unwritten.dialog_closes().is_empty());
    }

    #[test]
    fn a_dialog_that_replaces_another_takes_over_what_both_ask_about() {
        let mut unwritten = Unwritten::default();
        unwritten.dialog_opens(vec![10, 20]);
        for id in [10, 20] {
            assert_eq!(unwritten.format_reply(id, 1, true), FormatReply::Owed);
        }
        // Ctrl+W on 10 while it is open: 20 is let go, its save written.
        assert_eq!(unwritten.dialog_opens(vec![10]), released(&[20], &[20]));
        assert!(!unwritten.autosaves(10, 1) && unwritten.autosaves(20, 1));
        // The same question again: nothing to let go, the save still owed.
        assert_eq!(unwritten.dialog_opens(vec![10]), released(&[], &[]));
        for (cancelled, owed) in [(true, &[10][..]), (false, &[])] {
            let mut answered = unwritten.clone();
            let documents = answered.dialog_closes();
            let expected = released(&[10], owed);
            assert_eq!(answered.release(documents, cancelled), expected);
        }
        // Any other dialog lets go of everything.
        assert_eq!(unwritten.dialog_opens(Vec::new()), released(&[10], &[10]));
        assert!(unwritten.autosaves(10, 1));
    }

    #[test]
    fn a_document_is_let_go_when_no_dialog_asks_about_it() {
        // Another window quits (10, 20) while this one asks about closing
        // 10 (and 30, saved meanwhile).
        let both = || {
            let mut unwritten = Unwritten::default();
            unwritten.dialog_opens(vec![10, 30]);
            assert_eq!(unwritten.quit_opens(vec![10, 20]), released(&[], &[]));
            assert_eq!(unwritten.format_reply(10, 1, true), FormatReply::Owed);
            unwritten
        };
        // Cancelled one after the other, in either order: 10's save is
        // written with the second.
        let mut u = both();
        let documents = u.dialog_closes();
        assert_eq!(u.release(documents, true), released(&[30], &[]));
        assert!(!u.autosaves(10, 1));
        let documents = u.quit_closes();
        assert_eq!(u.release(documents, true), released(&[10, 20], &[10]));
        assert!(u.autosaves(10, 1));
        let mut u = both();
        let documents = u.quit_closes();
        assert_eq!(u.release(documents, true), released(&[20], &[]));
        assert!(!u.autosaves(10, 1));
        let documents = u.dialog_closes();
        assert_eq!(u.release(documents, true), released(&[10, 30], &[10]));
        // Save or Don't Save in either clears it.
        let mut u = both();
        let documents = u.dialog_closes();
        assert_eq!(u.release(documents, false), released(&[30], &[]));
        let documents = u.quit_closes();
        assert_eq!(u.release(documents, true), released(&[10, 20], &[]));
        let mut u = both();
        let documents = u.quit_closes();
        assert_eq!(u.release(documents, false), released(&[20], &[]));
        let documents = u.dialog_closes();
        assert_eq!(u.release(documents, true), released(&[10, 30], &[]));
        // The window's close dialog takes the quit dialog's place.
        let mut u = Unwritten::default();
        u.quit_opens(vec![10, 20]);
        assert_eq!(u.format_reply(10, 1, true), FormatReply::Owed);
        assert_eq!(u.format_reply(20, 1, true), FormatReply::Owed);
        assert_eq!(u.dialog_opens(vec![10]), released(&[], &[]));
        let documents = u.quit_closes();
        assert_eq!(u.release(documents, true), released(&[20], &[20]));
        assert!(!u.autosaves(10, 1));
    }

    #[test]
    fn discarded_documents_stay_unwritten_until_edited_or_saved() {
        let mut unwritten = Unwritten::default();
        unwritten.discard(vec![(10, 6)]);
        unwritten.discard(vec![(10, 7), (20, 3)]);
        assert!(!unwritten.autosaves(10, 7) && !unwritten.autosaves(20, 3));
        assert!(unwritten.autosaves(10, 6));
        assert!(unwritten.autosaves(30, 7));
        assert_eq!(unwritten.format_reply(10, 7, true), FormatReply::Drop);
        // Edited again.
        assert!(unwritten.autosaves(10, 8));
        assert_eq!(unwritten.format_reply(10, 8, true), FormatReply::Save);
        // Saved by a command (even one that failed).
        unwritten.save_asked(20);
        assert!(unwritten.autosaves(20, 3));
        assert_eq!(unwritten.format_reply(20, 3, true), FormatReply::Save);
    }

    #[test]
    fn saved_through_another_window_while_a_dialog_asks() {
        let mut u = Unwritten::default();
        u.discard(vec![(10, 1)]);
        u.dialog_opens(vec![10]);
        assert_eq!(u.format_reply(10, 2, true), FormatReply::Owed);
        u.saved(10);
        // Nothing is owed and no mark is left; the dialog still holds it
        // until its own answer.
        assert!(!u.autosaves(10, 1));
        let documents = u.dialog_closes();
        assert_eq!(u.release(documents, true), released(&[10], &[]));
        assert!(u.autosaves(10, 1));
    }

    #[test]
    fn formatting_that_arrives_late() {
        // No dialog: saved while any tab shows the document.
        let mut unwritten = Unwritten::default();
        assert_eq!(unwritten.format_reply(10, 1, true), FormatReply::Save);
        assert_eq!(unwritten.format_reply(10, 1, false), FormatReply::Drop);
        // A dialog asks about 10: its save is owed, once, after Cancel only.
        unwritten.dialog_opens(vec![10]);
        assert_eq!(unwritten.format_reply(20, 1, true), FormatReply::Save);
        for _ in 0..2 {
            assert_eq!(unwritten.format_reply(10, 1, true), FormatReply::Owed);
        }
        assert_eq!(unwritten.format_reply(10, 1, false), FormatReply::Drop);
        let documents = unwritten.dialog_closes();
        assert_eq!(unwritten.release(documents, true), released(&[10], &[10]));
    }

    #[test]
    fn a_close_request_asks_once() {
        use {Asking::*, CloseRequest::*};
        assert_eq!(close_request(false, None), CloseRequest::Close);
        assert_eq!(close_request(true, None), Ask);
        // Again while it asks, also when everything was saved meanwhile.
        assert_eq!(close_request(true, Some(Asking::Close)), Nothing);
        assert_eq!(close_request(false, Some(Asking::Close)), Nothing);
        // Over the tab dialog or the quit dialog.
        assert_eq!(close_request(true, Some(Other)), Ask);
        assert_eq!(close_request(true, Some(Quit)), Ask);
        assert_eq!(close_request(false, Some(Quit)), CloseRequest::Close);
    }

    #[test]
    fn a_quit_request_asks_once_for_all_windows() {
        use QuitRequest::*;
        let open = [1, 2, 3];
        let ask = |asked, from, active| quit_request(asked, from, active, &open, true, true);
        // Where Quit was used, else the active window, else the first.
        assert_eq!(ask(None, Some(2), Some(3)), Ask(2));
        assert_eq!(ask(None, None, Some(3)), Ask(3));
        assert_eq!(ask(None, None, None), Ask(1));
        assert_eq!(ask(None, Some(9), Some(8)), Ask(1));
        // Asked already.
        assert_eq!(ask(Some(2), Some(2), Some(2)), Nothing);
        assert_eq!(ask(Some(2), Some(3), Some(3)), Show(2));
        assert_eq!(ask(Some(2), None, None), Show(2));
        // Its window is gone: a new question.
        assert_eq!(ask(Some(9), Some(3), None), Ask(3));
        let clean = |warn| quit_request(None, Some(2), None, &open, false, warn);
        assert_eq!(clean(true), Warn(2));
        assert_eq!(clean(false), Quit);
        // No window at all.
        assert_eq!(quit_request(None, None, None, &[0; 0], false, true), Quit);
    }

    #[test]
    fn one_file_is_written_once_or_not_at_all() {
        let file = |name: &str| Some(PathBuf::from(name));
        let unsaved = [
            (1, file("/a")),
            (2, file("/b")),
            (3, file("/a")),
            (4, None),
            (5, None),
        ];
        let all = [1, 2, 3, 4, 5];
        let write = |d, others: &[u32]| FileSave::Write(d, others.to_vec());
        // Quit: the same text once, and an untitled one is nobody's file.
        assert_eq!(
            save_plan(&unsaved, &all, |_, _| true),
            vec![write(1, &[3]), write(2, &[]), write(4, &[]), write(5, &[])]
        );
        // Different text: neither, the rest still.
        assert_eq!(
            save_plan(&unsaved, &all, |_, _| false),
            vec![
                FileSave::Differ(vec![1, 3]),
                write(2, &[]),
                write(4, &[]),
                write(5, &[])
            ]
        );
        // Closing the window with 2 and 3: 1 is another window's.
        assert_eq!(
            save_plan(&unsaved, &[3, 2], |_, _| true),
            vec![write(2, &[]), write(3, &[1])]
        );
        assert_eq!(
            save_plan(&unsaved, &[3], |_, _| false),
            vec![FileSave::Differ(vec![3, 1])]
        );
        // Three, one of them different.
        let unsaved = [(1, file("/a")), (2, file("/a")), (3, file("/a"))];
        assert_eq!(
            save_plan(&unsaved, &[1], |a, b| (a, b) != (1, 3)),
            vec![FileSave::Differ(vec![1, 2, 3])]
        );
    }

    /// `dependsOn`: a window closed while a dependency runs stops it (and
    /// so its chain); a configuration's own run is left for the quit.
    #[test]
    fn a_chain_mid_way_is_stopped_with_its_window() {
        assert!(!left_going(true));
        assert!(left_going(false));
    }

    #[cfg(unix)]
    #[test]
    fn links_to_one_file_are_one_path() {
        let dir = std::env::temp_dir().join(format!("weep-canonical-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::fs::write(dir.join("real/a"), "").unwrap();
        std::os::unix::fs::symlink(dir.join("real/a"), dir.join("b")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("folder")).unwrap();
        let paths = ["real/a", "b", "folder/a"].map(|p| canonical(&dir.join(p)));
        let missing = ["real/gone", "folder/gone"].map(|p| canonical(&dir.join(p)));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(paths[0], paths[1]);
        assert_eq!(paths[0], paths[2]);
        assert_eq!(missing[0], missing[1]);
        assert_ne!(paths[0], missing[0]);
    }
}
