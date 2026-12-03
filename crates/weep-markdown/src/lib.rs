//! Markdown for WEEP's preview, kept free of gpui so it can be tested on its
//! own.
//!
//! - [`blocks`]: a document parsed into blocks (headings, paragraphs, lists,
//!   quotes, code, tables, rules, HTML) with styled inline text, each block
//!   carrying the source lines it came from, so the preview can follow the
//!   editor line by line. Parsed by `pulldown-cmark`: CommonMark with GFM's
//!   tables, task lists and strikethrough.
//! - [`edit`]: Fleet's `markdown/*` actions (toggle bold, italic and
//!   strikethrough, create code and link) as plain edits on the text, as
//!   Fleet 1.48 makes them.

pub mod blocks;
pub mod edit;

pub use blocks::{
    changed_blocks, parse, slug, Align, Block, Image, Inline, Item, Kind, Markdown, Run, Style,
    Text,
};
pub use edit::{create_code, create_link, for_each, toggle_italic, toggle_wrap, Edit};
