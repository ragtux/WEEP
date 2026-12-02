//! Local history: the snapshots `local-history/make-snapshot` takes, kept
//! free of gpui so the store can be tested on its own.
//!
//! Fleet keeps its local history as commits on a shadow branch made with the
//! `git` binary, one commit per snapshot holding the whole workspace's tree,
//! the open documents' unsaved text written as objects (the class names of
//! `fleet.plugins.localHistory.frontend`: `GitLocalHistory`,
//! `ensureShadowBranchExists`, `GitTreeNode.patchTree`, `writeObject`, and a
//! snapshot's result `Success | NoUnsavedChanges | Conflict`;
//! `docs/fleet-probe.md`, "Local history and banners"). So a snapshot here is
//! of the workspace too, and taking one when nothing changed since the last
//! makes none. The store is WEEP's own, under WEEP's config folder rather
//! than in the user's repository, and needs no git:
//!
//! ```text
//! <config>/local-history/workspaces/<root, flattened>/
//!     index.json                 { root, snapshots: [Snapshot, oldest first] }
//!     <id>/tree.json             [Entry]: every file the snapshot holds
//!     <id>/files/<relative path> the bytes this snapshot was the first to see
//! ```
//!
//! A snapshot's tree names, per file, the snapshot whose folder holds its
//! bytes (`holder`), so an unchanged file is stored once however many
//! snapshots hold it; deleting a snapshot hands its bytes on to the next one
//! that uses them. A file whose size and modification time match the last
//! snapshot's is not read again.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

const INDEX: &str = "index.json";
const TREE: &str = "tree.json";
const FILES: &str = "files";

/// How many snapshots a workspace keeps before the oldest go (WEEP's own
/// estimate: Fleet has no local-history setting, `docs/fleet-probe.md`).
pub const KEEP: usize = 100;

/// The most files a snapshot takes: a workspace with more outside
/// `.gitignore` and `files.exclude` is refused rather than copied (WEEP's
/// own estimate).
pub const MAX_FILES: usize = 20_000;

/// One snapshot as the Snapshots tool lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Milliseconds since the epoch when it was taken, unique in its store.
    pub id: String,
    /// Unix seconds.
    pub time: i64,
    /// The local zone's offset east of UTC, in seconds, when it was taken.
    pub offset: i32,
    /// Why WEEP took it on its own ("Before restore"); None for one the
    /// user asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Files added or changed since the snapshot before (relative, `/`).
    pub changed: Vec<String>,
    /// Files gone since the snapshot before.
    #[serde(default)]
    pub removed: Vec<String>,
    /// How many files it holds.
    pub files: usize,
}

/// One file of a snapshot's tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Relative to the workspace root, with `/`.
    pub path: String,
    /// The snapshot whose `files/` folder holds the bytes.
    pub holder: String,
    pub size: u64,
    /// Nanoseconds since the epoch when read from disk; 0 when the bytes
    /// were an open document's (so the next snapshot reads the file again).
    pub mtime: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    root: String,
    /// Oldest first.
    snapshots: Vec<Snapshot>,
}

/// What [`Store::make`] takes besides the open documents.
#[derive(Clone, Debug)]
pub struct Options<'a> {
    /// `files.exclude`, as the Files tool and Goto apply it.
    pub exclude: &'a [String],
    /// Files larger than this are left out (`localBigFileMinimumThreshold`).
    pub max_bytes: u64,
    pub label: Option<String>,
    /// Unix seconds.
    pub now: i64,
    pub offset: i32,
    /// Snapshots kept after this one is added (see [`KEEP`]).
    pub keep: usize,
}

/// [`Store::make`]'s answer: Fleet's `Success` and `NoUnsavedChanges`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    Snapshot(Snapshot),
    NoChanges,
}

/// A file whose snapshot bytes are not what the workspace has now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// Relative, with `/`.
    pub path: String,
    /// The snapshot's bytes.
    pub old: Vec<u8>,
    /// The workspace's (an open document's text, else the disk's); None
    /// when the file is gone.
    pub now: Option<Vec<u8>>,
}

/// One workspace's snapshots.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
    root: PathBuf,
}

