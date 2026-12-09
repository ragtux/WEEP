//! Files created, deleted or renamed by another program while WEEP runs:
//! the folders the file index walked and the Files tool shows are looked at
//! again on the workspace's disk poll, and a folder whose list of names
//! changed tells the tree and the index to read the disk again.
//!
//! A folder's modification time changes when an entry in it is created,
//! deleted or renamed, and not when a file's content is written, so a look
//! costs one `stat` per folder; only a folder whose time moved is listed
//! again, and its names decide (a save through a temporary file and a
//! rename leaves the names as they were). A time read within [`SETTLE`] of
//! itself may not have moved yet for an entry made in the same tick of the
//! file system's clock (two seconds on FAT), so such a folder is listed
//! again until its time is older than that.
//!
//! The order matters: a stamp reads the time before the names, so an entry
//! made between the two is in the names and, at worst, makes one look list
//! the folder again; an entry made after both moves the time.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long after a folder's modification time its listing is trusted to
/// carry every entry made in that tick of the file system's clock.
pub const SETTLE: Duration = Duration::from_secs(2);

/// The file that marks a folder as a cache (the Cache Directory Tagging
/// specification; cargo's `target/` has one): such a folder and what is
/// below it are not watched, as a build writing into it would otherwise
/// have the workspace read again on every look.
pub const CACHE_TAG: &str = "CACHEDIR.TAG";

/// What a folder looked like: its modification time, and its entries'
/// names as an order-free hash and a count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirStamp {
    mtime: Option<SystemTime>,
    names: u64,
    count: usize,
    /// When the stamp was taken, for [`SETTLE`].
    taken: SystemTime,
}

impl DirStamp {
    /// A stamp of `names` under the time `mtime`, taken at `taken`.
    pub fn of<'a>(
        mtime: Option<SystemTime>,
        names: impl IntoIterator<Item = &'a OsStr>,
        taken: SystemTime,
    ) -> DirStamp {
        let mut sum = 0u64;
        let mut count = 0;
        for name in names {
            let mut h = DefaultHasher::new();
            name.hash(&mut h);
            sum = sum.wrapping_add(h.finish());
            count += 1;
        }
        DirStamp {
            mtime,
            names: sum,
            count,
            taken,
        }
    }

    /// `dir` read now: its time first, then its names. None when it cannot
    /// be listed (gone, or no longer a folder).
    pub fn read(dir: &Path) -> Option<DirStamp> {
        Self::read_tagged(dir).map(|(stamp, _)| stamp)
    }

    /// [`read`](Self::read), and whether the folder holds a [`CACHE_TAG`].
    pub fn read_tagged(dir: &Path) -> Option<(DirStamp, bool)> {
        let taken = SystemTime::now();
        let mtime = modified(dir);
        let read = std::fs::read_dir(dir).ok()?;
        let names: Vec<_> = read.flatten().map(|e| e.file_name()).collect();
        let cache = names.iter().any(|n| n == CACHE_TAG);
        let stamp = DirStamp::of(mtime, names.iter().map(|n| n.as_os_str()), taken);
        Some((stamp, cache))
    }

    /// Whether the names are the same as `other`'s.
    pub fn same_names(&self, other: &DirStamp) -> bool {
        self.names == other.names && self.count == other.count
    }

    /// Whether the time can be trusted to move on the folder's next change:
    /// it was older than [`SETTLE`] when the stamp was taken (a time from
    /// the future, a clock ahead on a network share, is not).
    fn settled(&self) -> bool {
        match self.mtime {
            Some(m) => self.taken.duration_since(m).is_ok_and(|d| d >= SETTLE),
            None => true,
        }
    }
}

fn modified(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).and_then(|m| m.modified()).ok()
}

/// What a look at one folder found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Its time has not moved since a settled stamp: not listed again.
    Same,
    /// Listed again, the same names: the stamp is replaced, nothing to do.
    Restamped(DirStamp),
    /// Its names changed, or it is gone.
    Changed(Option<DirStamp>),
}

/// The look at a folder stamped `old` whose time is now `mtime` (outer
/// None: gone), `list` reading it again when that is needed.
pub fn look(
    old: &DirStamp,
    mtime: Option<Option<SystemTime>>,
    list: impl FnOnce() -> Option<DirStamp>,
) -> Look {
    let Some(mtime) = mtime else {
        return Look::Changed(None);
    };
    if mtime == old.mtime && old.settled() {
        return Look::Same;
    }
    match list() {
        Some(new) if new.same_names(old) => Look::Restamped(new),
        new => Look::Changed(new),
    }
}

/// The folders watched, each with its last stamp.
#[derive(Clone, Debug, Default)]
pub struct Stamps {
    dirs: HashMap<PathBuf, DirStamp>,
}

impl Stamps {
    pub fn insert(&mut self, dir: PathBuf, stamp: DirStamp) {
        self.dirs.insert(dir, stamp);
    }

