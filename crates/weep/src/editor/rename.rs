//! The inline rename (`rename`): a field laid over the symbol's name, in
//! the editor's own text, that holds the new one ([`NameEdit`]). The buffer
//! is not touched while it is open: Enter asks the workspace
//! (`workspace/smart/rename.rs`) for the server's edit, anything else only
//! takes the field away.
//!
//! The field is beside the editor in the tree, not in it: no key, action or
//! input meant for the editor is dispatched to it meanwhile. The editor's
//! element says where its frame drew the name, and [`RenameAnchor`] lays
//! the field out there in the same frame. The lines, their wrapping and
//! their inlay hints stay those of the buffer, so every other caret does.

use super::name_edit::{field_scroll, field_span, Move, NameEdit};
use super::*;
use crate::input::*;
use crate::theme::metrics::{RENAME_BORDER, RENAME_OUTSET};
use gpui::{quad, AnyElement, AvailableSpace, BorderStyle, Position, Subscription};

/// What the field tells the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameEvent {
    /// The name or its selection changed.
    Edited,
    /// Enter, with nothing being composed.
    Confirm,
    /// Escape.
    Cancel,
    /// A click elsewhere, or the focus is gone.
    Left,
}

/// A view's inline rename while it is open.
pub(super) struct Renaming {
    field: Entity<RenameField>,
    /// The name's chars, and the symbol's others, at buffer `version`.
    name: Range<usize>,
    others: Vec<Range<usize>>,
    version: u64,
    /// Where the last frame drew the name, when it did.
    place: Option<Place>,
    _edited: Subscription,
}

/// Where a frame draws the old name, in the window: its row's top, its ends
/// (those on that row) and the text area around it, sticky lines excepted.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    top: Pixels,
    name: Range<Pixels>,
    area: Bounds<Pixels>,
}

/// The display bytes of the part of a name at the chars `name` of its row
/// that a line of the row's columns `cols` has, when the name starts on it.
/// Hints at its ends are left out.
fn name_bytes(
    line: &DisplayLine,
    cols: &Range<usize>,
    name: &Range<usize>,
) -> Option<Range<usize>> {
    let end = name.end.min(cols.end);
    cols.contains(&name.start)
        .then(|| line.display_range(name.start - cols.start, end - cols.start))
}

impl EditorView {
    /// Opens `field` over the name at the chars `name`.
    pub fn start_rename(
        &mut self,
        field: Entity<RenameField>,
        name: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        self.close_smart_popups(cx);
        let edited = cx.subscribe(&field, |this, _, event: &RenameEvent, cx| {
            if *event == RenameEvent::Edited {
                this.show_name(cx);
                cx.notify();
            }
        });
        self.rename = Some(Renaming {
            field,
            name,
            others: Vec::new(),
            version: self.version(cx),
            place: None,
            _edited: edited,
        });
        self.show_name(cx);
        cx.notify();
    }

    /// The server's other occurrences of the symbol, for `field`'s rename.
    pub fn set_rename_entries(
        &mut self,
        field: &Entity<RenameField>,
        others: Vec<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(renaming) = self.rename.as_mut().filter(|r| r.field == *field) {
            renaming.others = others;
            cx.notify();
        }
    }

