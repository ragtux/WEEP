//! The engine's own key: a char or a named key with its modifiers, Vim's
//! `<...>` notation for it (the tests, `:normal`, `:reg`), and the chars a
//! key is kept as inside a register (a macro is a register's text).

use std::fmt;

/// What was pressed, without modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// A printable char, already shifted (`A`, not Shift+a).
    Char(char),
    Esc,
    Enter,
    Backspace,
    Tab,
    Delete,
    Insert,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

/// A key with its modifiers. `shift` matters only beside a named key (an
/// arrow in select mode): a char carries its own case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: KeyCode,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// The Ctrl chords Fleet's vim plugin takes from Fleet's keymap in normal
/// mode (the probe's "Shortcut ownership": Ctrl+D U F B E Y O R A X W and
/// Ctrl+[). The app's default set of chords it routes to the engine; Fleet
/// keeps Ctrl+V (paste), Ctrl+S, Ctrl+P, Ctrl+N, Ctrl+L, Ctrl+K, Ctrl+T and
/// the others for itself.
pub const FLEET_CTRL_CHORDS: &[char] =
    &['d', 'u', 'f', 'b', 'e', 'y', 'o', 'r', 'a', 'x', 'w', '['];

/// Every Ctrl chord the engine has a meaning for, in some mode: what an app
/// may route to it beyond [`FLEET_CTRL_CHORDS`] (Ctrl+V for visual block,
/// Ctrl+Q as its alias, Ctrl+I as the jump forward, insert mode's chords).
pub const ENGINE_CTRL_CHORDS: &[char] = &[
    'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'm', 'n', 'o', 'p', 'q', 'r', 't', 'u', 'v',
    'w', 'x', 'y', '[',
];

impl Key {
    pub fn char(c: char) -> Key {
        Key {
            code: KeyCode::Char(c),
            ctrl: false,
            alt: false,
            shift: false,
        }
    }

    pub fn ctrl(c: char) -> Key {
        Key {
            ctrl: true,
            ..Key::char(c.to_ascii_lowercase())
        }
    }

    pub fn named(code: KeyCode) -> Key {
        Key {
            code,
            ctrl: false,
            alt: false,
            shift: false,
        }
    }

    pub fn esc() -> Key {
        Key::named(KeyCode::Esc)
    }

    /// The plain char this key types, without Ctrl or Alt.
    pub fn plain(&self) -> Option<char> {
        match self.code {
            KeyCode::Char(c) if !self.ctrl && !self.alt => Some(c),
            _ => None,
        }
    }

    /// Whether this is Ctrl with `c`.
    pub fn is_ctrl(&self, c: char) -> bool {
        self.ctrl && !self.alt && self.code == KeyCode::Char(c)
    }

    /// Escape, Ctrl+[ or Ctrl+C: what leaves a mode.
    pub fn is_escape(&self) -> bool {
        (self.code == KeyCode::Esc && !self.ctrl) || self.is_ctrl('[') || self.is_ctrl('c')
    }

    /// Enter, Ctrl+M or Ctrl+J.
    pub fn is_enter(&self) -> bool {
        (self.code == KeyCode::Enter && !self.ctrl) || self.is_ctrl('m') || self.is_ctrl('j')
    }

    /// Backspace or Ctrl+H.
    pub fn is_backspace(&self) -> bool {
        (self.code == KeyCode::Backspace && !self.ctrl) || self.is_ctrl('h')
    }

    /// How the pending-keys text shows this key: `d`, `^W`, `<Esc>`.
    pub fn showcmd(&self) -> String {
        match self.code {
            KeyCode::Char(c) if self.ctrl => format!("^{}", c.to_ascii_uppercase()),
            KeyCode::Char(c) => c.to_string(),
            _ => self.to_string(),
        }
    }

