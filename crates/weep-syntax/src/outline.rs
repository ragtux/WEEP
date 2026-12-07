//! M12: the Symbols in File tool's tree (Fleet's `new-symbols-tree-tool`;
//! the IDEs' Structure tool), as plain data over the same [`Symbol`] list
//! `show-file-symbols` and the status bar's crumbs read, so the three never
//! disagree.
//!
//! - [`Outline::new`] nests the list: a symbol's parent is the nearest one
//!   before it with a smaller `depth` (the walkers emit members right after
//!   their item, one level deeper; a Markdown heading under a shallower one).
//! - [`Outline::at_row`] is the node holding a row, found as the crumbs
//!   find their last name (`symbol_chain`): a symbol starting on the row,
//!   else the one on the innermost fold head enclosing it.
//! - A node's [`Key`] is its chain of names with each name's count among
//!   same-named siblings before it; what is collapsed or selected is kept
//!   by key, so it outlives a reparse that moved or renumbered the list.
//! - [`Outline::rows`] is what shows under the collapsed keys, and
//!   [`Outline::step`] the arrow keys over it, as the IDEs' trees move.

use crate::structure::{enclosing_heads, Fold};
use crate::Symbol;
use std::collections::HashSet;

/// A node's identity across reparses: each level's name and its count
/// among the same-named siblings before it, outer first.
pub type Key = Vec<(String, usize)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// The parent's index (indices are the symbol list's).
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// The nesting level in the tree (0 at the top).
    pub depth: usize,
}

/// A row as drawn: the node, its level and its chevron (`None` for a leaf,
/// `Some(true)` open, `Some(false)` closed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub node: usize,
    pub depth: usize,
    pub chevron: Option<bool>,
}

/// An arrow key in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    /// Closes an open node, else goes to the parent.
    Left,
    /// Opens a closed node, else goes to its first child.
    Right,
    Home,
    End,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline {
    pub nodes: Vec<Node>,
    pub roots: Vec<usize>,
    keys: Vec<Key>,
    /// What each node is sorted by: the text its row shows, in lower case.
    labels: Vec<String>,
    /// Siblings shown by name (the IDEs' "Sort Alphabetically", off by
    /// default in both) instead of in source order.
    pub by_name: bool,
}

