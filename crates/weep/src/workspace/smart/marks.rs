//! What the lsp lane asks the server for on the editor lane's behalf (M9,
//! `docs/rust-tools.md`): the gutter's marks on implemented, implementing
//! and recursive items, the labels on a problem's related spans, and a
//! macro's expansion. The data goes to the document or the view in the
//! types of `annotations.rs`; the editor lane draws it.
//!
//! - **Related spans** ([`split_diagnostics`], from `publish_diagnostics` in
//!   `smart.rs`): each primary diagnostic's related entries in the same
//!   file become `SpanLabel`s (`Document::set_span_labels`). rust-analyzer
//!   also publishes a hint per related entry and one per macro call
//!   (`weep_lsp::related::Role::Echo`, `MacroCall`); those are left out of
//!   the problems, so each error shows once, with its labels.
//! - **Gutter marks** ([`MarkRequests`]): 400 ms after a file opens or
//!   changes (an estimate, as the code vision's 250 ms), the outline
//!   (`textDocument/documentSymbol`), then one request per candidate
//!   (`weep_lsp::impls`: implementation for traits, trait items and types,
//!   declaration for trait-impl items) and one outgoing-calls request per
//!   function for the recursion mark (`weep_lsp::hierarchy`). Paced: at
//!   most [`IN_FLIGHT`] requests out at a time, and at most [`MAX_JOBS`]
//!   per file (the outline's order; a larger file's later items get no
//!   mark). Every answer is for the text at the buffer version the outline
//!   was asked at; a newer change starts over and the old answers are
//!   dropped. The marks land together (`Document::set_gutter_marks`).
//! - **A click on a mark** asks again at the mark (the answer is then the
//!   current one): implemented lists its implementations (one opens, several
//!   go to the inline usages panel under the line, as a code vision click
//!   does), implementing opens the trait's item, recursive goes to the
//!   function. `weep/go-to-implementations` does what an implemented mark's
//!   click does, at the caret.
//! - **Macro expansion**: `weep/expand-macro` asks
//!   `rust-analyzer/expandMacro` at the caret and hands the answer to the
//!   view (`EditorView::show_macro_expansion`), with the call's range
//!   ([`call_range`]).

use super::*;
use crate::annotations::{GutterMark, MacroExpansion, MarkKind, SpanLabel};
use weep_lsp::hierarchy::{self, CallHierarchyOutgoingCalls};
use weep_lsp::impls::{self, Ask, DocumentSymbolRequest, GotoDeclaration, GotoImplementation};
use weep_lsp::related::{self, Role};

/// How long after the last change the marks are asked for (estimate).
const MARKS_DELAY: Duration = Duration::from_millis(400);
/// Requests out at once for one file's marks.
pub(super) const IN_FLIGHT: usize = 4;
/// Rounds asked again in a row while the server answers "content modified".
const MAX_RETRIES: u32 = 3;
/// Candidates and functions asked about per file, at most.
pub(super) const MAX_JOBS: usize = 300;

// ---- related spans ------------------------------------------------------------------

/// A published diagnostic kept as a problem, with its range in the text.
pub(super) struct Kept {
    pub diagnostic: lsp::Diagnostic,
    pub range: Range<usize>,
}

/// The problems and the span labels of a file's diagnostics, read against
/// the text `index` holds: rust-analyzer's echo and macro-call hints are
/// left out, and each primary's related entries in this file become labels
/// in its severity.
pub(super) fn split_diagnostics(
    diagnostics: Vec<lsp::Diagnostic>,
    uri: &lsp::Url,
    index: &LineIndex,
    enc: Encoding,
) -> (Vec<Kept>, Vec<SpanLabel>) {
    let mut kept = Vec::new();
    let mut labels = Vec::new();
    for d in diagnostics {
        let detail = related::detail(&d, uri, index, enc);
        if detail.role != Role::Primary {
            continue;
        }
        let range = index.range(d.range, enc);
        let severity = severity_of(&d);
        for (span, text) in detail.labels() {
            labels.push(SpanLabel {
                range: span.clone(),
                text: text.to_string(),
                severity,
                primary: Some(range.clone()),
            });
        }
        kept.push(Kept {
            diagnostic: d,
            range,
        });
    }
    (kept, labels)
}

// ---- gutter marks -------------------------------------------------------------------

