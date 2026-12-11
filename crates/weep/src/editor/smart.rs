//! Smart Mode in the editor view (M7): the completion popup with its
//! documentation pane, the parameter info popup and the documentation
//! popup, all fed by the workspace from the document's language server
//! (`workspace/smart.rs`) and painted over the editor element like the
//! problems widget. The view asks through [`EditorEvent`]s and the
//! workspace answers through the `show_*` methods here.
//!
//! Batch 12 has not run, so every size is an estimate (`theme.rs`,
//! `COMPLETION_*` and `SMART_POPUP_*`); the colours are Fleet's keys:
//! `listItem.*` for the rows, `completion.match.text` for the matched
//! chars, `parameterInfo.match.text` for the active parameter, `popup.*`
//! for the frames.

use super::*;
use gpui::{AnyElement, Hsla};
use weep_lsp::lsp_types::{CompletionItem, CompletionItemKind, InsertTextFormat, SignatureHelp};
use weep_lsp::markup::Line;
use weep_lsp::TextChange;
use weep_search::fuzzy_match;

/// M10: the `data` of a completion item that is a snippet tabstop's choice.
const SNIPPET_CHOICE: &str = "weep/snippet-choice";
/// M10: the `data` of a completion item that is one of the file's snippets.
pub(super) const SNIPPET_DEF: &str = "weep/snippet";

/// One completion the server offered, with its edit already in WEEP's
/// char offsets (the workspace knows the server's position encoding).
#[derive(Clone, Debug)]
pub struct Candidate {
    pub item: CompletionItem,
    /// The server that offered it (the workspace's index; M11: a file may
    /// have several), which `completionItem/resolve` goes to. None for
    /// WEEP's own rows (snippets, a tabstop's choices, the crates lane's).
    pub server: Option<usize>,
    /// The chars the item replaces, at the version it was requested at.
    pub replace: Option<Range<usize>>,
    /// Its additional edits (an import to add), at the same version.
    pub additional: Vec<TextChange>,
}

#[derive(Clone, Debug)]
struct Filtered {
    ix: usize,
    score: i32,
    /// Matched char indices in the label, for the accent colour.
    positions: Vec<usize>,
}

pub struct CompletionPopup {
    /// Which popup this is (`SmartState::completion_serial`): an item's
    /// resolved documentation goes only to the popup it was asked for.
    serial: u64,
    candidates: Vec<Candidate>,
    /// Where the completed word starts, at `version`.
    start: usize,
    version: u64,
    is_incomplete: bool,
    filtered: Vec<Filtered>,
    selected: usize,
    scroll_top: usize,
    /// The selection the Fleet skin's rows last scrolled to: they follow it
    /// when it moves and stay where the wheel or the bar left them otherwise.
    followed: Option<usize>,
    /// The wheel's pixels not yet a whole row.
    wheel: f32,
    /// The tui skin's list scroll: whole rows, the wheel included (rule 6).
    tui_scroll: crate::skin::RowScroll,
    /// The resolved documentation of the selected item, and for which.
    docs: Option<Vec<Line>>,
    docs_for: Option<usize>,
    docs_shown: bool,
}

pub struct SignaturePopup {
    help: SignatureHelp,
}

pub struct HoverPopup {
    pub(super) lines: Vec<Line>,
    /// The char the popup sits over.
    anchor: usize,
    /// The symbol's range, when the server gave one: the pointer may rest
    /// anywhere in it without closing the popup.
    range: Option<Range<usize>>,
    pub(super) from_mouse: bool,
}

/// What the view keeps for Smart Mode.
#[derive(Default)]
pub struct SmartState {
    /// A server serves this document: the popups and the auto popup are on.
    pub on: bool,
    completion_triggers: Vec<char>,
    signature_triggers: Vec<char>,
    pub(super) completion: Option<CompletionPopup>,
    /// The count of completion popups opened, the last one's serial.
    completion_serial: u64,
    signature: Option<SignaturePopup>,
    pub(super) hover: Option<HoverPopup>,
    /// The quick fixes fetched for the expanded problem and (M10) the
    /// hovered one, with the actions behind them.
    fixes: ProblemFixes,
    /// M10: the quick fixes popup (`editor/problems.rs`).
    pub(super) quick_fixes: Option<super::problems::QuickFixPopup>,
    /// The typo the quick fixes popup is about, when it lists spelling fixes.
    pub(super) spell_fix: Option<super::spell::SpellFix>,
    /// The hovered typo's range, word and suggestions, for its card.
    pub(super) typo_hover: Option<(std::ops::Range<usize>, String, Vec<String>)>,
    /// M10: where the expanded card's chevron was last laid out (window
    /// coordinates), for the popup it opens.
    pub(super) chevron: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// `show-documentation` toggled the pane; it stays for later popups.
    docs_wanted: bool,
    auto_epoch: u64,
    auto_task: Option<Task<()>>,
    /// The char under the pointer, for the documentation on hover.
    pointer_offset: Option<usize>,
    pointer_epoch: u64,
    pointer_task: Option<Task<()>>,
    /// Closes the completion and parameter info when the focus leaves the
    /// view (the sweep, live 19-24: the completion stayed drawn over the
    /// editor after the focus went to the terminal and the file reloaded).
    /// Made on the first frame, the first place a window is at hand.
    blur: Option<gpui::Subscription>,
}

impl SmartState {
    /// A popup up that Escape closes (vim mode lets it have the named keys).
    pub(super) fn any_popup(&self) -> bool {
        self.completion.is_some()
            || self.signature.is_some()
            || self.hover.is_some()
            || self.quick_fixes.is_some()
    }

    /// The fix titles fetched for problem `ix`, primary first.
    pub(super) fn fix_titles(&self, ix: usize) -> Option<&Vec<String>> {
        self.fixes.titles(ix)
    }
}

/// What says which problem a card's fixes belong to: its place in the list
/// with its range and words. After the problems change (a fix applied, an
/// edit, the server's next answer) the same index may hold another problem,
/// or the same one elsewhere, whose fixes must be asked for again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixKey {
    index: usize,
    range: Range<usize>,
    message: String,
}

impl FixKey {
    pub(super) fn of(problems: &[crate::document::Problem], index: usize) -> Option<FixKey> {
        problems.get(index).map(|p| FixKey {
            index,
            range: p.range.clone(),
            message: p.message.clone(),
        })
    }

    /// The problem's chars, which its fixes are asked for.
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }
}

/// A code action, with the server that offered it (M11: a file's servers
/// each offer their own; the workspace's index) and when it was asked for.
#[derive(Clone, Debug)]
pub struct Fix {
    pub server: usize,
    pub asked: weep_lsp::stale::Moment,
    pub action: weep_lsp::lsp_types::CodeActionOrCommand,
}

/// Which answer a problem's fix was taken from: a resolved action goes back
/// only into that answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixStamp {
    key: FixKey,
    serial: u64,
}

/// The fixes of the problems whose cards show them. They are kept by the
/// problem they were asked for, not by its index: once the problems change
/// (a fix applied, an edit, a server's next answer) the index may name
/// another problem, and an answer, a preview or an apply for the old one
/// is dropped.
#[derive(Default)]
struct ProblemFixes {
    /// The problems asked for, answered or not.
    asked: Vec<FixKey>,
    answered: Vec<Answered>,
    /// The count of answers taken, the last one's serial.
    serial: u64,
}

struct Answered {
    key: FixKey,
    serial: u64,
    /// The rows' titles, the primary first.
    titles: Vec<String>,
    /// The server actions behind the titles, in their order; none when
    /// another lane keeps its own (the crates lane's).
    fixes: Vec<Fix>,
}

impl ProblemFixes {
    fn clear(&mut self) {
        self.asked.clear();
        self.answered.clear();
    }

    /// Keeps the problems still `wanted` and their answers; the ones to
    /// ask for, noted as asked.
    fn want(&mut self, wanted: Vec<FixKey>) -> Vec<FixKey> {
        self.asked.retain(|k| wanted.contains(k));
        self.answered.retain(|a| wanted.contains(&a.key));
        let new: Vec<FixKey> = wanted
            .into_iter()
            .filter(|k| !self.asked.contains(k))
            .collect();
        self.asked.extend(new.iter().cloned());
        new
    }

    /// An answer for `key`: taken when it was asked for and `problems`
    /// still have that problem at its index.
    fn answer(
        &mut self,
        key: FixKey,
        titles: Vec<String>,
        fixes: Vec<Fix>,
        problems: &[crate::document::Problem],
    ) -> bool {
        if !self.asked.contains(&key) || FixKey::of(problems, key.index).as_ref() != Some(&key) {
            return false;
        }
        self.serial += 1;
        self.answered.retain(|a| a.key.index != key.index);
        self.answered.push(Answered {
            key,
            serial: self.serial,
            titles,
            fixes,
        });
        true
    }

    fn titles(&self, index: usize) -> Option<&Vec<String>> {
        let answered = self.answered.iter().find(|a| a.key.index == index)?;
        Some(&answered.titles)
    }

    /// Row `item` of problem `index`'s fixes, when `problems` still have
    /// the problem they were asked for there.
    fn fix(
        &self,
        index: usize,
        item: usize,
        problems: &[crate::document::Problem],
    ) -> Option<(FixStamp, Fix)> {
        let answered = self.answered.iter().find(|a| a.key.index == index)?;
        if FixKey::of(problems, index).as_ref() != Some(&answered.key) {
            return None;
        }
        let stamp = FixStamp {
            key: answered.key.clone(),
            serial: answered.serial,
        };
        Some((stamp, answered.fixes.get(item)?.clone()))
    }

    /// A row resolved (`codeAction/resolve`) in place of the one taken
    /// with `stamp`, when that answer is still held.
    fn resolved(&mut self, stamp: &FixStamp, item: usize, fix: Fix) -> bool {
        let answered = self
            .answered
            .iter_mut()
            .find(|a| a.key == stamp.key && a.serial == stamp.serial);
        match answered.and_then(|a| a.fixes.get_mut(item)) {
            Some(slot) => {
                *slot = fix;
                true
            }
            None => false,
        }
    }
}

/// Whether resolved documentation for item `ix` of popup `serial` belongs
/// to the popup open now (`open`: its serial and its selected item).
fn docs_fit(open: Option<(u64, usize)>, serial: u64, ix: usize) -> bool {
    open == Some((serial, ix))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The disc a completion row shows before its label: Fleet paints a
/// coloured circle with a letter for callables (an "m" for a method, an
/// "f" for a function, both red) and nothing for the rest (thirteenth pass).
fn kind_disc(kind: Option<CompletionItemKind>) -> Option<&'static str> {
    match kind {
        Some(CompletionItemKind::FUNCTION) | Some(CompletionItemKind::CONSTRUCTOR) => Some("f"),
        Some(CompletionItemKind::METHOD) => Some("m"),
        _ => None,
    }
}

