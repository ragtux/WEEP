//! A shell on a PTY and its grid. Alacritty's event loop runs on its own
//! thread, reading the PTY into the grid; [`Terminal`] is the view's side:
//! it writes keys, reads a [`Snapshot`] to paint, scrolls, selects, and
//! drains Alacritty's events (title, bell, exit) into plain fields.

use crate::mouse::{MouseEvent, MouseMode, MouseReporter};
use crate::pixels::{self, Placement};
use crate::profile::Profile;
use crate::search::{lines_to_uncover, Cover, MatchSpan, Search, SearchOptions, SearchStatus};
use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{self, Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{
    ClearMode, Color as AnsiColor, CursorShape as AnsiCursorShape, CursorStyle, Handler, NamedColor,
};
use anyhow::{Context, Result};
use std::borrow::Cow;
use std::cell::Cell as Slot;
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc;
use std::sync::Arc;

/// The grid's size: cells, and the cell's pixel size the PTY reports to
/// programs that ask (`TIOCGWINSZ`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Size {
    fn window_size(self) -> WindowSize {
        WindowSize {
            num_lines: self.rows.max(term::MIN_SCREEN_LINES) as u16,
            num_cols: self.cols.max(term::MIN_COLUMNS) as u16,
            cell_width: self.cell_width.max(1),
            cell_height: self.cell_height.max(1),
        }
    }

    fn term_size(self) -> TermSize {
        TermSize::new(
            self.cols.max(term::MIN_COLUMNS),
            self.rows.max(term::MIN_SCREEN_LINES),
        )
    }
}

/// The cursor as a terminal program set it (DECSCUSR), or the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
    HollowBlock,
    Hidden,
}

impl From<AnsiCursorShape> for CursorShape {
    fn from(s: AnsiCursorShape) -> CursorShape {
        match s {
            AnsiCursorShape::Block => CursorShape::Block,
            AnsiCursorShape::Underline => CursorShape::Underline,
            AnsiCursorShape::Beam => CursorShape::Beam,
            AnsiCursorShape::HollowBlock => CursorShape::HollowBlock,
            AnsiCursorShape::Hidden => CursorShape::Hidden,
        }
    }
}

impl From<CursorShape> for AnsiCursorShape {
    fn from(s: CursorShape) -> AnsiCursorShape {
        match s {
            CursorShape::Block => AnsiCursorShape::Block,
            CursorShape::Underline => AnsiCursorShape::Underline,
            CursorShape::Beam => AnsiCursorShape::Beam,
            CursorShape::HollowBlock => AnsiCursorShape::HollowBlock,
            CursorShape::Hidden => AnsiCursorShape::Hidden,
        }
    }
}

/// A cell's colour: the theme's defaults and ANSI entries, the 256-colour
/// table (see [`crate::colors::indexed`]) or a true colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    /// `text.primary` (the terminal's default text colour).
    Foreground,
    /// The island's background.
    Background,
    /// One of the 16 ANSI colours, `terminal.ansiColors.*.ansiX`.
    Ansi(u8),
    /// Palette index 16–255.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// A cell's text attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellFlags {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub inverse: bool,
    pub hidden: bool,
    /// A two-column character; the cell after it is a spacer.
    pub wide: bool,
    /// The second column of a wide character: nothing to draw.
    pub spacer: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
    pub fg: Color,
    pub bg: Color,
    pub flags: CellFlags,
    pub selected: bool,
    /// The OSC 8 hyperlink the program wrote round it: an index into
    /// [`Snapshot::hyperlinks`].
    pub hyperlink: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    pub shape: CursorShape,
    /// The character under it spans two columns.
    pub wide: bool,
}

/// The visible grid, row-major, `cols` cells per row: the rows of the
/// scrollback that show above the screen (`above` of them, wholly or in
/// part, see [`crate::pixels`]) and then the screen's.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub cols: usize,
    /// Every row painted, `above` included.
    pub rows: usize,
    pub cells: Vec<Cell>,
    /// The cursor when it is on screen (not scrolled away); its row counts
    /// the rows above, as every row here does.
    pub cursor: Option<Cursor>,
    /// Lines scrolled back from the bottom.
    pub display_offset: usize,
    /// The rows from the scrollback over the screen's first, at the top of `cells`.
    pub above: usize,
    /// The top of the first row in `cells` below the view's top, in
    /// pixels: zero or less (a part row cut at the top).
    pub first_y: f32,
    /// Lines of scrollback above the screen.
    pub history: usize,
    pub modes: Modes,
    /// The find bar's matches on the visible rows.
    pub matches: Vec<MatchSpan>,
    /// Per row: the line goes on in the next row (it wrapped at the edge).
    pub wrapped: Vec<bool>,
    /// The OSC 8 hyperlinks' URIs on screen, which cells point into.
    pub hyperlinks: Vec<String>,
    /// The rows above `cells` whose line wraps into its first row, top
    /// first, `cols` cells each: not painted, read by the links, so one the
    /// view's top cuts is still found whole (M10's pixel scroll).
    pub lead: Vec<Cell>,
    /// The rows below `cells` while its last row's line wraps on, likewise.
    pub tail: Vec<Cell>,
}

impl Snapshot {
    pub fn cell(&self, row: usize, col: usize) -> Option<&Cell> {
        self.cells.get(row * self.cols + col)
    }

    /// The text of a row, trailing spaces trimmed (tests and the tooltip).
    pub fn row_text(&self, row: usize) -> String {
        let text: String = (0..self.cols)
            .filter_map(|c| self.cell(row, c))
            .filter(|c| !c.flags.spacer)
            .map(|c| c.c)
            .collect();
        text.trim_end().to_string()
    }
}

/// The terminal modes the view acts on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub bracketed_paste: bool,
    pub alt_screen: bool,
    pub focus_in_out: bool,
    /// The wheel sends arrow keys to a full-screen program.
    pub alternate_scroll: bool,
    pub mouse: bool,
}

impl Modes {
    fn from(mode: TermMode) -> Modes {
        Modes {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            app_keypad: mode.contains(TermMode::APP_KEYPAD),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            alt_screen: mode.contains(TermMode::ALT_SCREEN),
            focus_in_out: mode.contains(TermMode::FOCUS_IN_OUT),
            alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
            mouse: mode.intersects(TermMode::MOUSE_MODE),
        }
    }
}

/// What a mouse selection takes: a click, a double click, a triple click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionKind {
    Simple,
    Word,
    Line,
}

