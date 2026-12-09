//! The Changed Files tab (M4, batch 10: `docs/fleet-probe.md`, ninth pass):
//! a header row with a tri-state checkbox and "2/4 files", then one card per
//! changed file 6 inside the island. The open card has a 40 px header in
//! `listItem.background.focused` (checkbox, icon, name in the status colour,
//! a pencil and a Revert button), a 6 px strip, then the side-by-side diff:
//! the old text with its numbers right-aligned before a 2 px separator, the
//! new numbers and text after it, 22 px rows, unchanged runs collapsed to a
//! wavy separator, added rows washed in `diff.added`, and each change's
//! first row carrying a checkbox in the new numbers' column that stages or
//! unstages that change alone (`weep_git::Repo::stage_hunk`). Collapsed
//! files are 42 px rows. `diff/two-files` and `diff/with-clipboard` show
//! the same view over two texts of their own. A conflicted file's card
//! shows Fleet's three panes instead (`diff_view/merge.rs`), whatever
//! `git.enable3WayDiffView` says: Fleet 1.48 showed the same card with the
//! key true and false (the git probe's merge-23, merge-24).

use crate::actions::GitRevert;
use crate::assets::{file_icon, icon};
use crate::editor::{styled_line, TextMetrics};
use crate::focus_cycle::{self, FocusNext, FocusPrev};
use crate::git_tool::{checkbox, status_text_color, tui_list, CheckState};
use crate::keymap::hint_for;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{
    metrics::{DIFF_CONTEXT_AFTER, DIFF_CONTEXT_LINES},
    Metrics, Theme,
};
use crate::tooltip::Tooltip;
use gpui::{
    canvas, div, point, prelude::*, px, App, Context, ElementId, EventEmitter, FocusHandle,
    Focusable, Hsla, MouseButton, Pixels, Point, ScrollHandle, SharedString, StyledText, TextRun,
    Window,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use weep_git::{
    changes_from_ops, diff_lines, ops_from_hunks, Change, IndexDiff, LineOp, Repo, Staging, Status,
    StatusEntry,
};
use weep_syntax::{Highlighter, Language, Span};

mod merge;
pub use merge::MergeAct;
use merge::{MergeCard, MergeEditor};

/// Finds the document an editor has open for a path, if any.
pub type OpenDocuments = Rc<dyn Fn(&Path, &App) -> Option<gpui::Entity<crate::document::Document>>>;

#[derive(Clone, Debug)]
pub enum DiffViewEvent {
    /// git refused something the view asked for: a notification.
    Failed { title: String, message: String },
    /// An Accept button of a conflicted card: its two-row menu, hung at
    /// `position`; the workspace asks `merge_menu` for the rows.
    MergeMenu {
        position: Point<Pixels>,
        card: usize,
        side: weep_git::Side,
    },
    /// Files were staged or unstaged: the workspace re-reads git.
    Changed,
    /// The pencil: open the file in an editor.
    Open(PathBuf),
    /// The Revert button: the workspace confirms (`git.revert.confirm`) and reverts.
    Revert(StatusEntry),
    /// A right click in a conflicted card's result pane: the editor's own
    /// menu, for that editor (Fleet's merge-07).
    EditorMenu {
        editor: gpui::Entity<crate::editor::EditorView>,
        position: Point<Pixels>,
    },
    /// A change's "»": the file's document takes `text` in one edit, if it
    /// still holds `shown` (what the card was built from).
    RevertChange {
        path: PathBuf,
        shown: String,
        text: String,
    },
    /// A right click on a diff row: the one-row "Copy" menu (ninth pass).
    ContextMenu {
        position: Point<Pixels>,
        text: String,
    },
}

/// One file the tab compares: the repository's change, or two texts of the
/// caller's (`diff/two-files`, `diff/with-clipboard`).
#[derive(Clone, Debug)]
pub struct DiffSource {
    /// What the rows are keyed by: the path, or the title.
    pub key: String,
    pub title: String,
    /// The folder shown after the name on a collapsed row.
    pub folder: Option<String>,
    pub path: Option<PathBuf>,
    pub entry: Option<StatusEntry>,
    /// The texts; None on one side is a file that does not exist there.
    pub old: Option<String>,
    pub new: Option<String>,
}

impl DiffSource {
    /// Two texts with names, for the diff actions.
    pub fn texts(title: String, path: Option<PathBuf>, old: String, new: String) -> DiffSource {
        DiffSource {
            key: title.clone(),
            title,
            folder: None,
            path,
            entry: None,
            old: Some(old),
            new: Some(new),
        }
    }
}

/// One half of a diff row.
struct Side {
    number: usize,
    text: SharedString,
    runs: Vec<TextRun>,
}

enum DiffRow {
    /// A line on either side; `changed` washes the row. The first row of
    /// each change carries its index (`hunk`), where its checkbox sits.
    Pair {
        old: Option<Side>,
        new: Option<Side>,
        changed: bool,
        hunk: Option<usize>,
        /// A changed row's change, and how it looks.
        look: Option<RowLook>,
    },
    /// An unchanged run of this many lines folded away.
    Collapsed(usize),
}

/// What a change is: lines only the new text has, only the old one, or
/// lines of both. The whole change takes one wash (Fleet's hunk-01: a
/// change of a line replaced by three is blue on all its rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Added,
    Deleted,
    Modified,
}

/// A changed row's place in its change and the changed words on it, as
/// byte ranges of each side's display text with their tone.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowLook {
    change: usize,
    tone: Tone,
    first: bool,
    last: bool,
    old_words: Vec<(std::ops::Range<usize>, Tone)>,
    new_words: Vec<(std::ops::Range<usize>, Tone)>,
}

impl Tone {
    fn wash(self, theme: &Theme) -> Hsla {
        match self {
            Tone::Added => theme.diff_added_bg,
            Tone::Deleted => theme.diff_deleted_bg,
            Tone::Modified => theme.diff_modified_bg,
        }
    }

    fn word(self, theme: &Theme) -> Hsla {
        match self {
            Tone::Added => theme.diff_added_word,
            Tone::Deleted => theme.diff_deleted_word,
            Tone::Modified => theme.diff_modified_word,
        }
    }
}

/// The changed words of one change: its old rows' texts and its new rows'
/// (display texts), each row's word ranges with their tone. A piece with
/// nothing on the other side is an insertion (`diff.added.word`) or a
/// deletion; one with both is `diff.modified.word` (estimate: Fleet's shot
/// has only the modified kind). A change on one side only has none: its
/// rows are all new or all gone.
#[allow(clippy::type_complexity)]
fn change_words(
    old: &[&str],
    new: &[&str],
) -> (
    Vec<Vec<(std::ops::Range<usize>, Tone)>>,
    Vec<Vec<(std::ops::Range<usize>, Tone)>>,
) {
    if old.is_empty() || new.is_empty() {
        return (vec![Vec::new(); old.len()], vec![Vec::new(); new.len()]);
    }
    let (a, b) = (old.join("\n"), new.join("\n"));
    let changes = weep_git::word_diff(&a, &b);
    let tone = |c: &weep_git::WordChange| match (c.old.is_empty(), c.new.is_empty()) {
        (true, _) => Tone::Added,
        (_, true) => Tone::Deleted,
        _ => Tone::Modified,
    };
    let side = |text: &str, ranges: Vec<(std::ops::Range<usize>, Tone)>| {
        let mut rows: Vec<Vec<(std::ops::Range<usize>, Tone)>> =
            vec![Vec::new(); text.split('\n').count()];
        for (range, tone) in ranges.into_iter().filter(|(r, _)| !r.is_empty()) {
            for (row, pieces) in weep_git::line_pieces(text, &[range])
                .into_iter()
                .enumerate()
            {
                rows[row].extend(pieces.into_iter().map(|p| (p, tone)));
            }
        }
        rows
    };
    (
        side(
            &a,
            changes.iter().map(|c| (c.old.clone(), tone(c))).collect(),
        ),
        side(
            &b,
            changes.iter().map(|c| (c.new.clone(), tone(c))).collect(),
        ),
    )
}

/// A changed file's two texts and git's hunks for it, read on the
/// background executor (`git show`, `git diff` and the disk take seconds
/// each on a network share).
struct Loaded {
    old: Option<String>,
    new: Option<String>,
    hunks: Option<Vec<weep_git::Hunk>>,
    /// The staged and unstaged hunks, for each change's checkbox.
    index: Option<IndexDiff>,
    /// An unmerged file's stages merged three ways, when conflicts show
    /// in three panes; the card draws this and none of the above.
    conflict: Option<weep_git::FileConflict>,
}

impl Loaded {
    fn read(repo: &Repo, entry: &StatusEntry, three_way: bool) -> Loaded {
        if three_way && entry.status == Status::Conflict {
            // The result kept beside the repository, if the card was
            // worked on before (in this tab or an earlier one).
            let kept = repo
                .stages(&entry.path)
                .ok()
                .flatten()
                .and_then(|stages| repo.load_result(&stages));
            if let Ok(Some(conflict)) = repo.conflict(&entry.path, kept.as_deref()) {
                return Loaded {
                    old: None,
                    new: None,
                    hunks: None,
                    index: None,
                    conflict: Some(conflict),
                };
            }
        }
        let old = match entry.status {
            Status::Untracked | Status::Added => None,
            Status::Renamed => entry.old_path.as_deref().and_then(|p| repo.head_text(p)),
            _ => repo.head_text(&entry.path),
        };
        let new = match entry.status {
            Status::Deleted => None,
            _ => std::fs::read_to_string(&entry.path).ok(),
        };
        Loaded {
            old,
            new,
            hunks: repo.file_diff(entry).ok(),
            index: repo.index_diff(entry).ok(),
            conflict: None,
        }
    }
}

