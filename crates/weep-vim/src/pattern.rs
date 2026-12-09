//! Vim's search patterns as the `regex` crate's: the magic syntax (`\(`,
//! `\|`, `\+`, `\{n,m}`, `\<`, `\>`, the `\a`-style classes), `\v` very
//! magic, `\m`, `\M` and `\V`, and `\c`/`\C`. What `regex` has no form for
//! is an error naming it: back references (`\1`), `\zs`/`\ze`, the `\%`
//! position atoms but `\%^`, `\%$` and `\%(`, `\@` look-arounds. `~` (the
//! last replacement) is a plain `~`.

/// A translated pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    /// The `regex` crate's source.
    pub source: String,
    /// `\c` (false) or `\C` (true) in the pattern, overriding the options.
    pub case: Option<bool>,
    /// Whether the pattern has an upper-case letter of its own (for
    /// `smartcase`), escapes not counted.
    pub has_upper: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Magic {
    /// `\v`
    Very,
    /// `\m`, the default
    On,
    /// `\M`
    No,
    /// `\V`
    VeryNo,
}

/// Translates `pattern` (Vim's syntax, `magic` on).
pub fn translate(pattern: &str) -> Result<Pattern, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut magic = Magic::On;
    let mut case = None;
    let mut has_upper = false;
    let mut i = 0;
    // Where `*` and `^` are still special: at the start of a branch.
    let mut at_start = true;
    let unsupported = |what: &str| Err(format!("{what} is not supported in a pattern"));
    while i < chars.len() {
        let c = chars[i];
        let start_here = at_start;
        at_start = false;
        if c == '\\' {
            let Some(&n) = chars.get(i + 1) else {
                out.push_str("\\\\");
                i += 1;
                continue;
            };
            i += 2;
            // A backslash makes a char special in the modes where it was
            // not, and plain in those where it was.
            // `\.` in magic mode, `\(` in very magic mode: the char itself.
            let literal = (".*[~".contains(n) && matches!(magic, Magic::On | Magic::Very))
                || ("(){}|+?=@<>%".contains(n) && magic == Magic::Very);
            if literal {
                out.push_str(&regex::escape(&n.to_string()));
                continue;
            }
            match n {
                'v' => magic = Magic::Very,
                'm' => magic = Magic::On,
                'M' => magic = Magic::No,
                'V' => magic = Magic::VeryNo,
                'c' => case = Some(false),
                'C' => case = Some(true),
                '(' => {
                    out.push('(');
                    at_start = true;
                }
                ')' => out.push(')'),
                '|' => {
                    out.push('|');
                    at_start = true;
                }
                '+' => out.push('+'),
                '=' | '?' => out.push('?'),
                '{' => i = braces(&chars, i, &mut out)?,
                '<' | '>' => out.push_str("\\b"),
                '.' => out.push('.'),
                '*' => out.push('*'),
                '[' => i = class(&chars, i, &mut out)?,
                '^' => out.push('^'),
                '$' => out.push('$'),
                's' | 'S' | 'd' | 'D' | 'w' | 'W' => {
                    out.push('\\');
                    out.push(n);
                }
                'a' => out.push_str("[A-Za-z]"),
                'A' => out.push_str("[^A-Za-z]"),
                'l' => out.push_str("[a-z]"),
                'L' => out.push_str("[^a-z]"),
                'u' => out.push_str("[A-Z]"),
                'U' => out.push_str("[^A-Z]"),
                'x' => out.push_str("[0-9A-Fa-f]"),
                'X' => out.push_str("[^0-9A-Fa-f]"),
                'o' => out.push_str("[0-7]"),
                'O' => out.push_str("[^0-7]"),
                'h' => out.push_str("[A-Za-z_]"),
                'H' => out.push_str("[^A-Za-z_]"),
                'k' | 'i' | 'f' | 'p' => out.push_str("[\\w]"),
                'K' | 'I' | 'F' | 'P' => out.push_str("[^\\w\\d]"),
                'n' => out.push_str("\\n"),
                't' => out.push_str("\\t"),
                'e' => out.push_str("\\x1b"),
                'r' => out.push_str("\\r"),
                '\\' => out.push_str("\\\\"),
                '/' | '&' | '~' => out.push_str(&regex::escape(&n.to_string())),
                '_' => {
                    let Some(&m) = chars.get(i) else {
                        return unsupported("\\_");
                    };
                    i += 1;
                    match m {
                        's' => out.push_str("[\\s\\n]"),
                        '.' => out.push_str("(?s:.)"),
                        '^' => out.push('^'),
                        '$' => out.push('$'),
                        '[' => {
                            let mut inner = String::new();
                            i = class(&chars, i, &mut inner)?;
                            out.push_str(&format!("(?:{inner}|\\n)"));
                        }
                        c if "dDwWaAlLuUxXhH".contains(c) => {
                            out.push_str(&format!("(?:\\{c}|\\n)"));
                        }
                        _ => return unsupported(&format!("\\_{m}")),
                    }
                }
                '%' => {
                    let Some(&m) = chars.get(i) else {
                        return unsupported("\\%");
                    };
                    i += 1;
                    match m {
                        '^' => out.push_str("\\A"),
                        '$' => out.push_str("\\z"),
                        '(' => {
                            out.push_str("(?:");
                            at_start = true;
                        }
                        _ => return unsupported(&format!("\\%{m}")),
                    }
                }
                '1'..='9' => return unsupported("A back reference"),
                'z' => return unsupported("\\z"),
                '@' => return unsupported("\\@"),
                other => out.push_str(&regex::escape(&other.to_string())),
            }
            continue;
        }
        i += 1;
        if c.is_uppercase() {
            has_upper = true;
        }
        match (c, magic) {
            ('^', _) if start_here && magic != Magic::VeryNo => out.push('^'),
            ('$', _) if magic != Magic::VeryNo && ends_branch(&chars, i, magic) => out.push('$'),
            ('*', Magic::On | Magic::Very) if start_here => out.push_str("\\*"),
            ('*', Magic::On | Magic::Very) => out.push('*'),
            ('.', Magic::On | Magic::Very) => out.push('.'),
            ('[', Magic::On | Magic::Very) => i = class(&chars, i, &mut out)?,
            (_, Magic::Very) => match c {
                '(' => {
                    out.push('(');
                    at_start = true;
                }
                ')' => out.push(')'),
                '|' => {
                    out.push('|');
                    at_start = true;
                }
                '+' => out.push('+'),
                '=' | '?' => out.push('?'),
                '{' => i = braces(&chars, i, &mut out)?,
                '<' | '>' => out.push_str("\\b"),
                '@' => return unsupported("@"),
                '%' if chars.get(i) == Some(&'(') => {
                    i += 1;
                    out.push_str("(?:");
                    at_start = true;
                }
                c => out.push_str(&regex::escape(&c.to_string())),
            },
            (c, _) => out.push_str(&regex::escape(&c.to_string())),
        }
    }
    Ok(Pattern {
        source: out,
        case,
        has_upper,
    })
}

