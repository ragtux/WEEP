//! M10: a file's snippets, for its prefixes (`insert-snippet`, Tab), the
//! completion popup's snippet rows and WEEP's own Insert Live Template
//! list: WEEP's own small set for the language
//! (`assets/snippets/<language>.json`, in Fleet's `snippets.json` format and
//! of WEEP's own writing: nothing of Fleet's bundled texts is copied), then
//! the user's from `snippets/` in WEEP's config folder
//! (`weep_settings::read_user_snippets`; Fleet has no user snippet file,
//! so this folder is WEEP's own). Language ids are
//! VS Code's, which Fleet's bundles use (`weep_settings::language_id`), and
//! for an extension that list does not know the language table's id. A
//! file of no known language gets the user's snippets for `plaintext` and
//! those with no scope.

use std::path::Path;
use weep_settings::{language_id, parse_snippets, read_user_snippets, SnippetDef};

const BUNDLED: &[(&str, &str)] = &[
    ("rust", include_str!("../assets/snippets/rust.json")),
    ("markdown", include_str!("../assets/snippets/markdown.json")),
];

/// WEEP's own snippets for `language`.
pub fn bundled(language: &str) -> Vec<SnippetDef> {
    BUNDLED
        .iter()
        .filter(|(id, _)| *id == language)
        .flat_map(|(_, text)| parse_snippets(text).unwrap_or_default())
        .collect()
}

/// The language id a file's snippets are kept under. VS Code's id for the
/// extension comes first, as it always did, so a snippet file a user wrote
/// stays found (`tsconfig.json` is `jsonc` in the language table and
/// `json` here); the table names what that list does not know (C++'s
/// rarer extensions).
fn language_of(path: Option<&Path>) -> &'static str {
    path.and_then(language_id)
        .or_else(|| path.and_then(weep_lang::of_path).map(|row| row.id))
        .unwrap_or("plaintext")
}

/// Every snippet for the file at `path`: the bundled ones, then the user's.
pub fn for_file(path: Option<&Path>) -> Vec<SnippetDef> {
    let language = language_of(path);
    let mut out = bundled(language);
    if let Some(dir) = weep_settings::user_snippets_dir() {
        let (user, errors) = read_user_snippets(&dir, language);
        for e in errors {
            eprintln!("weep: snippets: {e}");
        }
        out.extend(user);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_text::snippet::{parse, CaretVars, Environment, Layout};

    #[test]
    fn bundled_sets_parse_and_expand() {
        for (language, text) in BUNDLED {
            let defs = parse_snippets(text).expect(language);
            assert!(!defs.is_empty(), "{language}");
            for d in &defs {
                assert!(!d.key.is_empty() && !d.prefixes.is_empty(), "{}", d.key);
                let env = Environment {
                    file: Some("/w/src/lib.rs".into()),
                    ..Default::default()
                };
                let caret = CaretVars::default();
                let e = parse(&d.body).expand(&|n| env.resolve(n, &caret), &Layout::default());
                // Every bundled body is real snippet syntax: no `${` is left.
                assert!(!e.text.contains("${"), "{}: {}", d.key, e.text);
            }
        }
        let rust = bundled("rust");
        let newtype = rust.iter().find(|d| d.name() == "newtype").unwrap();
        let e = parse(&newtype.body).plain();
        assert_eq!(e.stops.iter().filter(|s| s.index == 1).count(), 3);
        let moddoc = rust.iter().find(|d| d.name() == "moddoc").unwrap();
        let env = Environment {
            file: Some("/w/src/parser.rs".into()),
            ..Default::default()
        };
        let e = parse(&moddoc.body).expand(
            &|n| env.resolve(n, &CaretVars::default()),
            &Layout::default(),
        );
        assert_eq!(e.text, "//! Parser: ");
        assert!(bundled("go").is_empty());
    }

    #[test]
    fn a_files_snippets_keep_the_id_they_were_written_under() {
        for (file, id) in [
            ("src/lib.rs", "rust"),
            ("tsconfig.json", "json"),
            ("data.json", "json"),
            ("app.py", "python"),
            ("main.c", "c"),
            ("api.h", "c"),
            ("lib.cpp", "cpp"),
            // Extensions only the language table knows.
            ("lib.c++", "cpp"),
            ("vector.tcc", "cpp"),
            ("module.ixx", "cpp"),
            ("notes.txt", "plaintext"),
        ] {
            assert_eq!(language_of(Some(Path::new(file))), id, "{file}");
        }
        assert_eq!(language_of(None), "plaintext");
    }
}
