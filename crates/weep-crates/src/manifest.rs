//! A manifest's dependencies, read from its text, with the char ranges a completion, a hint or
//! a fix attaches to.
//!
//! Every spelling cargo accepts is one [`Dependency`]: `foo = "1"`, `foo = { version = "1" }`,
//! `[dependencies.foo]` with its keys, dotted keys (`foo.version = "1"`,
//! `dependencies.foo = "1"` at the top), under `[dev-dependencies]`, `[build-dependencies]`
//! (and their old `_` spellings), `[target.'cfg(..)'.dependencies]` and
//! `[workspace.dependencies]`. A half-typed manifest still yields every entry the reader in
//! [`crate::toml`] could recover.

use crate::toml::{self, Chars, Item, Key, Pair, Seg, Value};
use std::ops::Range;

/// Which dependencies table an entry is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Normal,
    Dev,
    Build,
}

/// Where a table of dependencies sits: `[dependencies]`, `[target.X.dependencies]` or
/// `[workspace.dependencies]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Section {
    pub kind: Kind,
    /// The platform of `[target.'cfg(unix)'.dependencies]`, as written (`cfg(unix)`).
    pub target: Option<String>,
    /// `[workspace.dependencies]`.
    pub workspace: bool,
}

/// A string value with its char ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub value: String,
    /// Inside the quotes: what an edit of the value replaces. For a string not yet closed it
    /// runs to the line's end.
    pub range: Range<usize>,
    /// The literal with its quotes.
    pub literal: Range<usize>,
    pub closed: bool,
}

/// A `features = [..]` list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Features {
    pub items: Vec<Text>,
    /// The array, brackets included.
    pub range: Range<usize>,
}

/// Where cargo takes the crate from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// crates.io (`None`) or the named `registry = ".."`.
    Registry(Option<String>),
    /// `path = ".."` (a `version` beside it is for publishing only).
    Path(String),
    /// `git = ".."`.
    Git(String),
    /// `workspace = true`: the version and source are the workspace's.
    Workspace,
}

/// How the entry is spelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `foo = "1"`
    Plain,
    /// `foo = { version = "1" }`
    Inline,
    /// `[dependencies.foo]` followed by its keys.
    Table,
    /// `foo.version = "1"`
    Dotted,
}

/// One dependency of a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    pub section: Section,
    /// The key: the name the code uses.
    pub name: String,
    /// The key's text (inside quotes when quoted), where it is first written.
    pub name_range: Range<usize>,
    /// `package = ".."`: the crate's real name when the key renames it.
    pub package: Option<Text>,
    /// The version requirement.
    pub version: Option<Text>,
    pub features: Option<Features>,
    pub source: Source,
    pub optional: bool,
    pub default_features: Option<bool>,
    pub form: Form,
    /// From the entry's first char to its last, over every statement that makes it up.
    pub range: Range<usize>,
}

impl Dependency {
    /// The crate's name on the registry: `package` when given, else the key.
    pub fn crate_name(&self) -> &str {
        self.package
            .as_ref()
            .map(|p| p.value.as_str())
            .filter(|p| !p.is_empty())
            .unwrap_or(&self.name)
    }

    /// Whether crates.io answers for this entry: a registry dependency on crates.io with a
    /// version requirement.
    pub fn on_crates_io(&self) -> bool {
        self.source == Source::Registry(None) && self.version.is_some()
    }
}

/// The dependencies of one manifest, in the order they are first written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub dependencies: Vec<Dependency>,
}

impl Manifest {
    pub fn parse(text: &str) -> Self {
        let chars = Chars::new(text);
        let mut b = Builder {
            chars: &chars,
            deps: Vec::new(),
        };
        let mut table: Vec<Seg> = Vec::new();
        let mut array = false;
        for item in toml::parse(text) {
            match item {
                Item::Header {
                    key,
                    array: a,
                    range,
                } => {
                    table = key.segs;
                    array = a;
                    if !array {
                        if let Some((section, name, rest)) = classify(&table) {
                            if rest.is_empty() && !name.name.is_empty() {
                                b.dep(&section, name, Form::Table, range);
                            }
                        }
                    }
                }
                Item::Pair(pair) if !array => b.pair(&table, &pair),
                Item::Pair(_) => {}
            }
        }
        let mut deps = b.deps;
        for d in &mut deps {
            d.dep.source = d.source();
        }
        Manifest {
            dependencies: deps.into_iter().map(|d| d.dep).collect(),
        }
    }