impl Outline {
    /// The tree of `symbols`, in their (source) order.
    pub fn new(symbols: &[Symbol]) -> Outline {
        let mut nodes: Vec<Node> = Vec::with_capacity(symbols.len());
        let mut roots = Vec::new();
        let mut keys: Vec<Key> = Vec::with_capacity(symbols.len());
        let mut labels = Vec::with_capacity(symbols.len());
        // The open ancestors: indices whose depth is below the next one's.
        let mut stack: Vec<usize> = Vec::new();
        for (ix, s) in symbols.iter().enumerate() {
            while stack.last().is_some_and(|&p| symbols[p].depth >= s.depth) {
                stack.pop();
            }
            let parent = stack.last().copied();
            let depth = parent.map_or(0, |p| nodes[p].depth + 1);
            let siblings: &[usize] = match parent {
                Some(p) => &nodes[p].children,
                None => &roots,
            };
            let count = siblings
                .iter()
                .filter(|&&c| symbols[c].name == s.name)
                .count();
            let mut key = parent.map(|p| keys[p].clone()).unwrap_or_default();
            key.push((s.name.clone(), count));
            keys.push(key);
            labels.push(s.signature.to_lowercase());
            nodes.push(Node {
                parent,
                children: Vec::new(),
                depth,
            });
            match parent {
                Some(p) => nodes[p].children.push(ix),
                None => roots.push(ix),
            }
            stack.push(ix);
        }
        Outline {
            nodes,
            roots,
            keys,
            labels,
            by_name: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn key(&self, ix: usize) -> Option<&Key> {
        self.keys.get(ix)
    }

    /// The node with `key` in this tree.
    pub fn find(&self, key: &Key) -> Option<usize> {
        self.keys.iter().position(|k| k == key)
    }

    /// `ix`'s ancestors, nearest first.
    pub fn ancestors(&self, ix: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = self.nodes.get(ix).and_then(|n| n.parent);
        while let Some(p) = at {
            out.push(p);
            at = self.nodes[p].parent;
        }
        out
    }

    /// The node holding editor row `row`: the crumbs' innermost name.
    /// `symbols` and `folds` are in editor rows (`Symbol::row`, the
    /// document's moved folds).
    pub fn at_row(symbols: &[Symbol], folds: &[Fold], row: usize) -> Option<usize> {
        if let Some(ix) = symbols.iter().position(|s| s.row == row) {
            return Some(ix);
        }
        enclosing_heads(folds, row)
            .into_iter()
            .rev()
            .find_map(|head| symbols.iter().position(|s| s.row == head))
    }

    /// `nodes` in the order shown: as given (source order), or by the
    /// text each row shows, ignoring case, source order among equals.
    fn ordered(&self, nodes: &[usize]) -> Vec<usize> {
        let mut out = nodes.to_vec();
        if self.by_name {
            out.sort_by(|a, b| self.labels[*a].cmp(&self.labels[*b]));
        }
        out
    }

    /// The rows shown when the nodes keyed in `collapsed` are closed.
    pub fn rows(&self, collapsed: &HashSet<Key>) -> Vec<Row> {
        let mut out = Vec::new();
        let mut todo: Vec<usize> = self.ordered(&self.roots).into_iter().rev().collect();
        while let Some(ix) = todo.pop() {
            let node = &self.nodes[ix];
            let open = !collapsed.contains(&self.keys[ix]);
            out.push(Row {
                node: ix,
                depth: node.depth,
                chevron: (!node.children.is_empty()).then_some(open),
            });
            if open {
                todo.extend(self.ordered(&node.children).into_iter().rev());
            }
        }
        out
    }

    /// Opens every ancestor of `ix`, so its row shows.
    pub fn reveal(&self, ix: usize, collapsed: &mut HashSet<Key>) {
        for p in self.ancestors(ix) {
            collapsed.remove(&self.keys[p]);
        }
    }

    /// The node shown for `ix`: itself, or its nearest ancestor shown.
    pub fn shown(&self, ix: usize, collapsed: &HashSet<Key>) -> usize {
        let mut shown = ix;
        for p in self.ancestors(ix) {
            if collapsed.contains(&self.keys[p]) {
                shown = p;
            }
        }
        shown
    }

    /// Opens or closes `ix`; a leaf stays as it is.
    pub fn toggle(&self, ix: usize, collapsed: &mut HashSet<Key>) {
        let Some(node) = self.nodes.get(ix) else {
            return;
        };
        if node.children.is_empty() {
            return;
        }
        let key = &self.keys[ix];
        if !collapsed.remove(key) {
            collapsed.insert(key.clone());
        }
    }

    /// One arrow key from `selected` (none: the first row); the node
    /// selected after it, `None` only in an empty tree. Left and Right
    /// open and close through `collapsed`.
    pub fn step(
        &self,
        selected: Option<usize>,
        mv: Move,
        collapsed: &mut HashSet<Key>,
    ) -> Option<usize> {
        let rows = self.rows(collapsed);
        let first = rows.first()?.node;
        let Some(at) = selected.and_then(|s| {
            let s = self.shown(s, collapsed);
            rows.iter().position(|r| r.node == s)
        }) else {
            return Some(first);
        };
        let row = rows[at];
        Some(match mv {
            Move::Up => rows[at.saturating_sub(1)].node,
            Move::Down => rows[(at + 1).min(rows.len() - 1)].node,
            Move::Home => first,
            Move::End => rows[rows.len() - 1].node,
            Move::Left => match row.chevron {
                Some(true) => {
                    self.toggle(row.node, collapsed);
                    row.node
                }
                _ => self.nodes[row.node].parent.unwrap_or(row.node),
            },
            Move::Right => match row.chevron {
                Some(false) => {
                    self.toggle(row.node, collapsed);
                    row.node
                }
                Some(true) => self.ordered(&self.nodes[row.node].children)[0],
                None => row.node,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Language, SyntaxTree};

    const RUST: &str = "struct Record {\n    id: u32,\n}\n\nimpl Record {\n    fn new() -> Self {\n        todo!()\n    }\n\n    fn id(&self) -> u32 {\n        self.id\n    }\n}\n\nfn main() {}\n";

    fn parsed(language: Language, text: &str) -> (Vec<Symbol>, Vec<Fold>) {
        let tree = SyntaxTree::parse(language, text).unwrap();
        (tree.symbols(text), tree.folds(text))
    }

    fn names(symbols: &[Symbol], outline: &Outline, rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| {
                let indent = "  ".repeat(outline.nodes[r.node].depth);
                format!("{indent}{}", symbols[r.node].name)
            })
            .collect()
    }

    #[test]
    fn nests_members_under_their_items() {
        let (symbols, _) = parsed(Language::Rust, RUST);
        let outline = Outline::new(&symbols);
        let rows = outline.rows(&HashSet::new());
        assert_eq!(
            names(&symbols, &outline, &rows),
            ["Record", "  id", "impl Record", "  new", "  id", "main"]
        );
        assert_eq!(rows[0].chevron, Some(true));
        assert_eq!(rows[1].chevron, None);
        assert_eq!(rows[5].chevron, None);
        // Two `id`s: different parents, so different keys.
        assert_ne!(outline.key(1), outline.key(4));
        assert_eq!(outline.ancestors(4), vec![2]);
    }

    #[test]
    fn markdown_headings_nest_by_level_even_when_one_is_skipped() {
        let text = "# A\n\n### deep\n\n## B\n\ntext\n\n# C\n";
        let (symbols, _) = parsed(Language::Markdown, text);
        let outline = Outline::new(&symbols);
        let rows = outline.rows(&HashSet::new());
        assert_eq!(
            names(&symbols, &outline, &rows),
            ["A", "  deep", "  B", "C"]
        );
    }

    #[test]
    fn the_node_at_a_row_is_the_crumbs_innermost() {
        let (symbols, folds) = parsed(Language::Rust, RUST);
        let name = |row| Outline::at_row(&symbols, &folds, row).map(|ix| symbols[ix].name.clone());
        // On the item's own row, inside a method's body, inside the impl
        // between methods, and in the blank line between items.
        assert_eq!(name(0).as_deref(), Some("Record"));
        assert_eq!(name(6).as_deref(), Some("new"));
        assert_eq!(name(8).as_deref(), Some("impl Record"));
        assert_eq!(name(10).as_deref(), Some("id"));
        assert_eq!(name(3), None);
        // The crumbs end with the same name.
        for row in 0..15 {
            let chain =
                crate::symbol_chain(&folds, &symbols, row, |b| RUST[..b].matches('\n').count());
            assert_eq!(chain.last().cloned(), name(row), "row {row}");
        }
    }

    #[test]
    fn collapsed_nodes_outlive_a_reparse_by_key() {
        let (symbols, _) = parsed(Language::Rust, RUST);
        let outline = Outline::new(&symbols);
        let mut collapsed = HashSet::new();
        outline.toggle(2, &mut collapsed);
        assert_eq!(outline.rows(&collapsed).len(), 4);
        // A new function above everything: the indices move, the impl
        // stays closed and its `new` is found again by key.
        let edited = format!("fn first() {{}}\n{RUST}");
        let (moved, _) = parsed(Language::Rust, &edited);
        let again = Outline::new(&moved);
        let rows = again.rows(&collapsed);
        assert_eq!(
            names(&moved, &again, &rows),
            ["first", "Record", "  id", "impl Record", "main"]
        );
        let key = outline.key(3).unwrap().clone();
        assert_eq!(again.find(&key), Some(4));
        // A hidden node shows as its closed ancestor until revealed.
        assert_eq!(again.shown(4, &collapsed), 3);
        again.reveal(4, &mut collapsed);
        assert!(collapsed.is_empty());
        // Toggling a leaf does nothing.
        again.toggle(0, &mut collapsed);
        assert!(collapsed.is_empty());
    }

    #[test]
    fn by_name_sorts_each_level_and_the_keys_move_with_it() {
        let (symbols, _) = parsed(Language::Rust, RUST);
        let mut outline = Outline::new(&symbols);
        outline.by_name = true;
        let rows = outline.rows(&HashSet::new());
        assert_eq!(
            names(&symbols, &outline, &rows),
            ["main", "Record", "  id", "impl Record", "  id", "  new"]
        );
        // Right goes to the first member shown, Down follows the rows.
        let mut c = HashSet::new();
        assert_eq!(outline.step(Some(2), Move::Right, &mut c), Some(4));
        assert_eq!(outline.step(Some(4), Move::Down, &mut c), Some(3));
    }

    #[test]
    fn arrow_keys_move_open_and_close() {
        let (symbols, _) = parsed(Language::Rust, RUST);
        let outline = Outline::new(&symbols);
        let mut c = HashSet::new();
        // Nothing selected: the first row.
        assert_eq!(outline.step(None, Move::Down, &mut c), Some(0));
        assert_eq!(outline.step(Some(0), Move::Down, &mut c), Some(1));
        assert_eq!(outline.step(Some(0), Move::Up, &mut c), Some(0));
        assert_eq!(outline.step(Some(0), Move::End, &mut c), Some(5));
        assert_eq!(outline.step(Some(5), Move::Down, &mut c), Some(5));
        assert_eq!(outline.step(Some(5), Move::Home, &mut c), Some(0));
        // Left on a member goes to its item, then closes it.
        assert_eq!(outline.step(Some(4), Move::Left, &mut c), Some(2));
        assert_eq!(outline.step(Some(2), Move::Left, &mut c), Some(2));
        assert_eq!(outline.rows(&c).len(), 4);
        // Down from the closed impl skips its members.
        assert_eq!(outline.step(Some(2), Move::Down, &mut c), Some(5));
        // Right opens it, then goes to its first member; a leaf stays.
        assert_eq!(outline.step(Some(2), Move::Right, &mut c), Some(2));
        assert!(c.is_empty());
        assert_eq!(outline.step(Some(2), Move::Right, &mut c), Some(3));
        assert_eq!(outline.step(Some(3), Move::Right, &mut c), Some(3));
        // A top-level leaf's Left stays.
        assert_eq!(outline.step(Some(5), Move::Left, &mut c), Some(5));
        // A selection hidden in a closed node moves from that node's row.
        outline.toggle(2, &mut c);
        assert_eq!(outline.step(Some(3), Move::Down, &mut c), Some(5));
        // An empty tree has nothing to select.
        assert_eq!(Outline::new(&[]).step(None, Move::Down, &mut c), None);
    }
}