/// The colour a colour item stands for, drawn as a swatch where the disc
/// goes (the web pack's step 7: Tailwind's `bg-red-500`, the CSS server's
/// `red`). Servers give it as the item's documentation, a `#rgb`,
/// `#rrggbb` or `#rrggbbaa` (VS Code's convention); anything else
/// (`transparent`, `currentColor`) has none.
fn colour_of(item: &CompletionItem) -> Option<weep_theme::Color> {
    use weep_lsp::lsp_types::Documentation;
    if item.kind != Some(CompletionItemKind::COLOR) {
        return None;
    }
    let text = match item.documentation.as_ref()? {
        Documentation::String(s) => s.as_str(),
        Documentation::MarkupContent(m) => m.value.as_str(),
    };
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() == 3 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let long: String = hex.chars().flat_map(|c| [c, c]).collect();
        return weep_theme::Color::parse_hex(&long).ok();
    }
    weep_theme::Color::parse_hex(hex).ok()
}

impl EditorView {
    // ---- what the workspace tells the view ------------------------------------

    /// Whether a server serves this document, and the chars after which it
    /// wants to be asked for completions and signatures.
    pub fn set_smart(
        &mut self,
        on: bool,
        completion_triggers: Vec<char>,
        signature_triggers: Vec<char>,
        cx: &mut Context<Self>,
    ) {
        self.smart.on = on;
        self.smart.completion_triggers = completion_triggers;
        self.smart.signature_triggers = signature_triggers;
        if !on {
            self.close_smart_popups(cx);
            self.smart.fixes.clear();
        }
        cx.notify();
    }

    /// The server's completions for the request made at buffer `version`.
    pub fn show_completions(
        &mut self,
        candidates: Vec<Candidate>,
        version: u64,
        is_incomplete: bool,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.smart.on {
            return;
        }
        self.open_completions(candidates, version, is_incomplete, explicit, cx);
    }

    /// M10: the file's snippets alone in the popup, for a view no server
    /// serves (Ctrl+Space, or a word typed): Fleet lists its own snippets
    /// so while Smart Mode is off or starting.
    pub fn show_snippet_completions(&mut self, explicit: bool, cx: &mut Context<Self>) {
        let version = self.version(cx);
        self.open_completions(Vec::new(), version, false, explicit, cx);
    }

    /// The popup over `candidates` and the file's snippets (as rows matched
    /// by their prefix, after the server's on equal scores).
    fn open_completions(
        &mut self,
        mut candidates: Vec<Candidate>,
        version: u64,
        is_incomplete: bool,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        // The snippets are matched by a typed prefix: with no word before
        // the caret only Ctrl+Space lists them (a space typed in a comment,
        // where the server answers nothing, opened all of them; M10
        // walkthrough).
        let caret = self.caret(cx);
        let word_typed = self.with_buffer(cx, |_, b| {
            caret > 0 && b.char_at(caret - 1).is_some_and(is_word)
        });
        if explicit || word_typed {
            candidates.extend(self.snippet_candidates(cx));
        }
        if candidates.is_empty() {
            return;
        }
        // The word starts where the items' edits begin, else at the last
        // non-word char before the caret.
        let start_at_version = candidates
            .iter()
            .filter_map(|c| c.replace.as_ref().map(|r| r.start))
            .min();
        let start = match start_at_version {
            Some(s) => self.adjust_range(s..s, version, cx).start,
            None => self.with_buffer(cx, |_, b| {
                let mut s = caret;
                while s > 0 && b.char_at(s - 1).is_some_and(is_word) {
                    s -= 1;
                }
                s
            }),
        };
        if start > caret {
            return;
        }
        let keep_selected = self
            .smart
            .completion
            .as_ref()
            .and_then(|p| p.filtered.get(p.selected))
            .map(|f| p_label(&self.smart.completion.as_ref().expect("checked").candidates[f.ix]));
        self.smart.completion_serial += 1;
        self.smart.completion = Some(CompletionPopup {
            serial: self.smart.completion_serial,
            candidates,
            start,
            version,
            is_incomplete,
            filtered: Vec::new(),
            selected: 0,
            scroll_top: 0,
            followed: None,
            wheel: 0.,
            tui_scroll: crate::skin::RowScroll::default(),
            docs: None,
            docs_for: None,
            docs_shown: self.smart.docs_wanted,
        });
        self.refilter_completions(cx);
        if let (Some(label), Some(popup)) = (keep_selected, self.smart.completion.as_mut()) {
            if let Some(ix) = popup
                .filtered
                .iter()
                .position(|f| p_label(&popup.candidates[f.ix]) == label)
            {
                popup.selected = ix;
            }
        }
        let empty = self
            .smart
            .completion
            .as_ref()
            .is_some_and(|p| p.filtered.is_empty());
        if empty && !explicit {
            self.smart.completion = None;
        }
        cx.notify();
    }

    /// M10: a snippet tabstop's choices in the completion popup, each
    /// replacing the tabstop's text (`range`), with or without a server.
    pub(super) fn show_snippet_choices(
        &mut self,
        choices: Vec<String>,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let version = self.version(cx);
        let candidates = choices
            .into_iter()
            .enumerate()
            .map(|(i, choice)| Candidate {
                item: CompletionItem {
                    label: choice.clone(),
                    kind: Some(CompletionItemKind::VALUE),
                    sort_text: Some(format!("{i:05}")),
                    insert_text: Some(choice),
                    data: Some(serde_json::Value::String(SNIPPET_CHOICE.into())),
                    ..Default::default()
                },
                server: None,
                replace: Some(range.clone()),
                additional: Vec::new(),
            })
            .collect();
        self.smart.completion_serial += 1;
        self.smart.completion = Some(CompletionPopup {
            serial: self.smart.completion_serial,
            candidates,
            start: range.start,
            version,
            is_incomplete: false,
            filtered: Vec::new(),
            selected: 0,
            scroll_top: 0,
            followed: None,
            wheel: 0.,
            tui_scroll: crate::skin::RowScroll::default(),
            docs: None,
            docs_for: None,
            docs_shown: false,
        });
        self.refilter_completions(cx);
        cx.notify();
    }

    /// Item `ix` of the open completion popup, with the popup's serial
    /// (what its resolved documentation is handed back with).
    pub fn completion_item(&self, ix: usize) -> Option<(u64, Candidate)> {
        let popup = self.smart.completion.as_ref()?;
        Some((popup.serial, popup.candidates.get(ix)?.clone()))
    }

    /// The resolved documentation of item `ix` of popup `serial`, for the
    /// pane: dropped when another popup or item is up since.
    pub fn set_completion_docs(
        &mut self,
        serial: u64,
        ix: usize,
        lines: Vec<Line>,
        cx: &mut Context<Self>,
    ) {
        if let Some(popup) = self.smart.completion.as_mut() {
            let open = popup
                .filtered
                .get(popup.selected)
                .map(|f| (popup.serial, f.ix));
            if docs_fit(open, serial, ix) {
                popup.docs = Some(lines);
                popup.docs_for = Some(ix);
                cx.notify();
            }
        }
    }

    pub fn show_signature(&mut self, help: Option<SignatureHelp>, cx: &mut Context<Self>) {
        self.smart.signature = help
            .filter(|h| !h.signatures.is_empty())
            .map(|help| SignaturePopup { help });
        cx.notify();
    }

    /// The documentation at `anchor` (`show-documentation`, or the pointer
    /// resting on a symbol); empty lines close the popup.
    pub fn show_hover(
        &mut self,
        lines: Vec<Line>,
        anchor: usize,
        range: Option<Range<usize>>,
        from_mouse: bool,
        cx: &mut Context<Self>,
    ) {
        if from_mouse {
            // The pointer moved on since the request: the answer is stale.
            let still = self
                .smart
                .pointer_offset
                .is_some_and(|p| range.as_ref().is_some_and(|r| r.contains(&p)) || p == anchor);
            if !still {
                return;
            }
        }
        self.smart.hover = (!lines.is_empty()).then_some(HoverPopup {
            lines,
            anchor,
            range,
            from_mouse,
        });
        cx.notify();
    }

    /// The problem at index `problem` now, as its fixes are asked for.
    pub fn fix_key(&self, problem: usize, cx: &mut App) -> Option<FixKey> {
        FixKey::of(&self.problems(cx), problem)
    }

    /// The fix titles of a lane that keeps the actions itself (the crates
    /// lane's), for the problem at index `problem` now, the primary first.
    pub fn set_fixes(&mut self, problem: usize, titles: Vec<String>, cx: &mut Context<Self>) {
        if let Some(key) = self.fix_key(problem, cx) {
            self.set_server_fixes(key, titles, Vec::new(), cx);
        }
    }

    /// The servers' fixes for the problem `key`, the primary first, with
    /// their titles: dropped when the problem is no longer asked about or
    /// no longer at its index.
    pub fn set_server_fixes(
        &mut self,
        key: FixKey,
        titles: Vec<String>,
        fixes: Vec<Fix>,
        cx: &mut Context<Self>,
    ) {
        let problems = self.problems(cx);
        if self.smart.fixes.answer(key, titles, fixes, &problems) {
            cx.notify();
        }
    }

    /// Row `item` of the fixes of the problem at index `problem`, when it
    /// is still the problem they were asked for.
    pub fn problem_fix(
        &self,
        problem: usize,
        item: usize,
        cx: &mut App,
    ) -> Option<(FixStamp, Fix)> {
        let problems = self.problems(cx);
        self.smart.fixes.fix(problem, item, &problems)
    }

    /// A problem's fix resolved: it replaces row `item` of the answer it
    /// was taken from (`stamp`); false when that answer is gone.
    pub fn resolve_problem_fix(&mut self, stamp: &FixStamp, item: usize, fix: Fix) -> bool {
        self.smart.fixes.resolved(stamp, item, fix)
    }

    /// `show-documentation` while the completion popup is open toggles its
    /// documentation pane, which then stays for later popups; `false` when
    /// no popup is open (the workspace then asks for the hover at the caret).
    pub fn toggle_completion_docs(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(popup) = self.smart.completion.as_mut() else {
            return false;
        };
        popup.docs_shown = !popup.docs_shown;
        self.smart.docs_wanted = popup.docs_shown;
        if popup.docs_shown {
            self.request_docs(cx);
        }
        cx.notify();
        true
    }

