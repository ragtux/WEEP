use weep_syntax::{Highlighter, Language, SymbolKind, SyntaxTree};

const C: &str = r#"#include <stddef.h>

struct Point {
    int x;
};

typedef struct Point Position;

int *coord(Position *point) {
    // The caller owns the point.
    return &point->x;
}

int (*callback)(Position *);
"#;

const CPP: &str = r#"#include <utility>

namespace graphics {
class Shape {
public:
    int &width() {
        return width_;
    }
private:
    int width_;
};

using Box = Shape;
}
"#;

#[test]
fn c_and_cpp_use_their_grammars_for_highlighting_and_folds() {
    for (language, source, body_rows, expected) in [
        (
            Language::C,
            C,
            (8, 11),
            [
                ("<stddef.h>", "string"),
                ("coord", "identifier.function.call"),
                ("// The caller owns the point.", "comment"),
            ],
        ),
        (
            Language::Cpp,
            CPP,
            (5, 7),
            [
                ("<utility>", "string"),
                ("class", "keyword"),
                ("width()", "identifier.function.call"),
            ],
        ),
    ] {
        let tree = SyntaxTree::parse(language, source).unwrap();
        let mut highlighter = Highlighter::new();
        let whole = highlighter.highlight(language, source.as_bytes());
        let from_tree = highlighter.highlight_tree(&tree, source, 0..source.len());
        for (needle, attribute) in expected {
            let start = source.find(needle).unwrap();
            for spans in [&whole, &from_tree] {
                assert!(
                    spans
                        .iter()
                        .any(|span| { span.range.contains(&start) && span.attribute == attribute }),
                    "{language:?} {needle}"
                );
            }
        }
        let folds = tree.folds(source);
        assert!(
            folds
                .iter()
                .any(|fold| { (fold.start_row, fold.end_row) == body_rows }),
            "{language:?} {folds:?}"
        );
    }
}

#[test]
fn outlines_include_named_types_and_real_functions() {
    let items = |language, source: &str| {
        SyntaxTree::parse(language, source)
            .unwrap()
            .symbols(source)
            .into_iter()
            .map(|s| (s.name, s.kind, s.depth))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        items(Language::C, C),
        [
            ("Point".into(), SymbolKind::Struct, 0),
            ("x".into(), SymbolKind::Field, 1),
            ("Position".into(), SymbolKind::Type, 0),
            ("coord".into(), SymbolKind::Function, 0),
        ],
    );
    assert_eq!(
        items(Language::C, "typedef struct { int x; } Point;"),
        [
            ("Point".into(), SymbolKind::Type, 0),
            ("x".into(), SymbolKind::Field, 1),
        ],
    );
    assert_eq!(
        items(Language::Cpp, CPP),
        [
            ("graphics".into(), SymbolKind::Module, 0),
            ("Shape".into(), SymbolKind::Class, 1),
            ("width".into(), SymbolKind::Method, 2),
            ("width_".into(), SymbolKind::Field, 2),
            ("Box".into(), SymbolKind::Type, 1),
        ],
    );
}

#[test]
fn macro_decorated_headers_leave_diagnostics_to_the_language_server() {
    let source = "#pragma once\n#include <stddef.h>\n\
                  #define API_EXPORT\n#define EXPORT_CALL\n\
                  API_EXPORT EXPORT_CALL int get(void);\n";
    for language in [Language::C, Language::Cpp] {
        let tree = SyntaxTree::parse(language, source).unwrap();
        assert!(tree.tree().root_node().has_error());
        assert!(tree.problems().is_empty());
    }
}

