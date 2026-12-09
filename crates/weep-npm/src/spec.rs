//! What a dependency's value in `package.json` asks for, as npm reads it:
//! a semver range, a distribution tag, a `workspace:` protocol, an `npm:`
//! alias of another package, or something that is not the registry's at
//! all (a git URL, a tarball, a folder, a GitHub shorthand), which the
//! help leaves alone.

use weep_toolchain::node::range::Range;

/// What a dependency asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spec {
    /// A semver range of the registry's versions.
    Range(Range),
    /// A distribution tag (`latest`, `next`).
    Tag(String),
    /// `workspace:*`, `workspace:^`, `workspace:^1.2`: a package of the
    /// same workspace (pnpm, Yarn, Bun).
    Workspace(String),
    /// `npm:<name>@<spec>`: another package under this name.
    Alias { name: String, spec: Box<Spec> },
    /// Not the registry's: `file:`, `link:`, a git or tarball URL, a
    /// GitHub shorthand, pnpm's `catalog:`, `jsr:`, a path.
    Elsewhere,
    /// Nothing npm would read.
    Invalid,
}

const PROTOCOLS: &[&str] = &[
    "file:",
    "link:",
    "portal:",
    "patch:",
    "catalog:",
    "jsr:",
    "git:",
    "git+",
    "git@",
    "http:",
    "https:",
    "github:",
    "gitlab:",
    "bitbucket:",
    "gist:",
    "exec:",
];

impl Spec {
    pub fn parse(text: &str) -> Spec {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("workspace:") {
            return Spec::Workspace(rest.to_string());
        }
        if let Some(rest) = text.strip_prefix("npm:") {
            // `name@spec`, the name maybe scoped (`@scope/name@spec`).
            let split = rest
                .char_indices()
                .skip(1)
                .find(|(_, c)| *c == '@')
                .map(|(ix, _)| ix);
            let (name, spec) = match split {
                Some(ix) => (&rest[..ix], &rest[ix + 1..]),
                None => (rest, ""),
            };
            if name.is_empty() || !valid_name(name) {
                return Spec::Invalid;
            }
            return match Spec::parse(spec) {
                inner @ (Spec::Range(_) | Spec::Tag(_)) => Spec::Alias {
                    name: name.to_string(),
                    spec: Box::new(inner),
                },
                _ => Spec::Invalid,
            };
        }
        if PROTOCOLS.iter().any(|p| text.starts_with(p)) {
            return Spec::Elsewhere;
        }
        // A path, or `user/repo`.
        if text.contains('/') || text.starts_with('.') {
            return Spec::Elsewhere;
        }
        if let Some(range) = Range::parse(text) {
            return Spec::Range(range);
        }
        // What starts like a version and is none is a mistake, not a tag.
        let versionish = text.starts_with(|c: char| c.is_ascii_digit() || "^~<>=*".contains(c))
            || text.contains(' ')
            || text.contains("||");
        if versionish || !valid_tag(text) {
            return Spec::Invalid;
        }
        Spec::Tag(text.to_string())
    }

    /// The package the registry is asked for: the alias's, else `name`.
    pub fn package<'a>(&'a self, name: &'a str) -> &'a str {
        match self {
            Spec::Alias { name, .. } => name,
            _ => name,
        }
    }

    /// The range, of the spec itself or of its alias.
    pub fn range(&self) -> Option<&Range> {
        match self {
            Spec::Range(range) => Some(range),
            Spec::Alias { spec, .. } => spec.range(),
            _ => None,
        }
    }

    /// The tag, of the spec itself or of its alias.
    pub fn tag(&self) -> Option<&str> {
        match self {
            Spec::Tag(tag) => Some(tag),
            Spec::Alias { spec, .. } => spec.tag(),
            _ => None,
        }
    }
}

/// A tag is a word that needs no escaping in a URL.
fn valid_tag(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.!~*'()".contains(c))
}

/// A package's name: lower case, URL-safe, maybe scoped (`@scope/name`),
/// at most 214 chars, not starting with a dot or an underscore.
pub fn valid_name(name: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && !p.starts_with(['.', '_'])
            && p.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.~".contains(c))
    };
    if name.len() > 214 {
        return false;
    }
    match name.strip_prefix('@') {
        Some(scoped) => match scoped.split_once('/') {
            Some((scope, name)) => part(scope) && part(name),
            None => false,
        },
        None => part(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_each_value_asks_for() {
        assert!(matches!(Spec::parse("^1.2.3"), Spec::Range(_)));
        assert!(matches!(Spec::parse(" >=1 <3 || 5.x "), Spec::Range(_)));
        assert!(matches!(Spec::parse("*"), Spec::Range(_)));
        assert!(matches!(Spec::parse(""), Spec::Range(_)));
        assert_eq!(Spec::parse("latest"), Spec::Tag("latest".into()));
        assert_eq!(Spec::parse("next-11"), Spec::Tag("next-11".into()));
        assert_eq!(Spec::parse("workspace:*"), Spec::Workspace("*".into()));
        assert_eq!(
            Spec::parse("workspace:^1.0"),
            Spec::Workspace("^1.0".into())
        );
        for elsewhere in [
            "file:../local",
            "link:../local",
            "git+ssh://git@example.com/x.git#v1",
            "git://example.com/x.git",
            "https://example.com/x-1.0.0.tgz",
            "github:user/repo#semver:^1",
            "user/repo",
            "../sibling",
            "./x.tgz",
            "catalog:",
            "catalog:react18",
            "jsr:^1.0.0",
            "portal:../x",
        ] {
            assert_eq!(Spec::parse(elsewhere), Spec::Elsewhere, "{elsewhere}");
        }
        for invalid in ["1.2.3.4", "^^1", "^1.x.y", "not a tag", "npm:", "npm:Bad@1"] {
            assert_eq!(Spec::parse(invalid), Spec::Invalid, "{invalid}");
        }
    }

    #[test]
    fn an_alias_is_asked_under_its_own_name() {
        let alias = Spec::parse("npm:left-pad@^1.3.0");
        assert_eq!(alias.package("pad"), "left-pad");
        assert!(alias.range().is_some());
        let scoped = Spec::parse("npm:@scope/pkg@next");
        assert_eq!(scoped.package("x"), "@scope/pkg");
        assert_eq!(scoped.tag(), Some("next"));
        // No version: any.
        assert!(Spec::parse("npm:lodash").range().is_some());
        assert!(Spec::parse("npm:@scope/pkg").range().is_some());
        assert_eq!(Spec::parse("^1").package("x"), "x");
        assert_eq!(Spec::parse("npm:x@file:../y"), Spec::Invalid);
    }

    #[test]
    fn names() {
        for good in [
            "left-pad",
            "@scope/pkg",
            "a",
            "socket.io",
            "x_y",
            "@types/node",
        ] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "", "Upper", ".hidden", "_x", "@scope", "@/x", "a b", "a/b", "@a/b/c",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}
