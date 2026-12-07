//! M12, the common tools: the Problems tool's side of the workspace
//! (`problems_tool.rs` is the view, `problem_store.rs` the store and its
//! rules, tested there).
//!
//! The store hears of problems where they already arrive, and starts
//! nothing itself (rule 4 of admission):
//!
//! - a server's `publishDiagnostics` for any file, open or not
//!   (`smart.rs`, `publish_diagnostics`: rust-analyzer's check publishes
//!   for the whole workspace), kept by the server; a server that exits and
//!   Smart Mode going off take theirs away; an asked-for list (ESLint's)
//!   goes when its file closes;
//! - the open documents' own problems, read again [`REFRESH_DELAY`] after
//!   any of them changed: moved through the edits, the parser's and the
//!   SQL inspections' included (the console's "running…" mark is no
//!   problem and is left out);
//! - the compiler's messages of a run that built under JSON messages, when
//!   it ends (`runs.rs`); an edit to a file takes the build's word on it
//!   away;
//! - `files_changed`: what is kept for a file that is gone goes.
//!
//! `weep/problems/jump-to-tool` shows the tool. A row's click goes to its
//! place through the editor (`EditorView::goto`).

use super::*;
use crate::document::{Problem, Severity, SYNTAX_SOURCE};
use crate::problem_store::{Entry, OpenFile, ServerKey, Store};
use crate::problems_tool::{ProblemsEvent, ProblemsTool};
use gpui::Subscription;
use std::collections::BTreeMap;
use weep_cargo::messages::{Diagnostic as BuildDiagnostic, Level as BuildLevel};
use weep_lsp::lsp_types as lsp;

/// How long after a change the open documents' problems are read again
/// (estimate: under the eye's notice, over a burst of keys).
const REFRESH_DELAY: Duration = Duration::from_millis(150);

pub(super) struct ProblemsState {
    store: Store,
    pub(super) tool: Entity<ProblemsTool>,
    /// The open documents followed: each with its observer and the buffer
    /// version its text was last seen at.
    watched: Vec<(EntityId, Subscription, u64)>,
    /// A refresh is on its way.
    scheduled: bool,
    /// Something changed where no refresh could be asked for.
    stale: bool,
}

impl ProblemsState {
    pub(super) fn new(root: PathBuf, cx: &mut App) -> ProblemsState {
        ProblemsState {
            store: Store::default(),
            tool: cx.new(|cx| ProblemsTool::new(root, cx)),
            watched: Vec::new(),
            scheduled: false,
            stale: false,
        }
    }
}

/// The Problems tool's action on the workspace's root.
pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::problems_jump_to_tool))
}

/// The diagnostic's code as text.
fn code_of(d: &lsp::Diagnostic) -> Option<String> {
    d.code.as_ref().map(|c| match c {
        lsp::NumberOrString::Number(n) => n.to_string(),
        lsp::NumberOrString::String(s) => s.clone(),
    })
}

/// Who reports a server's diagnostic: its own word (`rustc`, `clippy`,
/// `eslint`), else the server's name.
fn server_source(d: &lsp::Diagnostic, server: &str) -> String {
    let own = d.source.clone().filter(|s| !s.is_empty());
    own.unwrap_or_else(|| {
        weep_lang::server(server)
            .map(|row| row.name)
            .unwrap_or(server)
            .to_string()
    })
}

/// What a server published for a file as the store's entries: the
/// problems themselves, without rust-analyzer's echoes of their related
/// spans (`weep_lsp::related`, as the document leaves them out).
fn published_entries(server: &str, params: &lsp::PublishDiagnosticsParams) -> Vec<Entry> {
    let nothing = weep_lsp::edits::LineIndex::new("");
    let enc = weep_lsp::Encoding::default();
    params
        .diagnostics
        .iter()
        .filter(|d| {
            let detail = weep_lsp::related::detail(d, &params.uri, &nothing, enc);
            detail.role == weep_lsp::related::Role::Primary
        })
        .map(|d| Entry {
            line: d.range.start.line,
            column: d.range.start.character,
            severity: smart::severity_of(d),
            message: d.message.clone(),
            source: server_source(d, server),
            code: code_of(d),
        })
        .collect()
}

