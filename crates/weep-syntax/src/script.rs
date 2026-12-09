//! JavaScript's and TypeScript's symbols (JSX and TSX with them), as Fleet
//! 1.48's Symbols tool lists them without a server (seen on fixtures of
//! every construct below, `docs/fleet-probe.md`, "The Symbols tool against
//! Fleet's, per language"):
//!
//! - Functions with their parameters and no return type (`area()`,
//!   `plain(a: string, b?: number)`); classes with fields (the name alone),
//!   methods, accessors and the constructor; interfaces with properties and
//!   methods by name alone; enums with their members; namespaces and
//!   `declare module` with what they hold; type aliases.
//! - A variable is a row (`v`) when it is exported, stands in a namespace
//!   or holds an object literal; its function or class is a row under it,
//!   an object's properties are rows under it (`p`), their own objects
//!   and functions under them. A variable that is no row still gives its
//!   function or class as a row by its name (`const triple = function ()
//!   {}` is `triple(n)`), and is otherwise left to Goto (a top-level one)
//!   or to the crumb alone (a local one).
//! - Inside a function's body: the functions, classes and JSX elements
//!   found there, nested as they stand; a function with no name is
//!   `function()`; `this.x = ...` is a field `x` of the method.
//!
//! What the other readers get is each symbol's [`Shows`]; the crumbs'
//! rule is in [`Crumb`].

use crate::symbols::{Crumb, Shows, Symbol, SymbolKind};
use std::ops::Range;
use tree_sitter::Node;

/// How deep the walk follows a tree (a minified file's one expression can
/// nest without end).
const DEEPEST: usize = 1500;

/// Where a statement stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// Directly in the file.
    Top,
    /// Directly in a namespace's or a `declare module`'s body.
    Namespace,
    /// Anywhere else: a function's body, a block, an expression.
    Body,
}

impl Scope {
    /// Who shows a named declaration standing here.
    fn shows(self) -> Shows {
        match self {
            Scope::Top | Scope::Namespace => Shows::ALL,
            Scope::Body => Shows::FOUND,
        }
    }
}

/// A row's place: its depth and the name of what holds it.
#[derive(Clone, Copy)]
struct Place<'a> {
    depth: usize,
    container: Option<&'a str>,
}

impl<'a> Place<'a> {
    fn inside(self, name: &'a str) -> Place<'a> {
        Place {
            depth: self.depth + 1,
            container: Some(name),
        }
    }
}

fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_function(kind: &str) -> bool {
    matches!(
        kind,
        "arrow_function" | "function_expression" | "generator_function"
    )
}

struct Walk<'t> {
    text: &'t str,
    out: Vec<Symbol>,
    level: usize,
}

/// The symbols of a JavaScript or TypeScript file's tree.
pub(crate) fn walk(root: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    let mut walk = Walk {
        text,
        out: Vec::new(),
        level: 0,
    };
    let place = Place {
        depth: 0,
        container: None,
    };
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        walk.visit(child, place, Scope::Top, None);
    }
    out.append(&mut walk.out);
}

impl<'t> Walk<'t> {
    fn text(&self, node: Node<'_>) -> &'t str {
        self.text.get(node.byte_range()).unwrap_or("")
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        name: &str,
        signature: String,
        kind: SymbolKind,
        range: Range<usize>,
        item: Node<'_>,
        place: Place<'_>,
        shows: Shows,
        crumb: Crumb,
    ) {
        if name.is_empty() {
            return;
        }
        self.out.push(Symbol {
            name: name.to_string(),
            signature,
            kind,
            range,
            row: item.start_position().row,
            start: item.start_byte(),
            end: item.end_byte(),
            depth: place.depth,
            container: place.container.map(str::to_string),
            shows,
            crumb,
        });
    }

    /// `(a: number, b)` of a function, `(x)` of `x => x`.
    fn parameters(&self, function: Node<'_>) -> String {
        if let Some(list) = function.child_by_field_name("parameters") {
            return squeeze(self.text(list));
        }
        match function.child_by_field_name("parameter") {
            Some(one) => format!("({})", squeeze(self.text(one))),
            None => "()".into(),
        }
    }

    /// Everything under `node`, wherever it stands.
    fn deep(&mut self, node: Node<'_>, place: Place<'_>) {
        if self.level >= DEEPEST {
            return;
        }
        self.level += 1;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.visit(child, place, Scope::Body, None);
        }
        self.level -= 1;
    }