/// Alacritty's listener: every event goes to the channel and wakes the view.
#[derive(Clone)]
struct Listener {
    tx: mpsc::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.tx.send(event);
        (self.wake)();
    }
}

pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    notifier: Notifier,
    events: mpsc::Receiver<Event>,
    config: Config,
    size: Size,
    /// The profile that started the shell.
    pub profile: Profile,
    /// The title the program set (OSC 0/2), if any.
    pub title: Option<String>,
    /// The shell's exit code once it has ended.
    pub exited: Option<i32>,
    /// Bells rung since the last [`take_bells`](Self::take_bells).
    bells: usize,
    /// Text a program asked to put on the clipboard (OSC 52).
    clipboard: Option<String>,
    /// The PTY produced output since the last [`take_output`](Self::take_output).
    output: bool,
    /// The program's process id, when the platform tells it.
    pid: Option<u32>,
    /// The find bar's query and its matches, while it has one.
    search: Option<Search>,
    /// The mouse reports' memory: buttons down, the cell last sent.
    reporter: MouseReporter,
    /// What the find bar hides of the grid, which a step scrolls a match
    /// out from under.
    cover: Cover,
    /// The view's row height and height in pixels ([`Terminal::set_view`]);
    /// zero until a view measured them.
    line_px: f32,
    view_px: f32,
    /// The pixels the view sits beyond Alacritty's display offset (pixel
    /// scrolling, [`crate::pixels`]); any whole-line scroll clears them.
    frac: Slot<f32>,
}

