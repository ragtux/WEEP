//! The Memory tool (M9, the dap lane; `docs/rust-tools.md`): the bytes at an
//! address of the stopped debug session (DAP `readMemory`), in the bottom
//! panel. Fleet has no memory view: everything here is WEEP's own and its
//! sizes are estimates built from measured pieces (`docs/fleet-probe.md`,
//! M9): the rows are the run tool's output font (`terminal_text`), the
//! field row the Breakpoints tool's title row.
//!
//! - **Where it looks**: `weep/debug/show-in-memory` on a variable of the
//!   Debug tool (its `memoryReference`, or `&expression` evaluated), or the
//!   field at the top: an address (`0x7fff…`, decimal) or an expression,
//!   whose value is taken when it is a pointer and its address otherwise.
//! - **The rows**: sixteen bytes each, `address  hex hex …  ascii`, the
//!   bytes at the place asked for under the first row shown. The list runs
//!   [`HALF_ROWS`] rows each way and reads [`PAGE`] bytes at a time as rows
//!   come into view (paging as it scrolls).
//! - **Each stop** reads the pages shown again; a byte that differs from the
//!   last stop's is drawn in `git_modified_text` until the next stop.
//!   Bytes the debuggee has not mapped read `??` in `text.disabled`.
//! - **Read-only**: writing goes through DAP's `writeMemory` (the client has
//!   it), but an editor for bytes is more than this tool needs; a typed
//!   value in the Debugger Console does it.
//!
//! The row text, its colours and the paging are plain functions, tested
//! below; the view only lays them out, the same text in both skins (the
//! tui skin's grid is the mono font's).

use crate::debug_tool::Follow;
use crate::debugger::{DebugSession, SessionState};
use crate::empty_state::EmptyState;
use crate::input::{InputEvent, TextInput};
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::scrollbar::scrollbar;
use crate::settings::AppSettings;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, Context, Entity, EventEmitter, FocusHandle,
    Focusable, HighlightStyle, Hsla, Render, SharedString, StyledText, UniformListScrollHandle,
    Window,
};
use std::collections::HashMap;
use std::ops::Range;
use weep_dap::memory::{parse_address, reference};
use weep_dap::{EvalContext, Response};

// ---- what the tools share: tinted mono rows ---------------------------------

/// A run's colour in a mono row of the M9 debugger tools (estimates, from
/// the theme's existing keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// `line.number`: an address, as the editor's line numbers.
    Address,
    /// `text.secondary`: the ASCII column, a source line, a symbol.
    Secondary,
    /// `git.modified` text: a byte that changed since the last stop.
    Changed,
    /// `text.disabled`: a byte that could not be read.
    Unknown,
    /// `text.dangerous`: an error's words.
    Error,
}

pub fn tint_color(tint: Tint, theme: &Theme) -> Hsla {
    match tint {
        Tint::Address => theme.line_number,
        Tint::Secondary => theme.text_secondary,
        Tint::Changed => theme.git_modified_text,
        Tint::Unknown => theme.text_disabled,
        Tint::Error => theme.text_dangerous,
    }
}

/// A row's text with its runs coloured; bytes outside every run in
/// `text.primary`. gpui blends a highlight's colour over the text's own, so
/// a translucent key (`editor.lineNumber.default`, `text.secondary` and
/// `text.disabled` are, in every bundled theme) is laid over the island
/// first: blended over the text colour it came out as that colour.
pub fn styled(text: String, runs: &[(Range<usize>, Tint)], theme: &Theme) -> StyledText {
    let highlights: Vec<(Range<usize>, HighlightStyle)> = runs
        .iter()
        .filter(|(r, _)| r.end <= text.len() && r.start < r.end)
        .map(|(r, t)| {
            (
                r.clone(),
                HighlightStyle {
                    color: Some(theme.island_background.blend(tint_color(*t, theme))),
                    ..Default::default()
                },
            )
        })
        .collect();
    StyledText::new(text).with_highlights(highlights)
}