pub struct DiffView {
    repo: Option<Repo>,
    /// None for the repository's changed files; a title for a custom diff.
    custom_title: Option<String>,
    sources: Vec<DiffSource>,
    expanded: Vec<String>,
    rows: HashMap<String, Vec<DiffRow>>,
    /// The open cards' changes, by key, in the order of the rows' `hunk`.
    changes: HashMap<String, Vec<Change>>,
    /// The open cards of conflicted files shown in three panes, by key.
    merges: HashMap<String, MergeCard>,
    /// The editors on the conflicted cards' results, by key (the results
    /// themselves are `merge::MergeResults`' documents).
    merge_editors: HashMap<String, MergeEditor>,
    /// The workspace's open documents, for the work tree's file of a
    /// conflict: its unsaved edits are never written over.
    open_documents: Option<OpenDocuments>,
    /// The merge or rebase that stopped: its sides' names for the Accept
    /// buttons.
    merge_state: Option<weep_git::MergeState>,
    /// The open cards' texts, by key; cleared by every refresh and read
    /// again for the cards that are open.
    loaded: HashMap<String, Loaded>,
    /// Bumped by each refresh, so a read started before it is dropped.
    load_generation: u64,
    /// A refresh is reading the changed files on the background executor;
    /// one asked for meanwhile runs after it.
    refreshing: bool,
    refresh_again: bool,
    /// `expand` asked for a file the pending refresh has not listed yet.
    pending_expand: Option<PathBuf>,
    highlighter: Highlighter,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    /// The tui skin's body in whole cells, as last laid out.
    tui_grid: Rc<std::cell::Cell<(usize, usize)>>,
    /// The lists' scroll bars on the island's frame (the tui skin).
    tui_bars: crate::skin::FrameBars,
    /// The tui skin's first visible row of the boxes (rule 6: whole rows).
    tui_scroll: RowScroll,
    /// The box `expand` opened, for the tui skin to scroll to its top.
    tui_reveal: Option<String>,
    /// The open documents' texts and what the cards showed of them.
    docs: DocTexts,
    /// The mono font's advance at the diff's size, as last rendered: where
    /// the changed words' rects stand.
    advance: f32,
    /// The card the keys are on (Up and Down walk the cards, `list.rs`).
    cursor: Option<usize>,
    /// The tab's stops besides the cards (`focus_cycle.rs`); the cursor's
    /// card's buttons are stops, the other cards' are not.
    stops: DiffStops,
    /// Which of them held the focus when the tab was last rendered, and
    /// whether the cards did.
    ring: Option<DiffStop>,
    list_focused: bool,
}

/// A stop of the Changed Files tab besides the list of cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffStop {
    CheckAll,
    /// The cursor card's pencil.
    Edit,
    /// Its Revert, or "Mark Resolved" on a conflict.
    Revert,
    /// A conflicted card's Accept buttons: ours (0), theirs (1).
    Accept(usize),
    /// "Merge Simple Changes".
    Simple,
}

pub(crate) struct DiffStops {
    check_all: FocusHandle,
    edit: FocusHandle,
    revert: FocusHandle,
    accept: [FocusHandle; 2],
    simple: FocusHandle,
    /// Where the cursor card's Accept buttons were last laid out, for
    /// their menus when a key presses them.
    pub(crate) accept_at: Rc<std::cell::Cell<[gpui::Bounds<Pixels>; 2]>>,
}

impl DiffStops {
    fn new(cx: &mut App) -> DiffStops {
        DiffStops {
            check_all: cx.focus_handle(),
            edit: cx.focus_handle(),
            revert: cx.focus_handle(),
            accept: [cx.focus_handle(), cx.focus_handle()],
            simple: cx.focus_handle(),
            accept_at: Rc::default(),
        }
    }

    pub(crate) fn handle(&self, stop: DiffStop) -> &FocusHandle {
        match stop {
            DiffStop::CheckAll => &self.check_all,
            DiffStop::Edit => &self.edit,
            DiffStop::Revert => &self.revert,
            DiffStop::Accept(k) => &self.accept[k.min(1)],
            DiffStop::Simple => &self.simple,
        }
    }

    fn focused(&self, window: &Window) -> Option<DiffStop> {
        [
            DiffStop::CheckAll,
            DiffStop::Edit,
            DiffStop::Revert,
            DiffStop::Accept(0),
            DiffStop::Accept(1),
            DiffStop::Simple,
        ]
        .into_iter()
        .find(|s| self.handle(*s).is_focused(window))
    }
}

/// The tab follows the open documents, as Fleet's does: a card shows a
/// file's document when one is open, so a change reverted from the card
/// (an edit of the document) leaves it at once, unsaved (hunk-05).
#[derive(Default)]
struct DocTexts {
    /// Each open document's text, by path, as the workspace hands them.
    live: HashMap<PathBuf, String>,
    /// The two texts each repository card's rows were built from, by key.
    shown: HashMap<String, (String, String)>,
    /// The change last clicked, `(card, change)`: what the `git/revert`
    /// chord reverts while the tab has the focus.
    current: Option<(usize, usize)>,
}

/// Two texts alike but for CRLF (the document holds LF).
fn same_text(a: &str, b: &str) -> bool {
    a == b || a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
}

impl EventEmitter<DiffViewEvent> for DiffView {}

impl Focusable for DiffView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl DiffView {
    /// The repository's changed files.
    pub fn changed_files(repo: Option<Repo>, cx: &mut Context<Self>) -> Self {
        let mut view = DiffView {
            repo,
            custom_title: None,
            sources: Vec::new(),
            expanded: Vec::new(),
            rows: HashMap::new(),
            changes: HashMap::new(),
            merges: HashMap::new(),
            merge_editors: HashMap::new(),
            open_documents: None,
            merge_state: None,
            loaded: HashMap::new(),
            load_generation: 0,
            refreshing: false,
            refresh_again: false,
            pending_expand: None,
            highlighter: Highlighter::new(),
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            tui_grid: Rc::default(),
            tui_bars: Default::default(),
            tui_scroll: RowScroll::default(),
            tui_reveal: None,
            docs: DocTexts::default(),
            advance: 0.,
            cursor: None,
            stops: DiffStops::new(cx),
            ring: None,
            list_focused: false,
        };
        view.refresh(cx);
        view
    }

    /// Two texts (or more) the caller compares, every card open.
    pub fn custom(title: String, sources: Vec<DiffSource>, cx: &mut Context<Self>) -> Self {
        let mut view = DiffView {
            repo: None,
            custom_title: Some(title),
            expanded: sources.iter().map(|s| s.key.clone()).collect(),
            sources,
            rows: HashMap::new(),
            changes: HashMap::new(),
            merges: HashMap::new(),
            merge_editors: HashMap::new(),
            open_documents: None,
            merge_state: None,
            loaded: HashMap::new(),
            load_generation: 0,
            refreshing: false,
            refresh_again: false,
            pending_expand: None,
            highlighter: Highlighter::new(),
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            tui_grid: Rc::default(),
            tui_bars: Default::default(),
            tui_scroll: RowScroll::default(),
            tui_reveal: None,
            docs: DocTexts::default(),
            advance: 0.,
            cursor: None,
            stops: DiffStops::new(cx),
            ring: None,
            list_focused: false,
        };
        view.rebuild(cx);
        view
    }

    /// How the view finds the workspace's open documents.
    pub fn set_open_documents(&mut self, find: OpenDocuments) {
        self.open_documents = Some(find);
    }

    pub fn is_changed_files(&self) -> bool {
        self.custom_title.is_none()
    }

    pub fn title(&self) -> String {
        self.custom_title
            .clone()
            .unwrap_or_else(|| "Changed Files".to_string())
    }