    pub fn len(&self) -> usize {
        self.dirs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    pub fn clear(&mut self) {
        self.dirs.clear();
    }

    pub fn extend(&mut self, stamps: impl IntoIterator<Item = (PathBuf, DirStamp)>) {
        self.dirs.extend(stamps);
    }

    /// The folders watched become `current`'s (the tree's open folders, a
    /// new walk's), each keeping whichever stamp was taken last: the one a
    /// look already moved on, or the one read again since.
    pub fn follow(&mut self, current: impl IntoIterator<Item = (PathBuf, DirStamp)>) {
        let mut next = HashMap::new();
        for (dir, stamp) in current {
            let stamp = match self.dirs.remove(&dir) {
                Some(seen) if seen.taken > stamp.taken => seen,
                _ => stamp,
            };
            next.insert(dir, stamp);
        }
        self.dirs = next;
    }

    /// Looks at every folder on the disk (a `stat` each, a listing only
    /// where the time moved) and gives the folders whose names changed or
    /// that are gone, sorted; the stamps follow what was found, so a
    /// change is reported once.
    pub fn check(&mut self) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        self.dirs.retain(|dir, stamp| {
            let mtime = match std::fs::metadata(dir) {
                Ok(m) if m.is_dir() => Some(m.modified().ok()),
                _ => None,
            };
            match look(stamp, mtime, || DirStamp::read(dir)) {
                Look::Same => true,
                Look::Restamped(new) => {
                    *stamp = new;
                    true
                }
                Look::Changed(new) => {
                    changed.push(dir.clone());
                    match new {
                        Some(new) => {
                            *stamp = new;
                            true
                        }
                        None => false,
                    }
                }
            }
        });
        changed.sort();
        changed
    }
}

impl IntoIterator for Stamps {
    type Item = (PathBuf, DirStamp);
    type IntoIter = std::collections::hash_map::IntoIter<PathBuf, DirStamp>;

    fn into_iter(self) -> Self::IntoIter {
        self.dirs.into_iter()
    }
}

