//! M10 (start-forms): Fleet's startup page, a window with no workspace
//! (`docs/fleet-probe.md`, "M10 forms: start-forms"). Fleet shows it when
//! the last workspace window closes (`showEmptyStateOnLastClosedWindow`,
//! default true) and when it starts with no folder and nothing to reopen
//! (`restoreWorkspacesOnStartup`, default true, reopens the last session's
//! workspaces). On it: a list at the left ("Workspaces"; Fleet's
//! Connections and Join Session are remote development and collaboration,
//! which WEEP has not), the title "Workspaces" with a search button, the
//! tiles "Open..." and "New File" (Fleet's "Clone from Git..." is left out:
//! WEEP cannot clone), then the recent workspaces as rows of name and path
//! with a "⋮" menu (Copy Path, Remove from Recents), and the version.
//!
//! WEEP has no file chooser, so "Open..." (and `open`, Ctrl+O) asks for the
//! path in the prompt a workspace window's `open` shows (`open_path.rs`),
//! where Fleet opens its own file dialog; the search button's field filters
//! the rows. Closing the last window quits on Linux and Windows (gpui's
//! default, which Fleet keeps there too when the page is off); on macOS
//! the app stays without a window, as there.

use crate::actions::{OpenPath, PopupCancel, PopupConfirm, PopupDown, PopupUp, Quit};
use crate::assets::icon;
use crate::input::{InputEvent, TextInput};
use crate::layout::Layout;
use crate::menu::{ContextMenu, MenuEntry, MenuEvent};
use crate::popup::{Prompt, PromptEvent, PromptKind};
use crate::skin::{Cell, Skin};
use crate::theme::{Metrics, Theme};
use crate::workspace::empty_pane::{middle_truncated, tile};
use gpui::{
    div, point, prelude::*, px, size, AnyWindowHandle, App, Bounds, ClipboardItem, Context,
    ElementId, Entity, FocusHandle, Focusable, FontWeight, Global, Pixels, Point, SharedString,
    Subscription, Window, WindowBounds, WindowId, WindowOptions,
};
use std::path::PathBuf;

/// Whether closing the last window quits the app when nothing takes its
/// place (gpui's default: not on macOS).
pub const LAST_WINDOW_QUITS: bool = cfg!(not(target_os = "macos"));

/// What WEEP opens when it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Startup {
    /// The folder (and files) the command line named, or the current
    /// folder for `--scratch`.
    Given,
    /// The last session's workspaces (`restoreWorkspacesOnStartup`).
    Restore(Vec<PathBuf>),
    /// Nothing named and nothing to reopen: the startup page.
    StartPage,
}

/// Fleet's choice at startup: what the command line names wins; else the
/// last session's workspaces when the setting is on and there are any;
/// else the startup page.
pub fn startup(given: bool, restore: bool, session: Vec<PathBuf>) -> Startup {
    if given {
        Startup::Given
    } else if restore && !session.is_empty() {
        Startup::Restore(session)
    } else {
        Startup::StartPage
    }
}

/// What follows the last workspace window's closing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterLast {
    /// The startup page opens (`showEmptyStateOnLastClosedWindow`).
    StartPage,
    /// The app quits (the setting off, on Linux and Windows).
    Quit,
    /// Nothing: another window is open, or macOS keeps the app.
    Nothing,
}

/// `others`: windows still open besides the closed one (a startup page).
pub fn after_last(show_start_page: bool, others: usize, last_window_quits: bool) -> AfterLast {
    if others > 0 {
        AfterLast::Nothing
    } else if show_start_page {
        AfterLast::StartPage
    } else if last_window_quits {
        AfterLast::Quit
    } else {
        AfterLast::Nothing
    }
}

/// What changed in the set of open workspace windows, for `session.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionChange {
    /// A workspace window opened.
    Opened,
    /// A workspace window closed; `quits`: it was the last and the app
    /// quits after it (`showEmptyStateOnLastClosedWindow` off).
    Closed { quits: bool },
    /// The app quits with what is open now (Ctrl+Q, or the startup page
    /// closed).
    Quit,
}

