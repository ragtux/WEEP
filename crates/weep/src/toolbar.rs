//! The row above the islands: Fleet's top bar. Left to right: the logo,
//! the main menu, the three panel toggles, a separator, the tools grid and
//! the collaboration button; the window title (workspace name and git
//! branch) centred on the window; the smart mode, run, search, notifications
//! and settings buttons on the right. On Windows the toolbar is also the
//! window's caption: the three caption buttons sit at its right end and the
//! empty parts drag the window (`docs/fleet-probe.md`, batch 1). On macOS
//! the toolbar is the window's title bar too: the system's traffic lights sit
//! at its left end in place of the logo and the main menu button (the main
//! menu has no button there), and the empty parts drag the window and zoom it
//! on a double click (fourteenth pass).

use crate::actions::{
    GotoEverything, GotoTool, OpenSettings, RunAndDebug, ShowMainMenu, ToggleNotifications,
};
use crate::assets::icon;
use crate::skin::{self, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    div, prelude::*, px, AnyElement, App, DispatchPhase, Div, ElementId, HitboxBehavior, Hsla,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba, SharedString,
    Stateful, Window, WindowControlArea,
};

/// M10 (start-forms): the bar over the startup page, which has no workspace:
/// the logo (not on macOS, as the workspace's bar), the system's controls
/// (Windows' caption buttons, room for macOS's traffic lights and its drag
/// area). Fleet's bar there keeps its menu, panel toggles, Tools, search,
/// bell and settings (`f-startpage.png`); WEEP's would do nothing without a
/// workspace, so it leaves them out.
pub fn render_bare(
    caption: bool,
    traffic_lights: bool,
    maximized: bool,
    theme: &Theme,
    m: &Metrics,
) -> impl IntoElement {
    let theme = theme.clone();
    let m = *m;
    skin::with_window(move |window, cx| {
        let empty = traffic_lights.then(|| empty_part(window, cx));
        let tui = Skin::current(cx) == Skin::Tui;
        let height = if tui {
            tui_height(window, cx)
        } else {
            px(m.toolbar_height)
        };
        div()
            .id("toolbar")
            .h(height)
            .w_full()
            .flex_shrink_0()
            .relative()
            .flex()
            .items_center()
            .pl(px(if traffic_lights {
                crate::theme::metrics::TRAFFIC_LIGHTS_WIDTH
            } else {
                m.toolbar_pad_x
            }))
            .when(caption, |d| d.window_control_area(WindowControlArea::Drag))
            .children(empty)
            .when(!cfg!(target_os = "macos") && !tui, |d| {
                d.child(
                    div()
                        .size(px(m.toolbar_button))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("noto/logo", m.logo_size, theme.icon_primary)),
                )
            })
            .child(div().flex_1())
            .when(caption, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .h_full()
                        .flex_shrink_0()
                        .children([
                            caption_button(
                                "caption-minimize",
                                "weep/caption-minimize",
                                WindowControlArea::Min,
                                &theme,
                                &m,
                            ),
                            caption_button(
                                "caption-maximize",
                                if maximized {
                                    "weep/caption-restore"
                                } else {
                                    "weep/caption-maximize"
                                },
                                WindowControlArea::Max,
                                &theme,
                                &m,
                            ),
                            caption_button(
                                "caption-close",
                                "weep/caption-close",
                                WindowControlArea::Close,
                                &theme,
                                &m,
                            ),
                        ]),
                )
            })
            .into_any_element()
    })
}

/// A 28 px icon button with a hover wash: Fleet's ghost button.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon_path: &str,
    theme: &Theme,
    m: &Metrics,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(m.toolbar_button))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4. * m.zoom))
        .cursor_pointer()
        // Above the caption's drag area, so a click is the button's.
        .occlude()
        .hover(|s| s.bg(theme.ghost_hovered))
        .active(|s| s.bg(theme.ghost_pressed))
        .child(icon(icon_path, m.icon_size, theme.icon_primary))
}

pub fn separator(theme: &Theme, m: &Metrics) -> Div {
    div()
        .w(px(1.))
        .h(px(16. * m.zoom))
        .flex_shrink_0()
        .mx(px(m.toolbar_separator_margin))
        .bg(theme.separator)
}

pub struct ToolbarState {
    pub workspace_name: SharedString,
    /// The workspace menu (a click on the name): where the name's button
    /// was laid out (the menu opens under its left edge), whether the menu
    /// is open (the button then keeps its background), the click, and
    /// "Rename Workspace..."'s field in the name's place while it is open.
    pub name_menu: NameMenu,
    pub branch: Option<SharedString>,
    pub left_open: bool,
    pub bottom_open: bool,
    pub right_open: bool,
    /// Draw the caption buttons and make the bar the window's drag area.
    pub caption: bool,
    /// macOS: leave room for the traffic lights (drawn by the system) and
    /// drag the window from the bar. False in full screen, where the system
    /// hides the lights.
    pub traffic_lights: bool,
    pub maximized: bool,
    /// Shortcut hints for the toggles' tooltips, as Fleet spells them.
    pub toggle_hints: [Option<SharedString>; 3],
    /// Unread notifications: Fleet's count badge on the bell (M10 forms).
    pub unread_notifications: usize,
    /// "Mute All Notifications": the bell is crossed out (M10 forms).
    pub notifications_muted: bool,
    /// The Notifications popup is open: Fleet shows no tooltip on the bell
    /// then, though the pointer stays on it (M10 merged-tree pass, `dialogs`).
    pub notifications_open: bool,
    /// M7: the lightning button's state, and whether its card is open
    /// (the button then fills with the state's colour).
    pub smart: SmartIndicator,
    pub smart_card_open: bool,
}

/// The workspace name's button and its menu (`workspace/workspace_menu.rs`).
pub struct NameMenu {
    pub bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    pub open: bool,
    pub rename: Option<gpui::Entity<crate::input::TextInput>>,
    pub on_click: std::rc::Rc<dyn Fn(&mut Window, &mut App)>,
}

