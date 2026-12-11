//! The Terminal tool (M5): one shell per tab in the bottom panel, painted
//! from `weep-terminal`'s grid at `terminal.fontSize` × `terminal.lineSpacing`
//! with the theme's `terminal.ansiColors.*` keys, and Fleet's actions on it
//! (`terminal/copy`, `terminal/paste`, `select-all-terminal`, `terminal/clear`).
//! `find` on a focused terminal opens the editor's find bar over it
//! (`FindBar::detached`): the query searches the screen and the scrollback
//! through `weep_terminal`, the matches are painted as the editor's are.
//! URLs and file paths on the grid are links (`weep_terminal::links`), shown
//! and opened as Fleet's terminal shows them: a URL or a relative path with
//! a line underlined in the text's colour, opened by a click; an absolute
//! path in `link`'s colour, opened by Ctrl+click; the link under the pointer
//! with Ctrl held in `link.hovered`'s form. The bell rings through the
//! platform's own (`terminal.bell`).
//! Batch 9 (`docs/probe-plan.md`) has not run against Fleet: the grid's
//! inset, the caret, the selection colour and the scroll-to-bottom button are
//! estimates, marked in `theme.rs::metrics`.

use crate::actions::{
    Find, GotoEverything, NextOccurrence, PrevOccurrence, SelectAllTerminal, TerminalClear,
    TerminalCopy, TerminalPaste,
};
use crate::assets::icon;
use crate::find::{FindBar, FindBarEvent};
use crate::settings::AppSettings;
use crate::skin::{self, Cell, Skin};
use crate::theme::{Metrics, Theme};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::StreamExt;
use gpui::{
    div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size, App, Bounds,
    ClipboardItem, ContentMask, Context, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, EventEmitter, FocusHandle, Focusable, Font, FontFeatures,
    FontStyle, FontWeight, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    KeyDownEvent, LayoutId, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, ScrollDelta, ScrollWheelEvent, ShapedLine, SharedString,
    StrikethroughStyle, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use weep_settings::CaretShape;
use weep_terminal::keys::{self, KeyModes};
use weep_terminal::links::{self, GridLink, Kind, Resolver, Target};
use weep_terminal::mouse::{self, Button, MouseAction};
use weep_terminal::{
    Color, Cover, CursorShape, Profile, SearchOptions, SelectionKind, Size, Snapshot, Terminal,
};

/// Escape is the terminal's own key: it goes to the shell or the program
/// running in it, and to the editor only as `terminal.enableFocusEditorOnEsc`
/// says (`TerminalView::key_down`). Without this the keymap's Escape for
/// `focus-editor`, bound in the whole workspace and tried before the
/// terminal's key handler, took the focus to the editor, so vim and less
/// never saw an Escape and the keys typed next went into the file.
/// The find bar the terminal hosts keeps its Escape: its field's context is
/// deeper.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([gpui::KeyBinding::new(
        "escape",
        gpui::NoAction,
        Some("Terminal"),
    )]);
}

#[derive(Clone, Debug)]
pub enum TerminalEvent {
    /// The shell ended: the tab closes.
    Exited,
    /// Esc with `terminal.enableFocusEditorOnEsc`: the editor takes the focus.
    FocusEditor,
    /// A right click, at this window position: the workspace opens the menu.
    ContextMenu(Point<Pixels>),
    /// A link clicked: a URL for the desktop, a file for the editor.
    OpenLink(Target),
}

pub struct TerminalView {
    terminal: Option<Terminal>,
    /// Why there is no shell, when the spawn failed.
    error: Option<String>,
    profile: Profile,
    focus_handle: FocusHandle,
    /// The grid's origin and cell size at the last paint, for the mouse.
    origin: Point<Pixels>,
    cell: (Pixels, Pixels),
    /// The pixels a line of the wheel scrolls (`TERMINAL_WHEEL_LINE_PX`);
    /// 0 in the tui skin, which scrolls whole rows.
    wheel_px: f32,
    dragging: bool,
    /// The display is scrolled back.
    scrolled_back: bool,
    /// Output arrived while scrolled back: the scroll-to-bottom button shows
    /// (estimate: Fleet showed none while scrolled back and idle).
    fresh_output: bool,
    was_focused: bool,
    /// The options last given to the shell, to notice a settings change.
    options: (usize, CursorShape),
    /// The shell's exit is reported once.
    exit_reported: bool,
    /// The find bar (`find` while the terminal has the focus).
    find: Entity<FindBar>,
    /// The caret's blink: Fleet's terminal caret shows and hides every
    /// `CARET_BLINK_MS` with the shell idle (M10 editor forms, frames of
    /// `terminal-linux`: 3 to 4 frames 125 ms apart on, as many off).
    caret_on: bool,
    blink_epoch: u64,
    blink_task: Option<gpui::Task<()>>,
    /// The folder the shell started in: relative paths resolve against the
    /// shell's current folder where the platform tells it, then this.
    cwd: PathBuf,
    /// The links on the grid last painted, and the text they were read from
    /// (read again only when it changes).
    links: Rc<Vec<GridLink>>,
    links_key: String,
    /// The snapshot cell under the pointer while Ctrl (Cmd) is held: the
    /// link there takes `link.hovered`'s form.
    hover_cell: Option<(usize, usize)>,
    /// The pointer is on an underlined link, which a plain click opens.
    on_underlined: bool,
    /// The underlined link a plain press went down on: a release without a
    /// drag opens it.
    pressed_link: Option<Target>,
    /// The window it was last drawn in, for the bell.
    window: Option<gpui::AnyWindowHandle>,
    last_bell: Option<Instant>,
    /// The terminal's own zoom of its text (`zoom.rs`), 1 for none.
    zoom: f32,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl TerminalView {
    /// Its own zoom of the text (`zoom.rs`), drawn from the next frame.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        if self.zoom != zoom {
            self.zoom = zoom;
            cx.notify();
        }
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The caret the settings ask for: `terminal.caretShape`, else the editor's.
fn caret_shape(settings: &weep_settings::Settings) -> CursorShape {
    match settings
        .terminal_caret_shape()
        .unwrap_or_else(|| settings.editor_caret_shape())
    {
        CaretShape::Line => CursorShape::Beam,
        CaretShape::Block => CursorShape::Block,
        CaretShape::Underline => CursorShape::Underline,
        CaretShape::Outline => CursorShape::HollowBlock,
        CaretShape::Thin => CursorShape::Beam,
    }
}

impl TerminalView {
    pub fn new(profile: Profile, cwd: PathBuf, cx: &mut Context<Self>) -> Self {
        Self::with_env(profile, cwd, &[], cx)
    }

