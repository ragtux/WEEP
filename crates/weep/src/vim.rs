//! Vim mode in the app (Fleet's `vimEmulationEnabled`, off by default):
//! the engine's shared state (`weep-vim`'s [`Vim`]: registers, marks,
//! macros, the last search) as one global, which keys go to it, a
//! keystroke as its [`Key`], and the plain parts of carrying out what it
//! asks. The view's side is `editor/vim.rs`, the workspace's (the key
//! interceptor, the effects, the status bar's pill, tag and command line)
//! `workspace/vim.rs`; lists and fields take the mode through `list.rs`
//! and `input.rs` behind WEEP's own `weep.vim.lists` and `weep.vim.fields`.
//!
//! With the setting off nothing here runs: the interceptor returns before
//! [`route`] is asked, the editor keeps no [`weep_vim::VimView`], and its
//! keys, carets and text input are as they were.

use crate::settings::AppSettings;
use gpui::{App, BorrowAppContext, Global, Keystroke};
use std::ops::Range;
use weep_vim::{Key, KeyCode, Mode, Vim, FLEET_CTRL_CHORDS};

/// The one [`Vim`] of the app: what Vim shares between its windows.
#[derive(Default)]
pub struct VimGlobal {
    pub vim: Vim,
}

impl Global for VimGlobal {}

/// Whether vim mode is on (`vimEmulationEnabled`), read live.
pub fn enabled(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_some_and(|s| s.settings.vim_emulation_enabled())
}

/// `weep.vim.lists`: vim's moves in every list (only while vim mode is on).
pub fn lists(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_some_and(|s| s.settings.weep_vim_lists())
}

/// `weep.vim.fields`: normal mode in single-line fields (only while vim
/// mode is on).
pub fn fields(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_some_and(|s| s.settings.weep_vim_fields())
}

/// The Ctrl chords vim takes from the keymap: `weep.vim.ctrlKeys`, or the
/// ones Fleet's plugin takes.
pub fn ctrl_chords(cx: &App) -> Vec<char> {
    cx.try_global::<AppSettings>()
        .and_then(|s| s.settings.weep_vim_ctrl_keys())
        .unwrap_or_else(|| FLEET_CTRL_CHORDS.to_vec())
}

/// Takes the global for `f`, made the first time it is asked for.
pub fn with<R>(cx: &mut App, f: impl FnOnce(&mut Vim, &mut App) -> R) -> R {
    if !cx.has_global::<VimGlobal>() {
        cx.set_global(VimGlobal::default());
    }
    cx.update_global::<VimGlobal, R>(|g, cx| f(&mut g.vim, cx))
}

/// A keystroke as the engine's key: a printable key by the char it types,
/// a Ctrl chord by its key, the named keys by name. None for what the
/// engine never takes: Alt and the platform's modifier, Ctrl with Shift,
/// the function keys.
pub fn key_of(k: &Keystroke) -> Option<Key> {
    let m = &k.modifiers;
    if m.platform || m.function || m.alt {
        return None;
    }
    let named = |code: KeyCode| {
        Some(Key {
            code,
            ctrl: m.control,
            alt: false,
            shift: m.shift,
        })
    };
    match k.key.as_str() {
        "escape" => return named(KeyCode::Esc),
        "enter" => return named(KeyCode::Enter),
        "backspace" => return named(KeyCode::Backspace),
        "tab" => return named(KeyCode::Tab),
        "delete" => return named(KeyCode::Delete),
        "insert" => return named(KeyCode::Insert),
        "up" => return named(KeyCode::Up),
        "down" => return named(KeyCode::Down),
        "left" => return named(KeyCode::Left),
        "right" => return named(KeyCode::Right),
        "home" => return named(KeyCode::Home),
        "end" => return named(KeyCode::End),
        "pageup" => return named(KeyCode::PageUp),
        "pagedown" => return named(KeyCode::PageDown),
        _ => {}
    }
    if m.control {
        if m.shift {
            return None;
        }
        let mut chars = k.key.chars();
        return match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_graphic() => Some(Key::ctrl(c)),
            _ => None,
        };
    }
    let typed = match &k.key_char {
        Some(text) => text.clone(),
        None if k.key == "space" => " ".to_string(),
        None if k.key.chars().count() == 1 => {
            if m.shift {
                k.key.to_uppercase()
            } else {
                k.key.clone()
            }
        }
        None => return None,
    };
    let mut chars = typed.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => Some(Key::char(c)),
        _ => None,
    }
}

