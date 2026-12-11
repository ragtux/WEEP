//! The symbols a file declares, read off the tree-sitter tree without a
//! language server: Rust items, JavaScript's and TypeScript's declarations
//! (`crate::script`), JSON keys, TOML tables and keys, Markdown headings,
//! the objects a SQL script creates (`crate::sql`), and C and C++ declarations
//! (`crate::cc`).
//!
//! One list serves several readers, and Fleet 1.48 does not show them the
//! same things (seen, `docs/fleet-probe.md`, "The Symbols tool against
//! Fleet's, per language"), so every symbol says who shows it
//! ([`Shows`]): Fleet's Symbols tool and its Symbols in File popup, which
//! show one tree ([`outline`]); Goto's symbol search ([`searched`]); and
//! the readers that go by declarations, the author code vision and a
//! recent location's enclosing names ([`declared`]). The status bar's
//! crumb is one name, the innermost symbol's around the caret
//! ([`crumb_at`], [`Crumb`]). `signature` is the row's text as Fleet's
//! tool writes it (`new(id: u32, name: &str) -> Self`, `id: u32`,
//! `"key"`, `## Heading`), `name` what Goto searches.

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
    /// A JavaScript or TypeScript variable the tool lists (Fleet's `v`).
    Variable,
    /// A JSX element (Fleet's `<>`).
    Tag,
    /// A JSON object: a key holding one, or one with no key (`{}`).
    Object,
    /// A JSON array, likewise (`[ ]`).
    Array,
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
            // The four below have no picture of their own: the tui skin's
            // glyph (`list_popup::icon_glyph`) is their nearest kind's.
            SymbolKind::Variable => "expui/nodes/constant",
            SymbolKind::Tag => "expui/nodes/tag",
            SymbolKind::Object => "expui/nodes/package",
            SymbolKind::Array => "expui/nodes/property",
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
            SymbolKind::Variable => (Disc, Some("v"), Yellow),
            SymbolKind::Tag => (Glyph, Some("<>"), Green),
            SymbolKind::Object => (Glyph, Some("{}"), Blue),
            SymbolKind::Array => (Glyph, Some("[ ]"), Green),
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
                | SymbolKind::Object
                | SymbolKind::Array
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
    /// No fill: the letters themselves in the colour (`{}`, `[ ]`, `<>`).
    Glyph,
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

/// Which readers show a symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shows {
    /// Fleet's Symbols tool and its Symbols in File popup ([`outline`]).
    pub tool: bool,
    /// Goto's symbol search ([`searched`]).
    pub goto: bool,
    /// The readers that go by a file's declarations ([`declared`]): the
    /// author code vision, a recent location's enclosing names.
    pub declared: bool,
}

impl Shows {
    pub const ALL: Shows = Shows {
        tool: true,
        goto: true,
        declared: true,
    };
    /// What Fleet's tool leaves out and its Goto finds (`macro_rules!`),
    /// or WEEP listed before and Fleet's tool does not (a TOML key).
    pub const NOT_TOOL: Shows = Shows {
        tool: false,
        ..Shows::ALL
    };
    /// What Fleet's tool and Goto show and the declarations' readers never
    /// went by (a nested function, a variant's field).
    pub const FOUND: Shows = Shows {
        declared: false,
        ..Shows::ALL
    };
    /// A row of the tool alone (a JSON object with no key, a JSX element).
    pub const TOOL: Shows = Shows {
        tool: true,
        goto: false,
        declared: false,
    };
    /// Nothing but a crumb (a local variable).
    pub const NONE: Shows = Shows {
        tool: false,
        goto: false,
        declared: false,
    };
}

/// What the status bar's crumb shows with the caret in a symbol and in no
/// symbol inside it ([`crumb_at`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Crumb {
    /// The symbol's `name`.
    Name,
    /// Other words (a JSON key in its quotes, a heading's line).
    Text(String),
    /// Nothing, and the symbols around are not asked either: Fleet shows
    /// no crumb inside an `impl` outside its members, or inside a function
    /// with no name of its own.
    Blank,
    /// The symbol is no crumb; the one around it is asked.
    Skip,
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
    /// Nesting depth among all the symbols; a reader's view of the list
    /// ([`outline`], [`searched`]) has its own.
    pub depth: usize,
    /// For a method or field: the item it belongs to.
    pub container: Option<String>,
    pub shows: Shows,
    pub crumb: Crumb,
}

/// `symbols` as one reader has them: those `keep` takes, each one's depth
/// its number of kept ancestors (the members of a symbol left out move up
/// to where it was).
fn view(symbols: &[Symbol], keep: impl Fn(&Symbol) -> bool) -> Vec<Symbol> {
    let mut out = Vec::new();
    // The depths (in `symbols`) of the kept symbols around the next one.
    let mut around: Vec<usize> = Vec::new();
    for s in symbols {
        while around.last().is_some_and(|d| *d >= s.depth) {
            around.pop();
        }
        if keep(s) {
            out.push(Symbol {
                depth: around.len(),
                ..s.clone()
            });
            around.push(s.depth);
        }
    }
    out
}

/// The rows of Fleet's Symbols tool and of its Symbols in File popup, in
/// source order with the tool's depths. Markdown's headings are one flat
/// list there, whatever their levels (seen).
///
/// One thing is out of source order: a member defined outside its class
/// (C++'s `void Shape::draw() {}`) stands under the class the same file
/// declares, after the class's own rows, without its qualifier; its bytes
/// stay where it is written ([`crate::outline::Outline::at`] knows).
pub fn outline(symbols: &[Symbol]) -> Vec<Symbol> {
    let mut out = view(symbols, |s| s.shows.tool);
    for s in &mut out {
        if s.kind == SymbolKind::Heading {
            s.depth = 0;
        }
    }
    let homes = homes(&out);
    let class = |ix: usize| {
        homes[ix].filter(|&home| matches!(out[home].kind, SymbolKind::Struct | SymbolKind::Class))
    };
    if (0..out.len()).all(|ix| class(ix).is_none()) {
        return out;
    }
    // Each class's members from outside it, in source order.
    let mut outside: Vec<Vec<usize>> = vec![Vec::new(); out.len()];
    for ix in 0..out.len() {
        if let Some(home) = class(ix) {
            outside[home].push(ix);
        }
    }
    let mut laid = Vec::with_capacity(out.len());
    // The classes still open, with the depth their members stand at.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let close = |laid: &mut Vec<Symbol>, (home, depth): (usize, usize)| {
        for &ix in &outside[home] {
            laid.push(Symbol {
                signature: unqualified(&out[ix]).to_string(),
                depth,
                ..out[ix].clone()
            });
        }
    };
    for (ix, s) in out.iter().enumerate() {
        if class(ix).is_some() {
            continue;
        }
        while let Some(top) = open.last().copied().filter(|(_, d)| *d > s.depth) {
            open.pop();
            close(&mut laid, top);
        }
        laid.push(s.clone());
        if !outside[ix].is_empty() {
            open.push((ix, s.depth + 1));
        }
    }
    while let Some(top) = open.pop() {
        close(&mut laid, top);
    }
    laid
}

