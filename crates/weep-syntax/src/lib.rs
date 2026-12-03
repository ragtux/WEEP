//! Syntax highlighting: tree-sitter grammars and their standard capture
//! names, mapped onto the keys of Fleet's `textAttributes` table so a theme
//! colours WEEP's editor the way it colours Fleet's.
//!
//! `Highlighter::highlight` parses and highlights a whole text (a diff's
//! side, a preview's code block); an editor's document highlights only
//! the rows it shows, from the tree it keeps (`Highlighter::highlight_tree`).

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter as TsHighlighter};

pub mod complete;
mod highlight;
pub mod source;
pub mod structure;
pub mod symbols;
pub use complete::{complete_statement, StatementEdit};
pub use source::Source;
pub use structure::{enclosing_heads, Fold, SyntaxProblem, SyntaxTree};
pub use symbols::{symbol_chain, Symbol, SymbolKind};
pub use tree_sitter::{InputEdit, Point};

/// The languages WEEP ships grammars for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    Json,
    Toml,
    Markdown,
}

impl Language {
    /// The grammar a file is parsed with: its language's in the language
    /// table (`weep_lang`), when WEEP ships that grammar.
    pub fn from_path(path: &Path) -> Option<Language> {
        Language::from_grammar(weep_lang::of_path(path)?.grammar?)
    }

    /// The grammar the language table calls `name`.
    pub fn from_grammar(name: &str) -> Option<Language> {
        Language::all().into_iter().find(|l| l.grammar() == name)
    }

    /// The table's name for this grammar, which is also the id of the
    /// language it is named after.
    pub fn grammar(self) -> &'static str {
        match self {
            Language::Rust => "rust",
            Language::Json => "json",
            Language::Toml => "toml",
            Language::Markdown => "markdown",
        }
    }

    /// The table's row of the language this grammar is named after.
    pub fn row(self) -> &'static weep_lang::Language {
        weep_lang::language(self.grammar()).expect("a row for every grammar")
    }

    /// The name the status bar shows, Fleet's spelling.
    pub fn display_name(self) -> &'static str {
        self.row().name
    }

    /// The line-comment prefix `toggle_line_comment` uses.
    pub fn line_comment(self) -> Option<&'static str> {
        self.row().line_comment
    }

    /// The block-comment delimiters, for a block-comment toggle.
    pub fn block_comment(self) -> Option<(&'static str, &'static str)> {
        self.row().block_comment
    }

    /// Whether typing an opening bracket or quote inserts its closer.
    pub fn auto_pairs(self) -> bool {
        self.row().auto_pairs
    }

    pub fn all() -> [Language; 4] {
        [
            Language::Rust,
            Language::Json,
            Language::Toml,
            Language::Markdown,
        ]
    }
}

/// Tree-sitter's conventional capture names, in the order the highlighter
/// is configured with, paired with the Fleet attribute key each paints as.
/// `configure` matches a capture to the longest of these that prefixes it,
/// so `function.method.call` lands on `function.method`.
pub(crate) const CAPTURES: &[(&str, &str)] = &[
    ("attribute", "metadata"),
    ("boolean", "boolean"),
    ("comment", "comment"),
    ("comment.documentation", "comment.doc"),
    ("constant", "identifier.constant"),
    ("constant.builtin", "boolean"),
    ("constructor", "identifier.type"),
    ("embedded", "identifier"),
    ("escape", "string.escape"),
    ("function", "identifier.function.call"),
    ("function.builtin", "identifier.function.call"),
    ("function.macro", "identifier.function.call"),
    ("function.method", "identifier.function.call"),
    ("keyword", "keyword"),
    ("label", "identifier.constant"),
    ("number", "number"),
    ("operator", "punctuation.operator"),
    ("property", "identifier.field"),
    ("punctuation", "punctuation"),
    ("punctuation.bracket", "punctuation"),
    ("punctuation.delimiter", "punctuation"),
    ("punctuation.special", "punctuation"),
    ("string", "string"),
    ("string.special", "string"),
    ("string.special.key", "key.json"),
    ("tag", "tagName.html"),
    ("type", "identifier.type"),
    ("type.builtin", "identifier.type"),
    ("variable", "identifier.variable"),
    ("variable.builtin", "identifier.this"),
    ("variable.parameter", "identifier.parameter"),
    ("text.title", "markup.heading"),
    ("text.literal", "markup.code.block"),
    ("text.reference", "link"),
    ("text.uri", "link"),
    ("text.emphasis", "markup.italic"),
    ("text.strong", "markup.bold"),
];

