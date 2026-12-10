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
