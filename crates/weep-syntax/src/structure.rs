//! Structure on top of a real `tree_sitter::Tree`: what the editor needs for
//! expand/shrink selection, folding, bracket matching and sticky scope lines.
//!
//! Every offset here is a BYTE offset into the source text (the editor maps
//! them to char offsets itself); rows are 0-based line indices.

use crate::layers::{self, Layer};
use crate::source::Source;
use crate::Language;
use std::cmp::Reverse;
use std::ops::Range;
use tree_sitter::{InputEdit, Node, Parser, Tree};

/// A foldable region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fold {
    /// The row holding the fold's head (the opener).
    pub start_row: usize,
    /// The row holding the closer; always `> start_row`.
    pub end_row: usize,
    /// The bytes folded away: from just after the opening delimiter to just
    /// before the closing one (for a block comment: after `/*` to before `*/`;
    /// for a markdown section or TOML table: from the end of the first line to
    /// the node's end, trailing blank lines excluded).
    pub inner: Range<usize>,
    /// The bytes `start_row` and `end_row` are the tree's rows of. The tree
    /// starts a row at `\n` only; the editor's rows come from these.
    pub ends: Range<usize>,
}

/// A parsed document: the tree plus the parser that produced it, kept so a
/// re-parse can reuse the old tree.
///
/// A grammar with embedded languages (the web pack: HTML's `<style>` and
/// `<script>`) has a tree per embedded range beside its own, its layers
/// (`crate::layers`): parsed with it, told the same edits, and read by
/// everything below, each range by its own grammar.
pub struct SyntaxTree {
    language: Language,
    parser: Parser,
    tree: Tree,
    layers: Vec<Layer>,
}

impl std::fmt::Debug for SyntaxTree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxTree")
            .field("language", &self.language)
            .field("root", &self.tree.root_node().to_sexp())
            .finish()
    }
}

/// The grammar itself; None for one this build does not have
/// ([`Language::bundled`]).
pub(crate) fn grammar(language: Language) -> Option<tree_sitter::Language> {
    Some(match language {
        Language::Rust => tree_sitter_rust::LANGUAGE.into(),
        Language::C => tree_sitter_c::LANGUAGE.into(),
        Language::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        Language::Json => tree_sitter_json::LANGUAGE.into(),
        Language::Toml => tree_sitter_toml_ng::LANGUAGE.into(),
        Language::Markdown => tree_sitter_md::LANGUAGE.into(),
        Language::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        Language::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Language::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
        #[cfg(feature = "sql")]
        Language::Sql => tree_sitter_sequel::LANGUAGE.into(),
        #[cfg(not(feature = "sql"))]
        Language::Sql => return None,
        Language::Html => tree_sitter_html::LANGUAGE.into(),
        Language::Css => tree_sitter_css::LANGUAGE.into(),
        Language::Scss => tree_sitter_scss::language(),
        Language::Less => tree_sitter_less::language(),
        Language::Vue => tree_sitter_vue_next::LANGUAGE.into(),
        Language::Svelte => tree_sitter_svelte_ng::LANGUAGE.into(),
        Language::Astro => tree_sitter_astro_next::LANGUAGE.into(),
    })
}

const OPENERS: [&str; 3] = ["{", "[", "("];

fn closer_of(opener: &str) -> Option<&'static str> {
    Some(match opener {
        "{" => "}",
        "[" => "]",
        "(" => ")",
        "<" => ">",
        _ => return None,
    })
}

fn opener_of(closer: &str) -> Option<&'static str> {
    Some(match closer {
        "}" => "{",
        "]" => "[",
        ")" => "(",
        ">" => "<",
        _ => return None,
    })
}

/// Rust nodes whose `<` and `>` children are a bracket pair rather than
/// comparison operators.
const ANGLE_PARENTS: [&str; 4] = [
    "type_arguments",
    "type_parameters",
    "bracketed_type",
    "for_lifetimes",
];