    /// Reads the changed files again (the workspace calls this with every
    /// git refresh); the open cards' diffs are rebuilt from disk. Git runs
    /// on the background executor; the tab follows once it has answered.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.refreshing {
            self.refresh_again = true;
            return;
        }
        self.refreshing = true;
        cx.spawn(async move |this, cx| {
            let (entries, state) = cx
                .background_spawn(async move {
                    let entries = repo.status_entries().unwrap_or_default();
                    let conflicts = entries.iter().any(|e| e.status == Status::Conflict);
                    let state = conflicts.then(|| repo.merge_state()).flatten();
                    (entries, state)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.merge_state = state;
                this.apply_entries(entries, cx)
            });
        })
        .detach();
    }

    /// The changed files a refresh read: the cards, the ones that stay
    /// open, and a read of their texts.
    fn apply_entries(&mut self, mut entries: Vec<StatusEntry>, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.refreshing = false;
        if std::mem::take(&mut self.refresh_again) {
            self.refresh(cx);
        }
        entries.sort_by(|a, b| {
            a.path
                .file_name()
                .cmp(&b.path.file_name())
                .then(a.path.cmp(&b.path))
        });
        let root = repo.root.clone();
        self.sources = entries
            .into_iter()
            .map(|entry| {
                let title = entry
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let folder = entry
                    .path
                    .parent()
                    .and_then(|p| p.strip_prefix(&root).ok())
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .filter(|p| !p.is_empty());
                DiffSource {
                    key: entry.path.to_string_lossy().to_string(),
                    title,
                    folder,
                    path: Some(entry.path.clone()),
                    entry: Some(entry),
                    old: None,
                    new: None,
                }
            })
            .collect();
        let keys: Vec<String> = self.sources.iter().map(|s| s.key.clone()).collect();
        self.expanded.retain(|k| keys.contains(k));
        if let Some(key) = self
            .pending_expand
            .take()
            .and_then(|path| self.key_of(&path))
        {
            self.tui_reveal = Some(key.clone());
            self.expanded = vec![key];
        }
        if self.expanded.is_empty()
            && cx
                .global::<crate::settings::AppSettings>()
                .settings
                .ff_expand_git_diff_by_default()
        {
            self.expanded = keys;
        }
        // The texts are read again from disk and HEAD with every refresh.
        self.loaded.clear();
        self.load_generation = self.load_generation.wrapping_add(1);
        self.load_expanded(cx);
    }

    /// Reads the texts of the open cards that lack them on the background
    /// executor, then rebuilds the rows (at once when none is missing).
    fn load_expanded(&mut self, cx: &mut Context<Self>) {
        let missing: Vec<(String, StatusEntry)> = self
            .sources
            .iter()
            .filter(|s| self.expanded.contains(&s.key) && !self.loaded.contains_key(&s.key))
            .filter_map(|s| Some((s.key.clone(), s.entry.clone()?)))
            .collect();
        let Some(repo) = self.repo.clone().filter(|_| !missing.is_empty()) else {
            self.rebuild(cx);
            return;
        };
        let generation = self.load_generation;
        let three_way = true;
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    missing
                        .into_iter()
                        .map(|(key, entry)| (key, Loaded::read(&repo, &entry, three_way)))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.load_generation != generation {
                    return;
                }
                this.loaded.extend(loaded);
                this.rebuild(cx);
            });
        })
        .detach();
        self.rebuild(cx);
    }

    /// The card key of `path`. Paths compare by component (git's slashes
    /// against the editor's backslashes on Windows), so the key is looked
    /// up, not built.
    fn key_of(&self, path: &Path) -> Option<String> {
        self.sources
            .iter()
            .find(|s| s.path.as_deref() == Some(path))
            .map(|s| s.key.clone())
    }

    /// Opens the card for `path` (and closes the others, as Fleet's shot
    /// shows one open), scrolled into view; a file the running refresh has
    /// not listed yet opens once it has.
    pub fn expand(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match self.key_of(&path) {
            Some(key) => {
                self.tui_reveal = Some(key.clone());
                // The keys start on the card opened.
                self.cursor = self.sources.iter().position(|s| s.key == key);
                self.expanded = vec![key];
                self.load_expanded(cx);
            }
            None if self.refreshing => self.pending_expand = Some(path),
            None => {}
        }
    }

    fn toggle_expanded(&mut self, key: String, cx: &mut Context<Self>) {
        if let Some(ix) = self.expanded.iter().position(|k| *k == key) {
            self.expanded.remove(ix);
        } else {
            self.expanded.push(key);
        }
        self.load_expanded(cx);
    }

    /// Computes the rows of every open card whose texts have been read.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        // An open card that is being read again keeps its rows meanwhile:
        // each choice in a conflict, each change staged, reads the file
        // again, and a card emptied in between moves everything below it
        // under the pointer.
        let waiting: Vec<String> = self
            .sources
            .iter()
            .filter(|s| {
                s.entry.is_some()
                    && self.expanded.contains(&s.key)
                    && !self.loaded.contains_key(&s.key)
            })
            .map(|s| s.key.clone())
            .collect();
        self.rows.retain(|key, _| waiting.contains(key));
        self.changes.retain(|key, _| waiting.contains(key));
        self.merges.retain(|key, _| waiting.contains(key));
        let theme = cx.global::<Theme>().clone();
        for ix in 0..self.sources.len() {
            let key = self.sources[ix].key.clone();
            if !self.expanded.contains(&key) {
                continue;
            }
            let language = self.sources[ix]
                .path
                .as_deref()
                .and_then(Language::from_path);
            // A conflict in three panes.
            if let Some(conflict) = self.loaded.get(&key).and_then(|l| l.conflict.clone()) {
                // The result so far is the document of these stages.
                let card = self.merge_card(&key, conflict, language, &theme, cx);
                self.rows.remove(&key);
                self.changes.remove(&key);
                self.merges.insert(key, card);
                continue;
            }
            let Some((old, new, hunks)) = self.texts(ix) else {
                continue;
            };
            self.merges.remove(&key);
            let mut old_lines = old.as_deref().map(lines).unwrap_or_default();
            let mut new_lines = new.as_deref().map(lines).unwrap_or_default();
            let old_spans = old
                .as_deref()
                .zip(language)
                .map(|(t, l)| self.highlighter.highlight(l, t.as_bytes()))
                .unwrap_or_default();
            let new_spans = new
                .as_deref()
                .zip(language)
                .map(|(t, l)| self.highlighter.highlight(l, t.as_bytes()))
                .unwrap_or_default();
            // Git's own hunks pair the rows for a repository change (Fleet's
            // pairing); a custom diff, or hunks that do not fit, use WEEP's.
            let from_git =
                hunks.and_then(|hunks| ops_from_hunks(&hunks, old_lines.len(), new_lines.len()));
            let mut ops = from_git.unwrap_or_else(|| diff_lines(&old_lines, &new_lines));
            match phantoms(old.as_deref(), new.as_deref()) {
                (Some(o), Some(n)) => {
                    old_lines.push(o);
                    new_lines.push(n);
                    ops.push(LineOp::Keep(old_lines.len() - 1, new_lines.len() - 1));
                }
                (Some(o), None) => {
                    old_lines.push(o);
                    ops.push(LineOp::Remove(old_lines.len() - 1));
                }
                (None, Some(n)) => {
                    new_lines.push(n);
                    ops.push(LineOp::Add(new_lines.len() - 1));
                }
                (None, None) => {}
            }
            let side = |lines: &[Line], spans: &[Span], row: usize| -> Side {
                styled_side(lines, spans, row, &theme, cx)
            };
            let rows = build_rows(&ops, |op| match op {
                LineOp::Keep(o, n) => (
                    Some(side(&old_lines, &old_spans, o)),
                    Some(side(&new_lines, &new_spans, n)),
                ),
                LineOp::Remove(o) => (Some(side(&old_lines, &old_spans, o)), None),
                LineOp::Add(n) => (None, Some(side(&new_lines, &new_spans, n))),
            });
            self.rows.insert(key.clone(), rows);
            // What a change's "»" reverts against: a tracked file's two texts.
            match (old, new) {
                (Some(old), Some(new)) if self.sources[ix].entry.is_some() => {
                    self.docs.shown.insert(key.clone(), (old, new));
                }
                _ => {
                    self.docs.shown.remove(&key);
                }
            }
            // The same runs `build_rows` numbers: one change per run.
            self.changes.insert(key, changes_from_ops(&ops));
        }
        let merges = &self.merges;
        self.merge_editors.retain(|key, _| merges.contains_key(key));
        let changes = &self.changes;
        self.docs.shown.retain(|key, _| changes.contains_key(key));
        cx.notify();
    }

    /// The open documents' texts, by path (the workspace hands every one
    /// with each git refresh); the open cards follow them.
    pub fn set_documents(&mut self, live: HashMap<PathBuf, String>, cx: &mut Context<Self>) {
        if live != self.docs.live {
            self.docs.live = live;
            self.rebuild(cx);
        }
    }

    /// One document's text after an edit (None once it is closed).
    pub fn set_document(&mut self, path: PathBuf, text: Option<String>, cx: &mut Context<Self>) {
        if self.docs.live.get(&path) == text.as_ref() {
            return;
        }
        match text {
            Some(text) => self.docs.live.insert(path.clone(), text),
            None => self.docs.live.remove(&path),
        };
        if self
            .key_of(&path)
            .is_some_and(|key| self.expanded.contains(&key))
        {
            self.rebuild(cx);
        }
    }

    /// The open document's text in place of the disk's, when it differs.
    fn unsaved_text(&self, ix: usize) -> Option<&String> {
        let source = &self.sources[ix];
        let disk = self.loaded.get(&source.key)?.new.as_deref()?;
        let live = self.docs.live.get(source.path.as_ref()?)?;
        (!same_text(live, disk)).then_some(live)
    }

    /// Whether card `ix`'s changes have a "»": a tracked file of the
    /// repository on both sides, outside a merge.
    fn revertable(&self, ix: usize) -> bool {
        let source = &self.sources[ix];
        source.path.is_some()
            && !Self::is_conflict(source)
            && !self.merging()
            && self.docs.shown.contains_key(&source.key)
    }

    /// The old side's "»": change `change` of card `ix` reverted in the
    /// file's document (one undo step, left unsaved), with no dialog
    /// (hunk-05); the workspace opens a document when none is.
    fn revert_change(&mut self, ix: usize, change: usize, cx: &mut Context<Self>) {
        if !self.revertable(ix) {
            return;
        }
        let source = &self.sources[ix];
        let (Some(path), Some((old, new)), Some(change)) = (
            source.path.clone(),
            self.docs.shown.get(&source.key),
            self.changes.get(&source.key).and_then(|c| c.get(change)),
        ) else {
            return;
        };
        let text = weep_git::revert_change(old, new, change);
        let shown = new.clone();
        self.docs.current = None;
        cx.emit(DiffViewEvent::RevertChange { path, shown, text });
    }

    /// `git/revert` with the tab focused: the change last clicked, else
    /// the files (the workspace's own handler).
    fn revert_current(&mut self, cx: &mut Context<Self>) -> bool {
        match self.docs.current {
            Some((ix, change)) if ix < self.sources.len() && self.revertable(ix) => {
                self.revert_change(ix, change, cx);
                true
            }
            _ => false,
        }
    }

    /// The two texts of a source and git's hunks: its own texts, or what
    /// `load_expanded` read of HEAD and the disk (None until it has).
    #[allow(clippy::type_complexity)]
    fn texts(
        &self,
        ix: usize,
    ) -> Option<(Option<String>, Option<String>, Option<Vec<weep_git::Hunk>>)> {
        let source = &self.sources[ix];
        if source.old.is_some() || source.new.is_some() {
            return Some((source.old.clone(), source.new.clone(), None));
        }
        let loaded = self.loaded.get(&source.key)?;
        // An edited document: WEEP's own pairing, git's hunks being the disk's.
        if let Some(live) = self.unsaved_text(ix) {
            return Some((loaded.old.clone(), Some(live.clone()), None));
        }
        Some((loaded.old.clone(), loaded.new.clone(), loaded.hunks.clone()))
    }

    fn stage_toggle(&mut self, entry: StatusEntry, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        // A conflict is not staged, it is marked resolved (the tui skin's
        // button comes this way; Fleet's card has no checkbox for it).
        if entry.status == Status::Conflict {
            let card = self
                .sources
                .iter()
                .position(|s| s.path.as_deref() == Some(entry.path.as_path()));
            if let Some(card) = card {
                self.merge_act(card, MergeAct::MarkResolved, cx);
            }
            return;
        }
        let result = if entry.fully_staged() {
            repo.unstage(&[entry.path])
        } else {
            repo.stage(&[entry.path])
        };
        if let Err(e) = result {
            eprintln!("weep: {e:#}");
        }
        cx.emit(DiffViewEvent::Changed);
    }

    /// How much of change `hunk` of card `ix` the index holds, as its
    /// checkbox shows it; the file's own state when git's diffs against the
    /// index have no hunk there (an untracked file, a binary one, or rows
    /// paired differently), where the checkbox stages the file.
    fn hunk_state(&self, ix: usize, hunk: usize) -> (CheckState, Option<Staging>) {
        let source = &self.sources[ix];
        // git's index diffs number the disk's rows, not an edited document's.
        let staging = self
            .loaded
            .get(&source.key)
            .filter(|_| self.unsaved_text(ix).is_none())
            .and_then(|l| l.index.as_ref())
            .zip(self.changes.get(&source.key).and_then(|c| c.get(hunk)))
            .and_then(|(diff, change)| diff.staging(change));
        let state = match staging {
            Some(Staging::Staged) => CheckState::All,
            Some(Staging::Partly) => CheckState::Some,
            Some(Staging::Unstaged) => CheckState::Off,
            None => CheckState::of(source.entry.as_ref()),
        };
        (state, staging)
    }

    /// A change's checkbox: stages what of it is not staged, or unstages it
    /// when all of it is (git runs on the background executor); without
    /// hunks of git's there, the file's checkbox.
    fn hunk_toggle(&mut self, ix: usize, hunk: usize, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let Some(entry) = self.sources[ix].entry.clone() else {
            return;
        };
        // The card shows the document's edits (a "»" leaves one unsaved),
        // git's hunks number the disk's rows: the click saves the document,
        // and the next stages the change on what the card shows then.
        // Without this the click fell through to the file's checkbox and
        // staged the disk's whole file, the reverted change too (M10
        // walkthrough).
        if self.unsaved_text(ix).is_some() {
            let path = self.sources[ix].path.clone();
            let document = self
                .open_documents
                .clone()
                .zip(path.clone())
                .and_then(|(find, path)| find(&path, cx));
            if let (Some(document), Some(path)) = (document, path) {
                let settings = crate::settings::for_path(cx, &path).clone();
                document.update(cx, |doc, cx| {
                    if let Err(e) = doc.save(&[], &settings, cx) {
                        eprintln!("weep: {e:#}");
                    }
                });
            }
            cx.emit(DiffViewEvent::Changed);
            return;
        }
        let (state, staging) = self.hunk_state(ix, hunk);
        let change = self
            .changes
            .get(&self.sources[ix].key)
            .and_then(|c| c.get(hunk))
            .cloned();
        let (Some(_), Some(change)) = (staging, change) else {
            self.stage_toggle(entry, cx);
            return;
        };
        let unstage = state == CheckState::All;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if unstage {
                        repo.unstage_hunk(&entry, &change)
                    } else {
                        repo.stage_hunk(&entry, &change)
                    }
                })
                .await;
            if let Err(e) = result {
                eprintln!("weep: {e:#}");
            }
            let _ = this.update(cx, |_, cx| cx.emit(DiffViewEvent::Changed));
        })
        .detach();
    }

    fn stage_toggle_all(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        // Not the conflicts: adding one says it is resolved, markers and all.
        let entries: Vec<&StatusEntry> = self
            .sources
            .iter()
            .filter_map(|s| s.entry.as_ref())
            .filter(|e| e.status != Status::Conflict)
            .collect();
        if entries.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let result = if entries.iter().all(|e| e.fully_staged()) {
            repo.unstage(&paths)
        } else {
            repo.stage(&paths)
        };
        if let Err(e) = result {
            eprintln!("weep: {e:#}");
        }
        cx.emit(DiffViewEvent::Changed);
    }
}

