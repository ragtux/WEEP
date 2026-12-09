//! WEEP's vim mode without gpui: a modal editing engine over weep-text.
//!
//! Fleet's plugin (IdeaVim's engine) gives the forms: the mode names
//! (NORMAL, INSERT, VISUAL, V-LINE, SELECT, REPLACE), the pending keys
//! shown beside the caret, the recording register shown upper-case, every
//! command at every caret, the first Escape leaving insert mode with the
//! carets kept and the second taking them away. Where Fleet's plugin is
//! broken (`.`, `R`, counts on inserts and `@`, `3J`, visual block, `g_`,
//! `gJ`, `gq`, `U`, `&`, Ctrl+D, `:w`), Vim's behaviour is the rule.
//!
//! [`Vim`] holds what is shared (registers, marks, options, the last
//! search, change and macro); a [`VimView`] per editor view holds its mode.
//! [`Vim::feed`] takes a [`Key`] and returns an [`Outcome`]: whether the
//! key was taken, and the [`Effect`]s only the app can carry out.

mod cmdline;
mod engine;
mod insert;
pub mod key;
pub mod motion;
mod normal;
pub mod object;
pub mod pattern;
pub mod register;
pub mod search;

pub use engine::{
    CaretShape, CommandLineView, Context, Effect, Focus, Mode, Options, Outcome, ScrollTo,
    SearchHighlight, Viewport, Vim, VimView, VisualKind,
};
pub use key::{parse_keys, Key, KeyCode, ENGINE_CTRL_CHORDS, FLEET_CTRL_CHORDS};
pub use register::{RegKind, Register, Registers};
