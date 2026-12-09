//! Normal, visual and select mode: the grammar of a command (`"a3d2w`)
//! read from the keys pending, and what each command does at every caret.

use crate::engine::*;
use crate::key::{Key, KeyCode};
use crate::motion::*;
use crate::object::{object, Span};
use crate::register::{RegKind, Register, Write};
use std::ops::Range;
use weep_text::Point;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    Reindent,
    Lower,
    Upper,
    Toggle,
    Rot13,
    /// `gq`: wrap at `textwidth`, the caret after.
    Format,
    /// `gw`: wrap, the caret kept.
    FormatKeep,
}

/// An operator waiting for the search that gives its motion (`d/foo<CR>`).
#[derive(Clone, Debug)]
pub(crate) struct PendingOp {
    pub op: Op,
    pub reg: Option<char>,
    pub count: Option<usize>,
    pub keys: Vec<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    Left,
    Right,
    /// Backspace: left across rows.
    LeftWrap,
    /// Space: right across rows.
    RightWrap,
    Up,
    Down,
    WordFwd(bool),
    WordBack(bool),
    WordEnd(bool),
    WordEndBack(bool),
    LineStart,
    FirstNonBlank,
    LineEnd,
    LastNonBlank,
    MiddleLine,
    Column,
    Find {
        ch: char,
        forward: bool,
        till: bool,
    },
    RepeatFind(bool),
    Match,
    ParaFwd,
    ParaBack,
    SentFwd,
    SentBack,
    ScreenTop,
    ScreenMiddle,
    ScreenBottom,
    GotoLine,
    DocStart,
    NextLineStart,
    PrevLineStart,
    CurLine,
    SearchNext(bool),
    Star {
        forward: bool,
        whole: bool,
    },
    Search {
        pattern: String,
        forward: bool,
        offset: SearchOffset,
    },
    /// `/` or `?`: opens the command line for the pattern.
    Prompt(bool),
    Mark {
        name: char,
        exact: bool,
        jump: bool,
    },
    Unmatched {
        open: char,
        close: char,
        forward: bool,
    },
    Section {
        forward: bool,
        brace: char,
    },
    Offset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Exclusive,
    Inclusive,
    Linewise,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Motion(Motion),
    Object { name: char, inner: bool },
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InsertHow {
    Before,
    After,
    LineStart,
    LineEnd,
    Column0,
    Below,
    Above,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scroll {
    LineDown,
    LineUp,
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    Caret(ScrollTo, bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Insert(InsertHow),
    ReplaceMode,
    Visual(VisualKind),
    Select(VisualKind),
    Reselect,
    Put { before: bool, after: bool },
    Join(bool),
    ReplaceChar(char),
    Tilde,
    Undo,
    Redo,
    LineUndo,
    Repeat,
    Increment { delta: i64, progressive: bool },
    Record(char),
    StopRecord,
    Play(char),
    SetMark(char),
    Scroll(Scroll),
    JumpOlder,
    JumpNewer,
    Window(char),
    Ex(&'static str),
    CommandLine,
    SubRepeat,
    SubRepeatAll,
    GotoDeclaration,
    CharInfo,
    FileInfo,
    Tab(bool),
    // Visual mode's own.
    SwapEnds(bool),
    BlockInsert(bool),
    ToggleSelect,
    Dollar,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Motion(Motion),
    Op(Op, Target),
    /// An operator on the visual selection; `lines` for `X`, `D`, `Y`,
    /// `C`, `S`, `R`, which take whole rows.
    VisualOp(Op, bool),
    Object {
        name: char,
        inner: bool,
    },
    Act(Act),
}

#[derive(Clone, Debug)]
pub(crate) struct Cmd {
    pub reg: Option<char>,
    pub count: Option<usize>,
    pub what: What,
    /// The command's keys with its counts left out, for `.`.
    pub keys: Vec<Key>,
}

pub(crate) enum Parse {
    More,
    Bad,
    Done(Cmd),
}

enum Word {
    Op(Op),
    Motion(Motion),
    Act(Act),
    Object(char, bool),
    /// `x`, `D` and kin: an operator with its target, or in visual mode
    /// an operator (on rows for the upper-case ones).
    Short(Op, Target, bool),
}

enum P {
    More,
    Bad,
    Ok(Word, usize),
}

fn plain(keys: &[Key], i: usize) -> Option<Option<char>> {
    keys.get(i).map(|k| k.plain())
}

/// The char a key gives to `f`, `r`, `m` and the others that take one.
fn arg_char(k: &Key) -> Option<char> {
    if k.is_enter() {
        return Some('\n');
    }
    if k.code == KeyCode::Tab && !k.ctrl {
        return Some('\t');
    }
    k.plain()
}

/// One command word at the start of `keys`.
fn word(keys: &[Key], visual: bool, after_op: bool, recording: bool) -> P {
    use Motion as M;
    let Some(k) = keys.first() else {
        return P::More;
    };
    let one = |w: Word| P::Ok(w, 1);
    let mo = |m: Motion| P::Ok(Word::Motion(m), 1);
    // A key and the one after it.
    let with_arg = |f: &dyn Fn(char) -> Option<Word>| -> P {
        let Some(next) = keys.get(1) else {
            return P::More;
        };
        if next.is_escape() {
            return P::Bad;
        }
        match arg_char(next).and_then(f) {
            Some(w) => P::Ok(w, 2),
            None => P::Bad,
        }
    };
    if k.ctrl && !k.alt {
        let KeyCode::Char(c) = k.code else {
            return P::Bad;
        };
        return match c {
            'h' => mo(M::LeftWrap),
            'j' | 'n' => mo(M::Down),
            'p' => mo(M::Up),
            'm' => mo(M::NextLineStart),
            'r' if !visual => one(Word::Act(Act::Redo)),
            'a' => one(Word::Act(Act::Increment {
                delta: 1,
                progressive: false,
            })),
            'x' => one(Word::Act(Act::Increment {
                delta: -1,
                progressive: false,
            })),
            'e' => one(Word::Act(Act::Scroll(Scroll::LineDown))),
            'y' => one(Word::Act(Act::Scroll(Scroll::LineUp))),
            'd' => one(Word::Act(Act::Scroll(Scroll::HalfDown))),
            'u' => one(Word::Act(Act::Scroll(Scroll::HalfUp))),
            'f' => one(Word::Act(Act::Scroll(Scroll::PageDown))),
            'b' => one(Word::Act(Act::Scroll(Scroll::PageUp))),
            'o' if !visual => one(Word::Act(Act::JumpOlder)),
            'i' if !visual => one(Word::Act(Act::JumpNewer)),
            'v' | 'q' => one(Word::Act(Act::Visual(VisualKind::Block))),
            'g' if visual => one(Word::Act(Act::ToggleSelect)),
            'g' => one(Word::Act(Act::FileInfo)),
            'w' => {
                let Some(next) = keys.get(1) else {
                    return P::More;
                };
                match next.code {
                    KeyCode::Char(c) if !next.alt => P::Ok(Word::Act(Act::Window(c)), 2),
                    KeyCode::Left => P::Ok(Word::Act(Act::Window('h')), 2),
                    KeyCode::Right => P::Ok(Word::Act(Act::Window('l')), 2),
                    KeyCode::Up => P::Ok(Word::Act(Act::Window('k')), 2),
                    KeyCode::Down => P::Ok(Word::Act(Act::Window('j')), 2),
                    _ => P::Bad,
                }
            }
            _ => P::Bad,
        };
    }
    if k.alt {
        return P::Bad;
    }
    match k.code {
        KeyCode::Left => return mo(M::Left),
        KeyCode::Right => return mo(M::Right),
        KeyCode::Up => return mo(M::Up),
        KeyCode::Down => return mo(M::Down),
        KeyCode::Home => return mo(M::LineStart),
        KeyCode::End => return mo(M::LineEnd),
        KeyCode::Backspace => return mo(M::LeftWrap),
        KeyCode::Enter => return mo(M::NextLineStart),
        KeyCode::Tab if !visual => return one(Word::Act(Act::JumpNewer)),
        KeyCode::PageDown => return one(Word::Act(Act::Scroll(Scroll::PageDown))),
        KeyCode::PageUp => return one(Word::Act(Act::Scroll(Scroll::PageUp))),
        KeyCode::Insert if !visual => return one(Word::Act(Act::Insert(InsertHow::Before))),
        KeyCode::Delete => return one(Word::Short(Op::Delete, Target::Motion(M::Right), false)),
        KeyCode::Char(_) => {}
        _ => return P::Bad,
    }
    let KeyCode::Char(c) = k.code else {
        return P::Bad;
    };
    if (after_op || visual) && (c == 'i' || c == 'a') {
        let inner = c == 'i';
        return with_arg(&|n| {
            "wWsp()b[]{}B<>\"'`t"
                .contains(n)
                .then_some(Word::Object(n, inner))
        });
    }
    match c {
        'h' => mo(M::Left),
        'l' => mo(M::Right),
        ' ' => mo(M::RightWrap),
        'j' => mo(M::Down),
        'k' => mo(M::Up),
        'w' => mo(M::WordFwd(false)),
        'W' => mo(M::WordFwd(true)),
        'b' => mo(M::WordBack(false)),
        'B' => mo(M::WordBack(true)),
        'e' => mo(M::WordEnd(false)),
        'E' => mo(M::WordEnd(true)),
        '0' => mo(M::LineStart),
        '^' => mo(M::FirstNonBlank),
        '$' if visual => P::Ok(Word::Act(Act::Dollar), 1),
        '$' => mo(M::LineEnd),
        '|' => mo(M::Column),
        'f' | 't' | 'F' | 'T' => with_arg(&|ch| {
            Some(Word::Motion(M::Find {
                ch,
                forward: c == 'f' || c == 't',
                till: c == 't' || c == 'T',
            }))
        }),
        ';' => mo(M::RepeatFind(false)),
        ',' => mo(M::RepeatFind(true)),
        '%' => mo(M::Match),
        '}' => mo(M::ParaFwd),
        '{' => mo(M::ParaBack),
        ')' => mo(M::SentFwd),
        '(' => mo(M::SentBack),
        'H' => mo(M::ScreenTop),
        'M' => mo(M::ScreenMiddle),
        'L' => mo(M::ScreenBottom),
        'G' => mo(M::GotoLine),
        '+' => mo(M::NextLineStart),
        '-' => mo(M::PrevLineStart),
        '_' => mo(M::CurLine),
        'n' => mo(M::SearchNext(false)),
        'N' => mo(M::SearchNext(true)),
        '*' => mo(M::Star {
            forward: true,
            whole: true,
        }),
        '#' => mo(M::Star {
            forward: false,
            whole: true,
        }),
        '/' => mo(M::Prompt(true)),
        '?' => mo(M::Prompt(false)),
        '\'' | '`' => with_arg(&|name| {
            Some(Word::Motion(M::Mark {
                name,
                exact: c == '`',
                jump: true,
            }))
        }),
        '[' | ']' => {
            let forward = c == ']';
            with_arg(&|n| {
                Some(Word::Motion(match (n, forward) {
                    ('(', false) | (')', true) => M::Unmatched {
                        open: '(',
                        close: ')',
                        forward,
                    },
                    ('{', false) | ('}', true) => M::Unmatched {
                        open: '{',
                        close: '}',
                        forward,
                    },
                    ('[', _) | (']', _) => M::Section {
                        forward,
                        brace: if (n == ']') == forward { '{' } else { '}' },
                    },
                    _ => return None,
                }))
            })
        }
        'g' => {
            let Some(next) = keys.get(1) else {
                return P::More;
            };
            if next.is_ctrl('a') || next.is_ctrl('x') {
                let delta = if next.is_ctrl('a') { 1 } else { -1 };
                return P::Ok(
                    Word::Act(Act::Increment {
                        delta,
                        progressive: visual,
                    }),
                    2,
                );
            }
            if next.is_ctrl('h') {
                return P::Ok(Word::Act(Act::Select(VisualKind::Block)), 2);
            }
            let w = match next.code {
                KeyCode::Down => Word::Motion(M::Down),
                KeyCode::Up => Word::Motion(M::Up),
                KeyCode::Home => Word::Motion(M::LineStart),
                KeyCode::End => Word::Motion(M::LineEnd),
                _ => match arg_char(next) {
                    Some('g') => Word::Motion(M::DocStart),
                    Some('e') => Word::Motion(M::WordEndBack(false)),
                    Some('E') => Word::Motion(M::WordEndBack(true)),
                    Some('_') => Word::Motion(M::LastNonBlank),
                    Some('m') | Some('M') => Word::Motion(M::MiddleLine),
                    Some('j') => Word::Motion(M::Down),
                    Some('k') => Word::Motion(M::Up),
                    Some('0') => Word::Motion(M::LineStart),
                    Some('^') => Word::Motion(M::FirstNonBlank),
                    Some('$') => Word::Motion(M::LineEnd),
                    Some('o') => Word::Motion(M::Offset),
                    Some('*') => Word::Motion(M::Star {
                        forward: true,
                        whole: false,
                    }),
                    Some('#') => Word::Motion(M::Star {
                        forward: false,
                        whole: false,
                    }),
                    Some(m @ ('\'' | '`')) => {
                        let Some(name) = keys.get(2) else {
                            return P::More;
                        };
                        let Some(name) = name.plain() else {
                            return P::Bad;
                        };
                        return P::Ok(
                            Word::Motion(M::Mark {
                                name,
                                exact: m == '`',
                                jump: false,
                            }),
                            3,
                        );
                    }
                    Some('~') => Word::Op(Op::Toggle),
                    Some('u') => Word::Op(Op::Lower),
                    Some('U') => Word::Op(Op::Upper),
                    Some('?') => Word::Op(Op::Rot13),
                    Some('q') => Word::Op(Op::Format),
                    Some('w') => Word::Op(Op::FormatKeep),
                    Some('d') | Some('D') => Word::Act(Act::GotoDeclaration),
                    Some('v') => Word::Act(Act::Reselect),
                    Some('i') if !visual => Word::Act(Act::Insert(InsertHow::Last)),
                    Some('I') if !visual => Word::Act(Act::Insert(InsertHow::Column0)),
                    Some('J') => Word::Act(Act::Join(false)),
                    Some('p') => Word::Act(Act::Put {
                        before: false,
                        after: true,
                    }),
                    Some('P') => Word::Act(Act::Put {
                        before: true,
                        after: true,
                    }),
                    Some('h') if !visual => Word::Act(Act::Select(VisualKind::Char)),
                    Some('H') if !visual => Word::Act(Act::Select(VisualKind::Line)),
                    Some('t') => Word::Act(Act::Tab(true)),
                    Some('T') => Word::Act(Act::Tab(false)),
                    Some('&') => Word::Act(Act::SubRepeatAll),
                    Some('a') => Word::Act(Act::CharInfo),
                    _ => return P::Bad,
                },
            };
            P::Ok(w, 2)
        }
        'z' => with_arg(&|n| {
            let s = match n {
                'z' => Scroll::Caret(ScrollTo::Center, false),
                't' => Scroll::Caret(ScrollTo::Top, false),
                'b' => Scroll::Caret(ScrollTo::Bottom, false),
                '\n' => Scroll::Caret(ScrollTo::Top, true),
                '.' => Scroll::Caret(ScrollTo::Center, true),
                '-' => Scroll::Caret(ScrollTo::Bottom, true),
                _ => return None,
            };
            Some(Word::Act(Act::Scroll(s)))
        }),
        'Z' => with_arg(&|n| match n {
            'Z' => Some(Word::Act(Act::Ex("x"))),
            'Q' => Some(Word::Act(Act::Ex("q!"))),
            _ => None,
        }),
        'd' => one(Word::Op(Op::Delete)),
        'c' => one(Word::Op(Op::Change)),
        'y' => one(Word::Op(Op::Yank)),
        '>' => one(Word::Op(Op::Indent)),
        '<' => one(Word::Op(Op::Outdent)),
        '=' => one(Word::Op(Op::Reindent)),
        'x' => one(Word::Short(Op::Delete, Target::Motion(M::Right), false)),
        'X' => one(Word::Short(Op::Delete, Target::Motion(M::Left), true)),
        'D' => one(Word::Short(Op::Delete, Target::Motion(M::LineEnd), true)),
        'C' => one(Word::Short(Op::Change, Target::Motion(M::LineEnd), true)),
        's' => one(Word::Short(Op::Change, Target::Motion(M::Right), false)),
        'S' => one(Word::Short(Op::Change, Target::Line, true)),
        'Y' => one(Word::Short(Op::Yank, Target::Line, true)),
        'R' if visual => one(Word::Short(Op::Change, Target::Line, true)),
        'R' => one(Word::Act(Act::ReplaceMode)),
        'p' => one(Word::Act(Act::Put {
            before: false,
            after: false,
        })),
        'P' => one(Word::Act(Act::Put {
            before: true,
            after: false,
        })),
        'J' => one(Word::Act(Act::Join(true))),
        'r' => with_arg(&|ch| Some(Word::Act(Act::ReplaceChar(ch)))),
        '~' if visual => one(Word::Op(Op::Toggle)),
        '~' => one(Word::Act(Act::Tilde)),
        'u' if visual => one(Word::Op(Op::Lower)),
        'U' if visual => one(Word::Op(Op::Upper)),
        'u' => one(Word::Act(Act::Undo)),
        'U' => one(Word::Act(Act::LineUndo)),
        '.' if !visual => one(Word::Act(Act::Repeat)),
        'q' if recording => one(Word::Act(Act::StopRecord)),
        'q' => with_arg(&|r| {
            (r.is_ascii_alphanumeric() || r == '"').then_some(Word::Act(Act::Record(r)))
        }),
        '@' => with_arg(&|r| {
            (r.is_ascii_alphanumeric() || matches!(r, '@' | ':' | '"' | '+' | '*' | '-' | '.'))
                .then_some(Word::Act(Act::Play(r)))
        }),
        'm' => with_arg(&|r| {
            (r.is_ascii_alphabetic() || matches!(r, '\'' | '`' | '<' | '>' | '[' | ']'))
                .then_some(Word::Act(Act::SetMark(r)))
        }),
        'i' => one(Word::Act(Act::Insert(InsertHow::Before))),
        'a' => one(Word::Act(Act::Insert(InsertHow::After))),
        'I' if visual => one(Word::Act(Act::BlockInsert(false))),
        'A' if visual => one(Word::Act(Act::BlockInsert(true))),
        'I' => one(Word::Act(Act::Insert(InsertHow::LineStart))),
        'A' => one(Word::Act(Act::Insert(InsertHow::LineEnd))),
        'o' if visual => one(Word::Act(Act::SwapEnds(false))),
        'O' if visual => one(Word::Act(Act::SwapEnds(true))),
        'o' => one(Word::Act(Act::Insert(InsertHow::Below))),
        'O' => one(Word::Act(Act::Insert(InsertHow::Above))),
        'v' => one(Word::Act(Act::Visual(VisualKind::Char))),
        'V' => one(Word::Act(Act::Visual(VisualKind::Line))),
        ':' => one(Word::Act(Act::CommandLine)),
        '&' => one(Word::Act(Act::SubRepeat)),
        _ => P::Bad,
    }
}

/// The command in `keys`, or whether more keys may complete it.
pub(crate) fn parse(keys: &[Key], visual: bool, recording: bool) -> Parse {
    let mut i = 0;
    let mut reg = None;
    let mut count: Option<usize> = None;
    let mut kept: Vec<Key> = Vec::new();
    let read_count = |i: &mut usize, count: &mut Option<usize>| loop {
        match plain(keys, *i) {
            Some(Some(d @ '0'..='9')) if d != '0' || count.is_some() => {
                *count = Some(
                    count
                        .unwrap_or(0)
                        .saturating_mul(10)
                        .saturating_add(d as usize - '0' as usize)
                        .min(99_999),
                );
                *i += 1;
            }
            _ => break,
        }
    };
    loop {
        read_count(&mut i, &mut count);
        match plain(keys, i) {
            None => return Parse::More,
            Some(Some('"')) => {
                let Some(r) = keys.get(i + 1) else {
                    return Parse::More;
                };
                let Some(r) = r.plain().filter(|r| {
                    r.is_ascii_alphanumeric()
                        || matches!(r, '"' | '-' | '_' | '+' | '*' | '.' | ':' | '/' | '%')
                }) else {
                    return Parse::Bad;
                };
                reg = Some(r);
                kept.extend_from_slice(&keys[i..i + 2]);
                i += 2;
            }
            _ => break,
        }
    }
    let done = |what: What, used: &[Key], count: Option<usize>, kept: &mut Vec<Key>| {
        kept.extend_from_slice(used);
        Parse::Done(Cmd {
            reg,
            count,
            what,
            keys: std::mem::take(kept),
        })
    };
    match word(&keys[i..], visual, false, recording) {
        P::More => Parse::More,
        P::Bad => Parse::Bad,
        P::Ok(w, n) => {
            let used = &keys[i..i + n];
            match w {
                Word::Motion(m) => done(What::Motion(m), used, count, &mut kept),
                Word::Act(a) => done(What::Act(a), used, count, &mut kept),
                Word::Object(name, inner) if visual => {
                    done(What::Object { name, inner }, used, count, &mut kept)
                }
                Word::Object(..) => Parse::Bad,
                Word::Short(op, _, lines) if visual => {
                    done(What::VisualOp(op, lines), used, count, &mut kept)
                }
                Word::Short(op, target, _) => done(What::Op(op, target), used, count, &mut kept),
                Word::Op(op) if visual => done(What::VisualOp(op, false), used, count, &mut kept),
                Word::Op(op) => {
                    kept.extend_from_slice(used);
                    let mut j = i + n;
                    let mut count2 = None;
                    read_count(&mut j, &mut count2);
                    let total = match (count, count2) {
                        (None, None) => None,
                        (a, b) => Some(a.unwrap_or(1).saturating_mul(b.unwrap_or(1)).min(99_999)),
                    };
                    let op_char = used.last().and_then(Key::plain);
                    let Some(next) = keys.get(j) else {
                        return Parse::More;
                    };
                    if next.is_escape() {
                        return Parse::Bad;
                    }
                    if next.plain().is_some() && next.plain() == op_char {
                        return done(
                            What::Op(op, Target::Line),
                            &keys[j..j + 1],
                            total,
                            &mut kept,
                        );
                    }
                    if n == 2 && next.plain() == Some('g') {
                        match keys.get(j + 1) {
                            None => return Parse::More,
                            Some(k) if k.plain() == op_char => {
                                return done(
                                    What::Op(op, Target::Line),
                                    &keys[j..j + 2],
                                    total,
                                    &mut kept,
                                );
                            }
                            _ => {}
                        }
                    }
                    match word(&keys[j..], false, true, recording) {
                        P::More => Parse::More,
                        P::Bad => Parse::Bad,
                        P::Ok(w, m) => {
                            let used = &keys[j..j + m];
                            match w {
                                Word::Motion(mo) => {
                                    done(What::Op(op, Target::Motion(mo)), used, total, &mut kept)
                                }
                                Word::Object(name, inner) => done(
                                    What::Op(op, Target::Object { name, inner }),
                                    used,
                                    total,
                                    &mut kept,
                                ),
                                _ => Parse::Bad,
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A caret's operated text.
#[derive(Clone, Debug)]
pub(crate) struct Region {
    pub range: Range<usize>,
    pub linewise: bool,
}

impl Exec<'_> {
    pub fn normal_key(&mut self, key: Key) -> bool {
        let visual = self.visual_kind().is_some();
        if let Some(Mode::Select(_)) = Some(self.view.mode) {
            if self.view.pending.is_empty() {
                if let Some(done) = self.select_key(key) {
                    return done;
                }
            }
        }
        if key.is_escape() {
            if !self.view.pending.is_empty() {
                self.view.pending.clear();
                return true;
            }
            if visual {
                self.leave_visual(None);
                self.after_command();
                return true;
            }
            if self.view.insert_normal {
                self.view.insert_normal = false;
                self.view.mode = Mode::Insert;
                return true;
            }
            if self.cur.has_multiple() {
                // Fleet: the second Escape takes the extra carets away.
                self.cur.clear_extra();
                self.clamp_carets();
                return true;
            }
            return false;
        }
        self.view.pending.push(key);
        match parse(&self.view.pending, visual, self.vim.recording.is_some()) {
            Parse::More => true,
            Parse::Bad => {
                let alone = self.view.pending.len() == 1;
                self.view.pending.clear();
                if alone && (key.ctrl || key.alt || !matches!(key.code, KeyCode::Char(_))) {
                    // Not Vim's: the app's to handle.
                    return false;
                }
                self.fail();
                true
            }
            Parse::Done(cmd) => {
                self.view.pending.clear();
                self.run(cmd);
                self.after_command();
                true
            }
        }
    }

    /// After a command in normal or visual mode: back to insert after
    /// insert's Ctrl+O, the carets where normal mode keeps them.
    pub fn after_command(&mut self) {
        if self.view.mode == Mode::Normal {
            if self.view.insert_normal {
                self.view.insert_normal = false;
                self.view.mode = Mode::Insert;
            } else {
                self.clamp_carets();
            }
        }
    }

    fn run(&mut self, cmd: Cmd) {
        let visual = self.visual_kind();
        match cmd.what.clone() {
            What::Motion(Motion::Prompt(forward)) => {
                self.open_command_line(if forward { '/' } else { '?' }, None, cmd.count);
            }
            What::Motion(m) => {
                if visual.is_some() {
                    self.visual_motion(&m, cmd.count);
                } else {
                    self.normal_motion(&m, cmd.count);
                }
            }
            What::Op(op, Target::Motion(Motion::Prompt(forward))) => {
                let pending = PendingOp {
                    op,
                    reg: cmd.reg,
                    count: cmd.count,
                    keys: cmd.keys.clone(),
                };
                self.open_command_line(if forward { '/' } else { '?' }, Some(pending), None);
            }
            What::Op(op, target) => {
                let dot = (op != Op::Yank).then(|| (cmd.keys.clone(), cmd.count, None));
                self.operator(op, cmd.reg, cmd.count, &target, dot);
            }
            What::VisualOp(op, lines) => {
                let extent = self.visual_extent();
                let dot = (op != Op::Yank).then(|| (cmd.keys.clone(), cmd.count, extent));
                self.visual_operator(op, cmd.reg, cmd.count, lines, dot);
            }
            What::Object { name, inner } => self.visual_object(name, inner, cmd.count),
            What::Act(act) => self.act(act, &cmd, visual),
        }
    }

    /// Records a change made by a command complete in normal mode.
    pub fn record_change(&mut self, dot: Option<(Vec<Key>, Option<usize>, Option<VisualExtent>)>) {
        if let Some((keys, count, visual)) = dot {
            self.vim.last_change = Some(LastChange {
                keys,
                count,
                visual,
            });
        }
    }

    // ---- motions -----------------------------------------------------------

    /// Where motion `m` goes from `from`: the target, its kind and the
    /// goal column to keep. `None` when it cannot move.
    pub fn target(
        &mut self,
        m: &Motion,
        from: usize,
        count: Option<usize>,
        op: bool,
        goal: Option<usize>,
    ) -> Option<(usize, Kind, Option<usize>)> {
        use Motion as M;
        let b = &*self.buf;
        let n = count.unwrap_or(1).max(1);
        let len = b.len_chars();
        let row = row_of(b, from);
        let col = from - line_start(b, row);
        let last = last_row(b);
        let fnb = |row: usize| first_non_blank(b, row);
        Some(match m {
            M::Left => {
                if col == 0 {
                    return None;
                }
                (from - n.min(col), Kind::Exclusive, None)
            }
            M::Right => {
                let line_len = b.line_len(row);
                if line_len == 0 || (!op && col + 1 >= line_len) {
                    return None;
                }
                let end = line_start(b, row) + line_len;
                let to = if op {
                    (from + n).min(end)
                } else {
                    (from + n).min(end - 1)
                };
                (to, Kind::Exclusive, None)
            }
            M::LeftWrap | M::RightWrap => {
                let mut p = from;
                for _ in 0..n {
                    if matches!(m, M::LeftWrap) {
                        if p == 0 {
                            break;
                        }
                        p -= 1;
                        if ch(b, p) == '\n' && col_of(b, p) > 0 {
                            p -= 1;
                        }
                    } else {
                        if p + 1 >= len {
                            break;
                        }
                        p += 1;
                        if ch(b, p) == '\n' && col_of(b, p) > 0 && !op {
                            if p + 1 >= len || row_of(b, p + 1) > last {
                                p -= 1;
                                break;
                            }
                            p += 1;
                        }
                    }
                }
                if p == from {
                    return None;
                }
                (p, Kind::Exclusive, None)
            }
            M::Up | M::Down => {
                let to_row = if matches!(m, M::Up) {
                    if row == 0 {
                        return None;
                    }
                    row.saturating_sub(n)
                } else {
                    if row >= last {
                        return None;
                    }
                    (row + n).min(last)
                };
                let goal = goal.unwrap_or(col);
                (at_column(b, to_row, goal), Kind::Linewise, Some(goal))
            }
            M::WordFwd(big) => {
                let mut p = from;
                for _ in 0..n {
                    p = word_forward(b, p, *big);
                }
                if p == from {
                    return None;
                }
                if !op {
                    p = p.min(len.saturating_sub(1));
                    if row_of(b, p) > last {
                        p = clamp_normal(b, p);
                    }
                }
                (p, Kind::Exclusive, None)
            }
            M::WordBack(big) => {
                if from == 0 {
                    return None;
                }
                let mut p = from;
                for _ in 0..n {
                    p = word_back(b, p, *big);
                }
                (p, Kind::Exclusive, None)
            }
            M::WordEnd(big) => {
                let mut p = from;
                for _ in 0..n {
                    p = word_end(b, p, *big);
                }
                if p == from && !op {
                    return None;
                }
                (p, Kind::Inclusive, None)
            }
            M::WordEndBack(big) => {
                if from == 0 {
                    return None;
                }
                let mut p = from;
                for _ in 0..n {
                    p = word_end_back(b, p, *big);
                }
                (p, Kind::Inclusive, None)
            }
            M::LineStart => (line_start(b, row), Kind::Exclusive, None),
            M::FirstNonBlank => (fnb(row), Kind::Exclusive, None),
            M::LineEnd => {
                let r = (row + n - 1).min(last);
                let end = line_end(b, r);
                let at = if op || b.line_len(r) == 0 {
                    end
                } else {
                    end - 1
                };
                let kind = if op { Kind::Exclusive } else { Kind::Inclusive };
                (at, kind, Some(usize::MAX))
            }
            M::LastNonBlank => {
                let r = (row + n - 1).min(last);
                (last_non_blank(b, r), Kind::Inclusive, None)
            }
            M::MiddleLine => {
                let line_len = b.line_len(row);
                let c = count
                    .map(|c| line_len * c.min(100) / 100)
                    .unwrap_or(line_len / 2);
                (
                    line_start(b, row) + c.min(line_len.saturating_sub(1)),
                    Kind::Exclusive,
                    None,
                )
            }
            M::Column => {
                let line_len = b.line_len(row);
                (
                    line_start(b, row) + (n - 1).min(line_len.saturating_sub(1)),
                    Kind::Exclusive,
                    None,
                )
            }
            M::Find {
                ch: c,
                forward,
                till,
            } => {
                let to = find_in_line(b, from, *c, *forward, *till, n, false)?;
                (
                    to,
                    if *forward {
                        Kind::Inclusive
                    } else {
                        Kind::Exclusive
                    },
                    None,
                )
            }
            M::RepeatFind(reverse) => {
                let f = self.vim.last_find.clone()?;
                let forward = f.forward != *reverse;
                let to = find_in_line(self.buf, from, f.ch, forward, f.till, n, true)?;
                (
                    to,
                    if forward {
                        Kind::Inclusive
                    } else {
                        Kind::Exclusive
                    },
                    None,
                )
            }
            M::Match => match count {
                Some(c) => {
                    let lines = last + 1;
                    let r = ((c.min(100) * lines).div_ceil(100)).max(1) - 1;
                    (fnb(r), Kind::Linewise, None)
                }
                None => (matching(b, from)?, Kind::Inclusive, None),
            },
            M::ParaFwd | M::ParaBack => {
                let mut p = from;
                for _ in 0..n {
                    p = if matches!(m, M::ParaFwd) {
                        paragraph_forward(b, p)
                    } else {
                        paragraph_backward(b, p)
                    };
                }
                if p == from {
                    return None;
                }
                (p, Kind::Exclusive, None)
            }
            M::SentFwd | M::SentBack => {
                let mut p = from;
                for _ in 0..n {
                    p = if matches!(m, M::SentFwd) {
                        sentence_forward(b, p)
                    } else {
                        sentence_backward(b, p)
                    };
                }
                (p, Kind::Exclusive, None)
            }
            M::ScreenTop | M::ScreenMiddle | M::ScreenBottom => {
                let vp = self.ctx.viewport;
                let top = vp.top.min(last);
                let bottom = (vp.top + vp.rows.max(1) - 1).min(last);
                let r = match m {
                    M::ScreenTop => (top + n - 1).min(bottom),
                    M::ScreenBottom => bottom.saturating_sub(n - 1).max(top),
                    _ => top + (bottom - top) / 2,
                };
                (fnb(r), Kind::Linewise, None)
            }
            M::GotoLine => {
                let r = count.map(|c| c - 1).unwrap_or(last).min(last);
                (fnb(r), Kind::Linewise, None)
            }
            M::DocStart => {
                let r = count.map(|c| c - 1).unwrap_or(0).min(last);
                (fnb(r), Kind::Linewise, None)
            }
            M::NextLineStart => {
                if row + n > last {
                    return None;
                }
                (fnb(row + n), Kind::Linewise, None)
            }
            M::PrevLineStart => {
                if row < n {
                    return None;
                }
                (fnb(row - n), Kind::Linewise, None)
            }
            M::CurLine => ((fnb((row + n - 1).min(last))), Kind::Linewise, None),
            M::Offset => {
                let byte = (n - 1).min(b.rope().len_bytes());
                (b.byte_to_char(byte), Kind::Exclusive, None)
            }
            M::Unmatched {
                open,
                close,
                forward,
            } => {
                let mut p = from;
                for _ in 0..n {
                    p = scan_unmatched(
                        b,
                        if *forward { p + 1 } else { p },
                        *open,
                        *close,
                        *forward,
                    )?;
                }
                (p, Kind::Exclusive, None)
            }
            M::Section { forward, brace } => {
                let mut p = from;
                for _ in 0..n {
                    p = section(b, p, *forward, *brace);
                }
                (p, Kind::Exclusive, None)
            }
            M::Mark { name, exact, .. } => {
                let (file, at) = self.mark(*name)?;
                if let Some(path) = file {
                    self.open_other(path, at);
                    return None;
                }
                let b = &*self.buf;
                if *exact {
                    (at, Kind::Exclusive, None)
                } else {
                    (first_non_blank(b, row_of(b, at)), Kind::Linewise, None)
                }
            }
            M::SearchNext(reverse) => {
                let Some(s) = self.vim.last_search.clone() else {
                    self.error("E35: No previous regular expression");
                    return None;
                };
                self.vim.highlight = true;
                self.highlight_effect();
                return self.search_motion(
                    &s.pattern,
                    s.forward != *reverse,
                    &s.offset,
                    from,
                    n,
                    false,
                );
            }
            M::Star { forward, whole } => {
                let (word_range, _) = self.word_under(from)?;
                let word = self.buf.slice(word_range);
                let escaped = crate::pattern::escape(&word);
                let pattern = if *whole && word.chars().all(is_keyword) {
                    format!("\\<{escaped}\\>")
                } else {
                    escaped
                };
                self.set_search(&pattern, *forward, SearchOffset::default());
                return self.search_motion(
                    &pattern,
                    *forward,
                    &SearchOffset::default(),
                    from,
                    n,
                    true,
                );
            }
            M::Search {
                pattern,
                forward,
                offset,
            } => {
                return self.search_motion(pattern, *forward, offset, from, n, false);
            }
            M::Prompt(_) => return None,
        })
    }

    /// A jump into another file through its mark.
    pub fn open_other(&mut self, path: String, at: usize) {
        self.out.push(Effect::OpenAt { path, offset: at });
    }

    /// The keyword under or after `at` on its row (for `*`), else the
    /// non-blank run there.
    pub fn word_under(&self, at: usize) -> Option<(Range<usize>, bool)> {
        let b = &*self.buf;
        let row = row_of(b, at);
        let end = line_end(b, row);
        let mut p = at;
        while p < end && !is_keyword(ch(b, p)) {
            p += 1;
        }
        let keyword = p < end;
        if !keyword {
            p = at;
            while p < end && ch(b, p).is_whitespace() {
                p += 1;
            }
            if p >= end {
                return None;
            }
        }
        let test = |c: char| {
            if keyword {
                is_keyword(c)
            } else {
                !c.is_whitespace()
            }
        };
        let start_row = line_start(b, row);
        let mut s = p;
        while s > start_row && test(ch(b, s - 1)) {
            s -= 1;
        }
        let mut e = p;
        while e < end && test(ch(b, e)) {
            e += 1;
        }
        Some((s..e, keyword))
    }

    fn is_jump(m: &Motion) -> bool {
        use Motion as M;
        matches!(
            m,
            M::Match
                | M::ParaFwd
                | M::ParaBack
                | M::SentFwd
                | M::SentBack
                | M::ScreenTop
                | M::ScreenMiddle
                | M::ScreenBottom
                | M::GotoLine
                | M::DocStart
                | M::SearchNext(_)
                | M::Star { .. }
                | M::Search { .. }
                | M::Mark { jump: true, .. }
                | M::Section { .. }
        )
    }

    fn remember_find(&mut self, m: &Motion) {
        if let Motion::Find { ch, forward, till } = m {
            self.vim.last_find = Some(Find {
                ch: *ch,
                forward: *forward,
                till: *till,
            });
        }
    }

    pub fn normal_motion(&mut self, m: &Motion, count: Option<usize>) {
        self.remember_find(m);
        let heads = self.heads();
        let primary = self.primary();
        let mut moved = false;
        let mut new = Vec::with_capacity(heads.len());
        let mut goals = Vec::new();
        for (i, &h) in heads.iter().enumerate() {
            // Searches and jumps go once, from the primary caret, for all.
            let goal = self.goal_at(h);
            match self.target(m, h, count, false, goal) {
                Some((to, _, goal)) => {
                    moved = true;
                    let to = clamp_normal(self.buf, to);
                    new.push(to);
                    if let Some(g) = goal {
                        goals.push((to, g));
                    }
                }
                None => new.push(h),
            }
            if self.failed && i == primary {
                break;
            }
        }
        if !moved {
            if !self.failed && !matches!(m, Motion::Mark { .. }) {
                self.fail();
            }
            return;
        }
        if Self::is_jump(m) {
            self.push_jump();
        }
        if new.len() == heads.len() {
            self.set_carets(new, primary);
        }
        self.view.goals = goals;
    }

    fn visual_motion(&mut self, m: &Motion, count: Option<usize>) {
        self.remember_find(m);
        let kind = self.visual_kind().unwrap_or(VisualKind::Char);
        if kind == VisualKind::Block {
            self.view.block_dollar = false;
        }
        let len = self.buf.len_chars();
        let mut vis = self.view.visual.clone();
        let mut any = false;
        for v in &mut vis {
            let goal = self.goal_at(v.head);
            if let Some((to, _, goal)) = self.target(m, v.head, count, false, goal) {
                let to = if len == 0 { 0 } else { to.min(len - 1) };
                let to = if row_of(self.buf, to) > last_row(self.buf) {
                    clamp_normal(self.buf, to)
                } else {
                    to
                };
                v.head = to;
                any = true;
                self.view.goals.retain(|(h, _)| *h != to);
                if let Some(g) = goal {
                    self.view.goals.push((to, g));
                }
            }
        }
        if !any {
            if !self.failed {
                self.fail();
            }
            return;
        }
        if Self::is_jump(m) {
            self.push_jump();
        }
        self.view.visual = vis;
        self.render_visual();
    }

    fn visual_object(&mut self, name: char, inner: bool, count: Option<usize>) {
        let mut vis = self.view.visual.clone();
        let mut linewise = false;
        for v in &mut vis {
            let Some(span) = object(self.buf, v.head, name, inner, count.unwrap_or(1)) else {
                continue;
            };
            if span.range.is_empty() {
                continue;
            }
            linewise |= span.linewise;
            if v.anchor == v.head {
                v.anchor = span.range.start;
            } else {
                v.anchor = v.anchor.min(span.range.start);
            }
            v.head = span.range.end - 1;
        }
        self.view.visual = vis;
        if linewise && self.visual_kind() == Some(VisualKind::Char) {
            self.view.mode = Mode::Visual(VisualKind::Line);
        }
        self.render_visual();
    }

    // ---- operators ---------------------------------------------------------

    /// The text `target` takes from caret `h` for operator `op`.
    fn region(
        &mut self,
        op: Op,
        h: usize,
        count: Option<usize>,
        target: &Target,
    ) -> Option<(Region, bool)> {
        let b = &*self.buf;
        match target {
            Target::Line => {
                let row = row_of(b, h);
                let last = (row + count.unwrap_or(1) - 1).min(last_row(b));
                Some((
                    Region {
                        range: line_start(b, row)..line_start(b, last),
                        linewise: true,
                    },
                    false,
                ))
            }
            Target::Object { name, inner } => {
                let Span { range, linewise } = object(b, h, *name, *inner, count.unwrap_or(1))?;
                // A linewise region holds its last row's char, not the next row's.
                let range = if linewise && range.end > range.start {
                    range.start..range.end - 1
                } else {
                    range
                };
                Some((Region { range, linewise }, true))
            }
            Target::Motion(m) => {
                let m = match (op, m) {
                    // `cw` is `ce` on a word.
                    (Op::Change, Motion::WordFwd(big)) if !ch(b, h).is_whitespace() => {
                        Motion::WordEnd(*big)
                    }
                    _ => m.clone(),
                };
                self.remember_find(&m);
                let (to, kind, _) = if matches!(m, Motion::WordEnd(_))
                    && matches!(target, Target::Motion(Motion::WordFwd(_)))
                {
                    // `cw` on the last char of a word changes just it.
                    let mut p = h;
                    let b = &*self.buf;
                    let big = matches!(m, Motion::WordEnd(true));
                    for i in 0..count.unwrap_or(1) {
                        let at_end = class(ch(b, p + 1), big) != class(ch(b, p), big);
                        if !(i == 0 && at_end) {
                            p = word_end(b, p, big);
                        }
                    }
                    (p, Kind::Inclusive, None)
                } else {
                    self.target(&m, h, count, true, None)?
                };
                let b = &*self.buf;
                let big = matches!(
                    m,
                    Motion::Match
                        | Motion::SentFwd
                        | Motion::SentBack
                        | Motion::ParaFwd
                        | Motion::ParaBack
                        | Motion::SearchNext(_)
                        | Motion::Search { .. }
                        | Motion::Star { .. }
                        | Motion::Mark { exact: true, .. }
                );
                let (start, mut end) = (h.min(to), h.max(to));
                let region = match kind {
                    Kind::Linewise => Region {
                        range: start..end,
                        linewise: true,
                    },
                    Kind::Inclusive => Region {
                        range: start..(end + 1).min(b.len_chars()),
                        linewise: false,
                    },
                    Kind::Exclusive => {
                        if matches!(m, Motion::WordFwd(_)) && row_of(b, end) > row_of(b, start) {
                            // `dw` on a row's last word stops at the row's end.
                            while end > start && ch(b, end - 1).is_whitespace() {
                                end -= 1;
                            }
                            if end == start {
                                end = line_end(b, row_of(b, start));
                            }
                        }
                        let (sr, er) = (row_of(b, start), row_of(b, end));
                        if er > sr && end == line_start(b, er) && !matches!(m, Motion::WordFwd(_)) {
                            if start <= first_non_blank(b, sr) {
                                Region {
                                    range: start..line_end(b, er - 1),
                                    linewise: true,
                                }
                            } else {
                                Region {
                                    range: start..line_end(b, er - 1),
                                    linewise: false,
                                }
                            }
                        } else {
                            Region {
                                range: start..end,
                                linewise: false,
                            }
                        }
                    }
                };
                Some((region, big))
            }
        }
    }

    /// An operator with a target, at every caret.
    pub fn operator(
        &mut self,
        op: Op,
        reg: Option<char>,
        count: Option<usize>,
        target: &Target,
        dot: Option<(Vec<Key>, Option<usize>, Option<VisualExtent>)>,
    ) {
        let heads = self.heads();
        let is_jump = matches!(target, Target::Motion(m) if Self::is_jump(m));
        let mut regions = Vec::new();
        let mut big = false;
        for &h in &heads {
            match self.region(op, h, count, target) {
                Some((r, b)) => {
                    big |= b;
                    regions.push(r);
                }
                None => {
                    if !self.failed {
                        self.fail();
                    }
                    return;
                }
            }
        }
        if is_jump {
            self.push_jump();
        }
        self.operate(op, reg, regions, big, 1, dot, false);
    }

    /// The visual selection's extent, for `.` to take as much again.
    pub fn visual_extent(&self) -> Option<VisualExtent> {
        let kind = self.visual_kind()?;
        let v = *self
            .view
            .visual
            .get(self.view.visual_primary)
            .or(self.view.visual.first())?;
        let b = &*self.buf;
        let (s, e) = (v.anchor.min(v.head), v.anchor.max(v.head));
        let (sp, ep) = (point(b, s), point(b, e));
        let rows = ep.row - sp.row + 1;
        let cols = match kind {
            VisualKind::Char if rows == 1 => e - s + 1,
            VisualKind::Char => ep.column + 1,
            VisualKind::Line => 0,
            VisualKind::Block => {
                let (_, _, c0, c1) = self.block_rect();
                c1.saturating_sub(c0).saturating_add(1)
            }
        };
        Some(VisualExtent {
            kind,
            rows,
            cols,
            dollar: self.view.block_dollar,
        })
    }

    fn visual_regions(&self, lines: bool) -> Vec<Region> {
        let kind = self.visual_kind().unwrap_or(VisualKind::Char);
        let b = &*self.buf;
        let len = b.len_chars();
        let mut regions: Vec<Region> = self
            .view
            .visual
            .iter()
            .map(|v| {
                let (s, e) = (v.anchor.min(v.head), v.anchor.max(v.head));
                if kind == VisualKind::Line || lines {
                    Region {
                        range: s..e,
                        linewise: true,
                    }
                } else {
                    Region {
                        range: s..(e + 1).min(len),
                        linewise: false,
                    }
                }
            })
            .collect();
        regions.sort_by_key(|r| r.range.start);
        regions
    }

    /// An operator on the visual selection.
    pub fn visual_operator(
        &mut self,
        op: Op,
        reg: Option<char>,
        count: Option<usize>,
        lines: bool,
        dot: Option<(Vec<Key>, Option<usize>, Option<VisualExtent>)>,
    ) {
        let kind = self.visual_kind().unwrap_or(VisualKind::Char);
        if kind == VisualKind::Block {
            if lines && matches!(op, Op::Delete | Op::Change) {
                self.view.block_dollar = true;
            }
            if !(lines && op == Op::Yank) {
                return self.block_operator(op, reg, count, dot);
            }
        }
        let regions = self.visual_regions(lines);
        self.leave_visual(Some(regions.iter().map(|r| r.range.start).collect()));
        let levels = count.unwrap_or(1);
        self.operate(op, reg, regions, true, levels, dot, true);
    }

    /// Does `op` on `regions` (one per caret, text order).
    #[allow(clippy::too_many_arguments)]
    pub fn operate(
        &mut self,
        op: Op,
        reg: Option<char>,
        regions: Vec<Region>,
        big: bool,
        levels: usize,
        dot: Option<(Vec<Key>, Option<usize>, Option<VisualExtent>)>,
        from_visual: bool,
    ) {
        let primary = self.primary().min(regions.len().saturating_sub(1));
        let rows: Vec<(usize, usize)> = regions.iter().map(|r| region_rows(self.buf, r)).collect();
        let texts: Vec<String> = {
            let b = &*self.buf;
            regions
                .iter()
                .zip(&rows)
                .map(|(r, &(f, l))| {
                    if r.linewise {
                        let mut t = b.slice(line_start(b, f)..line_with_break(b, l).end);
                        if !t.ends_with('\n') {
                            t.push('\n');
                        }
                        t
                    } else {
                        b.slice(r.range.clone())
                    }
                })
                .collect()
        };
        let linewise = regions.iter().any(|r| r.linewise);
        let register = Register {
            kind: if linewise {
                RegKind::Lines
            } else {
                RegKind::Chars
            },
            text: if linewise {
                texts.concat()
            } else {
                texts.join("\n")
            },
            carets: if texts.len() > 1 {
                texts.clone()
            } else {
                Vec::new()
            },
        };
        let depth = self.buf.undo_depth();
        match op {
            Op::Yank => {
                self.write_register(reg, register, Write::Yank);
                let b = &*self.buf;
                let heads: Vec<usize> = regions
                    .iter()
                    .zip(&rows)
                    .zip(self.heads())
                    .map(|((r, &(f, _)), h)| {
                        if !r.linewise {
                            r.range.start
                        } else if from_visual {
                            line_start(b, f)
                        } else if row_of(b, h) > f {
                            at_column(b, f, col_of(b, h))
                        } else {
                            h
                        }
                    })
                    .collect();
                if heads.len() == regions.len() {
                    self.set_carets(heads, primary);
                }
                if let Some(r) = regions.first() {
                    self.set_mark('[', r.range.start);
                }
            }
            Op::Delete => {
                self.write_register(reg, register, Write::Delete { big });
                let b = &*self.buf;
                let edits: Vec<(Range<usize>, String, usize)> = regions
                    .iter()
                    .zip(&rows)
                    .map(|(r, &(f, l))| {
                        if r.linewise {
                            (rows_range(b, f, l), String::new(), 0)
                        } else {
                            (r.range.clone(), String::new(), 0)
                        }
                    })
                    .collect();
                self.edit(edits, primary);
                if linewise {
                    let b = &*self.buf;
                    let heads: Vec<usize> = self
                        .heads()
                        .into_iter()
                        .map(|h| first_non_blank(b, row_of(b, clamp_normal(b, h))))
                        .collect();
                    let p = self.primary();
                    self.set_carets(heads, p);
                }
                self.record_change(dot);
            }
            Op::Change => {
                self.write_register(reg, register, Write::Delete { big });
                let b = &*self.buf;
                let edits: Vec<(Range<usize>, String, usize)> = regions
                    .iter()
                    .zip(&rows)
                    .map(|(r, &(f, l))| {
                        if r.linewise {
                            let indent: String = b
                                .line(f)
                                .chars()
                                .take_while(|c| is_blank_char(*c))
                                .collect();
                            let n = indent.chars().count();
                            (line_start(b, f)..line_end(b, l), indent, n)
                        } else {
                            (r.range.clone(), String::new(), 0)
                        }
                    })
                    .collect();
                self.edit(edits, primary);
                self.begin_insert_session(depth, 1, Repeat::None, dot, false);
            }
            Op::Lower | Op::Upper | Op::Toggle | Op::Rot13 => {
                let b = &*self.buf;
                let edits: Vec<(Range<usize>, String, usize)> = regions
                    .iter()
                    .zip(&rows)
                    .map(|(r, &(f, l))| {
                        let range = if r.linewise {
                            line_start(b, f)..line_end(b, l)
                        } else {
                            r.range.clone()
                        };
                        let text: String = b
                            .slice(range.clone())
                            .chars()
                            .map(|c| case_op(op, c))
                            .collect();
                        (range, text, 0)
                    })
                    .collect();
                self.edit(edits, primary);
                self.record_change(dot);
            }
            Op::Indent | Op::Outdent => {
                let b = &*self.buf;
                let mut edits = Vec::new();
                for &(f, l) in &rows {
                    for row in f..=l {
                        if let Some((r, t, _)) = shift_row(b, row, op == Op::Indent, levels) {
                            edits.push((r, t));
                        }
                    }
                }
                self.note_line_undo();
                self.cur.replace_ranges_in_place(self.buf, edits);
                let b = &*self.buf;
                let heads = rows.iter().map(|&(f, _)| first_non_blank(b, f)).collect();
                self.set_carets(heads, primary);
                self.record_change(dot);
            }
            Op::Reindent => {
                let b = &*self.buf;
                let heads = rows.iter().map(|&(f, _)| first_non_blank(b, f)).collect();
                for &(f, l) in &rows {
                    self.out.push(Effect::Reindent(f..l + 1));
                }
                self.set_carets(heads, primary);
            }
            Op::Format | Op::FormatKeep => {
                let width = self.vim.options.textwidth.max(1);
                let keep = self.heads();
                let b = &*self.buf;
                let mut edits = Vec::new();
                let mut lasts = Vec::new();
                for &(f, l) in &rows {
                    let lines: Vec<String> = (f..=l).map(|row| b.line(row)).collect();
                    let new = format_lines(&lines, width);
                    lasts.push(f + new.len().saturating_sub(1));
                    edits.push((line_start(b, f)..line_end(b, l), new.join("\n")));
                }
                self.note_line_undo();
                self.cur.replace_ranges_in_place(self.buf, edits);
                let b = &*self.buf;
                let heads: Vec<usize> = if op == Op::Format {
                    lasts.iter().map(|&r| first_non_blank(b, r)).collect()
                } else {
                    keep.into_iter().map(|h| clamp_normal(b, h)).collect()
                };
                self.set_carets(heads, primary);
                self.record_change(dot);
            }
        }
        if op != Op::Change {
            self.buf.merge_undo_steps(depth);
        }
    }

    /// An operator on a visual block.
    fn block_operator(
        &mut self,
        op: Op,
        reg: Option<char>,
        count: Option<usize>,
        dot: Option<(Vec<Key>, Option<usize>, Option<VisualExtent>)>,
    ) {
        let (r0, r1, c0, c1) = self.block_rect();
        let b = &*self.buf;
        let pieces: Vec<Range<usize>> = (r0..=r1)
            .map(|row| {
                let start = line_start(b, row);
                let len = b.line_len(row);
                start + c0.min(len)..start + c1.saturating_add(1).min(len)
            })
            .collect();
        let texts: Vec<String> = pieces.iter().map(|r| b.slice(r.clone())).collect();
        let corner = line_start(b, r0) + c0.min(b.line_len(r0));
        self.leave_visual(Some(vec![corner]));
        let depth = self.buf.undo_depth();
        let block_reg = Register {
            kind: RegKind::Block,
            text: texts.join("\n"),
            carets: Vec::new(),
        };
        match op {
            Op::Yank => {
                self.write_register(reg, block_reg, Write::Yank);
            }
            Op::Delete | Op::Change => {
                self.write_register(reg, block_reg, Write::Delete { big: true });
                let edits: Vec<(Range<usize>, String)> =
                    pieces.iter().map(|r| (r.clone(), String::new())).collect();
                self.cur.replace_ranges_in_place(self.buf, edits);
                if op == Op::Delete {
                    let corner = clamp_normal(self.buf, line_start(self.buf, r0) + c0);
                    self.set_carets(vec![corner], 0);
                    self.record_change(dot);
                } else {
                    let b = &*self.buf;
                    let carets: Vec<usize> = (r0..=r1)
                        .filter(|&row| b.line_len(row) > c0)
                        .map(|row| line_start(b, row) + c0)
                        .collect();
                    self.set_carets(carets, 0);
                    self.begin_insert_session(depth, 1, Repeat::None, dot, true);
                    return;
                }
            }
            Op::Lower | Op::Upper | Op::Toggle | Op::Rot13 => {
                let edits = pieces
                    .iter()
                    .zip(&texts)
                    .map(|(r, t)| (r.clone(), t.chars().map(|c| case_op(op, c)).collect()))
                    .collect();
                self.cur.replace_ranges_in_place(self.buf, edits);
                self.set_carets(vec![corner], 0);
                self.record_change(dot);
            }
            Op::Indent | Op::Outdent => {
                let b = &*self.buf;
                let edits: Vec<(Range<usize>, String)> = (r0..=r1)
                    .filter_map(|row| shift_row(b, row, op == Op::Indent, count.unwrap_or(1)))
                    .map(|(r, t, _)| (r, t))
                    .collect();
                self.cur.replace_ranges_in_place(self.buf, edits);
                let corner = first_non_blank(self.buf, r0);
                self.set_carets(vec![corner], 0);
                self.record_change(dot);
            }
            Op::Reindent => {
                self.out.push(Effect::Reindent(r0..r1 + 1));
            }
            Op::Format | Op::FormatKeep => {
                let regions = vec![Region {
                    range: line_start(self.buf, r0)..line_start(self.buf, r1),
                    linewise: true,
                }];
                self.operate(op, reg, regions, true, 1, dot, true);
            }
        }
        self.buf.merge_undo_steps(depth);
    }

    // ---- actions -----------------------------------------------------------

    fn act(&mut self, act: Act, cmd: &Cmd, visual: Option<VisualKind>) {
        let count = cmd.count;
        let n = count.unwrap_or(1).max(1);
        let dot = Some((cmd.keys.clone(), count, None));
        match act {
            Act::Insert(how) => {
                if visual.is_some() {
                    return;
                }
                self.start_insert(how, n, dot);
            }
            Act::ReplaceMode => {
                let depth = self.buf.undo_depth();
                self.begin_insert_session(depth, n, Repeat::None, dot, false);
                self.view.mode = Mode::Replace;
            }
            Act::Visual(kind) => match visual {
                Some(k) if k == kind => self.leave_visual(None),
                Some(_) => {
                    if kind == VisualKind::Block {
                        let p = self.view.visual_primary.min(self.view.visual.len() - 1);
                        self.view.visual = vec![self.view.visual[p]];
                    }
                    self.view.mode = Mode::Visual(kind);
                    self.render_visual();
                }
                None => self.enter_visual(kind, count, false),
            },
            Act::Select(kind) => self.enter_visual(kind, None, true),
            Act::ToggleSelect => {
                self.view.mode = match self.view.mode {
                    Mode::Visual(k) => Mode::Select(k),
                    Mode::Select(k) => Mode::Visual(k),
                    m => m,
                };
            }
            Act::Reselect => self.reselect(),
            Act::Put { before, after } => {
                if visual.is_some() {
                    self.visual_put(cmd.reg, before, n);
                } else {
                    self.put(cmd.reg, before, after, n);
                    self.record_change(dot);
                }
            }
            Act::Join(spaces) => {
                if visual.is_some() {
                    let extent = self.visual_extent();
                    let regions = self.visual_regions(true);
                    self.leave_visual(None);
                    let rows: Vec<(usize, usize)> = regions
                        .iter()
                        .map(|r| {
                            let f = row_of(self.buf, r.range.start);
                            let l = row_of(self.buf, r.range.end).max(f + 1);
                            (f, l - f + 1)
                        })
                        .collect();
                    self.join(rows, spaces);
                    self.record_change(Some((cmd.keys.clone(), count, extent)));
                } else {
                    let rows = self
                        .heads()
                        .iter()
                        .map(|&h| (row_of(self.buf, h), n.max(2)))
                        .collect();
                    self.join(rows, spaces);
                    self.record_change(dot);
                }
            }
            Act::ReplaceChar(c) => {
                if visual.is_some() {
                    let extent = self.visual_extent();
                    self.visual_replace(c);
                    self.record_change(Some((cmd.keys.clone(), count, extent)));
                } else {
                    self.replace_chars(c, n);
                    self.record_change(dot);
                }
            }
            Act::Tilde => {
                self.tilde(n);
                self.record_change(dot);
            }
            Act::Undo => {
                for _ in 0..n {
                    if !self.buf.can_undo() {
                        self.out
                            .push(Effect::Message("Already at oldest change".into()));
                        break;
                    }
                    self.cur.undo(self.buf);
                }
                self.collapse_after_history();
            }
            Act::Redo => {
                for _ in 0..n {
                    if !self.buf.can_redo() {
                        self.out
                            .push(Effect::Message("Already at newest change".into()));
                        break;
                    }
                    self.cur.redo(self.buf);
                }
                self.collapse_after_history();
            }
            Act::LineUndo => self.line_undo(),
            Act::Repeat => self.repeat(count),
            Act::Increment { delta, progressive } => {
                if visual.is_some() {
                    let extent = self.visual_extent();
                    self.visual_increment(delta * n as i64, progressive);
                    self.record_change(Some((cmd.keys.clone(), count, extent)));
                } else {
                    self.increment(delta * n as i64);
                    self.record_change(dot);
                }
            }
            Act::Record(r) => {
                self.vim.recording = Some((r, Vec::new()));
            }
            Act::StopRecord => {
                if let Some((r, mut keys)) = self.vim.recording.take() {
                    keys.pop();
                    let text = crate::key::keys_to_register(&keys);
                    self.vim.registers.set(r, Register::chars(text));
                }
            }
            Act::Play(r) => self.play_register(r, n),
            Act::SetMark(c) => {
                let at = self.head();
                self.set_mark(c, at);
            }
            Act::Scroll(s) => self.scroll(s, count),
            Act::JumpOlder => self.jump(-(n as isize)),
            Act::JumpNewer => self.jump(n as isize),
            Act::Window(c) => self.window(c),
            Act::Ex(cmd) => self.ex(cmd),
            Act::CommandLine => {
                if visual.is_some() {
                    self.leave_visual(None);
                    self.open_command_line(':', None, None);
                    if let Some(c) = &mut self.view.cmd {
                        c.text = "'<,'>".chars().collect();
                        c.caret = 5;
                    }
                } else {
                    self.open_command_line(':', None, None);
                    if let Some(n) = count {
                        let text = if n == 1 {
                            ".".to_string()
                        } else {
                            format!(".,.+{}", n - 1)
                        };
                        if let Some(c) = &mut self.view.cmd {
                            c.caret = text.chars().count();
                            c.text = text.chars().collect();
                        }
                    }
                }
            }
            Act::SubRepeat => {
                self.ex("s");
                self.record_change(dot);
            }
            Act::SubRepeatAll => {
                self.ex("%s//~/&");
                self.record_change(dot);
            }
            Act::GotoDeclaration => self.out.push(Effect::GotoDeclaration),
            Act::CharInfo => {
                let c = ch(self.buf, self.head());
                if self.head() >= self.buf.len_chars() {
                    self.out.push(Effect::Message("NUL".into()));
                } else {
                    let v = c as u32;
                    let shown = if v < 0x20 {
                        format!("^{}", char::from_u32(v + 0x40).unwrap())
                    } else {
                        c.to_string()
                    };
                    self.out.push(Effect::Message(format!(
                        "<{shown}> {v}, Hex {v:02x}, Oct {v:03o}"
                    )));
                }
            }
            Act::FileInfo => {
                let lines = last_row(self.buf) + 1;
                let row = row_of(self.buf, self.head()) + 1;
                let name = self.ctx.file.unwrap_or("[No Name]");
                let modified = if self.buf.is_dirty() {
                    " [Modified]"
                } else {
                    ""
                };
                self.out.push(Effect::Message(format!(
                    "\"{name}\"{modified} {lines} line{} --{}%--",
                    if lines == 1 { "" } else { "s" },
                    row * 100 / lines
                )));
            }
            Act::Tab(next) => {
                let step = if next { 1 } else { -1 };
                self.out.push(Effect::NextTab(step * n as isize));
            }
            Act::SwapEnds(columns) => {
                let kind = self.visual_kind().unwrap_or(VisualKind::Char);
                for v in &mut self.view.visual {
                    if columns && kind == VisualKind::Block {
                        let a = point(self.buf, v.anchor);
                        let h = point(self.buf, v.head);
                        v.anchor = self.buf.point_to_offset(Point::new(a.row, h.column));
                        v.head = self.buf.point_to_offset(Point::new(h.row, a.column));
                    } else {
                        std::mem::swap(&mut v.anchor, &mut v.head);
                    }
                }
                self.render_visual();
            }
            Act::BlockInsert(append) => {
                let extent = self.visual_extent();
                self.block_insert(append, Some((cmd.keys.clone(), count, extent)));
            }
            Act::Dollar => {
                if visual == Some(VisualKind::Block) {
                    self.view.block_dollar = true;
                    self.render_visual();
                } else {
                    self.visual_motion(&Motion::LineEnd, count);
                    // `$` in visual mode takes the line break too.
                    let b = &*self.buf;
                    for v in &mut self.view.visual {
                        v.head =
                            line_end(b, row_of(b, v.head)).min(b.len_chars().saturating_sub(1));
                    }
                    self.render_visual();
                }
            }
        }
    }

    /// Undo and redo bring back the carets of the step; normal mode wants
    /// carets, not selections.
    fn collapse_after_history(&mut self) {
        let heads: Vec<usize> = self
            .cur
            .selections()
            .iter()
            .map(|s| clamp_normal(self.buf, s.range().start))
            .collect();
        let p = self.primary();
        self.set_carets(heads, p);
    }

    pub fn enter_visual(&mut self, kind: VisualKind, count: Option<usize>, select: bool) {
        let mut heads = self.heads();
        let mut primary = self.primary();
        if kind == VisualKind::Block {
            heads = vec![heads[primary]];
            primary = 0;
        }
        let b = &*self.buf;
        let n = count.unwrap_or(1).max(1);
        self.view.visual = heads
            .iter()
            .map(|&h| {
                let head = match kind {
                    VisualKind::Char => {
                        let end = line_end(b, row_of(b, h));
                        (h + n - 1).min(end.saturating_sub(1).max(h))
                    }
                    VisualKind::Line => {
                        let row = (row_of(b, h) + n - 1).min(last_row(b));
                        at_column(b, row, col_of(b, h))
                    }
                    VisualKind::Block => h,
                };
                Vis { anchor: h, head }
            })
            .collect();
        self.view.visual_primary = primary;
        self.view.block_dollar = false;
        self.view.mode = if select {
            Mode::Select(kind)
        } else {
            Mode::Visual(kind)
        };
        self.render_visual();
    }

    fn reselect(&mut self) {
        let Some((kind, vis, dollar)) = self.view.last_visual.clone() else {
            self.fail();
            return;
        };
        let len = self.buf.len_chars();
        let clamp = |p: usize| if len == 0 { 0 } else { p.min(len - 1) };
        let current = self
            .visual_kind()
            .map(|k| (k, self.view.visual.clone(), self.view.block_dollar));
        self.view.visual = vis
            .into_iter()
            .map(|v| Vis {
                anchor: clamp(v.anchor),
                head: clamp(v.head),
            })
            .collect();
        self.view.visual_primary = self.view.visual.len() - 1;
        self.view.block_dollar = dollar;
        self.view.mode = Mode::Visual(kind);
        if let Some(c) = current {
            self.view.last_visual = Some(c);
        }
        self.render_visual();
    }

    fn line_undo(&mut self) {
        let row = row_of(self.buf, self.head());
        let Some((saved_row, text)) = self.view.line_undo.clone() else {
            self.fail();
            return;
        };
        if saved_row != row {
            self.fail();
            return;
        }
        let current = self.buf.line(row);
        let start = line_start(self.buf, row);
        let end = line_end(self.buf, row);
        self.cur
            .replace_ranges_with_carets(self.buf, vec![(start..end, text, 0)], 0);
        self.view.line_undo = Some((row, current));
        self.clamp_carets();
    }

    fn repeat(&mut self, count: Option<usize>) {
        let Some(change) = self.vim.last_change.clone() else {
            self.fail();
            return;
        };
        let count = count.or(change.count);
        if let Some(ext) = change.visual {
            let h = self.head();
            let b = &*self.buf;
            let p = point(b, h);
            let head = match ext.kind {
                VisualKind::Char if ext.rows == 1 => (h + ext.cols - 1).min(line_end(b, p.row)),
                VisualKind::Char => {
                    b.point_to_offset(Point::new(p.row + ext.rows - 1, ext.cols - 1))
                }
                VisualKind::Line => line_start(b, (p.row + ext.rows - 1).min(last_row(b))),
                VisualKind::Block => {
                    b.point_to_offset(Point::new(p.row + ext.rows - 1, p.column + ext.cols - 1))
                }
            };
            self.view.visual = vec![Vis { anchor: h, head }];
            self.view.visual_primary = 0;
            self.view.block_dollar = ext.dollar;
            self.view.mode = Mode::Visual(ext.kind);
            self.render_visual();
            self.play(&change.keys);
        } else {
            let mut keys: Vec<Key> = count
                .map(|c| c.to_string().chars().map(Key::char).collect())
                .unwrap_or_default();
            // A register prefix stays in front of the count.
            keys.extend(change.keys.iter().copied());
            self.play(&keys);
        }
        if self.view.mode == Mode::Insert || self.view.mode == Mode::Replace {
            // A replay never ends inside insert mode.
            self.key(Key::esc());
        }
    }

    fn play_register(&mut self, r: char, n: usize) {
        if r == ':' {
            let command = self.vim.registers.command.clone();
            if command.is_empty() {
                self.error("E30: No previous command line");
                return;
            }
            for _ in 0..n {
                self.ex(&command);
            }
            return;
        }
        let r = if r == '@' {
            match self.vim.last_macro {
                Some(r) => r,
                None => {
                    self.error("E748: No previously used register");
                    return;
                }
            }
        } else {
            r
        };
        let Some(reg) = self.read_register(Some(r)) else {
            self.fail();
            return;
        };
        self.vim.last_macro = Some(r);
        let mut keys = crate::key::register_to_keys(&reg.text);
        if reg.kind == RegKind::Lines && keys.last() == Some(&Key::ctrl('j')) {
            // A yanked row's break is Enter, as Vim plays it.
            *keys.last_mut().unwrap() = Key::named(KeyCode::Enter);
        }
        for _ in 0..n {
            self.play(&keys);
            if self.failed {
                break;
            }
        }
    }

    // ---- edits -------------------------------------------------------------

    fn put(&mut self, reg: Option<char>, before: bool, after: bool, n: usize) {
        let Some(r) = self.read_register(reg) else {
            self.error(format!("E353: Nothing in register {}", reg.unwrap_or('"')));
            return;
        };
        let heads = self.heads();
        let primary = self.primary();
        let carets = heads.len();
        let b = &*self.buf;
        let depth = self.buf.undo_depth();
        match r.kind {
            RegKind::Chars => {
                let mut edits = Vec::new();
                for (i, &h) in heads.iter().enumerate() {
                    let text = r.text_for(i, carets).repeat(n);
                    let len = text.chars().count();
                    let at = if before || b.line_len(row_of(b, h)) == 0 || h >= b.len_chars() {
                        h
                    } else {
                        h + 1
                    };
                    let caret = if after {
                        len
                    } else if text.contains('\n') {
                        0
                    } else {
                        len.saturating_sub(1)
                    };
                    edits.push((at..at, text, caret));
                }
                self.edit(edits, primary);
                if after {
                    // `gp` leaves the caret just after, which may be a break.
                } else {
                    self.clamp_carets();
                }
            }
            RegKind::Lines => {
                let mut edits = Vec::new();
                for (i, &h) in heads.iter().enumerate() {
                    let text = r.text_for(i, carets).repeat(n);
                    let row = row_of(b, h);
                    if before {
                        let at = line_start(b, row);
                        let caret = if after { text.chars().count() } else { 0 };
                        edits.push((at..at, text, caret));
                    } else {
                        let end = line_with_break(b, row).end;
                        if end == b.len_chars() && !(end > 0 && ch(b, end - 1) == '\n') {
                            // The last row has no break: give it one first.
                            let body = text.strip_suffix('\n').unwrap_or(&text);
                            let caret = if after { body.chars().count() + 1 } else { 1 };
                            edits.push((end..end, format!("\n{body}"), caret));
                        } else {
                            let caret = if after { text.chars().count() } else { 0 };
                            edits.push((end..end, text, caret));
                        }
                    }
                }
                self.edit(edits, primary);
                let b = &*self.buf;
                if !after {
                    let heads = self
                        .heads()
                        .into_iter()
                        .map(|h| first_non_blank(b, row_of(b, h)))
                        .collect();
                    let p = self.primary();
                    self.set_carets(heads, p);
                }
            }
            RegKind::Block => {
                let h = heads[primary];
                let p = point(b, h);
                let col = if before || b.line_len(p.row) == 0 {
                    p.column
                } else {
                    p.column + 1
                };
                let pieces: Vec<&str> = r.text.split('\n').collect();
                let width = pieces.iter().map(|s| s.chars().count()).max().unwrap_or(0);
                let mut edits = Vec::new();
                let last = last_row(b);
                for (j, piece) in pieces.iter().enumerate() {
                    let mut piece = piece.to_string();
                    let pad = width - piece.chars().count();
                    let row = p.row + j;
                    let one = piece.clone();
                    for _ in 1..n {
                        piece.push_str(&" ".repeat(pad));
                        piece.push_str(&one);
                    }
                    if row > last {
                        let end = b.len_chars();
                        let lead = if end > 0 && ch(b, end - 1) == '\n' {
                            ""
                        } else {
                            "\n"
                        };
                        edits.push((end..end, format!("{lead}{}{piece}", " ".repeat(col)), 0));
                        continue;
                    }
                    let len = b.line_len(row);
                    let start = line_start(b, row);
                    if len < col {
                        edits.push((
                            start + len..start + len,
                            format!("{}{piece}", " ".repeat(col - len)),
                            0,
                        ));
                    } else {
                        // Rows after it are padded so the next column holds.
                        let tail_pad = if start + col < start + len {
                            " ".repeat(pad)
                        } else {
                            String::new()
                        };
                        edits.push((start + col..start + col, format!("{piece}{tail_pad}"), 0));
                    }
                }
                self.cur.replace_ranges_in_place(
                    self.buf,
                    edits.into_iter().map(|(r, t, _)| (r, t)).collect(),
                );
                let at = self.buf.point_to_offset(Point::new(p.row, col));
                self.set_carets(vec![clamp_normal(self.buf, at)], 0);
            }
        }
        self.buf.merge_undo_steps(depth);
    }

    fn visual_put(&mut self, reg: Option<char>, keep_register: bool, n: usize) {
        let Some(r) = self.read_register(reg) else {
            self.fail();
            return;
        };
        let kind = self.visual_kind().unwrap_or(VisualKind::Char);
        let depth = self.buf.undo_depth();
        let regions = self.visual_regions(false);
        let linewise = kind == VisualKind::Line;
        let at_end = regions.last().is_some_and(|r| {
            row_of(self.buf, r.range.end) >= last_row(self.buf) && regions[0].range.start > 0
        });
        self.leave_visual(Some(regions.iter().map(|r| r.range.start).collect()));
        let black_hole = if keep_register { Some('_') } else { None };
        self.operate(Op::Delete, black_hole, regions, false, 1, None, true);
        let text = r.text.repeat(n);
        let b = &*self.buf;
        let h = self.head();
        let rows_text = |t: &str| {
            if t.ends_with('\n') {
                t.to_string()
            } else {
                format!("{t}\n")
            }
        };
        let (at, text, caret) = if linewise {
            let body = if r.kind == RegKind::Lines {
                text
            } else {
                rows_text(&text)
            };
            if at_end {
                // The rows taken were the last: the new ones go below.
                let end = b.len_chars();
                let body = body.strip_suffix('\n').unwrap_or(&body).to_string();
                let lead = if end > 0 && ch(b, end - 1) == '\n' {
                    ""
                } else {
                    "\n"
                };
                let n = lead.len();
                (end, format!("{lead}{body}"), n)
            } else {
                (line_start(b, row_of(b, h)), body, 0)
            }
        } else if r.kind == RegKind::Lines {
            (
                h,
                format!("\n{}", text.strip_suffix('\n').unwrap_or(&text)),
                1,
            )
        } else {
            let len = text.chars().count();
            (h, text, len.saturating_sub(1))
        };
        self.edit(vec![(at..at, text, caret)], 0);
        if linewise {
            let b = &*self.buf;
            let at = first_non_blank(b, row_of(b, self.head()));
            self.set_carets(vec![at], 0);
        }
        self.buf.merge_undo_steps(depth);
        self.clamp_carets();
    }

    /// Joins, per caret, `count` rows from `row` (J: one space between,
    /// the next row's indent dropped; gJ: as they are). Each caret ends
    /// where its last join was made.
    pub fn join(&mut self, carets: Vec<(usize, usize)>, spaces: bool) {
        let b = &*self.buf;
        let last = last_row(b);
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut ends: Vec<usize> = Vec::new();
        let mut done_rows = std::collections::HashSet::new();
        for (row, count) in carets {
            if row >= last {
                self.fail();
                return;
            }
            let to = (row + count - 1).min(last);
            for r in row..to {
                if !done_rows.insert(r) {
                    continue;
                }
                let end = line_end(b, r);
                let next_fnb = first_non_blank(b, r + 1);
                let edit = if spaces {
                    let line = b.line(r);
                    let next_empty = next_fnb == line_end(b, r + 1);
                    let sep = if line.is_empty()
                        || next_empty
                        || line.ends_with(' ')
                        || line.ends_with('\t')
                        || ch(b, next_fnb) == ')'
                    {
                        ""
                    } else {
                        " "
                    };
                    (end..next_fnb, sep.to_string())
                } else {
                    (end..end + 1, String::new())
                };
                edits.push(edit);
            }
            if !edits.is_empty() {
                ends.push(edits.len() - 1);
            }
        }
        if edits.is_empty() {
            return;
        }
        // Where each caret's last join lands once the earlier ones are made.
        let mut delta = 0isize;
        let mut starts = Vec::with_capacity(edits.len());
        for (range, text) in &edits {
            starts.push((range.start as isize + delta) as usize);
            delta += text.chars().count() as isize - range.len() as isize;
        }
        let heads: Vec<usize> = ends.iter().map(|&i| starts[i]).collect();
        let primary = self.primary().min(heads.len() - 1);
        self.note_line_undo();
        self.cur.replace_ranges_in_place(self.buf, edits);
        self.set_mark('.', heads[primary]);
        self.set_carets(heads, primary);
        self.clamp_carets();
    }

    fn replace_chars(&mut self, c: char, n: usize) {
        let b = &*self.buf;
        let heads = self.heads();
        let mut edits = Vec::new();
        for &h in &heads {
            let end = line_end(b, row_of(b, h));
            if h + n > end {
                self.fail();
                return;
            }
            if c == '\n' {
                edits.push((h..h + n, "\n".to_string(), 1));
            } else {
                edits.push((h..h + n, c.to_string().repeat(n), n - 1));
            }
        }
        let p = self.primary();
        self.edit(edits, p);
    }

    fn visual_replace(&mut self, c: char) {
        let kind = self.visual_kind().unwrap_or(VisualKind::Char);
        let ranges: Vec<Range<usize>> = if kind == VisualKind::Block {
            let (r0, r1, c0, c1) = self.block_rect();
            let b = &*self.buf;
            (r0..=r1)
                .map(|row| {
                    let s = line_start(b, row);
                    let len = b.line_len(row);
                    s + c0.min(len)..s + c1.saturating_add(1).min(len)
                })
                .collect()
        } else {
            let b = &*self.buf;
            self.visual_regions(false)
                .into_iter()
                .map(|r| {
                    if r.linewise {
                        line_start(b, row_of(b, r.range.start))..line_end(b, row_of(b, r.range.end))
                    } else {
                        r.range
                    }
                })
                .collect()
        };
        let starts: Vec<usize> = ranges.iter().map(|r| r.start).collect();
        let b = &*self.buf;
        let edits: Vec<(Range<usize>, String)> = ranges
            .into_iter()
            .map(|r| {
                let text: String = b
                    .slice(r.clone())
                    .chars()
                    .map(|x| if x == '\n' { x } else { c })
                    .collect();
                (r, text)
            })
            .collect();
        self.leave_visual(Some(vec![starts[0]]));
        self.cur.replace_ranges_in_place(self.buf, edits);
        self.set_carets(vec![clamp_normal(self.buf, starts[0])], 0);
    }

    fn tilde(&mut self, n: usize) {
        let b = &*self.buf;
        let heads = self.heads();
        let mut edits = Vec::new();
        for &h in &heads {
            let end = line_end(b, row_of(b, h));
            let to = (h + n).min(end);
            if to == h {
                continue;
            }
            let text: String = b
                .slice(h..to)
                .chars()
                .map(|c| case_op(Op::Toggle, c))
                .collect();
            let caret = if to == end { to - h - 1 } else { to - h };
            edits.push((h..to, text, caret));
        }
        let p = self.primary();
        if edits.is_empty() {
            self.fail();
            return;
        }
        self.edit(edits, p);
    }

    fn increment(&mut self, delta: i64) {
        let b = &*self.buf;
        let mut edits = Vec::new();
        for h in self.heads() {
            let Some((range, radix)) = number_at(b, h) else {
                continue;
            };
            let text = b.slice(range.clone());
            let Some(new) = add_to_number(&text, radix, delta) else {
                continue;
            };
            let len = new.chars().count();
            edits.push((range, new, len - 1));
        }
        if edits.is_empty() {
            self.fail();
            return;
        }
        let p = self.primary().min(edits.len() - 1);
        self.edit(edits, p);
    }

    fn visual_increment(&mut self, delta: i64, progressive: bool) {
        let regions = self.visual_regions(false);
        let kind = self.visual_kind().unwrap_or(VisualKind::Char);
        let block = (kind == VisualKind::Block).then(|| self.block_rect());
        let b = &*self.buf;
        let mut edits = Vec::new();
        let mut k = 0i64;
        let mut first = None;
        let rows: Vec<(usize, usize, usize)> = match block {
            Some((r0, r1, c0, c1)) => (r0..=r1)
                .map(|row| {
                    let s = line_start(b, row);
                    let len = b.line_len(row);
                    (row, s + c0.min(len), s + c1.saturating_add(1).min(len))
                })
                .collect(),
            None => regions
                .iter()
                .flat_map(|r| {
                    let last = if r.linewise {
                        r.range.end
                    } else {
                        r.range.end.saturating_sub(1).max(r.range.start)
                    };
                    let (f, l) = (row_of(b, r.range.start), row_of(b, last));
                    (f..=l).map(move |row| {
                        let s = line_start(b, row).max(if r.linewise { 0 } else { r.range.start });
                        let e =
                            line_end(b, row).min(if r.linewise { usize::MAX } else { r.range.end });
                        (row, s, e)
                    })
                })
                .collect(),
        };
        for (_, s, e) in rows {
            let Some((range, radix)) = number_at(b, s) else {
                continue;
            };
            if range.end > e || range.start < s.saturating_sub(1) {
                continue;
            }
            k += 1;
            let d = if progressive { delta * k } else { delta };
            let text = b.slice(range.clone());
            if let Some(new) = add_to_number(&text, radix, d) {
                first.get_or_insert(range.start);
                edits.push((range, new));
            }
        }
        let start = regions.first().map(|r| r.range.start).unwrap_or(0);
        self.leave_visual(Some(vec![start]));
        if edits.is_empty() {
            self.fail();
            return;
        }
        self.cur.replace_ranges_in_place(self.buf, edits);
        let at = clamp_normal(self.buf, start);
        self.set_carets(vec![at], 0);
    }

    // ---- views ------------------------------------------------------------

    fn scroll(&mut self, s: Scroll, count: Option<usize>) {
        let vp = self.ctx.viewport;
        let rows = vp.rows.max(1);
        let n = count.unwrap_or(1).max(1);
        let h = self.head();
        let b = &*self.buf;
        let last = last_row(b);
        let row = row_of(b, h);
        let col = col_of(b, h);
        let goal = self.goal_at(h).unwrap_or(col);
        let to_row = |r: usize, fnb: bool| {
            let r = r.min(last);
            if fnb {
                first_non_blank(b, r)
            } else {
                at_column(b, r, goal)
            }
        };
        let (delta, caret): (isize, usize) = match s {
            Scroll::LineDown => {
                let top = vp.top + n;
                let at = if row < top { to_row(top, false) } else { h };
                (n as isize, at)
            }
            Scroll::LineUp => {
                let bottom = (vp.top + rows - 1).saturating_sub(n);
                let at = if row > bottom {
                    to_row(bottom, false)
                } else {
                    h
                };
                (-(n as isize), at)
            }
            Scroll::HalfDown | Scroll::HalfUp => {
                let amount = count.unwrap_or((rows / 2).max(1));
                if matches!(s, Scroll::HalfDown) {
                    if row >= last {
                        self.fail();
                        return;
                    }
                    (amount as isize, to_row(row + amount, true))
                } else {
                    if row == 0 {
                        self.fail();
                        return;
                    }
                    (-(amount as isize), to_row(row.saturating_sub(amount), true))
                }
            }
            Scroll::PageDown => {
                let amount = rows.saturating_sub(2).max(1) * n;
                if row >= last {
                    self.fail();
                    return;
                }
                let top = vp.top + amount;
                (amount as isize, to_row(row.max(top), true))
            }
            Scroll::PageUp => {
                let amount = rows.saturating_sub(2).max(1) * n;
                if vp.top == 0 && row == 0 {
                    self.fail();
                    return;
                }
                let bottom = (vp.top + rows - 1).saturating_sub(amount);
                (-(amount as isize), to_row(row.min(bottom), true))
            }
            Scroll::Caret(to, fnb) => {
                let at = match count {
                    Some(c) => to_row(c - 1, true),
                    None if fnb => first_non_blank(b, row),
                    None => h,
                };
                self.set_carets(vec![at], 0);
                self.out.push(Effect::ScrollCaret(to));
                return;
            }
        };
        self.out.push(Effect::Scroll(delta));
        let heads = vec![clamp_normal(b, caret)];
        if matches!(s, Scroll::LineDown | Scroll::LineUp) {
            self.view.goals = vec![(heads[0], goal)];
        }
        self.set_carets(heads, 0);
    }

    fn jump(&mut self, by: isize) {
        let file = self.file_key();
        if by < 0 && self.view.jump_at == self.view.jumps.len() {
            let at = self.head();
            self.view.jumps.push((file.clone(), at));
            self.view.jump_at = self.view.jumps.len() - 1;
        }
        let target = self.view.jump_at as isize + by;
        if target < 0 || target as usize >= self.view.jumps.len() {
            self.fail();
            return;
        }
        self.view.jump_at = target as usize;
        let (f, at) = self.view.jumps[self.view.jump_at].clone();
        if f == file {
            let at = clamp_normal(self.buf, at);
            self.set_carets(vec![at], 0);
        } else {
            self.open_other(f, at);
        }
    }

    fn window(&mut self, c: char) {
        let e = match c {
            's' | 'S' | '\x13' => Effect::Split {
                vertical: false,
                path: None,
            },
            'v' | '\x16' => Effect::Split {
                vertical: true,
                path: None,
            },
            'n' => Effect::Split {
                vertical: false,
                path: None,
            },
            'w' => Effect::Focus(Focus::Next),
            'W' | 'p' => Effect::Focus(Focus::Previous),
            'h' => Effect::Focus(Focus::Left),
            'j' => Effect::Focus(Focus::Down),
            'k' => Effect::Focus(Focus::Up),
            'l' => Effect::Focus(Focus::Right),
            'c' | 'q' => Effect::Close { force: false },
            'o' => Effect::CloseOthers,
            _ => {
                self.fail();
                return;
            }
        };
        self.out.push(e);
    }

    // ---- select mode -------------------------------------------------------

    /// A key in select mode, unless it is one visual mode's commands take
    /// (Ctrl+G, Ctrl+O).
    fn select_key(&mut self, key: Key) -> Option<bool> {
        if key.is_ctrl('g') || key.is_escape() {
            return None;
        }
        let shifted_arrow = key.shift
            && matches!(
                key.code,
                KeyCode::Left
                    | KeyCode::Right
                    | KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::Home
                    | KeyCode::End
            );
        if shifted_arrow {
            let m = match key.code {
                KeyCode::Left => Motion::Left,
                KeyCode::Right => Motion::Right,
                KeyCode::Up => Motion::Up,
                KeyCode::Down => Motion::Down,
                KeyCode::Home => Motion::LineStart,
                _ => Motion::LineEnd,
            };
            self.visual_motion(&m, None);
            return Some(true);
        }
        if matches!(
            key.code,
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
        ) && !key.ctrl
        {
            let start = self
                .visual_regions(false)
                .first()
                .map(|r| r.range.start)
                .unwrap_or(0);
            let end = self
                .view
                .visual
                .first()
                .map(|v| v.anchor.max(v.head))
                .unwrap_or(start);
            let at = if matches!(key.code, KeyCode::Left | KeyCode::Up) {
                start
            } else {
                end
            };
            self.leave_visual(Some(vec![at]));
            return Some(true);
        }
        let typed = key
            .plain()
            .or_else(|| key.is_enter().then_some('\n'))
            .or_else(|| (key.code == KeyCode::Tab).then_some('\t'));
        let erase = key.is_backspace() || key.code == KeyCode::Delete;
        if typed.is_none() && !erase {
            return Some(false);
        }
        let b = &*self.buf;
        let regions: Vec<Region> = self
            .visual_regions(false)
            .into_iter()
            .map(|r| {
                if r.linewise {
                    Region {
                        range: line_start(b, row_of(b, r.range.start))
                            ..line_end(b, row_of(b, r.range.end)),
                        linewise: false,
                    }
                } else {
                    r
                }
            })
            .collect();
        let depth = self.buf.undo_depth();
        self.leave_visual(Some(regions.iter().map(|r| r.range.start).collect()));
        self.operate(Op::Delete, Some('_'), regions, false, 1, None, true);
        self.begin_insert_session(depth, 1, Repeat::None, None, false);
        if let Some(c) = typed {
            self.insert_key(Key::char(c));
        }
        Some(true)
    }

    fn block_insert(
        &mut self,
        append: bool,
        dot: Option<(Vec<Key>, Option<usize>, Option<VisualExtent>)>,
    ) {
        let kind = self.visual_kind().unwrap_or(VisualKind::Char);
        let depth = self.buf.undo_depth();
        if kind != VisualKind::Block {
            let regions = self.visual_regions(false);
            let r = regions[0].clone();
            let b = &*self.buf;
            let at = match (append, r.linewise) {
                (false, false) => r.range.start,
                (false, true) => first_non_blank(b, row_of(b, r.range.start)),
                (true, false) => r.range.end,
                (true, true) => line_end(b, row_of(b, r.range.end)),
            };
            self.leave_visual(Some(vec![r.range.start]));
            self.set_carets(vec![at], 0);
            self.begin_insert_session(depth, 1, Repeat::None, dot, false);
            return;
        }
        let (r0, r1, c0, c1) = self.block_rect();
        let dollar = self.view.block_dollar;
        self.leave_visual(Some(vec![line_start(self.buf, r0)]));
        let b = &*self.buf;
        let carets: Vec<usize> = if !append {
            (r0..=r1)
                .filter(|&row| b.line_len(row) > c0)
                .map(|row| line_start(b, row) + c0)
                .collect()
        } else if dollar {
            (r0..=r1).map(|row| line_end(b, row)).collect()
        } else {
            // Short rows are padded out to the block's right edge.
            let col = c1 + 1;
            let pads: Vec<(Range<usize>, String)> = (r0..=r1)
                .filter(|&row| b.line_len(row) < col)
                .map(|row| {
                    let end = line_end(b, row);
                    (end..end, " ".repeat(col - b.line_len(row)))
                })
                .collect();
            if !pads.is_empty() {
                self.cur.replace_ranges_in_place(self.buf, pads);
            }
            let b = &*self.buf;
            (r0..=r1).map(|row| line_start(b, row) + col).collect()
        };
        if carets.is_empty() {
            self.fail();
            return;
        }
        self.set_carets(carets, 0);
        self.begin_insert_session(depth, 1, Repeat::None, dot, true);
    }
}

/// The first and last row a region touches.
fn region_rows(b: &weep_text::Buffer, r: &Region) -> (usize, usize) {
    (
        row_of(b, r.range.start),
        row_of(b, r.range.end.max(r.range.start)),
    )
}

/// What a case operator makes of a char.
pub(crate) fn case_op(op: Op, c: char) -> char {
    match op {
        Op::Lower => c.to_lowercase().next().unwrap_or(c),
        Op::Upper => c.to_uppercase().next().unwrap_or(c),
        Op::Toggle => {
            if c.is_lowercase() {
                c.to_uppercase().next().unwrap_or(c)
            } else if c.is_uppercase() {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                c
            }
        }
        Op::Rot13 => match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            c => c,
        },
        _ => c,
    }
}

/// One row one level in or out (`levels` times), as an edit of its indent;
/// a blank row is left alone going in.
pub(crate) fn shift_row(
    b: &weep_text::Buffer,
    row: usize,
    indent: bool,
    levels: usize,
) -> Option<(Range<usize>, String, usize)> {
    let line = b.line(row);
    let width = b.indent.width.max(1);
    let lead: String = line.chars().take_while(|c| is_blank_char(*c)).collect();
    let columns: usize = lead
        .chars()
        .map(|c| if c == '\t' { width } else { 1 })
        .sum();
    if indent && line.trim().is_empty() {
        return None;
    }
    let new_cols = if indent {
        columns + width * levels
    } else {
        columns.saturating_sub(width * levels)
    };
    if new_cols == columns {
        return None;
    }
    let text = b.indent.to_columns(new_cols);
    let start = line_start(b, row);
    Some((start..start + lead.chars().count(), text, 0))
}

/// Rows rewrapped at `width`: each paragraph (rows between blank ones)
/// filled word by word, keeping its first row's indent.
pub(crate) fn format_lines(lines: &[String], width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut para: Vec<&String> = Vec::new();
    let flush = |para: &mut Vec<&String>, out: &mut Vec<String>| {
        if para.is_empty() {
            return;
        }
        let indent: String = para[0].chars().take_while(|c| is_blank_char(*c)).collect();
        let mut line = indent.clone();
        let mut has_word = false;
        for word in para.iter().flat_map(|l| l.split_whitespace()) {
            let extra = if has_word { 1 } else { 0 };
            if has_word && line.chars().count() + extra + word.chars().count() > width {
                out.push(std::mem::replace(&mut line, indent.clone()));
                has_word = false;
            }
            if has_word {
                line.push(' ');
            }
            line.push_str(word);
            has_word = true;
        }
        out.push(line);
        para.clear();
    };
    for l in lines {
        if l.trim().is_empty() {
            flush(&mut para, &mut out);
            out.push(String::new());
        } else {
            para.push(l);
        }
    }
    flush(&mut para, &mut out);
    out
}