/// An open document's problem as an entry; `None` for what is no problem
/// (the console's mark on a running statement).
fn open_entry(source: &str, p: &Problem, line: u32, column: u32) -> Option<Entry> {
    if source == console::RUNNING_SOURCE {
        return None;
    }
    let (source, code) = match &p.diagnostic {
        Some(d) => (server_source(d, source), code_of(d)),
        None => {
            let name = match source {
                SYNTAX_SOURCE => "syntax",
                console::ERROR_SOURCE | sql_complete::INSPECTIONS => "SQL",
                other => other,
            };
            (name.to_string(), None)
        }
    };
    Some(Entry {
        line,
        column,
        severity: p.severity,
        message: p.message.clone(),
        source,
        code,
    })
}

/// A build's message as an entry at its primary span, under `root`;
/// `None` for one without a place (the "aborting due to..." summary) and
/// for notes that stand alone.
fn build_entry(root: &Path, d: &BuildDiagnostic) -> Option<(PathBuf, Entry)> {
    let severity = match d.level {
        BuildLevel::Error | BuildLevel::Ice => Severity::Error,
        BuildLevel::Warning => Severity::Warning,
        _ => return None,
    };
    let span = d.primary_span()?;
    // A lint of a tool is named `tool::lint`; the rest is the compiler's.
    let source = match d.code.as_deref().and_then(|c| c.split_once("::")) {
        Some((tool, _)) => tool.to_string(),
        None => "rustc".to_string(),
    };
    let entry = Entry {
        line: span.line_start.saturating_sub(1) as u32,
        column: span.column_start.saturating_sub(1) as u32,
        severity,
        message: d.message.clone(),
        source,
        code: d.code.clone(),
    };
    Some((root.join(&span.file_name), entry))
}

impl Workspace {
    pub(super) fn init_problems(&mut self, cx: &mut Context<Self>) {
        let tool = self.problems.tool.clone();
        cx.subscribe(&tool, |this, tool, event: &ProblemsEvent, cx| match event {
            ProblemsEvent::Open { path, line, column } => {
                this.record_history(cx);
                this.open_path(path.clone(), false, cx);
                let shown = this.active_editor().cloned().filter(|e| {
                    let document = e.read(cx).document.read(cx);
                    document.path.as_deref() == Some(path.as_path())
                });
                if let Some(editor) = shown {
                    editor.update(cx, |e, cx| e.goto(*line as usize, *column as usize, cx));
                    this.focus_active_editor(cx);
                }
            }
            ProblemsEvent::SortMenu { at } => {
                let focus = tool.read(cx).focus_handle(cx);
                this.problems_tool_sort_menu(*at, focus, cx);
            }
        })
        .detach();
    }

    /// The tool's sliders menu: the problems widget's "Sort by", its top
    /// right corner at `at`.
    fn problems_tool_sort_menu(
        &mut self,
        at: Point<Pixels>,
        focus: FocusHandle,
        cx: &mut Context<Self>,
    ) {
        use crate::editor::problems::{problem_sort, ProblemSort, ProblemSortSetting};
        use crate::menu::{MenuEntry, MenuIcon};
        let current = problem_sort(cx);
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let row = |label: &str, sort: ProblemSort| {
            let mut entry = MenuEntry::custom(label.to_string(), move |window, cx| {
                cx.set_global(ProblemSortSetting(sort));
                window.refresh();
            });
            if let MenuEntry::Item(item) = &mut entry {
                let on = current == sort;
                item.icon = Some(MenuIcon {
                    path: "weep/check".into(),
                    color: if on {
                        theme.popup_text
                    } else {
                        gpui::transparent_black()
                    },
                    glyph: if on { "✓" } else { " " },
                });
            }
            entry
        };
        let entries = vec![
            MenuEntry::Header("Sort by".into()),
            row("Line Number", ProblemSort::LineNumber),
            row("Severity", ProblemSort::Severity),
        ];
        // The widget's menu: 3.5 under its button, the right edges level.
        let at = point(at.x - px(m.menu_min_width), at.y + px(3.5));
        self.open_menu(entries, at, Some(focus), cx);
    }