/// A row cut to `cols` characters (the tui grid), its runs cut with it.
pub fn clip(
    text: &str,
    runs: &[(Range<usize>, Tint)],
    cols: usize,
) -> (String, Vec<(Range<usize>, Tint)>) {
    let end = text
        .char_indices()
        .nth(cols)
        .map(|(i, _)| i)
        .unwrap_or(text.len());
    let runs = runs
        .iter()
        .filter(|(r, _)| r.start < end)
        .map(|(r, t)| (r.start..r.end.min(end), *t))
        .collect();
    (text[..end].to_string(), runs)
}

// ---- the bytes ----------------------------------------------------------------

/// Bytes per row.
pub const ROW_BYTES: u64 = 16;
/// Bytes per read: 64 rows (estimate: a screenful or two of the bottom panel).
pub const PAGE: u64 = 1024;
/// Rows the list runs each way from the place asked for (32 KiB).
pub const HALF_ROWS: u64 = 2048;

/// One byte as the rows show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Byte {
    /// Not read yet.
    Pending,
    /// The debuggee has nothing mapped there.
    Unreadable,
    Value {
        value: u8,
        changed: bool,
    },
}

/// A page as read: `None` for an unreadable byte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub bytes: Vec<Option<u8>>,
    /// The bytes that differ from the page's last read.
    pub changed: Vec<bool>,
}

/// A `readMemory` answer for the page at `start`, `len` bytes: the data
/// from the answer's address, unreadable (`None`) before it, past it and
/// for whatever the answer left out.
pub fn page_bytes(start: u64, len: u64, memory: &weep_dap::Memory) -> Vec<Option<u8>> {
    (0..len)
        .map(|i| {
            let at = start + i;
            at.checked_sub(memory.address)
                .and_then(|off| memory.data.get(off as usize).copied())
        })
        .collect()
}

/// Which bytes of a new read differ from the old one's (a byte that turned
/// readable or unreadable counts; with no old read, none).
pub fn changed_bytes(old: Option<&[Option<u8>]>, new: &[Option<u8>]) -> Vec<bool> {
    match old {
        None => vec![false; new.len()],
        Some(old) => new
            .iter()
            .enumerate()
            .map(|(i, b)| old.get(i).is_some_and(|o| o != b))
            .collect(),
    }
}

/// The page that holds `address`.
pub fn page_of(address: u64) -> u64 {
    address - address % PAGE
}

/// The bytes of the row at `address` from the pages read so far.
pub fn row_bytes(address: u64, pages: &HashMap<u64, Page>) -> Vec<Byte> {
    (0..ROW_BYTES)
        .map(|i| {
            let Some(at) = address.checked_add(i) else {
                return Byte::Unreadable;
            };
            let Some(page) = pages.get(&page_of(at)) else {
                return Byte::Pending;
            };
            let off = (at - page_of(at)) as usize;
            match page.bytes.get(off) {
                Some(Some(value)) => Byte::Value {
                    value: *value,
                    changed: page.changed.get(off).copied().unwrap_or(false),
                },
                Some(None) => Byte::Unreadable,
                None => Byte::Pending,
            }
        })
        .collect()
}

/// A row's text: `00007FFFFFFF7010  0E 00 00 00 00 20 00 00  …  ascii`,
/// the address in 16 hex digits, the bytes in two groups of eight, the
/// printable ones as ASCII (`.` for the others, a space while unknown).
pub fn memory_row(address: u64, bytes: &[Byte]) -> (String, Vec<(Range<usize>, Tint)>) {
    let mut text = format!("{address:016X}  ");
    let mut runs = vec![(0..16, Tint::Address)];
    for (i, b) in bytes.iter().enumerate() {
        if i == 8 {
            text.push(' ');
        }
        let start = text.len();
        match b {
            Byte::Pending => text.push_str("  "),
            Byte::Unreadable => {
                text.push_str("??");
                runs.push((start..start + 2, Tint::Unknown));
            }
            Byte::Value { value, changed } => {
                text.push_str(&format!("{value:02X}"));
                if *changed {
                    runs.push((start..start + 2, Tint::Changed));
                }
            }
        }
        text.push(' ');
    }
    text.push(' ');
    let start = text.len();
    for b in bytes {
        text.push(match b {
            Byte::Value { value, .. } if value.is_ascii_graphic() || *value == b' ' => {
                *value as char
            }
            Byte::Pending => ' ',
            _ => '.',
        });
    }
    runs.push((start..text.len(), Tint::Secondary));
    (text, runs)
}