/// Where a key goes with vim mode on and an editor focused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// To the keymap, as without vim mode (and on to the text input if no
    /// binding takes it).
    Keymap,
    /// To the engine first; what it leaves goes on to the keymap.
    Engine,
    /// To the editor's text input (IME, dead keys, composed text), which
    /// hands a typed char to the engine (`editor/vim.rs`): insert, replace
    /// and select mode's typing.
    TextInput,
}

/// Where `k` goes in an editor in `mode`, with a popup up that Escape
/// closes (completion, parameter info, documentation, quick fixes, a macro
/// expansion, the inline usages, a snippet's tabstops: the named keys stay
/// the popup's, so Escape closes it first and a second leaves insert mode,
/// where Fleet's plugin's one Escape does both), the Ctrl chords vim takes
/// being `chords`.
pub fn route(k: &Keystroke, mode: Mode, popup: bool, chords: &[char]) -> Route {
    let Some(key) = key_of(k) else {
        return Route::Keymap;
    };
    match key.code {
        KeyCode::Char(c) if key.ctrl => {
            if chords.contains(&c) {
                Route::Engine
            } else {
                Route::Keymap
            }
        }
        KeyCode::Char(_) => match mode {
            Mode::Insert | Mode::Replace | Mode::Select(_) => Route::TextInput,
            _ => Route::Engine,
        },
        _ if key.ctrl => Route::Keymap,
        _ if popup => Route::Keymap,
        _ => Route::Engine,
    }
}

/// [`route`] behind the setting: with vim mode off (or the view not
/// vim's) every key goes to the keymap, as it did before vim mode.
pub fn route_when(on: bool, k: &Keystroke, mode: Mode, popup: bool, chords: &[char]) -> Route {
    if !on {
        return Route::Keymap;
    }
    route(k, mode, popup, chords)
}

/// Whether the engine may read a register of the system clipboard with
/// `key` (a put, a macro, `.`, insert's and the command line's Ctrl+R, an
/// ex command run): the clipboard is read before such a key only, as a
/// read is a round trip to its owner.
pub fn wants_clipboard(key: Key, mode: Mode, last: Option<Key>) -> bool {
    if last.is_some_and(|l| l.is_ctrl('r')) {
        return true;
    }
    match mode {
        Mode::CommandLine => key.is_enter(),
        Mode::Normal | Mode::Visual(_) => {
            matches!(key.plain(), Some('p' | 'P' | '.' | '@' | ']' | '['))
        }
        _ => false,
    }
}

/// `=`'s rows re-indented by their brackets (the app's indenter for Vim's
/// `Effect::Reindent`, WEEP's languages having no indent rules): each row
/// in `rows` takes the indent of the nearest non-blank row above, a step
/// deeper after a row ending in an opening bracket, a step out on a row
/// starting with a closing one. Blank rows are left. The new indents of
/// the rows that change.
pub fn reindent(lines: &[&str], rows: Range<usize>, unit: &str) -> Vec<(usize, String)> {
    let indent_of = |line: &str| -> String {
        line.chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    };
    let mut indents: Vec<String> = lines.iter().map(|l| indent_of(l)).collect();
    let mut out = Vec::new();
    for row in rows.start..rows.end.min(lines.len()) {
        let line = lines[row];
        let body = line.trim_start_matches([' ', '\t']);
        if body.trim().is_empty() {
            continue;
        }
        let above = (0..row).rev().find(|&r| !lines[r].trim().is_empty());
        let mut indent = match above {
            Some(r) => {
                let mut base = indents[r].clone();
                let prev = lines[r].trim_end();
                if prev.ends_with(['{', '(', '[']) {
                    base.push_str(unit);
                }
                base
            }
            None => String::new(),
        };
        if body.starts_with(['}', ')', ']']) {
            if let Some(stripped) = indent.strip_suffix(unit) {
                indent = stripped.to_string();
            } else {
                let keep = indent.chars().count().saturating_sub(unit.chars().count());
                indent = indent.chars().take(keep).collect();
            }
        }
        if indent != indents[row] {
            out.push((row, indent.clone()));
            indents[row] = indent;
        }
    }
    out
}

