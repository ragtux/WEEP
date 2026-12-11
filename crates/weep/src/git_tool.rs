//! The Git tool and the History tool in the panel (M4, batch 10:
//! `docs/fleet-probe.md`, ninth pass). The Git tool is two stacked blocks:
//! the commit message field, the Commit button, the "Changed files" header
//! with its checkbox and one 26 px row per changed file (status glyph, icon,
//! name, a checkbox for the index), then under a 2 px gap "Unsynced
//! commits", the Push button, the branch chip and the commits. The History
//! tool is a "Search commits" field, a filter row of three chips and the
//! same commit rows. Both read through `weep-git`.

use crate::assets::{file_icon, icon};
use crate::focus_cycle::{self, FocusNext, FocusPrev};
use crate::input::{InputEvent, TextInput};
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, App, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, ScrollHandle, SharedString, Window,
};
use std::path::PathBuf;
use std::rc::Rc;
use weep_git::{Commit, MergeState, Repo, Status, StatusEntry};

#[derive(Clone, Debug)]
pub enum GitToolEvent {
    /// Files were staged, unstaged or committed: the workspace re-reads git.
    Changed,
    /// A row was double-clicked: the Changed Files tab on the file (ninth pass).
    Diff(PathBuf),
    /// The Push button.
    Push,
    /// The options button, at this window position: the workspace opens
    /// Fleet's menu ("Group by / Directory", "Amend Commit").
    Options(gpui::Point<gpui::Pixels>),
    /// "Pull & Push" and a branch chip's Pull.
    Pull { then_push: bool },
    /// The branch chip, at this window position: the branches menu.
    Branches(gpui::Point<gpui::Pixels>),
    /// F4 on a row (Fleet's `navigate/edit`): the file itself in the
    /// editor, focused, not its diff (the keyboard probe).
    OpenFile(PathBuf),
}

/// A row of the changed files as the keys walk them: a file, or a folder
/// (grouped by directory) with the files under it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NavRow {
    File(PathBuf),
    Folder(PathBuf, Vec<PathBuf>),
}

/// The Git tool's stops besides the field and the list (`focus_cycle.rs`),
/// and where the two that open a menu were last laid out, for hanging the
/// menu under them when a key presses them.
struct GitStops {
    commit: FocusHandle,
    /// Continue, Skip and Abort.
    steps: [FocusHandle; 3],
    options: FocusHandle,
    check_all: FocusHandle,
    pull_push: FocusHandle,
    local: FocusHandle,
    local_push: FocusHandle,
    remote: FocusHandle,
    remote_pull: FocusHandle,
    push: FocusHandle,
    chip: FocusHandle,
    pull: FocusHandle,
    options_at: Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    chip_at: Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
}

impl GitStops {
    fn new(cx: &mut App) -> GitStops {
        GitStops {
            commit: cx.focus_handle(),
            steps: [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()],
            options: cx.focus_handle(),
            check_all: cx.focus_handle(),
            pull_push: cx.focus_handle(),
            local: cx.focus_handle(),
            local_push: cx.focus_handle(),
            remote: cx.focus_handle(),
            remote_pull: cx.focus_handle(),
            push: cx.focus_handle(),
            chip: cx.focus_handle(),
            pull: cx.focus_handle(),
            options_at: Rc::default(),
            chip_at: Rc::default(),
        }
    }
}

/// What a tui stop does when a key presses it.
type Press = Box<dyn Fn(&mut GitTool, &mut Context<GitTool>)>;

/// Under a stop's last bounds, where a menu it opens hangs.
fn under(bounds: gpui::Bounds<gpui::Pixels>) -> gpui::Point<gpui::Pixels> {
    gpui::point(bounds.origin.x, bounds.bottom())
}

/// One row of the changed files grouped by directory (the options menu's
/// "Group by / Directory", M10 diff forms: Fleet's tool-03, tool-05): the
/// repository's folder first, its folders before its files, a chain of
/// folders holding one folder and no file shown as one row (`deep/er`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TreeRow {
    /// A folder: its path from the root (empty for the root), the label,
    /// its depth and the indices of the entries under it.
    Folder {
        dir: PathBuf,
        label: String,
        depth: usize,
        files: Vec<usize>,
    },
    /// An entry (an index into the list given), at its depth.
    File { ix: usize, depth: usize },
}

/// The rows of `entries` grouped by directory, `root` named `root_name`;
/// the folders in `folded` show without what is under them. Names sort
/// alphabetically, folders before files.
pub(crate) fn tree_rows(
    entries: &[&StatusEntry],
    root: &std::path::Path,
    root_name: &str,
    folded: &std::collections::HashSet<PathBuf>,
) -> Vec<TreeRow> {
    use std::collections::BTreeMap;
    // M10: no change, no rows (the root's row read "hunks 0 files").
    if entries.is_empty() {
        return Vec::new();
    }
    #[derive(Default)]
    struct Node {
        dirs: BTreeMap<String, Node>,
        files: Vec<(String, usize)>,
    }
    let mut top = Node::default();
    for (ix, e) in entries.iter().enumerate() {
        let rel = e.path.strip_prefix(root).unwrap_or(&e.path);
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect();
        let Some((name, dirs)) = parts.split_last() else {
            continue;
        };
        let mut node = &mut top;
        for d in dirs {
            node = node.dirs.entry(d.clone()).or_default();
        }
        node.files.push((name.clone(), ix));
    }
    fn count(node: &Node) -> Vec<usize> {
        let mut out: Vec<usize> = node.files.iter().map(|(_, ix)| *ix).collect();
        for d in node.dirs.values() {
            out.extend(count(d));
        }
        out
    }
    fn walk(
        node: &Node,
        dir: PathBuf,
        label: String,
        depth: usize,
        folded: &std::collections::HashSet<PathBuf>,
        out: &mut Vec<TreeRow>,
    ) {
        out.push(TreeRow::Folder {
            dir: dir.clone(),
            label,
            depth,
            files: count(node),
        });
        if folded.contains(&dir) {
            return;
        }
        for (name, child) in &node.dirs {
            // A chain of lone folders is one row.
            let (mut label, mut path, mut child) = (name.clone(), dir.join(name), child);
            while child.files.is_empty() && child.dirs.len() == 1 {
                let (next, grand) = child.dirs.iter().next().expect("one folder");
                label = format!("{label}/{next}");
                path = path.join(next);
                child = grand;
            }
            walk(child, path, label, depth + 1, folded, out);
        }
        let mut files = node.files.clone();
        files.sort();
        for (_, ix) in files {
            out.push(TreeRow::File {
                ix,
                depth: depth + 1,
            });
        }
    }
    let mut out = Vec::new();
    walk(
        &top,
        PathBuf::new(),
        root_name.to_string(),
        0,
        folded,
        &mut out,
    );
    out
}

/// "1 file", "3 files": a folder row's count (tool-05).
fn files_label(n: usize) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

pub struct GitTool {
    repo: Option<Repo>,
    pub message: Entity<TextInput>,
    entries: Vec<StatusEntry>,
    branch: Option<String>,
    /// The upstream's name, for the Push button's label.
    upstream: Option<String>,
    /// Commits not on the upstream (every commit without one).
    unsynced: usize,
    commits: Vec<Commit>,
    /// The commits' parents, read for the tui skin's graph.
    parents: Parents,
    error: Option<String>,
    /// The merge or rebase that stopped (the git probe's merge-02,
    /// rebase-01): Continue and Abort stand in Commit's place, the field
    /// holds the subject of the commit merged or replayed, the conflicted
    /// files are a section of their own, and no checkbox shows while one
    /// is left.
    merge_state: Option<MergeState>,
    /// The row a click selected (Fleet's `git-tool-selected` shot).
    selected: Option<PathBuf>,
    /// A folder's row the keys selected instead (grouped by directory).
    selected_dir: Option<PathBuf>,
    stops: GitStops,
    /// The options menu's state (M10 diff forms: Fleet's tool-01, -03..-06).
    pub options: GitOptions,
    /// The upstream side of "Unsynced commits" (tool-02).
    sync: SyncState,
    /// A refresh is reading on the background executor; one asked for
    /// meanwhile runs after it.
    refreshing: bool,
    refresh_again: bool,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    /// The lower block's Pull & Push form, scrolled (Tab reveals its stops).
    sync_scroll: ScrollHandle,
    /// The tui skin's body in whole cells, as last laid out.
    tui_grid: Rc<std::cell::Cell<(usize, usize)>>,
    /// The lists' scroll bars on the island's frame (the tui skin).
    tui_bars: crate::skin::FrameBars,
    /// The tui skin's first visible row of the changed files and of the
    /// unsynced commits (rule 6: whole rows).
    tui_files: RowScroll,
    tui_commits: RowScroll,
}

impl EventEmitter<GitToolEvent> for GitTool {}

/// The options menu: "Group by / Directory" and "Amend Commit", each a
/// check; neither is kept past the session (estimate).
#[derive(Clone, Debug, Default)]
pub struct GitOptions {
    pub group_by_directory: bool,
    /// The folders closed with their chevron, by path from the root.
    folded: std::collections::HashSet<PathBuf>,
    pub amend: bool,
    /// What the field held when "Amend Commit" put the last commit's
    /// message in it, given back when it is turned off (estimate).
    before_amend: Option<String>,
    /// The last commit's files, "Changes from HEAD" while amending.
    head_files: Vec<StatusEntry>,
}

/// "Unsynced commits" with an upstream (Fleet's tool-02): the commits HEAD
/// has that the upstream lacks under the local branch's chip, and those
/// it lacks under the upstream's; each chip opens and closes its list.
#[derive(Clone, Debug, Default)]
struct SyncState {
    behind: usize,
    outgoing: Vec<Commit>,
    incoming: Vec<Commit>,
    /// The upstream's chip open (the local one starts open, it closed).
    closed_local: bool,
    open_remote: bool,
}

/// What the Git tool reads through `weep-git`: gathered off the UI thread,
/// as each `git` call takes seconds on a network share.
struct GitToolData {
    entries: Vec<StatusEntry>,
    branch: Option<String>,
    upstream: Option<String>,
    unsynced: usize,
    commits: Vec<Commit>,
    /// Each commit's parents, for the tui skin's graph.
    parents: Parents,
    /// The merge or rebase that stopped.
    state: Option<MergeState>,
    behind: usize,
    outgoing: Vec<Commit>,
    incoming: Vec<Commit>,
    /// The last commit's files, read while amending.
    head_files: Option<Vec<StatusEntry>>,
}

impl GitToolData {
    fn load(repo: &Repo, amend: bool) -> GitToolData {
        let upstream = repo.upstream();
        let ahead_behind = repo.ahead_behind();
        let range = |r: &str| {
            upstream
                .as_ref()
                .and_then(|_| repo.history_of(Some(r), None, HISTORY_LIMIT).ok())
                .unwrap_or_default()
        };
        let (outgoing, incoming) = (range("@{upstream}..HEAD"), range("HEAD..@{upstream}"));
        let commits = repo.history(None, HISTORY_LIMIT).unwrap_or_default();
        let parents = parents_of(&commits);
        let mut entries = repo.status_entries().unwrap_or_default();
        entries.sort_by(|a, b| {
            a.path
                .file_name()
                .cmp(&b.path.file_name())
                .then(a.path.cmp(&b.path))
        });
        GitToolData {
            entries,
            branch: repo.branch(),
            upstream,
            unsynced: match ahead_behind {
                Some(ab) => ab.ahead,
                None => repo.commit_count(),
            },
            behind: ahead_behind.map_or(0, |ab| ab.behind),
            outgoing,
            incoming,
            head_files: amend.then(|| repo.head_changes().unwrap_or_default()),
            commits,
            parents,
            state: repo.merge_state(),
        }
    }
}

impl Focusable for GitTool {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.message.read(cx).focus_handle(cx)
    }
}

/// The commits the History tool lists at most.
const HISTORY_LIMIT: usize = 200;

