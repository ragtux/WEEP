//! Conflicts, for Fleet's three panes (M10; `docs/fleet-probe.md`, "Three-way
//! diff"): the index's three stages of an unmerged path (`git ls-files -u`:
//! the base, ours, theirs), a three-way line merge of their texts into
//! regions, and the result. The result is a text of the caller's that
//! starts as the base's: a change accepted puts a side's lines in place of
//! the base's (`Merge::take`), "Merge Simple Changes" every change only
//! one side made (`Merge::take_simple`), and "Mark Resolved" writes it to
//! the file and adds it (`Repo::resolve_text`). git's own file with its
//! markers is not read at all. Also the stopped operation (`MergeState`)
//! with its Continue, Abort and Skip, and the making of branches.

use crate::{diff_lines, git, git_command, git_report, LineOp, Repo, LITERAL};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// One side of a conflict, in git's words: `ours` is stage 2 (HEAD in a
/// merge, the branch rebased onto in a rebase), `theirs` stage 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Ours,
    Theirs,
}

/// The blobs the index holds for an unmerged path, by stage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stages {
    /// Stage 1: the common ancestor.
    pub base: Option<String>,
    /// Stage 2.
    pub ours: Option<String>,
    /// Stage 3.
    pub theirs: Option<String>,
}

/// What kind of conflict the stages make (git's `UU`, `AA`, `DU`...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// Both sides changed the file (`UU`).
    BothModified,
    /// Both sides added a file of this name (`AA`): there is no base.
    BothAdded,
    /// Ours deleted it, theirs changed it (`DU`).
    DeletedByUs,
    /// Theirs deleted it, ours changed it (`UD`).
    DeletedByThem,
    /// Both deleted it (`DD`, a rename on both sides).
    BothDeleted,
    /// Only ours has it (`AU`, a rename's new name).
    AddedByUs,
    /// Only theirs has it (`UA`).
    AddedByThem,
}

impl Stages {
    pub fn kind(&self) -> Option<ConflictKind> {
        Some(
            match (
                self.base.is_some(),
                self.ours.is_some(),
                self.theirs.is_some(),
            ) {
                (true, true, true) => ConflictKind::BothModified,
                (false, true, true) => ConflictKind::BothAdded,
                (true, false, true) => ConflictKind::DeletedByUs,
                (true, true, false) => ConflictKind::DeletedByThem,
                (true, false, false) => ConflictKind::BothDeleted,
                (false, true, false) => ConflictKind::AddedByUs,
                (false, false, true) => ConflictKind::AddedByThem,
                (false, false, false) => return None,
            },
        )
    }

    pub fn of(&self, side: Side) -> Option<&String> {
        match side {
            Side::Ours => self.ours.as_ref(),
            Side::Theirs => self.theirs.as_ref(),
        }
    }
}

/// Parses `git ls-files -u -z`: `<mode> <blob> <stage>\t<path>\0` per
/// stage, the stages of one path in a row.
pub fn parse_unmerged(out: &[u8], root: &Path) -> Vec<(PathBuf, Stages)> {
    let mut files: Vec<(PathBuf, Stages)> = Vec::new();
    for entry in out.split(|&b| b == 0) {
        let Some(tab) = entry.iter().position(|&b| b == b'\t') else {
            continue;
        };
        let head = String::from_utf8_lossy(&entry[..tab]);
        let mut fields = head.split(' ');
        let (Some(_mode), Some(blob), Some(stage)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let path = root.join(String::from_utf8_lossy(&entry[tab + 1..]).to_string());
        if files.last().map(|(p, _)| p) != Some(&path) {
            files.push((path, Stages::default()));
        }
        let Some((_, stages)) = files.last_mut() else {
            continue;
        };
        match stage {
            "1" => stages.base = Some(blob.to_string()),
            "2" => stages.ours = Some(blob.to_string()),
            "3" => stages.theirs = Some(blob.to_string()),
            _ => {}
        }
    }
    files
}

// ---- the three-way merge -----------------------------------------------------------

/// What the two sides did to a run of the base's lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkKind {
    /// Neither side touched it.
    Unchanged,
    /// Only ours changed it: the merge takes ours.
    Ours,
    /// Only theirs changed it: the merge takes theirs.
    Theirs,
    /// Both made the same change.
    Same,
    /// Both changed it, differently.
    Conflict,
}

/// One run of a three-way merge: the rows it covers in each text
/// (zero-based; an empty range is the place before that row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub kind: ChunkKind,
    pub base: Range<usize>,
    pub ours: Range<usize>,
    pub theirs: Range<usize>,
}

/// The changed runs of `side` against `base`, each as (base rows, side rows).
fn side_hunks<T: PartialEq>(base: &[T], side: &[T]) -> Vec<(Range<usize>, Range<usize>)> {
    let mut hunks: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut b, mut s) = (0, 0);
    let mut open = false;
    for op in diff_lines(base, side) {
        match op {
            LineOp::Keep(x, y) => {
                open = false;
                b = x + 1;
                s = y + 1;
            }
            LineOp::Remove(x) => {
                if !open {
                    hunks.push((b..b, s..s));
                    open = true;
                }
                if let Some(h) = hunks.last_mut() {
                    h.0.end = x + 1;
                }
                b = x + 1;
            }
            LineOp::Add(y) => {
                if !open {
                    hunks.push((b..b, s..s));
                    open = true;
                }
                if let Some(h) = hunks.last_mut() {
                    h.1.end = y + 1;
                }
                s = y + 1;
            }
        }
    }
    hunks
}

/// A three-way merge by lines (diff3): the base against each side with
/// WEEP's line diff, the changed runs of both laid over the base, and runs
/// that overlap or touch joined into one region. Where both sides changed
/// a region differently it is a conflict, whole (Fleet's panes show the
/// conflict over all the lines either side changed there).
pub fn merge3<T: PartialEq>(base: &[T], ours: &[T], theirs: &[T]) -> Vec<Chunk> {
    let oh = side_hunks(base, ours);
    let th = side_hunks(base, theirs);
    let mut chunks: Vec<Chunk> = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut b, mut o, mut t) = (0usize, 0usize, 0usize);
    loop {
        let next = match (oh.get(i), th.get(j)) {
            (Some(x), Some(y)) => x.0.start.min(y.0.start),
            (Some(x), None) => x.0.start,
            (None, Some(y)) => y.0.start,
            (None, None) => break,
        };
        if next > b {
            let len = next - b;
            chunks.push(Chunk {
                kind: ChunkKind::Unchanged,
                base: b..next,
                ours: o..o + len,
                theirs: t..t + len,
            });
            b = next;
            o += len;
            t += len;
        }
        // The region: every run of either side that starts within it or at
        // its end (two changes with no unchanged line between them conflict).
        let mut end = b;
        let (i0, j0) = (i, j);
        loop {
            let mut grew = false;
            while oh.get(i).is_some_and(|h| h.0.start <= end) {
                end = end.max(oh[i].0.end);
                i += 1;
                grew = true;
            }
            while th.get(j).is_some_and(|h| h.0.start <= end) {
                end = end.max(th[j].0.end);
                j += 1;
                grew = true;
            }
            if !grew {
                break;
            }
        }
        let side_end = |hunks: &[(Range<usize>, Range<usize>)], cursor: usize| match hunks.last() {
            Some(last) => last.1.end + (end - last.0.end),
            None => cursor + (end - b),
        };
        let o_end = side_end(&oh[i0..i], o);
        let t_end = side_end(&th[j0..j], t);
        let region = Chunk {
            kind: match (i > i0, j > j0) {
                (true, false) => ChunkKind::Ours,
                (false, true) => ChunkKind::Theirs,
                _ if ours[o..o_end] == theirs[t..t_end] => ChunkKind::Same,
                _ => ChunkKind::Conflict,
            },
            base: b..end,
            ours: o..o_end,
            theirs: t..t_end,
        };
        chunks.push(region);
        b = end;
        o = o_end;
        t = t_end;
    }
    if b < base.len() {
        chunks.push(Chunk {
            kind: ChunkKind::Unchanged,
            base: b..base.len(),
            ours: o..ours.len(),
            theirs: t..theirs.len(),
        });
    }
    chunks
}