/// What the status bar shows of the focused editor's vim mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The pill's word (`NORMAL`, `INSERT`, ...).
    pub mode: &'static str,
    /// The keys of a command not yet complete, left of the caret's place.
    pub pending: String,
    /// The command line while one is open: its text as shown, and the
    /// caret's char in it; a prompt (`:s///c`'s question) has no `:` and
    /// no caret.
    pub command_line: Option<(String, Option<usize>)>,
    /// The register a macro is being recorded into, upper case.
    pub recording: Option<char>,
}

/// The command line as the status bar shows it: its prefix and text with
/// the caret in chars of the result, or a prompt's question alone.
pub fn command_line_text(line: &weep_vim::CommandLineView) -> (String, Option<usize>) {
    if line.prompt {
        return (line.text.clone(), None);
    }
    (
        format!("{}{}", line.prefix, line.text),
        Some(line.caret + 1),
    )
}

/// An engine message as the status bar's line and the rest of it: Vim's
/// `:reg` and `:marks` tables span several lines, shown in a box over the
/// status bar until the next key (`workspace/vim.rs`).
pub fn split_message(text: &str) -> (String, Option<Vec<String>>) {
    let lines: Vec<&str> = text.lines().collect();
    match lines.as_slice() {
        [] => (String::new(), None),
        [one] => (one.to_string(), None),
        many => (
            String::new(),
            Some(many.iter().map(|l| l.to_string()).collect()),
        ),
    }
}

/// Normal mode in a single-line field (`weep.vim.fields`): the engine on
/// the field's text, kept to a small set of keys (h l w b e 0 $ x, i a A
/// I, dw cw dd cc D C, u) so no command reaches past the line or opens
/// anything. The field starts in insert mode; Escape there makes one
/// ([`FieldVim::escape`]), a second Escape is the field's own.
pub struct FieldVim {
    view: weep_vim::VimView,
    editor: weep_text::TextEditor,
}

impl FieldVim {
    /// Normal mode on `text` with the caret on char `caret`, moved one
    /// left as Vim's Escape moves it; the caret it ends on.
    pub fn escape(text: &str, caret: usize) -> (FieldVim, usize) {
        let mut field = FieldVim {
            view: weep_vim::VimView::new(),
            editor: weep_text::TextEditor::new(text),
        };
        let caret = caret.min(text.chars().count()).saturating_sub(1);
        field.sync(text, caret);
        (field, caret)
    }

    /// Whether the field's normal mode takes `key` with `pending` keys
    /// typed before it.
    pub fn allowed(pending: &str, key: Key) -> bool {
        let Some(c) = key.plain() else {
            return !key.ctrl
                && matches!(
                    key.code,
                    KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End
                );
        };
        match pending {
            "" => "hlwbe0$xiaAIdcDCu".contains(c),
            "d" => matches!(c, 'w' | 'd'),
            "c" => matches!(c, 'w' | 'c'),
            _ => false,
        }
    }

    /// The field's text as the engine's buffer: an edit made outside
    /// (typing in insert mode, the owner setting it) becomes one undo step.
    fn sync(&mut self, text: &str, caret: usize) {
        let ed = &mut self.editor;
        let old = ed.buffer.text();
        if old != text {
            let (start, old_end, new) = middle(&old, text);
            ed.cursor.sync(&ed.buffer);
            ed.cursor
                .replace_ranges_in_place(&mut ed.buffer, vec![(start..old_end, new)]);
        }
        ed.cursor.sync(&ed.buffer);
        let caret = caret.min(ed.buffer.len_chars());
        ed.cursor.set_cursor(&ed.buffer, caret);
    }

