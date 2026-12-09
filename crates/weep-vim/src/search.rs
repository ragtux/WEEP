//! Searching the buffer with a Vim pattern: compiled through
//! [`crate::pattern`] into weep-text's search ([`weep_text::search::Query`]),
//! whose regex is walked here so empty matches (`^`, `$`) count too.

use crate::engine::Options;
use crate::pattern;
use regex::Regex;
use std::ops::Range;
use weep_text::search::{Query, SearchOptions};
use weep_text::Buffer;

/// `pattern` compiled with the case rules: `\c`/`\C` first, then
/// `ignorecase` with `smartcase` (which `*` and `#` do not use).
pub fn compile(options: &Options, pattern: &str, star: bool) -> Result<Regex, String> {
    let p = pattern::translate(pattern)?;
    let sensitive = match p.case {
        Some(c) => c,
        None => !options.ignorecase || (options.smartcase && !star && p.has_upper),
    };
    let query = Query::new(
        &p.source,
        SearchOptions {
            case_sensitive: sensitive,
            regex: true,
            ..Default::default()
        },
    )
    .map_err(|e| format!("E486: Bad pattern: {e}"))?;
    Ok(query.regex().clone())
}

/// Every match in the text, empty ones included, as char ranges.
pub fn all_matches(b: &Buffer, re: &Regex) -> Vec<Range<usize>> {
    let text = b.text();
    re.find_iter(&text)
        .map(|m| b.byte_to_char(m.start())..b.byte_to_char(m.end()))
        .collect()
}

/// The match after `from` (before it, backward), wrapping round the text's
/// end with `wrap`: its range and whether it wrapped.
pub fn find(
    b: &Buffer,
    re: &Regex,
    from: usize,
    forward: bool,
    wrap: bool,
) -> Option<(Range<usize>, bool)> {
    let text = b.text();
    let to_chars = |m: regex::Match| b.byte_to_char(m.start())..b.byte_to_char(m.end());
    if forward {
        let from_byte = b.char_to_byte((from + 1).min(b.len_chars()));
        if from < b.len_chars() {
            if let Some(m) = re.find_at(&text, from_byte) {
                return Some((to_chars(m), false));
            }
        }
        if !wrap {
            return None;
        }
        let m = re.find(&text)?;
        Some((to_chars(m), true))
    } else {
        let from_byte = b.char_to_byte(from.min(b.len_chars()));
        let mut before = None;
        let mut last = None;
        for m in re.find_iter(&text) {
            if m.start() < from_byte {
                before = Some(m);
            }
            last = Some(m);
        }
        if let Some(m) = before {
            return Some((to_chars(m), false));
        }
        if !wrap {
            return None;
        }
        Some((to_chars(last?), true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_both_ways_and_wraps() {
        let b = Buffer::new("foo bar\nfoo baz\n");
        let re = compile(&Options::default(), "foo", false).unwrap();
        assert_eq!(find(&b, &re, 0, true, true), Some((8..11, false)));
        assert_eq!(find(&b, &re, 8, true, true), Some((0..3, true)));
        assert_eq!(find(&b, &re, 8, true, false), None);
        assert_eq!(find(&b, &re, 8, false, true), Some((0..3, false)));
        assert_eq!(find(&b, &re, 0, false, true), Some((8..11, true)));
        let re = compile(&Options::default(), "^", false).unwrap();
        assert_eq!(all_matches(&b, &re).len(), 3);
    }

    #[test]
    fn case_rules() {
        let mut o = Options {
            ignorecase: true,
            ..Default::default()
        };
        assert!(compile(&o, "foo", false).unwrap().is_match("FOO"));
        o.smartcase = true;
        assert!(!compile(&o, "Foo", false).unwrap().is_match("FOO"));
        assert!(compile(&o, "Foo", true).unwrap().is_match("FOO"));
        assert!(compile(&o, "\\cFoo", false).unwrap().is_match("FOO"));
    }
}
