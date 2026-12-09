//! The Markdown preview beside a Markdown file's editor, and Fleet's
//! `markdown/*` edits.
//!
//! Fleet 1.48 opens a `.md` file with its preview to the right of the text
//! inside the same tab, the two halves split by a 2 px gap in the window's
//! colour. Under the status badge at the tab's top right sits a layout
//! button; with the preview hidden, the pointer on it opens a group of
//! three, "Show Preview Below", "Show Preview Only" and "Show Preview on
//! the Right" (each with its Alt+P), and with it shown, a click hides it.
//! `toggle-split-preview` (Alt+P) hides the preview and shows it again in
//! the layout it had. The status badge moves to the preview's top right;
//! the find bar stays over the text. Each editor of a Markdown file has its
//! own preview, made with the editor and dropped with it, so a split, a
//! second window and a restored session each get theirs (right, shown).
//! The edits (`markdown/toggle-bold` and the rest) apply to every
//! selection of the focused editor when it holds Markdown; anywhere else
//! they pass the chord on to the action it also stands for (Ctrl+B
//! `go-to-declaration` and so on).

use super::*;
use crate::markdown_preview::{MarkdownPreview, PreviewEvent};
use gpui::{AnyElement, InteractiveElement};
use std::collections::HashMap;
use std::ops::Range;
use weep_syntax::Language;

/// Where the preview goes in the tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PreviewLayout {
    #[default]
    Right,
    Below,
    Only,
}

impl PreviewLayout {
    /// The group's order, left to right.
    /// The group's buttons from the left for the layout `self`: `ALL` with
    /// its own swapped to the right end, where the button stands alone
    /// when the group is shut (Fleet: Below, Right, Only for Only and
    /// Right, Only, Below for Below).
    fn group(self) -> [PreviewLayout; 3] {
        let mut group = Self::ALL;
        if let Some(at) = group.iter().position(|l| *l == self) {
            group.swap(at, 2);
        }
        group
    }

    const ALL: [PreviewLayout; 3] = [
        PreviewLayout::Below,
        PreviewLayout::Only,
        PreviewLayout::Right,
    ];

    /// The tooltip's words, as Fleet's.
    fn title(self) -> &'static str {
        match self {
            PreviewLayout::Right => "Show Preview on the Right",
            PreviewLayout::Below => "Show Preview Below",
            PreviewLayout::Only => "Show Preview Only",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            PreviewLayout::Right => "expui/general/splitVertically",
            PreviewLayout::Below => "expui/general/splitHorizontally",
            PreviewLayout::Only => "weep/preview-only",
        }
    }
}

struct Preview {
    view: Entity<MarkdownPreview>,
    shown: bool,
    layout: PreviewLayout,
    /// The text half's share of the room beside (Right) and above (Below)
    /// the preview, each kept while the other layout shows (in memory, as
    /// the rest of the preview's state).
    ratio_right: f32,
    ratio_below: f32,
    /// Where the split line was painted last, for its handle, and the
    /// body holding both halves.
    line: Rc<Cell<Bounds<Pixels>>>,
    body: Rc<Cell<Bounds<Pixels>>>,
}

impl Preview {
    fn ratio(&self, layout: PreviewLayout) -> f32 {
        match layout {
            PreviewLayout::Below => self.ratio_below,
            _ => self.ratio_right,
        }
    }
}

/// The line between a Markdown file's text and its preview being dragged:
/// the editor whose tab it is in.
struct MdSplitDrag {
    editor: EntityId,
}

/// The text half's share of the room (the body's `extent` less the
/// `line`) when the line is dragged to `pointer` (from the body's start),
/// the line's centre following the pointer and each half keeping `min`;
/// a body too small for two minimums is halved.
fn split_ratio(extent: f32, line: f32, pointer: f32, min: f32) -> f32 {
    let room = extent - line;
    if room <= 2. * min || room <= 0. {
        return 0.5;
    }
    (pointer - line / 2.).clamp(min, room - min) / room
}

