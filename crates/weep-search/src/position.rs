//! A path's `:line` and `:line:column` ending, as compilers, grep and
//! Goto's query spell it. One parser for the Goto panel and the terminal's
//! and the run output's links.

/// A Goto query's `:line` ending (M10 pass: in Fleet, `:12` lists the recent
/// files as an empty query does and Enter opens the first at line 12, the
/// active file's line when it leads): the query without it, and the 1-based
/// line and column. M10: a `:line:column` ending too (the column 1 without
/// one). Fleet 1.48 on Linux listed `main.rs` for `main.rs:25:15` and opened
/// it at 15:1, the last number taken as the line (`fixes/f31-goto-enter.png`);
/// WEEP takes both numbers.
pub fn line_suffix(query: &str) -> (&str, Option<(usize, usize)>) {
    fn number(text: &str) -> Option<usize> {
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse().ok()
    }
    let Some((head, tail)) = query.rsplit_once(':') else {
        return (query, None);
    };
    let Some(last) = number(tail) else {
        return (query, None);
    };
    if let Some((name, line)) = head.rsplit_once(':') {
        if let Some(line) = number(line) {
            return (name.trim_end(), Some((line, last.max(1))));
        }
    }
    (head.trim_end(), Some((last, 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_ending_is_taken_off_the_query() {
        assert_eq!(line_suffix(":12"), ("", Some((12, 1))));
        assert_eq!(line_suffix("main.rs:7"), ("main.rs", Some((7, 1))));
        assert_eq!(line_suffix("main.rs"), ("main.rs", None));
        assert_eq!(line_suffix(":"), (":", None));
        assert_eq!(line_suffix("a:b"), ("a:b", None));
        // M10: a column after the line.
        assert_eq!(line_suffix("main.rs:25:15"), ("main.rs", Some((25, 15))));
        assert_eq!(line_suffix(":3:4"), ("", Some((3, 4))));
        assert_eq!(line_suffix("main.rs:25:0"), ("main.rs", Some((25, 1))));
        assert_eq!(line_suffix("a:b:7"), ("a:b", Some((7, 1))));
        assert_eq!(line_suffix("main.rs:25:"), ("main.rs:25:", None));
    }
}
