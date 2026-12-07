//! The symbols a file declares, for `goto/symbol` and `show-file-symbols`:
//! read off the tree-sitter tree without a language server. Rust items,
//! JSON keys, TOML tables and keys, Markdown headings, the objects a SQL
//! script creates (`crate::sql`). Fleet's own list
//! comes from its backend; which rows it shows for these four languages
//! without Smart Mode is not observable, so this is the stated set. Fleet's
//! Symbols in File list shows each item's signature (`new(id: u32, name:
//! &str) -> Self`, `id: u32`), which `signature` carries.

use crate::structure::{enclosing_heads, Fold, SyntaxTree};
use crate::Language;
use std::ops::Range;
use tree_sitter::Node;

/// What kind of thing a symbol is; names follow Fleet's `icons.nodes.*`
/// (`class`, `function`, `field`, ...) so the row's icon follows directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    Function,
    /// A JavaScript or TypeScript method (Fleet's Rust rows give an
    /// associated function the function's badge, so Rust has none).
    Method,
    Struct,
    /// A JavaScript or TypeScript class (Fleet badges it `C`, a Rust
    /// struct `T`).
    Class,
    Enum,
    Trait,
    Impl,
    Module,
    Constant,
    Static,
    Type,
    Macro,
    Field,
    Variant,
    Key,
    Table,
    Heading,
}

impl SymbolKind {
    /// The expui icon under `assets/icons/expui/nodes` that stands for it.
    pub fn icon(self) -> &'static str {
        match self {
            SymbolKind::Function => "expui/nodes/function",
            SymbolKind::Method => "expui/nodes/method",
            SymbolKind::Struct | SymbolKind::Class => "expui/nodes/class",
            SymbolKind::Enum => "expui/nodes/enum",
            SymbolKind::Trait => "expui/nodes/interface",
            // Fleet badges an impl as it does a trait (`I`).
            SymbolKind::Impl => "expui/nodes/interface",
            SymbolKind::Module => "expui/nodes/module",
            SymbolKind::Constant | SymbolKind::Static => "expui/nodes/constant",
            SymbolKind::Type => "expui/nodes/class",
            SymbolKind::Macro => "expui/nodes/function",
            SymbolKind::Field => "expui/nodes/field",
            SymbolKind::Variant => "expui/nodes/constant",
            SymbolKind::Key => "expui/nodes/property",
            SymbolKind::Table => "expui/nodes/package",
            SymbolKind::Heading => "expui/nodes/tag",
        }
    }

    /// The badge Fleet's Symbols tool draws before a row of this kind
    /// (seen in Fleet 1.48, `docs/fleet-probe.md`, "The Symbols tool's
    /// badges"): a disc, a diamond or a square in one of the theme's icon
    /// colours with a white letter.
    pub fn badge(self) -> Badge {
        use BadgeColor::*;
        use BadgeShape::*;
        let (shape, letter, color) = match self {
            SymbolKind::Function | SymbolKind::Macro => (Disc, Some("f"), Red),
            SymbolKind::Method => (Disc, Some("m"), Red),
            SymbolKind::Field => (Disc, Some("f"), Yellow),
            SymbolKind::Struct | SymbolKind::Type | SymbolKind::Table => (Disc, Some("T"), Blue),
            SymbolKind::Class => (Disc, Some("C"), Blue),
            SymbolKind::Enum | SymbolKind::Variant => (Disc, Some("E"), Blue),
            SymbolKind::Trait | SymbolKind::Impl => (Disc, Some("I"), Green),
            SymbolKind::Module => (Square, None, Blue),
            SymbolKind::Constant | SymbolKind::Static => (Diamond, Some("C"), Yellow),
            SymbolKind::Key => (Disc, Some("p"), Purple),
            SymbolKind::Heading => (Disc, Some("α"), Green),
        };
        Badge {
            shape,
            letter,
            color,
        }
    }

    /// Whether items of this kind hold members (the outline draws a chevron).
    pub fn is_container(self) -> bool {
        matches!(
            self,
            SymbolKind::Struct
                | SymbolKind::Class
                | SymbolKind::Enum
                | SymbolKind::Trait
                | SymbolKind::Impl
                | SymbolKind::Module
                | SymbolKind::Table
        )
    }
}