/// The `session.json` to write after `change`, and whether it is the
/// session for good (what follows in this run writes nothing more). It is
/// written at every change, so a crash or a kill reopens what was open.
/// `open`: the workspaces open after the change, in the order they opened;
/// `closed`: the one that closed; `settled`: the session was already
/// written for good (a quit is under way, and its windows' closing must not
/// write the set emptying). A last window that quits is the session; one
/// that leaves the startup page leaves nothing open, so the startup page
/// opens next time, as Fleet's did after it was quit from its startup page.
pub fn session_after(
    change: SessionChange,
    open: Vec<PathBuf>,
    closed: Option<PathBuf>,
    settled: bool,
) -> Option<(Vec<PathBuf>, bool)> {
    if settled {
        return None;
    }
    Some(match change {
        SessionChange::Opened | SessionChange::Closed { quits: false } => (open, false),
        SessionChange::Closed { quits: true } => (closed.into_iter().collect(), true),
        SessionChange::Quit => (open, true),
    })
}

/// The rows the search field leaves: those whose name or path holds the
/// query, any case.
pub fn filter_rows(rows: &[PathBuf], query: &str) -> Vec<PathBuf> {
    let query = query.trim().to_lowercase();
    rows.iter()
        .filter(|p| query.is_empty() || p.display().to_string().to_lowercase().contains(&query))
        .cloned()
        .collect()
}

/// The startup windows open, and whether the app is quitting.
#[derive(Default)]
struct StartPages {
    windows: Vec<WindowId>,
}

impl Global for StartPages {}

/// Watches the startup windows close.
pub fn init(cx: &mut App) {
    cx.set_global(StartPages::default());
    cx.on_window_closed(|cx, id| {
        let pages = &mut cx.global_mut::<StartPages>().windows;
        let Some(ix) = pages.iter().position(|w| *w == id) else {
            return;
        };
        pages.remove(ix);
        // The last window of all: the app ends where the platform's do.
        if cx.windows().is_empty() && LAST_WINDOW_QUITS {
            cx.quit();
        }
    })
    .detach();
}

/// The last workspace window closed: the startup page, a quit, or nothing.
pub fn last_workspace_closed(bounds: Option<Bounds<Pixels>>, cx: &mut App) {
    let show = cx
        .global::<crate::settings::AppSettings>()
        .settings
        .show_empty_state_on_last_closed_window();
    match after_last(show, cx.windows().len(), LAST_WINDOW_QUITS) {
        // Not inside the closing window's update.
        AfterLast::StartPage => cx.defer(move |cx| open(bounds, cx)),
        AfterLast::Quit => cx.quit(),
        AfterLast::Nothing => {}
    }
}

/// Opens a startup window, `bounds` or the size a workspace opens at.
pub fn open(bounds: Option<Bounds<Pixels>>, cx: &mut App) {
    let bounds = bounds.unwrap_or_else(|| Bounds::centered(None, size(px(1280.), px(800.)), cx));
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("WEEP".into()),
                appears_transparent: cfg!(windows) || cfg!(target_os = "macos"),
                traffic_light_position: cfg!(target_os = "macos").then(|| {
                    point(
                        px(crate::theme::metrics::TRAFFIC_LIGHT_X),
                        px(crate::theme::metrics::TRAFFIC_LIGHT_Y),
                    )
                }),
            }),
            app_id: Some("weep".into()),
            window_decorations: crate::window_frame::request(cx),
            window_background: crate::window_frame::background(cx),
            window_min_size: Some(size(
                px(crate::toolbar::least_window_width(
                    cx.global::<crate::theme::Metrics>(),
                    cx,
                )),
                px(crate::theme::metrics::WINDOW_MIN_HEIGHT),
            )),
            ..Default::default()
        },
        |window, cx| {
            let page = cx.new(|cx| StartPage::new(window, cx));
            let focus = page.read(cx).focus.clone();
            focus.focus(window, cx);
            page
        },
    );
    // gpui opens the window on the executor's next turn; dropping the task
    // would cancel it.
    cx.spawn(async move |cx: &mut gpui::AsyncApp| match opening.await {
        Ok(handle) => cx.update(|cx| {
            let id = handle.window_id();
            if cx.has_global::<StartPages>() {
                cx.global_mut::<StartPages>().windows.push(id);
            }
        }),
        Err(e) => eprintln!("weep: cannot open a window: {e:#}"),
    })
    .detach();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldMode {
    /// The search button: a filter over the rows.
    Filter,
}

