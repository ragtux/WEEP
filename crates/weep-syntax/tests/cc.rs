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
                ("coord", "identifier.function.declaration"),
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
                ("width()", "identifier.function.declaration"),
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
            // A pointer to a function is a variable.
            ("callback".into(), SymbolKind::Variable, 0),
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
            // A member defined outside its class is a method by its own
            // name where it is written, its qualifier its container (the
            // outline lays it under the class, the test below).
            row(
                "Stack<T>::~Stack()",
                SymbolKind::Method,
                1,
                Some("Stack<T>")
            ),
            row("Stack<T>::pop()", SymbolKind::Method, 1, Some("Stack<T>")),
            row("global", SymbolKind::Variable, 1, Some("outer::inner")),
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
            row("counter", SymbolKind::Variable, 0, None),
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

/// The variables and constants of a file and of a namespace, each
/// declarator a row, and the macros; a function's own variables, its
/// parameters and an include guard's name are none.
#[test]
fn variables_constants_and_macros_are_symbols() {
    let items = |language, source: &str| {
        SyntaxTree::parse(language, source)
            .unwrap()
            .symbols(source)
            .into_iter()
            .map(|s| (s.signature, s.kind, s.depth))
            .collect::<Vec<_>>()
    };
    let row = |signature: &str, kind, depth| (signature.to_string(), kind, depth);
    let c = r#"#ifndef LIST_H
#define LIST_H
#define LIMIT 10
#define MAX(a, b) ((a) > (b) ? (a) : (b))
#define EMPTY

extern int shared;
static const char *names[] = {"a", "b"};
const double ratio = 1.5;
int width = 3, *cursor, table[LIMIT];
struct point { int x; } origin = {0};
struct point corner;
void (*on_exit_hook)(int code);

int sum(int n) {
    int total = 0;
    static int calls;
    return total + n + calls;
}
#endif
"#;
    assert_eq!(
        items(Language::C, c),
        [
            row("LIMIT", SymbolKind::Macro, 0),
            row("MAX(a, b)", SymbolKind::Macro, 0),
            row("EMPTY", SymbolKind::Macro, 0),
            row("shared", SymbolKind::Variable, 0),
            row("names", SymbolKind::Constant, 0),
            row("ratio", SymbolKind::Constant, 0),
            row("width", SymbolKind::Variable, 0),
            row("cursor", SymbolKind::Variable, 0),
            row("table", SymbolKind::Variable, 0),
            row("point", SymbolKind::Struct, 0),
            row("x", SymbolKind::Field, 1),
            row("origin", SymbolKind::Variable, 0),
            row("corner", SymbolKind::Variable, 0),
            row("on_exit_hook", SymbolKind::Variable, 0),
            row("sum(int n)", SymbolKind::Function, 0),
        ],
    );
    let cpp = r#"#pragma once
#define APP_VERSION "1.2"
namespace app {
constexpr int kLimit = 8;
inline bool verbose = false;
extern Config *config;
class Counter {
    static int count;
    int value = 0;
};
int Counter::count = 0;
}
static std::vector<int> cache;
"#;
    assert_eq!(
        items(Language::Cpp, cpp),
        [
            row("APP_VERSION", SymbolKind::Macro, 0),
            row("app", SymbolKind::Module, 0),
            row("kLimit", SymbolKind::Constant, 1),
            row("verbose", SymbolKind::Variable, 1),
            row("config", SymbolKind::Variable, 1),
            row("Counter", SymbolKind::Class, 1),
            // A class's variables are its fields; a static one's
            // definition outside the class is no second row.
            row("count", SymbolKind::Field, 2),
            row("value", SymbolKind::Field, 2),
            row("cache", SymbolKind::Variable, 0),
        ],
    );
    // A macro is found by the tool and by Goto and is no declaration.
    let symbols = SyntaxTree::parse(Language::C, c).unwrap().symbols(c);
    let limit = symbols.iter().find(|s| s.name == "LIMIT").unwrap();
    assert!(limit.shows.tool && limit.shows.goto && !limit.shows.declared);
    assert_eq!(&c[limit.range.clone()], "LIMIT");
}

