//! Completion items for a manifest, from a [`Context`] and the data it needs: crate names,
//! versions, features, a dependency's keys, table headers and `[package]`'s keys.
//!
//! An item carries the text it inserts as an LSP snippet (`$0` is where the caret lands), the
//! char range it replaces and whether accepting it should ask for the version next (a crate
//! name typed as a new key goes in as `name = "|"`).

use crate::context::Context;
use crate::index::CrateInfo;
use crate::manifest::Manifest;
use crate::names::NameCandidate;
use crate::versions::{feature_candidates, release_for, version_candidates};
use std::ops::Range;

/// One completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    /// The snippet that goes in: plain text with at most one `$0`.
    pub insert: String,
    /// Grey text at the row's end: a crate's description, a key's value shape.
    pub detail: Option<String>,
    /// The chars it replaces.
    pub replace: Range<usize>,
    /// Ask for the version's completion once this is in.
    pub then_versions: bool,
}

/// What a context needs looked up before its items can be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// Nothing: the items are fixed lists.
    Nothing,
    /// Crate names for a prefix.
    Names(String),
    /// One crate's versions.
    Crate(String),
}

pub fn need(context: &Context) -> Need {
    match context {
        Context::DependencyName { prefix, .. } => Need::Names(prefix.clone()),
        Context::Version { crate_name, .. } | Context::Feature { crate_name, .. } => {
            Need::Crate(crate_name.clone())
        }
        _ => Need::Nothing,
    }
}

/// What was looked up.
#[derive(Clone, Copy, Debug, Default)]
pub struct Data<'a> {
    pub names: &'a [NameCandidate],
    pub info: Option<&'a CrateInfo>,
}

const DEPENDENCY_KEYS: &[(&str, &str)] = &[
    ("version", "version = \"$0\""),
    ("features", "features = [$0]"),
    ("optional", "optional = true$0"),
    ("default-features", "default-features = false$0"),
    ("package", "package = \"$0\""),
    ("path", "path = \"$0\""),
    ("git", "git = \"$0\""),
    ("branch", "branch = \"$0\""),
    ("tag", "tag = \"$0\""),
    ("rev", "rev = \"$0\""),
    ("workspace", "workspace = true$0"),
    ("registry", "registry = \"$0\""),
];

const PACKAGE_KEYS: &[(&str, &str)] = &[
    ("name", "name = \"$0\""),
    ("version", "version = \"$0\""),
    ("edition", "edition = \"$0\""),
    ("rust-version", "rust-version = \"$0\""),
    ("description", "description = \"$0\""),
    ("license", "license = \"$0\""),
    ("license-file", "license-file = \"$0\""),
    ("authors", "authors = [$0]"),
    ("repository", "repository = \"$0\""),
    ("homepage", "homepage = \"$0\""),
    ("documentation", "documentation = \"$0\""),
    ("readme", "readme = \"$0\""),
    ("keywords", "keywords = [$0]"),
    ("categories", "categories = [$0]"),
    ("publish", "publish = false$0"),
    ("build", "build = \"$0\""),
    ("links", "links = \"$0\""),
    ("exclude", "exclude = [$0]"),
    ("include", "include = [$0]"),
    ("default-run", "default-run = \"$0\""),
    ("autobins", "autobins = false$0"),
    ("resolver", "resolver = \"$0\""),
];

const WORKSPACE_KEYS: &[(&str, &str)] = &[
    ("members", "members = [$0]"),
    ("default-members", "default-members = [$0]"),
    ("exclude", "exclude = [$0]"),
    ("resolver", "resolver = \"$0\""),
];

const TABLES: &[&str] = &[
    "package",
    "dependencies",
    "dev-dependencies",
    "build-dependencies",
    "features",
    "lib",
    "workspace",
    "target",
    "profile",
    "patch",
    "lints",
    "badges",
];

const DEPENDENCY_TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

const WORKSPACE_TABLES: &[&str] = &["dependencies", "package", "lints", "metadata"];