// ---- the result: what it holds for each change -------------------------------------

/// What the result holds for a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Still the base's lines: nothing was accepted.
    Unresolved,
    /// Ours' lines.
    Ours,
    /// Theirs' lines.
    Theirs,
    /// Ours' lines, then theirs'.
    OursTheirs,
    /// Theirs' lines, then ours'.
    TheirsOurs,
    /// Something else, typed by hand.
    Edited,
}

/// A chunk of the merge with the rows of the result that belong to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub chunk: Chunk,
    /// Rows of the result.
    pub result: Range<usize>,
    /// For a change (anything but an unchanged run), what the result holds.
    pub resolution: Option<Resolution>,
}

/// A conflicted text file as Fleet's three panes show it: the three stages
/// and the result as lines (each with its line ending), and the merge's
/// regions. The result starts as the base's text; each change accepted
/// puts a side's lines in place of the base's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merge {
    pub base: Vec<String>,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
    /// The result.
    pub work: Vec<String>,
    pub regions: Vec<Region>,
    /// The file is one conflict over all of each text: a side has no file
    /// (deleted there, or added on one side only), or there is no base.
    pub whole: bool,
}

/// A text's lines, each with its line ending.
pub fn lines_of(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_string).collect()
}

/// A line without its ending.
pub fn body(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// Lines as numbers, equal for equal bodies: the result is matched against
/// the stages without the line endings.
struct Interner<'a> {
    ids: HashMap<&'a str, u32>,
}

impl<'a> Interner<'a> {
    fn ids(&mut self, lines: &'a [String]) -> Vec<u32> {
        lines
            .iter()
            .map(|l| {
                let next = self.ids.len() as u32;
                *self.ids.entry(body(l)).or_insert(next)
            })
            .collect()
    }
}

/// The stretches the result is cut into: the unchanged lines, which must
/// be there as they are, and the changes, which may hold anything.
enum Stretch {
    Fixed(Vec<u32>),
    Free(usize),
}

/// What a change may hold whole, likeliest first: the base's lines, a
/// side's, both.
fn candidates(base: &[u32], ours: &[u32], theirs: &[u32]) -> [Vec<u32>; 5] {
    [
        base.to_vec(),
        ours.to_vec(),
        theirs.to_vec(),
        [ours, theirs].concat(),
        [theirs, ours].concat(),
    ]
}

impl Merge {
    /// The merge of three texts and the result so far (the base's text at
    /// first). A stage that is not there is the empty text.
    pub fn new(base: &str, ours: &str, theirs: &str, result: &str) -> Merge {
        let (base, ours, theirs) = (lines_of(base), lines_of(ours), lines_of(theirs));
        let chunks = merge3(&base, &ours, &theirs);
        Self::build(base, ours, theirs, result, chunks, false)
    }

    /// A file that is one conflict: all of ours against all of theirs.
    pub fn whole(base: &str, ours: &str, theirs: &str, result: &str) -> Merge {
        let (base, ours, theirs) = (lines_of(base), lines_of(ours), lines_of(theirs));
        let chunk = Chunk {
            kind: ChunkKind::Conflict,
            base: 0..base.len(),
            ours: 0..ours.len(),
            theirs: 0..theirs.len(),
        };
        Self::build(base, ours, theirs, result, vec![chunk], true)
    }

    fn build(
        base: Vec<String>,
        ours: Vec<String>,
        theirs: Vec<String>,
        result: &str,
        chunks: Vec<Chunk>,
        whole: bool,
    ) -> Merge {
        let mut merge = Merge {
            base,
            ours,
            theirs,
            work: lines_of(result),
            regions: chunks
                .into_iter()
                .map(|chunk| Region {
                    chunk,
                    result: 0..0,
                    resolution: None,
                })
                .collect(),
            whole,
        };
        merge.align();
        merge
    }

    /// How many conflicts the file has, and how many hold the base still.
    pub fn conflicts(&self) -> usize {
        self.regions
            .iter()
            .filter(|r| r.chunk.kind == ChunkKind::Conflict)
            .count()
    }

    pub fn unresolved(&self) -> usize {
        self.regions
            .iter()
            .filter(|r| {
                r.chunk.kind == ChunkKind::Conflict && r.resolution == Some(Resolution::Unresolved)
            })
            .count()
    }

    /// Whether `region` is a change of one side alone (or the same on
    /// both) that the result does not hold yet; with a side, one that side
    /// made. Fleet's "simple" and "non-conflicting" changes.
    pub fn is_simple(&self, region: usize, side: Option<Side>) -> bool {
        let Some(region) = self.regions.get(region) else {
            return false;
        };
        region.resolution == Some(Resolution::Unresolved)
            && match (region.chunk.kind, side) {
                (ChunkKind::Ours, Some(Side::Theirs)) | (ChunkKind::Theirs, Some(Side::Ours)) => {
                    false
                }
                (ChunkKind::Ours | ChunkKind::Theirs | ChunkKind::Same, _) => true,
                _ => false,
            }
    }

    /// How many simple changes wait (of `side`, or of either).
    pub fn simple_left(&self, side: Option<Side>) -> usize {
        (0..self.regions.len())
            .filter(|&ix| self.is_simple(ix, side))
            .count()
    }

