//! C's and C++'s symbols: types, functions, methods (operators and
//! conversion operators among them), fields, enumerators, namespaces,
//! aliases, the variables and constants of a file or a namespace, and
//! macros.
//!
//! A member defined outside its class (`void Shape::draw() {}`) is a
//! method named `draw` whose container is the qualifier as written and
//! whose signature carries it (`Shape::draw()`). Where the class is
//! declared in the same file the outline shows the definition under the
//! class without the qualifier (`crate::symbols::outline`), and the
//! class's own declaration of it is in no reader's list: a member is one
//! row, and Goto lands on its definition.

use crate::symbols::{homes, unqualified, Crumb, Shows, Symbol, SymbolKind};
use std::ops::Range;
use tree_sitter::Node;

#[derive(Clone, Copy, Default)]
struct Place<'a> {
    depth: usize,
    name: Option<&'a str>,
    members: bool,
}

pub(crate) fn walk(root: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    let first = out.len();
    visit(root, text, Place::default(), out, 128);
    settle(&mut out[first..]);
}

/// What a qualified definition turned out to be once the whole file is
/// read: a function of a namespace the file declares, or a member whose
/// declaration in its class's body gives way to it.
fn settle(symbols: &mut [Symbol]) {
    let homes = homes(symbols);
    for ix in 0..symbols.len() {
        let Some(home) = homes[ix] else { continue };
        if symbols[home].kind == SymbolKind::Module {
            symbols[ix].kind = SymbolKind::Function;
            continue;
        }
        let shown = unqualified(&symbols[ix]).to_string();
        let inside = symbols[home].depth + 1;
        let declared: Vec<usize> = (home + 1..symbols.len())
            .take_while(|&m| symbols[m].depth >= inside)
            .filter(|&m| {
                let s = &symbols[m];
                s.depth == inside
                    && s.kind == SymbolKind::Method
                    && s.name == symbols[ix].name
                    && s.shows.goto
            })
            .collect();
        // The same parameters as written, else as many of them (a
        // declaration may leave their names out), else the one there is.
        let count = |s: &str| (s.matches(',').count(), s.ends_with("()"));
        let twin = declared
            .iter()
            .copied()
            .find(|&m| symbols[m].signature == shown)
            .or_else(|| {
                declared
                    .iter()
                    .copied()
                    .find(|&m| count(&symbols[m].signature) == count(&shown))
            })
            .or_else(|| (declared.len() == 1).then(|| declared[0]));
        if let Some(twin) = twin {
            symbols[twin].shows = Shows::NONE;
            symbols[twin].crumb = Crumb::Skip;
        }
    }
}

fn visit<'t>(node: Node<'_>, text: &'t str, place: Place<'t>, out: &mut Vec<Symbol>, limit: usize) {
    let kind = match node.kind() {
        "struct_specifier" | "union_specifier" => SymbolKind::Struct,
        "class_specifier" => SymbolKind::Class,
        "enum_specifier" => SymbolKind::Enum,
        "namespace_definition" => SymbolKind::Module,
        "enumerator" => SymbolKind::Variant,
        "alias_declaration" => SymbolKind::Type,
        "preproc_def" | "preproc_function_def" => {
            let Some(name) = node.child_by_field_name("name") else {
                return;
            };
            let named = |n: Node<'_>| text.get(n.byte_range());
            // An include guard's own name is no macro to list.
            let guard = node.kind() == "preproc_def"
                && node.child_by_field_name("value").is_none()
                && node.parent().is_some_and(|p| {
                    p.kind() == "preproc_ifdef"
                        && p.child_by_field_name("name").map(named) == Some(named(name))
                });
            if !guard {
                let named = Named {
                    range: name.byte_range(),
                    parameters: node.child_by_field_name("parameters"),
                    qualifier: None,
                };
                add(named, SymbolKind::Macro, node, text, place, out);
            }
            return;
        }
        "function_definition" | "declaration" | "field_declaration" | "type_definition" => {
            let mut anonymous_body = None;
            if let Some(ty) = node.child_by_field_name("type").filter(|ty| {
                matches!(
                    ty.kind(),
                    "struct_specifier" | "union_specifier" | "class_specifier" | "enum_specifier"
                )
            }) {
                if node.kind() == "type_definition" && ty.child_by_field_name("name").is_none() {
                    anonymous_body = ty.child_by_field_name("body");
                } else {
                    visit(ty, text, place, out, limit);
                }
            }
            let mut cursor = node.walk();
            for declaration in node.children_by_field_name("declarator", &mut cursor) {
                let Some(named) = declarator(declaration, text) else {
                    continue;
                };
                let function = named.parameters.is_some();
                let kind = match node.kind() {
                    "type_definition" => SymbolKind::Type,
                    // Qualified: a member defined outside its class, or a
                    // namespace's function (`settle` tells them apart
                    // where the file declares the namespace).
                    _ if function && (place.members || named.qualifier.is_some()) => {
                        SymbolKind::Method
                    }
                    _ if function => SymbolKind::Function,
                    "field_declaration" => SymbolKind::Field,
                    // A variable of the file or of a namespace: a class's
                    // body holds its own as fields, and a function's body
                    // is not walked. A qualified one is a static member's
                    // definition, the class's field already.
                    "declaration" if !place.members && named.qualifier.is_none() => {
                        if constant(node, text) {
                            SymbolKind::Constant
                        } else {
                            SymbolKind::Variable
                        }
                    }
                    _ => continue,
                };
                let item = if node.kind() == "function_definition" || anonymous_body.is_some() {
                    node
                } else {
                    declaration
                };
                let name = named.range.clone();
                add(named, kind, item, text, place, out);
                if let Some(body) = anonymous_body.take() {
                    visit(body, text, place.inside(name, body, text), out, limit);
                }
            }
            return;
        }
        "translation_unit"
        | "declaration_list"
        | "field_declaration_list"
        | "enumerator_list"
        | "template_declaration"
        | "linkage_specification"
        | "preproc_if"
        | "preproc_ifdef"
        | "preproc_elif"
        | "preproc_elifdef"
        | "preproc_else" => {
            if limit > 0 {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    visit(child, text, place, out, limit - 1);
                }
            }
            return;
        }
        _ => return,
    };
    if let Some(body) = node.child_by_field_name("body") {
        let place = if let Some(name) = node.child_by_field_name("name") {
            add(Named::plain(name), kind, node, text, place, out);
            place.inside(name.byte_range(), body, text)
        } else {
            place
        };
        visit(body, text, place, out, limit);
    } else if matches!(kind, SymbolKind::Type | SymbolKind::Variant) {
        if let Some(name) = node.child_by_field_name("name") {
            add(Named::plain(name), kind, node, text, place, out);
        }
    }
}

