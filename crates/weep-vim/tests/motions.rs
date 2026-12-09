mod common;
use common::*;

#[test]
fn words() {
    check(&[
        ("|foo bar baz", "w", "foo |bar baz"),
        ("|foo bar baz", "2w", "foo bar |baz"),
        ("|foo.bar baz", "w", "foo|.bar baz"),
        ("|foo.bar baz", "W", "foo.bar |baz"),
        ("foo bar |baz", "b", "foo |bar baz"),
        ("foo bar |baz", "2b", "|foo bar baz"),
        ("foo.bar |baz", "B", "|foo.bar baz"),
        ("|foo bar", "e", "fo|o bar"),
        ("|foo bar", "ee", "foo ba|r"),
        ("|foo.bar baz", "E", "foo.ba|r baz"),
        ("foo |bar", "ge", "fo|o bar"),
        ("foo.bar |baz", "gE", "foo.ba|r baz"),
        ("|foo\n\nbar", "w", "foo\n|\nbar"),
        ("|foo\n\nbar", "ww", "foo\n\n|bar"),
        ("foo ba|r", "w", "foo ba|r"),
    ]);
}

#[test]
fn rows_and_columns() {
    check(&[
        ("  foo |bar", "0", "|  foo bar"),
        ("  foo |bar", "^", "  |foo bar"),
        ("|foo bar", "$", "foo ba|r"),
        ("|foo bar  ", "g_", "foo ba|r  "),
        ("|abcdef", "4|", "abc|def"),
        ("|abcdef", "gm", "abc|def"),
        ("|a\nb\nc", "j", "a\n|b\nc"),
        ("|a\nb\nc", "5j", "a\nb\n|c"),
        ("a\n|b\nc", "k", "|a\nb\nc"),
        ("abc|d\nx\nabcd", "jj", "abcd\nx\nabc|d"),
        ("a|b\nabcd", "$j", "ab\nabc|d"),
        ("|a\nb\nc", "G", "a\nb\n|c"),
        ("|a\nb\nc\n", "G", "a\nb\n|c\n"),
        ("a\nb\n|c", "gg", "|a\nb\nc"),
        ("|a\nb\nc", "2G", "a\n|b\nc"),
        ("|a\nb\nc", "3gg", "a\nb\n|c"),
        ("|a\nb\nc\nd", "50%", "a\n|b\nc\nd"),
        ("|  a\n  b", "+", "  a\n  |b"),
        ("|  a\n  b", "<CR>", "  a\n  |b"),
        ("  a\n  |b", "-", "  |a\n  b"),
        ("x|  a", "_", "|x  a"),
        ("|a\n  b", "2_", "a\n  |b"),
        ("a|b\ncd", "  ", "ab\nc|d"),
        ("ab\n|cd", "<BS>", "a|b\ncd"),
        ("a|bc", "<Right><Left><Left>", "|abc"),
        ("|a\nb", "<Down>", "a\n|b"),
        ("|abc", "<End>", "ab|c"),
        ("ab|c", "<Home>", "|abc"),
    ]);
}

#[test]
fn finds() {
    check(&[
        ("|a,b,c", "f,", "a|,b,c"),
        ("|a,b,c", "2f,", "a,b|,c"),
        ("|a,b,c", "f,;", "a,b|,c"),
        ("|a,b,c", "f,;,", "a|,b,c"),
        ("|a,b,c", "t,;", "a,|b,c"),
        ("a,b,|c", "F,", "a,b|,c"),
        ("a,b,|c", "2F,", "a|,b,c"),
        ("a,b,c|d", "T,", "a,b,|cd"),
        ("|a,b", "fz", "|a,b"),
    ]);
}

#[test]
fn brackets_paragraphs_sentences() {
    check(&[
        ("|f(a(b)c)", "%", "f(a(b)c|)"),
        ("f(a(b)c|)", "%", "f|(a(b)c)"),
        ("f(a|(b)c)", "%", "f(a(b|)c)"),
        ("f(a, |b)", "[(", "f|(a, b)"),
        ("f(a, |b)", "])", "f(a, b|)"),
        ("{ a { b } |c }", "[{", "|{ a { b } c }"),
        ("|a\nb\n\nc\nd", "}", "a\nb\n|\nc\nd"),
        ("|a\nb\n\nc\nd", "}}", "a\nb\n\nc\n|d"),
        ("a\nb\n\nc\n|d", "{", "a\nb\n|\nc\nd"),
        ("|One. Two. Three.", ")", "One. |Two. Three."),
        ("One. Two. |Three.", "(", "One. |Two. Three."),
        ("|a\n{\nb\n}\n{", "]]", "a\n|{\nb\n}\n{"),
        ("|a\n{\nb\n}\n{", "2]]", "a\n{\nb\n}\n|{"),
    ]);
}

