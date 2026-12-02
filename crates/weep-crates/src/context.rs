//! What the caret is in, for completion: a dependency's name, its version, a feature, a key of
//! its table, a table header or another key, with what is typed so far.

use crate::manifest::{classify, section_of, Manifest, Section};
use crate::toml::{self, Chars, Item, Seg, Value};
use std::ops::Range;

/// The place under the caret. `range` (chars) is what a chosen candidate replaces; `prefix`
/// is its text up to the caret. `quoted` says whether the caret is inside a string already:
/// when it is not, a candidate goes in with its quotes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Context {
    /// A table header: `[dev-de|]`. `table` holds the segments before the one typed.
    Header {
        table: Vec<String>,
        prefix: String,
        range: Range<usize>,
    },
    /// A dependency's key in a dependencies table, or `[dependencies.re|]`.
    DependencyName {
        section: Section,
        prefix: String,
        range: Range<usize>,
        in_header: bool,
    },
    /// A key of one dependency's table: `serde = { ver| }`, or under `[dependencies.serde]`.
    DependencyKey {
        section: Section,
        name: String,
        crate_name: String,
        prefix: String,
        range: Range<usize>,
    },
    /// A dependency's version requirement: `serde = "1.|"`, `version = "|"`.
    Version {
        section: Section,
        name: String,
        crate_name: String,
        prefix: String,
        range: Range<usize>,
        quoted: bool,
    },
    /// A name in a dependency's `features = [..]`. `present` lists the others already there.
    Feature {
        section: Section,
        name: String,
        crate_name: String,
        prefix: String,
        range: Range<usize>,
        quoted: bool,
        present: Vec<String>,
    },
    /// Any other key; `table` is the full path of the table it is in.
    Key {
        table: Vec<String>,
        prefix: String,
        range: Range<usize>,
    },
}

/// The context at a char offset of a manifest's text.
pub fn context(text: &str, caret: usize) -> Option<Context> {
    let chars = Chars::new(text);
    let at = chars.byte(caret);
    let cx = Cx {
        text,
        chars: &chars,
        at,
    };
    let mut table: Vec<Seg> = Vec::new();
    let mut array = false;
    for item in toml::parse(text) {
        let range = item.range();
        if range.start > at {
            break;
        }
        match item {
            Item::Header { key, array: a, .. } => {
                if range.start < at && at <= range.end {
                    if key.segs.is_empty() {
                        let empty = Seg {
                            name: String::new(),
                            range: at..at,
                        };
                        return cx.key(&[], std::slice::from_ref(&empty), true);
                    }
                    return cx.key(&[], &key.segs, true);
                }
                table = key.segs;
                array = a;
            }
            Item::Pair(pair) => {
                if at <= range.end {
                    let mut path = table.clone();
                    if let Some(c) = cx.key(&table, &pair.key.segs, false) {
                        return Some(c);
                    }
                    path.extend(pair.key.segs.iter().cloned());
                    return cx.value(&path, pair.value.as_ref()?);
                }
            }
        }
    }
    // Between statements: a key may start here when the line is blank up to the caret.
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    if !text[line_start..at].trim().is_empty() {
        return None;
    }
    let empty = Seg {
        name: String::new(),
        range: at..at,
    };
    if array {
        let names = table.iter().map(|s| s.name.clone()).collect();
        return Some(Context::Key {
            table: names,
            prefix: String::new(),
            range: caret..caret,
        });
    }
    cx.key(&table, std::slice::from_ref(&empty), false)
}

struct Cx<'a> {
    text: &'a str,
    chars: &'a Chars,
    at: usize,
}

fn contains(r: &Range<usize>, at: usize) -> bool {
    r.start <= at && at <= r.end
}