/// Whether an `=` follows the char range on its line (past blanks and a closing quote).
fn assigned(text: &str, range: &Range<usize>) -> bool {
    text.chars()
        .skip(range.end)
        .take_while(|&c| c != '\n')
        .find(|c| !matches!(c, ' ' | '\t' | '"' | '\''))
        == Some('=')
}

fn quoted(s: &str, quoted: bool) -> String {
    if quoted {
        s.to_string()
    } else {
        format!("\"{s}\"")
    }
}

/// The detail shown for a crate name: its description on one line, cut short.
fn short(description: &str) -> String {
    let one: String = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 60 {
        format!("{}…", one.chars().take(59).collect::<String>().trim_end())
    } else {
        one
    }
}

/// The items for a context, in the order to show them.
pub fn items(text: &str, context: &Context, data: Data) -> Vec<Item> {
    let item = |label: &str, insert: String, detail: Option<String>, replace: &Range<usize>| Item {
        label: label.to_string(),
        insert,
        detail,
        replace: replace.clone(),
        then_versions: false,
    };
    match context {
        Context::DependencyName {
            range, in_header, ..
        } => {
            let new_key = !in_header && !assigned(text, range);
            data.names
                .iter()
                .map(|n| Item {
                    label: n.name.clone(),
                    insert: if new_key {
                        format!("{} = \"$0\"", n.name)
                    } else {
                        n.name.clone()
                    },
                    detail: n
                        .description
                        .as_deref()
                        .map(short)
                        .or_else(|| n.version.clone()),
                    replace: range.clone(),
                    then_versions: new_key,
                })
                .collect()
        }
        Context::Version {
            prefix,
            range,
            quoted: q,
            ..
        } => data
            .info
            .map(|info| {
                version_candidates(info, prefix)
                    .into_iter()
                    .map(|v| item(&v, quoted(&v, *q), None, range))
                    .collect()
            })
            .unwrap_or_default(),
        Context::Feature {
            section,
            name,
            prefix,
            range,
            quoted: q,
            present,
            ..
        } => {
            let Some(info) = data.info else {
                return Vec::new();
            };
            let manifest = Manifest::parse(text);
            let requirement = manifest
                .find(section, name)
                .and_then(|d| d.version.as_ref())
                .map(|v| v.value.clone());
            let Some(release) = release_for(info, requirement.as_deref()) else {
                return Vec::new();
            };
            feature_candidates(release, prefix, present)
                .into_iter()
                .map(|f| item(&f, quoted(&f, *q), None, range))
                .collect()
        }
        Context::DependencyKey { range, .. } => keys(text, DEPENDENCY_KEYS, range),
        Context::Key { table, range, .. } => match table.as_slice() {
            [t] if t == "package" => keys(text, PACKAGE_KEYS, range),
            [t] if t == "workspace" => keys(text, WORKSPACE_KEYS, range),
            _ => Vec::new(),
        },
        Context::Header { table, range, .. } => {
            let names: &[&str] = match table.as_slice() {
                [] => TABLES,
                [t, _] if t == "target" => DEPENDENCY_TABLES,
                [t] if t == "workspace" => WORKSPACE_TABLES,
                _ => &[],
            };
            names
                .iter()
                .map(|n| item(n, n.to_string(), None, range))
                .collect()
        }
    }
}

