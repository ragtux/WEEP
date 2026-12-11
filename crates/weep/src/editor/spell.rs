//! The spellchecker in the editor (`spelling.rs` holds the speller,
//! `document/spell.rs` a file's misspelled words): the fixes of a typo, and
//! WEEP's autocorrect as a word is ended by typing (`weep.autocorrect.enabled`).
//!
//! Fixes, as Fleet 1.48 has them (probed 2026-12-10): Alt+Enter on a typo
//! opens the quick fixes popup with the info icon and a title (the one
//! suggestion when there is exactly one, else "Incorrect spelling"); its
//! rows are the dictionary's suggestions in order, then "Add '<word>' to
//! the project dictionary"; a suggestion replaces that word alone, and its
//! preview is the changed line. Alt+Shift+Enter applies the first row. The
//! same rows at the top of the right-click menu are WEEP's, at the owner's
//! ask (Windows Notepad's form; Fleet's menu has none).
//!
//! Autocorrect: in a plain text or Markdown file (in Markdown only in its
//! text, never in code), with one caret, typing a space or a word's closing
//! punctuation after a word of the list replaces the word, as Windows
//! Notepad does. The replacement is an undo step of its own, after the
//! typing's, so Ctrl+Z gives back the word as typed and the next Ctrl+Z
//! the typing.

use super::problems::{FixAnchor, FixSource};
use super::EditorView;
use crate::document::{Severity, SpellKind};
use gpui::Context;
use std::ops::Range;
use weep_text::Point;

/// The typo the open spelling popup is about.
pub(crate) struct SpellFix {
    range: Range<usize>,
    word: String,
    suggestions: Vec<String>,
}

/// Fleet's title for a typo: its one suggestion, else "Incorrect spelling".
pub fn title(suggestions: &[String]) -> String {
    match suggestions {
        [one] => one.clone(),
        _ => "Incorrect spelling".to_string(),
    }
}

/// Fleet's last row.
pub fn add_row(word: &str) -> String {
    format!("Add '{word}' to the project dictionary")
}

/// What a typo's fix does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpellAction {
    Replace(String),
    AddWord,
}

/// The rows of a typo's fixes: each suggestion, then the dictionary's.
pub fn rows(word: &str, suggestions: &[String]) -> Vec<(String, SpellAction)> {
    suggestions
        .iter()
        .map(|s| (s.clone(), SpellAction::Replace(s.clone())))
        .chain(std::iter::once((add_row(word), SpellAction::AddWord)))
        .collect()
}

impl EditorView {
    /// Corrects the word before the caret when `typed` ended it.
    pub(super) fn autocorrect_typed(&mut self, typed: char, cx: &mut Context<Self>) {
        if !weep_spell::autocorrect::is_boundary(typed)
            || self.cursor.has_multiple()
            || !self.cursor.selection.is_empty()
        {
            return;
        }
        let kind = self.document.read(cx).spell_kind();
        if !matches!(kind, Some(SpellKind::Prose | SpellKind::Markdown)) {
            return;
        }
        let path = self.document.read(cx).path.clone();
        let Some(autocorrect) = crate::spelling::autocorrect(path.as_deref(), cx) else {
            return;
        };
        // A word added to the project dictionary is never corrected.
        let speller = crate::spelling::speller_for(path.as_deref(), cx);
        let (line_start, before) = self.with_buffer(cx, |c, b| {
            let caret = c.cursor();
            let row = b.offset_to_point(caret).row;
            let start = b.point_to_offset(Point::new(row, 0));
            (start, b.slice(start..caret))
        });
        let Some((bytes, fix)) = autocorrect.after_boundary(&before, |w| {
            speller.as_ref().is_some_and(|s| s.saved().contains(w))
        }) else {
            return;
        };
        let start = line_start + before[..bytes.start].chars().count();
        let end = line_start + before[..bytes.end].chars().count();
        if kind == Some(SpellKind::Markdown) {
            // Only in the text: never in a code span or block, a link's target.
            let doc = self.document.read(cx);
            let text = doc.buffer.text();
            let (b0, b1) = (doc.buffer.char_to_byte(start), doc.buffer.char_to_byte(end));
            let in_text = weep_spell::text::markdown_ranges(&text)
                .iter()
                .any(|r| r.start <= b0 && b1 <= r.end);
            if !in_text {
                return;
            }
        }
        self.edit(cx, |c, b| {
            c.commit();
            c.replace_ranges_in_place(b, vec![(start..end, fix)]);
            c.commit();
        });
    }
}

