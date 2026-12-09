//! Versions and ranges as npm reads them (the grammar of npm's `semver`
//! package), with no dependency: `engines.node` is matched here, and
//! `weep-npm` matches a `package.json`'s dependencies with the same code.
//!
//! A [`Range`] is `||`-separated sets of comparators; a version satisfies
//! it when it passes every comparator of one set. What a set is written as:
//! `1.2.3`, a partial version (`1`, `1.2`, `1.x`, `*`), `^` and `~` (also
//! `~>`), the comparisons `<`, `<=`, `>`, `>=`, `=`, a hyphen range
//! (`1.2 - 2`), several of these separated by spaces. A leading `v` or `=`
//! is read past, and a space may follow an operator.
//!
//! npm's rule for pre-releases holds: a version with a pre-release tag
//! satisfies a set only when one of the set's comparators names a
//! pre-release of the same `major.minor.patch`.

use std::cmp::Ordering;
use std::fmt;

/// One part of a pre-release tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Id {
    Number(u64),
    Text(String),
}

impl Ord for Id {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Id::Number(a), Id::Number(b)) => a.cmp(b),
            (Id::Number(_), Id::Text(_)) => Ordering::Less,
            (Id::Text(_), Id::Number(_)) => Ordering::Greater,
            (Id::Text(a), Id::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Id {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A version: `major.minor.patch` with an optional pre-release tag. Build
/// metadata (`+...`) is read and dropped, as it takes no part in matching.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<Id>,
}

impl std::hash::Hash for Id {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Id::Number(n) => n.hash(state),
            Id::Text(t) => t.hash(state),
        }
    }
}

impl Version {
    pub fn new(major: u64, minor: u64, patch: u64) -> Version {
        Version {
            major,
            minor,
            patch,
            pre: Vec::new(),
        }
    }

    /// `1.2.3`, `v1.2.3`, `1.2.3-beta.1`, `1.2.3+build`; nothing shorter.
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim();
        let text = text.strip_prefix('=').unwrap_or(text).trim_start();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let text = text.split_once('+').map_or(text, |(v, _)| v);
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let mut number = || -> Option<u64> {
            let part = parts.next()?;
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let (major, minor, patch) = (number()?, number()?, number()?);
        if parts.next().is_some() {
            return None;
        }
        Some(Version {
            major,
            minor,
            patch,
            pre: match pre {
                Some(pre) => parse_pre(pre)?,
                None => Vec::new(),
            },
        })
    }

    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    fn core(&self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }
}

fn parse_pre(text: &str) -> Option<Vec<Id>> {
    text.split('.')
        .map(|part| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return None;
            }
            Some(match part.parse::<u64>() {
                Ok(n) if part.bytes().all(|b| b.is_ascii_digit()) => Id::Number(n),
                _ => Id::Text(part.to_string()),
            })
        })
        .collect()
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core().cmp(&other.core()).then_with(|| {
            match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // A release is above its pre-releases.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            }
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for (ix, id) in self.pre.iter().enumerate() {
            f.write_str(if ix == 0 { "-" } else { "." })?;
            match id {
                Id::Number(n) => write!(f, "{n}")?,
                Id::Text(t) => f.write_str(t)?,
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Less,
    LessEq,
    Greater,
    GreaterEq,
    Exact,
}

/// One comparison against a full version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparator {
    pub op: Op,
    pub version: Version,
}

impl Comparator {
    fn passes(&self, v: &Version) -> bool {
        let order = v.cmp(&self.version);
        match self.op {
            Op::Less => order == Ordering::Less,
            Op::LessEq => order != Ordering::Greater,
            Op::Greater => order == Ordering::Greater,
            Op::GreaterEq => order != Ordering::Less,
            Op::Exact => order == Ordering::Equal,
        }
    }
}

/// A range: the sets between `||`, each a list of comparators that must
/// all pass. An empty set passes every release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    pub sets: Vec<Vec<Comparator>>,
}

/// A version with parts left out or written `x`, `X` or `*`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Partial {
    major: Option<u64>,
    minor: Option<u64>,
    patch: Option<u64>,
    pre: Vec<Id>,
}