/// Visits every node in pre-order; `f` returns whether to descend into the
/// node's children.
fn walk(root: Node<'_>, mut f: impl FnMut(Node<'_>) -> bool) {
    let mut cursor = root.walk();
    loop {
        let descend = f(cursor.node());
        if descend && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

fn byte_range(node: Node<'_>) -> Range<usize> {
    node.start_byte()..node.end_byte()
}

impl SyntaxTree {
    /// Parses `text` with the language's grammar; None when none is bundled or
    /// parsing fails.
    pub fn parse(language: Language, text: &str) -> Option<SyntaxTree> {
        let mut parser = Parser::new();
        parser.set_language(&grammar(language)?).ok()?;
        let tree = parser.parse(text, None)?;
        let layers = layers::parse(language, &tree, text, Vec::new());
        Some(SyntaxTree {
            language,
            parser,
            tree,
            layers,
        })
    }

    /// Re-parses `text` from scratch (the tree is kept as it was if parsing
    /// fails, which only happens on cancellation or a timeout).
    pub fn reparse(&mut self, text: &str) {
        if let Some(tree) = self.parser.parse(text, None) {
            self.tree = tree;
            self.layers = layers::parse(self.language, &self.tree, text, Vec::new());
        }
    }

    /// Re-parses after one edit, reusing the unchanged parts of the old tree.
    /// `edit` describes the change in bytes and points as tree-sitter wants it;
    /// `text` is the document after the edit.
    pub fn reparse_edited(&mut self, edit: &InputEdit, text: &str) {
        self.edit(edit);
        self.reparse_source(text);
    }

    /// [`SyntaxTree::parse`] reading `source` in pieces (the editor's rope).
    pub fn parse_source<S: Source + ?Sized>(language: Language, source: &S) -> Option<SyntaxTree> {
        let mut parser = Parser::new();
        parser.set_language(&grammar(language)?).ok()?;
        let tree = parser.parse_with_options(&mut |byte, _| source.piece_at(byte), None, None)?;
        let layers = layers::parse(language, &tree, source, Vec::new());
        Some(SyntaxTree {
            language,
            parser,
            tree,
            layers,
        })
    }

    /// A copy of the tree with a parser of its own, to parse again on
    /// another thread (a tree's copy shares its nodes; either may then be
    /// edited on its own).
    pub fn fork(&self) -> Option<SyntaxTree> {
        let mut parser = Parser::new();
        parser.set_language(&grammar(self.language)?).ok()?;
        Some(SyntaxTree {
            language: self.language,
            parser,
            tree: self.tree.clone(),
            layers: self.layers.iter().map(Layer::fork).collect(),
        })
    }

    /// Tells the tree about one change to its text, without parsing: a
    /// [`SyntaxTree::reparse_source`] follows the edits, in the order they
    /// were made. Each edit's bytes and points are in the text as it was
    /// just before it.
    pub fn edit(&mut self, edit: &InputEdit) {
        self.tree.edit(edit);
        for layer in &mut self.layers {
            layer.edit(edit);
        }
        // A range the edit emptied is no layer until the next parse.
        self.layers.retain(|l| !l.ranges.is_empty());
    }

    /// Parses `source` again after [`SyntaxTree::edit`]s, reusing every
    /// part of the old tree the edits left (the tree is kept as it was if
    /// parsing fails).
    pub fn reparse_source<S: Source + ?Sized>(&mut self, source: &S) {
        if let Some(tree) = self.parser.parse_with_options(
            &mut |byte, _| source.piece_at(byte),
            Some(&self.tree),
            None,
        ) {
            self.tree = tree;
            let old = std::mem::take(&mut self.layers);
            self.layers = layers::parse(self.language, &self.tree, source, old);
        }
    }

    /// The file's own grammar; a place inside an embedded range has its
    /// own ([`SyntaxTree::language_at`]).
    pub fn language(&self) -> Language {
        self.language
    }

    /// The embedded languages' trees, in document order, a layer's own
    /// layers after it. Empty for a grammar without embedded languages.
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// The innermost layer holding `byte`, its ends included.
    pub fn layer_at(&self, byte: usize) -> Option<&Layer> {
        self.layers.iter().rev().find(|l| l.holds(byte))
    }

    /// The innermost layer holding the whole of `range`.
    fn layer_of(&self, range: &Range<usize>) -> Option<&Layer> {
        self.layers.iter().rev().find(|l| l.holds_range(range))
    }

    /// The grammar `byte` is written in: an embedded range's (a
    /// `<style>`'s CSS inside HTML), else the file's. What a comment
    /// toggle at `byte` takes its marks from, so a fragment's layer (an
    /// expression in Astro's markup) is passed over for the one around it.
    pub fn language_at(&self, byte: usize) -> Language {
        self.layers
            .iter()
            .rev()
            .find(|l| !l.fragment && l.holds(byte))
            .map_or(self.language, Layer::language)
    }

    /// The underlying tree, for callers that want to walk it themselves.
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The byte range of the smallest NAMED node that contains `range` and is
    /// strictly larger than it, so repeated calls walk outwards: word ->
    /// expression -> statement -> block -> ... -> whole file. None once
    /// `range` is the root's range. Anonymous nodes (punctuation) do not count,
    /// and a node with the same range as `range` is skipped.
    fn expand_in(tree: &Tree, range: Range<usize>) -> Option<Range<usize>> {
        let root = tree.root_node();
        let mut node = root.descendant_for_byte_range(range.start, range.end)?;
        loop {
            let r = byte_range(node);
            let strictly_larger = r.start <= range.start && r.end >= range.end && (r != range);
            if node.is_named() && strictly_larger {
                return Some(r);
            }
            node = node.parent()?;
        }
    }

    /// The reverse step for a selection that is exactly some node's range: the
    /// largest named child of that node that contains `byte` (the caret) or,
    /// when none does, the first named child. None when `range` is not a
    /// node's range or the node has no named children.
    fn shrink_in(tree: &Tree, range: Range<usize>, byte: usize) -> Option<Range<usize>> {
        let root = tree.root_node();
        let mut node = root.descendant_for_byte_range(range.start, range.end)?;
        // The deepest node with exactly this range; if it is anonymous (a
        // keyword standing alone), the named ancestor with the same range.
        loop {
            let r = byte_range(node);
            if r.start < range.start || r.end > range.end {
                return None;
            }
            if r == range && node.is_named() {
                break;
            }
            node = node.parent()?;
        }
        let mut cursor = node.walk();
        let children: Vec<Node> = node.named_children(&mut cursor).collect();
        let best = children
            .iter()
            .filter(|c| c.start_byte() <= byte && byte <= c.end_byte())
            .max_by_key(|c| c.end_byte() - c.start_byte())
            .or_else(|| children.first());
        best.map(|c| byte_range(*c))
    }

    /// Every foldable region, sorted by start row, then by start byte, then by
    /// length descending (outer before inner).
    ///
    /// A node is foldable when it spans more than one row and either its first
    /// child is an anonymous `{`, `[` or `(` and its last child the matching
    /// closer (rust blocks, declaration lists, struct bodies, enum variant
    /// lists, match blocks, use lists, arrays, call arguments, parameter lists;
    /// json objects and arrays; toml arrays and inline tables), or it is a
    /// language-specific region: rust `block_comment`, markdown `section`
    /// (one with a heading), toml `table` and `table_array_element`.
    fn folds_in(language: Language, tree: &Tree, text: &str) -> Vec<Fold> {
        let mut folds = Vec::new();
        walk(tree.root_node(), |node| {
            if node.start_position().row == node.end_position().row {
                // Nothing inside a single row can span rows either.
                return false;
            }
            if let Some(fold) = bracket_fold(node).or_else(|| region_fold(language, node, text)) {
                folds.push(fold);
            }
            true
        });
        sort_folds(&mut folds);
        if language == Language::Sql {
            // A statement whose rows are a bracket's (`CREATE TABLE t (`
            // to `);`) folds once, at the bracket: of two folds on the
            // same rows the narrower stays.
            folds.dedup_by(|a, b| {
                let same = (a.start_row, a.end_row) == (b.start_row, b.end_row);
                if same && a.inner.len() < b.inner.len() {
                    std::mem::swap(a, b);
                }
                same
            });
        }
        folds
    }

    /// The bracket pair when `byte` is at (or right after) an anonymous
    /// bracket token `(` `)` `[` `]` `{` `}`, or `<` `>` where the grammar
    /// makes them a pair (rust type arguments): the byte offsets of the opener
    /// and the closer, found as sibling tokens inside the same parent. None
    /// otherwise; brackets inside strings and comments are plain text to the
    /// grammar, so they never match.
    fn matching_bracket_in(tree: &Tree, byte: usize) -> Option<(usize, usize)> {
        let root = tree.root_node();
        let at = |b: usize| {
            root.descendant_for_byte_range(b, b)
                .filter(|n| !n.is_named() && is_bracket_token(*n))
        };
        let token = at(byte).or_else(|| byte.checked_sub(1).and_then(at))?;
        let kind = token.kind();
        let parent = token.parent()?;
        if matches!(kind, "<" | ">") && !ANGLE_PARENTS.contains(&parent.kind()) {
            return None;
        }
        let mut cursor = parent.walk();
        let siblings: Vec<Node> = parent.children(&mut cursor).collect();
        let index = siblings
            .iter()
            .position(|s| s.start_byte() == token.start_byte() && s.kind() == kind)?;
        if let Some(closer) = closer_of(kind) {
            let close = siblings[index + 1..]
                .iter()
                .find(|s| !s.is_named() && s.kind() == closer)?;
            Some((token.start_byte(), close.start_byte()))
        } else {
            let opener = opener_of(kind)?;
            let open = siblings[..index]
                .iter()
                .rev()
                .find(|s| !s.is_named() && s.kind() == opener)?;
            Some((open.start_byte(), token.start_byte()))
        }
    }

    /// Syntax error ranges: `ERROR` nodes and the zero-width `MISSING` tokens
    /// the parser inserted to recover. None for a grammar whose errors are
    /// not problems ([`Language::reports_syntax_errors`]).
    fn errors_in(language: Language, tree: &Tree) -> Vec<Range<usize>> {
        let root = tree.root_node();
        if !root.has_error() || !language.reports_syntax_errors() {
            return Vec::new();
        }
        let mut errors = Vec::new();
        walk(root, |node| {
            if node.is_error() || node.is_missing() {
                errors.push(byte_range(node));
                return false;
            }
            node.has_error()
        });
        errors
    }

    /// The comments of `text` (the text this tree was parsed from), as byte
    /// ranges in document order (M12, the TODO tool): every node whose kind
    /// names a comment (SQL's `/* */` is `marginalia`), and a node that is
    /// the language's block comment whole where the grammar has no comment
    /// node for it (Markdown's `<!-- -->`, an `html_block`).
    fn comments_in(language: Language, tree: &Tree, text: &str) -> Vec<Range<usize>> {
        let block = language.block_comment();
        let mut out = Vec::new();
        walk(tree.root_node(), |node| {
            let kind = node.kind();
            let range = byte_range(node);
            let whole_block = || {
                block.is_some_and(|(open, close)| {
                    node.is_named()
                        && text
                            .get(range.clone())
                            .map(str::trim)
                            .is_some_and(|t| t.starts_with(open) && t.ends_with(close))
                })
            };
            if kind.contains("comment") || kind == "marginalia" {
                out.push(range);
                return false;
            }
            // A string's text is never a comment, whatever it holds.
            if kind.contains("string") || kind.contains("literal") {
                return false;
            }
            if whole_block() {
                out.push(range);
                return false;
            }
            true
        });
        out
    }

    /// The string literals of the tree, as byte ranges in document order
    /// (Fleet's spellchecker checks their words): the outermost node whose
    /// kind names a string (`string_literal`, `raw_string_literal`, a
    /// template string), never one inside a comment, and no character
    /// literal.
    fn strings_in(tree: &Tree) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        walk(tree.root_node(), |node| {
            let kind = node.kind();
            if kind.contains("comment") || kind == "marginalia" {
                return false;
            }
            if kind.contains("string") && node.is_named() && !kind.contains("char") {
                out.push(byte_range(node));
                return false;
            }
            true
        });
        out
    }

    /// The syntax errors with a message each (M6): an `ERROR` node is a
    /// "Syntax error", a zero-width `MISSING` token names what the parser
    /// inserted. Byte ranges, in document order. None for a grammar whose
    /// errors are not problems ([`Language::reports_syntax_errors`]).
    fn problems_in(language: Language, tree: &Tree) -> Vec<SyntaxProblem> {
        let root = tree.root_node();
        if !root.has_error() || !language.reports_syntax_errors() {
            return Vec::new();
        }
        let mut problems = Vec::new();
        walk(root, |node| {
            if node.is_missing() {
                problems.push(SyntaxProblem {
                    range: byte_range(node),
                    message: format!("Missing '{}'", node.kind()),
                });
                return false;
            }
            if node.is_error() {
                problems.push(SyntaxProblem {
                    range: byte_range(node),
                    message: "Syntax error".to_string(),
                });
                return false;
            }
            node.has_error()
        });
        problems.sort_by_key(|p| (p.range.start, p.range.end));
        problems
    }
}

/// What a tree is asked, over its layers: each of the methods above is the
/// same question of one tree (the file's own, or an embedded range's by
/// its own grammar).
impl SyntaxTree {
    /// See `expand_in`. Inside an embedded range its own tree walks
    /// outwards first, as far as its text goes; then the file's.
    pub fn expand(&self, range: Range<usize>) -> Option<Range<usize>> {
        if let Some(layer) = self.layer_of(&range) {
            let inner = Self::expand_in(&layer.tree, range.clone());
            if let Some(inner) = inner.filter(|r| layer.holds_range(r)) {
                return Some(inner);
            }
        }
        Self::expand_in(&self.tree, range)
    }

    /// See `shrink_in`.
    pub fn shrink(&self, range: Range<usize>, byte: usize) -> Option<Range<usize>> {
        if let Some(layer) = self.layer_of(&range) {
            if let Some(inner) = Self::shrink_in(&layer.tree, range.clone(), byte) {
                return Some(inner);
            }
        }
        Self::shrink_in(&self.tree, range, byte)
    }

    /// See `folds_in`. An embedded range folds by its own grammar's rules
    /// (a `<style>`'s blocks, a `<script>`'s).
    pub fn folds(&self, text: &str) -> Vec<Fold> {
        let mut folds = Self::folds_in(self.language, &self.tree, text);
        if !self.layers.is_empty() {
            for layer in &self.layers {
                folds.extend(Self::folds_in(layer.language, &layer.tree, text));
            }
            sort_folds(&mut folds);
        }
        folds
    }

    /// See `matching_bracket_in`.
    pub fn matching_bracket(&self, byte: usize) -> Option<(usize, usize)> {
        self.layer_at(byte)
            .and_then(|layer| Self::matching_bracket_in(&layer.tree, byte))
            .or_else(|| Self::matching_bracket_in(&self.tree, byte))
    }

    /// See `errors_in`. An embedded range's errors are its own grammar's,
    /// unless its injection says they are no problems (`weep.fragment`).
    pub fn errors(&self) -> Vec<Range<usize>> {
        let mut errors = Self::errors_in(self.language, &self.tree);
        if !self.layers.is_empty() {
            // A fragment's pieces are no whole program: unsaid.
            for layer in self.layers.iter().filter(|l| !l.fragment) {
                errors.extend(Self::errors_in(layer.language, &layer.tree));
            }
            errors.sort_by_key(|r| (r.start, r.end));
        }
        errors
    }

    /// See `comments_in`.
    pub fn comments(&self, text: &str) -> Vec<Range<usize>> {
        let mut out = Self::comments_in(self.language, &self.tree, text);
        if !self.layers.is_empty() {
            for layer in &self.layers {
                out.extend(Self::comments_in(layer.language, &layer.tree, text));
            }
            out.sort_by_key(|r| (r.start, r.end));
        }
        out
    }

    /// See `strings_in`; the embedded layers' strings included.
    pub fn strings(&self) -> Vec<Range<usize>> {
        let mut out = Self::strings_in(&self.tree);
        if !self.layers.is_empty() {
            for layer in &self.layers {
                out.extend(Self::strings_in(&layer.tree));
            }
            out.sort_by_key(|r| (r.start, r.end));
            // A layer inside a host's string (a template's) keeps the host's.
            let mut kept: Vec<Range<usize>> = Vec::with_capacity(out.len());
            for r in out {
                match kept.last() {
                    Some(last) if r.start < last.end => {}
                    _ => kept.push(r),
                }
            }
            out = kept;
        }
        out
    }

    /// See `problems_in`.
    pub fn problems(&self) -> Vec<SyntaxProblem> {
        let mut problems = Self::problems_in(self.language, &self.tree);
        if !self.layers.is_empty() {
            for layer in self.layers.iter().filter(|l| !l.fragment) {
                problems.extend(Self::problems_in(layer.language, &layer.tree));
            }
            problems.sort_by_key(|p| (p.range.start, p.range.end));
        }
        problems
    }
}

/// Folds in the order the editor reads them, each once.
fn sort_folds(folds: &mut Vec<Fold>) {
    folds.sort_by_key(|f| (f.start_row, f.inner.start, Reverse(f.inner.end)));
    folds.dedup_by(|a, b| (a.start_row, a.end_row, &a.inner) == (b.start_row, b.end_row, &b.inner));
}

/// One syntax error: where (bytes) and what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxProblem {
    pub range: Range<usize>,
    pub message: String,
}

