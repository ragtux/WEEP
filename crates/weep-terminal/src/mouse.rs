//! The mouse to the bytes a full-screen program reads, when it asked for
//! them: xterm's tracking modes (1000 clicks, 1002 clicks and drags, 1003
//! every motion) in its encodings (the legacy `ESC [ M` bytes, 1005 UTF-8
//! coordinates, 1006 SGR). [`MouseReporter`] keeps what a report depends
//! on between events: the buttons pressed and the cell last reported, so
//! a release follows only a reported press and motion is sent only when
//! the cell changes. The wheel is a press of buttons 64 and 65, one a
//! notch, as Fleet sends it (M10 leftovers, `terminal-scroll-mouse`). The
//! wheel's arrow keys on the alternate screen (1007, the tui skin only) are
//! [`alternate_scroll`].
//!
//! xterm's X10 mode (9: presses only) is not followed: Alacritty's parser
//! drops it, so a program that asks for 9 alone gets no reports, as in
//! Alacritty. The cells are the viewport's, from the app's pixel placement
//! ([`crate::Terminal::cell_at`]), clamped to the screen.

use crate::keys::Modifiers;
use alacritty_terminal::term::TermMode;

/// What the program asked to be told (one at a time: setting one mode
/// clears the others).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tracking {
    /// No mouse mode: the mouse selects and scrolls.
    #[default]
    Off,
    /// 1000: presses and releases, and the wheel.
    Click,
    /// 1002: those, and motion while a button is held.
    Drag,
    /// 1003: those, and every motion.
    Motion,
}

/// How a report is spelled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    /// `ESC [ M` and three bytes, each 32 plus the value: cells up to 223.
    #[default]
    Legacy,
    /// 1005: the same, with coordinates past 94 as UTF-8 characters, cells
    /// up to 2015.
    Utf8,
    /// 1006: `ESC [ < b ; col ; row M` (or `m` on release), any cell.
    Sgr,
}

/// The program's mouse mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseMode {
    pub tracking: Tracking,
    pub encoding: Encoding,
}

