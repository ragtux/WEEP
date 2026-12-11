//! One open file: its buffer, language, highlight spans, syntax tree and
//! folds, shared by every editor view that shows it (a tab in each split).
//! Views keep their own cursor and scroll; edits made through any of them
//! land here, and every view observes the document to repaint.
//!
//! With Smart Mode on (M7) the language server feeds the document too: its
//! diagnostics replace the parser's syntax errors as the problems, and its
//! semantic tokens colour spans over the tree-sitter highlighting
//! (`editor.semanticHighlighting`), and its code lenses are the code vision
//! rows above declarations (`editor.showCodeVision`), and its inlay hints
//! are drawn in the lines (`editor.showInlayHints`). All are kept with the
//! buffer version they were computed for and moved through the edits made
//! since. So are its runnables, the gutter's run icons (`run_icons.rs`).
//!
//! The file's breakpoints (M8) live in the app's `BreakpointStore`, not here;
//! every edit moves them with their lines. The ones an edit deleted with
//! their lines are kept here (`removed_breakpoints`), tied to this buffer's
//! undo steps, so undoing the deletion brings them back.

use crate::annotations::{
    Annotations, CoverageAnchors, FileCoverage, GutterMark, LineCoverage, SpanLabel,
};
use crate::breakpoints::{BreakpointStore, Removed, Tracked};
use crate::run_icons::{Generated, RunIcons};
use gpui::{AppContext, Context, EventEmitter, Task};
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use weep_lsp::inlay::{Hint, Side};
use weep_settings::{EditorConfig, EndOfLine, IndentStyle, Settings};
use weep_syntax::{Fold, Highlighter, InputEdit, Language, Span, Symbol, SyntaxTree};
use weep_text::{Buffer, ByteEdit, BytePoint, CharKind, Edit, EditText, Indent, Piece};

mod spell;
pub use spell::SpellKind;

#[derive(Clone, Debug)]
pub enum DocumentEvent {
    /// The text or the dirty state changed; tabs and the title bar re-read it.
    Changed,
    Saved,
    /// The git line status was read again; the editor repaints its gutter.
    StatusChanged,
}

/// What the indentation was derived from, to notice a settings change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct IndentSource {
    tab_size: usize,
    style: IndentStyle,
    auto_detect: bool,
}

/// M12: the source [`Document::problems_by_source`] names for the parser's
/// syntax problems.
pub const SYNTAX_SOURCE: &str = "syntax";

/// How bad a problem is: the server's severity, or an error for the
/// parser's. Each paints with its own `problem.*` attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    /// `problem.warning.weak` (LSP's hint).
    Weak,
    Info,
}

/// One problem in a document: a char range (empty for a missing token) and
/// a message; the server's diagnostic when it came from one, for the quick
/// fixes it is asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub range: Range<usize>,
    pub message: String,
    pub severity: Severity,
    /// `problem.unused`: the server tagged the range as unnecessary.
    pub unused: bool,
    /// `problem.deprecated`.
    pub deprecated: bool,
    pub diagnostic: Option<weep_lsp::lsp_types::Diagnostic>,
}

/// One list of problems a source gave for a document.
#[derive(Clone, Debug)]
struct SourceList {
    /// The server's (or the checker's) id.
    source: &'static str,
    /// The list is the answer to a request (`textDocument/diagnostic`),
    /// not what the server published by itself. A server may do both
    /// (rust-analyzer publishes its own diagnostics with its check's and
    /// answers with its own alone): neither list replaces the other, and
    /// what both hold shows once.
    pulled: bool,
    /// The buffer version the ranges are in.
    at: u64,
    problems: Vec<Problem>,
}

/// The lists together in the current text, each moved through the edits
/// since its version, in document order; with each problem the source
/// that gave it. A problem a source both published and answered with is
/// there once.
fn merged_lists(buffer: &Buffer, lists: &mut [SourceList]) -> Vec<(&'static str, Problem)> {
    for list in lists.iter_mut() {
        move_problems(buffer, &mut list.at, &mut list.problems);
    }
    let mut all = Vec::new();
    for list in lists.iter() {
        let twin = lists
            .iter()
            .find(|other| list.pulled && !other.pulled && other.source == list.source);
        let fresh = list
            .problems
            .iter()
            .filter(|p| twin.is_none_or(|twin| !twin.problems.contains(p)));
        all.extend(fresh.map(|p| (list.source, p.clone())));
    }
    all.sort_by_key(|(_, p)| (p.range.start, p.range.end));
    all
}

/// A semantic token's span as a char range with its Fleet attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticSpan {
    pub range: Range<usize>,
    pub attribute: &'static str,
}

/// A code vision entry (Fleet's `editor.showCodeVision`): a resolved code
/// lens's title, drawn in a short row above the line holding `offset` (a
/// char offset), and the command a click on it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Lens {
    pub offset: usize,
    pub title: String,
    /// Shared: the rows of code vision are made again per edit, and a
    /// command's arguments are deep JSON.
    pub command: std::sync::Arc<weep_lsp::lsp_types::Command>,
}

/// Code vision by row: each buffer row with a lens, and its lenses.
pub type CodeVisionRows = Vec<(usize, Vec<Lens>)>;

/// What `code_vision()` was made for: the buffer version, the lenses'
/// generation and the analysis's version (M12: the authors' declarations).
type CodeVisionKey = (u64, u64, u64);

/// What a file's blame was read against (M12, the author as code vision):
/// HEAD's commit and the file's modification time.
pub type AuthorKey = (Option<String>, Option<std::time::SystemTime>);

/// The file's blame for the code vision's authors (M12): one line per row
/// of the text of `version`, and where each of those rows started.
struct AuthorBlame {
    key: AuthorKey,
    version: u64,
    starts: Vec<usize>,
    lines: Vec<weep_git::BlameLine>,
}

pub struct Document {
    pub path: Option<PathBuf>,
    pub buffer: Buffer,
    pub language: Option<Language>,
    /// The `.editorconfig` values for the path, read when the file opened.
    pub editorconfig: EditorConfig,
    highlighter: Highlighter,
    /// The merged spans (syntax under semantic) of the bytes last asked
    /// for (the rows a view painted), for `spans_key`: the buffer version,
    /// the tree's generation, the semantic tokens' and the byte ranges.
    spans: Vec<Span>,
    spans_key: Option<(u64, u64, u64, Vec<Range<usize>>)>,
    /// M12: the TODO patterns (`weep.todo.patterns`) whose matches in
    /// comments paint with `comment.todo`.
    todo_patterns: weep_search::todo::TodoPatterns,
    todo_setting: Option<Vec<String>>,
    /// The syntax tree, parsed from the text of version `tree_version` and
    /// told the edits since, up to version `tree_edited`; `tree_generation`
    /// counts the trees put in its place.
    tree: Option<SyntaxTree>,
    tree_version: Option<u64>,
    tree_edited: Option<u64>,
    tree_generation: u64,
    /// What the newest parse found: folds, syntax errors and symbols, for
    /// the version it parsed.
    analysis: Option<Analysis>,
    /// A parse running off the main thread (`schedule_parse`).
    parsing: Option<Task<()>>,
    /// Fleet's spellchecker: the misspelled words last found
    /// (`document/spell.rs`).
    spell: spell::SpellState,
    /// A context has started a parse in the background: what the parse
    /// finds is then shown as last found, moved through the edits since,
    /// and never waited for on the main thread.
    background: bool,
    /// The analysis's folds moved to the current text, for the buffer
    /// version and the analysis's version.
    folds: Vec<Fold>,
    folds_version: Option<(u64, u64)>,
    /// The parser's syntax errors (M6), as char ranges with a message, the same way.
    syntax_problems: Vec<Problem>,
    syntax_problems_version: Option<(u64, u64)>,
    /// The file's symbols (Goto's, the crumbs'), the same way.
    /// Every symbol of the last parse, moved to the current text; each
    /// reader's own list beside it (`weep_syntax::symbols`).
    symbols: Vec<Symbol>,
    searched: Vec<Symbol>,
    outlined: Vec<Symbol>,
    symbols_version: Option<(u64, u64)>,
    /// The crumbs' chain of names for a row, the same way and per row.
    chain: Option<((u64, u64, usize), Vec<String>)>,
    /// The server's diagnostics (M7), for the version they were received
    /// at; `None` while no server has published for this file.
    diagnostics: Option<(u64, Vec<Problem>)>,
    /// M11: what each server on this file last published, by the server's
    /// id, with the version it is in; `diagnostics` is these together. A
    /// server has two lists when it both publishes and answers when asked
    /// ([`SourceList::pulled`]).
    diagnostic_sources: Vec<SourceList>,
    /// The server's semantic tokens (M7) for the version they were
    /// computed at, and a counter bumped whenever they are replaced.
    semantic: Option<(u64, Vec<SemanticSpan>)>,
    semantic_generation: u64,
    /// The server's code lenses (M7) for the version they were computed at,
    /// sorted by offset.
    code_vision: Option<(u64, Vec<Lens>)>,
    /// `code_vision()` for a buffer version and the lenses' generation:
    /// a view asks several times a frame, and moving every lens (with its
    /// command's arguments) was 8 ms a call in a long file.
    code_vision_rows: RefCell<Option<(CodeVisionKey, Rc<CodeVisionRows>)>>,
    code_vision_generation: u64,
    /// M12: the blame the code vision's author entries are counted from
    /// (`code_author.rs`), while `weep.editor.showCodeAuthor` is on.
    author_blame: Option<AuthorBlame>,
    /// The server's inlay hints (M7) in the current text (`edit` moves
    /// them), in the order they are drawn, and a counter bumped whenever
    /// they change.
    inlay_hints: Vec<Hint>,
    inlay_generation: u64,
    /// The server's runnables (M7).
    run_icons: Option<RunIcons>,
    /// The run icons of the tests the syntax tree shows, where no server
    /// names them (`workspace/test_icons.rs`); the server's win.
    source_icons: Option<RunIcons>,
    /// M9: what other lanes hand the editor to draw (`annotations.rs`): the
    /// labels on related spans and the gutter marks.
    annotations: Annotations,
    /// M9: the coverage run this document last looked at (the store's
    /// generation) and, when the run measured this file while the buffer
    /// held its saved text, the lines anchored in the buffer.
    coverage: Option<(u64, Option<CoverageAnchors>)>,
    /// `coverage_rows` for a buffer version.
    coverage_rows: Option<(u64, Vec<LineCoverage>)>,
    indent_source: Option<IndentSource>,
    /// The file's modification time when it was read or written.
    disk_modified: Option<std::time::SystemTime>,
    /// The file changed on disk while this text had unsaved edits: the editor
    /// shows Fleet's banner until Overwrite or Reload.
    pub conflict: bool,
    /// The changed runs against HEAD (`editor.showLineStatus`), read with the
    /// git status; against the saved text, not the unsaved edits (estimate:
    /// Fleet diffs the buffer).
    pub hunks: Vec<weep_git::Hunk>,
    /// M10: git holds the file unmerged (read with the git status): its
    /// editors draw the marker blocks with Fleet's chips (merge-20).
    pub merge_conflict: bool,
    /// Breakpoints edits deleted with their lines, until their undo step is
    /// undone or leaves the stack (M8, `breakpoints::Removed`).
    removed_breakpoints: Removed,
    /// M12: the same for the file's bookmarks (`bookmarks::Tracked`).
    removed_bookmarks: Removed<crate::bookmarks::Bookmark>,
    /// M10 (`file_states.rs`): the file's state as Fleet shows it. Its path
    /// is gone from disk (the tab's title struck through), it cannot be
    /// written (edits refused with the read-only card), or it is past
    /// `localBigFileMinimumThreshold` and was not read (its size; the
    /// editor shows the big-file empty state and the text stays empty).
    gone: bool,
    read_only: bool,
    too_big: Option<u64>,
}