/// Whether a `$` just read (the char before `i`) ends a branch: the
/// pattern's end, or `\|`, `\)` (`|`, `)` very magic) next.
fn ends_branch(chars: &[char], i: usize, magic: Magic) -> bool {
    match chars.get(i) {
        None => true,
        Some('\\') => matches!(chars.get(i + 1), Some('|') | Some(')')) && magic != Magic::Very,
        Some('|') | Some(')') => magic == Magic::Very,
        _ => false,
    }
}

/// `\{n,m}`'s inside from `i` (after the `{`): `{-...}` is the lazy form.
fn braces(chars: &[char], mut i: usize, out: &mut String) -> Result<usize, String> {
    let lazy = chars.get(i) == Some(&'-');
    if lazy {
        i += 1;
    }
    let mut inner = String::new();
    while i < chars.len() && chars[i] != '}' {
        if chars[i] != '\\' {
            inner.push(chars[i]);
        }
        i += 1;
    }
    if i >= chars.len() {
        return Err("E60: Unmatched \\{".to_string());
    }
    i += 1;
    let quant = match inner.as_str() {
        "" => "*".to_string(),
        s if s.starts_with(',') => format!("{{0{s}}}"),
        s => format!("{{{s}}}"),
    };
    out.push_str(&quant);
    if lazy {
        out.push('?');
    }
    Ok(i)
}