/// One request of a file's marks.
#[derive(Clone, Debug)]
enum Job {
    Target(impls::Target),
    Recursion(Box<hierarchy::Item>),
}

/// The jobs for an outline: its candidates, then its functions, at most
/// [`MAX_JOBS`].
fn jobs(uri: &lsp::Url, symbols: &[lsp::DocumentSymbol]) -> Vec<Job> {
    let mut out: Vec<Job> = impls::targets(symbols)
        .into_iter()
        .map(Job::Target)
        .collect();
    let mut functions = Vec::new();
    collect_functions(uri, symbols, &mut functions);
    out.extend(functions.into_iter().map(|f| Job::Recursion(Box::new(f))));
    out.truncate(MAX_JOBS);
    out
}

fn collect_functions(
    uri: &lsp::Url,
    symbols: &[lsp::DocumentSymbol],
    out: &mut Vec<hierarchy::Item>,
) {
    for s in symbols {
        // Every function and method; a trait's without a body answers no
        // calls.
        if let Some(item) = hierarchy::item_for_symbol(uri, s) {
            out.push(item);
        }
        if let Some(children) = &s.children {
            collect_functions(uri, children, out);
        }
    }
}

/// One file's marks in the making.
struct Batch {
    epoch: u64,
    server: usize,
    uri: lsp::Url,
    /// The buffer version the outline was asked at, and the text then.
    version: u64,
    text: String,
    queue: VecDeque<Job>,
    out: usize,
    marks: Vec<GutterMark>,
    /// An answer was "ask again later" (the server was busy).
    retry: bool,
}

/// The marks' requests, per file.
#[derive(Default)]
pub(super) struct MarkRequests {
    epoch: HashMap<PathBuf, u64>,
    batches: HashMap<PathBuf, Batch>,
    /// Rounds in a row that ended with an answer to ask again.
    retries: HashMap<PathBuf, u32>,
    /// `weep.editor.showGutterMarks` as last seen.
    on: Option<bool>,
}

impl MarkRequests {
    /// Takes the setting's value. Whether it has just been turned on (not
    /// the first time it is read: files ask as they open).
    fn turned_on(&mut self, on: bool) -> bool {
        let was = self.on.replace(on);
        on && was == Some(false)
    }

    pub(super) fn forget(&mut self, path: &Path) {
        self.epoch.remove(path);
        self.batches.remove(path);
        self.retries.remove(path);
    }
}

/// A mark's tooltip for an implemented item.
pub(super) fn implemented_tooltip(count: usize) -> String {
    match count {
        1 => "Has 1 implementation. Click to go to it".into(),
        n => format!("Has {n} implementations. Click to list them"),
    }
}

/// A mark's tooltip for an implementing item: the trait item's line when
/// it is in `text` (the same file), else its file's name.
pub(super) fn implementing_tooltip(
    target: &lsp::Location,
    uri: &lsp::Url,
    index: &LineIndex,
) -> String {
    if target.uri == *uri {
        if let Some(line) = index.line(target.range.start.line as usize) {
            let line = line.trim().trim_end_matches(['{', ';']).trim();
            if !line.is_empty() {
                return format!("Implements {line}");
            }
        }
    }
    let file = weep_lsp::path(&target.uri)
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_default();
    format!("Implements an item of a trait in {file}")
}

pub(super) const RECURSIVE_TOOLTIP: &str = "Recursive call";

/// The mark a target's answer makes, its offset in `index`'s text.
fn target_mark(
    target: &impls::Target,
    uri: &lsp::Url,
    answer: &Value,
    index: &LineIndex,
    enc: Encoding,
) -> Option<GutterMark> {
    let mark = impls::mark(target, uri, answer)?;
    let (kind, tooltip) = match mark.kind {
        impls::MarkKind::Implemented => (
            MarkKind::Implemented,
            implemented_tooltip(mark.targets.len()),
        ),
        impls::MarkKind::Implements => (
            MarkKind::Implementing,
            implementing_tooltip(&mark.targets[0], uri, index),
        ),
    };
    Some(GutterMark {
        offset: index.offset(mark.selection.start, enc),
        kind,
        tooltip,
    })
}

