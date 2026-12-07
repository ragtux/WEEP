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
//!   changes (an estimate, as the code vision's 250 ms). M12, for any
//!   server: the file's declarations come from its syntax tree
//!   (`weep_syntax::relations`, parsed off the main thread from the text
//!   the servers have), and each request goes to the first server of the
//!   file that says it answers it ([`Asked`], [`plan`]): an implementation
//!   request for every type and member, and for a member that may
//!   implement another's what its grammar says, a declaration request
//!   (Rust) or the supertypes of its type, walked up once per type, with
//!   the member of its name looked up in the nearest ([`find_supers`]).
//!   One outgoing-calls request per function of the outline for the
//!   recursion mark stays rust-analyzer's (its row's flag): the items are
//!   built from the outline, not prepared. Paced: at most [`IN_FLIGHT`]
//!   requests out at a time, and at most [`MAX_JOBS`] per file (the text's
//!   order; a larger file's later items get no mark). Every answer is for
//!   the text at the buffer version the round started at; a newer change
//!   starts over and the old answers are dropped. The marks land together
//!   (`Document::set_gutter_marks`).
//! - **A click on a mark** asks again at the mark (the answer is then the
//!   current one): implemented lists its implementations (one opens, several
//!   go to the inline usages panel under the line, as a code vision click
//!   does), implementing opens the implemented member, recursive goes to
//!   the function. Fleet's `go-to-sub` does what an implemented mark's
//!   click does, at the caret, and `go-to-super` what an implementing
//!   mark's does, from anywhere in the member; on a type it goes to the
//!   type's supertypes. Each says so when no server of the file answers.
//! - **Macro expansion**: `weep/expand-macro` asks
//!   `rust-analyzer/expandMacro` at the caret and hands the answer to the
//!   view (`EditorView::show_macro_expansion`), with the call's range
//!   ([`call_range`]).

use super::*;
use crate::annotations::{GutterMark, MacroExpansion, MarkKind, SpanLabel};
use weep_lsp::hierarchy::{self, CallHierarchyOutgoingCalls};
use weep_lsp::impls::{self, DocumentSymbolRequest, GotoDeclaration, GotoImplementation};
use weep_lsp::related;
use weep_syntax::relations::{self, Declaration, Role, SuperVia};
use weep_syntax::{Language, SyntaxTree};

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
        if detail.role != related::Role::Primary {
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

/// The servers of a file that a round's requests go to, each the first
/// that says it answers the method, with its encoding.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Asked {
    /// `textDocument/implementation`.
    pub implementation: Option<(usize, Encoding)>,
    /// `textDocument/declaration`.
    pub declaration: Option<(usize, Encoding)>,
    /// `textDocument/prepareTypeHierarchy`.
    pub supertypes: Option<(usize, Encoding)>,
}

impl Asked {
    fn none(&self) -> bool {
        self.implementation.is_none() && self.declaration.is_none() && self.supertypes.is_none()
    }
}

/// One request of a file's marks, or one chain of them.
#[derive(Clone, Debug, PartialEq)]
enum Job {
    /// Where a type or a member is implemented.
    Implementation(usize, impls::Target),
    /// What a member implements, where the language's declaration request
    /// says it.
    Declaration(usize, impls::Target),
    /// What the members of one type implement or override: the type's
    /// supertypes are walked once for all of them, from its name at
    /// `container`.
    Supers {
        server: usize,
        container: lsp::Position,
        members: Vec<impls::Target>,
    },
    /// Where a function calls itself.
    Recursion(usize, Box<hierarchy::Item>),
}

/// The char offset of each of `bytes` in `text`, in one pass.
fn char_offsets(text: &str, mut bytes: Vec<usize>) -> HashMap<usize, usize> {
    bytes.sort_unstable();
    bytes.dedup();
    let mut out = HashMap::new();
    let mut wanted = bytes.into_iter().peekable();
    let mut chars = 0;
    for (byte, _) in text.char_indices() {
        while let Some(w) = wanted.next_if(|&w| w <= byte) {
            out.insert(w, chars);
        }
        chars += 1;
    }
    for w in wanted {
        out.insert(w, chars);
    }
    out
}

/// The jobs for a file's declarations (`weep_syntax::relations`), in the
/// text's order: an implementation request for each type and member, and
/// for the members that may implement another's whatever `via` says the
/// language's servers are asked. A request no server of the file answers
/// is not planned. At most [`MAX_JOBS`].
fn plan(
    declarations: &[Declaration],
    text: &str,
    via: Option<SuperVia>,
    asked: &Asked,
) -> Vec<Job> {
    let mut bytes = Vec::new();
    for d in declarations {
        bytes.extend([d.name_range.start, d.name_range.end]);
        bytes.extend(d.container.as_ref().map(|c| c.start));
    }
    let chars = char_offsets(text, bytes);
    let index = LineIndex::new(text);
    let target = |d: &Declaration, enc: Encoding| impls::Target {
        subject: match d.role {
            Role::Type => impls::Subject::Type,
            Role::Member => impls::Subject::Member,
            Role::Inheriting => impls::Subject::Inheriting,
        },
        name: d.name.clone(),
        selection: lsp::Range::new(
            index.position(chars[&d.name_range.start], enc),
            index.position(chars[&d.name_range.end], enc),
        ),
        concrete: d.concrete,
    };
    let mut out: Vec<Job> = Vec::new();
    // The `Supers` job of each type that inherits, by its name's byte.
    let mut supers: HashMap<usize, usize> = HashMap::new();
    for d in declarations {
        match (d.role, via) {
            (Role::Type | Role::Member, _) => {
                if let Some((server, enc)) = asked.implementation {
                    out.push(Job::Implementation(server, target(d, enc)));
                }
            }
            (Role::Inheriting, Some(SuperVia::Declaration)) => {
                if let Some((server, enc)) = asked.declaration {
                    out.push(Job::Declaration(server, target(d, enc)));
                }
            }
            (Role::Inheriting, Some(SuperVia::Supertypes)) => {
                let (Some((server, enc)), Some(container)) = (asked.supertypes, &d.container)
                else {
                    continue;
                };
                let at = *supers.entry(container.start).or_insert_with(|| {
                    out.push(Job::Supers {
                        server,
                        container: index.position(chars[&container.start], enc),
                        members: Vec::new(),
                    });
                    out.len() - 1
                });
                if let Job::Supers { members, .. } = &mut out[at] {
                    members.push(target(d, enc));
                }
            }
            (Role::Inheriting, None) => {}
        }
    }
    out.truncate(MAX_JOBS);
    out
}

