//! The Files panel: the workspace folder as a tree, laid out the way Fleet
//! draws it. A root row carrying the folder's name, then one 26 px row per
//! entry with a chevron for a folder and a file-type icon for a file;
//! folders holding nothing but one folder collapse into a `a / b` chain
//! (`files.compactDirectories`). A click opens a file (`files.openFileMode`:
//! single or double; a single click opens a preview tab when
//! `editor.previewTab` is on), the file opened in the editor is selected here
//! (`files.selectOpenedFile`), and `files.exclude` names what stays hidden.
//!
//! M3 adds the rest of Fleet's tree: several rows selected at once (Ctrl and
//! Shift with a click or the arrows), `files.keyboardNavigation` with its
//! highlight cursor, `toggle-hidden-files` for dotfiles, dragging rows onto a
//! folder to move them (`dragAndDrop.*`), and the right-click menu, which
//! the workspace builds from the `ContextMenu` event.
//!
//! The keyboard (Fleet 1.48's keyboard probe): Home, End, PageUp and
//! PageDown; in the default mode every move previews the file it lands on,
//! in "Highlight" mode only the outline moves and Space selects and
//! previews; typing searches the rows (a field at the tree's top right, the
//! matched chars marked, Up and Down from match to match, Escape clears it
//! before it leaves the tree); and Alt+Left and Alt+Right underline one name
//! of a compact chain, the one `files/rename` renames.

use crate::actions::{
    NextCompactFolder, PreviousCompactFolder, TreeDown, TreeEnd, TreeEscape, TreeExtendDown,
    TreeExtendUp, TreeHome, TreeLeft, TreeOpen, TreePageDown, TreePageUp, TreeRight, TreeSelect,
    TreeUp,
};
use crate::assets::{file_icon, icon};
use crate::input::{InputEvent, TextInput};
use crate::scrollbar::scrollbar;
use crate::settings::AppSettings;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::Entity;
use gpui::{
    div, prelude::*, px, uniform_list, App, Context, ElementId, EventEmitter, FocusHandle,
    Focusable, MouseButton, Pixels, Point, SharedString, Subscription, UniformListScrollHandle,
    Window,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use weep_git::Status;
use weep_search::watch::DirStamp;
use weep_settings::{ClickMode, KeyboardNavigation};

#[derive(Clone, Debug)]
pub enum FileTreeEvent {
    /// Show this file: in a preview tab when `preview` (a single click with
    /// `editor.previewTab`), else in a tab of its own.
    Open { path: PathBuf, preview: bool },
    /// A right click on a row (or `show-context-menu` with the tree focused).
    ContextMenu {
        is_dir: bool,
        position: Point<Pixels>,
    },
    /// A row was dropped on a folder and moved on disk.
    Moved { from: PathBuf, to: PathBuf },
    /// The inline rename (`files/rename`) finished on disk.
    Renamed { from: PathBuf, to: PathBuf },
}

/// A row being renamed in place (Fleet turns the row into a text field with
/// the name selected up to its extension).
struct Renaming {
    path: PathBuf,
    /// The row the field stands in: `path`'s own, or the compact chain's
    /// whose one name is renamed.
    row: PathBuf,
    input: Entity<TextInput>,
    _subscription: Subscription,
}

/// What a dragged row carries: every selected path.
#[derive(Clone, Debug)]
pub struct DraggedPaths {
    pub paths: Vec<PathBuf>,
}

/// The ghost under the pointer while rows are dragged: the first name, and
/// how many more.
struct DragGhost {
    title: SharedString,
    icon: &'static str,
}

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        if Skin::current(cx) == Skin::Tui {
            let (glyph, color) = if self.icon == "expui/nodes/folder" {
                ("▸", theme.icon_secondary)
            } else {
                skin::file_glyph(&self.title, &theme)
            };
            return crate::workspace::tui_ghost(glyph, color, &self.title, false, &theme, &m, cx);
        }
        div()
            .h(px(m.tree_row_height - 2. * m.tree_row_inset))
            .px(px(m.popup_row_pad_x))
            .flex()
            .items_center()
            .gap(px(m.tree_icon_gap))
            .rounded(px(m.tree_row_radius))
            .border_1()
            .border_color(theme.drag_border)
            .bg(theme.popup_bg)
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .text_color(theme.list_text)
            .child(icon(self.icon, m.icon_size, theme.icon_secondary))
            .child(self.title.clone())
            .into_any_element()
    }
}

#[derive(Debug)]
struct Node {
    /// The path this row stands for: the innermost folder of a compact chain.
    path: PathBuf,
    /// The names shown, more than one for a compact chain.
    names: Vec<String>,
    is_dir: bool,
    expanded: bool,
    children: Option<Vec<Node>>,
    /// The folder as its children were read (`weep_search::watch`), and
    /// each folder of a compact chain as it was read for the chain: what
    /// the disk poll looks at for files other programs create.
    stamp: Option<DirStamp>,
    chain: Vec<(PathBuf, DirStamp)>,
}

/// What the tree reads from the settings when it (re)loads.
#[derive(Clone, Debug, PartialEq)]
struct Options {
    compact: bool,
    exclude: Vec<String>,
    open_mode: ClickMode,
    toggle_mode: ClickMode,
    preview: bool,
    select_opened: bool,
    navigation: KeyboardNavigation,
    /// `toggle-hidden-files`: dotfiles shown or not (not a setting; kept per tree).
    show_hidden: bool,
}

impl Options {
    fn from(settings: &weep_settings::Settings, show_hidden: bool) -> Options {
        Options {
            compact: settings.files_compact_directories(),
            exclude: settings.files_exclude(),
            open_mode: settings.files_open_file_mode(),
            toggle_mode: settings.files_toggle_folder_mode(),
            preview: settings.editor_preview_tab(),
            select_opened: settings.files_select_opened_file(),
            navigation: settings.files_keyboard_navigation(),
            show_hidden,
        }
    }

    /// `files.exclude` patterns against a name, and dotfiles when hidden.
    fn excluded(&self, name: &str) -> bool {
        if !self.show_hidden && name.starts_with('.') {
            return true;
        }
        weep_search::files::excluded_by(&self.exclude, name)
    }
}

impl Node {
    fn name(&self) -> String {
        self.names.join(" / ")
    }

    /// The stamps of the folders read at and below this node, for the disk
    /// poll: the ones whose children are loaded, and the compact chains';
    /// not a folder holding a `CACHEDIR.TAG` nor any below it.
    fn stamps(&self, out: &mut Vec<(PathBuf, DirStamp)>) {
        let cache = self.children.as_ref().is_some_and(|children| {
            children
                .iter()
                .any(|c| !c.is_dir && c.names[0] == weep_search::watch::CACHE_TAG)
        });
        if cache {
            out.extend(self.chain.iter().filter(|(p, _)| *p != self.path).cloned());
            return;
        }
        out.extend(self.chain.iter().cloned());
        let Some(children) = &self.children else {
            return;
        };
        if let Some(stamp) = self.stamp {
            out.push((self.path.clone(), stamp));
        }
        for child in children {
            child.stamps(out);
        }
    }

    fn load(&mut self, options: &Options) {
        if self.children.is_some() || !self.is_dir {
            return;
        }
        let (mut entries, stamp) = read_dir_sorted(&self.path, options);
        self.stamp = stamp;
        // Fleet's compact folders: a folder whose only entry is a folder is
        // shown as one row, `outer / inner`, until a branch appears.
        if options.compact {
            for child in &mut entries {
                if child.is_dir {
                    loop {
                        let (inner, stamp) = read_dir_sorted(&child.path, options);
                        if let Some(stamp) = stamp {
                            child.chain.push((child.path.clone(), stamp));
                        }
                        match inner.as_slice() {
                            [only] if only.is_dir => {
                                child.names.push(only.names[0].clone());
                                child.path = only.path.clone();
                            }
                            _ => break,
                        }
                    }
                }
            }
        }
        self.children = Some(entries);
    }
}

/// A folder's entries as the tree shows them, and a stamp of the folder
/// read before them, of every name in it, shown or not.
fn read_dir_sorted(dir: &Path, options: &Options) -> (Vec<Node>, Option<DirStamp>) {
    let taken = std::time::SystemTime::now();
    let mtime = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
    let Ok(read) = std::fs::read_dir(dir) else {
        return (Vec::new(), None);
    };
    let entries: Vec<_> = read.flatten().collect();
    let names: Vec<_> = entries.iter().map(|e| e.file_name()).collect();
    let stamp = DirStamp::of(mtime, names.iter().map(|n| n.as_os_str()), taken);
    let mut nodes: Vec<Node> = entries
        .into_iter()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if options.excluded(&name) {
                return None;
            }
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false) || (e.path().is_dir());
            Some(Node {
                path: e.path(),
                names: vec![name],
                is_dir,
                expanded: false,
                children: None,
                stamp: None,
                chain: Vec::new(),
            })
        })
        .collect();
    nodes.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.names[0].to_lowercase().cmp(&b.names[0].to_lowercase()))
    });
    (nodes, Some(stamp))
}