    /// One node: a declaration's rows, or what is found under it.
    /// `export` is the `export` statement the node is the declaration of.
    fn visit(&mut self, node: Node<'_>, place: Place<'_>, scope: Scope, export: Option<Node<'_>>) {
        let kind = node.kind();
        // A declaration's extent takes its `export` in (the crumb shows
        // with the caret in the word; seen).
        let item = export.unwrap_or(node);
        match kind {
            "export_statement" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.visit(child, place, scope, Some(node));
                }
            }
            // A statement that is all one expression stands where its
            // expression does (`namespace A {}` without `export` is one).
            "ambient_declaration" | "expression_statement" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.visit(child, place, scope, export);
                }
            }
            "function_declaration" | "generator_function_declaration" | "function_signature" => {
                let Some(name) = node.child_by_field_name("name") else {
                    return;
                };
                let name_text = self.text(name);
                let signature = format!("{name_text}{}", self.parameters(node));
                self.push(
                    name_text,
                    signature,
                    SymbolKind::Function,
                    name.byte_range(),
                    item,
                    place,
                    scope.shows(),
                    Crumb::Name,
                );
                if let Some(body) = node.child_by_field_name("body") {
                    self.deep(body, place.inside(name_text));
                }
            }
            "class_declaration" | "abstract_class_declaration" => {
                if let Some(name) = node.child_by_field_name("name") {
                    let name_text = self.text(name);
                    self.class(
                        node,
                        name_text,
                        name.byte_range(),
                        item,
                        place,
                        scope.shows(),
                    );
                }
            }
            "class" => {
                let (name_text, range) = match node.child_by_field_name("name") {
                    Some(name) => (self.text(name), name.byte_range()),
                    None => ("class", node.start_byte()..node.start_byte() + 5),
                };
                self.class(node, name_text, range, node, place, Shows::TOOL);
            }
            "interface_declaration" => {
                let Some(name) = node.child_by_field_name("name") else {
                    return;
                };
                let name_text = self.text(name);
                self.push(
                    name_text,
                    name_text.to_string(),
                    SymbolKind::Trait,
                    name.byte_range(),
                    item,
                    place,
                    scope.shows(),
                    Crumb::Name,
                );
                if let Some(body) = node.child_by_field_name("body") {
                    self.interface_members(body, place.inside(name_text), scope.shows());
                }
            }
            "enum_declaration" => {
                let Some(name) = node.child_by_field_name("name") else {
                    return;
                };
                let name_text = self.text(name);
                self.push(
                    name_text,
                    name_text.to_string(),
                    SymbolKind::Enum,
                    name.byte_range(),
                    item,
                    place,
                    scope.shows(),
                    Crumb::Name,
                );
                let Some(body) = node.child_by_field_name("body") else {
                    return;
                };
                let inside = place.inside(name_text);
                let mut cursor = body.walk();
                for member in body.named_children(&mut cursor) {
                    let member_name = match member.kind() {
                        "enum_assignment" => member.child_by_field_name("name"),
                        "property_identifier" | "string" => Some(member),
                        _ => None,
                    };
                    if let Some(member_name) = member_name {
                        let text = self.text(member_name);
                        self.push(
                            text,
                            text.to_string(),
                            SymbolKind::Field,
                            member_name.byte_range(),
                            member,
                            inside,
                            Shows::FOUND,
                            Crumb::Name,
                        );
                    }
                }
            }
            "type_alias_declaration" => {
                if let Some(name) = node.child_by_field_name("name") {
                    let name_text = self.text(name);
                    self.push(
                        name_text,
                        name_text.to_string(),
                        SymbolKind::Type,
                        name.byte_range(),
                        item,
                        place,
                        scope.shows(),
                        Crumb::Name,
                    );
                }
            }
            "internal_module" | "module" => {
                let Some(name) = node.child_by_field_name("name") else {
                    return;
                };
                // A `declare module "x"` keeps its quotes (seen).
                let name_text = self.text(name);
                self.push(
                    name_text,
                    name_text.to_string(),
                    SymbolKind::Module,
                    name.byte_range(),
                    item,
                    place,
                    scope.shows(),
                    Crumb::Name,
                );
                if let Some(body) = node.child_by_field_name("body") {
                    let inside = place.inside(name_text);
                    let within = match scope {
                        Scope::Body => Scope::Body,
                        _ => Scope::Namespace,
                    };
                    let mut cursor = body.walk();
                    for child in body.named_children(&mut cursor) {
                        self.visit(child, inside, within, None);
                    }
                }
            }
            "lexical_declaration" | "variable_declaration" => {
                let mut cursor = node.walk();
                for declarator in node.named_children(&mut cursor) {
                    if declarator.kind() == "variable_declarator" {
                        self.declarator(declarator, place, scope, export.is_some());
                    }
                }
            }
            "jsx_element" | "jsx_self_closing_element" => {
                let tag = match kind {
                    "jsx_element" => node.child_by_field_name("open_tag"),
                    _ => Some(node),
                };
                let Some(name) = tag.and_then(|t| t.child_by_field_name("name")) else {
                    // A fragment: what it holds stands where it does.
                    self.deep(node, place);
                    return;
                };
                let name_text = self.text(name);
                self.push(
                    name_text,
                    name_text.to_string(),
                    SymbolKind::Tag,
                    name.byte_range(),
                    node,
                    place,
                    Shows::TOOL,
                    Crumb::Skip,
                );
                self.deep(node, place.inside(name_text));
            }
            "assignment_expression" => {
                // `this.x = ...` in a method is a field of it (seen).
                let property = node
                    .child_by_field_name("left")
                    .filter(|left| {
                        left.kind() == "member_expression"
                            && left
                                .child_by_field_name("object")
                                .is_some_and(|o| o.kind() == "this")
                    })
                    .and_then(|left| left.child_by_field_name("property"));
                let Some(property) = property else {
                    self.deep(node, place);
                    return;
                };
                let name_text = self.text(property);
                self.push(
                    name_text,
                    name_text.to_string(),
                    SymbolKind::Field,
                    property.byte_range(),
                    node,
                    place,
                    Shows::TOOL,
                    Crumb::Blank,
                );
                if let Some(right) = node.child_by_field_name("right") {
                    self.value(
                        right,
                        name_text,
                        property.byte_range(),
                        place.inside(name_text),
                    );
                }
            }
            "method_definition" => {
                // An object's method met outside a listed object.
                self.method(node, SymbolKind::Function, place, Shows::TOOL, true);
            }
            "call_expression" if crate::testcalls::test_call(node, self.text, None).is_some() => {
                self.test_call(node, place);
            }
            _ if is_function(kind) => self.function_value(node, None, place, Shows::TOOL),
            // No declaration stands in a type.
            "type_annotation" | "type_arguments" | "type_parameters" | "object_type" => {}
            _ => self.deep(node, place),
        }
    }

    /// A test call (`describe`, `it` and their kin, as
    /// [`crate::testcalls`] reads them): a row named by its callee and its
    /// title as written, `describe('x')`, with its callback's rows under
    /// it and no row for the callback itself (one more `function()` said
    /// nothing). WEEP's: Fleet 1.48's tool lists the callback as
    /// `function()`. A table's call (`it.each(rows)`) is left out of the
    /// name, its own functions standing beside the row.
    fn test_call(&mut self, node: Node<'_>, place: Place<'_>) {
        let (Some(function), Some(arguments)) = (
            node.child_by_field_name("function"),
            node.child_by_field_name("arguments"),
        ) else {
            return;
        };
        let Some(title) = arguments.named_child(0) else {
            return;
        };
        let callee = match function.kind() {
            "call_expression" => function.child_by_field_name("function").unwrap_or(function),
            _ => function,
        };
        let name = format!(
            "{}({})",
            squeeze(self.text(callee)),
            squeeze(self.text(title))
        );
        self.push(
            &name,
            name.clone(),
            SymbolKind::Function,
            callee.byte_range(),
            node,
            place,
            Shows::TOOL,
            Crumb::Blank,
        );
        self.deep(function, place);
        let inside = place.inside(&name);
        let mut cursor = arguments.walk();
        for argument in arguments.named_children(&mut cursor).skip(1) {
            if !is_function(argument.kind()) {
                self.visit(argument, place, Scope::Body, None);
                continue;
            }
            match argument.child_by_field_name("body") {
                Some(body) if body.kind() == "statement_block" => self.deep(body, inside),
                Some(body) => self.visit(body, inside, Scope::Body, None),
                None => {}
            }
        }
    }

    /// A class's row and its members' (`node` a declaration or a class
    /// expression).
    fn class(
        &mut self,
        node: Node<'_>,
        name: &str,
        range: Range<usize>,
        item: Node<'_>,
        place: Place<'_>,
        shows: Shows,
    ) {
        self.push(
            name,
            name.to_string(),
            SymbolKind::Class,
            range,
            item,
            place,
            shows,
            Crumb::Name,
        );
        let Some(body) = node.child_by_field_name("body") else {
            return;
        };
        let inside = place.inside(name);
        let mut cursor = body.walk();
        for member in body.named_children(&mut cursor) {
            match member.kind() {
                "method_definition" | "abstract_method_signature" | "method_signature" => {
                    self.method(member, SymbolKind::Method, inside, shows, true);
                }
                "public_field_definition" | "field_definition" => {
                    let Some(field) = member
                        .child_by_field_name("name")
                        .or_else(|| member.child_by_field_name("property"))
                    else {
                        continue;
                    };
                    let field_text = self.text(field);
                    self.push(
                        field_text,
                        field_text.to_string(),
                        SymbolKind::Field,
                        field.byte_range(),
                        member,
                        inside,
                        shows,
                        Crumb::Name,
                    );
                    // A field's extent starts at its name: in `static`
                    // before it the crumb is still the class (seen).
                    if let Some(made) = self.out.last_mut().filter(|s| s.name == field_text) {
                        made.start = field.start_byte();
                    }
                    if let Some(value) = member.child_by_field_name("value") {
                        self.value(
                            value,
                            field_text,
                            field.byte_range(),
                            inside.inside(field_text),
                        );
                    }
                }
                "class_static_block" => self.deep(member, inside),
                _ => {}
            }
        }
    }

    /// An interface's properties and methods: the name alone (seen:
    /// `area`, not `area()`); call, construct and index signatures are no
    /// rows.
    fn interface_members(&mut self, body: Node<'_>, place: Place<'_>, shows: Shows) {
        let mut cursor = body.walk();
        for member in body.named_children(&mut cursor) {
            match member.kind() {
                "method_signature" => self.method(member, SymbolKind::Method, place, shows, false),
                "property_signature" => {
                    if let Some(name) = member.child_by_field_name("name") {
                        let text = self.text(name);
                        self.push(
                            text,
                            text.to_string(),
                            SymbolKind::Field,
                            name.byte_range(),
                            member,
                            place,
                            shows,
                            Crumb::Name,
                        );
                    }
                }
                _ => {}
            }
        }
    }

    /// A method, accessor or constructor with its body's rows.
    fn method(
        &mut self,
        node: Node<'_>,
        kind: SymbolKind,
        place: Place<'_>,
        shows: Shows,
        parameters: bool,
    ) {
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        let name_text = self.text(name);
        let signature = match parameters {
            true => format!("{name_text}{}", self.parameters(node)),
            false => name_text.to_string(),
        };
        self.push(
            name_text,
            signature,
            kind,
            name.byte_range(),
            node,
            place,
            shows,
            Crumb::Name,
        );
        if let Some(body) = node.child_by_field_name("body") {
            self.deep(body, place.inside(name_text));
        }
    }

    /// A function with no declaration of its own: named by itself
    /// (`function named() {}`), else by what holds it (`bound`: a
    /// variable, a field, a property), else `function`. Only the first
    /// gives a crumb (seen).
    fn function_value(
        &mut self,
        node: Node<'_>,
        bound: Option<(&str, Range<usize>)>,
        place: Place<'_>,
        shows: Shows,
    ) {
        let own = node
            .child_by_field_name("name")
            .filter(|_| node.kind() != "arrow_function");
        let (name, range, crumb, shows) = match (own, bound) {
            (Some(own), _) => (self.text(own), own.byte_range(), Crumb::Name, shows),
            (None, Some((name, range))) => (name, range, Crumb::Blank, shows),
            (None, None) => (
                "function",
                node.start_byte()..node.start_byte(),
                Crumb::Blank,
                Shows::TOOL,
            ),
        };
        let signature = format!("{name}{}", self.parameters(node));
        self.push(
            name,
            signature,
            SymbolKind::Function,
            range,
            node,
            place,
            shows,
            crumb,
        );
        if let Some(body) = node.child_by_field_name("body") {
            let inside = place.inside(name);
            // An arrow's body may be the expression itself.
            if body.kind() == "statement_block" {
                self.deep(body, inside);
            } else {
                self.visit(body, inside, Scope::Body, None);
            }
        }
    }

    /// What a field, a property or a `this.x` holds, as rows of the tool
    /// under it (`place`): a function by the holder's name, an object's
    /// properties, a class, and whatever else is found in it.
    fn value(
        &mut self,
        value: Node<'_>,
        holder: &str,
        holder_range: Range<usize>,
        place: Place<'_>,
    ) {
        match value.kind() {
            kind if is_function(kind) => {
                self.function_value(value, Some((holder, holder_range)), place, Shows::TOOL)
            }
            "object" => self.object_members(value, place),
            _ => self.visit(value, place, Scope::Body, None),
        }
    }

    /// An object literal's properties (`p`) and methods.
    fn object_members(&mut self, object: Node<'_>, place: Place<'_>) {
        if self.level >= DEEPEST {
            return;
        }
        self.level += 1;
        let mut cursor = object.walk();
        for member in object.named_children(&mut cursor) {
            match member.kind() {
                "pair" => {
                    let Some(key) = member.child_by_field_name("key") else {
                        continue;
                    };
                    let key_text = self.text(key).trim_matches(|c| c == '"' || c == '\'');
                    self.push(
                        key_text,
                        key_text.to_string(),
                        SymbolKind::Key,
                        key.byte_range(),
                        member,
                        place,
                        Shows::TOOL,
                        Crumb::Name,
                    );
                    if let Some(value) = member.child_by_field_name("value") {
                        self.value(value, key_text, key.byte_range(), place.inside(key_text));
                    }
                }
                "method_definition" => {
                    self.method(member, SymbolKind::Function, place, Shows::TOOL, true)
                }
                _ => self.visit(member, place, Scope::Body, None),
            }
        }
        self.level -= 1;
    }

    /// One `name = value` of a `const`, `let` or `var`.
    fn declarator(&mut self, node: Node<'_>, place: Place<'_>, scope: Scope, exported: bool) {
        let value = node.child_by_field_name("value");
        let value_kind = value.map_or("", |v| v.kind());
        let holds_function = is_function(value_kind);
        let holds_class = value_kind == "class";
        let holds_object = value_kind == "object";
        let listed = exported || scope == Scope::Namespace;
        let name = node
            .child_by_field_name("name")
            .filter(|n| n.kind() == "identifier");
        let Some(name) = name else {
            // A pattern names no row; a listed one's object still gives
            // its properties (seen: `export const { c } = { c: 1 }`).
            match value {
                Some(value) if listed && holds_object => self.object_members(value, place),
                Some(value) => self.visit(value, place, Scope::Body, None),
                None => {}
            }
            return;
        };
        let name_text = self.text(name);
        // What stood here before Fleet's rows were taken: a top-level
        // variable was in the list, a function by its name when it held
        // one.
        let before = match scope {
            Scope::Top => Shows::ALL,
            Scope::Namespace => Shows::ALL,
            Scope::Body => Shows::FOUND,
        };
        if listed || holds_object {
            let carried = holds_function || holds_class;
            self.push(
                name_text,
                name_text.to_string(),
                SymbolKind::Variable,
                name.byte_range(),
                node,
                place,
                Shows {
                    tool: true,
                    goto: !carried,
                    declared: !carried && scope != Scope::Body,
                },
                Crumb::Name,
            );
            let inside = place.inside(name_text);
            match value {
                Some(value) if holds_function => {
                    self.function_value(value, Some((name_text, name.byte_range())), inside, before)
                }
                Some(value) if holds_class => self.bound_class(value, name, inside, before),
                Some(value) if holds_object => self.object_members(value, inside),
                Some(value) => self.visit(value, inside, Scope::Body, None),
                None => {}
            }
            return;
        }
        match value {
            Some(value) if holds_function => {
                self.function_value(value, Some((name_text, name.byte_range())), place, before)
            }
            Some(value) if holds_class => self.bound_class(value, name, place, before),
            _ => {
                // No row of the tool: Goto's still at the top level (as
                // before), and the crumb's anywhere (seen: a local
                // `const` is the crumb inside its own declaration).
                let shows = match scope {
                    Scope::Top => Shows::NOT_TOOL,
                    _ => Shows::NONE,
                };
                self.push(
                    name_text,
                    name_text.to_string(),
                    SymbolKind::Constant,
                    name.byte_range(),
                    node,
                    place,
                    shows,
                    Crumb::Name,
                );
                if let Some(value) = value {
                    // What the value holds stands beside the variable,
                    // which is no row to hold it.
                    self.visit(value, place, Scope::Body, None);
                }
            }
        }
    }

    /// A class expression a variable holds: by its own name, else the
    /// variable's.
    fn bound_class(&mut self, class: Node<'_>, variable: Node<'_>, place: Place<'_>, shows: Shows) {
        let (name, range) = match class.child_by_field_name("name") {
            Some(own) => (self.text(own), own.byte_range()),
            None => (self.text(variable), variable.byte_range()),
        };
        self.class(class, name, range, class, place, shows);
    }
}

