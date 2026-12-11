//! Embedded languages (the web pack, `docs/web/markup.md`): a grammar's
//! injection query names the language of a range of its text, and that
//! range is parsed by the named grammar into a tree of its own, a layer of
//! the host's [`SyntaxTree`](crate::SyntaxTree). HTML is the first host (a
//! `<style>`'s CSS, a `<script>`'s JavaScript); nothing here is HTML's.
//!
//! The query is tree-sitter's injection query as the grammars ship them
//! and tree-sitter-highlight reads them:
//!
//! - `@injection.content` is the node whose text is the other language;
//! - the language is `(#set! injection.language "css")`, or the text of an
//!   `@injection.language` capture (an attribute's value, `lang="ts"`),
//!   which wins when both are there. [`Language::from_injection`] knows
//!   the names: a grammar's own, the short ones (`js`, `ts`), the media
//!   types of a `<script type>`. A name it does not know makes no layer:
//!   the text stays the host's;
//! - when several patterns capture one content node, the last one wins
//!   (the rule the highlight patterns go by), so a query says the default
//!   first and the particular after it;
//! - `(#set! injection.combined)` makes one layer of every content node
//!   its pattern finds for one language (one tree over many ranges);
//! - a content node's children are left out of the range unless the
//!   pattern says `(#set! injection.include-children)`;
//! - `(#set! weep.fragment)` (WEEP's own) marks a layer made of pieces of
//!   an expression in the host's markup (Astro's and Svelte's `{…}`, a Vue
//!   directive's value or `v-for` clause): it colours and
//!   folds as its language does, but its syntax errors are not said (the
//!   pieces are no whole program; the host's server says what is wrong)
//!   and a comment toggle there takes the host's marks.
//!
//! Which hosts are followed is [`embeds`]: a grammar whose injections
//! WEEP never coloured (Rust's macro bodies, a Markdown fence, a
//! JavaScript regex) has none, as before.
//!
//! Through edits: a layer's tree is told every edit the host is
//! ([`Layer::edit`]), which also moves the ranges it was parsed in, so its
//! places are the current text's before the next parse. A parse finds the
//! injections again in the host's new tree and parses each from the old
//! layer of the same language whose ranges, moved by the edits, are
//! exactly its own: typing inside a `<style>` or a `<script>` keeps them
//! so, and tree-sitter parses again only what the edits touched. A layer
//! whose ranges changed otherwise (its tags were edited, a range came or
//! went) is parsed whole: a tree continued under other ranges did not
//! always come out as a fresh parse does (`tests/trees.rs` holds every
//! layer against a fresh parse, edit by edit). A layer no edit reached,
//! whose ranges come back the same and whose tree has no error, is kept
//! as it is without a parse: a Vue template holds a layer per directive,
//! hundreds in a large component.

use crate::source::{NodeText, Pieces, Source};
use crate::structure::grammar;
use crate::Language;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;
use tree_sitter::{InputEdit, Parser, Query, QueryCursor, StreamingIterator, Tree};

/// How deep layers nest (a layer's own injections are followed too, where
/// its language is a host): a bound, not a feature.
const MAX_DEPTH: usize = 3;

/// One embedded range, or several parsed as one text
/// (`injection.combined`), with its tree.
pub struct Layer {
    pub(crate) language: Language,
    pub(crate) tree: Tree,
    /// The bytes the tree was parsed in, in order; never empty.
    pub(crate) ranges: Vec<Range<usize>>,
    /// 1 for a layer of the file's own grammar, 2 for a layer's layer.
    pub(crate) depth: usize,
    /// Whether an edit since the parse reached its text: an untouched
    /// layer whose ranges come back the same is kept without parsing (a
    /// template's hundreds of small layers, `docs/web/vue.md`).
    pub(crate) touched: bool,
    /// A piece of a template (`(#set! weep.fragment)`): its syntax errors
    /// are left out (a Vue directive's value is no program of its own).
    pub(crate) fragment: bool,
}

impl Layer {
    pub fn language(&self) -> Language {
        self.language
    }

    /// Whether the layer is pieces of an expression in the host's markup
    /// (`weep.fragment`): its errors unsaid, the host's comment marks.
    pub fn is_fragment(&self) -> bool {
        self.fragment
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The bytes of the text this layer is.
    pub fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }

    /// Whether `byte` is in the layer, its ends included: a caret at the
    /// end of a `<style>`'s text is still in the CSS.
    pub fn holds(&self, byte: usize) -> bool {
        self.ranges.iter().any(|r| r.start <= byte && byte <= r.end)
    }

    /// Whether the whole of `range` is in one of the layer's ranges.
    pub fn holds_range(&self, range: &Range<usize>) -> bool {
        self.ranges
            .iter()
            .any(|r| r.start <= range.start && range.end <= r.end)
    }

    pub(crate) fn edit(&mut self, edit: &InputEdit) {
        if !self.touched {
            self.touched = self
                .ranges
                .iter()
                .any(|r| edit.start_byte <= r.end && r.start <= edit.old_end_byte);
        }
        self.tree.edit(edit);
        // The tree moves the ranges it was parsed in with the edit.
        self.ranges = byte_ranges(&self.tree.included_ranges());
        self.ranges.retain(|r| r.start < r.end);
    }

    pub(crate) fn fork(&self) -> Layer {
        Layer {
            language: self.language,
            tree: self.tree.clone(),
            ranges: self.ranges.clone(),
            depth: self.depth,
            touched: self.touched,
            fragment: self.fragment,
        }
    }
}

fn byte_ranges(ranges: &[tree_sitter::Range]) -> Vec<Range<usize>> {
    ranges.iter().map(|r| r.start_byte..r.end_byte).collect()
}

impl Language {
    /// The grammar an injection names: a grammar's own name, the short
    /// names code fences and `lang` attributes use, and the media types of
    /// a `<script type>` or `<style type>` (case and the spaces round it
    /// set aside). `None` for a name WEEP has no grammar for (a template
    /// language in a `<script type="text/x-template">`).
    pub fn from_injection(name: &str) -> Option<Language> {
        let name = name.trim().to_ascii_lowercase();
        // A media type's parameters (`text/javascript; charset=utf-8`).
        let name = name.split(';').next().unwrap_or_default().trim();
        Some(match name {
            "javascript"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "module"
            | "text/javascript"
            | "application/javascript"
            | "text/ecmascript"
            | "application/ecmascript"
            | "text/babel"
            | "text/jsx" => Language::JavaScript,
            "typescript" | "ts" | "text/typescript" => Language::TypeScript,
            "tsx" => Language::Tsx,
            "json"
            | "jsonc"
            | "application/json"
            | "application/ld+json"
            | "importmap"
            | "speculationrules" => Language::Json,
            "css" | "text/css" => Language::Css,
            // PostCSS reads as SCSS does near enough (the web pack's
            // step 7: `<style lang="postcss">`).
            "scss" | "postcss" => Language::Scss,
            "less" | "text/less" => Language::Less,
            "html" | "htm" | "text/html" => Language::Html,
            "markdown" | "md" => Language::Markdown,
            "rust" | "rs" => Language::Rust,
            "c" => Language::C,
            "cpp" | "c++" | "cxx" => Language::Cpp,
            "toml" => Language::Toml,
            "sql" if Language::Sql.bundled() => Language::Sql,
            _ => return None,
        })
    }
}

/// The injection query of a host whose injections are followed into
/// layers, empty for every other grammar.
pub(crate) fn embeds(language: Language) -> &'static str {
    match language {
        Language::Html => HTML_INJECTIONS,
        Language::Vue => crate::vue::INJECTIONS,
        Language::Svelte => crate::svelte::INJECTIONS,
        Language::Astro => crate::astro::INJECTIONS,
        _ => "",
    }
}