fn is_bracket_token(node: Node<'_>) -> bool {
    matches!(node.kind(), "(" | ")" | "[" | "]" | "{" | "}" | "<" | ">")
}

/// Rule (a): a node delimited by an anonymous bracket pair.
fn bracket_fold(node: Node<'_>) -> Option<Fold> {
    let first = node.child(0)?;
    let last = node.child(node.child_count() - 1)?;
    if first.is_named() || last.is_named() || first.id() == last.id() {
        return None;
    }
    if !OPENERS.contains(&first.kind()) || closer_of(first.kind())? != last.kind() {
        return None;
    }
    let start_row = node.start_position().row;
    let end_row = last.start_position().row;
    (end_row > start_row).then(|| Fold {
        start_row,
        end_row,
        inner: first.end_byte()..last.start_byte(),
        ends: node.start_byte()..last.start_byte(),
    })
}

/// Rule (b): a language-specific region.
fn region_fold(language: Language, node: Node<'_>, text: &str) -> Option<Fold> {
    match (language, node.kind()) {
        (Language::Rust, "block_comment")
        | (
            Language::JavaScript
            | Language::TypeScript
            | Language::Tsx
            | Language::C
            | Language::Cpp
            | Language::Css
            | Language::Scss
            | Language::Less,
            "comment",
        ) => block_comment_fold(node, text),
        // An element over several rows: from the end of its start tag to
        // its end tag. A `<!-- -->` comment between its marks.
        (
            Language::Html | Language::Vue | Language::Svelte | Language::Astro,
            "element" | "script_element" | "style_element" | "template_element",
        ) => {
            let open = node.child(0).filter(|c| c.kind() == "start_tag")?;
            let close = node
                .child(node.child_count() - 1)
                .filter(|c| c.kind() == "end_tag")?;
            let start_row = open.end_position().row;
            let end_row = close.start_position().row;
            (end_row > start_row).then(|| Fold {
                start_row,
                end_row,
                inner: open.end_byte()..close.start_byte(),
                ends: open.end_byte() - 1..close.start_byte(),
            })
        }
        // Astro's frontmatter: from the end of its first fence to its
        // second.
        (Language::Astro, "frontmatter") => {
            let open = node.child(0).filter(|c| c.kind() == "---")?;
            let close = node
                .child(node.child_count() - 1)
                .filter(|c| c.kind() == "---" && c.id() != open.id())?;
            let start_row = open.end_position().row;
            let end_row = close.start_position().row;
            (end_row > start_row).then(|| Fold {
                start_row,
                end_row,
                inner: open.end_byte()..close.start_byte(),
                ends: open.start_byte()..close.start_byte(),
            })
        }
        (Language::Html | Language::Vue | Language::Svelte | Language::Astro, "comment") => {
            delimited_fold(node, text, "<!--", "-->")
        }
        // Svelte's blocks and their branches (`{#if}`, `{:else}`).
        (Language::Svelte, _) => crate::svelte::fold(node),
        (Language::Markdown, "section") => {
            let heading = node.named_child(0)?;
            if !matches!(heading.kind(), "atx_heading" | "setext_heading") {
                return None;
            }
            line_region_fold(node, text)
        }
        (Language::Toml, "table" | "table_array_element") => line_region_fold(node, text),
        // A `/* */` comment; a statement over several lines, from the end
        // of its first; a body between dollar quotes (`AS $$ … $$`).
        (Language::Sql, "marginalia") => block_comment_fold(node, text),
        (Language::Sql, "statement") if node.parent().is_some_and(|p| p.kind() == "program") => {
            line_region_fold(node, text)
        }
        (Language::Sql, "function_body" | "procedure_body") => {
            let mut cursor = node.walk();
            let quotes: Vec<Node> = node
                .children(&mut cursor)
                .filter(|c| c.kind() == "dollar_quote")
                .collect();
            let (open, close) = (quotes.first()?, quotes.last()?);
            let start_row = open.start_position().row;
            let end_row = close.start_position().row;
            (open.id() != close.id() && end_row > start_row).then(|| Fold {
                start_row,
                end_row,
                inner: open.end_byte()..close.start_byte(),
                ends: open.start_byte()..close.start_byte(),
            })
        }
        _ => None,
    }
}

