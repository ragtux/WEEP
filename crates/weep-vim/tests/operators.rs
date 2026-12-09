mod common;
use common::*;

#[test]
fn delete_change_yank() {
    check(&[
        ("|foo bar", "dw", "|bar"),
        ("foo |bar", "dw", "foo| "),
        ("foo |bar\nbaz", "dw", "foo| \nbaz"),
        ("foo |bar\n  baz", "dw", "foo| \n  baz"),
        ("|a b c", "d2w", "|c"),
        ("|a b c", "2dw", "|c"),
        ("|a b c d e", "2d2w", "|e"),
        ("|foo bar", "de", "| bar"),
        ("foo ba|r", "db", "foo |r"),
        ("a|bcd", "d$", "|a"),
        ("ab|cd", "d0", "|cd"),
        ("|a,b,c", "dt,", "|,b,c"),
        ("|a,b,c", "df,", "|b,c"),
        ("|a,b,c", "d2f,", "|c"),
        ("|a\nb\nc", "dj", "|c"),
        ("a\n|b\nc", "dk", "|c"),
        ("|a\nb\nc", "dG", "|"),
        ("a\nb\n|c", "dgg", "|"),
        ("|a\n  b\n\nc", "d}", "|\nc"),
        ("a|b\n  b\n\nc", "d}", "|a\n\nc"),
        ("|foo bar", "cwx<Esc>", "|x bar"),
        ("|foo  bar", "cwx<Esc>", "|x  bar"),
        ("fo|o bar", "cwx<Esc>", "fo|x bar"),
        ("|foo bar", "c2wx<Esc>", "|x"),
        ("|foo bar", "cex<Esc>", "|x bar"),
        ("a|bcd", "Cx<Esc>", "a|x"),
        ("a|bc", "sx<Esc>", "a|xc"),
        ("  a|b\nc", "Sx<Esc>", "  |x\nc"),
        ("  |ab\nc", "ccx<Esc>", "  |x\nc"),
        ("|a\nb\nc", "cjx<Esc>", "|x\nc"),
    ]);
}

#[test]
fn rows() {
    check(&[
        ("|foo bar", "dd", "|"),
        ("a\n|b\nc", "dd", "a\n|c"),
        ("a\nb\n|c", "dd", "a\n|b"),
        ("a\nb\n|c\n", "dd", "a\n|b\n"),
        ("a\n|b\nc\n", "2dd", "|a\n"),
        ("a\n|  b\n  c", "dd", "a\n  |c"),
        ("|a\nb\nc", "5dd", "|"),
        ("|a\nb", "yyp", "a\n|a\nb"),
        ("|a\nb", "yyP", "|a\na\nb"),
        ("a\n|b", "yyp", "a\nb\n|b"),
        ("|a\nb", "ddp", "b\n|a"),
        ("|a\nb", "Yp", "a\n|a\nb"),
        ("|a\nb", "yj2p", "a\n|a\nb\na\nb\nb"),
        ("|a\nb\nc", "yjGp", "a\nb\nc\n|a\nb"),
    ]);
}

#[test]
fn chars_and_puts() {
    check(&[
        ("a|bc", "x", "a|c"),
        ("ab|c", "x", "a|b"),
        ("a|bc", "X", "|bc"),
        ("a|bcd", "2x", "a|d"),
        ("a|bcd", "5x", "|a"),
        ("a|bcd", "D", "|a"),
        ("a|bc", "<Del>", "a|c"),
        ("|foo bar", "yiwP", "fo|ofoo bar"),
        ("|foo bar", "yiw$p", "foo barfo|o"),
        ("|ab", "xp", "b|a"),
        ("|a", "yl3p", "aaa|a"),
        ("|ab", "ylgpx", "a|a"),
        ("|ab", "ylgP", "a|ab"),
        ("|", "p", "|"),
    ]);
}