    /// A terminal running `profile`'s program with `env` over the app's
    /// environment (M8: a debug adapter's `runInTerminal`).
    pub fn with_env(
        profile: Profile,
        cwd: PathBuf,
        env: &[(String, String)],
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = &cx.global::<AppSettings>().settings;
        let options = (settings.terminal_line_capacity(), caret_shape(settings));
        let (tx, rx) = unbounded::<()>();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = tx.unbounded_send(());
        });
        // A first size before the element has measured anything; the first
        // frame resizes it to the island.
        let size = Size {
            cols: 80,
            rows: 24,
            cell_width: 8,
            cell_height: 22,
        };
        let (terminal, error) = match Terminal::spawn_with_env(
            &profile,
            Some(&cwd),
            env,
            size,
            options.0,
            options.1,
            wake,
        ) {
            Ok(t) => (Some(t), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        if let Some(e) = &error {
            eprintln!("weep: terminal: {e}");
        }
        let find = cx.new(FindBar::detached);
        cx.subscribe(&find, Self::on_find_event).detach();
        let view = TerminalView {
            cwd: cwd.clone(),
            links: Rc::default(),
            links_key: String::new(),
            hover_cell: None,
            on_underlined: false,
            pressed_link: None,
            window: None,
            last_bell: None,
            zoom: 1.,
            terminal,
            error,
            profile,
            focus_handle: cx.focus_handle(),
            origin: point(px(0.), px(0.)),
            cell: (px(8.), px(22.)),
            wheel_px: 0.,
            dragging: false,
            scrolled_back: false,
            fresh_output: false,
            was_focused: false,
            options,
            exit_reported: false,
            find,
            caret_on: true,
            blink_epoch: 0,
            blink_task: None,
        };
        view.listen(rx, cx);
        let mut view = view;
        view.restart_blink(cx);
        view
    }

    /// Shows the caret and blinks it from now (a key restarts it), as the
    /// editor's does with `editor.caretBlinkingEnabled`.
    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_on = true;
        self.blink_epoch += 1;
        if !cx
            .global::<AppSettings>()
            .settings
            .editor_caret_blinking_enabled()
        {
            self.blink_task = None;
            return;
        }
        let epoch = self.blink_epoch;
        self.blink_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(
                    crate::theme::metrics::CARET_BLINK_MS,
                ))
                .await;
            let go_on = this.update(cx, |this, cx| {
                if this.blink_epoch != epoch {
                    return false;
                }
                this.caret_on = !this.caret_on;
                cx.notify();
                true
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
        }));
    }

    /// Redraws whenever Alacritty's thread has something new.
    fn listen(&self, mut rx: UnboundedReceiver<()>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                if this.update(cx, |view, cx| view.pump(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.as_mut() else {
            return;
        };
        let changed = terminal.pump();
        if terminal.take_output() && self.scrolled_back {
            self.fresh_output = true;
        }
        if let Some(text) = terminal.take_clipboard() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        let bells = terminal.take_bells();
        let searching = terminal.search_status().is_some();
        let exited = terminal.exited.is_some();
        if bells > 0 {
            self.ring(cx);
        }
        if changed {
            // The grid moved under the search: the counter follows.
            if searching {
                self.report_search(None, cx);
            }
            cx.notify();
        }
        if exited && !self.exit_reported {
            self.exit_reported = true;
            cx.emit(TerminalEvent::Exited);
        }
    }

    /// `terminal.bell`: the platform's bell (gpui's `play_system_bell`:
    /// NSBeep on macOS, MessageBeep on Windows, the X server's bell or the
    /// Wayland compositor's `xdg_system_bell`), at most one in
    /// [`BELL_INTERVAL`] however many the program rings. Fleet drew nothing
    /// for a bell on Linux (terminal-port lane); its sound was not heard.
    fn ring(&mut self, cx: &mut Context<Self>) {
        if !cx.global::<AppSettings>().settings.terminal_bell() {
            return;
        }
        let now = Instant::now();
        if self
            .last_bell
            .is_some_and(|at| now.duration_since(at) < BELL_INTERVAL)
        {
            return;
        }
        self.last_bell = Some(now);
        let Some(handle) = self.window.or_else(|| cx.active_window()) else {
            return;
        };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.play_system_bell());
        });
    }

    /// Reads the grid's links again when its text changed. Relative paths
    /// try the shell's current folder, then the one it started in.
    fn refresh_links(&mut self, snapshot: &Snapshot) {
        let mut key = String::with_capacity(snapshot.cells.len() + snapshot.rows);
        for (row, cells) in snapshot.cells.chunks(snapshot.cols.max(1)).enumerate() {
            key.extend(cells.iter().map(|c| c.c));
            key.push(if snapshot.wrapped.get(row) == Some(&true) {
                '\u{1}'
            } else {
                '\n'
            });
        }
        key.extend(snapshot.hyperlinks.iter().flat_map(|h| h.chars()));
        if key == self.links_key {
            return;
        }
        self.links_key = key;
        let Some(terminal) = self.terminal.as_ref() else {
            return;
        };
        let mut bases = Vec::new();
        bases.extend(terminal.current_dir().map(|dir| self.spelled(dir)));
        if !bases.contains(&self.cwd) {
            bases.push(self.cwd.clone());
        }
        let home = links::home_dir();
        let resolver = Resolver {
            bases: &bases,
            home: home.as_deref(),
            is_file: &Resolver::disk,
        };
        self.links = Rc::new(links::grid_links(snapshot, &resolver));
    }

    /// The shell's folder as the workspace spells it: the platform tells
    /// the canonical path, which under the starting folder is rewritten
    /// onto its spelling, so a file opens in its tab, not in a second one.
    fn spelled(&self, dir: PathBuf) -> PathBuf {
        match self.cwd.canonicalize() {
            Ok(root) => match dir.strip_prefix(&root) {
                Ok(rest) => self.cwd.join(rest),
                Err(_) => dir,
            },
            Err(_) => dir,
        }
    }

    /// The snapshot's cell under a window position (its rows count the
    /// scrollback rows shown above the screen), when it is on the grid.
    fn snapshot_cell(&self, position: Point<Pixels>) -> Option<(usize, usize)> {
        let terminal = self.terminal.as_ref()?;
        let (row, col, _) = self.cell_at(position);
        let above = if self.wheel_px == 0. {
            0
        } else {
            terminal.placement().above as i32
        };
        let row = usize::try_from(row + above).ok()?;
        Some((row, col))
    }

    /// The link on a snapshot cell.
    fn link_at(&self, cell: Option<(usize, usize)>) -> Option<&GridLink> {
        let (row, col) = cell?;
        self.links.iter().find(|link| link.contains(row, col))
    }

    /// Ctrl (Cmd on macOS) while the mouse is WEEP's: a program that asked
    /// for the mouse reads Ctrl+click itself (Fleet reported it).
    fn link_gesture(&self, modifiers: &gpui::Modifiers) -> bool {
        modifiers.secondary() && !self.reporting(modifiers)
    }

    /// Follows the pointer (`None` off the grid) and the modifiers: the cell
    /// under it while Ctrl is held, for `link.hovered`.
    fn hover(
        &mut self,
        position: Option<Point<Pixels>>,
        modifiers: &gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        let under = position
            .filter(|_| !self.dragging && !self.reporting(modifiers))
            .and_then(|p| self.snapshot_cell(p));
        let on_underlined = self
            .link_at(under)
            .is_some_and(|l| l.kind == Kind::Underlined);
        if on_underlined != self.on_underlined {
            self.on_underlined = on_underlined;
            cx.notify();
        }
        let cell = under.filter(|_| self.link_gesture(modifiers));
        if cell == self.hover_cell {
            return;
        }
        let before = self.link_at(self.hover_cell).cloned();
        self.hover_cell = cell;
        if before.as_ref() != self.link_at(cell) {
            cx.notify();
        }
    }

    fn modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = hovered.then(|| window.mouse_position());
        self.hover(position, &event.modifiers, cx);
    }

    /// The tab's title: "Terminal", every tab alike (batch 9); the profile
    /// and the folder are the tab's tooltip.
    pub fn title(&self) -> SharedString {
        "Terminal".into()
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The program's process id, once it started.
    pub fn pid(&self) -> Option<u32> {
        self.terminal.as_ref().and_then(Terminal::pid)
    }

    /// Why the program did not start.
    pub fn spawn_error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn snapshot(&self) -> Option<Snapshot> {
        self.terminal.as_ref().map(Terminal::snapshot)
    }

    /// The element laid the grid out: the shell follows the island's size,
    /// and the rows' room (`view` px, 0 for whole rows) places them.
    #[allow(clippy::too_many_arguments)]
    fn laid_out(
        &mut self,
        bounds: Bounds<Pixels>,
        origin: Point<Pixels>,
        cell: (Pixels, Pixels),
        cols: usize,
        rows: usize,
        view: f32,
        cx: &mut Context<Self>,
    ) {
        self.origin = origin;
        self.cell = cell;
        // Fleet's bar lies over the grid's top-right corner (the tui
        // skin's is under the grid): a step keeps the match clear of it.
        let fleet_bar = Skin::current(cx) != Skin::Tui && self.find.read(cx).is_open();
        let cover = if fleet_bar {
            find_bar_cover(bounds, origin, cell, cx.global::<Metrics>())
        } else {
            Cover::default()
        };
        let settings = &cx.global::<AppSettings>().settings;
        let options = (settings.terminal_line_capacity(), caret_shape(settings));
        if let Some(terminal) = self.terminal.as_mut() {
            if options != self.options {
                self.options = options;
                terminal.set_options(options.0, options.1);
            }
            terminal.set_search_cover(cover);
            // Fleet's skin scrolls by pixels in the view's height; the tui
            // skin stays on whole rows (`view` 0).
            let line = if view > 0. { f32::from(cell.1) } else { 0. };
            terminal.set_view(line, view);
            terminal.resize(Size {
                cols: cols.max(2),
                rows: rows.max(1),
                cell_width: f32::from(cell.0).round().max(1.) as u16,
                cell_height: f32::from(cell.1).round().max(1.) as u16,
            });
        }
    }

    fn set_scrolled_back(&mut self, scrolled: bool, cx: &mut Context<Self>) {
        if self.scrolled_back != scrolled {
            self.scrolled_back = scrolled;
            if !scrolled {
                self.fresh_output = false;
            }
            cx.notify();
        }
    }

    /// A menu row scrolls as the key would.
    pub fn scroll_by_key(&mut self, key: &str, lines: bool, cx: &mut Context<Self>) {
        if self.scroll_key(key, lines) {
            cx.notify();
        }
    }

    /// Alt+Up and Alt+Down scroll a line, Shift+PageUp and Shift+PageDown a
    /// page (Fleet's terminal menu lists these four).
    fn scroll_key(&self, key: &str, lines: bool) -> bool {
        let Some(terminal) = &self.terminal else {
            return false;
        };
        match (key, lines) {
            ("up", true) => terminal.scroll_lines(1),
            ("down", true) => terminal.scroll_lines(-1),
            ("pageup", false) => terminal.scroll_page_up(),
            ("pagedown", false) => terminal.scroll_page_down(),
            _ => return false,
        }
        true
    }

    /// The cell under a window position (its row the screen's, negative
    /// for a scrollback row shown above it), and whether the point is in its
    /// right half.
    fn cell_at(&self, position: Point<Pixels>) -> (i32, usize, bool) {
        let Some(terminal) = &self.terminal else {
            return (0, 0, false);
        };
        let x = f32::from(position.x - self.origin.x);
        let y = f32::from(position.y - self.origin.y);
        if self.wheel_px == 0. {
            // The tui skin: whole rows from the grid's top.
            let row = (y / f32::from(self.cell.1)).max(0.) as i32;
            let (_, col, right) = terminal.cell_at(x, 0., f32::from(self.cell.0));
            return (row, col, right);
        }
        terminal.cell_at(x, y, f32::from(self.cell.0))
    }

    /// A program asked for the mouse and Shift is not held (Shift keeps the
    /// mouse WEEP's: a selection, the menu, the scrollback; xterm and
    /// Alacritty do the same).
    fn reporting(&self, modifiers: &gpui::Modifiers) -> bool {
        !modifiers.shift
            && self
                .terminal
                .as_ref()
                .is_some_and(|t| t.mouse_mode().reports())
    }

    /// Reports `action` at a window position, on the screen's nearest cell
    /// (a part row of the scrollback above the screen is its first row).
    fn report(
        &mut self,
        action: MouseAction,
        position: Point<Pixels>,
        modifiers: &gpui::Modifiers,
    ) {
        let (row, col, _) = self.cell_at(position);
        let Some(terminal) = self.terminal.as_mut() else {
            return;
        };
        let size = terminal.size();
        terminal.report_mouse(mouse::MouseEvent {
            action,
            row: (row.max(0) as usize).min(size.rows.saturating_sub(1)),
            col: col.min(size.cols.saturating_sub(1)),
            mods: keys::Modifiers {
                shift: modifiers.shift,
                control: modifiers.control,
                alt: modifiers.alt,
            },
        });
    }

    /// Wheel notches to a program that asked for the mouse: one report a
    /// notch at the pointer's cell (Fleet's, M10 leftovers).
    fn report_wheel(&mut self, event: &ScrollWheelEvent) {
        let notches = match event.delta {
            ScrollDelta::Lines(l) => l.y / gpui_wheel_lines(),
            ScrollDelta::Pixels(p) => f32::from(p.y) / f32::from(self.cell.1),
        };
        let n = if notches.abs() < 1. {
            notches.signum()
        } else {
            notches.round()
        } as i32;
        let button = if n > 0 {
            Button::WheelUp
        } else {
            Button::WheelDown
        };
        for _ in 0..n.unsigned_abs() {
            self.report(MouseAction::Press(button), event.position, &event.modifiers);
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_handle.is_focused(window) {
            window.focus(&self.focus_handle, cx);
        }
        self.pressed_link = None;
        if event.button == MouseButton::Left && !self.reporting(&event.modifiers) {
            let cell = self.snapshot_cell(event.position);
            if let Some(link) = self.link_at(cell) {
                // Ctrl+click opens any link; a plain click an underlined one,
                // on its release if the press did not become a drag.
                if self.link_gesture(&event.modifiers) {
                    cx.emit(TerminalEvent::OpenLink(link.target.clone()));
                    return;
                }
                if link.kind == Kind::Underlined && event.click_count == 1 && !event.modifiers.shift
                {
                    self.pressed_link = Some(link.target.clone());
                }
            }
        }
        if self.reporting(&event.modifiers) {
            // The program takes the left and middle presses; the right
            // button stays WEEP's menu, as Fleet's does with a mode on.
            if let Some(button) = report_button(event.button) {
                self.report(MouseAction::Press(button), event.position, &event.modifiers);
                return;
            }
        }
        match event.button {
            MouseButton::Left => {
                let Some(terminal) = &self.terminal else {
                    return;
                };
                let (row, col, right) = self.cell_at(event.position);
                let kind = match event.click_count {
                    1 => SelectionKind::Simple,
                    2 => SelectionKind::Word,
                    _ => SelectionKind::Line,
                };
                terminal.selection_start(row, col, right, kind);
                self.dragging = true;
                cx.notify();
            }
            MouseButton::Right => cx.emit(TerminalEvent::ContextMenu(event.position)),
            _ => {}
        }
    }

    /// `hovered`: the pointer is over the grid; motion with no reported
    /// button down is reported only there.
    fn mouse_move(&mut self, event: &MouseMoveEvent, hovered: bool, cx: &mut Context<Self>) {
        self.hover(hovered.then_some(event.position), &event.modifiers, cx);
        if !self.dragging {
            let held = self.terminal.as_ref().is_some_and(Terminal::mouse_held);
            // A reported press's drag goes to the program wherever the
            // pointer goes (on the nearest cell), Shift or not.
            if held || (hovered && self.reporting(&event.modifiers)) {
                self.report(MouseAction::Move(None), event.position, &event.modifiers);
            }
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if let Some(terminal) = &self.terminal {
            let (row, col, right) = self.cell_at(event.position);
            terminal.selection_update(row, col, right);
            cx.notify();
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.dragging {
            // Sent only when its press was reported.
            if let Some(button) = report_button(event.button) {
                self.report(
                    MouseAction::Release(button),
                    event.position,
                    &event.modifiers,
                );
            }
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        self.dragging = false;
        // A click on an underlined link, not a drag: it opens.
        if let Some(target) = self.pressed_link.take() {
            let moved = self.terminal.as_ref().is_some_and(Terminal::has_selection);
            if !moved {
                if let Some(terminal) = &self.terminal {
                    terminal.clear_selection();
                }
                cx.emit(TerminalEvent::OpenLink(target));
                cx.notify();
                return;
            }
        }
        let copy = cx
            .global::<AppSettings>()
            .settings
            .terminal_copy_on_selection();
        if let Some(terminal) = &self.terminal {
            if copy {
                if let Some(text) = terminal.selection_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            if !terminal.has_selection() {
                terminal.clear_selection();
            }
        }
        cx.notify();
    }

    /// Whether the wheel counts in notches here (reports to a program, the
    /// alternate screen, whole rows) and not in the scrollback's pixels.
    fn wheel_in_notches(&self) -> bool {
        self.wheel_px == 0.
            || self
                .terminal
                .as_ref()
                .is_some_and(|t| t.modes().alt_screen || t.mouse_mode().reports())
    }

    fn scroll_wheel(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.reporting(&event.modifiers) {
            self.report_wheel(event);
            return;
        }
        let Some(terminal) = &self.terminal else {
            return;
        };
        if self.wheel_px > 0. {
            self.scroll_wheel_pixels(event, cx);
            return;
        }
        let lines = match event.delta {
            ScrollDelta::Lines(l) => l.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / f32::from(self.cell.1),
        };
        let lines = if lines.abs() < 1. {
            lines.signum()
        } else {
            lines.round()
        } as i32;
        if lines == 0 {
            return;
        }
        let modes = terminal.modes();
        if modes.alt_screen && modes.alternate_scroll && !event.modifiers.shift {
            // A full-screen program without a mouse mode gets the wheel as
            // arrow keys (1007) as the cursor-key mode spells them, as xterm
            // sends it.
            terminal.write(mouse::alternate_scroll(lines, modes.app_cursor));
        } else {
            terminal.scroll_lines(lines);
        }
        cx.notify();
    }

    /// Fleet's wheel: `TERMINAL_WHEEL_LINE_PX` a line gpui reports (30 px a
    /// notch on Linux), the view stopping between rows. A full-screen
    /// program that did not ask for the mouse (or with Shift held) gets
    /// nothing (Fleet sends `less` no arrows; M10 leftovers); one that asked
    /// had its reports in `scroll_wheel`.
    fn scroll_wheel_pixels(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else {
            return;
        };
        if terminal.modes().alt_screen {
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Lines(l) => l.y * self.wheel_px,
            ScrollDelta::Pixels(p) => f32::from(p.y),
        };
        if delta != 0. {
            terminal.scroll_pixels(delta);
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.restart_blink(cx);
        let Some(terminal) = &self.terminal else {
            return;
        };
        let ks = &event.keystroke;
        let settings = &cx.global::<AppSettings>().settings;
        let modes = terminal.modes();
        let plain = !ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.platform;
        if ks.key == "escape"
            && plain
            && settings.terminal_focus_editor_on_esc()
            && (!modes.alt_screen || settings.terminal_focus_panels_in_apps())
        {
            cx.emit(TerminalEvent::FocusEditor);
            cx.stop_propagation();
            return;
        }
        if !modes.alt_screen {
            let page = ks.modifiers.shift && plain;
            let line = ks.modifiers.alt && !ks.modifiers.control && !ks.modifiers.shift;
            if (page || line) && self.scroll_key(&ks.key, line) {
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        let mods = keys::Modifiers {
            shift: ks.modifiers.shift,
            control: ks.modifiers.control,
            alt: ks.modifiers.alt,
        };
        let key_modes = KeyModes {
            app_cursor: modes.app_cursor,
            alt_is_meta: !cfg!(target_os = "macos") || settings.terminal_use_mac_option_as_meta(),
        };
        if let Some(bytes) = keys::encode(&ks.key, ks.key_char.as_deref(), mods, key_modes) {
            terminal.clear_selection();
            terminal.write(bytes);
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// `terminal.clearTerminalOnCmdK`: the Goto chord clears the terminal instead.
    fn goto_everything(&mut self, _: &GotoEverything, window: &mut Window, cx: &mut Context<Self>) {
        if cx
            .global::<AppSettings>()
            .settings
            .terminal_clear_on_cmd_k()
        {
            self.clear(&TerminalClear, window, cx);
        } else {
            cx.propagate();
        }
    }

    pub fn clear(&mut self, _: &TerminalClear, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(terminal) = self.terminal.as_mut() {
            terminal.clear();
            if terminal.search_status().is_some() {
                self.report_search(None, cx);
            }
            cx.notify();
        }
    }

    pub fn copy(&mut self, _: &TerminalCopy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.terminal.as_ref().and_then(Terminal::selection_text) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub fn paste(&mut self, _: &TerminalPaste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if let Some(terminal) = &self.terminal {
            terminal.clear_selection();
            terminal.paste(&text);
            cx.notify();
        }
    }

    pub fn select_all(&mut self, _: &SelectAllTerminal, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(terminal) = &self.terminal {
            terminal.select_all();
            cx.notify();
        }
    }

    pub fn has_selection(&self) -> bool {
        self.terminal.as_ref().is_some_and(Terminal::has_selection)
    }

    /// `find`: the bar opens over the terminal, seeded with the selection
    /// when it is on one line and `editor.useSelectionForSearch` (the
    /// editor's setting; Fleet's terminal has none of its own).
    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        let use_selection = cx
            .global::<AppSettings>()
            .settings
            .editor_use_selection_for_search();
        let seed = self
            .terminal
            .as_ref()
            .and_then(Terminal::selection_text)
            .filter(|t| use_selection && !t.contains('\n'));
        self.find
            .update(cx, |bar, cx| bar.show_detached(seed, window, cx));
    }

    /// `next-occurrence` / `prev-occurrence` step through the bar's matches.
    fn next_occurrence(&mut self, _: &NextOccurrence, _: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |bar, cx| bar.next(cx));
    }

    fn prev_occurrence(&mut self, _: &PrevOccurrence, _: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |bar, cx| bar.prev(cx));
    }

    fn on_find_event(&mut self, _: Entity<FindBar>, event: &FindBarEvent, cx: &mut Context<Self>) {
        match event {
            FindBarEvent::Query {
                text,
                case_sensitive,
                whole_word,
                regex,
            } => {
                let options = SearchOptions {
                    case_sensitive: *case_sensitive,
                    whole_word: *whole_word,
                    regex: *regex,
                };
                let error = self
                    .terminal
                    .as_mut()
                    .and_then(|t| t.search(text, options).err());
                self.report_search(error, cx);
            }
            FindBarEvent::Step { forward } => {
                if let Some(terminal) = self.terminal.as_mut() {
                    terminal.search_step(*forward);
                }
                self.report_search(None, cx);
            }
            FindBarEvent::Closed => {
                // Fleet leaves the current match selected.
                if let Some(terminal) = self.terminal.as_mut() {
                    terminal.close_search_selecting();
                }
                // Escape or the close box: the shell takes the keys again.
                let handle = self.focus_handle.clone();
                cx.defer(move |cx| {
                    if let Some(window) = cx.active_window() {
                        let _ = window.update(cx, |_, window, cx| handle.focus(window, cx));
                    }
                });
                cx.notify();
            }
            FindBarEvent::Changed => cx.notify(),
        }
    }

    /// Tells the bar the counter after a search, a step or new output.
    fn report_search(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        let status = self.terminal.as_ref().and_then(Terminal::search_status);
        let (current, count) = status.map_or((None, 0), |s| (s.current, s.count));
        self.find
            .update(cx, |bar, cx| bar.set_tally(current, count, error, cx));
        cx.notify();
    }

    /// The rows the tui skin's bar takes under the grid (0 while closed),
    /// for the panel's frame to draw its rule.
    pub fn find_tui_rows(&self, cx: &App) -> usize {
        self.find.read(cx).tui_rows()
    }

    fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        if let Some(terminal) = &self.terminal {
            terminal.scroll_to_bottom();
            cx.notify();
        }
    }
}

/// Typed text reaches the shell through the platform's text input (IME and
/// dead keys included); the terminal has no text of its own to report.
impl gpui::EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Control characters come through `key_down`; a text input only brings
        // what a key would print.
        let text: String = new_text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return;
        }
        if let Some(terminal) = &self.terminal {
            terminal.clear_selection();
            terminal.write(text.into_bytes());
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        _new_text: &str,
        _new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let snapshot = self.snapshot()?;
        let cursor = snapshot.cursor?;
        Some(Bounds::new(
            point(
                self.origin.x + self.cell.0 * cursor.col as f32,
                self.origin.y + px(snapshot.first_y) + self.cell.1 * cursor.row as f32,
            ),
            size(self.cell.0, self.cell.1),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        self.window = Some(window.window_handle());
        let focused = self.focus_handle.is_focused(window);
        if focused != self.was_focused {
            self.was_focused = focused;
            if let Some(terminal) = &self.terminal {
                terminal.focus_changed(focused);
            }
        }
        let entity = cx.entity();
        let tui = (Skin::current(cx) == Skin::Tui).then(|| Cell::current(cx));
        // The tui skin's find bar is a command line under the grid, which
        // gives it its rows; Fleet's lies over the grid's top-right corner.
        let under = tui.map_or(px(0.), |cell| cell.rows(self.find.read(cx).tui_rows()));
        // The bar is beside the terminal's node, not in it: keys typed in
        // its field must not reach the shell. `find` and the occurrence
        // steps are caught here for both.
        div()
            .id("terminal-tool")
            .size_full()
            .relative()
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::next_occurrence))
            .on_action(cx.listener(Self::prev_occurrence))
            .child(self.render_terminal(tui, under, &theme, &m, entity, cx))
            .child(self.find.clone())
    }
}

impl TerminalView {
    fn render_terminal(
        &mut self,
        tui: Option<Cell>,
        under: Pixels,
        theme: &Theme,
        m: &Metrics,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = theme.clone();
        let m = *m;
        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::clear))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::goto_everything))
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .relative()
            .overflow_hidden()
            .pb(under)
            .child(TerminalElement { view: cx.entity() })
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .when(tui.is_none(), |d| d.p(px(m.terminal_pad_x)))
                        .text_color(theme.text_dangerous)
                        .child(format!("The shell could not start: {error}")),
                )
            })
            .when_some(
                tui.filter(|_| self.scrolled_back && self.fresh_output),
                |d, cell| {
                    // The tui skin's button: `[↓]` in whole cells at the
                    // grid's bottom right, filled.
                    let entity = entity.clone();
                    d.child(
                        div()
                            .id("scroll-to-bottom")
                            .absolute()
                            .right_0()
                            .bottom(under)
                            .w(cell.cols(3))
                            .h(px(cell.h))
                            .cursor_pointer()
                            .bg(theme.button_primary_bg)
                            .text_color(theme.button_primary_text)
                            .hover(|s| s.bg(theme.button_primary_bg_hovered))
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |view, cx| {
                                    view.scroll_to_bottom(cx);
                                    window.focus(&view.focus_handle, cx);
                                })
                            })
                            .child("[↓]"),
                    )
                },
            )
            .when(
                tui.is_none() && self.scrolled_back && self.fresh_output,
                |d| {
                    let size = px(m.scroll_to_bottom_size);
                    let [top, bottom] = theme.scroll_to_bottom;
                    let [top_h, bottom_h] = theme.scroll_to_bottom_hovered;
                    d.child(
                        div()
                            .id("scroll-to-bottom")
                            .absolute()
                            .right(px(m.scroll_to_bottom_margin))
                            .bottom(px(m.scroll_to_bottom_margin))
                            .size(size)
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(top, 0.),
                                linear_color_stop(bottom, 1.),
                            ))
                            .hover(move |s| {
                                s.bg(linear_gradient(
                                    180.,
                                    linear_color_stop(top_h, 0.),
                                    linear_color_stop(bottom_h, 1.),
                                ))
                            })
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |view, cx| {
                                    view.scroll_to_bottom(cx);
                                    window.focus(&view.focus_handle, cx);
                                })
                            })
                            .child(icon(
                                "expui/general/chevronDown",
                                m.icon_size,
                                theme.icon_primary,
                            )),
                    )
                },
            )
    }
}