/// For each symbol, the item it belongs to though it is written outside
/// it: for a method whose `container` is a qualifier (`Shape`,
/// `ns::Shape`, `Box<T>`) and which stands at a file's or a namespace's
/// level, the class, struct or namespace of that name the list holds, as
/// seen from where the method stands (the namespaces around it, innermost
/// first). `None` for everything else, so for every language whose
/// methods are written inside their class.
pub(crate) fn homes(symbols: &[Symbol]) -> Vec<Option<usize>> {
    let mut homes = vec![None; symbols.len()];
    let outside = |s: &Symbol| s.kind == SymbolKind::Method && s.container.is_some();
    if !symbols.iter().any(outside) {
        return homes;
    }
    // A name's parts: `outer::inner` is two, `Box<T>` is `Box`.
    let parts = |name: &str| -> Vec<String> {
        let mut out = Vec::new();
        let mut part = String::new();
        let mut angle = 0usize;
        let mut chars = name.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '<' => angle += 1,
                '>' => angle = angle.saturating_sub(1),
                ':' if angle == 0 && chars.peek() == Some(&':') => {
                    chars.next();
                    out.push(std::mem::take(&mut part));
                }
                c if angle == 0 && !c.is_whitespace() => part.push(c),
                _ => {}
            }
        }
        out.push(part);
        out
    };
    // The symbols around each one, and each container's whole path.
    let mut around: Vec<usize> = Vec::new();
    let mut scopes: Vec<Vec<String>> = Vec::with_capacity(symbols.len());
    let mut parents: Vec<Option<usize>> = Vec::with_capacity(symbols.len());
    let mut paths: std::collections::HashMap<Vec<String>, usize> = Default::default();
    for (ix, s) in symbols.iter().enumerate() {
        while around.last().is_some_and(|&p| symbols[p].depth >= s.depth) {
            around.pop();
        }
        let scope: Vec<String> = around
            .iter()
            .flat_map(|&p| parts(&symbols[p].name))
            .collect();
        if matches!(
            s.kind,
            SymbolKind::Struct | SymbolKind::Class | SymbolKind::Module
        ) {
            let mut path = scope.clone();
            path.extend(parts(&s.name));
            // A namespace opened twice: its first block.
            paths.entry(path).or_insert(ix);
        }
        parents.push(around.last().copied());
        scopes.push(scope);
        around.push(ix);
    }
    for (ix, s) in symbols.iter().enumerate() {
        let at_level = parents[ix].is_none_or(|p| symbols[p].kind == SymbolKind::Module);
        if !outside(s) || !at_level {
            continue;
        }
        let qualifier = parts(s.container.as_deref().unwrap_or_default());
        let scope = &scopes[ix];
        homes[ix] = (0..=scope.len()).rev().find_map(|keep| {
            let mut path = scope[..keep].to_vec();
            path.extend(qualifier.iter().cloned());
            paths.get(&path).copied()
        });
    }
    homes
}

/// A symbol's signature without the qualifier its `container` is
/// (`Shape::draw()` as `draw()`).
pub(crate) fn unqualified(symbol: &Symbol) -> &str {
    symbol
        .container
        .as_deref()
        .and_then(|q| symbol.signature.strip_prefix(q))
        .and_then(|rest| rest.strip_prefix("::"))
        .unwrap_or(&symbol.signature)
}

/// Where Fleet's `editor/move-caret-to-next-symbol` and
/// `editor/move-caret-to-previous-symbol` stop, as sorted bytes, from the
/// tool's rows (`outline`, [`outline`]'s depths): each item's name, or
/// its start where it has no name of its own (an `impl`, a heading at
/// column 1). A JSON key's value that is an object or an array is a stop
/// of its own at its `{` or `[`; nothing inside an array is one, nor an
/// object or array with no key (Fleet 1.48, the keyboard probe). `byte_at`
/// reads the text, for a JSON value's opener after its key.
pub fn caret_stops(outline: &[Symbol], byte_at: impl Fn(usize) -> Option<u8>) -> Vec<usize> {
    let mut stops = Vec::new();
    // The kinds of the rows around the next one.
    let mut around: Vec<(usize, SymbolKind)> = Vec::new();
    for s in outline {
        while around.last().is_some_and(|(d, _)| *d >= s.depth) {
            around.pop();
        }
        let in_array = around.iter().any(|(_, k)| *k == SymbolKind::Array);
        around.push((s.depth, s.kind));
        let unnamed = s.range.is_empty();
        let json_value = matches!(s.kind, SymbolKind::Object | SymbolKind::Array);
        if in_array || (unnamed && json_value) {
            continue;
        }
        match s.kind {
            SymbolKind::Impl | SymbolKind::Heading => stops.push(s.start),
            _ if unnamed => stops.push(s.start),
            _ => stops.push(s.range.start),
        }
        if json_value {
            // The opener after the key's `:`.
            let mut at = s.range.end;
            let mut colon = false;
            while at < s.end {
                match byte_at(at) {
                    Some(b' ' | b'\t' | b'\r' | b'\n') => {}
                    Some(b':') if !colon => colon = true,
                    Some(b'{' | b'[') if colon => {
                        stops.push(at);
                        break;
                    }
                    _ => break,
                }
                at += 1;
            }
        }
    }
    stops.sort_unstable();
    stops.dedup();
    stops
}

