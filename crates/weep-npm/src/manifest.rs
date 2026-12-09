//! A `package.json`'s text as what the tools need of it, with the char
//! ranges the editor draws on: its name and version, each script, each
//! dependency with its version text, the workspaces' patterns.
//!
//! The reader is WEEP's own and tolerant: it walks the text once, keeps
//! every member it can make out and never fails, so a file with a string
//! still being typed, a missing comma or a missing brace gives what the
//! rest of it says. (serde_json would refuse the whole file, and has no
//! positions.) Every position is a char offset.

use std::ops::Range;

/// A string of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// What it says, escapes read.
    pub value: String,
    /// The chars of the literal, quotes included.
    pub literal: Range<usize>,
    /// The chars between the quotes.
    pub inner: Range<usize>,
    /// Whether its closing quote is there (a string still being typed
    /// ends at its line's end).
    pub closed: bool,
}

/// One member of an object: its key and, when the value is a string, that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// The keys of the objects it is in, from the top.
    pub path: Vec<String>,
    pub key: Text,
    pub value: Option<Text>,
}

/// One string of an array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The keys down to the array.
    pub path: Vec<String>,
    pub value: Text,
}

/// Everything the reader made out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub members: Vec<Member>,
    pub items: Vec<Item>,
}

struct Scanner<'a> {
    chars: &'a [char],
    at: usize,
    out: Scan,
}

impl Scanner<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn skip_blank(&mut self) {
        while self.peek().is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
    }

    /// The string starting at the quote under `at`.
    fn string(&mut self) -> Text {
        let start = self.at;
        self.at += 1;
        let mut value = String::new();
        let mut closed = false;
        while let Some(c) = self.peek() {
            match c {
                '"' => {
                    closed = true;
                    break;
                }
                // A JSON string holds no line break: one still being
                // typed ends here.
                '\n' | '\r' => break,
                '\\' => {
                    self.at += 1;
                    match self.peek() {
                        Some('n') => value.push('\n'),
                        Some('t') => value.push('\t'),
                        Some('r') => value.push('\r'),
                        Some('b') => value.push('\u{8}'),
                        Some('f') => value.push('\u{c}'),
                        Some('u') => {
                            let hex: String = self.chars.iter().skip(self.at + 1).take(4).collect();
                            match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                                Some(c) if hex.len() == 4 => {
                                    value.push(c);
                                    self.at += 4;
                                }
                                _ => value.push('u'),
                            }
                        }
                        Some('\n' | '\r') | None => break,
                        Some(other) => value.push(other),
                    }
                }
                c => value.push(c),
            }
            self.at += 1;
        }
        let inner = start + 1..self.at;
        if closed {
            self.at += 1;
        }
        Text {
            value,
            literal: start..self.at,
            inner,
            closed,
        }
    }

    /// Past a value that is no string, object or array (a number, a
    /// word): to the next char that ends it.
    fn skip_scalar(&mut self) {
        while let Some(c) = self.peek() {
            if matches!(c, ',' | '}' | ']' | '\n' | '"' | '{' | '[' | ':') {
                break;
            }
            self.at += 1;
        }
    }

    fn object(&mut self, path: &mut Vec<String>) {
        // At the brace.
        self.at += 1;
        loop {
            self.skip_blank();
            match self.peek() {
                None => return,
                Some('}') => {
                    self.at += 1;
                    return;
                }
                // A bracket that closes something above: this object was
                // never closed.
                Some(']') => return,
                Some('"') => {
                    let key = self.string();
                    self.skip_blank();
                    let mut value = None;
                    if self.peek() == Some(':') {
                        self.at += 1;
                        self.skip_blank();
                        match self.peek() {
                            Some('"') => {
                                // A key on the next line where the value
                                // should be: the value is missing.
                                let save = self.at;
                                let text = self.string();
                                self.skip_blank();
                                if self.peek() == Some(':') && text.closed {
                                    self.at = save;
                                } else {
                                    self.at = text.literal.end;
                                    value = Some(text);
                                }
                            }
                            Some('{') => {
                                self.push(path, &key, None);
                                path.push(key.value.clone());
                                self.object(path);
                                path.pop();
                                continue;
                            }
                            Some('[') => {
                                self.push(path, &key, None);
                                path.push(key.value.clone());
                                self.array(path);
                                path.pop();
                                continue;
                            }
                            _ => self.skip_scalar(),
                        }
                    }
                    self.push(path, &key, value);
                }
                Some(_) => self.at += 1,
            }
        }
    }

    fn push(&mut self, path: &[String], key: &Text, value: Option<Text>) {
        self.out.members.push(Member {
            path: path.to_vec(),
            key: key.clone(),
            value,
        });
    }

    fn array(&mut self, path: &mut Vec<String>) {
        self.at += 1;
        loop {
            self.skip_blank();
            match self.peek() {
                None => return,
                Some(']') => {
                    self.at += 1;
                    return;
                }
                Some('}') => return,
                Some('"') => {
                    let value = self.string();
                    self.out.items.push(Item {
                        path: path.clone(),
                        value,
                    });
                }
                Some('{') => {
                    path.push(String::new());
                    self.object(path);
                    path.pop();
                }
                Some('[') => {
                    path.push(String::new());
                    self.array(path);
                    path.pop();
                }
                Some(',') => self.at += 1,
                Some(_) => {
                    let before = self.at;
                    self.skip_scalar();
                    if self.at == before {
                        self.at += 1;
                    }
                }
            }
        }
    }
}