    /// Finds each region's rows in the result and what each change holds.
    fn align(&mut self) {
        let mut interner = Interner {
            ids: HashMap::new(),
        };
        let work = interner.ids(&self.work);
        let ours = interner.ids(&self.ours);
        let theirs = interner.ids(&self.theirs);
        let base = interner.ids(&self.base);
        let cands: Vec<Option<[Vec<u32>; 5]>> = self
            .regions
            .iter()
            .map(|r| {
                (r.chunk.kind != ChunkKind::Unchanged).then(|| {
                    candidates(
                        &base[r.chunk.base.clone()],
                        &ours[r.chunk.ours.clone()],
                        &theirs[r.chunk.theirs.clone()],
                    )
                })
            })
            .collect();
        let lengths = if self.whole {
            vec![work.len()]
        } else {
            self.exact(&work, &base, &cands)
                .unwrap_or_else(|| self.approximate(&work, &base, &cands))
        };
        let mut w = 0;
        for (region, len) in self.regions.iter_mut().zip(lengths) {
            region.result = w..w + len;
            w += len;
        }
        for (region, cands) in self.regions.iter_mut().zip(&cands) {
            let Some(cands) = cands else {
                continue;
            };
            let held = &work[region.result.clone()];
            const NAMES: [Resolution; 5] = [
                Resolution::Unresolved,
                Resolution::Ours,
                Resolution::Theirs,
                Resolution::OursTheirs,
                Resolution::TheirsOurs,
            ];
            // A change of theirs alone has ours' lines equal to the base's:
            // the base comes first, so that reads as nothing accepted.
            let found = cands.iter().position(|c| held == &c[..]);
            region.resolution = Some(found.map_or(Resolution::Edited, |ix| NAMES[ix]));
        }
    }

    /// The rows of each region when the unchanged lines stand in the
    /// result untouched, in order: only what sits between them is open,
    /// and that is each change's. None when they do not (the result was
    /// edited outside its changes).
    fn exact(
        &self,
        work: &[u32],
        base: &[u32],
        cands: &[Option<[Vec<u32>; 5]>],
    ) -> Option<Vec<usize>> {
        let mut stretches: Vec<Stretch> = Vec::new();
        for (ix, region) in self.regions.iter().enumerate() {
            if region.chunk.kind != ChunkKind::Unchanged {
                stretches.push(Stretch::Free(ix));
            } else {
                stretches.push(Stretch::Fixed(base[region.chunk.base.clone()].to_vec()));
            }
        }
        // From the end: the rows of the result each stretch may start at
        // for the rest to fit. `Starts::UpTo(n)` is every row to n.
        enum Starts {
            At(Vec<usize>),
            UpTo(usize),
        }
        impl Starts {
            fn has(&self, w: usize) -> bool {
                match self {
                    Starts::At(rows) => rows.binary_search(&w).is_ok(),
                    Starts::UpTo(n) => w <= *n,
                }
            }
            fn max(&self) -> Option<usize> {
                match self {
                    Starts::At(rows) => rows.last().copied(),
                    Starts::UpTo(n) => Some(*n),
                }
            }
        }
        const LIMIT: usize = 4_000_000;
        let mut stored = 0;
        let mut starts: Vec<Starts> = Vec::with_capacity(stretches.len() + 1);
        starts.push(Starts::At(vec![work.len()]));
        for stretch in stretches.iter().rev() {
            let after = starts.last()?;
            let here = match stretch {
                Stretch::Free(_) => Starts::UpTo(after.max()?),
                Stretch::Fixed(lines) => {
                    let fits = |w: usize| work[w..w + lines.len()] == lines[..];
                    let rows: Vec<usize> = match after {
                        Starts::At(rows) => rows
                            .iter()
                            .filter_map(|&end| end.checked_sub(lines.len()))
                            .filter(|&w| fits(w))
                            .collect(),
                        Starts::UpTo(n) => match n.checked_sub(lines.len()) {
                            Some(top) => (0..=top).filter(|&w| fits(w)).collect(),
                            None => Vec::new(),
                        },
                    };
                    if rows.is_empty() {
                        return None;
                    }
                    stored += rows.len();
                    if stored > LIMIT {
                        return None;
                    }
                    Starts::At(rows)
                }
            };
            starts.push(here);
        }
        starts.reverse();
        if !starts[0].has(0) {
            return None;
        }
        // Forward: each change takes what it most likely holds.
        let mut lengths = vec![0; self.regions.len()];
        let mut w = 0;
        for (s, stretch) in stretches.iter().enumerate() {
            let after = &starts[s + 1];
            match stretch {
                Stretch::Fixed(lines) => {
                    lengths[s] = lines.len();
                    w += lines.len();
                }
                Stretch::Free(ix) => {
                    let rest = &work[w..];
                    let len = cands[*ix]
                        .iter()
                        .flatten()
                        .find(|c| rest.starts_with(c) && after.has(w + c.len()))
                        .map(Vec::len);
                    let len = match len {
                        Some(len) => len,
                        None => (0..=work.len() - w).find(|k| after.has(w + k))?,
                    };
                    lengths[*ix] = len;
                    w += len;
                }
            }
        }
        (w == work.len()).then_some(lengths)
    }