impl MouseMode {
    pub(crate) fn from(mode: TermMode) -> MouseMode {
        let tracking = if mode.contains(TermMode::MOUSE_MOTION) {
            Tracking::Motion
        } else if mode.contains(TermMode::MOUSE_DRAG) {
            Tracking::Drag
        } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
            Tracking::Click
        } else {
            Tracking::Off
        };
        let encoding = if mode.contains(TermMode::SGR_MOUSE) {
            Encoding::Sgr
        } else if mode.contains(TermMode::UTF8_MOUSE) {
            Encoding::Utf8
        } else {
            Encoding::Legacy
        };
        MouseMode { tracking, encoding }
    }

    /// The program takes the mouse.
    pub fn reports(self) -> bool {
        self.tracking != Tracking::Off
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

impl Button {
    /// xterm's button number.
    fn code(self) -> u8 {
        match self {
            Button::Left => 0,
            Button::Middle => 1,
            Button::Right => 2,
            Button::WheelUp => 64,
            Button::WheelDown => 65,
            Button::WheelLeft => 66,
            Button::WheelRight => 67,
        }
    }

    fn index(self) -> Option<usize> {
        match self {
            Button::Left => Some(0),
            Button::Middle => Some(1),
            Button::Right => Some(2),
            _ => None,
        }
    }

    fn is_wheel(self) -> bool {
        self.index().is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    /// A button went down, or a wheel notch.
    Press(Button),
    Release(Button),
    /// The pointer moved, with this button held (`None`: none).
    Move(Option<Button>),
}

/// One mouse event on a viewport cell (0-based, as the snapshot counts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub action: MouseAction,
    pub row: usize,
    pub col: usize,
    pub mods: Modifiers,
}

/// The bytes for one event under `mode`, by itself: no memory of earlier
/// events (see [`MouseReporter`]). `None` when the mode does not report it
/// or, in the legacy encodings, when the cell is past what they can spell.
pub fn encode(event: MouseEvent, mode: MouseMode) -> Option<Vec<u8>> {
    let (code, release) = match event.action {
        MouseAction::Press(button) => (button.code(), false),
        // The wheel has no release.
        MouseAction::Release(button) if button.is_wheel() => return None,
        MouseAction::Release(button) => match mode.encoding {
            Encoding::Sgr => (button.code(), true),
            // The legacy encodings cannot say which button went up.
            _ => (3, true),
        },
        MouseAction::Move(held) => {
            let allowed = matches!(
                (mode.tracking, held),
                (Tracking::Motion, _) | (Tracking::Drag, Some(_))
            );
            if !allowed {
                return None;
            }
            (held.map_or(3, Button::code) + 32, false)
        }
    };
    if mode.tracking == Tracking::Off {
        return None;
    }
    let code = code
        + if event.mods.shift { 4 } else { 0 }
        + if event.mods.alt { 8 } else { 0 }
        + if event.mods.control { 16 } else { 0 };
    let (col, row) = (event.col + 1, event.row + 1);
    match mode.encoding {
        Encoding::Sgr => Some(
            format!(
                "\x1b[<{code};{col};{row}{}",
                if release { 'm' } else { 'M' }
            )
            .into_bytes(),
        ),
        Encoding::Legacy => {
            if col > 223 || row > 223 {
                return None;
            }
            Some(vec![
                0x1b,
                b'[',
                b'M',
                32 + code,
                32 + col as u8,
                32 + row as u8,
            ])
        }
        Encoding::Utf8 => {
            if col > 2015 || row > 2015 {
                return None;
            }
            let mut bytes = vec![0x1b, b'[', b'M', 32 + code];
            for value in [col, row] {
                let c = char::from_u32(32 + value as u32)?;
                let mut buf = [0; 4];
                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            Some(bytes)
        }
    }
}

/// What a report depends on between events: the buttons whose press was
/// reported, and the cell of the last report, for motion.
#[derive(Clone, Debug, Default)]
pub struct MouseReporter {
    held: [bool; 3],
    last: Option<(usize, usize)>,
}

impl MouseReporter {
    /// The bytes for `event` under `mode`, or `None`: a release whose press
    /// was not reported, motion within the cell last reported, or what the
    /// mode does not report. The held button in a motion is the reporter's
    /// own (the first reported one still down), not the event's.
    pub fn report(&mut self, event: MouseEvent, mode: MouseMode) -> Option<Vec<u8>> {
        if !mode.reports() {
            *self = MouseReporter::default();
            return None;
        }
        let cell = (event.row, event.col);
        let event = match event.action {
            MouseAction::Press(button) => {
                if let Some(i) = button.index() {
                    self.held[i] = true;
                }
                self.last = Some(cell);
                event
            }
            MouseAction::Release(button) => {
                let i = button.index()?;
                if !std::mem::take(&mut self.held[i]) {
                    return None;
                }
                self.last = Some(cell);
                event
            }
            MouseAction::Move(_) => {
                if self.last == Some(cell) {
                    return None;
                }
                let held = [Button::Left, Button::Middle, Button::Right]
                    .into_iter()
                    .find(|b| b.index().is_some_and(|i| self.held[i]));
                let event = MouseEvent {
                    action: MouseAction::Move(held),
                    ..event
                };
                let bytes = encode(event, mode)?;
                self.last = Some(cell);
                return Some(bytes);
            }
        };
        encode(event, mode)
    }

    /// A reported press is still down: its motion and release go to the
    /// program too.
    pub fn holding(&self) -> bool {
        self.held.iter().any(|&h| h)
    }
}

/// The wheel on the alternate screen of a program that took no mouse
/// mode, with alternate scroll (1007) on: `lines` arrow keys, up for
/// positive, spelled as the cursor keys are in `app_cursor` mode or not
/// (xterm's choice; Alacritty always sends `ESC O`).
pub fn alternate_scroll(lines: i32, app_cursor: bool) -> Vec<u8> {
    let letter = if lines > 0 { b'A' } else { b'B' };
    let intro = if app_cursor { b'O' } else { b'[' };
    [0x1b, intro, letter]
        .into_iter()
        .cycle()
        .take(3 * lines.unsigned_abs() as usize)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(tracking: Tracking, encoding: Encoding) -> MouseMode {
        MouseMode { tracking, encoding }
    }

    fn at(action: MouseAction, row: usize, col: usize) -> MouseEvent {
        MouseEvent {
            action,
            row,
            col,
            mods: Modifiers::default(),
        }
    }

    const LEGACY: MouseMode = MouseMode {
        tracking: Tracking::Click,
        encoding: Encoding::Legacy,
    };
    const SGR: MouseMode = MouseMode {
        tracking: Tracking::Click,
        encoding: Encoding::Sgr,
    };

    #[test]
    fn modes_from_alacritty() {
        assert_eq!(MouseMode::from(TermMode::empty()), MouseMode::default());
        assert!(!MouseMode::from(TermMode::SGR_MOUSE).reports());
        assert_eq!(
            MouseMode::from(TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE),
            mode(Tracking::Click, Encoding::Sgr)
        );
        assert_eq!(
            MouseMode::from(TermMode::MOUSE_DRAG | TermMode::UTF8_MOUSE),
            mode(Tracking::Drag, Encoding::Utf8)
        );
        assert_eq!(
            MouseMode::from(TermMode::MOUSE_MOTION),
            mode(Tracking::Motion, Encoding::Legacy)
        );
    }

    #[test]
    fn nothing_without_a_mode() {
        let off = mode(Tracking::Off, Encoding::Sgr);
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 0, 0), off),
            None
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::WheelUp), 0, 0), off),
            None
        );
        let mut r = MouseReporter::default();
        assert_eq!(
            r.report(at(MouseAction::Press(Button::Left), 0, 0), off),
            None
        );
        assert!(!r.holding());
    }

    #[test]
    fn legacy_press_and_release() {
        // Cells are 1-based, each byte 32 plus the value.
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 0, 0), LEGACY),
            Some(b"\x1b[M !!".to_vec())
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::Middle), 4, 9), LEGACY),
            Some(vec![0x1b, b'[', b'M', 33, 32 + 10, 32 + 5])
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::Right), 0, 0), LEGACY),
            Some(b"\x1b[M\"!!".to_vec())
        );
        // A release is button 3, whichever went up.
        assert_eq!(
            encode(at(MouseAction::Release(Button::Right), 1, 2), LEGACY),
            Some(vec![0x1b, b'[', b'M', 35, 35, 34])
        );
    }

    #[test]
    fn sgr_press_and_release() {
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 4, 9), SGR),
            Some(b"\x1b[<0;10;5M".to_vec())
        );
        // The release names its button, with a lower-case final.
        assert_eq!(
            encode(at(MouseAction::Release(Button::Right), 4, 9), SGR),
            Some(b"\x1b[<2;10;5m".to_vec())
        );
        assert_eq!(
            encode(at(MouseAction::Release(Button::Middle), 0, 0), SGR),
            Some(b"\x1b[<1;1;1m".to_vec())
        );
    }

    #[test]
    fn modifiers_in_the_button_code() {
        let ev = |shift, alt, control| MouseEvent {
            mods: Modifiers {
                shift,
                control,
                alt,
            },
            ..at(MouseAction::Press(Button::Left), 0, 0)
        };
        assert_eq!(
            encode(ev(true, false, false), SGR),
            Some(b"\x1b[<4;1;1M".to_vec())
        );
        assert_eq!(
            encode(ev(false, true, false), SGR),
            Some(b"\x1b[<8;1;1M".to_vec())
        );
        assert_eq!(
            encode(ev(false, false, true), SGR),
            Some(b"\x1b[<16;1;1M".to_vec())
        );
        assert_eq!(
            encode(ev(true, true, true), SGR),
            Some(b"\x1b[<28;1;1M".to_vec())
        );
        assert_eq!(
            encode(ev(false, false, true), LEGACY),
            Some(vec![0x1b, b'[', b'M', 32 + 16, 33, 33])
        );
    }

    #[test]
    fn the_wheel() {
        assert_eq!(
            encode(at(MouseAction::Press(Button::WheelUp), 2, 3), SGR),
            Some(b"\x1b[<64;4;3M".to_vec())
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::WheelDown), 2, 3), SGR),
            Some(b"\x1b[<65;4;3M".to_vec())
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::WheelLeft), 0, 0), SGR),
            Some(b"\x1b[<66;1;1M".to_vec())
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::WheelDown), 0, 0), LEGACY),
            Some(vec![0x1b, b'[', b'M', 32 + 65, 33, 33])
        );
        let ctrl = MouseEvent {
            mods: Modifiers {
                control: true,
                ..Modifiers::default()
            },
            ..at(MouseAction::Press(Button::WheelUp), 0, 0)
        };
        assert_eq!(encode(ctrl, SGR), Some(b"\x1b[<80;1;1M".to_vec()));
        // No release for a notch.
        assert_eq!(
            encode(at(MouseAction::Release(Button::WheelUp), 0, 0), SGR),
            None
        );
    }

    #[test]
    fn motion_by_mode() {
        let drag = at(MouseAction::Move(Some(Button::Left)), 1, 1);
        let hover = at(MouseAction::Move(None), 1, 1);
        // 1000: no motion at all.
        assert_eq!(encode(drag, SGR), None);
        assert_eq!(encode(hover, SGR), None);
        // 1002: motion with a button held, the button plus 32.
        let m1002 = mode(Tracking::Drag, Encoding::Sgr);
        assert_eq!(encode(drag, m1002), Some(b"\x1b[<32;2;2M".to_vec()));
        assert_eq!(encode(hover, m1002), None);
        let right = at(MouseAction::Move(Some(Button::Right)), 1, 1);
        assert_eq!(encode(right, m1002), Some(b"\x1b[<34;2;2M".to_vec()));
        // 1003: every motion; none held is button 3 plus 32.
        let m1003 = mode(Tracking::Motion, Encoding::Sgr);
        assert_eq!(encode(drag, m1003), Some(b"\x1b[<32;2;2M".to_vec()));
        assert_eq!(encode(hover, m1003), Some(b"\x1b[<35;2;2M".to_vec()));
        assert_eq!(
            encode(hover, mode(Tracking::Motion, Encoding::Legacy)),
            Some(vec![0x1b, b'[', b'M', 32 + 35, 34, 34])
        );
    }

    #[test]
    fn coordinates_past_the_legacy_range() {
        // 223 is the last cell one byte can spell (32 + 223 = 255).
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 0, 222), LEGACY),
            Some(vec![0x1b, b'[', b'M', 32, 255, 33])
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 0, 223), LEGACY),
            None
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 223, 0), LEGACY),
            None
        );
        // UTF-8 spells it as a character: 32 + 224 = U+0100.
        let utf8 = mode(Tracking::Click, Encoding::Utf8);
        let mut want = b"\x1b[M ".to_vec();
        want.extend_from_slice("\u{100}!".as_bytes());
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 0, 223), utf8),
            Some(want)
        );
        // Below 95 (1-based) UTF-8 is the legacy byte.
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 0, 94), utf8),
            Some(vec![0x1b, b'[', b'M', 32, 127, 33])
        );
        let mut want = b"\x1b[M ".to_vec();
        want.extend_from_slice("\u{80}!".as_bytes());
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 0, 95), utf8),
            Some(want)
        );
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 0, 2015), utf8),
            None
        );
        // SGR has no limit.
        assert_eq!(
            encode(at(MouseAction::Press(Button::Left), 299, 499), SGR),
            Some(b"\x1b[<0;500;300M".to_vec())
        );
    }

    #[test]
    fn a_reporter_pairs_releases_and_dedups_motion() {
        let m = mode(Tracking::Drag, Encoding::Sgr);
        let mut r = MouseReporter::default();
        // A release with no reported press (a Shift selection's) is dropped.
        assert_eq!(
            r.report(at(MouseAction::Release(Button::Left), 0, 0), m),
            None
        );
        assert_eq!(
            r.report(at(MouseAction::Press(Button::Left), 0, 0), m),
            Some(b"\x1b[<0;1;1M".to_vec())
        );
        assert!(r.holding());
        // Motion in the pressed cell: nothing.
        assert_eq!(r.report(at(MouseAction::Move(None), 0, 0), m), None);
        // The held button is the reporter's, not the event's.
        assert_eq!(
            r.report(at(MouseAction::Move(None), 0, 1), m),
            Some(b"\x1b[<32;2;1M".to_vec())
        );
        assert_eq!(r.report(at(MouseAction::Move(None), 0, 1), m), None);
        assert_eq!(
            r.report(at(MouseAction::Move(None), 1, 1), m),
            Some(b"\x1b[<32;2;2M".to_vec())
        );
        assert_eq!(
            r.report(at(MouseAction::Release(Button::Left), 1, 1), m),
            Some(b"\x1b[<0;2;2m".to_vec())
        );
        assert!(!r.holding());
        // Released: 1002 reports no more motion, and no second release.
        assert_eq!(r.report(at(MouseAction::Move(None), 2, 2), m), None);
        assert_eq!(
            r.report(at(MouseAction::Release(Button::Left), 2, 2), m),
            None
        );
    }

    #[test]
    fn a_reporter_follows_every_motion_in_1003() {
        let m = mode(Tracking::Motion, Encoding::Legacy);
        let mut r = MouseReporter::default();
        assert_eq!(
            r.report(at(MouseAction::Move(None), 0, 0), m),
            Some(vec![0x1b, b'[', b'M', 67, 33, 33])
        );
        assert_eq!(r.report(at(MouseAction::Move(None), 0, 0), m), None);
        assert_eq!(
            r.report(at(MouseAction::Move(None), 0, 1), m),
            Some(vec![0x1b, b'[', b'M', 67, 34, 33])
        );
        // A notch reports in place and leaves no button held.
        assert_eq!(
            r.report(at(MouseAction::Press(Button::WheelUp), 0, 1), m),
            Some(vec![0x1b, b'[', b'M', 96, 34, 33])
        );
        assert!(!r.holding());
        // The mode going off forgets the held buttons.
        r.report(at(MouseAction::Press(Button::Left), 0, 1), m);
        assert!(r.holding());
        assert_eq!(
            r.report(at(MouseAction::Move(None), 0, 2), MouseMode::default()),
            None
        );
        assert!(!r.holding());
    }

    #[test]
    fn the_wheel_as_arrow_keys() {
        assert_eq!(alternate_scroll(1, false), b"\x1b[A".to_vec());
        assert_eq!(alternate_scroll(-2, false), b"\x1b[B\x1b[B".to_vec());
        assert_eq!(alternate_scroll(3, true), b"\x1bOA\x1bOA\x1bOA".to_vec());
        assert_eq!(alternate_scroll(0, true), Vec::<u8>::new());
    }
}