/// One shaped run of a row: its first column and the shaped text.
struct RunLayout {
    col: usize,
    line: ShapedLine,
}

struct RowLayout {
    runs: Vec<RunLayout>,
    /// Background washes: column range and colour.
    backgrounds: Vec<(Range<usize>, Hsla)>,
}

pub struct Prepaint {
    hitbox: Hitbox,
    rows: Vec<RowLayout>,
    cursor: Option<(Bounds<Pixels>, CursorShape, Option<ShapedLine>)>,
    /// The find bar's matches: row, columns and colour.
    matches: Vec<(usize, Range<usize>, Hsla)>,
    origin: Point<Pixels>,
    cell: (Pixels, Pixels),
    /// The top of the rows' room: a part row above it is cut there.
    clip_top: Pixels,
    focused: bool,
    /// The tui skin: the terminal sits on the window's grid.
    tui: bool,
    /// The pointer is on a link a click would open: the pointing hand.
    on_link: bool,
}

/// Paints the grid: backgrounds, the selection, the text and the caret.
struct TerminalElement {
    view: Entity<TerminalView>,
}

impl IntoElement for TerminalElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

/// The lines gpui reports for one wheel notch: `SCROLL_LINES` (3) on
/// Linux and, from the system's default, on Windows; macOS reports a notch
/// as one line (estimate: not seen on the Mac).
fn gpui_wheel_lines() -> f32 {
    if cfg!(target_os = "macos") {
        1.
    } else {
        3.
    }
}

