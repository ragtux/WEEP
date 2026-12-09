//! The workspace's files for `goto/file`: every file under the root that
//! `.gitignore` does not hide and `files.exclude` does not name, as paths
//! relative to the root with `/` separators (what Fleet's Goto rows show),
//! ranked against a query with the fuzzy matcher.

use crate::fuzzy::{fuzzy_match_path, FuzzyMatch};
use crate::watch::{DirStamp, Stamps};
use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct FileIndex {
    root: PathBuf,
    /// Relative paths with `/` separators, sorted.
    entries: Vec<String>,
}

/// A `files.exclude` pattern against a path component: a literal name,
/// `*.ext`, or a `**/name` prefix (Fleet's own defaults use these three).
pub fn excluded_by(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|pat| {
        let pat = pat.strip_prefix("**/").unwrap_or(pat);
        if let Some(suffix) = pat.strip_prefix('*') {
            name.ends_with(suffix)
        } else {
            name == pat
        }
    })
}

/// A walk over the workspace honouring `.gitignore`, skipping `.git` and
/// anything `exclude` names (`files.exclude`); hidden files are included,
/// as the Files tool shows them when the hidden toggle is on.
///
/// `.gitignore` is honoured outside a git repository too, as the local
/// history's walk does (`weep-history`): a folder that is not a repository
/// yet, or whose `.git` lies above the workspace, still names its build
/// output there, and Goto, Search and the folders watched for other
/// programs' files leave it out.
pub fn walk(root: &Path, exclude: &[String]) -> ignore::Walk {
    let exclude: Vec<String> = exclude.to_vec();
    WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            let name = entry.file_name().to_string_lossy();
            name != ".git" && !excluded_by(&exclude, &name)
        })
        .build()
}

impl FileIndex {
    /// Reads the tree once; the caller re-indexes when the disk changes.
    pub fn build(root: &Path, exclude: &[String]) -> FileIndex {
        Self::walk(root, exclude, None)
    }

    /// [`build`](Self::build), with a stamp of every folder walked, each
    /// taken as the walk reaches it, for the disk poll to look at
    /// (`watch`): a file another program creates, deletes or renames in
    /// one of them is noticed, and the index built again. A folder holding
    /// a [`CACHE_TAG`](crate::watch::CACHE_TAG) is indexed but not stamped,
    /// nor is anything below it.
    pub fn build_stamped(root: &Path, exclude: &[String]) -> (FileIndex, Stamps) {
        let mut stamps = Stamps::default();
        let index = Self::walk(root, exclude, Some(&mut stamps));
        (index, stamps)
    }

    fn walk(root: &Path, exclude: &[String], mut stamps: Option<&mut Stamps>) -> FileIndex {
        let mut entries = Vec::new();
        // The cache folders met, whose insides are not stamped.
        let mut caches: Vec<PathBuf> = Vec::new();
        for entry in walk(root, exclude).flatten() {
            if let Some(stamps) = stamps.as_deref_mut() {
                if entry.file_type().is_some_and(|t| t.is_dir())
                    && !caches.iter().any(|c| entry.path().starts_with(c))
                {
                    match DirStamp::read_tagged(entry.path()) {
                        Some((_, true)) => caches.push(entry.path().to_path_buf()),
                        Some((stamp, false)) => {
                            stamps.insert(entry.path().to_path_buf(), stamp);
                        }
                        None => {}
                    }
                }
            }
            if entry.file_type().is_some_and(|t| t.is_file()) {
                if let Ok(rel) = entry.path().strip_prefix(root) {
                    entries.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        entries.sort();
        FileIndex {
            root: root.to_path_buf(),
            entries,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// The absolute path of a relative entry.
    pub fn absolute(&self, rel: &str) -> PathBuf {
        let mut p = self.root.clone();
        for part in rel.split('/') {
            p.push(part);
        }
        p
    }

    /// The best `limit` matches for `query`, best first; an empty query gives
    /// the first `limit` entries in path order.
    pub fn matches(&self, query: &str, limit: usize) -> Vec<(&str, FuzzyMatch)> {
        let mut scored: Vec<(&str, FuzzyMatch)> = self
            .entries
            .iter()
            .filter_map(|e| fuzzy_match_path(query, e).map(|m| (e.as_str(), m)))
            .collect();
        scored.sort_by(|a, b| {
            b.1.score
                .cmp(&a.1.score)
                .then_with(|| a.0.len().cmp(&b.0.len()))
                .then_with(|| a.0.cmp(b.0))
        });
        scored.truncate(limit);
        scored
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn indexes_and_ranks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("src/lib.rs"), "").unwrap();
        fs::write(root.join("README.md"), "").unwrap();
        fs::write(root.join(".hidden"), "").unwrap();
        fs::write(root.join("target/debug/out.o"), "").unwrap();
        fs::write(root.join("node_modules/x.js"), "").unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        let index = FileIndex::build(root, &["**/node_modules".to_string()]);
        let entries = index.entries();
        assert!(entries.contains(&"src/main.rs".to_string()));
        assert!(entries.contains(&".hidden".to_string()));
        // `.gitignore` applies outside a git repository too.
        assert!(!entries.iter().any(|e| e.starts_with("target")));
        assert!(!entries.iter().any(|e| e.starts_with("node_modules")));
        let m = index.matches("main", 5);
        assert_eq!(m[0].0, "src/main.rs");
        let all = index.matches("", 100);
        assert_eq!(all.len(), entries.len());
    }

    #[test]
    fn the_stamped_walk_watches_the_folders_it_indexed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::write(root.join("src/main.rs"), "").unwrap();
        let (index, mut stamps) = FileIndex::build_stamped(root, &["**/node_modules".to_string()]);
        assert_eq!(index.entries(), ["src/main.rs"]);
        // The root, src and the hidden folder (the index takes hidden
        // files); not what `files.exclude` names.
        assert_eq!(stamps.len(), 3);
        fs::write(root.join(".hidden/new.txt"), "").unwrap();
        fs::write(root.join("node_modules/pkg/x.js"), "").unwrap();
        assert_eq!(stamps.check(), vec![root.join(".hidden")]);
    }

    #[test]
    fn a_cache_folder_is_indexed_but_not_watched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("out/debug/deps")).unwrap();
        fs::write(root.join("out").join(crate::watch::CACHE_TAG), "").unwrap();
        fs::write(root.join("out/debug/deps/a.o"), "").unwrap();
        let (index, mut stamps) = FileIndex::build_stamped(root, &[]);
        assert!(index.entries().contains(&"out/debug/deps/a.o".to_string()));
        // The root alone: not `out/` nor anything below it.
        assert_eq!(stamps.len(), 1);
        fs::write(root.join("out/debug/deps/b.o"), "").unwrap();
        fs::write(root.join("out/new.o"), "").unwrap();
        assert!(stamps.check().is_empty());
    }
}