/// The stop after `byte` (`forward`) or before it, none past the first or
/// the last: the symbol moves do not wrap.
pub fn step_stop(stops: &[usize], byte: usize, forward: bool) -> Option<usize> {
    if forward {
        stops.iter().copied().find(|&s| s > byte)
    } else {
        stops.iter().copied().rev().find(|&s| s < byte)
    }
}

/// What Goto's symbol search finds.
pub fn searched(symbols: &[Symbol]) -> Vec<Symbol> {
    view(symbols, |s| s.shows.goto)
}

/// The declarations the author code vision and a recent location's
/// enclosing names go by.
pub fn declared(symbols: &[Symbol]) -> Vec<Symbol> {
    view(symbols, |s| s.shows.declared)
}

/// The status bar's symbol crumb with the caret at `byte`, as Fleet 1.48
/// shows it (seen in Preview and in Smart Mode): one name, never a chain,
/// that of the innermost symbol holding the caret (its last byte and the
/// place after it included), and nothing where that symbol has no crumb
/// ([`Crumb::Blank`]) or the caret is in none. `symbols` is the whole list
/// in source order.
pub fn crumb_at(symbols: &[Symbol], byte: usize) -> Option<String> {
    let inner = symbols
        .iter()
        .take_while(|s| s.start <= byte)
        .filter(|s| byte <= s.end && s.crumb != Crumb::Skip)
        .last()?;
    match &inner.crumb {
        Crumb::Name => Some(inner.name.clone()),
        Crumb::Text(text) => Some(text.clone()),
        Crumb::Blank | Crumb::Skip => None,
    }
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
        "type_item" | "associated_type" => SymbolKind::Type,
        "macro_definition" => SymbolKind::Macro,
        "field_declaration" => SymbolKind::Field,
        "enum_variant" => SymbolKind::Variant,
        _ => return None,
    })
}

/// The names of the blocks around row `row`, outer first, then the symbol
/// starting on it (a recent location's enclosing names; the status bar's
/// crumb is [`crumb_at`]). `row` and what `row_of` gives for a byte are
/// the editor's rows; the tree's own are not.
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

/// A symbol named by `name_node`, spanning `item`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn symbol(
    name_node: Node<'_>,
    name: String,
    signature: Option<String>,
    kind: SymbolKind,
    item: Node<'_>,
    depth: usize,
    container: Option<&str>,
) -> Symbol {
    Symbol {
        signature: signature.unwrap_or_else(|| name.clone()),
        name,
        kind,
        range: name_node.start_byte()..name_node.end_byte(),
        row: item.start_position().row,
        start: item.start_byte(),
        end: item.end_byte(),
        depth,
        container: container.map(str::to_string),
        shows: Shows::ALL,
        crumb: Crumb::Name,
    }
}

/// A function's `name(params) -> Ret` or a field's `name: Type`, as Fleet's
/// tool shows them; whitespace inside collapsed to single spaces. A const
/// or a static is its name alone there (seen: `LIMIT`, `errno`).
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

/// How deep a function's body is searched for the items in it.
const RUST_DEEPEST: usize = 1500;

/// Where Rust's walk stands.
#[derive(Clone, Copy)]
struct RustPlace<'a> {
    depth: usize,
    container: Option<&'a str>,
    /// Whether an item here was in the list before Fleet's rows were taken
    /// (`Shows::ALL`); what Fleet's tool adds (an `extern` block's items,
    /// a variant's fields, the items in a function's body) is not among
    /// the declarations (`Shows::FOUND`).
    declared: bool,
}

/// The items directly under `node`, through the lists that hold them.
fn walk_rust(node: Node<'_>, text: &str, place: RustPlace<'_>, out: &mut Vec<Symbol>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if rust_item(child, text, place, out) {
            continue;
        }
        match child.kind() {
            // Declaration lists and bodies carry the items.
            "declaration_list" | "field_declaration_list" | "enum_variant_list" | "source_file" => {
                walk_rust(child, text, place, out)
            }
            // An `extern` block's functions and statics stand where the
            // block does (seen).
            "foreign_mod_item" => walk_rust(
                child,
                text,
                RustPlace {
                    declared: false,
                    ..place
                },
                out,
            ),
            _ => {}
        }
    }
}

/// The items anywhere under `node`, a function's body (seen: a nested `fn`
/// is a row under its function).
fn walk_rust_body(
    node: Node<'_>,
    text: &str,
    place: RustPlace<'_>,
    level: usize,
    out: &mut Vec<Symbol>,
) {
    if level >= RUST_DEEPEST {
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if !rust_item(child, text, place, out) {
            walk_rust_body(child, text, place, level + 1, out);
        }
    }
}

/// `node`'s rows if it is an item; whether it was one.
fn rust_item(node: Node<'_>, text: &str, place: RustPlace<'_>, out: &mut Vec<Symbol>) -> bool {
    let Some(kind) = rust_kind(node.kind()) else {
        return false;
    };
    let (name_node, name) = match kind {
        SymbolKind::Impl => {
            let ty = node.child_by_field_name("type");
            let tr = node.child_by_field_name("trait");
            match (ty, tr) {
                (Some(ty), Some(tr)) => (
                    ty,
                    format!("impl {} for {}", text_of(tr, text), text_of(ty, text)),
                ),
                (Some(ty), None) => (ty, format!("impl {}", text_of(ty, text))),
                _ => return true,
            }
        }
        _ => match node.child_by_field_name("name") {
            Some(n) => (n, text_of(n, text)),
            None => return true,
        },
    };
    if name.is_empty() {
        return true;
    }
    // An impl's members are named after its type.
    let shown = match kind {
        SymbolKind::Impl => node
            .child_by_field_name("type")
            .map(|t| text_of(t, text))
            .unwrap_or_else(|| name.clone()),
        _ => name.clone(),
    };
    let signature = rust_signature(node, &shown, kind, text).or(Some(shown.clone()));
    let mut made = symbol(
        name_node,
        name.clone(),
        signature,
        kind,
        node,
        place.depth,
        place.container,
    );
    // A trait's `type Output;` was not in the list before.
    let declared = place.declared && node.kind() != "associated_type";
    made.shows = match (kind, declared) {
        // Fleet's tool has no row for `macro_rules!`; its Goto finds one.
        (SymbolKind::Macro, _) => Shows {
            tool: false,
            goto: true,
            declared,
        },
        (_, true) => Shows::ALL,
        (_, false) => Shows::FOUND,
    };
    made.crumb = match kind {
        // No crumb in an impl outside its members, and none for a macro.
        SymbolKind::Impl => Crumb::Blank,
        SymbolKind::Macro => Crumb::Skip,
        _ => Crumb::Name,
    };
    out.push(made);
    let inner_container = match kind {
        SymbolKind::Impl => shown,
        _ => name,
    };
    let inside = RustPlace {
        depth: place.depth + 1,
        container: Some(&inner_container),
        declared: place.declared,
    };
    match kind {
        SymbolKind::Impl
        | SymbolKind::Trait
        | SymbolKind::Module
        | SymbolKind::Struct
        | SymbolKind::Enum => walk_rust(node, text, inside, out),
        // `Move { x: i32 }`: the fields are the variant's rows (seen).
        SymbolKind::Variant => walk_rust(
            node,
            text,
            RustPlace {
                declared: false,
                ..inside
            },
            out,
        ),
        SymbolKind::Function => {
            if let Some(body) = node.child_by_field_name("body") {
                let inside = RustPlace {
                    declared: false,
                    ..inside
                };
                walk_rust_body(body, text, inside, 0, out);
            }
        }
        _ => {}
    }
    true
}