/// One visible row, flattened from the tree for the list.
#[derive(Clone, Debug)]
struct Row {
    path: PathBuf,
    names: Vec<String>,
    is_dir: bool,
    expanded: bool,
    depth: usize,
    /// The index path into the tree, to find the node again.
    index: Vec<usize>,
    /// For the tui skin's guides: whether this is its folder's last entry,
    /// and for each ancestor level below the root whether a line runs on.
    last: bool,
    rails: Vec<bool>,
}

pub struct FileTree {
    root: Node,
    rows: Vec<Row>,
    /// The lead selection (the row the arrows move), and every selected row.
    selected: Option<usize>,
    selection: Vec<usize>,
    /// Where a Shift+click range starts.
    anchor: Option<usize>,
    /// `files.keyboardNavigation` highlight: the cursor row when it is not
    /// the selection.
    highlight: Option<usize>,
    options: Options,
    renaming: Option<Renaming>,
    /// The press being dispatched began on a folder's arrow (`folder_arrow`);
    /// the row's own handler, which runs next, takes it.
    arrow_pressed: bool,
    /// Git status by path (M4): names coloured and badged as Fleet's.
    /// Shared, so the refresh compares and frees a map off the main
    /// thread (`Workspace::refresh_git`).
    statuses: Arc<HashMap<PathBuf, Status>>,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    /// The tui skin's grid as last laid out, columns by rows of cells.
    tui_grid: (usize, usize),
    /// The lists' scroll bars on the island's frame (the tui skin).
    tui_bars: crate::skin::FrameBars,
    /// The tui skin's first shown row: the tree scrolls by whole rows (rule 6).
    tui_scroll: RowScroll,
    /// A row the tui skin brings into view when it next lays out (the
    /// keyboard's row, a revealed file).
    tui_reveal: Option<usize>,
    /// The name of a compact chain Alt+Left and Alt+Right have underlined
    /// instead of the innermost: the chain row's path and the name's index.
    /// It holds while the keyboard's row stays on that row.
    segment: Option<(PathBuf, usize)>,
    /// What was typed to search the rows (empty: no search).
    query: String,
    /// Vim mode (`weep.vim.lists`): `/` typed (what follows searches, j and
    /// k included), and a first `g` waiting for `gg`.
    vim_slash: bool,
    vim_g: bool,
    /// The matched chars of each matching row, as of the last render.
    match_marks: HashMap<usize, Vec<usize>>,
    /// Where the keyboard's row was laid out, for its menu by keys.
    menu_anchor: crate::list::Anchor,
}

/// The path of name `segment` (0 = the outermost) of a compact chain of
/// `names` names whose innermost folder is `path`.
fn segment_path(path: &Path, names: usize, segment: usize) -> PathBuf {
    let up = names.saturating_sub(1).saturating_sub(segment);
    path.ancestors()
        .nth(up)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| path.to_path_buf())
}

/// The rows whose shown names (`a / b` for a chain) match `query` under
/// Goto's matcher, with the matched char indices; none for an empty query.
fn search_matches<'a>(
    names: impl Iterator<Item = &'a [String]>,
    query: &str,
) -> Vec<(usize, Vec<usize>)> {
    if query.is_empty() {
        return Vec::new();
    }
    names
        .enumerate()
        .filter_map(|(ix, names)| {
            weep_search::fuzzy::fuzzy_match(query, &names.join(SEPARATOR))
                .map(|m| (ix, m.positions))
        })
        .collect()
}

/// What stands between a compact chain's names.
const SEPARATOR: &str = " / ";

/// The match after (`forward`) or before the row `from` among the matching
/// rows `matches` (in row order); none past either end.
fn step_match(matches: &[usize], from: usize, forward: bool) -> Option<usize> {
    if forward {
        matches.iter().copied().find(|&m| m > from)
    } else {
        matches.iter().copied().rev().find(|&m| m < from)
    }
}

/// The row PageUp or PageDown lands on from `from` among `total` rows, a
/// page being the `visible` rows less one.
fn page_target(from: usize, total: usize, visible: usize, down: bool) -> usize {
    let page = visible.saturating_sub(1).max(1);
    if down {
        (from + page).min(total.saturating_sub(1))
    } else {
        from.saturating_sub(page)
    }
}

/// Each name of a chain with its char range in the joined text.
fn name_ranges(names: &[String]) -> Vec<std::ops::Range<usize>> {
    let mut at = 0;
    names
        .iter()
        .map(|n| {
            let len = n.chars().count();
            let range = at..at + len;
            at += len + SEPARATOR.chars().count();
            range
        })
        .collect()
}

/// `len` chars cut into runs, each with whether it is matched (one of
/// `positions`) and whether it is underlined (inside `underline`): the
/// row's name as [`marked_text`] styles it. Runs of one kind are joined.
fn mark_runs(
    len: usize,
    positions: &[usize],
    underline: Option<std::ops::Range<usize>>,
) -> Vec<(std::ops::Range<usize>, bool, bool)> {
    let mut runs: Vec<(std::ops::Range<usize>, bool, bool)> = Vec::new();
    for i in 0..len {
        let kind = (
            positions.contains(&i),
            underline.as_ref().is_some_and(|u| u.contains(&i)),
        );
        match runs.last_mut() {
            Some((range, matched, under)) if (*matched, *under) == kind => range.end = i + 1,
            _ => runs.push((i..i + 1, kind.0, kind.1)),
        }
    }
    runs
}

/// `text` styled for a row: the search's matched chars (`positions`, char
/// indices) on `search.match.background` in `search.match.text`, and the
/// chars of `underline` (a compact chain's chosen name) underlined.
fn marked_text(
    text: &str,
    positions: &[usize],
    underline: Option<(std::ops::Range<usize>, gpui::Hsla, f32)>,
    theme: &Theme,
) -> gpui::StyledText {
    use gpui::{HighlightStyle, UnderlineStyle};
    let byte_of = |char_ix: usize| {
        text.char_indices()
            .nth(char_ix)
            .map(|(b, _)| b)
            .unwrap_or(text.len())
    };
    let style = underline
        .as_ref()
        .map(|(_, color, thickness)| UnderlineStyle {
            thickness: px(*thickness),
            color: Some(*color),
            wavy: false,
        });
    let runs = mark_runs(
        text.chars().count(),
        positions,
        underline.map(|(range, _, _)| range),
    );
    let highlights = runs
        .into_iter()
        .filter(|(_, matched, under)| *matched || *under)
        .map(|(range, matched, under)| {
            let mut h = HighlightStyle {
                underline: style.filter(|_| under),
                ..Default::default()
            };
            if matched {
                h.color = Some(theme.search_match_text);
                h.background_color = Some(theme.search_match_bg);
            }
            (byte_of(range.start)..byte_of(range.end), h)
        });
    gpui::StyledText::new(text.to_string()).with_highlights(highlights)
}

impl EventEmitter<FileTreeEvent> for FileTree {}

/// Whether a plain click on a folder's row opens or closes it: every click on
/// the arrow, else the one `files.toggleFolderMode` asks for.
fn click_toggles_folder(mode: ClickMode, count: usize, on_arrow: bool) -> bool {
    on_arrow
        || match mode {
            ClickMode::Single => count == 1,
            ClickMode::Double => count == 2,
        }
}

/// Makes `arrow` a folder's arrow. It only notes the press: the event goes on
/// to the row, which takes the focus, selects, toggles and starts drags.
fn folder_arrow(arrow: gpui::Div, entity: &Entity<FileTree>) -> gpui::Div {
    let entity = entity.clone();
    arrow.on_mouse_down(MouseButton::Left, move |_, _, cx| {
        entity.update(cx, |this, _| this.arrow_pressed = true);
    })
}

impl Focusable for FileTree {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn bind_keys(cx: &mut App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("up", TreeUp, Some("FileTree")),
        KeyBinding::new("down", TreeDown, Some("FileTree")),
        KeyBinding::new("shift-up", TreeExtendUp, Some("FileTree")),
        KeyBinding::new("shift-down", TreeExtendDown, Some("FileTree")),
        KeyBinding::new("left", TreeLeft, Some("FileTree")),
        KeyBinding::new("right", TreeRight, Some("FileTree")),
        KeyBinding::new("enter", TreeOpen, Some("FileTree")),
        KeyBinding::new("space", TreeSelect, Some("FileTree")),
        KeyBinding::new("home", TreeHome, Some("FileTree")),
        KeyBinding::new("end", TreeEnd, Some("FileTree")),
        KeyBinding::new("pageup", TreePageUp, Some("FileTree")),
        KeyBinding::new("pagedown", TreePageDown, Some("FileTree")),
        // Before the workspace's `focus-editor`: a search's query goes first.
        KeyBinding::new("escape", TreeEscape, Some("FileTree")),
    ]);
}

