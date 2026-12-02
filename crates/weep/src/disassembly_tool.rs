//! The Disassembly tool (M9, the dap lane; `docs/rust-tools.md`): the
//! instructions around the selected frame's instruction pointer (DAP
//! `disassemble`), in the bottom panel. Fleet has none: the words and sizes
//! are WEEP's own estimates (`docs/fleet-probe.md`, M9), the rows in the
//! run tool's output font.
//!
//! - [`BEFORE`] instructions before the frame's and [`COUNT`] in all, read
//!   again on every stop and whenever another frame is selected (the Debug
//!   tool, Parallel Stacks), the frame's instruction in the editor's
//!   `debug.currentFrame` with a `→`.
//! - Each source line that instructions start (lldb-dap names it on the
//!   first instruction of a line-table row) heads them in `text.secondary`:
//!   `main.rs:14  helper(&mut v);`, the text read from the file. A click on
//!   such a row opens the file there; frames without debug info have none.
//! - With the tool focused, `debug/step-over` and `debug/step-into` step by
//!   one instruction (`granularity: instruction`); elsewhere they step by
//!   line as before.
//!
//! The rows are a plain function ([`disassembly_rows`]), tested below.

use crate::actions::{DebugStepInto, DebugStepOver};
use crate::debug_tool::{DebugViewEvent, Follow};
use crate::debugger::DebugSession;
use crate::empty_state::EmptyState;
use crate::memory_tool::{clip, styled, Tint};
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::scrollbar::scrollbar;
use crate::settings::AppSettings;
use crate::skin::{Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, Context, Entity, EventEmitter, FocusHandle,
    Focusable, Render, UniformListScrollHandle, Window,
};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use weep_dap::{Instruction, Response};

/// Instructions read before the frame's.
pub const BEFORE: usize = 40;
/// Instructions read in all.
pub const COUNT: usize = 120;
/// The instruction bytes' column, in characters (estimate: x86-64's long
/// instructions are cut).
const BYTES_COLS: usize = 21;

/// One row of the tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisRow {
    /// A source line the next instructions belong to.
    Source {
        path: PathBuf,
        line: usize,
        text: String,
    },
    Instruction {
        address: u64,
        bytes: String,
        text: String,
        /// The frame's instruction.
        current: bool,
    },
}

/// The rows for `instructions`: a source row before each instruction that
/// starts a line (or moves to another file or line), then the instruction.
/// `source` gives a file's line text.
pub fn disassembly_rows(
    instructions: &[Instruction],
    pc: Option<u64>,
    mut source: impl FnMut(&Path, usize) -> Option<String>,
) -> Vec<DisRow> {
    let mut rows = Vec::new();
    // The line the last source row named: a line-table row that starts the
    // same line again (another column) adds none.
    let mut last: Option<(PathBuf, usize)> = None;
    for i in instructions {
        if let (Some(path), Some(line)) = (&i.path, i.line) {
            let here = (path.clone(), line);
            if last.as_ref() != Some(&here) {
                rows.push(DisRow::Source {
                    text: source(path, line).unwrap_or_default(),
                    path: path.clone(),
                    line,
                });
            }
            last = Some(here);
        } else {
            last = None;
        }
        rows.push(DisRow::Instruction {
            address: i.address,
            bytes: i.bytes.clone().unwrap_or_default(),
            text: i.text.clone(),
            current: pc == Some(i.address),
        });
    }
    rows
}