    /// `weep/problems/jump-to-tool`.
    fn problems_jump_to_tool(
        &mut self,
        _: &ProblemsJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Problems, window, cx);
    }

    // ---- what the store hears ---------------------------------------------------------

    /// A server (its row and the folder it runs in) published for `path`.
    pub(super) fn problems_published(
        &mut self,
        server: (&'static weep_lang::Server, PathBuf),
        pulled: bool,
        path: &Path,
        params: &lsp::PublishDiagnosticsParams,
        cx: &mut Context<Self>,
    ) {
        let entries = published_entries(server.0.id, params);
        let key: ServerKey = (server.0.id.to_string(), server.1);
        if self.problems.store.publish(path, key, pulled, entries) {
            self.problems_changed(cx);
        }
    }

    pub(super) fn problems_server_stopped(
        &mut self,
        id: &str,
        root: &Path,
        cx: &mut Context<Self>,
    ) {
        if self.problems.store.server_stopped(id, root) {
            self.problems_changed(cx);
        }
    }

    pub(super) fn problems_servers_stopped(&mut self, cx: &mut Context<Self>) {
        if self.problems.store.servers_stopped() {
            self.problems_changed(cx);
        }
    }

    /// The last tab on `path` closed (no context here: the next frame
    /// asks for the refresh).
    pub(super) fn problems_file_closed(&mut self, path: &Path) {
        if self.problems.store.closed(path) {
            self.problems.stale = true;
        }
    }

    /// Files were created, renamed, moved or deleted.
    pub(super) fn problems_files_changed(&mut self, cx: &mut Context<Self>) {
        if self.problems.store.forget_missing(|path| path.exists()) {
            self.problems_changed(cx);
        }
    }

    /// A run ended: when it built, its compiler messages are the build's
    /// problems now.
    pub(super) fn problems_from_run(&mut self, view: &Entity<RunView>, cx: &mut Context<Self>) {
        let Some(messages) = view.read(cx).compiler_messages().map(|all| {
            all.iter()
                .filter_map(|(root, d)| build_entry(root, d))
                .collect::<Vec<_>>()
        }) else {
            return;
        };
        if self.problems.store.set_build(messages) {
            self.problems_changed(cx);
        }
    }

    // ---- the open documents -----------------------------------------------------------

    /// Each frame: the open documents are followed, a new or a closed one
    /// asks for a refresh.
    pub(super) fn problems_follow_documents(&mut self, cx: &mut Context<Self>) {
        let same = self.problems.watched.len() == self.documents.len()
            && self
                .documents
                .iter()
                .zip(&self.problems.watched)
                .all(|(d, w)| d.entity_id() == w.0);
        if !same {
            let mut old = std::mem::take(&mut self.problems.watched);
            for doc in self.documents.clone() {
                let id = doc.entity_id();
                let kept = old.iter().position(|w| w.0 == id).map(|ix| old.remove(ix));
                let entry = kept.unwrap_or_else(|| {
                    let observer = cx.observe(&doc, |this, _, cx| this.problems_changed(cx));
                    (id, observer, doc.read(cx).buffer.version())
                });
                self.problems.watched.push(entry);
            }
            self.problems.stale = true;
        }
        if self.problems.stale {
            self.problems.stale = false;
            self.problems_changed(cx);
        }
    }

    /// Something the tool lists may have changed: read it again soon.
    fn problems_changed(&mut self, cx: &mut Context<Self>) {
        if self.problems.scheduled {
            return;
        }
        self.problems.scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REFRESH_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                this.problems.scheduled = false;
                this.problems_refresh(cx);
            });
        })
        .detach();
    }

    /// Reads the open documents' problems and hands the tool the
    /// workspace's.
    fn problems_refresh(&mut self, cx: &mut Context<Self>) {
        let markup = Self::settings(cx).editor_markup_without_smart_mode();
        let mut open: BTreeMap<PathBuf, OpenFile> = BTreeMap::new();
        for doc in self.documents.clone() {
            let id = doc.entity_id();
            let read = doc.update(cx, |d, _| {
                let path = d.path.clone()?;
                let problems = d.problems_by_source(markup);
                let entries = problems
                    .iter()
                    .filter_map(|(source, p)| {
                        let at = d.buffer.offset_to_point(p.range.start);
                        open_entry(source, p, at.row as u32, at.column as u32)
                    })
                    .collect();
                let servers = d.diagnostic_source_ids();
                let file = OpenFile {
                    entries,
                    servers: servers.into_iter().map(str::to_string).collect(),
                };
                Some((path, file, d.buffer.version()))
            });
            let Some((path, file, version)) = read else {
                continue;
            };
            // An edit since the last look: the build's word on the file is
            // of another text.
            if let Some(watched) = self.problems.watched.iter_mut().find(|w| w.0 == id) {
                if watched.2 != version {
                    watched.2 = version;
                    self.problems.store.edited(&path);
                }
            }
            open.insert(path, file);
        }
        self.problems.store.set_open(open);
        let files = self.problems.store.files();
        self.problems
            .tool
            .update(cx, |tool, cx| tool.set_files(files, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn diagnostic(value: serde_json::Value) -> lsp::Diagnostic {
        serde_json::from_value(value).expect("a diagnostic")
    }

    #[test]
    fn a_publish_becomes_entries_without_the_echoes() {
        let uri = lsp::Url::parse("file:///w/src/a.rs").unwrap();
        let range =
            json!({"start": {"line": 7, "character": 17}, "end": {"line": 7, "character": 20}});
        let at = json!({"start": {"line": 3, "character": 4}, "end": {"line": 3, "character": 5}});
        let params = lsp::PublishDiagnosticsParams {
            uri: uri.clone(),
            version: None,
            diagnostics: vec![
                diagnostic(json!({
                    "range": range, "severity": 1, "source": "rustc",
                    "code": "E0308", "message": "mismatched types\nexpected `u32`",
                })),
                // rust-analyzer's hint at a related span, pointing back.
                diagnostic(json!({
                    "range": at, "severity": 4, "source": "rustc", "message": "expected due to this",
                    "relatedInformation": [{
                        "location": {"uri": uri, "range": range},
                        "message": "original diagnostic",
                    }],
                })),
                // No source of its own: the server's name.
                diagnostic(json!({"range": at, "severity": 2, "message": "unused"})),
            ],
        };
        let entries = published_entries("rust-analyzer", &params);
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[0].line, entries[0].column), (7, 17));
        assert_eq!(entries[0].severity, Severity::Error);
        assert_eq!(entries[0].origin(), "rustc E0308");
        assert_eq!(entries[1].severity, Severity::Warning);
        assert_eq!(
            entries[1].source,
            weep_lang::server("rust-analyzer").unwrap().name
        );
    }

    #[test]
    fn a_documents_problem_names_who_set_it() {
        let p = Problem {
            range: 0..1,
            message: "Syntax error".into(),
            severity: Severity::Error,
            unused: false,
            deprecated: false,
            diagnostic: None,
        };
        let entry = open_entry(SYNTAX_SOURCE, &p, 2, 3).unwrap();
        assert_eq!((entry.line, entry.column), (2, 3));
        assert_eq!(entry.source, "syntax");
        assert_eq!(
            open_entry(sql_complete::INSPECTIONS, &p, 0, 0)
                .unwrap()
                .source,
            "SQL"
        );
        // What was set without a name has none.
        assert_eq!(open_entry("", &p, 0, 0).unwrap().origin(), "");
        // A statement that is running is no problem.
        assert!(open_entry(console::RUNNING_SOURCE, &p, 0, 0).is_none());
    }

    #[test]
    fn a_builds_message_is_placed_at_its_primary_span() {
        let line = json!({
            "reason": "compiler-message",
            "package_id": "p 0.1.0 (path+file:///w)",
            "manifest_path": "/w/Cargo.toml",
            "target": {"name": "p", "kind": ["bin"], "src_path": "/w/src/main.rs"},
            "message": {
                "message": "unused variable: `x`", "code": {"code": "unused_variables"},
                "level": "warning", "rendered": "warning: unused variable",
                "children": [],
                "spans": [{
                    "file_name": "src/main.rs", "byte_start": 10, "byte_end": 11,
                    "line_start": 3, "line_end": 3, "column_start": 9, "column_end": 10,
                    "is_primary": true, "text": [], "label": null,
                    "suggested_replacement": null, "suggestion_applicability": null,
                    "expansion": null,
                }],
            },
        });
        let weep_cargo::messages::Message::Compiler(m) =
            weep_cargo::messages::parse_line(&line.to_string())
        else {
            panic!("a compiler message");
        };
        let (path, entry) = build_entry(Path::new("/w"), &m.diagnostic).unwrap();
        assert_eq!(path, Path::new("/w/src/main.rs"));
        assert_eq!((entry.line, entry.column), (2, 8));
        assert_eq!(entry.origin(), "rustc unused_variables");
        assert_eq!(entry.severity, Severity::Warning);
        // A tool's lint names the tool; a message without a place is none.
        let mut clippy = m.diagnostic.clone();
        clippy.code = Some("clippy::needless_return".into());
        let (_, entry) = build_entry(Path::new("/w"), &clippy).unwrap();
        assert_eq!(entry.source, "clippy");
        let mut summary = m.diagnostic.clone();
        summary.spans.clear();
        assert!(build_entry(Path::new("/w"), &summary).is_none());
    }
}
