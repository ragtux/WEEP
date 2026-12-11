//! WEEP: a native Rust/GPUI code editor in the shape of JetBrains Fleet.
//!
//! `weep [path ...] [--theme <name|file>] [--zoom <level>] [--skin fleet|tui] [--size WxH]`
//! opens a folder (or a file's folder, with the file in a tab) in the
//! Fleet-style shell: the toolbar, the tool panels, the editor splits with
//! their tabs, the status bar. Settings come from `~/.config/weep/settings.json`
//! over Fleet's own file; `--theme`, `--zoom` and `--skin` override them for the run.

// A release build on Windows is a GUI program, so launching it from Explorer opens
// no console window, and closing the terminal it was started from leaves it
// running: it holds that terminal's console only while it writes to it before a
// window opens (`ParentConsole`). Debug builds stay console programs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod annotations; // M9: what other lanes hand the editor to draw
mod assets;
mod attach_popup; // M8: attach to process (agent E)
mod banner; // M10: the banner.* bands (the history lane)
mod bookmarks; // M12: the bookmark store
mod bookmarks_tool; // M12: the Bookmarks tool
mod breakpoints;
mod breakpoints_tool;
mod cargo_tool; // M9: the Cargo tool (the cargo lane)
mod code_author; // M12: the author as code vision
mod coverage; // M9: the Coverage tool (the cargo lane)
mod data_grid; // the databases pack, step 6: the data grid
mod database_store; // the databases pack: the workspace's connections, for the tool, the console and the grid
mod database_tool; // the databases pack: the Database tool (the explorer tree)
mod debug_console;
mod debug_panel; // M8: the floating debug panel (agent E)
mod debug_tool;
mod debugger;
mod desktop_entry; // Linux: the desktop entry and icon, on the user's word
mod dialog;
mod diff_view;
mod disassembly_tool; // M9: the Disassembly tool (the dap lane)
mod document;
mod drag_ghost;
mod drawer; // the panels' drawer: a panel slides open and shut (`animationEnabled`)
mod editor;
mod empty_state;
mod file_states; // M10: gone, read-only and big files as Fleet shows them
mod file_tree;
mod find;
mod focus_cycle; // `focus-next`, `focus-prev`: a component's own stops, their rings
mod frame_meter; // the frame rate counter (`weep.showFrameRate`)
mod gallery_tool; // M10: the devkit Gallery tool, its Banners page (the history lane)
mod git_tool;
mod goto;
mod hierarchy_tool; // M9: the Call Hierarchy tool (the lsp lane)
mod input;
mod js_debug; // web pack: run.json's node, nodeAttach and browser rows for vscode-js-debug
mod jump_to;
mod keymap;
mod label; // a label cut only when its box is narrower than its text
mod layout;
mod list; // every list's keys, built once (Fleet's ids in the `List` context)
mod list_popup;
mod markdown_preview;
mod memory_tool; // M9: the Memory tool (the dap lane)
mod menu;
mod menu_placement;
mod notifications;
mod open_path; // `open` (Ctrl+O) as a path prompt
mod pack; // M11: what a language's row gives the common tools
mod popup;
mod problem_store; // M12: every problem of the workspace (the Problems tool's store)
mod problems_tool; // M12: the Problems tool
mod query_output; // the databases pack: the Query Output tool (the console's log and results)
mod recent_locations; // M12: the places the caret has been (the locations lane)
mod resize_line; // Fleet's resize highlight in a hovered or dragged gap
mod run_icons;
mod run_popup;
mod run_tool;
mod rust_tools; // M9: what the seven tools share
mod scrollbar;
mod search_tool;
mod settings;
mod settings_schema;
mod settings_view;
mod skin;
mod smooth_scroll; // a scroll gliding to its target (`smoothScrolling`; plain)
mod snapshots_tool; // M10: the Snapshots tool (the history lane)
mod snippets; // M10: the snippets `insert-snippet` lists
mod spelling; // Fleet's spellchecker (`spellchecker.*`) and WEEP's autocorrect
mod stacks_tool; // M9: the Parallel Stacks tool (the dap lane)
mod start_page; // M10: Fleet's startup page (the start-forms lane)
mod structure_tool; // M12: the Symbols in File tool
mod switcher; // Ctrl+Tab's "Switch Files": the order of use, the selection, the release (plain)
mod terminal;
mod test_tool; // M9: the Tests tool (the tests lane)
mod theme;
mod tiling; // the split tree, the drop zones, the panels' halves (plain)
mod todo_tool; // M12: the TODO tool
mod tool_tab;
mod toolbar;
mod toolchain_popup; // M10: Fleet's "Toolchains" selector
mod tooltip;
mod usages;
mod vim; // vim mode (`vimEmulationEnabled`): the engine's global, the keys' route, fields
mod wheel; // the window's wheel listener: notches glide, for every view
mod window_frame; // Linux: the border and resize bands of a window WEEP decorates itself
mod workspace;
mod zoom; // Ctrl+wheel: a split's or a terminal's text, with Alt the window; the indicator

