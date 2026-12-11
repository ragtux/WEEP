//! Fleet's spellchecker without gpui (`spellchecker.daemon.enable`,
//! `spellchecker.dictionaries.hunspell`), and WEEP's autocorrect.
//!
//! Words are checked with [spellbook](https://crates.io/crates/spellbook),
//! a pure Rust reader of Hunspell `.aff`/`.dic` dictionaries, so the same
//! dictionaries load on every system and nothing is asked of the system's
//! own checker. This crate owns:
//!
//! - [`dict`]: the bundled `en_US` (SCOWL's) and the files Fleet's
//!   `spellchecker.dictionaries.hunspell` names;
//! - [`words`]: a list of words, for the saved words and plain lists;
//! - [`text`]: which bytes of a file are checked and how they split;
//! - [`autocorrect`]: WEEP's list of common misspellings, corrected as
//!   they are typed in prose;
//! - [`Speller`]: all of it together, and [`Speller::misspellings`], what
//!   the editor underlines.
//!
//! Ranges are byte ranges of the text handed in; the app maps them to its
//! char offsets.

pub mod autocorrect;
pub mod dict;
pub mod text;
pub mod words;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

pub use autocorrect::Autocorrect;
pub use dict::Dictionary;
pub use text::Region;
pub use words::WordList;

/// The most corrections offered for one word.
pub const MAX_SUGGESTIONS: usize = 5;

/// The dictionaries and the saved words. Cheap to clone: the dictionaries
/// are shared. Remembers each word's verdict, so a file rechecked on every
/// edit looks up each distinct word once.
#[derive(Clone)]
pub struct Speller {
    dictionaries: Arc<Vec<Arc<Dictionary>>>,
    saved: Arc<WordList>,
    verdicts: Arc<Mutex<HashMap<String, bool>>>,
}

impl std::fmt::Debug for Speller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speller")
            .field("dictionaries", &self.names())
            .field("saved", &self.saved.len())
            .finish()
    }
}

impl Speller {
    pub fn new(dictionaries: Vec<Arc<Dictionary>>, saved: WordList) -> Speller {
        Speller {
            dictionaries: Arc::new(dictionaries),
            saved: Arc::new(saved),
            verdicts: Arc::default(),
        }
    }

    /// The dictionaries' names, in order.
    pub fn names(&self) -> Vec<&str> {
        self.dictionaries.iter().map(|d| d.name.as_str()).collect()
    }

    pub fn saved(&self) -> &WordList {
        &self.saved
    }

    /// The same dictionaries with another list of saved words (after "Save
    /// to dictionary"); the verdicts start over.
    pub fn with_saved(&self, saved: WordList) -> Speller {
        Speller {
            dictionaries: self.dictionaries.clone(),
            saved: Arc::new(saved),
            verdicts: Arc::default(),
        }
    }

    /// Whether one word is spelled right: a saved word, or a word of any
    /// dictionary. With no dictionary at all nothing is wrong.
    pub fn check(&self, word: &str) -> bool {
        match self.verdicts.lock() {
            Ok(mut m) => self.check_with(&mut m, word),
            Err(_) => self.dictionaries.is_empty() || self.check_uncached(word),
        }
    }

    fn check_with(&self, verdicts: &mut HashMap<String, bool>, word: &str) -> bool {
        if self.dictionaries.is_empty() {
            return true;
        }
        if let Some(&v) = verdicts.get(word) {
            return v;
        }
        let v = self.check_uncached(word);
        if verdicts.len() > 200_000 {
            verdicts.clear();
        }
        verdicts.insert(word.to_string(), v);
        v
    }

    fn check_uncached(&self, word: &str) -> bool {
        self.saved.contains(word) || self.dictionaries.iter().any(|d| d.check(word))
    }

    /// Corrections for a misspelled word, at most [`MAX_SUGGESTIONS`], the
    /// dictionaries' interleaved in order, without repeats. Hunspell's
    /// splits of the word itself (`re tuns`, `re-tuns` for `retuns`) are
    /// left out, as Fleet's list has none, and two neighbouring letters
    /// swapped (`This` for `Thsi`, the commonest slip) come first.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let lists: Vec<Vec<String>> = self.dictionaries.iter().map(|d| d.suggest(word)).collect();
        let mut out: Vec<String> = Vec::new();
        let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
        for i in 0..longest {
            for l in &lists {
                if let Some(s) = l.get(i) {
                    if !out.contains(s) {
                        out.push(s.clone());
                    }
                }
            }
        }
        out.retain(|s| !is_split_of(s, word));
        // A stable sort: the dictionaries' order otherwise.
        out.sort_by_key(|s| !is_swap_of(s, word));
        out.truncate(MAX_SUGGESTIONS);
        out
    }

    /// The misspelled words in the regions of `text`, as byte ranges, in
    /// order. A camel-case word right as a whole is right; otherwise each
    /// wrong hump is its own range, a hump right in capitals (`Html`) being
    /// right. `typing` is the caret while a word is
    /// being typed: a word that ends there is left alone until a space or a
    /// move ends it.
    pub fn misspellings(
        &self,
        text: &str,
        regions: &[(Range<usize>, Region)],
        typing: Option<usize>,
    ) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        if self.dictionaries.is_empty() {
            return out;
        }
        let Ok(mut verdicts) = self.verdicts.lock() else {
            return out;
        };
        for (range, region) in regions {
            text::for_each_word(text, range.clone(), *region, |word, humps| {
                if typing == Some(word.end) || self.check_with(&mut verdicts, &text[word.clone()]) {
                    return;
                }
                if humps.len() == 1 {
                    out.push(humps[0].clone());
                    return;
                }
                for h in humps {
                    // An acronym written in camel case (`Html`, `Json`) is right when
                    // its capitals are.
                    let hump = &text[h.clone()];
                    if !self.check_with(&mut verdicts, hump)
                        && !self.check_with(&mut verdicts, &hump.to_uppercase())
                    {
                        out.push(h.clone());
                    }
                }
            });
        }
        out.sort_by_key(|r| (r.start, r.end));
        out.dedup();
        out
    }

    /// The range of `ranges` (as [`Speller::misspellings`] returned them)
    /// that holds byte `offset`, its ends included.
    pub fn word_at(ranges: &[Range<usize>], offset: usize) -> Option<Range<usize>> {
        let i = ranges.partition_point(|r| r.end < offset);
        ranges
            .get(i)
            .filter(|r| r.start <= offset && offset <= r.end)
            .cloned()
    }
}