#[test]
fn text_objects() {
    check(&[
        ("f(a, |b)", "di(", "f(|)"),
        ("f(a, |b)", "dib", "f(|)"),
        ("f(a, |b)", "da(", "|f"),
        ("f(a, (|b))", "d2i(", "f(|)"),
        ("x[|1, 2]", "ci[0<Esc>", "x[|0]"),
        ("{ |a }", "di{", "{|}"),
        ("fn f() {\n    |a;\n    b;\n}", "di{", "fn f() {\n|}"),
        ("fn f() {\n    |a;\n}", "ci{x<Esc>", "fn f() {\n    |x\n}"),
        ("x = \"a |b\"", "ci\"z<Esc>", "x = \"|z\""),
        ("x = \"a |b\" + 1", "da\"", "x = |+ 1"),
        ("x = 'a|b'", "di'", "x = '|'"),
        ("foo |bar baz", "diw", "foo | baz"),
        ("foo |bar baz", "daw", "foo |baz"),
        ("foo |bar", "daw", "fo|o"),
        ("foo |bar.baz qux", "diW", "foo | qux"),
        ("<a>|x</a>", "dit", "<a>|</a>"),
        ("<a><b>|x</b></a>", "d2it", "<a>|</a>"),
        ("<a>|x</a>", "dat", "|"),
        ("|a\nb\n\nc", "dap", "|c"),
        ("|a\nb\n\nc", "dip", "|\nc"),
        ("One. |Two. Three.", "dis", "One. | Three."),
        ("One. |Two. Three.", "das", "One. |Three."),
        ("a <|b> c", "di<", "a <|> c"),
        ("f(a, |b)", "yi(P", "f(a, |ba, b)"),
    ]);
}

#[test]
fn case_shift_join_replace() {
    check(&[
        ("|foo bar", "gUiw", "|FOO bar"),
        ("|Foo", "g~~", "|fOO"),
        ("|Foo", "g~g~", "|fOO"),
        ("|FOO bar", "guu", "|foo bar"),
        ("|abc", "gUU", "|ABC"),
        ("|abc", "gUgU", "|ABC"),
        ("|abc", "g??", "|nop"),
        ("|abc", "g?iw", "|nop"),
        ("|aBc", "~", "A|Bc"),
        ("|abc", "3~", "AB|C"),
        ("|abc", "10~", "AB|C"),
        ("|a\nb", ">>", "    |a\nb"),
        ("|a\nb", "2>>", "    |a\n    b"),
        ("|a\nb", ">j", "    |a\n    b"),
        ("    |a", "<<", "|a"),
        ("  |a", "<<", "|a"),
        ("|a\n\nb", ">2j", "    |a\n\n    b"),
        ("|a\nb\nc\nd", "3J", "a b| c\nd"),
        ("|a\nb\nc\nd", "J", "a| b\nc\nd"),
        ("|a\n  b", "J", "a| b"),
        ("|a\n)", "J", "a|)"),
        ("|a \nb", "J", "a |b"),
        ("|a\nb", "gJ", "a|b"),
        ("|a\n  b", "gJ", "a|  b"),
        ("|a\n  b\n  c", "3gJ", "a  b|  c"),
        ("a\n|b", "J", "a\n|b"),
        ("|abc", "rx", "|xbc"),
        ("|abc", "3rx", "xx|x"),
        ("|ab", "3rx", "|ab"),
        ("a|bc", "r<CR>", "a\n|c"),
    ]);
}

#[test]
fn numbers() {
    check(&[
        ("x |9 y", "<C-a>", "x 1|0 y"),
        ("|x 9", "5<C-x>", "x |4"),
        ("|x 1", "<C-x><C-x>", "x -|1"),
        ("|x -1", "2<C-a>", "x |1"),
        ("|0x0f", "<C-a>", "0x1|0"),
        ("|0xFF", "<C-a>", "0x10|0"),
        ("|a 1 2", "w<C-a>w<C-a>", "a 2 |3"),
        ("|9", "<C-a>.", "1|1"),
        ("|9", "<C-a>3.", "1|3"),
        ("|abc", "<C-a>", "|abc"),
    ]);
}