/// One line of a text as a diff row's half: its number and its text in
/// the file's syntax colours.
fn styled_side(lines: &[Line], spans: &[Span], row: usize, theme: &Theme, cx: &App) -> Side {
    let line = &lines[row];
    let local: Vec<(std::ops::Range<usize>, &'static str)> = spans
        .iter()
        .filter(|s| s.range.start < line.end && s.range.end > line.start)
        .map(|s| {
            (
                s.range.start.max(line.start) - line.start..s.range.end.min(line.end) - line.start,
                s.attribute,
            )
        })
        .collect();
    let (text, runs) = styled_line(&line.text, &local, theme, cx);
    Side {
        number: row + 1,
        text: text.into(),
        runs,
    }
}

/// Fleet's disabled secondary button (the Git tool's Continue while a
/// conflict is left, "Merge Simple Changes" with none): no fill, a 1 px
/// `button.secondary.border.disabled` border, the label in
/// `button.secondary.text.disabled`; it takes no click.
pub(crate) fn disabled_button(
    id: impl Into<ElementId>,
    label: SharedString,
    theme: &Theme,
    m: &Metrics,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(m.button_height))
        .px(px(m.text_button_pad_x + m.button_pad_x))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(m.button_radius))
        .border_1()
        .border_color(theme.button_secondary_border_disabled)
        .text_color(theme.button_secondary_text_disabled)
        .whitespace_nowrap()
        .child(label)
}

/// A line of a text with its byte range in it.
struct Line {
    text: String,
    start: usize,
    end: usize,
}

impl PartialEq for Line {
    fn eq(&self, other: &Line) -> bool {
        self.text == other.text
    }
}

fn lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut start = 0;
    for raw in text.split_inclusive('\n') {
        let end = start + raw.len();
        let body = raw.strip_suffix('\n').unwrap_or(raw);
        let body = body.strip_suffix('\r').unwrap_or(body);
        out.push(Line {
            text: body.to_string(),
            start,
            end: start + body.len(),
        });
        start = end;
    }
    out
}

/// The empty last line an editor shows after a final newline; appended
/// after the diff so that both texts' phantoms pair as context (Fleet's
/// shot numbers the row after an added last line, no checkbox).
fn phantom(text: &str) -> Option<Line> {
    (text.ends_with('\n') || text.is_empty()).then(|| Line {
        text: String::new(),
        start: text.len(),
        end: text.len(),
    })
}

/// Both texts' phantoms, when both texts are there. A new or deleted file
/// has one side only: its phantom would be a change of its own, a row
/// with a checkbox and one line too many in the count (seen on a screen:
/// an untracked one-line file showed "+2" and an empty added row 2).
fn phantoms(old: Option<&str>, new: Option<&str>) -> (Option<Line>, Option<Line>) {
    match (old, new) {
        (Some(old), Some(new)) => (phantom(old), phantom(new)),
        _ => (None, None),
    }
}

/// Pairs the diff's ops into side-by-side rows: a run of removes and adds
/// becomes max(removes, adds) rows; unchanged lines stay only within
/// `DIFF_CONTEXT_AFTER` rows after a change or `DIFF_CONTEXT_LINES` before
/// one, and the first and last rows always (Fleet's `hunks` card: lines
/// 11-14 after the added pair, 17-19 before the deleted line, the last
/// row 28 after the fold), the rest folding into one `Collapsed` row.
fn build_rows(
    ops: &[LineOp],
    mut make: impl FnMut(LineOp) -> (Option<Side>, Option<Side>),
) -> Vec<DiffRow> {
    let n = ops.len();
    let changed: Vec<bool> = ops
        .iter()
        .map(|op| !matches!(op, LineOp::Keep(..)))
        .collect();
    let any_change = changed.iter().any(|c| *c);
    let visible = |i: usize| -> bool {
        if !any_change || i == 0 || i + 1 == n {
            return true;
        }
        let after = (i.saturating_sub(DIFF_CONTEXT_AFTER)..i).any(|j| changed[j]);
        let before = (i + 1..=(i + DIFF_CONTEXT_LINES).min(n - 1)).any(|j| changed[j]);
        after || before
    };
    let mut rows = Vec::new();
    let mut i = 0;
    let mut hunk = 0;
    while i < n {
        if changed[i] {
            let mut removes = Vec::new();
            let mut adds = Vec::new();
            while i < n && changed[i] {
                match ops[i] {
                    LineOp::Remove(_) => removes.push(make(ops[i]).0),
                    LineOp::Add(_) => adds.push(make(ops[i]).1),
                    LineOp::Keep(..) => {}
                }
                i += 1;
            }
            let count = removes.len().max(adds.len());
            let tone = match (removes.is_empty(), adds.is_empty()) {
                (true, _) => Tone::Added,
                (_, true) => Tone::Deleted,
                _ => Tone::Modified,
            };
            let texts = |sides: &[Option<Side>]| -> Vec<String> {
                sides
                    .iter()
                    .map(|s| s.as_ref().map(|s| s.text.to_string()).unwrap_or_default())
                    .collect()
            };
            let (old_texts, new_texts) = (texts(&removes), texts(&adds));
            let (mut old_words, mut new_words) = change_words(
                &old_texts.iter().map(String::as_str).collect::<Vec<_>>(),
                &new_texts.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            let mut removes = removes.into_iter();
            let mut adds = adds.into_iter();
            for r in 0..count {
                let take = |words: &mut Vec<Vec<_>>| {
                    words.get_mut(r).map(std::mem::take).unwrap_or_default()
                };
                rows.push(DiffRow::Pair {
                    old: removes.next().flatten(),
                    new: adds.next().flatten(),
                    changed: true,
                    hunk: (r == 0).then_some(hunk),
                    look: Some(RowLook {
                        change: hunk,
                        tone,
                        first: r == 0,
                        last: r + 1 == count,
                        old_words: take(&mut old_words),
                        new_words: take(&mut new_words),
                    }),
                });
            }
            hunk += 1;
        } else if visible(i) {
            let (old, new) = make(ops[i]);
            rows.push(DiffRow::Pair {
                old,
                new,
                changed: false,
                hunk: None,
                look: None,
            });
            i += 1;
        } else {
            match rows.last_mut() {
                Some(DiffRow::Collapsed(n)) => *n += 1,
                _ => rows.push(DiffRow::Collapsed(1)),
            }
            i += 1;
        }
    }
    rows
}

impl DiffView {
    /// Whether `stop` is the cursor card `ix`'s and holds the focus.
    pub(crate) fn rings(&self, ix: usize, stop: DiffStop) -> bool {
        self.cursor == Some(ix) && self.ring == Some(stop)
    }

    /// `element` as the stop `stop` when card `ix` is the cursor's, else
    /// as it is (only the cursor card's buttons take the focus).
    pub(crate) fn card_stop<E: InteractiveElement + ParentElement>(
        &self,
        ix: usize,
        stop: DiffStop,
        element: E,
        press: impl Fn(&mut DiffView, &mut Context<DiffView>) + 'static,
        cx: &Context<Self>,
    ) -> E {
        if self.cursor != Some(ix) {
            return element;
        }
        let entity = cx.entity();
        focus_cycle::stop(element, self.stops.handle(stop), move |_, cx| {
            entity.update(cx, |this, cx| press(this, cx))
        })
    }

    /// Tab's stops: the cards, the header's check box, then the cursor
    /// card's pencil and Revert (Mark Resolved), and on an open conflict
    /// its Accept buttons, "Merge Simple Changes" and the result.
    fn focus_stops(&self, cx: &App) -> Vec<FocusHandle> {
        let st = &self.stops;
        let mut out = vec![self.focus_handle.clone()];
        let has_entries = self.sources.iter().any(|s| s.entry.is_some());
        if self.is_changed_files() && !self.merging() && has_entries {
            out.push(st.check_all.clone());
        }
        let Some(ix) = self.cursor.filter(|ix| *ix < self.sources.len()) else {
            return out;
        };
        let source = &self.sources[ix];
        if source.path.is_some() {
            out.push(st.edit.clone());
        }
        if Self::is_conflict(source) || source.entry.is_some() {
            out.push(st.revert.clone());
        }
        let open = self.expanded.contains(&source.key);
        if let Some(card) = self.merges.get(&source.key).filter(|_| open) {
            out.push(st.accept[0].clone());
            let merge = &card.conflict.merge;
            if !merge.whole && merge.simple_left(None) > 0 {
                out.push(st.simple.clone());
            }
            out.push(st.accept[1].clone());
            if let Some(me) = self.merge_editors.get(&source.key) {
                out.push(me.editor.read(cx).focus_handle(cx));
            }
        }
        out
    }

    fn focus_next(&mut self, _: &FocusNext, window: &mut Window, cx: &mut Context<Self>) {
        let stops = self.focus_stops(cx);
        focus_cycle::step(&stops, true, window, cx);
        cx.notify();
    }

    fn focus_prev(&mut self, _: &FocusPrev, window: &mut Window, cx: &mut Context<Self>) {
        let stops = self.focus_stops(cx);
        focus_cycle::step(&stops, false, window, cx);
        cx.notify();
    }

    /// An Accept button pressed by a key: its menu under it.
    pub(crate) fn press_accept(&mut self, card: usize, k: usize, cx: &mut Context<Self>) {
        let position = self.stops.accept_at.get()[k.min(1)].bottom_left();
        let side = if k == 0 {
            weep_git::Side::Ours
        } else {
            weep_git::Side::Theirs
        };
        cx.emit(DiffViewEvent::MergeMenu {
            position,
            card,
            side,
        });
    }
}

/// The cards walk with the keys (the keyboard probe: F4 on a card opens the
/// file); the cards' own editors keep their keys.
impl crate::list::ListKeys for DiffView {
    fn list_len(&mut self, _: &mut Context<Self>) -> usize {
        self.sources.len()
    }
    fn list_cursor(&mut self, _: &mut Context<Self>) -> Option<usize> {
        self.cursor
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        self.cursor = Some(ix);
        if Skin::current(cx) == Skin::Tui {
            self.tui_reveal = self.sources.get(ix).map(|s| s.key.clone());
        } else {
            self.scroll.scroll_to_item(ix);
        }
        cx.notify();
    }
    fn list_focus(&self) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
    /// Left closes the card, Right opens it.
    fn list_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.cursor_key().filter(|k| self.expanded.contains(k)) {
            self.toggle_expanded(key, cx);
        }
    }
    fn list_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.cursor_key().filter(|k| !self.expanded.contains(k)) {
            self.toggle_expanded(key, cx);
        }
    }
    /// Enter opens or closes the card, as a click on its header.
    fn list_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.cursor_key() {
            self.toggle_expanded(key, cx);
        }
    }
    /// Space stages the card's file or unstages it, as its check box.
    fn list_toggle(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.merging() {
            return;
        }
        let entry = self
            .cursor
            .and_then(|ix| self.sources.get(ix))
            .filter(|s| !Self::is_conflict(s))
            .and_then(|s| s.entry.clone());
        if let Some(entry) = entry {
            self.stage_toggle(entry, cx);
        }
    }
    /// F4 opens the file itself (the keyboard probe), as the pencil.
    fn list_navigate_edit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let path = self
            .cursor
            .and_then(|ix| self.sources.get(ix))
            .and_then(|s| s.path.clone());
        if let Some(path) = path {
            cx.emit(DiffViewEvent::Open(path));
        }
    }
}

