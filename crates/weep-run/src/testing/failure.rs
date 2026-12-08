//! What a failed test's output says: where it panicked (`path:line:col`,
//! for the jump to its line) and, for `assert_eq!`, `assert_ne!` and
//! `assert_matches!`, the two values as text
//! (`run/test/show-comparison-failure` shows them side by side). The
//! formats are std's as rustc 1.95 prints them:
//!
//! ```text
//! thread 'tests::adds' (1007314) panicked at a/src/lib.rs:19:29:
//! assertion `left == right` failed: the custom message
//!   left: 3
//!  right: 4
//! note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
//! ```
//!
//! The thread's id in parentheses came with 1.91; the header without it is
//! read too. A value printed over several lines (a `Debug` that breaks
//! lines, `{:#?}` through a wrapper) continues until the ` right:` line.

use std::path::{Path, PathBuf};

/// A place in a source file as a message prints it, 1-based.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// As printed: relative to the workspace's root for its members,
    /// absolute for a dependency, `/rustc/<hash>/...` for std.
    pub path: String,
    pub line: u32,
    pub column: u32,
}

impl Location {
    /// `path:line:col`; the path may hold colons itself (`C:\a.rs:1:2`).
    pub fn parse(text: &str) -> Option<Location> {
        let mut parts = text.trim().rsplitn(3, ':');
        let column = parts.next()?.parse().ok()?;
        let line = parts.next()?.parse().ok()?;
        let path = parts.next()?;
        if path.is_empty() {
            return None;
        }
        Some(Location {
            path: path.to_string(),
            line,
            column,
        })
    }

    /// The file on disk: the path itself when absolute, else under the
    /// nearest directory from `manifest_dir` upwards that has it (rustc
    /// prints paths against the workspace's root, which the test's package
    /// lies in). `None` for a file that is not there (std's sources).
    pub fn resolve(&self, manifest_dir: &Path) -> Option<PathBuf> {
        let path = Path::new(&self.path);
        if path.is_absolute() {
            return path.is_file().then(|| path.to_path_buf());
        }
        manifest_dir
            .ancestors()
            .map(|dir| dir.join(path))
            .find(|p| p.is_file())
    }
}

/// One panic in a test's output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panic {
    /// The thread's name: the test's, `main` in a doctest.
    pub thread: String,
    pub location: Option<Location>,
    /// Everything after the header up to the backtrace note.
    pub message: String,
}

/// `thread '<name>' (<id>) panicked at <location>:`.
fn panic_header(line: &str) -> Option<(String, Option<Location>)> {
    let rest = line.strip_prefix("thread '")?;
    let at = rest.rfind(" panicked at ")?;
    let who = &rest[..at];
    let name = &who[..who.rfind('\'')?];
    let place = rest[at + " panicked at ".len()..].trim_end();
    let place = place.strip_suffix(':').unwrap_or(place);
    Some((name.to_string(), Location::parse(place)))
}

fn ends_message(line: &str) -> bool {
    line.starts_with("note: run with `RUST_BACKTRACE")
        || line.starts_with("note: Some details are omitted")
        || line == "stack backtrace:"
}

/// The panics in `output`, in order.
pub fn panics(output: &str) -> Vec<Panic> {
    let mut out: Vec<Panic> = Vec::new();
    let mut open = false;
    for line in output.lines() {
        if let Some((thread, location)) = panic_header(line) {
            out.push(Panic {
                thread,
                location,
                message: String::new(),
            });
            open = true;
        } else if open {
            if ends_message(line) {
                open = false;
            } else if let Some(panic) = out.last_mut() {
                panic.message.push_str(line);
                panic.message.push('\n');
            }
        }
    }
    for panic in &mut out {
        let len = panic.message.trim_end().len();
        panic.message.truncate(len);
    }
    out
}

/// Which assertion failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assertion {
    /// `assert_eq!`: `left == right`.
    Eq,
    /// `assert_ne!`: `left != right`.
    Ne,
    /// `assert_matches!`: `left matches right`.
    Matches,
}

/// The two sides of a failed assertion, as their `Debug` printed them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub kind: Assertion,
    pub left: String,
    pub right: String,
    /// The assertion's own message (`assert_eq!(a, b, "why {x}")`).
    pub message: Option<String>,
}

