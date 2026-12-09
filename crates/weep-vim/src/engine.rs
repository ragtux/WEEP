//! The state machine: [`Vim`] holds what Vim shares between windows
//! (registers, marks, options, histories, the last search, change and
//! macro), [`VimView`] what each editor view has of its own (its mode, the
//! keys pending, the visual selection, the command line). [`Vim::feed`]
//! takes one key, acts on the view's [`Cursor`] over its [`Buffer`], and
//! says whether it took the key and what the app is to do ([`Effect`]).

use crate::key::Key;
use crate::motion::*;
use crate::register::{RegKind, Register, Registers, Write};
use std::collections::HashMap;
use std::ops::Range;
use weep_text::{Buffer, Cursor, Selection, TextEditor};

/// The rows the view shows: what `H`, `M`, `L`, Ctrl+D and the other
/// scrolls go by, since the engine knows no pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    /// The first row in view.
    pub top: usize,
    /// How many rows the view shows.
    pub rows: usize,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport { top: 0, rows: 40 }
    }
}

/// What the app tells the engine with each key.
#[derive(Clone, Copy, Default)]
pub struct Context<'a> {
    /// The document's path: whose marks are in play, what `"%` holds, and
    /// what an upper-case mark remembers.
    pub file: Option<&'a str>,
    pub viewport: Viewport,
    /// Reads the system clipboard for `"+` and `"*` (and the unnamed
    /// register with `clipboard=unnamed`); without it they read empty.
    pub clipboard: Option<&'a dyn Fn() -> Option<String>>,
    /// Typing in insert mode with Fleet's auto-pairs.
    pub auto_pairs: bool,
    /// Typing in insert mode with Fleet's indenter (`o` and Enter after an
    /// opening bracket go one level deeper).
    pub indenter: bool,
}

/// A window to focus (Ctrl+W h/j/k/l/w/W).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Left,
    Right,
    Up,
    Down,
    Next,
    Previous,
}

/// Where `zt`, `zz` and `zb` put the caret's row in the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollTo {
    Top,
    Center,
    Bottom,
}

/// What the engine asks the app to do: what it cannot do on a buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// `:w`, `:w!`, `:w {file}`: save the document (to `path` when given).
    Write {
        path: Option<String>,
        force: bool,
    },
    /// `:wa`.
    WriteAll,
    /// `:q`, `:q!`, Ctrl+W c/q: close this editor (its tab or split).
    Close {
        force: bool,
    },
    /// `:wq`, `:x` with changes, `ZZ`: save, then close.
    WriteClose,
    /// `:qa`, `:qa!`, `:wqa`, `:xa`.
    QuitAll {
        force: bool,
        write: bool,
    },
    /// `:e {file}` opens a file; `:e!` without one reloads from disk.
    Edit {
        path: Option<String>,
        force: bool,
    },
    /// `:sp`, `:vs`, Ctrl+W s/v: split, showing `path` or this document.
    Split {
        vertical: bool,
        path: Option<String>,
    },
    /// Ctrl+W h/j/k/l/w/W.
    Focus(Focus),
    /// `:only`, Ctrl+W o.
    CloseOthers,
    /// `gt` (+1), `gT` (-1), `{count}gt` as `Tab(Goto)`: the editor tabs.
    NextTab(isize),
    /// `:set`: an option changed (the engine already has it).
    OptionSet {
        name: String,
        value: String,
    },
    /// The search highlight: the `regex` source to light, or off.
    SearchHighlight(Option<SearchHighlight>),
    /// Yanked into `"+` or `"*` (or any register with `clipboard=unnamed`).
    ClipboardWrite(String),
    Beep,
    /// A message for the status line (`:reg`'s and `:marks`' tables span
    /// several lines).
    Message(String),
    /// An error for the status line (`E486: Pattern not found: x`).
    Error(String),
    /// Scroll the view by rows, the caret already moved where Vim puts it.
    Scroll(isize),
    /// `zt`, `zz`, `zb`.
    ScrollCaret(ScrollTo),
    /// A jump into another file (an upper-case mark, Ctrl+O): open `path`
    /// with the caret at char `offset` of its text.
    OpenAt {
        path: String,
        offset: usize,
    },
    /// `gd`, `gD`: Fleet's go to declaration.
    GotoDeclaration,
    /// `=`: re-indent these rows (the language's indenter is the app's).
    Reindent(Range<usize>),
}