impl Terminal {
    /// Starts `profile`'s shell in `cwd` on a PTY of `size`, keeping
    /// `scrollback` lines (`terminal.lineCapacity`). `wake` runs on
    /// Alacritty's thread whenever there is something new to draw.
    pub fn spawn(
        profile: &Profile,
        cwd: Option<&Path>,
        size: Size,
        scrollback: usize,
        cursor: CursorShape,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Terminal> {
        Self::spawn_with_env(profile, cwd, &[], size, scrollback, cursor, wake)
    }

    /// [`Terminal::spawn`] with `env` set for the program over the app's
    /// own environment (a debug adapter's `runInTerminal`).
    pub fn spawn_with_env(
        profile: &Profile,
        cwd: Option<&Path>,
        extra_env: &[(String, String)],
        size: Size,
        scrollback: usize,
        cursor: CursorShape,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Terminal> {
        let (tx, events) = mpsc::channel();
        let listener = Listener { tx, wake };
        let config = Config {
            scrolling_history: scrollback,
            default_cursor_style: CursorStyle {
                shape: cursor.into(),
                blinking: false,
            },
            ..Config::default()
        };
        let term = Term::new(config.clone(), &size.term_size(), listener.clone());
        let term = Arc::new(FairMutex::new(term));

        let mut env = HashMap::new();
        env.insert("COLORTERM".to_string(), "truecolor".to_string());
        env.insert("TERM_PROGRAM".to_string(), "WEEP".to_string());
        if !cfg!(windows) {
            env.insert("TERM".to_string(), "xterm-256color".to_string());
        }
        for (k, v) in extra_env {
            env.insert(k.clone(), v.clone());
        }
        let options = tty::Options {
            shell: Some(tty::Shell::new(
                profile.program.clone(),
                profile.args.clone(),
            )),
            working_directory: cwd.map(Path::to_path_buf),
            drain_on_exit: false,
            env,
            #[cfg(windows)]
            escape_args: true,
        };
        let pty = tty::new(&options, size.window_size(), 0)
            .with_context(|| format!("starting {}", profile.program))?;
        #[cfg(unix)]
        let pid = Some(pty.child().id());
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map(|p| p.get());
        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)
            .context("the terminal's event loop")?;
        let notifier = Notifier(event_loop.channel());
        let _thread = event_loop.spawn();

        Ok(Terminal {
            term,
            notifier,
            events,
            config,
            size,
            profile: profile.clone(),
            title: None,
            exited: None,
            bells: 0,
            clipboard: None,
            output: false,
            pid,
            search: None,
            reporter: MouseReporter::default(),
            cover: Cover::default(),
            line_px: 0.,
            view_px: 0.,
            frac: Slot::new(0.),
        })
    }

    /// The program's process id (`None` where the platform does not say).
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// The shell's current folder, where the platform tells it without
    /// asking the shell: Linux's `/proc/<pid>/cwd`; `None` elsewhere (links
    /// then resolve against the folder the shell started in).
    pub fn current_dir(&self) -> Option<std::path::PathBuf> {
        if cfg!(target_os = "linux") {
            std::fs::read_link(format!("/proc/{}/cwd", self.pid?)).ok()
        } else {
            None
        }
    }

    /// Drains Alacritty's events; true when the grid may have changed.
    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Wakeup => {
                    self.output = true;
                    changed = true;
                }
                Event::CursorBlinkingChange | Event::MouseCursorDirty => changed = true,
                Event::Title(title) => {
                    self.title = Some(title);
                    changed = true;
                }
                Event::ResetTitle => {
                    self.title = None;
                    changed = true;
                }
                Event::Bell => self.bells += 1,
                Event::Exit => {
                    self.exited.get_or_insert(0);
                    changed = true;
                }
                Event::ChildExit(code) => {
                    self.exited = Some(code);
                    changed = true;
                }
                Event::PtyWrite(text) => self.notifier.notify(text.into_bytes()),
                Event::ClipboardStore(_, text) => self.clipboard = Some(text),
                Event::TextAreaSizeRequest(format) => {
                    let reply = format(self.size.window_size());
                    self.notifier.notify(reply.into_bytes());
                }
                _ => {}
            }
        }
        if changed {
            self.rescan();
        }
        changed
    }

    /// Searches the screen and the scrollback for `query` (the find bar's
    /// field) with the bar's toggles, and scrolls to the current match: the
    /// first at or after the previous query's current one, else the newest
    /// in view. An empty query clears the search; a bad regex is an `Err`
    /// with the bar's message, and leaves no matches.
    pub fn search(&mut self, query: &str, options: SearchOptions) -> Result<(), String> {
        let origin = self
            .search
            .as_ref()
            .and_then(Search::current_match)
            .map(|m| *m.start());
        let mut search = match Search::new(query, options) {
            Ok(search) => search,
            Err(message) => {
                self.search = None;
                return if message.is_empty() {
                    Ok(())
                } else {
                    Err(message)
                };
            }
        };
        search.seat(&*self.term.lock(), origin);
        self.search = Some(search);
        self.scroll_to_match();
        Ok(())
    }

    /// Next (`forward`: toward newer output) or previous match, round the
    /// ends, scrolled into view.
    pub fn search_step(&mut self, forward: bool) {
        if let Some(search) = self.search.as_mut() {
            search.step(&*self.term.lock(), forward);
            self.scroll_to_match();
        }
    }

    /// The bar closed: no more matches.
    pub fn clear_search(&mut self) {
        self.search = None;
    }

    /// The bar closed with Escape: the current match stays selected, as
    /// Fleet leaves it (M10 editor forms, `terminal-linux`), and the search
    /// ends.
    pub fn close_search_selecting(&mut self) {
        if let Some(m) = self.search.as_ref().and_then(Search::current_match) {
            let (start, end) = (*m.start(), *m.end());
            let mut term = self.term.lock();
            let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
            selection.update(end, Side::Right);
            term.selection = Some(selection);
        }
        self.search = None;
    }

    /// The counter: the current match and how many there are, while a
    /// query is set.
    pub fn search_status(&self) -> Option<SearchStatus> {
        self.search.as_ref().map(Search::status)
    }

    /// The part of the grid the find bar lies over (none while closed).
    pub fn set_search_cover(&mut self, cover: Cover) {
        self.cover = cover;
    }

    /// Scrolls the display so the current match's first row shows, and
    /// not under the find bar.
    pub fn scroll_to_match(&self) {
        let Some((start, end)) = self
            .search
            .as_ref()
            .and_then(Search::current_match)
            .map(|m| (*m.start(), *m.end()))
        else {
            return;
        };
        let mut term = self.term.lock();
        self.frac.set(0.);
        // A match out of view comes to the view's middle, as Fleet's does
        // ("17" over `seq 1 200` on the fifth of the panel's rows, M10 editor
        // forms); one in view stays where it is.
        let offset = term.grid().display_offset();
        if term::point_to_viewport(offset, start).is_none_or(|p| p.line >= term.screen_lines()) {
            let want = centred_offset(start.line.0, term.screen_lines(), term.history_size());
            term.scroll_display(Scroll::Delta(want as i32 - offset as i32));
        }
        let offset = term.grid().display_offset();
        let Some(at) = term::point_to_viewport(offset, start) else {
            return;
        };
        let last = if end.line == start.line {
            end.column.0 + 1
        } else {
            term.columns()
        };
        let above = term.history_size() - offset;
        let lines = lines_to_uncover(at.line, &(start.column.0..last), self.cover, above);
        if lines > 0 {
            term.scroll_display(Scroll::Delta(lines as i32));
        }
    }

    /// The grid changed under the search: its matches are found again.
    fn rescan(&mut self) {
        if let Some(search) = self.search.as_mut() {
            search.rescan(&*self.term.lock());
        }
    }

    /// Whether the shell wrote anything since the last call.
    pub fn take_output(&mut self) -> bool {
        std::mem::take(&mut self.output)
    }

    /// Bells rung since the last call (`terminal.bell`).
    pub fn take_bells(&mut self) -> usize {
        std::mem::take(&mut self.bells)
    }

    /// Text a program put on the clipboard, once.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.clipboard.take()
    }

    /// Writes bytes to the shell and scrolls back to the bottom, as typing does.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.term.lock().scroll_display(Scroll::Bottom);
        self.frac.set(0.);
        self.notifier.notify(bytes);
    }

    /// Pastes text: bracketed when the program asked for it, else with its
    /// newlines as carriage returns, as a terminal would.
    pub fn paste(&self, text: &str) {
        if self.modes().bracketed_paste {
            let mut bytes = b"\x1b[200~".to_vec();
            bytes.extend_from_slice(text.replace("\x1b[201~", "").as_bytes());
            bytes.extend_from_slice(b"\x1b[201~");
            self.write(bytes);
        } else {
            self.write(text.replace("\r\n", "\r").replace('\n', "\r").into_bytes());
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn resize(&mut self, size: Size) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.term.lock().resize(size.term_size());
        self.notifier.on_resize(size.window_size());
        self.rescan();
    }

    /// `terminal.lineCapacity` or the caret shape changed.
    pub fn set_options(&mut self, scrollback: usize, cursor: CursorShape) {
        self.config.scrolling_history = scrollback;
        self.config.default_cursor_style = CursorStyle {
            shape: cursor.into(),
            blinking: false,
        };
        self.term.lock().set_options(self.config.clone());
    }

    pub fn modes(&self) -> Modes {
        Modes::from(*self.term.lock().mode())
    }

    /// The mouse mode the program set (none: the mouse selects and scrolls).
    pub fn mouse_mode(&self) -> MouseMode {
        MouseMode::from(*self.term.lock().mode())
    }

    /// Sends a mouse event to the program as its mouse mode spells it;
    /// false when nothing was sent (no mode, a release whose press was
    /// not reported, motion within the cell last reported). The display
    /// stays where it is.
    pub fn report_mouse(&mut self, event: MouseEvent) -> bool {
        let mode = self.mouse_mode();
        match self.reporter.report(event, mode) {
            Some(bytes) => {
                self.notifier.notify(bytes);
                true
            }
            None => false,
        }
    }

    /// A press reported to the program is still down: its motion and its
    /// release are the program's too.
    pub fn mouse_held(&self) -> bool {
        self.reporter.holding()
    }

    /// The window gained or lost the focus (programs that asked are told).
    pub fn focus_changed(&self, focused: bool) {
        if self.modes().focus_in_out {
            self.notifier.notify(if focused {
                b"\x1b[I".as_slice()
            } else {
                b"\x1b[O".as_slice()
            });
        }
    }

    pub fn scroll_lines(&self, delta: i32) {
        self.term.lock().scroll_display(Scroll::Delta(delta));
        self.frac.set(0.);
    }

    pub fn scroll_page_up(&self) {
        self.term.lock().scroll_display(Scroll::PageUp);
        self.frac.set(0.);
    }

    pub fn scroll_page_down(&self) {
        self.term.lock().scroll_display(Scroll::PageDown);
        self.frac.set(0.);
    }

    pub fn scroll_to_bottom(&self) {
        self.term.lock().scroll_display(Scroll::Bottom);
        self.frac.set(0.);
    }

    /// The view's row height and the height it has for rows, both in
    /// pixels, from the top of the screen's first row to the view's bottom
    /// (rows past it are cut). Pixel scrolling places the rows in it.
    pub fn set_view(&mut self, line_px: f32, view_px: f32) {
        self.line_px = line_px.max(0.);
        self.view_px = view_px.max(0.);
    }

    /// Scrolls by `delta` pixels (positive: back into the scrollback), as
    /// Fleet's wheel does: the view may stop between rows.
    pub fn scroll_pixels(&self, delta: f32) {
        let mut term = self.term.lock();
        let now = self.settle(&mut term);
        let to = pixels::place(
            now.back + delta,
            term.history_size(),
            term.screen_lines(),
            self.line_px,
            self.view_px,
        );
        self.apply(&mut term, to);
    }

    /// Where the rows lie now ([`crate::pixels::place`]), the display
    /// offset brought within the pixel range (a scroll to the top goes one
    /// row too far when the view has a part row's slack).
    pub fn placement(&self) -> Placement {
        let mut term = self.term.lock();
        self.settle(&mut term)
    }

    fn settle(&self, term: &mut Term<Listener>) -> Placement {
        let offset = term.grid().display_offset();
        let back = if self.line_px > 0. {
            offset as f32 * self.line_px + self.frac.get()
        } else {
            offset as f32
        };
        let at = pixels::place(
            back,
            term.history_size(),
            term.screen_lines(),
            self.line_px,
            self.view_px,
        );
        self.apply(term, at);
        at
    }

    fn apply(&self, term: &mut Term<Listener>, at: Placement) {
        let offset = term.grid().display_offset();
        if at.offset != offset {
            term.scroll_display(Scroll::Delta(at.offset as i32 - offset as i32));
        }
        self.frac.set(at.frac);
    }

    /// `terminal/clear`: the scrollback goes, and the shell redraws its
    /// prompt on the form feed (Ctrl+L to the line editors).
    pub fn clear(&mut self) {
        {
            let mut term = self.term.lock();
            term.grid_mut().clear_history();
            term.clear_screen(ClearMode::All);
            term.goto(0, 0);
        }
        self.rescan();
        self.write(b"\x0c".as_slice());
    }

    /// The row and column under a point `x`, `y` pixels from the grid's
    /// top-left (the view's top), for cells `cell_w` wide, and whether the
    /// point is in the cell's right half. The row is the screen's
    /// (negative for the scrollback rows shown above it).
    pub fn cell_at(&self, x: f32, y: f32, cell_w: f32) -> (i32, usize, bool) {
        let at = self.placement();
        let rows = self.term.lock().screen_lines();
        let row = pixels::row_at(y, &at, rows, self.line_px);
        let x = (x / cell_w.max(1.)).max(0.);
        (row, x as usize, x.fract() > 0.5)
    }

    /// Starts a selection at a cell of the view (`row` as
    /// [`Terminal::cell_at`] gives it); `right_half` when the press was in
    /// the cell's right half.
    pub fn selection_start(&self, row: i32, col: usize, right_half: bool, kind: SelectionKind) {
        let mut term = self.term.lock();
        let point = self.viewport_point(&term, row, col);
        let ty = match kind {
            SelectionKind::Simple => SelectionType::Simple,
            SelectionKind::Word => SelectionType::Semantic,
            SelectionKind::Line => SelectionType::Lines,
        };
        let side = if right_half { Side::Right } else { Side::Left };
        term.selection = Some(Selection::new(ty, point, side));
    }

    pub fn selection_update(&self, row: i32, col: usize, right_half: bool) {
        let mut term = self.term.lock();
        let point = self.viewport_point(&term, row, col);
        let side = if right_half { Side::Right } else { Side::Left };
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, side);
        }
    }

    pub fn select_all(&self) {
        let mut term = self.term.lock();
        let top = Point::new(term.topmost_line(), Column(0));
        let bottom = Point::new(term.bottommost_line(), term.last_column());
        let mut selection = Selection::new(SelectionType::Lines, top, Side::Left);
        selection.update(bottom, Side::Right);
        term.selection = Some(selection);
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    pub fn has_selection(&self) -> bool {
        self.term
            .lock()
            .selection
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    }

    /// The selected text, if there is a selection.
    pub fn selection_text(&self) -> Option<String> {
        self.term
            .lock()
            .selection_to_string()
            .filter(|s| !s.is_empty())
    }

    fn viewport_point(&self, term: &Term<Listener>, row: i32, col: usize) -> Point {
        let row = row.min(term.screen_lines() as i32 - 1);
        let col = col.min(term.columns().saturating_sub(1));
        let line = (row - term.grid().display_offset() as i32).max(term.topmost_line().0);
        Point::new(Line(line), Column(col))
    }

    /// The visible grid as cells with resolved colours.
    pub fn snapshot(&self) -> Snapshot {
        let mut term = self.term.lock();
        let at = self.settle(&mut term);
        let content = term.renderable_content();
        let cols = term.columns();
        let screen = term.screen_lines();
        let above = at.above;
        let rows = screen + above;
        let display_offset = content.display_offset;
        let colors = content.colors;
        let selection = content.selection;
        let mut cells = vec![
            Cell {
                c: ' ',
                fg: Color::Foreground,
                bg: Color::Background,
                flags: CellFlags::default(),
                selected: false,
                hyperlink: None,
            };
            cols * rows
        ];
        let mut wrapped = vec![false; rows];
        // Each hyperlink (by its id and URI) once.
        let mut hyperlinks: Vec<(String, String)> = Vec::new();
        // The grid's lines from the topmost shown: the rows above the
        // screen, then the screen's own as `display_iter` would give them.
        let grid = term.grid();
        let top = -(display_offset as i32) - above as i32;
        let mut convert = |point: Point| {
            let cell = &grid[point];
            let flags = cell.flags;
            let hyperlink = cell.hyperlink().map(|link| {
                let key = (link.id().to_string(), link.uri().to_string());
                match hyperlinks.iter().position(|k| *k == key) {
                    Some(ix) => ix as u16,
                    None => {
                        hyperlinks.push(key);
                        (hyperlinks.len() - 1) as u16
                    }
                }
            });
            let mut fg = resolve(cell.fg, colors, true);
            let mut bg = resolve(cell.bg, colors, false);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            Cell {
                c: cell.c,
                fg,
                bg,
                flags: CellFlags {
                    bold: flags.intersects(Flags::BOLD),
                    dim: flags.intersects(Flags::DIM),
                    italic: flags.intersects(Flags::ITALIC),
                    underline: flags.intersects(Flags::ALL_UNDERLINES),
                    strikeout: flags.contains(Flags::STRIKEOUT),
                    inverse: flags.contains(Flags::INVERSE),
                    hidden: flags.contains(Flags::HIDDEN),
                    wide: flags.contains(Flags::WIDE_CHAR),
                    spacer: flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
                },
                selected: selection.is_some_and(|s| s.contains(point)),
                hyperlink,
            }
        };
        let wraps = |line: i32| {
            (0..cols).any(|col| {
                grid[Point::new(Line(line), Column(col))]
                    .flags
                    .contains(Flags::WRAPLINE)
            })
        };
        for (row, wraps_on) in wrapped.iter_mut().enumerate() {
            let line = top + row as i32;
            *wraps_on = wraps(line);
            for col in 0..cols {
                cells[row * cols + col] = convert(Point::new(Line(line), Column(col)));
            }
        }
        // The rest of a line the view's edges cut, for the links: the rows
        // above that wrap into the first row, and the rows below while the
        // last one wraps on ([`EDGE_ROWS`] at most each way).
        let oldest = -(term.history_size() as i32);
        let newest = screen as i32 - 1;
        let mut first = top;
        while first > oldest && top - first < EDGE_ROWS && wraps(first - 1) {
            first -= 1;
        }
        let bottom = top + rows as i32 - 1;
        let mut last = bottom;
        while last < newest && last - bottom < EDGE_ROWS && wraps(last) {
            last += 1;
        }
        let mut edge = |lines: std::ops::Range<i32>| -> Vec<Cell> {
            lines
                .flat_map(|line| (0..cols).map(move |col| Point::new(Line(line), Column(col))))
                .map(&mut convert)
                .collect()
        };
        let lead = edge(first..top);
        let tail = edge(bottom + 1..last + 1);
        let cursor = term::point_to_viewport(display_offset, content.cursor.point)
            .filter(|p| p.line < screen && p.column.0 < cols)
            .map(|p| Cursor {
                row: p.line + above,
                col: p.column.0,
                shape: content.cursor.shape.into(),
                wide: cells[(p.line + above) * cols + p.column.0].flags.wide,
            });
        Snapshot {
            cols,
            rows,
            cells,
            cursor,
            display_offset,
            above,
            first_y: at.first_y(self.line_px),
            history: term.history_size(),
            modes: Modes::from(content.mode),
            matches: self
                .search
                .as_ref()
                .map(|s| s.spans(&*term, above))
                .unwrap_or_default(),
            wrapped,
            hyperlinks: hyperlinks.into_iter().map(|(_, uri)| uri).collect(),
            lead,
            tail,
        }
    }
}