/// The recursion marks an outgoing-calls answer makes for `item`.
fn recursion_marks(
    item: &hierarchy::Item,
    answer: &Value,
    index: &LineIndex,
    enc: Encoding,
) -> Vec<GutterMark> {
    let calls = hierarchy::outgoing(answer);
    hierarchy::recursive_sites(item, &calls)
        .into_iter()
        .map(|site| GutterMark {
            offset: index.offset(site.start, enc),
            kind: MarkKind::Recursive,
            tooltip: RECURSIVE_TOOLTIP.into(),
        })
        .collect()
}

// ---- a macro call's range -----------------------------------------------------------

/// The char range of the macro call `name` (`println!`, as the server names
/// it) around `caret` in `text`: from the name to its closing bracket. For a
/// name without `!` (a derive) or a call not found, the word at the caret.
pub(super) fn call_range(text: &str, caret: usize, name: &str) -> Range<usize> {
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    let word = || {
        let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '!';
        let mut start = caret;
        while start > 0 && ident(chars[start - 1]) {
            start -= 1;
        }
        let mut end = caret;
        while end < chars.len() && ident(chars[end]) {
            end += 1;
        }
        start..end
    };
    let needle: Vec<char> = name.chars().collect();
    if !name.ends_with('!') || needle.is_empty() {
        return word();
    }
    // The last start of the name at or before the caret whose call reaches
    // the caret.
    let mut start = (caret + needle.len()).min(chars.len());
    while start > 0 {
        start -= 1;
        if chars.len() - start < needle.len() || chars[start..start + needle.len()] != needle[..] {
            continue;
        }
        if start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
            continue;
        }
        let mut at = start + needle.len();
        while at < chars.len() && chars[at].is_whitespace() {
            at += 1;
        }
        let Some(end) = closing(&chars, at) else {
            continue;
        };
        if caret <= end {
            return start..end;
        }
        break;
    }
    word()
}