#[cfg(test)]
mod tests {
    use crate::symbols::tests::{crumb, tool_rows, view_names};
    use crate::symbols::{declared, searched, SymbolKind};
    use crate::{Language, SyntaxTree};

    /// The probe's TypeScript fixture, shortened.
    const SHAPES: &str = "import { readFile } from \"fs\";\n\nexport const limit = 3;\nlet counter = 0;\nvar legacy = \"old\";\n\nexport const double = (n: number): number => n * 2;\nconst triple = function (n: number) {\n  return n * 3;\n};\n\nexport type Id = string | number;\n\nexport interface Shape {\n  readonly name: string;\n  sides?: number;\n  area(): number;\n  scale(factor: number): Shape;\n  (x: number): string;\n  [key: string]: unknown;\n}\n\nexport enum Colour {\n  Red,\n  Green = \"green\",\n}\n\nexport class Circle implements Shape {\n  static count = 0;\n  private radius: number;\n  #secret = 1;\n  [key: string]: unknown;\n\n  constructor(radius: number) {\n    this.radius = radius;\n  }\n\n  get diameter(): number {\n    return this.radius * 2;\n  }\n\n  set diameter(value: number) {\n    this.radius = value / 2;\n  }\n\n  area(): number {\n    const pi = Math.PI;\n    return pi * this.radius ** 2;\n  }\n\n  static unit(): Circle {\n    return new Circle(1);\n  }\n\n  private async load(path: string): Promise<void> {}\n\n  handler = (event: string): void => {};\n}\n\nabstract class Base {\n  abstract render(): string;\n  protected id = 0;\n}\n\nexport namespace Geometry {\n  export const origin = { x: 0, y: 0 };\n  const hidden = 1;\n  export function distance(a: number, b: number): number {\n    return Math.abs(a - b);\n  }\n  export class Point {\n    x = 0;\n  }\n  export namespace Deep {\n    export function bottom(): void {}\n  }\n}\n\ndeclare module \"ambient\" {\n  export function ambientFn(): void;\n}\n\ndeclare function declared(x: number): void;\n\nexport function plain(a: string, b?: number): string {\n  function innerFn() {}\n  return a;\n}\n\nfunction* generator(): Generator<number> {\n  yield 1;\n}\n\nexport default function main(args: string[]): void {}\n";