/// How many rows past the view's edges a line they cut is read for its
/// links (a link is not longer).
const EDGE_ROWS: i32 = 16;

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}

/// A cell's colour as the theme will paint it: the program's own palette
/// entries (OSC 4) win, the 16 ANSI names map to Fleet's keys, the rest of
/// the 256 is computed, true colour passes through.
fn resolve(color: AnsiColor, colors: &term::color::Colors, foreground: bool) -> Color {
    let rgb = |rgb: alacritty_terminal::vte::ansi::Rgb| Color::Rgb(rgb.r, rgb.g, rgb.b);
    match color {
        AnsiColor::Spec(c) => rgb(c),
        AnsiColor::Indexed(i) => match colors[i as usize] {
            Some(c) => rgb(c),
            None if i < 16 => Color::Ansi(i),
            None => Color::Indexed(i),
        },
        AnsiColor::Named(name) => {
            if let Some(c) = colors[name] {
                return rgb(c);
            }
            match name {
                NamedColor::Foreground | NamedColor::BrightForeground => Color::Foreground,
                NamedColor::Background => Color::Background,
                NamedColor::Cursor => {
                    if foreground {
                        Color::Background
                    } else {
                        Color::Foreground
                    }
                }
                NamedColor::DimForeground => Color::Foreground,
                NamedColor::DimBlack => Color::Ansi(0),
                NamedColor::DimRed => Color::Ansi(1),
                NamedColor::DimGreen => Color::Ansi(2),
                NamedColor::DimYellow => Color::Ansi(3),
                NamedColor::DimBlue => Color::Ansi(4),
                NamedColor::DimMagenta => Color::Ansi(5),
                NamedColor::DimCyan => Color::Ansi(6),
                NamedColor::DimWhite => Color::Ansi(7),
                other => {
                    let index = other as usize;
                    if index < 16 {
                        Color::Ansi(index as u8)
                    } else {
                        Color::Foreground
                    }
                }
            }
        }
    }
}