/// What the review of the contribution looked at (2026-12-10): the
/// declarations of real-looking code, and where the walker stops.
#[test]
fn outlines_follow_templates_linkage_blocks_and_conditional_code() {
    let items = |language, source: &str| {
        SyntaxTree::parse(language, source)
            .unwrap()
            .symbols(source)
            .into_iter()
            .map(|s| (s.signature, s.kind, s.depth, s.container))
            .collect::<Vec<_>>()
    };
    let row = |signature: &str, kind, depth, container: Option<&str>| {
        (
            signature.to_string(),
            kind,
            depth,
            container.map(str::to_string),
        )
    };
    let cpp = r#"namespace outer::inner {
template <typename T>
class Stack : public Base<T> {
public:
    explicit Stack(int n) : n_(n) {}
    ~Stack();
    T pop();
    bool operator==(const Stack &other) const;
    enum class Mode { Fast, Slow };
    template <typename U> void each(U f) const;
    typedef T *pointer;
private:
    int n_ = 0;
};

template <typename T>
Stack<T>::~Stack() {}

template <typename T>
T Stack<T>::pop() { return T(); }

int global = 3;
}

extern "C" {
int c_api(void);
}
extern "C" int single(void);

namespace {
int hidden() { return 1; }
}

#if defined(_WIN32)
void win_only();
#else
void posix_only() {}
#endif
"#;
    assert_eq!(
        items(Language::Cpp, cpp),
        [
            row("outer::inner", SymbolKind::Module, 0, None),
            row("Stack", SymbolKind::Class, 1, Some("outer::inner")),
            row("Stack(int n)", SymbolKind::Method, 2, Some("Stack")),
            row("~Stack()", SymbolKind::Method, 2, Some("Stack")),
            row("pop()", SymbolKind::Method, 2, Some("Stack")),
            row(
                "operator==(const Stack &other)",
                SymbolKind::Method,
                2,
                Some("Stack")
            ),
            row("Mode", SymbolKind::Enum, 2, Some("Stack")),
            row("Fast", SymbolKind::Variant, 3, Some("Mode")),
            row("Slow", SymbolKind::Variant, 3, Some("Mode")),
            row("each(U f)", SymbolKind::Method, 2, Some("Stack")),
            row("pointer", SymbolKind::Type, 2, Some("Stack")),
            row("n_", SymbolKind::Field, 2, Some("Stack")),
            // A member defined outside its class is a function of the
            // namespace, by its own name; a variable is not listed.
            row("~Stack()", SymbolKind::Function, 1, Some("outer::inner")),
            row("pop()", SymbolKind::Function, 1, Some("outer::inner")),
            row("c_api(void)", SymbolKind::Function, 0, None),
            row("single(void)", SymbolKind::Function, 0, None),
            // A namespace without a name adds no level.
            row("hidden()", SymbolKind::Function, 0, None),
            row("win_only()", SymbolKind::Function, 0, None),
            row("posix_only()", SymbolKind::Function, 0, None),
        ],
    );
    // A header inside its include guard, a definition in the old style,
    // a function that returns a pointer to a function.
    let c = r#"#ifndef X_H
#define X_H
typedef struct node { struct node *next; } Node, *NodePtr;
typedef int (*compare_fn)(const void *, const void *);
typedef enum { A, B } Letter;
union Value { int i; float f; };
static int counter;
int old_style(a, b)
    int a;
    char *b;
{
    return a;
}
void (*signal(int sig, void (*func)(int)))(int);
#ifdef DEBUG
void dump(void);
#endif
#endif
"#;
    assert_eq!(
        items(Language::C, c),
        [
            row("node", SymbolKind::Struct, 0, None),
            row("next", SymbolKind::Field, 1, Some("node")),
            row("Node", SymbolKind::Type, 0, None),
            row("NodePtr", SymbolKind::Type, 0, None),
            row("compare_fn", SymbolKind::Type, 0, None),
            row("Letter", SymbolKind::Type, 0, None),
            row("A", SymbolKind::Variant, 1, Some("Letter")),
            row("B", SymbolKind::Variant, 1, Some("Letter")),
            row("Value", SymbolKind::Struct, 0, None),
            row("i", SymbolKind::Field, 1, Some("Value")),
            row("f", SymbolKind::Field, 1, Some("Value")),
            row("old_style(a, b)", SymbolKind::Function, 0, None),
            row(
                "signal(int sig, void (*func)(int))",
                SymbolKind::Function,
                0,
                None
            ),
            row("dump(void)", SymbolKind::Function, 0, None),
        ],
    );
}