fn keys(text: &str, list: &[(&str, &str)], range: &Range<usize>) -> Vec<Item> {
    let bare = assigned(text, range);
    list.iter()
        .map(|(key, snippet)| {
            let shape = snippet[key.len()..].trim_start().replace("$0", "");
            Item {
                label: key.to_string(),
                insert: if bare {
                    key.to_string()
                } else {
                    snippet.to_string()
                },
                detail: Some(shape),
                replace: range.clone(),
                then_versions: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::context;
    use crate::index::parse_index;
    use crate::index::tests::SEMVER;
    use crate::names::NameSource;

    fn at(marked: &str) -> (String, Context) {
        let caret = marked.chars().position(|c| c == '|').unwrap();
        let text: String = marked.chars().filter(|&c| c != '|').collect();
        let c = context(&text, caret).unwrap();
        (text, c)
    }

    fn names() -> Vec<NameCandidate> {
        vec![NameCandidate {
            name: "semver".into(),
            description: Some(
                "Parser and evaluator for Cargo's flavor of Semantic Versioning, with a long tail"
                    .into(),
            ),
            version: Some("1.0.28".into()),
            source: NameSource::Local,
        }]
    }

    #[test]
    fn crate_names() {
        let n = names();
        let (text, c) = at("[dependencies]\nsem|");
        assert_eq!(need(&c), Need::Names("sem".into()));
        let got = items(
            &text,
            &c,
            Data {
                names: &n,
                info: None,
            },
        );
        assert_eq!(got[0].insert, "semver = \"$0\"");
        assert!(got[0].then_versions);
        assert_eq!(got[0].replace, 15..18);
        assert_eq!(
            got[0].detail.as_deref(),
            Some("Parser and evaluator for Cargo's flavor of Semantic Version…")
        );
        // Renaming an existing key, or in a header: the name alone.
        for marked in ["[dependencies]\nsem| = \"1\"", "[dependencies.sem|]"] {
            let (text, c) = at(marked);
            let got = items(
                &text,
                &c,
                Data {
                    names: &n,
                    info: None,
                },
            );
            assert_eq!(got[0].insert, "semver");
            assert!(!got[0].then_versions);
        }
    }

    #[test]
    fn versions_and_features() {
        let info = parse_index(SEMVER).unwrap();
        let data = Data {
            names: &[],
            info: Some(&info),
        };
        let (text, c) = at("[dependencies]\nsemver = \"1.0.2|\"");
        assert_eq!(need(&c), Need::Crate("semver".into()));
        let labels: Vec<_> = items(&text, &c, data)
            .into_iter()
            .map(|i| i.insert)
            .collect();
        assert_eq!(labels, ["1.0.28", "1.0.27"]);
        let (text, c) = at("[dependencies]\nsemver = |");
        let first = items(&text, &c, data).remove(0);
        assert_eq!(
            (first.label.as_str(), first.insert.as_str()),
            ("1.0.28", "\"1.0.28\"")
        );
        let (text, c) = at("[dependencies]\nsemver = { version = \"0.9\", features = [\"|\"] }");
        let f: Vec<_> = items(&text, &c, data)
            .into_iter()
            .map(|i| i.label)
            .collect();
        assert_eq!(f, ["ci", "default", "serde"]);
        let (text, c) = at("[dependencies]\nsemver = { version = \"1\", features = [\"std\", |] }");
        let f: Vec<_> = items(&text, &c, data)
            .into_iter()
            .map(|i| i.insert)
            .collect();
        assert_eq!(f, ["\"default\"", "\"serde\""]);
        assert!(items(&text, &c, Data::default()).is_empty());
    }

    #[test]
    fn keys_and_tables() {
        let (text, c) = at("[dependencies]\nserde = { version = \"1\", fe| }");
        let i = items(&text, &c, Data::default());
        let f = i.iter().find(|i| i.label == "features").unwrap();
        assert_eq!(f.insert, "features = [$0]");
        assert_eq!(f.detail.as_deref(), Some("= []"));
        let (text, c) = at("[dependencies.serde]\nopt| = true");
        let i = items(&text, &c, Data::default());
        assert_eq!(
            i.iter().find(|i| i.label == "optional").unwrap().insert,
            "optional"
        );
        let (text, c) = at("[package]\ned|");
        let i = items(&text, &c, Data::default());
        assert!(i.iter().any(|i| i.insert == "edition = \"$0\""));
        let (text, c) = at("[dev-|");
        let i: Vec<_> = items(&text, &c, Data::default())
            .into_iter()
            .map(|i| i.label)
            .collect();
        assert!(i.contains(&"dev-dependencies".to_string()));
        let (text, c) = at("[target.'cfg(unix)'.|]");
        let i: Vec<_> = items(&text, &c, Data::default())
            .into_iter()
            .map(|i| i.label)
            .collect();
        assert_eq!(i, DEPENDENCY_TABLES);
        let (text, c) = at("[lib]\npa|");
        assert!(items(&text, &c, Data::default()).is_empty());
    }
}