impl DiffView {
    fn cursor_key(&self) -> Option<String> {
        self.cursor
            .and_then(|ix| self.sources.get(ix))
            .map(|s| s.key.clone())
    }
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.cursor.is_some_and(|ix| ix >= self.sources.len()) {
            self.cursor = self.sources.len().checked_sub(1);
        }
        self.ring = self.stops.focused(window);
        self.list_focused = self.focus_handle.is_focused(window);
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let font_size = TextMetrics::current(cx).font_size;
        self.advance = {
            let text = cx.text_system();
            let id = text.resolve_font(&gpui::font(theme.mono_font.clone()));
            text.advance(id, px(font_size), 'W')
                .map(|s| f32::from(s.width))
                .unwrap_or(font_size * 0.6)
        };
        let entity = cx.entity();
        let entries: Vec<&StatusEntry> = self
            .sources
            .iter()
            .filter_map(|s| s.entry.as_ref())
            .collect();
        let staged = entries.iter().filter(|e| e.staged).count();
        let all = CheckState::of(entries.iter().copied());
        let count: SharedString = if self.is_changed_files() {
            format!("{staged}/{} files", entries.len()).into()
        } else {
            format!(
                "{} file{}",
                self.sources.len(),
                if self.sources.len() == 1 { "" } else { "s" }
            )
            .into()
        };
        let all_entity = entity.clone();
        let header = div()
            .flex_shrink_0()
            .mt(px(m.diff_header_top))
            .h(px(m.diff_header_height))
            .pl(px(m.diff_header_check_x))
            .flex()
            .items_center()
            .gap(px(m.git_count_gap))
            .when(self.is_changed_files() && !self.merging(), |d| {
                d.child(focus_cycle::check_ring(
                    focus_cycle::stop(
                        checkbox("diff-check-all", all, &theme, &m)
                            .size(px(m.diff_checkbox))
                            .on_click(move |_, _, cx| {
                                all_entity.update(cx, |this, cx| this.stage_toggle_all(cx))
                            }),
                        &self.stops.check_all,
                        {
                            let entity = entity.clone();
                            move |_, cx| entity.update(cx, |this, cx| this.stage_toggle_all(cx))
                        },
                    ),
                    self.ring == Some(DiffStop::CheckAll),
                    all != CheckState::Off,
                    3. * m.zoom,
                    &theme,
                    &m,
                ))
            })
            .child(div().text_color(theme.text_primary).child(count));

        let cards: Vec<gpui::AnyElement> = self
            .sources
            .iter()
            .enumerate()
            .map(|(ix, source)| {
                let open = self.expanded.contains(&source.key);
                let rows = self.rows.get(&source.key);
                self.render_card(ix, source, open, rows, font_size, &theme, &m, cx)
            })
            .collect();