/// A `[...]` collection from `i` (after the `[`), its `regex` form pushed;
/// an unclosed `[` is a plain `[`.
fn class(chars: &[char], start: usize, out: &mut String) -> Result<usize, String> {
    let mut i = start;
    let mut inner = String::new();
    if chars.get(i) == Some(&'^') {
        inner.push('^');
        i += 1;
    }
    if chars.get(i) == Some(&']') {
        inner.push_str("\\]");
        i += 1;
    }
    while i < chars.len() && chars[i] != ']' {
        let c = chars[i];
        if c == '[' && chars.get(i + 1) == Some(&':') {
            // `[:alpha:]` as it is.
            if let Some(len) = chars[i..].iter().position(|&c| c == ']') {
                inner.extend(&chars[i..=i + len]);
                i += len + 1;
                continue;
            }
        }
        if c == '\\' {
            match chars.get(i + 1) {
                Some('e') => inner.push_str("\\x1b"),
                Some('t') => inner.push_str("\\t"),
                Some('n') => inner.push_str("\\n"),
                Some('r') => inner.push_str("\\r"),
                Some('d') => inner.push_str("\\d"),
                Some('s') => inner.push_str("\\s"),
                Some('w') => inner.push_str("\\w"),
                Some(&n) => inner.push_str(&regex::escape(&n.to_string())),
                None => inner.push_str("\\\\"),
            }
            i += 2;
            continue;
        }
        match c {
            '[' | '&' | '~' => {
                inner.push('\\');
                inner.push(c);
            }
            _ => inner.push(c),
        }
        i += 1;
    }
    if i >= chars.len() {
        out.push_str("\\[");
        return Ok(start);
    }
    out.push('[');
    out.push_str(&inner);
    out.push(']');
    Ok(i + 1)
}

/// A literal text as a Vim pattern (for `*`: `\<word\>`).
pub fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\/.*$^~[]".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(p: &str) -> String {
        translate(p).unwrap().source
    }

    #[test]
    fn magic_patterns() {
        let cases = [
            ("foo", "foo"),
            ("a.c", "a.c"),
            ("a\\.c", "a\\.c"),
            ("\\(ab\\)\\+", "(ab)+"),
            ("a\\|b", "a|b"),
            ("x\\{2,3}", "x{2,3}"),
            ("x\\{-}", "x*?"),
            ("x\\{,3}", "x{0,3}"),
            ("\\<word\\>", "\\bword\\b"),
            ("(a)+?", "\\(a\\)\\+\\?"),
            ("^ab$", "^ab$"),
            ("a^b$c", "a\\^b\\$c"),
            ("*a", "\\*a"),
            ("[a-z]\\+", "[a-z]+"),
            ("[^]x]", "[^\\]x]"),
            ("[", "\\["),
            ("\\a\\u\\d", "[A-Za-z][A-Z]\\d"),
            ("\\v(a|b)+<x>", "(a|b)+\\bx\\b"),
            ("\\v\\(", "\\("),
            ("\\Va.b", "a\\.b"),
            ("\\%(a\\)", "(?:a)"),
            ("a\\_sb", "a[\\s\\n]b"),
            ("{}", "\\{\\}"),
            ("\\/", "/"),
        ];
        for (vim, rust) in cases {
            assert_eq!(tr(vim), rust, "{vim}");
            regex::Regex::new(&tr(vim)).unwrap();
        }
    }

    #[test]
    fn case_and_errors() {
        let p = translate("\\cFoo").unwrap();
        assert_eq!(p.case, Some(false));
        assert!(p.has_upper);
        assert!(!translate("foo\\n").unwrap().has_upper);
        assert!(translate("\\(a\\)\\1").is_err());
        assert!(translate("a\\zsb").is_err());
        assert_eq!(escape("a.b*"), "a\\.b\\*");
    }
}