/// A toolbar button with a popup of its own under it: the main menu, Goto's
/// Tools and Everything, the branch menu, the Smart Mode card, Run & Debug.
/// (The bell is none of them: its popup stays through a press on the bell,
/// and the click's `notifications/toggle` closes it.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    MainMenu,
    Tools,
    Branch,
    SmartMode,
    Run,
    Search,
    /// The workspace name (the workspace menu).
    WorkspaceName,
}

/// The button whose popup was open when the last mouse press came down, as
/// the workspace saw it before anything heard the press. Every such popup
/// closes on a press outside it, the press on its own button included, so
/// the click that press ends must not open it again: Fleet's buttons close
/// their popup on a second click.
#[derive(Clone, Copy, Default)]
pub struct PressedOver(pub Option<Button>);

impl gpui::Global for PressedOver {}

/// Whether a click on `button` opens its popup: not when the click's own
/// press has just closed it.
pub fn click_opens(pressed_over: Option<Button>, button: Button) -> bool {
    pressed_over != Some(button)
}

fn may_open(button: Button, cx: &App) -> bool {
    click_opens(cx.try_global::<PressedOver>().and_then(|p| p.0), button)
}

/// What the lightning button shows (thirteenth pass): the icon in the
/// state's colour (the primary icon colour off, `smartMode.background.enabled`
/// on or starting, `smartMode.background.error` when a server failed), and
/// while its card is open the button filled with that colour under a bright
/// icon. The tooltip reads "Smart Mode".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmartIndicator {
    Off,
    Starting,
    On,
    Error,
}

/// Windows' own close-button hover colour (not a theme key: the system's).
fn caption_close_hover() -> Hsla {
    Rgba {
        r: 0xC4 as f32 / 255.,
        g: 0x2B as f32 / 255.,
        b: 0x1C as f32 / 255.,
        a: 1.,
    }
    .into()
}

fn caption_button(
    id: &'static str,
    icon_path: &str,
    area: WindowControlArea,
    theme: &Theme,
    m: &Metrics,
) -> Stateful<Div> {
    let close = matches!(area, WindowControlArea::Close);
    let hover_bg = if close {
        caption_close_hover()
    } else {
        theme.ghost_hovered
    };
    let hover_fg = if close {
        gpui::white()
    } else {
        theme.icon_primary
    };
    div()
        .id(id)
        .group(id)
        .w(px(m.caption_button_width))
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .hover(|s| s.bg(hover_bg))
        .active(|s| s.bg(hover_bg.opacity(0.8)))
        .window_control_area(area)
        .child(
            icon(icon_path, m.caption_glyph, theme.icon_primary)
                .group_hover(id, move |s| s.text_color(hover_fg)),
        )
}

/// How far the pointer travels with the button down before the window moves
/// (an estimate). A hand that shakes less than this still double clicks.
const MOVE_SLOP: f32 = 3.;

/// What the mouse has done on the bar's empty part, one per window.
///
/// gpui reports no event when a window loses the mouse capture. If that
/// happens without a release or a loss of focus, the press is still held
/// until the next press, release, or movement that has no left button or
/// comes during another drag, or until the bar stops being the title bar.
/// Before then, a movement that says the left button is down and is at least
/// `MOVE_SLOP` (3 px, an estimate) from the press can still move the window.
#[derive(Default)]
struct EmptyPress {
    /// The press being held, if it began on the empty part.
    held: Option<HeldPress>,
    /// The last press was a click on the empty part, so the next one there
    /// may complete a double click.
    clicked: bool,
    /// `clicked` as it was when the press being dispatched came.
    follows_click: bool,
}

struct HeldPress {
    at: Point<Pixels>,
    second_click: bool,
}

impl HeldPress {
    fn left_by(&self, at: Point<Pixels>) -> bool {
        let moved = at - self.at;
        f32::from(moved.x).hypot(f32::from(moved.y)) >= MOVE_SLOP
    }
}

impl EmptyPress {
    /// Any button went down anywhere in the window. An earlier press is over,
    /// even if its release never came. This includes the right button: macOS
    /// presses with ctrl held arrive as right presses, but their drags say
    /// the left button is down.
    fn pressed_anywhere(&mut self) {
        self.held = None;
        self.follows_click = std::mem::take(&mut self.clicked);
    }

    /// That press (`pressed_anywhere` ran first) reached the empty part.
    fn pressed_empty(&mut self, button: MouseButton, at: Point<Pixels>, click_count: usize) {
        if button == MouseButton::Left {
            self.held = Some(HeldPress {
                at,
                second_click: click_count == 2 && self.follows_click,
            });
        }
    }

    /// Whether this movement starts the window move: once per press. One
    /// without the left button, or with something else being dragged (a file
    /// from another program counts as a left drag), ends the press.
    fn moved(&mut self, at: Point<Pixels>, button: Option<MouseButton>, other_drag: bool) -> bool {
        if button != Some(MouseButton::Left) || other_drag {
            self.held = None;
            return false;
        }
        self.held.take_if(|held| held.left_by(at)).is_some()
    }

    /// Whether this release completes a double click. Any button's release
    /// ends the press: with ctrl held, macOS reports the left one's as the
    /// right one's.
    fn released(&mut self, button: MouseButton, at: Point<Pixels>, on_empty: bool) -> bool {
        let Some(held) = self.held.take() else {
            return false;
        };
        let click = button == MouseButton::Left && on_empty && !held.left_by(at);
        self.clicked = click && !held.second_click;
        click && held.second_click
    }

    /// The window lost the focus: the release may never come.
    fn interrupted(&mut self) {
        *self = Self::default();
    }
}