impl GitTool {
    pub fn new(repo: Option<Repo>, cx: &mut Context<Self>) -> Self {
        // Fleet's placeholder names its secondary Enter: Ctrl on Windows and
        // Linux, Command on macOS.
        let chord = crate::keymap::chord_text("Ctrl+Enter", "cmd-return");
        let placeholder = format!("Commit message, press {chord} to commit");
        let message = cx.new(|cx| {
            let mut input = TextInput::new(placeholder, cx);
            input.pass_tab = true;
            input
        });
        cx.subscribe(&message, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Submit { .. } = event {
                this.commit(cx);
            }
        })
        .detach();
        let mut tool = GitTool {
            repo,
            message,
            entries: Vec::new(),
            branch: None,
            upstream: None,
            unsynced: 0,
            commits: Vec::new(),
            parents: Parents::new(),
            error: None,
            merge_state: None,
            selected: None,
            selected_dir: None,
            stops: GitStops::new(cx),
            options: GitOptions::default(),
            sync: SyncState::default(),
            refreshing: false,
            refresh_again: false,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            sync_scroll: ScrollHandle::new(),
            tui_grid: Rc::default(),
            tui_bars: Default::default(),
            tui_files: RowScroll::default(),
            tui_commits: RowScroll::default(),
        };
        tool.refresh(cx);
        tool
    }

    /// Reads the status, the branch, the unsynced count and the commits
    /// again, on the background executor; the tool shows them once they
    /// have landed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.refreshing {
            self.refresh_again = true;
            return;
        }
        self.refreshing = true;
        let amend = self.options.amend;
        cx.spawn(async move |this, cx| {
            let data = cx
                .background_spawn(async move { GitToolData::load(&repo, amend) })
                .await;
            let _ = this.update(cx, |this, cx| this.apply(data, cx));
        })
        .detach();
    }

    fn apply(&mut self, data: GitToolData, cx: &mut Context<Self>) {
        // The entries replaced are freed off the main thread: with an
        // untracked build folder they are every file in it.
        let old = std::mem::replace(&mut self.entries, data.entries);
        cx.background_spawn(async move { drop(old) }).detach();
        self.branch = data.branch;
        self.upstream = data.upstream;
        self.unsynced = data.unsynced;
        self.commits = data.commits;
        self.parents = data.parents;
        self.sync.behind = data.behind;
        self.sync.outgoing = data.outgoing;
        self.sync.incoming = data.incoming;
        if let Some(files) = data.head_files {
            self.options.head_files = files;
        }
        // The field takes the subject of the commit merged or replayed
        // when the operation stops (Fleet's "Feature changes", not git's
        // MERGE_MSG), and loses it when the operation is over.
        let subject = |state: &Option<MergeState>| state.as_ref().map(|s| s.subject.clone());
        let (was, now) = (subject(&self.merge_state), subject(&data.state));
        if was != now {
            let typed = self.message.read(cx).text().to_string();
            if typed.is_empty() || Some(&typed) == was.as_ref() {
                let text = now.unwrap_or_default();
                self.message
                    .update(cx, |m, cx| m.set_text_at_end(&text, cx));
            }
        }
        self.merge_state = data.state;
        if self
            .selected
            .as_ref()
            .is_some_and(|s| !self.entries.iter().any(|e| &e.path == s))
        {
            self.selected = None;
        }
        self.refreshing = false;
        if std::mem::take(&mut self.refresh_again) {
            self.refresh(cx);
        }
        cx.notify();
    }

    /// "Group by / Directory".
    pub fn set_group_by_directory(&mut self, on: bool, cx: &mut Context<Self>) {
        self.options.group_by_directory = on;
        cx.notify();
    }

    /// "Amend Commit" (tool-04): the field takes the last commit's message,
    /// the button reads "Amend Commit" and "Changes from HEAD" lists the
    /// commit's files; off, the field gets back what it held.
    pub fn set_amend(&mut self, on: bool, cx: &mut Context<Self>) {
        if on == self.options.amend {
            return;
        }
        self.options.amend = on;
        if on {
            let typed = self.message.read(cx).text().to_string();
            self.options.before_amend = Some(typed);
            if let Some(repo) = self.repo.clone() {
                let text = repo.last_commit_message().unwrap_or_default();
                self.message
                    .update(cx, |m, cx| m.set_text_at_end(&text, cx));
            }
            self.refresh(cx);
        } else {
            let text = self.options.before_amend.take().unwrap_or_default();
            self.message
                .update(cx, |m, cx| m.set_text_at_end(&text, cx));
            self.options.head_files.clear();
        }
        cx.notify();
    }

    fn toggle_folder(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if !self.options.folded.remove(&dir) {
            self.options.folded.insert(dir);
        }
        cx.notify();
    }

    /// A folder row's checkbox: every file under it staged, or unstaged
    /// when all are.
    fn toggle_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let entries: Vec<&StatusEntry> = self
            .entries
            .iter()
            .filter(|e| paths.contains(&e.path) && e.status != Status::Conflict)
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
        match result {
            Ok(()) => cx.emit(GitToolEvent::Changed),
            Err(e) => self.fail(e, cx),
        }
    }

    /// The Push button's label: "Push 1 commit to origin/main", or "to a
    /// new remote branch" without an upstream (the ninth pass; the upstream
    /// wording is an estimate).
    pub fn push_label(&self) -> String {
        let target = match &self.upstream {
            Some(u) => u.clone(),
            None => "a new remote branch".to_string(),
        };
        format!(
            "Push {} commit{} to {target}",
            self.unsynced,
            if self.unsynced == 1 { "" } else { "s" }
        )
    }

    /// The push dialog's question, as Fleet asks it (M10 git pass): "Do you
    /// want to push 1 commit from 'main' to 'origin/main'?". The plural and
    /// the wording without an upstream are estimates.
    pub fn push_question(&self) -> String {
        let n = self.unsynced;
        let from = self.branch.as_deref().unwrap_or("HEAD");
        let to = match &self.upstream {
            Some(u) => format!("'{u}'"),
            None => "a new remote branch".to_string(),
        };
        let s = if n == 1 { "" } else { "s" };
        format!("Do you want to push {n} commit{s} from '{from}' to {to}?")
    }

    /// Shows what a push or pull reported, or failed with.
    pub fn report(&mut self, result: Result<String, String>, cx: &mut Context<Self>) {
        self.error = result.err();
        cx.notify();
    }

    fn fail(&mut self, e: anyhow::Error, cx: &mut Context<Self>) {
        self.error = Some(format!("{e:#}"));
        cx.notify();
    }

    fn toggle(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let Some(entry) = self.entries.iter().find(|e| e.path == path) else {
            return;
        };
        // A conflict has no checkbox in Fleet; should one be reached, the
        // file's three panes open, where "Mark Resolved" is.
        if entry.status == Status::Conflict {
            cx.emit(GitToolEvent::Diff(path));
            return;
        }
        let result = if entry.fully_staged() {
            repo.unstage(&[path])
        } else {
            repo.stage(&[path])
        };
        match result {
            Ok(()) => cx.emit(GitToolEvent::Changed),
            Err(e) => self.fail(e, cx),
        }
    }

    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        // Every file but the conflicts: those are resolved one by one.
        let entries: Vec<&StatusEntry> = self
            .entries
            .iter()
            .filter(|e| e.status != Status::Conflict)
            .collect();
        if entries.is_empty() {
            return;
        }
        let all_staged = entries.iter().all(|e| e.fully_staged());
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let result = if all_staged {
            repo.unstage(&paths)
        } else {
            repo.stage(&paths)
        };
        match result {
            Ok(()) => cx.emit(GitToolEvent::Changed),
            Err(e) => self.fail(e, cx),
        }
    }

    /// How many files are conflicted still.
    fn conflicts(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.status == Status::Conflict)
            .count()
    }

    /// Fleet's Continue, Skip and Abort, each at once with no dialog
    /// (merge-19, merge-22, rebase-04). Continue commits a merge with the
    /// field's text.
    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let message = self.message.read(cx).text().trim().to_string();
        let result = match step {
            Step::Continue => repo.continue_operation(&message),
            Step::Skip => repo.skip_operation(),
            Step::Abort => repo.abort_operation(),
        };
        match result {
            Ok(_) => {
                self.error = None;
                cx.emit(GitToolEvent::Changed);
            }
            Err(e) => self.fail(e, cx),
        }
    }

    /// The buttons of a stopped operation with whether each is enabled:
    /// Continue (not while a conflict is left), Skip in a rebase, Abort.
    fn steps(&self) -> Vec<(Step, bool)> {
        let Some(state) = &self.merge_state else {
            return Vec::new();
        };
        let mut steps = vec![(Step::Continue, self.conflicts() == 0)];
        if state.can_skip() {
            steps.push((Step::Skip, true));
        }
        steps.push((Step::Abort, true));
        steps
    }

    /// The field holds a message and the index a change (amending, the
    /// message alone).
    fn can_commit(&self, cx: &App) -> bool {
        !self.message.read(cx).text().trim().is_empty()
            && (self.options.amend || self.entries.iter().any(|e| e.staged))
    }

    /// The commit button's word.
    fn commit_label(&self) -> &'static str {
        if self.options.amend {
            "Amend Commit"
        } else {
            "Commit"
        }
    }

    /// A rebase in progress hides "Unsynced commits" (the git probe's
    /// rebase-01).
    fn rebasing(&self) -> bool {
        self.merge_state
            .as_ref()
            .is_some_and(|s| s.operation == weep_git::Operation::Rebase)
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let message = self.message.read(cx).text().trim().to_string();
        if !self.can_commit(cx) {
            return;
        }
        // Amending needs nothing staged: Fleet's took the message alone
        // (tool-06), then turned "Amend Commit" off and emptied the field.
        let amend = self.options.amend;
        let result = if amend {
            repo.commit_amend(&message)
        } else {
            repo.commit(&message)
        };
        match result {
            Ok(()) => {
                if amend {
                    self.options.amend = false;
                    self.options.before_amend = None;
                    self.options.head_files.clear();
                }
                self.message.update(cx, |m, cx| m.set_text_at_end("", cx));
                self.error = None;
                cx.emit(GitToolEvent::Changed);
            }
            Err(e) => self.fail(e, cx),
        }
    }
}

/// A button of a stopped merge or rebase, with Fleet's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Continue,
    Skip,
    Abort,
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::Continue => "Continue",
            Step::Skip => "Skip",
            Step::Abort => "Abort",
        }
    }
}

/// The tui skin's section of a changed file: the conflicts, the changes,
/// the unversioned files.
fn tui_section(entry: &StatusEntry) -> usize {
    match entry.status {
        Status::Conflict => 0,
        Status::Untracked => 2,
        _ => 1,
    }
}

/// The glyph and colour Fleet puts before a changed file's name.
fn status_glyph(status: Status, theme: &Theme) -> (&'static str, gpui::Hsla) {
    match status {
        Status::Added => ("+", theme.icon_green),
        Status::Untracked => ("?", theme.icon_green),
        Status::Modified | Status::Renamed => ("●", theme.icon_blue),
        Status::Deleted => ("−", theme.icon_red),
        Status::Conflict => ("!", theme.icon_yellow),
        Status::Ignored => ("", theme.text_secondary),
    }
}

pub(crate) fn status_text_color(status: Status, theme: &Theme) -> gpui::Hsla {
    match status {
        Status::Added | Status::Untracked => theme.git_added_text,
        Status::Modified | Status::Renamed => theme.git_modified_text,
        Status::Deleted => theme.git_deleted_text,
        Status::Conflict => theme.git_conflict_text,
        Status::Ignored => theme.text_secondary,
    }
}

/// Fleet's 14.67 px checkbox in the Git tool's rows.
pub(crate) fn checkbox(
    id: impl Into<ElementId>,
    state: CheckState,
    theme: &Theme,
    m: &Metrics,
) -> gpui::Stateful<gpui::Div> {
    let on = state != CheckState::Off;
    div()
        .id(id)
        .size(px(m.git_checkbox))
        .flex_shrink_0()
        .rounded(px(3. * m.zoom))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .map(|d| {
            if on {
                d.bg(theme.checkbox_on_bg)
            } else {
                d.bg(theme.checkbox_off_bg)
                    .border_1()
                    .border_color(theme.checkbox_off_border)
            }
        })
        .when(on, |d| {
            d.text_color(theme.checkbox_icon)
                .text_size(px(10. * m.zoom))
                .font_weight(FontWeight::BOLD)
                .child(if state == CheckState::Some {
                    "–"
                } else {
                    "✓"
                })
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CheckState {
    Off,
    Some,
    All,
}

impl CheckState {
    /// The checkbox of these files (one row, or a header over several):
    /// checked when the index holds all of their changes, empty when none,
    /// half when part. A file with single changes staged is part (seen on
    /// a screen: it showed checked, and a click unstaged it all).
    pub(crate) fn of<'a>(entries: impl IntoIterator<Item = &'a StatusEntry>) -> CheckState {
        let (mut any, mut full, mut n) = (false, true, 0);
        for e in entries {
            any |= e.staged;
            full &= e.fully_staged();
            n += 1;
        }
        match (any, full) {
            _ if n == 0 => CheckState::Off,
            (_, true) => CheckState::All,
            (true, false) => CheckState::Some,
            (false, false) => CheckState::Off,
        }
    }

    /// The tui skin's mark.
    pub(crate) fn mark(self) -> &'static str {
        match self {
            CheckState::Off => "[ ]",
            CheckState::Some => "[-]",
            CheckState::All => "[x]",
        }
    }
}

/// One commit as both tools list it: a dot, the summary, then the author
/// and date in secondary text (ninth pass: 40 px blocks, "Probe, 18:00 Dec
/// 31, 2025").
fn commit_row(ix: usize, commit: &Commit, theme: &Theme, m: &Metrics) -> impl IntoElement {
    let date = weep_git::format_iso(&commit.date);
    div()
        .id(ElementId::NamedInteger("commit".into(), ix as u64))
        .h(px(m.git_commit_row))
        .flex_shrink_0()
        .relative()
        .pl(px(m.git_commit_text_x))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            div()
                .absolute()
                .left(px(m.git_commit_dot_x))
                .top(px((m.git_commit_line - m.git_commit_dot) / 2.))
                .size(px(m.git_commit_dot))
                .rounded_full()
                .bg(theme.text_tertiary),
        )
        .child(
            div()
                .h(px(m.git_commit_line))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(theme.text_primary)
                .child(SharedString::from(commit.summary.clone())),
        )
        .child(
            div()
                .h(px(m.git_commit_line))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(theme.text_secondary)
                .child(SharedString::from(format!("{}, {date}", commit.author))),
        )
}