impl EditorView {
    /// The typo at the caret (its ends included) with its suggestions.
    pub fn typo_at_caret(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(Range<usize>, String, Vec<String>)> {
        let caret = self.caret(cx);
        self.typo_at(caret, cx)
    }

    /// The typo holding char `offset`, with its suggestions.
    pub fn typo_at(
        &mut self,
        offset: usize,
        cx: &mut Context<Self>,
    ) -> Option<(Range<usize>, String, Vec<String>)> {
        let (range, word) = self
            .document
            .update(cx, |d, cx| d.misspelling_at(offset, cx))?;
        let path = self.document.read(cx).path.clone();
        let speller = crate::spelling::speller_for(path.as_deref(), cx)?;
        Some((range, word.clone(), speller.suggest(&word)))
    }

    /// Alt+Enter on a typo: its fixes in the quick fixes popup. False when
    /// the caret is on no typo.
    pub fn show_spelling_fixes(&mut self, cx: &mut Context<Self>) -> bool {
        let caret = self.caret(cx);
        self.show_spelling_fixes_at(caret, cx)
    }

    /// The fixes of the typo holding char `offset` in the popup.
    pub fn show_spelling_fixes_at(&mut self, offset: usize, cx: &mut Context<Self>) -> bool {
        let Some((range, word, suggestions)) = self.typo_at(offset, cx) else {
            return false;
        };
        let items = rows(&word, &suggestions)
            .into_iter()
            .map(|(t, _)| (t, true))
            .collect();
        let header = Some((Severity::Info, title(&suggestions)));
        let at = range.start;
        self.smart.spell_fix = Some(SpellFix {
            range,
            word,
            suggestions,
        });
        self.show_quick_fixes(header, items, FixAnchor::Char(at), FixSource::Spelling, cx);
        true
    }

    /// Alt+Shift+Enter on a typo: its first fix. False on no typo.
    pub fn apply_primary_spelling_fix(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((range, word, suggestions)) = self.typo_at_caret(cx) else {
            return false;
        };
        let action = rows(&word, &suggestions).remove(0).1;
        self.apply_spelling_action(range, &word, action, cx);
        true
    }

    /// A row of the spelling popup chosen.
    pub(super) fn apply_spelling_fix(&mut self, item: usize, cx: &mut Context<Self>) {
        let Some(fix) = self.smart.spell_fix.take() else {
            return;
        };
        let Some((_, action)) = rows(&fix.word, &fix.suggestions).into_iter().nth(item) else {
            return;
        };
        self.apply_spelling_action(fix.range, &fix.word, action, cx);
    }

    /// Replaces the typo at `range` (when it still reads `word`) or adds
    /// `word` to the project dictionary.
    pub fn apply_spelling_action(
        &mut self,
        range: Range<usize>,
        word: &str,
        action: SpellAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            SpellAction::Replace(to) => {
                let still = self.document.read(cx).buffer.slice(range.clone()) == word;
                if still {
                    self.edit(cx, |c, b| {
                        c.commit();
                        c.replace_ranges_in_place(b, vec![(range, to)]);
                        c.commit();
                    });
                    self.after_edit(cx);
                }
            }
            SpellAction::AddWord => {
                let path = self.document.read(cx).path.clone();
                if let Err(e) = crate::spelling::add_word(word, path.as_deref(), cx) {
                    eprintln!("weep: cannot add '{word}' to the project dictionary: {e}");
                }
            }
        }
        cx.notify();
    }

