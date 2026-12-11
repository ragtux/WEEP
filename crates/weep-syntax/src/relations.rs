//! Which declarations of a file take part in inheritance, read off the
//! tree-sitter tree: the types others implement or extend, their members,
//! and the members of a type that itself implements or extends another.
//! The gutter's marks (implemented, implementing) are asked for at these
//! names, of whichever language server the file has
//! (`weep_lsp::impls`); the tree only says where to ask and how.
//!
//! This is the per-grammar part: the node kinds of Rust (traits, their
//! items, structs, enums and unions, the items of a trait impl) and of the
//! JavaScript and TypeScript grammars (interfaces and their members,
//! classes and their members, a class with an `extends` or `implements`
//! clause). A grammar without a row here ([`super_via`] is `None`) has no
//! such declarations.

use crate::structure::SyntaxTree;
use crate::Language;
use std::ops::Range;
use tree_sitter::Node;

/// What a declaration is, in an inheritance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A type others may implement or extend (a trait, an interface, a
    /// class, a struct or enum that impl blocks are written for).
    Type,
    /// A member of such a type, which implementors supply or subtypes
    /// override.
    Member,
    /// A member of a type that implements or extends another: it may
    /// implement or override a member of that other type.
    Inheriting,
}

/// How a language's servers are asked what an [`Role::Inheriting`] member
/// implements or overrides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuperVia {
    /// `textDocument/declaration` on the member's name answers the member
    /// it implements (Rust: an impl's item has no other declaration than
    /// the trait's).
    Declaration,
    /// The type hierarchy's supertypes of the member's type, then the
    /// member of the same name in the nearest of them
    /// ([`SyntaxTree::member_named`]).
    Supertypes,
}

/// How this grammar's language finds what a member implements; `None` for
/// a grammar with no inheritance to mark.
pub fn super_via(language: Language) -> Option<SuperVia> {
    match language {
        Language::Rust => Some(SuperVia::Declaration),
        Language::JavaScript | Language::TypeScript | Language::Tsx => Some(SuperVia::Supertypes),
        Language::C
        | Language::Cpp
        | Language::Json
        | Language::Toml
        | Language::Markdown
        | Language::Html
        | Language::Css
        | Language::Scss
        | Language::Less
        | Language::Vue
        | Language::Svelte
        | Language::Astro
        | Language::Sql => None,
    }
}

/// One declaration that may get a mark. Ranges are bytes of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub role: Role,
    pub name: String,
    /// The name: the mark's line and the position a server is asked about.
    pub name_range: Range<usize>,
    /// The whole declaration.
    pub range: Range<usize>,
    /// For a member, the name of the type holding it (an impl's self
    /// type): where the type hierarchy is asked.
    pub container: Option<Range<usize>>,
    /// Whether it has a body of its own that a subtype replaces: such a
    /// one is overridden where another is implemented. Never set for
    /// Rust, whose words are "implemented" throughout.
    pub concrete: bool,
}

impl SyntaxTree {
    /// The declarations of `text` that take part in inheritance, in
    /// source order.
    pub fn declarations(&self, text: &str) -> Vec<Declaration> {
        let mut out = Vec::new();
        let root = self.tree().root_node();
        match self.language() {
            Language::Rust => walk_rust(root, text, &mut out),
            Language::JavaScript | Language::TypeScript | Language::Tsx => {
                walk_script(root, text, &mut out)
            }
            Language::C
            | Language::Cpp
            | Language::Json
            | Language::Toml
            | Language::Markdown
            | Language::Html
            | Language::Css
            | Language::Scss
            | Language::Less
            | Language::Vue
            | Language::Svelte
            | Language::Astro
            | Language::Sql => {}
        }
        out.sort_by_key(|d| (d.name_range.start, d.role as u8));
        out
    }

    /// The member called `name` of the type declared at byte `at` (in its
    /// name or anywhere in its declaration; the innermost type there), as
    /// a [`Role::Member`]: what a subtype's member of that name implements
    /// or overrides.
    pub fn member_named(&self, text: &str, at: usize, name: &str) -> Option<Declaration> {
        self.declarations(text)
            .into_iter()
            .filter(|d| d.role == Role::Member && d.name == name)
            .filter_map(|d| {
                let holder = self.holder_of(text, &d)?;
                (holder.start <= at && at <= holder.end).then_some((holder.len(), d))
            })
            .min_by_key(|(len, _)| *len)
            .map(|(_, d)| d)
    }