#[test]
fn undo_redo_line_undo() {
    check(&[
        ("|foo bar", "dwu", "|foo bar"),
        ("|a", "ix<Esc>u", "|a"),
        ("|a", "ixyz<Esc>u", "|a"),
        ("|foo bar", "dwu<C-r>", "|bar"),
        ("|foo bar", "cwx<Esc>u", "|foo bar"),
        ("|a b c", "dwdwuu", "|a b c"),
        ("|a b c", "dwdw2u", "|a b c"),
        ("|abc", "xxU", "|abc"),
        ("|abc", "xxUU", "|c"),
        ("|a\nb", "2ox<Esc>u", "|a\nb"),
        ("|a\nb", ":s/a/x/<CR>u", "|a\nb"),
    ]);
}

#[test]
fn registers() {
    check(&[
        ("|foo bar", "\"ayiww\"Ayiw$\"ap", "foo barfooba|r"),
        ("|a b", "yiww\"_dwP", "a|a "),
        ("|a\nb", "dddd\"2p", "\n|a"),
        ("|a\nb", "dd\"1p", "b\n|a"),
        ("|ab cd", "yiwwdiw\"0P", "aba|b "),
        ("|ab cd", "xw\"-P", "b |acd"),
        ("|a", "ix<Esc>\".p", "x|xa"),
        ("|a", ":s/a/b/<CR>\":p", "bs/a/b|/"),
        ("|abc", "/b<CR>\"/P", "a|bbc"),
        ("|x", "\"%P", "/w/main.r|sx"),
    ]);
}

#[test]
fn dot_repeats() {
    check(&[
        ("|a b c", "dw.", "|c"),
        ("|a\nb\nc", "dd.", "|c"),
        ("|abc abc", "cwx<Esc>w.", "x |x"),
        ("|a\nb", "Ax<Esc>j.", "ax\nb|x"),
        ("|abcdef", "2x3.", "|f"),
        ("|abcdef", "2x.", "|ef"),
        ("|a\nb\nc", "A;<Esc>j.j.", "a;\nb;\nc|;"),
        ("|x", "3ia<Esc>", "aa|ax"),
        ("|x", "ia<Esc>3.", "aa|aax"),
        ("|a\nb\nc\nd", "J.", "a b| c\nd"),
        ("|a b", ">>.", "        |a b"),
        ("|aaaa", "rx.", "|xaaa"),
        ("|aaaa", "rxl.", "x|xaa"),
        ("|abc", "~.", "AB|c"),
        ("|ab ab", "gUiww.", "AB |AB"),
        ("|abcdef", "vlxl.", "c|f"),
        ("|a\nb\nc\nd\ne", "Vjd.", "|e"),
        ("|a a a", ":s/a/b/<CR>&", "|b b a"),
        ("|x\ny", "ofoo<Esc>j.", "x\nfoo\ny\nfo|o"),
        ("|a,b,c", "dt,.", "|,c"),
        ("|a,b,c", "df,.", "|c"),
        ("|foo foo", "/foo<CR>N", "|foo foo"),
    ]);
}

#[test]
fn macros() {
    check(&[
        ("|a\nb\nc", "qaA!<Esc>jq2@a", "a!\nb!\nc|!"),
        ("|a\nb\nc", "qaA!<Esc>jq@a@@", "a!\nb!\nc|!"),
        ("|1\n2\n3", "qq<C-a>jq5@q", "2\n3\n|4"),
        ("|a b c d", "qwdwq2@w", "|d"),
        ("|a\nb", "qaxjq:2<CR>@a", "|\n"),
        ("|x x x", "qa:s/x/y/<CR>q@:", "|y y x"),
    ]);
    let mut r = Run::new("|a");
    r.keys("qa");
    assert_eq!(r.vim.recording(), Some('A'));
    r.keys("ix<Esc>q");
    assert_eq!(r.vim.recording(), None);
    assert_eq!(r.vim.registers.get('a').unwrap().text, "ix\x1b");
    // `qA` appends to the macro in `a`.
    r.keys("qAxq");
    assert_eq!(r.vim.registers.get('a').unwrap().text, "ix\x1bx");
    let mut r = Run::new("|abcd");
    r.keys("qaxqqAxq@a");
    assert_eq!(r.shown(), "|");
    // A macro is a register's text: yanked, edited, run.
    let mut r = Run::new("|x\nabc");
    r.keys("\"ay$j@a");
    assert_eq!(r.shown(), "x\n|bc");
}
