//! Snippet files: Fleet's `snippets.json` and the `.code-snippets` files of
//! the TextMate bundles Fleet ships (`docs/fleet-probe.md`, "Snippets").
//!
//! Fleet's file is an array, one object per snippet:
//!
//! ```json
//! [{ "prefixes": ["for"], "body": "for ${1:x} in ${2:xs} {\n\t$0\n}",
//!    "key": "for", "description": "…" }]
//! ```
//!
//! A `.code-snippets` file is an object keyed by the snippet's name, each
//! with `prefix` (a string or an array), `body` (a string or an array of
//! lines), `description` and an optional `scope` (language ids, comma
//! separated). Both allow `//` comments and trailing commas here, as
//! Fleet's settings do.
//!
//! Fleet keeps its bundled files per language inside its plugins; where it
//! reads a user's own is not in its data. WEEP reads the user's from
//! `snippets/` in its config folder: `<language>.json` in either shape, and
//! every `*.code-snippets` file, whose `scope` picks the languages.

use crate::{parse_value, weep_config_dir};
use anyhow::{bail, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// One snippet, whichever file it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetDef {
    /// Fleet's `key` (a `.code-snippets` file's name for it).
    pub key: String,
    /// What typing brings it up by; the first is its name in a list.
    pub prefixes: Vec<String>,
    /// The body in the TextMate snippet syntax (`weep_text::snippet`).
    pub body: String,
    pub description: String,
    /// `.code-snippets`' `scope`: the language ids it is for; empty for all.
    pub scope: Vec<String>,
}

impl SnippetDef {
    /// The name a list shows: the first prefix, else the key.
    pub fn name(&self) -> &str {
        self.prefixes
            .first()
            .map_or(self.key.as_str(), |p| p.as_str())
    }