impl GitTool {
    /// The repository folder's name, the grouped tree's root row.
    fn root_name(&self) -> String {
        self.repo
            .as_ref()
            .and_then(|r| r.root.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    /// The changed files' rows in the order the skin lists them: the
    /// conflicts first, then the rest, grouped when the option is on; the
    /// tui skin's sections (conflicts, changes, unversioned).
    fn nav_rows(&self, cx: &App) -> Vec<NavRow> {
        if Skin::current(cx) == Skin::Tui {
            return (0..3)
                .flat_map(|section| {
                    self.entries
                        .iter()
                        .filter(move |e| tui_section(e) == section)
                        .map(|e| NavRow::File(e.path.clone()))
                })
                .collect();
        }
        let mut shown: Vec<&StatusEntry> = self.entries.iter().collect();
        shown.sort_by_key(|e| e.status != Status::Conflict);
        if !self.options.group_by_directory || self.conflicts() > 0 {
            return shown.iter().map(|e| NavRow::File(e.path.clone())).collect();
        }
        let root = self
            .repo
            .as_ref()
            .map(|r| r.root.clone())
            .unwrap_or_default();
        tree_rows(&shown, &root, &self.root_name(), &self.options.folded)
            .into_iter()
            .map(|row| match row {
                TreeRow::Folder { dir, files, .. } => {
                    NavRow::Folder(dir, files.iter().map(|&i| shown[i].path.clone()).collect())
                }
                TreeRow::File { ix, .. } => NavRow::File(shown[ix].path.clone()),
            })
            .collect()
    }

    fn selected_row(&self, cx: &App) -> Option<NavRow> {
        let rows = self.nav_rows(cx);
        let ix = self.nav_cursor(&rows)?;
        rows.into_iter().nth(ix)
    }

    fn nav_cursor(&self, rows: &[NavRow]) -> Option<usize> {
        rows.iter().position(|r| match r {
            NavRow::File(p) => self.selected.as_ref() == Some(p),
            NavRow::Folder(d, _) => self.selected_dir.as_ref() == Some(d),
        })
    }

    /// The stops Tab walks, in Fleet's order (the keyboard probe's
    /// `v-gtabs`): the field, Commit when it can commit (Continue, Skip,
    /// Abort when enabled), the options button, the list, the header's
    /// check box, then the lower block's chips and buttons. Fleet's AI
    /// icon has no WEEP counterpart. The tui skin's own order follows its
    /// rows: the field, its buttons, the options, the list, the chip.
    fn focus_stops(&self, cx: &App) -> Vec<FocusHandle> {
        let st = &self.stops;
        let mut out = vec![self.message.read(cx).focus_handle(cx)];
        let steps = self.steps();
        if steps.is_empty() {
            if self.can_commit(cx) {
                out.push(st.commit.clone());
            }
        } else {
            for (step, enabled) in steps {
                if enabled {
                    out.push(st.steps[step as usize].clone());
                }
            }
        }
        let rebasing = self.rebasing();
        if Skin::current(cx) == Skin::Tui {
            if self.unsynced > 0 {
                out.push(st.push.clone());
            }
            if self.upstream.is_some() && !rebasing {
                out.push(st.pull.clone());
            }
            out.push(st.options.clone());
            out.push(self.focus_handle.clone());
            out.push(st.chip.clone());
            return out;
        }
        out.push(st.options.clone());
        out.push(self.focus_handle.clone());
        if self.conflicts() == 0 && !self.entries.is_empty() {
            out.push(st.check_all.clone());
        }
        if !rebasing && self.upstream.is_some() {
            out.push(st.pull_push.clone());
            out.push(st.local.clone());
            if self.sync.outgoing.len().max(self.unsynced) > 0 {
                out.push(st.local_push.clone());
            }
            out.push(st.remote.clone());
            out.push(st.remote_pull.clone());
        } else if !rebasing {
            out.push(st.push.clone());
            out.push(st.chip.clone());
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

    /// The options button pressed by a key: its menu under it.
    fn press_options(&mut self, cx: &mut Context<Self>) {
        let at = under(self.stops.options_at.get());
        cx.emit(GitToolEvent::Options(at));
    }

    /// The branch chip pressed by a key: its menu under it.
    fn press_chip(&mut self, cx: &mut Context<Self>) {
        let at = under(self.stops.chip_at.get());
        cx.emit(GitToolEvent::Branches(at));
    }
}

impl crate::list::ListKeys for GitTool {
    fn list_len(&mut self, cx: &mut Context<Self>) -> usize {
        self.nav_rows(cx).len()
    }
    fn list_cursor(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let rows = self.nav_rows(cx);
        self.nav_cursor(&rows)
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.nav_rows(cx);
        let Some(row) = rows.get(ix) else {
            return;
        };
        match row {
            NavRow::File(p) => {
                self.selected = Some(p.clone());
                self.selected_dir = None;
            }
            NavRow::Folder(d, _) => {
                self.selected = None;
                self.selected_dir = Some(d.clone());
            }
        }
        if Skin::current(cx) == Skin::Tui {
            // Each non-empty section's rule is a row above its files.
            let mut row = ix;
            let mut start = 0;
            for section in 0..3 {
                let n = self
                    .entries
                    .iter()
                    .filter(|e| tui_section(e) == section)
                    .count();
                if n > 0 && start <= ix {
                    row += 1;
                }
                start += n;
            }
            let visible = self.tui_grid.get().1.saturating_sub(3).div_ceil(2);
            let total = rows.len() + 3;
            self.tui_files.follow(row, total, visible);
        } else {
            // The "Changed files" header between the conflicts and the rest.
            let conflicts = self.conflicts();
            let header = usize::from(conflicts > 0 && ix >= conflicts);
            self.scroll.scroll_to_item(ix + header);
        }
        cx.notify();
    }
    /// Left closes a folder's row, or goes up to its folder.
    fn list_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.nav_rows(cx);
        let Some(ix) = self.nav_cursor(&rows) else {
            return;
        };
        if let NavRow::Folder(dir, _) = &rows[ix] {
            if !self.options.folded.contains(dir) {
                self.toggle_folder(dir.clone(), cx);
                return;
            }
        }
        let inside = |row: &NavRow, dir: &std::path::Path| match row {
            NavRow::File(p) => p.parent().is_some_and(|parent| parent.ends_with(dir)),
            NavRow::Folder(d, _) => d.parent().is_some_and(|parent| parent == dir),
        };
        let parent = rows[..ix]
            .iter()
            .rposition(|r| matches!(r, NavRow::Folder(d, _) if inside(&rows[ix], d)));
        if let Some(at) = parent {
            self.list_set_cursor(at, window, cx);
        }
    }
    /// Right opens a folder's row.
    fn list_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(NavRow::Folder(dir, _)) = self.selected_row(cx) {
            if self.options.folded.contains(&dir) {
                self.toggle_folder(dir, cx);
            }
        }
    }
    /// Enter: the Changed Files tab on the file, focused (Fleet's Enter,
    /// `fixes/f23-git-enter.png`); a folder opens or closes.
    fn list_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        match self.selected_row(cx) {
            Some(NavRow::File(path)) => cx.emit(GitToolEvent::Diff(path)),
            Some(NavRow::Folder(dir, _)) => self.toggle_folder(dir, cx),
            None => {}
        }
    }
    /// Space stages the file or unstages it (the keyboard probe), a
    /// folder's files all at once.
    fn list_toggle(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.conflicts() > 0 {
            return;
        }
        match self.selected_row(cx) {
            Some(NavRow::File(path)) => self.toggle(path, cx),
            Some(NavRow::Folder(_, paths)) => self.toggle_files(paths, cx),
            None => {}
        }
    }
    /// F4 opens the file itself, not its diff (the keyboard probe).
    fn list_navigate_edit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(NavRow::File(path)) = self.selected_row(cx) {
            cx.emit(GitToolEvent::OpenFile(path));
        }
    }
}