        crate::list::keys(div(), cx)
            .key_context(crate::list::context("DiffView"))
            .on_action(cx.listener(|this, _: &GitRevert, _, cx| {
                if !this.revert_current(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .child(header)
            .child(focus_cycle::scrolls(&self.scroll))
            .child(
                div()
                    .id("diff-cards")
                    .flex_1()
                    .min_h_0()
                    .px(px(m.diff_card_inset))
                    .pt(px(m.diff_card_gap))
                    .pb(px(m.diff_card_inset))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap(px(m.diff_card_gap))
                    .children(cards),
            )
            .child(focus_cycle::scrolls_end())
            .into_any_element()
    }
}

impl DiffView {
    /// One file's card: its header row, and the diff when open.
    #[allow(clippy::too_many_arguments)]
    fn render_card(
        &self,
        ix: usize,
        source: &DiffSource,
        open: bool,
        rows: Option<&Vec<DiffRow>>,
        font_size: f32,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let entity = cx.entity();
        let name: SharedString = source.title.clone().into();
        let name_color = source
            .entry
            .as_ref()
            .map(|e| status_text_color(e.status, theme))
            .unwrap_or(theme.text_primary);
        let old_name: Option<SharedString> = source
            .entry
            .as_ref()
            .and_then(|e| e.old_path.as_ref())
            .map(|p| {
                format!(
                    "({})",
                    p.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                )
                .into()
            });
        let folder: Option<SharedString> = source.folder.clone().map(Into::into);
        // A conflict in three panes: what is left of it after the name.
        let merge_card = self.merges.get(&source.key).filter(|_| open);
        let key = source.key.clone();
        let toggle = entity.clone();
        let (check_x, icon_x) = if open {
            (m.diff_card_check_x, m.diff_card_icon_x)
        } else {
            (m.diff_collapsed_check_x, m.diff_collapsed_icon_x)
        };
        let header = div()
            .id(ElementId::NamedInteger(
                "diff-card-header".into(),
                ix as u64,
            ))
            .h(px(if open {
                m.diff_card_header
            } else {
                m.diff_collapsed_row
            }))
            .flex_shrink_0()
            .pl(px(check_x))
            .flex()
            .items_center()
            .cursor_pointer()
            .when(open, |d| {
                d.bg(theme.list_bg_focused)
                    .rounded_t(px(m.diff_card_radius))
            })
            .when(!open, |d| {
                d.border_b_1()
                    .border_color(theme.separator)
                    .hover(|s| s.bg(theme.list_bg_hovered))
            })
            .on_click(move |_, _, cx| {
                let key = key.clone();
                toggle.update(cx, |this, cx| {
                    this.cursor = Some(ix);
                    this.toggle_expanded(key, cx)
                });
            });
        let header = focus_cycle::ring(
            header,
            self.cursor == Some(ix) && self.list_focused,
            m.diff_card_radius,
            theme,
            m,
        );
        let mut header = header;
        // A conflicted file has no checkbox and its icon stands where the
        // box would; while a conflict is left no file has one (merge-03).
        let conflict = Self::is_conflict(source);
        let merging = self.merging();
        if conflict {
        } else if let Some(entry) = source.entry.clone().filter(|_| !merging) {
            let stage = entity.clone();
            let state = CheckState::of([&entry]);
            header = header.child(
                checkbox(
                    ElementId::NamedInteger("diff-card-check".into(), ix as u64),
                    state,
                    theme,
                    m,
                )
                .size(px(m.diff_checkbox))
                .on_click(move |_, _, cx| {
                    // Staging, not the header's open/close.
                    cx.stop_propagation();
                    let entry = entry.clone();
                    stage.update(cx, |this, cx| this.stage_toggle(entry, cx));
                }),
            );
        } else {
            header = header.child(div().size(px(m.diff_checkbox)));
        }
        header = header
            .child(
                div()
                    .ml(px(if conflict {
                        0.
                    } else {
                        icon_x - check_x - m.diff_checkbox
                    }))
                    .size(px(m.icon_size))
                    .flex_shrink_0()
                    .child(icon(file_icon(&name), m.icon_size, theme.icon_secondary)),
            )
            .child(
                div()
                    .ml(px(m.diff_card_name_x - icon_x - m.icon_size))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(m.git_old_name_gap))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(div().text_color(name_color).child(name))
                    .children(old_name.map(|o| {
                        div()
                            .text_color(theme.text_secondary)
                            .line_through()
                            .child(o)
                    }))
                    .children(folder.map(|f| div().text_color(theme.text_secondary).child(f))),
            );
        if let Some(path) = source.path.clone() {
            let open_entity = entity.clone();
            let press_path = path.clone();
            let pencil = self.card_stop(
                ix,
                DiffStop::Edit,
                div()
                    .id(ElementId::NamedInteger("diff-edit".into(), ix as u64))
                    .size(px(m.button_height))
                    .mr(px(m.diff_pencil_gap))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(m.button_radius))
                    .hover(|s| s.bg(theme.ghost_hovered))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let path = path.clone();
                        open_entity.update(cx, |_, cx| cx.emit(DiffViewEvent::Open(path)));
                    })
                    .child(icon(
                        "expui/general/edit",
                        m.icon_size,
                        theme.icon_secondary,
                    )),
                move |_, cx| cx.emit(DiffViewEvent::Open(press_path.clone())),
                cx,
            );
            header = header.child(focus_cycle::ring(
                pencil,
                self.rings(ix, DiffStop::Edit),
                m.button_radius,
                theme,
                m,
            ));
        }
        if conflict {
            // "Mark Resolved" in Revert's place (merge-03).
            let resolve = entity.clone();
            header = header.child(
                self.card_stop(
                    ix,
                    DiffStop::Revert,
                    crate::dialog::button(
                        ElementId::NamedInteger("diff-mark-resolved".into(), ix as u64),
                        "Mark Resolved".into(),
                        crate::dialog::ButtonKind::Secondary,
                        self.rings(ix, DiffStop::Revert),
                        theme,
                        m,
                    )
                    .w(px(m.merge_mark_width))
                    .mr(px(m.diff_card_inset / 6.))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        resolve.update(cx, |this, cx| {
                            this.merge_act(ix, MergeAct::MarkResolved, cx)
                        });
                    }),
                    move |this, cx| this.merge_act(ix, MergeAct::MarkResolved, cx),
                    cx,
                ),
            );
        } else if let Some(entry) = source.entry.clone() {
            let revert = entity.clone();
            let press_entry = entry.clone();
            header = header.child(
                self.card_stop(
                    ix,
                    DiffStop::Revert,
                    crate::dialog::button(
                        ElementId::NamedInteger("diff-revert".into(), ix as u64),
                        "Revert".into(),
                        crate::dialog::ButtonKind::Secondary,
                        self.rings(ix, DiffStop::Revert),
                        theme,
                        m,
                    )
                    .w(px(m.diff_revert_width))
                    .mr(px(m.diff_card_inset / 6.))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let entry = entry.clone();
                        revert.update(cx, |_, cx| cx.emit(DiffViewEvent::Revert(entry)));
                    }),
                    move |_, cx| cx.emit(DiffViewEvent::Revert(press_entry.clone())),
                    cx,
                ),
            );
        } else {
            header = header.child(div().w(px(m.diff_card_inset)));
        }

        let mut card = div().flex_shrink_0().flex().flex_col().child(header);
        if open {
            card = card.child(
                div()
                    .h(px(m.diff_strip))
                    .flex_shrink_0()
                    .bg(theme.background_secondary),
            );
            let body = match merge_card {
                Some(merge) => self.merge_body(ix, merge, theme, m, cx),
                None => div()
                    .flex()
                    .flex_col()
                    .font_family(theme.mono_font.clone())
                    .text_size(px(font_size))
                    .line_height(px(m.diff_row))
                    .children(
                        rows.into_iter()
                            .flatten()
                            .enumerate()
                            .map(|(r, row)| self.render_row(ix, r, row, theme, m, cx)),
                    )
                    .into_any_element(),
            };
            card = card.child(body);
        }
        card.into_any_element()
    }

    /// One row of the side-by-side diff, or the wavy fold between runs.
    fn render_row(
        &self,
        card: usize,
        r: usize,
        row: &DiffRow,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let id = ElementId::NamedInteger(format!("diff-row-{card}").into(), r as u64);
        match row {
            DiffRow::Collapsed(_) => {
                let color = theme.separator;
                div()
                    .id(id)
                    .h(px(m.diff_row))
                    .flex_shrink_0()
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| paint_wave(bounds, color, window),
                        )
                        .size_full(),
                    )
                    .into_any_element()
            }
            DiffRow::Pair {
                old,
                new,
                hunk,
                look,
                ..
            } => {
                let text_of = new
                    .as_ref()
                    .or(old.as_ref())
                    .map(|s| s.text.to_string())
                    .unwrap_or_default();
                let menu = cx.entity();
                let entry = self.sources[card].entry.as_ref();
                let stage = cx.entity();
                let advance = self.advance;
                let number = |side: &Side| {
                    div()
                        .w(px(m.diff_number_width))
                        .flex_shrink_0()
                        .text_color(theme.line_number)
                        .font_family(theme.mono_font.clone())
                        .flex()
                        .justify_end()
                        .child(SharedString::from(side.number.to_string()))
                };
                let text = |side: &Side| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(theme.editor_text)
                        .child(StyledText::new(side.text.clone()).with_runs(side.runs.clone()))
                };
                // The change's wash, a rect inset from the card's edge and
                // the separator and rounded at the change's ends, and its
                // changed words over it (M10 diff forms, hunk-01).
                let wash = |outer_left: bool| {
                    look.as_ref().map(|look| {
                        let (left, right) = if outer_left {
                            (m.diff_wash_edge, m.diff_wash_inset)
                        } else {
                            (m.diff_wash_inset, m.diff_wash_edge)
                        };
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(left))
                            .right(px(right))
                            .bg(look.tone.wash(theme))
                            .when(look.first, |d| d.rounded_t(px(m.diff_wash_radius)))
                            .when(look.last, |d| d.rounded_b(px(m.diff_wash_radius)))
                    })
                };
                let words =
                    |side: Option<&Side>, words: &[(std::ops::Range<usize>, Tone)], x: f32| {
                        let text = side.map(|s| s.text.clone()).unwrap_or_default();
                        words
                            .iter()
                            .map(|(range, tone)| {
                                let col = |b: usize| text.get(..b).map_or(0, |t| t.chars().count());
                                let (start, end) = (col(range.start), col(range.end));
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(px(x + start as f32 * advance))
                                    .w(px((end - start) as f32 * advance))
                                    .rounded(px(m.diff_word_radius))
                                    .bg(tone.word(theme))
                            })
                            .collect::<Vec<_>>()
                    };
                let no_words = Vec::new();
                let (old_words, new_words) = look
                    .as_ref()
                    .map_or((&no_words, &no_words), |l| (&l.old_words, &l.new_words));
                // The change's "»" on its first row, in the old numbers'
                // place, centred on their right edge (hunk-01, -02): it
                // reverts the change in the document.
                let arrow = match (*hunk, self.revertable(card)) {
                    (Some(h), true) => {
                        let revert = cx.entity();
                        let chord = hint_for(cx, "git/revert").unwrap_or_default();
                        let tooltip = Tooltip::with_shortcut("Revert", chord);
                        Some(
                            div()
                                .id(ElementId::NamedInteger(
                                    format!("diff-revert-change-{card}").into(),
                                    r as u64,
                                ))
                                .w(px(m.diff_revert_arrow_width))
                                .h(px(m.diff_revert_arrow_height))
                                .mt(px((m.diff_row - m.diff_revert_arrow_height) / 2.))
                                .mr(px(m.diff_old_number_right - m.diff_revert_arrow_width / 2.))
                                .flex_shrink_0()
                                .rounded(px(3. * m.zoom))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.ghost_hovered))
                                // Fleet's "»" is two thin chevrons, 9 x 10
                                // (hunk-02): WEEP's drawing of them.
                                .child(icon("weep/revert-change", m.icon_size, theme.text_primary))
                                .tooltip(tooltip)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    revert.update(cx, |this, cx| this.revert_change(card, h, cx));
                                }),
                        )
                    }
                    _ => None,
                };
                let old_cell = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .children(wash(true))
                    .children(words(old.as_ref(), old_words, m.diff_old_text_x))
                    // The text's inset as a spacer, not padding: padding
                    // would add to the cell's flex basis and set the
                    // separator 3.67 right of the card's middle (seen
                    // against Fleet's `hunks` card).
                    .child(div().w(px(m.diff_old_text_x)).flex_shrink_0())
                    .map(|d| match (old, arrow) {
                        (Some(side), Some(arrow)) => d.child(text(side)).child(arrow),
                        (None, Some(arrow)) => d.child(div().flex_1()).child(arrow),
                        (Some(side), None) => d
                            .child(text(side))
                            .child(number(side).mr(px(m.diff_old_number_right))),
                        (None, None) => d,
                    });
                // The change's checkbox on its first row, in the new side's
                // number column (a deletion's empty new side too): it stages
                // or unstages that change alone; its tooltip "Add" (hunk-03).
                let hunk_box = match (*hunk, entry.is_some() && !self.merging()) {
                    (Some(h), true) => {
                        let (state, _) = self.hunk_state(card, h);
                        Some(
                            checkbox(
                                ElementId::NamedInteger(
                                    format!("diff-hunk-{card}").into(),
                                    r as u64,
                                ),
                                state,
                                theme,
                                m,
                            )
                            .size(px(m.diff_checkbox))
                            .tooltip(Tooltip::text("Add"))
                            .on_click(move |_, _, cx| {
                                stage.update(cx, |this, cx| this.hunk_toggle(card, h, cx));
                            }),
                        )
                    }
                    _ => None,
                };
                let column = || {
                    div()
                        .ml(px(m.diff_new_number_right - m.diff_number_width))
                        .w(px(m.diff_number_width))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .items_center()
                        .h(px(m.diff_row))
                };
                let new_text =
                    |side: &Side| text(side).ml(px(m.diff_new_text_x - m.diff_new_number_right));
                let new_cell = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .children(wash(false))
                    .children(words(new.as_ref(), new_words, m.diff_new_text_x))
                    .map(|d| match (new, hunk_box) {
                        (Some(side), Some(b)) => d.child(column().child(b)).child(new_text(side)),
                        (Some(side), None) => d
                            .child(
                                column()
                                    .text_color(theme.line_number)
                                    .child(SharedString::from(side.number.to_string())),
                            )
                            .child(new_text(side)),
                        (None, Some(b)) => d.child(column().child(b)),
                        (None, None) => d,
                    });
                // A click on a change makes it the one `git/revert` reverts.
                let change = look.as_ref().map(|l| l.change);
                let focus = self.focus_handle.clone();
                let current = cx.entity();
                div()
                    .id(id)
                    .min_h(px(m.diff_row))
                    .flex_shrink_0()
                    .flex()
                    .items_stretch()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        window.focus(&focus, cx);
                        current.update(cx, |this, _| {
                            this.docs.current = change.map(|c| (card, c));
                        });
                    })
                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                        let position = event.position;
                        let text = text_of.clone();
                        menu.update(cx, |_, cx| {
                            cx.emit(DiffViewEvent::ContextMenu { position, text })
                        });
                    })
                    .child(old_cell)
                    .child(
                        div()
                            .w(px(m.diff_separator))
                            .flex_shrink_0()
                            .bg(theme.separator),
                    )
                    .child(new_cell)
                    .into_any_element()
            }
        }
    }
}