/// The first line of `node`'s text, for a crumb.
fn first_line(node: Node<'_>, text: &str) -> String {
    text.get(node.byte_range())
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// A JSON value's rows as Fleet's tool has them (seen): a key in its
/// quotes, an object's or an array's with `{}` or `[ ]` for its badge and
/// its members under it; an object or an array with no key (the root, an
/// array's element) as `object` or `array`; an array's other elements are
/// no rows. `key` is the pair `value` is of. `before` is the key's depth
/// in the list as it was before Fleet's rows were taken (keys three deep,
/// none inside an array under a key), which Goto still searches.
fn json_value(
    value: Option<Node<'_>>,
    key: Option<(Node<'_>, Node<'_>)>,
    text: &str,
    depth: usize,
    before: Option<usize>,
    out: &mut Vec<Symbol>,
) {
    let value_kind = value.map_or("", |v| v.kind());
    let kind = match value_kind {
        "object" => SymbolKind::Object,
        "array" => SymbolKind::Array,
        _ => SymbolKind::Key,
    };
    match (key, value) {
        (Some((pair, key)), _) => {
            let quoted = text_of(key, text);
            let name = quoted.trim_matches('"').to_string();
            if name.is_empty() {
                return;
            }
            let mut made = symbol(key, name, Some(quoted.clone()), kind, pair, depth, None);
            made.shows = match before {
                Some(_) => Shows::ALL,
                None => Shows::TOOL,
            };
            made.crumb = Crumb::Text(quoted);
            out.push(made);
        }
        (None, Some(value)) if kind != SymbolKind::Key => {
            let name = value_kind.to_string();
            let mut made = symbol(value, name, None, kind, value, depth, None);
            made.range = value.start_byte()..value.start_byte();
            made.shows = Shows::TOOL;
            made.crumb = Crumb::Text(first_line(value, text));
            out.push(made);
        }
        _ => return,
    }
    let Some(value) = value else {
        return;
    };
    let mut cursor = value.walk();
    for child in value.named_children(&mut cursor) {
        match (kind, child.kind()) {
            (SymbolKind::Object, "pair") => {
                let Some(child_key) = child.child_by_field_name("key") else {
                    continue;
                };
                let before = match (key, before) {
                    // The root's keys, and those of the objects in the
                    // root's arrays.
                    (None, Some(d)) => Some(d),
                    (Some(_), Some(d)) if d < 2 => Some(d + 1),
                    _ => None,
                };
                json_value(
                    child.child_by_field_name("value"),
                    Some((child, child_key)),
                    text,
                    depth + 1,
                    before,
                    out,
                );
            }
            (SymbolKind::Array, "object" | "array") => {
                let before = before.filter(|_| key.is_none());
                json_value(Some(child), None, text, depth + 1, before, out);
            }
            _ => {}
        }
    }
}

/// TOML as Fleet's tool has it (seen): a `[table]` by its whole dotted
/// name, one flat list; `[[array]]` tables and keys are no rows of the
/// tool and give no crumb, and stay in the list for Goto.
fn walk_toml(node: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    let key_of = |pair: Node<'_>, depth: usize, container: Option<&str>, out: &mut Vec<Symbol>| {
        if let Some(key) = pair.named_child(0) {
            let name = text_of(key, text);
            if name.is_empty() {
                return;
            }
            let mut made = symbol(key, name, None, SymbolKind::Key, pair, depth, container);
            made.shows = Shows::NOT_TOOL;
            made.crumb = Crumb::Skip;
            out.push(made);
        }
    };
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "table" | "table_array_element" => {
                // The header's key is the first named child that is not a pair.
                let mut c2 = child.walk();
                let header = child
                    .named_children(&mut c2)
                    .find(|n| n.kind() != "pair" && n.kind() != "comment");
                let container = header.map(|h| text_of(h, text));
                if let Some(h) = header.filter(|h| !text_of(*h, text).is_empty()) {
                    let mut made =
                        symbol(h, text_of(h, text), None, SymbolKind::Table, child, 0, None);
                    if child.kind() == "table_array_element" {
                        made.shows = Shows::NOT_TOOL;
                        made.crumb = Crumb::Skip;
                    }
                    out.push(made);
                }
                let mut c3 = child.walk();
                for pair in child.named_children(&mut c3).filter(|n| n.kind() == "pair") {
                    key_of(pair, 1, container.as_deref(), out);
                }
            }
            "pair" => key_of(child, 0, None, out),
            "document" => walk_toml(child, text, out),
            _ => {}
        }
    }
}