/// A cell's colour as the theme paints it.
fn resolve(color: Color, theme: &Theme, foreground: bool) -> Hsla {
    match color {
        Color::Foreground => theme.text_primary,
        Color::Background => theme.island_background,
        Color::Ansi(i) => {
            if foreground {
                theme.terminal_fg[(i as usize) % 16]
            } else {
                theme.terminal_bg[(i as usize) % 16]
            }
        }
        Color::Indexed(i) => {
            let (r, g, b) = weep_terminal::colors::indexed(i).unwrap_or((128, 128, 128));
            gpui::rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into()
        }
        Color::Rgb(r, g, b) => gpui::rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into(),
    }
}

/// The style a run of cells shares.
#[derive(Clone, Copy, PartialEq)]
struct RunStyle {
    color: Hsla,
    bold: bool,
    italic: bool,
    underline: bool,
    underline_color: Hsla,
    strikeout: bool,
}

/// The terminal's font: `terminal.fontFamily`, else the mono font; the
/// tui skin always takes the mono font, whose advance is the window's cell.
fn terminal_font(
    theme: &Theme,
    settings: &weep_settings::Settings,
    bold: bool,
    italic: bool,
    tui: bool,
) -> Font {
    let family: SharedString = settings
        .terminal_font_family()
        .filter(|_| !tui)
        .map(|f| f.to_string().into())
        .unwrap_or_else(|| theme.mono_font.clone());
    let weight = settings.terminal_font_weight();
    let tags: Vec<(String, u32)> = settings
        .terminal_font_features()
        .into_iter()
        .map(|t| (t, 1))
        .collect();
    Font {
        family,
        features: FontFeatures(Arc::new(tags)),
        fallbacks: None,
        weight: FontWeight(if bold {
            (weight + 300.).min(900.)
        } else {
            weight
        }),
        style: if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = gpui::relative(1.).into();
        style.size.height = gpui::relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let settings = cx.global::<AppSettings>().settings.clone();
        // The tui skin puts the terminal on the window's grid: the cell is
        // `skin::Cell` (the terminal's own size and spacing give way), with
        // no inset, as the panel's frame already sits a cell outside it.
        let grid = (Skin::current(cx) == Skin::Tui).then(|| Cell::current(cx));
        let tui = grid.is_some();
        let (font_size, line_height) = match grid {
            Some(cell) => (cell.font_size, cell.h),
            None => m.terminal_text_at(&settings, self.view.read(cx).zoom),
        };
        let font_size = px(font_size);
        let line_height = px(line_height);
        let plain = terminal_font(&theme, &settings, false, false, tui);
        let cell_width = window
            .text_system()
            .shape_line(
                "W".into(),
                font_size,
                &[TextRun {
                    len: 1,
                    font: plain.clone(),
                    color: theme.text_primary,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width
            .max(px(1.));
        let cell_width = grid.map_or(cell_width, |cell| px(cell.w));
        let (pad_x, pad_top, pad_bottom) = if tui {
            (0., 0., 0.)
        } else {
            (m.terminal_pad_x, m.terminal_pad_top, m.terminal_pad_bottom)
        };
        let origin = point(bounds.origin.x + px(pad_x), bounds.origin.y + px(pad_top));
        let inner_w = f32::from(bounds.size.width) - 2. * pad_x;
        let inner_h = f32::from(bounds.size.height) - pad_top - pad_bottom;
        // Fleet's skin: the rows' room runs to the view's bottom, where the
        // last row ends at the bottom of the scrollback (pixel scrolling).
        let view_h = if tui { 0. } else { inner_h };
        let cols = (inner_w / f32::from(cell_width)).floor().max(2.) as usize;
        let rows = (inner_h / f32::from(line_height)).floor().max(1.) as usize;
        let focused = self.view.read(cx).focus_handle.is_focused(window);
        self.view.update(cx, |view, cx| {
            view.wheel_px = if tui { 0. } else { m.terminal_wheel_line_px };
            view.laid_out(
                bounds,
                origin,
                (cell_width, line_height),
                cols,
                rows,
                view_h,
                cx,
            );
        });
        let Some(snapshot) = self.view.read(cx).snapshot() else {
            return Prepaint {
                hitbox,
                rows: Vec::new(),
                cursor: None,
                matches: Vec::new(),
                origin,
                cell: (cell_width, line_height),
                clip_top: origin.y,
                focused,
                tui,
                on_link: false,
            };
        };
        self.view.update(cx, |view, cx| {
            view.set_scrolled_back(snapshot.display_offset > 0, cx);
        });
        // The rows from the first painted, a part row cut at the top; the
        // mouse keeps the unshifted origin (`Terminal::cell_at` places it).
        let clip_top = origin.y;
        let origin = point(origin.x, origin.y + px(snapshot.first_y));
        let rows = snapshot.rows;

        let selection = if focused {
            theme.selection_focused
        } else {
            theme.selection
        };
        // The links, each cell's kind and whether it is the hovered link's.
        let (links, hovered) = self.view.update(cx, |view, _| {
            view.refresh_links(&snapshot);
            let hovered = view.link_at(view.hover_cell).cloned();
            (view.links.clone(), hovered)
        });
        let mut link_cells: Vec<Option<Kind>> = vec![None; snapshot.cells.len()];
        for link in links.iter() {
            for (row, cols) in &link.spans {
                for col in cols.clone() {
                    if let Some(c) = link_cells.get_mut(row * snapshot.cols + col) {
                        *c = Some(link.kind);
                    }
                }
            }
        }
        let mut rows_out = Vec::with_capacity(snapshot.rows);
        for row in 0..snapshot.rows.min(rows) {
            let text_end = (0..snapshot.cols)
                .rev()
                .find(|c| {
                    snapshot
                        .cell(row, *c)
                        .is_some_and(|cell| cell.c != ' ' || cell.flags.spacer)
                })
                .map(|c| c + 1)
                .unwrap_or(0);
            let mut runs: Vec<RunLayout> = Vec::new();
            let mut backgrounds: Vec<(Range<usize>, Hsla)> = Vec::new();
            let mut text = String::new();
            let mut run_col = 0;
            let mut style: Option<RunStyle> = None;
            let mut bg_run: Option<(usize, Hsla)> = None;
            for col in 0..snapshot.cols.min(cols) {
                let Some(cell) = snapshot.cell(row, col) else {
                    break;
                };
                // Backgrounds: a run per colour, the selection over them.
                let bg = if cell.selected && col < text_end {
                    Some(selection)
                } else if cell.bg != Color::Background {
                    Some(resolve(cell.bg, &theme, false))
                } else {
                    None
                };
                match (bg_run, bg) {
                    (Some((start, colour)), Some(b)) if colour == b => {
                        let _ = start;
                    }
                    (Some((start, colour)), other) => {
                        backgrounds.push((start..col, colour));
                        bg_run = other.map(|b| (col, b));
                    }
                    (None, Some(b)) => bg_run = Some((col, b)),
                    (None, None) => {}
                }
                // Text: a run per style; spacers and hidden cells draw nothing.
                let mut colour = resolve(cell.fg, &theme, true);
                if cell.flags.dim {
                    colour.a *= 0.6;
                }
                // Fleet's links: underlined in the text's colour, a path in
                // `link`'s; the hovered one with Ctrl as `link.hovered`.
                let kind = link_cells.get(row * snapshot.cols + col).copied().flatten();
                let on_hovered = hovered.as_ref().is_some_and(|l| l.contains(row, col));
                let (color, underline, underline_color) = match kind {
                    _ if on_hovered => (theme.link, true, theme.link_underline),
                    Some(Kind::Underlined) => (colour, true, colour),
                    Some(Kind::Path) => (theme.link, cell.flags.underline, theme.link),
                    None => (colour, cell.flags.underline, colour),
                };
                let cell_style = RunStyle {
                    color,
                    bold: cell.flags.bold,
                    italic: cell.flags.italic,
                    underline,
                    underline_color,
                    strikeout: cell.flags.strikeout,
                };
                let glyph = if cell.flags.spacer || cell.flags.hidden {
                    None
                } else {
                    Some(cell.c)
                };
                if style != Some(cell_style) || cell.flags.wide || glyph.is_none() {
                    shape_run(
                        &mut runs, &mut text, style, run_col, &theme, &settings, font_size, tui,
                        window,
                    );
                    style = Some(cell_style);
                    run_col = col;
                }
                match glyph {
                    Some(c) => text.push(c),
                    None => {
                        // The run ends here; the next glyph starts a new one.
                        shape_run(
                            &mut runs, &mut text, style, run_col, &theme, &settings, font_size,
                            tui, window,
                        );
                        style = None;
                    }
                }
                if cell.flags.wide {
                    shape_run(
                        &mut runs, &mut text, style, run_col, &theme, &settings, font_size, tui,
                        window,
                    );
                    style = None;
                }
            }
            shape_run(
                &mut runs, &mut text, style, run_col, &theme, &settings, font_size, tui, window,
            );
            if let Some((start, colour)) = bg_run {
                backgrounds.push((start..snapshot.cols.min(cols), colour));
            }
            rows_out.push(RowLayout { runs, backgrounds });
        }

        let caret_on = self.view.read(cx).caret_on;
        let cursor = snapshot
            .cursor
            .filter(|c| c.shape != CursorShape::Hidden && c.row < rows && c.col < cols)
            .filter(|_| caret_on)
            .map(|c| {
                let width = if c.wide { cell_width * 2. } else { cell_width };
                let cell_bounds = Bounds::new(
                    point(
                        origin.x + cell_width * c.col as f32,
                        origin.y + line_height * c.row as f32,
                    ),
                    size(width, line_height),
                );
                // A block caret shows its character in the island's colour.
                let glyph = snapshot
                    .cell(c.row, c.col)
                    .filter(|cell| c.shape == CursorShape::Block && focused && cell.c != ' ')
                    .map(|cell| {
                        let font = terminal_font(
                            &theme,
                            &settings,
                            cell.flags.bold,
                            cell.flags.italic,
                            tui,
                        );
                        let s = cell.c.to_string();
                        window.text_system().shape_line(
                            SharedString::from(s.clone()),
                            font_size,
                            &[TextRun {
                                len: s.len(),
                                font,
                                color: theme.island_background,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }],
                            None,
                        )
                    });
                (cell_bounds, c.shape, glyph)
            });

        // The find bar's matches as the editor paints them: every one in
        // `editor.search.results`, the current one in the selection's
        // colour (the editor selects it), on whole cells.
        let matches = snapshot
            .matches
            .iter()
            .filter(|span| span.row < rows)
            .map(|span| {
                let colour = if span.current {
                    selection
                } else {
                    theme.search_result_bg
                };
                (span.row, span.cols.start..span.cols.end.min(cols), colour)
            })
            .collect();

        Prepaint {
            hitbox,
            rows: rows_out,
            cursor,
            matches,
            origin,
            cell: (cell_width, line_height),
            clip_top,
            focused,
            tui,
            on_link: hovered.is_some() || self.view.read(cx).on_underlined,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let focus_handle = self.view.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        window.set_cursor_style(
            if prepaint.on_link {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            },
            &prepaint.hitbox,
        );
        let (cell_width, line_height) = prepaint.cell;
        let origin = prepaint.origin;
        // Fleet cuts a part row at the rows' top, not the island's (M10
        // leftovers: `notch2`, a digit cut at 512).
        let clip = Bounds::from_corners(
            point(bounds.left(), prepaint.clip_top.max(bounds.top())),
            bounds.bottom_right(),
        );
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            for (row, layout) in prepaint.rows.iter().enumerate() {
                let y = origin.y + line_height * row as f32;
                for (cols, colour) in &layout.backgrounds {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(origin.x + cell_width * cols.start as f32, y),
                            size(cell_width * (cols.end - cols.start) as f32, line_height),
                        ),
                        *colour,
                    ));
                }
            }
            for (row, cols, colour) in &prepaint.matches {
                window.paint_quad(fill(
                    Bounds::new(
                        point(
                            origin.x + cell_width * cols.start as f32,
                            origin.y + line_height * *row as f32,
                        ),
                        size(
                            cell_width * cols.end.saturating_sub(cols.start) as f32,
                            line_height,
                        ),
                    ),
                    *colour,
                ));
            }
            if let Some((cell_bounds, shape, _)) = &prepaint.cursor {
                let caret = theme.editor_caret;
                // The tui skin draws the editor's caret on cells: a bar
                // twice the grid's line, an underline a fifth of the cell.
                let line = px(skin::stroke(window, &m));
                let thin = if prepaint.tui {
                    line * 2.
                } else {
                    px(m.caret_width.max(1.))
                };
                let under = if prepaint.tui {
                    cell_bounds.size.height / 5.
                } else {
                    thin
                };
                let hollow = if prepaint.tui { line } else { px(1.) };
                if !prepaint.focused {
                    // An unfocused terminal shows a hollow caret (estimate).
                    outline(window, *cell_bounds, caret, hollow);
                } else {
                    match shape {
                        CursorShape::Block => window.paint_quad(fill(*cell_bounds, caret)),
                        CursorShape::HollowBlock => outline(window, *cell_bounds, caret, hollow),
                        CursorShape::Beam => window.paint_quad(fill(
                            Bounds::new(cell_bounds.origin, size(thin, cell_bounds.size.height)),
                            caret,
                        )),
                        CursorShape::Underline => window.paint_quad(fill(
                            Bounds::new(
                                point(
                                    cell_bounds.origin.x,
                                    cell_bounds.origin.y + cell_bounds.size.height - under,
                                ),
                                size(cell_bounds.size.width, under),
                            ),
                            caret,
                        )),
                        CursorShape::Hidden => {}
                    }
                }
            }
            for (row, layout) in prepaint.rows.iter().enumerate() {
                let y = origin.y + line_height * row as f32;
                for run in &layout.runs {
                    let _ = run.line.paint(
                        point(origin.x + cell_width * run.col as f32, y),
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
            if let Some((cell_bounds, CursorShape::Block, Some(glyph))) = &prepaint.cursor {
                if prepaint.focused {
                    let _ = glyph.paint(
                        cell_bounds.origin,
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
        });

        let hitbox = prepaint.hitbox.clone();
        let view = self.view.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                view.update(cx, |v, cx| v.mouse_down(event, window, cx));
            }
        });
        let hitbox = prepaint.hitbox.clone();
        let view = self.view.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                let hovered = hitbox.is_hovered(window);
                view.update(cx, |v, cx| v.mouse_move(event, hovered, cx));
            }
        });
        let view = self.view.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                view.update(cx, |v, cx| v.mouse_up(event, window, cx));
            }
        });
        // Ctrl pressed or let go over a still pointer.
        let hitbox = prepaint.hitbox.clone();
        let view = self.view.clone();
        window.on_modifiers_changed(move |event: &ModifiersChangedEvent, window, cx| {
            let hovered = hitbox.is_hovered(window);
            view.update(cx, |v, cx| v.modifiers_changed(event, hovered, window, cx));
        });
        let hitbox = prepaint.hitbox.clone();
        let view = self.view.clone();
        // Notches for a program, the arrow keys or whole rows are read as
        // they come; the scrollback by pixels glides (`wheel.rs`).
        if self.view.read(cx).wheel_in_notches() {
            crate::wheel::raw(&hitbox, window, cx);
        }
        // Ctrl with the wheel zooms its text (`zoom.rs`).
        let (get, set) = (self.view.downgrade(), self.view.downgrade());
        crate::wheel::zoom_target(
            &hitbox,
            crate::zoom::Target {
                kind: crate::zoom::Kind::Terminal,
                get: Rc::new(move |cx| get.upgrade().map_or(1., |v| v.read(cx).zoom)),
                set: Rc::new(move |zoom, cx| {
                    let _ = set.update(cx, |v, cx| v.set_zoom(zoom, cx));
                }),
            },
            window,
            cx,
        );
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                view.update(cx, |v, cx| v.scroll_wheel(event, window, cx));
                cx.stop_propagation();
            }
        });
    }
}