    /// A key in normal mode on `text` with the caret on char `caret`: the
    /// text and caret after it, and whether it went to insert mode (the
    /// field types again). A key outside the set does nothing.
    pub fn key(
        &mut self,
        vim: &mut Vim,
        text: &str,
        caret: usize,
        key: Key,
    ) -> (String, usize, bool) {
        self.sync(text, caret);
        let ctx = weep_vim::Context::default();
        let pending = self.view.pending_keys();
        if !Self::allowed(&pending, key) {
            if !pending.is_empty() {
                // Drops the half-typed command, as Escape does.
                vim.feed_editor(&mut self.view, &mut self.editor, &ctx, Key::esc());
            }
            return (text.to_string(), caret, false);
        }
        vim.feed_editor(&mut self.view, &mut self.editor, &ctx, key);
        let head = self.editor.cursor.selection.head;
        let insert = matches!(self.view.mode(), Mode::Insert | Mode::Replace);
        if self.view.mode() != Mode::Normal {
            // The field types from here; the engine's insert session ends
            // unrecorded, its edits so far one undo step.
            self.view = weep_vim::VimView::new();
        }
        (self.editor.buffer.text(), head, insert)
    }
}

/// The part of `old` that differs from `new`: its char range in `old` and
/// what `new` has there.
fn middle(old: &str, new: &str) -> (usize, usize, String) {
    let a: Vec<char> = old.chars().collect();
    let b: Vec<char> = new.chars().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    (
        head,
        a.len() - tail,
        b[head..b.len() - tail].iter().collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(text: &str, caret: usize, keys: &str) -> (String, usize, bool) {
        let mut vim = Vim::new();
        let (mut f, mut at) = FieldVim::escape(text, caret);
        let mut text = text.to_string();
        let mut insert = false;
        for key in weep_vim::parse_keys(keys) {
            let (t, c, i) = f.key(&mut vim, &text, at, key);
            text = t;
            at = c;
            insert = i;
        }
        (text, at, insert)
    }

    #[test]
    fn a_field_in_normal_mode() {
        // Escape steps back a char, as Vim's.
        assert_eq!(FieldVim::escape("abc", 3).1, 2);
        assert_eq!(FieldVim::escape("", 0).1, 0);
        assert_eq!(field("foo bar", 7, "0dw"), ("bar".into(), 0, false));
        assert_eq!(field("foo bar", 7, "bx"), ("foo ar".into(), 4, false));
        assert_eq!(field("foo bar", 7, "0cw"), (" bar".into(), 0, true));
        assert_eq!(field("foo bar", 7, "dd"), ("".into(), 0, false));
        assert_eq!(field("foo bar", 7, "0wD"), ("foo ".into(), 3, false));
        assert_eq!(field("foo bar", 0, "A"), ("foo bar".into(), 7, true));
        assert_eq!(field("foo bar", 0, "x0u"), ("foo bar".into(), 0, false));
        // Keys outside the set do nothing: no visual mode, no command line,
        // no put, no search, no motion past the line.
        assert_eq!(field("foo", 3, "v"), ("foo".into(), 2, false));
        assert_eq!(field("foo", 3, ":q<CR>"), ("foo".into(), 2, false));
        assert_eq!(field("foo", 3, "dj"), ("foo".into(), 2, false));
        assert_eq!(field("foo", 3, "0pP"), ("foo".into(), 0, false));
    }

    #[test]
    fn a_field_typed_in_is_one_undo_step() {
        let mut vim = Vim::new();
        let (mut f, at) = FieldVim::escape("ab", 2);
        // `a` back to insert, "cd" typed by the field, then normal mode again.
        let (text, at, insert) = f.key(&mut vim, "ab", at, Key::char('a'));
        assert!(insert && text == "ab" && at == 2);
        let (text, at, _) = f.key(&mut vim, "abcd", 3, Key::char('u'));
        assert_eq!((text.as_str(), at), ("ab", 1));
        assert_eq!(middle("abcd", "abxd"), (2, 3, "x".into()));
        assert_eq!(middle("ab", "abcd"), (2, 2, "cd".into()));
    }
    use gpui::Modifiers;
    use weep_vim::VisualKind;

    fn ks(text: &str) -> Keystroke {
        Keystroke::parse_with_os(text, gpui::OperatingSystem::Linux).unwrap()
    }

    fn typed(key: &str, ch: &str, shift: bool) -> Keystroke {
        Keystroke {
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            key: key.into(),
            key_char: Some(ch.into()),
        }
    }

    #[test]
    fn keystrokes_become_the_engines_keys() {
        assert_eq!(key_of(&typed("j", "j", false)), Some(Key::char('j')));
        assert_eq!(key_of(&typed("a", "A", true)), Some(Key::char('A')));
        assert_eq!(key_of(&typed("4", "$", true)), Some(Key::char('$')));
        assert_eq!(key_of(&typed("space", " ", false)), Some(Key::char(' ')));
        assert_eq!(key_of(&ks("ctrl-d")), Some(Key::ctrl('d')));
        assert_eq!(key_of(&ks("ctrl-[")), Some(Key::ctrl('[')));
        assert_eq!(key_of(&ks("escape")), Some(Key::esc()));
        assert_eq!(key_of(&ks("enter")).map(|k| k.code), Some(KeyCode::Enter));
        let up = key_of(&ks("shift-up")).unwrap();
        assert!(up.shift && up.code == KeyCode::Up);
        // Never the engine's.
        assert_eq!(key_of(&ks("alt-x")), None);
        assert_eq!(key_of(&ks("ctrl-shift-k")), None);
        assert_eq!(key_of(&ks("f5")), None);
        assert_eq!(key_of(&ks("cmd-s")), None);
    }

    #[test]
    fn routing_in_normal_mode() {
        let n = Mode::Normal;
        let c = FLEET_CTRL_CHORDS;
        assert_eq!(route(&typed("j", "j", false), n, false, c), Route::Engine);
        assert_eq!(route(&typed("a", "A", true), n, false, c), Route::Engine);
        assert_eq!(route(&ks("escape"), n, false, c), Route::Engine);
        assert_eq!(route(&ks("enter"), n, false, c), Route::Engine);
        // Fleet's plugin's chords go to the engine, the others stay Fleet's.
        for ch in ['d', 'u', 'f', 'b', 'e', 'y', 'o', 'r', 'a', 'x', 'w', '['] {
            assert_eq!(
                route(&ks(&format!("ctrl-{ch}")), n, false, c),
                Route::Engine
            );
        }
        for ch in ['v', 's', 'p', 'n', 'l', 'k', 't'] {
            assert_eq!(
                route(&ks(&format!("ctrl-{ch}")), n, false, c),
                Route::Keymap
            );
        }
        // `weep.vim.ctrlKeys` moves them.
        assert_eq!(route(&ks("ctrl-v"), n, false, &['v']), Route::Engine);
        assert_eq!(route(&ks("ctrl-d"), n, false, &['v']), Route::Keymap);
        assert_eq!(route(&ks("ctrl-shift-v"), n, false, c), Route::Keymap);
        assert_eq!(route(&ks("alt-j"), n, false, c), Route::Keymap);
        assert_eq!(route(&ks("ctrl-up"), n, false, c), Route::Keymap);
        assert_eq!(route(&ks("f2"), n, false, c), Route::Keymap);
        // Visual and the command line take printable keys too.
        let v = Mode::Visual(VisualKind::Line);
        assert_eq!(route(&typed("d", "d", false), v, false, c), Route::Engine);
        let cl = Mode::CommandLine;
        assert_eq!(route(&typed("w", "w", false), cl, false, c), Route::Engine);
    }

    #[test]
    fn insert_mode_types_through_the_text_input() {
        let c = FLEET_CTRL_CHORDS;
        for mode in [Mode::Insert, Mode::Replace, Mode::Select(VisualKind::Char)] {
            assert_eq!(
                route(&typed("x", "x", false), mode, false, c),
                Route::TextInput
            );
            assert_eq!(
                route(&typed("é", "é", false), mode, false, c),
                Route::TextInput
            );
        }
        // Escape, Enter and Backspace are the engine's (one undo step, `.`).
        assert_eq!(route(&ks("escape"), Mode::Insert, false, c), Route::Engine);
        assert_eq!(
            route(&ks("backspace"), Mode::Insert, false, c),
            Route::Engine
        );
        // Insert's chords: Ctrl+W deletes a word, Ctrl+V stays Fleet's paste.
        assert_eq!(route(&ks("ctrl-w"), Mode::Insert, false, c), Route::Engine);
        assert_eq!(route(&ks("ctrl-v"), Mode::Insert, false, c), Route::Keymap);
    }

    #[test]
    fn with_vim_mode_off_every_key_is_the_keymaps() {
        let c = FLEET_CTRL_CHORDS;
        for key in [
            "j",
            "escape",
            "enter",
            "ctrl-d",
            "ctrl-w",
            "shift-a",
            "backspace",
            "tab",
        ] {
            for mode in [Mode::Normal, Mode::Insert, Mode::Visual(VisualKind::Char)] {
                assert_eq!(
                    route_when(false, &ks(key), mode, false, c),
                    Route::Keymap,
                    "{key}"
                );
            }
        }
        assert_eq!(
            route_when(false, &typed("j", "j", false), Mode::Normal, false, c),
            Route::Keymap
        );
        assert_eq!(
            route_when(true, &typed("j", "j", false), Mode::Normal, false, c),
            Route::Engine
        );
    }

    #[test]
    fn a_popup_keeps_the_named_keys() {
        let c = FLEET_CTRL_CHORDS;
        // The first Escape closes completion, the next leaves insert mode.
        assert_eq!(route(&ks("escape"), Mode::Insert, true, c), Route::Keymap);
        assert_eq!(route(&ks("escape"), Mode::Insert, false, c), Route::Engine);
        for key in ["enter", "tab", "up", "down", "pagedown"] {
            assert_eq!(route(&ks(key), Mode::Insert, true, c), Route::Keymap);
        }
        // Typing goes on into the text, filtering the popup.
        assert_eq!(
            route(&typed("x", "x", false), Mode::Insert, true, c),
            Route::TextInput
        );
        assert_eq!(
            route(&typed("j", "j", false), Mode::Normal, true, c),
            Route::Engine
        );
    }

    #[test]
    fn the_clipboard_is_read_only_before_a_key_that_may_read_it() {
        let n = Mode::Normal;
        assert!(wants_clipboard(Key::char('p'), n, None));
        assert!(wants_clipboard(
            Key::char('P'),
            Mode::Visual(VisualKind::Char),
            None
        ));
        assert!(wants_clipboard(Key::char('.'), n, None));
        assert!(!wants_clipboard(Key::char('j'), n, None));
        assert!(!wants_clipboard(Key::char('y'), n, None));
        assert!(wants_clipboard(
            Key::char('+'),
            Mode::Insert,
            Some(Key::ctrl('r'))
        ));
        assert!(!wants_clipboard(Key::char('+'), Mode::Insert, None));
        assert!(wants_clipboard(
            Key::named(KeyCode::Enter),
            Mode::CommandLine,
            None
        ));
        assert!(!wants_clipboard(Key::char('e'), Mode::CommandLine, None));
    }

    #[test]
    fn reindent_follows_the_brackets() {
        let lines = [
            "fn f() {",
            "x();",
            "        if y {",
            "z();",
            "    }",
            "  }",
            "",
            "w",
        ];
        let got = reindent(&lines, 1..6, "    ");
        assert_eq!(
            got,
            vec![
                (1, "    ".to_string()),
                (2, "    ".to_string()),
                (3, "        ".to_string()),
                (5, String::new()),
            ]
        );
        // Rows already right, and blank rows, are left.
        assert!(reindent(&["a {", "    b", "", "}"], 0..4, "    ").is_empty());
        // The first row of the text has nothing above: no indent.
        assert_eq!(reindent(&["  a"], 0..1, "\t"), vec![(0, String::new())]);
    }

    #[test]
    fn messages_and_prompts_as_shown() {
        assert_eq!(
            split_message("E486: Pattern not found: x"),
            ("E486: Pattern not found: x".into(), None)
        );
        let (line, rest) = split_message("--- Registers ---\n\"\"   ab");
        assert!(line.is_empty());
        assert_eq!(rest.unwrap().len(), 2);
        let cmd = weep_vim::CommandLineView {
            prefix: ':',
            text: "s/a".into(),
            caret: 3,
            prompt: false,
        };
        assert_eq!(command_line_text(&cmd), (":s/a".into(), Some(4)));
        let ask = weep_vim::CommandLineView {
            prefix: ':',
            text: "Replace with X (y/n/a/q/l/^E/^Y)?".into(),
            caret: 0,
            prompt: true,
        };
        assert_eq!(
            command_line_text(&ask),
            ("Replace with X (y/n/a/q/l/^E/^Y)?".into(), None)
        );
    }
}