/// A `/* */` comment over several rows, folded between its marks.
fn block_comment_fold(node: Node<'_>, text: &str) -> Option<Fold> {
    delimited_fold(node, text, "/*", "*/")
}

/// A node that is `open … close` over several rows, folded between the
/// two marks.
fn delimited_fold(node: Node<'_>, text: &str, open: &str, close: &str) -> Option<Fold> {
    let range = byte_range(node);
    let body = text.get(range.clone())?;
    if !body.starts_with(open) || !body.ends_with(close) || body.len() < open.len() + close.len() {
        return None;
    }
    let start_row = node.start_position().row;
    let end_row = node.end_position().row;
    (end_row > start_row).then(|| Fold {
        start_row,
        end_row,
        inner: range.start + open.len()..range.end - close.len(),
        ends: range.clone(),
    })
}

/// A fold from the end of the node's first line to the end of its last
/// non-blank line.
fn line_region_fold(node: Node<'_>, text: &str) -> Option<Fold> {
    let range = byte_range(node);
    let body = text.get(range.clone())?;
    let first_line_end = range.start + body.find('\n')?;
    let trimmed_end = range.start + body.trim_end().len();
    if trimmed_end <= first_line_end {
        return None;
    }
    let start_row = node.start_position().row;
    let end_row = start_row + text[range.start..trimmed_end].matches('\n').count();
    (end_row > start_row).then_some(Fold {
        start_row,
        end_row,
        inner: first_line_end..trimmed_end,
        ends: range.start..trimmed_end,
    })
}