use gpui::{
    point, px, size, App, AppContext as _, Bounds, KeyBinding, Menu, MenuItem, SystemMenuType,
    TitlebarOptions, WindowBounds, WindowOptions,
};
use std::path::PathBuf;
use theme::ThemeSource;
use workspace::Workspace;

struct Args {
    paths: Vec<PathBuf>,
    theme: Option<String>,
    zoom: Option<f32>,
    skin: Option<String>,
    size: Option<(f32, f32)>,
    /// `--scratch`: open a new scratch file, as Fleet's launcher does.
    scratch: bool,
}

fn parse_args() -> Args {
    let mut args = Args {
        paths: Vec::new(),
        theme: None,
        zoom: None,
        skin: None,
        size: None,
        scratch: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--theme" => args.theme = it.next(),
            "--zoom" => args.zoom = it.next().and_then(|z| z.parse().ok()),
            "--skin" => args.skin = it.next(),
            "--scratch" => args.scratch = true,
            "--size" => {
                args.size = it.next().and_then(|s| {
                    let (w, h) = s.split_once('x')?;
                    Some((w.parse().ok()?, h.parse().ok()?))
                })
            }
            "-h" | "--help" => {
                #[cfg(all(windows, not(debug_assertions)))]
                let _console = ParentConsole::attach();
                println!(
                    "usage: weep [path ...] [--theme dark|dark_purple|light|<file.json>] [--zoom 0.7..3.0] [--skin fleet|tui] [--size WxH] [--scratch]"
                );
                std::process::exit(0);
            }
            _ => args.paths.push(PathBuf::from(a)),
        }
    }
    args
}

/// Opens a workspace window on `root` with `open` in tabs: the first one at
/// startup, more for `show-recent-workspaces`.
pub fn open_workspace_window(
    root: PathBuf,
    open: Vec<PathBuf>,
    scratch: bool,
    window_size: (f32, f32),
    cx: &mut App,
) {
    let (width, height) = window_size;
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    open_workspace_window_at(
        root,
        open,
        scratch,
        bounds,
        None,
        |_, _, _| {},
        |_, _| {},
        cx,
    );
}

/// The same at `bounds` on the screen (`display`: the display they are
/// on, where the platform counts from it), `then` run on the new workspace
/// before its first frame: a tab dragged out of a window
/// (`workspace/drag.rs`). gpui opens a window on the executor's next turn,
/// not inside this call: `after` runs once it has, told whether the window
/// opened, and is where whatever counts on the new window belongs.
#[allow(clippy::too_many_arguments)]
pub fn open_workspace_window_at(
    root: PathBuf,
    open: Vec<PathBuf>,
    scratch: bool,
    bounds: Bounds<gpui::Pixels>,
    display: Option<gpui::DisplayId>,
    then: impl FnOnce(&mut Workspace, &mut gpui::Window, &mut gpui::Context<Workspace>) + 'static,
    after: impl FnOnce(bool, &mut App) + 'static,
    cx: &mut App,
) {
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: display,
            titlebar: Some(TitlebarOptions {
                title: Some("WEEP".into()),
                // Fleet draws its own caption on Windows, and on macOS its
                // toolbar is the title bar with the traffic lights at its left
                // end (docs/fleet-probe.md, batch 1 and the fourteenth pass).
                appears_transparent: cfg!(windows) || cfg!(target_os = "macos"),
                traffic_light_position: cfg!(target_os = "macos").then(|| {
                    point(
                        px(theme::metrics::TRAFFIC_LIGHT_X),
                        px(theme::metrics::TRAFFIC_LIGHT_Y),
                    )
                }),
            }),
            // KWin ties an activation token to an application through this id.
            app_id: Some("weep".into()),
            window_decorations: window_frame::request(cx),
            window_background: window_frame::background(cx),
            window_min_size: Some(size(
                px(crate::toolbar::least_window_width(
                    cx.global::<crate::theme::Metrics>(),
                    cx,
                )),
                px(theme::metrics::WINDOW_MIN_HEIGHT),
            )),
            ..Default::default()
        },
        move |window, cx| {
            probe_keys(window, cx);
            cx.new(|cx| {
                let mut workspace = Workspace::new(root, open, scratch, window, cx);
                then(&mut workspace, window, cx);
                workspace
            })
        },
    );
    // Dropping the task would cancel the window.
    cx.spawn(async move |cx: &mut gpui::AsyncApp| {
        let result = opening.await;
        if let Err(e) = &result {
            #[cfg(all(windows, not(debug_assertions)))]
            let _console = ParentConsole::attach();
            eprintln!("weep: cannot open a window: {e:#}");
        }
        cx.update(|cx| after(result.is_ok(), cx));
    })
    .detach();
}