impl Cx<'_> {
    fn prefix(&self, start: usize) -> String {
        self.text[start..self.at].to_string()
    }

    fn crate_name(&self, section: &Section, name: &str) -> String {
        Manifest::parse(self.text)
            .find(section, name)
            .map_or(name, |d| d.crate_name())
            .to_string()
    }

    /// The caret in one of a key's segments, `before` being the table path it extends.
    fn key(&self, before: &[Seg], segs: &[Seg], in_header: bool) -> Option<Context> {
        let i = segs.iter().position(|s| contains(&s.range, self.at))?;
        let seg = &segs[i];
        let mut path: Vec<Seg> = before.to_vec();
        path.extend(segs[..i].iter().cloned());
        let prefix = self.prefix(seg.range.start);
        let range = self.chars.range(&seg.range);
        if let Some((section, at)) = section_of(&path) {
            if at == path.len() {
                return Some(Context::DependencyName {
                    section,
                    prefix,
                    range,
                    in_header,
                });
            }
        }
        if let Some((section, name, rest)) = classify(&path) {
            if rest.is_empty() && !in_header {
                return Some(Context::DependencyKey {
                    crate_name: self.crate_name(&section, &name.name),
                    section,
                    name: name.name.clone(),
                    prefix,
                    range,
                });
            }
        }
        let table = path.iter().map(|s| s.name.clone()).collect();
        Some(if in_header {
            Context::Header {
                table,
                prefix,
                range,
            }
        } else {
            Context::Key {
                table,
                prefix,
                range,
            }
        })
    }

    /// The caret in the value of the key at `path`.
    fn value(&self, path: &[Seg], value: &Value) -> Option<Context> {
        let (section, name, rest) = classify(path)?;
        let rest: Vec<&str> = rest.iter().map(|s| s.name.as_str()).collect();
        let name = name.name.clone();
        let version = rest.is_empty() || rest == ["version"];
        let at = self.at;
        let crate_name = || self.crate_name(&section, &name);
        match value {
            Value::Str(s) if version && contains(&s.content, at) => Some(Context::Version {
                crate_name: crate_name(),
                section: section.clone(),
                name: name.clone(),
                prefix: self.prefix(s.content.start),
                range: self.chars.range(&s.content),
                quoted: true,
            }),
            Value::Missing { at: m } if version && *m == at => Some(Context::Version {
                crate_name: crate_name(),
                section: section.clone(),
                name: name.clone(),
                prefix: String::new(),
                range: self.chars.range(&(at..at)),
                quoted: false,
            }),
            Value::Other { range, .. } if version && contains(range, at) => {
                Some(Context::Version {
                    crate_name: crate_name(),
                    section: section.clone(),
                    name: name.clone(),
                    prefix: self.prefix(range.start),
                    range: self.chars.range(range),
                    quoted: false,
                })
            }
            Value::Table { pairs, range } if rest.is_empty() && range.start < at => {
                if let Some(p) = pairs.iter().find(|p| contains(&p.range, at)) {
                    if let Some(c) = self.key(path, &p.key.segs, false) {
                        return Some(c);
                    }
                    let mut inner = path.to_vec();
                    inner.extend(p.key.segs.iter().cloned());
                    return self.value(&inner, p.value.as_ref()?);
                }
                let closed = self.text.as_bytes().get(range.end - 1) == Some(&b'}');
                if (closed && at >= range.end) || !self.after_any(b"{,") {
                    return None;
                }
                Some(Context::DependencyKey {
                    crate_name: crate_name(),
                    section: section.clone(),
                    name: name.clone(),
                    prefix: String::new(),
                    range: self.chars.range(&(at..at)),
                })
            }
            Value::Array { items, range } if rest == ["features"] && range.start < at => {
                let closed = self.text.as_bytes().get(range.end - 1) == Some(&b']');
                if at > range.end || (closed && at == range.end) {
                    return None;
                }
                let present = |skip: Option<usize>| {
                    items
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| Some(i) != skip)
                        .filter_map(|(_, v)| v.as_str())
                        .map(|s| s.value.clone())
                        .collect::<Vec<_>>()
                };
                let hit = items.iter().position(|v| match v {
                    Value::Str(s) => contains(&s.content, at),
                    Value::Other { range, .. } => contains(range, at),
                    _ => false,
                });
                let (prefix, r, quoted) = match hit.map(|i| &items[i]) {
                    Some(Value::Str(s)) => (self.prefix(s.content.start), s.content.clone(), true),
                    Some(Value::Other { range, .. }) => {
                        (self.prefix(range.start), range.clone(), false)
                    }
                    _ if self.after_any(b"[,") => (String::new(), at..at, false),
                    _ => return None,
                };
                Some(Context::Feature {
                    crate_name: crate_name(),
                    section: section.clone(),
                    name: name.clone(),
                    prefix,
                    range: self.chars.range(&r),
                    quoted,
                    present: present(hit),
                })
            }
            _ => None,
        }
    }

    /// Whether the last char before the caret, past blanks and newlines, is one of `set`.
    fn after_any(&self, set: &[u8]) -> bool {
        self.text.as_bytes()[..self.at]
            .iter()
            .rev()
            .find(|c| !c.is_ascii_whitespace())
            .is_some_and(|c| set.contains(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Kind;

    /// The context at the `|` in `marked`, with the `|` taken out.
    fn at(marked: &str) -> (String, Option<Context>) {
        let caret = marked.chars().position(|c| c == '|').unwrap();
        let text: String = marked.chars().filter(|&c| c != '|').collect();
        let c = context(&text, caret);
        (text, c)
    }

    /// A short form of the context: kind, prefix, the text its range covers, extras.
    fn short(marked: &str) -> String {
        let (text, c) = at(marked);
        let cut =
            |r: &Range<usize>| -> String { text.chars().skip(r.start).take(r.len()).collect() };
        match c {
            None => "none".into(),
            Some(Context::Header {
                table,
                prefix,
                range,
            }) => format!("header {table:?} {prefix:?} {:?}", cut(&range)),
            Some(Context::DependencyName {
                section,
                prefix,
                range,
                in_header,
            }) => format!(
                "name {:?}{} {prefix:?} {:?}{}",
                section.kind,
                section.target.map(|t| format!(" {t}")).unwrap_or_default(),
                cut(&range),
                if in_header { " header" } else { "" }
            ),
            Some(Context::DependencyKey {
                name,
                crate_name,
                prefix,
                range,
                ..
            }) => format!("key {name}/{crate_name} {prefix:?} {:?}", cut(&range)),
            Some(Context::Version {
                crate_name,
                prefix,
                range,
                quoted,
                ..
            }) => format!(
                "version {crate_name} {prefix:?} {:?}{}",
                cut(&range),
                if quoted { "" } else { " bare" }
            ),
            Some(Context::Feature {
                crate_name,
                prefix,
                range,
                quoted,
                present,
                ..
            }) => format!(
                "feature {crate_name} {prefix:?} {:?}{} {present:?}",
                cut(&range),
                if quoted { "" } else { " bare" }
            ),
            Some(Context::Key {
                table,
                prefix,
                range,
            }) => format!("other {table:?} {prefix:?} {:?}", cut(&range)),
        }
    }

    #[test]
    fn names() {
        assert_eq!(short("[dependencies]\nser|"), r#"name Normal "ser" "ser""#);
        assert_eq!(
            short("[dependencies]\nse|rde = \"1\""),
            r#"name Normal "se" "serde""#
        );
        assert_eq!(short("[dependencies]\n|"), r#"name Normal "" """#);
        assert_eq!(
            short("[dependencies]\na = \"1\"\n  |\nb = \"2\""),
            r#"name Normal "" """#
        );
        assert_eq!(
            short("[target.'cfg(unix)'.dev-dependencies]\nli|"),
            r#"name Dev cfg(unix) "li" "li""#
        );
        assert_eq!(
            short("[dependencies.reg|]\nversion = \"1\""),
            r#"name Normal "reg" "reg" header"#
        );
        assert_eq!(short("[dependencies.|"), r#"name Normal "" "" header"#);
        assert_eq!(
            short("[build-dependencies]\n\"cc|\" = \"1\""),
            r#"name Build "cc" "cc""#
        );
        assert_eq!(short("dependencies.to|"), r#"name Normal "to" "to""#);
        assert_eq!(
            short("[workspace.dependencies]\nany|"),
            r#"name Normal "any" "any""#
        );
    }

    #[test]
    fn versions() {
        assert_eq!(
            short("[dependencies]\nserde = \"1.|\""),
            r#"version serde "1." "1.""#
        );
        assert_eq!(
            short("[dependencies]\nserde = \"|1.0\""),
            r#"version serde "" "1.0""#
        );
        assert_eq!(
            short("[dependencies]\nserde = \"1.|\ntokio = \"1\""),
            r#"version serde "1." "1.""#
        );
        assert_eq!(
            short("[dependencies]\nserde = |"),
            r#"version serde "" "" bare"#
        );
        assert_eq!(
            short("[dependencies]\nserde = 1.|"),
            r#"version serde "1." "1." bare"#
        );
        assert_eq!(
            short("[dependencies]\nj = { package = \"serde_json\", version = \"^1|\" }"),
            r#"version serde_json "^1" "^1""#
        );
        assert_eq!(
            short("[dependencies]\nj = { version = \"|"),
            r#"version j "" """#
        );
        assert_eq!(
            short("[dependencies.regex]\npackage = \"fancy\"\nversion = \"1|\""),
            r#"version fancy "1" "1""#
        );
        assert_eq!(
            short("[dependencies]\nitoa.version = \"0.|4\""),
            r#"version itoa "0." "0.4""#
        );
        assert_eq!(short("[dependencies]\nserde = \"1\"|"), "none");
        assert_eq!(short("[package]\nversion = \"0.|1\""), "none");
    }

    #[test]
    fn features() {
        assert_eq!(
            short("[dependencies]\ntokio = { version = \"1\", features = [\"rt\", \"ma|\"] }"),
            r#"feature tokio "ma" "ma" ["rt"]"#
        );
        assert_eq!(
            short("[dependencies]\ntokio = { version = \"1\", features = [\"rt\", |] }"),
            r#"feature tokio "" "" bare ["rt"]"#
        );
        assert_eq!(
            short("[dependencies]\ntokio = { version = \"1\", features = [|"),
            r#"feature tokio "" "" bare []"#
        );
        assert_eq!(
            short("[dependencies]\ntokio = { version = \"1\", features = [\"m|\ntokio2 = \"1\""),
            r#"feature tokio "m" "m" []"#
        );
        assert_eq!(
            short("[dependencies.regex]\nfeatures = [\n  \"std\",\n  \"un|\",\n]\n"),
            r#"feature regex "un" "un" ["std"]"#
        );
        assert_eq!(
            short("[dependencies.regex]\nfeatures = [\n  \"std\",\n  |\n]\n"),
            r#"feature regex "" "" bare ["std"]"#
        );
        assert_eq!(
            short("[dependencies]\nregex = { features = [\"a\"]| }"),
            "none"
        );
        assert_eq!(short("[features]\ndefault = [\"|\"]"), "none");
    }

    #[test]
    fn keys_and_headers() {
        assert_eq!(
            short("[dependencies]\nserde = { version = \"1\", fe| }"),
            r#"key serde/serde "fe" "fe""#
        );
        assert_eq!(
            short("[dependencies]\nserde = { version = \"1\", | }"),
            r#"key serde/serde "" """#
        );
        assert_eq!(
            short("[dependencies]\nserde = { |"),
            r#"key serde/serde "" """#
        );
        assert_eq!(
            short("[dependencies.serde]\nversion = \"1\"\nopt|"),
            r#"key serde/serde "opt" "opt""#
        );
        assert_eq!(short("[dependencies.serde]\n|"), r#"key serde/serde "" """#);
        assert_eq!(
            short("[dependencies]\nitoa.de|"),
            r#"key itoa/itoa "de" "de""#
        );
        assert_eq!(short("[dev-de|"), r#"header [] "dev-de" "dev-de""#);
        assert_eq!(short("[|]"), r#"header [] "" """#);
        assert_eq!(
            short("[target.'cfg(unix)'.dep|]"),
            r#"header ["target", "cfg(unix)"] "dep" "dep""#
        );
        assert_eq!(short("[package]\ned|"), r#"other ["package"] "ed" "ed""#);
        assert_eq!(short("[package]\nname = \"x\" |"), "none");
        assert_eq!(short("|"), r#"other [] "" """#);
    }

    #[test]
    fn sections_and_chars() {
        let (_, c) = at("[dev-dependencies]\n\"é\" = \"1\"\ntok|");
        let Some(Context::DependencyName { section, range, .. }) = c else {
            panic!()
        };
        assert_eq!(section.kind, Kind::Dev);
        assert_eq!(range, 29..32);
    }
}