impl<'a> Place<'a> {
    fn inside(self, name: Range<usize>, body: Node<'_>, text: &'a str) -> Self {
        Self {
            depth: self.depth + 1,
            name: text.get(name),
            members: body.kind() == "field_declaration_list",
        }
    }
}

/// Whether a declaration is of a constant: `const` or `constexpr` among
/// its own qualifiers.
fn constant(declaration: Node<'_>, text: &str) -> bool {
    let mut cursor = declaration.walk();
    let found = declaration.children(&mut cursor).any(|child| {
        child.kind() == "type_qualifier"
            && matches!(text.get(child.byte_range()), Some("const" | "constexpr"))
    });
    found
}

/// What a declarator names.
struct Named<'n> {
    /// The name's bytes: an identifier, `~Shape`, `operator+`, or a
    /// conversion operator's `operator bool`.
    range: Range<usize>,
    /// A function's parameter list.
    parameters: Option<Node<'n>>,
    /// `ns::Shape` of `ns::Shape::area`, without white space.
    qualifier: Option<String>,
}

impl<'n> Named<'n> {
    fn plain(name: Node<'n>) -> Self {
        Named {
            range: name.byte_range(),
            parameters: None,
            qualifier: None,
        }
    }
}

fn declarator<'n>(mut node: Node<'n>, text: &str) -> Option<Named<'n>> {
    let mut parameters = None;
    // Where the outermost qualified name starts.
    let mut qualified: Option<usize> = None;
    let qualifier = |qualified: Option<usize>, name: usize| {
        let written: String = text.get(qualified?..name)?.split_whitespace().collect();
        let written = written.strip_suffix("::")?.trim_start_matches("::");
        (!written.is_empty()).then(|| written.to_string())
    };
    loop {
        node = match node.kind() {
            "identifier" | "field_identifier" | "type_identifier" | "destructor_name"
            | "operator_name" => {
                return Some(Named {
                    range: node.byte_range(),
                    parameters,
                    qualifier: qualifier(qualified, node.start_byte()),
                })
            }
            // `operator bool() const`: the name ends with the type.
            "operator_cast" => {
                let ty = node.child_by_field_name("type")?;
                let parameters = node
                    .child_by_field_name("declarator")
                    .and_then(|d| d.child_by_field_name("parameters"));
                return Some(Named {
                    range: node.start_byte()..ty.end_byte(),
                    parameters,
                    qualifier: qualifier(qualified, node.start_byte()),
                });
            }
            "qualified_identifier" => {
                qualified.get_or_insert(node.start_byte());
                node.child_by_field_name("name")?
            }
            "template_function" | "template_method" => node.child_by_field_name("name")?,
            "function_declarator" => {
                parameters = node.child_by_field_name("parameters");
                node.child_by_field_name("declarator")?
            }
            "pointer_declarator" | "array_declarator" => {
                parameters = None;
                node.child_by_field_name("declarator")?
            }
            "reference_declarator" => {
                parameters = None;
                node.named_child(0)?
            }
            "init_declarator" => node.child_by_field_name("declarator")?,
            "attributed_declarator" | "parenthesized_declarator" => node.named_child(0)?,
            _ => return None,
        };
    }
}

fn add(
    named: Named<'_>,
    kind: SymbolKind,
    item: Node<'_>,
    text: &str,
    place: Place<'_>,
    out: &mut Vec<Symbol>,
) {
    let squeeze = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some(label) = text
        .get(named.range.clone())
        .map(squeeze)
        .filter(|name| !name.is_empty())
    else {
        return;
    };
    let mut signature = label.clone();
    if let Some(parameters) = named.parameters.and_then(|p| text.get(p.byte_range())) {
        signature.push_str(&squeeze(parameters));
    }
    if let Some(qualifier) = &named.qualifier {
        signature = format!("{qualifier}::{signature}");
    }
    out.push(Symbol {
        name: label,
        signature,
        kind,
        range: named.range,
        row: item.start_position().row,
        start: item.start_byte(),
        end: item.end_byte(),
        depth: place.depth,
        container: named.qualifier.or_else(|| place.name.map(str::to_string)),
        shows: match kind {
            // Found by the tool and by Goto; no declaration to count
            // authors over, as Rust's `macro_rules!` is none.
            SymbolKind::Macro => Shows::FOUND,
            _ => Shows::ALL,
        },
        crumb: Crumb::Name,
    });
}