impl Render for GitTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        let focused = self.message.read(cx).is_focused(window);
        let can_commit = self.can_commit(cx);
        let all = CheckState::of(&self.entries);
        let selected = self.selected.clone();
        // The conflicted files first, a section of their own.
        let mut shown: Vec<&StatusEntry> = self.entries.iter().collect();
        shown.sort_by_key(|e| e.status != Status::Conflict);
        let conflict_rows = shown
            .iter()
            .filter(|e| e.status == Status::Conflict)
            .count();
        let merging = self.conflicts() > 0;
        let steps = self.steps();
        // One changed file's row, `depth` folders in when grouped; the
        // last commit's files ("Changes from HEAD") have no checkbox.
        let file_row = |ix: usize, e: &StatusEntry, depth: usize, with_box: bool| {
            {
                let is_conflict = e.status == Status::Conflict;
                let name: SharedString = e
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
                    .into();
                let old: Option<SharedString> = e.old_path.as_ref().map(|p| {
                    format!(
                        "({})",
                        p.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default()
                    )
                    .into()
                });
                let (glyph, glyph_color) = status_glyph(e.status, &theme);
                let path = e.path.clone();
                let toggle_path = e.path.clone();
                let open = entity.clone();
                let toggle = entity.clone();
                let is_selected = selected.as_ref() == Some(&e.path);
                div()
                    .id(ElementId::NamedInteger("git-row".into(), ix as u64))
                    .h(px(m.git_row))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .pl(px(depth as f32 * m.git_tree_indent))
                    .rounded(px(m.popup_row_radius))
                    .when(is_selected, |d| d.bg(theme.list_bg_selected))
                    .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(move |event, window, cx| {
                        open.update(cx, |this, cx| {
                            this.selected = Some(path.clone());
                            this.selected_dir = None;
                            // M10: the row's tool takes the keys (Enter).
                            this.focus_handle.focus(window, cx);
                            // A conflict's row opens its card on a click
                            // (merge-02), any other on two.
                            if event.click_count() == 2 || is_conflict {
                                cx.emit(GitToolEvent::Diff(path.clone()));
                            }
                            cx.notify();
                        });
                    })
                    .child(
                        div()
                            .w(px(m.git_glyph_x))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .text_color(glyph_color)
                            .child(glyph),
                    )
                    .child(
                        div()
                            .ml(px(m.git_icon_x - m.git_glyph_x - m.icon_size / 2.))
                            .size(px(m.icon_size))
                            .flex_shrink_0()
                            .child(icon(file_icon(&name), m.icon_size, theme.icon_secondary)),
                    )
                    .child(
                        div()
                            .ml(px(m.git_name_x - m.git_icon_x - m.icon_size / 2.))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(m.git_old_name_gap))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(status_text_color(e.status, &theme))
                            .child(name.clone())
                            .children(old.map(|o| {
                                div()
                                    .text_color(theme.text_secondary)
                                    .line_through()
                                    .child(o)
                            })),
                    )
                    .when(!merging && with_box, |d| {
                        d.child(
                            div().pr(px(m.git_checkbox_right)).child(
                                checkbox(
                                    ElementId::NamedInteger("git-check".into(), ix as u64),
                                    CheckState::of([e]),
                                    &theme,
                                    &m,
                                )
                                .on_click(move |_, _, cx| {
                                    toggle
                                        .update(cx, |this, cx| this.toggle(toggle_path.clone(), cx))
                                }),
                            ),
                        )
                    })
                    .into_any_element()
            }
        };
        // A folder's row when grouped by directory (tool-05): a chevron
        // in the status glyph's place, the name, "N files" in secondary
        // text, and a checkbox over the files under it.
        let folder_row = |key: usize,
                          dir: PathBuf,
                          label: String,
                          depth: usize,
                          files: Vec<&StatusEntry>,
                          with_box: bool| {
            let open = !self.options.folded.contains(&dir);
            let is_selected = self.selected_dir.as_ref() == Some(&dir);
            let fold = entity.clone();
            let stage = entity.clone();
            let paths: Vec<PathBuf> = files.iter().map(|e| e.path.clone()).collect();
            let state = CheckState::of(files.iter().copied());
            div()
                .id(ElementId::NamedInteger("git-folder".into(), key as u64))
                .h(px(m.git_row))
                .flex_shrink_0()
                .flex()
                .items_center()
                .pl(px(depth as f32 * m.git_tree_indent))
                .rounded(px(m.popup_row_radius))
                .when(is_selected, |d| d.bg(theme.list_bg_selected))
                .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                .on_click(move |_, _, cx| {
                    let dir = dir.clone();
                    fold.update(cx, |this, cx| this.toggle_folder(dir, cx));
                })
                .child(
                    div()
                        .w(px(m.git_glyph_x + m.git_folder_chevron_shift))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .child(icon(
                            if open {
                                "expui/general/chevronDown"
                            } else {
                                "expui/general/chevronRight"
                            },
                            m.icon_size,
                            theme.icon_secondary,
                        )),
                )
                .child(
                    div()
                        .ml(px(m.git_folder_name_gap))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .gap(px(m.git_count_gap))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(div().text_color(theme.text_primary).child(label))
                        .child(
                            div()
                                .text_color(theme.text_secondary)
                                .child(files_label(files.len())),
                        ),
                )
                .when(!merging && with_box, |d| {
                    d.child(
                        div().pr(px(m.git_checkbox_right)).child(
                            checkbox(
                                ElementId::NamedInteger("git-folder-check".into(), key as u64),
                                state,
                                &theme,
                                &m,
                            )
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let paths = paths.clone();
                                stage.update(cx, |this, cx| this.toggle_files(paths, cx));
                            }),
                        ),
                    )
                })
                .into_any_element()
        };
        let root_name = self
            .repo
            .as_ref()
            .and_then(|r| r.root.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        // A list of files as rows: grouped when the option is on (not
        // while a conflict is left: those stay a flat section of their own).
        let list = |entries: &[&StatusEntry], key: usize, with_box: bool| {
            if !self.options.group_by_directory || merging {
                return entries
                    .iter()
                    .enumerate()
                    .map(|(ix, e)| file_row(key + ix, e, 0, with_box))
                    .collect::<Vec<_>>();
            }
            let root = self
                .repo
                .as_ref()
                .map(|r| r.root.clone())
                .unwrap_or_default();
            tree_rows(entries, &root, &root_name, &self.options.folded)
                .into_iter()
                .enumerate()
                .map(|(r, row)| match row {
                    TreeRow::Folder {
                        dir,
                        label,
                        depth,
                        files,
                    } => {
                        let files = files.iter().map(|&i| entries[i]).collect();
                        folder_row(key + r, dir, label, depth, files, with_box)
                    }
                    TreeRow::File { ix, depth } => file_row(key + ix, entries[ix], depth, with_box),
                })
                .collect()
        };
        let rows = list(&shown, 0, true);
        // A section's header: a 24 px washed row; "Resolve conflicts" has
        // Fleet's 12 px red circle with a white "!" before it.
        let section = |title: &'static str, count: usize, alarm: bool| {
            div()
                .flex_shrink_0()
                .h(px(m.git_header_height))
                .pl(px(m.git_header_pad_x))
                .flex()
                .items_center()
                .rounded(px(m.popup_row_radius))
                .when(alarm, |d| {
                    d.child(
                        div()
                            .size(px(12. * m.zoom))
                            .mr(px(m.git_count_gap))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(theme.icon_red)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(9. * m.zoom))
                            .line_height(px(12. * m.zoom))
                            .font_weight(FontWeight::BOLD)
                            .text_color(gpui::white())
                            .child("!"),
                    )
                })
                .child(div().text_color(theme.text_primary).child(title))
                .child(
                    div()
                        .ml(px(m.git_count_gap))
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(count.to_string())),
                )
        };
        // While a conflict is left: its rows, then "Changed files" as a
        // second header in the list.
        let mut rows = rows;
        if merging {
            let others = rows.len() - conflict_rows;
            rows.insert(
                conflict_rows,
                section("Changed files", others, false).into_any_element(),
            );
        }
        // Amending: "Changes from HEAD" and the last commit's files under
        // the changed ones, without checkboxes (tool-04).
        if self.options.amend && !merging {
            let head: Vec<&StatusEntry> = self.options.head_files.iter().collect();
            rows.push(section("Changes from HEAD", head.len(), false).into_any_element());
            rows.extend(list(&head, 100_000, false));
        }
        let commits: Vec<_> = self
            .commits
            .iter()
            .enumerate()
            .map(|(ix, c)| commit_row(ix, c, &theme, &m))
            .collect();
        let count = self.entries.len();
        let branch: SharedString = self.branch.clone().unwrap_or_default().into();
        let push_label: SharedString = self.push_label().into();
        let commit_entity = entity.clone();
        let all_entity = entity.clone();
        let rebasing = self.rebasing();
        let synced = !rebasing && self.upstream.is_some();
        let plain = !rebasing && self.upstream.is_none();
        let sync = if synced {
            self.render_sync(&theme, &m, window, cx)
        } else {
            Vec::new()
        };
        let st = &self.stops;
        let options_focused = st.options.is_focused(window);
        let check_all_focused = st.check_all.is_focused(window);
        let chip_focused = st.chip.is_focused(window);
        let options_at = st.options_at.clone();
        let chip_at = st.chip_at.clone();
        let options_entity = entity.clone();
        let push_entity = entity.clone();
        let chip_entity = entity.clone();
        let rows_list = crate::list::keys(
            div()
                .id("git-rows")
                .key_context(crate::list::context("GitChangedFiles"))
                .track_focus(&self.focus_handle)
                .flex_1()
                .flex_basis(px(0.))
                .min_h_0()
                .mt(px(m.git_rows_gap))
                .px(px(m.panel_pad_x))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .flex()
                .flex_col()
                .children(rows),
            cx,
        );
        let commit_press = entity.clone();
        let options_press = entity.clone();
        let all_press = entity.clone();
        let push_press = entity.clone();
        let chip_press = entity.clone();
        div()
            .key_context("GitTool")
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .size_full()
            .flex()
            .flex_col()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            // The commit field, 24 tall, 6 inside the island.
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(m.git_field_top))
                    .px(px(m.panel_pad_x))
                    .child(
                        crate::search_tool::frame(focused, window, &theme, &m)
                            .h(px(m.git_field_height))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(self.message.clone()),
                            ),
                    ),
            )
            // Commit and the filter button.
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(m.git_button_gap))
                    .px(px(m.panel_pad_x))
                    .flex()
                    .items_center()
                    .gap(px(m.git_button_gap))
                    .when(steps.is_empty(), |d| {
                        d.child(focus_cycle::stop(
                            crate::dialog::button(
                                "git-commit",
                                self.commit_label().into(),
                                crate::dialog::ButtonKind::Secondary,
                                st.commit.is_focused(window),
                                &theme,
                                &m,
                            )
                            .when(!can_commit, |d| d.text_color(theme.text_secondary))
                            .on_click(move |_, _, cx| {
                                commit_entity.update(cx, |this, cx| this.commit(cx))
                            }),
                            &st.commit,
                            move |_, cx| commit_press.update(cx, |this, cx| this.commit(cx)),
                        ))
                    })
                    // A stopped merge or rebase: Continue, Skip, Abort; a
                    // disabled one is its border alone.
                    .children(steps.iter().map(|&(step, enabled)| {
                        let entity = entity.clone();
                        let id = ElementId::Name(format!("git-{}", step.label()).into());
                        if !enabled {
                            return crate::diff_view::disabled_button(
                                id,
                                step.label().into(),
                                &theme,
                                &m,
                            );
                        }
                        let handle = &st.steps[step as usize];
                        let press = entity.clone();
                        focus_cycle::stop(
                            crate::dialog::button(
                                id,
                                step.label().into(),
                                crate::dialog::ButtonKind::Secondary,
                                handle.is_focused(window),
                                &theme,
                                &m,
                            )
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |this, cx| this.step(step, cx))
                            }),
                            handle,
                            move |_, cx| press.update(cx, |this, cx| this.step(step, cx)),
                        )
                    }))
                    // The options button: Fleet's sliders (tool-01).
                    .child(focus_cycle::ring(
                        focus_cycle::stop(
                            div()
                                .id("git-options")
                                .size(px(m.button_height))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(m.button_radius))
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.ghost_hovered))
                                .on_click(move |event, _, cx| {
                                    let at = event.position();
                                    options_entity
                                        .update(cx, |_, cx| cx.emit(GitToolEvent::Options(at)));
                                })
                                .child(focus_cycle::bounds(options_at))
                                .child(icon("weep/sliders", m.icon_size, theme.icon_primary)),
                            &st.options,
                            move |_, cx| {
                                options_press.update(cx, |this, cx| this.press_options(cx))
                            },
                        ),
                        options_focused,
                        m.button_radius,
                        &theme,
                        &m,
                    )),
            )
            .children(self.error.clone().map(|e| {
                div()
                    .px(px(m.panel_pad_x))
                    .mt(px(m.git_button_gap))
                    .text_color(theme.text_dangerous)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(SharedString::from(e))
            }))
            // The header: a 24 px washed row, "Changed files" with the
            // tri-state checkbox, or "Resolve conflicts" with neither it
            // nor any other checkbox while a conflict is left.
            .child(
                if merging {
                    section("Resolve conflicts", self.conflicts(), true)
                } else {
                    section("Changed files", count, false)
                        .child(div().flex_1())
                        .child(
                            div()
                                .pr(px(m.git_checkbox_right))
                                .child(focus_cycle::check_ring(
                                    focus_cycle::stop(
                                        checkbox("git-check-all", all, &theme, &m).on_click(
                                            move |_, _, cx| {
                                                all_entity
                                                    .update(cx, |this, cx| this.toggle_all(cx))
                                            },
                                        ),
                                        &st.check_all,
                                        move |_, cx| {
                                            all_press.update(cx, |this, cx| this.toggle_all(cx))
                                        },
                                    ),
                                    check_all_focused,
                                    all != CheckState::Off,
                                    3. * m.zoom,
                                    &theme,
                                    &m,
                                )),
                        )
                }
                .mt(px(m.git_header_gap))
                .mx(px(m.panel_pad_x))
                .bg(theme.list_bg_selected),
            )
            .child(rows_list)
            // The island's second block, under a 2 px gap in the window's colour.
            .child(
                div()
                    .h(px(m.git_split_gap))
                    .flex_shrink_0()
                    .bg(theme.background_primary),
            )
            .child(
                div()
                    .flex_1()
                    // Fleet halves the island: the lower block starts with the
                    // upper chrome's height so the two flex shares come out equal.
                    .flex_basis(px(m.git_field_top
                        + m.git_field_height
                        + m.git_button_gap
                        + m.button_height
                        + m.git_header_gap
                        + m.git_header_height
                        + m.git_rows_gap))
                    .min_h_0()
                    .flex()
                    .flex_col()
                    // With an upstream: Fleet's Pull & Push form (tool-02);
                    // a rebase in progress hides the section.
                    .when(synced, |d| d.children(sync))
                    .when(plain, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .mt(px(m.git_unsynced_top))
                                .px(px(m.panel_pad_x + m.git_lower_x))
                                .h(px(m.git_header_height))
                                .flex()
                                .items_center()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(SharedString::from(format!(
                                    "Unsynced commits ↑{}",
                                    self.unsynced
                                ))),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .mt(px(m.git_push_gap))
                                .ml(px(m.panel_pad_x + m.git_lower_x))
                                .flex()
                                .child(focus_cycle::stop(
                                    crate::dialog::button(
                                        "git-push",
                                        push_label,
                                        crate::dialog::ButtonKind::Secondary,
                                        st.push.is_focused(window),
                                        &theme,
                                        &m,
                                    )
                                    .h(px(m.git_push_height))
                                    .text_color(theme.text_secondary)
                                    .on_click(
                                        move |_, _, cx| {
                                            push_entity
                                                .update(cx, |_, cx| cx.emit(GitToolEvent::Push))
                                        },
                                    ),
                                    &st.push,
                                    move |_, cx| {
                                        push_press.update(cx, |_, cx| cx.emit(GitToolEvent::Push))
                                    },
                                )),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .mt(px(m.git_chip_gap))
                                .ml(px(m.panel_pad_x + m.git_chip_x))
                                .flex()
                                .child(focus_cycle::ring(
                                    focus_cycle::stop(
                                        div()
                                            .id("git-branch-chip")
                                            .child(focus_cycle::bounds(chip_at))
                                            .h(px(m.git_chip_height))
                                            .px(px(m.git_chip_pad_x))
                                            .flex()
                                            .items_center()
                                            .gap(px(m.git_chip_pad_x / 4.))
                                            .rounded(px(m.button_radius))
                                            .border_1()
                                            .border_color(theme.git_branch_tag_border)
                                            .text_color(theme.git_branch_tag_text)
                                            .cursor_pointer()
                                            .on_click(move |event, _, cx| {
                                                let at = event.position();
                                                chip_entity.update(cx, |_, cx| {
                                                    cx.emit(GitToolEvent::Branches(at))
                                                });
                                            })
                                            .child(branch)
                                            .child(icon(
                                                "expui/general/chevronDown",
                                                m.icon_size * 0.75,
                                                theme.git_branch_tag_text,
                                            )),
                                        &st.chip,
                                        move |_, cx| {
                                            chip_press.update(cx, |this, cx| this.press_chip(cx))
                                        },
                                    ),
                                    chip_focused,
                                    m.button_radius,
                                    &theme,
                                    &m,
                                )),
                        )
                        .child(
                            div()
                                .id("git-commits")
                                .flex_1()
                                .min_h_0()
                                .mt(px(m.git_commits_gap))
                                .px(px(m.panel_pad_x))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .children(commits),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl GitTool {
    /// "Unsynced commits" with an upstream, Fleet's form (tool-02): the
    /// header with "↑a ↓b" and "Pull & Push"; a row for the local branch's
    /// chip with its count and Push (disabled with nothing to push), its
    /// commits under it while open; a row for the upstream's chip with
    /// Pull, its commits under it while open.
    fn render_sync(
        &self,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let entity = cx.entity();
        let st = &self.stops;
        let ahead = self.sync.outgoing.len().max(self.unsynced);
        let behind = self.sync.incoming.len().max(self.sync.behind);
        let button = |id: &'static str, label: &'static str, enabled: bool, focused: bool| {
            if enabled {
                crate::dialog::button(
                    id,
                    label.into(),
                    crate::dialog::ButtonKind::Secondary,
                    focused,
                    theme,
                    m,
                )
            } else {
                crate::diff_view::disabled_button(id, label.into(), theme, m)
            }
        };
        let both = entity.clone();
        let both_press = entity.clone();
        let header = div()
            .flex_shrink_0()
            .mt(px(m.git_unsynced_top))
            .pl(px(m.panel_pad_x + m.git_lower_x))
            .pr(px(m.git_sync_right))
            .h(px(m.git_header_height))
            .flex()
            .items_center()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Unsynced commits"),
            )
            .child(
                div()
                    .ml(px(m.git_count_gap))
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(format!("↑{ahead} ↓{behind}"))),
            )
            .child(div().flex_1())
            .child(focus_cycle::stop(
                button(
                    "git-pull-push",
                    "Pull & Push",
                    true,
                    st.pull_push.is_focused(window),
                )
                .on_click(move |_, _, cx| {
                    both.update(cx, |_, cx| cx.emit(GitToolEvent::Pull { then_push: true }))
                }),
                &st.pull_push,
                move |_, cx| {
                    both_press.update(cx, |_, cx| cx.emit(GitToolEvent::Pull { then_push: true }))
                },
            ));
        let branch_row = |remote: bool| {
            let (name, count, open) = if remote {
                (
                    self.upstream.clone().unwrap_or_default(),
                    behind,
                    self.sync.open_remote,
                )
            } else {
                (
                    self.branch.clone().unwrap_or_default(),
                    ahead,
                    !self.sync.closed_local,
                )
            };
            let (border, text) = if remote {
                (
                    theme.git_branch_tag_remote_border,
                    theme.git_branch_tag_remote_text,
                )
            } else {
                (theme.git_branch_tag_border, theme.git_branch_tag_text)
            };
            let fold = entity.clone();
            let fold_press = entity.clone();
            let act = entity.clone();
            let act_press = entity.clone();
            let (row_stop, act_stop) = if remote {
                (&st.remote, &st.remote_pull)
            } else {
                (&st.local, &st.local_push)
            };
            let emit = move |cx: &mut Context<Self>| {
                cx.emit(if remote {
                    GitToolEvent::Pull { then_push: false }
                } else {
                    GitToolEvent::Push
                })
            };
            let action = if remote {
                button("git-sync-pull", "Pull", true, act_stop.is_focused(window))
            } else {
                button(
                    "git-sync-push",
                    "Push",
                    count > 0,
                    act_stop.is_focused(window),
                )
            }
            .w(px(m.git_sync_button_width))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                act.update(cx, |_, cx| emit(cx))
            });
            let action = focus_cycle::stop(action, act_stop, move |_, cx| {
                act_press.update(cx, |_, cx| emit(cx))
            });
            let row_focused = row_stop.is_focused(window);
            let toggle = move |this: &mut Self, cx: &mut Context<Self>| {
                if remote {
                    this.sync.open_remote = !this.sync.open_remote;
                } else {
                    this.sync.closed_local = !this.sync.closed_local;
                }
                cx.notify();
            };
            let row = div()
                .id(if remote {
                    "git-sync-remote"
                } else {
                    "git-sync-local"
                })
                .flex_shrink_0()
                .h(px(m.git_sync_row))
                .pr(px(m.git_sync_right))
                .flex()
                .items_center()
                .cursor_pointer()
                .on_click(move |_, _, cx| fold.update(cx, toggle))
                .child(
                    div()
                        .w(px(m.git_sync_chip_x))
                        .flex_shrink_0()
                        .flex()
                        .justify_center()
                        .child(icon(
                            if open {
                                "expui/general/chevronDown"
                            } else {
                                "expui/general/chevronRight"
                            },
                            m.icon_size,
                            theme.icon_secondary,
                        )),
                )
                .child(
                    div()
                        .h(px(m.git_chip_height))
                        .px(px(m.git_chip_pad_x))
                        .flex()
                        .items_center()
                        .rounded(px(m.button_radius))
                        .border_1()
                        .border_color(border)
                        .text_color(text)
                        .child(SharedString::from(name)),
                )
                .child(
                    div()
                        .ml(px(m.git_count_gap))
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(count.to_string())),
                )
                .child(div().flex_1())
                .child(action);
            // The chevron and the chip are one stop: a key opens or closes
            // the branch's commits (Fleet's ring went round the chevron).
            focus_cycle::ring(
                focus_cycle::stop(row, row_stop, move |_, cx| fold_press.update(cx, toggle)),
                row_focused,
                m.popup_row_radius,
                theme,
                m,
            )
            .into_any_element()
        };
        let commits = |list: &[Commit], key: usize| {
            list.iter()
                .enumerate()
                .map(|(ix, c)| unsynced_commit_row(key + ix, c, theme, m).into_any_element())
                .collect::<Vec<_>>()
        };
        let mut body: Vec<gpui::AnyElement> = vec![branch_row(false)];
        if !self.sync.closed_local {
            body.extend(commits(&self.sync.outgoing, 0));
        }
        body.push(branch_row(true));
        if self.sync.open_remote {
            body.extend(commits(&self.sync.incoming, 10_000));
        }
        vec![
            header.into_any_element(),
            focus_cycle::scrolls(&self.sync_scroll).into_any_element(),
            div()
                .id("git-sync")
                .flex_1()
                .min_h_0()
                .mt(px(m.git_sync_gap))
                .px(px(m.panel_pad_x))
                .overflow_y_scroll()
                .track_scroll(&self.sync_scroll)
                .flex()
                .flex_col()
                .children(body)
                .into_any_element(),
            focus_cycle::scrolls_end().into_any_element(),
        ]
    }
}

