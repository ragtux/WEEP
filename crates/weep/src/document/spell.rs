//! A document's misspelled words (Fleet's spellchecker, `spelling.rs`):
//! found off the main thread with the app's speller after each edit, one
//! check at a time, and shown as last found, moved through the edits since
//! (as the syntax errors are) until the next check lands.
//!
//! What is checked depends on the file: a plain text file whole (`.txt`, a
//! file with no language and no extension, an unsaved scratch), a
//! Markdown file's text, and the comments and strings the syntax tree finds
//! in code. Any other file is not checked.

use super::{moved, Bias, Document};
use gpui::{AppContext, Context, Task};
use std::ops::Range;
use weep_spell::Region;
use weep_syntax::Language;

#[derive(Default)]
pub(super) struct SpellState {
    /// The last check: the buffer version and speller generation it was
    /// made for, and the misspelled words then, byte ranges.
    checked: Option<Checked>,
    task: Option<Task<()>>,
    /// `checked` moved to the current text, as char ranges, for (buffer
    /// version, checked version, generation).
    shown: Option<(ShownKey, Vec<Range<usize>>)>,
}

/// (buffer version, checked version, speller generation).
type ShownKey = (u64, u64, u64);

struct Checked {
    version: u64,
    generation: u64,
    ranges: Vec<Range<usize>>,
}

/// What of a file is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpellKind {
    /// The whole text.
    Prose,
    /// The text runs of Markdown.
    Markdown,
    /// The comments and strings of the syntax tree.
    Code,
}

/// The file names with no extension that are prose (Notepad checks text
/// files; these are text files by name).
const PROSE_NAMES: &[&str] = &[
    "README",
    "LICENSE",
    "LICENCE",
    "COPYING",
    "AUTHORS",
    "CHANGELOG",
    "CHANGES",
    "NOTICE",
    "TODO",
    "COMMIT_EDITMSG",
    "MERGE_MSG",
    "TAG_EDITMSG",
];

/// What of a file at `path` in `language` is checked; none for a file
/// that is neither prose nor code with a tree.
pub fn spell_kind(path: Option<&std::path::Path>, language: Option<Language>) -> Option<SpellKind> {
    match language {
        Some(Language::Markdown) => return Some(SpellKind::Markdown),
        Some(_) => return Some(SpellKind::Code),
        None => {}
    }
    let Some(path) = path else {
        // An unsaved text file.
        return Some(SpellKind::Prose);
    };
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => ["txt", "text"]
            .iter()
            .any(|t| ext.eq_ignore_ascii_case(t))
            .then_some(SpellKind::Prose),
        None => {
            let name = path.file_name()?.to_str()?;
            PROSE_NAMES
                .iter()
                .any(|n| name.eq_ignore_ascii_case(n))
                .then_some(SpellKind::Prose)
        }
    }
}

impl Document {
    pub fn spell_kind(&self) -> Option<SpellKind> {
        spell_kind(self.path.as_deref(), self.language)
    }

    /// Checks the current text off the main thread when the last check is
    /// of an older text or an older speller. One check runs at a time; when
    /// it lands it asks again. With the spellchecker off (or a file that is
    /// not checked) the last check is dropped.
    pub fn schedule_spelling(&mut self, cx: &mut Context<Self>) {
        let kind = self.spell_kind();
        if kind.is_none() || !crate::spelling::enabled_for(self.path.as_deref(), cx) {
            if self.spell.checked.take().is_some() {
                self.spell.shown = None;
                cx.notify();
            }
            return;
        }
        if self.spell.task.is_some() || self.too_big.is_some() {
            return;
        }
        let Some(speller) = crate::spelling::speller_for(self.path.as_deref(), cx) else {
            // Loading: the window is drawn again when it lands, and the
            // paint asks again.
            return;
        };
        let generation = crate::spelling::generation(cx);
        let version = self.buffer.version();
        if self
            .spell
            .checked
            .as_ref()
            .is_some_and(|c| c.version == version && c.generation == generation)
        {
            return;
        }
        let code_regions = match kind {
            Some(SpellKind::Code) => {
                // The last parse's comments and strings, moved here.
                let Some(analysis) = self.analysis.as_ref() else {
                    self.schedule_parse(cx);
                    return;
                };
                let Some(edits) = self.buffer.byte_edits_since(analysis.version) else {
                    return;
                };
                let mv = |r: &Range<usize>, region| {
                    let start = moved(r.start, &edits, Bias::After);
                    let end = moved(r.end, &edits, Bias::Before).max(start);
                    (start..end, region)
                };
                let mut regions: Vec<(Range<usize>, Region)> = analysis
                    .comments
                    .iter()
                    .map(|r| mv(r, Region::Comment))
                    .chain(analysis.strings.iter().map(|r| mv(r, Region::String)))
                    .filter(|(r, _)| !r.is_empty())
                    .collect();
                regions.sort_by_key(|(r, _)| (r.start, r.end));
                Some(regions)
            }
            _ => None,
        };
        let rope = self.buffer.rope().clone();
        let work = cx.background_spawn(async move {
            let text = rope.to_string();
            let regions = match (kind, code_regions) {
                (_, Some(regions)) => regions,
                (Some(SpellKind::Markdown), None) => weep_spell::text::markdown_ranges(&text)
                    .into_iter()
                    .map(|r| (r, Region::Prose))
                    .collect(),
                _ => vec![(0..text.len(), Region::Prose)],
            };
            speller.misspellings(&text, &regions, None)
        });
        self.spell.task = Some(cx.spawn(async move |this, cx| {
            let ranges = work.await;
            this.update(cx, |doc, cx| {
                doc.spell.task = None;
                doc.spell.checked = Some(Checked {
                    version,
                    generation,
                    ranges,
                });
                cx.notify();
                doc.schedule_spelling(cx);
            })
            .ok();
        }));
    }

