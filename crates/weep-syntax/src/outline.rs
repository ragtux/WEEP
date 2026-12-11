//! M12: the Symbols in File tool's tree (Fleet's `new-symbols-tree-tool`;
//! the IDEs' Structure tool), as plain data over the rows Fleet's tool
//! shows (`crate::symbols::outline`: what the tool lists of the file's
//! symbols, which `show-file-symbols` lists too, so the two never
//! disagree).
//!
//! - [`Outline::new`] nests the list: a symbol's parent is the nearest one
//!   before it with a smaller `depth` (the walkers emit members right after
//!   their item, one level deeper).
//! - [`Outline::at`] is the node the tool selects for a caret, as Fleet's
//!   does (seen): the innermost node holding it, and between two nodes the
//!   one that comes next.
//! - A node's [`Key`] is its chain of names with each name's count among
//!   same-named siblings before it; what is collapsed or selected is kept
//!   by key, so it outlives a reparse that moved or renumbered the list.
//! - [`Outline::rows`] is what shows under the collapsed keys, and
//!   [`Outline::step`] the arrow keys over it, as the IDEs' trees move.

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

/// How far a row at `depth` stands in from a top-level row, as Fleet's
/// tool lays its tree (measured, `docs/fleet-probe.md`): `first` for the
/// first level and `deeper` for each one after it.
pub fn indent(depth: usize, first: f32, deeper: f32) -> f32 {
    match depth {
        0 => 0.,
        d => first + (d - 1) as f32 * deeper,
    }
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

    /// The node Fleet's tool selects with the caret at `byte` (seen in
    /// Fleet 1.48): the innermost node holding the caret, or, with the
    /// caret between two of a node's members, the member that comes next
    /// (a blank line between two functions selects the second, one inside
    /// an `impl` between two methods the second method). Before a node's
    /// first member and after its last it is the node itself; before the
    /// file's first node and after its last, none. `symbols` are the
    /// tree's own (`crate::symbols::outline`).
    pub fn at(&self, symbols: &[Symbol], byte: usize) -> Option<usize> {
        // A member written outside its class stands under it in the tree
        // and elsewhere in the text: it is found by its own bytes, and
        // the levels are read without it.
        let apart = |ix: usize| {
            self.nodes[ix].parent.is_some_and(|p| {
                symbols[ix].start < symbols[p].start || symbols[ix].end > symbols[p].end
            })
        };
        let holds = |ix: &usize| symbols[*ix].start <= byte && byte <= symbols[*ix].end;
        if let Some(member) = (0..self.nodes.len()).filter(|&ix| apart(ix)).find(holds) {
            return Some(member);
        }
        let mut level = &self.roots;
        let mut found = None;
        loop {
            // In source order, whatever order the rows are shown in.
            let mut here = level.iter().copied().filter(|&ix| !apart(ix)).enumerate();
            let Some((at, ix)) = here.find(|&(_, ix)| symbols[ix].end >= byte) else {
                return found;
            };
            if symbols[ix].start > byte {
                return if at == 0 { found } else { Some(ix) };
            }
            found = Some(ix);
            level = &self.nodes[ix].children;
        }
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
    use crate::structure::Fold;
    use crate::{Language, SyntaxTree};

    const RUST: &str = "struct Record {\n    id: u32,\n}\n\nimpl Record {\n    fn new() -> Self {\n        todo!()\n    }\n\n    fn id(&self) -> u32 {\n        self.id\n    }\n}\n\nfn main() {}\n";

    fn parsed(language: Language, text: &str) -> (Vec<Symbol>, Vec<Fold>) {
        let tree = SyntaxTree::parse(language, text).unwrap();
        (
            crate::symbols::outline(&tree.symbols(text)),
            tree.folds(text),
        )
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
    fn the_first_level_is_indented_more_than_the_ones_after() {
        // Fleet at scale 2: icons at 48, 80 and 112 device px past a
        // top-level row's.
        let at: Vec<f32> = (0..4).map(|d| indent(d, 24., 16.)).collect();
        assert_eq!(at, [0., 24., 40., 56.]);
    }

    #[test]
    fn markdown_headings_are_one_flat_list() {
        // Fleet's tool does not nest a heading under a shallower one (seen).
        let text = "# A\n\n### deep\n\n## B\n\ntext\n\n# C\n";
        let (symbols, _) = parsed(Language::Markdown, text);
        let outline = Outline::new(&symbols);
        let rows = outline.rows(&HashSet::new());
        assert_eq!(names(&symbols, &outline, &rows), ["A", "deep", "B", "C"]);
        assert!(rows.iter().all(|r| r.chevron.is_none()));
    }

    /// What Fleet 1.48's tool selected for these carets (seen on the
    /// probe's Rust fixture).
    #[test]
    fn the_node_at_a_caret_is_the_innermost_or_the_next() {
        let text = "struct Record {\n    id: u32,\n}\n\nimpl Record {\n\n    fn new() -> Self {\n        fn helper() {}\n        todo!()\n    }\n\n    fn id(&self) -> u32 {\n        self.id\n    }\n}\n\nfn main() {}\n\n";
        let (symbols, _) = parsed(Language::Rust, text);
        let outline = Outline::new(&symbols);
        let at = |needle: &str, past: usize| {
            let byte = text.find(needle).unwrap() + past;
            outline
                .at(&symbols, byte)
                .map(|ix| symbols[ix].signature.as_str())
        };
        // In a name, in a body, in a nested function.
        assert_eq!(at("Record", 2), Some("Record"));
        assert_eq!(at("id: u32", 1), Some("id: u32"));
        assert_eq!(at("helper", 3), Some("helper()"));
        // Past the nested function, still in the body: the function.
        assert_eq!(at("todo!", 2), Some("new() -> Self"));
        assert_eq!(at("self.id", 2), Some("id(&self) -> u32"));
        // In the impl's head and on the blank line before its first
        // method: the impl. Between two methods: the second.
        assert_eq!(at("impl Record", 2), Some("Record"));
        assert_eq!(at("impl Record {\n", 14), Some("Record"));
        assert_eq!(at("    }\n\n    fn id", 6), Some("id(&self) -> u32"));
        // After the impl's last method, in the impl: the impl.
        assert_eq!(at("    }\n}\n\nfn main", 6), Some("Record"));
        // On the blank line between two items: the next one.
        assert_eq!(at("}\n\nimpl", 2), Some("Record"));
        assert_eq!(at("}\n\nfn main", 2), Some("main()"));
        // Before the first one and after the last: none.
        assert_eq!(outline.at(&symbols, text.len()), None);
        let (late, _) = parsed(Language::Rust, "use a::b;\n\nfn a() {}\n");
        assert_eq!(Outline::new(&late).at(&late, 3), None);
        assert_eq!(Outline::new(&[]).at(&[], 0), None);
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