    /// The rows of each region when the result was edited outside its
    /// changes too: a line diff of the unchanged lines against the result.
    /// A kept line stays with its region; a new line goes to the change it
    /// sits at, else to the region before it.
    fn approximate(
        &self,
        work: &[u32],
        base: &[u32],
        cands: &[Option<[Vec<u32>; 5]>],
    ) -> Vec<usize> {
        // The unchanged lines in a row, each with its region; and for each
        // change the place among them it sits at (changes never touch: an
        // unchanged line lies between any two).
        let mut skeleton: Vec<u32> = Vec::new();
        let mut owner: Vec<usize> = Vec::new();
        let mut change_at: HashMap<usize, usize> = HashMap::new();
        for (ix, region) in self.regions.iter().enumerate() {
            if region.chunk.kind != ChunkKind::Unchanged {
                change_at.insert(skeleton.len(), ix);
            } else {
                let lines = &base[region.chunk.base.clone()];
                skeleton.extend(lines);
                owner.extend(std::iter::repeat_n(ix, lines.len()));
            }
        }
        let mut kept: Vec<Option<usize>> = vec![None; work.len()];
        for op in diff_lines(&skeleton, work) {
            if let LineOp::Keep(s, w) = op {
                kept[w] = Some(s);
            }
        }
        // A diff sets a new line after the equal line before it; where a
        // change's rows end in the line that follows them, that leaves
        // their tail past the kept line. Slide such a tail back up.
        let mut places: Vec<usize> = change_at.keys().copied().collect();
        places.sort_unstable();
        for &place in &places {
            let from = kept
                .iter()
                .rposition(|k| k.is_some_and(|s| s < place))
                .map_or(0, |w| w + 1);
            let open_end = (from..work.len())
                .find(|&w| kept[w].is_some())
                .unwrap_or(work.len());
            let mut kept_end = open_end;
            while kept_end < work.len()
                && kept[kept_end] == Some(place + (kept_end - open_end))
                && !change_at.contains_key(&(place + (kept_end - open_end) + 1))
            {
                kept_end += 1;
            }
            let tail_end = (kept_end..work.len())
                .find(|&w| kept[w].is_some())
                .unwrap_or(work.len());
            let (run, tail) = (kept_end - open_end, tail_end - kept_end);
            if run == 0 || tail == 0 {
                continue;
            }
            if (0..run).all(|k| work[kept_end - 1 - k] == work[tail_end - 1 - k]) {
                kept[open_end..open_end + tail].fill(None);
                for k in 0..run {
                    kept[open_end + tail + k] = Some(place + k);
                }
            }
        }
        let mut next_kept = vec![skeleton.len(); work.len()];
        let mut next = skeleton.len();
        for w in (0..work.len()).rev() {
            if let Some(s) = kept[w] {
                next = s;
            }
            next_kept[w] = next;
        }
        let mut lengths = vec![0; self.regions.len()];
        let mut behind = 0;
        let mut last_region = self
            .regions
            .iter()
            .position(|r| r.chunk.kind == ChunkKind::Unchanged)
            .unwrap_or(0);
        for (w, k) in kept.iter().enumerate() {
            match *k {
                Some(s) => {
                    behind = s + 1;
                    last_region = owner[s];
                    lengths[owner[s]] += 1;
                }
                // A new row between two kept lines is the change's that
                // sits between them, else the region's before.
                None => {
                    let at = places.partition_point(|&p| p < behind);
                    match places.get(at).filter(|&&p| p <= next_kept[w]) {
                        Some(&place) => {
                            behind = place;
                            lengths[change_at[&place]] += 1;
                        }
                        None => lengths[last_region] += 1,
                    }
                }
            }
        }
        // A line typed right beside a change fell to the change. What the
        // change holds whole (the base's lines, a side's) tells them apart:
        // the rows before that go back to the region before, the rows
        // after to the region after.
        let mut start = 0;
        let mut moves: Vec<(usize, usize, usize)> = Vec::new();
        for (ix, cands) in cands.iter().enumerate() {
            let rows = start..start + lengths[ix];
            start = rows.end;
            let Some(cands) = cands else {
                continue;
            };
            let held = &work[rows];
            let mut sides: Vec<&Vec<u32>> = cands.iter().filter(|c| !c.is_empty()).collect();
            sides.sort_by_key(|c| std::cmp::Reverse(c.len()));
            let (lead, tail) = match sides.iter().find(|c| held.starts_with(c)) {
                Some(c) => (0, held.len() - c.len()),
                None => match sides.iter().find(|c| held.ends_with(c)) {
                    Some(c) => (held.len() - c.len(), 0),
                    None => (0, 0),
                },
            };
            moves.push((ix, lead, tail));
        }
        for (ix, lead, tail) in moves {
            if ix > 0 {
                lengths[ix - 1] += lead;
                lengths[ix] -= lead;
            }
            if ix + 1 < lengths.len() {
                lengths[ix + 1] += tail;
                lengths[ix] -= tail;
            }
        }
        lengths
    }

    /// The line ending the result is written in: CRLF when most of its
    /// lines have it (or, with an empty result, most of ours').
    fn crlf(&self) -> bool {
        let of = |lines: &[String]| {
            let crlf = lines.iter().filter(|l| l.ends_with("\r\n")).count();
            (crlf, lines.len())
        };
        let (crlf, all) = if self.work.is_empty() {
            of(&self.ours)
        } else {
            of(&self.work)
        };
        crlf * 2 > all
    }

    /// The lines a change holds once it is `resolution`.
    fn lines_for(&self, chunk: &Chunk, resolution: Resolution) -> Option<Vec<String>> {
        let ours = &self.ours[chunk.ours.clone()];
        let theirs = &self.theirs[chunk.theirs.clone()];
        Some(match resolution {
            Resolution::Unresolved => self.base[chunk.base.clone()].to_vec(),
            Resolution::Ours => ours.to_vec(),
            Resolution::Theirs => theirs.to_vec(),
            Resolution::OursTheirs => [ours, theirs].concat(),
            Resolution::TheirsOurs => [theirs, ours].concat(),
            Resolution::Edited => return None,
        })
    }

    /// The result's text with some changes' rows replaced: `put` gives a
    /// region's new state, or None to leave it. Lines keep their endings,
    /// except that in a CRLF result an LF line gets CRLF, and a line that
    /// lacked an ending and is no longer the last gets one.
    fn rewrite(&self, put: impl Fn(usize, &Region) -> Option<Resolution>) -> String {
        let crlf = self.crlf();
        let eol = if crlf { "\r\n" } else { "\n" };
        let mut lines: Vec<String> = Vec::new();
        for (ix, region) in self.regions.iter().enumerate() {
            let taken = region
                .resolution
                .and_then(|_| put(ix, region))
                .and_then(|to| self.lines_for(&region.chunk, to));
            match taken {
                Some(taken) => lines.extend(taken.into_iter().map(|line| {
                    if crlf && line.ends_with('\n') && !line.ends_with("\r\n") {
                        format!("{}{eol}", body(&line))
                    } else {
                        line
                    }
                })),
                None => lines.extend(self.work[region.result.clone()].iter().cloned()),
            }
        }
        let last = lines.len().saturating_sub(1);
        let mut text = String::new();
        for (ix, line) in lines.iter().enumerate() {
            text.push_str(line);
            if ix < last && !line.ends_with('\n') {
                text.push_str(eol);
            }
        }
        text
    }

    /// The result's text with change `region` made `resolution` (a side
    /// accepted, or the base put back): only that region's rows change.
    /// None for an unchanged region, and for `Edited`.
    pub fn take(&self, region: usize, resolution: Resolution) -> Option<String> {
        let target = self.regions.get(region)?;
        target.resolution?;
        self.lines_for(&target.chunk, resolution)?;
        Some(self.rewrite(|ix, _| (ix == region).then_some(resolution)))
    }

    /// The result with every simple change accepted that waits: Fleet's
    /// "Merge Simple Changes", and with a side its "Accept Non-Conflicting
    /// Changes from" that side.
    pub fn take_simple(&self, side: Option<Side>) -> String {
        self.rewrite(|ix, region| {
            self.is_simple(ix, side).then_some(match region.chunk.kind {
                ChunkKind::Theirs => Resolution::Theirs,
                _ => Resolution::Ours,
            })
        })
    }

    /// The result's text.
    pub fn text(&self) -> String {
        self.work.concat()
    }

    /// Whether a change of the result is drawn as one the result holds
    /// (Fleet's resolved form: no wash, a line on the sides, no arrows).
    /// Only a side's lines taken whole, or both sides', are: in Fleet a
    /// conflict typed into stays a conflict, washed with both arrows (the
    /// merge-editor lane's merge-27), and the base's lines are nothing
    /// taken.
    pub fn is_taken(&self, region: usize) -> bool {
        matches!(
            self.regions.get(region).and_then(|r| r.resolution),
            Some(
                Resolution::Ours
                    | Resolution::Theirs
                    | Resolution::OursTheirs
                    | Resolution::TheirsOurs
            )
        )
    }