    /// The dependency whose entry covers a char offset.
    pub fn at(&self, offset: usize) -> Option<&Dependency> {
        self.dependencies
            .iter()
            .filter(|d| d.range.start <= offset && offset <= d.range.end)
            .min_by_key(|d| d.range.len())
    }

    /// The entry for a key in a section.
    pub fn find(&self, section: &Section, name: &str) -> Option<&Dependency> {
        self.dependencies
            .iter()
            .find(|d| &d.section == section && d.name == name)
    }
}

/// The names cargo reads as a table of dependencies.
fn kind_of(seg: &str) -> Option<Kind> {
    match seg {
        "dependencies" => Some(Kind::Normal),
        "dev-dependencies" | "dev_dependencies" => Some(Kind::Dev),
        "build-dependencies" | "build_dependencies" => Some(Kind::Build),
        _ => None,
    }
}

/// Splits a full key path into the section, the dependency's name segment and the keys
/// under it. `None` when the path is not under a dependencies table or stops at the table.
pub(crate) fn classify(path: &[Seg]) -> Option<(Section, &Seg, &[Seg])> {
    let (section, at) = section_of(path)?;
    let name = path.get(at)?;
    Some((section, name, &path[at + 1..]))
}

/// The section a path starts with and the index of the segment after it.
pub(crate) fn section_of(path: &[Seg]) -> Option<(Section, usize)> {
    let name = |i: usize| path.get(i).map(|s| s.name.as_str());
    if name(0) == Some("target") {
        let kind = kind_of(name(2)?)?;
        let section = Section {
            kind,
            target: Some(path[1].name.clone()),
            workspace: false,
        };
        return Some((section, 3));
    }
    if name(0) == Some("workspace") {
        return (name(1)? == "dependencies").then(|| {
            let section = Section {
                kind: Kind::Normal,
                target: None,
                workspace: true,
            };
            (section, 2)
        });
    }
    let kind = kind_of(name(0)?)?;
    Some((
        Section {
            kind,
            target: None,
            workspace: false,
        },
        1,
    ))
}

struct Building {
    dep: Dependency,
    path: Option<String>,
    git: Option<String>,
    registry: Option<String>,
    workspace: bool,
}

impl Building {
    fn source(&self) -> Source {
        if self.workspace {
            Source::Workspace
        } else if let Some(p) = &self.path {
            Source::Path(p.clone())
        } else if let Some(g) = &self.git {
            Source::Git(g.clone())
        } else {
            Source::Registry(self.registry.clone())
        }
    }
}

struct Builder<'a> {
    chars: &'a Chars,
    deps: Vec<Building>,
}