/// The outline of a [`Badge`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeShape {
    /// A disc filling 13 of the 16 px icon box.
    Disc,
    /// A square standing on a corner, the whole box across.
    Diamond,
    /// A rounded square 12 across with no letter (a module).
    Square,
}

/// The fill of a [`Badge`]: Fleet's `icon.background.*` key of that name,
/// `Purple` the one colour no key reads (palette `Purple_100`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeColor {
    Red,
    Yellow,
    Blue,
    Green,
    Purple,
}

/// What a symbol row shows for its kind (`SymbolKind::badge`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Badge {
    pub shape: BadgeShape,
    pub letter: Option<&'static str>,
    pub color: BadgeColor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    /// What the outline shows: the name with a field's type or a function's
    /// parameters and return type; the name alone for the rest.
    pub signature: String,
    pub kind: SymbolKind,
    /// The byte range of the name (what Goto selects), inside the item.
    pub range: Range<usize>,
    /// The 0-based row the item starts on.
    pub row: usize,
    /// The byte `row` is the tree's row of (see [`Fold::ends`]).
    pub start: usize,
    /// The byte the item ends at (M12: the lines the code vision's author
    /// is counted over).
    pub end: usize,
    /// Nesting depth, for an indented outline.
    pub depth: usize,
    /// For a method or field: the item it belongs to.
    pub container: Option<String>,
}

fn text_of(node: Node<'_>, text: &str) -> String {
    text.get(node.start_byte()..node.end_byte())
        .unwrap_or("")
        .to_string()
}

fn rust_kind(kind: &str) -> Option<SymbolKind> {
    Some(match kind {
        "function_item" | "function_signature_item" => SymbolKind::Function,
        "struct_item" | "union_item" => SymbolKind::Struct,
        "enum_item" => SymbolKind::Enum,
        "trait_item" => SymbolKind::Trait,
        "impl_item" => SymbolKind::Impl,
        "mod_item" => SymbolKind::Module,
        "const_item" => SymbolKind::Constant,
        "static_item" => SymbolKind::Static,
        "type_item" => SymbolKind::Type,
        "macro_definition" => SymbolKind::Macro,
        "field_declaration" => SymbolKind::Field,
        "enum_variant" => SymbolKind::Variant,
        _ => return None,
    })
}

/// The names of the blocks around row `row`, outer first, then the symbol
/// starting on it. `row` and what `row_of` gives for a byte are the
/// editor's rows; the tree's own are not.
pub fn symbol_chain(
    folds: &[Fold],
    symbols: &[Symbol],
    row: usize,
    row_of: impl Fn(usize) -> usize,
) -> Vec<String> {
    let folds: Vec<Fold> = folds
        .iter()
        .map(|f| Fold {
            start_row: row_of(f.ends.start),
            end_row: row_of(f.ends.end),
            ..f.clone()
        })
        .collect();
    let mut chain: Vec<String> = Vec::new();
    for head in enclosing_heads(&folds, row) {
        if let Some(s) = symbols.iter().find(|s| row_of(s.start) == head) {
            chain.push(s.name.clone());
        }
    }
    // The caret on a symbol's own row counts too.
    if let Some(s) = symbols.iter().find(|s| row_of(s.start) == row) {
        if chain.last() != Some(&s.name) {
            chain.push(s.name.clone());
        }
    }
    chain
}

#[allow(clippy::too_many_arguments)]
fn push_symbol(
    out: &mut Vec<Symbol>,
    name_node: Node<'_>,
    name: String,
    signature: Option<String>,
    kind: SymbolKind,
    item: Node<'_>,
    depth: usize,
    container: Option<&str>,
) {
    if name.is_empty() {
        return;
    }
    out.push(Symbol {
        signature: signature.unwrap_or_else(|| name.clone()),
        name,
        kind,
        range: name_node.start_byte()..name_node.end_byte(),
        row: item.start_position().row,
        start: item.start_byte(),
        end: item.end_byte(),
        depth,
        container: container.map(str::to_string),
    });
}