    /// The result's rows that differ from the base's text, line endings
    /// aside: Fleet's result editor marks them with its line-status bar
    /// (merge-25, merge-27).
    pub fn changed_rows(&self) -> Vec<bool> {
        let base: Vec<&str> = self.base.iter().map(|l| body(l)).collect();
        let work: Vec<&str> = self.work.iter().map(|l| body(l)).collect();
        let mut changed = vec![true; work.len()];
        for op in diff_lines(&base, &work) {
            if let LineOp::Keep(_, w) = op {
                changed[w] = false;
            }
        }
        changed
    }
}

// ---- git's markers in the work tree's file ----------------------------------------

/// A conflict as git's merge wrote it into the file: the rows of its
/// marker lines (`<<<<<<<`, the optional `|||||||` of the diff3 style,
/// `=======`, `>>>>>>>`), 0-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkerBlock {
    pub start: usize,
    pub base: Option<usize>,
    pub middle: usize,
    pub end: usize,
}

/// What a chip on a marker line takes: Fleet's "Accept Yours", "Accept
/// Both", "Accept Theirs" (merge-20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerChoice {
    Yours,
    Both,
    Theirs,
}

impl MarkerChoice {
    pub fn label(self) -> &'static str {
        match self {
            MarkerChoice::Yours => "Accept Yours",
            MarkerChoice::Both => "Accept Both",
            MarkerChoice::Theirs => "Accept Theirs",
        }
    }
}

impl MarkerBlock {
    /// The rows washed as ours: the opening marker and our lines.
    pub fn ours_rows(&self) -> Range<usize> {
        self.start..self.base.unwrap_or(self.middle)
    }

    /// The rows washed as theirs: their lines and the closing marker.
    pub fn theirs_rows(&self) -> Range<usize> {
        self.middle + 1..self.end + 1
    }

    /// The lines that replace the block's rows for `choice`, from the
    /// file's `lines` (each without its ending).
    pub fn take<'a>(&self, lines: &[&'a str], choice: MarkerChoice) -> Vec<&'a str> {
        let ours = &lines[self.start + 1..self.base.unwrap_or(self.middle)];
        let theirs = &lines[self.middle + 1..self.end];
        match choice {
            MarkerChoice::Yours => ours.to_vec(),
            MarkerChoice::Theirs => theirs.to_vec(),
            MarkerChoice::Both => [ours, theirs].concat(),
        }
    }
}

fn marker(line: &str, mark: &str) -> bool {
    line.strip_prefix(mark)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\r'))
}

/// The conflicts git's markers delimit in `lines` (without their endings),
/// in order. A block lacking one of its markers, or nested in another, is
/// not one: what is left is the user's text.
pub fn marker_blocks(lines: &[&str]) -> Vec<MarkerBlock> {
    let mut blocks = Vec::new();
    let mut open: Option<(usize, Option<usize>, Option<usize>)> = None;
    for (row, line) in lines.iter().enumerate() {
        if marker(line, "<<<<<<<") {
            open = Some((row, None, None));
        } else if marker(line, "|||||||") {
            if let Some((_, base @ None, None)) = &mut open {
                *base = Some(row);
            }
        } else if *line == "=======" || line.strip_suffix('\r') == Some("=======") {
            if let Some((_, _, middle @ None)) = &mut open {
                *middle = Some(row);
            }
        } else if marker(line, ">>>>>>>") {
            if let Some((start, base, Some(middle))) = open.take() {
                blocks.push(MarkerBlock {
                    start,
                    base,
                    middle,
                    end: row,
                });
            }
        }
    }
    blocks
}

// ---- the repository's side ---------------------------------------------------------

/// An unmerged file as the three panes show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileConflict {
    pub path: PathBuf,
    pub stages: Stages,
    pub kind: ConflictKind,
    pub merge: Merge,
    /// Whether the work tree has the file.
    pub on_disk: bool,
    /// A stage is not UTF-8 text: its lines are not shown, and only a
    /// whole side can be taken.
    pub binary: bool,
}

impl FileConflict {
    /// Whether `side` has the file at all (a deleted side does not).
    pub fn has(&self, side: Side) -> bool {
        self.stages.of(side).is_some()
    }
}

/// What a merge, rebase, cherry-pick or revert that stopped is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

/// The stopped operation as Fleet words it: the toolbar's tag, the names
/// on the panes' Accept buttons, the commit field's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeState {
    pub operation: Operation,
    /// The left pane's name: HEAD's branch (in a rebase the branch rebased
    /// onto), else a short commit id.
    pub ours: String,
    /// The right pane's name: the branch merged, the branch being rebased,
    /// the commit picked.
    pub theirs: String,
    /// The subject of the commit merged or replayed.
    pub subject: String,
}

impl MergeState {
    /// The branch tag's text: "Merging", "Rebasing feature" (measured in
    /// Fleet); "Cherry-picking" and "Reverting" are WEEP's estimates.
    pub fn tag(&self) -> String {
        match self.operation {
            Operation::Merge => "Merging".to_string(),
            Operation::Rebase => format!("Rebasing {}", self.theirs),
            Operation::CherryPick => "Cherry-picking".to_string(),
            Operation::Revert => "Reverting".to_string(),
        }
    }

    /// Whether the operation can skip a commit (Fleet's Skip button).
    pub fn can_skip(&self) -> bool {
        self.operation == Operation::Rebase
    }
}

/// Fleet's way with a name git would refuse: it does not refuse it, it
/// makes one git takes ("bad name.." became `bad_name_`). Each run of
/// characters a branch name cannot hold, and each `..`, becomes one `_`.
pub fn sanitize_branch_name(name: &str) -> String {
    let mut out = String::new();
    let mut chars = name.trim().chars().peekable();
    let push_bar = |out: &mut String| {
        if !out.ends_with('_') {
            out.push('_');
        }
    };
    while let Some(c) = chars.next() {
        let bad = c.is_whitespace()
            || c.is_control()
            || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
            || (c == '.' && chars.peek() == Some(&'.'))
            || (c == '@' && chars.peek() == Some(&'{'));
        if bad {
            if c == '.' || c == '@' {
                chars.next();
            }
            push_bar(&mut out);
        } else {
            out.push(c);
        }
    }
    let mut out = out.trim_start_matches(['-', '/', '.']).to_string();
    while out.ends_with('/') || out.ends_with('.') || out.ends_with(".lock") {
        let cut = if out.ends_with(".lock") { 5 } else { 1 };
        out.truncate(out.len() - cut);
        push_bar(&mut out);
    }
    while out.contains("//") {
        out = out.replace("//", "/");
    }
    out.replace("/.", "/_")
}