    /// The misspelled words of the current text, as char ranges in
    /// document order: the last check's, moved through the edits since. A
    /// newer speller (a word saved, a dictionary added) starts a check.
    pub fn misspellings(&mut self, cx: &mut Context<Self>) -> &[Range<usize>] {
        let generation = crate::spelling::generation(cx);
        let stale = match &self.spell.checked {
            Some(c) => c.generation != generation || c.version != self.buffer.version(),
            None => self.spell_kind().is_some(),
        };
        if stale && self.spell.task.is_none() {
            self.schedule_spelling(cx);
        }
        let Some(checked) = &self.spell.checked else {
            return &[];
        };
        let key = (self.buffer.version(), checked.version, checked.generation);
        if self.spell.shown.as_ref().is_none_or(|(k, _)| *k != key) {
            let shown = match self.buffer.byte_edits_since(checked.version) {
                Some(edits) => {
                    let len = self.buffer.rope().len_bytes();
                    checked
                        .ranges
                        .iter()
                        .filter_map(|r| {
                            // A word an edit went into waits for the next check.
                            if edits
                                .iter()
                                .any(|e| e.start_byte <= r.end && r.start <= e.old_end_byte)
                            {
                                return None;
                            }
                            let start = moved(r.start, &edits, Bias::After).min(len);
                            let end = moved(r.end, &edits, Bias::Before).min(len);
                            (start < end).then(|| {
                                self.buffer.byte_to_char(start)..self.buffer.byte_to_char(end)
                            })
                        })
                        .collect()
                }
                None => Vec::new(),
            };
            self.spell.shown = Some((key, shown));
        }
        &self.spell.shown.as_ref().expect("set").1
    }

    /// The misspelled word holding char `offset` (its ends included), if
    /// any, with its text.
    pub fn misspelling_at(
        &mut self,
        offset: usize,
        cx: &mut Context<Self>,
    ) -> Option<(Range<usize>, String)> {
        let ranges = self.misspellings(cx);
        let i = ranges.partition_point(|r| r.end < offset);
        let r = ranges
            .get(i)
            .filter(|r| r.start <= offset && offset <= r.end)?
            .clone();
        let word = self.buffer.slice(r.clone());
        Some((r, word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn which_files_are_checked() {
        let k = |p: Option<&str>, l| spell_kind(p.map(Path::new), l);
        assert_eq!(k(Some("/a/notes.txt"), None), Some(SpellKind::Prose));
        assert_eq!(k(Some("/a/NOTES.TXT"), None), Some(SpellKind::Prose));
        assert_eq!(k(Some("/a/README"), None), Some(SpellKind::Prose));
        assert_eq!(k(None, None), Some(SpellKind::Prose));
        assert_eq!(k(Some("/a/Makefile"), None), None);
        assert_eq!(k(Some("/a/data.csv"), None), None);
        assert_eq!(
            k(Some("/a/x.md"), Some(Language::Markdown)),
            Some(SpellKind::Markdown)
        );
        assert_eq!(
            k(Some("/a/x.rs"), Some(Language::Rust)),
            Some(SpellKind::Code)
        );
    }
}