/// A function's `name(params) -> Ret` or a field's `name: Type`, as the
/// outline shows them; whitespace inside collapsed to single spaces.
fn rust_signature(item: Node<'_>, name: &str, kind: SymbolKind, text: &str) -> Option<String> {
    let squeeze = |s: String| s.split_whitespace().collect::<Vec<_>>().join(" ");
    match kind {
        SymbolKind::Function | SymbolKind::Method => {
            let params = item
                .child_by_field_name("parameters")
                .map(|p| squeeze(text_of(p, text)))
                .unwrap_or_else(|| "()".into());
            let ret = item
                .child_by_field_name("return_type")
                .map(|r| format!(" -> {}", squeeze(text_of(r, text))))
                .unwrap_or_default();
            Some(format!("{name}{params}{ret}"))
        }
        SymbolKind::Field => item
            .child_by_field_name("type")
            .map(|t| format!("{name}: {}", squeeze(text_of(t, text)))),
        SymbolKind::Constant | SymbolKind::Static => item
            .child_by_field_name("type")
            .map(|t| format!("{name}: {}", squeeze(text_of(t, text)))),
        // Fleet: `Wrap<T>` for `struct Wrap<T>`.
        SymbolKind::Struct => item
            .child_by_field_name("type_parameters")
            .map(|g| format!("{name}{}", squeeze(text_of(g, text)))),
        SymbolKind::Impl => impl_label(item, text),
        _ => None,
    }
}

/// What Fleet's Symbols tool names an `impl` block: its type alone for an
/// inherent impl (`Wrap<T>`, `dyn std::any::Any`; the impl's own generics
/// left out), and for a trait's the trait, then the impl's generics, then
/// ` for ` and the type (`Shape for Square`, `Clone<T: Clone> for
/// Wrap<T>`), `unsafe` and the `where` clause left out (seen).
fn impl_label(item: Node<'_>, text: &str) -> Option<String> {
    let squeeze = |s: String| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let ty = squeeze(text_of(item.child_by_field_name("type")?, text));
    let Some(tr) = item.child_by_field_name("trait") else {
        return Some(ty);
    };
    let generics = item
        .child_by_field_name("type_parameters")
        .map(|g| squeeze(text_of(g, text)))
        .unwrap_or_default();
    Some(format!("{}{generics} for {ty}", squeeze(text_of(tr, text))))
}

fn walk_rust(
    node: Node<'_>,
    text: &str,
    depth: usize,
    container: Option<&str>,
    out: &mut Vec<Symbol>,
) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let Some(kind) = rust_kind(child.kind()) else {
            // Declaration lists and bodies carry the items; descend through them.
            if matches!(
                child.kind(),
                "declaration_list" | "field_declaration_list" | "enum_variant_list" | "source_file"
            ) {
                walk_rust(child, text, depth, container, out);
            }
            continue;
        };
        let (name_node, name) = match kind {
            SymbolKind::Impl => {
                let ty = child.child_by_field_name("type");
                let tr = child.child_by_field_name("trait");
                match (ty, tr) {
                    (Some(ty), Some(tr)) => (
                        ty,
                        format!("impl {} for {}", text_of(tr, text), text_of(ty, text)),
                    ),
                    (Some(ty), None) => (ty, format!("impl {}", text_of(ty, text))),
                    _ => continue,
                }
            }
            _ => match child.child_by_field_name("name") {
                Some(n) => (n, text_of(n, text)),
                None => continue,
            },
        };
        // An impl's members are named after its type.
        let shown = match kind {
            SymbolKind::Impl => child
                .child_by_field_name("type")
                .map(|t| text_of(t, text))
                .unwrap_or_else(|| name.clone()),
            _ => name.clone(),
        };
        let signature = rust_signature(child, &shown, kind, text).or(Some(shown.clone()));
        push_symbol(
            out,
            name_node,
            name.clone(),
            signature,
            kind,
            child,
            depth,
            container,
        );
        // Members of the item.
        let inner_container = match kind {
            SymbolKind::Impl => shown,
            _ => name,
        };
        if matches!(
            kind,
            SymbolKind::Impl
                | SymbolKind::Trait
                | SymbolKind::Module
                | SymbolKind::Struct
                | SymbolKind::Enum
        ) {
            walk_rust(child, text, depth + 1, Some(&inner_container), out);
        }
    }
}