/// The line of a checkout's report that says where HEAD went ("Switched
/// to branch 'feature'"); the report lists the changed files before it.
fn switched(report: &str) -> String {
    report
        .lines()
        .find(|l| l.starts_with("Switched"))
        .or_else(|| report.lines().last())
        .unwrap_or("")
        .to_string()
}

/// Two texts alike but for their line endings and what follows a
/// conflict marker on its line (git names the sides there: `HEAD`, a
/// branch, a file).
fn same_but_labels(a: &[u8], b: &[u8]) -> bool {
    fn lines(text: &[u8]) -> Vec<&[u8]> {
        let text = text.strip_suffix(b"\n").unwrap_or(text);
        text.split(|&c| c == b'\n')
            .map(|line| {
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                for mark in [&b"<<<<<<<"[..], b">>>>>>>", b"|||||||"] {
                    if line.starts_with(mark) {
                        return &line[..7];
                    }
                }
                line
            })
            .collect()
    }
    a.ends_with(b"\n") == b.ends_with(b"\n") && lines(a) == lines(b)
}

/// What "Mark Resolved" does, as Fleet 1.48 does it (the merge-editor
/// lane's second pass, every kind of conflict seen with the index read
/// before and after): with nothing chosen in the card (the result is the
/// base's text, line endings aside, also after an edit undone) Fleet
/// writes nothing and adds the work tree's file as git left it: git's
/// markers in a file both sides changed or added, the side that kept the
/// file in a modify/delete, the removal where no side has it. With
/// anything chosen or typed it writes the result as it stands (an empty
/// result is an empty file) and adds it. WEEP adds one rule: the card's
/// result never replaces a file edited by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkPlan {
    /// Something was chosen and the file is as git left it: the card's
    /// result is written over it and added.
    WriteResult,
    /// Nothing was chosen in the card: the file is added as it stands
    /// (git's own, or edited by hand), nothing written.
    AddFile,
    /// Both were worked on: nothing is written; the sentence says why.
    Refuse(String),
}

/// `untouched`: the file is still git's own (`Repo::work_untouched`);
/// `chosen`: the card's result is no longer the base's text.
pub fn mark_plan(untouched: bool, chosen: bool, name: &str) -> MarkPlan {
    match (untouched, chosen) {
        (_, false) => MarkPlan::AddFile,
        (true, true) => MarkPlan::WriteResult,
        (false, true) => MarkPlan::Refuse(format!(
            "{name} was edited outside the card, and the card holds other choices. \
             Nothing was written. Undo the edits in the editor to use the card's \
             result, or add the file with git to keep the edits."
        )),
    }
}

/// Whether a result holds anything but the base's lines (`base`, each with
/// its ending), line endings aside: what Fleet's "Mark Resolved" tells
/// apart (an edit undone back to the base is nothing chosen).
pub fn result_chosen(base: &[String], text: &str) -> bool {
    let result = lines_of(text);
    result.len() != base.len() || result.iter().zip(base).any(|(r, b)| body(r) != body(b))
}

impl MarkPlan {
    /// The file is open in an editor with edits not yet written: they
    /// are typed text too, and neither the result nor a side replaces them.
    pub fn unsaved(name: &str) -> MarkPlan {
        MarkPlan::Refuse(format!(
            "{name} has unsaved edits in an editor. Nothing was written. Save them to \
             finish the file there, or undo them to use the card's result."
        ))
    }
}

/// Whether a text has a line that opens or closes a conflict.
pub fn has_markers(text: &[u8]) -> bool {
    text.split(|&c| c == b'\n').any(|line| {
        [&b"<<<<<<<"[..], b">>>>>>>"].iter().any(|mark| {
            line.strip_prefix(*mark)
                .is_some_and(|rest| rest.is_empty() || rest[0] == b' ' || rest[0] == b'\r')
        })
    })
}

fn utf8(bytes: Vec<u8>) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// What git said without "fatal: " or "error: " before it.
pub(crate) fn sentence(e: anyhow::Error) -> anyhow::Error {
    let text = format!("{e:#}");
    let text = text.rsplit("fatal: ").next().unwrap_or(&text);
    let text = text.rsplit("error: ").next().unwrap_or(text).trim();
    anyhow::anyhow!("{text}")
}

impl Repo {
    /// Every unmerged path with its stages (`git ls-files -u`).
    pub fn unmerged(&self) -> Result<Vec<(PathBuf, Stages)>> {
        let out = git(&self.root, &["ls-files", "-u", "-z"])?;
        Ok(parse_unmerged(&out, &self.root))
    }

    /// The stages of one path; None when it is not unmerged.
    pub fn stages(&self, path: &Path) -> Result<Option<Stages>> {
        let rel = self.relative(path);
        let out = git(&self.root, &[LITERAL, "ls-files", "-u", "-z", "--", &rel])?;
        Ok(parse_unmerged(&out, &self.root)
            .into_iter()
            .find(|(p, _)| p == path)
            .map(|(_, s)| s))
    }

    /// A blob's bytes as the index holds them (no filter, no conversion).
    pub fn blob(&self, id: &str) -> Result<Vec<u8>> {
        git(&self.root, &["cat-file", "blob", id])
    }

    /// The conflict of an unmerged file: its stages' texts merged three
    /// ways, with `result` as the result so far (None: the base's text,
    /// where Fleet's middle pane starts). None when the index holds the
    /// path merged. A file both sides changed is merged by lines; any
    /// other kind (no base, or a side without the file) is one conflict.
    pub fn conflict(&self, path: &Path, result: Option<&str>) -> Result<Option<FileConflict>> {
        let Some(stages) = self.stages(path)? else {
            return Ok(None);
        };
        let Some(kind) = stages.kind() else {
            return Ok(None);
        };
        let mut binary = false;
        let mut text = |id: &Option<String>| -> Result<String> {
            let Some(id) = id else {
                return Ok(String::new());
            };
            let bytes = self.blob(id)?;
            Ok(utf8(bytes).unwrap_or_else(|| {
                binary = true;
                String::new()
            }))
        };
        let base = text(&stages.base)?;
        let ours = text(&stages.ours)?;
        let theirs = text(&stages.theirs)?;
        let result = result.unwrap_or(&base);
        let merge = if binary {
            Merge::whole("", "", "", "")
        } else if kind == ConflictKind::BothModified {
            Merge::new(&base, &ours, &theirs, result)
        } else {
            Merge::whole(&base, &ours, &theirs, result)
        };
        Ok(Some(FileConflict {
            path: path.to_path_buf(),
            stages,
            kind,
            merge,
            on_disk: path.is_file(),
            binary,
        }))
    }

    /// Fleet's "Mark Resolved": the result's text written to the file as
    /// it is and added (a conflict nothing was accepted for keeps the
    /// base's lines; Fleet asks nothing).
    pub fn resolve_text(&self, path: &Path, text: &str) -> Result<()> {
        std::fs::write(path, text).with_context(|| format!("write {}", path.display()))?;
        let rel = self.relative(path);
        git(&self.root, &[LITERAL, "add", "--", &rel]).map(|_| ())
    }