/// The bar's empty part where the bar is macOS's title bar: a drag moves the
/// window, a double click does what the system is set to do. It fills the bar
/// and goes behind everything else in it. What can be clicked occludes it.
fn empty_part(window: &mut Window, cx: &mut App) -> AnyElement {
    // Kept with the window's elements, so each window has its own, and it is
    // gone when the bar stops being the title bar (full screen).
    let press = window.use_keyed_state("toolbar-empty-press", cx, |window, cx| {
        cx.observe_window_activation(window, |press: &mut EmptyPress, window, _| {
            if !window.is_window_active() {
                press.interrupted();
            }
        })
        .detach();
        EmptyPress::default()
    });
    gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            // The capture phase sees every event in the window, wherever it
            // lands. A press counts only in the bubble phase, after what is
            // in front has had the chance to take it.
            window.on_mouse_event({
                let (press, hitbox) = (press.clone(), hitbox.clone());
                move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        press.update(cx, |press, _| press.pressed_anywhere());
                    } else if hitbox.is_hovered(window) {
                        press.update(cx, |press, _| {
                            press.pressed_empty(e.button, e.position, e.click_count)
                        });
                    }
                }
            });
            window.on_mouse_event({
                let press = press.clone();
                move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let other_drag = cx.has_active_drag();
                    if press.update(cx, |press, _| {
                        press.moved(e.position, e.pressed_button, other_drag)
                    }) {
                        window.start_window_move();
                    }
                }
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let on_empty = hitbox.is_hovered(window);
                if press.update(cx, |press, _| {
                    press.released(e.button, e.position, on_empty)
                }) {
                    window.titlebar_double_click();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// Renders the bar; the toggles call back through `on_toggle(index)`
/// with 0, 1, 2 for the left, bottom and right panel.
pub fn render(
    state: ToolbarState,
    theme: &Theme,
    m: &Metrics,
    on_toggle: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    on_branch: impl Fn(Point<Pixels>, &mut Window, &mut App) + Clone + 'static,
    on_smart: impl Fn(Point<Pixels>, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let theme = theme.clone();
    let m = *m;
    skin::with_window(move |window, cx| {
        let empty = state.traffic_lights.then(|| empty_part(window, cx));
        if Skin::current(cx) == Skin::Tui {
            let cell = skin::Cell::current(cx);
            render_tui(
                state, &theme, &m, cell, window, empty, on_toggle, on_branch, on_smart,
            )
            .into_any_element()
        } else {
            render_fleet(state, &theme, &m, empty, on_toggle, on_branch, on_smart)
                .into_any_element()
        }
    })
}

/// The workspace name as a button opening the workspace menu (Fleet,
/// `docs/fleet-probe.md` "Workspace menu"): a ghost button whose pad hangs
/// outside the measured name, so the title keeps its place; while the menu
/// is open it keeps its hovered background. "Rename Workspace..." puts a
/// field with the name selected in its place, `TITLE_NAME_MAX_WIDTH` wide.
fn name_button(state: &ToolbarState, theme: &Theme, m: &Metrics) -> AnyElement {
    let menu = &state.name_menu;
    if let Some(input) = menu.rename.clone() {
        return div()
            .id("workspace-name-field")
            .occlude()
            .w(px(m.title_name_max_width))
            .h(px(m.toolbar_button))
            .child(input)
            .into_any_element();
    }
    let bounds = menu.bounds.clone();
    let on_click = menu.on_click.clone();
    let pad = metrics_name_pad(m);
    div()
        .id("workspace-name")
        // Above the toolbar's drag area, as the buttons are.
        .occlude()
        .relative()
        .max_w(px(m.title_name_max_width + 2. * pad))
        .h(px(m.toolbar_button))
        .mx(px(-pad))
        .px(px(pad))
        .flex()
        .items_center()
        .overflow_hidden()
        .rounded(px(4. * m.zoom))
        .cursor_pointer()
        .when(menu.open, |d| d.bg(theme.ghost_hovered))
        .hover(|s| s.bg(theme.ghost_hovered))
        .on_click(move |_, window, cx| {
            if may_open(Button::WorkspaceName, cx) {
                on_click(window, cx)
            }
        })
        .child(crate::label::fitted(state.workspace_name.clone()))
        .child(
            gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
        .into_any_element()
}

/// The name button's pad on each side (the workspace menu pass: the
/// pressed background 6 px either side of the name's ink, an estimate
/// within a device pixel).
fn metrics_name_pad(m: &Metrics) -> f32 {
    m.workspace_name_pad
}

/// Fleet's bar (the reference).
fn render_fleet(
    state: ToolbarState,
    theme: &Theme,
    m: &Metrics,
    empty: Option<AnyElement>,
    on_toggle: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    on_branch: impl Fn(Point<Pixels>, &mut Window, &mut App) + Clone + 'static,
    on_smart: impl Fn(Point<Pixels>, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    // Fleet stripes the panel's band in the toggle while that panel shows,
    // whether it is empty or focused; a closed panel's band is plain.
    let panels_open = [state.left_open, state.bottom_open, state.right_open];
    let toggle = |ix: usize, path: &str, label: &'static str| {
        let f = on_toggle.clone();
        let hint = state.toggle_hints[ix].clone();
        let path = if panels_open[ix] {
            format!("{path}-open")
        } else {
            path.to_string()
        };
        icon_button(("panel-toggle", ix), &path, theme, m)
            .map(|b| match hint {
                Some(h) => b.tooltip(Tooltip::with_detail(label, h)),
                None => b.tooltip(Tooltip::text(label)),
            })
            .on_click(move |_, window, cx| f(ix, window, cx))
    };
    let name_color: Hsla = theme.text_primary;
    let title = div()
        .absolute()
        .left_0()
        .right_0()
        .top_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .flex()
                .items_center()
                .text_color(name_color)
                .child(name_button(&state, theme, m))
                .children(state.branch.clone().map(|branch| {
                    // Fleet: a tooltip "Current Branch: main" and a click opens the
                    // branch menu (ninth pass).
                    let on_branch = on_branch.clone();
                    let pad = metrics_name_pad(m);
                    div()
                        .id("branch-tag")
                        // Above the toolbar's drag area, as the buttons are.
                        .occlude()
                        .flex()
                        .items_center()
                        // The name button's form: the hovered background
                        // hangs outside the tag, which stays where it was
                        // measured (the owner's ask, 2026-12-08; Fleet's
                        // hovered tag not measured: an estimate).
                        .h(px(m.toolbar_button))
                        .ml(px(m.title_branch_gap - pad))
                        .mr(px(-pad))
                        .px(px(pad))
                        .rounded(px(4. * m.zoom))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.ghost_hovered))
                        .tooltip(Tooltip::text(format!("Current Branch: {branch}")))
                        .on_click(move |event, window, cx| {
                            if may_open(Button::Branch, cx) {
                                on_branch(event.position(), window, cx)
                            }
                        })
                        .child(icon("weep/git-branch", m.icon_size, theme.icon_primary))
                        .child(div().ml(px(m.title_branch_icon_gap)).child(branch))
                })),
        );
    // Fleet on macOS has neither the logo nor the main menu button: the
    // panel toggles follow the traffic lights (fourteenth pass).
    let mac = cfg!(target_os = "macos");
    div()
        .id("toolbar")
        .h(px(m.toolbar_height))
        .w_full()
        .flex_shrink_0()
        .relative()
        .flex()
        .items_center()
        .pl(px(if state.traffic_lights {
            crate::theme::metrics::TRAFFIC_LIGHTS_WIDTH
        } else {
            m.toolbar_pad_x
        }))
        .when(!state.caption, |d| d.pr(px(m.toolbar_pad_x)))
        .gap(px(m.toolbar_gap))
        .when(state.caption, |d| {
            d.window_control_area(WindowControlArea::Drag)
        })
        .children(empty)
        .child(title)
        .when(!mac, |d| {
            d.child(
                div()
                    .size(px(m.toolbar_button))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("noto/logo", m.logo_size, theme.icon_primary)),
            )
            .child(
                icon_button("menu", "expui/general/menu", theme, m)
                    .tooltip(Tooltip::text("Main Menu"))
                    .on_click(|_, window, cx| {
                        if may_open(Button::MainMenu, cx) {
                            window.dispatch_action(Box::new(ShowMainMenu), cx)
                        }
                    }),
            )
        })
        .child(toggle(0, "weep/panel-left", "Toggle Left Panel"))
        .child(toggle(1, "weep/panel-bottom", "Toggle Bottom Panel"))
        .child(toggle(2, "weep/panel-right", "Toggle Right Panel"))
        .child(separator(theme, m))
        .child(
            icon_button("tools", "weep/grid", theme, m)
                .tooltip(Tooltip::text("Tools"))
                .on_click(|_, window, cx| {
                    if may_open(Button::Tools, cx) {
                        window.dispatch_action(Box::new(GotoTool), cx)
                    }
                }),
        )
        .child(
            icon_button("collab", "weep/user-add", theme, m).tooltip(Tooltip::text("Collaborate")),
        )
        .child(div().flex_1().min_w_0())
        .child({
            // The lightning (M7): a click turns Smart Mode on or opens its card.
            let on_smart = on_smart.clone();
            let open = state.smart_card_open;
            let tint = match state.smart {
                SmartIndicator::Off => theme.icon_primary,
                SmartIndicator::Starting | SmartIndicator::On => theme.smart_mode_enabled,
                SmartIndicator::Error => theme.smart_mode_error,
            };
            let fill = match state.smart {
                SmartIndicator::Off => theme.ghost_pressed,
                _ => tint,
            };
            div()
                .id("smart-mode")
                .size(px(m.toolbar_button))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(m.smart_mode_radius))
                .cursor_pointer()
                .occlude()
                .when(open, |d| d.bg(fill))
                .when(!open, |d| {
                    d.hover(|s| s.bg(theme.ghost_hovered))
                        .active(|s| s.bg(theme.ghost_pressed))
                })
                .tooltip(Tooltip::text("Smart Mode"))
                .on_click(move |event, window, cx| {
                    if may_open(Button::SmartMode, cx) {
                        on_smart(event.position(), window, cx)
                    }
                })
                // Fleet's bolt is filled while Smart Mode is on (M10 pass,
                // `smart-fleet-main.png`) and an outline while it is off.
                .child(icon(
                    match state.smart {
                        SmartIndicator::Starting | SmartIndicator::On => "weep/lightning-filled",
                        SmartIndicator::Off | SmartIndicator::Error => "expui/actions/lightning",
                    },
                    m.icon_size,
                    if open && state.smart != SmartIndicator::Off {
                        theme.text_bright
                    } else {
                        tint
                    },
                ))
        })
        // Run & Debug: Fleet's outlined triangle, the same while a debug
        // session runs or is stopped (batch 13: the button never changed).
        .child(
            icon_button("run", "weep/run-outline", theme, m)
                .tooltip(Tooltip::text("Run & Debug"))
                .on_click(|_, window, cx| {
                    if may_open(Button::Run, cx) {
                        window.dispatch_action(Box::new(RunAndDebug), cx)
                    }
                }),
        )
        .child(
            icon_button("search", "expui/general/search", theme, m)
                .tooltip(Tooltip::text("Search Everywhere"))
                .on_click(|_, window, cx| {
                    if may_open(Button::Search, cx) {
                        window.dispatch_action(Box::new(GotoEverything), cx)
                    }
                }),
        )
        .child(
            icon_button(
                "notifications",
                if state.notifications_muted {
                    "weep/notifications-off"
                } else {
                    "expui/toolwindows/notifications"
                },
                theme,
                m,
            )
            .when(!state.notifications_open, |b| {
                b.tooltip(Tooltip::text("Notifications"))
            })
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleNotifications), cx))
            .relative()
            .when(state.unread_notifications > 0, |b| {
                b.child(crate::notifications::bell_badge(
                    state.unread_notifications,
                    theme,
                    m,
                ))
            }),
        )
        .child(
            icon_button("settings", "expui/general/settings", theme, m)
                .tooltip(Tooltip::text("Settings"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
        )
        .when(state.caption, |d| {
            d.child(div().w(px(m.toolbar_pad_x)).flex_shrink_0()).child(
                div()
                    .flex()
                    .items_center()
                    .h_full()
                    .gap_0()
                    .flex_shrink_0()
                    .children([
                        caption_button(
                            "caption-minimize",
                            "weep/caption-minimize",
                            WindowControlArea::Min,
                            theme,
                            m,
                        ),
                        caption_button(
                            "caption-maximize",
                            if state.maximized {
                                "weep/caption-restore"
                            } else {
                                "weep/caption-maximize"
                            },
                            WindowControlArea::Max,
                            theme,
                            m,
                        ),
                        caption_button(
                            "caption-close",
                            "weep/caption-close",
                            WindowControlArea::Close,
                            theme,
                            m,
                        ),
                    ]),
            )
        })
}

// ---- the tui skin ------------------------------------------------------------

/// The rows the tui bar takes: one row of cells, or as many as the
/// platform's caption needs (macOS's traffic lights sit in Fleet's 38 px).
pub fn tui_rows(cell: skin::Cell, traffic_lights: bool, caption: bool) -> usize {
    let need = if traffic_lights {
        crate::theme::metrics::TOOLBAR_HEIGHT
    } else if caption {
        28.
    } else {
        0.
    };
    ((need / cell.h).ceil() as usize).max(1)
}

/// The tui bar's height in pixels for this window (the main menu and the
/// Notifications popup open under it).
pub fn tui_height(window: &Window, cx: &App) -> Pixels {
    let cell = skin::Cell::current(cx);
    let lights = cfg!(target_os = "macos") && !window.is_fullscreen();
    cell.rows(tui_rows(cell, lights, cfg!(windows)))
}

/// A mark of `cols` cells that a hover fills, above the caption's drag area.
fn tui_cell_button(
    id: impl Into<ElementId>,
    cols: usize,
    cell: skin::Cell,
    theme: &Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .w(cell.cols(cols))
        .h(px(cell.h))
        .flex_shrink_0()
        .flex()
        .whitespace_nowrap()
        .cursor_pointer()
        .occlude()
        .hover(|s| s.bg(theme.list_bg_hovered))
}

/// The box a pictogram is drawn in: the cells' width, a capital's height
/// centred on the row.
fn glyph_box(bounds: gpui::Bounds<Pixels>, cell: skin::Cell) -> (f32, f32, f32, f32) {
    let x = f32::from(bounds.origin.x);
    let w = f32::from(bounds.size.width);
    let mid = f32::from(bounds.origin.y) + cell.h / 2.;
    let half = cell.font_size * 0.36;
    (x, mid - half, w, 2. * half)
}

/// A pictogram's line: about a glyph's stem, on device pixels.
fn pen(window: &Window, cell: skin::Cell) -> f32 {
    skin::snap(window, cell.font_size / 11.).max(1. / window.scale_factor())
}

fn line(window: &mut Window, from: (f32, f32), to: (f32, f32), width: f32, color: Hsla) {
    let mut path = gpui::PathBuilder::stroke(px(width));
    path.move_to(gpui::point(px(from.0), px(from.1)));
    path.line_to(gpui::point(px(to.0), px(to.1)));
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn dot(window: &mut Window, at: (f32, f32), r: f32, color: Hsla) {
    window.paint_quad(gpui::quad(
        gpui::Bounds::new(
            gpui::point(px(at.0 - r), px(at.1 - r)),
            gpui::size(px(2. * r), px(2. * r)),
        ),
        px(r),
        color,
        px(0.),
        gpui::transparent_black(),
        gpui::BorderStyle::Solid,
    ));
}

/// A panel toggle's two cells: the window as a box, the panel's part
/// (0 left, 1 bottom, 2 right) filled while it shows, else only its edge.
fn paint_toggle(which: usize, open: bool, cell: skin::Cell, color: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let t = pen(window, cell);
            let (x, y, w, h) = glyph_box(bounds, cell);
            let inset = skin::snap(window, cell.w * 0.3);
            let (x, w) = (
                skin::snap(window, x + inset),
                skin::snap(window, w - 2. * inset),
            );
            let (y, h) = (skin::snap(window, y), skin::snap(window, h));
            let outline = gpui::Bounds::new(gpui::point(px(x), px(y)), gpui::size(px(w), px(h)));
            window.paint_quad(gpui::quad(
                outline,
                px(t * 1.5),
                gpui::transparent_black(),
                px(t),
                color,
                gpui::BorderStyle::Solid,
            ));
            let part = match which {
                0 => (x, y, skin::snap(window, w * 0.38), h),
                1 => {
                    let ph = skin::snap(window, h * 0.42);
                    (x, y + h - ph, w, ph)
                }
                _ => {
                    let pw = skin::snap(window, w * 0.38);
                    (x + w - pw, y, pw, h)
                }
            };
            let (px0, py0, pw, ph) = part;
            if open {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(gpui::point(px(px0), px(py0)), gpui::size(px(pw), px(ph))),
                    color,
                ));
            } else {
                let edge = match which {
                    0 => (px0 + pw - t, py0, t, ph),
                    1 => (px0, py0, pw, t),
                    _ => (px0, py0, t, ph),
                };
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        gpui::point(px(edge.0), px(edge.1)),
                        gpui::size(px(edge.2), px(edge.3)),
                    ),
                    color,
                ));
            }
        },
    )
    .w(cell.cols(2))
    .h(px(cell.h))
    .flex_shrink_0()
}