fn walk_json(node: Node<'_>, text: &str, depth: usize, out: &mut Vec<Symbol>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "pair" => {
                if let Some(key) = child.child_by_field_name("key") {
                    let name = text_of(key, text).trim_matches('"').to_string();
                    push_symbol(out, key, name, None, SymbolKind::Key, child, depth, None);
                    if let Some(value) = child.child_by_field_name("value") {
                        if value.kind() == "object" && depth < 2 {
                            walk_json(value, text, depth + 1, out);
                        }
                    }
                }
            }
            "object" | "document" | "array" if depth == 0 => walk_json(child, text, depth, out),
            _ => {}
        }
    }
}

fn walk_toml(node: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "table" | "table_array_element" => {
                // The header's key is the first named child that is not a pair.
                let mut c2 = child.walk();
                let header = child
                    .named_children(&mut c2)
                    .find(|n| n.kind() != "pair" && n.kind() != "comment");
                if let Some(h) = header {
                    push_symbol(
                        out,
                        h,
                        text_of(h, text),
                        None,
                        SymbolKind::Table,
                        child,
                        0,
                        None,
                    );
                }
                let container = header.map(|h| text_of(h, text));
                let mut c3 = child.walk();
                for pair in child.named_children(&mut c3).filter(|n| n.kind() == "pair") {
                    if let Some(key) = pair.named_child(0) {
                        push_symbol(
                            out,
                            key,
                            text_of(key, text),
                            None,
                            SymbolKind::Key,
                            pair,
                            1,
                            container.as_deref(),
                        );
                    }
                }
            }
            "pair" => {
                if let Some(key) = child.named_child(0) {
                    push_symbol(
                        out,
                        key,
                        text_of(key, text),
                        None,
                        SymbolKind::Key,
                        child,
                        0,
                        None,
                    );
                }
            }
            "document" => walk_toml(child, text, out),
            _ => {}
        }
    }
}

fn walk_markdown(node: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "atx_heading" | "setext_heading" => {
                let line = text
                    .get(child.start_byte()..child.end_byte())
                    .unwrap_or("")
                    .lines()
                    .next()
                    .unwrap_or("");
                let level = line.chars().take_while(|c| *c == '#').count();
                let name = line.trim_start_matches('#').trim().to_string();
                let depth = if child.kind() == "setext_heading" {
                    0
                } else {
                    level.saturating_sub(1)
                };
                let start = child.start_byte()
                    + (line.len() - line.trim_start_matches('#').trim_start().len());
                if !name.is_empty() {
                    out.push(Symbol {
                        signature: name.clone(),
                        name,
                        kind: SymbolKind::Heading,
                        range: start..start + line.trim_start_matches('#').trim().len(),
                        row: child.start_position().row,
                        start: child.start_byte(),
                        end: child.end_byte(),
                        depth,
                        container: None,
                    });
                }
            }
            "section" | "document" => walk_markdown(child, text, out),
            _ => {}
        }
    }
}

/// What a JavaScript or TypeScript node declares.
fn script_kind(kind: &str) -> Option<SymbolKind> {
    Some(match kind {
        "function_declaration" | "generator_function_declaration" | "function_signature" => {
            SymbolKind::Function
        }
        "method_definition" | "method_signature" | "abstract_method_signature" => {
            SymbolKind::Method
        }
        "class_declaration" | "abstract_class_declaration" => SymbolKind::Class,
        "interface_declaration" => SymbolKind::Trait,
        "enum_declaration" => SymbolKind::Enum,
        "type_alias_declaration" => SymbolKind::Type,
        "internal_module" | "module" => SymbolKind::Module,
        "public_field_definition" | "field_definition" | "property_signature" => SymbolKind::Field,
        _ => return None,
    })
}