/// Whether `s` is `word` cut in two by a space or a hyphen.
fn is_split_of(s: &str, word: &str) -> bool {
    s.contains(' ') || (s.contains('-') && s.replace('-', "") == word)
}

/// Whether `s` is `word` with two neighbouring letters swapped.
fn is_swap_of(s: &str, word: &str) -> bool {
    let a: Vec<char> = s.chars().collect();
    let b: Vec<char> = word.chars().collect();
    if a.len() != b.len() {
        return false;
    }
    let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
    matches!(diff[..], [i, j] if j == i + 1 && a[i] == b[j] && a[j] == b[i])
}

/// The bundled dictionary, then each file of `spellchecker.dictionaries.hunspell`
/// that loads; the files that do not come back in the second list with
/// the reason.
pub fn load_dictionaries(
    paths: &[std::path::PathBuf],
) -> (Vec<Arc<Dictionary>>, Vec<(std::path::PathBuf, String)>) {
    let mut dicts = vec![Arc::new(Dictionary::bundled())];
    let mut failed = Vec::new();
    for p in paths {
        match Dictionary::load(p) {
            Ok(d) => dicts.push(Arc::new(d)),
            Err(e) => failed.push((p.clone(), e.to_string())),
        }
    }
    (dicts, failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn speller() -> Speller {
        static D: OnceLock<Arc<Dictionary>> = OnceLock::new();
        let d = D.get_or_init(|| Arc::new(Dictionary::bundled())).clone();
        Speller::new(vec![d], WordList::new())
    }

    fn flagged<'a>(s: &Speller, src: &'a str, region: Region) -> Vec<&'a str> {
        s.misspellings(src, &[(0..src.len(), region)], None)
            .into_iter()
            .map(|r| &src[r])
            .collect()
    }

    #[test]
    fn prose_comments_and_strings() {
        let s = speller();
        assert_eq!(
            flagged(
                &s,
                "Teh quick brown fox jumpd over the lazzy dog. Recieve it's naive GitHub",
                Region::Prose
            ),
            ["Teh", "jumpd", "lazzy", "Recieve"]
        );
        assert_eq!(
            flagged(
                &s,
                "// Thsi functoin retuns the vaule of `wrold_x` and parseHtmlDocumnt",
                Region::Comment
            ),
            ["Thsi", "functoin", "retuns", "vaule", "Documnt"]
        );
        assert_eq!(
            flagged(&s, "\"Helo wrold\"", Region::String),
            ["Helo", "wrold"]
        );
        assert!(flagged(&s, "\"recievedCount\"", Region::String).is_empty());
    }

    #[test]
    fn the_word_being_typed_waits() {
        let s = speller();
        let src = "Hello wrold";
        let r = [(0..src.len(), Region::Prose)];
        assert!(s.misspellings(src, &r, Some(src.len())).is_empty());
        let wrong = s.misspellings(src, &r, Some(5));
        assert_eq!((wrong.len(), wrong[0].clone()), (1, 6..11));
    }

    #[test]
    fn saved_words_and_suggestions() {
        let s = speller();
        assert!(!s.check("qzxqzxqzvv"));
        assert!(s.suggest("qzxqzxqzvv").is_empty());
        let mut w = WordList::new();
        w.add("qzxqzxqzvv");
        let s2 = s.with_saved(w);
        assert!(s2.check("qzxqzxqzvv") && s2.check("Qzxqzxqzvv"));
        assert_eq!(s.suggest("wrold")[0], "world");
        assert!(s.suggest("recieve").len() <= MAX_SUGGESTIONS);
    }

    #[test]
    fn suggestions_drop_splits_and_put_a_swap_first() {
        let s = speller();
        let r = s.suggest("retuns");
        assert_eq!(r[..2], ["returns", "reruns"], "{r:?}");
        assert!(
            !r.iter().any(|x| x.contains(' ') || x == "re-tuns"),
            "{r:?}"
        );
        assert_eq!(s.suggest("Thsi")[0], "This");
        assert!(is_swap_of("This", "Thsi") && !is_swap_of("Thai", "Thsi"));
    }

    #[test]
    fn word_at_finds_the_range_under_an_offset() {
        let r = vec![2..5, 9..12];
        assert_eq!(Speller::word_at(&r, 2), Some(2..5));
        assert_eq!(Speller::word_at(&r, 5), Some(2..5));
        assert_eq!(Speller::word_at(&r, 7), None);
        assert_eq!(Speller::word_at(&r, 11), Some(9..12));
    }

    #[test]
    fn no_dictionary_flags_nothing() {
        let s = Speller::new(Vec::new(), WordList::new());
        assert!(flagged(&s, "wrold teh", Region::Prose).is_empty());
    }

    #[test]
    fn a_dictionary_that_does_not_load_is_named() {
        let (d, failed) = load_dictionaries(&["/nonexistent/x.dic".into()]);
        assert_eq!(d.len(), 1);
        assert_eq!(failed.len(), 1);
    }
}