impl Builder<'_> {
    fn text(&self, s: &toml::Str) -> Text {
        Text {
            value: s.value.clone(),
            range: self.chars.range(&s.content),
            literal: self.chars.range(&s.range),
            closed: s.closed,
        }
    }

    /// The entry for a name in a section, made on first sight.
    fn dep(&mut self, section: &Section, name: &Seg, form: Form, bytes: Range<usize>) -> usize {
        let range = self.chars.range(&bytes);
        if let Some(i) = self
            .deps
            .iter()
            .position(|d| &d.dep.section == section && d.dep.name == name.name)
        {
            let r = &mut self.deps[i].dep.range;
            *r = r.start.min(range.start)..r.end.max(range.end);
            return i;
        }
        self.deps.push(Building {
            dep: Dependency {
                section: section.clone(),
                name: name.name.clone(),
                name_range: self.chars.range(&name.range),
                package: None,
                version: None,
                features: None,
                source: Source::Registry(None),
                optional: false,
                default_features: None,
                form,
                range,
            },
            path: None,
            git: None,
            registry: None,
            workspace: false,
        });
        self.deps.len() - 1
    }

    fn pair(&mut self, table: &[Seg], pair: &Pair) {
        let Some(value) = &pair.value else { return };
        let mut path: Vec<Seg> = table.to_vec();
        path.extend(pair.key.segs.iter().cloned());
        let Some((section, name, rest)) = classify(&path) else {
            return;
        };
        if name.name.is_empty() {
            return;
        }
        // The pair's key reaches past the name when it is dotted: `foo.version` under
        // `[dependencies]`, or `dependencies.foo` at the top.
        let in_table = path.len() - rest.len() - 1 < table.len();
        let form = match (rest.is_empty(), value) {
            (true, Value::Table { .. }) => Form::Inline,
            (true, _) => Form::Plain,
            (false, _) if in_table => Form::Table,
            (false, _) => Form::Dotted,
        };
        let i = self.dep(&section, name, form, pair.range.clone());
        if rest.is_empty() {
            match value {
                Value::Table { pairs, .. } => {
                    for p in pairs {
                        if let Some(v) = &p.value {
                            self.field(i, &p.key, v);
                        }
                    }
                }
                Value::Str(s) => self.deps[i].dep.version = Some(self.text(s)),
                _ => {}
            }
        } else {
            let key = Key {
                segs: rest.to_vec(),
            };
            self.field(i, &key, value);
        }
    }

    fn field(&mut self, i: usize, key: &Key, value: &Value) {
        let [field] = key.segs.as_slice() else { return };
        let text = value.as_str().map(|s| self.text(s));
        let b = &mut self.deps[i];
        match field.name.as_str() {
            "version" => b.dep.version = text.or(b.dep.version.take()),
            "package" => b.dep.package = text,
            "path" => b.path = text.map(|t| t.value),
            "git" => b.git = text.map(|t| t.value),
            "registry" => b.registry = text.map(|t| t.value),
            "workspace" => b.workspace = value.as_bool() == Some(true),
            "optional" => b.dep.optional = value.as_bool() == Some(true),
            "default-features" | "default_features" => b.dep.default_features = value.as_bool(),
            "features" => {
                if let Value::Array { items, range } = value {
                    let items = items
                        .iter()
                        .filter_map(|v| v.as_str())
                        .map(|s| self.text(s))
                        .collect();
                    let range = self.chars.range(range);
                    self.deps[i].dep.features = Some(Features { items, range });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One line per dependency: section, name, crate, version, features, source, form.
    fn summary(text: &str) -> Vec<String> {
        Manifest::parse(text)
            .dependencies
            .iter()
            .map(|d| {
                let s = &d.section;
                let section = format!(
                    "{}{}{:?}",
                    if s.workspace { "ws " } else { "" },
                    s.target
                        .as_deref()
                        .map(|t| format!("{t} "))
                        .unwrap_or_default(),
                    s.kind
                );
                let features = d
                    .features
                    .as_ref()
                    .map(|f| {
                        f.items
                            .iter()
                            .map(|t| t.value.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or("-".into());
                format!(
                    "{section} {} {} {} [{features}] {:?} {:?}{}",
                    d.name,
                    d.crate_name(),
                    d.version.as_ref().map_or("-", |v| v.value.as_str()),
                    d.source,
                    d.form,
                    if d.optional { " optional" } else { "" },
                )
            })
            .collect()
    }

    /// The text a char range covers.
    fn cut(text: &str, r: &Range<usize>) -> String {
        text.chars().skip(r.start).take(r.len()).collect()
    }

    #[test]
    fn every_spelling() {
        let text = r#"
[package]
name = "demo"
version = "0.1.0"

[dependencies]
serde = "1.0"
tokio = { version = "1", features = ["rt", "macros"], optional = true }
"rand" = '0.8'
local = { path = "../local", version = "0.2" }
remote = { git = "https://example.com/r.git", branch = "main" }
shared = { workspace = true, features = ["x"] }
renamed = { package = "serde_json", version = "1" }
itoa.version = "0.4"
itoa.default-features = false
other = { version = "2", registry = "mine" }

[dependencies.regex]
version = "1.10"
features = [
    "std",
    "unicode",
]

[dev-dependencies]
pretty = "0.1"

[dev_dependencies]
old = "1"

[build-dependencies]
cc = "1"

[target.'cfg(unix)'.dependencies]
libc = { version = "0.2" }

[target."x86_64-pc-windows-msvc".build-dependencies.winres]
version = "0.1"

[workspace.dependencies]
anyhow = "1"

[[bin]]
name = "x"

[features]
default = ["serde"]
"#;
        assert_eq!(
            summary(text),
            vec![
                "Normal serde serde 1.0 [-] Registry(None) Plain",
                "Normal tokio tokio 1 [rt,macros] Registry(None) Inline optional",
                "Normal rand rand 0.8 [-] Registry(None) Plain",
                "Normal local local 0.2 [-] Path(\"../local\") Inline",
                "Normal remote remote - [-] Git(\"https://example.com/r.git\") Inline",
                "Normal shared shared - [x] Workspace Inline",
                "Normal renamed serde_json 1 [-] Registry(None) Inline",
                "Normal itoa itoa 0.4 [-] Registry(None) Dotted",
                "Normal other other 2 [-] Registry(Some(\"mine\")) Inline",
                "Normal regex regex 1.10 [std,unicode] Registry(None) Table",
                "Dev pretty pretty 0.1 [-] Registry(None) Plain",
                "Dev old old 1 [-] Registry(None) Plain",
                "Build cc cc 1 [-] Registry(None) Plain",
                "cfg(unix) Normal libc libc 0.2 [-] Registry(None) Inline",
                "x86_64-pc-windows-msvc Build winres winres 0.1 [-] Registry(None) Table",
                "ws Normal anyhow anyhow 1 [-] Registry(None) Plain",
            ]
        );
        let m = Manifest::parse(text);
        let itoa = &m.dependencies[7];
        assert_eq!(itoa.default_features, Some(false));
        assert!(m.dependencies[0].on_crates_io());
        assert!(!m.dependencies[3].on_crates_io());
        assert!(!m.dependencies[8].on_crates_io());
    }

    #[test]
    fn ranges_point_at_the_text() {
        let text = "[dependencies]\n\"ser\u{e9}\" = { version = \"1.0\", features = [\"d\"] }\n\
                    [dependencies.regex]\nversion = '1'\n";
        let m = Manifest::parse(text);
        let d = &m.dependencies[0];
        assert_eq!(cut(text, &d.name_range), "seré");
        let v = d.version.as_ref().unwrap();
        assert_eq!(cut(text, &v.range), "1.0");
        assert_eq!(cut(text, &v.literal), "\"1.0\"");
        let f = d.features.as_ref().unwrap();
        assert_eq!(cut(text, &f.range), "[\"d\"]");
        assert_eq!(cut(text, &f.items[0].range), "d");
        assert!(cut(text, &d.range).starts_with("\"seré\" = {"));
        assert!(cut(text, &d.range).ends_with('}'));
        let r = &m.dependencies[1];
        assert_eq!(cut(text, &r.name_range), "regex");
        assert_eq!(cut(text, &r.range), "[dependencies.regex]\nversion = '1'");
        assert_eq!(cut(text, &r.version.as_ref().unwrap().range), "1");
        assert_eq!(
            m.at(text.find("version = '1'").unwrap()).unwrap().name,
            "regex"
        );
    }

    #[test]
    fn dotted_keys_at_the_top() {
        let text = "dependencies.a = \"1\"\ntarget.'cfg(windows)'.dependencies.b.version = \"2\"\n\
                    [dev-dependencies]\nc = \"3\"\n";
        assert_eq!(
            summary(text),
            vec![
                "Normal a a 1 [-] Registry(None) Plain",
                "cfg(windows) Normal b b 2 [-] Registry(None) Dotted",
                "Dev c c 3 [-] Registry(None) Plain",
            ]
        );
    }

    #[test]
    fn half_typed_manifests() {
        let text = "[dependencies]\nserde = \"1.\ntokio = { version = \"1\", features = [\"rt\nbare\nempty = \nreq = { version = \"2\", fea }\n[dependencies.\n[dependencies.half]\nversion = \"0.\n[dev-dep\nx = \"1\"\n";
        assert_eq!(
            summary(text),
            vec![
                "Normal serde serde 1. [-] Registry(None) Plain",
                "Normal tokio tokio 1 [rt] Registry(None) Inline",
                "Normal empty empty - [-] Registry(None) Plain",
                "Normal req req 2 [-] Registry(None) Inline",
                "Normal half half 0. [-] Registry(None) Table",
            ]
        );
        let m = Manifest::parse(text);
        let serde = m.dependencies[0].version.as_ref().unwrap();
        assert!(!serde.closed);
        assert_eq!(cut(text, &serde.range), "1.");
    }

    #[test]
    fn nothing_outside_dependency_tables() {
        let text = "[package]\nname = \"a\"\n[features]\ndependencies = []\n[[bin]]\ndependencies.x = \"1\"\n\
                    [workspace]\nmembers = []\n[workspace.package]\nversion = \"1\"\n[target.x]\nrunner = \"y\"\n";
        assert!(Manifest::parse(text).dependencies.is_empty());
        assert!(Manifest::parse("").dependencies.is_empty());
        assert!(Manifest::parse("[dependencies").dependencies.is_empty());
    }

    #[test]
    fn crlf_and_comments() {
        let text =
            "[dependencies] # deps\r\nserde = \"1\" # json\r\n# tokio = \"1\"\r\nlog = \"0.4\"\r\n";
        assert_eq!(
            summary(text),
            vec![
                "Normal serde serde 1 [-] Registry(None) Plain",
                "Normal log log 0.4 [-] Registry(None) Plain",
            ]
        );
    }
}
