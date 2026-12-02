//! WEEP's terminal, free of gpui: a shell on a PTY and the grid it draws
//! into, through `alacritty_terminal` (the parser, the grid, the scrollback
//! and the selection are Alacritty's). The app paints the grid from a
//! [`Snapshot`] and sends keys through [`keys::encode`]; the find bar searches
//! the screen and the scrollback through [`Terminal::search`]; the mouse goes
//! to a program that asked for it through [`Terminal::report_mouse`] (see
//! [`mouse`]); [`links`] reads the URLs and file paths on the grid.
//!
//! Fleet's settings are the API's vocabulary: `terminal.profiles` rows are
//! [`Profile`]s (Fleet's `Profile(name, program, args)`), `terminal.lineCapacity`
//! is the scrollback and `terminal.caretShape` the default cursor.

pub mod colors;
pub mod keys;
pub mod links;
pub mod mouse;
pub mod pixels;
pub mod profile;
mod search;
mod terminal;

pub use pixels::Placement;
pub use profile::Profile;
pub use search::{lines_to_uncover, Cover, MatchSpan, SearchOptions, SearchStatus};
pub use terminal::{
    Cell, CellFlags, Color, Cursor, CursorShape, Modes, SelectionKind, Size, Snapshot, Terminal,
};