/// The branch mark (the font has no `⎇`): a trunk and a branch leaving it,
/// one cell.
fn paint_branch(cell: skin::Cell, color: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let t = pen(window, cell);
            let (x, y, w, h) = glyph_box(bounds, cell);
            let trunk = skin::snap(window, x + w * 0.3);
            let twig = skin::snap(window, x + w * 0.78);
            let r = t * 1.4;
            line(window, (trunk, y + r), (trunk, y + h - r), t, color);
            line(window, (twig, y + h * 0.3), (trunk, y + h * 0.78), t, color);
            dot(window, (trunk, y + r), r, color);
            dot(window, (trunk, y + h - r), r, color);
            dot(window, (twig, y + h * 0.3), r, color);
        },
    )
    .w(px(cell.w))
    .h(px(cell.h))
    .flex_shrink_0()
}

/// Search's mark (the font has no `⌕`): a lens and its handle, one cell.
/// Also the tui skin's search fields' mark (Settings, Goto's folder row).
pub(crate) fn paint_search(cell: skin::Cell, color: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let t = pen(window, cell);
            let (x, y, w, h) = glyph_box(bounds, cell);
            let r = (w * 0.34).min(h * 0.34);
            let (cx0, cy0) = (x + w * 0.44, y + h * 0.4);
            window.paint_quad(gpui::quad(
                gpui::Bounds::new(
                    gpui::point(px(cx0 - r), px(cy0 - r)),
                    gpui::size(px(2. * r), px(2. * r)),
                ),
                px(r),
                gpui::transparent_black(),
                px(t),
                color,
                gpui::BorderStyle::Solid,
            ));
            let k = std::f32::consts::FRAC_1_SQRT_2 * r;
            line(
                window,
                (cx0 + k - t / 2., cy0 + k - t / 2.),
                (x + w * 0.95, y + h),
                t * 1.3,
                color,
            );
        },
    )
    .w(px(cell.w))
    .h(px(cell.h))
    .flex_shrink_0()
}

