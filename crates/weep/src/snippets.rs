//! M10: a file's snippets, for its prefixes (`insert-snippet`, Tab), the
//! completion popup's snippet rows and WEEP's own Insert Live Template
//! list: WEEP's own small set for the language
//! (`assets/snippets/<language>.json`, in Fleet's `snippets.json` format and
//! of WEEP's own writing: nothing of Fleet's bundled texts is copied), then
//! the user's from `snippets/` in WEEP's config folder
//! (`weep_settings::read_user_snippets`; Fleet has no user snippet file,
//! so this folder is WEEP's own). Language ids are
//! VS Code's, which Fleet's bundles use (`weep_settings::language_id`); a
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

/// Every snippet for the file at `path`: the bundled ones, then the user's.
pub fn for_file(path: Option<&Path>) -> Vec<SnippetDef> {
    let language = path.and_then(language_id).unwrap_or("plaintext");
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

    /// A C or C++ file's snippets go by the language table's id, which is
    /// VS Code's: every extension of the two rows is in
    /// `weep_settings::language_id`'s list under it.
    #[test]
    fn c_and_cpp_files_get_their_own_snippets() {
        for id in ["c", "cpp"] {
            let row = weep_lang::language(id).unwrap();
            for ext in row.extensions {
                let file = format!("file.{ext}");
                assert_eq!(language_id(Path::new(&file)), Some(id), "{file}");
            }
        }
    }
}