/// The comparison a panic message holds, if it is one of std's.
pub fn comparison(message: &str) -> Option<Comparison> {
    let lines: Vec<&str> = message.lines().collect();
    let first = lines.first()?.strip_prefix("assertion `left ")?;
    let (kind, rest) = [
        ("== right` failed", Assertion::Eq),
        ("!= right` failed", Assertion::Ne),
        ("matches right` failed", Assertion::Matches),
    ]
    .iter()
    .find_map(|(text, kind)| Some((*kind, first.strip_prefix(text)?)))?;
    let left_at = lines.iter().position(|l| l.starts_with("  left: "))?;
    let right_at = left_at
        + 1
        + lines[left_at + 1..]
            .iter()
            .position(|l| l.starts_with(" right: "))?;
    let value = |from: usize, to: usize, prefix: &str| {
        let mut text = lines[from][prefix.len()..].to_string();
        for line in &lines[from + 1..to] {
            text.push('\n');
            text.push_str(line);
        }
        text
    };
    let mut note = rest.strip_prefix(": ").unwrap_or(rest).to_string();
    for line in &lines[1..left_at] {
        note.push('\n');
        note.push_str(line);
    }
    Some(Comparison {
        kind,
        left: value(left_at, right_at, "  left: "),
        right: value(right_at, lines.len(), " right: "),
        message: (!note.is_empty()).then_some(note),
    })
}

