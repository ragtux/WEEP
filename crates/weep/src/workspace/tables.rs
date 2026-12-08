//! A CSV or TSV file shown as a table in its editor's tab (the databases
//! pack, step 6), and the export of a data grid's cells to a file.
//!
//! The file opens as text, as any file does. Under the status badge at the
//! tab's top right sits a button (the place and the box of the Markdown
//! layout button, `workspace/markdown.rs`): a click, or
//! `weep/csv/toggle-table`, shows the file as a table in the text's place
//! (`data_grid.rs`), and again shows the text. The table is made on the
//! first show and dropped with its editor. It reads the document, not the
//! disk, so it shows unsaved text, and it is read again (off the main
//! thread, `weep_db::csv`) when the text changes while it shows. While the
//! table shows, the text takes no keys (the focus goes to the grid) and
//! the find bar does nothing, as with a Markdown file's "Show Preview
//! Only". `weep/csv/toggle-header` says whether the first row holds the
//! columns' names when the guess is wrong. A file too big for an editor
//! has no editor, so no table (`weep_db::csv::CsvFile` could page it from
//! the disk; not built here). The tui skin has no button; the action does
//! it.
//!
//! `weep/grid/export-csv` on any grid ends here: the grid hands over the
//! CSV text and a name, the prompt under the toolbar asks for the file
//! (no file dialog), and the text is written there. A file that exists is
//! not written over: the prompt stays and says so.

use super::*;
use crate::data_grid::{DataGrid, GridEvent};
use gpui::AnyElement;
use std::collections::HashMap;
use weep_db::csv::{self, Csv};

struct Table {
    view: Entity<DataGrid>,
    document: Entity<Document>,
    shown: bool,
    /// The last read: the text's bytes, their version in the buffer, and
    /// what the read found.
    bytes: Arc<Vec<u8>>,
    version: Option<u64>,
    csv: Option<Csv>,
    /// The user's say on the first row, kept across reads.
    header: Option<bool>,
    reading: Option<gpui::Task<()>>,
}

/// Per editor (by entity): its table. And the text an export waits to
/// write while the prompt asks where.
#[derive(Default)]
pub(super) struct Tables {
    views: HashMap<EntityId, Table>,
    export: Option<String>,
}

/// What an export's prompt may say under its field.
pub(super) const EXPORT_NO_NAME: &str = "Enter a file name";
pub(super) const EXPORT_EXISTS: &str = "File exists";
pub(super) const EXPORT_FOLDER: &str = "A folder has this name";

/// The file an export's entered `text` names: relative to `base`, `~` the
/// home folder, `.csv` added to a name with no extension. Not a file that
/// is there already, whatever it is.
pub(super) fn export_target(
    text: &str,
    base: &Path,
    home: Option<&Path>,
    exists: impl Fn(&Path) -> Option<bool>,
) -> Result<PathBuf, &'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.ends_with(['/', std::path::MAIN_SEPARATOR]) {
        return Err(EXPORT_NO_NAME);
    }
    let mut path = crate::open_path::resolve(trimmed, base, home).ok_or(EXPORT_NO_NAME)?;
    if path.file_name().is_none() {
        return Err(EXPORT_NO_NAME);
    }
    match exists(&path) {
        Some(true) => return Err(EXPORT_FOLDER),
        Some(false) => return Err(EXPORT_EXISTS),
        None => {}
    }
    if path.extension().is_none() {
        path.set_extension("csv");
        if exists(&path).is_some() {
            return Err(EXPORT_EXISTS);
        }
    }
    Ok(path)
}

/// Whether something is at `path`: a folder (true) or anything else.
fn on_disk(path: &Path) -> Option<bool> {
    std::fs::symlink_metadata(path).ok().map(|m| m.is_dir())
}

impl Workspace {
    /// Whether `editor` holds a file the table button is offered for.
    fn is_table_editor(editor: &Entity<EditorView>, cx: &App) -> bool {
        let view = editor.read(cx);
        view.path(cx).is_some_and(|p| csv::is_table_file(&p))
            && view.document.read(cx).too_big().is_none()
    }

    /// Whether `editor`'s text is out of sight behind its table.
    pub(super) fn table_hides_text(&self, editor: &Entity<EditorView>, cx: &App) -> bool {
        self.tables
            .views
            .get(&editor.entity_id())
            .is_some_and(|t| t.shown)
            && Self::is_table_editor(editor, cx)
    }