/// A mouse step of `WEEP_KEYS` as the events a real pointer would send.
fn probe_mouse(step: &str) -> Option<Vec<gpui::PlatformInput>> {
    use gpui::{
        point, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
        ScrollDelta, ScrollEvent,
    };
    let (kind, args) = step.split_once(':')?;
    // `shift-click:` and `alt-click:` hold the modifier through the click.
    let (modifiers, kind) = match kind {
        "shift-click" => (Modifiers::shift(), "click"),
        "alt-click" => (Modifiers::alt(), "click"),
        _ => (Modifiers::default(), kind),
    };
    let n: Vec<f32> = args
        .split(';')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    let at = |i: usize| point(px(n[i]), px(n[i + 1]));
    let hover = |p, pressed_button| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position: p,
            pressed_button,
            modifiers,
        })
    };
    let press_n = |p, button, click_count| {
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: p,
            modifiers,
            click_count,
            first_mouse: false,
        })
    };
    let release_n = |p, button, click_count| {
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: p,
            modifiers,
            click_count,
        })
    };
    let press = |p, button| press_n(p, button, 1);
    let release = |p, button| release_n(p, button, 1);
    Some(match (kind, n.len()) {
        ("move", 2) => vec![hover(at(0), None)],
        ("click", 2) => vec![
            hover(at(0), None),
            press(at(0), MouseButton::Left),
            release(at(0), MouseButton::Left),
        ],
        ("dclick", 2) => vec![
            hover(at(0), None),
            press(at(0), MouseButton::Left),
            release(at(0), MouseButton::Left),
            press_n(at(0), MouseButton::Left, 2),
            release_n(at(0), MouseButton::Left, 2),
        ],
        ("rclick", 2) => vec![
            hover(at(0), None),
            press(at(0), MouseButton::Right),
            release(at(0), MouseButton::Right),
        ],
        ("scroll", 3) => vec![
            hover(at(0), None),
            PlatformInput::Scroll(ScrollEvent {
                position: at(0),
                delta: ScrollDelta::Pixels(point(px(0.), px(n[2]))),
                modifiers: Modifiers::default(),
                touch_phase: Default::default(),
                source: Default::default(),
            }),
        ],
        ("drag", 4) | ("hold", 4) => {
            let mut events = vec![hover(at(0), None), press(at(0), MouseButton::Left)];
            for i in 1..=8 {
                let t = i as f32 / 8.;
                let p = point(px(n[0] + (n[2] - n[0]) * t), px(n[1] + (n[3] - n[1]) * t));
                events.push(hover(p, Some(MouseButton::Left)));
            }
            if kind == "drag" {
                events.push(release(at(2), MouseButton::Left));
            }
            events
        }
        _ => return None,
    })
}