/// An unsynced commit (tool-02): `commit_row`'s two lines with a blue dot.
fn unsynced_commit_row(ix: usize, commit: &Commit, theme: &Theme, m: &Metrics) -> impl IntoElement {
    let date = weep_git::format_iso(&commit.date);
    let line = |text: String, color| {
        div()
            .h(px(m.git_commit_line))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .overflow_hidden()
            .text_color(color)
            .child(SharedString::from(text))
    };
    div()
        .id(ElementId::NamedInteger("sync-commit".into(), ix as u64))
        .h(px(m.git_commit_row))
        .flex_shrink_0()
        .relative()
        .pl(px(m.git_sync_text_x))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            div()
                .absolute()
                .left(px(m.git_sync_dot_x))
                .top(px((m.git_commit_row - 2. * m.git_commit_line) / 2.
                    + (m.git_commit_line - m.git_commit_dot) / 2.))
                .size(px(m.git_commit_dot))
                .rounded_full()
                .bg(theme.icon_blue),
        )
        .child(line(commit.summary.clone(), theme.text_primary))
        .child(line(
            format!("{}, {date}", commit.author),
            theme.text_secondary,
        ))
}

// ---- the History tool --------------------------------------------------------

impl GitTool {
    /// The main menu's Push row is live: there are commits to push, or no
    /// upstream yet (Fleet greys it with nothing to push, menu-02).
    pub fn can_push(&self) -> bool {
        self.upstream.is_none() || self.unsynced > 0
    }

    /// The repository again (after "Create Git Repository...").
    pub fn set_repo(&mut self, repo: Option<Repo>, cx: &mut Context<Self>) {
        self.repo = repo;
        self.refresh(cx);
    }
}

/// Which of the History tool's three filter chips was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryChip {
    Branch,
    Scope,
    Author,
}

#[derive(Clone, Debug)]
pub enum HistoryToolEvent {
    /// A chip was clicked: the workspace opens its menu with its top-left
    /// corner at this window position (under the chip, M10 git pass).
    Chip(HistoryChip, gpui::Point<gpui::Pixels>),
}

/// The author chip's choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthorFilter {
    /// "me": the commits of `user.name` (history-04).
    Me(String),
    Named(String),
}

impl AuthorFilter {
    fn name(&self) -> &str {
        match self {
            AuthorFilter::Me(name) | AuthorFilter::Named(name) => name,
        }
    }

    /// The chip's label.
    fn label(&self) -> String {
        match self {
            AuthorFilter::Me(_) => "me".to_string(),
            AuthorFilter::Named(name) => name.clone(),
        }
    }
}

/// The path chip's recent scopes: `scope` first, once, at most ten.
fn remember_scope(recent: &mut Vec<Option<PathBuf>>, scope: Option<PathBuf>) {
    recent.retain(|s| *s != scope);
    recent.insert(0, scope);
    recent.truncate(10);
}

/// The path chip's label for the whole repository: `hunks (git root)`
/// (history-01).
pub fn git_root_label(root: &std::path::Path) -> String {
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    format!("{name} (git root)")
}

pub struct HistoryTool {
    repo: Option<Repo>,
    pub search: Entity<TextInput>,
    /// `git/file-history`: only this file's commits.
    file: Option<PathBuf>,
    /// The checked-out branch, and the one the branch chip chose instead.
    branch: Option<String>,
    chosen_branch: Option<String>,
    /// The author chip's choice; None is "all users".
    author: Option<AuthorFilter>,
    /// The chip whose menu is open (drawn pressed, its chevron up).
    open_chip: Option<HistoryChip>,
    /// The path chip's "Recent" scopes, newest first; None is the whole
    /// repository, there from the start.
    recent_scopes: Vec<Option<PathBuf>>,
    /// Where each chip was last laid out (branch, path, author), for
    /// hanging its menu under it.
    chip_bounds: Rc<std::cell::Cell<[gpui::Bounds<gpui::Pixels>; 3]>>,
    commits: Vec<Commit>,
    /// The commits' parents, read for the tui skin's graph.
    parents: Parents,
    /// A refresh is reading on the background executor; one asked for
    /// meanwhile runs after it.
    refreshing: bool,
    refresh_again: bool,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    /// The tui skin's body in whole cells, as last laid out.
    tui_grid: Rc<std::cell::Cell<(usize, usize)>>,
    /// The lists' scroll bars on the island's frame (the tui skin).
    tui_bars: crate::skin::FrameBars,
    /// The tui skin's first visible commit (rule 6: whole rows).
    tui_scroll: RowScroll,
    /// M12: the commit Goto chose, washed, and whether the list has still
    /// to scroll to it; the commits read, at least [`HISTORY_LIMIT`].
    revealed: Option<String>,
    reveal_pending: bool,
    /// M12: the next list read reveals its first commit (a branch's tip).
    reveal_tip: bool,
    limit: usize,
    /// The three chips as stops (branch, path, author).
    chip_focus: [FocusHandle; 3],
}

impl EventEmitter<HistoryToolEvent> for HistoryTool {}

impl Focusable for HistoryTool {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }
}