/// A row's text and colours: `→ 000055555555EB04  48 89 b4 24 …  movq …`
/// for an instruction, `main.rs:14  helper(&mut v);` for a source line.
pub fn row_text(row: &DisRow) -> (String, Vec<(Range<usize>, Tint)>) {
    match row {
        DisRow::Source { path, line, text } => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let head = format!("{name}:{}", line + 1);
            let text = format!("{head}  {}", text.trim());
            let len = text.len();
            (text, vec![(0..len, Tint::Secondary)])
        }
        DisRow::Instruction {
            address,
            bytes,
            text,
            current,
        } => {
            let marker = if *current { "→ " } else { "  " };
            let mut bytes: String = bytes.chars().take(BYTES_COLS).collect();
            while bytes.chars().count() < BYTES_COLS {
                bytes.push(' ');
            }
            let head = format!("{marker}{address:016X}  ");
            let addr_start = marker.len();
            let addr_end = addr_start + 16;
            let bytes_start = head.len();
            let out = format!("{head}{bytes}  {}", text.trim_end());
            let bytes_end = bytes_start + bytes.len();
            // The comment lldb-dap appends to a branch (`; <symbol> at x.rs`).
            let mut runs = vec![
                (addr_start..addr_end, Tint::Address),
                (bytes_start..bytes_end, Tint::Unknown),
            ];
            if let Some(c) = out[bytes_end..].find(';') {
                runs.push((bytes_end + c..out.len(), Tint::Secondary));
            }
            (out, runs)
        }
    }
}

/// What the rows were read for: the stop and the frame.
type Key = (u64, i64);

pub struct DisassemblyTool {
    shell: ToolShell,
    follow: Follow,
    key: Option<Key>,
    rows: Vec<DisRow>,
    error: Option<String>,
    files: HashMap<PathBuf, Option<Vec<String>>>,
    scroll: UniformListScrollHandle,
    tui_scroll: RowScroll,
    /// The frame's row, to bring into view once per read.
    reveal: Option<usize>,
}

impl EventEmitter<ToolEvent> for DisassemblyTool {}

impl Focusable for DisassemblyTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

/// The tool with nothing to show.
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/disassembly",
        glyph: "≡",
        title: "Disassembly",
        description: "Stop in a debug session to see the instructions around the selected frame",
        button: None,
    }
}

impl DisassemblyTool {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let follow = Follow::start(|t: &mut DisassemblyTool| &mut t.follow, Self::switched, cx);
        DisassemblyTool {
            shell: ToolShell::new(cx),
            follow,
            key: None,
            rows: Vec::new(),
            error: None,
            files: HashMap::new(),
            scroll: UniformListScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            reveal: None,
        }
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    fn switched(&mut self, _cx: &mut Context<Self>) {
        self.key = None;
        self.rows.clear();
        self.error = None;
    }

    fn session(&self, cx: &App) -> Option<Entity<DebugSession>> {
        self.follow
            .session
            .clone()
            .filter(|s| s.read(cx).state.is_stopped())
    }