/// The root's path as one folder name: every char but letters, digits, `.`
/// and `-` turned into `_` (the form `make-snapshot` used before M10).
pub fn flatten(path: &Path) -> String {
    path.display()
        .to_string()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl Store {
    /// The store of the workspace at `root` under `history` (WEEP's
    /// `local-history/` folder). Two roots that flatten alike get folders
    /// `name`, `name-2`, ... told apart by the root each index records.
    pub fn open(history: &Path, root: &Path) -> Store {
        let base = flatten(root);
        let parent = history.join("workspaces");
        let wanted = root.display().to_string();
        let mut n = 1;
        loop {
            let name = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            let dir = parent.join(&name);
            let taken = std::fs::read_to_string(dir.join(INDEX))
                .ok()
                .and_then(|s| serde_json::from_str::<Index>(&s).ok())
                .is_some_and(|i| i.root != wanted);
            if !taken || n >= 1000 {
                return Store {
                    dir,
                    root: root.to_path_buf(),
                };
            }
            n += 1;
        }
    }

    /// The store's folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn read_index(&self) -> Result<Index> {
        match std::fs::read_to_string(self.dir.join(INDEX)) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("{}", self.dir.join(INDEX).display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Index {
                root: self.root.display().to_string(),
                snapshots: Vec::new(),
            }),
            Err(e) => Err(e.into()),
        }
    }

    fn write_index(&self, index: &Index) -> Result<()> {
        write_atomic(
            &self.dir.join(INDEX),
            serde_json::to_string_pretty(index)?.as_bytes(),
        )
    }

    fn write_tree(&self, id: &str, tree: &[Entry]) -> Result<()> {
        write_atomic(
            &self.dir.join(id).join(TREE),
            serde_json::to_string(tree)?.as_bytes(),
        )
    }

    /// Every snapshot, newest first.
    pub fn list(&self) -> Result<Vec<Snapshot>> {
        let mut snapshots = self.read_index()?.snapshots;
        snapshots.reverse();
        Ok(snapshots)
    }

    /// The files snapshot `id` holds, sorted by path.
    pub fn tree(&self, id: &str) -> Result<Vec<Entry>> {
        let path = self.dir.join(id).join(TREE);
        let text = std::fs::read_to_string(&path).with_context(|| format!("{}", path.display()))?;
        Ok(serde_json::from_str(&text)?)
    }

    fn blob(&self, holder: &str, rel: &str) -> PathBuf {
        let mut p = self.dir.join(holder).join(FILES);
        for part in rel.split('/') {
            p.push(part);
        }
        p
    }

    /// The bytes of one file of a snapshot.
    pub fn read(&self, entry: &Entry) -> Result<Vec<u8>> {
        let path = self.blob(&entry.holder, &entry.path);
        std::fs::read(&path).with_context(|| format!("{}", path.display()))
    }

    /// The absolute path of a relative one in the workspace.
    pub fn absolute(&self, rel: &str) -> PathBuf {
        let mut p = self.root.clone();
        for part in rel.split('/') {
            p.push(part);
        }
        p
    }

    /// Takes a snapshot of the workspace: every file the walk finds
    /// (`.gitignore` and `exclude` apply, `.git` never), with the open
    /// documents' text (`documents`, by absolute path) in place of the
    /// disk's. Nothing changed since the last snapshot makes none.
    pub fn make(&self, documents: &HashMap<PathBuf, String>, opts: &Options) -> Result<Made> {
        let mut index = self.read_index()?;
        index.root = self.root.display().to_string();
        let previous: HashMap<String, Entry> = match index.snapshots.last() {
            Some(last) => self
                .tree(&last.id)
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.path.clone(), e))
                .collect(),
            None => HashMap::new(),
        };
        let id = next_id(opts.now, index.snapshots.last().map(|s| s.id.as_str()));
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        let mut seen = BTreeSet::new();
        for entry in walk(&self.root, opts.exclude).flatten() {
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(&self.root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            seen.insert(rel.clone());
            files.push((rel, entry.path().to_path_buf()));
            if files.len() > MAX_FILES {
                anyhow::bail!(
                    "{} holds more than {MAX_FILES} files outside .gitignore and files.exclude",
                    self.root.display()
                );
            }
        }
        // An open document whose file is not on disk (yet, or any more).
        for path in documents.keys() {
            if let Ok(rel) = path.strip_prefix(&self.root) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if !path.exists() && seen.insert(rel.clone()) {
                    files.push((rel, path.clone()));
                }
            }
        }
        files.sort();
        let mut tree = Vec::with_capacity(files.len());
        let mut changed = Vec::new();
        for (rel, path) in files {
            let document = documents.get(&path);
            let (size, mtime) = match (document, std::fs::metadata(&path)) {
                (Some(text), _) => (text.len() as u64, 0),
                (None, Ok(meta)) => (meta.len(), mtime_ns(&meta)),
                (None, Err(_)) => continue,
            };
            if size > opts.max_bytes {
                continue;
            }
            let before = previous.get(&rel);
            if let Some(prev) = before {
                if document.is_none() && mtime != 0 && prev.mtime == mtime && prev.size == size {
                    tree.push(prev.clone());
                    continue;
                }
            }
            let bytes = match document {
                Some(text) => text.as_bytes().to_vec(),
                None => match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(_) => continue,
                },
            };
            if let Some(prev) = before {
                if prev.size == bytes.len() as u64 && self.read(prev).is_ok_and(|b| b == bytes) {
                    tree.push(Entry {
                        size: bytes.len() as u64,
                        mtime,
                        ..prev.clone()
                    });
                    continue;
                }
            }
            let blob = self.blob(&id, &rel);
            if let Some(parent) = blob.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&blob, &bytes).with_context(|| format!("{}", blob.display()))?;
            changed.push(rel.clone());
            tree.push(Entry {
                path: rel,
                holder: id.clone(),
                size: bytes.len() as u64,
                mtime,
            });
        }
        let kept: BTreeSet<&str> = tree.iter().map(|e| e.path.as_str()).collect();
        let mut removed: Vec<String> = previous
            .keys()
            .filter(|p| !kept.contains(p.as_str()))
            .cloned()
            .collect();
        removed.sort();
        if !index.snapshots.is_empty() && changed.is_empty() && removed.is_empty() {
            let _ = std::fs::remove_dir_all(self.dir.join(&id));
            return Ok(Made::NoChanges);
        }
        std::fs::create_dir_all(self.dir.join(&id))?;
        self.write_tree(&id, &tree)?;
        let snapshot = Snapshot {
            id,
            time: opts.now,
            offset: opts.offset,
            label: opts.label.clone(),
            changed,
            removed,
            files: tree.len(),
        };
        index.snapshots.push(snapshot.clone());
        self.write_index(&index)?;
        self.prune(opts.keep)?;
        Ok(Made::Snapshot(snapshot))
    }

    /// The files of snapshot `id` whose bytes differ from the workspace's
    /// now; `current` gives the workspace's bytes for an absolute path
    /// (None: the file is gone). Files added since are not listed: a
    /// restore leaves them.
    pub fn differences(
        &self,
        id: &str,
        current: impl Fn(&Path) -> Option<Vec<u8>>,
    ) -> Result<Vec<Difference>> {
        let mut out = Vec::new();
        for entry in self.tree(id)? {
            let now = current(&self.absolute(&entry.path));
            if now.as_ref().is_some_and(|b| b.len() as u64 != entry.size) || now.is_none() {
                out.push(Difference {
                    old: self.read(&entry)?,
                    path: entry.path,
                    now,
                });
                continue;
            }
            let old = self.read(&entry)?;
            if now.as_deref() != Some(old.as_slice()) {
                out.push(Difference {
                    path: entry.path,
                    old,
                    now,
                });
            }
        }
        Ok(out)
    }

    /// Deletes snapshot `id`. The bytes it holds that newer snapshots still
    /// use move to the first of those, and the next snapshot's changed
    /// files are counted again against the one before it.
    pub fn delete(&self, id: &str) -> Result<()> {
        let mut index = self.read_index()?;
        let Some(at) = index.snapshots.iter().position(|s| s.id == id) else {
            return Ok(());
        };
        let mut moved: HashMap<String, String> = HashMap::new();
        for later in at + 1..index.snapshots.len() {
            let later_id = index.snapshots[later].id.clone();
            let Ok(mut tree) = self.tree(&later_id) else {
                continue;
            };
            let mut dirty = false;
            for entry in tree.iter_mut().filter(|e| e.holder == id) {
                let to = moved
                    .entry(entry.path.clone())
                    .or_insert_with(|| later_id.clone())
                    .clone();
                if to == later_id {
                    let from = self.blob(id, &entry.path);
                    let dest = self.blob(&later_id, &entry.path);
                    if let Some(parent) = dest.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    if std::fs::rename(&from, &dest).is_err() {
                        std::fs::copy(&from, &dest)?;
                    }
                }
                entry.holder = to;
                dirty = true;
            }
            if dirty {
                self.write_tree(&later_id, &tree)?;
            }
        }
        // The next snapshot's change list, against its new predecessor.
        if at + 1 < index.snapshots.len() {
            let next_tree = self.tree(&index.snapshots[at + 1].id).unwrap_or_default();
            let before: HashMap<String, String> = if at > 0 {
                self.tree(&index.snapshots[at - 1].id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|e| (e.path, e.holder))
                    .collect()
            } else {
                HashMap::new()
            };
            let (changed, removed) = changes(&before, &next_tree);
            let next = &mut index.snapshots[at + 1];
            next.changed = changed;
            next.removed = removed;
        }
        index.snapshots.remove(at);
        self.write_index(&index)?;
        let dir = self.dir.join(id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).with_context(|| format!("{}", dir.display()))?;
        }
        Ok(())
    }

    /// Deletes the oldest snapshots past `keep`; how many went.
    pub fn prune(&self, keep: usize) -> Result<usize> {
        let ids: Vec<String> = self
            .read_index()?
            .snapshots
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let extra = ids.len().saturating_sub(keep);
        for id in &ids[..extra] {
            self.delete(id)?;
        }
        Ok(extra)
    }
}