impl FileTree {
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let options = Options::from(&cx.global::<AppSettings>().settings, true);
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| root.display().to_string());
        let mut root_node = Node {
            path: root,
            names: vec![name],
            is_dir: true,
            expanded: true,
            children: None,
            stamp: None,
            chain: Vec::new(),
        };
        root_node.load(&options);
        let mut tree = FileTree {
            root: root_node,
            rows: Vec::new(),
            selected: Some(0),
            selection: vec![0],
            anchor: None,
            menu_anchor: Default::default(),
            highlight: None,
            options,
            renaming: None,
            arrow_pressed: false,
            statuses: Arc::default(),
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            tui_grid: (0, 0),
            tui_bars: Default::default(),
            tui_scroll: RowScroll::default(),
            tui_reveal: None,
            segment: None,
            query: String::new(),
            vim_slash: false,
            vim_g: false,
            match_marks: HashMap::new(),
        };
        tree.rebuild_rows();
        tree
    }

    /// Scrolls the Fleet skin's list to `ix` and has the tui skin's rows
    /// bring it into view.
    fn scroll_to(&mut self, ix: usize) {
        self.scroll
            .scroll_to_item(ix, gpui::ScrollStrategy::Nearest);
        self.tui_reveal = Some(ix);
    }

    pub fn root_name(&self) -> String {
        self.root.name()
    }

    pub fn root_path(&self) -> &Path {
        &self.root.path
    }

    /// The selected row's path (the root's for the root row).
    pub fn selected_path(&self) -> Option<PathBuf> {
        self.selected
            .and_then(|ix| self.rows.get(ix))
            .map(|r| r.path.clone())
    }

    /// Every selected row's path, in row order.
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        let mut ixs = self.selection.clone();
        ixs.sort_unstable();
        ixs.dedup();
        ixs.into_iter()
            .filter_map(|ix| self.rows.get(ix))
            .map(|r| r.path.clone())
            .collect()
    }

    /// The folder the selection stands in: the row itself when it is a folder,
    /// else its parent.
    pub fn selected_dir(&self) -> Option<PathBuf> {
        let row = self.selected.and_then(|ix| self.rows.get(ix))?;
        if row.is_dir {
            Some(row.path.clone())
        } else {
            row.path.parent().map(Path::to_path_buf)
        }
    }

    /// `toggle-hidden-files`: dotfiles in or out of the tree.
    pub fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        self.options.show_hidden = !self.options.show_hidden;
        self.reload(cx);
    }

    /// Re-reads the folders after the disk changed (a file created, renamed
    /// or deleted), keeping what was expanded and selected where it still exists.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let expanded: Vec<PathBuf> = self
            .rows
            .iter()
            .filter(|r| r.is_dir && r.expanded && !r.index.is_empty())
            .map(|r| r.path.clone())
            .collect();
        let selected = self.selected_path();
        self.root.children = None;
        self.root.load(&self.options);
        for path in expanded {
            self.expand_to(&path);
        }
        self.rebuild_rows();
        if let Some(path) = selected {
            if let Some(ix) = self.rows.iter().position(|r| r.path == path) {
                self.set_single(ix);
            }
        }
        cx.notify();
    }

    /// The folders whose entries the tree has read, each stamped as it was
    /// read, for the disk poll (`Workspace::watch_folders`): a file another
    /// program creates, deletes or renames in one of them reloads the tree.
    /// Folders the tree has not opened are not looked at: what is in them
    /// does not show.
    pub fn watched(&self) -> Vec<(PathBuf, DirStamp)> {
        let mut out = Vec::new();
        self.root.stamps(&mut out);
        out
    }

    /// Expands the folders down to `path` (itself included when it is a folder).
    fn expand_to(&mut self, path: &Path) {
        let Ok(rel) = path.strip_prefix(&self.root.path) else {
            return;
        };
        let options = self.options.clone();
        let mut node = &mut self.root;
        let mut remaining: Vec<_> = rel.components().collect();
        while !remaining.is_empty() {
            node.load(&options);
            let Some(children) = node.children.as_mut() else {
                return;
            };
            let found = children.iter().position(|child| {
                child.names.len() <= remaining.len()
                    && child
                        .names
                        .iter()
                        .zip(remaining.iter())
                        .all(|(name, comp)| comp.as_os_str() == name.as_str())
            });
            let Some(i) = found else {
                return;
            };
            let n = children[i].names.len();
            remaining.drain(..n);
            node = &mut children[i];
            if node.is_dir {
                node.load(&options);
                node.expanded = true;
            }
        }
    }

    /// Re-reads the settings; a change in what is shown reloads the folder.
    fn refresh_options(&mut self, cx: &App) {
        let options = Options::from(
            &cx.global::<AppSettings>().settings,
            self.options.show_hidden,
        );
        if options == self.options {
            return;
        }
        let reload =
            options.compact != self.options.compact || options.exclude != self.options.exclude;
        self.options = options;
        if self.options.navigation == KeyboardNavigation::Select {
            self.highlight = None;
        }
        if reload {
            let selected = self.selected_path();
            self.root.children = None;
            self.root.load(&self.options);
            self.rebuild_rows();
            if let Some(path) = selected {
                self.select_path(&path);
            }
        }
    }

    fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        rows.push(Row {
            path: self.root.path.clone(),
            names: self.root.names.clone(),
            is_dir: true,
            expanded: true,
            depth: 0,
            index: Vec::new(),
            last: true,
            rails: Vec::new(),
        });
        fn walk(
            node: &Node,
            depth: usize,
            index: &mut Vec<usize>,
            rails: &mut Vec<bool>,
            rows: &mut Vec<Row>,
        ) {
            let Some(children) = &node.children else {
                return;
            };
            for (i, child) in children.iter().enumerate() {
                let last = i + 1 == children.len();
                index.push(i);
                rows.push(Row {
                    path: child.path.clone(),
                    names: child.names.clone(),
                    is_dir: child.is_dir,
                    expanded: child.expanded,
                    depth,
                    index: index.clone(),
                    last,
                    rails: rails.clone(),
                });
                if child.is_dir && child.expanded {
                    rails.push(!last);
                    walk(child, depth + 1, index, rails, rows);
                    rails.pop();
                }
                index.pop();
            }
        }
        walk(&self.root, 1, &mut Vec::new(), &mut Vec::new(), &mut rows);
        self.rows = rows;
        let last = self.rows.len().saturating_sub(1);
        if let Some(s) = self.selected {
            if s > last {
                self.set_single(last);
            }
        }
        self.selection.retain(|ix| *ix <= last);
        if let Some(h) = self.highlight {
            if h > last {
                self.highlight = Some(last);
            }
        }
    }

    fn node_mut(&mut self, index: &[usize]) -> &mut Node {
        let mut node = &mut self.root;
        for &i in index {
            node = &mut node.children.as_mut().unwrap()[i];
        }
        node
    }

    // ---- selection --------------------------------------------------------------

    /// The keyboard's row is going to `ix`: a compact chain's underlined
    /// name goes back to the innermost once the row is left.
    fn leave_row_for(&mut self, ix: usize) {
        if self.cursor_row() != ix {
            self.segment = None;
        }
    }

    /// One selected row, the anchor and the highlight on it.
    fn set_single(&mut self, ix: usize) {
        self.leave_row_for(ix);
        self.selected = Some(ix);
        self.selection = vec![ix];
        self.anchor = Some(ix);
        self.highlight = Some(ix);
    }

    /// Ctrl+click: the row joins or leaves the selection.
    fn toggle_in_selection(&mut self, ix: usize) {
        self.leave_row_for(ix);
        if let Some(pos) = self.selection.iter().position(|s| *s == ix) {
            if self.selection.len() > 1 {
                self.selection.remove(pos);
                if self.selected == Some(ix) {
                    self.selected = self.selection.last().copied();
                }
            }
        } else {
            self.selection.push(ix);
            self.selected = Some(ix);
        }
        self.anchor = Some(ix);
        self.highlight = Some(ix);
    }

    /// Shift+click or Shift+arrow: everything from the anchor to `ix`.
    fn select_range_to(&mut self, ix: usize) {
        self.leave_row_for(ix);
        let anchor = self.anchor.or(self.selected).unwrap_or(ix);
        let (a, b) = if anchor <= ix {
            (anchor, ix)
        } else {
            (ix, anchor)
        };
        self.selection = (a..=b).collect();
        self.selected = Some(ix);
        self.anchor = Some(anchor);
        self.highlight = Some(ix);
    }

    fn is_selected(&self, ix: usize) -> bool {
        self.selection.contains(&ix)
    }

    fn toggle(&mut self, row_ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return;
        };
        if row.index.is_empty() {
            return;
        }
        let options = self.options.clone();
        let node = self.node_mut(&row.index);
        if node.is_dir {
            if !node.expanded {
                node.load(&options);
            }
            node.expanded = !node.expanded;
            self.rebuild_rows();
            cx.notify();
        }
    }

    fn set_expanded(&mut self, row_ix: usize, expanded: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return;
        };
        if row.index.is_empty() || !row.is_dir {
            return;
        }
        let options = self.options.clone();
        let node = self.node_mut(&row.index);
        if node.expanded != expanded {
            if expanded {
                node.load(&options);
            }
            node.expanded = expanded;
            self.rebuild_rows();
            cx.notify();
        }
    }

    /// Enter: a folder toggles, a file opens in its own tab.
    fn activate(&mut self, row_ix: usize, cx: &mut Context<Self>) {
        self.query.clear();
        self.set_single(row_ix);
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return;
        };
        if row.is_dir {
            self.toggle(row_ix, cx);
        } else {
            cx.emit(FileTreeEvent::Open {
                path: row.path,
                preview: false,
            });
        }
        cx.notify();
    }

    /// A mouse click, counted and with its modifiers: Ctrl toggles the row in
    /// the selection, Shift extends it; otherwise what opens or toggles depends
    /// on `files.openFileMode` and `files.toggleFolderMode`, except that a
    /// folder's arrow (`on_arrow`) toggles it on every click.
    fn click(
        &mut self,
        row_ix: usize,
        count: usize,
        on_arrow: bool,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        if ctrl {
            self.toggle_in_selection(row_ix);
            cx.notify();
            return;
        }
        if shift {
            self.select_range_to(row_ix);
            cx.notify();
            return;
        }
        self.set_single(row_ix);
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return;
        };
        if row.is_dir {
            if click_toggles_folder(self.options.toggle_mode, count, on_arrow) {
                self.toggle(row_ix, cx);
            }
        } else {
            match (self.options.open_mode, count) {
                // A single click: a preview tab when the setting is on; the
                // second click of a double promotes it to a real tab.
                (ClickMode::Single, 1) => cx.emit(FileTreeEvent::Open {
                    path: row.path,
                    preview: self.options.preview,
                }),
                (ClickMode::Single, 2) | (ClickMode::Double, 2) => cx.emit(FileTreeEvent::Open {
                    path: row.path,
                    preview: false,
                }),
                _ => {}
            }
        }
        cx.notify();
    }

    /// A right click: the row joins the selection if it is not in it, then
    /// the workspace opens the menu for it.
    fn right_click(&mut self, row_ix: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.is_selected(row_ix) {
            self.set_single(row_ix);
        } else {
            self.selected = Some(row_ix);
        }
        if let Some(row) = self.rows.get(row_ix) {
            cx.emit(FileTreeEvent::ContextMenu {
                is_dir: row.is_dir,
                position,
            });
        }
        cx.notify();
    }

    /// `show-context-menu` from the keyboard: the lead row's menu, under
    /// the row (the keyboard probe, §6: by the row, nothing highlighted),
    /// at `position` before the row was ever laid out.
    pub fn request_context_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(ix) = self.highlight.or(self.selected) {
            let at = self.menu_anchor.at(position);
            self.right_click(ix, at, cx);
        }
    }

    /// The arrows: in select mode they move the selection and preview the
    /// file they land on (Fleet 1.48: every move opens it in the preview
    /// tab; with `editor.previewTab` off WEEP opens nothing); in highlight
    /// mode only the cursor rectangle moves.
    fn arrow(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let ix = ix.min(self.rows.len() - 1);
        match self.options.navigation {
            KeyboardNavigation::Select => {
                let moved = self.selected != Some(ix) || self.selection.len() > 1;
                self.set_single(ix);
                if moved {
                    self.preview(ix, cx);
                }
            }
            KeyboardNavigation::Highlight => {
                self.leave_row_for(ix);
                self.highlight = Some(ix);
            }
        }
        self.scroll_to(ix);
        cx.notify();
    }

    /// Row `ix`'s file in the preview tab, the tree keeping the focus.
    fn preview(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        if !row.is_dir && self.options.preview {
            cx.emit(FileTreeEvent::Open {
                path: row.path.clone(),
                preview: true,
            });
        }
    }

    /// The rows matching the search query, with their matched chars.
    fn matches(&self) -> Vec<(usize, Vec<usize>)> {
        search_matches(self.rows.iter().map(|r| r.names.as_slice()), &self.query)
    }

    /// Up and Down while a query is typed: to the previous or next match.
    fn step_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        let rows: Vec<usize> = self.matches().into_iter().map(|(ix, _)| ix).collect();
        if let Some(ix) = step_match(&rows, self.cursor_row(), forward) {
            self.arrow(ix, cx);
        }
    }

    /// The query changed: the keyboard's row stays on a match, else goes to
    /// the first one (none: it stays where it is).
    fn search_changed(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<usize> = self.matches().into_iter().map(|(ix, _)| ix).collect();
        if !rows.contains(&self.cursor_row()) {
            if let Some(&first) = rows.first() {
                self.arrow(first, cx);
            }
        }
        cx.notify();
    }

    /// Typing in the tree: a printable char extends the search, Backspace
    /// takes one back. Runs only for keys no binding took.
    fn key_down(&mut self, event: &gpui::KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.is_some() {
            return;
        }
        let ks = &event.keystroke;
        // Vim mode (`weep.vim.lists`): j and k move where Fleet's open the
        // search; `/` opens it (`list::vim_list_key`).
        if self.query.is_empty() && !self.vim_slash && crate::vim::lists(cx) {
            let g = std::mem::take(&mut self.vim_g);
            let page = self.visible_rows(cx);
            if let Some(key) = crate::list::vim_list_key(ks, g, page) {
                use crate::list::{Move, VimListKey};
                cx.stop_propagation();
                let row = self.cursor_row();
                let last = self.rows.len().saturating_sub(1);
                let to = match key {
                    VimListKey::G => {
                        self.vim_g = true;
                        return;
                    }
                    VimListKey::Search => {
                        self.vim_slash = true;
                        return;
                    }
                    VimListKey::Move(Move::Down, n) => (row + n).min(last),
                    VimListKey::Move(Move::Up, n) => row.saturating_sub(n),
                    VimListKey::Move(Move::End, _) => last,
                    VimListKey::Move(_, _) => 0,
                };
                return self.arrow(to, cx);
            }
        }
        let m = ks.modifiers;
        if m.control || m.alt || m.platform || m.function {
            return;
        }
        if ks.key == "backspace" {
            if self.query.pop().is_some() {
                cx.stop_propagation();
                self.search_changed(cx);
            }
            return;
        }
        let Some(typed) = ks.key_char.as_ref() else {
            return;
        };
        if typed.is_empty() || typed.chars().any(char::is_control) {
            return;
        }
        // A space starts no search (Space selects); inside one it is text.
        if typed == " " && self.query.is_empty() {
            return;
        }
        cx.stop_propagation();
        self.query.push_str(typed);
        self.search_changed(cx);
    }

    /// Escape: a search's query goes first; with none the key goes on to
    /// the workspace's `focus-editor`.
    fn escape(&mut self, _: &TreeEscape, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.vim_slash) && self.query.is_empty() {
            return;
        }
        if self.query.is_empty() {
            cx.propagate();
            return;
        }
        self.query.clear();
        cx.notify();
    }

    /// How many rows the tree shows: a page for PageUp and PageDown.
    fn visible_rows(&self, cx: &App) -> usize {
        if Skin::current(cx) == Skin::Tui {
            return self.tui_grid.1.max(1);
        }
        let m = cx.global::<Metrics>();
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        (f32::from(height) / m.tree_row_height).floor().max(1.) as usize
    }

    fn home(&mut self, _: &TreeHome, _: &mut Window, cx: &mut Context<Self>) {
        self.arrow(0, cx);
    }

    fn end(&mut self, _: &TreeEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.arrow(self.rows.len().saturating_sub(1), cx);
    }

    fn page_up(&mut self, _: &TreePageUp, _: &mut Window, cx: &mut Context<Self>) {
        let to = page_target(
            self.cursor_row(),
            self.rows.len(),
            self.visible_rows(cx),
            false,
        );
        self.arrow(to, cx);
    }

    fn page_down(&mut self, _: &TreePageDown, _: &mut Window, cx: &mut Context<Self>) {
        let to = page_target(
            self.cursor_row(),
            self.rows.len(),
            self.visible_rows(cx),
            true,
        );
        self.arrow(to, cx);
    }

    /// The index of the underlined name of row `ix`'s compact chain (the
    /// innermost unless Alt+Left moved it); none for a row of one name.
    fn segment_of(&self, ix: usize) -> Option<usize> {
        let row = self.rows.get(ix)?;
        if row.names.len() < 2 || row.index.is_empty() {
            return None;
        }
        match &self.segment {
            Some((path, s)) if *path == row.path => Some((*s).min(row.names.len() - 1)),
            _ => Some(row.names.len() - 1),
        }
    }

    /// `files/next-compact-folder` and `files/previous-compact-folder`: the
    /// underline to the next or previous name of the chain, no wrap.
    fn step_segment(&mut self, forward: bool, cx: &mut Context<Self>) {
        let ix = self.cursor_row();
        let Some(current) = self.segment_of(ix) else {
            return;
        };
        let last = self.rows[ix].names.len() - 1;
        let to = if forward {
            (current + 1).min(last)
        } else {
            current.saturating_sub(1)
        };
        self.segment = Some((self.rows[ix].path.clone(), to));
        cx.notify();
    }

    fn next_compact_folder(
        &mut self,
        _: &NextCompactFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_segment(true, cx);
    }

    fn previous_compact_folder(
        &mut self,
        _: &PreviousCompactFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_segment(false, cx);
    }

    /// What `files/rename` renames with the tree focused: the selected
    /// row's path, or for a compact chain the underlined name's folder.
    pub fn rename_target(&self) -> Option<PathBuf> {
        let ix = self.selected?;
        let row = self.rows.get(ix)?;
        match self.segment_of(ix).filter(|_| ix == self.cursor_row()) {
            Some(s) => Some(segment_path(&row.path, row.names.len(), s)),
            None => Some(row.path.clone()),
        }
    }

    /// The row the keyboard stands on: the highlight, else the lead selection.
    fn cursor_row(&self) -> usize {
        self.highlight.or(self.selected).unwrap_or(0)
    }

    /// `files.selectOpenedFile`: the editor's file becomes the selected row,
    /// its folders expanded, scrolled into view. Returns whether it is under the root.
    pub fn select_path(&mut self, path: &Path) -> bool {
        if !self.options.select_opened {
            return false;
        }
        self.reveal_path(path)
    }

    /// Expands to the path and selects its row whatever `files.selectOpenedFile` says.
    pub fn reveal_path(&mut self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.root.path) else {
            return false;
        };
        let options = self.options.clone();
        // Expand along the way; a compact chain's row stands for its innermost folder.
        let mut node = &mut self.root;
        let mut remaining: Vec<_> = rel.components().collect();
        while !remaining.is_empty() {
            node.load(&options);
            let Some(children) = node.children.as_mut() else {
                return false;
            };
            let mut found = None;
            for (i, child) in children.iter().enumerate() {
                let n = child.names.len();
                if n <= remaining.len()
                    && child
                        .names
                        .iter()
                        .zip(remaining.iter())
                        .all(|(name, comp)| comp.as_os_str() == name.as_str())
                {
                    found = Some((i, n));
                    break;
                }
            }
            let Some((i, n)) = found else {
                return false;
            };
            remaining.drain(..n);
            node = &mut children[i];
            if node.is_dir && !remaining.is_empty() {
                node.load(&options);
                node.expanded = true;
            }
        }
        self.rebuild_rows();
        if let Some(ix) = self.rows.iter().position(|r| r.path == path) {
            self.set_single(ix);
            self.scroll_to(ix);
            true
        } else {
            false
        }
    }

    fn up(&mut self, _: &TreeUp, _: &mut Window, cx: &mut Context<Self>) {
        if !self.query.is_empty() {
            return self.step_search(false, cx);
        }
        let ix = self.cursor_row().saturating_sub(1);
        self.arrow(ix, cx);
    }

    fn down(&mut self, _: &TreeDown, _: &mut Window, cx: &mut Context<Self>) {
        if !self.query.is_empty() {
            return self.step_search(true, cx);
        }
        let ix = self.cursor_row() + 1;
        self.arrow(ix, cx);
    }

    fn extend_up(&mut self, _: &TreeExtendUp, _: &mut Window, cx: &mut Context<Self>) {
        let ix = self.cursor_row().saturating_sub(1);
        self.select_range_to(ix);
        self.scroll_to(ix);
        cx.notify();
    }

    fn extend_down(&mut self, _: &TreeExtendDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let ix = (self.cursor_row() + 1).min(self.rows.len() - 1);
        self.select_range_to(ix);
        self.scroll_to(ix);
        cx.notify();
    }

    fn left(&mut self, _: &TreeLeft, _: &mut Window, cx: &mut Context<Self>) {
        let ix = self.cursor_row();
        let Some(row) = self.rows.get(ix).cloned() else {
            return;
        };
        if row.is_dir && row.expanded && !row.index.is_empty() {
            self.set_expanded(ix, false, cx);
        } else if row.depth > 0 {
            // To the parent row: the nearest row above with a smaller depth.
            if let Some(parent) = (0..ix).rev().find(|&i| self.rows[i].depth < row.depth) {
                self.arrow(parent, cx);
            }
        }
    }

    fn right(&mut self, _: &TreeRight, _: &mut Window, cx: &mut Context<Self>) {
        let ix = self.cursor_row();
        let Some(row) = self.rows.get(ix).cloned() else {
            return;
        };
        if row.is_dir && !row.expanded {
            self.set_expanded(ix, true, cx);
        } else if row.is_dir && ix + 1 < self.rows.len() {
            self.arrow(ix + 1, cx);
        }
    }

    fn open(&mut self, _: &TreeOpen, _: &mut Window, cx: &mut Context<Self>) {
        let ix = self.cursor_row();
        self.activate(ix, cx);
    }

    /// Space: in highlight mode the highlighted row becomes the selection
    /// and a file opens in the preview tab (a folder is selected, not
    /// opened); in select mode nothing (Fleet 1.48, the keyboard probe).
    fn select_action(&mut self, _: &TreeSelect, _: &mut Window, cx: &mut Context<Self>) {
        let ix = self.cursor_row();
        match self.options.navigation {
            KeyboardNavigation::Highlight => {
                self.set_single(ix);
                self.preview(ix, cx);
                cx.notify();
            }
            KeyboardNavigation::Select => {}
        }
    }

    /// The git statuses coloured by, for the refresh to compare its new
    /// ones with.
    pub fn statuses(&self) -> Arc<HashMap<PathBuf, Status>> {
        self.statuses.clone()
    }

    /// The git statuses to colour by, already known to differ from the
    /// ones shown; gives back the ones they replace, for the caller to free
    /// off the main thread (with every file of an untracked build folder
    /// listed, a map can hold hundreds of thousands of paths).
    pub fn set_statuses(
        &mut self,
        statuses: Arc<HashMap<PathBuf, Status>>,
        cx: &mut Context<Self>,
    ) -> Arc<HashMap<PathBuf, Status>> {
        cx.notify();
        std::mem::replace(&mut self.statuses, statuses)
    }

    // ---- inline rename ------------------------------------------------------------

    /// `files/rename` on a row: the row becomes a text field holding the name
    /// with its stem selected. False when the path is not in this tree.
    pub fn start_rename(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A name inside a compact chain is renamed in the chain's row.
        let chain_row = self
            .rows
            .iter()
            .find(|r| r.path != path && r.names.len() > 1 && r.path.starts_with(path))
            .filter(|r| {
                let depth = r.path.components().count() - path.components().count();
                depth < r.names.len()
            })
            .map(|r| r.path.clone());
        let row = match chain_row {
            Some(row) => row,
            None if self.reveal_path(path) => path.to_path_buf(),
            None => return false,
        };
        self.query.clear();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let stem = if path.is_dir() {
            name.len()
        } else {
            name.rfind('.').filter(|&i| i > 0).unwrap_or(name.len())
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_text(&name, cx);
            input.select_range(0..stem, cx);
            input
        });
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Submit { .. } => this.finish_rename(cx),
            InputEvent::Cancel => this.cancel_rename(cx),
            _ => {}
        });
        input.read(cx).focus_handle(cx).focus(window, cx);
        self.renaming = Some(Renaming {
            path: path.to_path_buf(),
            row,
            input,
            _subscription: subscription,
        });
        cx.notify();
        true
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.renaming.take().is_some() {
            cx.notify();
        }
    }

    fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        let name = renaming.input.read(cx).text().trim().to_string();
        let from = renaming.path;
        if name.is_empty() || name.contains(['/', '\\']) {
            cx.notify();
            return;
        }
        let to = from.with_file_name(&name);
        // A compact chain's row is its innermost folder, under the new name.
        let row = match renaming.row.strip_prefix(&from) {
            Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
            _ => to.clone(),
        };
        if to != from {
            match std::fs::rename(&from, &to) {
                Ok(()) => {
                    self.reload(cx);
                    self.reveal_path(&row);
                    self.rebuild_rows();
                    cx.emit(FileTreeEvent::Renamed { from, to });
                }
                Err(e) => eprintln!("weep: cannot rename {}: {e}", from.display()),
            }
        }
        cx.notify();
    }

    // ---- drag and drop ------------------------------------------------------------

    /// Moves the dragged paths into the folder at `row_ix` (a file row's
    /// parent folder); each move is reported so open tabs can follow.
    fn drop_onto(&mut self, row_ix: usize, paths: &[PathBuf], cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return;
        };
        let target = if row.is_dir {
            row.path.clone()
        } else {
            match row.path.parent() {
                Some(p) => p.to_path_buf(),
                None => return,
            }
        };
        let mut moved = false;
        for from in paths {
            let Some(name) = from.file_name() else {
                continue;
            };
            let to = target.join(name);
            if *from == to || to.starts_with(from) || to.exists() {
                continue;
            }
            match std::fs::rename(from, &to) {
                Ok(()) => {
                    moved = true;
                    cx.emit(FileTreeEvent::Moved {
                        from: from.clone(),
                        to,
                    });
                }
                Err(e) => eprintln!("weep: cannot move {}: {e}", from.display()),
            }
        }
        if moved {
            self.reload(cx);
            self.expand_to(&target);
            self.rebuild_rows();
            cx.notify();
        }
    }

    fn render_row(
        &self,
        ix: usize,
        focused: bool,
        theme: &Theme,
        m: &Metrics,
        entity: &gpui::Entity<FileTree>,
        tui: Option<(Cell, usize, usize)>,
    ) -> gpui::Stateful<gpui::Div> {
        let row = &self.rows[ix];
        let selected = self.is_selected(ix);
        let highlighted = focused
            && self.options.navigation == KeyboardNavigation::Highlight
            && self.highlight == Some(ix);
        let is_root = row.index.is_empty();
        let indent = if is_root {
            m.tree_root_pad_left
        } else {
            m.tree_pad_left + (row.depth - 1) as f32 * m.tree_indent
        };
        let first: SharedString = row.names.first().cloned().unwrap_or_default().into();
        // The search's matched chars and the chain's underlined name.
        let marks: Vec<usize> = self.match_marks.get(&ix).cloned().unwrap_or_default();
        let segment = self.segment_of(ix).filter(|_| ix == self.cursor_row());
        let underline_color = if focused {
            theme.tree_compact_selector_focused
        } else {
            theme.tree_compact_selector
        };
        let ranges = name_ranges(&row.names);
        let marked: Vec<gpui::StyledText> = row
            .names
            .iter()
            .zip(&ranges)
            .enumerate()
            .map(|(i, (name, range))| {
                let positions: Vec<usize> = marks
                    .iter()
                    .filter(|&&p| range.contains(&p))
                    .map(|p| p - range.start)
                    .collect();
                let underline = (segment == Some(i)).then(|| {
                    (
                        0..name.chars().count(),
                        underline_color,
                        m.tree_compact_underline,
                    )
                });
                marked_text(name, &positions, underline, theme)
            })
            .collect();
        // The tui skin's row writes the chain as one text.
        let tui_underline = segment
            .and_then(|s| ranges.get(s).cloned())
            .map(|range| (range, underline_color, m.tree_compact_underline));
        let status = self.statuses.get(&row.path).copied();
        // Fleet colours a file's name by its git status whatever the row's
        // state (eighth pass: added and untracked green, modified and renamed
        // blue; deleted and conflict are the diff colours, an estimate).
        let text_color = match status {
            Some(Status::Added) | Some(Status::Untracked) => theme.git_added_text,
            Some(Status::Modified) | Some(Status::Renamed) => theme.git_modified_text,
            Some(Status::Deleted) => theme.git_deleted_text,
            Some(Status::Conflict) => theme.git_conflict_text,
            _ if selected && focused => theme.list_text_focused,
            _ => theme.list_text,
        };
        let badge: Option<gpui::AnyElement> = status.and_then(|s| {
            let glyph = |text: &'static str, size: f32, color| {
                div()
                    .text_size(px(size))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(text)
                    .into_any_element()
            };
            let dot = |color| {
                div()
                    .size(px(m.tree_badge_dot))
                    .rounded_full()
                    .bg(color)
                    .into_any_element()
            };
            Some(match s {
                Status::Added => glyph("+", m.tree_badge_plus_font, theme.icon_green),
                Status::Untracked => glyph("?", m.tree_badge_font, theme.icon_green),
                Status::Modified | Status::Renamed => dot(theme.icon_blue),
                Status::Deleted => dot(theme.icon_red),
                Status::Conflict => dot(theme.icon_yellow),
                Status::Ignored => return None,
            })
        });
        // The tui skin names a row by its place on screen (`slot`), so the
        // hover gpui keeps per element stays with the pointer when the rows
        // scroll under it.
        let id: ElementId = ElementId::NamedInteger(
            "tree-row".into(),
            tui.map_or(ix, |(_, _, slot)| slot) as u64,
        );
        let drag_paths = if selected {
            self.selected_paths()
        } else {
            vec![row.path.clone()]
        };
        let ghost_title: SharedString = if drag_paths.len() > 1 {
            format!("{} and {} more", first, drag_paths.len() - 1).into()
        } else {
            first.clone()
        };
        let ghost_icon = if row.is_dir {
            "expui/nodes/folder"
        } else {
            file_icon(&first)
        };
        let drag_bg = theme.drag_bg;
        let drag_border = theme.drag_border_highlight;
        let renaming = self
            .renaming
            .as_ref()
            .filter(|r| r.row == row.path)
            .map(|r| r.input.clone());
        let not_renaming = renaming.is_none();
        let body: gpui::AnyElement = match tui {
            Some((cell, cols, slot)) => self.tui_row_body(
                ix,
                slot,
                cell,
                cols,
                selected,
                focused,
                highlighted,
                text_color,
                status,
                renaming,
                marked_text(&row.names.join(SEPARATOR), &marks, tui_underline, theme),
                entity,
                theme,
                m,
            ),
            // The id lets gpui keep the hover with the pointer: without one
            // the fill stays where the wheel left it until another redraw.
            None => div()
                .id(ElementId::NamedInteger("tree-row-body".into(), ix as u64))
                .h_full()
                .w_full()
                .flex()
                .items_center()
                .pl(px(indent))
                .pr(px(m.panel_pad_x))
                .rounded(px(m.tree_row_radius))
                .when(selected && focused, |d| d.bg(theme.list_bg_focused))
                .when(selected && !focused, |d| d.bg(theme.list_bg_selected))
                .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                .when(highlighted, |d| {
                    d.border(px(m.tree_highlight_border))
                        .border_color(theme.tree_focus_border)
                })
                // The renamed row: Fleet's focus ring around icon and field.
                .when(renaming.is_some(), |d| {
                    d.border(px(m.input_focus_border))
                        .border_color(theme.input_focus_border)
                })
                .when(!is_root, |d| {
                    d.child(
                        div()
                            .size(px(m.icon_size))
                            .flex_shrink_0()
                            .mr(px(m.tree_icon_gap))
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|d| {
                                if row.is_dir {
                                    let chevron = if row.expanded {
                                        "expui/general/chevronDown"
                                    } else {
                                        "expui/general/chevronRight"
                                    };
                                    d.h_full()
                                        .when(not_renaming, |d| folder_arrow(d, entity))
                                        .child(icon(chevron, m.icon_size, theme.icon_secondary))
                                } else {
                                    d.child(icon(
                                        file_icon(&first),
                                        m.icon_size,
                                        theme.icon_secondary,
                                    ))
                                }
                            }),
                    )
                })
                .map(|d| match renaming {
                    Some(input) => d.child(div().flex_1().min_w_0().h_full().child(input)),
                    None => {
                        // The ellipsis belongs to the last name alone, in a box as
                        // wide as the row has left. A text sized to its own shaped
                        // width must not truncate: gpui's truncator adds up single
                        // glyph advances, which a kerned pair ("_v", "y.") makes
                        // wider than the shaped line, and the name lost its end
                        // with room to spare (`label.rs`). The root row's
                        // label runs to the island's edge and is clipped there,
                        // without an ellipsis (Windows probe).
                        let name = |name: gpui::StyledText, last: bool| {
                            if last && !is_root {
                                div().flex_1().min_w_0().truncate().child(name)
                            } else {
                                div().flex_shrink_0().child(name)
                            }
                        };
                        let count = marked.len();
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_color(text_color)
                                .children(marked.into_iter().enumerate().flat_map(|(i, n)| {
                                    let separator = (i > 0).then(|| {
                                        div()
                                            .flex_shrink_0()
                                            .px(px(5. * m.zoom))
                                            .text_color(theme.text_tertiary)
                                            .child("/")
                                    });
                                    separator.into_iter().chain([name(n, i + 1 == count)])
                                })),
                        )
                    }
                })
                .children(badge.map(|b| {
                    div()
                        .ml_auto()
                        .size(px(m.tree_badge_box))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(b)
                }))
                .into_any_element(),
        };
        // The row keeps the 26 px pitch; the background inside it is 24 tall
        // (Windows probe), so the hover and selection washes sit 1 px in.
        let lead = self.highlight.or(self.selected) == Some(ix);
        div()
            .id(id)
            .when(lead, |d| d.child(self.menu_anchor.child()))
            .h(px(tui.map_or(m.tree_row_height, |(cell, _, _)| cell.h)))
            .when(tui.is_none(), |d| d.py(px(m.tree_row_inset)))
            .w_full()
            .cursor_pointer()
            .when(not_renaming, |d| {
                d.on_mouse_down(MouseButton::Left, {
                    let entity = entity.clone();
                    move |event, window, cx| {
                        let count = event.click_count;
                        let ctrl = event.modifiers.control || event.modifiers.platform;
                        let shift = event.modifiers.shift;
                        entity.update(cx, |this, cx| {
                            this.cancel_rename(cx);
                            this.query.clear();
                            this.focus_handle.focus(window, cx);
                            let on_arrow = std::mem::take(&mut this.arrow_pressed);
                            this.click(ix, count, on_arrow, ctrl, shift, cx);
                        });
                    }
                })
            })
            .on_mouse_down(MouseButton::Right, {
                let entity = entity.clone();
                move |event, window, cx| {
                    let position = event.position;
                    entity.update(cx, |this, cx| {
                        this.focus_handle.focus(window, cx);
                        this.right_click(ix, position, cx);
                    });
                }
            })
            .when(!is_root, |d| {
                d.on_drag(DraggedPaths { paths: drag_paths }, move |_, at, _, cx| {
                    let ghost = cx.new(|_| DragGhost {
                        title: ghost_title.clone(),
                        icon: ghost_icon,
                    });
                    crate::drag_ghost::snapped(at, ghost, cx)
                })
            })
            .drag_over::<DraggedPaths>(move |style, _, _, _| {
                // The tui skin's drop target is its row filled, no outline.
                if tui.is_some() {
                    style.bg(drag_bg)
                } else {
                    style.bg(drag_bg).border_1().border_color(drag_border)
                }
            })
            .on_drop({
                let entity = entity.clone();
                move |dragged: &DraggedPaths, _, cx| {
                    let paths = dragged.paths.clone();
                    entity.update(cx, |this, cx| this.drop_onto(ix, &paths, cx));
                }
            })
            .child(body)
    }

    /// A row in the tui skin, one cell high and `cols` cells wide: the guides,
    /// a mark cell (the folder's chevron or the file's glyph), a gap, the
    /// name, and the git status as a letter in the last column. The washes
    /// are square and run the full row, like a terminal's reverse video.
    #[allow(clippy::too_many_arguments)]
    fn tui_row_body(
        &self,
        ix: usize,
        slot: usize,
        cell: Cell,
        cols: usize,
        selected: bool,
        focused: bool,
        highlighted: bool,
        text_color: gpui::Hsla,
        status: Option<Status>,
        renaming: Option<Entity<TextInput>>,
        name: gpui::StyledText,
        entity: &Entity<FileTree>,
        theme: &Theme,
        m: &Metrics,
    ) -> gpui::AnyElement {
        let row = &self.rows[ix];
        let is_root = row.index.is_empty();
        let has_arrow = row.is_dir && !is_root && renaming.is_none();
        let mark = |text: &'static str, color| {
            div()
                .w(px(cell.w))
                .flex_shrink_0()
                .text_color(color)
                .child(text)
        };
        let (glyph, glyph_color) = if row.is_dir {
            (if row.expanded { "▾" } else { "▸" }, theme.icon_secondary)
        } else {
            skin::file_glyph(&row.names[0], theme)
        };
        let letter = status.and_then(|s| {
            Some(match s {
                Status::Added => ("A", theme.icon_green),
                Status::Untracked => ("?", theme.icon_green),
                Status::Modified => ("M", theme.icon_blue),
                Status::Renamed => ("R", theme.icon_blue),
                Status::Deleted => ("D", theme.icon_red),
                Status::Conflict => ("U", theme.icon_yellow),
                Status::Ignored => return None,
            })
        });
        div()
            // An id, so gpui tracks the hover below and redraws when the
            // pointer moves onto or off the row (without one the fill only
            // followed the pointer on some other redraw, e.g. a wheel turn).
            .id(ElementId::NamedInteger("tree-row-body".into(), slot as u64))
            .h(px(cell.h))
            .w(px(cols as f32 * cell.w))
            .flex()
            .items_center()
            .when(selected && focused, |d| d.bg(theme.list_bg_focused))
            .when(selected && !focused, |d| d.bg(theme.list_bg_selected))
            .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
            // The keyboard's highlighted row: filled as hovered, not outlined.
            .when(highlighted && !selected, |d| d.bg(theme.list_bg_hovered))
            .when(!is_root, |d| {
                d.child(skin::guides(
                    cell,
                    row.rails.clone(),
                    row.last,
                    theme.text_tertiary,
                    *m,
                ))
            })
            .child(mark(glyph, glyph_color).when(has_arrow, |d| folder_arrow(d, entity)))
            .child(div().w(px(cell.w)).flex_shrink_0())
            .map(|d| match renaming {
                Some(input) => d.child(div().flex_1().min_w_0().h_full().child(input)),
                None => d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_color(text_color)
                        .when(is_root, |d| d.font_weight(gpui::FontWeight::BOLD))
                        .child(name),
                ),
            })
            .children(letter.map(|(text, color)| mark(text, color)))
            .into_any_element()
    }

    /// The tree in the tui skin: rows of whole cells filling the tool's
    /// area, which the panel sizes in whole cells inside its frame. Only the
    /// rows that fit are laid out, from `tui_scroll.top`: the wheel moves it
    /// by whole rows and the keyboard's row is brought into view (rule 6).
    /// The scroll bars this view's lists set on its island's frame.
    pub fn tui_bars(&self) -> crate::skin::FrameBars {
        self.tui_bars.clone()
    }

    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        self.tui_bars.clear();
        let theme = cx.global::<Theme>().clone();
        let mut m = *cx.global::<Metrics>();
        // The rename row's focus border on this window's device pixels.
        m.input_focus_border = f32::from(crate::theme::device_line(window, m.input_focus_border));
        let cell = Cell::current(cx);
        let focused = self.focus_handle.is_focused(window);
        let total = self.rows.len();
        let entity = cx.entity();
        let (inner_cols, fit) = self.tui_grid;
        // Before the first measure every row is laid out, clipped by the frame.
        let visible = if fit == 0 { total } else { fit };
        reveal_rows(&mut self.tui_scroll, self.tui_reveal.take(), total, visible);
        let top = self.tui_scroll.top;
        let bar = {
            let entity = entity.clone();
            self.tui_bars.add(top, visible, total, move |to, cx| {
                entity.update(cx, |this, cx| {
                    this.tui_scroll.top = to;
                    cx.notify();
                })
            })
        };
        let measure = {
            let entity = entity.clone();
            gpui::canvas(
                move |bounds, window, cx| {
                    let grid = (
                        Cell::fit(bounds.size.width, cell.w),
                        Cell::fit(bounds.size.height, cell.h),
                    );
                    let changed = entity.update(cx, |this, _| {
                        std::mem::replace(&mut this.tui_grid, grid) != grid
                    });
                    if changed {
                        skin::redraw(window);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let rows: Vec<gpui::AnyElement> = (top..total.min(top + visible))
            .map(|ix| {
                let tui = Some((cell, inner_cols, ix - top));
                self.render_row(ix, focused, &theme, &m, &entity, tui)
                    .into_any_element()
            })
            .collect();
        div()
            .size_full()
            .relative()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .child(measure)
            .child(
                div()
                    .id("file-tree-rows")
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_scroll_wheel(cx.listener(move |this, e, _, cx| {
                        if this.tui_scroll.wheel(e, cell, total, visible) {
                            cx.notify();
                        }
                    }))
                    // The scroll bar is the panel frame's right edge (workspace).
                    .child(bar)
                    .children(rows),
            )
    }
}

/// Brings `row` (when there is one) into the `visible` rows from
/// `scroll.top`, and keeps `top` inside `total`: a list in the tui skin that
/// scrolls by whole rows and reveals its keyboard row only when that row
/// moved, so the wheel can take it out of view afterwards.
pub fn reveal_rows(scroll: &mut RowScroll, row: Option<usize>, total: usize, visible: usize) {
    if let Some(row) = row {
        if row < scroll.top {
            scroll.top = row;
        } else if visible > 0 && row >= scroll.top + visible {
            scroll.top = row + 1 - visible;
        }
    }
    scroll.top = scroll.top.min(total.saturating_sub(visible));
}

impl Render for FileTree {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_options(cx);
        // A search ends when the tree loses the focus.
        if !self.query.is_empty() && !self.focus_handle.is_focused(window) {
            self.query.clear();
        }
        self.match_marks = self.matches().into_iter().collect();
        let tui = Skin::current(cx) == Skin::Tui;
        let content = if tui {
            Some(self.render_tui(window, cx))
        } else {
            None
        };
        let theme = cx.global::<Theme>().clone();
        let mut m = *cx.global::<Metrics>();
        // The rename row's focus border on this window's device pixels.
        m.input_focus_border = f32::from(crate::theme::device_line(window, m.input_focus_border));
        let focused = self.focus_handle.is_focused(window);
        let count = self.rows.len();
        let entity = cx.entity();
        let theme_for_rows = theme.clone();
        let base = self.scroll.0.borrow().base_handle.clone();
        div()
            .key_context("FileTree")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::extend_up))
            .on_action(cx.listener(Self::extend_down))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::select_action))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::next_compact_folder))
            .on_action(cx.listener(Self::previous_compact_folder))
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .relative()
            .map(|d| match content {
                Some(tui) => d.child(tui),
                None => d
                    .child(
                        div().size_full().px(px(m.panel_pad_x)).child(
                            uniform_list("file-tree", count, move |range, _window, cx| {
                                let this = entity.read(cx);
                                range
                                    .map(|ix| {
                                        this.render_row(
                                            ix,
                                            focused,
                                            &theme_for_rows,
                                            &m,
                                            &entity,
                                            None,
                                        )
                                    })
                                    .collect()
                            })
                            .track_scroll(&self.scroll)
                            .size_full(),
                        ),
                    )
                    .child(scrollbar(
                        "file-tree-scrollbar",
                        &base,
                        m.scrollbar_thumb,
                        &theme,
                        &m,
                    )),
            })
            .children(self.search_field(tui, window, &theme, &m, cx))
    }
}