impl Partial {
    fn parse(text: &str) -> Option<Partial> {
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let text = text.split_once('+').map_or(text, |(v, _)| v);
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let mut part = |first: bool| -> Option<Option<u64>> {
            match parts.next() {
                None if first => None,
                None => Some(None),
                Some("x" | "X" | "*") => Some(None),
                // The whole range may be empty: any version.
                Some("") if first && text.is_empty() => Some(None),
                Some("") => None,
                Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => p.parse().ok().map(Some),
                Some(_) => None,
            }
        };
        let major = part(true)?;
        let minor = part(false)?;
        let patch = part(false)?;
        if parts.next().is_some() {
            return None;
        }
        // What follows a wildcard is a wildcard.
        let minor = major.and(minor);
        let patch = minor.and(patch);
        let pre = match (pre, patch) {
            (Some(pre), Some(_)) => parse_pre(pre)?,
            (Some(_), None) => return None,
            (None, _) => Vec::new(),
        };
        Some(Partial {
            major,
            minor,
            patch,
            pre,
        })
    }

    /// The lowest version it names.
    fn floor(&self) -> Version {
        Version {
            major: self.major.unwrap_or(0),
            minor: self.minor.unwrap_or(0),
            patch: self.patch.unwrap_or(0),
            pre: self.pre.clone(),
        }
    }

    /// The first version above everything it names, as an exclusive bound
    /// (`2.0.0-0` for `1`), or `None` for `*`.
    fn ceiling(&self) -> Option<Version> {
        let (major, minor) = (self.major?, self.minor);
        Some(match (minor, self.patch) {
            (None, _) => below(major + 1, 0, 0),
            (Some(minor), None) => below(major, minor + 1, 0),
            (Some(minor), Some(patch)) => below(major, minor, patch + 1),
        })
    }

    fn is_full(&self) -> bool {
        self.patch.is_some()
    }
}

/// `major.minor.patch-0`: the exclusive upper bound that also keeps out the
/// pre-releases of `major.minor.patch`.
fn below(major: u64, minor: u64, patch: u64) -> Version {
    Version {
        major,
        minor,
        patch,
        pre: vec![Id::Number(0)],
    }
}

fn cmp(op: Op, version: Version) -> Comparator {
    Comparator { op, version }
}

/// A set nothing passes (`>*`, `<*`).
fn nothing() -> Vec<Comparator> {
    vec![cmp(Op::Less, below(0, 0, 0))]
}

impl Range {
    /// Parses a range; `None` for text npm would not read as one (a tag, a
    /// URL, a path).
    pub fn parse(text: &str) -> Option<Range> {
        let sets = text
            .split("||")
            .map(|set| parse_set(set.trim()))
            .collect::<Option<Vec<_>>>()?;
        Some(Range { sets })
    }

    /// Whether `version` satisfies the range.
    pub fn matches(&self, version: &Version) -> bool {
        self.sets.iter().any(|set| {
            if !set.iter().all(|c| c.passes(version)) {
                return false;
            }
            // A pre-release passes only where the set asks for one of the
            // same version.
            !version.is_prerelease()
                || set
                    .iter()
                    .any(|c| c.version.is_prerelease() && c.version.core() == version.core())
        })
    }