fn modified_time(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Whether a file last read or written at `then` (none: it was not there)
/// has changed, its time being `now`. One that is gone has nothing to lose.
fn differs_from_disk(
    then: Option<std::time::SystemTime>,
    now: Option<std::time::SystemTime>,
) -> bool {
    now.is_some() && now != then
}

impl EventEmitter<DocumentEvent> for Document {}

impl Document {
    pub fn new(path: Option<PathBuf>, text: &str, settings: &Settings) -> Self {
        let language = path.as_deref().and_then(Language::from_path);
        let editorconfig = path
            .as_deref()
            .map(EditorConfig::for_path)
            .unwrap_or_default();
        let mut doc = Document {
            path,
            buffer: Buffer::new(text),
            language,
            editorconfig,
            highlighter: Highlighter::new(),
            spans: Vec::new(),
            spans_key: None,
            todo_patterns: todo_patterns(settings),
            todo_setting: settings.weep_todo_patterns(),
            tree: None,
            tree_version: None,
            tree_edited: None,
            tree_generation: 0,
            analysis: None,
            parsing: None,
            spell: spell::SpellState::default(),
            background: false,
            folds: Vec::new(),
            folds_version: None,
            syntax_problems: Vec::new(),
            syntax_problems_version: None,
            symbols: Vec::new(),
            searched: Vec::new(),
            outlined: Vec::new(),
            symbols_version: None,
            chain: None,
            diagnostics: None,
            diagnostic_sources: Vec::new(),
            semantic: None,
            semantic_generation: 0,
            code_vision: None,
            code_vision_rows: RefCell::new(None),
            code_vision_generation: 0,
            author_blame: None,
            inlay_hints: Vec::new(),
            inlay_generation: 0,
            run_icons: None,
            source_icons: None,
            indent_source: None,
            disk_modified: None,
            conflict: false,
            hunks: Vec::new(),
            merge_conflict: false,
            removed_breakpoints: Removed::default(),
            removed_bookmarks: Removed::default(),
            annotations: Annotations::default(),
            coverage: None,
            coverage_rows: None,
            gone: false,
            read_only: false,
            too_big: None,
        };
        doc.read_only = doc
            .path
            .as_deref()
            .is_some_and(crate::file_states::read_only);
        doc.disk_modified = doc.path.as_deref().and_then(modified_time);
        doc.refresh_indent(settings);
        doc
    }

    pub fn set_hunks(&mut self, hunks: Vec<weep_git::Hunk>, cx: &mut Context<Self>) {
        if self.hunks != hunks {
            self.hunks = hunks;
            cx.emit(DocumentEvent::StatusChanged);
            cx.notify();
        }
    }

    /// Whether git holds the file unmerged (M10, merge-20).
    pub fn set_merge_conflict(&mut self, conflict: bool, cx: &mut Context<Self>) {
        if self.merge_conflict != conflict {
            self.merge_conflict = conflict;
            cx.emit(DocumentEvent::StatusChanged);
            cx.notify();
        }
    }

    /// Revert on the line-status popup: HEAD's lines take the hunk's place
    /// (the whole text is replaced in one edit, an approximation).
    pub fn revert_hunk(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(hunk) = self.hunks.get(ix).cloned() else {
            return;
        };
        let text = self.buffer.text();
        let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        let end = (hunk.row + hunk.rows).min(lines.len());
        let row = hunk.row.min(lines.len());
        lines.splice(row..end, hunk.old.iter().cloned());
        let new_text = lines.join("\n");
        self.edit(cx, |buffer| buffer.set_text(&new_text));
        let shift = hunk.old.len() as isize - hunk.rows as isize;
        self.hunks.remove(ix);
        for h in self.hunks.iter_mut().filter(|h| h.row > hunk.row) {
            h.row = (h.row as isize + shift).max(0) as usize;
        }
        cx.emit(DocumentEvent::StatusChanged);
        cx.notify();
    }

    /// The file on disk is newer (or older) than what was read or written.
    pub fn disk_changed(&self) -> bool {
        if self.too_big.is_some() {
            return false;
        }
        let now = self.path.as_deref().and_then(modified_time);
        differs_from_disk(self.disk_modified, now)
    }

    /// Whether writing these unsaved edits would replace a change on disk
    /// that they are not based on (another window's save, say). Looks at
    /// the disk now, as the last poll may be older than the change, and
    /// raises the banner, whose Overwrite writes them all the same.
    pub fn would_overwrite(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.conflict && self.is_dirty() && self.disk_changed() {
            self.note_disk_change(cx);
        }
        // A noted change is no longer a newer time, only the conflict.
        self.conflict
    }

    /// The file changed under the document: a clean one follows the disk, an
    /// edited one raises the banner.
    pub fn note_disk_change(&mut self, cx: &mut Context<Self>) {
        if self.is_dirty() {
            self.conflict = true;
            self.disk_modified = self.path.as_deref().and_then(modified_time);
            cx.notify();
        } else if let Err(e) = self.reload_from_disk(cx) {
            eprintln!("weep: cannot reload {}: {e:#}", self.title());
        }
    }

    /// Replaces the text with the file's (Reload).
    pub fn reload_from_disk(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        if self.too_big.is_some() {
            return Ok(());
        }
        let text = std::fs::read_to_string(&path)?;
        self.edit(cx, |buffer| buffer.set_text(&text));
        self.buffer.mark_saved();
        self.disk_modified = modified_time(&path);
        self.conflict = false;
        cx.emit(DocumentEvent::Saved);
        cx.notify();
        Ok(())
    }

    pub fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into())
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer.is_dirty()
    }

    /// The file's path is gone from disk (M10: the tab's title struck through).
    pub fn is_gone(&self) -> bool {
        self.gone
    }

    /// The file cannot be written (M10: edits are refused with Fleet's card).
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// The file's size when it was too big to read (M10: the big-file empty state).
    pub fn too_big(&self) -> Option<u64> {
        self.too_big
    }

    pub fn set_too_big(&mut self, size: Option<u64>) {
        self.too_big = size;
    }

    /// Looks at the file again for the disk poll: gone or back, writable or
    /// not. Repaints the views and answers true when either changed.
    pub fn check_file(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        let gone = !path.exists();
        let read_only = !gone && crate::file_states::read_only(path);
        if gone == self.gone && (gone || read_only == self.read_only) {
            return false;
        }
        self.gone = gone;
        if !gone {
            self.read_only = read_only;
        }
        cx.notify();
        true
    }

    /// The file moved (`files/rename`): the language follows the new name.
    pub fn set_path(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        // M8: the breakpoints go with the file.
        if let (Some(from), Some(to), Some(store)) = (
            self.path.clone(),
            path.clone(),
            BreakpointStore::try_global(cx),
        ) {
            store.update(cx, |store, cx| store.rename_path(&from, &to, cx));
        }
        // M12: so do the bookmarks.
        if let (Some(from), Some(to), Some(store)) = (
            self.path.clone(),
            path.clone(),
            crate::bookmarks::BookmarkStore::try_global(cx),
        ) {
            store.update(cx, |store, cx| store.rename_path(&from, &to, cx));
        }
        self.retarget(path);
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// `set_path` without the app: the new path's language and
    /// `.editorconfig`, and nothing computed for the old one kept.
    fn retarget(&mut self, path: Option<PathBuf>) {
        self.language = path.as_deref().and_then(Language::from_path);
        self.editorconfig = path
            .as_deref()
            .map(EditorConfig::for_path)
            .unwrap_or_default();
        self.disk_modified = path.as_deref().and_then(modified_time);
        self.path = path;
        self.spans_key = None;
        self.tree = None;
        self.tree_version = None;
        self.tree_edited = None;
        self.tree_generation += 1;
        self.analysis = None;
        self.parsing = None;
        self.folds.clear();
        self.folds_version = None;
        self.syntax_problems.clear();
        self.syntax_problems_version = None;
        self.symbols.clear();
        self.symbols_version = None;
        self.chain = None;
        self.diagnostics = None;
        self.diagnostic_sources.clear();
        self.semantic = None;
        self.code_vision = None;
        self.author_blame = None;
        self.code_vision_generation += 1;
        self.replace_inlay_hints(Vec::new());
    }

    /// The indentation the buffer edits with: `editor.tabSize` and
    /// `editor.indentStyle`, overridden by `.editorconfig`, overridden by what
    /// the file itself uses when `editor.autoDetectIndentation` is on.
    pub fn refresh_indent(&mut self, settings: &Settings) {
        // M12: read with the settings too, the TODO patterns.
        let patterns = settings.weep_todo_patterns();
        if patterns != self.todo_setting {
            self.todo_setting = patterns;
            self.todo_patterns = todo_patterns(settings);
            self.spans_key = None;
        }
        let source = IndentSource {
            tab_size: settings.editor_tab_size(),
            style: settings.editor_indent_style(),
            auto_detect: settings.editor_auto_detect_indentation(),
        };
        if self.indent_source.as_ref() == Some(&source) {
            return;
        }
        let mut indent = match source.style {
            IndentStyle::Tabs => Indent::tabs(source.tab_size),
            IndentStyle::Spaces => Indent::spaces(source.tab_size),
        };
        let ec = &self.editorconfig;
        if let Some(width) = ec.indent_size.or(ec.tab_width) {
            indent.width = width.max(1);
        }
        if let Some(style) = ec.indent_style {
            indent.use_tabs = style == IndentStyle::Tabs;
        }
        if source.auto_detect {
            if let Some(detected) = Indent::detect(&self.buffer.text()) {
                indent = detected;
                if detected.use_tabs {
                    indent.width = ec.tab_width.unwrap_or(source.tab_size).max(1);
                }
            }
        }
        self.buffer.set_indent(indent);
        self.indent_source = Some(source);
    }

    /// Runs an edit on the buffer and tells every view. The file's
    /// breakpoints (M8) follow the edit's lines (`breakpoints::Tracked`).
    pub fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer)) {
        let before = self.buffer.version();
        let breakpoints = Tracked::before_edit(
            self.path.as_deref(),
            &self.buffer,
            &self.removed_breakpoints,
            cx,
        );
        // M12: the bookmarks follow by the same rule.
        let bookmarks = crate::bookmarks::Tracked::before_edit(
            self.path.as_deref(),
            &self.buffer,
            &self.removed_bookmarks,
            cx,
        );
        f(&mut self.buffer);
        if self.buffer.version() != before {
            self.schedule_parse(cx);
            self.schedule_spelling(cx);
            self.move_inlay_hints(before);
            if let Some(tracked) = breakpoints {
                tracked.after_edit(&self.buffer, &mut self.removed_breakpoints, cx);
            }
            if let Some(tracked) = bookmarks {
                tracked.after_edit(&self.buffer, &mut self.removed_bookmarks, cx);
            }
            cx.emit(DocumentEvent::Changed);
            cx.notify();
        }
    }

    /// `editor/change-line-endings`: the file is written back with the other
    /// ending; the text in memory stays LF.
    pub fn set_crlf(&mut self, crlf: bool, cx: &mut Context<Self>) {
        if self.buffer.uses_crlf() != crlf {
            self.buffer.set_crlf(crlf);
            cx.emit(DocumentEvent::Changed);
            cx.notify();
        }
    }

    /// Writes the file. `trimTrailingSpacesOnSave` (and `.editorconfig`'s
    /// `trim_trailing_whitespace`) strips line ends first, except on the rows
    /// holding carets; `insert_final_newline` adds the trailing newline.
    pub fn save(
        &mut self,
        caret_rows: &[usize],
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        // A file that was never read, or one that cannot be written and
        // holds no edits, has nothing to write.
        if self.too_big.is_some() || (self.read_only && !self.is_dirty()) {
            return Ok(());
        }
        let trim = self
            .editorconfig
            .trim_trailing_whitespace
            .unwrap_or_else(|| settings.trim_trailing_spaces_on_save());
        let final_newline = self.editorconfig.insert_final_newline.unwrap_or(false);
        if let Some(eol) = self.editorconfig.end_of_line {
            self.buffer.set_crlf(eol == EndOfLine::CrLf);
        }
        self.edit(cx, |buffer| {
            if trim {
                buffer.trim_trailing_whitespace(caret_rows);
            }
            if final_newline {
                buffer.ensure_final_newline();
            }
        });
        std::fs::write(&path, self.buffer.text_for_file())?;
        self.buffer.mark_saved();
        self.disk_modified = modified_time(&path);
        self.conflict = false;
        cx.emit(DocumentEvent::Saved);
        cx.notify();
        Ok(())
    }

    /// Another document's unsaved edits to the same file, the same as this
    /// one's, were written as `text`: this one is saved with them.
    pub fn saved_as(&mut self, text: &str, crlf: bool, cx: &mut Context<Self>) {
        if self.buffer.text() != text {
            self.edit(cx, |buffer| buffer.set_text(text));
        }
        self.buffer.set_crlf(crlf);
        self.buffer.mark_saved();
        self.disk_modified = self.path.as_deref().and_then(modified_time);
        self.conflict = false;
        cx.emit(DocumentEvent::Saved);
        cx.notify();
    }

    /// The highlight key painted at `byte`: as the text was last painted
    /// when the bytes painted hold it, else the tree's (with the server's
    /// token over it when that is of this text).
    pub fn attribute_at(&self, byte: usize) -> Option<&'static str> {
        if let Some((_, _, _, ranges)) = &self.spans_key {
            if ranges.iter().any(|r| r.contains(&byte)) {
                return attribute_at(&self.spans, byte);
            }
        }
        let version = self.buffer.version();
        if let Some((at, spans)) = &self.semantic {
            if *at == version {
                let offset = self.buffer.byte_to_char(byte);
                let ix = spans.partition_point(|s| s.range.end <= offset);
                if let Some(s) = spans.get(ix).filter(|s| s.range.start <= offset) {
                    return Some(s.attribute);
                }
            }
        }
        let tree = self
            .tree
            .as_ref()
            .filter(|_| self.tree_edited == Some(version))?;
        let spans = self
            .highlighter
            .highlight_tree(tree, self.buffer.rope(), byte..byte + 1);
        attribute_at(&spans, byte)
    }

    /// The highlight spans of the byte `ranges` (sorted runs of whole
    /// rows, those a view shows) in the current text: tree-sitter's from
    /// the document's tree, with the server's semantic tokens painted over
    /// them where there are any. Sorted, and cut to the ranges. Kept until
    /// the text, the tokens or the ranges change.
    pub fn spans_in(&mut self, ranges: &[Range<usize>]) -> &[Span] {
        let fresh = match &self.spans_key {
            Some((version, tree, semantic, kept)) => {
                *version == self.buffer.version()
                    && *tree == self.tree_generation
                    && *semantic == self.semantic_generation
                    && kept.as_slice() == ranges
            }
            None => false,
        };
        if !fresh {
            let mut spans = Vec::new();
            for range in ranges {
                spans.extend(self.spans_of(range.clone()));
            }
            self.spans = spans;
            self.spans_key = Some((
                self.buffer.version(),
                self.tree_generation,
                self.semantic_generation,
                ranges.to_vec(),
            ));
        }
        &self.spans
    }

    /// [`Document::spans_in`] without keeping them (a sticky line's row,
    /// away from the rows in view).
    pub fn spans_of(&mut self, range: Range<usize>) -> Vec<Span> {
        self.catch_up_semantic();
        self.edited_tree();
        let syntax = match &self.tree {
            Some(tree) => self
                .highlighter
                .highlight_tree(tree, self.buffer.rope(), range.clone()),
            None => Vec::new(),
        };
        let semantic: Vec<(Range<usize>, &'static str)> = match &self.semantic {
            Some((_, spans)) => {
                let buffer = &self.buffer;
                let chars = buffer.byte_to_char(range.start)..buffer.byte_to_char(range.end);
                let first = spans.partition_point(|s| s.range.end <= chars.start);
                spans[first..]
                    .iter()
                    .take_while(|s| s.range.start < chars.end)
                    .map(|s| {
                        (
                            buffer.char_to_byte(s.range.start)..buffer.char_to_byte(s.range.end),
                            s.attribute,
                        )
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        let rope = self.buffer.rope();
        mark_todos(merge_spans(syntax, semantic), &self.todo_patterns, |r| {
            rope.byte_slice(r).to_string()
        })
        .into_iter()
        .filter_map(|s| {
            let r = s.range.start.max(range.start)..s.range.end.min(range.end);
            (r.start < r.end).then_some(Span { range: r, ..s })
        })
        .collect()
    }

    /// The syntax tree of the current text (none for plain text), parsed
    /// now if the last parse was of an older text: for what edits the text
    /// by the tree or reads it for an action (`complete-statement`, a fold
    /// made, expand and shrink).
    pub fn syntax(&mut self) -> Option<&SyntaxTree> {
        let version = self.buffer.version();
        let Some(language) = self.language else {
            self.tree = None;
            return None;
        };
        if self.tree_version != Some(version) {
            let reuse = self.tree.as_ref().is_some_and(|t| t.language() == language)
                && self.tell_tree_edits();
            match &mut self.tree {
                Some(tree) if reuse => tree.reparse_source(self.buffer.rope()),
                slot => *slot = SyntaxTree::parse_source(language, self.buffer.rope()),
            }
            self.tree_version = Some(version);
            self.tree_edited = Some(version);
            self.tree_generation += 1;
        }
        self.tree.as_ref()
    }

    /// The tree for drawing: the last one parsed, told the edits since, so
    /// its places are the current text's though a parse of it may still be
    /// running (`schedule_parse`); its colours then lag that parse. Parsed
    /// now when no parse runs in the background (a document no view drew).
    pub fn edited_tree(&mut self) -> Option<&SyntaxTree> {
        if !self.background {
            return self.syntax();
        }
        if self.tree.is_some() && !self.tell_tree_edits() {
            // The log no longer reaches back to it: the next parse is whole.
            self.tree = None;
            self.tree_version = None;
            self.tree_edited = None;
            self.tree_generation += 1;
        }
        self.tree.as_ref()
    }

    /// Tells the tree the edits since `tree_edited`; false when the log no
    /// longer has them (or there is no tree).
    fn tell_tree_edits(&mut self) -> bool {
        let version = self.buffer.version();
        if self.tree_edited == Some(version) {
            return self.tree.is_some();
        }
        let edits = self
            .tree_edited
            .and_then(|v| self.buffer.byte_edits_since(v));
        match (&mut self.tree, edits) {
            (Some(tree), Some(edits)) => {
                for e in &edits {
                    tree.edit(&input_edit(e));
                }
                self.tree_edited = Some(version);
                self.tree_generation += 1;
                true
            }
            _ => false,
        }
    }

    /// Parses the current text off the main thread when the last analysis
    /// is of an older one, from the tree told the edits since. One parse
    /// runs at a time; when it lands it asks again, so the newest text is
    /// the next. From the first call on, the folds, the syntax errors and
    /// the symbols shown are the last parse's, moved through the edits.
    pub fn schedule_parse(&mut self, cx: &mut Context<Self>) {
        self.background = true;
        let Some(language) = self.language else {
            return;
        };
        let version = self.buffer.version();
        if self.parsing.is_some() || self.analysis.as_ref().is_some_and(|a| a.version == version) {
            return;
        }
        let base = if self.tree.as_ref().is_some_and(|t| t.language() == language)
            && self.tell_tree_edits()
        {
            self.tree.as_ref().and_then(SyntaxTree::fork)
        } else {
            None
        };
        // A rope's clone shares its text.
        let rope = self.buffer.rope().clone();
        let work = cx.background_spawn(async move {
            // The grammar's highlight queries, compiled once a process:
            // here, so not when the first rows are painted.
            weep_syntax::warm(language);
            let tree = match base {
                Some(mut tree) => {
                    tree.reparse_source(&rope);
                    Some(tree)
                }
                None => SyntaxTree::parse_source(language, &rope),
            }?;
            let analysis = Analysis::of(&tree, &rope.to_string(), version);
            Some((tree, analysis))
        });
        self.parsing = Some(cx.spawn(async move |this, cx| {
            let parsed = work.await;
            this.update(cx, |doc, cx| {
                doc.parsing = None;
                if let Some((tree, analysis)) = parsed {
                    if doc.land(tree, analysis) {
                        doc.schedule_spelling(cx);
                        cx.notify();
                    }
                }
                doc.schedule_parse(cx);
            })
            .ok();
        }));
    }

    /// A parse came back: its tree replaces an older one, its findings
    /// older ones. Whether anything changed.
    fn land(&mut self, tree: SyntaxTree, analysis: Analysis) -> bool {
        if self.language != Some(tree.language()) {
            return false;
        }
        let version = analysis.version;
        let mut changed = false;
        if self.tree_version.is_none_or(|v| v < version) {
            self.tree = Some(tree);
            self.tree_version = Some(version);
            self.tree_edited = Some(version);
            self.tree_generation += 1;
            changed = true;
        }
        if self.analysis.as_ref().is_none_or(|a| a.version < version) {
            self.analysis = Some(analysis);
            changed = true;
        }
        changed
    }

    /// The analysis of the current text, made now if the last is older.
    fn analyse_now(&mut self) {
        let version = self.buffer.version();
        if self.analysis.as_ref().is_some_and(|a| a.version == version) {
            return;
        }
        self.syntax();
        if let Some(tree) = &self.tree {
            self.analysis = Some(Analysis::of(tree, &self.buffer.text(), version));
        } else {
            self.analysis = None;
        }
    }

    /// The analysis to show and the edits since it, `None` when there is
    /// none or the log no longer reaches back to it. Made now when no
    /// parse runs in the background.
    fn shown_analysis(&mut self) -> Option<(&Analysis, Vec<ByteEdit>)> {
        if !self.background {
            self.analyse_now();
        }
        let analysis = self.analysis.as_ref()?;
        let edits = self.buffer.byte_edits_since(analysis.version)?;
        Some((analysis, edits))
    }

    /// The key of what is shown now: the buffer's version and the
    /// analysis's.
    pub(crate) fn shown_key(&self) -> (u64, u64) {
        (
            self.buffer.version(),
            self.analysis.as_ref().map_or(u64::MAX, |a| a.version),
        )
    }

    /// The parser's syntax errors of the current text
    /// (`editor.markupWithoutSmartMode`): tree-sitter's `ERROR` and `MISSING`
    /// nodes, as char ranges in document order with a message each.
    fn syntax_problems(&mut self) -> &[Problem] {
        if !self.background {
            self.analyse_now();
        }
        let key = self.shown_key();
        if self.syntax_problems_version != Some(key) {
            let found: Vec<weep_syntax::SyntaxProblem> = match self.shown_analysis() {
                Some((analysis, edits)) => analysis
                    .problems
                    .iter()
                    .map(|p| weep_syntax::SyntaxProblem {
                        range: {
                            let start = moved(p.range.start, &edits, Bias::After);
                            let end = if p.range.is_empty() {
                                start
                            } else {
                                moved(p.range.end, &edits, Bias::Before)
                            };
                            start..end.max(start)
                        },
                        message: p.message.clone(),
                    })
                    .collect(),
                None => Vec::new(),
            };
            let buffer = &self.buffer;
            self.syntax_problems = found
                .into_iter()
                .map(|p| Problem {
                    range: buffer.byte_to_char(p.range.start)..buffer.byte_to_char(p.range.end),
                    message: p.message,
                    severity: Severity::Error,
                    unused: false,
                    deprecated: false,
                    diagnostic: None,
                })
                .collect();
            self.syntax_problems_version = Some(key);
        }
        &self.syntax_problems
    }

    /// Every symbol of the file, as the last parse found them, moved to
    /// the current text (parsed now when no parse runs in the background).
    /// One list for several readers, each of which takes its own:
    /// `symbols` (Goto), `outline_symbols` (the Symbols tool and the
    /// Symbols in File popup), `crumb` (the status bar), and the
    /// declarations (`weep_syntax::symbols::declared`: the author code
    /// vision, a recent location's enclosing names).
    pub fn all_symbols(&mut self) -> &[Symbol] {
        if !self.background {
            self.analyse_now();
        }
        let key = self.shown_key();
        if self.symbols_version != Some(key) {
            let symbols = match self.shown_analysis() {
                Some((analysis, edits)) => analysis
                    .symbols
                    .iter()
                    .map(|s| {
                        let start = moved(s.start, &edits, Bias::After);
                        Symbol {
                            range: moved(s.range.start, &edits, Bias::After)
                                ..moved(s.range.end, &edits, Bias::Before),
                            start,
                            end: moved(s.end, &edits, Bias::Before).max(start),
                            ..s.clone()
                        }
                    })
                    .collect(),
                None => Vec::new(),
            };
            self.symbols = symbols;
            for s in &mut self.symbols {
                s.row = self.buffer.byte_to_row(s.start);
            }
            self.searched = weep_syntax::symbols::searched(&self.symbols);
            self.outlined = weep_syntax::symbols::outline(&self.symbols);
            self.symbols_version = Some(key);
        }
        &self.symbols
    }

    /// The symbols Goto's symbol search finds.
    pub fn symbols(&mut self) -> &[Symbol] {
        self.all_symbols();
        &self.searched
    }

    /// The rows of the Symbols tool and of the Symbols in File popup, as
    /// Fleet's tool has them.
    pub fn outline_symbols(&mut self) -> &[Symbol] {
        self.all_symbols();
        &self.outlined
    }

    /// The status bar's symbol crumb with the caret at char `offset`:
    /// one name or none (`weep_syntax::crumb_at`, Fleet's rule).
    pub fn crumb(&mut self, offset: usize) -> Option<String> {
        let byte = self
            .buffer
            .char_to_byte(offset.min(self.buffer.len_chars()));
        weep_syntax::crumb_at(self.all_symbols(), byte)
    }

    /// The problems the editor shows: the server's diagnostics once it has
    /// published for this file, else the parser's errors when `markup`
    /// (`editor.markupWithoutSmartMode`) asks for them. In document order.
    pub fn problems(&mut self, markup: bool) -> &[Problem] {
        if self.diagnostics.is_some() {
            self.catch_up_diagnostics();
            return &self.diagnostics.as_ref().expect("checked").1;
        }
        if markup {
            self.syntax_problems()
        } else {
            &[]
        }
    }

    /// M12: [`Document::problems`] with who set each one, for the Problems
    /// tool (`problem_store.rs`): the id a server or a checker published
    /// under, [`SYNTAX_SOURCE`] for the parser's, and an empty one for
    /// what was set without a name. In document order.
    pub fn problems_by_source(&mut self, markup: bool) -> Vec<(&'static str, Problem)> {
        if self.diagnostics.is_none() {
            let syntax = if markup { self.syntax_problems() } else { &[] };
            return syntax.iter().map(|p| (SYNTAX_SOURCE, p.clone())).collect();
        }
        if self.diagnostic_sources.is_empty() {
            self.catch_up_diagnostics();
            let all = &self.diagnostics.as_ref().expect("checked").1;
            return all.iter().map(|p| ("", p.clone())).collect();
        }
        merged_lists(&self.buffer, &mut self.diagnostic_sources)
    }

    /// M12: the sources that have published for this file, a list that is
    /// empty now included.
    pub fn diagnostic_source_ids(&self) -> Vec<&'static str> {
        let mut ids: Vec<&'static str> = Vec::new();
        for list in &self.diagnostic_sources {
            if !ids.contains(&list.source) {
                ids.push(list.source);
            }
        }
        ids
    }

    /// The problems as last computed (`problems` refreshes them).
    pub fn cached_problems(&self) -> &[Problem] {
        match &self.diagnostics {
            Some((_, problems)) => problems,
            None => &self.syntax_problems,
        }
    }

    /// M11: the server `source` published for this file, one of several
    /// that may: its problems replace its last ones and the others' stay.
    pub fn set_diagnostics_from(
        &mut self,
        source: &'static str,
        version: u64,
        problems: Vec<Problem>,
        cx: &mut Context<Self>,
    ) {
        self.put_diagnostics(source, false, version, problems);
        cx.notify();
    }

    /// The server `source` answered a request for this file's problems
    /// (`textDocument/diagnostic`): the answer replaces its last answer,
    /// and what it published by itself stays (rust-analyzer's check comes
    /// only that way).
    pub fn set_pulled_diagnostics_from(
        &mut self,
        source: &'static str,
        version: u64,
        problems: Vec<Problem>,
        cx: &mut Context<Self>,
    ) {
        self.put_diagnostics(source, true, version, problems);
        cx.notify();
    }

    fn put_diagnostics(
        &mut self,
        source: &'static str,
        pulled: bool,
        version: u64,
        mut problems: Vec<Problem>,
    ) {
        problems.sort_by_key(|p| (p.range.start, p.range.end));
        let lists = &mut self.diagnostic_sources;
        match lists
            .iter_mut()
            .find(|s| s.source == source && s.pulled == pulled)
        {
            Some(list) => (list.at, list.problems) = (version, problems),
            None => lists.push(SourceList {
                source,
                pulled,
                at: version,
                problems,
            }),
        }
        self.merge_diagnostics();
    }

    /// Whether `source` has problems published for this file.
    pub fn has_diagnostics_from(&self, source: &str) -> bool {
        self.diagnostic_sources.iter().any(|s| s.source == source)
    }

    /// M11: the server `source` left; the other servers' problems stay
    /// (`false` when it was the last that had published).
    pub fn drop_diagnostics_from(&mut self, source: &'static str, cx: &mut Context<Self>) -> bool {
        let others = self.take_diagnostics_of(source);
        if others {
            cx.notify();
        }
        others
    }

    fn take_diagnostics_of(&mut self, source: &'static str) -> bool {
        self.diagnostic_sources.retain(|s| s.source != source);
        self.annotations.labels.drop_source(source);
        if self.diagnostic_sources.is_empty() {
            return false;
        }
        self.merge_diagnostics();
        true
    }

    /// M11: whether `diagnostic` is one the server `source` published for
    /// this file (a code action request tells a server its own problems).
    pub fn published_by(&self, source: &str, diagnostic: &weep_lsp::lsp_types::Diagnostic) -> bool {
        let mut sources = self
            .diagnostic_sources
            .iter()
            .filter(|s| s.source == source);
        sources.any(|s| {
            let mut problems = s.problems.iter();
            problems.any(|p| p.diagnostic.as_ref() == Some(diagnostic))
        })
    }

    /// `diagnostics` from the servers' own lists: one server's as it
    /// published them, several servers' moved into the current text and
    /// laid together in document order.
    fn merge_diagnostics(&mut self) {
        if let [list] = self.diagnostic_sources.as_slice() {
            self.diagnostics = Some((list.at, list.problems.clone()));
            return;
        }
        let now = self.buffer.version();
        let all = merged_lists(&self.buffer, &mut self.diagnostic_sources);
        let all = all.into_iter().map(|(_, p)| p).collect();
        self.diagnostics = Some((now, all));
    }

    /// Smart Mode went off (or the server left): back to the parser's errors.
    pub fn clear_server_state(&mut self, cx: &mut Context<Self>) {
        let had = self.diagnostics.is_some()
            || self.semantic.is_some()
            || self.code_vision.is_some()
            || !self.inlay_hints.is_empty()
            || self.run_icons.is_some();
        self.diagnostics = None;
        self.diagnostic_sources.clear();
        self.semantic = None;
        self.code_vision = None;
        self.code_vision_generation += 1;
        self.replace_inlay_hints(Vec::new());
        self.run_icons = None;
        self.semantic_generation += 1;
        let had = self.annotations.clear() || had;
        if had {
            cx.notify();
        }
    }

    /// The server's semantic tokens for buffer `version`, as char ranges.
    pub fn set_semantic_spans(
        &mut self,
        version: u64,
        mut spans: Vec<SemanticSpan>,
        cx: &mut Context<Self>,
    ) {
        spans.sort_by_key(|s| (s.range.start, s.range.end));
        self.semantic = Some((version, spans));
        self.semantic_generation += 1;
        cx.notify();
    }

    /// The server's code lenses for buffer `version` (the code vision rows).
    pub fn set_code_vision(&mut self, version: u64, mut lenses: Vec<Lens>, cx: &mut Context<Self>) {
        lenses.sort_by_key(|l| l.offset);
        self.code_vision_generation += 1;
        if self.code_vision.as_ref().map(|(_, l)| l) == Some(&lenses) {
            self.code_vision = Some((version, lenses));
            return;
        }
        self.code_vision = Some((version, lenses));
        cx.notify();
    }

    /// The code vision rows of the current text: each buffer row with a
    /// lens and its lenses in order, moved through the edits made since the
    /// server's answer (none when the log no longer reaches back to it).
    pub fn code_vision(&self) -> Rc<CodeVisionRows> {
        let key = (
            self.buffer.version(),
            self.code_vision_generation,
            self.analysis.as_ref().map_or(u64::MAX, |a| a.version),
        );
        if let Some((made, rows)) = &*self.code_vision_rows.borrow() {
            if *made == key {
                return rows.clone();
            }
        }
        let mut rows = self.moved_code_vision();
        self.add_authors(&mut rows);
        let rows = Rc::new(rows);
        *self.code_vision_rows.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    /// M12: what the file's blame was last read against, if it was.
    pub fn author_key(&self) -> Option<&AuthorKey> {
        self.author_blame.as_ref().map(|b| &b.key)
    }

    /// M12: the file's blame for the authors, read against `key` from the
    /// text of buffer `version`; dropped when the text has changed since.
    /// `None` forgets it (the key turned off).
    pub fn set_author_blame(
        &mut self,
        blame: Option<(AuthorKey, u64, Vec<weep_git::BlameLine>)>,
        cx: &mut Context<Self>,
    ) {
        let Some((key, version, lines)) = blame else {
            if self.author_blame.take().is_some() {
                self.code_vision_generation += 1;
                cx.notify();
            }
            return;
        };
        if version != self.buffer.version() || self.is_dirty() {
            return;
        }
        let rows = self.buffer.line_count();
        let starts = (0..lines.len().min(rows))
            .map(|row| self.buffer.line_to_char(row))
            .collect();
        self.author_blame = Some(AuthorBlame {
            key,
            version,
            starts,
            lines,
        });
        self.code_vision_generation += 1;
        cx.notify();
    }

    /// M12: whether the file has something an author entry would show
    /// over: a declaration the outline knows, or a server's lens.
    pub fn has_declarations(&mut self) -> bool {
        self.code_vision
            .as_ref()
            .is_some_and(|(_, l)| !l.is_empty())
            || self
                .all_symbols()
                .iter()
                .any(|s| s.shows.declared && crate::code_author::is_declaration(s.kind))
    }

    /// The author entries (M12) laid into the rows: after a row's lenses,
    /// or a row of their own.
    fn add_authors(&self, rows: &mut CodeVisionRows) {
        let (Some(blame), Some(analysis)) = (&self.author_blame, &self.analysis) else {
            return;
        };
        let (Some(edits), Some(byte_edits)) = (
            self.buffer.edits_since(blame.version),
            self.buffer.byte_edits_since(analysis.version),
        ) else {
            return;
        };
        let blamed = crate::code_author::rows_blamed(
            &blame.starts,
            &edits,
            self.buffer.line_count(),
            |offset| self.buffer.offset_to_point(offset).row,
        );
        let declarations: Vec<(Range<usize>, usize)> = analysis
            .symbols
            .iter()
            .filter(|s| s.shows.declared && crate::code_author::is_declaration(s.kind))
            .map(|s| {
                let start = moved(s.start, &byte_edits, Bias::After);
                let end = moved(s.end, &byte_edits, Bias::Before).max(start);
                let first = self.buffer.byte_to_row(start);
                let last = self.buffer.byte_to_row(end);
                (first..last + 1, self.buffer.byte_to_char(start))
            })
            .collect();
        let entries = crate::code_author::entries(&declarations, &blamed, &blame.lines);
        if entries.is_empty() {
            return;
        }
        for (row, offset, label) in entries {
            let lens = Lens {
                offset,
                title: label.clone(),
                command: std::sync::Arc::new(weep_lsp::lsp_types::Command {
                    title: label,
                    command: crate::code_author::COMMAND.into(),
                    arguments: None,
                }),
            };
            match rows.iter_mut().find(|(r, _)| *r == row) {
                Some((_, lenses)) => lenses.push(lens),
                None => rows.push((row, vec![lens])),
            }
        }
        rows.sort_by_key(|(r, _)| *r);
    }

    fn moved_code_vision(&self) -> CodeVisionRows {
        let Some((at, lenses)) = &self.code_vision else {
            return Vec::new();
        };
        let Some(edits) = self.buffer.edits_since(*at) else {
            return Vec::new();
        };
        let len = self.buffer.len_chars();
        let mut rows: Vec<(usize, Vec<Lens>)> = Vec::new();
        for lens in lenses {
            let offset = edits.iter().fold(lens.offset, |o, e| e.adjust(o)).min(len);
            let row = self.buffer.offset_to_point(offset).row;
            let moved = Lens {
                offset,
                ..lens.clone()
            };
            match rows.last_mut() {
                Some((r, l)) if *r == row => l.push(moved),
                _ => rows.push((row, vec![moved])),
            }
        }
        rows.sort_by_key(|(r, _)| *r);
        rows.dedup_by(|b, a| {
            if a.0 == b.0 {
                a.1.append(&mut b.1);
                true
            } else {
                false
            }
        });
        rows
    }

    /// The server's inlay hints for buffer `version`.
    pub fn set_inlay_hints(&mut self, version: u64, hints: Vec<Hint>, cx: &mut Context<Self>) {
        if self.replace_inlay_hints(hints) {
            cx.notify();
        }
        self.move_inlay_hints(version);
    }

    /// `editor.showInlayHints` went off.
    pub fn clear_inlay_hints(&mut self, cx: &mut Context<Self>) {
        if self.replace_inlay_hints(Vec::new()) {
            cx.notify();
        }
    }

    /// The inlay hints in the current text, sorted by offset and side.
    pub fn inlay_hints(&self) -> &[Hint] {
        &self.inlay_hints
    }

    /// What says whether `inlay_hints` changed since a view last read them.
    pub fn inlay_generation(&self) -> u64 {
        self.inlay_generation
    }

    /// Whether these are other hints than before.
    fn replace_inlay_hints(&mut self, hints: Vec<Hint>) -> bool {
        let changed = self.inlay_hints != hints;
        if changed {
            self.inlay_hints = hints;
            self.inlay_generation += 1;
        }
        changed
    }

    /// Moves the inlay hints through the edits since `version` (none are
    /// left when the log no longer reaches back to it).
    fn move_inlay_hints(&mut self, version: u64) {
        if self.inlay_hints.is_empty() || version == self.buffer.version() {
            return;
        }
        match self.buffer.edits_with_text_since(version) {
            Some(edits) => move_hints(&mut self.inlay_hints, &edits),
            None => self.inlay_hints.clear(),
        }
        self.inlay_generation += 1;
    }

    // ---- M9: the annotations other lanes hand the editor (`annotations.rs`) ----
    //
    // Each kind is set with the buffer version its char offsets are in (the
    // version the text was sent to the server at) and read in the current
    // text, moved through the edits made since; `clear_server_state`
    // forgets them all.

    /// The labels on the spans related to the problems the server `source`
    /// published for this file (LSP's `relatedInformation`), for buffer
    /// `version`. M11: each server's replace its own; the others' stay.
    pub fn set_span_labels(
        &mut self,
        source: &'static str,
        version: u64,
        labels: Vec<SpanLabel>,
        cx: &mut Context<Self>,
    ) {
        if self.annotations.labels.set(source, version, labels) {
            cx.notify();
        }
    }

    /// `set_span_labels` for the problems `source` answered a request
    /// with (`set_pulled_diagnostics_from`): the labels of what it
    /// published by itself stay.
    pub fn set_pulled_span_labels(
        &mut self,
        source: &'static str,
        version: u64,
        labels: Vec<SpanLabel>,
        cx: &mut Context<Self>,
    ) {
        if self.annotations.labels.set_pulled(source, version, labels) {
            cx.notify();
        }
    }

    /// The labels in the current text, as they were given.
    pub fn span_labels(&self) -> Vec<SpanLabel> {
        self.annotations.labels.current(&self.buffer)
    }

    /// The gutter's marks on implemented, implementing and recursive items,
    /// for buffer `version`.
    pub fn set_gutter_marks(
        &mut self,
        version: u64,
        marks: Vec<GutterMark>,
        cx: &mut Context<Self>,
    ) {
        if self.annotations.marks.set(version, marks) {
            cx.notify();
        }
    }

    /// The marks in the current text, as they were given.
    pub fn gutter_marks(&self) -> Vec<GutterMark> {
        self.annotations.marks.current(&self.buffer)
    }

    /// The web pack: the colours a server found in the text, for buffer
    /// `version`.
    pub fn set_colour_swatches(
        &mut self,
        version: u64,
        swatches: Vec<crate::annotations::ColourSwatch>,
        cx: &mut Context<Self>,
    ) {
        if self.annotations.colours.set(version, swatches) {
            cx.notify();
        }
    }

    /// The colours in the current text: those an edit emptied are gone.
    pub fn colour_swatches(&self) -> Vec<crate::annotations::ColourSwatch> {
        let mut swatches = self.annotations.colours.current(&self.buffer);
        swatches.retain(|s| !s.range.is_empty());
        swatches
    }

    // ---- M9: coverage (`annotations::CoverageStore`) -------------------------------

    /// The coverage run this document has looked at, by the store's
    /// generation (the editor compares it each frame).
    pub fn coverage_generation(&self) -> Option<u64> {
        self.coverage.as_ref().map(|(generation, _)| *generation)
    }

    /// The store changed (`generation`): `file` is this file's coverage in
    /// it, if the run measured the file. The lines are taken up only while
    /// the buffer holds what is on disk, the text the run measured; a
    /// buffer with unsaved edits shows no stripes until the next run.
    pub fn set_coverage(&mut self, generation: u64, file: Option<&FileCoverage>) {
        let anchors = file
            .filter(|_| !self.is_dirty() && !self.disk_changed())
            .map(|file| CoverageAnchors::new(file, &self.buffer));
        self.coverage = Some((generation, anchors));
        self.coverage_rows = None;
    }

    /// The covered, partly covered and missed rows of the current text
    /// (`LineCoverage::line` is the buffer row), sorted by row.
    pub fn coverage_rows(&mut self) -> &[LineCoverage] {
        let version = self.buffer.version();
        if self.coverage_rows.as_ref().map(|(v, _)| *v) != Some(version) {
            let rows = match &self.coverage {
                Some((_, Some(anchors))) => anchors.rows(&self.buffer),
                _ => Vec::new(),
            };
            self.coverage_rows = Some((version, rows));
        }
        &self.coverage_rows.as_ref().expect("just set").1
    }

    /// The server's runnables, as this file's run icons.
    pub fn set_run_icons(&mut self, icons: RunIcons, cx: &mut Context<Self>) {
        let icons = Some(icons);
        if self.run_icons != icons {
            self.run_icons = icons;
            cx.notify();
        }
    }

    /// The tests the syntax tree shows, as this file's run icons; `None`
    /// when it shows none a runner takes.
    pub fn set_source_icons(&mut self, icons: Option<RunIcons>, cx: &mut Context<Self>) {
        if self.source_icons != icons {
            self.source_icons = icons;
            cx.notify();
        }
    }

    /// The file's run icons: the server's, else the syntax tree's.
    fn shown_run_icons(&self) -> Option<&RunIcons> {
        self.run_icons.as_ref().or(self.source_icons.as_ref())
    }

    /// Whether run icons were set and not cleared since (a manifest's own
    /// are put back after Smart Mode's end cleared them with the
    /// server's).
    pub fn has_run_icons(&self) -> bool {
        self.run_icons.is_some()
    }

    /// The rows of the current text with a run icon of a source file,
    /// each with the index [`Document::run_icon`] takes.
    pub fn run_icon_rows(&self) -> Vec<(usize, usize)> {
        self.shown_run_icons()
            .map(|icons| icons.rows(self.path.as_deref(), &self.buffer))
            .unwrap_or_default()
    }

    /// What run icon `ix` starts.
    pub fn run_icon(&self, ix: usize) -> Option<&Generated> {
        self.shown_run_icons()?.get(ix)
    }

    /// Moves the diagnostics' ranges through the edits since their version.
    fn catch_up_diagnostics(&mut self) {
        if let Some((at, problems)) = &mut self.diagnostics {
            move_problems(&self.buffer, at, problems);
        }
    }

    /// Moves the semantic spans through the edits since their version; a
    /// span an edit touched is dropped (its token may have changed).
    fn catch_up_semantic(&mut self) {
        let version = self.buffer.version();
        let Some((at, spans)) = &mut self.semantic else {
            return;
        };
        if *at == version {
            return;
        }
        match self.buffer.edits_since(*at) {
            Some(edits) => {
                spans.retain_mut(|s| {
                    for e in &edits {
                        let inside = e.offset > s.range.start && e.offset < s.range.end;
                        let removed = e.offset..e.offset + e.old_len;
                        let overlaps = removed.start < s.range.end && removed.end > s.range.start;
                        if inside || overlaps {
                            return false;
                        }
                        if e.old_len == 0 && e.offset == s.range.start {
                            // Typed just before the token: it moves whole.
                            s.range = s.range.start + e.new_len..s.range.end + e.new_len;
                        } else {
                            s.range = e.adjust(s.range.start)..e.adjust(s.range.end);
                        }
                    }
                    s.range.start < s.range.end
                });
            }
            None => spans.clear(),
        }
        *at = version;
    }

    /// The folds as last computed (`folds` refreshes them each frame).
    pub fn cached_folds(&self) -> &[Fold] {
        &self.folds
    }

    /// The foldable regions of the current text, from the syntax tree, on
    /// the editor's rows: those the last parse found, moved through the
    /// edits since (it may lag the text while a parse runs in the
    /// background). One starts where its hidden text does, as a closed
    /// fold moved by an edit does (`DisplayMap::move_folds`), unless an LF
    /// comes before that text: then where the tree starts it.
    pub fn folds(&mut self) -> &[Fold] {
        if !self.background {
            self.analyse_now();
        }
        let key = self.shown_key();
        if self.folds_version != Some(key) {
            let mut folds: Vec<Fold> = match self.shown_analysis() {
                Some((analysis, edits)) => analysis
                    .folds
                    .iter()
                    .map(|f| {
                        // The node's start and the closer go after text
                        // typed at them; the opener's end before.
                        let inner = moved(f.inner.start, &edits, Bias::Before)
                            ..moved(f.inner.end, &edits, Bias::After);
                        let ends = moved(f.ends.start, &edits, Bias::After)
                            ..moved(f.ends.end, &edits, Bias::After);
                        Fold {
                            inner,
                            ends,
                            ..f.clone()
                        }
                    })
                    .filter(|f| f.ends.start <= f.inner.start && f.inner.start <= f.inner.end)
                    .collect(),
                None => Vec::new(),
            };
            let rope = self.buffer.rope();
            for fold in &mut folds {
                let head = rope.byte_slice(fold.ends.start..fold.inner.start);
                let start = if head.chars().any(|c| c == '\n') {
                    fold.ends.start
                } else {
                    fold.inner.start
                };
                fold.start_row = self.buffer.byte_to_row(start);
                fold.end_row = self.buffer.byte_to_row(fold.ends.end);
            }
            self.folds = folds;
            self.folds_version = Some(key);
        }
        &self.folds
    }

    /// The names of the blocks around `row`, outer first, for a recent
    /// location (`symbol_chain` over the folds and the declarations
    /// shown); kept until the text, the parse or the row changes. The
    /// status bar's crumb is `crumb`.
    pub fn symbol_chain(&mut self, row: usize) -> Vec<String> {
        self.folds();
        self.all_symbols();
        let (version, parsed) = self.shown_key();
        let key = (version, parsed, row);
        if let Some((kept, chain)) = &self.chain {
            if *kept == key {
                return chain.clone();
            }
        }
        // Only what can be in the chain goes to `symbol_chain`: the folds
        // whose tree rows enclose `row` (a fold starts above the row's
        // first byte and ends at or past it) and the symbols on their
        // heads or on the row; a pass over all of them per frame was
        // 13 ms in a long TOML file.
        let buffer = &self.buffer;
        let at = buffer.line_to_byte(row.min(buffer.line_count().saturating_sub(1)));
        let folds: Vec<Fold> = self
            .folds
            .iter()
            .filter(|f| f.ends.start < at && f.ends.end >= at)
            .cloned()
            .collect();
        let mut heads: Vec<usize> = folds
            .iter()
            .map(|f| buffer.byte_to_row(f.ends.start))
            .collect();
        heads.push(row);
        let symbols: Vec<Symbol> = self
            .symbols
            .iter()
            .filter(|s| s.shows.declared && heads.contains(&s.row))
            .cloned()
            .collect();
        let chain = weep_syntax::symbol_chain(&folds, &symbols, row, |b| buffer.byte_to_row(b));
        self.chain = Some((key, chain.clone()));
        chain
    }

    /// The foldable regions of the current text, parsed now if the last
    /// parse is older: for a fold made or `collapse-folding`, which must
    /// hide the text the tree says.
    pub fn exact_folds(&mut self) -> &[Fold] {
        self.analyse_now();
        self.folds()
    }
}

/// Which side of text put in at a place the place keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bias {
    Before,
    After,
}

/// What a parse found in the text of `version`: in bytes of that text.
struct Analysis {
    version: u64,
    folds: Vec<Fold>,
    problems: Vec<weep_syntax::SyntaxProblem>,
    symbols: Vec<Symbol>,
    /// The comments and string literals, byte ranges (the spellchecker's
    /// regions in code).
    comments: Vec<Range<usize>>,
    strings: Vec<Range<usize>>,
}

impl Analysis {
    fn of(tree: &SyntaxTree, text: &str, version: u64) -> Analysis {
        Analysis {
            version,
            folds: tree.folds(text),
            problems: tree.problems(),
            symbols: tree.symbols(text),
            comments: tree.comments(text),
            strings: tree.strings(),
        }
    }
}

/// Where `byte` of an older text is after `edits`: a place inside a
/// replaced stretch goes to its end, and text put in at the place goes
/// before it when it is `After` (where a node or a stretch starts) and
/// after it when `Before` (where one ends).
fn moved(byte: usize, edits: &[ByteEdit], side: Bias) -> usize {
    edits.iter().fold(byte, |b, e| {
        if b == e.start_byte && e.old_end_byte == b && side == Bias::After {
            e.new_end_byte
        } else if b <= e.start_byte {
            b
        } else if b >= e.old_end_byte {
            b - e.old_end_byte + e.new_end_byte
        } else {
            e.new_end_byte
        }
    })
}

/// A buffer edit as tree-sitter is told it.
fn input_edit(e: &ByteEdit) -> InputEdit {
    let point = |p: BytePoint| weep_syntax::Point::new(p.row, p.column);
    InputEdit {
        start_byte: e.start_byte,
        old_end_byte: e.old_end_byte,
        new_end_byte: e.new_end_byte,
        start_position: point(e.start),
        old_end_position: point(e.old_end),
        new_end_position: point(e.new_end),
    }
}

/// Moves inlay hints through `edits`, dropping those whose place an edit
/// leaves unknown: none until the next answer is better than a wrong one.
fn move_hints(hints: &mut Vec<Hint>, edits: &[(Edit, EditText)]) {
    for (edit, text) in edits {
        hints.retain_mut(|h| match moved_hint(h.offset, h.side, edit, text) {
            Some(offset) => {
                h.offset = offset;
                true
            }
            None => false,
        });
    }
    hints.sort_by_key(|h| (h.offset, h.side));
}

/// Where an edit leaves a hint at `offset`: beside its own text, the
/// char on its `side`. An edit that ends or starts there changes either
/// that text or the one across from it.
///
/// - Typed word chars go on with the word at the caret: a name ahead of
///   its type, an argument behind its parameter's name.
/// - Blanks, line breaks too, are never a hint's own text: a type stays
///   before them, a parameter's name goes after them. That is so for an
///   undo or a redo too, as a hint only outlives an edit to its own text
///   that left a part of the same word there.
/// - Other text may be either's (`.` goes on with a call, `;` does not), and
///   so may the words an undo or a redo puts back. The hint is dropped.
///
/// So is one that ends up inside a word or whose text is gone.
fn moved_hint(offset: usize, side: Side, edit: &Edit, text: &EditText) -> Option<usize> {
    use CharKind::{Blank, Other, Word};
    let start = edit.offset;
    let end = start + edit.old_len;
    if offset < start || offset > end {
        return Some(edit.adjust(offset));
    }
    if start < offset && offset < end {
        return None;
    }
    // Whether it stays at the edit's start, or goes to its end.
    let at_start = if edit.old_len == 0 {
        let Some(inserted) = text.inserted else {
            return Some(offset);
        };
        let own = match side {
            Side::Previous => text.before,
            Side::Next => text.after,
        };
        match inserted.all {
            Blank if own != Blank => side == Side::Previous,
            Word if !text.history => match side {
                Side::Previous if own == Blank => return None,
                Side::Previous => own == Other,
                Side::Next => true,
            },
            _ => return None,
        }
    } else {
        let at_start = offset == start;
        let is_word = |piece: Option<Piece>| piece.is_some_and(|p| p.all == Word);
        if at_start == (side == Side::Next) {
            // Its own text: the same word, longer, shorter or another.
            let rest = if at_start { text.after } else { text.before };
            let left = match text.inserted {
                None => rest == Word,
                inserted => is_word(inserted),
            };
            if !is_word(text.removed) || !left {
                return None;
            }
        }
        at_start
    };
    let (left, right) = if at_start {
        (text.before, text.inserted.map_or(text.after, |p| p.first))
    } else {
        (text.inserted.map_or(text.before, |p| p.last), text.after)
    };
    if left == Word && right == Word {
        return None;
    }
    Some(if at_start {
        start
    } else {
        start + edit.new_len
    })
}

/// Lays `semantic` byte spans over `syntax` ones: the parts of a syntax
/// span under a semantic span give way to it. Both inputs are sorted and
/// non-overlapping; the output is too.
fn merge_spans(syntax: Vec<Span>, semantic: Vec<(Range<usize>, &'static str)>) -> Vec<Span> {
    if semantic.is_empty() {
        return syntax;
    }
    let mut out: Vec<Span> = Vec::with_capacity(syntax.len() + semantic.len());
    let mut sem_ix = 0;
    for span in syntax {
        let mut start = span.range.start;
        let end = span.range.end;
        // Skip semantic spans wholly before this one.
        while sem_ix < semantic.len() && semantic[sem_ix].0.end <= start {
            sem_ix += 1;
        }
        let mut k = sem_ix;
        while k < semantic.len() && semantic[k].0.start < end {
            let (sr, _) = &semantic[k];
            if sr.start > start {
                out.push(Span {
                    range: start..sr.start,
                    attribute: span.attribute,
                });
            }
            start = start.max(sr.end);
            k += 1;
        }
        if start < end {
            out.push(Span {
                range: start..end,
                attribute: span.attribute,
            });
        }
    }
    out.extend(
        semantic
            .into_iter()
            .map(|(range, attribute)| Span { range, attribute }),
    );
    out.sort_by_key(|s| (s.range.start, s.range.end));
    out
}

/// The TODO patterns the settings give; none on a pattern that does not
/// compile (the TODO tool says why).
fn todo_patterns(settings: &Settings) -> weep_search::todo::TodoPatterns {
    weep_search::todo::TodoPatterns::from_setting(settings.weep_todo_patterns().as_deref())
        .or_else(|_| weep_search::todo::TodoPatterns::new(&[]))
        .unwrap_or_default()
}

/// M12: the TODOs in comment spans paint with Fleet's `comment.todo`, from
/// the match to the comment's end on its line and over the indented lines
/// that carry it on (the TODO tool's patterns, `weep-search`'s
/// `todo_spans`, over the comment spans given). `text_of` gives the text
/// of a byte range.
fn mark_todos(
    spans: Vec<Span>,
    patterns: &weep_search::todo::TodoPatterns,
    text_of: impl Fn(Range<usize>) -> String,
) -> Vec<Span> {
    let is_comment = |s: &Span| {
        s.attribute == "comment"
            || (s.attribute.starts_with("comment.") && s.attribute != "comment.todo")
    };
    let comments: Vec<&Span> = spans.iter().filter(|s| is_comment(s)).collect();
    let (Some(first), Some(last)) = (comments.first(), comments.last()) else {
        return spans;
    };
    let base = first.range.start;
    let text = text_of(base..last.range.end);
    let ranges = comments
        .iter()
        .map(|s| s.range.start - base..s.range.end - base)
        .collect();
    let todos: Vec<Range<usize>> =
        weep_search::todo::todo_spans(patterns, &text, &weep_search::todo::Comments::Spans(ranges))
            .into_iter()
            .map(|r| r.start + base..r.end + base)
            .collect();
    if todos.is_empty() {
        return spans;
    }
    let mut out = Vec::with_capacity(spans.len() + 2 * todos.len());
    for span in spans {
        if !is_comment(&span) {
            out.push(span);
            continue;
        }
        let mut at = span.range.start;
        for todo in todos
            .iter()
            .filter(|t| t.start < span.range.end && t.end > span.range.start)
        {
            let (start, end) = (todo.start.max(at), todo.end.min(span.range.end));
            if start > at {
                out.push(Span {
                    range: at..start,
                    attribute: span.attribute,
                });
            }
            out.push(Span {
                range: start..end,
                attribute: "comment.todo",
            });
            at = end;
        }
        if at < span.range.end {
            out.push(Span {
                range: at..span.range.end,
                attribute: span.attribute,
            });
        }
    }
    out
}

/// The key of the innermost (shortest) span covering `byte`.
fn attribute_at(spans: &[Span], byte: usize) -> Option<&'static str> {
    spans
        .iter()
        .filter(|s| s.range.start <= byte && byte < s.range.end)
        .min_by_key(|s| s.range.len())
        .map(|s| s.attribute)
}

/// Moves `problems`, in char offsets of buffer version `at`, through the
/// edits since into the current text, which `at` then names. Too far
/// behind the log the ranges would be guesses: none is kept.
fn move_problems(buffer: &Buffer, at: &mut u64, problems: &mut Vec<Problem>) {
    let version = buffer.version();
    if *at == version {
        return;
    }
    match buffer.edits_since(*at) {
        Some(edits) => {
            for p in problems.iter_mut() {
                for e in &edits {
                    p.range = e.adjust(p.range.start)..e.adjust(p.range.end);
                }
                if p.range.end < p.range.start {
                    p.range.end = p.range.start;
                }
            }
        }
        None => problems.clear(),
    }
    *at = version;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M12: a comment's TODO to its line's end paints as `comment.todo`.
    #[test]
    fn todos_in_comments_take_comment_todo() {
        let text = "let todo = 1; // a TODO b\n/* FIXME x\ny */";
        let spans = vec![
            span(4..8, "variable"),
            span(14..25, "comment"),
            span(26..41, "comment.doc"),
        ];
        let patterns = weep_search::todo::TodoPatterns::default();
        let marked = mark_todos(spans, &patterns, |r| text[r].to_string());
        let got: Vec<(&str, &str)> = marked
            .iter()
            .map(|s| (&text[s.range.clone()], s.attribute))
            .collect();
        assert_eq!(
            got,
            [
                ("todo", "variable"),
                ("// a ", "comment"),
                ("TODO b", "comment.todo"),
                ("/* ", "comment.doc"),
                ("FIXME x", "comment.todo"),
                ("\ny */", "comment.doc"),
            ]
        );
        // No pattern: nothing changes.
        let none = weep_search::todo::TodoPatterns::new(&[]).unwrap();
        let spans = vec![span(14..25, "comment")];
        assert_eq!(
            mark_todos(spans.clone(), &none, |r| text[r].to_string()),
            spans
        );
    }

    #[test]
    fn the_attribute_at_a_byte_is_the_innermost_spans() {
        let spans = vec![
            span(0..20, "string"),
            span(4..7, "keyword"),
            span(10..12, "number"),
        ];
        assert_eq!(attribute_at(&spans, 5), Some("keyword"));
        assert_eq!(attribute_at(&spans, 0), Some("string"));
        assert_eq!(attribute_at(&spans, 7), Some("string"));
        assert_eq!(attribute_at(&spans, 25), None);
    }

    fn problem(range: Range<usize>, message: &str) -> Problem {
        Problem {
            range,
            message: message.into(),
            severity: Severity::Error,
            unused: false,
            deprecated: false,
            diagnostic: None,
        }
    }

    /// The problems shown, as `start..end message`.
    fn shown(doc: &mut Document) -> Vec<String> {
        let problems = doc.problems(false).iter();
        problems
            .map(|p| format!("{}..{} {}", p.range.start, p.range.end, p.message))
            .collect()
    }

    #[test]
    fn several_servers_problems_lie_together_in_document_order() {
        let mut doc = Document::new(
            None,
            "let a = b;\nlet c = d;\n",
            &Settings::parse("{}").unwrap(),
        );
        let first = doc.buffer.version();
        doc.put_diagnostics(
            "types",
            false,
            first,
            vec![problem(19..20, "no d"), problem(8..9, "no b")],
        );
        assert_eq!(shown(&mut doc), ["8..9 no b", "19..20 no d"]);
        // The second server answers for the same text after an edit: its
        // ranges are moved through the edit, the first one's too.
        let mut cursor = weep_text::Cursor::new(&doc.buffer);
        cursor.set_cursor(&doc.buffer, 0);
        cursor.insert(&mut doc.buffer, "  ");
        doc.put_diagnostics("lint", false, first, vec![problem(4..5, "unused a")]);
        assert_eq!(
            shown(&mut doc),
            ["6..7 unused a", "10..11 no b", "21..22 no d"]
        );
        // One server publishes again: its own problems are replaced alone.
        let now = doc.buffer.version();
        doc.put_diagnostics("types", false, now, vec![problem(21..22, "no d")]);
        assert_eq!(shown(&mut doc), ["6..7 unused a", "21..22 no d"]);
        // An empty list is a server's answer too, not its absence.
        doc.put_diagnostics("lint", false, now, Vec::new());
        assert_eq!(shown(&mut doc), ["21..22 no d"]);
        assert!(doc.diagnostics.is_some());
    }

    /// rust-analyzer publishes its own diagnostics with its check's, and
    /// answers `textDocument/diagnostic` with its own alone.
    #[test]
    fn an_answer_to_a_pull_leaves_what_the_same_server_published() {
        let mut doc = Document::new(
            None,
            "fn oops() {}\nlet;\n",
            &Settings::parse("{}").unwrap(),
        );
        let first = doc.buffer.version();
        let check = || problem(3..7, "never used");
        let own = || problem(16..17, "expected a name");
        doc.put_diagnostics("ra", false, first, vec![check(), own()]);
        // The answer holds the server's own alone: the check's stays, and
        // what both lists hold shows once.
        doc.put_diagnostics("ra", true, first, vec![own()]);
        assert_eq!(
            shown(&mut doc),
            ["3..7 never used", "16..17 expected a name"]
        );
        let by_source = doc.problems_by_source(false);
        assert_eq!(by_source.len(), 2);
        assert_eq!(doc.diagnostic_source_ids(), ["ra"]);
        // An edit, then an empty answer for the new text while the server
        // has published nothing new: the check's problem moved with the
        // text and stays; the server's own is gone only from the answer.
        let mut cursor = weep_text::Cursor::new(&doc.buffer);
        cursor.set_cursor(&doc.buffer, 0);
        cursor.insert(&mut doc.buffer, "  ");
        let now = doc.buffer.version();
        doc.put_diagnostics("ra", true, now, Vec::new());
        assert_eq!(
            shown(&mut doc),
            ["5..9 never used", "18..19 expected a name"]
        );
        // The server publishes again: its list is replaced alone.
        doc.put_diagnostics("ra", false, now, vec![problem(5..9, "never used")]);
        assert_eq!(shown(&mut doc), ["5..9 never used"]);
        // A server that only answers (ESLint): each answer replaces the last.
        doc.put_diagnostics("lint", true, now, vec![problem(0..1, "no var")]);
        doc.put_diagnostics("lint", true, now, Vec::new());
        assert_eq!(shown(&mut doc), ["5..9 never used"]);
        // The server leaves with both of its lists.
        assert!(doc.take_diagnostics_of("ra"));
        assert!(shown(&mut doc).is_empty());
        assert!(!doc.has_diagnostics_from("ra"));
    }

    #[test]
    fn a_server_that_leaves_takes_its_problems_and_the_last_one_all() {
        let mut doc = Document::new(None, "abc", &Settings::parse("{}").unwrap());
        let version = doc.buffer.version();
        doc.put_diagnostics("types", false, version, vec![problem(0..1, "t")]);
        doc.put_diagnostics("lint", false, version, vec![problem(1..2, "l")]);
        // Each with a label on a related span.
        let label = |range: Range<usize>| SpanLabel {
            range,
            text: "related".into(),
            severity: Severity::Info,
            primary: None,
        };
        let labels = &mut doc.annotations.labels;
        labels.set("types", version, vec![label(2..3)]);
        labels.set("lint", version, vec![label(0..1)]);
        assert!(doc.take_diagnostics_of("types"));
        assert_eq!(shown(&mut doc), ["1..2 l"]);
        assert_eq!(doc.span_labels(), [label(0..1)]);
        // The last: the caller clears the server state.
        assert!(!doc.take_diagnostics_of("lint"));
    }

    fn span(range: Range<usize>, attribute: &'static str) -> Span {
        Span { range, attribute }
    }

    fn hint(offset: usize, side: Side) -> Hint {
        Hint {
            offset,
            label: "h".into(),
            side,
            padding_left: false,
            padding_right: false,
        }
    }

    /// A document with hints at each `‹` (a type: the text before it) and
    /// `›` (a parameter's name: the text after it) of `marked`.
    struct Hinted {
        doc: Document,
        cursor: weep_text::Cursor,
    }

    impl Hinted {
        fn new(marked: &str) -> Hinted {
            let mut text = String::new();
            let mut hints = Vec::new();
            for c in marked.chars() {
                let side = match c {
                    '‹' => Side::Previous,
                    '›' => Side::Next,
                    c => {
                        text.push(c);
                        continue;
                    }
                };
                hints.push(hint(text.chars().count(), side));
            }
            let mut doc = Document::new(None, &text, &Settings::parse("{}").unwrap());
            doc.replace_inlay_hints(hints);
            let cursor = weep_text::Cursor::new(&doc.buffer);
            Hinted { doc, cursor }
        }

        /// Runs a command with the caret at `at` and says what it left,
        /// marked as `new` takes it.
        fn at(
            &mut self,
            at: usize,
            command: impl FnOnce(&mut weep_text::Cursor, &mut Buffer),
        ) -> String {
            self.cursor.set_cursor(&self.doc.buffer, at);
            self.run(command)
        }

        fn run(&mut self, command: impl FnOnce(&mut weep_text::Cursor, &mut Buffer)) -> String {
            let before = self.doc.buffer.version();
            command(&mut self.cursor, &mut self.doc.buffer);
            self.doc.move_inlay_hints(before);
            let mut out = String::new();
            let mut hints = self.doc.inlay_hints().iter().peekable();
            let chars: Vec<char> = self.doc.buffer.text().chars().collect();
            for at in 0..=chars.len() {
                while let Some(h) = hints.next_if(|h| h.offset == at) {
                    out.push(if h.side == Side::Previous {
                        '‹'
                    } else {
                        '›'
                    });
                }
                out.extend(chars.get(at));
            }
            assert!(hints.next().is_none());
            out
        }

        fn undo(&mut self) -> String {
            self.run(|c, b| c.undo(b))
        }

        fn redo(&mut self) -> String {
            self.run(|c, b| c.redo(b))
        }
    }

    #[test]
    fn inlay_hints_follow_typing_beside_their_text() {
        // A name ahead of its type, an argument behind its parameter's name.
        let mut h = Hinted::new("let x‹ = f(›1);");
        assert_eq!(h.at(5, |c, b| c.insert(b, "y")), "let xy‹ = f(›1);");
        assert_eq!(h.run(|c, b| c.insert(b, "z")), "let xyz‹ = f(›1);");
        assert_eq!(h.at(12, |c, b| c.insert(b, "2")), "let xyz‹ = f(›21);");
        assert_eq!(h.run(|c, b| c.insert(b, "3")), "let xyz‹ = f(›231);");
        assert_eq!(h.at(7, |c, b| c.backspace(b)), "let xy‹ = f(›231);");
        assert_eq!(h.at(11, |c, b| c.delete(b)), "let xy‹ = f(›31);");
        // Typing undone takes them back.
        let mut h = Hinted::new("let x‹ = f(›1);");
        h.at(5, |c, b| c.insert(b, "y"));
        h.run(|c, b| c.insert(b, "z"));
        assert_eq!(h.undo(), "let x‹ = f(›1);");
        // Elsewhere, and an argument's first char.
        let mut h = Hinted::new("a b‹ c›(1)");
        assert_eq!(h.at(0, |c, b| c.insert(b, "//")), "//a b‹ c›(1)");
        assert_eq!(h.at(8, |c, b| c.delete(b)), "//a b‹ c›()");
        let mut h = Hinted::new("f(›)");
        assert_eq!(h.at(2, |c, b| c.insert(b, "1")), "f(›1)");
    }

    #[test]
    fn inlay_hints_stay_with_their_text_at_a_line_break() {
        for indenter in [false, true] {
            // After a closing brace's label, and after a type.
            let mut h = Hinted::new("{\n}‹\nx‹");
            let enter = |c: &mut weep_text::Cursor, b: &mut Buffer| c.newline_with(b, indenter);
            assert_eq!(h.at(3, enter), "{\n}‹\n\nx‹");
            assert_eq!(h.at(6, enter), "{\n}‹\n\nx‹\n");
            assert_eq!(h.undo(), "{\n}‹\n\nx‹");
            assert_eq!(h.undo(), "{\n}‹\nx‹");
            assert_eq!(h.redo(), "{\n}‹\n\nx‹");
            assert_eq!(h.redo(), "{\n}‹\n\nx‹\n");
        }
        // At an argument its parameter's name goes along.
        let mut h = Hinted::new("f(›1);");
        let enter = |c: &mut weep_text::Cursor, b: &mut Buffer| c.newline_with(b, false);
        assert_eq!(h.at(2, enter), "f(\n›1);");
        assert_eq!(h.undo(), "f(›1);");
        assert_eq!(h.redo(), "f(\n›1);");
        // `insert_final_newline`.
        let mut h = Hinted::new("{\n}‹");
        assert_eq!(
            h.run(|_, b| {
                b.ensure_final_newline();
            }),
            "{\n}‹\n"
        );
    }

    #[test]
    fn inlay_hints_survive_the_undo_of_a_blank_beside_them() {
        let mut h = Hinted::new("let x‹ = 1");
        assert_eq!(h.at(5, |c, b| c.delete(b)), "let x‹= 1");
        assert_eq!(h.undo(), "let x‹ = 1");
        assert_eq!(h.redo(), "let x‹= 1");
        assert_eq!(h.undo(), "let x‹ = 1");
        let mut h = Hinted::new("f(1, ›2)");
        assert_eq!(h.at(5, |c, b| c.backspace(b)), "f(1,›2)");
        assert_eq!(h.undo(), "f(1, ›2)");
        assert_eq!(h.redo(), "f(1,›2)");
        // Two lines joined and parted again.
        let mut h = Hinted::new("}‹\n;");
        assert_eq!(h.at(1, |c, b| c.delete(b)), "}‹;");
        assert_eq!(h.undo(), "}‹\n;");
    }

    #[test]
    fn inlay_hints_of_an_unknown_place_are_hidden() {
        // A name's char put back, or one of the word after it.
        let mut h = Hinted::new("let ab‹ = 1");
        assert_eq!(h.at(6, |c, b| c.backspace(b)), "let a‹ = 1");
        assert_eq!(h.undo(), "let ab = 1");
        let mut h = Hinted::new("f(›12)");
        assert_eq!(h.at(2, |c, b| c.delete(b)), "f(›2)");
        assert_eq!(h.undo(), "f(12)");
        // A blank and then a char of the word after it: in a word at once.
        let mut h = Hinted::new("a‹ bc");
        assert_eq!(h.at(1, |c, b| c.delete(b)), "abc");
        // A redone char.
        let mut h = Hinted::new("x‹ = 1");
        h.at(1, |c, b| c.insert(b, "y"));
        assert_eq!(h.undo(), "x‹ = 1");
        assert_eq!(h.redo(), "xy = 1");
        // Its own text gone: a blank put back later would not be beside it.
        let mut h = Hinted::new("f(›1 + 2)");
        assert_eq!(h.at(2, |c, b| c.delete(b)), "f( + 2)");
        let mut h = Hinted::new("x‹ = 1");
        assert_eq!(h.at(1, |c, b| c.backspace(b)), " = 1");
        // Signs and mixed text, typed, pasted or taking a text's place.
        for text in [".", ";", "a b", "= 1", "\n}"] {
            let mut h = Hinted::new("f()‹");
            assert_eq!(h.at(3, |c, b| c.insert(b, text)), format!("f(){text}"));
            let mut h = Hinted::new("f(›1)");
            assert_eq!(h.at(2, |c, b| c.insert(b, text)), format!("f({text}1)"));
        }
        // A name's end that a parameter's hint is after.
        let mut h = Hinted::new("fn f›()");
        assert_eq!(h.at(4, |c, b| c.insert(b, "g")), "fn fg()");
        // No text of its own there: at a line's end, or after a blank.
        let mut h = Hinted::new("f›\n");
        assert_eq!(h.at(1, |c, b| c.newline(b)), "f\n\n");
        let mut h = Hinted::new("f ‹");
        assert_eq!(h.at(2, |c, b| c.insert(b, "g")), "f g");
        assert_eq!(Hinted::new("f ‹").at(2, |c, b| c.newline(b)), "f \n");
        // Text replaced around it, and all of it.
        let mut h = Hinted::new("ab‹ = 1");
        let select = |c: &mut weep_text::Cursor, b: &mut Buffer| {
            c.select(b, 1, 4);
            c.insert(b, "x");
        };
        assert_eq!(h.run(select), "ax 1");
        let mut h = Hinted::new("›ab‹ c(›1)‹");
        assert_eq!(h.run(|_, b| b.set_text("x y")), "x y");
    }

    #[test]
    fn inlay_hints_stay_beside_a_replaced_word() {
        // A rename, and what is across from the hints.
        let mut h = Hinted::new("let ab‹ = f(›12);");
        let replace = |from: usize, to: usize, text: &'static str| {
            move |c: &mut weep_text::Cursor, b: &mut Buffer| {
                c.select(b, from, to);
                c.insert(b, text);
            }
        };
        assert_eq!(h.run(replace(4, 6, "total")), "let total‹ = f(›12);");
        assert_eq!(h.run(replace(14, 16, "x")), "let total‹ = f(›x);");
        assert_eq!(h.run(replace(9, 12, ": u8 =")), "let total‹: u8 =f(›x);");
        assert_eq!(h.run(replace(15, 17, "g(y, ")), "let total‹: u8 =g(y, ›x);");
    }

    #[test]
    fn inlay_hints_follow_several_carets() {
        let carets = |h: &mut Hinted, at: [usize; 2]| {
            h.cursor.set_cursor(&h.doc.buffer, at[0]);
            h.cursor.add_caret_at(&h.doc.buffer, at[1]);
        };
        let mut h = Hinted::new("x‹ = f(›1)\ny‹ = f(›2)");
        carets(&mut h, [1, 10]);
        assert_eq!(h.run(|c, b| c.insert(b, "z")), "xz‹ = f(›1)\nyz‹ = f(›2)");
        assert_eq!(h.undo(), "x‹ = f(›1)\ny‹ = f(›2)");
        carets(&mut h, [6, 15]);
        assert_eq!(h.run(|c, b| c.insert(b, "3")), "x‹ = f(›31)\ny‹ = f(›32)");
        let mut h = Hinted::new("x‹ = f(›1)\ny‹ = f(›2)");
        carets(&mut h, [6, 15]);
        assert_eq!(h.run(|c, b| c.newline(b)), "x‹ = f(\n›1)\ny‹ = f(\n›2)");
        assert_eq!(h.undo(), "x‹ = f(›1)\ny‹ = f(›2)");
        assert_eq!(h.redo(), "x‹ = f(\n›1)\ny‹ = f(\n›2)");
        // A blank deleted at each, then back.
        let mut h = Hinted::new("x‹ = f(›1)\ny‹ = f(›2)");
        carets(&mut h, [1, 10]);
        assert_eq!(h.run(|c, b| c.delete(b)), "x‹= f(›1)\ny‹= f(›2)");
        assert_eq!(h.undo(), "x‹ = f(›1)\ny‹ = f(›2)");
        assert_eq!(h.redo(), "x‹= f(›1)\ny‹= f(›2)");
    }

    #[test]
    fn inlay_hints_follow_the_buffer_and_its_undo() {
        let settings = Settings::parse("{}").unwrap();
        let mut doc = Document::new(None, "let x = 1;\n", &settings);
        let mut cursor = weep_text::Cursor::new(&doc.buffer);
        assert!(doc.replace_inlay_hints(vec![hint(5, Side::Previous)]));
        assert!(!doc.replace_inlay_hints(vec![hint(5, Side::Previous)]));
        let generation = doc.inlay_generation();
        let before = doc.buffer.version();
        cursor.set_cursor(&doc.buffer, 5);
        cursor.insert(&mut doc.buffer, "yz");
        doc.move_inlay_hints(before);
        assert_eq!(doc.inlay_hints()[0].offset, 7);
        assert_ne!(doc.inlay_generation(), generation);
        // The text has none of it.
        assert_eq!(doc.buffer.text(), "let xyz = 1;\n");
        assert_eq!(doc.buffer.text_for_file(), "let xyz = 1;\n");
        let before = doc.buffer.version();
        cursor.undo(&mut doc.buffer);
        doc.move_inlay_hints(before);
        assert_eq!(doc.inlay_hints()[0].offset, 5);
        doc.retarget(None);
        assert!(doc.inlay_hints().is_empty());
    }

    #[test]
    fn a_file_differs_when_its_time_does_but_not_when_it_is_gone() {
        let then = std::time::SystemTime::UNIX_EPOCH;
        let later = then + std::time::Duration::from_secs(1);
        assert!(!differs_from_disk(Some(then), Some(then)));
        assert!(differs_from_disk(Some(then), Some(later)));
        assert!(differs_from_disk(Some(later), Some(then)));
        // Created by someone else meanwhile.
        assert!(differs_from_disk(None, Some(then)));
        assert!(!differs_from_disk(Some(then), None));
        assert!(!differs_from_disk(None, None));
    }

    #[test]
    fn semantic_spans_cut_the_syntax_ones() {
        let syntax = vec![span(0..10, "keyword"), span(12..20, "identifier")];
        let semantic = vec![
            (2..4, "identifier.function.call"),
            (14..22, "identifier.type"),
        ];
        let merged = merge_spans(syntax, semantic);
        assert_eq!(
            merged,
            vec![
                span(0..2, "keyword"),
                span(2..4, "identifier.function.call"),
                span(4..10, "keyword"),
                span(12..14, "identifier"),
                span(14..22, "identifier.type"),
            ]
        );
    }

    #[test]
    fn a_new_path_drops_the_old_languages_problems() {
        let settings = Settings::parse("{}").unwrap();
        let mut doc = Document::new(Some(PathBuf::from("probe.rs")), "fn (\n", &settings);
        assert!(!doc.problems(true).is_empty());
        // Plain text has no parser, so no syntax errors.
        doc.retarget(Some(PathBuf::from("probe.txt")));
        assert!(doc.problems(true).is_empty());
        assert!(doc.cached_problems().is_empty());
    }

    #[test]
    fn a_semantic_span_covering_a_syntax_span_replaces_it() {
        let merged = merge_spans(vec![span(3..6, "a")], vec![(0..10, "b")]);
        assert_eq!(merged, vec![span(0..10, "b")]);
    }

    /// Every path that changes the text tells the tree: typing at one
    /// caret and at several, deleting, undo and redo, a replaced text (a
    /// reload, a restore), edits at given ranges (a server's, a rename's, a
    /// snippet's), a trim on save. The tree caught up through the edits is
    /// the one a fresh parse of the text gives.
    #[test]
    fn the_syntax_tree_follows_every_edit_incrementally() {
        let mut seed: u64 = 0x0dd5_eed5_1234_5678;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let pieces = [
            "a",
            "{",
            "}\n",
            "\"",
            "é",
            "fn f() {\n",
            "# h\n",
            "\n",
            " ",
            "日本",
        ];
        let settings = Settings::parse("{}").unwrap();
        for (path, text) in [
            ("a.rs", "fn main() {\n    let x = \"s\";\n}\n// é\n"),
            ("a.json", "{\n  \"a\": [1, 2],\n  \"b\": {}\n}\n"),
            ("a.toml", "[a]\nx = 1\n\n[b]\ny = \"z\"\n"),
            (
                "a.md",
                "# One\n\ntext `c`\n\n```rust\nfn f() {}\n```\n\n## Two\n- x\n",
            ),
        ] {
            let mut doc = Document::new(Some(PathBuf::from(path)), text, &settings);
            let mut cursor = weep_text::Cursor::new(&doc.buffer);
            let language = doc.language.unwrap();
            for step in 0..400 {
                let len = doc.buffer.len_chars();
                let b = &mut doc.buffer;
                match next(12) {
                    0 => cursor.undo(b),
                    1 => cursor.redo(b),
                    2 => {
                        cursor.set_cursor(b, next(len + 1));
                        cursor.add_caret_at(b, next(len + 1));
                        cursor.insert(b, pieces[next(pieces.len())]);
                    }
                    3 => {
                        cursor.set_cursor(b, next(len + 1));
                        cursor.backspace(b);
                    }
                    4 => {
                        cursor.set_cursor(b, next(len + 1));
                        cursor.newline(b);
                    }
                    5 => {
                        let mut t = b.text();
                        let at = t
                            .char_indices()
                            .map(|(i, _)| i)
                            .nth(next(len + 1))
                            .unwrap_or(t.len());
                        t.insert_str(at, pieces[next(pieces.len())]);
                        b.set_text(&t);
                    }
                    6 => {
                        let a = next(len + 1);
                        let c = next(len + 1);
                        let mut ranges = vec![(a.min(c)..a.max(c), "x".to_string())];
                        let d = next(len + 1);
                        if d < a.min(c) {
                            ranges.push((d..d, "\n}".to_string()));
                        }
                        cursor.replace_ranges(b, ranges);
                    }
                    7 => {
                        b.trim_trailing_whitespace(&[]);
                        b.ensure_final_newline();
                    }
                    _ => {
                        cursor.set_cursor(b, next(len + 1));
                        cursor.insert(b, pieces[next(pieces.len())]);
                    }
                }
                // Several edits may come between two reads of the tree.
                if next(3) == 0 {
                    continue;
                }
                let text = doc.buffer.text();
                let fresh = SyntaxTree::parse(language, &text).unwrap();
                let tree = doc.syntax().unwrap();
                assert_eq!(
                    tree.tree().root_node().to_sexp(),
                    fresh.tree().root_node().to_sexp(),
                    "{path} step {step}: {text:?}"
                );
                assert_eq!(tree.folds(&text), fresh.folds(&text), "{path} step {step}");
                assert_eq!(tree.problems(), fresh.problems(), "{path} step {step}");
            }
        }
    }

    /// A document whose parses run in the background, as a drawn one's do,
    /// and what such a parse brings back for its text.
    fn parsed_in_background(doc: &mut Document) -> (SyntaxTree, Analysis) {
        doc.background = true;
        let tree = SyntaxTree::parse(doc.language.unwrap(), &doc.buffer.text()).unwrap();
        let analysis = Analysis::of(&tree, &doc.buffer.text(), doc.buffer.version());
        (tree, analysis)
    }

    #[test]
    fn a_late_parse_is_shown_moved_through_the_edits_since() {
        let settings = Settings::parse("{}").unwrap();
        let text = "fn a() {\n    x(\n    );\n}\n";
        let mut doc = Document::new(Some(PathBuf::from("a.rs")), text, &settings);
        let (tree, analysis) = parsed_in_background(&mut doc);
        // Nothing has landed yet: nothing to show, and no parse on this thread.
        assert!(doc.folds().is_empty());
        assert!(doc.edited_tree().is_none());
        // Two rows typed above before the parse lands.
        let mut cursor = weep_text::Cursor::new(&doc.buffer);
        cursor.insert(&mut doc.buffer, "// é\n");
        cursor.insert(&mut doc.buffer, "\n");
        assert!(doc.land(tree, analysis));
        let shown: Vec<(usize, usize)> = doc
            .folds()
            .iter()
            .map(|f| (f.start_row, f.end_row))
            .collect();
        assert_eq!(shown, [(2, 5), (3, 4)]);
        // The tree was told the edits: its places are the current text's.
        let text = doc.buffer.text();
        let at = text.find("x(").unwrap();
        let tree = doc.edited_tree().unwrap();
        assert_eq!(
            tree.matching_bracket(at + 1),
            Some((at + 1, text.find(");").unwrap()))
        );
        // An edit that changes the structure shows only once parsed; what
        // acts on the folds parses now.
        let end = doc.buffer.len_chars();
        cursor.set_cursor(&doc.buffer, end);
        cursor.insert(&mut doc.buffer, "fn b() {\n}\n");
        assert_eq!(doc.folds().len(), 2);
        assert_eq!(doc.exact_folds().len(), 3);
        // A parse of an older text, landing late, changes nothing.
        let (old_tree, mut old) = parsed_in_background(&mut doc);
        old.version = 1;
        assert!(!doc.land(old_tree, old));
        assert_eq!(doc.folds().len(), 3);
        let fresh = SyntaxTree::parse(Language::Rust, &doc.buffer.text()).unwrap();
        assert_eq!(
            doc.syntax().unwrap().tree().root_node().to_sexp(),
            fresh.tree().root_node().to_sexp()
        );
    }

    #[test]
    fn late_problems_and_symbols_move_with_the_text() {
        let settings = Settings::parse("{}").unwrap();
        let mut doc = Document::new(
            Some(PathBuf::from("a.rs")),
            "fn a() {\n    let x = 1\n}\nfn b() {}\n",
            &settings,
        );
        let (tree, analysis) = parsed_in_background(&mut doc);
        let mut cursor = weep_text::Cursor::new(&doc.buffer);
        cursor.insert(&mut doc.buffer, "// 日本\n");
        doc.land(tree, analysis);
        let fresh = Document::new(Some(PathBuf::from("a.rs")), &doc.buffer.text(), &settings)
            .problems(true)
            .to_vec();
        assert_eq!(doc.problems(true), fresh.as_slice());
        let names: Vec<(String, usize)> = doc
            .symbols()
            .iter()
            .map(|s| (s.name.clone(), s.row))
            .collect();
        assert_eq!(names, [("a".to_string(), 1), ("b".to_string(), 4)]);
        let b = doc.symbols()[1].range.clone();
        assert_eq!(&doc.buffer.text()[b], "b");
    }

    #[test]
    fn a_place_moves_through_byte_edits() {
        let e = |start: usize, old_end: usize, new_end: usize| ByteEdit {
            version: 1,
            start_byte: start,
            old_end_byte: old_end,
            new_end_byte: new_end,
            start: BytePoint::default(),
            old_end: BytePoint::default(),
            new_end: BytePoint::default(),
        };
        // Before, at, inside and after a replacement of 2..5 by 3 bytes.
        let edits = [e(2, 5, 5)];
        assert_eq!(
            [0, 2, 3, 5, 9].map(|b| moved(b, &edits, Bias::After)),
            [0, 2, 5, 5, 9]
        );
        // An insertion then a deletion before the place.
        let edits = [e(0, 0, 4), e(1, 3, 1)];
        assert_eq!(moved(6, &edits, Bias::Before), 8);
        // Text put in at the place: before a start, after an end.
        let edits = [e(3, 3, 5)];
        assert_eq!(moved(3, &edits, Bias::After), 5);
        assert_eq!(moved(3, &edits, Bias::Before), 3);
    }

    /// The crumbs' chain from the folds and symbols that can be in it is
    /// the chain from all of them, on every row.
    #[test]
    fn the_crumbs_chain_reads_only_what_encloses_the_row() {
        let settings = Settings::parse("{}").unwrap();
        for (path, text) in [
            ("a.rs", "mod m {\n    struct S {\n        x: u8,\n    }\n    impl S {\n        fn f(&self) {\n            if true {\n            }\n        }\n    }\n}\nfn g() {}\n"),
            ("a.toml", "[a]\nx = 1\n[a.b]\ny = [\n  1,\n]\n[[c]]\nz = 2\n"),
            ("a.md", "# One\ntext\n## Two\n- x\n### Three\ny\n# Four\n"),
            ("a.json", "{\n  \"a\": {\n    \"b\": [\n      1\n    ]\n  }\n}\n"),
        ] {
            let mut doc = Document::new(Some(PathBuf::from(path)), text, &settings);
            let folds = doc.folds().to_vec();
            let symbols = weep_syntax::symbols::declared(doc.all_symbols());
            for row in 0..doc.buffer.line_count() {
                let all = weep_syntax::symbol_chain(&folds, &symbols, row, |b| {
                    doc.buffer.byte_to_row(b)
                });
                assert_eq!(doc.symbol_chain(row), all, "{path} row {row}");
            }
        }
    }
}