/// Reads a JSON text's members and array strings.
pub fn scan(text: &str) -> Scan {
    let chars: Vec<char> = text.chars().collect();
    let mut scanner = Scanner {
        chars: &chars,
        at: 0,
        out: Scan::default(),
    };
    scanner.skip_blank();
    let mut path = Vec::new();
    match scanner.peek() {
        Some('{') => scanner.object(&mut path),
        Some('[') => scanner.array(&mut path),
        _ => {}
    }
    scanner.out
}

/// The dependency tables of a `package.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Dependencies,
    DevDependencies,
    PeerDependencies,
    OptionalDependencies,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Dependencies,
        Section::DevDependencies,
        Section::PeerDependencies,
        Section::OptionalDependencies,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Section::Dependencies => "dependencies",
            Section::DevDependencies => "devDependencies",
            Section::PeerDependencies => "peerDependencies",
            Section::OptionalDependencies => "optionalDependencies",
        }
    }

    pub fn of_key(key: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// One entry of `scripts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub name: String,
    /// The chars of the name, between its quotes.
    pub name_range: Range<usize>,
    /// The command line, when it is a string.
    pub command: Option<String>,
}

/// One entry of a dependency table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    pub section: Section,
    pub name: String,
    /// The chars of the name, between its quotes.
    pub name_range: Range<usize>,
    /// What it asks for, when that is a string.
    pub spec: Option<Text>,
}

/// What the tools read of a `package.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub name: Option<String>,
    pub version: Option<String>,
    pub package_manager: Option<String>,
    pub scripts: Vec<Script>,
    pub dependencies: Vec<Dependency>,
    /// The patterns of `workspaces` (an array, or an object's `packages`).
    pub workspaces: Vec<String>,
}

impl Manifest {
    pub fn parse(text: &str) -> Manifest {
        Manifest::of(&scan(text))
    }

    pub fn of(scan: &Scan) -> Manifest {
        let mut out = Manifest::default();
        for m in &scan.members {
            let path: Vec<&str> = m.path.iter().map(String::as_str).collect();
            let value = || m.value.as_ref().map(|v| v.value.clone());
            match path.as_slice() {
                [] => match m.key.value.as_str() {
                    "name" => out.name = value().or(out.name),
                    "version" => out.version = value().or(out.version),
                    "packageManager" => out.package_manager = value().or(out.package_manager),
                    _ => {}
                },
                ["scripts"] => out.scripts.push(Script {
                    name: m.key.value.clone(),
                    name_range: m.key.inner.clone(),
                    command: value(),
                }),
                [table] => {
                    if let Some(section) = Section::of_key(table) {
                        out.dependencies.push(Dependency {
                            section,
                            name: m.key.value.clone(),
                            name_range: m.key.inner.clone(),
                            spec: m.value.clone(),
                        });
                    }
                }
                _ => {}
            }
        }
        for item in &scan.items {
            let path: Vec<&str> = item.path.iter().map(String::as_str).collect();
            if matches!(path.as_slice(), ["workspaces"] | ["workspaces", "packages"]) {
                out.workspaces.push(item.value.value.clone());
            }
        }
        out
    }
}