    /// Fleet 1.48's Symbols tool on the fixture, row for row (seen), but
    /// for a type alias, which Fleet's row calls `interface` under an `I`
    /// and WEEP's names. No row for a top-level variable that is not
    /// exported, for a call or an index signature, for a local variable.
    #[test]
    fn typescript_rows_are_fleets() {
        assert_eq!(
            tool_rows(Language::TypeScript, SHAPES),
            [
                "v limit",
                "v double",
                "  f double(n: number)",
                "f triple(n: number)",
                "T Id",
                "I Shape",
                "  f name",
                "  f sides",
                "  m area",
                "  m scale",
                "E Colour",
                "  f Red",
                "  f Green",
                "C Circle",
                "  f count",
                "  f radius",
                "  f #secret",
                "  m constructor(radius: number)",
                "    f radius",
                "  m diameter()",
                "  m diameter(value: number)",
                "    f radius",
                "  m area()",
                "  m unit()",
                "  m load(path: string)",
                "  f handler",
                "    f handler(event: string)",
                "C Base",
                "  m render()",
                "  f id",
                "# Geometry",
                "  v origin",
                "    p x",
                "    p y",
                "  v hidden",
                "  f distance(a: number, b: number)",
                "  C Point",
                "    f x",
                "  # Deep",
                "    f bottom()",
                "# \"ambient\"",
                "  f ambientFn()",
                "f declared(x: number)",
                "f plain(a: string, b?: number)",
                "  f innerFn()",
                "f generator()",
                "f main(args: string[])",
            ]
        );
    }