/// HTML's injections, WEEP's own query on the grammar's two patterns: a
/// `<script>` is JavaScript and a `<style>` CSS, unless a `type` or `lang`
/// attribute names another language (a module is still JavaScript, an
/// import map JSON, `lang="scss"` SCSS, a template of a kind WEEP does not
/// know nothing).
const HTML_INJECTIONS: &str = r#"
((script_element
  (raw_text) @injection.content)
 (#set! injection.language "javascript"))

((script_element
  (start_tag
    (attribute
      (attribute_name) @_name
      [(attribute_value) @injection.language
       (quoted_attribute_value (attribute_value) @injection.language)]))
  (raw_text) @injection.content)
 (#any-of? @_name "type" "lang"))

((style_element
  (raw_text) @injection.content)
 (#set! injection.language "css"))

((style_element
  (start_tag
    (attribute
      (attribute_name) @_name
      [(attribute_value) @injection.language
       (quoted_attribute_value (attribute_value) @injection.language)]))
  (raw_text) @injection.content)
 (#any-of? @_name "type" "lang"))
"#;

/// A host's injection query, compiled, with what each pattern sets.
struct Embeds {
    query: Query,
    content: u32,
    language: Option<u32>,
    /// Per pattern: `injection.language`, `injection.combined`,
    /// `injection.include-children`, `weep.fragment`.
    patterns: Vec<(Option<String>, bool, bool, bool)>,
}

fn compiled(host: Language) -> Option<&'static Embeds> {
    static SLOTS: [OnceLock<Option<Embeds>>; crate::LANGUAGES] =
        [const { OnceLock::new() }; crate::LANGUAGES];
    SLOTS[host.slot()]
        .get_or_init(|| {
            let source = embeds(host);
            if source.is_empty() {
                return None;
            }
            let query = match Query::new(&grammar(host)?, source) {
                Ok(query) => query,
                Err(e) => {
                    eprintln!("weep-syntax: {host:?} injections failed to load: {e}");
                    return None;
                }
            };
            let content = query.capture_index_for_name("injection.content")?;
            let language = query.capture_index_for_name("injection.language");
            let patterns = (0..query.pattern_count())
                .map(|pattern| {
                    let mut set = (None, false, false, false);
                    for p in query.property_settings(pattern) {
                        match &*p.key {
                            "injection.language" => set.0 = p.value.as_deref().map(str::to_string),
                            "injection.combined" => set.1 = true,
                            "injection.include-children" => set.2 = true,
                            "weep.fragment" => set.3 = true,
                            _ => {}
                        }
                    }
                    set
                })
                .collect();
            Some(Embeds {
                query,
                content,
                language,
                patterns,
            })
        })
        .as_ref()
}

/// Compiles `host`'s injection query now, if nothing has yet (with the
/// highlight queries, off the thread that draws).
pub(crate) fn warm(host: Language) {
    compiled(host);
}

/// One content node an injection pattern found.
struct Found {
    node: Range<usize>,
    pattern: usize,
    language: Option<Language>,
    combined: bool,
    fragment: bool,
    ranges: Vec<tree_sitter::Range>,
}

/// One injection found: its language, the ranges of its text, whether it
/// is a fragment.
type Injection = (Language, Vec<tree_sitter::Range>, bool);

/// The injections of `tree` (of `host`'s grammar), in document order.
fn find<S: Source + ?Sized>(host: Language, tree: &Tree, source: &S) -> Vec<Injection> {
    let Some(embeds) = compiled(host) else {
        return Vec::new();
    };
    let mut found: Vec<Found> = Vec::new();
    let mut at_node: HashMap<Range<usize>, usize> = HashMap::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&embeds.query, tree.root_node(), NodeText(source));
    while let Some(m) = matches.next() {
        let Some(content) = m.nodes_for_capture_index(embeds.content).next() else {
            continue;
        };
        let (fixed, combined, include_children, fragment) = &embeds.patterns[m.pattern_index];
        let named = embeds
            .language
            .and_then(|ix| m.nodes_for_capture_index(ix).next())
            .map(|node| {
                let bytes: Vec<u8> = Pieces::new(source, node.byte_range())
                    .flatten()
                    .copied()
                    .collect();
                String::from_utf8_lossy(&bytes).into_owned()
            });
        let language = named
            .as_deref()
            .or(fixed.as_deref())
            .and_then(Language::from_injection);
        let mut ranges = Vec::new();
        if *include_children || content.child_count() == 0 {
            ranges.push(content.range());
        } else {
            // The node's text between its children.
            let mut at = (content.start_byte(), content.start_position());
            let mut walk = content.walk();
            for child in content.children(&mut walk) {
                if at.0 < child.start_byte() {
                    ranges.push(tree_sitter::Range {
                        start_byte: at.0,
                        end_byte: child.start_byte(),
                        start_point: at.1,
                        end_point: child.start_position(),
                    });
                }
                at = (child.end_byte(), child.end_position());
            }
            if at.0 < content.end_byte() {
                ranges.push(tree_sitter::Range {
                    start_byte: at.0,
                    end_byte: content.end_byte(),
                    start_point: at.1,
                    end_point: content.end_position(),
                });
            }
        }
        ranges.retain(|r| r.start_byte < r.end_byte);
        let one = Found {
            node: content.byte_range(),
            pattern: m.pattern_index,
            language,
            combined: *combined,
            fragment: *fragment,
            ranges,
        };
        // Several patterns on one node: the last one wins. Looked up by
        // the node (a large component has thousands: not searched).
        match at_node.get(&one.node) {
            Some(&ix) if found[ix].pattern <= one.pattern => found[ix] = one,
            Some(_) => {}
            None => {
                at_node.insert(one.node.clone(), found.len());
                found.push(one);
            }
        }
    }
    found.sort_by_key(|f| (f.node.start, f.node.end));
    let mut out: Vec<Injection> = Vec::new();
    // A combined pattern's one injection per language, by where it is.
    let mut joined_at: HashMap<(Language, usize), usize> = HashMap::new();
    for f in found {
        let Some(language) = f.language else {
            continue;
        };
        if f.ranges.is_empty() {
            continue;
        }
        let joined = f.combined.then_some((language, f.pattern));
        match joined.and_then(|key| joined_at.get(&key)) {
            Some(&ix) => out[ix].1.extend(f.ranges),
            None => {
                if let Some(key) = joined {
                    joined_at.insert(key, out.len());
                }
                out.push((language, f.ranges, f.fragment));
            }
        }
    }
    out
}

/// The layers of `tree` (of `host`'s grammar, the text `source`), each
/// parsed from the one of `old` it continues (layers already told the
/// edits since their parse), in document order, a layer's own layers after
/// it.
pub(crate) fn parse<S: Source + ?Sized>(
    host: Language,
    tree: &Tree,
    source: &S,
    mut old: Vec<Layer>,
) -> Vec<Layer> {
    if embeds(host).is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Layer> = Vec::new();
    let mut queue: Vec<(Injection, usize)> = find(host, tree, source)
        .into_iter()
        .map(|found| (found, 1))
        .collect();
    // The old layers by language, depth and ranges (a template holds
    // hundreds: no search through them for each).
    let mut by_place: HashMap<(Language, usize, Vec<Range<usize>>), Layer> = HashMap::new();
    for layer in old.drain(..).filter(|l| !l.ranges.is_empty()) {
        by_place.insert((layer.language, layer.depth, layer.ranges.clone()), layer);
    }
    let mut parser = Parser::new();
    let mut next = 0;
    while next < queue.len() {
        let ((language, ranges, fragment), depth) = queue[next].clone();
        next += 1;
        let bytes = byte_ranges(&ranges);
        let continued = by_place.remove(&(language, depth, bytes.clone()));
        let parsed = match continued {
            // No edit reached its text and its ranges are the same: the
            // tree a parse would give is the one it has. Not for a tree
            // with errors: tree-sitter's recovery from a broken text may
            // differ by the old tree it was continued from, and a parse
            // again comes back as a fresh one (`tests/trees.rs`, Vue).
            Some(layer) if !layer.touched && !layer.tree.root_node().has_error() => layer.tree,
            continued => {
                let Some(grammar) = grammar(language) else {
                    continue;
                };
                if parser.set_language(&grammar).is_err()
                    || parser.set_included_ranges(&ranges).is_err()
                {
                    continue;
                }
                let parsed = parser.parse_with_options(
                    &mut |byte, _| source.piece_at(byte),
                    continued.as_ref().map(|l| &l.tree),
                    None,
                );
                let Some(parsed) = parsed else {
                    continue;
                };
                // The layer's highlight queries, compiled where it is
                // parsed (off the thread that draws, for a document's
                // parse).
                crate::warm(language);
                parsed
            }
        };
        if depth < MAX_DEPTH {
            let inner = find(language, &parsed, source);
            queue.extend(inner.into_iter().map(|found| (found, depth + 1)));
        }
        out.push(Layer {
            language,
            tree: parsed,
            ranges: bytes,
            depth,
            touched: false,
            fragment,
        });
    }
    out.sort_by_key(|l| (l.ranges[0].start, l.depth));
    out
}
