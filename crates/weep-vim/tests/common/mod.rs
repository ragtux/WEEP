//! The tests' harness: a text with `|` at each caret, keys in Vim's
//! notation, and the text with its carets after them.

#![allow(dead_code)]

use weep_text::{Selection, TextEditor};
use weep_vim::*;

pub struct Run {
    pub vim: Vim,
    pub view: VimView,
    pub editor: TextEditor,
    pub effects: Vec<Effect>,
    pub consumed: bool,
}

impl Run {
    pub fn new(marked: &str) -> Run {
        Run {
            vim: Vim::new(),
            view: VimView::new(),
            editor: editor(marked),
            effects: Vec::new(),
            consumed: false,
        }
    }

    /// Keys with a viewport of `rows` rows from `top`.
    pub fn keys_in(
        &mut self,
        keys: &str,
        top: usize,
        rows: usize,
        clipboard: Option<&str>,
    ) -> &mut Run {
        let clip = clipboard.map(str::to_string);
        let read = move || clip.clone();
        let ctx = Context {
            file: Some("/w/main.rs"),
            viewport: Viewport { top, rows },
            clipboard: Some(&read),
            auto_pairs: false,
            indenter: false,
        };
        self.effects.clear();
        let mut consumed = false;
        for key in parse_keys(keys) {
            let o = self
                .vim
                .feed_editor(&mut self.view, &mut self.editor, &ctx, key);
            consumed = o.consumed;
            self.effects.extend(o.effects);
        }
        self.consumed = consumed;
        self
    }

    pub fn keys(&mut self, keys: &str) -> &mut Run {
        self.keys_in(keys, 0, 40, None)
    }

    pub fn shown(&self) -> String {
        marked(&self.editor, &self.view)
    }

    pub fn text(&self) -> String {
        self.editor.text()
    }
}

/// An editor with carets at each `|` (the first the primary).
pub fn editor(marked: &str) -> TextEditor {
    let mut carets = Vec::new();
    let mut text = String::new();
    for c in marked.chars() {
        if c == '|' {
            carets.push(text.chars().count());
        } else {
            text.push(c);
        }
    }
    let mut e = TextEditor::new(&text);
    if carets.is_empty() {
        carets.push(0);
    }
    let sels = carets.iter().map(|&c| Selection::caret(c)).collect();
    e.cursor.set_selections(&e.buffer, sels, 0);
    e
}

/// The text with `|` before each caret's char (a visual mode's head).
pub fn marked(e: &TextEditor, view: &VimView) -> String {
    let carets = view.carets(&e.cursor);
    let text: Vec<char> = e.text().chars().collect();
    let mut out = String::new();
    for i in 0..=text.len() {
        if carets.contains(&i) {
            out.push('|');
        }
        if i < text.len() {
            out.push(text[i]);
        }
    }
    out
}

/// Runs each case (`before`, keys, `after`) on a fresh engine and reports
/// every one that differs.
pub fn check(cases: &[(&str, &str, &str)]) {
    let mut failures = Vec::new();
    for (before, keys, after) in cases {
        let mut run = Run::new(before);
        run.keys(keys);
        let got = run.shown();
        if got != *after {
            failures.push(format!(
                "{before:?} + {keys:?}: expected {after:?}, got {got:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