/// The bells a program rings closer together than this sound once
/// (estimate: a program ringing in a loop would otherwise ring on every
/// frame).
const BELL_INTERVAL: Duration = Duration::from_millis(150);

/// The buttons a program is told about. Not the right one: Fleet opens
/// its terminal menu on a right click with a mouse mode on and reports
/// nothing (terminal-port lane, `mouse-fleet-sgr-right`).
fn report_button(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Middle => Some(Button::Middle),
        _ => None,
    }
}

/// Shapes the pending run and starts the next one.
#[allow(clippy::too_many_arguments)]
fn shape_run(
    runs: &mut Vec<RunLayout>,
    text: &mut String,
    style: Option<RunStyle>,
    col: usize,
    theme: &Theme,
    settings: &weep_settings::Settings,
    font_size: Pixels,
    tui: bool,
    window: &mut Window,
) {
    let Some(s) = style else {
        text.clear();
        return;
    };
    if text.trim().is_empty() && !s.underline && !s.strikeout {
        text.clear();
        return;
    }
    let shaped: String = std::mem::take(text);
    let font = terminal_font(theme, settings, s.bold, s.italic, tui);
    let line = window.text_system().shape_line(
        SharedString::from(shaped.clone()),
        font_size,
        &[TextRun {
            len: shaped.len(),
            font,
            color: s.color,
            background_color: None,
            underline: s.underline.then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(s.underline_color),
                wavy: false,
            }),
            strikethrough: s.strikeout.then(|| StrikethroughStyle {
                thickness: px(1.),
                color: Some(s.color),
            }),
        }],
        None,
    );
    runs.push(RunLayout { col, line });
}