/// Operators and conversion operators are methods named as written.
#[test]
fn operators_are_methods_by_their_written_names() {
    let source = r#"struct Money {
    operator bool() const;
    explicit operator   double() const { return cents / 100.0; }
    Money operator+(const Money &other) const;
    Money &operator+=(const Money &other);
    long operator()(int scale) const;
    char &operator[](int at);
    long cents;
};
Money::operator bool() const { return cents != 0; }
bool operator<(const Money &a, const Money &b);
"#;
    let symbols = SyntaxTree::parse(Language::Cpp, source)
        .unwrap()
        .symbols(source);
    let rows: Vec<_> = symbols
        .iter()
        .filter(|s| s.shows.goto)
        .map(|s| (s.name.as_str(), s.signature.as_str(), s.kind, s.depth))
        .collect();
    assert_eq!(
        rows,
        [
            ("Money", "Money", SymbolKind::Struct, 0),
            // `operator bool`'s declaration gave way to its definition.
            (
                "operator double",
                "operator double()",
                SymbolKind::Method,
                1
            ),
            (
                "operator+",
                "operator+(const Money &other)",
                SymbolKind::Method,
                1
            ),
            (
                "operator+=",
                "operator+=(const Money &other)",
                SymbolKind::Method,
                1
            ),
            ("operator()", "operator()(int scale)", SymbolKind::Method, 1),
            ("operator[]", "operator[](int at)", SymbolKind::Method, 1),
            ("cents", "cents", SymbolKind::Field, 1),
            (
                "operator bool",
                "Money::operator bool()",
                SymbolKind::Method,
                0
            ),
            (
                "operator<",
                "operator<(const Money &a, const Money &b)",
                SymbolKind::Function,
                0
            ),
        ],
    );
    // Goto selects the name as written, up to the type's end.
    let cast = symbols
        .iter()
        .find(|s| s.name == "operator double")
        .unwrap();
    assert_eq!(&source[cast.range.clone()], "operator   double");
}

/// A member defined outside its class: under the class in the outline
/// where the file declares the class, its declaration in the class's body
/// in no list, and found by the caret where it is written.
#[test]
fn members_defined_outside_their_class_stand_under_it() {
    let source = r#"namespace geo {
class Shape {
public:
    Shape();
    ~Shape();
    void draw() const;
    void scale(double);
    void scale(double x, double y);
    int sides() const { return 0; }
private:
    double width_;
};

template <class T>
class Box {
    void put(T value);
};

int helper();
}

namespace geo {
Shape::Shape() {}
Shape::~Shape() {}
void Shape::scale(double x, double y) {}
void Shape::scale(double factor) {}
template <class T> void Box<T>::put(T value) {}
}

void geo::Shape::draw() const {}
int geo::helper() { return 1; }
void Elsewhere::run() {}
int main() { return 0; }
"#;
    let tree = SyntaxTree::parse(Language::Cpp, source).unwrap();
    let symbols = tree.symbols(source);
    let outline = weep_syntax::symbols::outline(&symbols);
    let rows: Vec<_> = outline
        .iter()
        .map(|s| (s.signature.as_str(), s.kind, s.depth))
        .collect();
    assert_eq!(
        rows,
        [
            ("geo", SymbolKind::Module, 0),
            ("Shape", SymbolKind::Class, 1),
            // Its own rows first: what is defined in the body.
            ("sides()", SymbolKind::Method, 2),
            ("width_", SymbolKind::Field, 2),
            // Then the definitions from outside, in the file's order.
            ("Shape()", SymbolKind::Method, 2),
            ("~Shape()", SymbolKind::Method, 2),
            ("scale(double x, double y)", SymbolKind::Method, 2),
            ("scale(double factor)", SymbolKind::Method, 2),
            ("draw()", SymbolKind::Method, 2),
            ("Box", SymbolKind::Class, 1),
            ("put(T value)", SymbolKind::Method, 2),
            // A declaration with no definition in the file stays.
            ("helper()", SymbolKind::Function, 1),
            // The namespace's second block.
            ("geo", SymbolKind::Module, 0),
            // A namespace's function defined by its qualified name is a
            // function; a class the file does not declare keeps its
            // member where it is written, qualified.
            ("geo::helper()", SymbolKind::Function, 0),
            ("Elsewhere::run()", SymbolKind::Method, 0),
            ("main()", SymbolKind::Function, 0),
        ],
    );
    // Goto finds each member once, at its definition.
    let found = weep_syntax::symbols::searched(&symbols);
    let draws: Vec<_> = found.iter().filter(|s| s.name == "draw").collect();
    assert_eq!(draws.len(), 1);
    assert_eq!(draws[0].container.as_deref(), Some("geo::Shape"));
    assert_eq!(
        draws[0].range.start,
        source.find("Shape::draw").unwrap() + "Shape::".len()
    );
    assert_eq!(found.iter().filter(|s| s.name == "scale").count(), 2);
    assert_eq!(found.iter().filter(|s| s.name == "put").count(), 1);
    // The whole list stays in source order, for the crumb.
    assert!(symbols.windows(2).all(|w| w[0].start <= w[1].start));
    let crumb = |needle: &str| {
        weep_syntax::symbols::crumb_at(&symbols, source.find(needle).unwrap() + 1).unwrap()
    };
    assert_eq!(crumb("void Shape::scale(double factor)"), "scale");
    assert_eq!(crumb("void draw() const;"), "Shape");
    // The tool's tree nests them, and the caret in a definition selects
    // its row; in the class's body it selects by the rows written there.
    let tree = weep_syntax::outline::Outline::new(&outline);
    let at = |needle: &str| {
        let ix = tree.at(&outline, source.find(needle).unwrap() + 1).unwrap();
        outline[ix].signature.as_str()
    };
    let shape = outline.iter().position(|s| s.name == "Shape").unwrap();
    assert_eq!(tree.nodes[shape].children.len(), 7);
    assert_eq!(at("void geo::Shape::draw"), "draw()");
    assert_eq!(at("Shape::~Shape() {}"), "~Shape()");
    assert_eq!(at("void Box<T>::put"), "put(T value)");
    assert_eq!(at("int sides()"), "sides()");
    // Before the first row written in the body: the class itself.
    assert_eq!(at("void draw() const;"), "Shape");
    assert_eq!(at("double width_"), "width_");
    assert_eq!(at("int main"), "main()");
    assert_eq!(at("int geo::helper"), "geo::helper()");
}