/// The text of a value that is a string's `Debug` (`"a\nb"`): what a diff
/// shows line by line. `None` for any other value.
pub fn unquoted(value: &str) -> Option<String> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            // An unescaped quote: not one string literal.
            return None;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            'u' => {
                if chars.next()? != '{' {
                    return None;
                }
                let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Why a test failed, from its captured output and libtest's own note.
/// The two sides as a diff shows them: strings as their text, anything
/// else as printed.
pub fn texts(comparison: &Comparison) -> (String, String) {
    match (unquoted(&comparison.left), unquoted(&comparison.right)) {
        (Some(left), Some(right)) => (left, right),
        _ => (comparison.left.clone(), comparison.right.clone()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub location: Option<Location>,
    pub message: String,
    pub comparison: Option<Comparison>,
}

/// The failure in a test's `output` (and the `message` libtest gave with
/// the result, as for a `should_panic` test that did not panic): the first
/// panic; else libtest's note with its place; else the compiler's first
/// ` --> path:line:col` (a doctest that does not compile); else the text.
pub fn failure(output: &str, message: Option<&str>) -> Option<Failure> {
    if let Some(panic) = panics(output).into_iter().next() {
        return Some(Failure {
            comparison: comparison(&panic.message),
            location: panic.location,
            message: panic.message,
        });
    }
    let note = message
        .into_iter()
        .chain(output.lines())
        .map(|l| l.strip_prefix("note: ").unwrap_or(l))
        .find(|l| l.starts_with("test did not panic as expected"));
    if let Some(note) = note {
        return Some(Failure {
            location: note
                .rsplit_once(" at ")
                .and_then(|(_, p)| Location::parse(p)),
            message: note.to_string(),
            comparison: None,
        });
    }
    let arrow = output
        .lines()
        .find_map(|l| Location::parse(l.trim_start().strip_prefix("--> ")?));
    let text = match message {
        Some(m) if !m.is_empty() => m,
        _ => output.trim(),
    };
    if text.is_empty() && arrow.is_none() {
        return None;
    }
    Some(Failure {
        location: arrow,
        message: text.to_string(),
        comparison: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_location_keeps_the_paths_colons() {
        let at = |path: &str, line, column| Location {
            path: path.into(),
            line,
            column,
        };
        assert_eq!(
            Location::parse("a/src/lib.rs:19:29"),
            Some(at("a/src/lib.rs", 19, 29))
        );
        assert_eq!(
            Location::parse(r"C:\w\src\lib.rs:1:2"),
            Some(at(r"C:\w\src\lib.rs", 1, 2))
        );
        assert_eq!(Location::parse("src/lib.rs:19"), None);
        assert_eq!(Location::parse("boom"), None);
    }

    #[test]
    fn a_relative_location_is_found_from_the_package_upwards() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("crates/a");
        std::fs::create_dir_all(package.join("src")).unwrap();
        std::fs::write(package.join("src/lib.rs"), "").unwrap();
        let at = |path: &str| Location {
            path: path.into(),
            line: 1,
            column: 1,
        };
        let file = package.join("src/lib.rs");
        // Against the workspace's root, and against the package itself.
        assert_eq!(
            at("crates/a/src/lib.rs").resolve(&package),
            Some(file.clone())
        );
        assert_eq!(at("src/lib.rs").resolve(&package), Some(file.clone()));
        assert_eq!(
            at(file.to_str().unwrap()).resolve(&package),
            Some(file.clone())
        );
        assert_eq!(
            at("/rustc/abc/library/core/src/ops/function.rs").resolve(&package),
            None
        );
    }

    #[test]
    fn panics_are_read_with_and_without_the_threads_id() {
        let output = "before\n\nthread 'tests::a' (1007314) panicked at a/src/lib.rs:19:29:\nboom\nand more\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\nafter\nthread 'tests::b' panicked at src/x.rs:2:3:\nsecond\n";
        let found = panics(output);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].thread, "tests::a");
        assert_eq!(found[0].message, "boom\nand more");
        assert_eq!(
            found[0].location,
            Location::parse("a/src/lib.rs:19:29"),
            "{found:?}"
        );
        assert_eq!(found[1].thread, "tests::b");
        assert_eq!(found[1].message, "second");
        assert_eq!(found[1].location.as_ref().unwrap().line, 2);
    }

    #[test]
    fn std_assertions_give_both_sides() {
        let eq = comparison("assertion `left == right` failed\n  left: 3\n right: 4").unwrap();
        assert_eq!(
            (eq.kind, eq.left.as_str(), eq.right.as_str(), eq.message),
            (Assertion::Eq, "3", "4", None)
        );
        let ne =
            comparison("assertion `left != right` failed: sum of 1\nand 2\n  left: 3\n right: 3")
                .unwrap();
        assert_eq!(ne.kind, Assertion::Ne);
        assert_eq!(ne.message.as_deref(), Some("sum of 1\nand 2"));
        let matches =
            comparison("assertion `left matches right` failed\n  left: Some(1)\n right: None")
                .unwrap();
        assert_eq!(matches.kind, Assertion::Matches);
        assert_eq!(comparison("assertion failed: x > 1"), None);
        assert_eq!(comparison("boom"), None);
    }

    #[test]
    fn a_value_over_several_lines_stays_whole() {
        let message = "assertion `left == right` failed\n  left: P {\n    name: \"x\",\n}\n right: P {\n    name: \"y\",\n}";
        let c = comparison(message).unwrap();
        assert_eq!(c.left, "P {\n    name: \"x\",\n}");
        assert_eq!(c.right, "P {\n    name: \"y\",\n}");
    }

    #[test]
    fn a_strings_debug_is_unquoted() {
        assert_eq!(
            unquoted(r#""line one\nline \"two\"\t\u{e9}\\""#).as_deref(),
            Some("line one\nline \"two\"\t\u{e9}\\")
        );
        assert_eq!(unquoted("3"), None);
        assert_eq!(unquoted(r#""a" + "b""#), None);
    }

    #[test]
    fn a_failure_is_the_first_panic_or_libtests_note() {
        let f = failure(
            "\nthread 'main' (1) panicked at a/src/lib.rs:5:1:\nassertion `left == right` failed\n  left: 3\n right: 4\n",
            None,
        )
        .unwrap();
        assert_eq!(f.location.unwrap().line, 5);
        assert_eq!(f.comparison.unwrap().right, "4");

        let f = failure(
            "",
            Some("test did not panic as expected at a/src/lib.rs:35:32"),
        )
        .unwrap();
        assert_eq!(f.location, Location::parse("a/src/lib.rs:35:32"));
        let f = failure(
            "note: test did not panic as expected at a/src/lib.rs:35:32\n",
            None,
        )
        .unwrap();
        assert_eq!(f.location, Location::parse("a/src/lib.rs:35:32"));

        let f = failure("Error: \"bad\"\n", None).unwrap();
        assert_eq!((f.location, f.message.as_str()), (None, "Error: \"bad\""));

        let f = failure(
            "Couldn't compile the test.\nerror[E0425]: cannot find value `x`\n --> a/src/lib.rs:8:1\n",
            None,
        )
        .unwrap();
        assert_eq!(f.location, Location::parse("a/src/lib.rs:8:1"));
        assert_eq!(failure("", None), None);
    }
}