/// The heads of the folds enclosing `row` (`start_row < row <= end_row`),
/// outermost first: what the editor shows as sticky lines when `row` is the
/// first visible row.
pub fn enclosing_heads(folds: &[Fold], row: usize) -> Vec<usize> {
    let mut heads: Vec<usize> = folds
        .iter()
        .filter(|f| f.start_row < row && row <= f.end_row)
        .map(|f| f.start_row)
        .collect();
    heads.sort_unstable();
    heads.dedup();
    heads
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(folds: &[Fold]) -> Vec<(usize, usize, Range<usize>)> {
        let row = |f: &Fold| (f.start_row, f.end_row, f.inner.clone());
        folds.iter().map(row).collect()
    }

    const RUST: &str = "fn main() {\n    let s = \"a)\";\n    foo(1, (2, 3));\n    if s.is_empty() {\n        bar();\n    }\n}\n";

    const JSON: &str = "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": true\n}\n";

    const MARKDOWN: &str = "# One\ntext one\n\n## Two\ntext two\n";

    const TOML: &str = "[a]\nx = 1\n\n[b]\ny = 2\n";

    /// The byte range of the first occurrence of `needle` in `text`.
    fn span(text: &str, needle: &str) -> Range<usize> {
        let start = text.find(needle).unwrap();
        start..start + needle.len()
    }

    fn at(text: &str, needle: &str) -> usize {
        text.find(needle).unwrap()
    }

    fn parse(language: Language, text: &str) -> SyntaxTree {
        SyntaxTree::parse(language, text).expect("grammar parses")
    }

    #[test]
    fn parses_every_language() {
        for language in Language::all().into_iter().filter(|l| l.bundled()) {
            let tree = SyntaxTree::parse(language, "").unwrap();
            assert_eq!(tree.language(), language);
        }
        parse(Language::Rust, RUST);
        parse(Language::Json, JSON);
        parse(Language::Markdown, MARKDOWN);
        parse(Language::Toml, TOML);
        #[cfg(feature = "sql")]
        parse(Language::Sql, SQL);
    }

    #[test]
    fn expand_walks_outwards_to_the_root() {
        let tree = parse(Language::Rust, RUST);
        let two = at(RUST, "2");
        // The caret alone grows to the literal under it.
        let mut range = tree.expand(two..two).unwrap();
        assert_eq!(range, span(RUST, "2"));
        let block_end = RUST.rfind('}').unwrap() + 1;
        let expected = [
            span(RUST, "(2, 3)"),
            span(RUST, "(1, (2, 3))"),
            span(RUST, "foo(1, (2, 3))"),
            span(RUST, "foo(1, (2, 3));"),
            at(RUST, "{")..block_end,
            0..block_end,
        ];
        for want in expected {
            range = tree.expand(range.clone()).unwrap();
            assert_eq!(range, want);
        }
        // `fn main ... }` is the only item; the source file is the last step
        // (its range may also take in the trailing newline) and stops the walk.
        match tree.expand(range.clone()) {
            None => {}
            Some(root) => {
                assert_eq!(root.start, 0);
                assert!(root.end >= block_end);
                assert_eq!(tree.expand(root), None);
            }
        }
    }

    #[test]
    fn shrink_reverses_one_step() {
        let tree = parse(Language::Rust, RUST);
        let call = span(RUST, "foo(1, (2, 3))");
        let args = span(RUST, "(1, (2, 3))");
        let tuple = span(RUST, "(2, 3)");
        let two = at(RUST, "2");
        assert_eq!(tree.shrink(call.clone(), two), Some(args.clone()));
        assert_eq!(tree.shrink(args.clone(), two), Some(tuple.clone()));
        assert_eq!(tree.shrink(tuple.clone(), two), Some(span(RUST, "2")));
        // The caret on the callee picks the callee.
        assert_eq!(
            tree.shrink(call.clone(), at(RUST, "foo")),
            Some(span(RUST, "foo"))
        );
        // A caret outside the node falls back to the first named child.
        assert_eq!(tree.shrink(call, 0), Some(span(RUST, "foo")));
        // A leaf has nothing to shrink to; a non-node range is not a step.
        assert_eq!(tree.shrink(span(RUST, "2"), two), None);
        assert_eq!(tree.shrink(two..two + 4, two), None);
    }

    #[test]
    fn rust_folds_are_the_two_blocks() {
        let tree = parse(Language::Rust, RUST);
        let folds = tree.folds(RUST);
        let outer_close = RUST.rfind('}').unwrap();
        let inner_close = RUST[..outer_close].rfind('}').unwrap();
        assert_eq!(
            rows(&folds),
            vec![
                (0, 6, at(RUST, "{") + 1..outer_close),
                (3, 5, at(RUST, "{\n        bar") + 1..inner_close),
            ]
        );
    }

    #[test]
    fn rust_block_comment_and_other_bracket_lists_fold() {
        let src = "/* a\n   b */\nstruct S {\n    x: u8,\n}\nuse a::{\n    b,\n    c,\n};\n";
        let tree = parse(Language::Rust, src);
        let folds = tree.folds(src);
        assert_eq!(
            rows(&folds),
            vec![
                (0, 1, 2..at(src, "*/")),
                (2, 4, at(src, "{\n    x") + 1..at(src, "}\nuse")),
                (5, 8, at(src, "{\n    b") + 1..at(src, "};")),
            ]
        );
    }

    #[test]
    fn json_folds_object_then_array() {
        let tree = parse(Language::Json, JSON);
        let folds = tree.folds(JSON);
        assert_eq!(
            rows(&folds),
            vec![
                (0, 6, 1..JSON.rfind('}').unwrap()),
                (1, 4, at(JSON, "[") + 1..at(JSON, "]")),
            ]
        );
    }

    #[test]
    fn markdown_sections_fold_from_the_heading_line() {
        let tree = parse(Language::Markdown, MARKDOWN);
        let folds = tree.folds(MARKDOWN);
        let end = MARKDOWN.trim_end().len();
        assert_eq!(
            rows(&folds),
            vec![
                (0, 4, "# One".len()..end),
                (3, 4, at(MARKDOWN, "## Two") + "## Two".len()..end),
            ]
        );
    }

    #[test]
    fn toml_tables_fold() {
        let tree = parse(Language::Toml, TOML);
        let folds = tree.folds(TOML);
        assert_eq!(
            rows(&folds),
            vec![
                (0, 1, 3..at(TOML, "x = 1") + 5),
                (3, 4, at(TOML, "[b]") + 3..TOML.trim_end().len()),
            ]
        );
    }

    #[cfg(feature = "sql")]
    const SQL: &str = "/* a\n   b */\nCREATE TABLE users (\n  id integer,\n  name text\n);\nSELECT id\n  FROM users\n  WHERE id = (1);\nCREATE FUNCTION f()\n  RETURNS int\n  AS $$\n  SELECT 1;\n$$ LANGUAGE sql;\n";

    #[cfg(feature = "sql")]
    #[test]
    fn sql_folds_comments_statements_lists_and_bodies() {
        let tree = parse(Language::Sql, SQL);
        assert!(!tree.tree().root_node().has_error());
        let folds = tree.folds(SQL);
        let line_end = |needle: &str| at(SQL, needle) + SQL[at(SQL, needle)..].find('\n').unwrap();
        assert_eq!(
            rows(&folds),
            vec![
                // The comment, between its marks.
                (0, 1, 2..at(SQL, "*/")),
                // The table's columns: the statement's rows are the
                // bracket's, so it folds once.
                (2, 5, at(SQL, "(\n  id") + 1..at(SQL, ");")),
                // A statement over several rows, from its first's end to
                // before its `;`.
                (6, 8, line_end("SELECT id")..at(SQL, "(1);") + 3),
                (9, 13, line_end("CREATE FUNCTION")..SQL.trim_end().len() - 1),
                // The body between the dollar quotes.
                (11, 13, at(SQL, "$$\n") + 2..at(SQL, "$$ LANGUAGE")),
            ]
        );
        // The function's head is the sticky line over its body.
        assert_eq!(enclosing_heads(&folds, 12), vec![9, 11]);
    }

    #[cfg(feature = "sql")]
    #[test]
    fn sql_brackets_match_and_selections_grow() {
        let tree = parse(Language::Sql, SQL);
        let open = at(SQL, "(1)");
        assert_eq!(tree.matching_bracket(open), Some((open, open + 2)));
        let columns = at(SQL, "(\n  id");
        assert_eq!(
            tree.matching_bracket(at(SQL, ");")),
            Some((columns, at(SQL, ");")))
        );
        // From a column's name out to its definition, the list, the
        // statement.
        let id = at(SQL, "id integer");
        let mut range = tree.expand(id..id).unwrap();
        assert_eq!(range, span(SQL, "id"));
        range = tree.expand(range).unwrap();
        assert_eq!(range, span(SQL, "id integer"));
        range = tree.expand(range).unwrap();
        assert_eq!(range, columns..at(SQL, ");") + 1);
        let table = at(SQL, "CREATE TABLE");
        while range.start > table {
            range = tree.expand(range).unwrap();
        }
        assert_eq!(range.start, table);
        assert!(SQL[range].starts_with("CREATE TABLE users"));
    }

    #[test]
    fn matching_bracket_uses_the_grammar() {
        let tree = parse(Language::Rust, RUST);
        let open = at(RUST, "(1, (2, 3))");
        let close = open + "(1, (2, 3)".len();
        assert_eq!(tree.matching_bracket(open), Some((open, close)));
        assert_eq!(tree.matching_bracket(close), Some((open, close)));
        // Right after the closer counts too.
        assert_eq!(tree.matching_bracket(close + 1), Some((open, close)));
        let inner_open = at(RUST, "(2, 3)");
        assert_eq!(
            tree.matching_bracket(inner_open),
            Some((inner_open, inner_open + 5))
        );
        // The `)` inside the string is plain text.
        assert_eq!(tree.matching_bracket(at(RUST, "a)") + 1), None);
        // An identifier is not a bracket.
        assert_eq!(tree.matching_bracket(at(RUST, "foo")), None);
        // Braces.
        let brace = at(RUST, "{");
        assert_eq!(
            tree.matching_bracket(brace),
            Some((brace, RUST.rfind('}').unwrap()))
        );
    }

    #[test]
    fn matching_bracket_angles_only_in_type_arguments() {
        let src = "fn f() { let v: Vec<u8> = Vec::new(); let b = 1 < 2; }";
        let tree = parse(Language::Rust, src);
        let lt = at(src, "<u8>");
        assert_eq!(tree.matching_bracket(lt), Some((lt, lt + 3)));
        assert_eq!(tree.matching_bracket(lt + 3), Some((lt, lt + 3)));
        assert_eq!(tree.matching_bracket(at(src, "< 2")), None);
    }

    #[test]
    fn enclosing_heads_outer_then_inner() {
        let tree = parse(Language::Rust, RUST);
        let folds = tree.folds(RUST);
        assert_eq!(enclosing_heads(&folds, 4), vec![0, 3]);
        assert_eq!(enclosing_heads(&folds, 5), vec![0, 3]);
        assert_eq!(enclosing_heads(&folds, 6), vec![0]);
        assert_eq!(enclosing_heads(&folds, 3), vec![0]);
        assert_eq!(enclosing_heads(&folds, 0), Vec::<usize>::new());
        assert_eq!(enclosing_heads(&folds, 7), Vec::<usize>::new());
    }

    #[test]
    fn comments_of_each_grammar() {
        let texts = |language, text: &str| -> Vec<String> {
            let tree = SyntaxTree::parse(language, text).unwrap();
            tree.comments(text)
                .into_iter()
                .map(|r| text[r].trim().to_string())
                .collect()
        };
        assert_eq!(
            texts(
                Language::Rust,
                "// a\nfn f() { let s = \"// no\"; /* b */ }\n/// c\n"
            ),
            ["// a", "/* b */", "/// c"]
        );
        assert_eq!(
            texts(Language::JavaScript, "const s = '/* no */'; // a\n"),
            ["// a"]
        );
        assert_eq!(texts(Language::Toml, "a = \"# no\" # b\n"), ["# b"]);
        #[cfg(feature = "sql")]
        assert_eq!(
            texts(Language::Sql, "select '-- no' -- a\n/* b */ from t;\n"),
            ["-- a", "/* b */"]
        );
        assert_eq!(
            texts(Language::Markdown, "# Title\n\n<!-- TODO -->\n\ntext\n"),
            ["<!-- TODO -->"]
        );
        assert!(texts(Language::Json, "{\"a\": \"// no\"}").is_empty());
    }

    #[test]
    fn strings_of_each_grammar() {
        let texts = |language, text: &str| -> Vec<String> {
            let tree = SyntaxTree::parse(language, text).unwrap();
            tree.strings()
                .into_iter()
                .map(|r| text[r].to_string())
                .collect()
        };
        assert_eq!(
            texts(
                Language::Rust,
                "// \"no\"\nfn f() { let s = \"a b\"; let c = 'x'; let r = r#\"raw\"#; }\n"
            ),
            ["\"a b\"", "r#\"raw\"#"]
        );
        assert_eq!(
            texts(
                Language::JavaScript,
                "const s = 'one' + `two ${x}`; // \"no\"\n"
            ),
            ["'one'", "`two ${x}`"]
        );
        assert_eq!(
            texts(Language::Json, "{\"a\": \"b c\"}"),
            ["\"a\"", "\"b c\""]
        );
        assert_eq!(texts(Language::Toml, "a = \"b\" # \"no\"\n"), ["\"b\""]);
    }

    #[test]
    fn errors_only_for_broken_code() {
        assert!(parse(Language::Rust, RUST).errors().is_empty());
        assert!(parse(Language::Json, JSON).errors().is_empty());
        assert!(!parse(Language::Rust, "fn (").errors().is_empty());
        assert!(!parse(Language::Json, "{ \"a\": }").errors().is_empty());
        let problems = parse(Language::Json, "{\n  \"a\": 1,,\n  \"b\": [1, 2\n}\n").problems();
        assert!(!problems.is_empty());
        assert!(problems.iter().all(|p| !p.message.is_empty()));
        assert!(problems
            .windows(2)
            .all(|w| w[0].range.start <= w[1].range.start));
        let missing = parse(Language::Rust, "fn main() {\n    let x = 1\n}\n").problems();
        assert!(
            missing.iter().any(|p| p.message.starts_with("Missing")),
            "{missing:?}"
        );
    }

    #[test]
    fn reparse_tracks_the_text() {
        let mut tree = parse(Language::Rust, "fn a() {}\n");
        assert!(tree.errors().is_empty());
        tree.reparse("fn (");
        assert!(!tree.errors().is_empty());
        tree.reparse("fn a() {}\n");
        assert!(tree.errors().is_empty());
    }

    #[test]
    fn reparse_edited_reuses_the_tree() {
        let before = "fn a() {\n    x();\n}\n";
        let after = "fn a() {\n    xy();\n}\n";
        let mut tree = parse(Language::Rust, before);
        let edit = InputEdit {
            start_byte: 14,
            old_end_byte: 14,
            new_end_byte: 15,
            start_position: tree_sitter::Point::new(1, 5),
            old_end_position: tree_sitter::Point::new(1, 5),
            new_end_position: tree_sitter::Point::new(1, 6),
        };
        tree.reparse_edited(&edit, after);
        assert!(tree.errors().is_empty());
        assert_eq!(tree.expand(span(after, "xy")), Some(span(after, "xy()")));
    }
}