    /// Fleet's "Accept All from 'X' And Mark As Resolved": that side's
    /// file checked out and added, or, where that side has none (it
    /// deleted the file), the file removed.
    pub fn resolve_with(&self, path: &Path, side: Side) -> Result<()> {
        let rel = self.relative(path);
        let stages = self
            .stages(path)?
            .ok_or_else(|| anyhow::anyhow!("{} has no conflict", path.display()))?;
        if stages.of(side).is_none() {
            return self.remove_unmerged(&rel);
        }
        let flag = match side {
            Side::Ours => "--ours",
            Side::Theirs => "--theirs",
        };
        git(
            &self.root,
            &[LITERAL, "checkout", "--quiet", flag, "--", &rel],
        )?;
        git(&self.root, &[LITERAL, "add", "--", &rel]).map(|_| ())
    }

    fn remove_unmerged(&self, rel: &str) -> Result<()> {
        git(
            &self.root,
            &[LITERAL, "rm", "--quiet", "--force", "--", rel],
        )
        .map(|_| ())
    }

    /// Whether the work tree's file is still what git's merge left there
    /// (its markers, or the side that has the file): nobody typed in it.
    /// git's own merge is run again on the three stages (`git merge-file`)
    /// and compared with the file, line endings and the markers' labels
    /// aside. Where that merge and the one that wrote the file could
    /// differ, the answer is "typed in": the side that loses nothing.
    pub fn work_untouched(&self, conflict: &FileConflict) -> Result<bool> {
        let stages = &conflict.stages;
        let blob = |id: &Option<String>| -> Result<Vec<u8>> {
            match id {
                Some(id) => self.blob(id),
                None => Ok(Vec::new()),
            }
        };
        let work = match std::fs::read(&conflict.path) {
            Ok(bytes) => bytes,
            // No file: untouched only where git left none (deleted on both sides).
            Err(_) => return Ok(conflict.kind == ConflictKind::BothDeleted),
        };
        let both = stages.ours.is_some() && stages.theirs.is_some();
        let left = if conflict.binary || !both {
            // git leaves the side that has the file (ours, of two).
            if stages.ours.is_some() {
                blob(&stages.ours)?
            } else {
                blob(&stages.theirs)?
            }
        } else {
            let dir = self
                .git_dir()
                .ok_or_else(|| anyhow::anyhow!("no git directory"))?
                .join("weep");
            std::fs::create_dir_all(&dir)?;
            let stamp = format!("{}-{:p}", std::process::id(), &work);
            let mut files = Vec::new();
            for (name, id) in [
                ("ours", &stages.ours),
                ("base", &stages.base),
                ("theirs", &stages.theirs),
            ] {
                let file = dir.join(format!("merge-{stamp}.{name}"));
                std::fs::write(&file, blob(id)?)?;
                files.push(file);
            }
            let args: Vec<String> = ["merge-file", "-p"]
                .iter()
                .map(|s| s.to_string())
                .chain(files.iter().map(|f| f.to_string_lossy().to_string()))
                .collect();
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let output = git_command(&self.root, &args).output();
            for file in &files {
                let _ = std::fs::remove_file(file);
            }
            // The exit code counts the conflicts; 255 is a failure.
            let output = output.context("git merge-file")?;
            if output.status.code().is_none_or(|c| !(0..127).contains(&c)) {
                return Ok(false);
            }
            output.stdout
        };
        Ok(same_but_labels(&left, &work))
    }

    fn result_file(&self, stages: &Stages) -> Option<PathBuf> {
        let id = |id: &Option<String>| id.clone().unwrap_or_else(|| "none".to_string());
        Some(self.git_dir()?.join("weep").join(format!(
            "result-{}-{}-{}",
            id(&stages.base),
            id(&stages.ours),
            id(&stages.theirs)
        )))
    }