    pub fn end_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            // Any that came meanwhile and were not shown.
            self.close_smart_popups(cx);
        }
    }

    /// The symbol's other occurrences while it is being renamed: the
    /// server's, or none until it answers. Never those of its text.
    pub(super) fn rename_entries(&self, cx: &App) -> Option<Vec<Range<usize>>> {
        let renaming = self.rename.as_ref()?;
        let current = renaming.version == self.version(cx);
        Some(if current {
            renaming.others.clone()
        } else {
            Vec::new()
        })
    }

    /// Unfolds and scrolls to the name, as typing does to the caret.
    fn show_name(&mut self, cx: &App) {
        let Some(renaming) = &self.rename else {
            return;
        };
        if renaming.version != self.version(cx) {
            return;
        }
        let start = renaming.name.start;
        self.sync_map(cx);
        self.reveal(start, cx);
        let at = self.document.read(cx).buffer.offset_to_point(start);
        let lh = self.line_height();
        let top = self.map.top(self.map.display_row(at.row, at.column));
        let height = self.last_bounds.size.height;
        let sticky = lh * self.sticky_rows.len() as f32;
        if height <= px(0.) {
            return;
        }
        if top < self.scroll_y + sticky {
            self.scroll_y = (top - sticky).max(px(0.));
        } else if top + lh > self.scroll_y + height {
            self.scroll_y = top + lh - height;
        }
    }

    /// Notes where this frame's `rows`, under `sticky` lines, draw the name.
    pub(super) fn place_rename(&mut self, rows: &[LaidOutRow], sticky: usize, cx: &App) {
        let Some(renaming) = &self.rename else {
            return;
        };
        let buffer = &self.document.read(cx).buffer;
        let place = (renaming.version == buffer.version()).then(|| {
            let start = buffer.offset_to_point(renaming.name.start);
            let cols = start.column..start.column + renaming.name.len();
            let bounds = self.last_bounds;
            let text_left = bounds.origin.x + self.text_offset() + px(self.tm.gutter_width);
            rows.iter()
                .filter(|laid| laid.row == start.row)
                .find_map(|laid| {
                    let bytes = name_bytes(&laid.line, &laid.cols, &cols)?;
                    let indent = if laid.continuation {
                        px(self.tm.wrap_indent)
                    } else {
                        px(0.)
                    };
                    let x = text_left - self.scroll_x + indent;
                    Some(Place {
                        top: bounds.origin.y + self.map.top(laid.display) - self.scroll_y,
                        name: x + laid.shaped.x_for_index(bytes.start)
                            ..x + laid.shaped.x_for_index(bytes.end),
                        area: Bounds::from_corners(
                            point(
                                text_left,
                                bounds.origin.y + self.line_height() * sticky as f32,
                            ),
                            bounds.bottom_right(),
                        ),
                    })
                })
        });
        if let Some(renaming) = &mut self.rename {
            renaming.place = place.flatten();
        }
    }

    /// The field over the editor, when a rename is open.
    pub(super) fn rename_anchor(&self, cx: &Context<Self>) -> Option<RenameAnchor> {
        self.rename.as_ref().map(|_| RenameAnchor {
            editor: cx.entity(),
        })
    }
}

// ---- the field ------------------------------------------------------------------

/// The field: the name being typed, and how it was last laid out.
pub struct RenameField {
    name: NameEdit,
    focus_handle: FocusHandle,
    selecting: bool,
    scroll: f32,
    layout: Option<FieldLayout>,
}

/// The field as the last frame drew it.
#[derive(Clone)]
struct FieldLayout {
    /// Where the text starts, which is left of the field when it scrolls.
    text: Point<Pixels>,
    shaped: ShapedLine,
    caret: Range<Pixels>,
    /// The char a block caret is on in the tui skin, in the background's
    /// colour.
    under_caret: Option<ShapedLine>,
    shape: CaretShape,
    tm: TextMetrics,
}

impl EventEmitter<RenameEvent> for RenameField {}

impl Focusable for RenameField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RenameField {
    pub fn new(name: NameEdit, cx: &mut Context<Self>) -> Self {
        RenameField {
            name,
            focus_handle: cx.focus_handle(),
            selecting: false,
            scroll: 0.,
            layout: None,
        }
    }

    pub fn text(&self) -> &str {
        self.name.text()
    }

    fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut NameEdit)) {
        f(&mut self.name);
        cx.emit(RenameEvent::Edited);
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self.name.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        }
    }

    fn cut(&mut self, cx: &mut Context<Self>) {
        if !self.name.selection().is_empty() {
            self.copy(cx);
            self.change(cx, |name| name.insert(""));
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.change(cx, |name| name.paste(&text));
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.name.enter() {
            cx.emit(RenameEvent::Confirm);
        } else {
            cx.notify();
        }
    }

    /// The byte of the name under a window position.
    fn byte_at(&self, position: Point<Pixels>) -> usize {
        self.layout.as_ref().map_or(0, |layout| {
            layout
                .shaped
                .closest_index_for_x(position.x - layout.text.x)
        })
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        self.selecting = true;
        let at = self.byte_at(event.position);
        self.change(cx, |name| match event.click_count {
            0 | 1 => name.go_to(at, event.modifiers.shift),
            _ => name.select_all(),
        });
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            let at = self.byte_at(event.position);
            self.change(cx, |name| name.go_to(at, true));
        }
    }

    /// Shapes the name in the editor's font and lays the field out at
    /// `place`: its bounds and what it is clipped to, or nothing when the
    /// name is out of view (it keeps the focus, and typing scrolls to it).
    fn lay_out(
        &mut self,
        place: Option<&Place>,
        tm: TextMetrics,
        options: &ViewOptions,
        space: Pixels,
        window: &mut Window,
        cx: &App,
    ) -> (Bounds<Pixels>, ContentMask<Pixels>) {
        let Some(place) = place else {
            self.layout = None;
            let bounds = Bounds::default();
            return (bounds, ContentMask { bounds });
        };
        let theme = cx.global::<Theme>();
        let text = self.name.text();
        let marked = self.name.marked().cloned().unwrap_or(0..0);
        let font = editor_font(FontWeight(options.font_weight), false, theme, options);
        let mut runs: Vec<TextRun> = [
            (marked.start, false),
            (marked.len(), true),
            (text.len() - marked.end, false),
        ]
        .into_iter()
        .filter(|(len, _)| *len > 0)
        .map(|(len, marked)| TextRun {
            len,
            font: font.clone(),
            color: theme.editor_text,
            background_color: None,
            underline: marked.then(|| gpui::UnderlineStyle {
                thickness: px(1.),
                color: Some(theme.editor_text),
                wavy: false,
            }),
            strikethrough: None,
        })
        .collect();
        if runs.is_empty() {
            runs.push(TextRun {
                len: 0,
                font,
                color: theme.editor_text,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }
        let shaped = window.text_system().shape_line(
            SharedString::from(text.to_string()),
            px(tm.font_size),
            &runs,
            None,
        );
        let shape = options.caret_shape;
        let caret_width = match (tm.cell, shape) {
            (Some(cell), _) => px(cell.w),
            (None, CaretShape::Line) => px(tm.caret_width),
            (None, _) => space,
        };
        let caret = shaped.x_for_index(self.name.head());
        let caret = caret..caret + caret_width;
        let mut needs = f32::from(shaped.width.max(caret.end));
        let mut area = f32::from(place.area.left())..f32::from(place.area.right());
        if let Some(cell) = tm.cell {
            // Whole cells; a rounding error is not another one.
            needs = (needs / cell.w - 0.01).ceil() * cell.w;
            area.end = area.start + ((area.end - area.start) / cell.w).floor() * cell.w;
        }
        let name = f32::from(place.name.start)..f32::from(place.name.end);
        let span = field_span(&name, needs, &area);
        let caret_span = f32::from(caret.start)..f32::from(caret.end);
        self.scroll = field_scroll(&caret_span, needs, span.end - span.start, self.scroll);
        let under_caret = (tm.cell.is_some() && shape == CaretShape::Block)
            .then(|| text[self.name.head()..].chars().next())
            .flatten()
            .map(|c| {
                let ink = theme.island_background;
                shape_glyph(&c.to_string(), ink, theme, tm.font_size, options, window)
            });
        self.layout = Some(FieldLayout {
            text: point(px(span.start - self.scroll), place.top),
            shaped,
            caret,
            under_caret,
            shape,
            tm,
        });
        let bounds = Bounds::new(
            point(px(span.start), place.top),
            size(px(span.end - span.start), px(tm.line_height)),
        );
        // The frame around the field may reach over the gutter's edge.
        let mut mask = place.area;
        let outset = px(RENAME_OUTSET * cx.global::<Metrics>().zoom);
        mask.origin.x -= outset;
        mask.size.width += outset;
        (bounds, ContentMask { bounds: mask })
    }
}

impl Render for RenameField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A change of focus draws the window again, whoever made it. (It
        // stays here while another window is the active one.)
        if !self.focus_handle.is_focused(window) {
            cx.emit(RenameEvent::Left);
        }
        // The text fields' keys (`input::bind_keys`).
        macro_rules! keys {
            ($el:expr, $($action:ty => $f:expr),* $(,)?) => {
                $el$(.on_action(cx.listener(|this: &mut Self, _: &$action, _, cx| {
                    this.change(cx, $f)
                })))*
            };
        }
        let field = keys!(
            div().key_context("Input").track_focus(&self.focus_handle),
            InputLeft => |n| n.go(Move::Left, false),
            InputRight => |n| n.go(Move::Right, false),
            InputWordLeft => |n| n.go(Move::WordLeft, false),
            InputWordRight => |n| n.go(Move::WordRight, false),
            InputHome => |n| n.go(Move::Home, false),
            InputEnd => |n| n.go(Move::End, false),
            InputSelectLeft => |n| n.go(Move::Left, true),
            InputSelectRight => |n| n.go(Move::Right, true),
            InputSelectWordLeft => |n| n.go(Move::WordLeft, true),
            InputSelectWordRight => |n| n.go(Move::WordRight, true),
            InputSelectHome => |n| n.go(Move::Home, true),
            InputSelectEnd => |n| n.go(Move::End, true),
            InputSelectAll => |n| n.select_all(),
            InputBackspace => |n| n.delete(Move::Left),
            InputDelete => |n| n.delete(Move::Right),
            InputDeleteWordBackward => |n| n.delete(Move::WordLeft),
        );
        field
            .on_action(cx.listener(|this, _: &InputCopy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &InputCut, _, cx| this.cut(cx)))
            .on_action(cx.listener(|this, _: &InputPaste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &InputSubmit, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|this, _: &InputSubmitBack, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|_, _: &InputCancel, _, cx| cx.emit(RenameEvent::Cancel)))
            // Tab has nowhere to go, and `rename`'s key is the file's
            // rename outside the editor.
            .on_action(|_: &InputTab, _, _| {})
            .on_action(|_: &InputBackTab, _, _| {})
            .on_action(|_: &RenameSymbol, _, _| {})
            .on_action(|_: &RenameFile, _, _| {})
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(|this, e, _, cx| this.mouse_move(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(RenameEvent::Left)))
            .occlude()
            .cursor(CursorStyle::IBeam)
            .size_full()
            .child(FieldElement { field: cx.entity() })
    }
}