    /// The whole declaration of the type holding the member `d`.
    fn holder_of(&self, _text: &str, d: &Declaration) -> Option<Range<usize>> {
        let root = self.tree().root_node();
        let mut node = root.descendant_for_byte_range(d.name_range.start, d.name_range.end)?;
        loop {
            node = node.parent()?;
            if is_type_kind(self.language(), node.kind()) {
                return Some(node.byte_range());
            }
        }
    }
}

/// The innermost [`Role::Inheriting`] declaration around byte `at`: what
/// "go to super" is asked about with the caret anywhere in a member.
pub fn inheriting_at(declarations: &[Declaration], at: usize) -> Option<&Declaration> {
    declarations
        .iter()
        .filter(|d| d.role == Role::Inheriting && d.range.start <= at && at <= d.range.end)
        .min_by_key(|d| d.range.len())
}

/// The innermost [`Role::Type`] declaration around byte `at`.
pub fn type_at(declarations: &[Declaration], at: usize) -> Option<&Declaration> {
    declarations
        .iter()
        .filter(|d| d.role == Role::Type && d.range.start <= at && at <= d.range.end)
        .min_by_key(|d| d.range.len())
}

/// Whether byte `at` is in a member of a type (of any role).
pub fn in_member(declarations: &[Declaration], at: usize) -> bool {
    declarations
        .iter()
        .any(|d| d.role != Role::Type && d.range.start <= at && at <= d.range.end)
}

fn is_type_kind(language: Language, kind: &str) -> bool {
    match language {
        Language::Rust => matches!(
            kind,
            "trait_item" | "struct_item" | "enum_item" | "union_item"
        ),
        _ => matches!(
            kind,
            "interface_declaration" | "class_declaration" | "abstract_class_declaration" | "class"
        ),
    }
}

fn name_of(node: Node<'_>, field: &str, text: &str) -> Option<(String, Range<usize>)> {
    let name = node.child_by_field_name(field)?;
    let range = name.byte_range();
    Some((text.get(range.clone())?.to_string(), range))
}

fn push(
    out: &mut Vec<Declaration>,
    role: Role,
    node: Node<'_>,
    text: &str,
    container: Option<Range<usize>>,
    concrete: bool,
) {
    if let Some((name, name_range)) = name_of(node, "name", text) {
        out.push(Declaration {
            role,
            name,
            name_range,
            range: node.byte_range(),
            container,
            concrete,
        });
    }
}

// ---- Rust -----------------------------------------------------------------------------

fn walk_rust(node: Node<'_>, text: &str, out: &mut Vec<Declaration>) {
    match node.kind() {
        "struct_item" | "enum_item" | "union_item" => {
            push(out, Role::Type, node, text, None, false)
        }
        "trait_item" => {
            push(out, Role::Type, node, text, None, false);
            let container = node.child_by_field_name("name").map(|n| n.byte_range());
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for item in body.named_children(&mut cursor) {
                    if matches!(
                        item.kind(),
                        "function_signature_item"
                            | "function_item"
                            | "const_item"
                            | "associated_type"
                    ) {
                        push(out, Role::Member, item, text, container.clone(), false);
                    }
                }
            }
        }
        "impl_item" if node.child_by_field_name("trait").is_some() => {
            let container = node.child_by_field_name("type").map(|n| n.byte_range());
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for item in body.named_children(&mut cursor) {
                    if matches!(item.kind(), "function_item" | "const_item" | "type_item") {
                        push(out, Role::Inheriting, item, text, container.clone(), false);
                    }
                }
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        walk_rust(child, text, out);
    }
}

// ---- JavaScript and TypeScript --------------------------------------------------------