/// The list's first row's address and the row of `address` in it: the
/// list runs [`HALF_ROWS`] rows before the row holding `address` (fewer
/// near zero) and as many after.
pub fn window_of(address: u64) -> (u64, usize) {
    let row = address / ROW_BYTES;
    let first = row.saturating_sub(HALF_ROWS);
    (first * ROW_BYTES, (row - first) as usize)
}

/// The rows the list holds.
pub const LIST_ROWS: usize = (2 * HALF_ROWS) as usize;

/// What the field's text asks for: an address, or an expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Address(u64),
    Expression(String),
}

pub fn target(text: &str) -> Option<Target> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let looks_numeric = text.starts_with("0x")
        || text.starts_with("0X")
        || text.chars().all(|c| c.is_ascii_digit());
    match parse_address(text) {
        Some(a) if looks_numeric => Some(Target::Address(a)),
        _ => Some(Target::Expression(text.to_string())),
    }
}

/// The address an evaluation's value names: a pointer or a reference
/// prints as `0x…` first (lldb-dap: `0x00005555555b8dd0 {x:1, y:2}`).
pub fn pointer_value(value: &str) -> Option<u64> {
    let first = value.split_whitespace().next()?;
    first
        .starts_with("0x")
        .then(|| parse_address(first))
        .flatten()
}

// ---- the view -------------------------------------------------------------------

/// Where the tool looks.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Location {
    address: u64,
    /// What it is (`counter`, `0x7fff…`), shown beside the field.
    label: String,
}

pub struct MemoryTool {
    shell: ToolShell,
    follow: Follow,
    location: Option<Location>,
    pages: HashMap<u64, Page>,
    /// Pages asked for and not answered.
    loading: std::collections::HashSet<u64>,
    /// The stop the pages were read at.
    read_at: u64,
    /// A failed lookup's words, under the field.
    error: Option<String>,
    field: Entity<TextInput>,
    scroll: UniformListScrollHandle,
    tui_scroll: RowScroll,
    /// The tui skin's (total, visible) rows as last laid out, for the keys.
    tui_extent: std::rc::Rc<std::cell::Cell<(usize, usize)>>,
}

impl EventEmitter<ToolEvent> for MemoryTool {}

impl Focusable for MemoryTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

/// The tool with nothing to show.
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/memory",
        glyph: "▒",
        title: "Memory",
        description:
            "Stop in a debug session and pick Show in Memory on a variable to see its bytes",
        button: None,
    }
}