    /// Watches the view's focus once (see [`SmartState::blur`]).
    pub(super) fn watch_smart_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.smart.blur.is_some() {
            return;
        }
        let handle = self.focus_handle.clone();
        self.smart.blur = Some(cx.on_focus_out(&handle, window, |this, _, _, cx| {
            if this.smart.completion.is_some() || this.smart.signature.is_some() {
                this.smart.completion = None;
                this.smart.signature = None;
                this.smart.auto_epoch += 1;
                cx.notify();
            }
        }));
    }

    pub fn close_smart_popups(&mut self, cx: &mut Context<Self>) {
        self.smart.completion = None;
        self.smart.signature = None;
        self.smart.hover = None;
        self.smart.quick_fixes = None;
        cx.notify();
    }

    // ---- keys ------------------------------------------------------------------

    pub(super) fn smart_move_up(&mut self, a: &MoveUp, w: &mut Window, cx: &mut Context<Self>) {
        // M9: an open macro expansion scrolls by the arrows and the pages.
        if self.scroll_macro_expansion(-1, false, cx) {
            return;
        }
        if !self.quick_fix_step(-1, cx) && !self.complete_step(-1, cx) {
            self.move_up(a, w, cx);
        }
    }

    pub(super) fn smart_move_down(&mut self, a: &MoveDown, w: &mut Window, cx: &mut Context<Self>) {
        if self.scroll_macro_expansion(1, false, cx) {
            return;
        }
        if !self.quick_fix_step(1, cx) && !self.complete_step(1, cx) {
            self.move_down(a, w, cx);
        }
    }

    pub(super) fn smart_page_up(&mut self, a: &PageUp, w: &mut Window, cx: &mut Context<Self>) {
        if self.scroll_macro_expansion(-1, true, cx) {
            return;
        }
        let rows = cx.global::<Metrics>().completion_max_rows as isize;
        if !self.complete_step(-rows, cx) {
            self.page_up(a, w, cx);
        }
    }

    pub(super) fn smart_page_down(&mut self, a: &PageDown, w: &mut Window, cx: &mut Context<Self>) {
        if self.scroll_macro_expansion(1, true, cx) {
            return;
        }
        let rows = cx.global::<Metrics>().completion_max_rows as isize;
        if !self.complete_step(rows, cx) {
            self.page_down(a, w, cx);
        }
    }

    pub(super) fn smart_newline(&mut self, a: &Newline, w: &mut Window, cx: &mut Context<Self>) {
        if !self.quick_fix_accept(cx) && !self.accept_completion(cx) {
            self.newline(a, w, cx);
        }
    }

    /// Tab: the completion popup's item first, then a snippet session's
    /// next tabstop, then the snippet whose prefix ends at the caret
    /// (Fleet's `insert-snippet`), then the indent.
    pub(super) fn smart_tab(&mut self, a: &Tab, w: &mut Window, cx: &mut Context<Self>) {
        if !self.accept_completion(cx) && !self.snippet_step(true, cx) && !self.expand_prefix(cx) {
            self.tab(a, w, cx);
        }
    }

    /// Escape closes the completion popup first, then the others, then
    /// does what it always did.
    pub(super) fn smart_cancel(&mut self, a: &Cancel, w: &mut Window, cx: &mut Context<Self>) {
        // M9: the macro expansion goes first.
        if self.close_macro_expansion(cx) {
            return;
        }
        // M10: the quick fixes popup.
        if self.close_quick_fixes(cx) {
            return;
        }
        if self.smart.completion.take().is_some() {
            cx.notify();
            return;
        }
        if self.smart.signature.is_some() || self.smart.hover.is_some() {
            self.smart.signature = None;
            self.smart.hover = None;
            cx.notify();
            return;
        }
        if self.interline.is_some() {
            cx.emit(EditorEvent::CloseInterline);
            return;
        }
        // M10: a snippet session ends before the carets go back to one.
        if self.end_snippet(cx) {
            return;
        }
        self.cancel(a, w, cx);
    }

    fn complete_step(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(popup) = self.smart.completion.as_mut() else {
            return false;
        };
        if popup.filtered.is_empty() {
            return false;
        }
        let len = popup.filtered.len() as isize;
        let next = if delta.abs() == 1 {
            (popup.selected as isize + delta).rem_euclid(len)
        } else {
            (popup.selected as isize + delta).clamp(0, len - 1)
        };
        popup.selected = next as usize;
        popup.docs = None;
        popup.docs_for = None;
        if popup.docs_shown {
            self.request_docs(cx);
        }
        cx.notify();
        true
    }

    /// The selected completion goes in: its edit (or its text over the
    /// typed prefix) and its additional edits in one undo step, a snippet
    /// as plain text with its first tabstop selected.
    fn accept_completion(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(popup) = self.smart.completion.take() else {
            return false;
        };
        let Some(f) = popup.filtered.get(popup.selected) else {
            cx.notify();
            return true;
        };
        let candidate = popup.candidates[f.ix].clone();
        let item = &candidate.item;
        // M10: a snippet's choice goes to every occurrence of its tabstop.
        if item.data.as_ref().and_then(|d| d.as_str()) == Some(SNIPPET_CHOICE)
            && self.accept_snippet_choice(&item.label, cx)
        {
            cx.notify();
            return true;
        }
        let caret = self.caret(cx);
        let range = match &candidate.replace {
            Some(r) => self.adjust_range(r.clone(), popup.version, cx),
            None => {
                self.adjust_range(popup.start..popup.start, popup.version, cx)
                    .start..caret
            }
        };
        let range = range.start
            ..range
                .end
                .max(caret)
                .min(self.with_buffer(cx, |_, b| b.len_chars()));
        let raw = match &item.text_edit {
            Some(weep_lsp::lsp_types::CompletionTextEdit::Edit(e)) => e.new_text.clone(),
            Some(weep_lsp::lsp_types::CompletionTextEdit::InsertAndReplace(e)) => {
                e.new_text.clone()
            }
            None => item
                .insert_text
                .clone()
                .unwrap_or_else(|| item.label.clone()),
        };
        // M10: a snippet runs a session on its tabstops (`editor/snippet.rs`).
        let (text, select, expansion) =
            if item.insert_text_format == Some(InsertTextFormat::SNIPPET) {
                let own = item.data.as_ref().and_then(|d| d.as_str()) == Some(SNIPPET_DEF);
                let expansion = self.expand_completion_snippet(&raw, own, cx);
                (
                    expansion.text.clone(),
                    expansion.first_stop(),
                    Some(expansion),
                )
            } else {
                (raw, None, None)
            };
        let mut edits: Vec<(Range<usize>, String)> = vec![(range.clone(), text.clone())];
        // Chars inserted before the word by the additional edits move it.
        let mut shift: isize = 0;
        for change in &candidate.additional {
            let r = self.adjust_range(change.range.clone(), popup.version, cx);
            if r.end <= range.start {
                shift += change.text.chars().count() as isize - (r.end - r.start) as isize;
            }
            edits.push((r, change.text.clone()));
        }
        self.replace_ranges(edits, cx);
        let base = (range.start as isize + shift).max(0) as usize;
        if let Some(expansion) = expansion {
            if self.start_completion_snippet(base, expansion, cx) {
                self.after_move(cx);
                cx.emit(EditorEvent::Accepted {
                    command: item.command.clone(),
                });
                cx.notify();
                return true;
            }
        }
        let (s, e) = match select {
            Some(sel) => (base + sel.start, base + sel.end),
            None => {
                let end = base + text.chars().count();
                (end, end)
            }
        };
        self.go(cx, |c, b| c.select(b, s, e));
        self.after_move(cx);
        cx.emit(EditorEvent::Accepted {
            command: item.command.clone(),
        });
        cx.notify();
        true
    }

    // ---- typing and moving --------------------------------------------------------

    /// After a typed char: the open popup refilters (a trigger char asks
    /// again), else a word or trigger char schedules the auto popup
    /// (`completion.autoPopupDelay`); a signature trigger asks for the
    /// parameter info.
    pub(super) fn smart_typed(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.smart.on {
            // M10: without a server, a word typed brings the file's snippets
            // up after the same delay (an open popup refilters on the edit).
            let word = text.chars().last().is_some_and(is_word);
            if word
                && !self.read_only
                && self.smart.completion.is_none()
                && !self.snippet_defs(cx).is_empty()
            {
                self.schedule_auto_completion(cx);
            }
            return;
        }
        let Some(c) = text.chars().last() else { return };
        if self.smart.signature_triggers.contains(&c) {
            cx.emit(EditorEvent::SignatureHelp);
        }
        if self.smart.completion.is_some() {
            if self.smart.completion_triggers.contains(&c) {
                cx.emit(EditorEvent::Completion { explicit: false });
            } else if !is_word(c) {
                self.smart.completion = None;
                cx.notify();
            }
            return;
        }
        if is_word(c) || self.smart.completion_triggers.contains(&c) {
            self.schedule_auto_completion(cx);
        }
    }

    fn schedule_auto_completion(&mut self, cx: &mut Context<Self>) {
        self.smart.auto_epoch += 1;
        let epoch = self.smart.auto_epoch;
        let delay = cx
            .global::<AppSettings>()
            .settings
            .completion_auto_popup_delay_ms();
        self.smart.auto_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.auto_epoch == epoch && this.smart.completion.is_none() {
                    if this.smart.on {
                        cx.emit(EditorEvent::Completion { explicit: false });
                    } else {
                        this.show_snippet_completions(false, cx);
                    }
                }
            });
        }));
    }

    /// M10: Undo and Redo close the completion popup and drop an auto
    /// popup still waiting (Fleet's: Ctrl+Z on the typed prefix took it and
    /// the popup, `fixes/c4041.png`).
    pub(super) fn smart_after_history(&mut self) {
        self.smart.completion = None;
        self.smart.auto_epoch += 1;
    }

    pub(super) fn smart_after_edit(&mut self, cx: &mut Context<Self>) {
        self.smart.hover = None;
        self.smart.quick_fixes = None;
        // M9: the expansion was of the text before the edit.
        self.macro_expansion = None;
        if self.smart.completion.is_some() {
            self.refilter_completions(cx);
            let gone = self
                .smart
                .completion
                .as_ref()
                .is_some_and(|p| p.filtered.is_empty() && !p.is_incomplete);
            let incomplete = self
                .smart
                .completion
                .as_ref()
                .is_some_and(|p| p.is_incomplete);
            if gone {
                self.smart.completion = None;
            } else if incomplete {
                cx.emit(EditorEvent::Completion { explicit: false });
            }
        }
        if self.smart.signature.is_some() {
            cx.emit(EditorEvent::SignatureHelp);
        }
    }

    pub(super) fn smart_after_move(&mut self, cx: &mut Context<Self>) {
        self.smart.quick_fixes = None;
        if self.smart.hover.as_ref().is_some_and(|h| !h.from_mouse) {
            self.smart.hover = None;
        }
        if let Some(popup) = &self.smart.completion {
            let start = self
                .adjust_range(popup.start..popup.start, popup.version, cx)
                .start;
            let caret = self.caret(cx);
            let in_word = caret >= start
                && self.with_buffer(cx, |_, b| {
                    (start..caret).all(|i| b.char_at(i).is_some_and(is_word))
                });
            if !in_word {
                self.smart.completion = None;
            }
        }
        if self.smart.signature.is_some() {
            cx.emit(EditorEvent::SignatureHelp);
        }
    }

    /// Matches the typed prefix against the items (the Goto matcher), best
    /// first; the server's order breaks ties through `sortText`.
    fn refilter_completions(&mut self, cx: &mut Context<Self>) {
        // A selection (a snippet's choice) is replaced, so the prefix ends
        // where it starts.
        let caret = self.selection_range(cx).start.min(self.caret(cx));
        let Some(popup) = self.smart.completion.as_mut() else {
            return;
        };
        let buffer = &self.document.read(cx).buffer;
        // A place at the request's version, moved through the edits since.
        let edits = buffer.edits_since(popup.version);
        let adjust = |s: usize| edits.iter().flatten().fold(s, |s, e| e.adjust(s));
        let start = adjust(popup.start);
        let prefix: String = buffer.slice(start.min(caret)..caret);
        let mut filtered: Vec<Filtered> = popup
            .candidates
            .iter()
            .enumerate()
            .filter_map(|(ix, c)| {
                let text = c.item.filter_text.as_deref().unwrap_or(&c.item.label);
                // Each item is matched against the text its own edit
                // replaces: servers answering together may start them at
                // different places (Astro's: Emmet's `{title.}` from the
                // brace, TypeScript's `charAt` after the dot).
                let own = c.replace.as_ref().map(|r| adjust(r.start));
                let own_prefix;
                let prefix = match own {
                    Some(own) if own != start && own <= caret => {
                        own_prefix = buffer.slice(own..caret);
                        &own_prefix
                    }
                    _ => &prefix,
                };
                let m = fuzzy_match(prefix, text)?;
                let positions = if text == c.item.label {
                    m.positions
                } else {
                    Vec::new()
                };
                Some(Filtered {
                    ix,
                    score: m.score,
                    positions,
                })
            })
            .collect();
        let candidates = &popup.candidates;
        filtered.sort_by(|a, b| {
            let ca = &candidates[a.ix].item;
            let cb = &candidates[b.ix].item;
            b.score
                .cmp(&a.score)
                .then_with(|| {
                    cb.preselect
                        .unwrap_or(false)
                        .cmp(&ca.preselect.unwrap_or(false))
                })
                .then_with(|| {
                    ca.sort_text
                        .as_deref()
                        .unwrap_or(&ca.label)
                        .cmp(cb.sort_text.as_deref().unwrap_or(&cb.label))
                })
        });
        popup.filtered = filtered;
        popup.selected = 0;
        popup.scroll_top = 0;
        popup.followed = None;
        popup.wheel = 0.;
        popup.tui_scroll.reset();
        popup.docs = None;
        popup.docs_for = None;
        if popup.docs_shown {
            self.request_docs(cx);
        }
    }

    fn request_docs(&mut self, cx: &mut Context<Self>) {
        if let Some(popup) = &self.smart.completion {
            if let Some(f) = popup.filtered.get(popup.selected) {
                if popup.docs_for != Some(f.ix) {
                    cx.emit(EditorEvent::ResolveCompletion(f.ix));
                }
            }
        }
    }

    /// The pointer rests on a char: after `editor.hoverTooltipDelayMs` the
    /// documentation there is asked for (when no problem claims the spot).
    pub(super) fn smart_track_pointer(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.smart.on || !self.options.problem_tooltip {
            return;
        }
        let offset = self.offset_at_point(position, cx);
        if offset == self.smart.pointer_offset {
            return;
        }
        self.smart.pointer_offset = offset;
        self.smart.pointer_epoch += 1;
        self.smart.pointer_task = None;
        // A mouse popup stays while the pointer is within its symbol.
        if let Some(h) = &self.smart.hover {
            let inside = h.from_mouse
                && offset.is_some_and(|o| {
                    h.range.as_ref().is_some_and(|r| r.contains(&o)) || o == h.anchor
                });
            if h.from_mouse && !inside {
                self.smart.hover = None;
                cx.notify();
            }
        }
        let Some(offset) = offset else { return };
        let epoch = self.smart.pointer_epoch;
        let delay = cx
            .global::<AppSettings>()
            .settings
            .editor_hover_tooltip_delay_ms();
        self.smart.pointer_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.pointer_epoch == epoch
                    && this.smart.completion.is_none()
                    && this.smart.quick_fixes.is_none()
                {
                    cx.emit(EditorEvent::Hover {
                        offset,
                        mouse: true,
                    });
                }
            });
        }));
    }

    /// The char under a window position, from the row and a monospace
    /// column (an estimate on a wrapped row), `None` outside the text.
    pub(super) fn offset_at_point(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let bounds = self.last_bounds;
        if !bounds.contains(&position) {
            return None;
        }
        let y = position.y - bounds.origin.y + self.scroll_y;
        let d = self.map.row_at(y);
        if self.map.is_gap(d) {
            return None;
        }
        let (row, seg) = self.map.at(d);
        if seg > 0 {
            return None;
        }
        let x = position.x - bounds.origin.x - self.text_offset() - px(self.tm.gutter_width)
            + self.scroll_x;
        if x < px(0.) {
            return None;
        }
        let col = self.column_under(row, x)?;
        let doc = self.document.read(cx);
        if row >= doc.buffer.line_count() {
            return None;
        }
        let line_len = doc.buffer.line(row).chars().count();
        if col >= line_len {
            return None;
        }
        Some(doc.buffer.line_to_char(row) + col)
    }

    /// The status bar's symbol crumb (`editor.showNavBar`): Fleet appends
    /// one name after the path, with or without a server, that of the
    /// innermost symbol around the caret, and none where that symbol has
    /// no name to give (`weep_syntax::crumb_at`; seen per construct,
    /// `docs/fleet-probe.md`, "The crumbs' rule").
    pub fn nav_chain(&mut self, cx: &mut App) -> Vec<String> {
        let offset = self.caret(cx);
        self.document
            .update(cx, |doc, _| doc.crumb(offset))
            .into_iter()
            .collect()
    }

    // ---- geometry ----------------------------------------------------------------

    /// A char's cell, relative to the editor element's origin, or with
    /// `caret` the caret's before it (inlay hints may be between the two).
    pub(super) fn char_bounds(
        &mut self,
        offset: usize,
        caret: bool,
        window: &mut Window,
        cx: &App,
    ) -> Bounds<Pixels> {
        self.sync_map(cx);
        let doc = self.document.read(cx);
        let offset = offset.min(doc.buffer.len_chars());
        let at = doc.buffer.offset_to_point(offset);
        let theme = cx.global::<Theme>();
        let (line, col) = self.map.display_line_at(&doc.buffer, at);
        let shaped =
            shape_display_line(&line, &[], theme, self.tm.font_size, &self.options, window);
        let byte = if caret {
            line.display_byte_for_char(col)
        } else {
            line.display_range(col, col).start
        };
        let x = shaped.x_for_index(byte);
        let lh = self.line_height();
        let d = self.map.display_row(at.row, at.column);
        Bounds::new(
            point(
                self.text_offset() + px(self.tm.gutter_width) + x - self.scroll_x,
                self.map.top(d) - self.scroll_y,
            ),
            size(self.space_px, lh),
        )
    }

    /// The problem whose card is expanded, as the widget decides it.
    fn expanded_problem(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        if !self.problems_open {
            return None;
        }
        let problems = self.problems(cx);
        let head = self.with_buffer(cx, |c, _| c.selection.head);
        let at_caret = problems
            .iter()
            .position(|p| p.range.start <= head && head <= p.range.end.max(p.range.start + 1));
        at_caret.or(self.problem_expanded.filter(|ix| *ix < problems.len()))
    }

    // ---- rendering ---------------------------------------------------------------

    pub(super) fn render_smart(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        // M10: a snippet's choices use the completion popup with no server.
        if !self.smart.on && self.smart.completion.is_none() {
            return out;
        }
        // The expanded problem's fixes are fetched once per problem, and
        // again when the problem at its index is another one; M10: the
        // hovered problem's too, for its card's links.
        let expanded = self.expanded_problem(cx);
        let problems = self.problems(cx);
        let mut wanted: Vec<FixKey> = expanded
            .and_then(|ix| FixKey::of(&problems, ix))
            .into_iter()
            .collect();
        if self.problem_tooltip_shown {
            if let Some(key) = self
                .problem_hovered
                .and_then(|ix| FixKey::of(&problems, ix))
            {
                if !wanted.contains(&key) {
                    wanted.push(key);
                }
            }
        }
        if self.smart.on {
            for key in self.smart.fixes.want(wanted) {
                cx.emit(EditorEvent::ProblemFixes(key.index));
            }
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let bounds = self.last_bounds;
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            let cell = crate::skin::Cell::current(cx);
            if self
                .smart
                .completion
                .as_ref()
                .is_some_and(|p| !p.filtered.is_empty())
            {
                out.extend(self.render_completion_tui(&theme, m, bounds, cell, window, cx));
            }
            if self.smart.signature.is_some() {
                out.extend(self.render_signature_tui(&theme, m, bounds, cell, window, cx));
            }
            if self.smart.hover.is_some() && !self.problem_card_shown() {
                out.extend(self.render_hover_tui(&theme, m, bounds, cell, window, cx));
            }
            if self.smart.quick_fixes.is_some() {
                out.extend(self.render_quick_fixes_tui(&theme, m, bounds, cell, window, cx));
            }
            return out;
        }
        let lh = self.line_height();
        if let Some(popup) = &self.smart.completion {
            if !popup.filtered.is_empty() {
                out.extend(self.render_completion(&theme, &m, bounds, lh, window, cx));
            }
        }
        if self.smart.signature.is_some() {
            out.extend(self.render_signature(&theme, &m, bounds, lh, window, cx));
        }
        // M10: over a problem the documentation is in the problem's card.
        if self.smart.hover.is_some() && !self.problem_card_shown() {
            out.extend(self.render_hover(&theme, &m, bounds, lh, window, cx));
        }
        if self.smart.quick_fixes.is_some() {
            out.extend(self.render_quick_fixes(&theme, &m, bounds, lh, window, cx));
        }
        out
    }

    /// Whether the pointer's problem card is up (the documentation on hover
    /// goes into it, M10).
    fn problem_card_shown(&self) -> bool {
        self.problem_tooltip_shown
            && self.problem_hovered.is_some()
            && self.smart.hover.as_ref().is_some_and(|h| h.from_mouse)
    }

    /// A popup frame in `popup.*` colours at an element-relative position.
    pub(super) fn frame(theme: &Theme, m: &Metrics, at: Point<Pixels>) -> gpui::Div {
        div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .occlude()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .text_color(theme.popup_text)
            .rounded(px(m.popup_radius))
            .border_1()
            .border_color(theme.popup_border)
            .bg(theme.popup_bg)
            .shadow(vec![BoxShadow {
                color: theme.shadow_medium,
                offset: point(px(0.), px(m.popup_shadow_offset_y)),
                blur_radius: px(m.popup_shadow_blur),
                spread_radius: px(0.),
                inset: false,
            }])
    }

    /// Above the anchor's row when there is room, else under it.
    pub(super) fn place_above(
        anchor: Bounds<Pixels>,
        height: Pixels,
        element: Bounds<Pixels>,
        lh: Pixels,
        gap: Pixels,
    ) -> Pixels {
        let above = anchor.origin.y - gap - height;
        if above >= px(0.) {
            above
        } else {
            (anchor.origin.y + lh + gap).min((element.size.height - height).max(px(0.)))
        }
    }

    fn render_completion(
        &mut self,
        theme: &Theme,
        m: &Metrics,
        bounds: Bounds<Pixels>,
        lh: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let start = {
            let p = self.smart.completion.as_ref().expect("open");
            self.adjust_range(p.start..p.start, p.version, cx).start
        };
        let anchor = self.char_bounds(start, true, window, cx);
        let font_size = self.tm.font_size;
        let popup = self.smart.completion.as_mut().expect("open");
        let max_rows = m.completion_max_rows as usize;
        let total = popup.filtered.len();
        popup.scroll_top = completion_top(
            popup.scroll_top,
            (popup.followed != Some(popup.selected)).then_some(popup.selected),
            total,
            max_rows,
        );
        popup.followed = Some(popup.selected);
        let scroll_top = popup.scroll_top;
        let shown = total.min(max_rows);
        let height = px(shown as f32 * m.completion_row + 2. * m.completion_pad);
        let width = px(m.completion_width).min(bounds.size.width);
        let gap = px(m.completion_gap_y);
        let mut y = anchor.origin.y + lh + gap;
        if y + height > bounds.size.height && anchor.origin.y - gap - height >= px(0.) {
            y = anchor.origin.y - gap - height;
        }
        // The labels line up with the completed word; the frame starts the
        // disc column before it.
        let mut x = (anchor.origin.x - px(m.completion_label_x))
            .min(bounds.size.width - width)
            .max(px(0.));
        // The documentation pane sits beside the popup on the right, else on
        // the left; when neither side has room, the popup moves left.
        let docs_width = px(m.completion_docs_width);
        let docs_gap = px(m.completion_docs_gap);
        let docs_x = if !popup.docs_shown {
            None
        } else if x + width + docs_gap + docs_width <= bounds.size.width {
            Some(x + width + docs_gap)
        } else if x - docs_gap - docs_width >= px(0.) {
            Some(x - docs_gap - docs_width)
        } else {
            x = (bounds.size.width - width - docs_gap - docs_width).max(px(0.));
            Some(x + width + docs_gap)
        };
        let selected = popup.selected;
        let disc_box = m.completion_label_x - m.completion_pad - m.completion_icon_x;
        let rows: Vec<AnyElement> = popup
            .filtered
            .iter()
            .enumerate()
            .skip(popup.scroll_top)
            .take(max_rows)
            .map(|(row_ix, f)| {
                let item = &popup.candidates[f.ix].item;
                let is_selected = row_ix == selected;
                let label_detail = item.label_details.as_ref().and_then(|d| d.detail.clone());
                let description = item
                    .label_details
                    .as_ref()
                    .and_then(|d| d.description.clone())
                    .or_else(|| item.detail.clone());
                let label_chars: Vec<char> = item.label.chars().collect();
                let mut runs: Vec<(String, bool)> = Vec::new();
                for (i, c) in label_chars.iter().enumerate() {
                    let matched = f.positions.contains(&i);
                    match runs.last_mut() {
                        Some((text, m)) if *m == matched => text.push(*c),
                        _ => runs.push((c.to_string(), matched)),
                    }
                }
                let text_color = if is_selected {
                    theme.list_text_focused
                } else {
                    theme.list_text
                };
                let deprecated = item.deprecated.unwrap_or(false)
                    || item.tags.as_ref().is_some_and(|t| {
                        t.contains(&weep_lsp::lsp_types::CompletionItemTag::DEPRECATED)
                    });
                let disc = kind_disc(item.kind);
                let swatch = colour_of(item).map(crate::theme::to_hsla);
                div()
                    .id(ElementId::NamedInteger(
                        "completion-row".into(),
                        row_ix as u64,
                    ))
                    .h(px(m.completion_row))
                    .w_full()
                    .flex()
                    .items_center()
                    .pl(px(m.completion_icon_x))
                    .pr(px(m.completion_pad_right))
                    .rounded(px(m.popup_row_radius))
                    .cursor_pointer()
                    .font_family(theme.mono_font.clone())
                    .text_size(px(font_size))
                    .when(is_selected, |d| d.bg(theme.list_bg_focused))
                    .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = this.smart.completion.as_mut() {
                            p.selected = row_ix;
                        }
                        this.accept_completion(cx);
                    }))
                    .child(
                        div()
                            .w(px(disc_box))
                            .h(px(m.completion_icon))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .children(disc.map(|letter| {
                                div()
                                    .size(px(m.completion_icon))
                                    .line_height(px(m.completion_icon))
                                    .rounded_full()
                                    .bg(theme.icon_red)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_family(theme.ui_font.clone())
                                    .text_size(px(m.completion_icon * 0.7))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_bright)
                                    .child(letter)
                            }))
                            .children(swatch.map(|colour| {
                                div()
                                    .size(px(m.completion_icon))
                                    .rounded(px(m.popup_row_radius))
                                    .border_1()
                                    .border_color(theme.text_tertiary)
                                    .bg(colour)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(text_color)
                            .when(deprecated, |d| d.line_through())
                            .children(runs.into_iter().map(|(text, matched)| {
                                div()
                                    .when(matched, |d| {
                                        d.text_color(theme.completion_match_text)
                                            .bg(theme.completion_match_bg)
                                    })
                                    .child(SharedString::from(text))
                            }))
                            .children(label_detail.map(|d| {
                                div()
                                    .text_color(theme.list_text_secondary)
                                    .child(SharedString::from(d))
                            }))
                            .children(description.map(|d| {
                                div()
                                    .ml(px(m.completion_detail_gap))
                                    .overflow_hidden()
                                    .text_color(theme.list_text_secondary)
                                    .child(crate::label::fitted(d))
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        // More items than rows: the wheel scrolls them and the popup's bar
        // shows where, both by whole rows.
        let row = m.completion_row;
        let wheel = cx.listener(move |this, e: &gpui::ScrollEvent, _, cx| {
            cx.stop_propagation();
            let Some(p) = this.smart.completion.as_mut() else {
                return;
            };
            p.wheel -= f32::from(e.delta.pixel_delta(px(row)).y);
            let rows = (p.wheel / row).trunc();
            p.wheel -= rows * row;
            let top = p.scroll_top.saturating_add_signed(rows as isize);
            p.scroll_top = completion_top(top, None, p.filtered.len(), max_rows);
            cx.notify();
        });
        let editor = cx.entity();
        let source = crate::scrollbar::Source::Values {
            extent: shown as f32 * row,
            content: total as f32 * row,
            scroll: scroll_top as f32 * row,
            set: std::rc::Rc::new(move |scroll, _, cx| {
                editor.update(cx, |this, cx| {
                    if let Some(p) = this.smart.completion.as_mut() {
                        let top = (scroll / row).round().max(0.) as usize;
                        p.scroll_top = completion_top(top, None, p.filtered.len(), max_rows);
                        cx.notify();
                    }
                })
            }),
        };
        let bar = crate::scrollbar::bar(
            "completion-scrollbar",
            source,
            gpui::Axis::Vertical,
            m.popup_scrollbar_thumb,
            false,
            theme,
            m,
            window,
            cx,
        )
        .absolute()
        .top(px(m.completion_pad))
        .bottom(px(m.completion_pad))
        .right_0()
        .w(px(crate::scrollbar::zone(m.popup_scrollbar_thumb, m)));
        let mut out = vec![Self::frame(theme, m, point(x, y))
            .w(width)
            .h(height)
            .p(px(m.completion_pad))
            .flex()
            .flex_col()
            .on_scroll(wheel)
            .children(rows)
            .child(bar)
            .into_any_element()];
        if let (Some(docs_x), Some(docs)) = (docs_x, popup.docs.clone()) {
            // "No documentation" is Fleet's wording for an item without any.
            let lines = if docs.is_empty() {
                vec![Line {
                    text: "No documentation".into(),
                    code: false,
                    separator: false,
                }]
            } else {
                docs
            };
            let docs_y = y.min((bounds.size.height - px(m.smart_popup_max_height)).max(px(0.)));
            out.push(
                Self::frame(theme, m, point(docs_x, docs_y))
                    .w(docs_width)
                    .max_h(px(m.smart_popup_max_height))
                    .overflow_hidden()
                    .px(px(m.smart_popup_pad_x))
                    .py(px(m.smart_popup_pad_y))
                    .flex()
                    .flex_col()
                    .children(Self::markup_lines(&lines, theme, m))
                    .into_any_element(),
            );
        }
        out
    }

    /// Markdown lines as elements: code in the editor face, a rule as a
    /// separator, prose wrapped.
    pub(super) fn markup_lines(lines: &[Line], theme: &Theme, m: &Metrics) -> Vec<AnyElement> {
        lines
            .iter()
            .map(|line| {
                if line.separator {
                    div()
                        .h(px(1.))
                        .my(px(m.smart_popup_pad_y / 2.))
                        .bg(theme.popup_separator)
                        .into_any_element()
                } else if line.code {
                    div()
                        .font_family(theme.mono_font.clone())
                        .line_height(px(m.smart_popup_line))
                        .whitespace_nowrap()
                        .child(SharedString::from(if line.text.is_empty() {
                            " ".to_string()
                        } else {
                            line.text.clone()
                        }))
                        .into_any_element()
                } else {
                    div()
                        .line_height(px(m.smart_popup_line))
                        .child(SharedString::from(if line.text.is_empty() {
                            " ".to_string()
                        } else {
                            line.text.clone()
                        }))
                        .into_any_element()
                }
            })
            .collect()
    }

    /// The parameter info card: a "Documentation Ctrl+Shift+I" strip in
    /// `popup.footer.background` over one row per signature, its bottom on
    /// the caret's row (thirteenth pass).
    fn render_signature(
        &mut self,
        theme: &Theme,
        m: &Metrics,
        bounds: Bounds<Pixels>,
        lh: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let caret = self.caret(cx);
        let anchor = self.char_bounds(caret, true, window, cx);
        let font_size = self.tm.font_size;
        let chord = crate::keymap::hint_for(cx, "show-documentation");
        let help = &self.smart.signature.as_ref().expect("open").help;
        let active_sig = help.active_signature.unwrap_or(0) as usize;
        let rows: Vec<AnyElement> = help
            .signatures
            .iter()
            .enumerate()
            .map(|(ix, sig)| {
                let is_active = ix == active_sig;
                let active_param = sig
                    .active_parameter
                    .or(help.active_parameter)
                    .map(|p| p as usize);
                let label_chars: Vec<char> = sig.label.chars().collect();
                let range = active_param
                    .and_then(|p| sig.parameters.as_ref()?.get(p).cloned())
                    .and_then(|param| match param.label {
                        weep_lsp::lsp_types::ParameterLabel::Simple(s) => {
                            let s_chars: Vec<char> = s.chars().collect();
                            label_chars
                                .windows(s_chars.len().max(1))
                                .position(|w| w == s_chars.as_slice())
                                .map(|start| start..start + s_chars.len())
                        }
                        weep_lsp::lsp_types::ParameterLabel::LabelOffsets([s, e]) => {
                            let to_char = |u: u32| {
                                let mut units = 0u32;
                                for (i, c) in label_chars.iter().enumerate() {
                                    if units >= u {
                                        return i;
                                    }
                                    units += c.len_utf16() as u32;
                                }
                                label_chars.len()
                            };
                            Some(to_char(s)..to_char(e))
                        }
                    })
                    .filter(|r| is_active && r.start < r.end && r.end <= label_chars.len());
                let (before, inside, after) = match &range {
                    Some(r) => (
                        label_chars[..r.start].iter().collect::<String>(),
                        label_chars[r.clone()].iter().collect::<String>(),
                        label_chars[r.end..].iter().collect::<String>(),
                    ),
                    None => (sig.label.clone(), String::new(), String::new()),
                };
                div()
                    .h(px(m.signature_row))
                    .flex()
                    .items_center()
                    .px(px(m.smart_popup_pad_x))
                    .font_family(theme.mono_font.clone())
                    .text_size(px(font_size))
                    .whitespace_nowrap()
                    .text_color(if is_active {
                        theme.popup_text
                    } else {
                        theme.text_secondary
                    })
                    .child(SharedString::from(before))
                    .when(!inside.is_empty(), |d| {
                        d.child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.parameter_info_match_text)
                                .child(SharedString::from(inside)),
                        )
                    })
                    .child(SharedString::from(after))
                    .into_any_element()
            })
            .collect();
        let header = div()
            .h(px(m.signature_header))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(m.problems_hint_chord_gap))
            .px(px(m.smart_popup_pad_x))
            .bg(theme.popup_footer_bg)
            .text_color(theme.text_secondary)
            .whitespace_nowrap()
            .child("Documentation")
            .children(chord.map(|c| div().text_color(theme.popup_text).child(c)));
        let height = px(m.signature_header + rows.len() as f32 * m.signature_row + 2.);
        let y = Self::place_above(anchor, height, bounds, lh, px(0.));
        let x = anchor.origin.x.max(px(0.));
        vec![Self::frame(theme, m, point(x, y))
            .max_w(px(m.smart_popup_max_width).min(bounds.size.width - x))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .children(rows)
            .into_any_element()]
    }

    fn render_hover(
        &mut self,
        theme: &Theme,
        m: &Metrics,
        bounds: Bounds<Pixels>,
        lh: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (anchor_offset, at_caret, lines) = {
            let h = self.smart.hover.as_ref().expect("open");
            (h.anchor, !h.from_mouse, h.lines.clone())
        };
        let anchor = self.char_bounds(anchor_offset, at_caret, window, cx);
        let shown = lines.len().min(
            ((m.smart_popup_max_height - 2. * m.smart_popup_pad_y) / m.smart_popup_line) as usize,
        );
        let height = px(shown as f32 * m.smart_popup_line + 2. * m.smart_popup_pad_y + 2.);
        let y = Self::place_above(anchor, height, bounds, lh, px(m.completion_gap_y));
        let x = anchor.origin.x.max(px(0.));
        vec![Self::frame(theme, m, point(x, y))
            .max_w(px(m.smart_popup_max_width).min(bounds.size.width - x))
            .max_h(px(m.smart_popup_max_height))
            .overflow_hidden()
            .px(px(m.smart_popup_pad_x))
            .py(px(m.smart_popup_pad_y))
            .flex()
            .flex_col()
            .children(Self::markup_lines(&lines, theme, m))
            .into_any_element()]
    }
}

/// The completion list's first shown row: `top` kept inside the list, and
/// moved just far enough to show `follow`, the selection when it has moved.
pub(crate) fn completion_top(
    top: usize,
    follow: Option<usize>,
    total: usize,
    max_rows: usize,
) -> usize {
    let mut top = top.min(total.saturating_sub(max_rows));
    if let Some(selected) = follow {
        if selected < top {
            top = selected;
        } else if selected >= top + max_rows {
            top = selected + 1 - max_rows;
        }
    }
    top
}

// ---- the tui skin ------------------------------------------------------------------

/// A completion's one-cell mark (`docs/tui-skin.md`): `ƒ` callables, `◇`
/// types, `▪` fields and values, `·` the rest.
fn kind_glyph(kind: Option<CompletionItemKind>, theme: &Theme) -> (&'static str, Hsla) {
    match kind {
        Some(CompletionItemKind::FUNCTION)
        | Some(CompletionItemKind::METHOD)
        | Some(CompletionItemKind::CONSTRUCTOR) => ("ƒ", theme.icon_red),
        Some(CompletionItemKind::STRUCT)
        | Some(CompletionItemKind::CLASS)
        | Some(CompletionItemKind::ENUM)
        | Some(CompletionItemKind::INTERFACE)
        | Some(CompletionItemKind::TYPE_PARAMETER)
        | Some(CompletionItemKind::MODULE) => ("◇", theme.icon_blue),
        Some(CompletionItemKind::FIELD)
        | Some(CompletionItemKind::PROPERTY)
        | Some(CompletionItemKind::VARIABLE)
        | Some(CompletionItemKind::CONSTANT)
        | Some(CompletionItemKind::ENUM_MEMBER) => ("▪", theme.icon_green),
        _ => ("·", theme.text_tertiary),
    }
}

/// A documentation line on the grid: a rule joining the frame, or text.
enum DocLine {
    Rule,
    Text(String, bool),
}

/// Markdown lines as whole rows of `cols` cells: prose wrapped, code cut
/// with `…`, a separator as a rule; no rule first or last, no two in a row.
fn doc_lines(lines: &[Line], cols: usize) -> Vec<DocLine> {
    let mut out: Vec<DocLine> = Vec::new();
    for line in lines {
        if line.separator {
            if !out.is_empty() && !matches!(out.last(), Some(DocLine::Rule)) {
                out.push(DocLine::Rule);
            }
        } else if line.code {
            out.push(DocLine::Text(crate::skin::fit_text(&line.text, cols), true));
        } else {
            out.extend(
                crate::skin::wrap(&line.text, cols)
                    .into_iter()
                    .map(|l| DocLine::Text(l, false)),
            );
        }
    }
    while matches!(out.last(), Some(DocLine::Rule)) {
        out.pop();
    }
    if out.is_empty() {
        out.push(DocLine::Text(String::new(), false));
    }
    out
}

/// A box of documentation: `cols` wide, as many rows as the lines take up
/// to `max_rows` in all, separators as rules joining the frame. Returns
/// the box, its rows and its rules.
fn doc_box(
    lines: &[Line],
    cols: usize,
    max_rows: usize,
    theme: &Theme,
    cell: crate::skin::Cell,
    m: Metrics,
) -> (gpui::Div, usize, Vec<usize>) {
    let inner = cols.saturating_sub(4).max(1);
    let mut doc = doc_lines(lines, inner);
    doc.truncate(max_rows.saturating_sub(2).max(1));
    while matches!(doc.last(), Some(DocLine::Rule)) {
        doc.pop();
    }
    let rows = doc.len() + 2;
    let rules: Vec<usize> = doc
        .iter()
        .enumerate()
        .filter(|(_, l)| matches!(l, DocLine::Rule))
        .map(|(i, _)| i + 1)
        .collect();
    let body = div()
        .flex()
        .flex_col()
        .children(doc.into_iter().map(|line| {
            match line {
                DocLine::Rule => div().h(px(cell.h)).flex_shrink_0(),
                DocLine::Text(text, code) => div()
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .pl(cell.cols(1))
                    .whitespace_nowrap()
                    .text_color(if code {
                        theme.editor_text
                    } else {
                        theme.popup_text
                    })
                    .child(SharedString::from(text)),
            }
        }))
        .into_any_element();
    (
        crate::skin::boxed(
            cell,
            cols,
            rows,
            Vec::new(),
            rules.clone(),
            body,
            theme.popup_bg,
            theme.popup_border,
            theme,
            m,
        ),
        rows,
        rules,
    )
}

impl EditorView {
    /// Completion in the tui skin: a box whose top edge is the row under
    /// the caret's (above it when there's no room), the labels in the
    /// completed word's column; the documentation box beside it shares its
    /// frame column.
    fn render_completion_tui(
        &mut self,
        theme: &Theme,
        m: Metrics,
        bounds: Bounds<Pixels>,
        cell: crate::skin::Cell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        use crate::list_popup::{tui_row, tui_scrollbar, TuiRow};
        let start = {
            let p = self.smart.completion.as_ref().expect("open");
            self.adjust_range(p.start..p.start, p.version, cx).start
        };
        let anchor = self.char_bounds(start, true, window, cx);
        let all_cols = crate::skin::Cell::fit(bounds.size.width, cell.w);
        let all_rows = crate::skin::Cell::fit(bounds.size.height, cell.h);
        let popup = self.smart.completion.as_mut().expect("open");
        let max_rows = (m.completion_max_rows as usize).max(1);
        let shown = popup.filtered.len().min(max_rows);
        let total = popup.filtered.len();
        // Whole rows: the selection is revealed when it moves, and the wheel
        // turns the list by rows without moving it.
        popup.tui_scroll.follow(popup.selected, total, shown);
        let top = popup.tui_scroll.top;
        let selected = popup.selected;
        // Wide enough for the widest row shown, within Fleet's width.
        let rows_data: Vec<(TuiRow, usize)> = popup
            .filtered
            .iter()
            .enumerate()
            .skip(top)
            .take(max_rows)
            .map(|(row_ix, f)| {
                let item = &popup.candidates[f.ix].item;
                let label_detail = item
                    .label_details
                    .as_ref()
                    .and_then(|d| d.detail.clone())
                    .unwrap_or_default();
                let description = item
                    .label_details
                    .as_ref()
                    .and_then(|d| d.description.clone())
                    .or_else(|| item.detail.clone());
                let title = format!("{}{label_detail}", item.label);
                let offsets: Vec<usize> = item.label.char_indices().map(|(b, _)| b).collect();
                let highlights = f
                    .positions
                    .iter()
                    .filter_map(|p| {
                        let b = *offsets.get(*p)?;
                        let c = item.label[b..].chars().next()?;
                        Some(b..b + c.len_utf8())
                    })
                    .collect();
                let mut row = TuiRow::text(title);
                row.glyph = Some(match colour_of(item) {
                    Some(colour) => ("■", crate::theme::to_hsla(colour)),
                    None => kind_glyph(item.kind, theme),
                });
                row.highlights = highlights;
                row.right = description.map(|d| d.lines().next().unwrap_or("").to_string().into());
                (row, row_ix)
            })
            .collect();
        let want = rows_data
            .iter()
            .map(|(r, _)| {
                5 + crate::skin::Cell::text_cols(&r.title)
                    + r.right
                        .as_ref()
                        .map_or(0, |d| 2 + crate::skin::Cell::text_cols(d))
            })
            .max()
            .unwrap_or(10);
        let cap = ((m.completion_width / cell.w).round() as usize).max(24);
        let cols = (want + 2).clamp(20, cap).min(all_cols.max(4));
        let rows = shown + 2;
        // The labels sit in the word's column: the frame, a margin, the
        // glyph and a space come before them.
        let fit_x =
            |x: Pixels, cols: usize| x.min(cell.cols(all_cols.saturating_sub(cols))).max(px(0.));
        let mut x = fit_x(anchor.origin.x - cell.cols(4), cols);
        let mut y = anchor.origin.y + px(cell.h);
        if y + cell.rows(rows) > bounds.size.height && anchor.origin.y >= cell.rows(rows) {
            y = anchor.origin.y - cell.rows(rows);
        }
        let docs_cols = ((m.completion_docs_width / cell.w).round() as usize).max(20);
        let docs_x = if !popup.docs_shown {
            None
        } else if x + cell.cols(cols + docs_cols - 1) <= cell.cols(all_cols) {
            Some(x + cell.cols(cols - 1))
        } else if x >= cell.cols(docs_cols - 1) {
            Some(x - cell.cols(docs_cols - 1))
        } else {
            x = fit_x(
                cell.cols(all_cols.saturating_sub(cols + docs_cols - 1)),
                cols,
            );
            Some(x + cell.cols(cols - 1))
        };
        let docs = popup.docs.clone();
        let rows_el: Vec<AnyElement> = rows_data
            .into_iter()
            .map(|(row, row_ix)| {
                tui_row(
                    ElementId::NamedInteger("completion-row".into(), row_ix as u64),
                    row,
                    cols - 2,
                    row_ix == selected,
                    cell,
                    theme,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(p) = this.smart.completion.as_mut() {
                        p.selected = row_ix;
                    }
                    this.accept_completion(cx);
                }))
                .into_any_element()
            })
            .collect();
        let body = div()
            .id("completion-rows")
            .size_full()
            .flex()
            .flex_col()
            .on_scroll(cx.listener(move |this, e, _, cx| {
                cx.stop_propagation();
                if let Some(p) = this.smart.completion.as_mut() {
                    if p.tui_scroll.wheel(e, cell, total, shown) {
                        cx.notify();
                    }
                }
            }))
            .children(rows_el)
            .into_any_element();
        let completion = div()
            .absolute()
            .left(x)
            .top(y)
            .occlude()
            .child(
                crate::skin::boxed(
                    cell,
                    cols,
                    rows,
                    Vec::new(),
                    Vec::new(),
                    body,
                    theme.popup_bg,
                    theme.popup_border,
                    theme,
                    m,
                )
                .child(tui_scrollbar(
                    cell,
                    cols - 1,
                    1,
                    rows - 1,
                    top,
                    shown,
                    total,
                    theme,
                    m,
                )),
            )
            .into_any_element();
        let mut out = Vec::new();
        if let (Some(docs_x), Some(docs)) = (docs_x, docs) {
            let lines = if docs.is_empty() {
                vec![Line {
                    text: "No documentation".into(),
                    code: false,
                    separator: false,
                }]
            } else {
                docs
            };
            let max = ((m.smart_popup_max_height / cell.h).round() as usize)
                .min(all_rows)
                .max(3);
            let (docs_box, docs_rows, docs_rules) = doc_box(&lines, docs_cols, max, theme, cell, m);
            let docs_y = y
                .min(cell.rows(all_rows.saturating_sub(docs_rows)))
                .max(px(0.));
            // The documentation goes under the completion box, which keeps
            // its frame column (and the scroll bar on it) whole; the
            // documentation's corners and rules there are drawn again on its
            // side of the line, so its edges join that line (`┤`, `├`).
            out.push(
                div()
                    .absolute()
                    .left(docs_x)
                    .top(docs_y)
                    .occlude()
                    .child(docs_box)
                    .into_any_element(),
            );
            out.push(completion);
            let left = docs_x < x;
            let shared = if left { x } else { x + cell.cols(cols - 1) };
            let (top, bottom) = (y, y + cell.rows(rows));
            let color = theme.popup_border;
            out.push(
                gpui::canvas(
                    |_, _, _| (),
                    move |bounds: Bounds<Pixels>, _, window, _| {
                        let docs_origin = bounds.origin + point(docs_x, docs_y);
                        let half = px(cell.w / 2.);
                        let t = px(crate::skin::stroke(window, &m));
                        let line = bounds.origin.x + shared + half;
                        let (x0, x1) = if left {
                            (line - half, line - t)
                        } else {
                            (line + t, line + half)
                        };
                        let clip = Bounds::from_corners(
                            point(x0, bounds.origin.y + top),
                            point(x1, bounds.origin.y + bottom),
                        );
                        window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |w| {
                            crate::skin::paint_frame(
                                w,
                                docs_origin,
                                cell,
                                docs_cols,
                                docs_rows,
                                &docs_rules,
                                color,
                                &m,
                            );
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .into_any_element(),
            );
        } else {
            out.push(completion);
        }
        out
    }

    /// Parameter info in the tui skin: a box of one row per signature whose
    /// bottom edge is the row above the caret's, the current parameter bold
    /// in `parameterInfo.match.text`.
    fn render_signature_tui(
        &mut self,
        theme: &Theme,
        m: Metrics,
        bounds: Bounds<Pixels>,
        cell: crate::skin::Cell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let caret = self.caret(cx);
        let anchor = self.char_bounds(caret, true, window, cx);
        let all_cols = crate::skin::Cell::fit(bounds.size.width, cell.w);
        let help = &self.smart.signature.as_ref().expect("open").help;
        let active_sig = help.active_signature.unwrap_or(0) as usize;
        let mut widest = 0;
        let rows_el: Vec<AnyElement> = help
            .signatures
            .iter()
            .enumerate()
            .map(|(ix, sig)| {
                let is_active = ix == active_sig;
                let label: Vec<char> = sig.label.chars().collect();
                widest = widest.max(label.len());
                let active_param = sig
                    .active_parameter
                    .or(help.active_parameter)
                    .map(|p| p as usize);
                let range = active_param
                    .and_then(|p| sig.parameters.as_ref()?.get(p).cloned())
                    .and_then(|param| match param.label {
                        weep_lsp::lsp_types::ParameterLabel::Simple(s) => {
                            let s: Vec<char> = s.chars().collect();
                            label
                                .windows(s.len().max(1))
                                .position(|w| w == s.as_slice())
                                .map(|start| start..start + s.len())
                        }
                        weep_lsp::lsp_types::ParameterLabel::LabelOffsets([s, e]) => {
                            let to_char = |u: u32| {
                                let mut units = 0u32;
                                for (i, c) in label.iter().enumerate() {
                                    if units >= u {
                                        return i;
                                    }
                                    units += c.len_utf16() as u32;
                                }
                                label.len()
                            };
                            Some(to_char(s)..to_char(e))
                        }
                    })
                    .filter(|r| is_active && r.start < r.end && r.end <= label.len());
                let (before, inside, after): (String, String, String) = match &range {
                    Some(r) => (
                        label[..r.start].iter().collect(),
                        label[r.clone()].iter().collect(),
                        label[r.end..].iter().collect(),
                    ),
                    None => (sig.label.clone(), String::new(), String::new()),
                };
                div()
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .flex()
                    .pl(cell.cols(1))
                    .whitespace_nowrap()
                    .text_color(if is_active {
                        theme.popup_text
                    } else {
                        theme.text_secondary
                    })
                    .child(SharedString::from(before))
                    .when(!inside.is_empty(), |d| {
                        d.child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.parameter_info_match_text)
                                .child(SharedString::from(inside)),
                        )
                    })
                    .child(SharedString::from(after))
                    .into_any_element()
            })
            .collect();
        let rows = rows_el.len() + 2;
        let cols = (widest + 4).min(all_cols.max(4));
        let x = (anchor.origin.x - cell.cols(2))
            .min(cell.cols(all_cols.saturating_sub(cols)))
            .max(px(0.));
        let mut y = anchor.origin.y - cell.rows(rows);
        if y < px(0.) {
            y = anchor.origin.y + px(cell.h);
        }
        let body = div().flex().flex_col().children(rows_el).into_any_element();
        vec![div()
            .absolute()
            .left(x)
            .top(y)
            .occlude()
            .child(crate::skin::boxed(
                cell,
                cols,
                rows,
                Vec::new(),
                Vec::new(),
                body,
                theme.popup_bg,
                theme.popup_border,
                theme,
                m,
            ))
            .into_any_element()]
    }

    /// The documentation popup in the tui skin: a box over the symbol's
    /// row (under it when there's no room), the Markdown as plain lines.
    fn render_hover_tui(
        &mut self,
        theme: &Theme,
        m: Metrics,
        bounds: Bounds<Pixels>,
        cell: crate::skin::Cell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (anchor_offset, at_caret, lines) = {
            let h = self.smart.hover.as_ref().expect("open");
            (h.anchor, !h.from_mouse, h.lines.clone())
        };
        let anchor = self.char_bounds(anchor_offset, at_caret, window, cx);
        let all_cols = crate::skin::Cell::fit(bounds.size.width, cell.w);
        let all_rows = crate::skin::Cell::fit(bounds.size.height, cell.h);
        let cap = ((m.smart_popup_max_width / cell.w).round() as usize).max(20);
        let widest = lines
            .iter()
            .map(|l| crate::skin::Cell::text_cols(&l.text))
            .max()
            .unwrap_or(0);
        let cols = (widest + 4).clamp(12, cap).min(all_cols.max(4));
        let above = crate::skin::Cell::fit(anchor.origin.y, cell.h);
        let below = all_rows.saturating_sub(above + 1);
        let max = ((m.smart_popup_max_height / cell.h).round() as usize).max(3);
        let room = if above >= 3 { above } else { below };
        let (doc, rows, _) = doc_box(&lines, cols, max.min(room.max(3)), theme, cell, m);
        let x = (anchor.origin.x - cell.cols(2))
            .min(cell.cols(all_cols.saturating_sub(cols)))
            .max(px(0.));
        let y = if above >= rows {
            anchor.origin.y - cell.rows(rows)
        } else {
            anchor.origin.y + px(cell.h)
        };
        vec![div()
            .absolute()
            .left(x)
            .top(y)
            .occlude()
            .child(doc)
            .into_any_element()]
    }
}