impl HistoryTool {
    pub fn new(repo: Option<Repo>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            let mut input = TextInput::new("Search commits", cx);
            input.pass_tab = true;
            input
        });
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Changed = event {
                cx.notify();
            }
        })
        .detach();
        let mut tool = HistoryTool {
            repo,
            search,
            file: None,
            branch: None,
            chosen_branch: None,
            author: None,
            open_chip: None,
            recent_scopes: vec![None],
            chip_bounds: Rc::default(),
            commits: Vec::new(),
            parents: Parents::new(),
            refreshing: false,
            refresh_again: false,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            tui_grid: Rc::default(),
            tui_bars: Default::default(),
            tui_scroll: RowScroll::default(),
            revealed: None,
            reveal_pending: false,
            reveal_tip: false,
            limit: HISTORY_LIMIT,
            chip_focus: [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()],
        };
        tool.refresh(cx);
        tool
    }

    /// M12, Goto's commit rows: the whole repository's history on the
    /// checked-out branch, no search or author, read down to the commit
    /// (`index` is its place in HEAD's log), the commit washed and scrolled
    /// to. History opens no commit further (neither does Fleet's, as far as
    /// the probes went), so this is where Goto's Enter lands.
    pub fn reveal_commit(&mut self, id: String, index: usize, cx: &mut Context<Self>) {
        self.unfilter(None, cx);
        self.limit = HISTORY_LIMIT.max(index + 1);
        self.revealed = Some(id);
        self.reveal_pending = true;
        self.reveal_tip = false;
        self.refresh(cx);
    }

    /// M12, Goto's branch rows: the branch's log (the branch chip set to
    /// it), its tip washed, the branch never checked out (both IDEs'
    /// Search Everywhere, the live pass of 2026-12-07).
    pub fn reveal_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        self.unfilter(Some(branch), cx);
        self.limit = HISTORY_LIMIT;
        self.revealed = None;
        self.reveal_pending = true;
        self.reveal_tip = true;
        self.refresh(cx);
    }

    /// The whole repository on `branch` (None: the checked-out one), no
    /// search and no author.
    fn unfilter(&mut self, branch: Option<String>, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_text("", cx));
        self.author = None;
        self.chosen_branch = branch;
        if self.file.is_some() {
            remember_scope(&mut self.recent_scopes, None);
            self.file = None;
        }
    }

    /// Where the revealed commit is among `ids` (the rows shown), and
    /// whether the list still has to scroll there (once only).
    fn reveal_target<'a>(
        revealed: Option<&str>,
        pending: &mut bool,
        mut ids: impl Iterator<Item = &'a str>,
    ) -> (Option<usize>, bool) {
        let Some(id) = revealed else {
            return (None, false);
        };
        let at = ids.position(|c| c == id);
        let scroll = at.is_some() && *pending;
        if scroll {
            *pending = false;
        }
        (at, scroll)
    }

    pub fn set_file(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        remember_scope(&mut self.recent_scopes, file.clone());
        self.file = file;
        self.refresh(cx);
    }

    /// The path chip's "Recent" section, newest first.
    pub fn recent_scopes(&self) -> &[Option<PathBuf>] {
        &self.recent_scopes
    }

    /// The branch chip's choice; None goes back to the checked-out branch.
    pub fn set_branch(&mut self, branch: Option<String>, cx: &mut Context<Self>) {
        self.chosen_branch = branch;
        self.refresh(cx);
    }

    /// The author chip's choice; None is every author.
    pub fn set_author(&mut self, author: Option<AuthorFilter>, cx: &mut Context<Self>) {
        self.author = author;
        cx.notify();
    }

    /// The chip whose menu is open, or None once it closed.
    pub fn set_open_chip(&mut self, chip: Option<HistoryChip>, cx: &mut Context<Self>) {
        if self.open_chip != chip {
            self.open_chip = chip;
            cx.notify();
        }
    }

    /// The repository again (after "Create Git Repository...").
    pub fn set_repo(&mut self, repo: Option<Repo>, cx: &mut Context<Self>) {
        self.repo = repo;
        self.refresh(cx);
    }

    /// Where a chip's menu hangs: its left edge under the chip's, 0.5
    /// under it (history-02..04).
    fn menu_anchor(&self, which: HistoryChip, cx: &App) -> Option<gpui::Point<gpui::Pixels>> {
        let ix = which as usize;
        let bounds = self.chip_bounds.get()[ix];
        if bounds.size.width <= px(0.) {
            return None;
        }
        let m = cx.global::<Metrics>();
        Some(gpui::point(
            bounds.origin.x,
            bounds.bottom() + px(m.filter_menu_top_gap),
        ))
    }

    /// Every author among the listed commits, for the chip's menu.
    pub fn authors(&self) -> Vec<String> {
        let mut authors: Vec<String> = self.commits.iter().map(|c| c.author.clone()).collect();
        authors.sort();
        authors.dedup();
        authors
    }

    /// Reads the branch and the commits again on the background executor
    /// (a chip or file chosen meanwhile is read once these have landed).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.refreshing {
            self.refresh_again = true;
            return;
        }
        self.refreshing = true;
        let chosen_branch = self.chosen_branch.clone();
        let file = self.file.clone();
        let limit = self.limit;
        // A file's history (`--follow`) is drawn as one lane.
        let graph = file.is_none();
        cx.spawn(async move |this, cx| {
            let (branch, commits, parents) = cx
                .background_spawn(async move {
                    let branch = repo.branch();
                    let commits = repo
                        .history_of(chosen_branch.as_deref(), file.as_deref(), limit)
                        .unwrap_or_default();
                    let parents = if graph {
                        parents_of(&commits)
                    } else {
                        Parents::new()
                    };
                    (branch, commits, parents)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.branch = branch;
                if std::mem::take(&mut this.reveal_tip) {
                    this.revealed = commits.first().map(|c| c.id.clone());
                }
                this.commits = commits;
                this.parents = parents;
                this.refreshing = false;
                if std::mem::take(&mut this.refresh_again) {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl HistoryTool {
    /// The commits the search and the author chip leave.
    fn shown(&self, cx: &App) -> Vec<Commit> {
        let query = self.search.read(cx).text().to_lowercase();
        let author = self.author.clone();
        self.commits
            .iter()
            .filter(|c| query.is_empty() || c.summary.to_lowercase().contains(&query))
            .filter(|c| author.as_ref().is_none_or(|a| c.author == a.name()))
            .cloned()
            .collect()
    }

    /// Tab's stops: the field, the three chips, the commits.
    fn focus_stops(&self, cx: &App) -> Vec<FocusHandle> {
        let mut out = vec![self.search.read(cx).focus_handle(cx)];
        out.extend(self.chip_focus.iter().cloned());
        out.push(self.focus_handle.clone());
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

    /// A chip pressed by a key: its menu under it.
    fn press_chip(&mut self, which: HistoryChip, cx: &mut Context<Self>) {
        if let Some(at) = self.menu_anchor(which, cx) {
            cx.emit(HistoryToolEvent::Chip(which, at));
        }
    }
}

/// The commits walk with the keys: the selection is the washed row Goto's
/// commits use; the tool opens no commit further (neither does Fleet's).
impl crate::list::ListKeys for HistoryTool {
    fn list_len(&mut self, cx: &mut Context<Self>) -> usize {
        self.shown(cx).len()
    }
    fn list_cursor(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let id = self.revealed.as_deref()?;
        self.shown(cx).iter().position(|c| c.id == id)
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown(cx);
        let Some(commit) = shown.get(ix) else {
            return;
        };
        self.revealed = Some(commit.id.clone());
        self.reveal_pending = true;
        cx.notify();
    }
}

impl Render for HistoryTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        let focused = self.search.read(cx).is_focused(window);
        let shown = self.shown(cx);
        // M12: the commit Goto chose, washed as a selected row.
        let (revealed, scroll_to) = Self::reveal_target(
            self.revealed.as_deref(),
            &mut self.reveal_pending,
            shown.iter().map(|c| c.id.as_str()),
        );
        if let (Some(ix), true) = (revealed, scroll_to) {
            self.scroll.scroll_to_item(ix);
        }
        let commits: Vec<_> = shown
            .iter()
            .enumerate()
            .map(|(ix, c)| {
                div()
                    .rounded(px(m.popup_row_radius))
                    .when(revealed == Some(ix), |d| d.bg(theme.list_bg_selected))
                    .child(commit_row(ix, c, &theme, &m))
            })
            .collect();
        let scope: SharedString = match &self.file {
            Some(f) => f
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
                .into(),
            None => self
                .repo
                .as_ref()
                .map(|r| git_root_label(&r.root))
                .unwrap_or_default()
                .into(),
        };
        // A chip (M10 git pass, history-01..04): the label in
        // `text.tertiary`, the chevron in `icon.primary`; while its menu is
        // open a `ghostButton.off.background.hovered` box and the chevron up.
        let open_chip = self.open_chip;
        let chip_bounds = self.chip_bounds.clone();
        let chip_focus = self.chip_focus.clone();
        let chip = |which: HistoryChip, id: &'static str, label: SharedString| {
            let entity = entity.clone();
            let press = entity.clone();
            let open = open_chip == Some(which);
            let bounds = chip_bounds.clone();
            let handle = &chip_focus[which as usize];
            let focused = handle.is_focused(window);
            let chip = div()
                .id(id)
                .relative()
                .h(px(m.history_chip_height))
                .pl(px(m.history_chip_pad_left))
                .pr(px(m.history_chip_pad_right))
                .flex()
                .items_center()
                .gap(px(m.history_chip_icon_gap))
                .rounded(px(m.history_chip_radius))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(theme.text_tertiary)
                .cursor_pointer()
                .when(open, |d| d.bg(theme.ghost_hovered))
                .on_click(move |event, _, cx| {
                    entity.update(cx, |this, cx| {
                        let at = this.menu_anchor(which, cx).unwrap_or(event.position());
                        cx.emit(HistoryToolEvent::Chip(which, at));
                    });
                })
                .child(
                    gpui::canvas(
                        move |b, _, _| {
                            let mut all = bounds.get();
                            all[which as usize] = b;
                            bounds.set(all);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .child(div().min_w_0().overflow_hidden().child(label))
                .child(div().flex_shrink_0().child(icon(
                    if open {
                        "expui/general/chevronUp"
                    } else {
                        "expui/general/chevronDown"
                    },
                    m.icon_size,
                    theme.icon_primary,
                )));
            focus_cycle::ring(
                focus_cycle::stop(chip, handle, move |_, cx| {
                    press.update(cx, |this, cx| this.press_chip(which, cx))
                }),
                focused,
                m.history_chip_radius,
                &theme,
                &m,
            )
        };
        let branch_label: SharedString = self
            .chosen_branch
            .clone()
            .or_else(|| self.branch.clone())
            .unwrap_or_default()
            .into();
        let author_label: SharedString = self
            .author
            .as_ref()
            .map(AuthorFilter::label)
            .unwrap_or_else(|| "all users".to_string())
            .into();
        let commits = crate::list::keys(
            div()
                .id("history-commits")
                .key_context(crate::list::context("HistoryCommits"))
                .track_focus(&self.focus_handle)
                .flex_1()
                .min_h_0()
                .mt(px(m.history_rows_gap))
                .px(px(m.panel_pad_x))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .flex()
                .flex_col()
                .children(commits),
            cx,
        );
        div()
            .key_context("HistoryTool")
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .size_full()
            .flex()
            .flex_col()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(m.git_field_top))
                    .px(px(m.panel_pad_x))
                    .child(
                        crate::search_tool::frame(focused, window, &theme, &m)
                            .h(px(m.git_field_height))
                            .gap(px(m.popup_row_icon_gap))
                            .child(icon(
                                "expui/general/search",
                                m.icon_size,
                                theme.icon_secondary,
                            ))
                            .child(div().flex_1().min_w_0().h_full().child(self.search.clone())),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(m.history_filter_gap))
                    .h(px(m.git_header_height))
                    .px(px(m.panel_pad_x + m.git_header_pad_x))
                    .flex()
                    .items_center()
                    .gap(px(m.history_chip_gap))
                    .ml(px(m.history_chip_x))
                    .child(chip(HistoryChip::Branch, "history-branch", branch_label))
                    .child(div().max_w(px(m.history_scope_max_width)).child(chip(
                        HistoryChip::Scope,
                        "history-scope",
                        scope,
                    )))
                    .child(chip(HistoryChip::Author, "history-author", author_label)),
            )
            .child(commits)
            .into_any_element()
    }
}

// ---- the tui skin ------------------------------------------------------------

/// A changed file's status as one letter, as the Files tool marks it.
fn status_letter(status: Status) -> &'static str {
    match status {
        Status::Added => "A",
        Status::Untracked => "?",
        Status::Modified => "M",
        Status::Renamed => "R",
        Status::Deleted => "D",
        Status::Conflict => "U",
        Status::Ignored => "!",
    }
}

/// `text` in at most `cols` cells, cut with `…`.
fn fit_cols(text: &str, cols: usize) -> String {
    if text.chars().count() <= cols {
        return text.to_string();
    }
    if cols == 0 {
        return String::new();
    }
    let mut out: String = text.chars().take(cols - 1).collect();
    out.push('…');
    out
}

/// A commit's day as the tui rows print it, in six cells: `Nov 01`.
fn short_date(iso: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let date = iso.split('T').next().unwrap_or(iso);
    let mut parts = date.split('-').skip(1);
    match (
        parts.next().and_then(|m| m.parse::<usize>().ok()),
        parts.next(),
    ) {
        (Some(m @ 1..=12), Some(d)) => format!("{} {d:0>2}", MONTHS[m - 1]),
        _ => fit_cols(date, 6),
    }
}

/// Each commit's parents by full id.
type Parents = std::collections::HashMap<String, Vec<String>>;

/// The graph's parents by commit id, from the history read.
fn parents_of(commits: &[Commit]) -> Parents {
    commits
        .iter()
        .map(|c| (c.id.clone(), c.parents.clone()))
        .collect()
}

/// The lanes the graph shows at most; more are clipped.
const MAX_LANES: usize = 6;

/// One commit's row of the graph, in lanes of two cells.
#[derive(Clone, Debug, Default, PartialEq)]
struct GraphRow {
    /// The commit's lane.
    col: usize,
    /// A line comes down into the commit from the row above.
    from_top: bool,
    /// The commit's first parent goes on down its lane.
    down: bool,
    /// Lanes that run straight through the row.
    pass: Vec<usize>,
    /// Lanes that end in the commit (other children of it): a diagonal
    /// from the lane's top to the commit.
    into: Vec<usize>,
    /// Lanes the commit's other parents leave on: a diagonal from the commit
    /// to the lane's bottom (a merge).
    out: Vec<usize>,
}

/// Lays `commits` (newest first) out in lanes by their parents, as `git log
/// --graph` does; a commit without known parents continues to the next row
/// (a history read without them is one lane). Returns the rows and the lane
/// count.
fn graph_rows(commits: &[&Commit], parents: &Parents) -> (Vec<GraphRow>, usize) {
    let mut lanes: Vec<Option<String>> = Vec::new();
    let mut rows = Vec::with_capacity(commits.len());
    let mut width = 1;
    let free = |lanes: &mut Vec<Option<String>>, skip: Option<usize>| -> usize {
        match (0..lanes.len()).find(|&l| lanes[l].is_none() && Some(l) != skip) {
            Some(l) => l,
            None => {
                lanes.push(None);
                lanes.len() - 1
            }
        }
    };
    for (ix, c) in commits.iter().enumerate() {
        let id = &c.id;
        let col = lanes
            .iter()
            .position(|l| l.as_ref() == Some(id))
            .unwrap_or_else(|| free(&mut lanes, None));
        let from_top = lanes[col].as_ref() == Some(id);
        let mut into = Vec::new();
        let mut pass = Vec::new();
        for (l, lane) in lanes.iter_mut().enumerate() {
            if l == col {
                continue;
            }
            match lane {
                Some(other) if other == id => {
                    into.push(l);
                    *lane = None;
                }
                Some(_) => pass.push(l),
                None => {}
            }
        }
        let ps: Vec<String> = match parents.get(id) {
            Some(ps) => ps.clone(),
            None => commits
                .get(ix + 1)
                .map(|next| vec![next.id.clone()])
                .unwrap_or_default(),
        };
        lanes[col] = ps.first().cloned();
        let mut out = Vec::new();
        for p in ps.iter().skip(1) {
            let l = match lanes.iter().position(|l| l.as_ref() == Some(p)) {
                Some(l) => l,
                None => {
                    let l = free(&mut lanes, Some(col));
                    lanes[l] = Some(p.clone());
                    l
                }
            };
            out.push(l);
        }
        width = width.max(lanes.len()).max(col + 1);
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
        rows.push(GraphRow {
            col,
            from_top,
            down: !ps.is_empty(),
            pass,
            into,
            out,
        });
    }
    (rows, width.min(MAX_LANES))
}

/// A line from `a` to `b` `t` wide: a quad along it, so a diagonal keeps
/// the stroke's width.
fn paint_segment(
    window: &mut gpui::Window,
    a: (f32, f32),
    b: (f32, f32),
    t: f32,
    color: gpui::Hsla,
) {
    if (a.0 - b.0).abs() < 0.01 {
        let x = skin::snap(window, a.0) - t / 2.;
        let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
        window.paint_quad(gpui::fill(
            gpui::Bounds::new(gpui::point(px(x), px(y0)), gpui::size(px(t), px(y1 - y0))),
            color,
        ));
        return;
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let (nx, ny) = (-dy / len * t / 2., dx / len * t / 2.);
    let p = |x: f32, y: f32| gpui::point(px(x), px(y));
    let mut path = gpui::PathBuilder::fill();
    path.move_to(p(a.0 + nx, a.1 + ny));
    path.line_to(p(b.0 + nx, b.1 + ny));
    path.line_to(p(b.0 - nx, b.1 - ny));
    path.line_to(p(a.0 - nx, a.1 - ny));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// The graph's cell columns for `lanes` lanes: two cells a lane.
fn graph_cols(lanes: usize) -> usize {
    2 * lanes.max(1)
}

/// A commit's row in the tui skin, `cols` cells wide: the graph (lines
/// through the cell centres, merges as diagonals, the commit's dot), then
/// `3aa57f3 subject author Nov 01` in columns.
#[allow(clippy::too_many_arguments)]
fn tui_commit_row(
    ix: usize,
    commit: &Commit,
    row: GraphRow,
    lanes: usize,
    cols: usize,
    cell: Cell,
    theme: &Theme,
    m: Metrics,
) -> gpui::AnyElement {
    let palette = [
        theme.icon_blue,
        theme.icon_green,
        theme.icon_yellow,
        theme.icon_red,
    ];
    let lane_color = move |l: usize| palette[l % palette.len()];
    let graph_w = graph_cols(lanes);
    let graph = gpui::canvas(
        |_, _, _| (),
        move |bounds: gpui::Bounds<gpui::Pixels>, _, window, _| {
            let t = skin::stroke(window, &m);
            let x0 = f32::from(bounds.origin.x);
            let top = f32::from(bounds.origin.y);
            let mid = top + cell.h / 2.;
            let bottom = top + cell.h;
            let x = |l: usize| x0 + l as f32 * 2. * cell.w + cell.w / 2.;
            let shown = |l: usize| l < lanes;
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                for &l in row.pass.iter().filter(|l| shown(**l)) {
                    paint_segment(window, (x(l), top), (x(l), bottom), t, lane_color(l));
                }
                for &l in &row.into {
                    paint_segment(window, (x(l), top), (x(row.col), mid), t, lane_color(l));
                }
                for &l in &row.out {
                    paint_segment(window, (x(row.col), mid), (x(l), bottom), t, lane_color(l));
                }
                let c = lane_color(row.col);
                if row.from_top {
                    paint_segment(window, (x(row.col), top), (x(row.col), mid), t, c);
                }
                if row.down {
                    paint_segment(window, (x(row.col), mid), (x(row.col), bottom), t, c);
                }
                let d = skin::snap(window, cell.w.min(cell.h) * 0.8);
                let cx0 = skin::snap(window, x(row.col) - d / 2.);
                let cy0 = skin::snap(window, mid - d / 2.);
                window.paint_quad(gpui::quad(
                    gpui::Bounds::new(gpui::point(px(cx0), px(cy0)), gpui::size(px(d), px(d))),
                    px(d / 2.),
                    c,
                    px(0.),
                    gpui::transparent_black(),
                    gpui::BorderStyle::Solid,
                ));
            });
        },
    )
    .w(cell.cols(graph_w))
    .h(px(cell.h))
    .flex_shrink_0();
    // Columns: graph, id 7, subject, author 12, date 6, a cell between
    // each; the author and then the date give way on a narrow panel.
    let author_w = if cols >= 44 + graph_w { 12 } else { 0 };
    let date_w = if cols >= 28 + graph_w { 6 } else { 0 };
    let fixed = graph_w
        + 7
        + 1
        + if author_w > 0 { author_w + 1 } else { 0 }
        + if date_w > 0 { date_w + 1 } else { 0 };
    let subject_w = cols.saturating_sub(fixed).max(1);
    let column = |text: String, w: usize, color| {
        div()
            .w(cell.cols(w))
            .ml(px(cell.w))
            .flex_shrink_0()
            .overflow_hidden()
            .text_color(color)
            .child(SharedString::from(text))
    };
    div()
        .id(ElementId::NamedInteger("tui-commit".into(), ix as u64))
        .h(px(cell.h))
        .flex_shrink_0()
        .flex()
        .whitespace_nowrap()
        .overflow_hidden()
        .hover(|s| s.bg(theme.list_bg_hovered))
        .child(graph)
        .child(
            div()
                .w(cell.cols(7))
                .flex_shrink_0()
                .overflow_hidden()
                .text_color(theme.text_secondary)
                .child(SharedString::from(commit.short_id.clone())),
        )
        .child(column(
            fit_cols(&commit.summary, subject_w),
            subject_w,
            theme.text_primary,
        ))
        .when(author_w > 0, |d| {
            d.child(column(
                fit_cols(&commit.author, author_w),
                author_w,
                theme.text_secondary,
            ))
        })
        .when(date_w > 0, |d| {
            d.child(column(
                short_date(&commit.date),
                date_w,
                theme.text_tertiary,
            ))
        })
        .into_any_element()
}

/// A `[ label ▾ ]` chip in whole cells that a hover fills.
fn tui_chip(
    id: impl Into<ElementId>,
    label: &str,
    theme: &Theme,
    cell: Cell,
) -> gpui::Stateful<gpui::Div> {
    let text = format!("[ {label} ▾ ]");
    div()
        .id(id.into())
        .flex_shrink_0()
        .w(cell.cols(Cell::text_cols(&text)))
        .h(px(cell.h))
        .whitespace_nowrap()
        .cursor_pointer()
        .text_color(theme.text_secondary)
        .hover(|s| s.bg(theme.list_bg_hovered).text_color(theme.text_primary))
        .child(SharedString::from(text))
}

impl GitTool {
    /// Stages the listed files, or unstages them when all are staged.
    fn toggle_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let entries: Vec<&StatusEntry> = self
            .entries
            .iter()
            .filter(|e| paths.contains(&e.path) && e.status != Status::Conflict)
            .collect();
        if entries.is_empty() {
            return;
        }
        let all_staged = entries.iter().all(|e| e.fully_staged());
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let result = if all_staged {
            repo.unstage(&paths)
        } else {
            repo.stage(&paths)
        };
        match result {
            Ok(()) => cx.emit(GitToolEvent::Changed),
            Err(e) => self.fail(e, cx),
        }
    }

    /// The tool in the tui skin: the commit message on `input_bg`, the
    /// buttons, the changed files in sections (`── [x] Changes 3 ──`,
    /// `── [ ] Unversioned 1 ──`) with `[x] M ◆ name  dir` rows, then the
    /// unsynced commits as history rows under their own rule.
    /// The scroll bars this view's lists set on its island's frame.
    pub fn tui_bars(&self) -> crate::skin::FrameBars {
        self.tui_bars.clone()
    }

    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.tui_bars.clear();
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let cols = self.tui_grid.get().0;
        let entity = cx.entity();
        let can_commit = self.can_commit(cx);
        // A stop holding the focus is filled as a focused row; a key
        // presses it as a click does.
        let stop = |el: gpui::Stateful<gpui::Div>, handle: &FocusHandle, press: Press| {
            let entity = entity.clone();
            focus_cycle::stop(
                focus_cycle::tui_fill(el, handle.is_focused(window), &theme),
                handle,
                move |_, cx| entity.update(cx, |this, cx| press(this, cx)),
            )
        };
        let st = &self.stops;
        let gap = || div().w(px(cell.w)).flex_shrink_0();

        // The commit message, a row on the input's colour.
        let message = div().h(px(cell.h)).flex_shrink_0().flex().child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(cell.h))
                .bg(theme.input_bg)
                .child(self.message.clone()),
        );
        let commit = entity.clone();
        let push = entity.clone();
        let options_entity = entity.clone();
        let pull = entity.clone();
        let steps = self.steps();
        let merging = self.conflicts() > 0;
        let buttons = div()
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .when(steps.is_empty(), |d| {
                d.child(stop(
                    skin::button("git-commit", self.commit_label(), can_commit, &theme, cell)
                        .when(!can_commit, |d| d.text_color(theme.text_disabled))
                        .on_click(move |_, _, cx| commit.update(cx, |this, cx| this.commit(cx))),
                    &st.commit,
                    Box::new(|this, cx| this.commit(cx)),
                ))
            })
            .children(steps.iter().enumerate().map(|(k, &(step, enabled))| {
                let entity = entity.clone();
                stop(
                    skin::button(
                        ElementId::Name(format!("tui-git-{}", step.label()).into()),
                        step.label(),
                        false,
                        &theme,
                        cell,
                    ),
                    &st.steps[step as usize],
                    Box::new(move |this, cx| this.step(step, cx)),
                )
                .when(k > 0, |d| d.ml(px(cell.w)))
                .map(|d| {
                    if enabled {
                        d.on_click(move |_, _, cx| {
                            entity.update(cx, |this, cx| this.step(step, cx))
                        })
                    } else {
                        d.text_color(theme.text_disabled)
                    }
                })
            }))
            .child(gap())
            .child(stop(
                skin::button(
                    "git-push",
                    &format!("Push ↑{}", self.unsynced),
                    false,
                    &theme,
                    cell,
                )
                .when(self.unsynced == 0, |d| d.text_color(theme.text_disabled))
                .on_click(move |_, _, cx| push.update(cx, |_, cx| cx.emit(GitToolEvent::Push))),
                &st.push,
                Box::new(|_, cx| cx.emit(GitToolEvent::Push)),
            ))
            // With an upstream, Fleet's Pull beside Push (tool-02).
            .when(self.upstream.is_some() && !self.rebasing(), |d| {
                d.child(gap()).child(stop(
                    skin::button(
                        "git-pull",
                        &format!("Pull ↓{}", self.sync.behind),
                        false,
                        &theme,
                        cell,
                    )
                    .on_click(move |_, _, cx| {
                        pull.update(cx, |_, cx| cx.emit(GitToolEvent::Pull { then_push: false }))
                    }),
                    &st.pull,
                    Box::new(|_, cx| cx.emit(GitToolEvent::Pull { then_push: false })),
                ))
            })
            .child(div().flex_1())
            .child(stop(
                tui_chip("git-options", "≡", &theme, cell)
                    .child(focus_cycle::bounds(st.options_at.clone()))
                    .on_click(move |event, _, cx| {
                        let at = event.position();
                        options_entity.update(cx, |_, cx| cx.emit(GitToolEvent::Options(at)));
                    }),
                &st.options,
                Box::new(|this, cx| this.press_options(cx)),
            ));
        let error = self.error.clone().map(|e| {
            div()
                .h(px(cell.h))
                .flex_shrink_0()
                .pl(px(cell.w))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(theme.text_dangerous)
                .child(SharedString::from(e))
        });

        // The rows below the buttons, in whole cells: the files list takes
        // the upper half, the unsynced commits the lower, under their rule.
        let below = self
            .tui_grid
            .get()
            .1
            .saturating_sub(3 + usize::from(error.is_some()));
        let files_rows = below.div_ceil(2);
        let commit_rows = below - files_rows;

        // The two sections and their rows, in one list scrolled by rows.
        let sections = [
            ("Resolve conflicts", 0usize, "git-check-conflicts"),
            ("Changes", 1, "git-check-changes"),
            ("Unversioned", 2, "git-check-unversioned"),
        ];
        let files_total = sections
            .iter()
            .map(|(_, section, _)| {
                let mut n = self.entries.iter().filter(|e| tui_section(e) == *section);
                match n.next() {
                    None => 0,
                    Some(_) => 2 + n.count(),
                }
            })
            .sum::<usize>()
            .max(1);
        self.tui_files.top = self
            .tui_files
            .top
            .min(files_total.saturating_sub(files_rows));
        let files_top = self.tui_files.top;
        let files_cols = cols;
        let mut list: Vec<gpui::AnyElement> = Vec::new();
        // The list holding the focus: its selected row filled as focused,
        // and with none selected the first file as the keyboard's cursor
        // (where Down goes), filled as hovered.
        let list_focused = self.focus_handle.is_focused(window);
        let cursor = (list_focused && self.nav_cursor(&self.nav_rows(cx)).is_none()).then_some(0);

        let mut ix = 0;
        for (title, section, check_id) in sections {
            let entries: Vec<&StatusEntry> = self
                .entries
                .iter()
                .filter(|e| tui_section(e) == section)
                .collect();
            if entries.is_empty() {
                continue;
            }
            // No mark while a conflict is left (Fleet shows no checkbox then).
            let mark = if merging {
                "   "
            } else {
                CheckState::of(entries.iter().copied()).mark()
            };
            let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
            let toggle = entity.clone();
            list.push(
                div()
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .flex()
                    .child(
                        div()
                            .id(check_id)
                            .w(cell.cols(3))
                            .flex_shrink_0()
                            .cursor_pointer()
                            .text_color(theme.text_secondary)
                            .hover(|s| s.text_color(theme.text_primary))
                            .on_click(move |_, _, cx| {
                                let paths = paths.clone();
                                toggle.update(cx, |this, cx| this.toggle_paths(paths, cx))
                            })
                            .child(mark),
                    )
                    .child(div().w(px(cell.w)).flex_shrink_0())
                    .child(skin::section(
                        cell,
                        files_cols.saturating_sub(4),
                        vec![skin::title(
                            format!("{title} {}", entries.len()),
                            theme.text_primary,
                        )],
                        theme.border,
                        theme.island_background,
                        m,
                    ))
                    .into_any_element(),
            );
            for e in entries {
                list.push(self.tui_file_row(ix, e, list_focused, cursor, cell, &theme, cx));
                ix += 1;
            }
        }
        if list.is_empty() {
            list.push(
                div()
                    .h(px(cell.h))
                    .pl(px(cell.w))
                    .text_color(theme.text_tertiary)
                    .child(if self.repo.is_some() {
                        "No changes"
                    } else {
                        "Not a git repository"
                    })
                    .into_any_element(),
            );
        }

        // Unsynced commits under a rule, the branch chip set in at its end.
        let branch: SharedString = self.branch.clone().unwrap_or_default().into();
        let chip_entity = entity.clone();
        let unsynced = skin::section(
            cell,
            cols,
            vec![skin::title(
                format!("Unsynced ↑{}", self.unsynced),
                theme.text_primary,
            )],
            theme.border,
            theme.island_background,
            m,
        )
        .child(
            div()
                .absolute()
                .top_0()
                .right(cell.cols(2))
                .flex()
                .bg(theme.island_background)
                .child(gap())
                .child(stop(
                    tui_chip("git-branch-chip", &branch, &theme, cell)
                        .text_color(theme.git_branch_tag_text)
                        .child(focus_cycle::bounds(st.chip_at.clone()))
                        .on_click(move |event, _, cx| {
                            let at = event.position();
                            chip_entity.update(cx, |_, cx| cx.emit(GitToolEvent::Branches(at)));
                        }),
                    &st.chip,
                    Box::new(|this, cx| this.press_chip(cx)),
                ))
                .child(gap()),
        );
        let listed: Vec<&Commit> = self.commits.iter().collect();
        let (graph, lanes) = graph_rows(&listed, &self.parents);
        let commits_total = listed.len();
        self.tui_commits.top = self
            .tui_commits
            .top
            .min(commits_total.saturating_sub(commit_rows));
        let commits_top = self.tui_commits.top;
        let commit_cols = cols;
        let commits: Vec<gpui::AnyElement> = listed
            .into_iter()
            .zip(graph)
            .enumerate()
            .skip(commits_top)
            .take(commit_rows)
            .map(|(ix, (c, row))| tui_commit_row(ix, c, row, lanes, commit_cols, cell, &theme, m))
            .collect();
        let files = tui_list(
            "git-rows",
            &entity,
            |this: &mut GitTool| &mut this.tui_files,
            files_top,
            files_total,
            cols,
            files_rows,
            div()
                .flex()
                .flex_col()
                .children(list.into_iter().skip(files_top).take(files_rows))
                .into_any_element(),
            cell,
            &self.tui_bars,
        );
        let commits = tui_list(
            "git-commits",
            &entity,
            |this: &mut GitTool| &mut this.tui_commits,
            commits_top,
            commits_total,
            cols,
            commit_rows,
            div().flex().flex_col().children(commits).into_any_element(),
            cell,
            &self.tui_bars,
        );
        let files = crate::list::keys(
            div()
                .key_context(crate::list::context("GitChangedFiles"))
                .track_focus(&self.focus_handle)
                .flex_shrink_0()
                .child(files),
            cx,
        );
        div()
            .key_context("GitTool")
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .child(skin::measure(cell, &self.tui_grid))
            .child(message)
            .child(div().h(px(cell.h)).flex_shrink_0().child(buttons))
            .children(error)
            .child(files)
            .child(unsynced)
            .child(commits)
            .into_any_element()
    }

    /// A changed file's row: `[x] M ◆ name  dir`, the letter and the name
    /// in the git colours, the selected row filled.
    #[allow(clippy::too_many_arguments)]
    fn tui_file_row(
        &self,
        ix: usize,
        e: &StatusEntry,
        focused: bool,
        cursor: Option<usize>,
        cell: Cell,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let name = e
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir = self
            .repo
            .as_ref()
            .and_then(|r| e.path.parent()?.strip_prefix(&r.root).ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .filter(|p| !p.is_empty());
        let old: Option<SharedString> = e.old_path.as_ref().map(|p| {
            format!(
                "({})",
                p.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            )
            .into()
        });
        let (glyph, glyph_color) = skin::file_glyph(&name, theme);
        let color = status_text_color(e.status, theme);
        let selected = self.selected.as_ref() == Some(&e.path);
        let path = e.path.clone();
        let toggle_path = e.path.clone();
        let open = cx.entity();
        let toggle = cx.entity();
        let one = |text: &'static str, color| {
            div()
                .w(px(cell.w))
                .flex_shrink_0()
                .text_color(color)
                .child(text)
        };
        div()
            .id(ElementId::NamedInteger("tui-git-row".into(), ix as u64))
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor_pointer()
            .when(selected && focused, |d| d.bg(theme.list_bg_focused))
            .when(selected && !focused, |d| d.bg(theme.list_bg_selected))
            .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
            .when(cursor == Some(ix), |d| d.bg(theme.list_bg_hovered))
            .on_click(move |event, window, cx| {
                open.update(cx, |this, cx| {
                    this.selected = Some(path.clone());
                    this.selected_dir = None;
                    this.focus_handle.focus(window, cx);
                    if event.click_count() == 2 {
                        cx.emit(GitToolEvent::Diff(path.clone()));
                    }
                    cx.notify();
                });
            })
            .child(
                div()
                    .id(ElementId::NamedInteger("tui-git-check".into(), ix as u64))
                    .w(cell.cols(3))
                    .flex_shrink_0()
                    .text_color(theme.text_secondary)
                    .hover(|s| s.text_color(theme.text_primary))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        toggle.update(cx, |this, cx| this.toggle(toggle_path.clone(), cx))
                    })
                    .child(if self.conflicts() > 0 {
                        "   "
                    } else {
                        CheckState::of([e]).mark()
                    }),
            )
            .child(div().w(px(cell.w)).flex_shrink_0())
            .child(one(status_letter(e.status), color))
            .child(div().w(px(cell.w)).flex_shrink_0())
            .child(one(glyph, glyph_color))
            .child(div().w(px(cell.w)).flex_shrink_0())
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(color)
                    .child(SharedString::from(name)),
            )
            .children(old.map(|o| {
                div()
                    .ml(px(cell.w))
                    .flex_shrink_0()
                    .text_color(theme.text_secondary)
                    .line_through()
                    .child(o)
            }))
            .children(dir.map(|d| {
                div()
                    .ml(cell.cols(2))
                    .min_w_0()
                    .overflow_hidden()
                    .text_color(theme.text_tertiary)
                    .child(SharedString::from(d))
            }))
            .into_any_element()
    }
}