impl MemoryTool {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| {
            // Estimate: the field's hint.
            let mut i = TextInput::new("Address or expression", cx);
            i.mono = true;
            i
        });
        cx.subscribe_in(&field, window, Self::on_field).detach();
        let follow = Follow::start(|t: &mut MemoryTool| &mut t.follow, Self::switched, cx);
        MemoryTool {
            shell: ToolShell::new(cx),
            follow,
            location: None,
            pages: HashMap::new(),
            loading: Default::default(),
            read_at: 0,
            error: None,
            field,
            scroll: UniformListScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            tui_extent: Default::default(),
        }
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    fn switched(&mut self, _cx: &mut Context<Self>) {
        self.location = None;
        self.pages.clear();
        self.loading.clear();
        self.error = None;
    }

    fn session(&self, cx: &App) -> Option<Entity<DebugSession>> {
        self.follow
            .session
            .clone()
            .filter(|s| !s.read(cx).state.is_over())
    }

    /// Shows the bytes at `address` (`weep/debug/show-in-memory`, the field).
    pub fn show(&mut self, address: u64, label: String, cx: &mut Context<Self>) {
        self.location = Some(Location { address, label });
        self.pages.clear();
        self.loading.clear();
        self.error = None;
        let (_, row) = window_of(address);
        self.scroll.scroll_to_item(row, gpui::ScrollStrategy::Top);
        self.tui_scroll.top = row;
        cx.notify();
    }

    /// The address's row to the top of the view, as [`Self::show`] puts it.
    fn scroll_to_address(&mut self, cx: &mut Context<Self>) {
        let Some(location) = &self.location else {
            return;
        };
        let (_, row) = window_of(location.address);
        // Strict: a row already in view but lower is still brought to the top.
        self.scroll
            .scroll_to_item_strict(row, gpui::ScrollStrategy::Top);
        self.tui_scroll.top = row;
        cx.notify();
    }

    /// Looks `expression` up in the selected frame and shows its bytes: a
    /// pointer's value, else the expression's address.
    pub fn show_expression(&mut self, expression: String, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx) else {
            return;
        };
        let task = session.update(cx, |s, cx| {
            s.evaluate(expression.clone(), EvalContext::Watch, cx)
        });
        cx.spawn(async move |this, cx| {
            let first = task.await;
            let pointer = first.as_ref().ok().and_then(|v| pointer_value(&v.value));
            let found = match pointer {
                Some(a) => Ok(a),
                None => {
                    let again = this
                        .update(cx, |this, cx| {
                            this.session(cx).map(|s| {
                                s.update(cx, |s, cx| {
                                    s.evaluate(format!("&({expression})"), EvalContext::Watch, cx)
                                })
                            })
                        })
                        .ok()
                        .flatten();
                    match again {
                        Some(task) => match task.await {
                            Ok(v) => pointer_value(&v.value)
                                .ok_or(format!("{expression} has no address ({})", v.value)),
                            Err(e) => Err(first.err().unwrap_or(e)),
                        },
                        None => Err("no debug session".to_string()),
                    }
                }
            };
            let _ = this.update(cx, |this, cx| match found {
                Ok(address) => this.show(address, expression.clone(), cx),
                Err(e) => {
                    this.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn on_field(
        &mut self,
        field: &Entity<TextInput>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::Submit { .. } = event {
            match target(field.read(cx).text()) {
                Some(Target::Address(a)) => self.show(a, reference(a), cx),
                Some(Target::Expression(e)) => self.show_expression(e, cx),
                None => {}
            }
        }
    }

    /// Reads the pages holding `rows` (list indexes) that are not read yet.
    fn load_rows(&mut self, rows: Range<usize>, cx: &mut Context<Self>) {
        let Some(location) = &self.location else {
            return;
        };
        let (first, _) = window_of(location.address);
        let from = first + rows.start as u64 * ROW_BYTES;
        let to = first + rows.end as u64 * ROW_BYTES;
        let mut page = page_of(from);
        let mut wanted = Vec::new();
        while page < to {
            if !self.pages.contains_key(&page) && !self.loading.contains(&page) {
                wanted.push(page);
            }
            page += PAGE;
        }
        for page in wanted {
            self.read_page(page, cx);
        }
    }

    fn read_page(&mut self, page: u64, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx) else {
            return;
        };
        if !session.read(cx).state.is_stopped() {
            return;
        }
        let Some(rx) = session.update(cx, |s, _| {
            s.request(|c| c.read_memory(&reference(page), 0, PAGE as usize))
        }) else {
            return;
        };
        self.loading.insert(page);
        cx.spawn(async move |this, cx| {
            let answer = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.loading.remove(&page);
                let bytes = match answer {
                    Ok(Ok(Response::ReadMemory(m))) => page_bytes(page, PAGE, &m),
                    _ => vec![None; PAGE as usize],
                };
                let changed = changed_bytes(this.pages.get(&page).map(|p| &p.bytes[..]), &bytes);
                this.pages.insert(page, Page { bytes, changed });
                cx.notify();
            });
        })
        .detach();
    }

    /// A new stop: the pages shown are read again (each keeps its old
    /// bytes until its answer, to mark what changed).
    fn refresh(&mut self, stop: u64, cx: &mut Context<Self>) {
        if self.read_at == stop {
            return;
        }
        self.read_at = stop;
        let pages: Vec<u64> = self.pages.keys().copied().collect();
        self.loading.clear();
        for page in pages {
            self.read_page(page, cx);
        }
    }

    fn row_text(&self, ix: usize) -> (String, Vec<(Range<usize>, Tint)>) {
        let Some(location) = &self.location else {
            return (String::new(), Vec::new());
        };
        let (first, _) = window_of(location.address);
        let address = first + ix as u64 * ROW_BYTES;
        memory_row(address, &row_bytes(address, &self.pages))
    }

    /// The words above the rows: what is shown and where, or why not.
    fn caption(&self, cx: &App) -> Option<(String, Tint)> {
        if let Some(e) = &self.error {
            return Some((e.clone(), Tint::Error));
        }
        let session = self.session(cx)?;
        let s = session.read(cx);
        let state = match &s.state {
            SessionState::Stopped { .. } => "",
            SessionState::Running => " (running: the bytes are the last stop's)",
            _ => "",
        };
        let location = self.location.as_ref()?;
        Some((
            format!(
                "{} at {}{state}",
                location.label,
                reference(location.address)
            ),
            Tint::Secondary,
        ))
    }
}

impl Render for MemoryTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session(cx);
        if let Some(s) = &session {
            let s = s.read(cx);
            if s.state.is_stopped() {
                let stop = s.stop_count;
                self.refresh(stop, cx);
            }
        }
        if session.is_none() {
            let empty = self.shell.empty(nothing(), cx);
            return self.shell.root("MemoryTool", cx).child(empty);
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(window, cx)
        } else {
            self.render_fleet(window, cx)
        };
        // The rows scroll by Fleet's list keys while the tool itself has
        // the focus, not its address field (the sweep: nothing moved).
        let m = *cx.global::<Metrics>();
        let (_, line_height) = m.terminal_text(&cx.global::<AppSettings>().settings);
        let scroller = crate::list::skin_scroller(
            cx.entity(),
            self.scroll.0.borrow().base_handle.clone(),
            line_height,
            self.tui_extent.clone(),
            |t: &mut MemoryTool| &mut t.tui_scroll,
        );
        // Home goes to the address shown (the field's, or Show in Memory's)
        // at the top, as the debuggers' memory views have it, not to the
        // top of the rows loaded round it; End and the rest scroll.
        let entity = cx.entity();
        let keys = move |mv: crate::list::Move, window: &mut Window, cx: &mut App| {
            if mv == crate::list::Move::Home {
                entity.update(cx, |this, cx| this.scroll_to_address(cx));
            } else {
                scroller(mv, window, cx);
            }
        };
        let focus = self.shell.focus_handle();
        self.shell
            .list_root("MemoryTool", cx)
            .map(|d| crate::list::scroll_keys(d, Some(focus), keys))
            .child(body)
    }
}