    pub fn applies_to(&self, language: &str) -> bool {
        self.scope.is_empty() || self.scope.iter().any(|s| s == language)
    }
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

fn body(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Array(lines) => Some(
            lines
                .iter()
                .filter_map(|l| l.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

fn def(key: &str, o: &serde_json::Map<String, Value>) -> Option<SnippetDef> {
    let mut prefixes = strings(o.get("prefixes"));
    prefixes.extend(strings(o.get("prefix")));
    let key = o
        .get("key")
        .and_then(Value::as_str)
        .unwrap_or(key)
        .to_string();
    Some(SnippetDef {
        body: body(o.get("body"))?,
        description: o
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        scope: o
            .get("scope")
            .and_then(Value::as_str)
            .map(|s| {
                s.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            })
            .unwrap_or_default(),
        prefixes,
        key,
    })
}

/// A snippet file in either shape. Entries without a body are skipped.
pub fn parse_snippets(text: &str) -> Result<Vec<SnippetDef>> {
    Ok(match parse_value(text)? {
        Value::Array(items) => items
            .iter()
            .filter_map(|v| def("", v.as_object()?))
            .collect(),
        Value::Object(map) => map
            .iter()
            .filter_map(|(k, v)| def(k, v.as_object()?))
            .collect(),
        _ => bail!("a snippet file is an array or an object"),
    })
}

/// The language id a snippet file is named by, from a file's name: VS
/// Code's ids, which Fleet's bundles use in their `snippets` lists.
pub fn language_id(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => "rust",
        "json" => "json",
        "jsonc" => "jsonc",
        "toml" => "toml",
        "md" | "markdown" => "markdown",
        "py" | "pyi" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "go" => "go",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "c" | "h" => "c",
        // Every extension the language table reads as C++ (`weep_lang`'s
        // row; the two lists are held alike by a test in the app).
        "cc" | "cp" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" | "inl" | "ipp"
        | "tcc" | "tpp" | "cppm" | "ccm" | "cxxm" | "c++m" | "ixx" => "cpp",
        "cs" => "csharp",
        "swift" => "swift",
        "php" => "php",
        "rb" => "ruby",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "sql" => "sql",
        "sh" | "bash" => "shellscript",
        "yaml" | "yml" => "yaml",
        _ => return None,
    })
}

/// The folder WEEP reads the user's snippets from.
pub fn user_snippets_dir() -> Option<PathBuf> {
    weep_config_dir().map(|d| d.join("snippets"))
}

/// The user's snippets for `language` in `dir`: `<language>.json`, then
/// every `*.code-snippets` file, each in name order. A file that does not
/// parse is skipped (its error is the second value).
pub fn read_user_snippets(dir: &Path, language: &str) -> (Vec<SnippetDef>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    let mut files: Vec<PathBuf> = vec![dir.join(format!("{language}.json"))];
    let mut shared: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "code-snippets"))
                .collect()
        })
        .unwrap_or_default();
    shared.sort();
    files.extend(shared);
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        match parse_snippets(&text) {
            Ok(defs) => out.extend(defs.into_iter().filter(|d| d.applies_to(language))),
            Err(e) => errors.push(format!("{}: {e}", file.display())),
        }
    }
    (out, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fleets_array_shape() {
        let defs = parse_snippets(
            r#"[
              // a comment, as Fleet's settings allow
              { "prefixes": ["wl", "whilelet"], "body": "while let ${1:p} = $2 {\n\t$0\n}",
                "key": "while-let", "description": "Loop while it matches" },
              { "prefixes": ["nobody"], "key": "x" },
            ]"#,
        )
        .unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].key, "while-let");
        assert_eq!(defs[0].name(), "wl");
        assert_eq!(defs[0].prefixes, vec!["wl", "whilelet"]);
        assert!(defs[0].applies_to("rust"));
    }

    #[test]
    fn code_snippets_shape() {
        let defs = parse_snippets(
            r#"{
              "Print": { "prefix": "pr", "body": ["print(", "\t$1)"], "scope": "python, ruby" },
              "Any": { "prefix": ["a", "b"], "body": "$0", "description": "d" }
            }"#,
        )
        .unwrap();
        assert_eq!(defs[0].key, "Print");
        assert_eq!(defs[0].body, "print(\n\t$1)");
        assert!(defs[0].applies_to("ruby") && !defs[0].applies_to("rust"));
        assert_eq!(defs[1].prefixes, vec!["a", "b"]);
        assert!(defs[1].applies_to("rust"));
        assert!(parse_snippets("3").is_err());
    }

    #[test]
    fn user_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("rust.json"),
            r#"[{"prefixes":["r"],"body":"r$0","key":"r","description":""}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("mine.code-snippets"),
            r#"{"A":{"prefix":"a","body":"a","scope":"rust"},"B":{"prefix":"b","body":"b","scope":"go"}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("bad.code-snippets"), "{").unwrap();
        let (defs, errors) = read_user_snippets(dir.path(), "rust");
        let names: Vec<&str> = defs.iter().map(|d| d.name()).collect();
        assert_eq!(names, vec!["r", "a"]);
        assert_eq!(errors.len(), 1);
        assert_eq!(language_id(Path::new("src/main.rs")), Some("rust"));
        assert_eq!(language_id(Path::new("README")), None);
        // C and C++ by VS Code's ids, the rarer C++ extensions too.
        for (file, id) in [
            ("main.c", "c"),
            ("api.h", "c"),
            ("MAIN.C", "c"),
            ("lib.cpp", "cpp"),
            ("lib.c++", "cpp"),
            ("vector.tcc", "cpp"),
            ("inline.inl", "cpp"),
            ("module.ixx", "cpp"),
            ("module.cppm", "cpp"),
            ("api.HPP", "cpp"),
        ] {
            assert_eq!(language_id(Path::new(file)), Some(id), "{file}");
        }
        // What this list never named stays without an id, so such a file
        // keeps the user's `plaintext` snippets, whatever the language
        // table has come to know since.
        for file in [
            "App.vue",
            "App.svelte",
            "index.astro",
            "site.less",
            "page.xhtml",
            "schema.ddl",
            "rows.csv",
            "rows.tsv",
        ] {
            let id = language_id(Path::new(file)).unwrap_or("plaintext");
            assert_eq!(id, "plaintext", "{file}");
        }
        // The files the table reads as JSON with comments are `json` here.
        assert_eq!(language_id(Path::new("tsconfig.json")), Some("json"));
    }
}