/// The changed and removed files of `tree` against `before` (path to
/// holder): a path held elsewhere, or new, has changed.
fn changes(before: &HashMap<String, String>, tree: &[Entry]) -> (Vec<String>, Vec<String>) {
    let changed: Vec<String> = tree
        .iter()
        .filter(|e| before.get(&e.path) != Some(&e.holder))
        .map(|e| e.path.clone())
        .collect();
    let now: BTreeSet<&str> = tree.iter().map(|e| e.path.as_str()).collect();
    let mut removed: Vec<String> = before
        .keys()
        .filter(|p| !now.contains(p.as_str()))
        .cloned()
        .collect();
    removed.sort();
    (changed, removed)
}

/// The workspace's files as Goto and the Files tool see them
/// (`weep_search::files::walk`: `.gitignore`, `files.exclude`, never
/// `.git`), with `.gitignore` honoured outside a git repository too, as
/// Fleet's git-made snapshots would: a cargo project that is not (yet) a
/// repository keeps its `target/` out.
fn walk(root: &Path, exclude: &[String]) -> ignore::Walk {
    let exclude: Vec<String> = exclude.to_vec();
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            let name = entry.file_name().to_string_lossy();
            name != ".git" && !weep_search::files::excluded_by(&exclude, &name)
        })
        .build()
}