impl MemoryTool {
    fn render_fleet(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let (font_size, line_height) = m.terminal_text(&cx.global::<AppSettings>().settings);
        let caption = self.caption(cx);
        let header = div()
            .flex_shrink_0()
            .h(px(m.breakpoints_header))
            .mt(px(m.breakpoints_top))
            .px(px(m.run_tool_pad_x))
            .flex()
            .items_center()
            .gap(px(m.run_tool_pad_x))
            .child(
                div()
                    .w(px(MEMORY_FIELD_WIDTH * m.zoom))
                    .h(px(m.breakpoints_header - 4. * m.zoom))
                    .flex()
                    .items_center()
                    .px(px(4. * m.zoom))
                    .rounded(px(4. * m.zoom))
                    .border_1()
                    .border_color(theme.input_border)
                    .bg(theme.input_bg)
                    .text_size(px(font_size))
                    .child(self.field.clone()),
            )
            .children(caption.map(|(text, tint)| {
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_color(tint_color(tint, &theme))
                    .child(SharedString::from(text))
            }));
        let body: AnyElement = if self.location.is_none() {
            div()
                .px(px(m.run_tool_pad_x))
                .text_color(theme.text_secondary)
                // Estimate: the words.
                .child("Type an address or an expression, or pick Show in Memory on a variable")
                .into_any_element()
        } else {
            let entity = cx.entity();
            let theme_rows = theme.clone();
            let base = self.scroll.0.borrow().base_handle.clone();
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .font_family(theme.mono_font.clone())
                .text_size(px(font_size))
                .line_height(px(line_height))
                .child(
                    uniform_list("memory-rows", LIST_ROWS, move |range, _window, cx| {
                        let this = entity.read(cx);
                        let rows: Vec<AnyElement> = range
                            .clone()
                            .map(|ix| {
                                let (text, runs) = this.row_text(ix);
                                div()
                                    .h(px(line_height))
                                    .px(px(m.run_tool_pad_x))
                                    .whitespace_nowrap()
                                    .child(styled(text, &runs, &theme_rows))
                                    .into_any_element()
                            })
                            .collect();
                        let e = entity.clone();
                        cx.defer(move |cx| e.update(cx, |t, cx| t.load_rows(range, cx)));
                        rows
                    })
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .child(scrollbar(
                    "memory-scrollbar",
                    &base,
                    m.scrollbar_thumb,
                    &theme,
                    &m,
                ))
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_tui(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        // The field's row, then the rows.
        let visible = grid_rows.saturating_sub(2);
        let mut lines: Vec<AnyElement> = Vec::new();
        let caption = self.caption(cx);
        let field_cols = 24.min(cols);
        lines.push(
            div()
                .h(px(cell.h))
                .flex_shrink_0()
                .flex()
                .overflow_hidden()
                .child(
                    div()
                        .w(cell.cols(field_cols))
                        .flex_shrink_0()
                        .bg(theme.input_bg)
                        .child(self.field.clone()),
                )
                .children(caption.map(|(text, tint)| {
                    div()
                        .pl(cell.cols(1))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_color(tint_color(tint, &theme))
                        .child(SharedString::from(skin::fit_text(
                            &text,
                            cols.saturating_sub(field_cols + 1),
                        )))
                }))
                .into_any_element(),
        );
        if self.location.is_some() {
            let total = LIST_ROWS;
            self.tui_extent.set((total, visible));
            self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
            let top = self.tui_scroll.top;
            self.load_rows(top..(top + visible).min(total), cx);
            let rows: Vec<AnyElement> = (top..(top + visible).min(total))
                .map(|ix| {
                    let (text, runs) = self.row_text(ix);
                    let (text, runs) = clip(&text, &runs, cols);
                    div()
                        .h(px(cell.h))
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(styled(text, &runs, &theme))
                        .into_any_element()
                })
                .collect();
            lines.push(
                crate::git_tool::tui_list(
                    "memory-rows",
                    &cx.entity(),
                    |this: &mut MemoryTool| &mut this.tui_scroll,
                    top,
                    total,
                    cols,
                    visible,
                    div().flex().flex_col().children(rows).into_any_element(),
                    cell,
                    &self.shell.tui_bars(),
                )
                .into_any_element(),
            );
        }
        div().flex().flex_col().children(lines).into_any_element()
    }
}

/// The field's width (estimate: room for a 16-digit address and a short
/// expression in the mono font).
const MEMORY_FIELD_WIDTH: f32 = 220.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_prints_address_bytes_and_ascii() {
        let mut bytes: Vec<Byte> = b"Hi!\x00\x0e"
            .iter()
            .map(|&v| Byte::Value {
                value: v,
                changed: false,
            })
            .collect();
        bytes[4] = Byte::Value {
            value: 0x0e,
            changed: true,
        };
        bytes.extend([Byte::Unreadable, Byte::Pending]);
        bytes.resize(16, Byte::Unreadable);
        let (text, runs) = memory_row(0x7fff_ffff_7010, &bytes);
        assert_eq!(
            text,
            "00007FFFFFFF7010  48 69 21 00 0E ??    ??  ?? ?? ?? ?? ?? ?? ?? ??  Hi!... ........."
        );
        assert_eq!(runs[0], (0..16, Tint::Address));
        let changed: Vec<&str> = runs
            .iter()
            .filter(|(_, t)| *t == Tint::Changed)
            .map(|(r, _)| &text[r.clone()])
            .collect();
        assert_eq!(changed, vec!["0E"]);
        assert!(runs
            .iter()
            .any(|(r, t)| *t == Tint::Unknown && &text[r.clone()] == "??"));
        let (_, last) = runs.last().unwrap();
        assert_eq!(*last, Tint::Secondary);
    }

    #[test]
    fn pages_fill_rows_and_mark_changes() {
        let memory = weep_dap::Memory {
            address: 0x1000,
            data: vec![1, 2, 3],
            unreadable: 5,
        };
        // The page starts before the answer's address: those bytes unread.
        let bytes = page_bytes(0xffe, 8, &memory);
        assert_eq!(
            bytes,
            vec![None, None, Some(1), Some(2), Some(3), None, None, None]
        );
        let old = vec![Some(1), Some(9), None];
        assert_eq!(
            changed_bytes(Some(&old), &[Some(1), Some(2), Some(0)]),
            vec![false, true, true]
        );
        assert_eq!(changed_bytes(None, &[Some(1)]), vec![false]);

        let mut pages = HashMap::new();
        let mut page = vec![None; PAGE as usize];
        page[0x10] = Some(0x41);
        let mut changed = vec![false; PAGE as usize];
        changed[0x10] = true;
        pages.insert(
            0,
            Page {
                bytes: page,
                changed,
            },
        );
        let row = row_bytes(0x10, &pages);
        assert_eq!(
            row[0],
            Byte::Value {
                value: 0x41,
                changed: true
            }
        );
        assert_eq!(row[1], Byte::Unreadable);
        // The next page is not read yet.
        assert!(row_bytes(PAGE, &pages).iter().all(|b| *b == Byte::Pending));
    }

    #[test]
    fn the_list_runs_both_ways_from_the_address() {
        let (first, row) = window_of(0x7fff_ffff_7013);
        assert_eq!(row as u64, HALF_ROWS);
        assert_eq!(first + row as u64 * ROW_BYTES, 0x7fff_ffff_7010);
        // Near zero the list starts at zero.
        assert_eq!(window_of(0x20), (0, 2));
        assert_eq!(page_of(0x1234), 0x1000);
        assert_eq!(page_of(PAGE + 3), PAGE);
    }

    #[test]
    fn the_field_takes_an_address_or_an_expression() {
        assert_eq!(target("0x7FFF0010"), Some(Target::Address(0x7fff_0010)));
        assert_eq!(target(" 4096 "), Some(Target::Address(4096)));
        assert_eq!(
            target("points[0]"),
            Some(Target::Expression("points[0]".into()))
        );
        assert_eq!(target("  "), None);
        assert_eq!(
            pointer_value("0x00005555555b8dd0 {x:1, y:2}"),
            Some(0x5555_555b_8dd0)
        );
        assert_eq!(pointer_value("14"), None);
        assert_eq!(pointer_value("\"points\""), None);
    }

    #[test]
    fn rows_clip_with_their_runs() {
        let (text, runs) = clip("0123456789", &[(2..8, Tint::Address)], 5);
        assert_eq!(text, "01234");
        assert_eq!(runs, vec![(2..5, Tint::Address)]);
    }
}
