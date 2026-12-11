//! A list of words: the words a person saved to the dictionary, and a
//! custom dictionary that is a plain list.
//!
//! Case follows Hunspell's rule for a dictionary entry: a lowercase entry
//! matches the word lowercase, capitalised and all in capitals; a
//! capitalised one matches itself and all in capitals; any other entry
//! (`GPUI`, `iPhone`) matches itself and all in capitals.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WordList {
    words: BTreeSet<String>,
    upper: HashSet<String>,
}

/// Whether `word` may go in a list: not empty, no whitespace, at most 100
/// bytes (Hunspell's longest word).
pub fn is_valid_word(word: &str) -> bool {
    !word.is_empty() && word.len() <= 100 && !word.chars().any(char::is_whitespace)
}

impl WordList {
    pub fn new() -> WordList {
        WordList::default()
    }

    /// One word a line; blank lines and lines that are not a word dropped.
    pub fn parse(text: &str) -> WordList {
        let mut list = WordList::new();
        for line in text.lines() {
            let w = line.trim_start_matches('\u{feff}').trim();
            if is_valid_word(w) {
                list.add(w);
            }
        }
        list
    }

    /// A `.dic` file read as a list: the first line's count and each
    /// entry's `/FLAGS` dropped.
    pub fn parse_dic(text: &str) -> WordList {
        let mut list = WordList::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim_start_matches('\u{feff}').trim();
            if i == 0 && line.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let w = match line.split_once('/') {
                Some((w, _)) => w,
                None => line,
            };
            if is_valid_word(w) {
                list.add(w);
            }
        }
        list
    }

    /// Reads a list from a file; a missing or unreadable file is empty.
    pub fn load(path: &Path) -> WordList {
        std::fs::read_to_string(path)
            .map(|t| WordList::parse(&t))
            .unwrap_or_default()
    }

    /// The list as a file: one word a line, sorted, a newline after each.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for w in &self.words {
            s.push_str(w);
            s.push('\n');
        }
        s
    }

    /// Writes the list, making the folder first.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_text())
    }

    /// Adds a word; false when it was there already or is not a word.
    pub fn add(&mut self, word: &str) -> bool {
        if !is_valid_word(word) {
            return false;
        }
        self.upper.insert(word.to_uppercase());
        self.words.insert(word.to_string())
    }

    pub fn remove(&mut self, word: &str) -> bool {
        let removed = self.words.remove(word);
        if removed {
            self.upper = self.words.iter().map(|w| w.to_uppercase()).collect();
        }
        removed
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.words.iter().map(String::as_str)
    }

    /// Whether the list has `word`, by the case rule above.
    pub fn contains(&self, word: &str) -> bool {
        if self.words.contains(word) {
            return true;
        }
        let mut chars = word.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        let rest = chars.as_str();
        if first.is_uppercase() && !rest.chars().any(char::is_uppercase) {
            // Capitalised: the lowercase entry.
            return self.words.contains(&word.to_lowercase());
        }
        if word.chars().any(char::is_alphabetic) && !word.chars().any(char::is_lowercase) {
            // All in capitals: any entry.
            return self.upper.contains(word);
        }
        false
    }
}

/// A dictionary file's text with `word` on a line of its own at the end,
/// the way Fleet's project dictionary grows (`wrods\nzxqvbnw`: lines
/// joined, no newline after the last); the text unchanged when a line holds
/// the word already or it is not a word.
pub fn append_word(text: &str, word: &str) -> String {
    if !is_valid_word(word) || text.lines().any(|l| l.trim() == word) {
        return text.to_string();
    }
    let head = text.trim_end_matches(['\n', '\r']);
    if head.is_empty() {
        word.to_string()
    } else {
        format!("{head}\n{word}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_appended_as_fleet_appends_them() {
        assert_eq!(append_word("", "wrods"), "wrods");
        assert_eq!(append_word("wrods\n", "zxqvbnw"), "wrods\nzxqvbnw");
        assert_eq!(append_word("wrods\nzxqvbnw", "wrods"), "wrods\nzxqvbnw");
        assert_eq!(append_word("a", "two words"), "a");
    }

    #[test]
    fn case_follows_hunspell() {
        let l = WordList::parse("weep\nRustRover\nGPUI\n\n two words \n");
        assert_eq!(l.len(), 3);
        assert!(l.contains("weep") && l.contains("Weep") && l.contains("WEEP"));
        assert!(!l.contains("wEep"));
        assert!(l.contains("RustRover") && l.contains("RUSTROVER"));
        assert!(!l.contains("rustrover") && !l.contains("Rustrover"));
        assert!(l.contains("GPUI") && !l.contains("Gpui") && !l.contains("gpui"));
    }

    #[test]
    fn a_list_round_trips_sorted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("words.txt");
        let mut l = WordList::new();
        assert!(l.add("zeta") && l.add("alpha") && !l.add("alpha") && !l.add("a b"));
        l.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "alpha\nzeta\n");
        let mut back = WordList::load(&path);
        assert_eq!(back, l);
        assert!(back.remove("alpha") && !back.contains("ALPHA"));
        assert!(WordList::load(&dir.path().join("none")).is_empty());
    }
}