/// The fold between unchanged runs: Fleet's wavy separator (M10 git pass, Linux
/// at scale 2): a sine across the row's middle with a 20 px period and a
/// 2.5 px amplitude, one device pixel thick, in `separator.default`.
fn paint_wave(bounds: gpui::Bounds<Pixels>, color: Hsla, window: &mut Window) {
    const PERIOD: f32 = 20.;
    const AMPLITUDE: f32 = 2.5;
    let mid = bounds.origin.y + bounds.size.height / 2.;
    let width = f32::from(bounds.size.width);
    let at = |dx: f32| {
        let phase = dx / PERIOD * std::f32::consts::TAU;
        point(bounds.origin.x + px(dx), mid - px(AMPLITUDE * phase.sin()))
    };
    let mut path = gpui::PathBuilder::stroke(px(1. / window.scale_factor()));
    path.move_to(at(0.));
    let mut dx = 1.;
    while dx <= width {
        path.line_to(at(dx));
        dx += 1.;
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

// ---- the tui skin ------------------------------------------------------------

impl DiffView {
    /// The tab in the tui skin: a header row (`[x] 2/4 files`), then one
    /// box per file with its name and stats set into the top edge and the
    /// buttons at its right end; an open box holds the two sides split by a
    /// vertical rule that joins the frame, each with its numbers in cells.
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
        let entity = cx.entity();
        let entries: Vec<&StatusEntry> = self
            .sources
            .iter()
            .filter_map(|s| s.entry.as_ref())
            .collect();
        let staged = entries.iter().filter(|e| e.staged).count();
        let mark = CheckState::of(entries.iter().copied()).mark();
        let count: SharedString = if self.is_changed_files() {
            format!("{staged}/{} files staged", entries.len()).into()
        } else {
            format!(
                "{} file{}",
                self.sources.len(),
                if self.sources.len() == 1 { "" } else { "s" }
            )
            .into()
        };
        let all = entity.clone();
        let header = div()
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .when(self.is_changed_files() && !self.merging(), |d| {
                d.child(
                    div()
                        .id("tui-diff-check-all")
                        .ml(px(cell.w))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .text_color(theme.text_secondary)
                        .hover(|s| s.bg(theme.list_bg_hovered))
                        .on_click(move |_, _, cx| {
                            all.update(cx, |this, cx| this.stage_toggle_all(cx))
                        })
                        .child(mark),
                )
            })
            .child(
                div()
                    .ml(px(cell.w))
                    .text_color(theme.text_secondary)
                    .child(count),
            );
        // Each box under a blank row, in whole rows: where each starts.
        let visible = self.tui_grid.get().1.saturating_sub(1);
        let mut starts: Vec<usize> = Vec::new();
        let mut total = 0;
        if cols >= 12 {
            for source in &self.sources {
                starts.push(total + 1);
                total += 1 + self.tui_len(source);
            }
        }
        if let Some(ix) = self
            .tui_reveal
            .as_ref()
            .and_then(|key| self.sources.iter().position(|s| &s.key == key))
        {
            self.tui_reveal = None;
            if let Some(start) = starts.get(ix) {
                self.tui_scroll.top = *start;
            }
        }
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        let box_cols = cols;
        // Only the boxes in view, the first one shifted up by its rows above.
        let mut boxes: Vec<gpui::AnyElement> = Vec::new();
        let mut first: Option<usize> = None;
        for (ix, source) in self.sources.iter().enumerate() {
            let Some(&start) = starts.get(ix) else {
                break;
            };
            let open = self.expanded.contains(&source.key);
            let rows = self.rows.get(&source.key);
            let end = start + self.tui_len(source);
            if end <= top || start > top + visible {
                continue;
            }
            first.get_or_insert(start - 1);
            boxes.push(div().h(px(cell.h)).flex_shrink_0().into_any_element());
            boxes.push(self.tui_box(ix, source, open, rows, box_cols, cell, &theme, &m, cx));
        }
        let shift = top - first.unwrap_or(top).min(top);
        crate::list::keys(div(), cx)
            .key_context(crate::list::context("DiffView"))
            .on_action(cx.listener(|this, _: &GitRevert, _, cx| {
                if !this.revert_current(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .child(skin::measure(cell, &self.tui_grid))
            .child(header)
            .child(tui_list(
                "diff-cards",
                &entity,
                |this: &mut DiffView| &mut this.tui_scroll,
                top,
                total,
                cols,
                visible,
                div()
                    .relative()
                    .size_full()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(-cell.rows(shift))
                            .flex()
                            .flex_col()
                            .children(boxes),
                    )
                    .into_any_element(),
                cell,
                &self.tui_bars,
            ))
            .into_any_element()
    }

    /// A file's box in rows with its frame: a conflict in three panes has
    /// its own rows under a row of the panes' names.
    fn tui_len(&self, source: &DiffSource) -> usize {
        let open = self.expanded.contains(&source.key);
        match self.merges.get(&source.key) {
            Some(card) if open => 2 + card.rows_len() + 1,
            _ => tui_box_rows(open, self.rows.get(&source.key)),
        }
    }

    /// One file's box, `cols` cells wide: two rows when closed.
    #[allow(clippy::too_many_arguments)]
    fn tui_box(
        &self,
        ix: usize,
        source: &DiffSource,
        open: bool,
        rows: Option<&Vec<DiffRow>>,
        cols: usize,
        cell: Cell,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let entity = cx.entity();
        let bg = theme.island_background;
        let name_color = source
            .entry
            .as_ref()
            .map(|e| status_text_color(e.status, theme))
            .unwrap_or(theme.text_primary);
        let (glyph, glyph_color) = skin::file_glyph(&source.title, theme);
        let merge_card = self.merges.get(&source.key).filter(|_| open);
        let (adds, dels) = rows.map_or((0, 0), |rows| {
            rows.iter().fold((0, 0), |(a, d), row| match row {
                DiffRow::Pair {
                    old,
                    new,
                    changed: true,
                    ..
                } => (
                    a + usize::from(new.is_some()),
                    d + usize::from(old.is_some()),
                ),
                _ => (a, d),
            })
        });
        let old_name: Option<String> = source
            .entry
            .as_ref()
            .and_then(|e| e.old_path.as_ref())
            .and_then(|p| p.file_name())
            .map(|n| format!("({})", n.to_string_lossy()));
        let span = |text: String, color| {
            div()
                .flex_shrink_0()
                .text_color(color)
                .child(SharedString::from(text))
        };
        let key = source.key.clone();
        let toggle = entity.clone();
        // The keys' card (`list.rs`): its frame in the focus colour and
        // its title filled as a focused row, the tui skin's ring.
        let at_cursor = self.cursor == Some(ix) && self.list_focused;
        let title = div()
            .id(ElementId::NamedInteger("tui-diff-title".into(), ix as u64))
            .flex()
            .flex_shrink_0()
            .cursor_pointer()
            .when(!at_cursor, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
            .on_click(move |_, _, cx| {
                let key = key.clone();
                toggle.update(cx, |this, cx| this.toggle_expanded(key, cx));
            })
            .child(span(
                format!(" {} ", if open { "▾" } else { "▸" }),
                theme.icon_secondary,
            ))
            .child(span(format!("{glyph} "), glyph_color))
            .child(span(source.title.clone(), name_color))
            .children(old_name.map(|o| span(format!(" {o}"), theme.text_secondary).line_through()))
            .children(
                source
                    .folder
                    .clone()
                    .map(|f| span(format!("  {f}"), theme.text_tertiary)),
            )
            .when(rows.is_some() && merge_card.is_none(), |d| {
                d.child(span(format!("  +{adds}"), theme.git_added_text))
                    .child(span(format!(" -{dels}"), theme.git_deleted_text))
            })
            .child(span(" ".into(), theme.text_primary));
        let title = crate::focus_cycle::tui_fill(title, at_cursor, theme);

        // The buttons at the top edge's right end.
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        let mut buttons = div()
            .absolute()
            .top_0()
            .right(cell.cols(2))
            .h(px(cell.h))
            .flex()
            .bg(bg);
        if let Some(path) = source.path.clone() {
            let open_entity = entity.clone();
            buttons = buttons.child(gap()).child(
                skin::button(
                    ElementId::NamedInteger("tui-diff-open".into(), ix as u64),
                    "Open",
                    false,
                    theme,
                    cell,
                )
                .on_click(move |_, _, cx| {
                    let path = path.clone();
                    open_entity.update(cx, |_, cx| cx.emit(DiffViewEvent::Open(path)));
                }),
            );
        }
        if Self::is_conflict(source) {
            let resolve = entity.clone();
            buttons = buttons.child(gap()).child(
                skin::button(
                    ElementId::NamedInteger("tui-diff-mark-resolved".into(), ix as u64),
                    "Mark Resolved",
                    false,
                    theme,
                    cell,
                )
                .on_click(move |_, _, cx| {
                    resolve.update(cx, |this, cx| {
                        this.merge_act(ix, MergeAct::MarkResolved, cx)
                    })
                }),
            );
        } else if let Some(entry) = source.entry.clone() {
            let stage = entity.clone();
            let revert = entity.clone();
            let revert_entry = entry.clone();
            buttons = buttons
                .child(gap())
                .child(
                    skin::button(
                        ElementId::NamedInteger("tui-diff-stage".into(), ix as u64),
                        if entry.fully_staged() {
                            "Unstage"
                        } else {
                            "Stage"
                        },
                        false,
                        theme,
                        cell,
                    )
                    .on_click(move |_, _, cx| {
                        let entry = entry.clone();
                        stage.update(cx, |this, cx| this.stage_toggle(entry, cx));
                    }),
                )
                .child(gap())
                .child(
                    skin::button(
                        ElementId::NamedInteger("tui-diff-revert".into(), ix as u64),
                        "Revert",
                        false,
                        theme,
                        cell,
                    )
                    .on_click(move |_, _, cx| {
                        let entry = revert_entry.clone();
                        revert.update(cx, |_, cx| cx.emit(DiffViewEvent::Revert(entry)));
                    }),
                );
        }
        buttons = buttons.child(gap());

        let inner = cols.saturating_sub(2);
        // The two sides and the rule between them, in body columns.
        let left = inner.saturating_sub(1) / 2;
        let right = inner.saturating_sub(left + 1);
        let digits = rows
            .into_iter()
            .flatten()
            .filter_map(|row| match row {
                DiffRow::Pair { old, new, .. } => Some(
                    old.as_ref()
                        .map_or(0, |s| s.number)
                        .max(new.as_ref().map_or(0, |s| s.number)),
                ),
                DiffRow::Collapsed(_) => None,
            })
            .max()
            .unwrap_or(1)
            .to_string()
            .len()
            .max(3);
        // The body, its rows, and the body columns of the rules between panes.
        let (body, body_rows, rules): (gpui::AnyElement, usize, Vec<usize>) = match (open, rows) {
            (true, _) if merge_card.is_some() => match merge_card {
                Some(card) => self.tui_merge(ix, card, inner, cell, theme, cx),
                None => (div().into_any_element(), 0, Vec::new()),
            },
            (false, _) => (div().into_any_element(), 0, Vec::new()),
            (true, None) => (
                div()
                    .text_color(theme.text_tertiary)
                    .child("Loading…")
                    .into_any_element(),
                1,
                Vec::new(),
            ),
            (true, Some(rows)) => (
                div()
                    .flex()
                    .flex_col()
                    .children(rows.iter().enumerate().map(|(r, row)| {
                        self.tui_row(ix, r, row, left, right, digits, cell, theme, cx)
                    }))
                    .into_any_element(),
                rows.len().max(1),
                vec![left],
            ),
        };
        let box_rows = self.tui_len(source);
        debug_assert_eq!(box_rows, body_rows + 2);
        let color = if at_cursor {
            theme.border_focused
        } else {
            theme.border
        };
        let m = *m;
        skin::boxed(
            cell,
            cols,
            box_rows,
            vec![title.into_any_element()],
            Vec::new(),
            body,
            bg,
            color,
            theme,
            m,
        )
        .when(!rules.is_empty(), |d| {
            d.child(
                canvas(
                    |_, _, _| (),
                    move |bounds: gpui::Bounds<Pixels>, _, window, _| {
                        let top = f32::from(bounds.origin.y);
                        for rule in &rules {
                            let x = f32::from(bounds.origin.x) + (1 + rule) as f32 * cell.w;
                            skin::paint_vline(
                                window,
                                x,
                                top + cell.h / 2.,
                                top + (box_rows - 1) as f32 * cell.h + cell.h / 2.,
                                cell,
                                color,
                                &m,
                            );
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
        })
        .child(buttons)
        .into_any_element()
    }

    /// One row of an open box: the old side in `left` cells, a cell for
    /// the rule, the new side in `right` cells; or the fold between hunks.
    #[allow(clippy::too_many_arguments)]
    fn tui_row(
        &self,
        card: usize,
        r: usize,
        row: &DiffRow,
        left: usize,
        right: usize,
        digits: usize,
        cell: Cell,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let id = ElementId::NamedInteger(format!("tui-diff-row-{card}").into(), r as u64);
        let half = |w: usize, content: Option<gpui::AnyElement>, wash: Option<Hsla>| {
            div()
                .w(cell.cols(w))
                .h(px(cell.h))
                .flex_shrink_0()
                .flex()
                .overflow_hidden()
                .whitespace_nowrap()
                .when_some(wash, |d, w| d.bg(w))
                .children(content)
        };
        let rule_gap = || div().w(px(cell.w)).flex_shrink_0();
        match row {
            DiffRow::Collapsed(n) => {
                let label = format!("⋯ {n} line{} ⋯", if *n == 1 { "" } else { "s" });
                let fold = |w: usize| {
                    half(
                        w,
                        Some(
                            div()
                                .w_full()
                                .flex()
                                .justify_center()
                                .text_color(theme.text_tertiary)
                                .child(SharedString::from(label.clone()))
                                .into_any_element(),
                        ),
                        None,
                    )
                };
                div()
                    .id(id)
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .flex()
                    .child(fold(left))
                    .child(rule_gap())
                    .child(fold(right))
                    .into_any_element()
            }
            DiffRow::Pair {
                old,
                new,
                hunk,
                look,
                ..
            } => {
                // The change's wash on whole cells, its changed words as
                // the cells' background over it.
                let wash: Option<Hsla> = look.as_ref().map(|l| l.tone.wash(theme));
                let number = |side: &Side| {
                    div()
                        .w(cell.cols(digits))
                        .flex_shrink_0()
                        .text_color(theme.line_number)
                        .child(SharedString::from(format!("{:>digits$}", side.number)))
                        .into_any_element()
                };
                // The number column, then the text after a blank cell.
                let side = |column: gpui::AnyElement,
                            side: Option<&Side>,
                            words: &[(std::ops::Range<usize>, Tone)]| {
                    div()
                        .flex()
                        .child(column)
                        .when_some(side, |d, side| {
                            let runs = word_runs(&side.runs, words, theme);
                            d.child(div().w(px(cell.w)).flex_shrink_0()).child(
                                div()
                                    .text_color(theme.editor_text)
                                    .child(StyledText::new(side.text.clone()).with_runs(runs)),
                            )
                        })
                        .into_any_element()
                };
                let no_words = Vec::new();
                let (old_words, new_words) = look
                    .as_ref()
                    .map_or((&no_words, &no_words), |l| (&l.old_words, &l.new_words));
                // The change's "»" in place of the old side's number on its
                // first row: it reverts the change in the document.
                let arrow = match (*hunk, self.revertable(card)) {
                    (Some(h), true) => {
                        let revert = cx.entity();
                        Some(
                            div()
                                .w(cell.cols(digits))
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .child(
                                    div()
                                        .id(ElementId::NamedInteger(
                                            format!("tui-diff-revert-{card}").into(),
                                            r as u64,
                                        ))
                                        .flex_shrink_0()
                                        .cursor_pointer()
                                        .text_color(theme.text_primary)
                                        .hover(|s| s.bg(theme.list_bg_hovered))
                                        .on_click(move |_, _, cx| {
                                            revert.update(cx, |this, cx| {
                                                this.revert_change(card, h, cx)
                                            })
                                        })
                                        .child("»"),
                                )
                                .into_any_element(),
                        )
                    }
                    _ => None,
                };
                // The change's mark (`[x]`, `[-]`, `[ ]`) in place of the new
                // side's number on its first row: it stages the change alone.
                let boxes = self.sources[card].entry.is_some() && !self.merging();
                let mark = match (*hunk, boxes) {
                    (Some(h), true) => {
                        let label = match self.hunk_state(card, h).0 {
                            CheckState::All => "[x]",
                            CheckState::Some => "[-]",
                            CheckState::Off => "[ ]",
                        };
                        let stage = cx.entity();
                        Some(
                            div()
                                .w(cell.cols(digits))
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .child(
                                    div()
                                        .id(ElementId::NamedInteger(
                                            format!("tui-diff-hunk-{card}").into(),
                                            r as u64,
                                        ))
                                        .flex_shrink_0()
                                        .cursor_pointer()
                                        .text_color(theme.text_secondary)
                                        .hover(|s| s.bg(theme.list_bg_hovered))
                                        .on_click(move |_, _, cx| {
                                            stage.update(cx, |this, cx| {
                                                this.hunk_toggle(card, h, cx)
                                            })
                                        })
                                        .child(label),
                                )
                                .into_any_element(),
                        )
                    }
                    _ => None,
                };
                let old_side = match (old.as_ref(), arrow) {
                    (s, Some(arrow)) => Some(side(arrow, s, old_words)),
                    (Some(s), None) => Some(side(number(s), Some(s), old_words)),
                    (None, None) => None,
                };
                let new_side = match (new.as_ref(), mark) {
                    (s, Some(mark)) => Some(side(mark, s, new_words)),
                    (Some(s), None) => Some(side(number(s), Some(s), new_words)),
                    (None, None) => None,
                };
                let text_of = new
                    .as_ref()
                    .or(old.as_ref())
                    .map(|s| s.text.to_string())
                    .unwrap_or_default();
                let menu = cx.entity();
                div()
                    .id(id)
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .flex()
                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                        let position = event.position;
                        let text = text_of.clone();
                        menu.update(cx, |_, cx| {
                            cx.emit(DiffViewEvent::ContextMenu { position, text })
                        });
                    })
                    .child(half(left, old_side, wash))
                    .child(rule_gap())
                    .child(half(right, new_side, wash))
                    .into_any_element()
            }
        }
    }
}

/// A side's text runs with the changed words' background (the tui skin,
/// where a word is a run of whole cells): each run split at the words' ends.
fn word_runs(
    runs: &[TextRun],
    words: &[(std::ops::Range<usize>, Tone)],
    theme: &Theme,
) -> Vec<TextRun> {
    if words.is_empty() {
        return runs.to_vec();
    }
    let mut out = Vec::new();
    let mut at = 0;
    for run in runs {
        let end = at + run.len;
        let mut cuts: Vec<usize> = words
            .iter()
            .flat_map(|(r, _)| [r.start, r.end])
            .filter(|&b| b > at && b < end)
            .collect();
        cuts.push(end);
        cuts.sort_unstable();
        cuts.dedup();
        let mut from = at;
        for cut in cuts {
            let tone = words
                .iter()
                .find(|(r, _)| r.start <= from && from < r.end)
                .map(|(_, tone)| *tone);
            out.push(TextRun {
                len: cut - from,
                background_color: tone.map(|t| t.word(theme)).or(run.background_color),
                ..run.clone()
            });
            from = cut;
        }
        at = end;
    }
    out
}

/// A file's box in the tui skin, in rows with its frame: two when closed,
/// one row inside while its diff loads, else one per diff row.
fn tui_box_rows(open: bool, rows: Option<&Vec<DiffRow>>) -> usize {
    2 + match (open, rows) {
        (false, _) => 0,
        (true, None) => 1,
        (true, Some(rows)) => rows.len().max(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_on_one_side_only_has_no_phantom_row() {
        let both = |old, new| {
            let (o, n) = phantoms(old, new);
            (o.is_some(), n.is_some())
        };
        // A tracked file: the empty row after each final newline pairs.
        assert_eq!(both(Some("a\n"), Some("a\nb\n")), (true, true));
        assert_eq!(both(Some("a"), Some("a\n")), (false, true));
        // New (untracked, added) or deleted: none at all.
        assert_eq!(both(None, Some("brand new\n")), (false, false));
        assert_eq!(both(Some("old\n"), None), (false, false));
    }

    /// Fleet's hunk-01: `3;` against `333; // changed`, both modified words;
    /// a change on one side only has no words.
    #[test]
    fn a_changes_words_by_row() {
        let (old, new) = change_words(&["    let v3 = 3;"], &["    let v3 = 333; // changed"]);
        assert_eq!(old, vec![vec![(13..15, Tone::Modified)]]);
        assert_eq!(new, vec![vec![(13..28, Tone::Modified)]]);
        let (old, new) = change_words(&[], &["a", "b"]);
        assert!(old.is_empty());
        assert_eq!(new, vec![Vec::new(), Vec::new()]);
    }

    /// Fleet's `hunks` card: four rows after a change, three before one,
    /// the first and last rows always.
    #[test]
    fn keeps_fleets_context() {
        // 30 rows, row 9 changed.
        let mut ops: Vec<LineOp> = (0..30).map(|i| LineOp::Keep(i, i)).collect();
        ops[9] = LineOp::Remove(9);
        let rows = build_rows(&ops, |_| (None, None));
        let kinds: Vec<&str> = rows
            .iter()
            .map(|r| match r {
                DiffRow::Collapsed(_) => "~",
                DiffRow::Pair { changed: true, .. } => "x",
                DiffRow::Pair { .. } => ".",
            })
            .collect();
        // 0, fold (1-5), 6 7 8, x, 10 11 12 13, fold (14-28), 29.
        assert_eq!(kinds.concat(), ".~...x....~.");
    }

    /// The rows number each run of changes on its first row, in the order
    /// `changes_from_ops` lists the changes, so a row's checkbox finds its change.
    #[test]
    fn rows_number_their_changes() {
        // old: a b c d e; new: a x c y z e, then an added last row.
        let ops = vec![
            LineOp::Keep(0, 0),
            LineOp::Remove(1),
            LineOp::Add(1),
            LineOp::Keep(2, 2),
            LineOp::Remove(3),
            LineOp::Add(3),
            LineOp::Add(4),
            LineOp::Keep(4, 5),
            LineOp::Add(6),
        ];
        let side = |n: usize| {
            Some(Side {
                number: n + 1,
                text: SharedString::default(),
                runs: Vec::new(),
            })
        };
        let rows = build_rows(&ops, |op| match op {
            LineOp::Keep(o, n) => (side(o), side(n)),
            LineOp::Remove(o) => (side(o), None),
            LineOp::Add(n) => (None, side(n)),
        });
        let marks: Vec<Option<usize>> = rows
            .iter()
            .map(|row| match row {
                DiffRow::Pair { hunk, .. } => *hunk,
                DiffRow::Collapsed(_) => None,
            })
            .collect();
        assert_eq!(
            marks,
            vec![None, Some(0), None, Some(1), None, None, Some(2)],
            "one mark per change, on its first row"
        );
        assert_eq!(changes_from_ops(&ops).len(), 3);
    }
}
