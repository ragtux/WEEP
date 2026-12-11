//! Hunspell dictionaries: the bundled `en_US`, and the files Fleet's
//! `spellchecker.dictionaries.hunspell` names.

use std::fmt;
use std::path::Path;

/// The dictionary WEEP ships: SCOWL's `en_US` at size 60, the Hunspell
/// dictionary most editors' own `en_US` is. See `dictionaries/en_US/LICENSE`
/// (SCOWL's permission notice, Ispell's BSD licence and WordNet's).
const BUNDLED_AFF: &str = include_str!("../dictionaries/en_US/en_US.aff");
const BUNDLED_DIC: &str = include_str!("../dictionaries/en_US/en_US.dic");

/// One loaded dictionary: a Hunspell pair, or a plain list of words.
pub struct Dictionary {
    /// What the dictionary is called in messages: `en_US`, or a file's name.
    pub name: String,
    inner: Inner,
}

enum Inner {
    Hunspell(Box<spellbook::Dictionary>),
    Words(crate::words::WordList),
}

impl fmt::Debug for Dictionary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dictionary")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Why a dictionary did not load.
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    /// The `.aff` names an encoding other than UTF-8 or ISO-8859-1.
    Encoding(String),
    Parse(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "{e}"),
            LoadError::Encoding(e) => write!(f, "unsupported dictionary encoding {e}"),
            LoadError::Parse(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl Dictionary {
    /// The bundled `en_US`. Parsing it takes a few tens of milliseconds:
    /// call it off the main thread.
    pub fn bundled() -> Dictionary {
        let inner = spellbook::Dictionary::new(BUNDLED_AFF, BUNDLED_DIC)
            .expect("the bundled en_US dictionary parses");
        Dictionary {
            name: "en_US".to_string(),
            inner: Inner::Hunspell(Box::new(inner)),
        }
    }

    /// Parses a Hunspell dictionary from its two files' text.
    pub fn parse(name: &str, aff: &str, dic: &str) -> Result<Dictionary, LoadError> {
        let inner =
            spellbook::Dictionary::new(aff, dic).map_err(|e| LoadError::Parse(e.to_string()))?;
        Ok(Dictionary {
            name: name.to_string(),
            inner: Inner::Hunspell(Box::new(inner)),
        })
    }

    /// Reads one entry of `spellchecker.dictionaries.hunspell`: a `.dic`
    /// with its `.aff` beside it is a Hunspell dictionary; a file without
    /// one (or any other file) is a list of words, one a line, a leading
    /// count line and `/FLAGS` suffixes ignored, the way the JetBrains IDEs
    /// take a custom dictionary.
    pub fn load(path: &Path) -> Result<Dictionary, LoadError> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let aff = path.with_extension("aff");
        let dic_bytes = std::fs::read(path).map_err(LoadError::Io)?;
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("dic"))
            && aff.is_file()
        {
            let aff_bytes = std::fs::read(&aff).map_err(LoadError::Io)?;
            let encoding = declared_encoding(&aff_bytes);
            let aff_text = decode(&aff_bytes, &encoding)?;
            let dic_text = decode(&dic_bytes, &encoding)?;
            return Dictionary::parse(&name, &aff_text, &dic_text);
        }
        let text = decode(&dic_bytes, "UTF-8")?;
        Ok(Dictionary {
            name,
            inner: Inner::Words(crate::words::WordList::parse_dic(&text)),
        })
    }

    /// Whether the dictionary knows `word`, Hunspell's rules (affixes,
    /// compounds, case) applied; a word list matches as
    /// [`crate::words::WordList::contains`] does.
    pub fn check(&self, word: &str) -> bool {
        match &self.inner {
            Inner::Hunspell(d) => d.check(word),
            Inner::Words(w) => w.contains(word),
        }
    }

    /// Corrections for `word`, best first (none from a word list).
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Inner::Hunspell(d) = &self.inner {
            d.suggest(word, &mut out);
        }
        out
    }
}

/// The encoding an `.aff` file declares on its `SET` line, upper-cased;
/// ISO8859-1 when it has none (Hunspell's default).
fn declared_encoding(aff: &[u8]) -> String {
    for line in aff.split(|&b| b == b'\n') {
        let line = String::from_utf8_lossy(line);
        let line = line.trim_start_matches('\u{feff}').trim();
        if let Some(rest) = line.strip_prefix("SET") {
            if rest.starts_with(char::is_whitespace) {
                return rest.trim().to_ascii_uppercase();
            }
        }
    }
    "ISO8859-1".to_string()
}

fn decode(bytes: &[u8], encoding: &str) -> Result<String, LoadError> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match encoding.replace('_', "-").as_str() {
        "UTF-8" | "UTF8" => Ok(String::from_utf8_lossy(bytes).into_owned()),
        "ISO8859-1" | "ISO-8859-1" | "LATIN1" => Ok(bytes.iter().map(|&b| b as char).collect()),
        other => {
            // A file that says one thing and is plain ASCII reads the same either way.
            if bytes.is_ascii() {
                Ok(String::from_utf8_lossy(bytes).into_owned())
            } else {
                Err(LoadError::Encoding(other.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_dictionary_checks_and_suggests() {
        let d = Dictionary::bundled();
        assert_eq!(d.name, "en_US");
        for w in [
            "receive", "world", "don't", "it's", "naive", "42nd", "Hello",
        ] {
            assert!(d.check(w), "{w} is a word");
        }
        for w in ["recieve", "wrold", "teh", "MISPELED"] {
            assert!(!d.check(w), "{w} is not a word");
        }
        let s = d.suggest("recieve");
        assert_eq!(s.first().map(String::as_str), Some("receive"), "{s:?}");
    }

    #[test]
    fn a_hunspell_pair_and_a_word_list_load() {
        let dir = tempfile::tempdir().unwrap();
        let aff = dir.path().join("xx_XX.aff");
        let dic = dir.path().join("xx_XX.dic");
        std::fs::write(&aff, b"SET ISO8859-1\n").unwrap();
        std::fs::write(&dic, b"2\ncaf\xe9\nna\xefve\n").unwrap();
        let d = Dictionary::load(&dic).unwrap();
        assert!(d.check("café"));
        assert!(d.check("naïve"));
        assert!(!d.check("cafe"));

        let list = dir.path().join("project.dic");
        std::fs::write(&list, "3\nweep\nrustup/M\nGPUI\n").unwrap();
        let d = Dictionary::load(&list).unwrap();
        assert_eq!(d.name, "project.dic");
        assert!(d.check("weep") && d.check("Weep") && d.check("rustup") && d.check("GPUI"));
        assert!(!d.check("gpui") && !d.check("3"));
        assert!(d.suggest("wep").is_empty());
    }

    #[test]
    fn an_unknown_encoding_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let aff = dir.path().join("xx.aff");
        let dic = dir.path().join("xx.dic");
        std::fs::write(&aff, b"SET KOI8-R\n").unwrap();
        std::fs::write(&dic, b"1\n\xc1\xc2\n").unwrap();
        assert!(matches!(
            Dictionary::load(&dic),
            Err(LoadError::Encoding(_))
        ));
    }
}