/// JavaScript's and TypeScript's declarations: functions, classes with
/// their members, interfaces, enums, type aliases, namespaces, and the
/// names a top-level `const`, `let` or `var` binds (a function when the
/// value is one). What is inside a function's body is left out.
fn walk_script(
    node: Node<'_>,
    text: &str,
    depth: usize,
    container: Option<&str>,
    out: &mut Vec<Symbol>,
) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let kind = child.kind();
        // `export`, `export default` and `declare` wrap what they declare.
        if matches!(kind, "export_statement" | "ambient_declaration") {
            walk_script(child, text, depth, container, out);
            continue;
        }
        if matches!(kind, "lexical_declaration" | "variable_declaration") {
            let mut inner = child.walk();
            for declarator in child.named_children(&mut inner) {
                let Some(name) = declarator.child_by_field_name("name") else {
                    continue;
                };
                if name.kind() != "identifier" {
                    continue;
                }
                let value = declarator.child_by_field_name("value");
                let function = value
                    .is_some_and(|v| matches!(v.kind(), "arrow_function" | "function_expression"));
                let name_text = text_of(name, text);
                out.push(Symbol {
                    signature: name_text.clone(),
                    name: name_text,
                    kind: if function {
                        SymbolKind::Function
                    } else {
                        SymbolKind::Constant
                    },
                    range: name.start_byte()..name.end_byte(),
                    row: child.start_position().row,
                    start: child.start_byte(),
                    end: child.end_byte(),
                    depth,
                    container: container.map(str::to_string),
                });
            }
            continue;
        }
        let Some(symbol_kind) = script_kind(kind) else {
            continue;
        };
        let Some(name) = child.child_by_field_name("name") else {
            continue;
        };
        let name_text = text_of(name, text);
        // A function's parameters and return type beside its name.
        let signature = match child.child_by_field_name("parameters") {
            Some(parameters) => {
                let end = child
                    .child_by_field_name("return_type")
                    .map_or(parameters.end_byte(), |r| r.end_byte());
                let rest = text.get(name.end_byte()..end).unwrap_or("");
                format!(
                    "{name_text}{}",
                    rest.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            }
            None => name_text.clone(),
        };
        out.push(Symbol {
            name: name_text.clone(),
            signature,
            kind: symbol_kind,
            range: name.start_byte()..name.end_byte(),
            row: child.start_position().row,
            start: child.start_byte(),
            end: child.end_byte(),
            depth,
            container: container.map(str::to_string),
        });
        if let Some(body) = child.child_by_field_name("body") {
            if matches!(
                body.kind(),
                "class_body" | "interface_body" | "object_type" | "statement_block" | "enum_body"
            ) && !matches!(symbol_kind, SymbolKind::Function | SymbolKind::Method)
            {
                walk_script(body, text, depth + 1, Some(&name_text), out);
            }
        }
    }
}