    /// Goto still finds a top-level variable the tool has no row for, and
    /// a function by its variable's name once; the declarations' readers
    /// have what they had and a namespace's members.
    #[test]
    fn typescript_readers_keep_their_own_lists() {
        let symbols = SyntaxTree::parse(Language::TypeScript, SHAPES)
            .unwrap()
            .symbols(SHAPES);
        let goto = searched(&symbols);
        let only_goto: Vec<&str> = goto
            .iter()
            .filter(|s| !s.shows.tool)
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(only_goto, ["counter", "legacy"]);
        let doubles: Vec<SymbolKind> = goto
            .iter()
            .filter(|s| s.name == "double")
            .map(|s| s.kind)
            .collect();
        assert_eq!(doubles, [SymbolKind::Function]);
        // No `this.radius`, no local `pi`.
        assert_eq!(goto.iter().filter(|s| s.name == "radius").count(), 1);
        assert!(!goto.iter().any(|s| s.name == "pi"));
        let all = declared(&symbols);
        let names = view_names(&all);
        for name in [
            "limit", "counter", "double", "triple", "Shape", "area", "Circle",
        ] {
            assert!(names.contains(&name), "{name}");
        }
        for name in ["Geometry", "distance", "bottom", "ambientFn", "main"] {
            assert!(names.contains(&name), "{name}");
        }
        for name in ["Red", "innerFn", "pi", "y"] {
            assert!(!names.contains(&name), "{name}");
        }
    }