#[test]
fn screen_rows() {
    let mut r = Run::new("|0\n1\n2\n3\n4\n5\n6\n7\n8\n9");
    r.keys_in("L", 2, 5, None);
    assert_eq!(r.shown(), "0\n1\n2\n3\n4\n5\n|6\n7\n8\n9");
    r.keys_in("H", 2, 5, None);
    assert_eq!(r.shown(), "0\n1\n|2\n3\n4\n5\n6\n7\n8\n9");
    r.keys_in("M", 2, 5, None);
    assert_eq!(r.shown(), "0\n1\n2\n3\n|4\n5\n6\n7\n8\n9");
    r.keys_in("2H", 2, 5, None);
    assert_eq!(r.shown(), "0\n1\n2\n|3\n4\n5\n6\n7\n8\n9");
}

#[test]
fn searches() {
    check(&[
        ("|foo bar foo", "*", "foo bar |foo"),
        ("|foo bar foo", "**", "|foo bar foo"),
        ("foo bar |foo", "#", "|foo bar foo"),
        ("|foo foobar foo", "*", "foo foobar |foo"),
        ("|foo foobar", "g*", "foo |foobar"),
        ("|foo bar foo", "/bar<CR>", "foo |bar foo"),
        ("|a b a b", "/b<CR>n", "a b a |b"),
        ("|a b a b", "/b<CR>nN", "a |b a b"),
        ("a b a |b", "?a<CR>", "a b |a b"),
        ("a b a |b", "?a<CR>n", "|a b a b"),
        ("|x foo", "/foo/e<CR>", "x fo|o"),
        ("|x foo", "/foo/e-1<CR>", "x f|oo"),
        ("|x foo", "/foo/s+1<CR>", "x f|oo"),
        ("|a\nfoo\n  b", "/foo/+1<CR>", "a\nfoo\n  |b"),
        ("|a b a", "/b<CR>0//<CR>", "a |b a"),
        ("|ab ab", "/\\(a\\)b<CR>", "ab |ab"),
        ("|a1 b22", "/\\d\\+<CR>", "a|1 b22"),
        ("|a1 b22", "/\\v\\d{2}<CR>", "a1 b|22"),
        ("|x\nfoo", "/^f<CR>", "x\n|foo"),
        ("|a b", "/zzz<CR>", "|a b"),
        ("|a\nb\na", "3/a<CR>", "a\nb\n|a"),
    ]);
}

#[test]
fn search_case_options() {
    let mut r = Run::new("|x Foo foo");
    r.keys(":set ic<CR>/foo<CR>");
    assert_eq!(r.shown(), "x |Foo foo");
    r.keys(":set scs<CR>0/Foo<CR>n");
    assert_eq!(r.shown(), "x |Foo foo");
    r.keys("0/foo\\C<CR>");
    assert_eq!(r.shown(), "x Foo |foo");
    let mut r = Run::new("a |b a");
    r.keys(":set nows<CR>/a<CR>n");
    assert_eq!(r.shown(), "a b |a");
    assert!(r
        .effects
        .iter()
        .any(|e| matches!(e, weep_vim::Effect::Error(m) if m.starts_with("E385"))));
}

#[test]
fn marks_and_jumps() {
    check(&[
        ("|a\nb\nc", "majj'a", "|a\nb\nc"),
        ("a|bc\nd", "majj`a", "a|bc\nd"),
        ("|a\nb\nc", "G''", "|a\nb\nc"),
        ("|a\nb\nc", "G``", "|a\nb\nc"),
        ("|a\nb\nc", "G<C-o>", "|a\nb\nc"),
        ("|a\nb\nc", "G<C-o><C-i>", "a\nb\n|c"),
        ("|a\nb\nc", "G<C-o><Tab>", "a\nb\n|c"),
        ("|a\nb\nc", "jmxggdd'x", "|b\nc"),
        ("a\n|b", "x`.", "|a\n"),
    ]);
}

#[test]
fn upper_case_marks_cross_files() {
    use weep_vim::*;
    let mut vim = Vim::new();
    let mut view = VimView::new();
    let mut a = editor("a\n|b");
    let ctx_a = Context {
        file: Some("/w/a.rs"),
        ..Default::default()
    };
    vim.feed_keys(&mut view, &mut a, &ctx_a, &parse_keys("mA"));
    let mut b = editor("|x");
    let ctx_b = Context {
        file: Some("/w/b.rs"),
        ..Default::default()
    };
    let o = vim.feed_keys(&mut view, &mut b, &ctx_b, &parse_keys("'A"));
    assert!(o.effects.contains(&Effect::OpenAt {
        path: "/w/a.rs".into(),
        offset: 2
    }));
}