/// `WEEP_KEYS`: keystrokes sent to a new window once it is up, for the
/// screenshot probes on a machine where no input can be scripted. Comma
/// separated, in gpui's spelling (`cmd-shift-p`, `down`, `escape`; `comma`
/// stands for `,` as in `cmd-comma`); `type:text` types text, `wait:ms`
/// pauses (each step waits 300 ms). Mouse steps take window coordinates in
/// logical pixels, split by `;`: `move:x;y` hovers, `click:x;y`,
/// `dclick:x;y` (a double click), `rclick:x;y`, `shift-click:x;y` and
/// `alt-click:x;y` (the modifier held through the click), `scroll:x;y;dy` turns the wheel by `dy` pixels (negative
/// scrolls down) and `drag:x1;y1;x2;y2` presses, moves in steps and releases
/// (`hold:` the same without the release, to see what is dragged).
fn probe_keys(window: &mut gpui::Window, cx: &mut App) {
    let Ok(keys) = std::env::var("WEEP_KEYS") else {
        return;
    };
    window
        .spawn(cx, async move |cx| {
            let executor = cx.background_executor().clone();
            let pause = |ms| executor.timer(std::time::Duration::from_millis(ms));
            pause(1500).await;
            for step in keys.split(',').map(str::trim).filter(|k| !k.is_empty()) {
                if let Some(ms) = step.strip_prefix("wait:") {
                    pause(ms.parse().unwrap_or(500)).await;
                    continue;
                }
                if let Some(events) = probe_mouse(step) {
                    for event in events {
                        let _ = cx.update(|window, cx| window.dispatch_event(event, cx));
                        pause(30).await;
                    }
                    pause(300).await;
                    continue;
                }
                let step = step.replace("-comma", "-,");
                let step = if step == "comma" { "," } else { step.as_str() };
                let strokes: Vec<String> = match step.strip_prefix("type:") {
                    Some(text) => text
                        .chars()
                        .map(|c| match c {
                            ' ' => "space".to_string(),
                            c => c.to_string(),
                        })
                        .collect(),
                    None => vec![step.to_string()],
                };
                for stroke in strokes {
                    // Parsed with the host the app runs on (`secondary-`).
                    let parsed = cx.update(|window, cx| {
                        let os = cx.platform_info().os;
                        gpui::Keystroke::parse_with_os(&stroke, os).map(|k| {
                            window.dispatch_keystroke(k, cx);
                        })
                    });
                    match parsed {
                        // The window is gone.
                        Err(_) | Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            #[cfg(all(windows, not(debug_assertions)))]
                            let _console = ParentConsole::attach();
                            eprintln!("weep: WEEP_KEYS: {stroke}: {e}");
                        }
                    }
                }
                pause(300).await;
            }
        })
        .detach();
}

/// macOS: the menu bar starts with the application menu alone (the startup
/// page's); a workspace window adds Fleet's nine menus after it
/// (`Workspace::set_native_menus`: File, Edit, View, Goto, Code, Run, Git,
/// Window, Help, as Fleet's bar shows them). The application menu's rows are
/// the system's usual ones, an estimate until Fleet's own is captured. A workspace answers About,
/// Settings and Quit; the app answers Quit itself when none has the focus
/// (it asks about every window's unsaved files too), and the Hide rows
/// always.
fn mac_app_menu(cx: &mut App) {
    cx.on_action(|_: &actions::Quit, cx| workspace::closing::quit(None, cx));
    cx.on_action(|_: &actions::HideApp, cx| cx.hide());
    cx.on_action(|_: &actions::HideOtherApps, cx| cx.hide_other_apps());
    cx.on_action(|_: &actions::ShowAllApps, cx| cx.unhide_other_apps());
    // The menu shows each row's chord from these bindings.
    cx.bind_keys([
        KeyBinding::new("cmd-q", actions::Quit, None),
        KeyBinding::new("cmd-h", actions::HideApp, None),
        KeyBinding::new("alt-cmd-h", actions::HideOtherApps, None),
    ]);
    cx.set_menus(vec![app_menu()]);
}