/// The grammars' own queries through the capture table: which Fleet key
/// each kind of token lands on, and what the queries leave unpainted
/// (not measured against Fleet; `docs/roadmap.md`, "C and C++").
#[test]
fn the_stock_queries_land_on_fleets_keys_and_cpp_has_the_last_word() {
    let painted = |language, source: &str| {
        let tree = SyntaxTree::parse(language, source).unwrap();
        let mut highlighter = Highlighter::new();
        let whole = highlighter.highlight(language, source.as_bytes());
        assert_eq!(
            whole,
            highlighter.highlight_tree(&tree, source, 0..source.len()),
            "{language:?}"
        );
        whole
            .into_iter()
            .map(|span| (source[span.range].to_string(), span.attribute))
            .collect::<Vec<_>>()
    };
    let has = |spans: &[(String, &str)], text: &str, attribute: Option<&str>| {
        let found: Vec<&str> = spans
            .iter()
            .filter(|(t, _)| t == text)
            .map(|(_, a)| *a)
            .collect();
        match attribute {
            Some(attribute) => assert!(found.contains(&attribute), "{text}: {found:?}"),
            None => assert!(found.is_empty(), "{text}: {found:?}"),
        }
    };
    let c = "#define LIMIT 10\n\
             static unsigned long total(struct Point *p, int n) {\n\
             \x20   if (p == NULL) goto out;\n\
             \x20   return p->x + sizeof(n) + 'c' + 0x10 + helper(\"s\");\n\
             out:\n\
             \x20   return true;\n\
             }\n";
    let spans = painted(Language::C, c);
    for (text, attribute) in [
        ("#define", "keyword"),
        ("static", "keyword"),
        ("sizeof", "keyword"),
        ("LIMIT", "identifier.constant"),
        ("NULL", "identifier.constant"),
        ("unsigned long", "identifier.type"),
        ("int", "identifier.type"),
        ("Point", "identifier.type"),
        ("total", "identifier.function.call"),
        ("helper", "identifier.function.call"),
        ("x", "identifier.field"),
        ("n", "identifier.variable"),
        ("->", "punctuation.operator"),
        ("0x10", "number"),
        ("'c'", "number"),
        ("\"s\"", "string"),
        ("out", "identifier.constant"),
    ] {
        has(&spans, text, Some(attribute));
    }
    // What tree-sitter-c's query does not capture, or captures under a
    // name the table has no key for (`@delimiter`).
    for text in ["goto", "true", ";", "(", "{", ","] {
        has(&spans, text, None);
    }

    let cpp = "namespace app {\n\
               class Shape : public Base {\n\
               \x20   virtual int area() const { return this->width_ * 2; }\n\
               \x20   int width_ = 0;\n\
               };\n\
               int Shape::area_of(const Shape &s) { return std::max(1, 2); }\n\
               auto p = nullptr;\n\
               auto raw = R\"(text)\";\n\
               }\n";
    let spans = painted(Language::Cpp, cpp);
    for (text, attribute) in [
        // C++'s own patterns, which come after C's.
        ("namespace", "keyword"),
        ("class", "keyword"),
        ("virtual", "keyword"),
        ("public", "keyword"),
        ("this", "identifier.this"),
        ("nullptr", "identifier.constant"),
        ("auto", "identifier.type"),
        ("area", "identifier.function.call"),
        ("area_of", "identifier.function.call"),
        ("max", "identifier.function.call"),
        ("R\"(text)\"", "string"),
        // C's patterns, which C++'s grammar still answers.
        ("const", "keyword"),
        ("return", "keyword"),
        ("int", "identifier.type"),
        ("Shape", "identifier.type"),
        ("width_", "identifier.field"),
        ("2", "number"),
    ] {
        has(&spans, text, Some(attribute));
    }
    for text in ["app", "std", "::", ";"] {
        has(&spans, text, None);
    }
}