    /// The char a register keeps this key as: itself for a plain char, a
    /// control char for Ctrl+letter, Escape, Enter, Tab and Backspace, and a
    /// private-use char for the other named keys. Alt is lost.
    pub fn to_register_char(&self) -> char {
        use KeyCode::*;
        let shifted = |c: u32| char::from_u32(c + if self.shift { 0x20 } else { 0 }).unwrap();
        match self.code {
            Char(c) if self.ctrl => match c {
                'a'..='z' => char::from_u32(c as u32 - 'a' as u32 + 1).unwrap(),
                '[' => '\x1b',
                '\\' => '\x1c',
                ']' => '\x1d',
                '^' => '\x1e',
                '_' => '\x1f',
                _ => c,
            },
            Char(c) => c,
            Esc => '\x1b',
            Enter => '\r',
            Tab => '\t',
            Backspace => '\x08',
            Delete => shifted(0xE000),
            Insert => shifted(0xE001),
            Up => shifted(0xE002),
            Down => shifted(0xE003),
            Left => shifted(0xE004),
            Right => shifted(0xE005),
            Home => shifted(0xE006),
            End => shifted(0xE007),
            PageUp => shifted(0xE008),
            PageDown => shifted(0xE009),
        }
    }

    /// The key a register's char stands for ([`Key::to_register_char`]'s
    /// inverse; `\n` is Ctrl+J, as in Vim).
    pub fn from_register_char(c: char) -> Key {
        use KeyCode::*;
        match c {
            '\x1b' => Key::esc(),
            '\r' => Key::named(Enter),
            '\t' => Key::named(Tab),
            '\x08' => Key::named(Backspace),
            '\x1c' => Key::ctrl('\\'),
            '\x1d' => Key::ctrl(']'),
            '\x1e' => Key::ctrl('^'),
            '\x1f' => Key::ctrl('_'),
            '\x01'..='\x1a' => Key::ctrl(char::from_u32(c as u32 - 1 + 'a' as u32).unwrap()),
            '\u{E000}'..='\u{E029}' => {
                let n = c as u32 - 0xE000;
                let code = [
                    Delete, Insert, Up, Down, Left, Right, Home, End, PageUp, PageDown,
                ][(n % 0x20).min(9) as usize];
                Key {
                    shift: n >= 0x20,
                    ..Key::named(code)
                }
            }
            c => Key::char(c),
        }
    }
}

const NAMES: &[(&str, KeyCode)] = &[
    ("Esc", KeyCode::Esc),
    ("CR", KeyCode::Enter),
    ("Enter", KeyCode::Enter),
    ("Return", KeyCode::Enter),
    ("BS", KeyCode::Backspace),
    ("Tab", KeyCode::Tab),
    ("Del", KeyCode::Delete),
    ("Insert", KeyCode::Insert),
    ("Up", KeyCode::Up),
    ("Down", KeyCode::Down),
    ("Left", KeyCode::Left),
    ("Right", KeyCode::Right),
    ("Home", KeyCode::Home),
    ("End", KeyCode::End),
    ("PageUp", KeyCode::PageUp),
    ("PageDown", KeyCode::PageDown),
];

impl fmt::Display for Key {
    /// Vim's notation: `a`, `<lt>`, `<C-w>`, `<S-Right>`, `<Esc>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut mods = String::new();
        if self.ctrl {
            mods.push_str("C-");
        }
        if self.alt {
            mods.push_str("A-");
        }
        if self.shift && !matches!(self.code, KeyCode::Char(_)) {
            mods.push_str("S-");
        }
        let name = match self.code {
            KeyCode::Char(' ') if !mods.is_empty() => "Space".to_string(),
            KeyCode::Char('<') if mods.is_empty() => return write!(f, "<lt>"),
            KeyCode::Char(c) if mods.is_empty() => return write!(f, "{c}"),
            KeyCode::Char(c) => c.to_string(),
            code => NAMES
                .iter()
                .find(|(_, k)| *k == code)
                .map(|(n, _)| n.to_string())
                .unwrap_or_default(),
        };
        write!(f, "<{mods}{name}>")
    }
}

