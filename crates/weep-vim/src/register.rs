//! Vim's registers: the unnamed one, `"0` (the last yank), `"1`-`"9` (the
//! last deletes of rows), `"-` (the last small delete), `"a`-`"z` (`"A`-`"Z`
//! appending), `"_` (nothing), and the read-only `".`, `":` and `"/`. The
//! clipboard's `"+` and `"*` and the file name's `"%` are the engine's,
//! which asks the app for them.

use std::collections::HashMap;

/// How a register's text goes back in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegKind {
    Chars,
    /// Whole rows, each ending in its line break.
    Lines,
    /// A visual block: its rows joined by line breaks, pasted as columns.
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Register {
    pub kind: RegKind,
    pub text: String,
    /// One text per caret, in text order, when several carets yanked at
    /// once: a paste at as many carets gives each its own.
    pub carets: Vec<String>,
}

impl Register {
    pub fn chars(text: impl Into<String>) -> Register {
        Register {
            kind: RegKind::Chars,
            text: text.into(),
            carets: Vec::new(),
        }
    }

    pub fn lines(text: impl Into<String>) -> Register {
        Register {
            kind: RegKind::Lines,
            text: text.into(),
            carets: Vec::new(),
        }
    }

    /// Text from outside (the clipboard): rows when it ends in a break.
    pub fn from_text(text: String) -> Register {
        if text.ends_with('\n') {
            Register::lines(text)
        } else {
            Register::chars(text)
        }
    }

    /// The text at caret `i` of `count` carets.
    pub fn text_for(&self, i: usize, count: usize) -> &str {
        if count > 1 && self.carets.len() == count {
            &self.carets[i]
        } else {
            &self.text
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Registers {
    unnamed: Option<Register>,
    stored: HashMap<char, Register>,
    /// `".`: the text last typed in insert mode.
    pub inserted: String,
    /// `":`: the last command line run.
    pub command: String,
    /// `"/`: the last search pattern.
    pub search: String,
}

/// What wrote a register, for where else the text goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    Yank,
    /// A delete or change; `big` when it took rows or crossed a row (or
    /// went by one of the motions Vim always counts as big: `%`, `(`,
    /// `)`, `` ` ``, `/`, `?`, `n`, `N`, `{`, `}`).
    Delete {
        big: bool,
    },
}

impl Registers {
    /// The register `name` (`"` the unnamed one; upper case reads lower).
    pub fn get(&self, name: char) -> Option<Register> {
        match name {
            '"' => self.unnamed.clone(),
            '.' => Some(Register::chars(self.inserted.clone())),
            ':' => Some(Register::chars(self.command.clone())),
            '/' => Some(Register::chars(self.search.clone())),
            c if c.is_ascii_uppercase() => self.stored.get(&c.to_ascii_lowercase()).cloned(),
            c => self.stored.get(&c).cloned(),
        }
    }

    /// Whether `name` is a register one may write.
    pub fn writable(name: char) -> bool {
        name.is_ascii_alphanumeric() || matches!(name, '"' | '-' | '_' | '+' | '*')
    }

    /// Stores what `write` took into `name` (the unnamed when `None`) and
    /// wherever else Vim puts it.
    pub fn store(&mut self, name: Option<char>, reg: Register, write: Write) {
        let name = name.filter(|&n| n != '"');
        match name {
            Some('_') => return,
            Some(c) if c.is_ascii_uppercase() => {
                let lower = c.to_ascii_lowercase();
                let reg = match self.stored.remove(&lower) {
                    Some(old) => append(old, reg),
                    None => reg,
                };
                self.stored.insert(lower, reg.clone());
                self.unnamed = Some(reg);
                return;
            }
            Some(c) => {
                self.stored.insert(c, reg.clone());
                self.unnamed = Some(reg);
                return;
            }
            None => {}
        }
        match write {
            Write::Yank => {
                self.stored.insert('0', reg.clone());
            }
            Write::Delete { big } => {
                if big || reg.kind != RegKind::Chars || reg.text.contains('\n') {
                    for n in (1..9).rev() {
                        let from = char::from_digit(n, 10).unwrap();
                        let to = char::from_digit(n + 1, 10).unwrap();
                        if let Some(r) = self.stored.remove(&from) {
                            self.stored.insert(to, r);
                        }
                    }
                    self.stored.insert('1', reg.clone());
                } else {
                    self.stored.insert('-', reg.clone());
                }
            }
        }
        self.unnamed = Some(reg);
    }

    /// Sets a register's text as it is (a macro recorded, `:let @a`).
    pub fn set(&mut self, name: char, reg: Register) {
        if name.is_ascii_uppercase() {
            self.store(Some(name), reg, Write::Yank);
        } else {
            self.stored.insert(name, reg);
        }
    }

    /// Every register with text, in `:registers`' order.
    pub fn list(&self) -> Vec<(char, Register)> {
        let mut out = Vec::new();
        if let Some(r) = &self.unnamed {
            out.push(('"', r.clone()));
        }
        let order = "0123456789abcdefghijklmnopqrstuvwxyz-";
        for c in order.chars() {
            if let Some(r) = self.stored.get(&c) {
                out.push((c, r.clone()));
            }
        }
        for (c, text) in [
            ('.', &self.inserted),
            (':', &self.command),
            ('/', &self.search),
        ] {
            if !text.is_empty() {
                out.push((c, Register::chars(text.clone())));
            }
        }
        out
    }
}

fn append(old: Register, new: Register) -> Register {
    let kind = if old.kind == RegKind::Lines || new.kind == RegKind::Lines {
        RegKind::Lines
    } else {
        old.kind
    };
    let mut text = old.text;
    if kind == RegKind::Lines && !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&new.text);
    if kind == RegKind::Lines && !text.ends_with('\n') {
        text.push('\n');
    }
    Register {
        kind,
        text,
        carets: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yanks_deletes_and_appends() {
        let mut r = Registers::default();
        r.store(None, Register::chars("yank"), Write::Yank);
        r.store(None, Register::lines("row\n"), Write::Delete { big: true });
        r.store(None, Register::chars("x"), Write::Delete { big: false });
        assert_eq!(r.get('0').unwrap().text, "yank");
        assert_eq!(r.get('1').unwrap().text, "row\n");
        assert_eq!(r.get('-').unwrap().text, "x");
        assert_eq!(r.get('"').unwrap().text, "x");
        r.store(None, Register::lines("two\n"), Write::Delete { big: true });
        assert_eq!(r.get('2').unwrap().text, "row\n");
        r.store(Some('a'), Register::chars("one"), Write::Yank);
        r.store(Some('A'), Register::chars(" two"), Write::Yank);
        assert_eq!(r.get('a').unwrap().text, "one two");
        r.store(Some('A'), Register::lines("row\n"), Write::Yank);
        assert_eq!(r.get('a').unwrap(), Register::lines("one two\nrow\n"));
        r.store(Some('_'), Register::chars("gone"), Write::Yank);
        assert_eq!(r.get('"').unwrap().text, "one two\nrow\n");
        assert_eq!(r.list()[0].0, '"');
    }
}