    /// Keeps a conflicted file's result so far beside the repository
    /// (`.git/weep/`, named by the three stages), so that the tab can close
    /// and WEEP can quit without the choices made in the card being lost.
    pub fn save_result(&self, stages: &Stages, text: &str) -> Result<()> {
        let file = self
            .result_file(stages)
            .ok_or_else(|| anyhow::anyhow!("no git directory"))?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&file, text).with_context(|| format!("write {}", file.display()))
    }

    /// The result kept for these stages, if any.
    pub fn load_result(&self, stages: &Stages) -> Option<String> {
        std::fs::read_to_string(self.result_file(stages)?).ok()
    }

    /// Forgets the result kept for these stages (the file was resolved).
    pub fn drop_result(&self, stages: &Stages) {
        if let Some(file) = self.result_file(stages) {
            let _ = std::fs::remove_file(file);
        }
    }

    /// Marks an unmerged file resolved with what the work tree holds:
    /// `git add`, or, when the file is gone from the work tree, its removal.
    pub fn mark_resolved(&self, path: &Path) -> Result<()> {
        let rel = self.relative(path);
        if path.is_file() || path.is_symlink() {
            git(&self.root, &[LITERAL, "add", "--", &rel]).map(|_| ())
        } else {
            self.remove_unmerged(&rel)
        }
    }

    /// Fleet's "Mark Resolved" on a card whose result is `text`
    /// (`MarkPlan`): with nothing chosen (the base's text, line endings
    /// aside) the work tree's file is added as it stands and nothing is
    /// written; else the result is written and added, unless the file was
    /// edited by hand, which refuses with the sentence why. The result kept
    /// beside the repository is forgotten once done.
    pub fn mark_card_resolved(&self, path: &Path, text: &str, name: &str) -> Result<()> {
        let conflict = self
            .conflict(path, None)?
            .ok_or_else(|| anyhow::anyhow!("{} has no conflict", path.display()))?;
        let chosen = !conflict.binary && result_chosen(&conflict.merge.base, text);
        let untouched = self.work_untouched(&conflict)?;
        match mark_plan(untouched, chosen, name) {
            MarkPlan::AddFile => self.mark_resolved(path)?,
            MarkPlan::WriteResult => {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                self.resolve_text(path, text)?
            }
            MarkPlan::Refuse(why) => anyhow::bail!(why),
        }
        self.drop_result(&conflict.stages);
        Ok(())
    }

    fn git_dir(&self) -> Option<PathBuf> {
        let out = git(&self.root, &["rev-parse", "--absolute-git-dir"]).ok()?;
        Some(PathBuf::from(String::from_utf8_lossy(&out).trim()))
    }

    /// The merge, rebase, cherry-pick or revert that stopped half way.
    pub fn operation(&self) -> Option<Operation> {
        let dir = self.git_dir()?;
        if dir.join("rebase-merge").is_dir() || dir.join("rebase-apply").is_dir() {
            Some(Operation::Rebase)
        } else if dir.join("MERGE_HEAD").is_file() {
            Some(Operation::Merge)
        } else if dir.join("CHERRY_PICK_HEAD").is_file() {
            Some(Operation::CherryPick)
        } else if dir.join("REVERT_HEAD").is_file() {
            Some(Operation::Revert)
        } else {
            None
        }
    }

    /// One line of git's answer, trimmed; None when git fails or says nothing.
    fn line(&self, args: &[&str]) -> Option<String> {
        let out = git(&self.root, args).ok()?;
        let text = String::from_utf8_lossy(&out);
        let line = text.lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_string())
    }

    /// A commit's name for a pane: a local branch at it, else a remote
    /// one, else its short id.
    fn name_of(&self, rev: &str) -> Option<String> {
        ["refs/heads", "refs/remotes"]
            .iter()
            .find_map(|refs| {
                self.line(&[
                    "for-each-ref",
                    "--points-at",
                    rev,
                    "--format=%(refname:short)",
                    refs,
                ])
            })
            .or_else(|| self.line(&["rev-parse", "--short", rev]))
    }

    /// The stopped operation with Fleet's names for its two sides.
    pub fn merge_state(&self) -> Option<MergeState> {
        let operation = self.operation()?;
        let dir = self.git_dir()?;
        let head = || {
            self.line(&["symbolic-ref", "--short", "-q", "HEAD"])
                .or_else(|| self.name_of("HEAD"))
                .unwrap_or_else(|| "HEAD".to_string())
        };
        let subject = |rev: &str| {
            self.line(&["log", "-1", "--format=%s", rev])
                .unwrap_or_default()
        };
        let (ours, theirs, subject) = match operation {
            Operation::Merge => (
                head(),
                self.name_of("MERGE_HEAD").unwrap_or_default(),
                subject("MERGE_HEAD"),
            ),
            Operation::Rebase => {
                let read = |name: &str| {
                    ["rebase-merge", "rebase-apply"].iter().find_map(|d| {
                        let text = std::fs::read_to_string(dir.join(d).join(name)).ok()?;
                        Some(text.trim().to_string()).filter(|t| !t.is_empty())
                    })
                };
                let branch = read("head-name")
                    .map(|n| n.trim_start_matches("refs/heads/").to_string())
                    .unwrap_or_default();
                let onto = read("onto")
                    .and_then(|id| self.name_of(&id))
                    .unwrap_or_else(head);
                let replayed = if dir.join("REBASE_HEAD").is_file() {
                    subject("REBASE_HEAD")
                } else {
                    String::new()
                };
                (onto, branch, replayed)
            }
            Operation::CherryPick => (
                head(),
                self.line(&["rev-parse", "--short", "CHERRY_PICK_HEAD"])
                    .unwrap_or_default(),
                subject("CHERRY_PICK_HEAD"),
            ),
            Operation::Revert => (
                head(),
                self.line(&["rev-parse", "--short", "REVERT_HEAD"])
                    .unwrap_or_default(),
                subject("REVERT_HEAD"),
            ),
        };
        Some(MergeState {
            operation,
            ours,
            theirs,
            subject,
        })
    }

    /// git for one step of a stopped operation, never opening an editor.
    fn step(&self, args: &[&str]) -> Result<String> {
        let mut all = vec!["-c", "core.editor=true"];
        all.extend(args);
        git_report(&self.root, &all).map_err(sentence)
    }

    /// Fleet's "Continue": a merge is committed with `message` (a real
    /// merge commit), a rebase, cherry-pick or revert goes on.
    pub fn continue_operation(&self, message: &str) -> Result<String> {
        match self.operation() {
            Some(Operation::Merge) => self.step(&["commit", "--quiet", "-m", message]),
            Some(Operation::Rebase) => self.step(&["rebase", "--continue"]),
            Some(Operation::CherryPick) => self.step(&["cherry-pick", "--continue"]),
            Some(Operation::Revert) => self.step(&["revert", "--continue"]),
            None => anyhow::bail!("Nothing to continue"),
        }
    }

    /// Fleet's "Abort": the operation undone, at once.
    pub fn abort_operation(&self) -> Result<String> {
        match self.operation() {
            Some(Operation::Merge) => self.step(&["merge", "--abort"]),
            Some(Operation::Rebase) => self.step(&["rebase", "--abort"]),
            Some(Operation::CherryPick) => self.step(&["cherry-pick", "--abort"]),
            Some(Operation::Revert) => self.step(&["revert", "--abort"]),
            None => anyhow::bail!("Nothing to abort"),
        }
    }

    /// Fleet's "Skip" in a rebase: the commit being replayed is left out.
    pub fn skip_operation(&self) -> Result<String> {
        match self.operation() {
            Some(Operation::Rebase) => self.step(&["rebase", "--skip"]),
            Some(Operation::CherryPick) => self.step(&["cherry-pick", "--skip"]),
            _ => anyhow::bail!("Nothing to skip"),
        }
    }

    // ---- branches ------------------------------------------------------------------

    /// Whether `name` can name a branch, by git's own rules (`git
    /// check-ref-format --branch`); the error is git's sentence. The
    /// `@{-1}` shorthand that command expands is refused.
    pub fn check_branch_name(&self, name: &str) -> Result<()> {
        if name.is_empty() {
            anyhow::bail!("a branch needs a name");
        }
        let invalid = || anyhow::anyhow!("'{name}' is not a valid branch name");
        let out = git_report(&self.root, &["check-ref-format", "--branch", name])
            .map_err(|_| invalid())?;
        if out.trim() != name {
            return Err(invalid());
        }
        Ok(())
    }

    /// Whether a local branch of this name exists.
    pub fn branch_exists(&self, name: &str) -> bool {
        let full = format!("refs/heads/{name}");
        git(&self.root, &["show-ref", "--verify", "--quiet", &full]).is_ok()
    }

    /// "Create New Branch...": a branch of this name at HEAD, checked out
    /// (`git checkout -b`), with git's own report ("Switched to a new
    /// branch 'f'"). The name is checked first.
    pub fn create_branch(&self, name: &str) -> Result<String> {
        self.check_branch_name(name)?;
        git_report(&self.root, &["checkout", "-b", name, "--"])
            .map(|report| switched(&report))
            .map_err(sentence)
    }

    /// `git checkout <branch>` with git's report ("Switched to branch
    /// 'feature'"); a remote branch's short name makes its local one.
    pub fn checkout_report(&self, branch: &str) -> Result<String> {
        git_report(&self.root, &["checkout", branch])
            .map(|report| switched(&report))
            .map_err(sentence)
    }

    /// The remote branches' short names (`origin/main`), for the branch
    /// menu's "Remote Branches" rows.
    pub fn remote_branches(&self) -> Vec<String> {
        git(&self.root, &["branch", "-r", "--format=%(refname:short)"])
            .map(|out| {
                String::from_utf8_lossy(&out)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
