//! What the app sees: multiple carets, keys taken or left, the clipboard,
//! scrolling, Fleet's Ctrl chords.

mod common;
use common::*;
use weep_vim::*;

#[test]
fn every_caret() {
    check(&[
        ("|ab\n|cd", "x", "|b\n|d"),
        ("|ab\n|cd", "Ax<Esc>", "ab|x\ncd|x"),
        ("|ab\n|cd", "ix<Esc>", "|xab\n|xcd"),
        ("|ab\n|cd", "ix<Esc><Esc>", "|xab\nxcd"),
        ("|a b\n|c d", "dw", "|b\n|d"),
        ("|a b\n|c d", "w", "a |b\nc |d"),
        ("|a b\n|c d", "e", "a |b\nc |d"),
        ("|a b\n|c d", "$", "a |b\nc |d"),
        ("|ab\n|cd", "~", "A|b\nC|d"),
        ("|a b\n|c d", "yiw$p", "a b|a\nc d|c"),
        ("|a b\n|c d", "yiw$p0P", "|aa ba\n|cc dc"),
        ("|a\nx\n|b", "ox<Esc>", "a\n|x\nx\nb\n|x"),
        ("|a\n|b", "rx", "|x\n|x"),
        ("|1\n|5", "<C-a>", "|2\n|6"),
        ("|ab\n|cd", "vd", "|b\n|d"),
        ("|ab\n|cd", "vlU", "|AB\n|CD"),
        ("|ab\n|cd", "Rx<Esc>", "|xb\n|xd"),
        ("|a b\n|c d", "cwx<Esc>", "|x b\n|x d"),
        ("|a b\n|c d", "cwx<Esc>w.", "x |x\nx |x"),
        ("|a\nb\n|c\nd", "J", "a| b\nc| d"),
        ("|ab\n|cd", "ix<C-w>y<Esc>", "|yab\n|ycd"),
        ("|ab\n|cd", "u", "|ab\n|cd"),
        ("|ab\n|cd", "xu", "|ab\n|cd"),
    ]);
}

#[test]
fn escapes() {
    // The first Escape leaves insert mode with the carets, the second
    // takes the extra carets away, a third is the app's.
    let mut r = Run::new("|ab\n|cd");
    r.keys("i<Esc>");
    assert_eq!(r.view.mode_name(), "NORMAL");
    assert_eq!(r.editor.cursor.selections().len(), 2);
    r.keys("<Esc>");
    assert!(r.consumed);
    assert_eq!(r.editor.cursor.selections().len(), 1);
    r.keys("<Esc>");
    assert!(!r.consumed);
    // An Escape with keys pending only drops them.
    r.keys("d<Esc>");
    assert!(r.consumed && r.view.pending_keys().is_empty());
}

#[test]
fn keys_left_to_the_app() {
    let mut r = Run::new("|a");
    r.keys("<C-s>");
    assert!(!r.consumed);
    r.keys("<C-l>");
    assert!(!r.consumed);
    r.keys("<A-x>");
    assert!(!r.consumed);
    r.keys("<C-d>");
    assert!(r.consumed);
    // A printable key with no meaning is the engine's: a beep.
    r.keys("\\");
    assert!(r.consumed);
    assert_eq!(r.effects, vec![Effect::Beep]);
    for c in FLEET_CTRL_CHORDS {
        assert!(ENGINE_CTRL_CHORDS.contains(c), "{c}");
    }
    assert!(!FLEET_CTRL_CHORDS.contains(&'v'));
}