/// The display offset (lines scrolled back) that puts grid line `line`
/// (negative in the scrollback) on the middle row of `rows`, within the
/// `history` there is.
fn centred_offset(line: i32, rows: usize, history: usize) -> usize {
    let want = (rows / 2) as i32 - line;
    want.clamp(0, history as i32) as usize
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_match_comes_to_the_middle_row() {
        // Twenty rows of scrollback over a ten-row screen.
        assert_eq!(centred_offset(-15, 10, 20), 20);
        assert_eq!(centred_offset(-30, 10, 20), 20);
        assert_eq!(centred_offset(-3, 10, 20), 8);
        // On the screen's lower half: no scrolling back below zero.
        assert_eq!(centred_offset(8, 10, 20), 0);
    }
    use super::*;

    /// The shell this machine has for the PTY tests.
    fn shell() -> Option<Profile> {
        let all = Profile::discover();
        Profile::default_of(None, &all).cloned()
    }

    fn wait_for(terminal: &mut Terminal, mut pred: impl FnMut(&Snapshot) -> bool) -> Snapshot {
        let start = std::time::Instant::now();
        loop {
            terminal.pump();
            let snap = terminal.snapshot();
            if pred(&snap) || start.elapsed() > std::time::Duration::from_secs(20) {
                return snap;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// A program that sets `modes` (as `printf` spells them) and prints
    /// the first `bytes` it reads through `cat -v`, then turns them off.
    #[cfg(unix)]
    fn mouse_program(modes: &str, bytes: usize) -> Terminal {
        let off = modes.replace('h', "l");
        let profile = Profile::new(
            "probe",
            "/bin/sh",
            vec![
                "-c".into(),
                format!(
                    "stty raw -echo; printf '{modes}'; head -c {bytes} | cat -v; \
                     printf '{off}\\r\\nweep-end\\r\\n'; sleep 5"
                ),
            ],
        );
        let size = Size {
            cols: 80,
            rows: 10,
            cell_width: 8,
            cell_height: 16,
        };
        let mut terminal = Terminal::spawn(
            &profile,
            None,
            size,
            100,
            CursorShape::Block,
            Arc::new(|| {}),
        )
        .expect("spawn");
        let start = std::time::Instant::now();
        while !terminal.mouse_mode().reports()
            && start.elapsed() < std::time::Duration::from_secs(20)
        {
            terminal.pump();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        terminal
    }

    #[cfg(unix)]
    fn mouse_at(action: crate::mouse::MouseAction, row: usize, col: usize) -> MouseEvent {
        MouseEvent {
            action,
            row,
            col,
            mods: crate::keys::Modifiers::default(),
        }
    }

    /// What `mouse_program` printed, once it turned its modes off.
    #[cfg(unix)]
    fn mouse_read(terminal: &mut Terminal) -> Vec<String> {
        let snap = wait_for(terminal, |s| {
            (0..s.rows).any(|r| s.row_text(r) == "weep-end")
        });
        (0..snap.rows).map(|r| snap.row_text(r)).collect()
    }

    /// A program that asked for SGR drag reports (1002, 1006) reads a
    /// press, one motion per new cell, the release and a wheel notch, in
    /// its own terminal.
    #[cfg(unix)]
    #[test]
    fn reports_the_mouse_to_a_program() {
        use crate::mouse::{Button, Encoding, MouseAction, Tracking};
        let mut terminal = mouse_program("\\033[?1002h\\033[?1006h", 38);
        let mode = terminal.mouse_mode();
        assert_eq!(mode.tracking, Tracking::Drag);
        assert_eq!(mode.encoding, Encoding::Sgr);
        assert!(terminal.report_mouse(mouse_at(MouseAction::Press(Button::Left), 1, 2)));
        assert!(terminal.mouse_held());
        assert!(!terminal.report_mouse(mouse_at(MouseAction::Move(None), 1, 2)));
        assert!(terminal.report_mouse(mouse_at(MouseAction::Move(None), 1, 3)));
        assert!(terminal.report_mouse(mouse_at(MouseAction::Release(Button::Left), 1, 3)));
        assert!(!terminal.mouse_held());
        assert!(terminal.report_mouse(mouse_at(MouseAction::Press(Button::WheelUp), 1, 3)));
        let text = mouse_read(&mut terminal);
        assert!(
            text.iter()
                .any(|t| t == "^[[<0;3;2M^[[<32;4;2M^[[<0;4;2m^[[<64;4;2M"),
            "{text:?}"
        );
        // The program turned the mode off: the mouse is the terminal's again.
        assert!(!terminal.mouse_mode().reports());
        assert!(!terminal.report_mouse(mouse_at(MouseAction::Press(Button::Left), 0, 0)));
    }

    /// 1000 without an encoding: the legacy bytes, a release as button 3,
    /// no motion, the wheel down as 65.
    #[cfg(unix)]
    #[test]
    fn reports_clicks_in_the_legacy_bytes() {
        use crate::mouse::{Button, Encoding, MouseAction, Tracking};
        let mut terminal = mouse_program("\\033[?1000h", 18);
        let mode = terminal.mouse_mode();
        assert_eq!(mode.tracking, Tracking::Click);
        assert_eq!(mode.encoding, Encoding::Legacy);
        assert!(terminal.report_mouse(mouse_at(MouseAction::Press(Button::Left), 1, 2)));
        assert!(!terminal.report_mouse(mouse_at(MouseAction::Move(None), 1, 5)));
        assert!(terminal.report_mouse(mouse_at(MouseAction::Release(Button::Left), 1, 2)));
        assert!(terminal.report_mouse(mouse_at(MouseAction::Press(Button::WheelDown), 1, 2)));
        let text = mouse_read(&mut terminal);
        assert!(
            text.iter().any(|t| t == "^[[M #\"^[[M##\"^[[Ma#\""),
            "{text:?}"
        );
    }

    /// A shell's output read for links: a path relative to the folder it
    /// moved to (read back from the platform), wrapped over two rows, and
    /// an OSC 8 hyperlink round a word.
    #[cfg(target_os = "linux")]
    #[test]
    fn links_in_a_shells_output() {
        use crate::links::{grid_links, Kind, Resolver, Target};
        let dir = tempfile::tempdir().expect("a folder");
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("sub/src")).unwrap();
        std::fs::write(root.join("sub/src/main.rs"), "fn main() {}\n").unwrap();
        let profile = Profile::new(
            "probe",
            "/bin/sh",
            vec![
                "-c".into(),
                "cd sub; printf 'error: x\\r\\n   --> src/main.rs:1:4\\r\\n'; \
                 printf '\\033]8;;https://example.org/\\033\\\\docs\\033]8;;\\033\\\\ end\\r\\n'; \
                 sleep 5"
                    .into(),
            ],
        );
        let size = Size {
            cols: 16,
            rows: 6,
            cell_width: 8,
            cell_height: 16,
        };
        let mut terminal = Terminal::spawn(
            &profile,
            Some(&root),
            size,
            100,
            CursorShape::Block,
            Arc::new(|| {}),
        )
        .expect("spawn");
        let snap = wait_for(&mut terminal, |s| {
            (0..s.rows).any(|r| s.row_text(r) == "docs end")
        });
        assert_eq!(terminal.current_dir(), Some(root.join("sub")));
        let bases = vec![terminal.current_dir().unwrap(), root.clone()];
        let resolver = Resolver {
            bases: &bases,
            home: None,
            is_file: &Resolver::disk,
        };
        let links = grid_links(&snap, &resolver);
        let text: Vec<String> = (0..snap.rows).map(|r| snap.row_text(r)).collect();
        assert_eq!(links.len(), 2, "{text:?} {links:?}");
        // "   --> src/main." | "rs:1:4" on 16 columns.
        assert_eq!(links[0].spans, vec![(1, 7..16), (2, 0..6)], "{text:?}");
        assert_eq!(
            links[0].target,
            Target::File {
                path: root.join("sub/src/main.rs"),
                position: Some((1, 4)),
            }
        );
        assert_eq!(links[0].kind, Kind::Underlined);
        assert_eq!(links[1].spans, vec![(3, 0..4)]);
        assert_eq!(links[1].target, Target::Url("https://example.org/".into()));
    }

    /// A path wrapped over rows whose first ones have gone above the view:
    /// the snapshot carries them, so the rest on screen is still a link.
    #[cfg(unix)]
    #[test]
    fn a_link_cut_by_the_views_top() {
        use crate::links::{grid_links, Resolver, Target};
        let dir = tempfile::tempdir().expect("a folder");
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("sub/src/main.rs");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let line = format!("x {}:1:4", file.display());
        let profile = Profile::new(
            "probe",
            "/bin/sh",
            vec![
                "-c".into(),
                format!("printf '%s\\r\\nend\\r\\n' '{line}'; sleep 5"),
            ],
        );
        // Three rows: the path's last row, "end", and the empty last one.
        let size = Size {
            cols: 16,
            rows: 3,
            cell_width: 8,
            cell_height: 16,
        };
        let mut terminal = Terminal::spawn(
            &profile,
            Some(&root),
            size,
            100,
            CursorShape::Block,
            Arc::new(|| {}),
        )
        .expect("spawn");
        let snap = wait_for(&mut terminal, |s| {
            (0..s.rows).any(|r| s.row_text(r) == "end")
        });
        assert!(line.chars().count() > 32, "{line}");
        assert!(!snap.lead.is_empty() && snap.lead.len() % 16 == 0);
        let lead: String = snap.lead.iter().map(|c| c.c).collect();
        assert!(line.starts_with(&lead), "{lead:?}");
        let bases = vec![root.clone()];
        let resolver = Resolver {
            bases: &bases,
            home: None,
            is_file: &Resolver::disk,
        };
        let links = grid_links(&snap, &resolver);
        assert_eq!(links.len(), 1, "{links:?}");
        assert_eq!(links[0].spans[0].0, 0);
        assert_eq!(
            links[0].target,
            Target::File {
                path: file.clone(),
                position: Some((1, 4)),
            }
        );
    }

    /// A debug adapter's `runInTerminal`: a program with its own
    /// environment, its pid known.
    #[cfg(unix)]
    #[test]
    fn a_command_with_its_environment_and_pid() {
        let profile = Profile::new(
            "probe",
            "/bin/sh",
            vec!["-c".into(), "echo \"weep-$WEEP_RIT_PROBE\"; sleep 5".into()],
        );
        let size = Size {
            cols: 80,
            rows: 24,
            cell_width: 8,
            cell_height: 16,
        };
        let mut terminal = Terminal::spawn_with_env(
            &profile,
            None,
            &[("WEEP_RIT_PROBE".into(), "42".into())],
            size,
            100,
            CursorShape::Block,
            Arc::new(|| {}),
        )
        .expect("spawn");
        let pid = terminal.pid().expect("a pid");
        assert!(pid > 0);
        let snap = wait_for(&mut terminal, |s| {
            (0..s.rows).any(|r| s.row_text(r).contains("weep-42"))
        });
        assert!(
            (0..snap.rows).any(|r| snap.row_text(r).contains("weep-42")),
            "{:?}",
            (0..snap.rows).map(|r| snap.row_text(r)).collect::<Vec<_>>()
        );
        // The pid is the program's.
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success());
        assert!(alive);
    }

    #[test]
    fn echoes_through_a_shell() {
        let Some(profile) = shell() else {
            eprintln!("no shell on this machine; skipping");
            return;
        };
        let size = Size {
            cols: 80,
            rows: 24,
            cell_width: 8,
            cell_height: 16,
        };
        let mut terminal = Terminal::spawn(
            &profile,
            None,
            size,
            1000,
            CursorShape::Block,
            Arc::new(|| {}),
        )
        .expect("spawn");
        terminal.write(b"echo weep-probe-7\r".as_slice());
        let snap = wait_for(&mut terminal, |s| {
            (0..s.rows).any(|r| {
                let text = s.row_text(r);
                text.contains("weep-probe-7") && !text.contains("echo")
            })
        });
        assert!(
            (0..snap.rows).any(|r| {
                let text = snap.row_text(r);
                text.contains("weep-probe-7") && !text.contains("echo")
            }),
            "the shell did not echo: {:?}",
            (0..snap.rows).map(|r| snap.row_text(r)).collect::<Vec<_>>()
        );
        assert_eq!(snap.cols, 80);
        assert_eq!(snap.rows, 24);
        assert!(snap.cursor.is_some());

        terminal.select_all();
        assert!(terminal.selection_text().unwrap().contains("weep-probe-7"));
        terminal.clear_selection();
        assert!(!terminal.has_selection());

        terminal.write(b"exit\r".as_slice());
        let start = std::time::Instant::now();
        while terminal.exited.is_none() && start.elapsed() < std::time::Duration::from_secs(20) {
            terminal.pump();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(terminal.exited.is_some(), "the shell did not exit");
    }

    /// The find bar against a real shell: matches in the scrollback, the
    /// view scrolled to them, and kept as more output arrives.
    #[cfg(unix)]
    #[test]
    fn searches_a_shells_scrollback() {
        let Some(profile) = shell() else {
            eprintln!("no shell on this machine; skipping");
            return;
        };
        let size = Size {
            cols: 60,
            rows: 10,
            cell_width: 8,
            cell_height: 16,
        };
        let mut terminal = Terminal::spawn(
            &profile,
            None,
            size,
            1000,
            CursorShape::Block,
            Arc::new(|| {}),
        )
        .expect("spawn");
        // The marker is split in the command so only the output matches.
        terminal.write(b"for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30; do echo \"weep-\"\"hit-$i\"; done; echo weep-''done\r".as_slice());
        let snap = wait_for(&mut terminal, |s| {
            (0..s.rows).any(|r| s.row_text(r) == "weep-done")
        });
        assert!(snap.history > 0, "the output did not scroll");

        terminal
            .search("WEEP-HIT-", SearchOptions::default())
            .expect("a query");
        let status = terminal.search_status().unwrap();
        assert_eq!(status.count, 30);
        // The oldest is current: the view scrolls up to it, and paints it.
        assert_eq!(status.current, Some(0));
        let snap = terminal.snapshot();
        assert!(snap.display_offset > 0);
        let current = snap.matches.iter().find(|m| m.current).expect("in view");
        assert_eq!(snap.row_text(current.row), "weep-hit-1");
        assert_eq!(current.cols, 0..9);

        // Back round to the newest.
        terminal.search_step(false);
        assert_eq!(terminal.search_status().unwrap().current, Some(29));
        let snap = terminal.snapshot();
        let current = snap.matches.iter().find(|m| m.current).expect("in view");
        assert!(snap.row_text(current.row).starts_with("weep-hit-30"));

        // Escape leaves the current match selected.
        terminal.close_search_selecting();
        assert_eq!(terminal.search_status(), None);
        assert_eq!(terminal.selection_text().as_deref(), Some("weep-hit-"));
        terminal.clear_selection();
        terminal
            .search("WEEP-HIT-", SearchOptions::default())
            .expect("a query");

        // Whole words and case: none of these.
        terminal
            .search(
                "WEEP-HIT-",
                SearchOptions {
                    case_sensitive: true,
                    ..SearchOptions::default()
                },
            )
            .unwrap();
        assert_eq!(terminal.search_status().unwrap().count, 0);
        terminal
            .search(
                "weep-hit-1",
                SearchOptions {
                    whole_word: true,
                    ..SearchOptions::default()
                },
            )
            .unwrap();
        assert_eq!(terminal.search_status().unwrap().count, 1);
        assert!(terminal
            .search(
                "[",
                SearchOptions {
                    regex: true,
                    ..SearchOptions::default()
                }
            )
            .is_err());
        assert_eq!(terminal.search_status(), None);

        // More output: the count follows, the current match stays put.
        terminal
            .search(
                "weep-hit-1\\d",
                SearchOptions {
                    regex: true,
                    ..SearchOptions::default()
                },
            )
            .unwrap();
        assert_eq!(terminal.search_status().unwrap().count, 10);
        terminal.search_step(false);
        let before = terminal.search_status().unwrap().current;
        terminal.write(b"echo weep-hit-''10x\r".as_slice());
        // Pumping scans again.
        let start = std::time::Instant::now();
        while terminal.search_status().map(|s| s.count) != Some(11)
            && start.elapsed() < std::time::Duration::from_secs(20)
        {
            terminal.pump();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let after = terminal.search_status().unwrap();
        assert_eq!(after.count, 11);
        assert_eq!(after.current, before);

        terminal.clear_search();
        assert!(terminal.snapshot().matches.is_empty());
        terminal.write(b"exit\r".as_slice());
    }

    /// Pixel scrolling against a real shell: the part rows come from the
    /// scrollback, a click lands on the row painted under it, a match on a
    /// part row is painted on that row, a key goes back to the bottom.
    #[cfg(unix)]
    #[test]
    fn scrolls_by_pixels() {
        let Some(profile) = shell() else {
            eprintln!("no shell on this machine; skipping");
            return;
        };
        let size = Size {
            cols: 40,
            rows: 10,
            cell_width: 8,
            cell_height: 22,
        };
        let mut terminal = Terminal::spawn(
            &profile,
            None,
            size,
            1000,
            CursorShape::Block,
            Arc::new(|| {}),
        )
        .expect("spawn");
        // Ten rows of 22 and 18 px over, as Fleet's view has.
        terminal.set_view(22., 238.);
        terminal.write(b"seq 1 100; echo pix-''done\r".as_slice());
        let snap = wait_for(&mut terminal, |s| {
            (0..s.rows).any(|r| s.row_text(r) == "pix-done")
        });
        assert!(snap.history > 0);
        // At the bottom: one part row above the screen, cut by 4.
        assert_eq!((snap.above, snap.first_y), (1, -4.));
        assert_eq!(snap.rows, 11);

        // One notch of 30: a line and 8 px back, two rows over the screen.
        terminal.scroll_pixels(30.);
        let snap = terminal.snapshot();
        assert_eq!(snap.display_offset, 1);
        assert_eq!((snap.above, snap.first_y), (2, -18.));
        let texts: Vec<String> = (0..snap.rows).map(|r| snap.row_text(r)).collect();
        // The rows run on without a gap: consecutive numbers down the view.
        let numbers: Vec<u32> = texts.iter().filter_map(|t| t.parse().ok()).collect();
        assert!(numbers.len() >= 5, "{texts:?}");
        assert!(numbers.windows(2).all(|w| w[1] == w[0] + 1), "{texts:?}");

        // A press 2 px under the view's top is on the part row: the first
        // painted, a row above the screen's -1.
        let (row, col, _) = terminal.cell_at(1., 2., 8.);
        assert_eq!((row, col), (-2, 0));
        let (row1, _, _) = terminal.cell_at(1., 27., 8.);
        assert_eq!(row1, 0);
        terminal.selection_start(row, 0, false, SelectionKind::Simple);
        terminal.selection_update(row, 1, true);
        assert_eq!(terminal.selection_text().as_deref(), Some(&texts[0][..2]));
        let snap = terminal.snapshot();
        assert!(snap.cell(0, 0).unwrap().selected);
        assert!(!snap.cell(2, 0).unwrap().selected);
        terminal.clear_selection();

        // A match on the top part row is painted on it.
        let query = texts[0].clone();
        terminal.search(&query, SearchOptions::default()).unwrap();
        terminal.scroll_to_bottom();
        terminal.scroll_pixels(30.);
        let snap = terminal.snapshot();
        assert_eq!(snap.row_text(0), query);
        assert!(snap.matches.iter().any(|m| m.row == 0));
        for m in &snap.matches {
            assert!(snap.row_text(m.row).contains(&query), "{m:?}");
        }
        terminal.clear_search();

        // As far back as the scrollback goes: its first row on the view's top.
        terminal.scroll_pixels(1.0e6);
        let snap = terminal.snapshot();
        assert_eq!(snap.first_y, 0.);
        assert_eq!(snap.display_offset + snap.above, snap.history);
        // A key: back to the bottom.
        terminal.write(b"".as_slice());
        let snap = terminal.snapshot();
        assert_eq!((snap.display_offset, snap.first_y), (0, -4.));
        terminal.write(b"exit\r".as_slice());
    }

    #[test]
    fn resolves_colours() {
        let colors = term::color::Colors::default();
        assert_eq!(
            resolve(AnsiColor::Named(NamedColor::Red), &colors, true),
            Color::Ansi(1)
        );
        assert_eq!(
            resolve(AnsiColor::Named(NamedColor::BrightBlue), &colors, true),
            Color::Ansi(12)
        );
        assert_eq!(
            resolve(AnsiColor::Named(NamedColor::Foreground), &colors, true),
            Color::Foreground
        );
        assert_eq!(
            resolve(AnsiColor::Indexed(3), &colors, true),
            Color::Ansi(3)
        );
        assert_eq!(
            resolve(AnsiColor::Indexed(200), &colors, true),
            Color::Indexed(200)
        );
        assert_eq!(
            resolve(
                AnsiColor::Spec(alacritty_terminal::vte::ansi::Rgb { r: 1, g: 2, b: 3 }),
                &colors,
                false
            ),
            Color::Rgb(1, 2, 3)
        );
    }
}