impl FileTree {
    /// The search's field at the tree's top right while a query is typed:
    /// Fleet's focused field (its border and ring) over the root row; in
    /// the tui skin one row of cells, `›query` on the island's colour.
    fn search_field(
        &self,
        tui: bool,
        window: &Window,
        theme: &Theme,
        m: &Metrics,
        cx: &App,
    ) -> Option<gpui::AnyElement> {
        if self.query.is_empty() {
            return None;
        }
        let query: SharedString = self.query.clone().into();
        if tui {
            let cell = Cell::current(cx);
            return Some(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .h(px(cell.h))
                    .flex()
                    .bg(theme.island_background)
                    .font_family(theme.mono_font.clone())
                    .text_size(px(cell.font_size))
                    .line_height(px(cell.h))
                    .child(
                        div()
                            .w(px(cell.w))
                            .text_color(theme.input_focus_border)
                            .child("›"),
                    )
                    .child(div().text_color(theme.input_text).child(query))
                    .into_any_element(),
            );
        }
        let border = crate::theme::device_line(window, m.input_focus_border);
        Some(
            div()
                .absolute()
                .top(px(m.tree_search_top))
                .right(px(m.tree_search_right))
                .w(px(m.tree_search_width))
                .h(px(m.tree_search_height))
                .flex()
                .items_center()
                .pl(px(m.tree_search_pad_x))
                .bg(theme.island_background)
                .border(border)
                .border_color(theme.input_focus_border)
                .rounded(px(m.input_radius))
                .font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .text_color(theme.input_text)
                .child(crate::dialog::focus_ring(
                    border,
                    m.focus_outline,
                    m.input_radius,
                    theme.input_focus_outline,
                ))
                .child(div().overflow_hidden().whitespace_nowrap().child(query))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_follows_the_setting() {
        let toggles = |mode, count| click_toggles_folder(mode, count, false);
        assert!(!toggles(ClickMode::Double, 1));
        assert!(toggles(ClickMode::Double, 2));
        assert!(!toggles(ClickMode::Double, 3));
        assert!(toggles(ClickMode::Single, 1));
        assert!(!toggles(ClickMode::Single, 2));
    }

    #[test]
    fn a_chains_names_are_its_folders() {
        let inner = Path::new("/w/outer/middle/inner");
        assert_eq!(segment_path(inner, 3, 2), inner);
        assert_eq!(segment_path(inner, 3, 1), Path::new("/w/outer/middle"));
        assert_eq!(segment_path(inner, 3, 0), Path::new("/w/outer"));
        assert_eq!(
            name_ranges(&["outer".into(), "middle".into(), "inner".into()]),
            [0..5, 8..14, 17..22]
        );
    }

    #[test]
    fn the_search_matches_chains_as_shown() {
        let rows: Vec<Vec<String>> = vec![
            vec!["w".into()],
            vec!["outer".into(), "middle".into(), "inner".into()],
            vec!["src".into()],
            vec!["util".into()],
        ];
        let matches = search_matches(rows.iter().map(Vec::as_slice), "ut");
        let ixs: Vec<usize> = matches.iter().map(|(ix, _)| *ix).collect();
        assert_eq!(ixs, [1, 3]);
        assert!(search_matches(rows.iter().map(Vec::as_slice), "").is_empty());
        // Up and Down go from match to match, no further.
        assert_eq!(step_match(&ixs, 1, true), Some(3));
        assert_eq!(step_match(&ixs, 3, true), None);
        assert_eq!(step_match(&ixs, 3, false), Some(1));
        assert_eq!(step_match(&ixs, 0, false), None);
    }

    #[test]
    fn pages_and_runs() {
        assert_eq!(page_target(0, 30, 10, true), 9);
        assert_eq!(page_target(25, 30, 10, true), 29);
        assert_eq!(page_target(5, 30, 10, false), 0);
        assert_eq!(page_target(3, 30, 1, true), 4);
        // "outer" with "ut" matched and its whole text underlined.
        assert_eq!(
            mark_runs(5, &[1, 2], Some(0..5)),
            [(0..1, false, true), (1..3, true, true), (3..5, false, true)]
        );
        assert_eq!(
            mark_runs(4, &[0], None),
            [(0..1, true, false), (1..4, false, false)]
        );
    }

    #[test]
    fn a_cache_folder_and_its_insides_are_not_watched() {
        let dir = std::env::temp_dir().join(format!("weep-tree-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.as_path();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("target/CACHEDIR.TAG"), "").unwrap();
        let options = Options {
            compact: false,
            exclude: Vec::new(),
            open_mode: ClickMode::Single,
            toggle_mode: ClickMode::Single,
            preview: false,
            select_opened: false,
            navigation: weep_settings::KeyboardNavigation::Select,
            show_hidden: false,
        };
        let mut node = Node {
            path: root.to_path_buf(),
            names: vec!["w".into()],
            is_dir: true,
            expanded: true,
            children: None,
            stamp: None,
            chain: Vec::new(),
        };
        node.load(&options);
        for child in node.children.as_mut().unwrap() {
            child.load(&options);
            if let Some(inner) = child.children.as_mut() {
                for c in inner {
                    c.load(&options);
                }
            }
        }
        let mut out = Vec::new();
        node.stamps(&mut out);
        let mut paths: Vec<PathBuf> = out.into_iter().map(|(p, _)| p).collect();
        paths.sort();
        assert_eq!(paths, [root.to_path_buf(), root.join("src")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_arrow_toggles_on_every_click() {
        for mode in [ClickMode::Single, ClickMode::Double] {
            for count in 1..=3 {
                assert!(click_toggles_folder(mode, count, true));
            }
        }
    }
}