    /// A grid's `Export` answered: for a host that handles only its pages.
    #[allow(dead_code)] // the console's result tab (step 5) is its caller
    pub(super) fn host_grid(
        &mut self,
        grid: &Entity<DataGrid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(grid, window, |this, _, event: &GridEvent, window, cx| {
            if let GridEvent::Export { csv, name } = event {
                this.export_grid(csv.clone(), name, window, cx);
            }
        })
        .detach();
    }

    /// Asks where `csv` is to be written, offering `name` in the
    /// workspace's folder.
    pub(super) fn export_grid(
        &mut self,
        csv: String,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tables.export = Some(csv);
        let base = self.root.clone();
        self.open_prompt(
            PromptKind::ExportPath { base },
            name,
            Vec::new(),
            window,
            cx,
        );
    }

    /// The export prompt's Enter: writes the waiting text to the file
    /// `text` names, or says why not (the prompt stays open).
    pub(super) fn export_entered(
        &mut self,
        base: &Path,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let home = crate::open_path::home();
        let path = export_target(text, base, home.as_deref(), on_disk)?;
        let Some(csv) = self.tables.export.take() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&path, &csv) {
            self.tables.export = Some(csv);
            return Err(format!("Cannot write the file: {e}"));
        }
        self.files_changed(cx);
        self.notify(
            Level::Info,
            "Exported to CSV",
            Some(path.display().to_string()),
            cx,
        );
        Ok(())
    }

    fn add_table(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = editor.entity_id();
        if self.tables.views.contains_key(&id) {
            return;
        }
        let view = cx.new(DataGrid::new);
        let document = editor.read(cx).document.clone();
        cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &GridEvent, window, cx| match event {
                GridEvent::Page(request) => {
                    let Some(table) = this.tables.views.get(&id) else {
                        return;
                    };
                    let Some(csv) = &table.csv else { return };
                    let page = table.view.read(cx).page();
                    if let Some(to) = request.target(page, Some(csv.pages() - 1)) {
                        this.show_table_page(id, to, cx);
                    }
                }
                GridEvent::Export { csv, name } => this.export_grid(csv.clone(), name, window, cx),
                // A CSV file's table is read-only: no edit is pending.
                GridEvent::Pending(_) | GridEvent::Submit(_) | GridEvent::DiscardFor(_) => {}
            },
        )
        .detach();
        cx.observe(&document, move |this, _, cx| this.read_table(id, cx))
            .detach();
        cx.observe_release(editor, move |this, _, _| {
            this.tables.views.remove(&id);
        })
        .detach();
        self.tables.views.insert(
            id,
            Table {
                view,
                document,
                shown: false,
                bytes: Arc::default(),
                version: None,
                csv: None,
                header: None,
                reading: None,
            },
        );
    }

    /// Reads the document again off the main thread when its text changed
    /// since the last read and the table shows; one read at a time, the
    /// newest text next.
    fn read_table(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let Some(table) = self.tables.views.get_mut(&id) else {
            return;
        };
        let doc = table.document.read(cx);
        let version = doc.buffer.version();
        if !table.shown || table.reading.is_some() || table.version == Some(version) {
            return;
        }
        // A rope's clone shares its text: the string is made off the thread.
        let rope = doc.buffer.rope().clone();
        let mut options = doc
            .path
            .as_deref()
            .map(csv::Options::for_path)
            .unwrap_or_default();
        options.header = table.header;
        let name = doc
            .path
            .as_deref()
            .and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let work = cx.background_spawn(async move {
            let bytes = rope.to_string().into_bytes();
            let csv = Csv::scan(&bytes, options);
            (bytes, csv)
        });
        table.reading = Some(cx.spawn(async move |this, cx| {
            let (bytes, csv) = work.await;
            this.update(cx, |this, cx| {
                let Some(table) = this.tables.views.get_mut(&id) else {
                    return;
                };
                table.reading = None;
                table.version = Some(version);
                table.bytes = Arc::new(bytes);
                let page = table.view.read(cx).page().min(csv.pages() - 1);
                table.csv = Some(csv);
                table
                    .view
                    .update(cx, |grid, _| grid.set_export_name(format!("{name}-export")));
                this.show_table_page(id, page, cx);
                this.read_table(id, cx);
            })
            .ok();
        }));
    }

    fn show_table_page(&mut self, id: EntityId, page: usize, cx: &mut Context<Self>) {
        let Some(table) = self.tables.views.get(&id) else {
            return;
        };
        let Some(csv) = &table.csv else { return };
        let result = csv.page(page, &table.bytes);
        let total = Some(csv.rows());
        table
            .view
            .update(cx, |grid, cx| grid.set_page(result, page, total, cx));
        cx.notify();
    }

    /// The active editor when it holds a table file and it, or its table,
    /// has the focus.
    fn focused_table_editor(&self, window: &Window, cx: &App) -> Option<Entity<EditorView>> {
        self.active_editor().cloned().filter(|e| {
            Self::is_table_editor(e, cx)
                && (e.focus_handle(cx).contains_focused(window, cx)
                    || self
                        .tables
                        .views
                        .get(&e.entity_id())
                        .is_some_and(|t| t.view.focus_handle(cx).contains_focused(window, cx)))
        })
    }

    /// `weep/csv/toggle-table`: the active CSV file as a table, or as text
    /// again.
    fn toggle_table(&mut self, _: &CsvToggleTable, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.focused_table_editor(window, cx) else {
            cx.propagate();
            return;
        };
        let shown = self.table_hides_text(&editor, cx);
        self.set_table(&editor, !shown, window, cx);
    }

    fn set_table(
        &mut self,
        editor: &Entity<EditorView>,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_table(editor, window, cx);
        let id = editor.entity_id();
        let Some(table) = self.tables.views.get_mut(&id) else {
            return;
        };
        table.shown = shown;
        if shown {
            table.view.read(cx).focus_handle(cx).focus(window, cx);
            self.read_table(id, cx);
        } else {
            editor.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// `weep/csv/toggle-header`: the shown table's first row as the
    /// columns' names, or as a row.
    fn toggle_table_header(
        &mut self,
        _: &CsvToggleHeader,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self
            .focused_table_editor(window, cx)
            .filter(|e| self.table_hides_text(e, cx));
        let Some(editor) = editor else {
            cx.propagate();
            return;
        };
        let id = editor.entity_id();
        let Some(table) = self.tables.views.get_mut(&id) else {
            return;
        };
        let Some(csv) = &mut table.csv else { return };
        let header = !csv.has_header();
        csv.set_header(header);
        table.header = Some(header);
        self.show_table_page(id, 0, cx);
    }

    /// Keys never reach text behind a table: a hidden editor that gets the
    /// focus (a tab switched to, a prompt closed) hands it to its grid.
    pub(super) fn keep_focus_off_table_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (id, table) in &self.tables.views {
            if !table.shown {
                continue;
            }
            let editor = self
                .every_tab()
                .filter_map(|t| t.editor())
                .find(|e| e.entity_id() == *id);
            let Some(editor) = editor else { continue };
            if self.table_hides_text(editor, cx)
                && editor.read(cx).focus_handle(cx).is_focused(window)
            {
                let grid = table.view.read(cx).focus_handle(cx);
                window.defer(cx, move |window, cx| grid.focus(window, cx));
            }
        }
    }

    /// A CSV file's tab: `text` (the editor with its find bar), or the
    /// table in its place, and the button that switches. Any other file's
    /// is `text` as it came.
    pub(super) fn editor_or_table(
        &self,
        editor: &Entity<EditorView>,
        text: AnyElement,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> AnyElement {
        if !Self::is_table_editor(editor, cx) {
            return text;
        }
        let table = self
            .tables
            .views
            .get(&editor.entity_id())
            .filter(|t| t.shown);
        let tui = crate::skin::Skin::current(cx) == crate::skin::Skin::Tui;
        let button = (!tui).then(|| self.table_button(editor, table.is_some(), theme, m, cx));
        let body = match table {
            Some(table) => div()
                .size_full()
                .child(table.view.clone())
                .into_any_element(),
            None => text,
        };
        div()
            .relative()
            .size_full()
            .child(body)
            .children(button)
            .into_any_element()
    }

    /// The button at the tab's top right: the table's icon over the text,
    /// the text's over the table (there it lies on the header row's end).
    fn table_button(
        &self,
        editor: &Entity<EditorView>,
        shown: bool,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = editor.entity_id();
        let (title, icon_path) = match shown {
            true => ("Show as Text", "weep/file-text"),
            false => ("Show as Table", "weep/table"),
        };
        let chord = crate::keymap::hint_for(cx, "weep/csv/toggle-table");
        let (top, height) = match shown {
            true => (px(0.), px(m.md_layout_cell)),
            false => (
                editor.read(cx).status_top() + px(m.md_layout_top),
                px(m.md_layout_button),
            ),
        };
        let (idle, lit) = (theme.text_tertiary, theme.text_primary);
        let workspace = cx.entity();
        let editor = editor.clone();
        let group = SharedString::from("csv-table-button");
        div()
            .id(ElementId::NamedInteger("csv-table".into(), id.as_u64()))
            .group(group.clone())
            .absolute()
            .top(top)
            .right(px(m.md_layout_right))
            .w(px(m.md_layout_cell + 2. * m.md_layout_pad))
            .h(height)
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(m.md_layout_radius))
            .bg(theme.island_background)
            .cursor_pointer()
            // A click on the button stays its own: the text under it keeps
            // its caret, the grid its selection.
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                gpui::svg()
                    .path(SharedString::from(format!("icons/{icon_path}.svg")))
                    .size(px(m.icon_size))
                    .text_color(idle)
                    .group_hover(group, move |s| s.text_color(lit)),
            )
            .map(|d| match chord {
                Some(chord) => d.tooltip(Tooltip::with_shortcut(title, chord)),
                None => d.tooltip(Tooltip::text(title)),
            })
            .on_click(move |_, window, cx| {
                workspace.update(cx, |this, cx| {
                    let shown = this.table_hides_text(&editor, cx);
                    this.set_table(&editor, !shown, window, cx);
                });
            })
            .into_any_element()
    }

    /// The `weep/csv/*` handlers, for the workspace's root element.
    pub(super) fn table_actions<E: InteractiveElement>(e: E, cx: &mut Context<Self>) -> E {
        e.on_action(cx.listener(Self::toggle_table))
            .on_action(cx.listener(Self::toggle_table_header))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_names_a_new_file() {
        let base = Path::new("/work/space");
        let home = Some(Path::new("/home/me"));
        let nothing = |_: &Path| None;
        let target = |text: &str| export_target(text, base, home, nothing);
        assert_eq!(target("out.csv"), Ok(PathBuf::from("/work/space/out.csv")));
        // No extension: `.csv`; any other is kept.
        assert_eq!(target(" out "), Ok(PathBuf::from("/work/space/out.csv")));
        assert_eq!(target("out.txt"), Ok(PathBuf::from("/work/space/out.txt")));
        assert_eq!(
            target("sub/dir/out"),
            Ok(PathBuf::from("/work/space/sub/dir/out.csv"))
        );
        assert_eq!(target("~/out.csv"), Ok(PathBuf::from("/home/me/out.csv")));
        assert_eq!(target("/tmp/x.csv"), Ok(PathBuf::from("/tmp/x.csv")));
        assert_eq!(target(""), Err(EXPORT_NO_NAME));
        assert_eq!(target("  "), Err(EXPORT_NO_NAME));
        assert_eq!(target("sub/"), Err(EXPORT_NO_NAME));
    }

    #[test]
    fn an_export_writes_over_nothing() {
        let base = Path::new("/w");
        // `/w/data.csv` is a file, `/w/sub` a folder.
        // Compared as paths: on Windows the joined ones have a `\` in them.
        let exists = |p: &Path| {
            if p == Path::new("/w/data.csv") {
                Some(false)
            } else if p == Path::new("/w/sub") {
                Some(true)
            } else {
                None
            }
        };
        let target = |text: &str| export_target(text, base, None, exists);
        assert_eq!(target("data.csv"), Err(EXPORT_EXISTS));
        // The name the extension would make is taken too.
        assert_eq!(target("data"), Err(EXPORT_EXISTS));
        assert_eq!(target("sub"), Err(EXPORT_FOLDER));
        assert_eq!(target("sub/data"), Ok(PathBuf::from("/w/sub/data.csv")));
        assert_eq!(target("other"), Ok(PathBuf::from("/w/other.csv")));
        // `~` with no home names nothing.
        assert_eq!(target("~/x.csv"), Err(EXPORT_NO_NAME));
    }
}