/// A search highlight's pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHighlight {
    pub regex: String,
    pub case_sensitive: bool,
}

/// What a key did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Whether the engine took the key; one it left (Escape with nothing
    /// to end, a chord of the app's) is the app's to handle.
    pub consumed: bool,
    pub effects: Vec<Effect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualKind {
    Char,
    Line,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Replace,
    Visual(VisualKind),
    /// `gh`, `gH`, `g Ctrl+H`: typing replaces the selection.
    Select(VisualKind),
    CommandLine,
}

/// The caret a mode draws, as Fleet's plugin does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretShape {
    /// Normal, visual, operator pending: a full cell, not blinking.
    Block,
    /// Insert and select: a bar, blinking.
    Bar,
    /// `r` pending and replace mode: a line under the cell.
    Underline,
}

/// The options `:set` changes. Shiftwidth and expandtab are the document's
/// own indent (`Buffer::indent`), read and written there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub ignorecase: bool,
    pub smartcase: bool,
    pub hlsearch: bool,
    pub incsearch: bool,
    pub wrapscan: bool,
    /// Where `gq` wraps.
    pub textwidth: usize,
    /// `clipboard=unnamed` or `unnamedplus`: the unnamed register is the
    /// system clipboard.
    pub clipboard_unnamed: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            ignorecase: false,
            smartcase: false,
            hlsearch: false,
            incsearch: true,
            wrapscan: true,
            textwidth: 80,
            clipboard_unnamed: false,
        }
    }
}

/// The command line as the app draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLineView {
    /// `:`, `/` or `?`.
    pub prefix: char,
    pub text: String,
    /// The caret, in chars of `text`.
    pub caret: usize,
    /// A question rather than a command line (`:s///c`'s), shown without
    /// its prefix and with no caret, as Fleet's plugin shows it.
    pub prompt: bool,
}