impl HistoryTool {
    /// The History tool in the tui skin: the search field as a row, the
    /// chips as `[ label ▾ ]` segments, a rule with the count set in, then
    /// the commits with their graph.
    /// The scroll bars this view's lists set on its island's frame.
    pub fn tui_bars(&self) -> crate::skin::FrameBars {
        self.tui_bars.clone()
    }

    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.tui_bars.clear();
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let cols = self.tui_grid.get().0;
        let entity = cx.entity();
        let query = self.search.read(cx).text().to_lowercase();
        let author = self.author.clone();
        let shown: Vec<&Commit> = self
            .commits
            .iter()
            .filter(|c| query.is_empty() || c.summary.to_lowercase().contains(&query))
            .filter(|c| author.as_ref().is_none_or(|a| c.author == a.name()))
            .collect();
        let n = shown.len();
        let (revealed, scroll_to) = Self::reveal_target(
            self.revealed.as_deref(),
            &mut self.reveal_pending,
            shown.iter().map(|c| c.id.as_str()),
        );
        // A filtered list skips commits, so its graph is one lane.
        let filtered = !query.is_empty() || author.is_some();
        let none = Parents::new();
        let (graph, lanes) = graph_rows(&shown, if filtered { &none } else { &self.parents });
        // The field, the chips and the rule above the commits.
        let visible = self.tui_grid.get().1.saturating_sub(3);
        if let (Some(ix), true) = (revealed, scroll_to) {
            crate::file_tree::reveal_rows(&mut self.tui_scroll, Some(ix), n, visible.max(1));
        }
        let top = self.tui_scroll.top.min(n.saturating_sub(visible));
        self.tui_scroll.top = top;
        let commit_cols = cols;
        let commits: Vec<gpui::AnyElement> = shown
            .into_iter()
            .zip(graph)
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, (c, row))| {
                let row = tui_commit_row(ix, c, row, lanes, commit_cols, cell, &theme, m);
                if revealed == Some(ix) {
                    div()
                        .bg(theme.list_bg_selected)
                        .child(row)
                        .into_any_element()
                } else {
                    row
                }
            })
            .collect();
        let scope = match &self.file {
            Some(f) => f
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            None => self
                .repo
                .as_ref()
                .map(|r| git_root_label(&r.root))
                .unwrap_or_default(),
        };
        let branch = self
            .chosen_branch
            .clone()
            .or_else(|| self.branch.clone())
            .unwrap_or_default();
        let author_label = self
            .author
            .as_ref()
            .map(AuthorFilter::label)
            .unwrap_or_else(|| "all users".to_string());
        let open_chip = self.open_chip;
        let chip_bounds = self.chip_bounds.clone();
        let chip_focus = self.chip_focus.clone();
        let chip = |which: HistoryChip, id: &'static str, label: String| {
            let entity = entity.clone();
            let press = entity.clone();
            let bounds = chip_bounds.clone();
            let handle = &chip_focus[which as usize];
            // The open chip's cells filled while its menu is up, the one
            // holding the focus as a focused row.
            let chip = tui_chip(id, &fit_cols(&label, 16), &theme, cell)
                .when(open_chip == Some(which), |d| {
                    d.bg(theme.list_bg_hovered).text_color(theme.text_primary)
                })
                .relative()
                .child(
                    gpui::canvas(
                        move |b, _, _| {
                            let mut all = bounds.get();
                            all[which as usize] = b;
                            bounds.set(all);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .on_click(move |event, _, cx| {
                    let at = event.position();
                    entity.update(cx, |_, cx| cx.emit(HistoryToolEvent::Chip(which, at)));
                });
            focus_cycle::stop(
                focus_cycle::tui_fill(chip, handle.is_focused(window), &theme),
                handle,
                move |_, cx| press.update(cx, |this, cx| this.press_chip(which, cx)),
            )
        };
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        let field = div().h(px(cell.h)).flex_shrink_0().flex().child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(cell.h))
                .bg(theme.input_bg)
                .child(self.search.clone()),
        );
        let chips = div()
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .overflow_hidden()
            .child(gap())
            .child(chip(HistoryChip::Branch, "history-branch", branch))
            .child(gap())
            .child(chip(HistoryChip::Scope, "history-scope", scope))
            .child(gap())
            .child(chip(HistoryChip::Author, "history-author", author_label));
        // The field is inside the list's context here: a field keeps its
        // own Left, Right, Home, End and Enter, Up and Down walk the commits.
        crate::list::keys(div(), cx)
            .key_context(crate::list::context("HistoryTool"))
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .child(skin::measure(cell, &self.tui_grid))
            .child(field)
            .child(chips)
            .child(skin::section(
                cell,
                cols,
                vec![skin::title(
                    format!("{n} commit{}", if n == 1 { "" } else { "s" }),
                    theme.text_secondary,
                )],
                theme.border,
                theme.island_background,
                m,
            ))
            .child(tui_list(
                "history-commits",
                &entity,
                |this: &mut HistoryTool| &mut this.tui_scroll,
                top,
                n,
                cols,
                visible,
                div().flex().flex_col().children(commits).into_any_element(),
                cell,
                &self.tui_bars,
            ))
            .into_any_element()
    }
}