/// What the caret is in, for completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Context {
    /// A dependency's name: what is typed of it before the caret, and the
    /// chars a completion replaces (the whole name).
    Name {
        section: Section,
        prefix: String,
        replace: Range<usize>,
        /// Whether a version follows already (then only the name goes in).
        has_version: bool,
        /// Whether the name's closing quote is there.
        closed: bool,
    },
    /// A dependency's version text.
    Version {
        name: String,
        /// What is typed before the caret.
        prefix: String,
        replace: Range<usize>,
        closed: bool,
    },
}

/// The context of the caret at char `caret` of `text`; `None` outside a
/// dependency table's strings.
pub fn context(text: &str, caret: usize) -> Option<Context> {
    let scan = scan(text);
    let within = |t: &Text| t.inner.start <= caret && caret <= t.inner.end;
    let before = |t: &Text| -> String {
        text.chars()
            .skip(t.inner.start)
            .take(caret - t.inner.start)
            .collect()
    };
    for m in &scan.members {
        let [table] = m.path.as_slice() else {
            continue;
        };
        let Some(section) = Section::of_key(table) else {
            continue;
        };
        if within(&m.key) {
            return Some(Context::Name {
                section,
                prefix: before(&m.key),
                replace: m.key.inner.clone(),
                has_version: m.value.is_some(),
                closed: m.key.closed,
            });
        }
        if let Some(value) = m.value.as_ref().filter(|v| within(v)) {
            return Some(Context::Version {
                name: m.key.value.clone(),
                prefix: before(value),
                replace: value.inner.clone(),
                closed: value.closed,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"{
  "name": "fixture",
  "version": "1.2.3",
  "packageManager": "pnpm@9.1.0",
  "scripts": {
    "dev": "node src/main.js",
    "build:prod": "tsc -p . && node \"x y\".js",
    "odd": 3
  },
  "dependencies": {
    "left-pad": "^1.3.0",
    "@scope/pkg": "workspace:*"
  },
  "devDependencies": {"typescript": "~5.9.3"},
  "workspaces": ["packages/*", "tools/gen"],
  "nested": {"scripts": {"not": "one"}, "dependencies": {"nor": "1"}}
}
"#;

    fn chars(text: &str, range: &Range<usize>) -> String {
        text.chars()
            .skip(range.start)
            .take(range.end - range.start)
            .collect()
    }

    #[test]
    fn a_package_json_is_read_with_its_positions() {
        let m = Manifest::parse(TEXT);
        assert_eq!(m.name.as_deref(), Some("fixture"));
        assert_eq!(m.version.as_deref(), Some("1.2.3"));
        assert_eq!(m.package_manager.as_deref(), Some("pnpm@9.1.0"));
        let scripts: Vec<(&str, Option<&str>)> = m
            .scripts
            .iter()
            .map(|s| (s.name.as_str(), s.command.as_deref()))
            .collect();
        assert_eq!(
            scripts,
            [
                ("dev", Some("node src/main.js")),
                ("build:prod", Some("tsc -p . && node \"x y\".js")),
                ("odd", None)
            ]
        );
        for s in &m.scripts {
            assert_eq!(chars(TEXT, &s.name_range), s.name);
        }
        let deps: Vec<(Section, &str, &str)> = m
            .dependencies
            .iter()
            .map(|d| {
                (
                    d.section,
                    d.name.as_str(),
                    d.spec.as_ref().unwrap().value.as_str(),
                )
            })
            .collect();
        assert_eq!(
            deps,
            [
                (Section::Dependencies, "left-pad", "^1.3.0"),
                (Section::Dependencies, "@scope/pkg", "workspace:*"),
                (Section::DevDependencies, "typescript", "~5.9.3"),
            ]
        );
        let pad = m.dependencies[0].spec.as_ref().unwrap();
        assert_eq!(chars(TEXT, &pad.literal), "\"^1.3.0\"");
        assert_eq!(chars(TEXT, &pad.inner), "^1.3.0");
        assert!(pad.closed);
        assert_eq!(m.workspaces, ["packages/*", "tools/gen"]);
    }

    #[test]
    fn positions_are_chars_not_bytes() {
        let text = "{\"name\": \"früh\", \"scripts\": {\"größe\": \"echo ü\"}}";
        let m = Manifest::parse(text);
        assert_eq!(m.name.as_deref(), Some("früh"));
        assert_eq!(chars(text, &m.scripts[0].name_range), "größe");
        assert_eq!(m.scripts[0].command.as_deref(), Some("echo ü"));
    }

    #[test]
    fn workspaces_as_an_object() {
        let m = Manifest::parse(r#"{"workspaces": {"packages": ["a", "b/*"], "nohoist": ["x"]}}"#);
        assert_eq!(m.workspaces, ["a", "b/*"]);
    }

    #[test]
    fn a_half_typed_file_gives_what_the_rest_says() {
        // A version still open, a name with no colon, a missing comma, a
        // table never closed.
        let text = "{\n  \"scripts\": {\"dev\": \"node x\" \"build\": \"tsc\"},\n  \"dependencies\": {\n    \"a\": \"^1\n    \"b\n    \"c\": \"2.0.0\",\n    \"d\":\n    \"e\": \"3\"\n";
        let m = Manifest::parse(text);
        let scripts: Vec<&str> = m.scripts.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(scripts, ["dev", "build"]);
        let deps: Vec<(&str, Option<&str>, bool)> = m
            .dependencies
            .iter()
            .map(|d| {
                (
                    d.name.as_str(),
                    d.spec.as_ref().map(|s| s.value.as_str()),
                    d.spec.as_ref().is_some_and(|s| s.closed),
                )
            })
            .collect();
        assert_eq!(
            deps,
            [
                ("a", Some("^1"), false),
                ("b", None, false),
                ("c", Some("2.0.0"), true),
                ("d", None, false),
                ("e", Some("3"), true),
            ]
        );
        for text in [
            "",
            "{",
            "[",
            "nonsense",
            "{\"dependencies\": {\"",
            "{\"a\": [1, {\"b\": ]}",
        ] {
            let _ = Manifest::parse(text);
        }
    }

    #[test]
    fn the_carets_context() {
        let at =
            |needle: &str, plus: usize| TEXT.find(needle).map(|b| TEXT[..b].chars().count() + plus);
        // In a name: all of it is replaced, the typed part is the prefix.
        let caret = at("left-pad", 4).unwrap();
        match context(TEXT, caret).unwrap() {
            Context::Name {
                section,
                prefix,
                replace,
                has_version,
                closed,
            } => {
                assert_eq!(section, Section::Dependencies);
                assert_eq!(prefix, "left");
                assert_eq!(chars(TEXT, &replace), "left-pad");
                assert!(has_version && closed);
            }
            other => panic!("{other:?}"),
        }
        // In a version.
        let caret = at("~5.9.3", 2).unwrap();
        match context(TEXT, caret).unwrap() {
            Context::Version {
                name,
                prefix,
                replace,
                closed,
            } => {
                assert_eq!((name.as_str(), prefix.as_str()), ("typescript", "~5"));
                assert_eq!(chars(TEXT, &replace), "~5.9.3");
                assert!(closed);
            }
            other => panic!("{other:?}"),
        }
        // Not in a script, a top-level key or a nested table.
        for needle in ["dev\"", "fixture", "nor\"", "packages/*"] {
            assert_eq!(context(TEXT, at(needle, 1).unwrap()), None, "{needle}");
        }
        // Being typed: an open name, an open version.
        let typing = "{\"dependencies\": {\"lod";
        match context(typing, typing.chars().count()).unwrap() {
            Context::Name {
                prefix,
                has_version,
                closed,
                ..
            } => {
                assert_eq!(prefix, "lod");
                assert!(!has_version && !closed);
            }
            other => panic!("{other:?}"),
        }
        let typing = "{\"devDependencies\": {\"x\": \"^";
        match context(typing, typing.chars().count()).unwrap() {
            Context::Version {
                name,
                prefix,
                closed,
                ..
            } => {
                assert_eq!((name.as_str(), prefix.as_str()), ("x", "^"));
                assert!(!closed);
            }
            other => panic!("{other:?}"),
        }
        let empty = "{\"dependencies\": {\"\"}}";
        assert!(matches!(
            context(empty, 19),
            Some(Context::Name { prefix, .. }) if prefix.is_empty()
        ));
    }
}