/// The bar in the tui skin: one row of cells (more where the caption needs
/// them, the content row centred), the marks as glyphs of the mono font or
/// small drawings, each on whole cells of the window's grid.
#[allow(clippy::too_many_arguments)]
fn render_tui(
    state: ToolbarState,
    theme: &Theme,
    m: &Metrics,
    cell: skin::Cell,
    window: &Window,
    empty: Option<AnyElement>,
    on_toggle: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    on_branch: impl Fn(Point<Pixels>, &mut Window, &mut App) + Clone + 'static,
    on_smart: impl Fn(Point<Pixels>, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let rows = tui_rows(cell, state.traffic_lights, state.caption);
    let height = cell.rows(rows);
    let row_top = px(((rows - 1) as f32 * cell.h / 2.).floor());
    let window_cols = skin::Cell::fit(window.viewport_size().width, cell.w);
    let mac = cfg!(target_os = "macos");
    let mark = theme.icon_primary;

    // Left: the main menu (not on macOS), the panel toggles, the tools.
    let lead = if state.traffic_lights {
        (crate::theme::metrics::TRAFFIC_LIGHTS_WIDTH / cell.w).ceil() as usize
    } else {
        1
    };
    let opens = [state.left_open, state.bottom_open, state.right_open];
    let labels = [
        "Toggle Left Panel",
        "Toggle Bottom Panel",
        "Toggle Right Panel",
    ];
    let toggles = (0..3).map(|ix| {
        let f = on_toggle.clone();
        let hint = state.toggle_hints[ix].clone();
        let label = labels[ix];
        tui_cell_button(("panel-toggle", ix), 2, cell, theme)
            .map(|b| match hint {
                Some(h) => b.tooltip(Tooltip::with_detail(label, h)),
                None => b.tooltip(Tooltip::text(label)),
            })
            .on_click(move |_, window, cx| f(ix, window, cx))
            .child(paint_toggle(ix, opens[ix], cell, mark))
    });
    let left = div()
        .absolute()
        .top_0()
        .left(cell.cols(lead))
        .h(px(cell.h))
        .flex()
        .gap(px(cell.w))
        .when(!mac, |d| {
            d.child(
                tui_cell_button("menu", 1, cell, theme)
                    .text_color(mark)
                    .tooltip(Tooltip::text("Main Menu"))
                    .on_click(|_, window, cx| {
                        if may_open(Button::MainMenu, cx) {
                            window.dispatch_action(Box::new(ShowMainMenu), cx)
                        }
                    })
                    .child("⋮"),
            )
        })
        .children(toggles)
        .child(
            tui_cell_button("tools", 1, cell, theme)
                .text_color(mark)
                .tooltip(Tooltip::text("Tools"))
                .on_click(|_, window, cx| {
                    if may_open(Button::Tools, cx) {
                        window.dispatch_action(Box::new(GotoTool), cx)
                    }
                })
                .child("∷"),
        );
    let left_end = lead + if mac { 0 } else { 2 } + 3 * 3 + 1;

    // Right: smart mode, run, search, notifications, settings; then the
    // caption buttons on Windows.
    let caption_cols = if state.caption { 3 * 3 } else { 0 };
    let unread = state.unread_notifications;
    let bell = if unread > 0 {
        format!("●{unread}")
    } else if state.notifications_muted {
        "⊘".to_string()
    } else {
        "○".to_string()
    };
    let bell_cols = skin::Cell::text_cols(&bell);
    let right_cols = 4 + bell_cols + 4;
    let right_start = window_cols
        .saturating_sub(caption_cols + 1 + right_cols)
        .max(left_end + 1);
    let smart = {
        let on_smart = on_smart.clone();
        let open = state.smart_card_open;
        let tint = match state.smart {
            SmartIndicator::Off => theme.icon_primary,
            SmartIndicator::Starting | SmartIndicator::On => theme.smart_mode_enabled,
            SmartIndicator::Error => theme.smart_mode_error,
        };
        let fill = match state.smart {
            SmartIndicator::Off => theme.ghost_pressed,
            _ => tint,
        };
        tui_cell_button("smart-mode", 1, cell, theme)
            .text_color(if open && state.smart != SmartIndicator::Off {
                theme.text_bright
            } else {
                tint
            })
            .when(open, |d| d.bg(fill))
            .tooltip(Tooltip::text("Smart Mode"))
            .on_click(move |event, window, cx| {
                if may_open(Button::SmartMode, cx) {
                    on_smart(event.position(), window, cx)
                }
            })
            .child("⚡")
    };
    let right = div()
        .absolute()
        .top_0()
        .left(cell.cols(right_start))
        .h(px(cell.h))
        .flex()
        .gap(px(cell.w))
        .child(smart)
        .child(
            tui_cell_button("run", 1, cell, theme)
                .text_color(mark)
                .tooltip(Tooltip::text("Run & Debug"))
                .on_click(|_, window, cx| {
                    if may_open(Button::Run, cx) {
                        window.dispatch_action(Box::new(RunAndDebug), cx)
                    }
                })
                // Fleet's outlined triangle, unchanged while debugging (batch 13).
                .child("▷"),
        )
        .child(
            tui_cell_button("search", 1, cell, theme)
                .tooltip(Tooltip::text("Search Everywhere"))
                .on_click(|_, window, cx| {
                    if may_open(Button::Search, cx) {
                        window.dispatch_action(Box::new(GotoEverything), cx)
                    }
                })
                .child(paint_search(cell, mark)),
        )
        .child(
            tui_cell_button("notifications", bell_cols, cell, theme)
                .text_color(if unread > 0 {
                    theme.smart_mode_enabled
                } else {
                    mark
                })
                .when(!state.notifications_open, |b| {
                    b.tooltip(Tooltip::text("Notifications"))
                })
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleNotifications), cx))
                .child(bell),
        )
        .child(
            tui_cell_button("settings", 1, cell, theme)
                .text_color(mark)
                .tooltip(Tooltip::text("Settings"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx))
                .child("≡"),
        );

    // Centre: the workspace and the branch tag, on whole cells.
    let max_name = ((m.title_name_max_width / cell.w) as usize).max(4);
    let name: String = {
        let n = state.workspace_name.to_string();
        if n.chars().count() > max_name {
            let mut s: String = n.chars().take(max_name - 1).collect();
            s.push('…');
            s
        } else {
            n
        }
    };
    let branch = state.branch.clone();
    let title_cols = 2
        + skin::Cell::text_cols(&name)
        + branch
            .as_ref()
            .map(|b| 2 + 2 + skin::Cell::text_cols(b))
            .unwrap_or(0);
    let title_start = (window_cols.saturating_sub(title_cols) / 2).max(left_end + 1);
    let title = div()
        .absolute()
        .top_0()
        .left(cell.cols(title_start))
        .h(px(cell.h))
        .flex()
        .whitespace_nowrap()
        .text_color(theme.text_primary)
        .child(div().w(cell.cols(2)).text_color(mark).child("⊡"))
        .child({
            let on_click = state.name_menu.on_click.clone();
            let bounds = state.name_menu.bounds.clone();
            div()
                .id("workspace-name")
                .relative()
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    if may_open(Button::WorkspaceName, cx) {
                        on_click(window, cx)
                    }
                })
                .child(SharedString::from(name))
                .child(
                    gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
        })
        .children(branch.map(|branch| {
            let on_branch = on_branch.clone();
            let cols = 2 + skin::Cell::text_cols(&branch);
            div().flex().child(div().w(cell.cols(2))).child(
                tui_cell_button("branch-tag", cols, cell, theme)
                    .tooltip(Tooltip::text(format!("Current Branch: {branch}")))
                    .on_click(move |event, window, cx| {
                        if may_open(Button::Branch, cx) {
                            on_branch(event.position(), window, cx)
                        }
                    })
                    .child(paint_branch(cell, mark))
                    .child(div().w(px(cell.w)))
                    .child(branch),
            )
        }));

    let captions = state.caption.then(|| {
        let maximized = state.maximized;
        let button = |id: &'static str, glyph: &'static str, area: WindowControlArea| {
            let close = matches!(area, WindowControlArea::Close);
            div()
                .id(id)
                .w(cell.cols(3))
                .h(px(cell.h))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .occlude()
                .text_color(theme.icon_primary)
                .hover(move |s| {
                    if close {
                        s.bg(caption_close_hover()).text_color(gpui::white())
                    } else {
                        s.bg(theme.list_bg_hovered)
                    }
                })
                .window_control_area(area)
                .child(glyph)
        };
        div()
            .absolute()
            .top_0()
            .left(cell.cols(window_cols.saturating_sub(caption_cols)))
            .h(px(cell.h))
            .flex()
            .child(button("caption-minimize", "–", WindowControlArea::Min))
            .child(button(
                "caption-maximize",
                if maximized { "◫" } else { "□" },
                WindowControlArea::Max,
            ))
            .child(button("caption-close", "×", WindowControlArea::Close))
    });

    div()
        .id("toolbar")
        .h(height)
        .w_full()
        .flex_shrink_0()
        .relative()
        .font_family(theme.mono_font.clone())
        .text_size(px(cell.font_size))
        .line_height(px(cell.h))
        .when(state.caption, |d| {
            d.window_control_area(WindowControlArea::Drag)
        })
        .children(empty)
        .child(
            div()
                .absolute()
                .left_0()
                .top(row_top)
                .w_full()
                .h(px(cell.h))
                .child(title)
                .child(left)
                .child(right)
                .children(captions),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;
    use MouseButton::{Left, Middle, Right};

    /// A second click on a button closes its popup (the press does) and
    /// opens nothing; a click on another button opens that one's, and a
    /// click after the popup went some other way (Escape, a row) opens it.
    #[test]
    fn a_click_on_the_open_popups_button_does_not_reopen_it() {
        assert!(click_opens(None, Button::MainMenu));
        assert!(!click_opens(Some(Button::MainMenu), Button::MainMenu));
        assert!(click_opens(Some(Button::MainMenu), Button::Tools));
        assert!(click_opens(Some(Button::Tools), Button::Search));
        assert!(!click_opens(Some(Button::SmartMode), Button::SmartMode));
    }

    const START: (f32, f32) = (300., 20.);
    const FAR: (f32, f32) = (340., 25.);

    fn at((x, y): (f32, f32)) -> Point<Pixels> {
        point(px(x), px(y))
    }

    /// The window's press events as the bar's empty part sees them.
    impl EmptyPress {
        fn down(&mut self, button: MouseButton, on_empty: bool, click_count: usize) {
            self.pressed_anywhere();
            if on_empty {
                self.pressed_empty(button, at(START), click_count);
            }
        }

        fn drag(&mut self, to: (f32, f32)) -> bool {
            self.moved(at(to), Some(Left), false)
        }

        fn up(&mut self) -> bool {
            self.released(Left, at(START), true)
        }
    }

    #[test]
    fn toolbar_drag_moves_the_window_once() {
        let mut press = EmptyPress::default();
        press.down(Left, true, 1);
        assert!(press.drag(FAR));
        // The system may keep the release: no further drag starts a move.
        assert!(!press.drag((400., 25.)));
        // A drag is not the first half of a double click.
        press.down(Left, true, 2);
        assert!(!press.up());
    }

    #[test]
    fn toolbar_click_moves_nothing() {
        let mut press = EmptyPress::default();
        press.down(Left, true, 1);
        assert!(!press.drag((301., 21.)));
        assert!(!press.up());
        assert!(!press.drag(FAR));
    }

    #[test]
    fn toolbar_double_click_acts_on_its_release() {
        let mut press = EmptyPress::default();
        for (count, acts) in [(1, false), (2, true), (3, false)] {
            press.down(Left, true, count);
            // A shaking hand does not stop it, nor does the pointer's
            // movement between the clicks.
            assert!(!press.drag((302., 21.)));
            assert_eq!(press.up(), acts, "click {count}");
            assert!(!press.moved(at((301., 20.)), None, false));
        }
    }

    #[test]
    fn toolbar_second_press_dragged_moves_the_window() {
        let mut press = EmptyPress::default();
        press.down(Left, true, 1);
        assert!(!press.up());
        press.down(Left, true, 2);
        assert!(press.drag(FAR));
        assert!(!press.up());
    }

    #[test]
    fn toolbar_controls_neither_move_nor_double_click() {
        let mut press = EmptyPress::default();
        // On a control, then dragged over the empty part.
        press.down(Left, false, 1);
        assert!(!press.drag(FAR));
        assert!(!press.up());
        press.down(Left, false, 2);
        assert!(!press.up());
        // Half of a double click on a control, either half.
        press.down(Left, false, 1);
        assert!(!press.up());
        press.down(Left, true, 2);
        assert!(!press.up());
        press.down(Left, true, 1);
        assert!(!press.up());
        press.down(Left, false, 2);
        assert!(!press.up());
        // Released on a control.
        press.down(Left, true, 1);
        assert!(!press.up());
        press.down(Left, true, 2);
        assert!(!press.released(Left, at(START), false));
    }

    #[test]
    fn toolbar_ended_press_never_moves_later() {
        type End = fn(&mut EmptyPress);
        let ends: [(&str, End); 7] = [
            ("released on the bar", |p| {
                p.up();
            }),
            ("released elsewhere", |p| {
                p.released(Left, at((-50., 900.)), false);
            }),
            ("released as the right button (ctrl)", |p| {
                p.released(Right, at(START), true);
            }),
            ("focus lost", EmptyPress::interrupted),
            ("release never seen, pointer moved", |p| {
                assert!(!p.moved(at(FAR), None, false));
            }),
            ("a press elsewhere", |p| p.down(Left, false, 1)),
            ("a file dragged in", |p| {
                assert!(!p.moved(at(FAR), Some(Left), true));
            }),
        ];
        for (name, end) in ends {
            let mut press = EmptyPress::default();
            press.down(Left, true, 1);
            end(&mut press);
            assert!(!press.drag(FAR), "{name}");
            assert!(!press.up(), "{name}");
            // The bar still works afterwards.
            press.down(Left, true, 1);
            assert!(press.drag(FAR), "{name}");
        }
    }

    #[test]
    fn toolbar_interruption_forgets_the_first_click() {
        let mut press = EmptyPress::default();
        press.down(Left, true, 1);
        assert!(!press.up());
        press.interrupted();
        press.down(Left, true, 2);
        assert!(!press.up());
    }

    #[test]
    fn toolbar_presses_are_each_windows_own() {
        let (mut a, mut b) = (EmptyPress::default(), EmptyPress::default());
        a.down(Left, true, 1);
        assert!(!b.drag(FAR));
        assert!(!b.up());
        b.down(Left, false, 1);
        b.interrupted();
        assert!(a.drag(FAR));
        // A click in one and a second in the other are no double click.
        a.down(Left, true, 1);
        assert!(!a.up());
        b.down(Left, true, 2);
        assert!(!b.up());
    }

    #[test]
    fn toolbar_other_buttons_do_nothing() {
        for button in [Right, Middle] {
            let mut press = EmptyPress::default();
            for count in [1, 2] {
                press.down(button, true, count);
                // Also when the drag says the left button, as macOS's ctrl
                // drags do.
                assert!(!press.moved(at(FAR), Some(button), false));
                assert!(!press.drag(FAR));
                assert!(!press.released(button, at(START), true));
            }
            // Not half of a double click either.
            press.down(Left, true, 1);
            assert!(!press.up());
            press.down(button, true, 1);
            assert!(!press.released(button, at(START), true));
            press.down(Left, true, 2);
            assert!(!press.up());
        }
    }
}