/// A 1 px frame inside `bounds`.
fn outline(window: &mut Window, bounds: Bounds<Pixels>, colour: Hsla, width: Pixels) {
    let Bounds { origin, size: sz } = bounds;
    window.paint_quad(fill(Bounds::new(origin, size(sz.width, width)), colour));
    window.paint_quad(fill(
        Bounds::new(
            point(origin.x, origin.y + sz.height - width),
            size(sz.width, width),
        ),
        colour,
    ));
    window.paint_quad(fill(Bounds::new(origin, size(width, sz.height)), colour));
    window.paint_quad(fill(
        Bounds::new(
            point(origin.x + sz.width - width, origin.y),
            size(width, sz.height),
        ),
        colour,
    ));
}

/// What the open find bar hides of the grid, in Fleet's skin: it lies
/// over the tool's top-right corner (`find.rs`, the bar's own box with
/// the band that covers the text round it).
fn find_bar_cover(
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    cell: (Pixels, Pixels),
    m: &Metrics,
) -> Cover {
    let bar_left = f32::from(bounds.right())
        - m.find_bar_detached_right
        - m.find_bar_detached_width
        - m.find_bar_cover_left;
    let bar_bottom =
        f32::from(bounds.top()) + m.find_bar_top + m.find_bar_height + m.find_bar_cover_bottom;
    cells_under(
        (f32::from(origin.x), f32::from(origin.y)),
        (f32::from(cell.0), f32::from(cell.1)),
        bar_left,
        bar_bottom,
    )
}

/// The grid's cells under a box from `left` to the grid's right edge and
/// from its top to `bottom`, for a grid at `origin` with cells of `cell`.
fn cells_under(origin: (f32, f32), cell: (f32, f32), left: f32, bottom: f32) -> Cover {
    let rows = ((bottom - origin.1) / cell.1).ceil().max(0.) as usize;
    let from_col = ((left - origin.0) / cell.0).floor().max(0.) as usize;
    Cover { rows, from_col }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_hides_the_cells_it_touches() {
        // Cells of 8 x 20 from (10, 30); the bar's box down to y 73 and
        // from x 500: rows 0-2 (73 is in the third), columns from 61.
        let cover = cells_under((10., 30.), (8., 20.), 500., 73.);
        assert_eq!(
            cover,
            Cover {
                rows: 3,
                from_col: 61
            }
        );
        // A box above the grid, or left of it.
        assert_eq!(cells_under((10., 30.), (8., 20.), 500., 20.).rows, 0);
        assert_eq!(cells_under((10., 30.), (8., 20.), 0., 73.).from_col, 0);
    }
}
