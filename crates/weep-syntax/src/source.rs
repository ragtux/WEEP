//! The text a tree is parsed from and queried against, in pieces: a `str`,
//! or the editor's rope without making a string of it on every key.

use std::ops::Range;
use tree_sitter::{Node, TextProvider};

/// A text read in pieces by byte offset.
pub trait Source {
    /// Its length in bytes.
    fn len_bytes(&self) -> usize;
    /// The bytes from `byte` to the end of the piece holding it; empty at
    /// the end of the text.
    fn piece_at(&self, byte: usize) -> &[u8];
}

impl Source for str {
    fn len_bytes(&self) -> usize {
        self.len()
    }

    fn piece_at(&self, byte: usize) -> &[u8] {
        self.as_bytes().get(byte..).unwrap_or_default()
    }
}

impl Source for ropey::Rope {
    fn len_bytes(&self) -> usize {
        self.len_bytes()
    }

    fn piece_at(&self, byte: usize) -> &[u8] {
        if byte >= self.len_bytes() {
            return &[];
        }
        let (chunk, start, _, _) = self.chunk_at_byte(byte);
        &chunk.as_bytes()[byte - start..]
    }
}

/// The bytes of `range` in `source`, piece by piece.
pub struct Pieces<'a, S: Source + ?Sized> {
    source: &'a S,
    at: usize,
    end: usize,
}

impl<'a, S: Source + ?Sized> Pieces<'a, S> {
    pub fn new(source: &'a S, range: Range<usize>) -> Self {
        Pieces {
            source,
            at: range.start,
            end: range.end.min(source.len_bytes()),
        }
    }
}

impl<'a, S: Source + ?Sized> Iterator for Pieces<'a, S> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.at >= self.end {
            return None;
        }
        let piece = self.source.piece_at(self.at);
        let n = piece.len().min(self.end - self.at);
        if n == 0 {
            return None;
        }
        self.at += n;
        Some(&piece[..n])
    }
}
/// A [`Source`] as tree-sitter's queries read a node's text.
pub(crate) struct NodeText<'a, S: Source + ?Sized>(pub &'a S);

impl<'a, S: Source + ?Sized> TextProvider<&'a [u8]> for NodeText<'a, S> {
    type I = Pieces<'a, S>;

    fn text(&mut self, node: Node) -> Self::I {
        Pieces::new(self.0, node.byte_range())
    }
}