    /// Fleet's crumb for a caret in the fixture (seen).
    #[test]
    fn typescript_crumbs_are_the_innermost_symbol_alone() {
        let at = |needle: &str, past: usize| crumb(Language::TypeScript, SHAPES, needle, past);
        let name = |s: &str| Some(s.to_string());
        // A class's method, never `Circle / area`; a local `const` inside
        // its own declaration.
        assert_eq!(at("return pi", 3), name("area"));
        assert_eq!(at("pi = Math", 1), name("pi"));
        assert_eq!(at("return this.radius * 2", 3), name("diameter"));
        assert_eq!(at("constructor(", 3), name("constructor"));
        // A namespace's function, and the namespace between its members.
        assert_eq!(at("return Math.abs", 3), name("distance"));
        assert_eq!(at("export namespace Deep", 3), name("Deep"));
        assert_eq!(at("export function bottom", 3), name("bottom"));
        assert_eq!(at("export const origin", 3), name("Geometry"));
        assert_eq!(at("origin = {", 2), name("origin"));
        // A declaration's `export` is part of it.
        assert_eq!(at("export interface Shape", 3), name("Shape"));
        assert_eq!(at("export class Circle", 3), name("Circle"));
        assert_eq!(at("readonly name", 10), name("name"));
        assert_eq!(at("area(): number;", 2), name("area"));
        assert_eq!(at("Red,", 2), name("Red"));
        // A field in its name; the class before the name, in `static`.
        assert_eq!(at("count = 0", 2), name("count"));
        assert_eq!(at("static count", 3), name("Circle"));
        assert_eq!(at("abstract render", 12), name("render"));
        assert_eq!(at("function innerFn", 12), name("innerFn"));
        assert_eq!(at("return a;", 3), name("plain"));
        assert_eq!(at("ambientFn", 3), name("ambientFn"));
        // Nothing in a function with no name of its own, nor in a
        // `this.x = ...`, nor before a variable's name.
        assert_eq!(at("return n * 3", 3), None);
        assert_eq!(at("n * 2;", 1), None);
        assert_eq!(at("this.radius = radius", 3), None);
        assert_eq!(at("(event: string)", 3), None);
        assert_eq!(at("export const limit", 3), None);
        assert_eq!(at("let counter", 2), None);
        assert_eq!(at("import {", 3), None);
    }

