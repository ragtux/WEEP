use crate::symbols::{symbol, Symbol, SymbolKind};
use tree_sitter::Node;

#[derive(Clone, Copy, Default)]
struct Place<'a> {
    depth: usize,
    name: Option<&'a str>,
    members: bool,
}

pub(crate) fn walk(root: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    visit(root, text, Place::default(), out, 128);
}

fn visit<'t>(node: Node<'_>, text: &'t str, place: Place<'t>, out: &mut Vec<Symbol>, limit: usize) {
    let kind = match node.kind() {
        "struct_specifier" | "union_specifier" => SymbolKind::Struct,
        "class_specifier" => SymbolKind::Class,
        "enum_specifier" => SymbolKind::Enum,
        "namespace_definition" => SymbolKind::Module,
        "enumerator" => SymbolKind::Variant,
        "alias_declaration" => SymbolKind::Type,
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
                let Some((name, parameters)) = declarator(declaration) else {
                    continue;
                };
                let kind = match node.kind() {
                    "type_definition" => SymbolKind::Type,
                    _ if parameters.is_some() && place.members => SymbolKind::Method,
                    _ if parameters.is_some() => SymbolKind::Function,
                    "field_declaration" => SymbolKind::Field,
                    _ => continue,
                };
                let item = if node.kind() == "function_definition" || anonymous_body.is_some() {
                    node
                } else {
                    declaration
                };
                add(name, parameters, kind, item, text, place, out);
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
            add(name, None, kind, node, text, place, out);
            place.inside(name, body, text)
        } else {
            place
        };
        visit(body, text, place, out, limit);
    } else if matches!(kind, SymbolKind::Type | SymbolKind::Variant) {
        if let Some(name) = node.child_by_field_name("name") {
            add(name, None, kind, node, text, place, out);
        }
    }
}

impl<'a> Place<'a> {
    fn inside(self, name: Node<'_>, body: Node<'_>, text: &'a str) -> Self {
        Self {
            depth: self.depth + 1,
            name: text.get(name.byte_range()),
            members: body.kind() == "field_declaration_list",
        }
    }
}

fn declarator(mut node: Node<'_>) -> Option<(Node<'_>, Option<Node<'_>>)> {
    let mut parameters = None;
    loop {
        node = match node.kind() {
            "identifier" | "field_identifier" | "type_identifier" | "destructor_name"
            | "operator_name" => return Some((node, parameters)),
            "qualified_identifier" | "template_function" | "template_method" => {
                node.child_by_field_name("name")?
            }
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
    name: Node<'_>,
    parameters: Option<Node<'_>>,
    kind: SymbolKind,
    item: Node<'_>,
    text: &str,
    place: Place<'_>,
    out: &mut Vec<Symbol>,
) {
    let Some(label) = text.get(name.byte_range()).filter(|name| !name.is_empty()) else {
        return;
    };
    let signature = parameters
        .and_then(|p| text.get(p.byte_range()))
        .map(|params| {
            let params = params.split_whitespace().collect::<Vec<_>>().join(" ");
            format!("{label}{params}")
        });
    out.push(symbol(
        name,
        label.to_owned(),
        signature,
        kind,
        item,
        place.depth,
        place.name,
    ));
}