/// The offset after the bracket closing the one at `open`, skipping
/// strings and chars.
fn closing(chars: &[char], open: usize) -> Option<usize> {
    let close = match chars.get(open)? {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let open_c = chars[open];
    let mut depth = 0usize;
    let mut i = open;
    while i < chars.len() {
        match chars[i] {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            c if c == open_c => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

// ---- the workspace --------------------------------------------------------------------

/// The actions on the workspace's root.
pub(in crate::workspace) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::expand_macro))
        .on_action(cx.listener(Workspace::go_to_implementations))
}

impl Workspace {
    /// Follows `weep.editor.showGutterMarks` from now on: turned on, the
    /// open files' marks are asked for at once, not after their next change.
    pub(in crate::workspace) fn watch_gutter_marks(&mut self, cx: &mut Context<Self>) {
        self.gutter_marks_setting_changed(cx);
        cx.observe_global::<AppSettings>(Self::gutter_marks_setting_changed)
            .detach();
    }

    fn gutter_marks_setting_changed(&mut self, cx: &mut Context<Self>) {
        let on = Self::settings(cx).weep_editor_show_gutter_marks();
        if !self.smart.marks.turned_on(on) {
            return;
        }
        let servers = self.smart.servers.iter();
        let paths: Vec<PathBuf> = servers.flat_map(|s| s.open.keys()).cloned().collect();
        for path in paths {
            self.request_gutter_marks(&path, cx);
        }
    }

    /// Asks for `path`'s gutter marks after [`MARKS_DELAY`] without changes.
    pub(super) fn request_gutter_marks(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !Self::settings(cx).weep_editor_show_gutter_marks() {
            return;
        }
        let epoch = self
            .smart
            .marks
            .epoch
            .entry(path.to_path_buf())
            .or_insert(0);
        *epoch += 1;
        let epoch = *epoch;
        // An older batch's answers are of no more use.
        self.smart.marks.batches.remove(path);
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MARKS_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.marks.epoch.get(&path) == Some(&epoch) {
                    this.send_outline_request(&path, epoch, cx);
                }
            });
        })
        .detach();
    }

    fn send_outline_request(&mut self, path: &Path, epoch: u64, _cx: &mut Context<Self>) {
        let Some(ix) = self.serving(path, method::<DocumentSymbolRequest>()) else {
            return;
        };
        let server = &self.smart.servers[ix];
        let symbols = server
            .client
            .capabilities()
            .is_some_and(|c| c.document_symbol_provider.is_some());
        if !server.ready || !symbols || !server.row.rust_analyzer {
            return;
        }
        let (Some(uri), Some(synced)) = (weep_lsp::uri(path), server.open.get(path)) else {
            return;
        };
        let (version, text) = (synced.buffer_version, synced.text.clone());
        let path = path.to_path_buf();
        self.request::<DocumentSymbolRequest>(
            ix,
            lsp::DocumentSymbolParams {
                text_document: lsp::TextDocumentIdentifier { uri: uri.clone() },
                work_done_progress_params: no_progress(),
                partial_result_params: Default::default(),
            },
            move |this, result, cx| {
                if this.smart.marks.epoch.get(&path) != Some(&epoch) {
                    return;
                }
                let answer = match result {
                    Ok(v) => v,
                    Err(e) if is_retry(&e) => {
                        this.request_gutter_marks(&path, cx);
                        return;
                    }
                    Err(_) => return,
                };
                let symbols = impls::symbols(&answer);
                this.smart.marks.batches.insert(
                    path.clone(),
                    Batch {
                        epoch,
                        server: ix,
                        queue: jobs(&uri, &symbols).into(),
                        uri,
                        version,
                        text,
                        out: 0,
                        marks: Vec::new(),
                        retry: false,
                    },
                );
                this.pump_marks(&path, cx);
            },
        );
    }

    /// Sends the next of a file's jobs while fewer than [`IN_FLIGHT`] are out;
    /// with none left, the marks go to the document.
    fn pump_marks(&mut self, path: &Path, cx: &mut Context<Self>) {
        loop {
            let Some(batch) = self.smart.marks.batches.get_mut(path) else {
                return;
            };
            if batch.queue.is_empty() && batch.out == 0 {
                let batch = self.smart.marks.batches.remove(path).expect("a batch");
                // A busy server's round is asked again (the marks shown
                // stay meanwhile), at most [`MAX_RETRIES`] times in a row.
                let retries = self
                    .smart
                    .marks
                    .retries
                    .entry(path.to_path_buf())
                    .or_insert(0);
                if batch.retry && *retries < MAX_RETRIES {
                    *retries += 1;
                    self.request_gutter_marks(path, cx);
                    return;
                }
                *retries = 0;
                if let Some(doc) = self.document_at(path, cx) {
                    doc.update(cx, |d, cx| {
                        d.set_gutter_marks(batch.version, batch.marks, cx)
                    });
                }
                return;
            }
            if batch.out >= IN_FLIGHT {
                return;
            }
            let Some(job) = batch.queue.pop_front() else {
                return;
            };
            batch.out += 1;
            let (server, uri, epoch) = (batch.server, batch.uri.clone(), batch.epoch);
            let path_buf = path.to_path_buf();
            let asked = job.clone();
            let reply = move |this: &mut Workspace,
                              result: Result<Value, ResponseError>,
                              cx: &mut Context<Workspace>| {
                this.mark_answered(&path_buf, epoch, asked, result, cx);
            };
            match job {
                Job::Target(target) => {
                    let params = target.params(&uri);
                    match target.ask() {
                        Ask::Implementation => {
                            self.request::<GotoImplementation>(server, params, reply)
                        }
                        Ask::Declaration => self.request::<GotoDeclaration>(server, params, reply),
                    }
                }
                Job::Recursion(item) => self.request::<CallHierarchyOutgoingCalls>(
                    server,
                    hierarchy::outgoing_params(&item),
                    reply,
                ),
            }
        }
    }

    fn mark_answered(
        &mut self,
        path: &Path,
        epoch: u64,
        job: Job,
        result: Result<Value, ResponseError>,
        cx: &mut Context<Self>,
    ) {
        let Some(batch) = self.smart.marks.batches.get_mut(path) else {
            return;
        };
        if batch.epoch != epoch {
            return;
        }
        batch.out = batch.out.saturating_sub(1);
        if result.as_ref().is_err_and(is_retry) {
            batch.retry = true;
        }
        let enc = self
            .smart
            .servers
            .get(batch.server)
            .map(|s| s.client.encoding())
            .unwrap_or_default();
        if let Ok(answer) = result {
            let index = LineIndex::new(&batch.text);
            match &job {
                Job::Target(target) => {
                    batch
                        .marks
                        .extend(target_mark(target, &batch.uri, &answer, &index, enc));
                }
                Job::Recursion(item) => {
                    batch
                        .marks
                        .extend(recursion_marks(item, &answer, &index, enc));
                }
            }
        }
        self.pump_marks(path, cx);
    }

    /// A click on a gutter mark of `editor`: see the module's header.
    pub(in crate::workspace) fn gutter_mark_clicked(
        &mut self,
        editor: &Entity<EditorView>,
        mark: &GutterMark,
        _anchor: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        match mark.kind {
            MarkKind::Implemented => self.list_implementations(editor, Some(mark.offset), cx),
            MarkKind::Implementing => {
                let Some(located) =
                    self.locate(editor, Some(mark.offset), method::<GotoDeclaration>(), cx)
                else {
                    return;
                };
                let server = located.server;
                self.request::<GotoDeclaration>(
                    server,
                    goto_params(located.uri, located.position),
                    move |this, result, cx| {
                        let targets = result
                            .map(|v| impls::locations(&v))
                            .unwrap_or_default()
                            .into_iter()
                            .map(|l| (l.uri, l.range))
                            .collect();
                        let enc = this.encoding_of(server);
                        this.open_targets("Implemented Item", targets, enc, cx);
                    },
                );
            }
            MarkKind::Recursive => self.goto_definition(editor, Some(mark.offset), false, cx),
        }
    }

    /// The implementations of the item at `offset` (else the caret): one
    /// opens, several list in the inline usages panel under its line.
    fn list_implementations(
        &mut self,
        editor: &Entity<EditorView>,
        offset: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(located) = self.locate(editor, offset, method::<GotoImplementation>(), cx) else {
            return;
        };
        let row = editor.update(cx, |e, cx| {
            let at = offset.unwrap_or_else(|| e.caret(cx));
            e.document.read(cx).buffer.offset_to_point(at).row
        });
        let server = located.server;
        let editor = editor.clone();
        self.request::<GotoImplementation>(
            server,
            goto_params(located.uri, located.position),
            move |this, result, cx| {
                let locations = result.map(|v| impls::locations(&v)).unwrap_or_default();
                let enc = this.encoding_of(server);
                match locations.as_slice() {
                    [] => this.notify(
                        Level::Info,
                        "Implementations",
                        Some("No implementations found".into()),
                        cx,
                    ),
                    [only] => {
                        if let Some(path) = weep_lsp::path(&only.uri) {
                            let (range, _) = this.target_range(&path, only.range, enc, cx);
                            this.record_history(cx);
                            this.goto_position(path, range, cx);
                        }
                    }
                    _ => {
                        let files = this.usage_files(locations, enc, cx);
                        this.show_usages(&editor, row, "Implementations".into(), files, cx);
                    }
                }
            },
        );
    }

    /// `weep/expand-macro`: the expansion of the macro call at the caret.
    fn expand_macro(&mut self, _: &ExpandMacro, _: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(located) =
            self.locate(&editor, None, method::<weep_lsp::expand::ExpandMacro>(), cx)
        else {
            return;
        };
        let version = located.version;
        self.request::<weep_lsp::expand::ExpandMacro>(
            located.server,
            lsp::TextDocumentPositionParams {
                text_document: lsp::TextDocumentIdentifier { uri: located.uri },
                position: located.position,
            },
            move |this, result, cx| {
                let Some(expanded) = result.ok().and_then(|v| weep_lsp::expand::parse(&v)) else {
                    this.notify(
                        Level::Info,
                        "Expand Macro",
                        Some("No macro call at the caret".into()),
                        cx,
                    );
                    return;
                };
                editor.update(cx, |e, cx| {
                    let caret = e.caret(cx);
                    let doc = e.document.read(cx);
                    if doc.buffer.version() != version {
                        return;
                    }
                    let range = call_range(&doc.buffer.text(), caret, &expanded.name);
                    e.show_macro_expansion(
                        MacroExpansion {
                            name: expanded.name,
                            text: expanded.expansion,
                            range,
                        },
                        cx,
                    );
                });
            },
        );
    }

    /// `weep/go-to-implementations`: the implementations of the item at the
    /// caret, as a mark's click lists them.
    fn go_to_implementations(
        &mut self,
        _: &GoToImplementations,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.active_editor().cloned() {
            self.list_implementations(&editor, None, cx);
        }
    }
}