    /// Which variables are rows, and what a variable's value gives (seen
    /// in Fleet on the probe's second fixture).
    #[test]
    fn a_variable_is_a_row_when_exported_in_a_namespace_or_an_object() {
        let text = "const plainConst = 1;\nlet plainLet = 2;\nexport let exportedLet = 4;\n\
                    const arrow = (a: number) => a;\n\
                    const fnExpr = function named(b: number) {\n  return b;\n};\n\
                    export const exportedFn = function (c: number) {\n  return c;\n};\n\
                    const objectConst = {\n  alpha: 1,\n  beta: { gamma: 2 },\n  method() {},\n  arrowProp: (d: number) => d,\n};\n\
                    const first = 1,\n  second = 2;\nexport const third = 3,\n  fourth = () => {};\n\
                    const [destructA, destructB] = [1, 2];\nexport const { destructC } = { destructC: 1 };\n\
                    const Klass = class {\n  field = 1;\n  run() {}\n};\n\
                    export const ExportedKlass = class Named {\n  go() {}\n};\n\
                    namespace Plain {\n  const hidden = 1;\n  export let shown = 3;\n  function local() {}\n  const localArrow = () => {};\n}\n\
                    function outer() {\n  const insideConst = 1;\n  const insideArrow = () => {};\n  class InsideClass {\n    m() {}\n  }\n  return function () {};\n}\n\
                    class Holder {\n  static block = { key: 1 };\n  arrow = () => {\n    const deep = () => {};\n  };\n  method() {\n    this.assigned = 1;\n    const local = function () {};\n  }\n}\n\
                    export { plainConst };\nexport default plainLet;\n";
        assert_eq!(
            tool_rows(Language::TypeScript, text),
            [
                "v exportedLet",
                "f arrow(a: number)",
                "f named(b: number)",
                "v exportedFn",
                "  f exportedFn(c: number)",
                "v objectConst",
                "  p alpha",
                "  p beta",
                "    p gamma",
                "  f method()",
                "  p arrowProp",
                "    f arrowProp(d: number)",
                "v third",
                "v fourth",
                "  f fourth()",
                "p destructC",
                "C Klass",
                "  f field",
                "  m run()",
                "v ExportedKlass",
                "  C Named",
                "    m go()",
                "# Plain",
                "  v hidden",
                "  v shown",
                "  f local()",
                "  v localArrow",
                "    f localArrow()",
                "f outer()",
                "  f insideArrow()",
                "  C InsideClass",
                "    m m()",
                "  f function()",
                "C Holder",
                "  f block",
                "    p key",
                "  f arrow",
                "    f arrow()",
                "      f deep()",
                "  m method()",
                "    f assigned",
                "    f local()",
            ]
        );
        let at = |needle: &str, past: usize| crumb(Language::TypeScript, text, needle, past);
        let name = |s: &str| Some(s.to_string());
        // A function expression with a name of its own is a crumb; an
        // arrow and a nameless one are none, whatever holds them.
        assert_eq!(at("return b", 3), name("named"));
        assert_eq!(at("=> a;", 4), None);
        assert_eq!(at("return c", 3), None);
        assert_eq!(at("(d: number) => d", 15), None);
        assert_eq!(at("const deep", 3), None);
        assert_eq!(at("objectConst = {", 14), name("objectConst"));
        assert_eq!(at("alpha: 1", 3), name("alpha"));
        assert_eq!(at("gamma: 2", 7), name("gamma"));
        assert_eq!(at("method() {}", 3), name("method"));
        assert_eq!(at("hidden = 1", 3), name("hidden"));
        assert_eq!(at("insideConst = 1", 14), name("insideConst"));
        assert_eq!(at("m() {}", 1), name("m"));
        assert_eq!(at("key: 1", 2), name("key"));
        assert_eq!(at("this.assigned", 7), None);
        assert_eq!(at("go() {}", 1), name("go"));
    }