    /// The highest of `versions` that satisfies the range.
    pub fn max_satisfying<'a>(
        &self,
        versions: impl IntoIterator<Item = &'a Version>,
    ) -> Option<&'a Version> {
        versions.into_iter().filter(|v| self.matches(v)).max()
    }

    /// The version, when the range is one exact version (`1.2.3`, `=1.2.3`).
    pub fn exact(&self) -> Option<&Version> {
        match self.sets.as_slice() {
            [set] => match set.as_slice() {
                [Comparator {
                    op: Op::Exact,
                    version,
                }] => Some(version),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The words of one set, with a space after an operator taken out, so that
/// `>= 1.2` is one word.
fn words(set: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut glue = false;
    for word in set.split_whitespace() {
        if glue {
            if let Some(last) = out.last_mut() {
                last.push_str(word);
            }
        } else {
            out.push(word.to_string());
        }
        glue = matches!(word, "<" | "<=" | ">" | ">=" | "=" | "^" | "~" | "~>");
    }
    out
}

fn parse_set(set: &str) -> Option<Vec<Comparator>> {
    let words = words(set);
    if words.is_empty() {
        return Some(Vec::new());
    }
    // A hyphen range stands alone in its set.
    if words.iter().any(|w| w == "-") {
        let [low, _, high] = words.as_slice() else {
            return None;
        };
        let low = Partial::parse(low)?;
        let high = Partial::parse(high)?;
        let mut out = vec![cmp(Op::GreaterEq, low.floor())];
        if high.is_full() {
            out.push(cmp(Op::LessEq, high.floor()));
        } else if let Some(ceiling) = high.ceiling() {
            out.push(cmp(Op::Less, ceiling));
        }
        return Some(out);
    }
    let mut out = Vec::new();
    for word in &words {
        out.extend(parse_simple(word)?);
    }
    Some(out)
}

fn parse_simple(word: &str) -> Option<Vec<Comparator>> {
    let (op, rest) = if let Some(rest) = word.strip_prefix("~>") {
        ("~", rest)
    } else if let Some(rest) = word.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = word.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = word.strip_prefix(['^', '~', '<', '>', '=']) {
        (&word[..1], rest)
    } else {
        ("", word)
    };
    if rest.is_empty() {
        return None;
    }
    let p = Partial::parse(rest)?;
    let wild = p.major.is_none();
    Some(match op {
        "" | "=" => match p.ceiling() {
            _ if p.is_full() => vec![cmp(Op::Exact, p.floor())],
            Some(ceiling) => vec![cmp(Op::GreaterEq, p.floor()), cmp(Op::Less, ceiling)],
            None => Vec::new(),
        },
        "~" => match (p.minor, p.ceiling()) {
            _ if wild => Vec::new(),
            // `~1.2.3` and `~1.2` stay within the minor, `~1` within the major.
            (Some(minor), _) => vec![
                cmp(Op::GreaterEq, p.floor()),
                cmp(Op::Less, below(p.major?, minor + 1, 0)),
            ],
            (None, ceiling) => vec![cmp(Op::GreaterEq, p.floor()), cmp(Op::Less, ceiling?)],
        },
        "^" => {
            if wild {
                return Some(Vec::new());
            }
            let major = p.major?;
            // Up to the next change of the leftmost part that is not zero,
            // among the parts written.
            let ceiling = match (major, p.minor, p.patch) {
                (0, Some(0), Some(patch)) => below(0, 0, patch + 1),
                (0, Some(minor), _) => below(0, minor + 1, 0),
                _ => below(major + 1, 0, 0),
            };
            vec![cmp(Op::GreaterEq, p.floor()), cmp(Op::Less, ceiling)]
        }
        ">" => match p.ceiling() {
            _ if p.is_full() => vec![cmp(Op::Greater, p.floor())],
            // Above everything the partial names, the next version's
            // pre-releases left out (npm's `>1.2` is `>=1.3.0`).
            Some(mut ceiling) => {
                ceiling.pre.clear();
                vec![cmp(Op::GreaterEq, ceiling)]
            }
            None => nothing(),
        },
        ">=" => {
            if wild {
                Vec::new()
            } else {
                vec![cmp(Op::GreaterEq, p.floor())]
            }
        }
        "<" => {
            if wild {
                nothing()
            } else if p.is_full() {
                vec![cmp(Op::Less, p.floor())]
            } else {
                let mut floor = p.floor();
                floor.pre = vec![Id::Number(0)];
                vec![cmp(Op::Less, floor)]
            }
        }
        "<=" => match p.ceiling() {
            _ if p.is_full() => vec![cmp(Op::LessEq, p.floor())],
            Some(ceiling) => vec![cmp(Op::Less, ceiling)],
            None => Vec::new(),
        },
        _ => return None,
    })
}

/// Whether `version` (as a tool prints it: `v24.1.0`) satisfies `range`;
/// `None` when either does not parse.
pub fn satisfies(version: &str, range: &str) -> Option<bool> {
    Some(Range::parse(range)?.matches(&Version::parse(version)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    fn yes(range: &str, version: &str) {
        assert_eq!(
            satisfies(version, range),
            Some(true),
            "{version} in {range}"
        );
    }

    fn no(range: &str, version: &str) {
        assert_eq!(
            satisfies(version, range),
            Some(false),
            "{version} in {range}"
        );
    }

    #[test]
    fn versions_parse_print_and_order() {
        assert_eq!(v("v1.2.3").to_string(), "1.2.3");
        assert_eq!(v("1.2.3-beta.1+sha.5").to_string(), "1.2.3-beta.1");
        assert_eq!(v("=1.0.0"), Version::new(1, 0, 0));
        for bad in [
            "1.2", "1", "", "a.b.c", "1.2.3.4", "1.2.x", "1.2.3-", "latest",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        let order = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "2.0.0-0",
            "2.0.0",
            "10.0.0",
        ];
        for pair in order.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn caret_ranges() {
        yes("^1.2.3", "1.2.3");
        yes("^1.2.3", "1.9.0");
        no("^1.2.3", "2.0.0");
        no("^1.2.3", "1.2.2");
        yes("^0.2.3", "0.2.9");
        no("^0.2.3", "0.3.0");
        yes("^0.0.3", "0.0.3");
        no("^0.0.3", "0.0.4");
        yes("^1.2.x", "1.9.9");
        no("^1.2.x", "1.1.9");
        yes("^0.0.x", "0.0.7");
        no("^0.0.x", "0.1.0");
        yes("^0.0", "0.0.9");
        yes("^1.x", "1.5.0");
        yes("^0.x", "0.9.0");
        no("^0.x", "1.0.0");
        yes("^1", "1.0.0");
        yes("^ 1.2.3", "1.4.0");
        yes("^v1.2.3", "1.4.0");
    }

    #[test]
    fn tilde_ranges() {
        yes("~1.2.3", "1.2.9");
        no("~1.2.3", "1.3.0");
        no("~1.2.3", "1.2.2");
        yes("~1.2", "1.2.0");
        no("~1.2", "1.3.0");
        yes("~1", "1.9.9");
        no("~1", "2.0.0");
        yes("~0.2.3", "0.2.4");
        yes("~>1.2.3", "1.2.4");
        yes("~0", "0.9.0");
    }

    #[test]
    fn partial_versions_and_wildcards() {
        for range in ["*", "", "x", "X", ">=0.0.0"] {
            yes(range, "0.0.0");
            yes(range, "99.1.2");
        }
        yes("1", "1.9.9");
        no("1", "2.0.0");
        yes("1.x", "1.0.0");
        yes("1.2.x", "1.2.9");
        no("1.2.x", "1.3.0");
        yes("1.2", "1.2.5");
        yes("1.2.*", "1.2.5");
        yes("1.2.3", "1.2.3");
        no("1.2.3", "1.2.4");
        yes("=1.2.3", "1.2.3");
        yes("v1.2.3", "1.2.3");
        assert_eq!(Range::parse("1.2.3").unwrap().exact(), Some(&v("1.2.3")));
        assert_eq!(Range::parse("^1.2.3").unwrap().exact(), None);
    }

    #[test]
    fn comparisons_and_their_partial_forms() {
        yes(">=1.2.3", "1.2.3");
        no(">1.2.3", "1.2.3");
        yes(">1.2.3", "1.2.4");
        yes("<2", "1.9.9");
        no("<2", "2.0.0");
        yes("<=2", "2.9.9");
        no("<=2", "3.0.0");
        yes(">1", "2.0.0");
        no(">1", "1.9.9");
        yes(">1.2", "1.3.0");
        no(">1.2", "1.2.9");
        // A partial's `>` admits no pre-release of the next version, as
        // npm's `>1.2` is `>=1.3.0`.
        no(">1.2", "1.3.0-beta.1");
        no(">1", "2.0.0-rc.1");
        yes(">1", "2.0.0");
        yes(">=1.2", "1.2.0");
        yes("<=1.2", "1.2.9");
        no("<=1.2", "1.3.0");
        yes(">= 18", "24.1.0");
        yes(">=18.0.0 <21", "20.11.0");
        no(">=18.0.0 <21", "21.0.0");
        yes(">= 1.2.3 < 2", "1.5.0");
        no(">*", "1.0.0");
        no("<*", "1.0.0");
    }

    #[test]
    fn hyphens_and_alternatives() {
        yes("1.2.3 - 2.3.4", "2.3.4");
        no("1.2.3 - 2.3.4", "2.3.5");
        yes("1.2 - 2.3.4", "1.2.0");
        yes("1.2.3 - 2.3", "2.3.9");
        no("1.2.3 - 2.3", "2.4.0");
        yes("1.2.3 - 2", "2.9.9");
        yes("^18 || ^20 || >=22", "20.1.0");
        no("^18 || ^20 || >=22", "19.1.0");
        yes("^18 || ^20 || >=22", "24.0.0");
        yes("1.x || >=2.5.0 || 5.0.0 - 7.2.3", "2.6.0");
        no("1.x || >=2.5.0", "2.4.9");
    }

    #[test]
    fn a_prerelease_passes_only_where_one_is_asked_for() {
        no("^1.2.3", "1.3.0-beta.1");
        no("*", "1.0.0-rc.1");
        yes(">=1.2.3-beta.1", "1.2.3-beta.2");
        no(">=1.2.3-beta.1", "1.3.0-beta.2");
        yes(">=1.2.3-beta.1", "1.3.0");
        yes("^1.2.3-beta.1", "1.2.3-beta.4");
        yes("1.2.3-beta.1", "1.2.3-beta.1");
        no("^1.2.3", "2.0.0-alpha");
        no("<2", "2.0.0-alpha");
    }

    #[test]
    fn what_is_no_range() {
        for text in [
            "latest",
            "next",
            "workspace:*",
            "npm:left-pad@^1",
            "file:../x",
            "git+https://example.com/x.git",
            "github:user/repo",
            "user/repo",
            "http://example.com/x.tgz",
            "1.2.3 - ",
            "^^1",
            "^",
            "1.2.3.4",
        ] {
            assert_eq!(Range::parse(text), None, "{text}");
        }
    }

    #[test]
    fn the_highest_that_satisfies() {
        let all: Vec<Version> = ["1.0.0", "1.4.2", "1.9.0", "2.0.0-rc.1", "2.0.0", "2.1.0"]
            .iter()
            .map(|t| v(t))
            .collect();
        let max = |range: &str| {
            Range::parse(range)
                .unwrap()
                .max_satisfying(&all)
                .map(|v| v.to_string())
        };
        assert_eq!(max("^1").as_deref(), Some("1.9.0"));
        assert_eq!(max("*").as_deref(), Some("2.1.0"));
        assert_eq!(max("~1.4").as_deref(), Some("1.4.2"));
        assert_eq!(max("^3"), None);
        assert_eq!(max(">=2.0.0-rc.0 <2.0.0").as_deref(), Some("2.0.0-rc.1"));
    }
}