#[test]
fn clipboard() {
    let mut r = Run::new("|ab\ncd");
    r.keys("\"+yy");
    assert_eq!(r.effects, vec![Effect::ClipboardWrite("ab\n".into())]);
    r.keys("\"*yiw");
    assert_eq!(r.effects, vec![Effect::ClipboardWrite("ab".into())]);
    let mut r = Run::new("|ab\ncd");
    r.keys_in("j\"+p", 0, 40, Some("xy\n"));
    assert_eq!(r.shown(), "ab\ncd\n|xy");
    r.keys_in("\"*P", 0, 40, Some("Q"));
    assert_eq!(r.shown(), "ab\ncd\n|Qxy");
    r.keys_in(":set clipboard=unnamedplus<CR>yiw", 0, 40, None);
    assert!(r.effects.contains(&Effect::ClipboardWrite("Qxy".into())));
    r.keys_in("p", 0, 40, Some("Z"));
    assert_eq!(r.shown(), "ab\ncd\nQ|Zxy");
    // The clipboard holding this yank keeps its rows and carets.
    let mut r = Run::new("|a\n|b");
    r.keys_in(":set cb=unnamed<CR>yiw$", 0, 40, None);
    let text = r.vim.registers.get('"').unwrap().text;
    r.keys_in("p", 0, 40, Some(&text));
    assert_eq!(r.shown(), "a|a\nb|b");
}

#[test]
fn scrolling() {
    let text: String = (0..100).map(|i| format!("  {i}\n")).collect();
    let mut r = Run::new(&format!("|{text}"));
    r.keys_in("<C-d>", 0, 20, None);
    assert_eq!(r.effects, vec![Effect::Scroll(10)]);
    assert_eq!(r.editor.cursor_point().row, 10);
    assert_eq!(r.editor.cursor_point().column, 2);
    r.keys_in("<C-d>", 10, 20, None);
    assert_eq!(r.effects, vec![Effect::Scroll(10)]);
    assert_eq!(r.editor.cursor_point().row, 20);
    r.keys_in("<C-u>", 20, 20, None);
    assert_eq!(r.editor.cursor_point().row, 10);
    r.keys_in("5<C-d>", 10, 20, None);
    assert_eq!(r.effects, vec![Effect::Scroll(5)]);
    r.keys_in("<C-f>", 10, 20, None);
    assert_eq!(r.effects, vec![Effect::Scroll(18)]);
    assert_eq!(r.editor.cursor_point().row, 28);
    r.keys_in("<C-b>", 28, 20, None);
    assert_eq!(r.effects, vec![Effect::Scroll(-18)]);
    assert_eq!(r.editor.cursor_point().row, 28);
    r.keys_in("<C-e>", 28, 20, None);
    assert_eq!(r.effects, vec![Effect::Scroll(1)]);
    assert_eq!(r.editor.cursor_point().row, 29);
    r.keys_in("3<C-e>", 29, 20, None);
    assert_eq!(r.editor.cursor_point().row, 32);
    r.keys_in("<C-y>", 32, 3, None);
    assert_eq!(r.effects, vec![Effect::Scroll(-1)]);
    assert_eq!(r.editor.cursor_point().row, 32);
    r.keys_in("<C-y>", 30, 3, None);
    assert_eq!(r.editor.cursor_point().row, 31);
    r.keys("zz");
    assert_eq!(r.effects, vec![Effect::ScrollCaret(ScrollTo::Center)]);
    r.keys("zt");
    assert_eq!(r.effects, vec![Effect::ScrollCaret(ScrollTo::Top)]);
    r.keys("z-");
    assert_eq!(r.effects, vec![Effect::ScrollCaret(ScrollTo::Bottom)]);
    r.keys("G<C-d>");
    assert!(r.effects.contains(&Effect::Beep));
}

#[test]
fn information() {
    let mut r = Run::new("|a\nb");
    r.keys("ga");
    assert_eq!(
        r.effects,
        vec![Effect::Message("<a> 97, Hex 61, Oct 141".into())]
    );
    r.keys("<C-g>");
    assert_eq!(
        r.effects,
        vec![Effect::Message("\"/w/main.rs\" 2 lines --50%--".into())]
    );
    r.keys("u");
    assert_eq!(
        r.effects,
        vec![Effect::Message("Already at oldest change".into())]
    );
}

#[test]
fn reset_and_text_editor_api() {
    let mut vim = Vim::new();
    let mut view = VimView::new();
    let mut e = editor("ab|");
    let ctx = Context::default();
    vim.feed_editor(&mut view, &mut e, &ctx, Key::char('i'));
    assert_eq!(view.mode(), Mode::Insert);
    vim.reset(&mut view, &mut e.buffer, &mut e.cursor);
    assert_eq!(view.mode(), Mode::Normal);
    assert_eq!(e.cursor(), 1);
}