pub struct StartPage {
    focus: FocusHandle,
    window: AnyWindowHandle,
    workspaces: Vec<PathBuf>,
    selected: usize,
    field: Option<(FieldMode, Entity<TextInput>, Subscription)>,
    /// "Open...": the path prompt under the bar.
    prompt: Option<Entity<Prompt>>,
    menu: Option<Entity<ContextMenu>>,
}

impl Focusable for StartPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl StartPage {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        StartPage {
            focus: cx.focus_handle(),
            window: window.window_handle(),
            workspaces: Layout::recent_workspaces(),
            selected: 0,
            field: None,
            prompt: None,
            menu: None,
        }
    }

    fn rows(&self, cx: &App) -> Vec<PathBuf> {
        match &self.field {
            Some((FieldMode::Filter, input, _)) => {
                filter_rows(&self.workspaces, input.read(cx).text())
            }
            _ => self.workspaces.clone(),
        }
    }

    /// Opens `root` (with `files`) in a workspace window of this one's
    /// size, then closes this one: the new window comes first, so the app
    /// never stands without one, and this one stays if it cannot open.
    fn open_root(
        &mut self,
        root: PathBuf,
        files: Vec<PathBuf>,
        scratch: bool,
        cx: &mut Context<Self>,
    ) {
        let window = self.window;
        cx.defer(move |cx| {
            let size = window
                .update(cx, |_, window, _| window.bounds().size)
                .map(|s| (f32::from(s.width), f32::from(s.height)))
                .unwrap_or((1280., 800.));
            let bounds = Bounds::centered(None, gpui::size(px(size.0), px(size.1)), cx);
            // Only once the new window is there: gpui opens it on the
            // executor's next turn.
            let after = move |opened, cx: &mut App| {
                if opened {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
            };
            crate::open_workspace_window_at(
                root,
                files,
                scratch,
                bounds,
                None,
                |_, _, _| {},
                after,
                cx,
            );
        });
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(root) = self.rows(cx).get(self.selected).cloned() {
            self.open_root(root, Vec::new(), false, cx);
        }
    }

    /// "New File": a scratch file in a window whose workspace is the
    /// scratch folder (Fleet opens an "Untitled" tab with no workspace).
    fn new_file(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = weep_settings::weep_config_dir().map(|d| d.join("scratches")) else {
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        self.open_root(dir, Vec::new(), true, cx);
    }

    fn show_field(&mut self, mode: FieldMode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((open, input, _)) = &self.field {
            if *open == mode {
                input.read(cx).focus_handle(cx).focus(window, cx);
                return;
            }
        }
        let placeholder = match mode {
            FieldMode::Filter => "Search",
        };
        let input = cx.new(|cx| TextInput::new(placeholder, cx));
        let sub = cx.subscribe_in(&input, window, Self::on_field);
        input.read(cx).focus_handle(cx).focus(window, cx);
        self.field = Some((mode, input, sub));
        self.selected = 0;
        cx.notify();
    }

    fn hide_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field = None;
        self.selected = 0;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn on_field(
        &mut self,
        _: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.field.is_none() {
            return;
        }
        match event {
            InputEvent::Changed => {
                self.selected = 0;
                cx.notify();
            }
            InputEvent::Cancel => self.hide_field(window, cx),
            // The search field's Enter opens the row it leaves selected.
            InputEvent::Submit { .. } => self.open_selected(cx),
            InputEvent::Tab { .. } => {}
        }
    }

    /// "Open..." and `open`: the path prompt, on the home folder (the page
    /// has no folder of its own). A folder opens as a workspace in this
    /// window's place, a file in its folder's; a path that is not there
    /// keeps the prompt open and says so.
    fn show_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let base = crate::open_path::home().unwrap_or_else(|| PathBuf::from("/"));
        let initial = crate::open_path::initial_text(&base);
        let prompt =
            cx.new(|cx| Prompt::new(PromptKind::OpenPath { base }, &initial, Vec::new(), cx));
        cx.subscribe_in(
            &prompt,
            window,
            |this, prompt, event: &PromptEvent, window, cx| {
                if this.prompt.as_ref() != Some(prompt) {
                    return;
                }
                match event {
                    PromptEvent::Confirm { text, .. } => {
                        let PromptKind::OpenPath { base } = prompt.read(cx).kind.clone() else {
                            return;
                        };
                        let home = crate::open_path::home();
                        match crate::open_path::target(text, &base, home.as_deref()) {
                            crate::open_path::Target::Folder(root) => {
                                this.prompt = None;
                                this.open_root(root, Vec::new(), false, cx);
                            }
                            crate::open_path::Target::File(path) => {
                                this.prompt = None;
                                let (root, files) = crate::workspace::resolve_args(&[path]);
                                this.open_root(root, files, false, cx);
                            }
                            crate::open_path::Target::Missing => prompt
                                .update(cx, |p, cx| p.set_error(crate::open_path::NOT_FOUND, cx)),
                        }
                    }
                    PromptEvent::Cancel => {
                        this.prompt = None;
                        this.focus.focus(window, cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
        prompt.read(cx).focus_handle(cx).focus(window, cx);
        self.field = None;
        self.prompt = Some(prompt);
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.rows(cx).len();
        self.selected = crate::workspace::empty_pane::step_selection(self.selected, delta, len);
        cx.notify();
    }

    fn show_menu(&mut self, root: PathBuf, at: Point<Pixels>, cx: &mut Context<Self>) {
        let copy = root.clone();
        let entries = vec![
            MenuEntry::custom("Copy Path", move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.display().to_string()))
            }),
            MenuEntry::Separator,
            MenuEntry::custom("Remove from Recents", {
                let page = cx.entity();
                move |_, cx| {
                    let root = root.clone();
                    page.update(cx, |this, cx| {
                        Layout::forget(&root);
                        this.workspaces.retain(|w| *w != root);
                        this.selected = 0;
                        cx.notify();
                    })
                }
            }),
        ];
        let menu = cx.new(|cx| ContextMenu::new(entries, at, Some(self.focus.clone()), cx));
        cx.subscribe(&menu, |this, menu, _: &MenuEvent, cx| {
            if this.menu.as_ref() == Some(&menu) {
                this.menu = None;
                cx.notify();
            }
        })
        .detach();
        let handle = menu.read(cx).focus_handle(cx);
        self.menu = Some(menu);
        cx.defer(move |cx| {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, cx| handle.focus(window, cx));
            }
        });
        cx.notify();
    }

    fn render_field(
        &self,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
    ) -> Option<gpui::AnyElement> {
        let (_, input, _) = self.field.as_ref()?;
        let border = crate::theme::device_line(window, m.input_focus_border);
        Some(
            div()
                .mt(px(m.start_section_gap))
                .h(px(crate::popup::PROMPT_FIELD_HEIGHT * m.zoom))
                .px(px(m.find_bar_pad_left))
                .flex()
                .items_center()
                .rounded(px(m.input_radius))
                .bg(theme.input_bg)
                .relative()
                .border(border)
                .border_color(theme.input_focus_border)
                .child(crate::dialog::focus_ring(
                    border,
                    m.focus_outline,
                    m.input_radius,
                    theme.input_focus_outline,
                ))
                .child(div().flex_1().min_w_0().h_full().child(input.clone()))
                .into_any_element(),
        )
    }

    fn render_fleet(
        &self,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let page = cx.entity();
        let rows = self.rows(cx);
        let selected = self.selected.min(rows.len().saturating_sub(1));
        let left = div().w(px(m.start_list_width)).flex_shrink_0().child(
            div()
                .h(px(m.start_row))
                .relative()
                .rounded(px(m.popup_row_radius))
                .bg(theme.list_bg_selected)
                .child(
                    div()
                        .absolute()
                        .left(px(m.start_list_icon_inset))
                        .top_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .child(icon("weep/folder", m.icon_size, theme.icon_primary)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(m.start_list_label_inset))
                        .top_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .text_color(theme.text_primary)
                        .child("Workspaces"),
                ),
        );
        let search = page.clone();
        let title = div()
            .h(px(m.start_row))
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .text_size(px(m.start_title_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Workspaces"),
            )
            .child(
                crate::toolbar::icon_button("start-search", "expui/general/search", theme, m)
                    .size(px(m.start_more))
                    .on_click(move |_, window, cx| {
                        search.update(cx, |this, cx| {
                            this.show_field(FieldMode::Filter, window, cx)
                        })
                    }),
            );
        let (open, new) = (page.clone(), page.clone());
        let tiles = div()
            .mt(px(m.start_section_gap))
            .flex()
            .gap(px(m.start_tile_gap))
            .child(
                tile(
                    "start-open".into(),
                    icon("weep/folder", m.icon_size, theme.icon_primary).into_any_element(),
                    "Open...",
                    theme,
                    m,
                )
                .flex_1()
                .min_w_0()
                .on_click(move |_, window, cx| {
                    open.update(cx, |this, cx| this.show_open(window, cx))
                }),
            )
            .child(
                tile(
                    "start-new-file".into(),
                    icon("expui/general/add", m.icon_size, theme.icon_primary).into_any_element(),
                    "New File",
                    theme,
                    m,
                )
                .flex_1()
                .min_w_0()
                .on_click(move |_, _, cx| new.update(cx, |this, cx| this.new_file(cx))),
            )
            // Fleet's third tile, "Clone from Git...", holds its place.
            .child(div().flex_1().min_w_0().px(px(m.tile_pad)));
        let list = div()
            .mt(px(m.start_section_gap))
            .flex()
            .flex_col()
            .gap(px(m.start_ws_row_gap))
            .children(rows.into_iter().enumerate().map(|(ix, root)| {
                let name = root
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| root.display().to_string());
                let path = root.display().to_string();
                let (click, hover, more) = (page.clone(), page.clone(), page.clone());
                let more_root = root.clone();
                div()
                    .id(ElementId::NamedInteger("start-ws".into(), ix as u64))
                    .group("start-ws")
                    .h(px(m.start_ws_row))
                    .relative()
                    .px(px(m.start_ws_pad_x))
                    .pt(px(m.start_ws_pad_top))
                    .rounded(px(m.popup_row_radius))
                    .cursor_pointer()
                    .when(ix == selected, |d| d.bg(theme.list_bg_focused))
                    .when(ix != selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_mouse_move(move |_, _, cx| {
                        hover.update(cx, |this, cx| {
                            if this.selected != ix {
                                this.selected = ix;
                                cx.notify();
                            }
                        })
                    })
                    .on_click(move |_, _, cx| {
                        click.update(cx, |this, cx| {
                            this.selected = ix;
                            this.open_selected(cx);
                        })
                    })
                    .child(
                        div()
                            .h(px(m.start_ws_line))
                            .pr(px(m.start_more + m.start_more_right))
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(theme.text_primary)
                            .child(name),
                    )
                    .child(
                        div()
                            .h(px(m.start_ws_line))
                            .flex()
                            .items_center()
                            .child(middle_truncated(&path, theme.text_primary)),
                    )
                    .child(
                        div()
                            .id(ElementId::NamedInteger("start-ws-more".into(), ix as u64))
                            .absolute()
                            .top(px(m.start_more_top))
                            .right(px(m.start_more_right))
                            .size(px(m.start_more))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(m.popup_row_radius))
                            .hover(|s| s.bg(theme.ghost_hovered))
                            .child(icon(
                                "expui/general/moreVertical",
                                m.icon_size,
                                theme.icon_primary,
                            ))
                            .on_click(move |event, _, cx| {
                                cx.stop_propagation();
                                let root = more_root.clone();
                                more.update(cx, |this, cx| {
                                    this.show_menu(root, event.position(), cx)
                                })
                            }),
                    )
            }));
        let main = div()
            .w(px(m.tiles_width))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(title)
            .child(tiles)
            .children(self.render_field(theme, m, window))
            .child(list);
        div()
            .flex_1()
            .min_h_0()
            .mx(px(m.island_margin))
            .mr(px(m.island_margin_right))
            .bg(theme.island_background)
            .rounded(px(m.island_radius))
            .overflow_hidden()
            .relative()
            .child(
                div()
                    .size_full()
                    .pt(px(m.start_top))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(m.start_column_gap))
                            .child(left)
                            .child(main),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .right(px(m.start_version_inset))
                    .bottom(px(m.start_version_bottom))
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(format!(
                        "Version {}",
                        env!("CARGO_PKG_VERSION")
                    ))),
            )
            .into_any_element()
    }

    /// The tui form: a box titled "Workspaces" centred in the window, its
    /// two buttons, a rule, the rows (name, the path dim after it, the
    /// selected one filled), the key hints in the bottom edge.
    fn render_tui(&self, theme: &Theme, m: &Metrics, cx: &Context<Self>) -> gpui::AnyElement {
        let cell = Cell::current(cx);
        let page = cx.entity();
        let rows = self.rows(cx);
        let selected = self.selected.min(rows.len().saturating_sub(1));
        let cols: usize = 72;
        let list_rows = rows.len().clamp(1, 16);
        let field_rows = usize::from(self.field.is_some()) * 2;
        let height = 2 + 1 + 1 + field_rows + list_rows;
        let (open, new) = (page.clone(), page.clone());
        let buttons = div()
            .flex()
            .pl(cell.cols(1))
            .gap(cell.cols(2))
            .child(
                crate::skin::button("start-open", "Open...", false, theme, cell).on_click(
                    move |_, window, cx| open.update(cx, |this, cx| this.show_open(window, cx)),
                ),
            )
            .child(
                crate::skin::button("start-new-file", "New File", false, theme, cell)
                    .on_click(move |_, _, cx| new.update(cx, |this, cx| this.new_file(cx))),
            );
        let inner = cols - 2;
        let list =
            div()
                .flex()
                .flex_col()
                .children(
                    rows.into_iter()
                        .enumerate()
                        .take(list_rows)
                        .map(|(ix, root)| {
                            let name = root
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let name_cols = Cell::text_cols(&name);
                            let path = crate::skin::fit_text(
                                &root.display().to_string(),
                                inner.saturating_sub(name_cols + 3),
                            );
                            let click = page.clone();
                            div()
                                .id(ElementId::NamedInteger("start-ws".into(), ix as u64))
                                .h(px(cell.h))
                                .flex()
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .when(ix == selected, |d| d.bg(theme.list_bg_focused))
                                .child(div().w(cell.cols(1)))
                                .child(div().text_color(theme.text_primary).child(name))
                                .child(div().w(cell.cols(2)))
                                .child(div().text_color(theme.text_tertiary).child(path))
                                .on_click(move |_, _, cx| {
                                    click.update(cx, |this, cx| {
                                        this.selected = ix;
                                        this.open_selected(cx);
                                    })
                                })
                        }),
                );
        let field = self.field.as_ref().map(|(_, input, _)| {
            div()
                .flex()
                .flex_col()
                .child(div().h(px(cell.h)))
                .child(div().h(px(cell.h)).child(input.clone()))
        });
        let body = div()
            .flex()
            .flex_col()
            .child(buttons)
            .children(field)
            .child(div().h(px(cell.h)))
            .child(list)
            .into_any_element();
        let b = crate::skin::boxed(
            cell,
            cols,
            height,
            vec![crate::skin::title("Workspaces", theme.text_primary)],
            vec![2 + field_rows],
            body,
            theme.island_background,
            theme.border,
            theme,
            *m,
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .child(b)
            .into_any_element()
    }
}