/// Markdown's headings. Fleet's row keeps the `#`s (`## Part`; a setext
/// heading gets one or two, an ATX one loses its closing `#`s), and its
/// crumb is the heading's own line as written, shown only with the caret
/// in the heading (seen). `depth` is the level, for Goto's list; the
/// tool's is flat ([`outline`]).
fn walk_markdown(node: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "atx_heading" | "setext_heading" => {
                let whole = text.get(child.start_byte()..child.end_byte()).unwrap_or("");
                let line = whole.lines().next().unwrap_or("");
                let (level, name) = if child.kind() == "setext_heading" {
                    let underline = whole.lines().last().unwrap_or("").trim_start();
                    let level = if underline.starts_with('=') { 1 } else { 2 };
                    (level, line.trim())
                } else {
                    let level = line.chars().take_while(|c| *c == '#').count();
                    let rest = line.trim_start_matches('#').trim();
                    // A closing run of `#`s after a space is not text.
                    let open = rest.trim_end_matches('#');
                    let name = match open.len() < rest.len() && open.ends_with(' ') {
                        true => open.trim_end(),
                        false => rest,
                    };
                    (level, name)
                };
                if name.is_empty() {
                    continue;
                }
                let start = child.start_byte() + line.find(name).unwrap_or(0);
                out.push(Symbol {
                    signature: format!("{} {name}", "#".repeat(level.max(1))),
                    name: name.to_string(),
                    kind: SymbolKind::Heading,
                    range: start..start + name.len(),
                    row: child.start_position().row,
                    start: child.start_byte(),
                    end: child.end_byte(),
                    depth: level.saturating_sub(1),
                    container: None,
                    shows: Shows::ALL,
                    crumb: Crumb::Text(line.trim().to_string()),
                });
            }
            "section" | "document" => walk_markdown(child, text, out),
            _ => {}
        }
    }
}

impl SyntaxTree {
    /// Every symbol of the file, in source order: each reader takes its
    /// own ([`outline`], [`searched`], [`declared`], [`crumb_at`]).
    pub fn symbols(&self, text: &str) -> Vec<Symbol> {
        let mut out = Self::symbols_in(self.language(), self.tree().root_node(), text);
        // An embedded range's symbols stand inside the host's symbol
        // around it (a `<style>`'s rules under the `style` row).
        // A fragment (Svelte's or Astro's `{…}`) declares nothing of the file's:
        // an arrow function in `on:click={() => …}` is no symbol.
        for layer in self.layers().iter().filter(|l| !l.fragment) {
            let at = layer.ranges()[0].start;
            let around = out
                .iter()
                .filter(|s| s.start <= at && at < s.end)
                .map(|s| s.depth + 1)
                .max()
                .unwrap_or(0);
            let mut inner = Self::symbols_in(layer.language(), layer.tree().root_node(), text);
            for symbol in &mut inner {
                symbol.depth += around;
            }
            // After the last host symbol that starts before the range.
            let place = out.partition_point(|s| s.start <= at);
            out.splice(place..place, inner);
        }
        out
    }