fn goto_params(uri: lsp::Url, position: lsp::Position) -> lsp::GotoDefinitionParams {
    lsp::GotoDefinitionParams {
        text_document_position_params: lsp::TextDocumentPositionParams {
            text_document: lsp::TextDocumentIdentifier { uri },
            position,
        },
        work_done_progress_params: no_progress(),
        partial_result_params: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(l1: u32, c1: u32, l2: u32, c2: u32) -> Value {
        json!({"start": {"line": l1, "character": c1}, "end": {"line": l2, "character": c2}})
    }

    /// rust-analyzer's diagnostics for a moved value, as published.
    #[test]
    fn hints_are_left_out_and_related_spans_become_labels() {
        let text = "fn main() {\n    let s = String::new();\n    let t = s;\n    println!(\"{s}{t}\");\n}\n";
        let uri: lsp::Url = "file:///w/src/main.rs".parse().unwrap();
        let at = |l1, c1, l2, c2| json!({"uri": uri, "range": r(l1, c1, l2, c2)});
        let diagnostics: Vec<lsp::Diagnostic> = serde_json::from_value(json!([
            {"range": r(3, 4, 3, 22), "severity": 4, "code": "E0382", "source": "rustc",
             "message": "borrow of moved value: `s`\nvalue borrowed here after move",
             "relatedInformation": [{"location": at(3, 15, 3, 16), "message": "Exact error occurred here"}]},
            {"range": r(3, 15, 3, 16), "severity": 1, "code": "E0382", "source": "rustc",
             "message": "borrow of moved value: `s`\nvalue borrowed here after move",
             "relatedInformation": [
                {"location": {"uri": "file:///std/macros.rs", "range": r(1, 0, 1, 4)}, "message": "Actual error occurred here"},
                {"location": at(3, 4, 3, 22), "message": "Error originated from macro call here"},
                {"location": at(2, 12, 2, 13), "message": "value moved here"}]},
            {"range": r(2, 12, 2, 13), "severity": 4, "code": "E0382", "source": "rustc",
             "message": "value moved here",
             "relatedInformation": [{"location": at(3, 15, 3, 16), "message": "original diagnostic"}]},
            {"range": r(1, 8, 1, 9), "severity": 2, "source": "rust-analyzer", "message": "unused"}
        ]))
        .unwrap();
        let index = LineIndex::new(text);
        let (kept, labels) = split_diagnostics(diagnostics, &uri, &index, Encoding::Utf32);
        assert_eq!(kept.len(), 2);
        assert_eq!(
            kept[0].diagnostic.severity,
            Some(lsp::DiagnosticSeverity::ERROR)
        );
        let moved = text.find("s;").unwrap();
        let primary = text.find("s}").unwrap();
        assert_eq!(
            labels,
            [SpanLabel {
                range: moved..moved + 1,
                text: "value moved here".into(),
                severity: Severity::Error,
                primary: Some(primary..primary + 1),
            }]
        );
    }

    #[test]
    fn a_macro_calls_range_runs_to_its_bracket() {
        let text = "let v = vec![1, 2];\nprintln!(\"{}\", (v));\n";
        let caret = text.find("intln").unwrap();
        let start = text.find("println").unwrap();
        let end = text.find(";\n").map(|_| text.rfind(';').unwrap()).unwrap();
        assert_eq!(call_range(text, caret, "println!"), start..end);
        // A string holding a bracket does not end it.
        let text = "format!(\")\", x)";
        assert_eq!(call_range(text, 2, "format!"), 0..text.chars().count());
        // Inside the arguments.
        let text = "assert_eq!(a, b)";
        assert_eq!(call_range(text, 12, "assert_eq!"), 0..16);
        // A derive: the word at the caret.
        let text = "#[derive(Debug)]";
        assert_eq!(call_range(text, 10, "Debug"), 9..14);
        // A name not found: the word.
        assert_eq!(call_range("foo(x)", 1, "bar!"), 0..3);
    }

    #[test]
    fn marks_are_asked_for_when_the_setting_turns_on() {
        let mut marks = MarkRequests::default();
        // As the workspace opens: files ask as they open.
        assert!(!marks.turned_on(true));
        assert!(!marks.turned_on(true));
        assert!(!marks.turned_on(false));
        assert!(marks.turned_on(true));
        let mut marks = MarkRequests::default();
        assert!(!marks.turned_on(false));
        assert!(marks.turned_on(true));
    }

    #[test]
    fn marks_come_from_answers() {
        let text = "trait T {\n    fn f(&self);\n}\nstruct S;\nimpl T for S {\n    fn f(&self) {}\n}\nfn g(n: u32) {\n    g(n)\n}\n";
        let uri: lsp::Url = "file:///w/src/lib.rs".parse().unwrap();
        let index = LineIndex::new(text);
        let outline: Vec<lsp::DocumentSymbol> = serde_json::from_value(json!([
            {"name": "T", "kind": 11, "range": r(0, 0, 2, 1), "selectionRange": r(0, 6, 0, 7),
             "children": [{"name": "f", "kind": 6, "range": r(1, 4, 1, 16), "selectionRange": r(1, 7, 1, 8)}]},
            {"name": "S", "kind": 23, "range": r(3, 0, 3, 9), "selectionRange": r(3, 7, 3, 8)},
            {"name": "impl T for S", "kind": 19, "range": r(4, 0, 6, 1), "selectionRange": r(4, 11, 4, 12),
             "children": [{"name": "f", "kind": 6, "range": r(5, 4, 5, 18), "selectionRange": r(5, 7, 5, 8)}]},
            {"name": "g", "kind": 12, "range": r(7, 0, 9, 1), "selectionRange": r(7, 3, 7, 4)}
        ]))
        .unwrap();
        let all = jobs(&uri, &outline);
        // T, T::f, S, impl's f; then the functions: T::f, impl's f, g.
        assert_eq!(all.len(), 7);
        let Job::Target(trait_f) = &all[1] else {
            panic!()
        };
        let mark = target_mark(
            trait_f,
            &uri,
            &json!([{"uri": uri, "range": r(5, 7, 5, 8)}]),
            &index,
            Encoding::Utf32,
        )
        .unwrap();
        assert_eq!(mark.kind, MarkKind::Implemented);
        assert_eq!(mark.offset, text.find("f(&self);").unwrap());
        assert_eq!(mark.tooltip, implemented_tooltip(1));
        let Job::Target(impl_f) = &all[3] else {
            panic!()
        };
        let mark = target_mark(
            impl_f,
            &uri,
            &json!([{"uri": uri, "range": r(1, 7, 1, 8)}]),
            &index,
            Encoding::Utf32,
        )
        .unwrap();
        assert_eq!(mark.kind, MarkKind::Implementing);
        assert_eq!(mark.tooltip, "Implements fn f(&self)");
        let Job::Recursion(g) = &all[6] else { panic!() };
        let g_item = json!({"name": "g", "kind": 12, "uri": uri, "range": r(7, 0, 9, 1), "selectionRange": r(7, 3, 7, 4)});
        let marks = recursion_marks(
            g,
            &json!([{"to": g_item, "fromRanges": [r(8, 4, 8, 5)]}]),
            &index,
            Encoding::Utf32,
        );
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].offset, text.find("g(n)").unwrap());
        assert_eq!(marks[0].kind, MarkKind::Recursive);
        // A file of many items asks about the first ones only.
        let many: Vec<lsp::DocumentSymbol> = (0..MAX_JOBS as u32 + 10)
            .map(|i| {
                serde_json::from_value(json!({"name": "f", "kind": 12,
                    "range": r(i, 0, i, 9), "selectionRange": r(i, 3, i, 4)}))
                .unwrap()
            })
            .collect();
        assert_eq!(jobs(&uri, &many).len(), MAX_JOBS);
    }

    #[test]
    fn tooltips_name_the_other_file() {
        // A file URI has no path on Windows without a drive.
        let root = if cfg!(windows) { "C:/w" } else { "w" };
        let uri: lsp::Url = format!("file:///{root}/src/lib.rs").parse().unwrap();
        let other = lsp::Location {
            uri: format!("file:///{root}/src/shapes.rs").parse().unwrap(),
            range: Default::default(),
        };
        let index = LineIndex::new("");
        assert_eq!(
            implementing_tooltip(&other, &uri, &index),
            "Implements an item of a trait in shapes.rs"
        );
        assert_eq!(
            implemented_tooltip(3),
            "Has 3 implementations. Click to list them"
        );
    }
}