fn p_label(c: &Candidate) -> String {
    c.item.label.clone()
}

#[cfg(test)]
mod nav_chain_tests {
    use weep_syntax::{symbol_chain, Language, SyntaxTree};
    use weep_text::Buffer;

    /// The crumbs with the caret on the first `caret` of `text`.
    fn chain(text: &str, caret: &str) -> String {
        // A CRLF is an LF in the buffer, whose text is what gets parsed.
        let buffer = Buffer::new(text);
        let text = &buffer.text();
        let tree = SyntaxTree::parse(Language::Rust, text).unwrap();
        let row = buffer.byte_to_row(text.find(caret).unwrap());
        let (folds, symbols) = (tree.folds(text), tree.symbols(text));
        symbol_chain(&folds, &symbols, row, |byte| buffer.byte_to_row(byte)).join(" > ")
    }

    #[test]
    fn a_row_is_one_the_editor_shows() {
        // Every character that ends a rope row and no tree-sitter row.
        for c in ["\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
            for (text, caret, names) in [
                ("^struct A;|struct B;|", "A", "A"),
                ("^struct A;|struct B;|", "B", "B"),
                ("struct A;^struct B;|", "B", "B"),
                ("fn aaa() {}^fn bbb() {}|", "bbb", "bbb"),
                ("mod m {|}^mod b {}|", "b {", "b"),
                // Without an LF there is no fold, and so no `m`.
                ("mod m {^fn a() {}^fn b() {}^}|", "a()", "a"),
                ("mod m {^fn a() {}^fn b() {}^}|", "b()", "b"),
                ("mod m {^ fn x() {}^}|", "x", "x"),
                ("mod a {}^mod b {| fn x() {}|}|", "x", "b > x"),
                ("/* \u{1F600} */^mod b {|^ fn x() {| 1;| }|}|", "1", "b > x"),
                ("^/*|^*/^struct A {|a: u8|}|", "a:", "A > a"),
            ] {
                for lf in ["\n", "\r\n"] {
                    // A CR before an LF is part of it, not a row of its own.
                    let text = text.replace('^', c).replace('|', lf);
                    if !text.contains("\r\r\n") {
                        assert_eq!(chain(&text, caret), names, "{text:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn fixes_belong_to_a_problem_not_to_its_index() {
        use super::FixKey;
        use crate::document::{Problem, Severity};
        use std::ops::Range;
        let problem = |range: Range<usize>, message: &str| Problem {
            range,
            message: message.into(),
            severity: Severity::Warning,
            unused: false,
            deprecated: false,
            diagnostic: None,
        };
        let before = [
            problem(10..14, "itoa is outdated"),
            problem(30..36, "semver is outdated"),
        ];
        // The first fixed: the second is now the first.
        let after = [problem(31..37, "semver is outdated")];
        assert_ne!(FixKey::of(&before, 0), FixKey::of(&after, 0));
        assert_eq!(FixKey::of(&before, 0), FixKey::of(&before, 0));
        // The same words elsewhere: its fixes' edits are for the old place.
        let moved = [problem(12..16, "itoa is outdated")];
        assert_ne!(FixKey::of(&before, 0), FixKey::of(&moved, 0));
        assert_eq!(FixKey::of(&after, 1), None);
    }

    fn problem(range: std::ops::Range<usize>, message: &str) -> crate::document::Problem {
        crate::document::Problem {
            range,
            message: message.into(),
            severity: crate::document::Severity::Warning,
            unused: false,
            deprecated: false,
            diagnostic: None,
        }
    }

    fn fix(server: usize, title: &str) -> super::Fix {
        use weep_lsp::lsp_types as lsp;
        super::Fix {
            server,
            asked: weep_lsp::stale::Versions::default().moment(),
            action: lsp::CodeActionOrCommand::Command(lsp::Command {
                title: title.into(),
                command: title.into(),
                arguments: None,
            }),
        }
    }

    fn title(fix: &super::Fix) -> &str {
        match &fix.action {
            weep_lsp::lsp_types::CodeActionOrCommand::Command(c) => &c.title,
            weep_lsp::lsp_types::CodeActionOrCommand::CodeAction(a) => &a.title,
        }
    }

    #[test]
    fn a_problems_fixes_are_taken_only_for_that_problem() {
        use super::{FixKey, ProblemFixes};
        let before = [problem(10..14, "unused"), problem(30..36, "missing")];
        let a = FixKey::of(&before, 0).unwrap();
        let b = FixKey::of(&before, 1).unwrap();
        let mut fixes = ProblemFixes::default();
        assert_eq!(fixes.want(vec![a.clone()]), vec![a.clone()]);
        // Asked once: not again while it stays wanted.
        assert!(fixes.want(vec![a.clone()]).is_empty());
        // An answer for a problem not asked about is dropped.
        assert!(!fixes.answer(b.clone(), vec!["B".into()], vec![fix(0, "B")], &before));
        assert!(fixes.answer(a.clone(), vec!["A".into()], vec![fix(1, "A")], &before));
        assert_eq!(fixes.titles(0), Some(&vec!["A".to_string()]));
        let (_, got) = fixes.fix(0, 0, &before).unwrap();
        assert_eq!((got.server, title(&got)), (1, "A"));
        assert!(fixes.fix(0, 1, &before).is_none());
        // The first problem fixed: index 0 now names the second, and the
        // first's fixes are not applied to it.
        let after = [problem(31..37, "missing")];
        assert!(fixes.fix(0, 0, &after).is_none());
    }

    #[test]
    fn an_answer_arriving_after_the_problems_changed_is_dropped() {
        use super::{FixKey, ProblemFixes};
        let before = [problem(10..14, "unused")];
        let key = FixKey::of(&before, 0).unwrap();
        let mut fixes = ProblemFixes::default();
        fixes.want(vec![key.clone()]);
        // An edit moved the problem before the server answered.
        let moved = [problem(12..16, "unused")];
        assert!(!fixes.answer(key.clone(), vec!["A".into()], vec![fix(0, "A")], &moved));
        assert_eq!(fixes.titles(0), None);
        // No longer wanted: its answer goes, and a late one is not taken.
        assert!(fixes.answer(key.clone(), vec!["A".into()], vec![fix(0, "A")], &before));
        fixes.want(Vec::new());
        assert_eq!(fixes.titles(0), None);
        assert!(!fixes.answer(key, vec!["A".into()], vec![fix(0, "A")], &before));
    }

    #[test]
    fn a_resolved_fix_goes_back_only_into_its_answer() {
        use super::{FixKey, ProblemFixes};
        let problems = [problem(10..14, "unused")];
        let key = FixKey::of(&problems, 0).unwrap();
        let mut fixes = ProblemFixes::default();
        fixes.want(vec![key.clone()]);
        fixes.answer(key.clone(), vec!["A".into()], vec![fix(0, "A")], &problems);
        let (stamp, _) = fixes.fix(0, 0, &problems).unwrap();
        // Asked again (the card closed and opened) before the resolve came.
        fixes.want(Vec::new());
        fixes.want(vec![key.clone()]);
        fixes.answer(key, vec!["B".into()], vec![fix(0, "B")], &problems);
        assert!(!fixes.resolved(&stamp, 0, fix(0, "A resolved")));
        let (stamp, got) = fixes.fix(0, 0, &problems).unwrap();
        assert_eq!(title(&got), "B");
        assert!(!fixes.resolved(&stamp, 1, fix(0, "no such row")));
        assert!(fixes.resolved(&stamp, 0, fix(0, "B resolved")));
        assert_eq!(title(&fixes.fix(0, 0, &problems).unwrap().1), "B resolved");
    }

    #[test]
    fn completion_docs_go_to_the_popup_and_item_asked() {
        use super::docs_fit;
        assert!(docs_fit(Some((3, 5)), 3, 5));
        // Another item selected, another popup opened, or none open.
        assert!(!docs_fit(Some((3, 6)), 3, 5));
        assert!(!docs_fit(Some((4, 5)), 3, 5));
        assert!(!docs_fit(None, 3, 5));
    }

    #[test]
    fn two_symbols_on_a_row_show_the_first() {
        assert_eq!(chain("struct A; struct B;\n", "B"), "A");
        assert_eq!(chain("struct A;\rstruct B;\rstruct C;", "C"), "C");
    }
}

#[cfg(test)]
mod colour_item_tests {
    use super::colour_of;
    use weep_lsp::lsp_types::{CompletionItem, CompletionItemKind, Documentation};
    use weep_theme::Color;

    fn item(kind: CompletionItemKind, documentation: &str) -> CompletionItem {
        CompletionItem {
            label: "bg-red-500".into(),
            kind: Some(kind),
            documentation: Some(Documentation::String(documentation.into())),
            ..Default::default()
        }
    }

    #[test]
    fn a_colour_item_shows_the_colour_its_documentation_names() {
        // Tailwind's server, version 4 and version 3.
        let c = CompletionItemKind::COLOR;
        assert_eq!(
            colour_of(&item(c, "#fb2c36")),
            Some(Color::rgb(0xfb, 0x2c, 0x36))
        );
        assert_eq!(
            colour_of(&item(c, "#ef4444")),
            Some(Color::rgb(0xef, 0x44, 0x44))
        );
        assert_eq!(colour_of(&item(c, "#f00")), Some(Color::rgb(0xff, 0, 0)));
        assert_eq!(colour_of(&item(c, "#00000080")).map(|c| c.a), Some(0x80));
        // `transparent`, `currentColor`, a word: no swatch.
        for none in ["transparent", "currentColor", "", "#12345", "red"] {
            assert_eq!(colour_of(&item(c, none)), None, "{none}");
        }
        // Only a colour item.
        assert_eq!(
            colour_of(&item(CompletionItemKind::CONSTANT, "#fb2c36")),
            None
        );
    }
}

#[cfg(test)]
mod completion_scroll_tests {
    use super::completion_top;

    #[test]
    fn the_rows_follow_a_moved_selection_and_stay_where_they_were_scrolled() {
        // Twenty items in eight rows: the selection moving past the last row pulls the rows.
        assert_eq!(completion_top(0, Some(3), 20, 8), 0);
        assert_eq!(completion_top(0, Some(8), 20, 8), 1);
        assert_eq!(completion_top(6, Some(2), 20, 8), 2);
        // Scrolled by the wheel or the bar, the selection out of view: they stay.
        assert_eq!(completion_top(9, None, 20, 8), 9);
        // Never past the last page, nor anywhere in a list that fits.
        assert_eq!(completion_top(40, None, 20, 8), 12);
        assert_eq!(completion_top(3, None, 5, 8), 0);
        assert_eq!(completion_top(3, Some(4), 5, 8), 0);
    }
}
