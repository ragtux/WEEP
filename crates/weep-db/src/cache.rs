//! The catalog kept between runs, so a connection's tree and its names are
//! there before anyone connects: one JSON file per connection under WEEP's
//! config folder, never in the workspace (it is the user's view of a
//! database, with the text of its views and routines).
//!
//! ```text
//! <config>/db-cache/<root, flattened>/<key, flattened>.json
//! ```
//!
//! `root` is what the connection's files are relative to (the workspace, or
//! WEEP's config folder for a connection of no workspace) and `key` is
//! [`crate::Connection::key`]. Two that flatten alike would share a file, so
//! the file names both and is read only by the one it names. A cache is never
//! needed: one that is missing, unreadable or of another version is none, and
//! the next read of the catalog writes it again.

use crate::catalog::Catalog;
use crate::connections::{read, write, ServerInfo};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Raised when [`Catalog`]'s meaning changes, not when it only gains a field.
const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cached {
    version: u32,
    root: String,
    key: String,
    /// What the database said it was when the catalog was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerInfo>,
    /// When it was read, in seconds since 1970.
    #[serde(default)]
    pub taken: u64,
    pub catalog: Catalog,
}

fn flatten(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Where a connection's catalog is kept.
pub fn path(config_dir: &Path, root: &Path, key: &str) -> PathBuf {
    config_dir
        .join("db-cache")
        .join(flatten(&root.display().to_string()))
        .join(format!("{}.json", flatten(key)))
}

impl Cached {
    pub fn new(root: &Path, key: &str, server: Option<ServerInfo>, catalog: Catalog) -> Cached {
        Cached {
            version: VERSION,
            root: root.display().to_string(),
            key: key.to_string(),
            server,
            taken: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            catalog,
        }
    }

    /// The catalog kept for this connection, if there is one.
    pub fn load(config_dir: &Path, root: &Path, key: &str) -> Option<Cached> {
        let text = read(&path(config_dir, root, key)).ok()??;
        let cached: Cached = serde_json::from_str(&text).ok()?;
        (cached.version == VERSION
            && cached.root == root.display().to_string()
            && cached.key == key)
            .then_some(cached)
    }

    /// Writes it, whole or not at all.
    pub fn store(&self, config_dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        write(&path(config_dir, Path::new(&self.root), &self.key), &text)
    }
}

/// Drops a connection's cache: it was removed, or the user asked.
pub fn forget(config_dir: &Path, root: &Path, key: &str) -> Result<(), String> {
    let path = path(config_dir, root, key);
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Schema;

    fn catalog(name: &str) -> Catalog {
        Catalog {
            schemas: vec![Schema {
                name: name.to_string(),
                loaded: true,
                ..Schema::default()
            }],
        }
    }

    #[test]
    fn a_catalog_comes_back_as_it_was_kept() {
        let config = tempfile::tempdir().unwrap();
        let root = Path::new("/work/shop");
        assert_eq!(Cached::load(config.path(), root, "c-1"), None);
        let server = ServerInfo {
            product: "SQLite".to_string(),
            version: "3.50.0".to_string(),
        };
        let kept = Cached::new(root, "c-1", Some(server), catalog("main"));
        kept.store(config.path()).unwrap();
        assert!(kept.taken > 1_700_000_000);
        assert_eq!(
            path(config.path(), root, "c-1"),
            config.path().join("db-cache/_work_shop/c-1.json")
        );
        assert_eq!(Cached::load(config.path(), root, "c-1"), Some(kept));
        assert_eq!(Cached::load(config.path(), root, "c-2"), None);

        forget(config.path(), root, "c-1").unwrap();
        assert_eq!(Cached::load(config.path(), root, "c-1"), None);
        forget(config.path(), root, "c-1").unwrap();
    }

    #[test]
    fn a_file_of_another_connection_or_version_is_no_cache() {
        let config = tempfile::tempdir().unwrap();
        let root = Path::new("/work/shop");
        // `my db` and `my_db` flatten alike: the second finds the first's
        // file and leaves it alone.
        Cached::new(root, "my db", None, catalog("main"))
            .store(config.path())
            .unwrap();
        assert_eq!(Cached::load(config.path(), root, "my_db"), None);
        assert!(Cached::load(config.path(), root, "my db").is_some());

        let file = path(config.path(), root, "my db");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("\"version\":1", "\"version\":0")).unwrap();
        assert_eq!(Cached::load(config.path(), root, "my db"), None);
        std::fs::write(&file, "{ not json").unwrap();
        assert_eq!(Cached::load(config.path(), root, "my db"), None);
    }
}