/// The application menu, first in the bar of every window.
pub fn app_menu() -> Menu {
    Menu::new("WEEP").items([
        MenuItem::action("About WEEP", actions::About),
        MenuItem::separator(),
        MenuItem::action("Settings…", actions::OpenSettings),
        MenuItem::separator(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action("Hide WEEP", actions::HideApp),
        MenuItem::action("Hide Others", actions::HideOtherApps),
        MenuItem::action("Show All", actions::ShowAllApps),
        MenuItem::separator(),
        MenuItem::action("Quit WEEP", actions::Quit),
    ])
}

/// Writes stdout and stderr to the terminal WEEP was started from, if any,
/// while it lives. A GUI program gets no console of its own, and one attached
/// for good would end WEEP when that terminal closes (Windows sends its
/// processes the close event) and take the terminal's Ctrl+C: so WEEP holds it
/// only to write. Streams already redirected to a file or a pipe keep their
/// handles. From Explorer there is no parent console and this does nothing.
#[cfg(all(windows, not(debug_assertions)))]
struct ParentConsole {
    /// The standard handles before attaching, for those the console replaced.
    before: [(u32, *mut std::ffi::c_void); 3],
}

#[cfg(all(windows, not(debug_assertions)))]
#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(process_id: u32) -> i32;
    fn FreeConsole() -> i32;
    fn GetStdHandle(std_handle: u32) -> *mut std::ffi::c_void;
    fn SetStdHandle(std_handle: u32, handle: *mut std::ffi::c_void) -> i32;
}

#[cfg(all(windows, not(debug_assertions)))]
impl ParentConsole {
    /// `None` when there is no parent console, or one is attached already.
    fn attach() -> Option<ParentConsole> {
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        // STD_INPUT_HANDLE, STD_OUTPUT_HANDLE and STD_ERROR_HANDLE: -10, -11, -12.
        const STD: [u32; 3] = [-10i32 as u32, -11i32 as u32, -12i32 as u32];
        // SAFETY: none of these calls takes a pointer; a failed attach (no
        // parent console, or one held already) changes nothing.
        unsafe {
            let before = STD.map(|id| (id, GetStdHandle(id)));
            (AttachConsole(ATTACH_PARENT_PROCESS) != 0).then_some(ParentConsole { before })
        }
    }
}

#[cfg(all(windows, not(debug_assertions)))]
impl Drop for ParentConsole {
    fn drop(&mut self) {
        use std::io::Write;
        let _ = std::io::stdout().flush();
        // SAFETY: as in `attach`; the handles put back are the ones the
        // process had (null for a GUI program's unredirected streams), so
        // later writes go nowhere instead of to a freed console.
        unsafe {
            FreeConsole();
            for (id, handle) in self.before {
                if GetStdHandle(id) != handle {
                    SetStdHandle(id, handle);
                }
            }
        }
    }
}