/// A new snapshot's id: the time in ms, past the last id.
fn next_id(now: i64, last: Option<&str>) -> String {
    let ms = now.saturating_mul(1000).max(0) as u64;
    let after = last
        .and_then(|l| l.parse::<u64>().ok())
        .map_or(0, |l| l + 1);
    format!("{:013}", ms.max(after))
}

fn mtime_ns(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
        .max(1)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).with_context(|| format!("{}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("{}", path.display()))?;
    Ok(())
}

/// The local zone's offset east of UTC at `time` (unix seconds).
pub fn local_offset(time: i64) -> i32 {
    use chrono::{Local, Offset, TimeZone};
    Local
        .timestamp_opt(time, 0)
        .single()
        .map_or(0, |t| t.offset().fix().local_minus_utc())
}

/// A snapshot's time as Fleet prints a commit's: `18:00 Dec 31, 2025`
/// (`weep_git::format_iso`, the History tool's rows).
pub fn format_time(time: i64, offset: i32) -> String {
    let Some(zone) = chrono::FixedOffset::east_opt(offset) else {
        return String::new();
    };
    match chrono::DateTime::from_timestamp(time, 0) {
        Some(t) => weep_git::format_iso(
            &t.with_timezone(&zone)
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string(),
        ),
        None => String::new(),
    }
}

/// A snapshot's first line: the names of the files it changed, two of them
/// and how many more (an estimate of Fleet's file plaques, which no shot
/// shows), or its label when WEEP took it on its own.
pub fn summary(s: &Snapshot) -> String {
    let names: Vec<&str> = s
        .changed
        .iter()
        .chain(&s.removed)
        .map(|p| p.rsplit('/').next().unwrap_or(p))
        .collect();
    let files = match names.len() {
        0 => "No changes".to_string(),
        1 | 2 => names.join(", "),
        n => format!("{}, {} +{}", names[0], names[1], n - 2),
    };
    match &s.label {
        Some(label) => format!("{label}: {files}"),
        None => files,
    }
}

/// The one replacement that turns `now` into `then`, in chars: the common
/// head and tail kept, so a restore through an open document is one small
/// undo step and the carets outside it stay. None when they are equal.
pub fn minimal_edit(now: &str, then: &str) -> Option<(std::ops::Range<usize>, String)> {
    if now == then {
        return None;
    }
    let a: Vec<char> = now.chars().collect();
    let b: Vec<char> = then.chars().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    Some((
        head..a.len() - tail,
        b[head..b.len() - tail].iter().collect(),
    ))
}

/// The edit that restores a snapshot's bytes into an open document whose
/// text is `now`. An open document holds LF endings whatever its file uses
/// (it writes its own endings back on save), so the snapshot's CRLF pairs
/// become LF first; a lone CR stays, as the document keeps one when it opens
/// a file. Bytes that are not UTF-8 are read lossily. None when nothing
/// differs.
pub fn restore_edit(now: &str, snapshot: &[u8]) -> Option<(std::ops::Range<usize>, String)> {
    let then = String::from_utf8_lossy(snapshot);
    let then = if then.contains("\r\n") {
        then.replace("\r\n", "\n")
    } else {
        then.into_owned()
    };
    minimal_edit(now, &then)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(now: i64) -> Options<'static> {
        Options {
            exclude: &[],
            max_bytes: 20 * 1024 * 1024,
            label: None,
            now,
            offset: 0,
            keep: KEEP,
        }
    }

    fn setup() -> (tempfile::TempDir, PathBuf, Store) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("ws");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\n").unwrap();
        let store = Store::open(&tmp.path().join("history"), &root);
        (tmp, root, store)
    }

    fn snap(store: &Store, now: i64, docs: &HashMap<PathBuf, String>) -> Snapshot {
        match store.make(docs, &opts(now)).unwrap() {
            Made::Snapshot(s) => s,
            Made::NoChanges => panic!("no snapshot"),
        }
    }

    fn bump_mtime(path: &Path) {
        // A rewrite within the same tick keeps its mtime on some file systems.
        let f = std::fs::File::options().write(true).open(path).unwrap();
        let t = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        f.set_modified(t).unwrap();
    }

    #[test]
    fn first_snapshot_holds_the_workspace() {
        let (_t, _root, store) = setup();
        let s = snap(&store, 100, &HashMap::new());
        assert_eq!(s.files, 2);
        assert_eq!(s.changed, vec!["Cargo.toml", "src/main.rs"]);
        let tree = store.tree(&s.id).unwrap();
        assert_eq!(tree.len(), 2);
        assert_eq!(store.read(&tree[1]).unwrap(), b"fn main() {}\n");
        assert_eq!(store.list().unwrap(), vec![s]);
    }

    #[test]
    fn nothing_changed_makes_none() {
        let (_t, _root, store) = setup();
        snap(&store, 100, &HashMap::new());
        assert_eq!(
            store.make(&HashMap::new(), &opts(101)).unwrap(),
            Made::NoChanges
        );
        assert_eq!(store.list().unwrap().len(), 1);
    }

    #[test]
    fn unchanged_files_are_stored_once() {
        let (_t, root, store) = setup();
        let first = snap(&store, 100, &HashMap::new());
        std::fs::write(root.join("src/main.rs"), "fn main() { run() }\n").unwrap();
        bump_mtime(&root.join("src/main.rs"));
        let second = snap(&store, 200, &HashMap::new());
        assert_eq!(second.changed, vec!["src/main.rs"]);
        let tree = store.tree(&second.id).unwrap();
        assert_eq!(tree[0].holder, first.id, "Cargo.toml stays with the first");
        assert_eq!(tree[1].holder, second.id);
        assert!(!store.blob(&second.id, "Cargo.toml").exists());
    }

    #[test]
    fn a_touched_but_equal_file_is_not_a_change() {
        let (_t, root, store) = setup();
        snap(&store, 100, &HashMap::new());
        bump_mtime(&root.join("Cargo.toml"));
        assert_eq!(
            store.make(&HashMap::new(), &opts(101)).unwrap(),
            Made::NoChanges
        );
    }

    #[test]
    fn open_documents_win_over_the_disk() {
        let (_t, root, store) = setup();
        snap(&store, 100, &HashMap::new());
        let mut docs = HashMap::new();
        docs.insert(root.join("src/main.rs"), "unsaved\n".to_string());
        docs.insert(root.join("src/new.rs"), "never saved\n".to_string());
        let s = snap(&store, 200, &docs);
        assert_eq!(s.changed, vec!["src/main.rs", "src/new.rs"]);
        let tree = store.tree(&s.id).unwrap();
        let main = tree.iter().find(|e| e.path == "src/main.rs").unwrap();
        assert_eq!(main.mtime, 0);
        assert_eq!(store.read(main).unwrap(), b"unsaved\n");
    }

    #[test]
    fn removed_files_are_counted() {
        let (_t, root, store) = setup();
        snap(&store, 100, &HashMap::new());
        std::fs::remove_file(root.join("Cargo.toml")).unwrap();
        let s = snap(&store, 200, &HashMap::new());
        assert!(s.changed.is_empty());
        assert_eq!(s.removed, vec!["Cargo.toml"]);
        assert_eq!(s.files, 1);
        assert_eq!(summary(&s), "Cargo.toml");
    }

    #[test]
    fn gitignored_and_big_files_are_left_out() {
        let (_t, root, store) = setup();
        std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("target/out"), "x").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref").unwrap();
        std::fs::write(root.join("big.bin"), vec![0u8; 64]).unwrap();
        let mut o = opts(100);
        o.max_bytes = 32;
        let Made::Snapshot(s) = store.make(&HashMap::new(), &o).unwrap() else {
            panic!()
        };
        assert_eq!(s.changed, vec![".gitignore", "Cargo.toml", "src/main.rs"]);
    }

    #[test]
    fn gitignore_holds_outside_a_repository() {
        let (_t, root, store) = setup();
        std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::write(root.join("target/debug/fixture"), "elf").unwrap();
        let s = snap(&store, 100, &HashMap::new());
        assert_eq!(s.changed, vec![".gitignore", "Cargo.toml", "src/main.rs"]);
    }

    #[test]
    fn differences_against_now() {
        let (_t, root, store) = setup();
        let s = snap(&store, 100, &HashMap::new());
        std::fs::write(root.join("src/main.rs"), "changed\n").unwrap();
        std::fs::remove_file(root.join("Cargo.toml")).unwrap();
        let diffs = store.differences(&s.id, |p| std::fs::read(p).ok()).unwrap();
        assert_eq!(diffs.len(), 2);
        assert_eq!(diffs[0].path, "Cargo.toml");
        assert_eq!(diffs[0].now, None);
        assert_eq!(diffs[1].old, b"fn main() {}\n");
        assert_eq!(diffs[1].now.as_deref(), Some(&b"changed\n"[..]));
        // Same length, other bytes.
        std::fs::write(root.join("src/main.rs"), "fn main() {}\r").unwrap();
        let diffs = store.differences(&s.id, |p| std::fs::read(p).ok()).unwrap();
        assert!(diffs.iter().any(|d| d.path == "src/main.rs"));
    }

    #[test]
    fn deleting_hands_bytes_on() {
        let (_t, root, store) = setup();
        let a = snap(&store, 100, &HashMap::new());
        std::fs::write(root.join("src/main.rs"), "two\n").unwrap();
        bump_mtime(&root.join("src/main.rs"));
        let b = snap(&store, 200, &HashMap::new());
        std::fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
        bump_mtime(&root.join("Cargo.toml"));
        let c = snap(&store, 300, &HashMap::new());
        // b and c read Cargo.toml (b only) and main.rs's first text (none) from a.
        store.delete(&a.id).unwrap();
        assert!(!store.dir().join(&a.id).exists());
        let tb = store.tree(&b.id).unwrap();
        let cargo = tb.iter().find(|e| e.path == "Cargo.toml").unwrap();
        assert_eq!(cargo.holder, b.id);
        assert_eq!(store.read(cargo).unwrap(), b"[package]\n");
        let tc = store.tree(&c.id).unwrap();
        let main = tc.iter().find(|e| e.path == "src/main.rs").unwrap();
        assert_eq!(main.holder, b.id);
        assert_eq!(store.read(main).unwrap(), b"two\n");
        let list = store.list().unwrap();
        assert_eq!(list.len(), 2);
        // b is the oldest now: everything it holds counts as changed.
        assert_eq!(list[1].changed, vec!["Cargo.toml", "src/main.rs"]);
        assert_eq!(list[0].changed, vec!["Cargo.toml"]);
    }

    #[test]
    fn deleting_the_middle_recounts_the_next() {
        let (_t, root, store) = setup();
        snap(&store, 100, &HashMap::new());
        std::fs::write(root.join("src/main.rs"), "two\n").unwrap();
        bump_mtime(&root.join("src/main.rs"));
        let b = snap(&store, 200, &HashMap::new());
        std::fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
        bump_mtime(&root.join("Cargo.toml"));
        let c = snap(&store, 300, &HashMap::new());
        store.delete(&b.id).unwrap();
        let list = store.list().unwrap();
        assert_eq!(list[0].id, c.id);
        assert_eq!(list[0].changed, vec!["Cargo.toml", "src/main.rs"]);
        let main = store
            .tree(&c.id)
            .unwrap()
            .into_iter()
            .find(|e| e.path == "src/main.rs")
            .unwrap();
        assert_eq!(store.read(&main).unwrap(), b"two\n");
    }

    #[test]
    fn pruning_keeps_the_newest() {
        let (_t, root, store) = setup();
        for i in 0..5 {
            std::fs::write(root.join("src/main.rs"), format!("v{i}\n")).unwrap();
            bump_mtime(&root.join("src/main.rs"));
            let mut o = opts(100 + i);
            o.keep = 3;
            store.make(&HashMap::new(), &o).unwrap();
        }
        let list = store.list().unwrap();
        assert_eq!(list.len(), 3);
        let oldest = store.tree(&list[2].id).unwrap();
        let cargo = oldest.iter().find(|e| e.path == "Cargo.toml").unwrap();
        assert_eq!(store.read(cargo).unwrap(), b"[package]\n");
        let main = oldest.iter().find(|e| e.path == "src/main.rs").unwrap();
        assert_eq!(store.read(main).unwrap(), b"v2\n");
    }

    #[test]
    fn ids_are_unique_and_ordered() {
        assert_eq!(next_id(1, None), "0000000001000");
        assert_eq!(next_id(1, Some("0000000001000")), "0000000001001");
        assert_eq!(next_id(5, Some("0000000001000")), "0000000005000");
    }

    #[test]
    fn roots_that_flatten_alike_get_their_own_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let history = tmp.path().join("history");
        let a = tmp.path().join("a_b");
        let b = tmp.path().join("a").join("b");
        for r in [&a, &b] {
            std::fs::create_dir_all(r).unwrap();
            std::fs::write(r.join("f"), "x").unwrap();
        }
        let sa = Store::open(&history, &a);
        snap(&sa, 1, &HashMap::new());
        let sb = Store::open(&history, &b);
        assert_ne!(sa.dir(), sb.dir());
        snap(&sb, 1, &HashMap::new());
        assert_eq!(Store::open(&history, &b).dir(), sb.dir());
        assert_eq!(Store::open(&history, &a).dir(), sa.dir());
    }

    #[test]
    fn times_print_as_fleet_dates() {
        // 2025-12-31T17:00:00Z.
        assert_eq!(format_time(1_767_200_400, 3600), "18:00 Dec 31, 2025");
        assert_eq!(format_time(1_767_200_400, 0), "17:00 Dec 31, 2025");
        assert_eq!(format_time(1_767_200_400, 9 * 3600), "02:00 Jan 1, 2026");
    }

    #[test]
    fn minimal_edits() {
        assert_eq!(minimal_edit("abc", "abc"), None);
        assert_eq!(
            minimal_edit("fn a() {}", "fn b() {}"),
            Some((3..4, "b".into()))
        );
        assert_eq!(minimal_edit("aaa", "aaaa"), Some((3..3, "a".into())));
        assert_eq!(minimal_edit("aaaa", "aa"), Some((2..4, String::new())));
        assert_eq!(minimal_edit("", "x"), Some((0..0, "x".into())));
        assert_eq!(minimal_edit("é1ü", "é2ü"), Some((1..2, "2".into())));
    }

    /// `restore_edit` applied as the workspace applies it: to the open
    /// document's buffer, which is then saved with its own endings.
    fn restored(file: &str, snapshot: &str) -> (String, String) {
        let mut editor = weep_text::TextEditor::new(file);
        if let Some((range, text)) = restore_edit(&editor.text(), snapshot.as_bytes()) {
            editor.replace_range(range, &text);
        }
        (editor.buffer.text(), editor.buffer.text_for_file())
    }

    #[test]
    fn restore_edits_follow_the_documents_endings() {
        // A CRLF snapshot into an LF document: the document stays LF.
        assert_eq!(
            restored("a\nB\nc\n", "a\r\nb\r\nc\r\n"),
            ("a\nb\nc\n".into(), "a\nb\nc\n".into())
        );
        // Only the line that differs is replaced, not every ending.
        assert_eq!(
            restore_edit("a\nB\nc\n", b"a\r\nb\r\nc\r\n"),
            Some((2..3, "b".into()))
        );
        // An LF snapshot into a CRLF document: saved as CRLF.
        assert_eq!(
            restored("a\r\nB\r\nc\r\n", "a\nb\nc\n"),
            ("a\nb\nc\n".into(), "a\r\nb\r\nc\r\n".into())
        );
        // A CRLF snapshot equal to a CRLF document but for endings: nothing.
        assert_eq!(restore_edit("a\nb\n", b"a\r\nb\r\n"), None);
        // A lone CR stays as it is in the snapshot.
        assert_eq!(restore_edit("a\nb", b"a\rb"), Some((1..2, "\r".into())));
        assert_eq!(
            restored("x\n", "a\rb\r\nc"),
            ("a\rb\nc".into(), "a\rb\nc".into())
        );
        // No final newline in the snapshot: none in the document either.
        assert_eq!(
            restored("a\r\nb\r\n", "a\r\nb"),
            ("a\nb".into(), "a\r\nb".into())
        );
        assert_eq!(restore_edit("a\nb\n", b"a\nb"), Some((3..4, String::new())));
        // Bytes that are not UTF-8 read lossily.
        assert_eq!(restore_edit("a", b"a\xff"), Some((1..1, "\u{FFFD}".into())));
    }

    #[test]
    fn summaries() {
        let mut s = Snapshot {
            id: "1".into(),
            time: 0,
            offset: 0,
            label: None,
            changed: vec!["src/a.rs".into()],
            removed: vec![],
            files: 1,
        };
        assert_eq!(summary(&s), "a.rs");
        s.changed.push("b.rs".into());
        s.changed.push("src/c.rs".into());
        s.removed.push("d.rs".into());
        assert_eq!(summary(&s), "a.rs, b.rs +2");
        s.label = Some("Before restore".into());
        assert_eq!(summary(&s), "Before restore: a.rs, b.rs +2");
        s.changed.clear();
        s.removed.clear();
        assert_eq!(summary(&s), "Before restore: No changes");
    }
}