/// The split line's handle: `hit` across the painted `line`, as long as it.
fn split_handle(line: Bounds<Pixels>, hit: Pixels, below: bool) -> Bounds<Pixels> {
    if below {
        let y = line.top() + (line.size.height - hit) / 2.;
        Bounds::new(point(line.left(), y), gpui::size(line.size.width, hit))
    } else {
        let x = line.left() + (line.size.width - hit) / 2.;
        Bounds::new(point(x, line.top()), gpui::size(hit, line.size.height))
    }
}

/// Per editor (by entity): its preview, whether it shows and where; and the
/// editor whose layout button has the pointer.
#[derive(Default)]
pub(super) struct Previews {
    views: HashMap<EntityId, Preview>,
    hovered: Option<EntityId>,
    /// The editor whose layout button was clicked while the pointer has
    /// not left it since: its group stays shut, as Fleet's does.
    clicked: Option<EntityId>,
    /// Each editor's group of layout buttons, 0 shut to 1 open.
    groups: HashMap<EntityId, (crate::drawer::Drawer, f32)>,
}

fn is_markdown(editor: &Entity<EditorView>, cx: &App) -> bool {
    editor.read(cx).language(cx) == Some(Language::Markdown)
}

impl Workspace {
    /// A new editor on a Markdown file opens with its preview, as Fleet's does.
    pub(super) fn markdown_editor_created(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) {
        if is_markdown(editor, cx) {
            self.add_preview(editor, cx);
        }
    }

    fn add_preview(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let id = editor.entity_id();
        if self.markdown.views.contains_key(&id) {
            return;
        }
        let root = Some(self.root.clone());
        let view = cx.new(|cx| MarkdownPreview::new(editor, root, cx));
        cx.subscribe(&view, |this, _, event: &PreviewEvent, cx| match event {
            PreviewEvent::OpenFile(path, anchor) => {
                this.open_path(path.clone(), false, cx);
                if let Some(anchor) = anchor {
                    this.go_to_anchor(path, anchor, cx);
                }
                this.focus_active_editor(cx);
            }
        })
        .detach();
        cx.observe_release(editor, move |this, _, _| {
            this.markdown.views.remove(&id);
        })
        .detach();
        self.markdown.views.insert(
            id,
            Preview {
                view,
                shown: true,
                layout: PreviewLayout::default(),
                ratio_right: 0.5,
                ratio_below: 0.5,
                line: Rc::new(Cell::new(Bounds::default())),
                body: Rc::new(Cell::new(Bounds::default())),
            },
        );
    }

    /// Whether `editor`'s text is out of sight: its preview shows alone
    /// ("Show Preview Only").
    pub(super) fn text_hidden(&self, editor: &Entity<EditorView>, cx: &App) -> bool {
        self.markdown
            .views
            .get(&editor.entity_id())
            .is_some_and(|p| p.shown && p.layout == PreviewLayout::Only)
            && is_markdown(editor, cx)
            && editor.read(cx).document.read(cx).too_big().is_none()
    }

    /// Whether the active editor's text is out of sight: the find bar and its
    /// replace and occurrence keys do nothing then, as Fleet's Ctrl+F does
    /// nothing in "Show Preview Only".
    pub(super) fn active_text_hidden(&self, cx: &App) -> bool {
        self.active_editor().is_some_and(|editor| {
            // A CSV file's table hides its text the same way.
            self.text_hidden(editor, cx) || self.table_hides_text(editor, cx)
        })
    }