/// Whether a class member is one a subtype cannot override: static,
/// private (`private` or `#name`) or the constructor.
fn script_member_is_own(member: Node<'_>, name: &str, text: &str) -> bool {
    if name == "constructor" || name.starts_with('#') {
        return true;
    }
    let mut cursor = member.walk();
    let own = member.children(&mut cursor).any(|c| match c.kind() {
        "static" => true,
        "accessibility_modifier" => text.get(c.byte_range()) == Some("private"),
        _ => false,
    });
    own
}

fn walk_script(node: Node<'_>, text: &str, out: &mut Vec<Declaration>) {
    match node.kind() {
        "interface_declaration" => {
            push(out, Role::Type, node, text, None, false);
            let container = node.child_by_field_name("name").map(|n| n.byte_range());
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for item in body.named_children(&mut cursor) {
                    if matches!(item.kind(), "method_signature" | "property_signature") {
                        push(out, Role::Member, item, text, container.clone(), false);
                    }
                }
            }
        }
        "class_declaration" | "abstract_class_declaration" | "class" => {
            let is_abstract = node.kind() == "abstract_class_declaration";
            push(out, Role::Type, node, text, None, !is_abstract);
            let container = node.child_by_field_name("name").map(|n| n.byte_range());
            let mut cursor = node.walk();
            let inherits = node
                .children(&mut cursor)
                .any(|c| c.kind() == "class_heritage");
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for item in body.named_children(&mut cursor) {
                    let (field, concrete) = match item.kind() {
                        "method_definition" => ("name", true),
                        "public_field_definition" => ("name", true),
                        "field_definition" => ("property", true),
                        "abstract_method_signature" | "method_signature" => ("name", false),
                        _ => continue,
                    };
                    let Some((name, name_range)) = name_of(item, field, text) else {
                        continue;
                    };
                    if script_member_is_own(item, &name, text) {
                        continue;
                    }
                    let roles = [Some(Role::Member), inherits.then_some(Role::Inheriting)];
                    for role in roles.into_iter().flatten() {
                        // An overload's signature and its implementation
                        // share a name: one declaration of each role.
                        if out
                            .iter()
                            .any(|d| d.role == role && d.name == name && d.container == container)
                        {
                            continue;
                        }
                        out.push(Declaration {
                            role,
                            name: name.clone(),
                            name_range: name_range.clone(),
                            range: item.byte_range(),
                            container: container.clone(),
                            concrete,
                        });
                    }
                }
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        walk_script(child, text, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(language: Language, text: &str) -> Vec<(Role, String, bool)> {
        let tree = SyntaxTree::parse(language, text).unwrap();
        tree.declarations(text)
            .into_iter()
            .map(|d| {
                assert_eq!(&text[d.name_range.clone()], d.name);
                (d.role, d.name, d.concrete)
            })
            .collect()
    }

    fn s(role: Role, name: &str) -> (Role, String, bool) {
        (role, name.to_string(), false)
    }

    const RUST: &str = "trait Shape {
    const SIDES: u32;
    type Unit;
    fn area(&self) -> f64;
    fn name(&self) -> String { String::new() }
}
struct Square(f64);
enum Kind { A }
impl Shape for Square {
    const SIDES: u32 = 4;
    type Unit = f64;
    fn area(&self) -> f64 { self.0 * self.0 }
}
impl Square {
    fn side(&self) -> f64 { self.0 }
}
fn free() {}
";

    #[test]
    fn rust_traits_types_and_trait_impl_items() {
        assert_eq!(
            seen(Language::Rust, RUST),
            [
                s(Role::Type, "Shape"),
                s(Role::Member, "SIDES"),
                s(Role::Member, "Unit"),
                s(Role::Member, "area"),
                s(Role::Member, "name"),
                s(Role::Type, "Square"),
                s(Role::Type, "Kind"),
                s(Role::Inheriting, "SIDES"),
                s(Role::Inheriting, "Unit"),
                s(Role::Inheriting, "area"),
            ]
        );
        assert_eq!(super_via(Language::Rust), Some(SuperVia::Declaration));
        assert_eq!(super_via(Language::Toml), None);
        let tree = SyntaxTree::parse(Language::Rust, RUST).unwrap();
        let all = tree.declarations(RUST);
        // An impl item's container is the impl's self type.
        let area = all.iter().rfind(|d| d.name == "area").unwrap();
        assert_eq!(&RUST[area.container.clone().unwrap()], "Square");
        // The caret in the body of an impl's item is in that item; in an
        // inherent impl's it is in none.
        let body = RUST.find("self.0 * self.0").unwrap();
        assert_eq!(inheriting_at(&all, body).unwrap().name, "area");
        assert_eq!(inheriting_at(&all, RUST.find("side").unwrap()), None);
        // The type around a place, and whether the place is in a member.
        let sides = RUST.find("SIDES").unwrap();
        assert_eq!(type_at(&all, sides).unwrap().name, "Shape");
        assert!(in_member(&all, sides));
        assert!(!in_member(&all, RUST.find("trait").unwrap()));
        assert_eq!(type_at(&all, RUST.find("free").unwrap()), None);
        // A trait's member by name, from anywhere in the trait.
        let found = tree
            .member_named(RUST, RUST.find("Shape").unwrap(), "area")
            .unwrap();
        assert_eq!(found.name_range.start, RUST.find("area").unwrap());
        assert_eq!(tree.member_named(RUST, 0, "side"), None);
    }

    const TS: &str = "export interface Shape {
  name: string;
  area(): number;
}
abstract class Base implements Shape {
  name = 'base';
  abstract area(): number;
  describe(): string { return this.name; }
  private secret(): void {}
  static make(): void {}
  constructor() {}
}
export class Square extends Base {
  #side = 1;
  area(): number { return 1; }
  describe(): string { return 'square'; }
}
class Alone {
  run(): void {}
}
";

    #[test]
    fn typescript_interfaces_classes_and_heritage() {
        let c = |role, name: &str| (role, name.to_string(), true);
        assert_eq!(
            seen(Language::TypeScript, TS),
            [
                s(Role::Type, "Shape"),
                s(Role::Member, "name"),
                s(Role::Member, "area"),
                s(Role::Type, "Base"),
                c(Role::Member, "name"),
                c(Role::Inheriting, "name"),
                s(Role::Member, "area"),
                s(Role::Inheriting, "area"),
                c(Role::Member, "describe"),
                c(Role::Inheriting, "describe"),
                c(Role::Type, "Square"),
                c(Role::Member, "area"),
                c(Role::Inheriting, "area"),
                c(Role::Member, "describe"),
                c(Role::Inheriting, "describe"),
                c(Role::Type, "Alone"),
                c(Role::Member, "run"),
            ]
        );
        assert_eq!(seen(Language::Tsx, TS), seen(Language::TypeScript, TS));
        let tree = SyntaxTree::parse(Language::TypeScript, TS).unwrap();
        // `describe` of Base, asked from Base's name.
        let base = TS.find("Base").unwrap();
        let found = tree.member_named(TS, base, "describe").unwrap();
        assert_eq!(found.name_range.start, TS.find("describe").unwrap());
        assert!(found.concrete);
        // The interface's `area` has no body.
        let shape = TS.find("Shape").unwrap();
        assert!(!tree.member_named(TS, shape, "area").unwrap().concrete);
        assert_eq!(tree.member_named(TS, shape, "describe"), None);
        let all = tree.declarations(TS);
        let square_area = all
            .iter()
            .rfind(|d| d.name == "area" && d.role == Role::Inheriting)
            .unwrap();
        assert_eq!(&TS[square_area.container.clone().unwrap()], "Square");
    }

    #[test]
    fn javascript_classes() {
        let text = "class Animal {
  legs = 4;
  speak() { return ''; }
}
class Dog extends Animal {
  speak() { return 'woof'; }
  static create() {}
}
";
        let c = |role, name: &str| (role, name.to_string(), true);
        assert_eq!(
            seen(Language::JavaScript, text),
            [
                c(Role::Type, "Animal"),
                c(Role::Member, "legs"),
                c(Role::Member, "speak"),
                c(Role::Type, "Dog"),
                c(Role::Member, "speak"),
                c(Role::Inheriting, "speak"),
            ]
        );
        assert_eq!(super_via(Language::JavaScript), Some(SuperVia::Supertypes));
    }
}
