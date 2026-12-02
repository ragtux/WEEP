//! An LSP snippet (`InsertTextFormat::SNIPPET`) as plain text, for the
//! places that insert one without a session (a code action's snippet edit,
//! a manifest completion): tabstops at their placeholders' text, choices at
//! their first, variables at their default or empty, escapes resolved. The
//! caret lands on the first tabstop (`$1`, with its placeholder selected),
//! else on `$0`, else at the end. The syntax is `weep_text::snippet`'s,
//! which also runs the editor's snippet sessions.

use std::ops::Range;

/// The plain text and the char range the caret or selection takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plain {
    pub text: String,
    pub select: Option<Range<usize>>,
}

pub fn plain(snippet: &str) -> Plain {
    let expansion = weep_text::snippet::parse(snippet).plain();
    Plain {
        select: expansion.first_stop(),
        text: expansion.text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabstops_and_placeholders() {
        let p = plain("println!(\"$1\")$0");
        assert_eq!(p.text, "println!(\"\")");
        assert_eq!(p.select, Some(10..10));
        let p = plain("fn ${1:name}($2) {\n    $0\n}");
        assert_eq!(p.text, "fn name() {\n    \n}");
        assert_eq!(p.select, Some(3..7));
    }

    #[test]
    fn final_stop_when_no_other() {
        let p = plain("foo($0)");
        assert_eq!(p.text, "foo()");
        assert_eq!(p.select, Some(4..4));
        assert_eq!(plain("plain").select, None);
    }

    #[test]
    fn choices_variables_and_escapes() {
        assert_eq!(plain("${1|a,b,c|}").text, "a");
        assert_eq!(plain("$TM_FILENAME.rs").text, ".rs");
        assert_eq!(plain("${TM_FILENAME:x}").text, "x");
        assert_eq!(plain("\\$1 \\\\ \\}").text, "$1 \\ }");
        assert_eq!(plain("${1:${2:inner}}").text, "inner");
    }
}