/// The recursion jobs of an outline: one per function, asked of `server`.
fn recursion_jobs(server: usize, uri: &lsp::Url, symbols: &[lsp::DocumentSymbol]) -> Vec<Job> {
    let mut functions = Vec::new();
    collect_functions(uri, symbols, &mut functions);
    let jobs = functions.into_iter();
    jobs.map(|f| Job::Recursion(server, Box::new(f))).collect()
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

/// What a round of a file's marks starts from.
struct Round {
    asked: Asked,
    /// The server asked for the outline and each function's calls.
    recursion: Option<usize>,
    uri: lsp::Url,
    /// The buffer version the servers have, and its text.
    version: u64,
    text: String,
}

/// One file's marks in the making.
struct Batch {
    epoch: u64,
    uri: lsp::Url,
    /// The buffer version the round was planned at, and the text then.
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

/// A mark's tooltip for an implemented type or member.
pub(super) fn implemented_tooltip(count: usize) -> String {
    match count {
        1 => "Has 1 implementation. Click to go to it".into(),
        n => format!("Has {n} implementations. Click to list them"),
    }
}

/// A mark's tooltip for a type or member with a body of its own that
/// others extend or override.
pub(super) fn overridden_tooltip(subject: impls::Subject, count: usize) -> String {
    match (subject, count) {
        (impls::Subject::Type, 1) => "Has 1 subtype. Click to go to it".into(),
        (impls::Subject::Type, n) => format!("Has {n} subtypes. Click to list them"),
        (_, 1) => "Is overridden in 1 place. Click to go to it".into(),
        (_, n) => format!("Is overridden in {n} places. Click to list them"),
    }
}

/// A source line as a tooltip quotes it: without its indent and the
/// brace or semicolon ending it.
fn quoted(line: &str) -> &str {
    line.trim().trim_end_matches(['{', ';']).trim()
}

/// A mark's tooltip for an implementing or overriding member: the
/// implemented member's line (`line`, where the caller has its text; else
/// the line in `index` when it is in the same file), else its file's name.
pub(super) fn implementing_tooltip(
    overrides: bool,
    target: &lsp::Location,
    line: Option<&str>,
    uri: &lsp::Url,
    index: &LineIndex,
) -> String {
    let verb = if overrides { "Overrides" } else { "Implements" };
    let same = (target.uri == *uri)
        .then(|| index.line(target.range.start.line as usize))
        .flatten();
    if let Some(line) = line.or(same).map(quoted).filter(|l| !l.is_empty()) {
        return format!("{verb} {line}");
    }
    let file = weep_lsp::path(&target.uri)
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_default();
    format!("{verb} an item in {file}")
}

pub(super) const RECURSIVE_TOOLTIP: &str = "Recursive call";

/// The gutter's mark for one of `weep_lsp::impls`: the picture is the
/// implemented one's for both downward kinds and the implementing one's
/// for both upward kinds; the words say which.
fn gutter_mark(
    target: &impls::Target,
    mark: &impls::Mark,
    line: Option<&str>,
    uri: &lsp::Url,
    index: &LineIndex,
    enc: Encoding,
) -> GutterMark {
    let upward = |overrides| {
        (
            MarkKind::Implementing,
            implementing_tooltip(overrides, &mark.targets[0], line, uri, index),
        )
    };
    let (kind, tooltip) = match mark.kind {
        impls::MarkKind::Implemented => (
            MarkKind::Implemented,
            implemented_tooltip(mark.targets.len()),
        ),
        impls::MarkKind::Overridden => (
            MarkKind::Implemented,
            overridden_tooltip(target.subject, mark.targets.len()),
        ),
        impls::MarkKind::Implements => upward(false),
        impls::MarkKind::Overrides => upward(true),
    };
    GutterMark {
        offset: index.offset(mark.selection.start, enc),
        kind,
        tooltip,
    }
}

/// The mark a target's answer makes, its offset in `index`'s text.
fn target_mark(
    target: &impls::Target,
    uri: &lsp::Url,
    answer: &Value,
    index: &LineIndex,
    enc: Encoding,
) -> Option<GutterMark> {
    let mark = impls::mark(target, uri, answer)?;
    Some(gutter_mark(target, &mark, None, uri, index, enc))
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

// ---- a member's super ---------------------------------------------------------------

/// The member a subtype's member implements or overrides, with its line.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FoundSuper {
    pub found: impls::Super,
    /// The line of its name, for the tooltip.
    pub line: String,
}

/// For each of `names`, the member of that name in the nearest of
/// `ancestors` (a type's supertypes, nearest first) that has one: each
/// ancestor's file is parsed with its grammar and looked through
/// (`SyntaxTree::member_named`). `open` holds the text of the files open
/// as documents; the others are read from disk. Runs off the main thread.
pub(super) fn find_supers(
    ancestors: &[hierarchy::Item],
    names: &[String],
    open: &HashMap<PathBuf, String>,
    enc: Encoding,
) -> Vec<Option<FoundSuper>> {
    // Each file once: its text and tree.
    let mut files: HashMap<PathBuf, Option<(String, SyntaxTree)>> = HashMap::new();
    for path in ancestors.iter().filter_map(|a| a.path.as_ref()) {
        files.entry(path.clone()).or_insert_with(|| {
            let language = Language::from_path(path)?;
            let text = match open.get(path) {
                Some(text) => text.clone(),
                None => std::fs::read_to_string(path).ok()?,
            };
            let tree = SyntaxTree::parse(language, &text)?;
            Some((text, tree))
        });
    }
    let member = |ancestor: &hierarchy::Item, name: &str| -> Option<FoundSuper> {
        let (text, tree) = files.get(ancestor.path.as_ref()?)?.as_ref()?;
        let index = LineIndex::new(text);
        let at = index.offset(ancestor.selection.start, enc);
        let byte = text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
        let found = tree.member_named(text, byte, name)?;
        let chars = char_offsets(text, vec![found.name_range.start, found.name_range.end]);
        let range = lsp::Range::new(
            index.position(chars[&found.name_range.start], enc),
            index.position(chars[&found.name_range.end], enc),
        );
        Some(FoundSuper {
            line: index
                .line(range.start.line as usize)
                .unwrap_or_default()
                .to_string(),
            found: impls::Super {
                location: lsp::Location {
                    uri: ancestor.uri.clone(),
                    range,
                },
                concrete: found.concrete,
            },
        })
    };
    names
        .iter()
        .map(|name| ancestors.iter().find_map(|a| member(a, name)))
        .collect()
}

/// Where "go to super" starts from.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Above {
    /// A member that may implement or override another's.
    Member(Inheriting),
    /// A type, asked about at this char offset: the name of the type the
    /// caret is in, else the caret itself.
    Type(usize),
    /// A member of a type that inherits from none: nothing is above it.
    Nothing,
}

/// What is around char offset `caret` for "go to super".
pub(super) fn above(tree: &SyntaxTree, text: &str, caret: usize) -> Above {
    if let Some(member) = inheriting_around(tree, text, caret) {
        return Above::Member(member);
    }
    let byte = text
        .char_indices()
        .nth(caret)
        .map_or(text.len(), |(b, _)| b);
    let declarations = tree.declarations(text);
    if relations::in_member(&declarations, byte) {
        return Above::Nothing;
    }
    match relations::type_at(&declarations, byte) {
        Some(ty) => Above::Type(text[..ty.name_range.start].chars().count()),
        None => Above::Type(caret),
    }
}

/// What "go to super" finds around a caret in the document's tree.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Inheriting {
    pub name: String,
    /// The char offsets of the member's name and of its type's name.
    pub at: usize,
    pub container: Option<usize>,
}