impl Render for StartPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let tui = Skin::current(cx) == Skin::Tui;
        let body = if tui {
            self.render_tui(&theme, &m, cx)
        } else {
            self.render_fleet(&theme, &m, window, cx)
        };
        div()
            .key_context("StartPage")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &PopupUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &PopupDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &PopupConfirm, _, cx| this.open_selected(cx)))
            .on_action(cx.listener(|this, _: &PopupCancel, window, cx| this.hide_field(window, cx)))
            // `open` (Ctrl+O): "Open..."'s prompt.
            .on_action(cx.listener(|this, _: &OpenPath, window, cx| this.show_open(window, cx)))
            // `quit` (Ctrl+Q): the workspace windows' question, if any.
            .on_action(|_: &crate::actions::CaptionClose, window, _| window.remove_window())
            .on_action(|_: &Quit, window, cx| {
                crate::workspace::closing::quit(Some(window.window_handle().window_id()), cx)
            })
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme.background_primary)
            .map(|d| crate::window_frame::rounded(d, window, cx))
            .font_family(if tui {
                theme.mono_font.clone()
            } else {
                theme.ui_font.clone()
            })
            .text_size(px(m.ui_font_size))
            .text_color(theme.text_primary)
            .child(crate::toolbar::render_bare(
                crate::toolbar::Caption::of(window),
                cfg!(target_os = "macos") && !window.is_fullscreen(),
                window.is_maximized(),
                &theme,
                &m,
            ))
            .child(body)
            // Fleet keeps the status bar's row, empty.
            .when(!tui, |d| {
                d.child(div().h(px(m.status_bar_height)).flex_shrink_0())
            })
            .children(self.prompt.clone())
            .children(self.menu.clone())
            .children(crate::window_frame::render(&theme, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_follows_fleets_keys() {
        let session = vec![PathBuf::from("/w/a")];
        assert_eq!(startup(true, true, session.clone()), Startup::Given);
        assert_eq!(
            startup(false, true, session.clone()),
            Startup::Restore(session.clone())
        );
        assert_eq!(startup(false, false, session), Startup::StartPage);
        assert_eq!(startup(false, true, Vec::new()), Startup::StartPage);
    }

    #[test]
    fn after_the_last_workspace() {
        assert_eq!(after_last(true, 0, true), AfterLast::StartPage);
        assert_eq!(after_last(true, 0, false), AfterLast::StartPage);
        assert_eq!(after_last(false, 0, true), AfterLast::Quit);
        assert_eq!(after_last(false, 0, false), AfterLast::Nothing);
        assert_eq!(after_last(true, 1, true), AfterLast::Nothing);
        assert_eq!(after_last(false, 1, true), AfterLast::Nothing);
    }

    #[test]
    fn the_session_follows_every_window() {
        use SessionChange::*;
        let a = PathBuf::from("/w/a");
        let b = PathBuf::from("/w/b");
        // Opening and closing write what is open, so a kill reopens it.
        assert_eq!(
            session_after(Opened, vec![a.clone(), b.clone()], None, false),
            Some((vec![a.clone(), b.clone()], false))
        );
        assert_eq!(
            session_after(
                Closed { quits: false },
                vec![b.clone()],
                Some(a.clone()),
                false
            ),
            Some((vec![b.clone()], false))
        );
        // The last window to the startup page: nothing open.
        assert_eq!(
            session_after(Closed { quits: false }, vec![], Some(b.clone()), false),
            Some((vec![], false))
        );
        // The last window that quits is the session, for good.
        assert_eq!(
            session_after(Closed { quits: true }, vec![], Some(b.clone()), false),
            Some((vec![b.clone()], true))
        );
        // A quit writes what is open (none from the startup page), for good.
        assert_eq!(
            session_after(Quit, vec![a.clone(), b.clone()], None, false),
            Some((vec![a.clone(), b.clone()], true))
        );
        assert_eq!(
            session_after(Quit, vec![], None, false),
            Some((vec![], true))
        );
        // Once settled, the quit's own closings write nothing.
        assert_eq!(
            session_after(Closed { quits: false }, vec![], Some(a), true),
            None
        );
        assert_eq!(session_after(Quit, vec![b], None, true), None);
    }

    #[test]
    fn the_filter_matches_name_or_path_in_any_case() {
        let rows = vec![PathBuf::from("/home/u/Weep"), PathBuf::from("/srv/fleet")];
        assert_eq!(
            filter_rows(&rows, "weep"),
            vec![PathBuf::from("/home/u/Weep")]
        );
        assert_eq!(filter_rows(&rows, "SRV"), vec![PathBuf::from("/srv/fleet")]);
        assert_eq!(filter_rows(&rows, "  ").len(), 2);
        assert!(filter_rows(&rows, "nothing").is_empty());
    }
}