/// Keys from Vim's notation: plain chars, and `<Esc>`, `<CR>`, `<BS>`,
/// `<Tab>`, `<Del>`, arrows, `<lt>`, `<Space>`, with `C-`, `A-`, `S-`
/// prefixes (`<C-r>`, `<S-Right>`). A `<` that starts no known name is a
/// plain `<`.
pub fn parse_keys(text: &str) -> Vec<Key> {
    let chars: Vec<char> = text.chars().collect();
    let mut keys = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            if let Some(len) = chars[i + 1..].iter().position(|&c| c == '>') {
                let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                if let Some(key) = parse_name(&inner) {
                    keys.push(key);
                    i += len + 2;
                    continue;
                }
            }
        }
        keys.push(Key::char(chars[i]));
        i += 1;
    }
    keys
}

fn parse_name(inner: &str) -> Option<Key> {
    let mut rest = inner;
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    loop {
        let lower = rest.to_ascii_lowercase();
        if rest.len() > 2 && lower.starts_with("c-") {
            ctrl = true;
        } else if rest.len() > 2 && (lower.starts_with("a-") || lower.starts_with("m-")) {
            alt = true;
        } else if rest.len() > 2 && lower.starts_with("s-") {
            shift = true;
        } else {
            break;
        }
        rest = &rest[2..];
    }
    let code = if rest.eq_ignore_ascii_case("lt") {
        KeyCode::Char('<')
    } else if rest.eq_ignore_ascii_case("space") {
        KeyCode::Char(' ')
    } else if rest.eq_ignore_ascii_case("bar") {
        KeyCode::Char('|')
    } else if rest.chars().count() == 1 && (ctrl || alt || shift) {
        let c = rest.chars().next()?;
        KeyCode::Char(if ctrl { c.to_ascii_lowercase() } else { c })
    } else {
        NAMES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(rest))
            .map(|(_, k)| *k)?
    };
    let shift = shift && !matches!(code, KeyCode::Char(_));
    Some(Key {
        code,
        ctrl,
        alt,
        shift,
    })
}

/// Keys as a register keeps them ([`Key::to_register_char`]).
pub fn keys_to_register(keys: &[Key]) -> String {
    keys.iter().map(Key::to_register_char).collect()
}

/// A register's text as the keys a macro plays.
pub fn register_to_keys(text: &str) -> Vec<Key> {
    text.chars().map(Key::from_register_char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notation_round_trips() {
        let keys = parse_keys("3dw<Esc><C-r>a<lt><S-Right><CR><C-[>x<y");
        assert_eq!(keys.len(), 13);
        assert_eq!(keys[3], Key::esc());
        assert_eq!(keys[4], Key::ctrl('r'));
        assert_eq!(keys[6], Key::char('<'));
        assert!(keys[7].shift && keys[7].code == KeyCode::Right);
        assert!(keys[9].is_escape());
        assert_eq!(keys[11], Key::char('<'));
        let text: String = keys.iter().map(|k| k.to_string()).collect();
        assert_eq!(text, "3dw<Esc><C-r>a<lt><S-Right><CR><C-[>x<lt>y");
        assert_eq!(parse_keys(&text), keys);
    }

    #[test]
    fn registers_keep_keys_as_chars() {
        let keys = parse_keys("ihello<Esc>0<C-a><Down><S-Left><BS>\n");
        let text = keys_to_register(&keys);
        assert!(text.starts_with("ihello\x1b0\x01"));
        let back = register_to_keys(&text);
        assert_eq!(back[..back.len() - 1], keys[..keys.len() - 1]);
        assert_eq!(back.last(), Some(&Key::ctrl('j')));
        assert_eq!(Key::ctrl('w').showcmd(), "^W");
        assert_eq!(Key::char('"').showcmd(), "\"");
    }
}
