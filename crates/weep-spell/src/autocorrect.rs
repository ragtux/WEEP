//! WEEP's autocorrect (`weep.autocorrect.enabled`; Fleet has none): a word
//! of a list of common misspellings is replaced as the space or the
//! punctuation after it is typed, the way Windows Notepad corrects, in prose
//! only. The list is WEEP's own; a person's own pairs come over it
//! (`weep.autocorrect.replacements`), and a word saved to the dictionary is
//! never corrected.
//!
//! Case is kept: `teh` becomes `the`, `Teh` `The`, `TEH` `THE`; a word in
//! any other mix of cases is left alone. A lone lowercase `i` becomes `I`.

use std::collections::HashMap;
use std::ops::Range;

/// WEEP's list: a misspelling (lowercase) and its correction. Every
/// misspelling is outside the bundled dictionary and every correction in
/// it (tested), so no right word is ever changed.
pub const BUILTIN: &[(&str, &str)] = &[
    ("abbout", "about"),
    ("abotu", "about"),
    ("accomodate", "accommodate"),
    ("accomodation", "accommodation"),
    ("acheive", "achieve"),
    ("acheived", "achieved"),
    ("accross", "across"),
    ("adn", "and"),
    ("adress", "address"),
    ("agian", "again"),
    ("alot", "a lot"),
    ("alredy", "already"),
    ("allready", "already"),
    ("alwasy", "always"),
    ("amke", "make"),
    ("anohter", "another"),
    ("apparantly", "apparently"),
    ("aquire", "acquire"),
    ("arguement", "argument"),
    ("basicly", "basically"),
    ("becasue", "because"),
    ("becuase", "because"),
    ("becuse", "because"),
    ("beggining", "beginning"),
    ("begining", "beginning"),
    ("beleive", "believe"),
    ("belive", "believe"),
    ("buisness", "business"),
    ("calender", "calendar"),
    ("cemetary", "cemetery"),
    ("certian", "certain"),
    ("collegue", "colleague"),
    ("comming", "coming"),
    ("commited", "committed"),
    ("committment", "commitment"),
    ("completly", "completely"),
    ("concious", "conscious"),
    ("copmuter", "computer"),
    ("coudl", "could"),
    ("couldnt", "couldn't"),
    ("definately", "definitely"),
    ("definatly", "definitely"),
    ("diferent", "different"),
    ("differnt", "different"),
    ("didnt", "didn't"),
    ("doesnt", "doesn't"),
    ("dont", "don't"),
    ("embarass", "embarrass"),
    ("enviroment", "environment"),
    ("equiptment", "equipment"),
    ("excercise", "exercise"),
    ("existance", "existence"),
    ("experiance", "experience"),
    ("familar", "familiar"),
    ("finaly", "finally"),
    ("foriegn", "foreign"),
    ("foward", "forward"),
    ("freind", "friend"),
    ("frmo", "from"),
    ("fucntion", "function"),
    ("funciton", "function"),
    ("goverment", "government"),
    ("gaurd", "guard"),
    ("hadnt", "hadn't"),
    ("happend", "happened"),
    ("hasnt", "hasn't"),
    ("havent", "haven't"),
    ("hte", "the"),
    ("htis", "this"),
    ("immediatly", "immediately"),
    ("independant", "independent"),
    ("isnt", "isn't"),
    ("knowlege", "knowledge"),
    ("lenght", "length"),
    ("liason", "liaison"),
    ("libary", "library"),
    ("maintainance", "maintenance"),
    ("mkae", "make"),
    ("neccessary", "necessary"),
    ("necesary", "necessary"),
    ("noticable", "noticeable"),
    ("nto", "not"),
    ("occassion", "occasion"),
    ("occured", "occurred"),
    ("occurence", "occurrence"),
    ("occurrance", "occurrence"),
    ("ocurred", "occurred"),
    ("oen", "one"),
    ("peice", "piece"),
    ("persistant", "persistent"),
    ("posession", "possession"),
    ("prefered", "preferred"),
    ("probaly", "probably"),
    ("probelm", "problem"),
    ("pronounciation", "pronunciation"),
    ("publically", "publicly"),
    ("realy", "really"),
    ("reccomend", "recommend"),
    ("recieve", "receive"),
    ("recieved", "received"),
    ("recomend", "recommend"),
    ("refered", "referred"),
    ("relevent", "relevant"),
    ("remeber", "remember"),
    ("responsability", "responsibility"),
    ("retrun", "return"),
    ("rythm", "rhythm"),
    ("saftey", "safety"),
    ("seperate", "separate"),
    ("seperated", "separated"),
    ("shoudl", "should"),
    ("shouldnt", "shouldn't"),
    ("sicne", "since"),
    ("similiar", "similar"),
    ("somthing", "something"),
    ("succesful", "successful"),
    ("successfull", "successful"),
    ("suprise", "surprise"),
    ("taht", "that"),
    ("teh", "the"),
    ("tehre", "there"),
    ("thats", "that's"),
    ("theyre", "they're"),
    ("thier", "their"),
    ("thign", "thing"),
    ("thigns", "things"),
    ("thsi", "this"),
    ("tihs", "this"),
    ("tommorow", "tomorrow"),
    ("tomorow", "tomorrow"),
    ("tongiht", "tonight"),
    ("truely", "truly"),
    ("twpo", "two"),
    ("tyhe", "the"),
    ("unforseen", "unforeseen"),
    ("unfortunatly", "unfortunately"),
    ("untill", "until"),
    ("usualy", "usually"),
    ("waht", "what"),
    ("wasnt", "wasn't"),
    ("wether", "whether"),
    ("whcih", "which"),
    ("wich", "which"),
    ("wierd", "weird"),
    ("wihch", "which"),
    ("wiht", "with"),
    ("wouldnt", "wouldn't"),
    ("wrold", "world"),
    ("writting", "writing"),
    ("yera", "year"),
    ("yoru", "your"),
    ("youre", "you're"),
];