/// The spans of `source`, the whole text's and the tree's alike, as each
/// one's text and key.
fn painted(language: Language, source: &str) -> Vec<(String, &'static str)> {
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
        .collect()
}

/// `source`'s spans as their bytes and keys, the tree's checked against
/// the whole text's.
fn placed(language: Language, source: &str) -> Vec<(usize, usize, &'static str)> {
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
        .map(|span| (span.range.start, span.range.end, span.attribute))
        .collect()
}

/// The key painted where `needle` first stands in `source` (its first
/// byte); None when nothing paints it.
fn key_at(
    spans: &[(usize, usize, &'static str)],
    source: &str,
    needle: &str,
) -> Option<&'static str> {
    let at = source
        .find(needle)
        .unwrap_or_else(|| panic!("no {needle:?}"));
    let found: Vec<&'static str> = spans
        .iter()
        .filter(|(start, end, _)| *start <= at && at < *end)
        .map(|(_, _, key)| *key)
        .collect();
    assert!(found.len() <= 1, "{needle}: {found:?}");
    found.first().copied()
}

/// The grammars' own queries through the capture table, with WEEP's
/// patterns after them: which Fleet key each kind of token lands on, and
/// what is left unpainted (`docs/fleet-probe.md`, "C and C++: the colours
/// of a file").
#[test]
fn the_queries_land_on_fleets_keys_and_cpp_has_the_last_word() {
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
        ("#define", "metadata"),
        ("static", "keyword"),
        ("sizeof", "keyword"),
        ("goto", "keyword"),
        ("true", "keyword"),
        ("LIMIT", "identifier.variable"),
        ("10", "number"),
        ("unsigned long", "identifier.type"),
        ("int", "identifier.type"),
        ("Point", "identifier.type"),
        ("total", "identifier.function.declaration"),
        ("helper", "identifier.function.call"),
        ("x", "identifier.field"),
        ("n", "identifier.variable"),
        ("->", "punctuation.operator"),
        ("0x10", "number"),
        ("'c'", "number"),
        ("\"s\"", "string"),
    ] {
        has(&spans, text, Some(attribute));
    }
    // What no pattern captures, or captures under a name the table has no
    // key for (`@delimiter`, WEEP's `@plain`).
    for text in ["NULL", "out", ";", "(", "{", ","] {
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
        ("nullptr", "keyword"),
        ("auto", "identifier.type"),
        ("area", "identifier.function.declaration"),
        ("area_of", "identifier.function.declaration"),
        ("max", "identifier.function.call"),
        ("R\"(text)\"", "string"),
        ("app", "identifier.type"),
        ("std", "identifier.type"),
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
    for text in ["::", ";"] {
        has(&spans, text, None);
    }
}

/// Every row of the comparison with Fleet 1.48 (`docs/fleet-probe.md`,
/// "C and C++: the colours of a file"), on a C text: what Fleet paints
/// apart from the stock queries, and beside each what was alike and has
/// to stay so.
#[test]
fn c_is_painted_as_fleet_paints_it() {
    let c = r#"#include <stdio.h>
#include "list.h"
#define LIMIT 10
#define SCALE 1.5f
#define NAME "list"
#define MAX(a, b) ((a) > (b) ? (a) : (b))
#pragma once
#ifdef DEBUG
#endif

enum colour { RED, green = 2 };

struct node {
    int value;
    struct node *next;
    char tag[4];
};

static int count(const struct node *list);

int count(const struct node *list) {
    int n = 0;
    struct node first = { .value = 1 };
    while (list != NULL) {
        if (n > LIMIT) goto done;
        n = MAX(n, list->value) + RED;
        list = list->next;
    }
done:
    printf("%d\n", n);
    return true ? n : 'c';
}
"#;
    let spans = placed(Language::C, c);
    let key = |needle: &str| key_at(&spans, c, needle);
    // The preprocessor's words.
    assert_eq!(key("#include <"), Some("metadata"));
    assert_eq!(key("#define LIMIT"), Some("metadata"));
    assert_eq!(key("#define MAX"), Some("metadata"));
    assert_eq!(key("#pragma"), Some("metadata"));
    assert_eq!(key("#ifdef"), Some("metadata"));
    assert_eq!(key("#endif"), Some("metadata"));
    assert_eq!(key("<stdio.h>"), Some("string"));
    assert_eq!(key("\"list.h\""), Some("string"));
    // A macro's name where it is defined is a name like any other, a
    // function-like one too; a value that is one number is a number.
    assert_eq!(key("LIMIT 10"), Some("identifier.variable"));
    assert_eq!(key("MAX(a, b)"), Some("identifier.variable"));
    assert_eq!(key("10\n"), Some("number"));
    assert_eq!(key("1.5f"), Some("number"));
    assert_eq!(key("\"list\""), None);
    assert_eq!(key("((a)"), None);
    // An upper-case name where it is used, and `NULL`.
    assert_eq!(key("LIMIT) goto"), Some("identifier.variable"));
    assert_eq!(key("RED;"), Some("identifier.variable"));
    assert_eq!(key("NULL"), None);
    // A macro's call is a call; an enumerator is a constant where it is
    // declared, whatever its case.
    assert_eq!(key("MAX(n"), Some("identifier.function.call"));
    assert_eq!(key("printf"), Some("identifier.function.call"));
    assert_eq!(key("RED,"), Some("identifier.constant"));
    assert_eq!(key("green"), Some("identifier.constant"));
    // A function's name where it is declared and where it is defined.
    assert_eq!(
        key("count(const struct node *list);"),
        Some("identifier.function.declaration")
    );
    assert_eq!(
        key("count(const struct node *list) {"),
        Some("identifier.function.declaration")
    );
    // A field: plain where it is declared, a field where it is read.
    assert_eq!(key("value;"), None);
    assert_eq!(key("next;\n    char"), None);
    assert_eq!(key("tag[4]"), None);
    assert_eq!(key("value) + RED"), Some("identifier.field"));
    assert_eq!(key("next;\n    }"), Some("identifier.field"));
    assert_eq!(key("value = 1"), Some("identifier.field"));
    // Labels, and the words the stock query leaves out.
    assert_eq!(key("done;"), None);
    assert_eq!(key("done:"), None);
    assert_eq!(key("goto"), Some("keyword"));
    assert_eq!(key("true"), Some("keyword"));
    // Alike before, and still.
    assert_eq!(key("enum"), Some("keyword"));
    assert_eq!(key("static"), Some("keyword"));
    assert_eq!(key("while"), Some("keyword"));
    assert_eq!(key("int value"), Some("identifier.type"));
    assert_eq!(key("node {"), Some("identifier.type"));
    assert_eq!(key("colour"), Some("identifier.type"));
    assert_eq!(key("\"%d\\n\""), Some("string"));
    assert_eq!(key("0;"), Some("number"));
    assert_eq!(key("'c'"), Some("number"));
    assert_eq!(key("n = 0"), Some("identifier.variable"));

    // C23's `nullptr`, and `auto` as C has it.
    let c23 = "auto int *p = nullptr; register int r; bool no = false;";
    let spans = placed(Language::C, c23);
    for word in ["auto", "nullptr", "register", "false"] {
        assert_eq!(key_at(&spans, c23, word), Some("keyword"), "{word}");
    }
}

/// The same on a C++ text.
#[test]
fn cpp_is_painted_as_fleet_paints_it() {
    let cpp = r#"#include <vector>
#define LIMIT 10

namespace app {

template <typename T>
class Shape : public Base<T> {
public:
    explicit Shape(int width) : width_(width) {}
    Shape(int width, int height);
    ~Shape();
    virtual double area() const { return this->width_ * 2.0; }
    bool operator==(const Shape &other) const;
    static int count();
private:
    int width_ = 0;
    Shape *next_;
    std::vector<T> items_;
};

template <typename T>
Shape<T>::~Shape() {}

Circle::Circle(int r) : Shape(r) {}
Circle::~Circle() {}

double Circle::area() const {
    auto size = static_cast<double>(LIMIT);
    void *nothing = nullptr;
    bool ok = true;
    if (!ok) goto done;
    size = std::max(size, other.area());
done:
    return size + helper(1) + NULL;
}

int main() { return 0; }

}
"#;
    let spans = placed(Language::Cpp, cpp);
    let key = |needle: &str| key_at(&spans, cpp, needle);
    assert_eq!(key("#include"), Some("metadata"));
    assert_eq!(key("<vector>"), Some("string"));
    assert_eq!(key("#define"), Some("metadata"));
    assert_eq!(key("LIMIT 10"), Some("identifier.variable"));
    assert_eq!(key("10\n"), Some("number"));
    assert_eq!(key("LIMIT)"), Some("identifier.variable"));
    assert_eq!(key("NULL"), None);
    // A namespace's name, in lower case too, and a class's before `::`.
    assert_eq!(key("app"), Some("identifier.type"));
    assert_eq!(key("std::vector"), Some("identifier.type"));
    assert_eq!(key("std::max"), Some("identifier.type"));
    assert_eq!(key("Circle::Circle"), Some("identifier.type"));
    // Constructors and destructors, in the class and outside it.
    assert_eq!(key("Shape(int width) :"), Some("identifier.type"));
    assert_eq!(key("Shape(int width, int height)"), Some("identifier.type"));
    assert_eq!(key("~Shape();"), Some("identifier.type"));
    assert_eq!(key("Shape();"), Some("identifier.type"));
    assert_eq!(key("~Shape() {}"), Some("identifier.type"));
    assert_eq!(key("Circle(int r)"), Some("identifier.type"));
    assert_eq!(key("~Circle"), Some("identifier.type"));
    assert_eq!(key("Circle() {}"), Some("identifier.type"));
    // Declared functions and methods.
    assert_eq!(
        key("area() const {"),
        Some("identifier.function.declaration")
    );
    assert_eq!(key("count()"), Some("identifier.function.declaration"));
    assert_eq!(
        key("area() const {\n    auto"),
        Some("identifier.function.declaration")
    );
    assert_eq!(key("main"), Some("identifier.function.declaration"));
    // Calls.
    assert_eq!(key("max("), Some("identifier.function.call"));
    assert_eq!(key("area());"), Some("identifier.function.call"));
    assert_eq!(key("helper"), Some("identifier.function.call"));
    // A field: plain where declared and where initialised, a field read.
    assert_eq!(key("width_(width)"), None);
    assert_eq!(key("width_ = 0"), None);
    assert_eq!(key("next_"), None);
    assert_eq!(key("items_"), None);
    assert_eq!(key("width_ * 2.0"), Some("identifier.field"));
    // The words.
    for word in [
        "operator",
        "static_cast",
        "nullptr",
        "true",
        "goto",
        "explicit",
        "virtual",
        "template",
        "typename",
        "class",
        "const",
    ] {
        assert_eq!(key(word), Some("keyword"), "{word}");
    }
    assert_eq!(key("done;"), None);
    assert_eq!(key("done:"), None);
    // Alike before, and still.
    assert_eq!(key("this"), Some("identifier.this"));
    assert_eq!(key("double area"), Some("identifier.type"));
    assert_eq!(key("auto"), Some("identifier.type"));
    assert_eq!(key("Shape :"), Some("identifier.type"));
    assert_eq!(key("vector<T>"), Some("identifier.type"));
    assert_eq!(key("2.0"), Some("number"));
    assert_eq!(key("size ="), Some("identifier.variable"));
    // Left as it was: a template's parameter where it is used is a type
    // to the tree (Fleet leaves it the text's colour).
    assert_eq!(key("T> items_"), Some("identifier.type"));

    for cast in ["dynamic_cast", "const_cast", "reinterpret_cast"] {
        let text = format!("auto v = {cast}<int *>(p);");
        let spans = placed(Language::Cpp, &text);
        assert_eq!(key_at(&spans, &text, cast), Some("keyword"), "{cast}");
    }
}