    /// Reads the instructions again when the stop or the frame changed.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx) else {
            return;
        };
        let s = session.read(cx);
        let Some(frame_id) = s.frame_id() else {
            return;
        };
        let key = (s.stop_count, frame_id);
        if self.key == Some(key) {
            return;
        }
        let Some(pc) = s
            .client()
            .and_then(|c| c.instruction_pointer(frame_id))
            .and_then(weep_dap::memory::parse_address)
        else {
            // The frames' answer is not in yet: the next change brings it.
            return;
        };
        self.key = Some(key);
        let Some(rx) = session.update(cx, |s, _| {
            s.request(|c| c.disassemble_frame(frame_id, BEFORE, COUNT))
        }) else {
            return;
        };
        self.files.clear();
        cx.spawn(async move |this, cx| {
            let answer = rx.await;
            let _ = this.update(cx, |this, cx| {
                if this.key != Some(key) {
                    return;
                }
                match answer {
                    Ok(Ok(Response::Disassemble(instructions))) => {
                        let files = &mut this.files;
                        this.rows = disassembly_rows(&instructions, Some(pc), |path, line| {
                            let lines = files.entry(path.to_path_buf()).or_insert_with(|| {
                                std::fs::read_to_string(path)
                                    .ok()
                                    .map(|t| t.lines().map(str::to_string).collect())
                            });
                            lines.as_ref().and_then(|l| l.get(line).cloned())
                        });
                        this.error = None;
                        this.reveal = this
                            .rows
                            .iter()
                            .position(|r| matches!(r, DisRow::Instruction { current: true, .. }));
                    }
                    Ok(Err(e)) => this.error = Some(e),
                    _ => this.error = Some("The adapter gave no instructions".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn step_over(&mut self, _: &DebugStepOver, _: &mut Window, cx: &mut Context<Self>) {
        match self.session(cx) {
            Some(s) => s.update(cx, |s, cx| s.step_over_instruction(cx)),
            None => cx.propagate(),
        }
    }

    fn step_into(&mut self, _: &DebugStepInto, _: &mut Window, cx: &mut Context<Self>) {
        match self.session(cx) {
            Some(s) => s.update(cx, |s, cx| s.step_into_instruction(cx)),
            None => cx.propagate(),
        }
    }

    fn click(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(DisRow::Source { path, line, .. }) = self.rows.get(ix) {
            cx.emit(DebugViewEvent::Open {
                path: path.clone(),
                line: *line,
                focus: false,
            });
        }
    }
}

impl Render for DisassemblyTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(cx);
        let live = self.session(cx).is_some();
        let root = self
            .shell
            .root("DisassemblyTool", cx)
            .on_action(cx.listener(Self::step_over))
            .on_action(cx.listener(Self::step_into));
        if !live || (self.rows.is_empty() && self.error.is_none()) {
            let empty = self.shell.empty(nothing(), cx);
            return root.child(empty);
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(window, cx)
        } else {
            self.render_fleet(window, cx)
        };
        root.child(body)
    }
}

impl DisassemblyTool {
    fn error_row(&self, cx: &App) -> Option<AnyElement> {
        let theme = cx.global::<Theme>();
        self.error.as_ref().map(|e| {
            div()
                .text_color(theme.text_dangerous)
                .child(e.clone())
                .into_any_element()
        })
    }

    fn render_fleet(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let (font_size, line_height) = m.terminal_text(&cx.global::<AppSettings>().settings);
        if let Some(ix) = self.reveal.take() {
            self.scroll.scroll_to_item(ix, gpui::ScrollStrategy::Center);
        }
        let entity = cx.entity();
        let base = self.scroll.0.borrow().base_handle.clone();
        let theme_rows = theme.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(px(m.breakpoints_top))
            .font_family(theme.mono_font.clone())
            .text_size(px(font_size))
            .line_height(px(line_height))
            .children(self.error_row(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        uniform_list(
                            "disassembly-rows",
                            self.rows.len(),
                            move |range, _window, cx| {
                                let this = entity.read(cx);
                                range
                                    .map(|ix| {
                                        let row = &this.rows[ix];
                                        let (text, runs) = row_text(row);
                                        let current = matches!(
                                            row,
                                            DisRow::Instruction { current: true, .. }
                                        );
                                        let source = matches!(row, DisRow::Source { .. });
                                        let e = entity.clone();
                                        div()
                                            .id(("disassembly-row", ix))
                                            .h(px(line_height))
                                            .px(px(m.run_tool_pad_x))
                                            .whitespace_nowrap()
                                            .when(current, |d| d.bg(theme_rows.debug_current_frame))
                                            .when(source, |d| {
                                                d.cursor_pointer().on_click(move |_, _, cx| {
                                                    e.update(cx, |t, cx| t.click(ix, cx))
                                                })
                                            })
                                            .child(styled(text, &runs, &theme_rows))
                                            .into_any_element()
                                    })
                                    .collect()
                            },
                        )
                        .track_scroll(&self.scroll)
                        .size_full(),
                    )
                    .child(scrollbar(
                        "disassembly-scrollbar",
                        &base,
                        m.scrollbar_thumb,
                        &theme,
                        &m,
                    )),
            )
            .into_any_element()
    }

    fn render_tui(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        let visible = grid_rows.saturating_sub(1 + usize::from(self.error.is_some()));
        let total = self.rows.len();
        if let Some(ix) = self.reveal.take() {
            self.tui_scroll.top = ix.saturating_sub(visible / 2);
        }
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        let rows: Vec<AnyElement> = (top..(top + visible).min(total))
            .map(|ix| {
                let row = &self.rows[ix];
                let (text, runs) = row_text(row);
                let (text, runs) = clip(&text, &runs, cols);
                let current = matches!(row, DisRow::Instruction { current: true, .. });
                let source = matches!(row, DisRow::Source { .. });
                div()
                    .id(("disassembly-row", ix))
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .when(current, |d| d.bg(theme.debug_current_frame))
                    .when(source, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |t, _, _, cx| t.click(ix, cx)))
                    })
                    .child(styled(text, &runs, &theme))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .children(self.error_row(cx))
            .child(crate::git_tool::tui_list(
                "disassembly-rows",
                &cx.entity(),
                |this: &mut DisassemblyTool| &mut this.tui_scroll,
                top,
                total,
                cols,
                visible,
                div().flex().flex_col().children(rows).into_any_element(),
                cell,
                &self.shell.tui_bars(),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ins(address: u64, line: Option<usize>, start: bool, text: &str) -> Instruction {
        Instruction {
            address,
            reference: format!("0x{address:X}"),
            bytes: Some("48 89 b4 24".into()),
            text: text.into(),
            symbol: None,
            path: line.map(|_| PathBuf::from("/src/main.rs")),
            line,
            line_start: start,
            presentation_hint: None,
        }
    }

    #[test]
    fn source_lines_head_their_instructions() {
        let list = vec![
            ins(0x10, None, false, "nop"),
            ins(0x11, Some(6), true, "movl %eax, 0x8c(%rsp)"),
            ins(0x18, Some(6), false, "leaq 0x50(%rsp), %rsi"),
            ins(0x1d, Some(8), true, "callq 0x1 ; f at main.rs:2"),
        ];
        let rows = disassembly_rows(&list, Some(0x18), |_, line| Some(format!("line {line}")));
        let kinds: Vec<String> = rows
            .iter()
            .map(|r| match r {
                DisRow::Source { line, text, .. } => format!("src {line} {text}"),
                DisRow::Instruction {
                    address, current, ..
                } => format!("{address:x}{}", if *current { "*" } else { "" }),
            })
            .collect();
        assert_eq!(
            kinds,
            vec!["10", "src 6 line 6", "11", "18*", "src 8 line 8", "1d"]
        );
    }

    #[test]
    fn rows_print_address_bytes_and_text() {
        let (text, runs) = row_text(&DisRow::Instruction {
            address: 0x5555_5555_eb04,
            bytes: "48 89 b4 24 f0 00 00 00".into(),
            text: "movq    %rsi, 0xf0(%rsp)".into(),
            current: true,
        });
        // The bytes cut to their column.
        assert!(text.starts_with("→ 000055555555EB04  48 89 b4 24 f0 00 00   movq"));
        assert!(text.ends_with("  movq    %rsi, 0xf0(%rsp)"));
        assert_eq!(&text[runs[0].0.clone()], "000055555555EB04");
        let (text, runs) = row_text(&DisRow::Instruction {
            address: 1,
            bytes: String::new(),
            text: "callq 0x1 ; core::fmt at rt.rs:89".into(),
            current: false,
        });
        assert!(text.starts_with("  0000000000000001"));
        let comment = runs.iter().find(|(_, t)| *t == Tint::Secondary).unwrap();
        assert_eq!(&text[comment.0.clone()], "; core::fmt at rt.rs:89");
        let (text, _) = row_text(&DisRow::Source {
            path: "/src/main.rs".into(),
            line: 13,
            text: "    helper(&mut v);".into(),
        });
        assert_eq!(text, "main.rs:14  helper(&mut v);");
    }
}