// ---- state ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Vis {
    pub anchor: usize,
    pub head: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Find {
    pub ch: char,
    pub forward: bool,
    pub till: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchOffset {
    /// `e` (true) or `s`/`b`, with a char count; or rows.
    pub end: bool,
    pub chars: isize,
    pub lines: Option<isize>,
}

#[derive(Clone, Debug)]
pub(crate) struct LastSearch {
    pub pattern: String,
    pub forward: bool,
    pub offset: SearchOffset,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LastSub {
    pub pattern: Option<String>,
    pub replacement: String,
    pub flags: String,
}

/// How much text a visual change took, to take as much again on `.`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VisualExtent {
    pub kind: VisualKind,
    pub rows: usize,
    /// Chars on the last row (char visual), or the block's width.
    pub cols: usize,
    pub dollar: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct LastChange {
    pub keys: Vec<Key>,
    pub count: Option<usize>,
    pub visual: Option<VisualExtent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Repeat {
    None,
    /// `o` and `O`: each repeat of a counted insert opens a row below.
    OpenBelow,
}

#[derive(Clone, Debug)]
pub(crate) struct InsertSession {
    /// The undo depth before the change began (`c` deletes first).
    pub depth: usize,
    pub count: usize,
    pub repeat: Repeat,
    /// Every key typed in it, for the count's repeats and for `.`.
    pub keys: Vec<Key>,
    /// The command's keys (without its count) that began it, for `.`.
    pub dot: Option<(Vec<Key>, Option<usize>, Option<VisualExtent>)>,
    /// Replace mode's overwritten chars, per key, per caret in text order.
    pub replaced: Vec<Vec<Option<char>>>,
    /// A visual block's `I`, `A` or `c`: one caret again on leaving.
    pub block: bool,
    /// Insert's Ctrl+R: waiting for the register's name.
    pub register_pending: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct CmdLine {
    pub prefix: char,
    pub text: Vec<char>,
    pub caret: usize,
    pub history: Option<usize>,
    pub typed: String,
    pub register_pending: bool,
    /// The carets when it opened, for incsearch's preview and Escape.
    pub origin: Vec<usize>,
    /// An operator waiting for the search's motion (`d/foo`).
    pub op: Option<crate::normal::PendingOp>,
    /// Opened from visual mode: a search extends the selection.
    pub visual: Option<VisualKind>,
}

#[derive(Clone, Debug)]
pub(crate) struct Confirm {
    pub regex: regex::Regex,
    pub replacement: String,
    pub global: bool,
    /// Where the next match is looked for, and the range's end.
    pub from: usize,
    pub end: usize,
    pub current: Option<Range<usize>>,
    pub count: usize,
    pub depth: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FileMarks {
    pub version: u64,
    pub marks: HashMap<char, usize>,
}

/// What Vim shares between every view: one per app.
#[derive(Clone, Debug, Default)]
pub struct Vim {
    pub options: Options,
    pub registers: Registers,
    pub(crate) marks: HashMap<String, FileMarks>,
    /// Which file each upper-case mark is in.
    pub(crate) global_marks: HashMap<char, String>,
    pub(crate) last_find: Option<Find>,
    pub(crate) last_search: Option<LastSearch>,
    pub(crate) last_sub: Option<LastSub>,
    pub(crate) last_change: Option<LastChange>,
    pub(crate) last_macro: Option<char>,
    pub(crate) recording: Option<(char, Vec<Key>)>,
    pub(crate) command_history: Vec<String>,
    pub(crate) search_history: Vec<String>,
    /// The search highlight shows (`hlsearch` until `:noh`).
    pub(crate) highlight: bool,
}

/// One editor view's modal state.
#[derive(Clone, Debug)]
pub struct VimView {
    pub(crate) mode: Mode,
    pub(crate) pending: Vec<Key>,
    pub(crate) insert: Option<InsertSession>,
    pub(crate) visual: Vec<Vis>,
    pub(crate) visual_primary: usize,
    pub(crate) block_dollar: bool,
    pub(crate) rendered: Vec<Selection>,
    pub(crate) last_visual: Option<(VisualKind, Vec<Vis>, bool)>,
    pub(crate) cmd: Option<CmdLine>,
    /// The count typed before `/` or `?`.
    pub(crate) cmd_count: Option<usize>,
    pub(crate) confirm: Option<Confirm>,
    /// Insert's Ctrl+O: one normal command, then back to insert.
    pub(crate) insert_normal: bool,
    pub(crate) jumps: Vec<(String, usize)>,
    pub(crate) jump_at: usize,
    /// The column each caret aims for on `j` and `k`, by where it is.
    pub(crate) goals: Vec<(usize, usize)>,
    /// `U`: a row and its text before the changes made on it.
    pub(crate) line_undo: Option<(usize, String)>,
    /// incsearch's match while `/` is typed.
    pub(crate) preview: Option<Range<usize>>,
}

impl Default for VimView {
    fn default() -> Self {
        VimView {
            mode: Mode::Normal,
            pending: Vec::new(),
            insert: None,
            visual: Vec::new(),
            visual_primary: 0,
            block_dollar: false,
            rendered: Vec::new(),
            last_visual: None,
            cmd: None,
            cmd_count: None,
            confirm: None,
            insert_normal: false,
            jumps: Vec::new(),
            jump_at: 0,
            goals: Vec::new(),
            line_undo: None,
            preview: None,
        }
    }
}

impl VimView {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The mode's word for the status bar's pill.
    pub fn mode_name(&self) -> &'static str {
        if self.insert_normal && self.mode == Mode::Normal {
            return "(INSERT)";
        }
        match self.mode {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Replace => "REPLACE",
            Mode::Visual(VisualKind::Char) => "VISUAL",
            Mode::Visual(VisualKind::Line) => "V-LINE",
            Mode::Visual(VisualKind::Block) => "V-BLOCK",
            Mode::Select(VisualKind::Char) => "SELECT",
            Mode::Select(VisualKind::Line) => "S-LINE",
            Mode::Select(VisualKind::Block) => "S-BLOCK",
            Mode::CommandLine => "COMMAND",
        }
    }

    /// The keys typed of a command not yet complete, as the status bar
    /// shows them left of the caret's place: `d`, `"a`, `3`, `^W`.
    pub fn pending_keys(&self) -> String {
        let mut s: String = self.pending.iter().map(Key::showcmd).collect();
        if let Some(i) = &self.insert {
            if i.register_pending {
                s.push_str("^R");
            }
        }
        s
    }

    pub fn caret_shape(&self) -> CaretShape {
        match self.mode {
            Mode::Insert => {
                if self.insert.as_ref().is_some_and(|i| i.register_pending) {
                    CaretShape::Underline
                } else {
                    CaretShape::Bar
                }
            }
            Mode::Select(_) => CaretShape::Bar,
            Mode::Replace => CaretShape::Underline,
            _ => {
                let r_pending = self.pending.last().is_some_and(|k| k.plain() == Some('r'))
                    && !self.pending.iter().rev().nth(1).is_some_and(|k| {
                        matches!(
                            k.plain(),
                            Some('"' | 'f' | 't' | 'F' | 'T' | 'm' | '\'' | '`')
                        )
                    });
                if r_pending {
                    CaretShape::Underline
                } else {
                    CaretShape::Block
                }
            }
        }
    }

    /// The command line while one is open.
    pub fn command_line(&self) -> Option<CommandLineView> {
        if let Some(c) = &self.confirm {
            return Some(CommandLineView {
                prefix: ':',
                text: format!("Replace with {} (y/n/a/q/l/^E/^Y)?", c.replacement),
                caret: 0,
                prompt: true,
            });
        }
        self.cmd.as_ref().map(|c| CommandLineView {
            prefix: c.prefix,
            text: c.text.iter().collect(),
            caret: c.caret,
            prompt: false,
        })
    }

    /// What to light while typing a search (incsearch) or confirming a
    /// substitution: the match in question.
    pub fn preview(&self) -> Option<Range<usize>> {
        if let Some(c) = &self.confirm {
            return c.current.clone();
        }
        self.preview.clone()
    }

    /// Where each block caret stands (visual mode's head is inside its
    /// selection, on the char it covers), in text order.
    pub fn carets(&self, cursor: &Cursor) -> Vec<usize> {
        match self.mode {
            Mode::Visual(_) | Mode::Select(_) if !self.visual.is_empty() => {
                if matches!(
                    self.mode,
                    Mode::Visual(VisualKind::Block) | Mode::Select(VisualKind::Block)
                ) {
                    vec![self.visual[0].head]
                } else {
                    self.visual.iter().map(|v| v.head).collect()
                }
            }
            _ => cursor.selections().iter().map(|s| s.head).collect(),
        }
    }
}

impl Vim {
    pub fn new() -> Self {
        Self::default()
    }

    /// The register a macro is being recorded into, upper-case as Fleet's
    /// tag shows it.
    pub fn recording(&self) -> Option<char> {
        self.recording.as_ref().map(|(c, _)| c.to_ascii_uppercase())
    }

    /// The matches of the last search in `rows` while the search highlight
    /// shows (`hlsearch`, until `:noh`).
    pub fn highlights(&self, buffer: &Buffer, rows: Range<usize>) -> Vec<Range<usize>> {
        if !self.highlight || !self.options.hlsearch {
            return Vec::new();
        }
        let Some(search) = &self.last_search else {
            return Vec::new();
        };
        let Ok(re) = crate::search::compile(&self.options, &search.pattern, false) else {
            return Vec::new();
        };
        let last = buffer.line_count().saturating_sub(1);
        let start = buffer.line_to_char(rows.start.min(last));
        let end = if rows.end > last {
            buffer.len_chars()
        } else {
            buffer.line_to_char(rows.end)
        };
        let text = buffer.slice(start..end);
        let mut out = Vec::new();
        let mut chars = 0;
        let mut byte = 0;
        for m in re.find_iter(&text) {
            if m.start() == m.end() {
                continue;
            }
            chars += text[byte..m.start()].chars().count();
            let len = m.as_str().chars().count();
            out.push(start + chars..start + chars + len);
            chars += len;
            byte = m.end();
        }
        out
    }

    /// Takes one key for `view`, acting on `cursor` over `buffer`.
    pub fn feed(
        &mut self,
        view: &mut VimView,
        buffer: &mut Buffer,
        cursor: &mut Cursor,
        ctx: &Context,
        key: Key,
    ) -> Outcome {
        cursor.sync(buffer);
        let mut ex = Exec {
            vim: self,
            view,
            buf: buffer,
            cur: cursor,
            ctx,
            out: Vec::new(),
            failed: false,
        };
        ex.sync_marks();
        ex.observe();
        if let Some((_, keys)) = &mut ex.vim.recording {
            keys.push(key);
        }
        let consumed = ex.key(key);
        Outcome {
            consumed,
            effects: ex.out,
        }
    }

    /// [`Vim::feed`] on a [`TextEditor`].
    pub fn feed_editor(
        &mut self,
        view: &mut VimView,
        editor: &mut TextEditor,
        ctx: &Context,
        key: Key,
    ) -> Outcome {
        self.feed(view, &mut editor.buffer, &mut editor.cursor, ctx, key)
    }

    /// Keys in a row, the effects of them all (tests, `:normal` from outside).
    pub fn feed_keys(
        &mut self,
        view: &mut VimView,
        editor: &mut TextEditor,
        ctx: &Context,
        keys: &[Key],
    ) -> Outcome {
        let mut all = Outcome::default();
        for &key in keys {
            let o = self.feed_editor(view, editor, ctx, key);
            all.consumed |= o.consumed;
            all.effects.extend(o.effects);
        }
        all
    }

    /// After the app changed the selection itself (a mouse drag, a double
    /// click: Fleet enters VISUAL; a click: back to NORMAL).
    pub fn observe(&mut self, view: &mut VimView, buffer: &mut Buffer, cursor: &mut Cursor) {
        let ctx = Context::default();
        let mut ex = Exec {
            vim: self,
            view,
            buf: buffer,
            cur: cursor,
            ctx: &ctx,
            out: Vec::new(),
            failed: false,
        };
        ex.observe();
    }

    /// Back to normal mode, the command line and anything pending dropped
    /// (vim mode switched on, a document opened in the view).
    pub fn reset(&mut self, view: &mut VimView, buffer: &mut Buffer, cursor: &mut Cursor) {
        *view = VimView {
            jumps: std::mem::take(&mut view.jumps),
            jump_at: view.jump_at,
            ..VimView::default()
        };
        let heads: Vec<usize> = cursor
            .selections()
            .iter()
            .map(|s| clamp_normal(buffer, s.head))
            .collect();
        let primary = cursor.primary_order();
        cursor.set_selections(
            buffer,
            heads.into_iter().map(Selection::caret).collect(),
            primary,
        );
    }
}

/// One key's work: everything a command touches, borrowed together.
pub(crate) struct Exec<'a> {
    pub vim: &'a mut Vim,
    pub view: &'a mut VimView,
    pub buf: &'a mut Buffer,
    pub cur: &'a mut Cursor,
    pub ctx: &'a Context<'a>,
    pub out: Vec<Effect>,
    /// A motion or search failed: a macro stops.
    pub failed: bool,
}

impl Exec<'_> {
    pub fn key(&mut self, key: Key) -> bool {
        if self.view.confirm.is_some() {
            return self.confirm_key(key);
        }
        match self.view.mode {
            Mode::Insert | Mode::Replace => self.insert_key(key),
            Mode::CommandLine => self.cmdline_key(key),
            _ => self.normal_key(key),
        }
    }

    /// Keys played back (`.`, a macro, `:normal`), stopping at a failure.
    pub fn play(&mut self, keys: &[Key]) {
        for &k in keys {
            self.key(k);
            if self.failed {
                break;
            }
        }
    }

    pub fn fail(&mut self) {
        self.failed = true;
        self.out.push(Effect::Beep);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.failed = true;
        self.out.push(Effect::Error(text.into()));
    }

    pub fn file_key(&self) -> String {
        self.ctx.file.unwrap_or("").to_string()
    }

    // ---- carets ------------------------------------------------------------

    /// Every caret, in text order.
    pub fn heads(&self) -> Vec<usize> {
        self.cur.selections().iter().map(|s| s.head).collect()
    }

    pub fn primary(&self) -> usize {
        self.cur.primary_order()
    }

    pub fn head(&self) -> usize {
        self.cur.selection.head
    }

    /// Carets at `heads` (text order), `primary` the primary.
    pub fn set_carets(&mut self, heads: Vec<usize>, primary: usize) {
        if heads.is_empty() {
            return;
        }
        let sels = heads.into_iter().map(Selection::caret).collect();
        self.cur.set_selections(self.buf, sels, primary);
    }

    /// The carets clamped where normal mode may stand.
    pub fn clamp_carets(&mut self) {
        let heads: Vec<usize> = self
            .heads()
            .into_iter()
            .map(|h| clamp_normal(self.buf, h))
            .collect();
        let primary = self.primary();
        let goals = std::mem::take(&mut self.view.goals);
        self.set_carets(heads, primary);
        self.view.goals = goals;
    }

    /// The goal column remembered for a caret at `at`.
    pub fn goal_at(&self, at: usize) -> Option<usize> {
        self.view
            .goals
            .iter()
            .find(|(h, _)| *h == at)
            .map(|(_, g)| *g)
    }

    /// Replaces ranges of the text (as it is) with new text in one undo
    /// step, a caret per edit at the given char of its new text; ranges
    /// that overlap an earlier one are dropped. `primary` indexes `edits`.
    pub fn edit(&mut self, mut edits: Vec<(Range<usize>, String, usize)>, primary: usize) {
        if edits.is_empty() {
            return;
        }
        let primary_edit = edits[primary.min(edits.len() - 1)].0.clone();
        edits.sort_by_key(|(r, _, _)| (r.start, r.end));
        let mut kept: Vec<(Range<usize>, String, usize)> = Vec::new();
        for e in edits {
            if let Some(last) = kept.last() {
                if e.0.start < last.0.end || (e.0.start == last.0.start && !e.0.is_empty()) {
                    continue;
                }
            }
            kept.push(e);
        }
        let primary = kept.iter().position(|e| e.0 == primary_edit).unwrap_or(0);
        self.note_line_undo();
        self.cur.replace_ranges_with_carets(self.buf, kept, primary);
        self.set_mark('.', self.head());
    }

    /// Remembers the caret's row before its first change, for `U`.
    pub fn note_line_undo(&mut self) {
        let row = row_of(self.buf, self.head());
        if self.view.line_undo.as_ref().map(|(r, _)| *r) != Some(row) {
            self.view.line_undo = Some((row, self.buf.line(row)));
        }
    }

    // ---- registers ---------------------------------------------------------

    /// The register `name` (`None`: the unnamed one, or the clipboard with
    /// `clipboard=unnamed`), reading the clipboard and the file name.
    pub fn read_register(&self, name: Option<char>) -> Option<Register> {
        let name = match name {
            None if self.vim.options.clipboard_unnamed => '+',
            None => '"',
            Some(c) => c,
        };
        match name {
            '+' | '*' => {
                let text = self.ctx.clipboard.and_then(|f| f())?;
                // The clipboard holding what was yanked here: the yank's
                // own register, with its kind and carets.
                if let Some(r) = self.vim.registers.get('"') {
                    if r.text == text {
                        return Some(r);
                    }
                }
                Some(Register::from_text(text))
            }
            '%' => self.ctx.file.map(|f| Register::chars(f.to_string())),
            c => self.vim.registers.get(c),
        }
    }

    /// Stores a yank or delete, and sends it to the clipboard for `"+`,
    /// `"*` or with `clipboard=unnamed`.
    pub fn write_register(&mut self, name: Option<char>, reg: Register, write: Write) {
        let clip = matches!(name, Some('+' | '*'))
            || (name.is_none() && self.vim.options.clipboard_unnamed);
        if clip {
            self.out.push(Effect::ClipboardWrite(reg.text.clone()));
            self.vim.registers.store(None, reg, write);
        } else {
            self.vim.registers.store(name, reg, write);
        }
    }

    // ---- marks -------------------------------------------------------------

    /// Moves the current file's marks past the edits made since last seen.
    pub fn sync_marks(&mut self) {
        let key = self.file_key();
        let version = self.buf.version();
        let len = self.buf.len_chars();
        let marks = self.vim.marks.entry(key).or_default();
        if marks.version == version {
            return;
        }
        match self.buf.edits_since(marks.version) {
            Some(edits) => {
                for edit in edits {
                    for at in marks.marks.values_mut() {
                        *at = edit.adjust(*at);
                    }
                }
            }
            None => {
                for at in marks.marks.values_mut() {
                    *at = (*at).min(len);
                }
            }
        }
        marks.version = version;
    }

    pub fn set_mark(&mut self, name: char, at: usize) {
        self.sync_marks();
        let key = self.file_key();
        if name.is_ascii_uppercase() {
            if let Some(old) = self.vim.global_marks.insert(name, key.clone()) {
                if let Some(m) = self.vim.marks.get_mut(&old) {
                    m.marks.remove(&name);
                }
            }
        }
        self.vim
            .marks
            .entry(key)
            .or_default()
            .marks
            .insert(name, at);
    }

    /// A mark of this file, or for an upper-case one in another file its
    /// file and offset.
    pub fn mark(&mut self, name: char) -> Option<(Option<String>, usize)> {
        self.sync_marks();
        let name = if name == '`' { '\'' } else { name };
        let key = self.file_key();
        let file = if name.is_ascii_uppercase() {
            self.vim.global_marks.get(&name)?.clone()
        } else {
            key.clone()
        };
        let at = *self.vim.marks.get(&file)?.marks.get(&name)?;
        if file == key {
            Some((None, at.min(self.buf.len_chars())))
        } else {
            Some((Some(file), at))
        }
    }

    /// A jump from the primary caret: the jump list and the `'` mark.
    pub fn push_jump(&mut self) {
        let at = self.head();
        self.set_mark('\'', at);
        let file = self.file_key();
        let row = row_of(self.buf, at);
        self.view.jumps.truncate(self.view.jump_at);
        let buf = &*self.buf;
        self.view
            .jumps
            .retain(|(f, j)| !(*f == file && row_of(buf, (*j).min(buf.len_chars())) == row));
        self.view.jumps.push((file, at));
        if self.view.jumps.len() > 100 {
            self.view.jumps.remove(0);
        }
        self.view.jump_at = self.view.jumps.len();
    }

    // ---- visual ------------------------------------------------------------

    /// Notices a selection the app made (a mouse drag): visual mode for a
    /// selection in normal mode, normal mode for carets in visual mode.
    pub fn observe(&mut self) {
        let sels = self.cur.selections();
        match self.view.mode {
            Mode::Normal if sels.iter().any(|s| !s.is_empty()) && self.view.pending.is_empty() => {
                self.view.visual = sels.iter().map(|s| inclusive(*s)).collect();
                self.view.visual_primary = self.primary();
                self.view.mode = Mode::Visual(VisualKind::Char);
                self.render_visual();
            }
            Mode::Visual(kind) | Mode::Select(kind) if sels != self.view.rendered => {
                if sels.iter().all(|s| s.is_empty()) {
                    self.view.mode = Mode::Normal;
                    self.view.visual.clear();
                    self.clamp_carets();
                } else if kind == VisualKind::Char {
                    self.view.visual = sels.iter().map(|s| inclusive(*s)).collect();
                    self.view.visual_primary = self.primary();
                    self.render_visual();
                }
            }
            _ => {}
        }
    }

    pub fn visual_kind(&self) -> Option<VisualKind> {
        match self.view.mode {
            Mode::Visual(k) | Mode::Select(k) => Some(k),
            _ => None,
        }
    }

    /// Puts the visual selection into the cursor's selections.
    pub fn render_visual(&mut self) {
        let Some(kind) = self.visual_kind() else {
            return;
        };
        let len = self.buf.len_chars();
        let buf = &*self.buf;
        let sels: Vec<Selection> = match kind {
            VisualKind::Char => self
                .view
                .visual
                .iter()
                .map(|v| {
                    if v.head >= v.anchor {
                        Selection {
                            anchor: v.anchor,
                            head: (v.head + 1).min(len),
                        }
                    } else {
                        Selection {
                            anchor: (v.anchor + 1).min(len),
                            head: v.head,
                        }
                    }
                })
                .collect(),
            VisualKind::Line => self
                .view
                .visual
                .iter()
                .map(|v| {
                    let (a, h) = (row_of(buf, v.anchor), row_of(buf, v.head));
                    let first = a.min(h);
                    let last = a.max(h);
                    let start = line_start(buf, first);
                    let end = line_with_break(buf, last).end;
                    if h < a {
                        Selection {
                            anchor: end,
                            head: start,
                        }
                    } else {
                        Selection {
                            anchor: start,
                            head: end,
                        }
                    }
                })
                .collect(),
            VisualKind::Block => {
                let (r0, r1, c0, c1) = self.block_rect();
                (r0..=r1)
                    .map(|row| {
                        let start = line_start(buf, row);
                        let len = buf.line_len(row);
                        let from = start + c0.min(len);
                        let to = start + c1.saturating_add(1).min(len);
                        Selection {
                            anchor: from,
                            head: to,
                        }
                    })
                    .collect()
            }
        };
        let primary = match kind {
            VisualKind::Block => {
                let head_row = row_of(buf, self.view.visual[0].head);
                let (r0, _, _, _) = self.block_rect();
                head_row - r0
            }
            _ => self.view.visual_primary.min(sels.len().saturating_sub(1)),
        };
        self.cur.set_selections(self.buf, sels, primary);
        self.view.rendered = self.cur.selections();
    }

    /// A visual block's rows and columns (char columns; `usize::MAX` at the
    /// right after `$`), both ends inclusive.
    pub fn block_rect(&self) -> (usize, usize, usize, usize) {
        let v = self.view.visual[0];
        let a = point(self.buf, v.anchor);
        let mut h = point(self.buf, v.head);
        // A short row's caret still marks the column it aims for.
        if let Some(goal) = self.goal_at(v.head).filter(|g| *g != usize::MAX) {
            h.column = h.column.max(goal);
        }
        let c1 = if self.view.block_dollar {
            usize::MAX
        } else {
            a.column.max(h.column)
        };
        (
            a.row.min(h.row),
            a.row.max(h.row),
            a.column.min(h.column),
            c1,
        )
    }

    /// Leaves visual mode for normal mode, remembering the selection for
    /// `gv`, with the carets at `heads` (text order).
    pub fn leave_visual(&mut self, heads: Option<Vec<usize>>) {
        let Some(kind) = self.visual_kind() else {
            return;
        };
        self.set_visual_marks();
        self.view.last_visual = Some((kind, self.view.visual.clone(), self.view.block_dollar));
        let heads = heads.unwrap_or_else(|| match kind {
            VisualKind::Block => vec![self.view.visual[0].head],
            _ => self.view.visual.iter().map(|v| v.head).collect(),
        });
        let primary = if kind == VisualKind::Block {
            0
        } else {
            self.view.visual_primary
        };
        self.view.mode = Mode::Normal;
        self.view.visual.clear();
        self.view.block_dollar = false;
        let heads: Vec<usize> = heads
            .into_iter()
            .map(|h| clamp_normal(self.buf, h))
            .collect();
        self.set_carets(heads, primary);
    }

    pub fn set_visual_marks(&mut self) {
        if let Some(v) = self
            .view
            .visual
            .get(self.view.visual_primary)
            .copied()
            .or(self.view.visual.first().copied())
        {
            let (s, e) = (v.anchor.min(v.head), v.anchor.max(v.head));
            self.set_mark('<', s);
            self.set_mark('>', e);
        }
    }
}

/// A selection made outside (exclusive) as visual mode's inclusive one.
fn inclusive(s: Selection) -> Vis {
    if s.head > s.anchor {
        Vis {
            anchor: s.anchor,
            head: s.head - 1,
        }
    } else if s.head < s.anchor {
        Vis {
            anchor: s.anchor - 1,
            head: s.head,
        }
    } else {
        Vis {
            anchor: s.head,
            head: s.head,
        }
    }
}

/// A register's text as the char the status line shows for its kind.
pub(crate) fn kind_letter(kind: RegKind) -> char {
    match kind {
        RegKind::Chars => 'c',
        RegKind::Lines => 'l',
        RegKind::Block => 'b',
    }
}

/// `text` with control chars shown as `^X`, for `:reg`.
pub(crate) fn printable(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\n' => out.push_str("^J"),
            c if (c as u32) < 0x20 => {
                out.push('^');
                out.push(char::from_u32(c as u32 + 0x40).unwrap());
            }
            '\u{E000}'..='\u{E029}' => out.push_str(&Key::from_register_char(c).to_string()),
            c => out.push(c),
        }
    }
    out
}