/// The member around char offset `caret` that may implement or override
/// another's (`weep_syntax::relations::inheriting_at`).
pub(super) fn inheriting_around(tree: &SyntaxTree, text: &str, caret: usize) -> Option<Inheriting> {
    let byte = text
        .char_indices()
        .nth(caret)
        .map_or(text.len(), |(b, _)| b);
    let declarations = tree.declarations(text);
    let d = relations::inheriting_at(&declarations, byte)?;
    let mut bytes = vec![d.name_range.start];
    bytes.extend(d.container.as_ref().map(|c| c.start));
    let chars = char_offsets(text, bytes);
    Some(Inheriting {
        name: d.name.clone(),
        at: chars[&d.name_range.start],
        container: d.container.as_ref().map(|c| chars[&c.start]),
    })
}

/// What an action says when no server of the file answers its request
/// (`what`: "a type hierarchy"): the one server by its name, several as
/// one, none as none.
pub(super) fn nothing_answers(servers: &[&str], what: &str) -> String {
    match servers {
        [] => "No language server is running for this file".into(),
        [name] => format!("{name} does not provide {what}"),
        _ => format!("None of this file's language servers provides {what}"),
    }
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
        .on_action(cx.listener(Workspace::go_to_super))
}

/// What a walk up a type's supertypes hands back: the supertypes, nearest
/// first, and whether an answer on the way was "ask again later".
type AncestorsReply =
    Box<dyn FnOnce(&mut Workspace, Vec<hierarchy::Item>, bool, &mut Context<Workspace>)>;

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

    /// The first ready server of `path` that says it answers `method`
    /// (`Client::provides`): the M11 rule, with no server asked what it
    /// does not offer.
    pub(super) fn answering(&self, path: &Path, method: &str) -> Option<usize> {
        self.servers_on(path).into_iter().find(|&ix| {
            let s = &self.smart.servers[ix];
            s.ready && !s.exited && s.client.provides(method)
        })
    }

    /// Says that no server of `path` answers an action's request, in a
    /// notification titled as the action (the form the other smart actions
    /// use when nothing comes back).
    pub(super) fn notify_nothing_answers(
        &mut self,
        title: &'static str,
        what: &str,
        path: &Path,
        cx: &mut Context<Self>,
    ) {
        let on = self.servers_on(path);
        let names: Vec<&str> = on
            .iter()
            .map(|&ix| self.smart.servers[ix].client.name())
            .collect();
        let message = nothing_answers(&names, what);
        self.notify(Level::Info, title, Some(message), cx);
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
            let current = |this: &Workspace| this.smart.marks.epoch.get(&path) == Some(&epoch);
            let Ok(Some(round)) = this.update(cx, |this, _| {
                current(this).then(|| this.marks_round(&path)).flatten()
            }) else {
                return;
            };
            // The file's declarations, from its tree: parsed off the main
            // thread, for the text the servers have.
            let (text, asked) = (round.text.clone(), round.asked);
            let language = Language::from_path(&path);
            let planned = cx
                .background_executor()
                .spawn(async move {
                    let Some(language) = language.filter(|_| !asked.none()) else {
                        return Vec::new();
                    };
                    let Some(tree) = SyntaxTree::parse(language, &text) else {
                        return Vec::new();
                    };
                    let declarations = tree.declarations(&text);
                    plan(&declarations, &text, relations::super_via(language), &asked)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if current(this) {
                    this.start_marks(&path, epoch, round, planned, cx);
                }
            });
        })
        .detach();
    }

    /// What a round of `path`'s marks starts from: the servers asked, and
    /// the text they have. None when no server of the file is ready or
    /// none answers any of the requests.
    fn marks_round(&self, path: &Path) -> Option<Round> {
        let on: Vec<usize> = self
            .servers_on(path)
            .into_iter()
            .filter(|&ix| self.smart.servers[ix].ready && !self.smart.servers[ix].exited)
            .collect();
        let first = |method: &str| {
            let provides = |ix: &usize| self.smart.servers[*ix].client.provides(method);
            let ix = on.iter().copied().find(provides)?;
            Some((ix, self.smart.servers[ix].client.encoding()))
        };
        let asked = Asked {
            implementation: first(method::<GotoImplementation>()),
            declaration: first(method::<GotoDeclaration>()),
            supertypes: first(method::<hierarchy::TypeHierarchyPrepare>()),
        };
        // Recursion from the outline's functions, each asked about without
        // a prepare: what rust-analyzer answers, so behind its row's flag.
        let recursion = on.iter().copied().find(|&ix| {
            let s = &self.smart.servers[ix];
            s.row.rust_analyzer
                && s.client.provides(method::<DocumentSymbolRequest>())
                && s.client
                    .provides(method::<hierarchy::CallHierarchyPrepare>())
        });
        if asked.none() && recursion.is_none() {
            return None;
        }
        let synced = self.smart.servers[*on.first()?].open.get(path)?;
        Some(Round {
            asked,
            recursion,
            uri: weep_lsp::uri(path)?,
            version: synced.buffer_version,
            text: synced.text.clone(),
        })
    }

    /// Starts the batch of a round's planned jobs; with a server asked for
    /// recursion, after its outline has added the functions' jobs.
    fn start_marks(
        &mut self,
        path: &Path,
        epoch: u64,
        round: Round,
        planned: Vec<Job>,
        cx: &mut Context<Self>,
    ) {
        let recursion = round.recursion;
        let uri = round.uri.clone();
        let path = path.to_path_buf();
        let asked_path = path.clone();
        let begin = move |this: &mut Workspace, mut jobs: Vec<Job>, cx: &mut Context<Workspace>| {
            jobs.truncate(MAX_JOBS);
            this.smart.marks.batches.insert(
                path.clone(),
                Batch {
                    epoch,
                    queue: jobs.into(),
                    uri: round.uri,
                    version: round.version,
                    text: round.text,
                    out: 0,
                    marks: Vec::new(),
                    retry: false,
                },
            );
            this.pump_marks(&path, cx);
        };
        let Some(server) = recursion else {
            begin(self, planned, cx);
            return;
        };
        self.request::<DocumentSymbolRequest>(
            server,
            lsp::DocumentSymbolParams {
                text_document: lsp::TextDocumentIdentifier { uri: uri.clone() },
                work_done_progress_params: no_progress(),
                partial_result_params: Default::default(),
            },
            move |this, result, cx| {
                let path = asked_path;
                if this.smart.marks.epoch.get(&path) != Some(&epoch) {
                    return;
                }
                let mut jobs = planned;
                match result {
                    Ok(answer) => {
                        let symbols = impls::symbols(&answer);
                        jobs.extend(recursion_jobs(server, &uri, &symbols));
                    }
                    Err(e) if is_retry(&e) => {
                        this.request_gutter_marks(&path, cx);
                        return;
                    }
                    Err(_) => {}
                }
                begin(this, jobs, cx);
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
            let (uri, epoch) = (batch.uri.clone(), batch.epoch);
            let path_buf = path.to_path_buf();
            let asked = job.clone();
            let reply = move |this: &mut Workspace,
                              result: Result<Value, ResponseError>,
                              cx: &mut Context<Workspace>| {
                this.mark_answered(&path_buf, epoch, asked, result, cx);
            };
            match job {
                Job::Implementation(server, target) => {
                    self.request::<GotoImplementation>(server, target.params(&uri), reply)
                }
                Job::Declaration(server, target) => {
                    self.request::<GotoDeclaration>(server, target.params(&uri), reply)
                }
                Job::Recursion(server, item) => self.request::<CallHierarchyOutgoingCalls>(
                    server,
                    hierarchy::outgoing_params(&item),
                    reply,
                ),
                Job::Supers {
                    server,
                    container,
                    members,
                } => {
                    let path_buf = path.to_path_buf();
                    self.ancestors_of(
                        server,
                        uri,
                        container,
                        Box::new(move |this, ancestors, retry, cx| {
                            this.supers_answered(
                                path_buf, epoch, server, members, ancestors, retry, cx,
                            );
                        }),
                    );
                }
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
        let Some(batch) = self.smart.marks.batches.get(path) else {
            return;
        };
        if batch.epoch != epoch {
            return;
        }
        let retry = result.as_ref().is_err_and(is_retry);
        let mut marks = Vec::new();
        if let Ok(answer) = result {
            let index = LineIndex::new(&batch.text);
            let enc = |server: &usize| self.encoding_of(*server);
            match &job {
                Job::Implementation(server, target) | Job::Declaration(server, target) => {
                    marks.extend(target_mark(
                        target,
                        &batch.uri,
                        &answer,
                        &index,
                        enc(server),
                    ));
                }
                Job::Recursion(server, item) => {
                    marks.extend(recursion_marks(item, &answer, &index, enc(server)));
                }
                Job::Supers { .. } => {}
            }
        }
        self.marks_found(path, epoch, marks, retry, cx);
    }

    /// One job of a batch is done, with the marks it made.
    fn marks_found(
        &mut self,
        path: &Path,
        epoch: u64,
        marks: Vec<GutterMark>,
        retry: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(batch) = self.smart.marks.batches.get_mut(path) else {
            return;
        };
        if batch.epoch != epoch {
            return;
        }
        batch.out = batch.out.saturating_sub(1);
        batch.retry |= retry;
        batch.marks.extend(marks);
        self.pump_marks(path, cx);
    }

    /// The supertypes of one type of a batch are known: its members'
    /// marks are those with a member of their name in the nearest of them.
    #[allow(clippy::too_many_arguments)]
    fn supers_answered(
        &mut self,
        path: PathBuf,
        epoch: u64,
        server: usize,
        members: Vec<impls::Target>,
        ancestors: Vec<hierarchy::Item>,
        retry: bool,
        cx: &mut Context<Self>,
    ) {
        if ancestors.is_empty() {
            self.marks_found(&path, epoch, Vec::new(), retry, cx);
            return;
        }
        let enc = self.encoding_of(server);
        let names: Vec<String> = members.iter().map(|m| m.name.clone()).collect();
        self.super_members(ancestors, names, enc, cx, move |this, found, cx| {
            let Some(batch) = this.smart.marks.batches.get(&path) else {
                return;
            };
            let index = LineIndex::new(&batch.text);
            let marks: Vec<GutterMark> = members
                .iter()
                .zip(&found)
                .filter_map(|(member, found)| {
                    let found = found.as_ref()?;
                    let mark = impls::inherited_mark(member, &found.found);
                    let line = Some(found.line.as_str());
                    Some(gutter_mark(member, &mark, line, &batch.uri, &index, enc))
                })
                .collect();
            this.marks_found(&path, epoch, marks, retry, cx);
        });
    }

    /// The supertypes of the type at `position`, all the way up
    /// (`weep_lsp::impls::Ancestors`), asked of `server`.
    fn ancestors_of(
        &mut self,
        server: usize,
        uri: lsp::Url,
        position: lsp::Position,
        done: AncestorsReply,
    ) {
        self.request::<hierarchy::TypeHierarchyPrepare>(
            server,
            hierarchy::type_prepare_params(uri, position),
            move |this, result, cx| {
                let retry = result.as_ref().is_err_and(is_retry);
                let prepared = result.map(|v| hierarchy::types(&v)).unwrap_or_default();
                match prepared.into_iter().next() {
                    Some(item) => {
                        this.walk_ancestors(server, impls::Ancestors::new(item), retry, done, cx)
                    }
                    None => done(this, Vec::new(), retry, cx),
                }
            },
        );
    }

    fn walk_ancestors(
        &mut self,
        server: usize,
        mut walk: impls::Ancestors,
        retry: bool,
        done: AncestorsReply,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = walk.next_type() else {
            done(self, walk.found(), retry, cx);
            return;
        };
        self.request::<hierarchy::TypeHierarchySupertypes>(
            server,
            hierarchy::supertypes_params(&item),
            move |this, result, cx| {
                let retry = retry || result.as_ref().is_err_and(is_retry);
                walk.answered(result.map(|v| hierarchy::types(&v)).unwrap_or_default());
                this.walk_ancestors(server, walk, retry, done, cx);
            },
        );
    }

    /// For each of `names` the member it implements or overrides among
    /// `ancestors` ([`find_supers`], off the main thread; open documents
    /// are read as they are now).
    fn super_members(
        &mut self,
        ancestors: Vec<hierarchy::Item>,
        names: Vec<String>,
        enc: Encoding,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Workspace, Vec<Option<FoundSuper>>, &mut Context<Workspace>) + 'static,
    ) {
        let mut open = HashMap::new();
        for path in ancestors.iter().filter_map(|a| a.path.as_ref()) {
            if let Some(doc) = self.document_at(path, cx) {
                open.insert(path.clone(), doc.read(cx).buffer.text());
            }
        }
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { find_supers(&ancestors, &names, &open, enc) })
                .await;
            let _ = this.update(cx, |this, cx| done(this, found, cx));
        })
        .detach();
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
            MarkKind::Implementing => self.go_to_super_at(editor, Some(mark.offset), cx),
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
        const TITLE: &str = "Go to Implementations";
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        let Some(server) = self.answering(&path, method::<GotoImplementation>()) else {
            self.notify_nothing_answers(TITLE, "implementations", &path, cx);
            return;
        };
        let Some(located) = self.locate_at(server, editor, offset, cx) else {
            return;
        };
        let row = editor.update(cx, |e, cx| {
            let at = offset.unwrap_or_else(|| e.caret(cx));
            e.document.read(cx).buffer.offset_to_point(at).row
        });
        let editor = editor.clone();
        let asked = (located.uri.clone(), located.position);
        self.request::<GotoImplementation>(
            server,
            goto_params(located.uri, located.position),
            move |this, result, cx| {
                // An answer holding the asked name itself (a class's own
                // member among its overrides) is not an implementation.
                let own = |l: &lsp::Location| {
                    l.uri == asked.0 && l.range.start <= asked.1 && asked.1 <= l.range.end
                };
                let mut locations = result.map(|v| impls::locations(&v)).unwrap_or_default();
                locations.retain(|l| !own(l));
                let enc = this.encoding_of(server);
                match locations.as_slice() {
                    [] => this.notify(
                        Level::Info,
                        TITLE,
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
                        // The panel counts them itself ("N in M files"), as
                        // both IDEs' chooser says how many it found.
                        this.show_usages(&editor, row, "Implementations".into(), files, cx);
                    }
                }
            },
        );
    }

    /// Fleet's `go-to-super`, and an implementing mark's click: from a
    /// member that implements or overrides another's (the caret anywhere
    /// in it, or the mark's `offset`) to that member, found the way its
    /// grammar says (`weep_syntax::relations::SuperVia`); anywhere else,
    /// to the supertypes of the type at the caret (one opens, several are
    /// listed). Says so when no server of the file answers, or nothing is
    /// above.
    fn go_to_super_at(
        &mut self,
        editor: &Entity<EditorView>,
        offset: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        const TITLE: &str = "Go to Super";
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        let via = Language::from_path(&path).and_then(relations::super_via);
        let start = editor.update(cx, |e, cx| {
            let at = offset.unwrap_or_else(|| e.caret(cx));
            let found = via.and_then(|_| {
                e.document.update(cx, |d, _| {
                    let text = d.buffer.text();
                    Some(above(d.syntax()?, &text, at))
                })
            });
            found.unwrap_or(Above::Type(at))
        });
        let nothing = |this: &mut Workspace, cx: &mut Context<Workspace>| {
            let message = Some("Nothing is implemented or overridden here".to_string());
            this.notify(Level::Info, TITLE, message, cx);
        };
        match (start, via) {
            (Above::Nothing, _) => nothing(self, cx),
            (Above::Member(member), Some(SuperVia::Declaration)) => {
                let Some(server) = self.answering(&path, method::<GotoDeclaration>()) else {
                    self.notify_nothing_answers(TITLE, "declarations", &path, cx);
                    return;
                };
                let Some(located) = self.locate_at(server, editor, Some(member.at), cx) else {
                    return;
                };
                let asked = (located.uri.clone(), located.position);
                self.request::<GotoDeclaration>(
                    server,
                    goto_params(located.uri, located.position),
                    move |this, result, cx| {
                        let targets: Vec<(lsp::Url, lsp::Range)> = result
                            .map(|v| impls::locations(&v))
                            .unwrap_or_default()
                            .into_iter()
                            // An item whose declaration is itself.
                            .filter(|l| {
                                !(l.uri == asked.0
                                    && l.range.start <= asked.1
                                    && asked.1 <= l.range.end)
                            })
                            .map(|l| (l.uri, l.range))
                            .collect();
                        if targets.is_empty() {
                            nothing(this, cx);
                            return;
                        }
                        let enc = this.encoding_of(server);
                        this.open_targets("Implemented Item", targets, enc, cx);
                    },
                );
            }
            (Above::Member(member), Some(SuperVia::Supertypes)) => {
                let prepare = method::<hierarchy::TypeHierarchyPrepare>();
                let Some(server) = self.answering(&path, prepare) else {
                    self.notify_nothing_answers(TITLE, "a type hierarchy", &path, cx);
                    return;
                };
                let container = member.container.unwrap_or(member.at);
                let Some(located) = self.locate_at(server, editor, Some(container), cx) else {
                    return;
                };
                self.ancestors_of(
                    server,
                    located.uri,
                    located.position,
                    Box::new(move |this, ancestors, _, cx| {
                        let enc = this.encoding_of(server);
                        let names = vec![member.name];
                        this.super_members(ancestors, names, enc, cx, move |this, found, cx| {
                            let Some(found) = found.into_iter().next().flatten() else {
                                nothing(this, cx);
                                return;
                            };
                            let at = found.found.location;
                            this.open_targets("Super", vec![(at.uri, at.range)], enc, cx);
                        });
                    }),
                );
            }
            (Above::Type(at), _) | (Above::Member(Inheriting { at, .. }), None) => {
                let prepare = method::<hierarchy::TypeHierarchyPrepare>();
                let Some(server) = self.answering(&path, prepare) else {
                    self.notify_nothing_answers(TITLE, "a type hierarchy", &path, cx);
                    return;
                };
                let Some(located) = self.locate_at(server, editor, Some(at), cx) else {
                    return;
                };
                self.request::<hierarchy::TypeHierarchyPrepare>(
                    server,
                    hierarchy::type_prepare_params(located.uri, located.position),
                    move |this, result, cx| {
                        let prepared = result.map(|v| hierarchy::types(&v)).unwrap_or_default();
                        let Some(item) = prepared.into_iter().next() else {
                            let message = Some("No type at the caret".to_string());
                            this.notify(Level::Info, TITLE, message, cx);
                            return;
                        };
                        this.request::<hierarchy::TypeHierarchySupertypes>(
                            server,
                            hierarchy::supertypes_params(&item),
                            move |this, result, cx| {
                                let targets: Vec<(lsp::Url, lsp::Range)> = result
                                    .map(|v| hierarchy::types(&v))
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|i| (i.uri, i.selection))
                                    .collect();
                                if targets.is_empty() {
                                    let message = Some("No supertypes found".to_string());
                                    this.notify(Level::Info, TITLE, message, cx);
                                    return;
                                }
                                let enc = this.encoding_of(server);
                                this.open_targets("Supertypes", targets, enc, cx);
                            },
                        );
                    },
                );
            }
        }
    }

    /// Fleet's `go-to-super`: see [`Workspace::go_to_super_at`].
    fn go_to_super(&mut self, _: &GoToSuper, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.active_editor().cloned() {
            self.go_to_super_at(&editor, None, cx);
        }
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

    /// Fleet's `go-to-sub`: the implementations of the item at the caret,
    /// as a mark's click lists them.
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

    const RUST: &str = "trait T {\n    fn f(&self);\n}\nstruct S;\nimpl T for S {\n    fn f(&self) {}\n}\nfn g(n: u32) {\n    g(n)\n}\n";

    fn planned(language: Language, text: &str, asked: &Asked) -> Vec<Job> {
        let tree = SyntaxTree::parse(language, text).unwrap();
        plan(
            &tree.declarations(text),
            text,
            relations::super_via(language),
            asked,
        )
    }

    #[test]
    fn marks_come_from_answers() {
        let text = RUST;
        let uri: lsp::Url = "file:///w/src/lib.rs".parse().unwrap();
        let index = LineIndex::new(text);
        let asked = Asked {
            implementation: Some((0, Encoding::Utf32)),
            declaration: Some((0, Encoding::Utf32)),
            supertypes: None,
        };
        let all = planned(Language::Rust, text, &asked);
        // T, T::f, S: where implemented; the impl's f: what it implements.
        assert_eq!(all.len(), 4);
        let Job::Implementation(0, trait_f) = &all[1] else {
            panic!("{:?}", all[1])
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
        let Job::Declaration(0, impl_f) = &all[3] else {
            panic!("{:?}", all[3])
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
        // The recursion jobs come from the server's outline.
        let outline: Vec<lsp::DocumentSymbol> = serde_json::from_value(json!([
            {"name": "T", "kind": 11, "range": r(0, 0, 2, 1), "selectionRange": r(0, 6, 0, 7),
             "children": [{"name": "f", "kind": 6, "range": r(1, 4, 1, 16), "selectionRange": r(1, 7, 1, 8)}]},
            {"name": "g", "kind": 12, "range": r(7, 0, 9, 1), "selectionRange": r(7, 3, 7, 4)}
        ]))
        .unwrap();
        let functions = recursion_jobs(2, &uri, &outline);
        assert_eq!(functions.len(), 2);
        let Job::Recursion(2, g) = &functions[1] else {
            panic!()
        };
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
        let many: String = (0..MAX_JOBS + 10)
            .map(|i| format!("struct S{i};\n"))
            .collect();
        assert_eq!(planned(Language::Rust, &many, &asked).len(), MAX_JOBS);
    }

    const TS: &str = "interface Shape {\n  area(): number;\n}\nclass Base implements Shape {\n  area(): number { return 0; }\n  describe(): string { return ''; }\n}\nclass Square extends Base {\n  // é: a char of two bytes before the names\n  area(): number { return 1; }\n  describe(): string { return 's'; }\n}\n";

    #[test]
    fn a_request_goes_only_to_a_server_that_answers_it() {
        // No server answers anything: nothing is asked.
        assert!(Asked::default().none());
        assert!(planned(Language::TypeScript, TS, &Asked::default()).is_empty());
        // Implementation alone (a TypeScript server without a type
        // hierarchy): the downward marks only, of server 1.
        let down = Asked {
            implementation: Some((1, Encoding::Utf16)),
            ..Asked::default()
        };
        let jobs = planned(Language::TypeScript, TS, &down);
        // Shape, its area, Base and its two, Square and its two.
        assert_eq!(jobs.len(), 8);
        assert!(jobs.iter().all(|j| matches!(j, Job::Implementation(1, _))));
        // With a type hierarchy on another server: one walk per type that
        // inherits, holding its members, asked at the type's name.
        let both = Asked {
            supertypes: Some((2, Encoding::Utf16)),
            ..down
        };
        let jobs = planned(Language::TypeScript, TS, &both);
        let supers: Vec<(&lsp::Position, Vec<&str>)> = jobs
            .iter()
            .filter_map(|j| match j {
                Job::Supers {
                    server: 2,
                    container,
                    members,
                } => Some((container, members.iter().map(|m| m.name.as_str()).collect())),
                _ => None,
            })
            .collect();
        assert_eq!(
            supers,
            [
                (&lsp::Position::new(3, 6), vec!["area", "describe"]),
                (&lsp::Position::new(7, 6), vec!["area", "describe"]),
            ]
        );
        assert_eq!(jobs.len(), 10);
        // A declaration request means nothing for TypeScript's members,
        // and Rust's impl items are not walked through supertypes.
        let declaration = Asked {
            declaration: Some((0, Encoding::Utf16)),
            ..Asked::default()
        };
        assert!(planned(Language::TypeScript, TS, &declaration).is_empty());
        let only_types = Asked {
            supertypes: Some((0, Encoding::Utf16)),
            ..Asked::default()
        };
        assert!(planned(Language::Rust, RUST, &only_types).is_empty());
        // Positions are the server's: after a two-byte char, by chars.
        let last = jobs.iter().rfind(|j| matches!(j, Job::Supers { .. }));
        let Some(Job::Supers { members, .. }) = last else {
            panic!()
        };
        assert_eq!(members[0].selection.start, lsp::Position::new(9, 2));
        assert_eq!(
            char_offsets("aé b", vec![0, 1, 3, 4, 5]),
            HashMap::from([(0, 0), (1, 1), (3, 2), (4, 3), (5, 4)])
        );
    }

    #[test]
    fn a_members_super_is_found_in_the_nearest_supertype() {
        // A file URI has no path on Windows without a drive.
        let root = if cfg!(windows) { "C:/w" } else { "/w" };
        let path = PathBuf::from(format!("{root}/shapes.ts"));
        let uri = weep_lsp::uri(&path).unwrap();
        let ty = |name: &str, line: u32| {
            hierarchy::types(&json!([{"name": name, "kind": 5, "uri": uri,
                "range": r(line, 0, line + 3, 1), "selectionRange": r(line, 6, line, 6 + name.len() as u32)}]))
            .remove(0)
        };
        // Square's supertypes, nearest first.
        let ancestors = [ty("Base", 3), {
            let mut shape = ty("Shape", 0);
            shape.selection = serde_json::from_value(r(0, 10, 0, 15)).unwrap();
            shape
        }];
        let open = HashMap::from([(path, TS.to_string())]);
        let names = ["area".to_string(), "describe".into(), "missing".into()];
        let found = find_supers(&ancestors, &names, &open, Encoding::Utf16);
        let area = found[0].as_ref().unwrap();
        // Base has an `area` with a body: Square's overrides it.
        assert!(area.found.concrete);
        assert_eq!(
            area.found.location.range,
            serde_json::from_value(r(4, 2, 4, 6)).unwrap()
        );
        assert_eq!(area.line, "  area(): number { return 0; }");
        assert_eq!(
            found[1].as_ref().unwrap().found.location.range.start.line,
            5
        );
        assert_eq!(found[2], None);
        // From Base upwards only Shape's is there: Base's implements it.
        let found = find_supers(&ancestors[1..], &names, &open, Encoding::Utf16);
        let area = found[0].as_ref().unwrap();
        assert!(!area.found.concrete);
        assert_eq!(area.found.location.range.start, lsp::Position::new(1, 2));
        assert_eq!(found[1], None);
        // The marks they make, with the words of each.
        let index = LineIndex::new(TS);
        let jobs = planned(
            Language::TypeScript,
            TS,
            &Asked {
                supertypes: Some((0, Encoding::Utf16)),
                ..Asked::default()
            },
        );
        let Job::Supers { members, .. } = &jobs[0] else {
            panic!()
        };
        let mark = impls::inherited_mark(&members[0], &area.found);
        let made = gutter_mark(
            &members[0],
            &mark,
            Some(&area.line),
            &uri,
            &index,
            Encoding::Utf16,
        );
        assert_eq!(made.kind, MarkKind::Implementing);
        assert_eq!(made.tooltip, "Implements area(): number");
        assert_eq!(made.offset, TS.find("area(): number { return 0").unwrap());
        // A file that is neither open nor on disk gives nothing.
        assert_eq!(
            find_supers(&ancestors, &names, &HashMap::new(), Encoding::Utf16),
            [None, None, None]
        );
    }

    #[test]
    fn go_to_super_starts_from_the_member_around_the_caret() {
        let tree = SyntaxTree::parse(Language::TypeScript, TS).unwrap();
        let chars = |needle: &str| TS[..TS.find(needle).unwrap()].chars().count();
        // In the body of Square's `describe`.
        let got = inheriting_around(&tree, TS, chars("'s'")).unwrap();
        assert_eq!(got.name, "describe");
        assert_eq!(got.at, chars("describe(): string { return 's'"));
        assert_eq!(got.container, Some(chars("Square")));
        // In the interface: nothing inherits there.
        assert_eq!(inheriting_around(&tree, TS, chars("area")), None);
        // What is above: a member's super, nothing for a member of a type
        // that inherits from none, else the type's own supertypes, asked
        // at its name wherever in its head the caret is.
        assert!(matches!(above(&tree, TS, chars("'s'")), Above::Member(_)));
        assert_eq!(above(&tree, TS, chars("area")), Above::Nothing);
        assert_eq!(
            above(&tree, TS, chars("extends Base")),
            Above::Type(chars("Square"))
        );
        assert_eq!(above(&tree, TS, 0), Above::Type(chars("Shape")));
        let end = TS.chars().count();
        assert_eq!(above(&tree, TS, end), Above::Type(end));
        let tree = SyntaxTree::parse(Language::Rust, RUST).unwrap();
        let got = inheriting_around(&tree, RUST, RUST.find("f(&self) {}").unwrap()).unwrap();
        assert_eq!(got.name, "f");
        assert_eq!(
            inheriting_around(&tree, RUST, RUST.find("g(n)").unwrap()),
            None
        );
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
            implementing_tooltip(false, &other, None, &uri, &index),
            "Implements an item in shapes.rs"
        );
        assert_eq!(
            implementing_tooltip(true, &other, Some("  describe(): string {"), &uri, &index),
            "Overrides describe(): string"
        );
        assert_eq!(
            implemented_tooltip(3),
            "Has 3 implementations. Click to list them"
        );
        assert_eq!(
            overridden_tooltip(impls::Subject::Member, 1),
            "Is overridden in 1 place. Click to go to it"
        );
        assert_eq!(
            overridden_tooltip(impls::Subject::Type, 2),
            "Has 2 subtypes. Click to list them"
        );
    }

    #[test]
    fn an_action_says_which_server_does_not_answer() {
        assert_eq!(
            nothing_answers(&["rust-analyzer"], "a type hierarchy"),
            "rust-analyzer does not provide a type hierarchy"
        );
        assert_eq!(
            nothing_answers(&["vtsls", "ESLint"], "a type hierarchy"),
            "None of this file's language servers provides a type hierarchy"
        );
        assert_eq!(
            nothing_answers(&[], "implementations"),
            "No language server is running for this file"
        );
    }
}