    /// The symbols of one tree of `language`'s grammar.
    fn symbols_in(language: Language, root: Node<'_>, text: &str) -> Vec<Symbol> {
        let mut out = Vec::new();
        match language {
            Language::Rust => {
                let place = RustPlace {
                    depth: 0,
                    container: None,
                    declared: true,
                };
                walk_rust(root, text, place, &mut out)
            }
            Language::C | Language::Cpp => crate::cc::walk(root, text, &mut out),
            Language::Json => {
                let mut cursor = root.walk();
                for value in root.named_children(&mut cursor) {
                    json_value(Some(value), None, text, 0, Some(0), &mut out);
                }
            }
            Language::Toml => walk_toml(root, text, &mut out),
            Language::Markdown => walk_markdown(root, text, &mut out),
            Language::JavaScript | Language::TypeScript | Language::Tsx => {
                crate::script::walk(root, text, &mut out)
            }
            Language::Sql => crate::sql::walk(root, text, true, &mut out),
            Language::Html | Language::Vue | Language::Astro => {
                crate::markup::walk_html(root, text, 0, &mut out)
            }
            Language::Svelte => crate::svelte::walk(root, text, 0, &mut out),
            Language::Css | Language::Scss | Language::Less => {
                crate::markup::walk_css(root, text, 0, None, &mut out)
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn names(language: Language, text: &str) -> Vec<(String, SymbolKind, usize)> {
        SyntaxTree::parse(language, text)
            .unwrap()
            .symbols(text)
            .into_iter()
            .map(|s| (s.name, s.kind, s.depth))
            .collect()
    }

    /// The Symbols tool's rows: the indent, the badge's letter (`#` for a
    /// module's bare square) and the text.
    pub(crate) fn tool_rows(language: Language, text: &str) -> Vec<String> {
        let symbols = SyntaxTree::parse(language, text).unwrap().symbols(text);
        outline(&symbols)
            .iter()
            .map(|s| {
                let letter = s.kind.badge().letter.unwrap_or("#");
                format!("{}{letter} {}", "  ".repeat(s.depth), s.signature)
            })
            .collect()
    }

    /// The names of the symbols a reader's view has.
    pub(crate) fn view_names(view: &[Symbol]) -> Vec<&str> {
        view.iter().map(|s| s.name.as_str()).collect()
    }

    /// The crumb with the caret `past` bytes into the first `needle`.
    pub(crate) fn crumb(
        language: Language,
        text: &str,
        needle: &str,
        past: usize,
    ) -> Option<String> {
        let symbols = SyntaxTree::parse(language, text).unwrap().symbols(text);
        crumb_at(&symbols, text.find(needle).expect(needle) + past)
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
        // Fleet's row for a const is its name alone.
        let n = symbols.iter().find(|s| s.name == "N").unwrap();
        assert_eq!(n.signature, "N");
        // Every one of these is every reader's.
        assert!(symbols.iter().all(|s| s.shows == Shows::ALL));
    }

    /// The probe's Rust fixture, shortened: what a Rust file can hold.
    const RUST: &str = "use std::fmt;\nextern crate core;\n\npub const LIMIT: usize = 3;\nstatic mut COUNT: u32 = 0;\ntype Id = u32;\n\nmacro_rules! square {\n    ($x:expr) => {\n        $x * $x\n    };\n}\n\nextern \"C\" {\n    fn abs(x: i32) -> i32;\n    static errno: i32;\n}\n\npub struct Wrap<T> {\n    inner: T,\n}\n\nstruct Pair(u32, String);\n\nstruct Unit;\n\nimpl<T> Wrap<T> {\n    const START: usize = 0;\n\n    fn get(&self) -> &T {\n        fn helper(n: usize) -> usize {\n            n + 1\n        }\n        let _ = helper(1);\n        &self.inner\n    }\n}\n\ntrait Shape {\n    type Output;\n    const SIDES: u32;\n\n    fn area(&self) -> f64;\n}\n\nimpl Shape for Unit {\n    type Output = f64;\n    const SIDES: u32 = 0;\n\n    fn area(&self) -> f64 {\n        0.0\n    }\n}\n\nenum Event {\n    Quit,\n    Key(char),\n    Move { x: i32, y: i32 },\n    Code = 7,\n}\n\nunion Bits {\n    int: u32,\n}\n\nmod inner {\n    pub fn inside() -> u32 {\n        1\n    }\n\n    pub mod deeper {\n        pub fn bottom() {}\n    }\n}\n\nfn free(a: u32) -> u32 {\n    let closure = |x: u32| x + 1;\n    fn nested(n: u32) -> u32 {\n        n * 2\n    }\n    closure(a)\n}\n";

    /// Fleet 1.48's Symbols tool on the fixture, row for row (seen): no
    /// `use`, `extern crate` or `macro_rules!`; an `extern` block's items
    /// where the block stands; a const, a static and an associated const
    /// by name alone; a trait's associated type; no row for a tuple
    /// struct's or a tuple variant's fields, rows for a struct variant's;
    /// a nested `fn` under its function, a closure nowhere.
    #[test]
    fn rust_rows_are_fleets() {
        assert_eq!(
            tool_rows(Language::Rust, RUST),
            [
                "C LIMIT",
                "C COUNT",
                "T Id",
                "f abs(x: i32) -> i32",
                "C errno",
                "T Wrap<T>",
                "  f inner: T",
                "T Pair",
                "T Unit",
                "I Wrap<T>",
                "  C START",
                "  f get(&self) -> &T",
                "    f helper(n: usize) -> usize",
                "I Shape",
                "  T Output",
                "  C SIDES",
                "  f area(&self) -> f64",
                "I Shape for Unit",
                "  T Output",
                "  C SIDES",
                "  f area(&self) -> f64",
                "E Event",
                "  E Quit",
                "  E Key",
                "  E Move",
                "    f x: i32",
                "    f y: i32",
                "  E Code",
                "T Bits",
                "  f int: u32",
                "# inner",
                "  f inside() -> u32",
                "  # deeper",
                "    f bottom()",
                "f free(a: u32) -> u32",
                "  f nested(n: u32) -> u32",
            ]
        );
    }

    /// The other readers of the same list: Goto finds what the tool shows
    /// and the macro besides (Fleet's Goto found `square`, `helper`,
    /// `abs`, `errno`, the trait's `Output`, fields and variants; seen in
    /// Smart Mode); the declarations' readers keep the list they had.
    #[test]
    fn rust_readers_keep_their_own_lists() {
        let symbols = SyntaxTree::parse(Language::Rust, RUST)
            .unwrap()
            .symbols(RUST);
        let tool = outline(&symbols);
        let goto = searched(&symbols);
        let only_goto: Vec<&str> = goto
            .iter()
            .filter(|s| !s.shows.tool)
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(only_goto, ["square"]);
        assert_eq!(goto.len(), tool.len() + 1);
        assert_eq!(
            view_names(&declared(&symbols)),
            [
                "LIMIT",
                "COUNT",
                "Id",
                "square",
                "Wrap",
                "inner",
                "Pair",
                "Unit",
                "impl Wrap<T>",
                "START",
                "get",
                "Shape",
                "SIDES",
                "area",
                "impl Shape for Unit",
                "Output",
                "SIDES",
                "area",
                "Event",
                "Quit",
                "Key",
                "Move",
                "Code",
                "Bits",
                "int",
                "inner",
                "inside",
                "deeper",
                "bottom",
                "free",
            ]
        );
        // A view's depths are its own: `helper` is under `get` in the tool
        // and gone from the declarations.
        let helper = tool.iter().find(|s| s.name == "helper").unwrap();
        assert_eq!(helper.depth, 2);
        assert_eq!(helper.shows, Shows::FOUND);
    }

    /// Fleet's crumb for a caret in the fixture (seen, Preview and Smart
    /// Mode alike): one name, the innermost symbol's.
    #[test]
    fn rust_crumbs_are_the_innermost_symbol_alone() {
        let at = |needle: &str, past: usize| crumb(Language::Rust, RUST, needle, past);
        let name = |s: &str| Some(s.to_string());
        // A free fn, a nested fn, and the fn again past the nested one.
        assert_eq!(at("let closure", 2), name("free"));
        assert_eq!(at("n * 2", 1), name("nested"));
        assert_eq!(at("closure(a)", 2), name("free"));
        // A method in an inherent impl and one in a trait's impl: the
        // method, never the impl.
        assert_eq!(at("&self.inner", 2), name("get"));
        assert_eq!(at("n + 1", 1), name("helper"));
        assert_eq!(at("0.0", 1), name("area"));
        assert_eq!(at("const START", 3), name("START"));
        // In an impl outside its members (its head, a blank line): none.
        assert_eq!(at("impl<T> Wrap<T>", 2), None);
        assert_eq!(at("const START: usize = 0;\n", 24), None);
        assert_eq!(at("impl Shape for Unit", 8), None);
        // A trait, a struct, an enum and a mod do show between members.
        assert_eq!(at("trait Shape", 2), name("Shape"));
        assert_eq!(at("const SIDES: u32;\n", 18), name("Shape"));
        assert_eq!(at("type Output;", 6), name("Output"));
        // A field in its name, the struct after the field's comma.
        assert_eq!(at("inner: T", 2), name("inner"));
        assert_eq!(at("inner: T,", 9), name("Wrap"));
        assert_eq!(at("Key(char)", 1), name("Key"));
        assert_eq!(at("x: i32, y", 0), name("x"));
        assert_eq!(at("Code = 7,", 9), name("Event"));
        // A mod's item, and the mod itself.
        assert_eq!(at("        1\n", 9), name("inside"));
        assert_eq!(at("pub fn bottom", 8), name("bottom"));
        assert_eq!(at("pub mod deeper", 5), name("deeper"));
        assert_eq!(at("mod inner", 1), name("inner"));
        // An `extern` block's item, not the block; no macro; no `use`.
        assert_eq!(at("fn abs", 4), name("abs"));
        assert_eq!(at("extern \"C\"", 3), None);
        assert_eq!(at("$x * $x", 2), None);
        assert_eq!(at("macro_rules!", 3), None);
        assert_eq!(at("use std", 2), None);
        // The blank line between two items.
        assert_eq!(at("struct Unit;\n", 13), None);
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

    /// Fleet's badges per kind (seen on Rust, TypeScript, TSX, TOML, JSON
    /// and Markdown files).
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
        assert_eq!(b(SymbolKind::Variable), (Disc, Some("v"), Yellow));
        assert_eq!(b(SymbolKind::Tag), (Glyph, Some("<>"), Green));
        assert_eq!(b(SymbolKind::Object), (Glyph, Some("{}"), Blue));
        assert_eq!(b(SymbolKind::Array), (Glyph, Some("[ ]"), Green));
    }

    const JSON: &str = "{\n  \"name\": \"x\",\n  \"nothing\": null,\n  \"nested\": {\n    \"inner\": 1,\n    \"deep\": { \"deeper\": { \"deepest\": 1 } },\n    \"list\": [1, 2]\n  },\n  \"items\": [\n    { \"id\": 1, \"tags\": [\"a\"] },\n    \"plain\",\n    [3, 4]\n  ],\n  \"empty\": {},\n  \"none\": []\n}\n";

    /// Fleet's rows for a JSON file (seen): the root as `object`, keys in
    /// their quotes, `{}` and `[ ]` for a key holding an object or an
    /// array, an array's objects and arrays as `object` and `array`, its
    /// other elements nowhere; no limit to the depth.
    #[test]
    fn json_rows_are_fleets() {
        assert_eq!(
            tool_rows(Language::Json, JSON),
            [
                "{} object",
                "  p \"name\"",
                "  p \"nothing\"",
                "  {} \"nested\"",
                "    p \"inner\"",
                "    {} \"deep\"",
                "      {} \"deeper\"",
                "        p \"deepest\"",
                "    [ ] \"list\"",
                "  [ ] \"items\"",
                "    {} object",
                "      p \"id\"",
                "      [ ] \"tags\"",
                "    [ ] array",
                "  {} \"empty\"",
                "  [ ] \"none\"",
            ]
        );
        let symbols = SyntaxTree::parse(Language::Json, JSON)
            .unwrap()
            .symbols(JSON);
        // Goto searches the keys by their bare names, the ones it had:
        // three deep, none inside an array under a key.
        let goto = searched(&symbols);
        assert_eq!(
            view_names(&goto),
            [
                "name", "nothing", "nested", "inner", "deep", "deeper", "list", "items", "empty",
                "none"
            ]
        );
        let depths: Vec<usize> = goto.iter().map(|s| s.depth).collect();
        assert_eq!(depths, [0, 0, 0, 1, 1, 2, 1, 0, 0, 0]);
        // The crumb: a key in its quotes, an object without one by the
        // first line of its text (seen: `{` for the root).
        let at = |needle: &str, past: usize| crumb(Language::Json, JSON, needle, past);
        assert_eq!(at("{", 0).as_deref(), Some("{"));
        assert_eq!(at("\"name\"", 3).as_deref(), Some("\"name\""));
        assert_eq!(at("\"deepest\": 1", 12).as_deref(), Some("\"deepest\""));
        assert_eq!(
            at("{ \"id\"", 1).as_deref(),
            Some("{ \"id\": 1, \"tags\": [\"a\"] }")
        );
        assert_eq!(at("[3, 4]", 2).as_deref(), Some("[3, 4]"));
    }

    /// Fleet's rows for a TOML file (seen): the `[tables]` by their whole
    /// names in one flat list; no `[[array]]` table and no key. Goto keeps
    /// them all.
    #[test]
    fn toml_rows_are_fleets_tables() {
        let text = "top = 1\n[package]\nname = \"x\"\n\n[profile.release]\nlto = true\n\n[[bin]]\npath = \"a\"\n";
        assert_eq!(
            tool_rows(Language::Toml, text),
            ["T package", "T profile.release"]
        );
        let got = names(Language::Toml, text);
        assert_eq!(got[0], ("top".into(), SymbolKind::Key, 0));
        assert_eq!(got[1], ("package".into(), SymbolKind::Table, 0));
        assert_eq!(got[2], ("name".into(), SymbolKind::Key, 1));
        assert_eq!(got[5].0, "bin");
        let symbols = SyntaxTree::parse(Language::Toml, text)
            .unwrap()
            .symbols(text);
        assert_eq!(searched(&symbols).len(), symbols.len());
        assert_eq!(declared(&symbols).len(), symbols.len());
        // The crumb is the table's with the caret in one of its keys, and
        // none in a key of no table or in an array table (seen).
        let at = |needle: &str, past: usize| crumb(Language::Toml, text, needle, past);
        assert_eq!(at("name = ", 2).as_deref(), Some("package"));
        assert_eq!(at("[profile", 3).as_deref(), Some("profile.release"));
        assert_eq!(at("top", 1), None);
        assert_eq!(at("path", 1), None);
    }

    /// Fleet's rows for a Markdown file (seen): each heading with its
    /// `#`s, a setext heading given one or two, closing `#`s dropped; the
    /// crumb is the heading's line as written, in the heading only.
    #[test]
    fn markdown_rows_keep_their_hashes() {
        let text = "# Title\n\ntext\n\n## Part ##\n\nSetext top\n==========\n\nSetext second\n-------------\n\n### `code` and *emphasis*\n";
        assert_eq!(
            tool_rows(Language::Markdown, text),
            [
                "α # Title",
                "α ## Part",
                "α # Setext top",
                "α ## Setext second",
                "α ### `code` and *emphasis*",
            ]
        );
        // The names Goto searches have no `#`; its list nests by level.
        let got = names(Language::Markdown, text);
        assert_eq!(got[0], ("Title".into(), SymbolKind::Heading, 0));
        assert_eq!(got[1], ("Part".into(), SymbolKind::Heading, 1));
        assert_eq!(got[3], ("Setext second".into(), SymbolKind::Heading, 1));
        let symbols = SyntaxTree::parse(Language::Markdown, text)
            .unwrap()
            .symbols(text);
        assert_eq!(&text[symbols[1].range.clone()], "Part");
        assert_eq!(searched(&symbols)[4].depth, 2);
        let at = |needle: &str, past: usize| crumb(Language::Markdown, text, needle, past);
        assert_eq!(at("# Title", 3).as_deref(), Some("# Title"));
        assert_eq!(at("## Part", 4).as_deref(), Some("## Part ##"));
        assert_eq!(at("Setext top", 2).as_deref(), Some("Setext top"));
        assert_eq!(at("=====", 2).as_deref(), Some("Setext top"));
        // Under a heading, in the text: none.
        assert_eq!(at("text", 2), None);
    }

    /// A view leaves symbols out and moves their members up.
    #[test]
    fn a_view_gives_each_symbol_its_depth_among_the_kept() {
        let text = "export const run = () => { function inner() {} };\n";
        let symbols = SyntaxTree::parse(Language::TypeScript, text)
            .unwrap()
            .symbols(text);
        let tool = outline(&symbols);
        let tool: Vec<(&str, usize)> = tool
            .iter()
            .map(|s| (s.signature.as_str(), s.depth))
            .collect();
        assert_eq!(tool, [("run", 0), ("run()", 1), ("inner()", 2)]);
        // Goto has the function by the variable's name, once.
        let goto = searched(&symbols);
        let goto: Vec<(&str, SymbolKind, usize)> = goto
            .iter()
            .map(|s| (s.name.as_str(), s.kind, s.depth))
            .collect();
        assert_eq!(
            goto,
            [
                ("run", SymbolKind::Function, 0),
                ("inner", SymbolKind::Function, 1)
            ]
        );
        assert_eq!(view_names(&declared(&symbols)), ["run"]);
    }

    #[cfg(feature = "sql")]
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
    #[cfg(feature = "sql")]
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

    /// The 1-based line:column a symbol move lands on, from `from` (also
    /// 1-based), `steps` times down (or up), as the keyboard probe wrote
    /// Fleet's.
    fn symbol_walk(
        language: Language,
        text: &str,
        from: (usize, usize),
        forward: bool,
    ) -> Vec<(usize, usize)> {
        let symbols = SyntaxTree::parse(language, text).unwrap().symbols(text);
        let stops = caret_stops(&outline(&symbols), |b| text.as_bytes().get(b).copied());
        let line_starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let to_byte = |(l, c): (usize, usize)| line_starts[l - 1] + c - 1;
        let to_point = |b: usize| {
            let l = line_starts.iter().rposition(|&s| s <= b).unwrap();
            (l + 1, b - line_starts[l] + 1)
        };
        let mut at = to_byte(from);
        let mut out = Vec::new();
        while let Some(next) = step_stop(&stops, at, forward) {
            out.push(to_point(next));
            at = next;
        }
        out
    }

    /// The fixture's files (`tools/fleet-probe/make-fixture.py`).
    const FIXTURE_RS: &str = "//! Fixture: one of each syntax element the highlighter maps.\n\nuse std::collections::HashMap;\n\n/// A small record.\n#[derive(Debug, Clone, PartialEq)]\npub struct Record {\n    pub id: u32,\n    pub name: String,\n    pub tags: Vec<&'static str>,\n}\n\nimpl Record {\n    pub fn new(id: u32, name: &str) -> Self {\n        Record { id, name: name.to_string(), tags: vec![\"alpha\", \"beta\"] }\n    }\n\n    fn score(&self) -> f64 {\n        let base = self.id as f64 * 1.5; // a comment after code\n        if self.name.is_empty() { 0.0 } else { base + 0x1F as f64 }\n    }\n}\n\nfn main() {\n    let mut index: HashMap<u32, Record> = HashMap::new();\n    for i in 0..10 {\n        index.insert(i, Record::new(i, &format!(\"record-{i}\")));\n    }\n    let total: f64 = index.values().map(Record::score).sum();\n    println!(\"total = {total:.2}, count = {}\", index.len());\n}\n";
    const FIXTURE_JSON: &str = "{\n  \"name\": \"fixture\",\n  \"version\": 3,\n  \"enabled\": true,\n  \"ratio\": 0.75,\n  \"tags\": [\"alpha\", \"beta\", null],\n  \"nested\": {\n    \"depth\": 2,\n    \"items\": [{\"id\": 1}, {\"id\": 2}]\n  }\n}\n";
    const FIXTURE_MD: &str = "# Fixture workspace\n\nA generated workspace that both editors open for a probe.\n\n## Contents\n\n- `src/` - Rust sources\n\n```rust\nfn main() { println!(\"fenced\"); }\n```\n";

    #[test]
    fn symbol_moves_stop_where_fleets_do_in_rust() {
        let down = [
            (7, 12),
            (8, 9),
            (9, 9),
            (10, 9),
            (13, 1),
            (14, 12),
            (18, 8),
            (24, 4),
        ];
        assert_eq!(symbol_walk(Language::Rust, FIXTURE_RS, (1, 1), true), down);
        // From 20:1 up to 18:8, down to 24:4; from the end up to 24:4.
        assert_eq!(
            symbol_walk(Language::Rust, FIXTURE_RS, (20, 1), false)[0],
            (18, 8)
        );
        assert_eq!(
            symbol_walk(Language::Rust, FIXTURE_RS, (20, 1), true),
            [(24, 4)]
        );
        assert_eq!(
            symbol_walk(Language::Rust, FIXTURE_RS, (32, 1), false)[0],
            (24, 4)
        );
    }

    #[test]
    fn symbol_moves_stop_at_json_keys_and_their_values() {
        assert_eq!(
            symbol_walk(Language::Json, FIXTURE_JSON, (1, 1), true),
            [
                (2, 3),
                (3, 3),
                (4, 3),
                (5, 3),
                (6, 3),
                (6, 11),
                (7, 3),
                (7, 13),
                (8, 5),
                (9, 5),
                (9, 14)
            ]
        );
    }

    #[test]
    fn symbol_moves_stop_at_markdown_headings() {
        assert_eq!(
            symbol_walk(Language::Markdown, FIXTURE_MD, (1, 1), true),
            [(5, 1)]
        );
        assert_eq!(
            symbol_walk(Language::Markdown, FIXTURE_MD, (5, 1), false),
            [(1, 1)]
        );
    }
}