/// How long the poll waits before the next look, given what the last one
/// took (the look, and the walk or the tree's reload it led to): at least a
/// second, and never more than a tenth of the time spent, so a workspace of
/// many folders on a slow disk, or one a build keeps writing into, is not
/// kept busy.
pub fn next_look(took: Duration) -> Duration {
    (took * 10).max(Duration::from_secs(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn stamp(mtime: u64, names: &[&str], taken: u64) -> DirStamp {
        DirStamp::of(
            Some(at(mtime)),
            names.iter().map(|n| OsStr::new(*n)),
            at(taken),
        )
    }

    #[test]
    fn the_names_hash_ignores_order_and_counts_them() {
        let a = stamp(1, &["a", "b"], 10);
        let b = stamp(5, &["b", "a"], 10);
        assert!(a.same_names(&b));
        assert!(!a.same_names(&stamp(1, &["a"], 10)));
        assert!(!a.same_names(&stamp(1, &["a", "c"], 10)));
    }

    #[test]
    fn a_settled_folder_whose_time_stayed_is_not_listed() {
        let old = stamp(100, &["a"], 200);
        let look = look(&old, Some(Some(at(100))), || panic!("listed"));
        assert_eq!(look, Look::Same);
    }

    #[test]
    fn a_moved_time_lists_the_folder_and_its_names_decide() {
        let old = stamp(100, &["a"], 200);
        // A save through a temporary file and a rename: same names.
        let new = stamp(300, &["a"], 310);
        assert_eq!(
            look(&old, Some(Some(at(300))), || Some(new)),
            Look::Restamped(new)
        );
        // A file created.
        let new = stamp(300, &["a", "b"], 310);
        assert_eq!(
            look(&old, Some(Some(at(300))), || Some(new)),
            Look::Changed(Some(new))
        );
    }

    #[test]
    fn a_fresh_time_is_listed_again_though_it_did_not_move() {
        // Stamped one second after its time: an entry made in the same
        // tick may not have moved it.
        let old = stamp(100, &["a"], 101);
        let new = stamp(100, &["a", "b"], 102);
        assert_eq!(
            look(&old, Some(Some(at(100))), || Some(new)),
            Look::Changed(Some(new))
        );
        // A time from the future (a clock ahead) is not trusted either.
        let ahead = stamp(500, &["a"], 101);
        assert_eq!(
            look(&ahead, Some(Some(at(500))), || Some(ahead)),
            Look::Restamped(ahead)
        );
    }

    #[test]
    fn a_folder_gone_is_a_change() {
        let old = stamp(100, &["a"], 200);
        assert_eq!(look(&old, None, || panic!("listed")), Look::Changed(None));
    }

    #[test]
    fn following_keeps_the_later_stamp_and_drops_folders_no_longer_read() {
        let mut stamps = Stamps::default();
        stamps.insert("a".into(), stamp(1, &["x"], 50));
        stamps.insert("b".into(), stamp(1, &["x"], 10));
        stamps.insert("gone".into(), stamp(1, &["x"], 10));
        stamps.follow([
            ("a".into(), stamp(1, &["x"], 20)),
            ("b".into(), stamp(2, &["y"], 30)),
            ("new".into(), stamp(1, &[], 30)),
        ]);
        assert_eq!(stamps.dirs[Path::new("a")].taken, at(50));
        assert_eq!(stamps.dirs[Path::new("b")].taken, at(30));
        assert!(stamps.dirs.contains_key(Path::new("new")));
        assert!(!stamps.dirs.contains_key(Path::new("gone")));
    }

    #[test]
    fn the_wait_grows_with_a_slow_look() {
        assert_eq!(next_look(Duration::from_millis(3)), Duration::from_secs(1));
        assert_eq!(
            next_look(Duration::from_millis(300)),
            Duration::from_secs(3)
        );
    }

    #[test]
    fn check_reports_created_deleted_and_renamed_entries_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let sub = root.join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("a.txt"), "").unwrap();
        let mut stamps = Stamps::default();
        stamps.insert(root.clone(), DirStamp::read(&root).unwrap());
        stamps.insert(sub.clone(), DirStamp::read(&sub).unwrap());
        // Fresh times are listed again but their names are the same.
        assert!(stamps.check().is_empty());
        // Writing a file's content changes no names.
        fs::write(sub.join("a.txt"), "text").unwrap();
        assert!(stamps.check().is_empty());
        fs::write(sub.join("b.txt"), "").unwrap();
        assert_eq!(stamps.check(), vec![sub.clone()]);
        assert!(stamps.check().is_empty());
        fs::rename(sub.join("b.txt"), sub.join("c.txt")).unwrap();
        assert_eq!(stamps.check(), vec![sub.clone()]);
        fs::remove_file(sub.join("c.txt")).unwrap();
        assert_eq!(stamps.check(), vec![sub.clone()]);
        // A new folder shows in its parent's names.
        fs::create_dir(root.join("new")).unwrap();
        assert_eq!(stamps.check(), vec![root.clone()]);
        // A folder gone is reported once and no longer watched.
        fs::remove_file(sub.join("a.txt")).unwrap();
        fs::remove_dir(&sub).unwrap();
        assert_eq!(stamps.check(), vec![root.clone(), sub.clone()]);
        assert_eq!(stamps.len(), 1);
        assert!(stamps.check().is_empty());
    }

    /// Sets a folder's modification time `secs` seconds back, so a stamp of
    /// it is settled at once.
    fn set_back(dir: &Path, secs: u64) {
        #[cfg(not(windows))]
        let file = fs::File::open(dir).unwrap();
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_WRITE_ATTRIBUTES; FILE_FLAG_BACKUP_SEMANTICS opens a folder.
            fs::OpenOptions::new()
                .access_mode(0x100)
                .custom_flags(0x0200_0000)
                .open(dir)
                .unwrap()
        };
        file.set_modified(SystemTime::now() - Duration::from_secs(secs))
            .unwrap();
    }

    #[test]
    fn check_on_settled_folders_lists_only_the_one_whose_time_moved() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("x.txt"), "").unwrap();
        fs::write(b.join("y.txt"), "").unwrap();
        for d in [&root, &a, &b] {
            set_back(d, 60);
        }
        let mut stamps = Stamps::default();
        for d in [&root, &a, &b] {
            stamps.insert(d.clone(), DirStamp::read(d).unwrap());
        }
        assert!(stamps.dirs.values().all(DirStamp::settled));
        let before = stamps.dirs.clone();
        // Settled and untouched: a `stat` each and no listing, which would
        // have taken a new stamp.
        assert!(stamps.check().is_empty());
        assert_eq!(stamps.dirs, before);
        // A file's content written moves no folder's time.
        fs::write(a.join("x.txt"), "text").unwrap();
        assert!(stamps.check().is_empty());
        assert_eq!(stamps.dirs, before);
        // A file created in a settled folder moves its time: listed and
        // reported; the untouched settled folders are neither.
        fs::write(a.join("new.txt"), "").unwrap();
        assert_eq!(stamps.check(), vec![a.clone()]);
        assert_ne!(stamps.dirs[&a], before[&a]);
        assert_eq!(stamps.dirs[&b], before[&b]);
        assert_eq!(stamps.dirs[&root], before[&root]);
        // Reported once: listed again while its time is fresh, same names.
        assert!(stamps.check().is_empty());
        assert_eq!(stamps.dirs[&b], before[&b]);
    }

    #[test]
    fn a_folder_holding_a_cache_tag_is_told() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!DirStamp::read_tagged(dir.path()).unwrap().1);
        fs::write(dir.path().join(CACHE_TAG), "").unwrap();
        assert!(DirStamp::read_tagged(dir.path()).unwrap().1);
    }
}