impl EntityInputHandler for RenameField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.name.bytes_at(&range);
        *adjusted_range = Some(self.name.to_utf16(&bytes));
        Some(self.name.text()[bytes].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.name.selection_utf16(),
            reversed: self.name.reversed(),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.name.marked_utf16()
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.name.unmark();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(cx, |name| name.input(range.as_ref(), text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(cx, |name| {
            name.compose(range.as_ref(), new_text, new_selected_range.as_ref())
        });
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let bytes = self.name.bytes_at(&range);
        let x = |byte| layout.text.x + layout.shaped.x_for_index(byte);
        Some(Bounds::from_corners(
            point(x(bytes.start), layout.text.y),
            point(x(bytes.end), layout.text.y + px(layout.tm.line_height)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let byte = layout.shaped.index_for_x(position.x - layout.text.x)?;
        Some(self.name.to_utf16(&(0..byte)).end)
    }
}

// ---- the elements ---------------------------------------------------------------

/// Lays the field out where the editor's element, prepainted before this
/// one, has just drawn the name.
pub(super) struct RenameAnchor {
    editor: Entity<EditorView>,
}

impl IntoElement for RenameAnchor {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for RenameAnchor {
    type RequestLayoutState = ();
    type PrepaintState = Option<(AnyElement, ContentMask<Pixels>)>;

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
        let style = Style {
            position: Position::Absolute,
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let (field, place, tm, options, space) = {
            let editor = self.editor.read(cx);
            let renaming = editor.rename.as_ref()?;
            (
                renaming.field.clone(),
                renaming.place.clone(),
                editor.tm,
                editor.options.clone(),
                editor.space_px,
            )
        };
        let (bounds, mask) = field.update(cx, |field, cx| {
            field.lay_out(place.as_ref(), tm, &options, space, window, cx)
        });
        let mut element = div()
            .w(bounds.size.width)
            .h(bounds.size.height)
            .child(field)
            .into_any_element();
        let available = bounds.size.map(AvailableSpace::Definite);
        window.with_content_mask(Some(mask), |window| {
            element.prepaint_as_root(bounds.origin, available, window, cx)
        });
        Some((element, mask))
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some((element, mask)) = prepaint {
            window.with_content_mask(Some(*mask), |window| element.paint(window, cx));
        }
    }
}

/// Paints the field as it was laid out, over the editor's text.
struct FieldElement {
    field: Entity<RenameField>,
}

impl IntoElement for FieldElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for FieldElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus_handle, layout, selection) = {
            let field = self.field.read(cx);
            let layout = field.layout.clone();
            (field.focus_handle.clone(), layout, field.name.selection())
        };
        // Also out of view, so that typing comes here and scrolls to it.
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
        let Some(layout) = layout else {
            return;
        };
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let FieldLayout { text, tm, .. } = layout;
        let lh = px(tm.line_height);
        let x = |byte| text.x + layout.shaped.x_for_index(byte);
        let selection = x(selection.start)..x(selection.end);
        let caret = text.x + layout.caret.start..text.x + layout.caret.end;
        let tui = (Skin::current(cx) == Skin::Tui)
            .then_some(tm.cell)
            .flatten();
        let stroke = px(skin::stroke(window, &m));
        match tui {
            // Whole cells on the editor's background.
            Some(_) => fill_cells(
                window,
                bounds.left(),
                bounds.right(),
                bounds.top(),
                lh,
                theme.island_background,
            ),
            None => window.paint_quad(quad(
                bounds.dilate(px(RENAME_OUTSET * m.zoom)),
                Corners::all(px(tm.occurrence_radius)),
                theme.island_background,
                crate::theme::device_line(window, RENAME_BORDER * m.zoom),
                theme.rename_current_border,
                BorderStyle::Solid,
            )),
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if selection.end > selection.start {
                let color = theme.selection_focused;
                match tui {
                    Some(_) => {
                        fill_cells(window, selection.start, selection.end, text.y, lh, color)
                    }
                    None => window.paint_quad(
                        fill(
                            Bounds::from_corners(
                                point(selection.start, text.y),
                                point(selection.end, text.y + lh),
                            ),
                            color,
                        )
                        .corner_radii(Corners::all(px(tm.selection_radius))),
                    ),
                }
            }
            // A block caret sits under the glyph.
            if layout.shape == CaretShape::Block && tui.is_none() {
                window.paint_quad(fill(
                    Bounds::from_corners(point(caret.start, text.y), point(caret.end, text.y + lh)),
                    theme.editor_caret.opacity(0.5),
                ));
            }
            let _ = layout
                .shaped
                .paint(text, lh, TextAlign::Left, None, window, cx);
            if tui.is_some() {
                // In place of the frame, under the caret: a stroke along
                // the bottom of the cells, as a problem has.
                fill_cells(
                    window,
                    bounds.left(),
                    bounds.right(),
                    bounds.bottom() - stroke,
                    stroke,
                    theme.rename_current_border,
                );
            }
            let color = theme.editor_caret;
            match (layout.shape, tui) {
                (CaretShape::Line, Some(_)) => {
                    let x = px(skin::snap(window, f32::from(caret.start)));
                    fill_cells(window, x, x + stroke * 2., text.y, lh, color);
                }
                (CaretShape::Underline, Some(_)) => {
                    let h = px(skin::snap(window, f32::from(lh / 5.))).max(stroke);
                    let top = text.y + lh - h;
                    fill_cells(window, caret.start, caret.end, top, h, color);
                }
                (CaretShape::Block, Some(_)) => {
                    fill_cells(window, caret.start, caret.end, text.y, lh, color);
                    if let Some(under) = &layout.under_caret {
                        let at = point(caret.start, text.y);
                        let _ = under.paint(at, lh, TextAlign::Left, None, window, cx);
                    }
                }
                (CaretShape::Line, None) => window.paint_quad(fill(
                    Bounds::from_corners(point(caret.start, text.y), point(caret.end, text.y + lh)),
                    color,
                )),
                (CaretShape::Underline, None) => window.paint_quad(fill(
                    Bounds::from_corners(
                        point(caret.start, text.y + lh - px(tm.caret_width)),
                        point(caret.end, text.y + lh),
                    ),
                    color,
                )),
                (CaretShape::Block, None) => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::inlay::Hints;
    use super::*;
    use weep_lsp::inlay::{Hint, Side};

    /// What the display rows of a one-row buffer have of the name at the
    /// chars `name`, with hints at `(char, label, side)`.
    fn covered(
        text: &str,
        hints: &[(usize, &str, Side)],
        wrap_cols: Option<usize>,
        name: Range<usize>,
    ) -> Vec<Option<String>> {
        let buffer = Buffer::new(text);
        let hints: Vec<Hint> = hints
            .iter()
            .map(|(offset, label, side)| Hint {
                offset: *offset,
                label: label.to_string(),
                side: *side,
                padding_left: false,
                padding_right: false,
            })
            .collect();
        let mut map = DisplayMap {
            hints: Hints::new(&hints, &buffer, wrap_cols, Hsla::default()),
            lh: 20.,
            lens_h: 20.,
            ..Default::default()
        };
        map.rebuild(&buffer, wrap_cols);
        (0..map.total)
            .map(|d| {
                let (row, seg) = map.at(d);
                let cols = map.shown_cols(&buffer, row, seg);
                let line = map.display_line(&buffer, row, &buffer.line(row), &cols);
                let bytes = name_bytes(&line, &cols, &name)?;
                Some(line.text[bytes].to_string())
            })
            .collect()
    }

    #[test]
    fn the_field_is_over_the_name_and_not_its_hints() {
        // `let größe: i32 = f(x: size)`: after one name, before the other.
        let text = "let größe = f(size)";
        let hints = [(9, ": i32", Side::Previous), (14, "x: ", Side::Next)];
        let over = |name| covered(text, &hints, None, name);
        assert_eq!(over(4..9), [Some("größe".to_string())]);
        assert_eq!(over(14..18), [Some("size".to_string())]);
        // Behind tabs too.
        let over = covered("\t\té = 1", &[(3, ": u8", Side::Previous)], None, 2..3);
        assert_eq!(over, [Some("é".to_string())]);
    }

    #[test]
    fn the_field_is_on_the_row_the_name_starts_on() {
        let over = covered("aaaa bbbb cccc", &[], Some(5), 5..9);
        let found: Vec<&String> = over.iter().flatten().collect();
        assert_eq!(found, ["bbbb"]);
        // One too long for a row is covered up to the row's end.
        let over = covered("abcdefghijkl", &[], Some(5), 0..12);
        assert!(over.len() > 1);
        let first = over[0].as_deref().expect("its start");
        assert!("abcdefghijkl".starts_with(first) && first.len() < 12);
        assert!(over[1..].iter().all(Option::is_none));
    }
}