impl SyntaxTree {
    /// The symbols the file declares, in source order.
    pub fn symbols(&self, text: &str) -> Vec<Symbol> {
        let root = self.tree().root_node();
        let mut out = Vec::new();
        match self.language() {
            Language::Rust => walk_rust(root, text, 0, None, &mut out),
            Language::Json => walk_json(root, text, 0, &mut out),
            Language::Toml => walk_toml(root, text, &mut out),
            Language::Markdown => walk_markdown(root, text, &mut out),
            Language::JavaScript | Language::TypeScript | Language::Tsx => {
                walk_script(root, text, 0, None, &mut out)
            }
            Language::Sql => crate::sql::walk(root, text, true, &mut out),
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(language: Language, text: &str) -> Vec<(String, SymbolKind, usize)> {
        SyntaxTree::parse(language, text)
            .unwrap()
            .symbols(text)
            .into_iter()
            .map(|s| (s.name, s.kind, s.depth))
            .collect()
    }

    #[test]
    fn rust_items() {
        let text = "pub struct Record { id: u32 }\nimpl Record {\n    fn new() -> Self { todo!() }\n}\nenum E { A, B }\nconst N: u32 = 1;\nmod m { fn inner() {} }\n";
        let got = names(Language::Rust, text);
        assert_eq!(got[0], ("Record".into(), SymbolKind::Struct, 0));
        assert_eq!(got[1], ("id".into(), SymbolKind::Field, 1));
        assert_eq!(got[2], ("impl Record".into(), SymbolKind::Impl, 0));
        assert_eq!(got[3], ("new".into(), SymbolKind::Function, 1));
        assert_eq!(got[4], ("E".into(), SymbolKind::Enum, 0));
        assert_eq!(got[5], ("A".into(), SymbolKind::Variant, 1));
        assert!(got.contains(&("N".into(), SymbolKind::Constant, 0)));
        assert!(got.contains(&("inner".into(), SymbolKind::Function, 1)));
        let symbols = SyntaxTree::parse(Language::Rust, text)
            .unwrap()
            .symbols(text);
        let s = &symbols[3];
        assert_eq!(s.container.as_deref(), Some("Record"));
        assert_eq!(&text[s.range.clone()], "new");
        assert_eq!(s.signature, "new() -> Self");
        assert_eq!(symbols[1].signature, "id: u32");
        assert_eq!(symbols[2].signature, "Record");
        let n = symbols.iter().find(|s| s.name == "N").unwrap();
        assert_eq!(n.signature, "N: u32");
    }

    /// The rows Fleet 1.48's Symbols tool showed for these items (seen).
    #[test]
    fn rust_impls_and_generic_structs_read_as_fleets_rows() {
        let text = "pub struct Wrap<T> { inner: T }\n\
                    impl<T> Wrap<T> { fn get(&self) -> &T { &self.inner } }\n\
                    impl<T: Clone> Clone for Wrap<T> { fn clone(&self) -> Self { todo!() } }\n\
                    unsafe impl<T> Send for Wrap<T> {}\n\
                    impl std::fmt::Display for Wrap<u8> {}\n\
                    impl dyn std::any::Any {}\n\
                    impl<'a> Wrap<&'a str> {}\n\
                    impl<T: Clone> From<T> for Square where T: Into<f64> {}\n";
        let symbols = SyntaxTree::parse(Language::Rust, text)
            .unwrap()
            .symbols(text);
        let rows: Vec<(&str, SymbolKind)> = symbols
            .iter()
            .map(|s| (s.signature.as_str(), s.kind))
            .collect();
        assert_eq!(
            rows,
            [
                ("Wrap<T>", SymbolKind::Struct),
                ("inner: T", SymbolKind::Field),
                ("Wrap<T>", SymbolKind::Impl),
                ("get(&self) -> &T", SymbolKind::Function),
                ("Clone<T: Clone> for Wrap<T>", SymbolKind::Impl),
                ("clone(&self) -> Self", SymbolKind::Function),
                ("Send<T> for Wrap<T>", SymbolKind::Impl),
                ("std::fmt::Display for Wrap<u8>", SymbolKind::Impl),
                ("dyn std::any::Any", SymbolKind::Impl),
                ("Wrap<&'a str>", SymbolKind::Impl),
                ("From<T><T: Clone> for Square", SymbolKind::Impl),
            ]
        );
        // The struct and its inherent impl read alike; the badge tells them apart.
        assert_ne!(symbols[0].kind.badge(), symbols[2].kind.badge());
        // Members still name their impl's type.
        assert_eq!(symbols[5].container.as_deref(), Some("Wrap<T>"));
    }

    /// Fleet's badges per kind (seen on Rust, TypeScript, TOML, JSON and
    /// Markdown files).
    #[test]
    fn badges_follow_fleets_rows() {
        use BadgeColor::*;
        use BadgeShape::*;
        let b = |k: SymbolKind| {
            let b = k.badge();
            (b.shape, b.letter, b.color)
        };
        assert_eq!(b(SymbolKind::Function), (Disc, Some("f"), Red));
        assert_eq!(b(SymbolKind::Method), (Disc, Some("m"), Red));
        assert_eq!(b(SymbolKind::Field), (Disc, Some("f"), Yellow));
        assert_eq!(b(SymbolKind::Struct), (Disc, Some("T"), Blue));
        assert_eq!(b(SymbolKind::Type), (Disc, Some("T"), Blue));
        assert_eq!(b(SymbolKind::Table), (Disc, Some("T"), Blue));
        assert_eq!(b(SymbolKind::Class), (Disc, Some("C"), Blue));
        assert_eq!(b(SymbolKind::Enum), (Disc, Some("E"), Blue));
        assert_eq!(b(SymbolKind::Variant), (Disc, Some("E"), Blue));
        assert_eq!(b(SymbolKind::Trait), (Disc, Some("I"), Green));
        assert_eq!(b(SymbolKind::Impl), (Disc, Some("I"), Green));
        assert_eq!(b(SymbolKind::Module), (Square, None, Blue));
        assert_eq!(b(SymbolKind::Constant), (Diamond, Some("C"), Yellow));
        assert_eq!(b(SymbolKind::Static), (Diamond, Some("C"), Yellow));
        assert_eq!(b(SymbolKind::Key), (Disc, Some("p"), Purple));
        assert_eq!(b(SymbolKind::Heading), (Disc, Some("α"), Green));
    }

    #[test]
    fn json_toml_markdown() {
        let got = names(Language::Json, "{\"a\": 1, \"b\": {\"c\": 2}}");
        assert_eq!(got[0].0, "a");
        assert_eq!(got[1].0, "b");
        assert_eq!(got[2], ("c".into(), SymbolKind::Key, 1));
        let got = names(
            Language::Toml,
            "top = 1\n[package]\nname = \"x\"\n[[bin]]\npath = \"a\"\n",
        );
        assert_eq!(got[0], ("top".into(), SymbolKind::Key, 0));
        assert_eq!(got[1], ("package".into(), SymbolKind::Table, 0));
        assert_eq!(got[2], ("name".into(), SymbolKind::Key, 1));
        assert_eq!(got[3].0, "bin");
        let got = names(Language::Markdown, "# Title\n\ntext\n\n## Part\n");
        assert_eq!(got[0], ("Title".into(), SymbolKind::Heading, 0));
        assert_eq!(got[1], ("Part".into(), SymbolKind::Heading, 1));
    }

    #[test]
    fn typescript_declarations_with_their_members() {
        let text = "export interface Shape { area(): number; name: string }\n\
                    export class Circle implements Shape {\n  name = \"c\";\n  constructor(private r: number) {}\n  area(): number { const two = 2; return two; }\n}\n\
                    type Id = string;\nenum Colour { Red }\n\
                    export const double = (n: number) => n * 2;\nconst limit = 3;\n\
                    export default function main(args: string[]): void { function inner() {} }\n";
        let got = names(Language::TypeScript, text);
        let want = [
            ("Shape", SymbolKind::Trait, 0),
            ("area", SymbolKind::Method, 1),
            ("name", SymbolKind::Field, 1),
            ("Circle", SymbolKind::Class, 0),
            ("name", SymbolKind::Field, 1),
            ("constructor", SymbolKind::Method, 1),
            ("area", SymbolKind::Method, 1),
            ("Id", SymbolKind::Type, 0),
            ("Colour", SymbolKind::Enum, 0),
            ("double", SymbolKind::Function, 0),
            ("limit", SymbolKind::Constant, 0),
            ("main", SymbolKind::Function, 0),
        ];
        let want: Vec<_> = want
            .iter()
            .map(|(n, k, d)| (n.to_string(), *k, *d))
            .collect();
        assert_eq!(got, want);
        let symbols = SyntaxTree::parse(Language::TypeScript, text)
            .unwrap()
            .symbols(text);
        let main = symbols.iter().find(|s| s.name == "main").unwrap();
        assert_eq!(main.signature, "main(args: string[]): void");
    }

    #[test]
    fn sql_objects_with_a_tables_columns() {
        let text = "CREATE TABLE s.users (\n  id integer PRIMARY KEY,\n  name text\n);\n\
                    CREATE OR REPLACE VIEW active AS SELECT * FROM s.users;\n\
                    CREATE MATERIALIZED VIEW mv AS SELECT 1;\n\
                    CREATE UNIQUE INDEX IF NOT EXISTS users_name ON s.users (name);\n\
                    CREATE FUNCTION add(a integer, b integer) RETURNS integer AS $$ SELECT a + b; $$ LANGUAGE sql;\n\
                    CREATE TRIGGER stamp BEFORE UPDATE ON s.users FOR EACH ROW EXECUTE FUNCTION f();\n\
                    CREATE TYPE mood AS ENUM ('sad', 'ok');\n\
                    CREATE SCHEMA app;\n\
                    CREATE SEQUENCE ids START 1;\n\
                    SELECT 1;\n";
        let got = names(Language::Sql, text);
        let want = [
            ("s.users", SymbolKind::Struct, 0),
            ("id", SymbolKind::Field, 1),
            ("name", SymbolKind::Field, 1),
            ("active", SymbolKind::Type, 0),
            ("mv", SymbolKind::Type, 0),
            ("users_name", SymbolKind::Key, 0),
            ("add", SymbolKind::Function, 0),
            ("stamp", SymbolKind::Function, 0),
            ("mood", SymbolKind::Type, 0),
            ("app", SymbolKind::Module, 0),
            ("ids", SymbolKind::Constant, 0),
        ];
        let want: Vec<_> = want
            .iter()
            .map(|(n, k, d)| (n.to_string(), *k, *d))
            .collect();
        assert_eq!(got, want);
        let symbols = SyntaxTree::parse(Language::Sql, text)
            .unwrap()
            .symbols(text);
        assert_eq!(&text[symbols[0].range.clone()], "s.users");
        assert_eq!(symbols[1].signature, "id integer");
        assert_eq!(symbols[1].container.as_deref(), Some("s.users"));
        assert_eq!(symbols[6].signature, "add(a integer, b integer)");
        let rows: Vec<usize> = symbols.iter().map(|s| s.row).collect();
        assert_eq!(rows, [0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11]);
    }

    /// The dialects' statements the grammar fails on neither hide their
    /// own name nor the objects after them.
    #[test]
    fn sql_objects_survive_the_grammars_errors() {
        let text = "PRAGMA foreign_keys = ON;\n\
                    CREATE TABLE users (id integer);\n\
                    COPY users TO 'out.parquet' (FORMAT parquet);\n\
                    CREATE VIEW recent AS SELECT 1;\n\
                    FROM users;\n\
                    CREATE TRIGGER t_upd AFTER UPDATE ON users\nBEGIN\n  UPDATE log SET n = n + 1 WHERE id = NEW.id;\nEND;\n\
                    CREATE VIRTUAL TABLE docs USING fts5(body);\n\
                    CREATE TEMP TABLE scratch (a);\n\
                    CREATE OR REPLACE FUNCTION touch() RETURNS trigger AS $body$\nBEGIN\n  NEW.at := now();\n  RETURN NEW;\nEND;\n$body$ LANGUAGE plpgsql;\n\
                    CREATE INDEX users_id ON users (id);\n";
        let tree = SyntaxTree::parse(Language::Sql, text).unwrap();
        assert!(tree.tree().root_node().has_error());
        let symbols = tree.symbols(text);
        let got: Vec<(&str, SymbolKind, usize)> = symbols
            .iter()
            .map(|s| (s.name.as_str(), s.kind, s.row))
            .collect();
        assert_eq!(
            got,
            [
                ("users", SymbolKind::Struct, 1),
                ("id", SymbolKind::Field, 1),
                ("recent", SymbolKind::Type, 3),
                ("t_upd", SymbolKind::Function, 5),
                ("docs", SymbolKind::Struct, 9),
                ("scratch", SymbolKind::Struct, 10),
                ("a", SymbolKind::Field, 10),
                ("touch", SymbolKind::Function, 11),
                ("users_id", SymbolKind::Key, 17),
            ]
        );
        for s in &symbols {
            assert_eq!(&text[s.range.clone()], s.name);
        }
    }

    #[test]
    fn javascript_functions_and_classes() {
        let text = "function a(x) {}\nclass B { m() {} }\nconst c = function () {};\nvar d = 1;\n";
        let got = names(Language::JavaScript, text);
        let want = [
            ("a", SymbolKind::Function, 0),
            ("B", SymbolKind::Class, 0),
            ("m", SymbolKind::Method, 1),
            ("c", SymbolKind::Function, 0),
            ("d", SymbolKind::Constant, 0),
        ];
        let want: Vec<_> = want
            .iter()
            .map(|(n, k, d)| (n.to_string(), *k, *d))
            .collect();
        assert_eq!(got, want);
    }
}