/// A highlighted byte range and the Fleet attribute key it paints as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub attribute: &'static str,
}

pub struct Highlighter {
    configs: HashMap<Language, (HighlightConfiguration, highlight::TreeQuery)>,
    inner: TsHighlighter,
}

impl Default for Highlighter {
    fn default() -> Self {
        Highlighter::new()
    }
}

impl Highlighter {
    pub fn new() -> Self {
        let names: Vec<&str> = CAPTURES.iter().map(|(n, _)| *n).collect();
        let mut configs = HashMap::new();
        let mut add = |lang: Language, config: Result<HighlightConfiguration, _>| match config {
            Ok(mut c) => {
                c.configure(&names);
                let query = highlight::TreeQuery::new(&c, injections(lang), &names);
                configs.insert(lang, (c, query));
            }
            Err(e) => eprintln!("weep-syntax: {lang:?} grammar failed to load: {e}"),
        };
        add(
            Language::Rust,
            HighlightConfiguration::new(
                tree_sitter_rust::LANGUAGE.into(),
                "rust",
                tree_sitter_rust::HIGHLIGHTS_QUERY,
                injections(Language::Rust),
                "",
            ),
        );
        add(
            Language::Json,
            HighlightConfiguration::new(
                tree_sitter_json::LANGUAGE.into(),
                "json",
                // tree-sitter-highlight lets the last matching pattern win, and
                // the grammar's `(string) @string` comes after its key pattern;
                // restating the key pattern last gives object keys their own colour.
                &format!(
                    "{}\n(pair key: (_) @string.special.key)",
                    tree_sitter_json::HIGHLIGHTS_QUERY
                ),
                "",
                "",
            ),
        );
        add(
            Language::Toml,
            HighlightConfiguration::new(
                tree_sitter_toml_ng::LANGUAGE.into(),
                "toml",
                tree_sitter_toml_ng::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
        );
        add(
            Language::Markdown,
            HighlightConfiguration::new(
                tree_sitter_md::LANGUAGE.into(),
                "markdown",
                tree_sitter_md::HIGHLIGHT_QUERY_BLOCK,
                injections(Language::Markdown),
                "",
            ),
        );
        Highlighter {
            configs,
            inner: TsHighlighter::new(),
        }
    }

    pub fn supports(&self, language: Language) -> bool {
        self.configs.contains_key(&language)
    }

    /// Highlights `source` in full. Nested captures resolve to the innermost.
    pub fn highlight(&mut self, language: Language, source: &[u8]) -> Vec<Span> {
        let Some((config, _)) = self.configs.get(&language) else {
            return Vec::new();
        };
        let Ok(events) = self.inner.highlight(config, source, None, |_| None) else {
            return Vec::new();
        };
        let mut spans = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        for event in events.flatten() {
            match event {
                HighlightEvent::HighlightStart(h) => stack.push(h.0),
                HighlightEvent::HighlightEnd => {
                    stack.pop();
                }
                HighlightEvent::Source { start, end } => {
                    if let Some((_, attribute)) = stack.last().and_then(|h| CAPTURES.get(*h)) {
                        spans.push(Span {
                            range: start..end,
                            attribute,
                        });
                    }
                }
            }
        }
        spans
    }

    /// The spans of `tree` (of `source`) over the bytes `range`, cut to it:
    /// what [`Highlighter::highlight`] gives for that text, without parsing.
    pub fn highlight_tree<S: Source + ?Sized>(
        &self,
        tree: &SyntaxTree,
        source: &S,
        range: Range<usize>,
    ) -> Vec<Span> {
        match self.configs.get(&tree.language()) {
            Some((config, query)) => {
                highlight::highlight_tree(config, query, tree.tree(), source, range)
            }
            None => Vec::new(),
        }
    }
}

/// The injection patterns each grammar's highlighting is made with (ahead
/// of its highlight patterns in one query).
fn injections(language: Language) -> &'static str {
    match language {
        Language::Rust => tree_sitter_rust::INJECTIONS_QUERY,
        Language::Markdown => tree_sitter_md::INJECTION_QUERY_BLOCK,
        Language::Json | Language::Toml => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs_for(lang: Language, src: &str, needle: &str) -> Vec<&'static str> {
        let mut h = Highlighter::new();
        let spans = h.highlight(lang, src.as_bytes());
        let at = src.find(needle).unwrap();
        spans
            .iter()
            .filter(|s| s.range.start <= at && at < s.range.end)
            .map(|s| s.attribute)
            .collect()
    }

