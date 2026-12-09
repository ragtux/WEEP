mod common;
use common::*;
use weep_vim::*;

#[test]
fn char_and_line() {
    check(&[
        ("|abc", "vld", "|c"),
        ("|abc", "v<Esc>", "|abc"),
        ("a|bc", "vlhd", "a|c"),
        ("a|bc", "vlohd", "|"),
        ("|abc def", "veyP", "ab|cabc def"),
        ("|a\nb\nc", "Vjd", "|c"),
        ("a\n|b\nc", "Vkd", "|c"),
        ("|a\nb\nc", "VGd", "|"),
        ("a|bc\nd", "v$d", "a|d"),
        ("|abc", "vlU", "|ABc"),
        ("|ABC", "vlu", "|abC"),
        ("|abc", "v~", "|Abc"),
        ("|abc", "vlg?", "|noc"),
        ("|a\nb", "VJ", "a| b"),
        ("|a\nb\nc", "VjjJ", "a b| c"),
        ("|a\nb", "VgJ", "a|b"),
        ("|abc", "vlrx", "|xxc"),
        ("|a\nb", "Vjrx", "|x\nx"),
        ("|foo bar", "viwd", "| bar"),
        ("|foo bar", "vawd", "|bar"),
        ("f(|a b)", "vi(d", "f(|)"),
        ("|a\nb\n\nc", "vipd", "|\nc"),
        ("|abc", "vl<Esc>gvd", "|c"),
        ("|a\nb", "Vj>", "    |a\n    b"),
        ("|a\nb", "Vj2>", "        |a\n        b"),
        ("|a\nb", "VjX", "|"),
        ("a|bc\nd", "vD", "|d"),
        ("|ab\ncd", "vjyP", "|ab\ncab\ncd"),
        ("|ab\ncd", "Vyjp", "ab\ncd\n|ab"),
        ("|abc", "vlcx<Esc>", "|xc"),
        ("|a\nb\nc", "VjSx<Esc>", "|x\nc"),
        ("|1 1\n1", "Vj<C-a>", "|2 1\n2"),
        ("|0\n0\n0", "VG<C-a>", "|1\n1\n1"),
        ("|0\n0\n0", "VGg<C-a>", "|1\n2\n3"),
        ("|abc", "vlIx<Esc>", "|xabc"),
        ("|abc", "vlAx<Esc>", "ab|xc"),
        ("|a b c", "v/c<CR>d", "|"),
        ("|abcd", "vjd", "|bcd"),
        ("a|b", "vV<Esc>", "a|b"),
        ("|abc", "vlvx", "a|c"),
    ]);
}

#[test]
fn puts_over_a_selection() {
    check(&[
        ("|foo bar", "yiwwviwp", "foo fo|o"),
        ("|foo bar", "yiwwviwpu", "foo |bar"),
        ("|a\nb", "yyjVp", "a\n|a"),
    ]);
    // `p` over a selection keeps what it replaced; `P` does not.
    let mut r = Run::new("|foo bar");
    r.keys("yiwwviwp");
    assert_eq!(r.vim.registers.get('"').unwrap().text, "bar");
    let mut r = Run::new("|foo bar");
    r.keys("yiwwviwP");
    assert_eq!(r.vim.registers.get('"').unwrap().text, "foo");
}

#[test]
fn blocks() {
    check(&[
        ("|abc\nabc\nabc", "<C-v>jjld", "|c\nc\nc"),
        ("|abc\nabc\nabc", "<C-q>jjld", "|c\nc\nc"),
        ("|abc\nabc", "<C-v>jIx<Esc>", "|xabc\nxabc"),
        ("|abc\n\nabc", "<C-v>jjIx<Esc>", "|xabc\n\nxabc"),
        ("|abc\nabc", "<C-v>jAx<Esc>", "a|xbc\naxbc"),
        ("|abc\na", "<C-v>lljAx<Esc>", "abc|x\na  x"),
        ("|abc\na", "<C-v>jllAx<Esc>", "a|xbc\nax"),
        ("|ab\nabcd", "<C-v>j$Ax<Esc>", "ab|x\nabcdx"),
        ("|abc\nabc", "<C-v>jlcX<Esc>", "|Xc\nXc"),
        ("|abc\nabc", "<C-v>jlrx", "|xxc\nxxc"),
        ("|abc\nabc", "<C-v>jlU", "|ABc\nABc"),
        ("|ab\ncd", "<C-v>jy$p", "ab|a\ncdc"),
        ("|ab\ncd", "<C-v>jyP", "|aab\nccd"),
        ("a|bc\nabcd", "<C-v>j$d", "|a\na"),
        ("a|bc\nabcd", "<C-v>jD", "|a\na"),
        ("|abc\nabc", "<C-v>jlOd", "|c\nc"),
        ("|abc\nabc", "<C-v>jlo<Esc>", "|abc\nabc"),
        ("|a\nb", "<C-v>j>", "    |a\n    b"),
    ]);
}

#[test]
fn select_mode() {
    check(&[
        ("|abc", "ghx<Esc>", "|xbc"),
        ("|abc", "gh<S-Right>x<Esc>", "|xc"),
        ("|abc", "gh<BS><Esc>", "|bc"),
        ("|abc", "gh<Esc>", "|abc"),
        ("|abc", "gh<C-g>d", "|bc"),
        ("|abc", "vl<C-g>x<Esc>", "|xc"),
        ("|a\nb", "gHx<Esc>", "|x\nb"),
    ]);
    let mut r = Run::new("|abc");
    r.keys("gh");
    assert_eq!(r.view.mode_name(), "SELECT");
    assert_eq!(r.view.caret_shape(), CaretShape::Bar);
}

#[test]
fn a_mouse_selection_enters_visual() {
    use weep_text::Selection;
    let mut r = Run::new("|abcdef");
    r.editor
        .cursor
        .set_selections(&r.editor.buffer, vec![Selection { anchor: 1, head: 4 }], 0);
    r.vim
        .observe(&mut r.view, &mut r.editor.buffer, &mut r.editor.cursor);
    assert_eq!(r.view.mode_name(), "VISUAL");
    r.keys("d");
    assert_eq!(r.shown(), "a|ef");
    // A click back to a caret: normal mode.
    r.keys("v");
    r.editor
        .cursor
        .set_selections(&r.editor.buffer, vec![Selection::caret(2)], 0);
    r.vim
        .observe(&mut r.view, &mut r.editor.buffer, &mut r.editor.cursor);
    assert_eq!(r.view.mode_name(), "NORMAL");
}

#[test]
fn selections_drawn() {
    let mut r = Run::new("a|bc\nde");
    r.keys("vl");
    let s = r.editor.cursor.selections();
    assert_eq!((s[0].anchor, s[0].head), (1, 3));
    r.keys("<Esc>Vj");
    let s = r.editor.cursor.selections();
    assert_eq!((s[0].anchor, s[0].head), (0, 6));
    assert_eq!(r.view.mode_name(), "V-LINE");
    r.keys("<Esc>gg<C-v>jl");
    assert_eq!(r.view.mode_name(), "V-BLOCK");
    let s: Vec<(usize, usize)> = r
        .editor
        .cursor
        .selections()
        .iter()
        .map(|s| (s.anchor, s.head))
        .collect();
    assert_eq!(s, vec![(0, 2), (4, 6)]);
}