    /// The hovered typo (`typo_hovered`), with its suggestions worked out
    /// once.
    fn hovered_typo(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(Range<usize>, String, Vec<String>)> {
        let range = self.typo_hovered.clone()?;
        let word = self.document.read(cx).buffer.slice(range.clone());
        let cached = self
            .smart
            .typo_hover
            .as_ref()
            .is_some_and(|(r, w, _)| *r == range && *w == word);
        if !cached {
            let (_, _, suggestions) = self.typo_at(range.start, cx)?;
            self.smart.typo_hover = Some((range, word, suggestions));
        }
        self.smart.typo_hover.clone()
    }

    /// The hovered typo as the problem its card shows: `problem.info`'s
    /// icon and Fleet's title.
    pub(super) fn typo_problem(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<crate::document::Problem> {
        let (range, _, suggestions) = self.hovered_typo(cx)?;
        Some(crate::document::Problem {
            range,
            message: title(&suggestions),
            severity: Severity::Info,
            unused: false,
            deprecated: false,
            diagnostic: None,
        })
    }

    /// The hovered typo's fix titles, the first one the card's link.
    pub(super) fn typo_hover_rows(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        match self.hovered_typo(cx) {
            Some((_, word, suggestions)) => rows(&word, &suggestions)
                .into_iter()
                .map(|(t, _)| t)
                .collect(),
            None => Vec::new(),
        }
    }

    /// The card's first link: the hovered typo's first fix.
    pub(super) fn apply_hovered_typo_fix(&mut self, cx: &mut Context<Self>) {
        if let Some((range, word, suggestions)) = self.hovered_typo(cx) {
            let action = rows(&word, &suggestions).remove(0).1;
            self.typo_hovered = None;
            self.apply_spelling_action(range, &word, action, cx);
        }
    }

    /// The card's "All fixes...": the hovered typo's popup.
    pub(super) fn show_hovered_typo_fixes(&mut self, cx: &mut Context<Self>) {
        if let Some(range) = self.typo_hovered.take() {
            self.show_spelling_fixes_at(range.start, cx);
        }
    }

    /// The preview of a spelling row: the changed line; none for the
    /// dictionary's row.
    pub(super) fn spelling_preview(
        &mut self,
        item: usize,
        cx: &mut Context<Self>,
    ) -> Vec<weep_lsp::preview::PreviewLine> {
        let Some(fix) = &self.smart.spell_fix else {
            return Vec::new();
        };
        let Some(to) = fix.suggestions.get(item).cloned() else {
            return Vec::new();
        };
        let range = fix.range.clone();
        let doc = self.document.read(cx);
        let settings = match doc.path.as_deref() {
            Some(p) => crate::settings::for_path(cx, p),
            None => &cx.global::<crate::settings::AppSettings>().settings,
        };
        let options = weep_lsp::preview::Options {
            context_lines: settings.quick_fixes_preview_context_lines(),
            merge_deletes_inserts: settings.quick_fixes_preview_merge_deletes_inserts(),
        };
        let text = doc.buffer.text();
        weep_lsp::preview::preview(&text, &[weep_lsp::TextChange { range, text: to }], options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fleets_title_and_rows() {
        let one = vec!["world".to_string()];
        let many = vec!["rods".to_string(), "words".to_string()];
        assert_eq!(title(&one), "world");
        assert_eq!(title(&many), "Incorrect spelling");
        assert_eq!(title(&[]), "Incorrect spelling");
        let r = rows("wrods", &many);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0], ("rods".into(), SpellAction::Replace("rods".into())));
        assert_eq!(
            r[2],
            (
                "Add 'wrods' to the project dictionary".into(),
                SpellAction::AddWord
            )
        );
        assert_eq!(rows("zxq", &[])[0].1, SpellAction::AddWord);
    }
}