fn main() {
    // M9: WEEP as its own test helper (`weep_run::testing`: cargo runs it
    // around a test binary, or as `RUSTDOC`, where there is no shell script).
    // It answers only to the helper's flag or variable; else WEEP goes on.
    // The helper keeps the parent console to its end; the editor lets it go.
    #[cfg(all(windows, not(debug_assertions)))]
    let console = ParentConsole::attach();
    let helper_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = weep_run::testing::helper_main(&helper_args) {
        std::process::exit(code);
    }
    #[cfg(all(windows, not(debug_assertions)))]
    drop(console);
    // Before anything starts a child process.
    weep_run::restore_sigchld();
    let args = parse_args();
    let overrides = settings::Overrides {
        theme: args
            .theme
            .or_else(|| std::env::var("WEEP_THEME").ok())
            .map(|spec| ThemeSource::parse(&spec)),
        zoom: args.zoom,
        skin: args
            .skin
            .or_else(|| std::env::var("WEEP_SKIN").ok())
            .map(|s| {
                skin::Skin::parse(&s).unwrap_or_else(|| {
                    #[cfg(all(windows, not(debug_assertions)))]
                    let _console = ParentConsole::attach();
                    eprintln!("weep: unknown skin {s:?}; using fleet");
                    skin::Skin::Fleet
                })
            }),
    };
    let given = !args.paths.is_empty() || args.scratch;
    let (root, open) = workspace::resolve_args(&args.paths);
    let scratch = args.scratch;
    let window_size = args.size.unwrap_or((1280., 800.));

    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            settings::init(overrides, cx);
            settings::watch(cx);
            workspace::closing::init(cx);
            // M10: the app ends where WEEP says: the startup page may take
            // the last window's place (`start_page::last_workspace_closed`).
            cx.set_quit_mode(gpui::QuitMode::Explicit);
            start_page::init(cx);
            breakpoints::BreakpointStore::init(cx);
            bookmarks::BookmarkStore::init(cx);
            debugger::Debugger::init(cx);
            // M9: the last coverage run's lines, for the gutter and the table.
            annotations::CoverageStore::init(cx);
            if let Err(e) = cx.text_system().add_fonts(assets::fonts()) {
                #[cfg(all(windows, not(debug_assertions)))]
                let _console = ParentConsole::attach();
                eprintln!("weep: could not register the bundled fonts: {e}");
            }
            editor::bind_keys(cx);
            file_tree::bind_keys(cx);
            input::bind_keys(cx);
            find::bind_keys(cx);
            terminal::bind_keys(cx);
            // M8: the Debug, Breakpoints and Debugger Console tools' keys.
            debug_tool::bind_keys(cx);
            // M8: the Run & Debug popup's Alt+Enter (batch 13).
            run_popup::bind_keys(cx);
            // M12: Goto's run rows debug on Alt+Enter too.
            goto::bind_keys(cx);
            let preset = cx
                .global::<settings::AppSettings>()
                .settings
                .keymap()
                .to_string();
            let keymap = keymap::load(&preset);
            keymap::bind(&keymap, cx);
            cx.set_global(keymap::Hints::from_keymap(&keymap));
            cx.bind_keys([
                KeyBinding::new("ctrl-q", actions::Quit, None),
                KeyBinding::new("up", actions::PopupUp, Some("Popup")),
                KeyBinding::new("down", actions::PopupDown, Some("Popup")),
                KeyBinding::new("left", actions::PopupLeft, Some("Popup")),
                KeyBinding::new("right", actions::PopupRight, Some("Popup")),
                KeyBinding::new("pageup", actions::PopupPageUp, Some("Popup")),
                KeyBinding::new("pagedown", actions::PopupPageDown, Some("Popup")),
                KeyBinding::new("pageup", actions::PopupPageUp, Some("SettingsTool")),
                KeyBinding::new("pagedown", actions::PopupPageDown, Some("SettingsTool")),
                KeyBinding::new("tab", actions::PopupTab, Some("Popup")),
                KeyBinding::new("shift-tab", actions::PopupBackTab, Some("Popup")),
                KeyBinding::new("enter", actions::PopupConfirm, Some("Popup")),
                KeyBinding::new("escape", actions::PopupCancel, Some("Popup")),
                KeyBinding::new("backspace", actions::PopupBackspace, Some("Popup")),
                // Ctrl+Tab's "Switch Files": Delete or Backspace closes the
                // selected row's file, Ctrl held or not (WEEP's own).
                KeyBinding::new("delete", actions::PopupDelete, Some("Switcher")),
                KeyBinding::new("ctrl-delete", actions::PopupDelete, Some("Switcher")),
                KeyBinding::new("backspace", actions::PopupDelete, Some("Switcher")),
                KeyBinding::new("ctrl-backspace", actions::PopupDelete, Some("Switcher")),
                KeyBinding::new("up", actions::PopupUp, Some("SearchTool")),
                KeyBinding::new("down", actions::PopupDown, Some("SearchTool")),
                // M10: the empty pane's recent files.
                KeyBinding::new("up", actions::PopupUp, Some("EmptyPane")),
                KeyBinding::new("down", actions::PopupDown, Some("EmptyPane")),
                KeyBinding::new("enter", actions::PopupConfirm, Some("EmptyPane")),
                // M10: the startup page's rows and its field.
                KeyBinding::new("up", actions::PopupUp, Some("StartPage")),
                KeyBinding::new("down", actions::PopupDown, Some("StartPage")),
                KeyBinding::new("enter", actions::PopupConfirm, Some("StartPage")),
                KeyBinding::new("escape", actions::PopupCancel, Some("StartPage")),
            ]);
            if cfg!(target_os = "macos") {
                mac_app_menu(cx);
            }
            // M10: Fleet's start: what the command line names, else the last
            // session's workspaces (`restoreWorkspacesOnStartup`), else the
            // startup page.
            let restore = cx
                .global::<settings::AppSettings>()
                .settings
                .restore_workspaces_on_startup();
            match start_page::startup(given, restore, layout::Layout::session()) {
                start_page::Startup::Given => {
                    open_workspace_window(root, open, scratch, window_size, cx)
                }
                start_page::Startup::Restore(roots) => {
                    for root in roots {
                        open_workspace_window(root, Vec::new(), false, window_size, cx);
                    }
                }
                start_page::Startup::StartPage => {
                    let (w, h) = window_size;
                    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
                    start_page::open(Some(bounds), cx);
                }
            }
            cx.activate(true);
        });
}