    #[test]
    fn rust_keywords_strings_and_calls() {
        let src = "fn main() { let s = \"hi\"; println!(\"{}\", s); } // done";
        assert_eq!(attrs_for(Language::Rust, src, "fn"), ["keyword"]);
        assert_eq!(attrs_for(Language::Rust, src, "\"hi\""), ["string"]);
        assert_eq!(
            attrs_for(Language::Rust, src, "main"),
            ["identifier.function.call"]
        );
        assert_eq!(attrs_for(Language::Rust, src, "// done"), ["comment"]);
    }

    #[test]
    fn json_keys_and_values() {
        let src = r#"{ "name": "weep", "n": 3, "ok": true }"#;
        assert_eq!(attrs_for(Language::Json, src, "\"name\""), ["key.json"]);
        assert_eq!(attrs_for(Language::Json, src, "\"weep\""), ["string"]);
        assert_eq!(attrs_for(Language::Json, src, "3"), ["number"]);
        assert_eq!(attrs_for(Language::Json, src, "true"), ["boolean"]);
    }

    #[test]
    fn toml_and_markdown_load() {
        let mut h = Highlighter::new();
        assert!(!h
            .highlight(Language::Toml, b"[package]\nname = \"weep\"\n")
            .is_empty());
        assert!(!h
            .highlight(Language::Markdown, b"# Title\n\ntext\n")
            .is_empty());
    }

    #[test]
    fn language_from_path() {
        assert_eq!(
            Language::from_path(Path::new("a/b.rs")),
            Some(Language::Rust)
        );
        assert_eq!(
            Language::from_path(Path::new("Cargo.toml")),
            Some(Language::Toml)
        );
        assert_eq!(Language::from_path(Path::new("x.txt")), None);
        assert_eq!(
            Language::from_path(Path::new("x.jsonc")),
            Some(Language::Json)
        );
    }

    #[test]
    fn every_grammar_has_its_row_and_every_rows_grammar_is_shipped() {
        for l in Language::all() {
            assert_eq!(l.row().grammar, Some(l.grammar()));
            assert_eq!(Language::from_grammar(l.grammar()), Some(l));
        }
        for row in weep_lang::LANGUAGES {
            if let Some(grammar) = row.grammar {
                assert!(Language::from_grammar(grammar).is_some(), "{grammar}");
            }
        }
        assert_eq!(Language::Rust.line_comment(), Some("// "));
        assert_eq!(Language::Toml.line_comment(), Some("# "));
        assert_eq!(Language::Json.line_comment(), None);
        assert_eq!(Language::Markdown.block_comment(), Some(("<!--", "-->")));
        assert_eq!(Language::Json.display_name(), "JSON");
    }
}