/// The characters whose typing ends a word for autocorrect: whitespace and
/// the punctuation that closes a word. An apostrophe is not one (`dont'`
/// would become `don't'`), nor a hyphen.
pub fn is_boundary(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '"' | '\u{201d}'
        )
}

/// The list in use: WEEP's and a person's own.
#[derive(Debug, Clone)]
pub struct Autocorrect {
    pairs: HashMap<String, String>,
}

impl Default for Autocorrect {
    fn default() -> Self {
        Autocorrect::builtin()
    }
}

impl Autocorrect {
    /// WEEP's list.
    pub fn builtin() -> Autocorrect {
        Autocorrect {
            pairs: BUILTIN
                .iter()
                .filter(|(a, b)| a != b)
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        }
    }

    /// WEEP's list with a person's own pairs over it; a pair whose
    /// replacement is empty takes WEEP's pair away.
    pub fn with_user<'a>(user: impl IntoIterator<Item = (&'a str, &'a str)>) -> Autocorrect {
        let mut a = Autocorrect::builtin();
        for (from, to) in user {
            let from = from.trim().to_lowercase();
            if from.is_empty() || from.chars().any(char::is_whitespace) {
                continue;
            }
            if to.is_empty() {
                a.pairs.remove(&from);
            } else {
                a.pairs.insert(from, to.to_string());
            }
        }
        a
    }

    /// The correction of one word, in the word's case; none for a word not
    /// in the list or in a mix of cases the rule does not cover.
    pub fn correct(&self, word: &str) -> Option<String> {
        if word == "i" {
            return Some("I".to_string());
        }
        let lower = word.to_lowercase();
        let to = self.pairs.get(&lower)?;
        let mut chars = word.chars();
        let first = chars.next()?;
        let rest = chars.as_str();
        if word == lower {
            Some(to.clone())
        } else if first.is_uppercase() && rest == rest.to_lowercase() && rest.chars().count() > 0 {
            let mut t = to.chars();
            let head: String = t
                .next()
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default();
            Some(head + t.as_str())
        } else if word == word.to_uppercase()
            && word.chars().filter(|c| c.is_alphabetic()).count() > 1
        {
            Some(to.to_uppercase())
        } else {
            None
        }
    }

    /// What typing a boundary character should change: `before` is the
    /// text from the line's start up to and with the character just typed.
    /// Returns the byte range of the word before it (in `before`) and its
    /// correction. Nothing when the last character is no boundary, when the
    /// word sits inside a run with a URL or code character, or when
    /// `is_known` (the saved words) has it.
    pub fn after_boundary(
        &self,
        before: &str,
        is_known: impl Fn(&str) -> bool,
    ) -> Option<(Range<usize>, String)> {
        let last = before.chars().next_back()?;
        if !is_boundary(last) {
            return None;
        }
        let head = &before[..before.len() - last.len_utf8()];
        let start = head
            .char_indices()
            .rev()
            .take_while(|&(_, c)| c.is_alphabetic() || c == '\'')
            .last()
            .map(|(i, _)| i)?;
        let word = &head[start..];
        if word.starts_with('\'') || word.is_empty() {
            return None;
        }
        // The run the word ends: from the last whitespace on.
        let run_start = head[..start]
            .char_indices()
            .rev()
            .find(|&(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let run = &head[run_start..start];
        let codeish = |c: char| {
            c.is_alphanumeric()
                || matches!(
                    c,
                    '_' | '/'
                        | '\\'
                        | '@'
                        | '.'
                        | ':'
                        | '-'
                        | '='
                        | '<'
                        | '`'
                        | '#'
                        | '$'
                        | '&'
                        | '~'
                )
        };
        if run.chars().any(codeish) {
            return None;
        }
        if is_known(word) {
            return None;
        }
        let to = self.correct(word)?;
        (to != word).then_some((start..head.len(), to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dictionary;

    #[test]
    fn the_list_changes_no_right_word() {
        let d = Dictionary::bundled();
        for (from, to) in BUILTIN {
            if from == to {
                continue;
            }
            assert!(
                !d.check(from),
                "{from} is a word: autocorrect would change it"
            );
            for part in to.split(' ') {
                assert!(d.check(part), "{to} is not a word");
            }
            assert_eq!(*from, from.to_lowercase());
        }
    }

    #[test]
    fn case_is_kept() {
        let a = Autocorrect::builtin();
        assert_eq!(a.correct("teh").as_deref(), Some("the"));
        assert_eq!(a.correct("Teh").as_deref(), Some("The"));
        assert_eq!(a.correct("TEH").as_deref(), Some("THE"));
        assert_eq!(a.correct("tEh"), None);
        assert_eq!(a.correct("dont").as_deref(), Some("don't"));
        assert_eq!(a.correct("Alot").as_deref(), Some("A lot"));
        assert_eq!(a.correct("i").as_deref(), Some("I"));
        assert_eq!(a.correct("the"), None);
    }

    #[test]
    fn a_boundary_corrects_the_word_before_it() {
        let a = Autocorrect::builtin();
        let none = |_: &str| false;
        assert_eq!(
            a.after_boundary("I saw teh ", none),
            Some((6..9, "the".into()))
        );
        assert_eq!(a.after_boundary("Teh.", none), Some((0..3, "The".into())));
        assert_eq!(a.after_boundary("so i,", none), Some((3..4, "I".into())));
        assert_eq!(a.after_boundary("so dont'", none), None);
        assert_eq!(a.after_boundary("teh", none), None);
        assert_eq!(a.after_boundary("http://x/teh ", none), None);
        assert_eq!(a.after_boundary("foo_teh ", none), None);
        assert_eq!(a.after_boundary("the ", none), None);
        assert_eq!(a.after_boundary("teh ", |w| w == "teh"), None);
        // In the middle of a line of other words.
        let line = "(see teh)";
        assert_eq!(a.after_boundary(line, none), Some((5..8, "the".into())));
    }

    #[test]
    fn a_person_s_pairs_come_over_weeps() {
        let a = Autocorrect::with_user([("weep", "WEEP"), ("teh", ""), ("two words", "x")]);
        assert_eq!(a.correct("weep").as_deref(), Some("WEEP"));
        assert_eq!(a.correct("teh"), None);
        assert_eq!(a.correct("adn").as_deref(), Some("and"));
    }
}