// ---- lists in whole rows (the tui skin, rule 6) ------------------------------

/// A list region in the tui skin, `cols` x `rows` cells, scrolled by whole
/// rows (rule 6): `body` is the rows from `top` on, laid out by the caller
/// in `cols` cells. The wheel moves the first row through `scroll_of` in
/// whole rows, and the list's scroll bar is set on the island's right frame
/// line through `bars` (`skin::FrameBars`), dragged and paged by rows.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tui_list<V: 'static>(
    id: &'static str,
    entity: &Entity<V>,
    scroll_of: fn(&mut V) -> &mut RowScroll,
    top: usize,
    total: usize,
    cols: usize,
    rows: usize,
    body: gpui::AnyElement,
    cell: Cell,
    bars: &skin::FrameBars,
) -> gpui::Stateful<gpui::Div> {
    let wheel = entity.clone();
    let scroll = entity.clone();
    div()
        .id(id)
        .relative()
        .flex_shrink_0()
        .w(cell.cols(cols))
        .h(cell.rows(rows))
        .overflow_hidden()
        .on_scroll(move |e, _, cx| {
            wheel.update(cx, |v, cx| {
                if scroll_of(v).wheel(e, cell, total, rows) {
                    cx.notify();
                }
            });
        })
        .child(
            div()
                .w(cell.cols(cols))
                .h(cell.rows(rows))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(body),
        )
        .child(bars.add(top, rows, total, move |to, cx| {
            scroll.update(cx, |v, cx| {
                let s = scroll_of(v);
                if s.top != to {
                    s.top = to;
                    cx.notify();
                }
            });
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(staged: bool, unstaged: bool) -> StatusEntry {
        StatusEntry {
            path: PathBuf::from("/w/a.txt"),
            status: Status::Modified,
            staged,
            unstaged,
            old_path: None,
        }
    }

    /// Fleet's grouped rows (tool-05): `hunks 3 files`, `.fleet 1 file`,
    /// `settings.json`, `src 2 files`, `deep/er 1 file`, `x.rs`, `main.rs`.
    #[test]
    fn groups_by_directory_as_fleet_does() {
        let at = |p: &str| StatusEntry {
            path: PathBuf::from("/w").join(p),
            ..entry(false, true)
        };
        let entries = [
            at("src/main.rs"),
            at(".fleet/settings.json"),
            at("src/deep/er/x.rs"),
        ];
        let refs: Vec<&StatusEntry> = entries.iter().collect();
        let none = std::collections::HashSet::new();
        let rows = tree_rows(&refs, std::path::Path::new("/w"), "hunks", &none);
        let shown: Vec<String> = rows
            .iter()
            .map(|r| match r {
                TreeRow::Folder {
                    label,
                    depth,
                    files,
                    ..
                } => format!("{depth} {label} {}", files_label(files.len())),
                TreeRow::File { ix, depth } => format!(
                    "{depth} {}",
                    entries[*ix].path.file_name().unwrap().to_string_lossy()
                ),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "0 hunks 3 files",
                "1 .fleet 1 file",
                "2 settings.json",
                "1 src 2 files",
                "2 deep/er 1 file",
                "3 x.rs",
                "2 main.rs",
            ]
        );
        // A folded folder hides what is under it, its count kept.
        let folded = [PathBuf::from("src")].into_iter().collect();
        let rows = tree_rows(&refs, std::path::Path::new("/w"), "hunks", &folded);
        assert_eq!(rows.len(), 4);
        assert!(matches!(&rows[3], TreeRow::Folder { files, .. } if files.len() == 2));
        // M10: nothing changed, no root row.
        assert!(tree_rows(&[], std::path::Path::new("/w"), "hunks", &none).is_empty());
    }

    #[test]
    fn the_path_chip_remembers_its_scopes() {
        let mut recent = vec![None];
        remember_scope(&mut recent, Some(PathBuf::from("a.rs")));
        remember_scope(&mut recent, Some(PathBuf::from("b.rs")));
        remember_scope(&mut recent, Some(PathBuf::from("a.rs")));
        assert_eq!(
            recent,
            [
                Some(PathBuf::from("a.rs")),
                Some(PathBuf::from("b.rs")),
                None
            ]
        );
        for i in 0..20 {
            remember_scope(&mut recent, Some(PathBuf::from(format!("{i}.rs"))));
        }
        assert_eq!(recent.len(), 10);
        assert_eq!(
            git_root_label(std::path::Path::new("/w/hunks")),
            "hunks (git root)"
        );
    }

    #[test]
    fn a_file_with_single_changes_staged_is_half_checked() {
        let (all, part, none) = (entry(true, false), entry(true, true), entry(false, true));
        assert_eq!(CheckState::of([&all]), CheckState::All);
        assert_eq!(CheckState::of([&part]), CheckState::Some);
        assert_eq!(CheckState::of([&none]), CheckState::Off);
        // A header over several.
        assert_eq!(CheckState::of([&all, &all]), CheckState::All);
        assert_eq!(CheckState::of([&all, &none]), CheckState::Some);
        assert_eq!(CheckState::of([&part, &all]), CheckState::Some);
        assert_eq!(CheckState::of([&none, &none]), CheckState::Off);
        assert_eq!(CheckState::of(Vec::<&StatusEntry>::new()), CheckState::Off);
        assert_eq!(CheckState::Some.mark(), "[-]");
    }
}