    /// Keys never reach text nobody can see: a hidden editor that gets the
    /// focus (a tab switched to, a popup closed, a click on its tab) hands it
    /// to its preview, which takes no keys, as Fleet's does (typing in its
    /// "Show Preview Only" changed nothing).
    pub(super) fn keep_focus_off_hidden_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (id, p) in &self.markdown.views {
            if !(p.shown && p.layout == PreviewLayout::Only) {
                continue;
            }
            let editor = self
                .every_tab()
                .filter_map(|t| t.editor())
                .find(|e| e.entity_id() == *id)
                .cloned();
            let Some(editor) = editor else { continue };
            if !self.text_hidden(&editor, cx) {
                continue;
            }
            if editor.read(cx).focus_handle(cx).is_focused(window) {
                let preview = p.view.read(cx).focus_handle(cx);
                window.defer(cx, move |window, cx| preview.focus(window, cx));
            }
        }
    }

    /// A link's `#anchor` in the Markdown file just opened at `path`: the
    /// caret to its heading's line, by the rule the preview's own `#anchor`
    /// links use (`Markdown::anchor_line`: GitHub's slugs, repeats
    /// numbered, any script), and the file's preview scrolled to it when it
    /// shows; with no such heading, the file's top.
    fn go_to_anchor(&mut self, path: &Path, anchor: &str, cx: &mut Context<Self>) {
        // A big file asks first: no editor of it yet.
        let Some(editor) = self
            .active_editor()
            .filter(|e| e.read(cx).path(cx).as_deref() == Some(path))
            .cloned()
        else {
            return;
        };
        if !is_markdown(&editor, cx) {
            return;
        }
        let text = editor.read(cx).document.read(cx).buffer.text();
        let line = weep_markdown::parse(&text).anchor_line(anchor);
        editor.update(cx, |e, cx| e.goto(line.unwrap_or(0), 0, cx));
        if let Some(preview) = self.markdown.views.get(&editor.entity_id()) {
            let line = line.unwrap_or(0);
            preview.view.update(cx, |p, cx| p.show_anchor(line, cx));
        }
    }

    /// `toggle-split-preview`: the active Markdown editor's preview, hidden
    /// or shown again in its layout.
    fn toggle_split_preview(
        &mut self,
        _: &ToggleSplitPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only for the Markdown editor holding the focus (or its preview, in
        // the Only layout); elsewhere Alt+P is the focused view's own key
        // (the shell's and vim's Alt+P in the terminal).
        let editor = self.active_editor().cloned().filter(|e| {
            is_markdown(e, cx)
                && (e.focus_handle(cx).contains_focused(window, cx)
                    || self
                        .markdown
                        .views
                        .get(&e.entity_id())
                        .is_some_and(|p| p.view.focus_handle(cx).contains_focused(window, cx)))
        });
        let Some(editor) = editor else {
            cx.propagate();
            return;
        };
        self.add_preview(&editor, cx);
        let shown = match self.markdown.views.get(&editor.entity_id()) {
            Some(p) => !p.shown,
            None => return,
        };
        self.set_preview(&editor, shown, None, window, cx);
    }

    /// Shows or hides `editor`'s preview, in `layout` when given; focus goes
    /// to the preview alone in the Only layout and back to the text after.
    fn set_preview(
        &mut self,
        editor: &Entity<EditorView>,
        shown: bool,
        layout: Option<PreviewLayout>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.markdown.views.get_mut(&editor.entity_id()) else {
            return;
        };
        p.shown = shown;
        if let Some(layout) = layout {
            p.layout = layout;
        }
        if shown && p.layout == PreviewLayout::Only {
            p.view.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            editor.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// `editor`'s split line dragged to `at`, its body laid out in `body`:
    /// the text half's share follows the pointer.
    fn md_split_moved(
        &mut self,
        editor: EntityId,
        at: Point<Pixels>,
        body: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let m = *cx.global::<Metrics>();
        let Some(p) = self.markdown.views.get_mut(&editor) else {
            return;
        };
        let (extent, pointer) = match p.layout {
            PreviewLayout::Below => (body.size.height, at.y - body.top()),
            _ => (body.size.width, at.x - body.left()),
        };
        let ratio = split_ratio(
            f32::from(extent),
            m.md_split_line,
            f32::from(pointer),
            m.md_split_min,
        );
        match p.layout {
            PreviewLayout::Below => p.ratio_below = ratio,
            _ => p.ratio_right = ratio,
        }
        cx.notify();
    }

    /// The editor and its find bar, with the preview where its layout puts
    /// it when one is showing. `under` is the tui find bar's rows.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn editor_with_preview(
        &self,
        editor: &Entity<EditorView>,
        find: AnyElement,
        under: Pixels,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let text = |editor: &Entity<EditorView>| {
            div()
                .relative()
                .size_full()
                .child(div().size_full().pb(under).child(editor.clone()))
                .child(find)
        };
        let doc = editor.read(cx).document.read(cx);
        let preview = self
            .markdown
            .views
            .get(&editor.entity_id())
            .filter(|_| is_markdown(editor, cx) && doc.too_big().is_none());
        let Some(preview) = preview else {
            editor.read(cx).set_status_beside(None);
            return text(editor).into_any_element();
        };
        let tui = (crate::skin::Skin::current(cx) == crate::skin::Skin::Tui)
            .then(|| crate::skin::Cell::current(cx));
        let shown = preview.shown;
        let layout = preview.layout;
        let beside = shown && layout == PreviewLayout::Right && tui.is_none();
        // The badge goes past the text half by the line and the preview:
        // the editor adds its own width, so the preview's excess over it
        // (last frame's, as the editor's width is) goes in the gap.
        let gap = {
            let (line, body) = (preview.line.get(), preview.body.get());
            let excess = (body.right() - line.right()) - (line.left() - body.left());
            match body.size.width > px(0.) && line.size.width > px(0.) {
                true => px(m.md_split_line) + excess,
                false => px(m.md_split_line),
            }
        };
        editor.read(cx).set_status_beside(beside.then_some(gap));
        let buttons = match tui {
            Some(_) => None,
            None => Some(self.layout_buttons(editor, shown, layout, theme, m, window, cx)),
        };
        let body = if !shown {
            text(editor).into_any_element()
        } else {
            let line = preview.line.clone();
            // Below, the line is stretched across the column (a percentage
            // width there came out 0).
            let separator = |below: bool| match tui {
                // A column (row) of the grid with a line down (across) its centre.
                Some(cell) => {
                    let color = theme.border;
                    let m = *m;
                    canvas(
                        |_, _, _| (),
                        move |bounds: Bounds<Pixels>, _, window, _| {
                            let t = crate::skin::stroke(window, &m);
                            let quad = if below {
                                let y = crate::skin::snap(
                                    window,
                                    f32::from(bounds.origin.y) + cell.h / 2.,
                                ) - t / 2.;
                                Bounds::new(
                                    point(bounds.origin.x, px(y)),
                                    gpui::size(bounds.size.width, px(t)),
                                )
                            } else {
                                let x = crate::skin::snap(
                                    window,
                                    f32::from(bounds.origin.x) + cell.w / 2.,
                                ) - t / 2.;
                                Bounds::new(
                                    point(px(x), bounds.origin.y),
                                    gpui::size(px(t), bounds.size.height),
                                )
                            };
                            window.paint_quad(gpui::fill(quad, color));
                        },
                    )
                    .map(|c| match below {
                        true => c.h(px(cell.h)),
                        false => c.w(px(cell.w)).h_full(),
                    })
                    .flex_shrink_0()
                    .into_any_element()
                }
                // The line in the window's colour, stopping `md_split_inset`
                // short of the island's edge so island colour parts it from
                // the gap under the island: at the bottom beside the preview
                // (its top meets the tab row), at both ends below it. Where
                // it is painted goes to its handle.
                None => {
                    let inset = px(m.md_split_inset);
                    div()
                        .map(|d| match below {
                            true => d.h(px(m.md_split_line)),
                            false => d.w(px(m.md_split_line)).h_full(),
                        })
                        .flex_shrink_0()
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .map(|d| match below {
                                    true => d.top_0().bottom_0().left(inset).right(inset),
                                    false => d.left_0().right_0().top_0().bottom(inset),
                                })
                                .bg(theme.background_primary)
                                .child(drag::bounds_canvas(&line)),
                        )
                        .into_any_element()
                }
            };
            // Fleet's resize highlight and the drag, `md_split_hit` across the
            // line and as long as it: laid out after the halves from where
            // the line is painted this frame, so it lies over the text half's
            // edge too and takes the pointer from it there.
            let handle = |below: bool| {
                let cell = line.clone();
                let hit = px(m.md_split_hit);
                let key = editor.entity_id().as_u64();
                let mut handle = div()
                    .id(ElementId::NamedInteger("md-split".into(), key))
                    .size_full()
                    .relative()
                    .occlude()
                    .map(|d| match below {
                        true => d.cursor_row_resize(),
                        false => d.cursor_col_resize(),
                    })
                    .child(crate::resize_line::resize_line(
                        ElementId::NamedInteger("md-split-line".into(), key),
                        !below,
                        theme,
                        m,
                    ))
                    .on_drag(
                        MdSplitDrag {
                            editor: editor.entity_id(),
                        },
                        |_, _, _, cx| cx.new(|_| EmptyView),
                    )
                    .into_any_element();
                canvas(
                    move |_, window, cx| {
                        let bounds = split_handle(cell.get(), hit, below);
                        handle.prepaint_as_root(
                            bounds.origin,
                            bounds.size.map(gpui::AvailableSpace::Definite),
                            window,
                            cx,
                        );
                        handle
                    },
                    |_, mut handle, window, cx| handle.paint(window, cx),
                )
                .absolute()
                .inset_0()
            };
            let id = editor.entity_id();
            let moved = cx.listener(move |this, e: &DragMoveEvent<MdSplitDrag>, _, cx| {
                if e.drag(cx).editor == id {
                    this.md_split_moved(id, e.event.position, e.bounds, cx);
                }
            });
            // The halves share the room by the ratio, each keeping
            // `md_split_min`; the tui skin's stay halves of the grid.
            let ratio = preview.ratio(layout);
            let half = |d: gpui::Div, share: f32| match tui {
                Some(_) => d.flex_1().min_w_0().min_h_0(),
                None => {
                    let min = px(m.md_split_min);
                    let mut d = d.flex_basis(px(0.)).map(|d| match layout {
                        PreviewLayout::Below => d.min_w_0().min_h(min),
                        _ => d.min_h_0().min_w(min),
                    });
                    d.style().flex_grow = Some(share);
                    d
                }
            };
            // The text's half does not clip: its status badge sits over the
            // preview to its right.
            match layout {
                // Laid right to left so the text half paints last: its badge
                // sits over the preview, not under a code block there.
                PreviewLayout::Right => div()
                    .size_full()
                    .relative()
                    .flex()
                    .flex_row_reverse()
                    .child(
                        half(div(), 1. - ratio)
                            .h_full()
                            .overflow_hidden()
                            .child(preview.view.clone()),
                    )
                    .child(separator(false))
                    .child(half(div(), ratio).h_full().child(text(editor)))
                    .child(drag::bounds_canvas(&preview.body))
                    .when(tui.is_none(), |d| {
                        d.child(handle(false)).on_drag_move(moved)
                    })
                    .into_any_element(),
                PreviewLayout::Below => div()
                    .size_full()
                    .relative()
                    .flex()
                    .flex_col()
                    // Stretched across, not `w_full`: a percentage of the
                    // column's width left the text half 0 wide.
                    .child(half(div(), ratio).child(text(editor)))
                    .child(separator(true))
                    .child(
                        half(div(), 1. - ratio)
                            .overflow_hidden()
                            .child(preview.view.clone()),
                    )
                    .when(tui.is_none(), |d| d.child(handle(true)).on_drag_move(moved))
                    .into_any_element(),
                PreviewLayout::Only => div()
                    .size_full()
                    .child(preview.view.clone())
                    .into_any_element(),
            }
        };
        div()
            .relative()
            .size_full()
            .child(body)
            .children(buttons)
            .into_any_element()
    }

    /// Each editor's group of layout buttons follows the pointer, once a
    /// frame: open while the pointer is on its box and no button of it was
    /// clicked since the pointer came. While one slides the window is drawn
    /// again; no slide with `animationEnabled` off.
    pub(super) fn follow_layout_groups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let animate = cx.global::<AppSettings>().settings.animation_enabled();
        let ms = crate::theme::metrics::MD_LAYOUT_SLIDE_MS;
        let now = std::time::Instant::now();
        let previews = &mut self.markdown;
        previews
            .groups
            .retain(|id, _| previews.views.contains_key(id));
        let mut sliding = false;
        for id in previews.views.keys() {
            let open = previews.hovered == Some(*id) && previews.clicked != Some(*id);
            let (drawer, share) = previews
                .groups
                .entry(*id)
                .or_insert((crate::drawer::Drawer::settled_in(false, ms), 0.));
            *share = drawer.follow(open, animate, now);
            sliding |= drawer.sliding();
        }
        if sliding {
            window.request_animation_frame();
        }
    }

    /// The layout button under the status badge: the layout's icon alone,
    /// lit while its preview shows; with the pointer on it a bordered box
    /// that slides open leftwards into the group of all three, the other
    /// two fading in; a click shuts the group until the pointer has left.
    #[allow(clippy::too_many_arguments)]
    fn layout_buttons(
        &self,
        editor: &Entity<EditorView>,
        shown: bool,
        layout: PreviewLayout,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = editor.entity_id();
        let hovered = self.markdown.hovered == Some(id);
        let chord = crate::keymap::hint_for(cx, "toggle-split-preview");
        // Under the badge, which sits under the find bar's band over the text
        // when the text is the tab's right edge.
        let top = match shown && layout == PreviewLayout::Right {
            true => px(0.),
            false => editor.read(cx).status_top(),
        };
        // How far the group is open, 0 to 1.
        let open = self
            .markdown
            .groups
            .get(&id)
            .map_or(0., |(_, share)| *share);
        let cells: Vec<PreviewLayout> = if open > 0. {
            layout.group().to_vec()
        } else {
            vec![layout]
        };
        let border = theme.border;
        let (idle, lit) = (theme.text_tertiary, theme.text_primary);
        // One device pixel.
        let hairline = 1. / window.scale_factor();
        let workspace = cx.entity();
        let cell = |l: PreviewLayout| {
            let editor = editor.clone();
            let workspace = workspace.clone();
            let title = l.title();
            let chord = chord.clone();
            let group = SharedString::from(format!("md-layout-{}", l.title()));
            div()
                .id(ElementId::Name(group.clone()))
                .group(group.clone())
                .w(px(m.md_layout_cell))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .flex_shrink_0()
                // The other two fade in as the group opens.
                .when(l != layout, |d| d.opacity(open))
                .child(
                    gpui::svg()
                        .path(SharedString::from(format!("icons/{}.svg", l.icon())))
                        .size(px(m.icon_size))
                        // Lit while its preview shows, and under the pointer.
                        .text_color(if shown && l == layout { lit } else { idle })
                        .group_hover(group, move |s| s.text_color(lit)),
                )
                .map(|d| match chord {
                    Some(chord) => d.tooltip(crate::tooltip::Tooltip::with_shortcut(title, chord)),
                    None => d.tooltip(crate::tooltip::Tooltip::text(title)),
                })
                .on_click(move |_, window, cx| {
                    workspace.update(cx, |this, cx| {
                        this.markdown.clicked = Some(editor.entity_id());
                        let (now_shown, now) = this
                            .markdown
                            .views
                            .get(&editor.entity_id())
                            .map_or((false, l), |p| (p.shown, p.layout));
                        // The shown layout's button hides; any other shows.
                        let show = !(now_shown && now == l);
                        // Another layout's button: the group shuts to the
                        // right end, away from the pointer, which tells of
                        // leaving only when it next moves.
                        if now != l {
                            this.markdown.hovered = None;
                            this.markdown.clicked = None;
                        }
                        this.set_preview(&editor, show, Some(l), window, cx);
                    });
                })
        };
        let width = (1. + 2. * open) * m.md_layout_cell + 2. * m.md_layout_pad;
        let group_width = 3. * m.md_layout_cell + 2. * m.md_layout_pad;
        let hover_target = cx.entity();
        // The group's width, the box at its right end round what shows. The
        // box itself takes the hover: it occludes, so the zone behind it is
        // never the hovered one while the pointer is on the box, and opened
        // it is the whole group, so the pointer reaches the left buttons.
        div()
            .absolute()
            .top(top + px(m.md_layout_top))
            .right(px(m.md_layout_right))
            .w(px(group_width))
            .h(px(m.md_layout_button))
            .flex()
            .justify_end()
            .child(
                div()
                    .id(ElementId::NamedInteger("md-layout".into(), id.as_u64()))
                    .on_hover(move |over, _, cx| {
                        hover_target.update(cx, |this, cx| {
                            // Leaving one editor's button must not clear
                            // another's.
                            let now = match (*over, this.markdown.hovered) {
                                (true, _) => Some(id),
                                (false, Some(other)) if other != id => Some(other),
                                (false, _) => None,
                            };
                            if !*over && this.markdown.clicked == Some(id) {
                                this.markdown.clicked = None;
                            }
                            if this.markdown.hovered != now {
                                this.markdown.hovered = now;
                                cx.notify();
                            }
                        });
                    })
                    .w(px(width))
                    .h_full()
                    // A click on the buttons stays theirs: the text under
                    // them (the preview hidden) keeps its caret.
                    .occlude()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .px(px(m.md_layout_pad))
                    // The current layout's button at the right end, the
                    // others cut off at the left while the box is narrower.
                    .flex()
                    .justify_end()
                    .overflow_hidden()
                    .rounded(px(m.md_layout_radius))
                    // The island's colour cuts the current line's wash, as
                    // the badge's margin does.
                    .bg(theme.island_background)
                    .when(hovered || open > 0., |d| {
                        d.border(px(hairline)).border_color(border)
                    })
                    .children(cells.into_iter().map(cell)),
            )
            .into_any_element()
    }

    /// The `markdown/*` handlers, for the workspace's root element.
    pub(super) fn markdown_actions<E: InteractiveElement>(e: E, cx: &mut Context<Self>) -> E {
        e.on_action(cx.listener(Self::toggle_split_preview))
            .on_action(cx.listener(|this, _: &MarkdownToggleBold, window, cx| {
                this.markdown_edit(window, cx, |t, s| weep_markdown::toggle_wrap(t, s, "**"))
            }))
            .on_action(cx.listener(|this, _: &MarkdownToggleItalic, window, cx| {
                this.markdown_edit(window, cx, weep_markdown::toggle_italic)
            }))
            .on_action(
                cx.listener(|this, _: &MarkdownToggleStrikethrough, window, cx| {
                    this.markdown_edit(window, cx, |t, s| weep_markdown::toggle_wrap(t, s, "~~"))
                }),
            )
            .on_action(cx.listener(|this, _: &MarkdownCreateCode, window, cx| {
                this.markdown_edit(window, cx, weep_markdown::create_code)
            }))
            .on_action(cx.listener(|this, _: &MarkdownCreateLink, window, cx| {
                this.markdown_edit(window, cx, weep_markdown::create_link)
            }))
    }

    /// One `markdown/*` edit on each of the focused Markdown editor's
    /// selections; elsewhere the chord goes on to its other action.
    fn markdown_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl Fn(&str, Range<usize>) -> weep_markdown::Edit,
    ) {
        let editor = self.active_editor().cloned().filter(|e| {
            let view = e.read(cx);
            view.focus_handle(cx).is_focused(window) && !view.read_only && is_markdown(e, cx)
        });
        let Some(editor) = editor else {
            cx.propagate();
            return;
        };
        editor.update(cx, |view, cx| {
            let selections = view.selection_ranges(cx);
            let text = view.document.read(cx).buffer.text();
            if let Some((edits, after)) = weep_markdown::for_each(&text, &selections, &edit) {
                view.replace_and_select(edits, after, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::PreviewLayout::{Below, Only, Right};
    use super::{split_handle, split_ratio};

    /// The layout's own button swapped to the right end.
    #[test]
    fn the_group_ends_with_the_layout_itself() {
        assert_eq!(Right.group(), [Below, Only, Right]);
        assert_eq!(Only.group(), [Below, Right, Only]);
        assert_eq!(Below.group(), [Right, Only, Below]);
    }

    use gpui::{point, px, size, Bounds};
    use weep_keymap::{Keymap, Platform};

    /// The line's centre follows the pointer: a 1002 wide body with a 2 px
    /// line has 1000 of room, so the pointer at 301 gives the text 300.
    #[test]
    fn split_ratio_follows_the_pointer() {
        assert_eq!(split_ratio(1002., 2., 501., 73.), 0.5);
        assert!((split_ratio(1002., 2., 301., 73.) - 0.3).abs() < 1e-6);
        assert!((split_ratio(1002., 2., 801., 73.) - 0.8).abs() < 1e-6);
    }

    /// Each half keeps its minimum, whichever way the pointer goes, even
    /// out of the body.
    #[test]
    fn split_ratio_keeps_both_minimums() {
        assert!((split_ratio(1002., 2., 10., 73.) - 0.073).abs() < 1e-6);
        assert!((split_ratio(1002., 2., -500., 73.) - 0.073).abs() < 1e-6);
        assert!((split_ratio(1002., 2., 995., 73.) - 0.927).abs() < 1e-6);
        assert!((split_ratio(1002., 2., 5000., 73.) - 0.927).abs() < 1e-6);
    }

    /// A body with no room for two minimums is halved.
    #[test]
    fn split_ratio_halves_a_small_body() {
        assert_eq!(split_ratio(140., 2., 20., 73.), 0.5);
        assert_eq!(split_ratio(0., 2., 20., 73.), 0.5);
    }

    /// The handle is centred across the line and runs its length.
    #[test]
    fn split_handle_is_centred_on_the_line() {
        let line = Bounds::new(point(px(500.), px(40.)), size(px(2.), px(600.)));
        let h = split_handle(line, px(8.), false);
        assert_eq!(
            h,
            Bounds::new(point(px(497.), px(40.)), size(px(8.), px(600.)))
        );
        let line = Bounds::new(point(px(6.), px(300.)), size(px(788.), px(2.)));
        let h = split_handle(line, px(8.), true);
        assert_eq!(
            h,
            Bounds::new(point(px(6.), px(297.)), size(px(788.), px(8.)))
        );
    }

    /// The `markdown/*` chords are other actions' too; gpui tries the
    /// binding added last first, so the bundled keymap must list them after
    /// the actions they share a chord with (they pass the key on outside
    /// Markdown).
    #[test]
    fn markdown_chords_come_after_the_actions_they_share() {
        let keymap = Keymap::parse(crate::assets::DEFAULT_KEYMAP).unwrap();
        for platform in [Platform::Linux, Platform::Windows, Platform::Mac] {
            let resolved = keymap.resolved(platform);
            for (ix, r) in resolved.iter().enumerate() {
                if !r.action.starts_with("markdown/") {
                    continue;
                }
                let later = resolved[ix + 1..]
                    .iter()
                    .find(|o| o.keystroke == r.keystroke && !o.action.starts_with("markdown/"));
                assert!(
                    later.is_none(),
                    "{platform:?}: {} after {}",
                    r.action,
                    later.unwrap().action
                );
            }
            assert!(resolved.iter().any(|r| r.action == "toggle-split-preview"));
        }
        assert!(crate::keymap::action_for("markdown/toggle-bold").is_some());
        assert!(crate::keymap::is_editor_action("markdown/create-link"));
    }
}
