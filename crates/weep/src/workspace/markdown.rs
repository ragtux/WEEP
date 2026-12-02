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
}

/// Per editor (by entity): its preview, whether it shows and where; and the
/// editor whose layout button has the pointer.
#[derive(Default)]
pub(super) struct Previews {
    views: HashMap<EntityId, Preview>,
    hovered: Option<EntityId>,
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
        self.active_editor()
            .is_some_and(|editor| self.text_hidden(editor, cx))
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
            let editor = self.panes.iter().find_map(|pane| {
                pane.tabs
                    .iter()
                    .filter_map(|t| t.editor())
                    .find(|e| e.entity_id() == *id)
                    .cloned()
            });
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
        editor
            .read(cx)
            .set_status_beside(beside.then(|| px(m.md_split_line)));
        let buttons = match tui {
            Some(_) => None,
            None => Some(self.layout_buttons(editor, shown, layout, theme, m, window, cx)),
        };
        let body = if !shown {
            text(editor).into_any_element()
        } else {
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
                None => div()
                    .map(|d| match below {
                        true => d.h(px(m.md_split_line)),
                        false => d.w(px(m.md_split_line)).h_full(),
                    })
                    .flex_shrink_0()
                    .bg(theme.background_primary)
                    .into_any_element(),
            };
            // The text's half does not clip: its status badge sits over the
            // preview to its right.
            let half = |d: gpui::Div| d.flex_1().min_w_0().min_h_0();
            match layout {
                // Laid right to left so the text half paints last: its badge
                // sits over the preview, not under a code block there.
                PreviewLayout::Right => div()
                    .size_full()
                    .flex()
                    .flex_row_reverse()
                    .child(
                        half(div())
                            .h_full()
                            .overflow_hidden()
                            .child(preview.view.clone()),
                    )
                    .child(separator(false))
                    .child(half(div()).h_full().child(text(editor)))
                    .into_any_element(),
                PreviewLayout::Below => div()
                    .size_full()
                    .flex()
                    .flex_col()
                    // Stretched across, not `w_full`: a percentage of the
                    // column's width left the text half 0 wide.
                    .child(div().flex_1().min_h_0().child(text(editor)))
                    .child(separator(true))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(preview.view.clone()),
                    )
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

    /// The layout button under the status badge: the layout's icon alone;
    /// with the pointer on it a bordered box, and with the preview hidden
    /// the group of all three.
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
        let cells: Vec<PreviewLayout> = match (hovered, shown) {
            (true, false) => PreviewLayout::ALL.to_vec(),
            _ => vec![layout],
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
                .child(
                    gpui::svg()
                        .path(SharedString::from(format!("icons/{}.svg", l.icon())))
                        .size(px(m.icon_size))
                        // Lit under the pointer only.
                        .text_color(idle)
                        .group_hover(group, move |s| s.text_color(lit)),
                )
                .map(|d| match chord {
                    Some(chord) => d.tooltip(crate::tooltip::Tooltip::with_shortcut(title, chord)),
                    None => d.tooltip(crate::tooltip::Tooltip::text(title)),
                })
                .on_click(move |_, window, cx| {
                    workspace.update(cx, |this, cx| {
                        let (now_shown, now) = this
                            .markdown
                            .views
                            .get(&editor.entity_id())
                            .map_or((false, l), |p| (p.shown, p.layout));
                        // The shown layout's button hides; any other shows.
                        let show = !(now_shown && now == l);
                        this.set_preview(&editor, show, Some(l), window, cx);
                    });
                })
        };
        let n = cells.len() as f32;
        let width = n * m.md_layout_cell + 2. * m.md_layout_pad;
        let group_width = 3. * m.md_layout_cell + 2. * m.md_layout_pad;
        let hover_target = cx.entity();
        // The hover zone is the group's width, so the pointer can reach the
        // left buttons once they open; the box is drawn round what shows.
        div()
            .id(ElementId::NamedInteger("md-layout".into(), id.as_u64()))
            .absolute()
            .top(top + px(m.md_layout_top))
            .right(px(m.md_layout_right))
            .w(px(group_width))
            .h(px(m.md_layout_button))
            .flex()
            .justify_end()
            .on_hover(move |over, _, cx| {
                hover_target.update(cx, |this, cx| {
                    let now = over.then_some(id);
                    if this.markdown.hovered != now {
                        this.markdown.hovered = now;
                        cx.notify();
                    }
                });
            })
            .child(
                div()
                    .w(px(width))
                    .h_full()
                    // A click on the buttons stays theirs: the text under
                    // them (the preview hidden) keeps its caret.
                    .occlude()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .px(px(m.md_layout_pad))
                    .flex()
                    .rounded(px(m.md_layout_radius))
                    // The island's colour cuts the current line's wash, as
                    // the badge's margin does.
                    .bg(theme.island_background)
                    .when(hovered, |d| d.border(px(hairline)).border_color(border))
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
    use weep_keymap::{Keymap, Platform};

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