    /// JavaScript, and JSX's elements as rows under their function (seen).
    #[test]
    fn javascript_and_jsx_rows_are_fleets() {
        let js = "const limit = 3;\nconst double = (n) => n * 2;\nconst one = x => x;\n\
                  class Circle {\n  static count = 0;\n  #secret = 1;\n  constructor(radius) {\n    this.radius = radius;\n  }\n  get diameter() {\n    return 1;\n  }\n  handler = (event) => {};\n}\n\
                  function plain(a, b) {\n  function innerFn() {}\n}\nfunction* generator() {}\nasync function later() {}\n\
                  const settings = {\n  depth: 1,\n  run() {},\n};\nexport default class Widget {\n  render() {}\n}\n";
        assert_eq!(
            tool_rows(Language::JavaScript, js),
            [
                "f double(n)",
                "f one(x)",
                "C Circle",
                "  f count",
                "  f #secret",
                "  m constructor(radius)",
                "    f radius",
                "  m diameter()",
                "  f handler",
                "    f handler(event)",
                "f plain(a, b)",
                "  f innerFn()",
                "f generator()",
                "f later()",
                "v settings",
                "  p depth",
                "  f run()",
                "C Widget",
                "  m render()",
            ]
        );
        let tsx = "interface Props {\n  title: string;\n  onClose(): void;\n}\n\
                   export const Header = ({ title }: Props) => <h1>{title}</h1>;\n\
                   export function Panel(props: Props) {\n  return (\n    <div>\n      <Header {...props} />\n    </div>\n  );\n}\n\
                   export class Legacy extends React.Component<Props> {\n  state = { open: false };\n  render() {\n    return <Panel {...this.props} />;\n  }\n}\n\
                   const Memo = React.memo(Panel);\n\
                   export default function App() {\n  return <Legacy title=\"x\" onClose={() => {}} />;\n}\n";
        assert_eq!(
            tool_rows(Language::Tsx, tsx),
            [
                "I Props",
                "  f title",
                "  m onClose",
                "v Header",
                "  f Header({ title }: Props)",
                "    <> h1",
                "f Panel(props: Props)",
                "  <> div",
                "    <> Header",
                "C Legacy",
                "  f state",
                "    p open",
                "  m render()",
                "    <> Panel",
                "f App()",
                "  <> Legacy",
                "    f function()",
            ]
        );
        // An element is no crumb: the function around it is.
        assert_eq!(
            crumb(Language::Tsx, tsx, "<Header {", 3).as_deref(),
            Some("Panel")
        );
        let symbols = SyntaxTree::parse(Language::Tsx, tsx).unwrap().symbols(tsx);
        let goto = searched(&symbols);
        let names = view_names(&goto);
        assert!(names.contains(&"Memo") && names.contains(&"Header"));
        assert!(!names.contains(&"div") && !names.contains(&"function"));
    }

    #[test]
    fn test_calls_are_named_by_their_call() {
        let js = "import { describe, it } from 'vitest';\n\
                  describe('math', () => {\n  const helper = () => 1;\n  it('adds', function () {\n    function local() {}\n  });\n  it.each([[1, 2]])('doubles %i', (a, b) => {});\n  test.skip(`later`, async () => {});\n});\n\
                  setTimeout(() => {}, 1);\n";
        assert_eq!(
            tool_rows(Language::JavaScript, js),
            [
                "f describe('math')",
                "  f helper()",
                "  f it('adds')",
                "    f local()",
                "  f it.each('doubles %i')",
                "  f test.skip(`later`)",
                "f function()",
            ]
        );
        // Goto and the declarations' readers see none of them.
        let symbols = SyntaxTree::parse(Language::JavaScript, js)
            .unwrap()
            .symbols(js);
        assert!(!view_names(&searched(&symbols)).contains(&"describe('math')"));
    }
}
