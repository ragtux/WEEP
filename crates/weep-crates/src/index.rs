//! The crates.io index as data: the sparse index's paths and lines, and cargo's own cache of
//! them under `$CARGO_HOME/registry/index/`, which is read without any network access.
//!
//! A sparse index file holds one JSON object per published version
//! (<https://doc.rust-lang.org/cargo/reference/registry-index.html>): `name`, `vers`, `deps`,
//! `features`, `features2` (features that use `dep:` or `?`), `yanked`, `rust_version`, `v`.

use semver::Version;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// One published version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub yanked: bool,
    /// Every feature the version offers: `features` and `features2` together, plus the
    /// implicit feature of each optional dependency that no `dep:` names.
    pub features: BTreeMap<String, Vec<String>>,
    /// The minimum Rust version, as published (`1.68`).
    pub rust_version: Option<String>,
}

impl Release {
    pub fn feature_names(&self) -> impl Iterator<Item = &str> {
        self.features.keys().map(String::as_str)
    }
}

/// A crate's versions, oldest first (by semver order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrateInfo {
    pub name: String,
    pub releases: Vec<Release>,
}

/// The index's path for a crate name: `1/a`, `2/ab`, `3/a/abc`, `se/rd/serde`, lowercased.
/// `None` for a name crates.io cannot have.
pub fn index_path(name: &str) -> Option<String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    if !valid {
        return None;
    }
    let n = name.to_ascii_lowercase();
    Some(match n.len() {
        1 => format!("1/{n}"),
        2 => format!("2/{n}"),
        3 => format!("3/{}/{n}", &n[..1]),
        _ => format!("{}/{}/{n}", &n[..2], &n[2..4]),
    })
}

#[derive(Deserialize)]
struct Line {
    name: String,
    vers: String,
    #[serde(default)]
    deps: Vec<Dep>,
    #[serde(default)]
    features: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    features2: Option<BTreeMap<String, Vec<String>>>,
    #[serde(default)]
    yanked: bool,
    #[serde(default)]
    rust_version: Option<String>,
    #[serde(default)]
    v: Option<u32>,
}

#[derive(Deserialize)]
struct Dep {
    name: String,
    #[serde(default)]
    optional: bool,
}

/// The newest index format cargo (and this reader) understands; lines above it are skipped,
/// as cargo skips them.
const INDEX_FORMAT: u32 = 2;

fn release(line: &str) -> Option<(String, Release)> {
    let l: Line = serde_json::from_str(line).ok()?;
    if l.v.unwrap_or(1) > INDEX_FORMAT {
        return None;
    }
    let version = Version::parse(&l.vers).ok()?;
    let mut features = l.features;
    features.extend(l.features2.unwrap_or_default());
    let named: BTreeSet<&str> = features
        .values()
        .flatten()
        .filter_map(|v| v.strip_prefix("dep:"))
        .collect();
    let implicit: Vec<String> = l
        .deps
        .iter()
        .filter(|d| d.optional && !named.contains(d.name.as_str()))
        .map(|d| d.name.clone())
        .collect();
    for name in implicit {
        features
            .entry(name.clone())
            .or_insert_with(|| vec![format!("dep:{name}")]);
    }
    Some((
        l.name,
        Release {
            version,
            yanked: l.yanked,
            features,
            rust_version: l.rust_version,
        },
    ))
}

fn collect<'a>(lines: impl Iterator<Item = &'a str>) -> Option<CrateInfo> {
    let mut name = None;
    let mut releases: Vec<Release> = Vec::new();
    for line in lines {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((n, r)) = release(line) {
            name.get_or_insert(n);
            releases.push(r);
        }
    }
    releases.sort_by(|a, b| a.version.cmp(&b.version));
    releases.dedup_by(|a, b| a.version == b.version);
    Some(CrateInfo {
        name: name?,
        releases,
    })
}

/// A sparse index file. Lines that do not parse are skipped; `None` when none does.
pub fn parse_index(text: &str) -> Option<CrateInfo> {
    collect(text.lines())
}

/// One of cargo's cache files (`.cache/<index path>` under an index directory): a version
/// byte (3), the index format as a little-endian u32, the server's validator (`etag: ..`)
/// ending in NUL, then pairs of a version and its JSON line, each ending in NUL.
pub(crate) fn parse_cargo_cache(bytes: &[u8]) -> Option<CrateInfo> {
    const CACHE_VERSION: u8 = 3;
    if bytes.len() < 5 || bytes[0] != CACHE_VERSION {
        return None;
    }
    let mut parts = bytes[5..].split(|&b| b == 0);
    parts.next()?; // the validator
    let lines: Vec<&str> = parts
        .skip(1)
        .step_by(2)
        .filter_map(|p| std::str::from_utf8(p).ok())
        .collect();
    collect(lines.into_iter())
}

/// `$CARGO_HOME`, else `~/.cargo`.
pub fn cargo_home() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("CARGO_HOME").filter(|h| !h.is_empty()) {
        return Some(PathBuf::from(h));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".cargo"))
}

/// Cargo's cache directories for crates.io: the sparse index's (`index.crates.io-<hash>`, the
/// hash changes between cargo versions) before the old git index's (`github.com-<hash>`).
pub fn cargo_caches(cargo_home: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(cargo_home.join("registry").join("index")) else {
        return Vec::new();
    };
    let mut dirs: Vec<(u8, std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let rank = if name.starts_with("index.crates.io-") {
                0
            } else if name.starts_with("github.com-") {
                1
            } else {
                return None;
            };
            let cache = e.path().join(".cache");
            let modified = cache.metadata().and_then(|m| m.modified()).ok()?;
            Some((rank, modified, cache))
        })
        .collect();
    // The sparse index first, then the most recently used.
    dirs.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    dirs.into_iter().map(|(_, _, p)| p).collect()
}

/// A crate as cargo last fetched it, from the first cache that has it.
pub fn cargo_cached(cargo_home: &Path, name: &str) -> Option<CrateInfo> {
    let path = index_path(name)?;
    cargo_caches(cargo_home)
        .iter()
        .find_map(|dir| parse_cargo_cache(&std::fs::read(dir.join(&path)).ok()?))
}

/// The names of every crate in cargo's caches: what this machine's projects have resolved.
/// Sorted, lowercase (the caches' file names), without duplicates.
pub fn cargo_cached_names(cargo_home: &Path) -> Vec<String> {
    let mut names = BTreeSet::new();
    for dir in cargo_caches(cargo_home) {
        walk(&dir, 0, &mut names);
    }
    names.into_iter().collect()
}

fn walk(dir: &Path, depth: usize, names: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        match e.file_type() {
            Ok(t) if t.is_dir() && depth < 2 => walk(&e.path(), depth + 1, names),
            Ok(t) if t.is_file() && index_path(&name).is_some() => {
                names.insert(name);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Lines of `semver`'s index file as index.crates.io served them (recorded from cargo's
    /// cache, 2026-12-01): a yanked first release, an optional dependency with an implicit
    /// feature, a pre-release, `features2` with `dep:` and the `v: 2` format.
    pub(crate) const SEMVER: &str = r#"{"name":"semver","vers":"0.1.0","deps":[],"cksum":"152b816dd860d14e40ec8b617632546ce3d60ebc99f0eb6d066450d5e7336501","features":{},"yanked":true,"pubtime":"2014-11-11T05:37:08Z"}
{"name":"semver","vers":"0.9.0","deps":[{"name":"crates-index","req":"^0.5.0","features":[],"optional":false,"default_features":true,"target":null,"kind":"dev"},{"name":"semver-parser","req":"^0.7.0","features":[],"optional":false,"default_features":true,"target":null,"kind":"normal"},{"name":"serde","req":"^1.0","features":[],"optional":true,"default_features":true,"target":null,"kind":"normal"},{"name":"serde_derive","req":"^1.0","features":[],"optional":false,"default_features":true,"target":null,"kind":"dev"},{"name":"serde_json","req":"^1.0","features":[],"optional":false,"default_features":true,"target":null,"kind":"dev"},{"name":"tempdir","req":"^0.3.4","features":[],"optional":false,"default_features":true,"target":null,"kind":"dev"}],"cksum":"1d7eb9ef2c18661902cc47e535f9bc51b78acd254da71d375c2f6720d9a40403","features":{"ci":["serde"],"default":[]},"yanked":false,"pubtime":"2017-10-19T14:16:24Z"}
{"name":"semver","vers":"1.0.0-rc.1","deps":[{"name":"serde","req":"^1.0","features":[],"optional":true,"default_features":false,"target":null,"kind":"normal"}],"cksum":"0be1e3e83dbbfaeb7ffdee0515ca6317086c0edce7c0b08328e3964daf2d4861","features":{"default":["std"],"std":[]},"yanked":false,"pubtime":"2021-05-25T15:57:06Z"}
{"name":"semver","vers":"1.0.27","deps":[{"name":"serde","req":"^1.0.220","features":[],"optional":true,"default_features":false,"target":null,"kind":"normal","package":"serde_core"},{"name":"serde","req":"^1.0.220","features":[],"optional":true,"default_features":false,"target":"cfg(any())","kind":"normal"}],"cksum":"d767eb0aabc880b29956c35734170f26ed551a859dbd361d140cdbeca61ab1e2","features":{"default":["std"],"std":[]},"features2":{"serde":["dep:serde"]},"yanked":false,"rust_version":"1.61","pubtime":"2025-09-14T17:16:31Z","v":2}
{"name":"semver","vers":"1.0.28","deps":[{"name":"criterion","req":"^0.8","features":[],"optional":false,"default_features":false,"target":"cfg(not(miri))","kind":"dev"},{"name":"serde","req":"^1.0.220","features":[],"optional":true,"default_features":false,"target":null,"kind":"normal","package":"serde_core"},{"name":"serde","req":"^1.0.220","features":[],"optional":true,"default_features":false,"target":"cfg(any())","kind":"normal"}],"cksum":"8a7852d02fc848982e0c167ef163aaff9cd91dc640ba85e263cb1ce46fae51cd","features":{"default":["std"],"std":[]},"features2":{"serde":["dep:serde"]},"yanked":false,"rust_version":"1.68","pubtime":"2026-04-04T00:25:14Z","v":2}
"#;

    #[test]
    fn paths() {
        assert_eq!(index_path("a").as_deref(), Some("1/a"));
        assert_eq!(index_path("cc").as_deref(), Some("2/cc"));
        assert_eq!(index_path("Syn").as_deref(), Some("3/s/syn"));
        assert_eq!(
            index_path("Serde_JSON").as_deref(),
            Some("se/rd/serde_json")
        );
        assert_eq!(index_path("ab-c").as_deref(), Some("ab/-c/ab-c"));
        for bad in ["", "1abc", "a b", "é", "a/b", "../x", &"a".repeat(65)] {
            assert_eq!(index_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn index_lines() {
        let info = parse_index(SEMVER).unwrap();
        assert_eq!(info.name, "semver");
        let vers: Vec<String> = info
            .releases
            .iter()
            .map(|r| r.version.to_string())
            .collect();
        assert_eq!(vers, ["0.1.0", "0.9.0", "1.0.0-rc.1", "1.0.27", "1.0.28"]);
        assert!(info.releases[0].yanked);
        assert!(!info.releases[1].yanked);
        let names = |i: usize| info.releases[i].feature_names().collect::<Vec<_>>();
        // `serde` is optional and no feature says `dep:serde`: it is a feature of its own.
        assert_eq!(names(1), ["ci", "default", "serde"]);
        assert_eq!(names(2), ["default", "serde", "std"]);
        // features2 holds `serde = ["dep:serde"]`.
        assert_eq!(names(4), ["default", "serde", "std"]);
        assert_eq!(info.releases[4].features["serde"], ["dep:serde"]);
        assert_eq!(info.releases[4].rust_version.as_deref(), Some("1.68"));
    }

    #[test]
    fn bad_lines_are_skipped() {
        let text = format!(
            "not json\n{{\"name\":\"semver\",\"vers\":\"x.y\"}}\n\
             {{\"name\":\"semver\",\"vers\":\"9.0.0\",\"v\":3}}\n\n{}",
            SEMVER.lines().nth(1).unwrap()
        );
        let info = parse_index(&text).unwrap();
        assert_eq!(info.releases.len(), 1);
        assert_eq!(info.releases[0].version.to_string(), "0.9.0");
        assert_eq!(parse_index("garbage"), None);
        assert_eq!(parse_index(""), None);
    }

    /// Writes `lines` in cargo's cache format.
    pub(crate) fn cargo_cache_bytes(lines: &str) -> Vec<u8> {
        let mut b = vec![3u8, 2, 0, 0, 0];
        b.extend_from_slice(b"etag: \"abc\"\0");
        for line in lines.lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            b.extend_from_slice(v["vers"].as_str().unwrap().as_bytes());
            b.push(0);
            b.extend_from_slice(line.as_bytes());
            b.push(0);
        }
        b
    }

    #[test]
    fn cargo_cache_format() {
        let info = parse_cargo_cache(&cargo_cache_bytes(SEMVER)).unwrap();
        assert_eq!(info, parse_index(SEMVER).unwrap());
        assert_eq!(parse_cargo_cache(b"\x01\x02"), None);
        assert_eq!(parse_cargo_cache(&[9, 2, 0, 0, 0, 0]), None);
    }

    #[test]
    fn cargo_home_caches() {
        let home = tempfile::tempdir().unwrap();
        let sparse = home
            .path()
            .join("registry/index/index.crates.io-1949cf8c6b5b557f/.cache");
        let git = home
            .path()
            .join("registry/index/github.com-1ecc6299db9ec823/.cache");
        std::fs::create_dir_all(sparse.join("se/mv")).unwrap();
        std::fs::create_dir_all(sparse.join("3/a")).unwrap();
        std::fs::create_dir_all(git.join("2")).unwrap();
        std::fs::write(sparse.join("se/mv/semver"), cargo_cache_bytes(SEMVER)).unwrap();
        std::fs::write(sparse.join("3/a/ash"), b"").unwrap();
        std::fs::write(sparse.join(".package-cache"), b"").unwrap();
        std::fs::write(git.join("2/cc"), b"").unwrap();
        assert_eq!(cargo_caches(home.path()), [sparse.clone(), git]);
        assert_eq!(cargo_cached_names(home.path()), ["ash", "cc", "semver"]);
        let info = cargo_cached(home.path(), "SemVer").unwrap();
        assert_eq!(info.releases.len(), 5);
        assert_eq!(cargo_cached(home.path(), "ash"), None);
        assert_eq!(cargo_cached(home.path(), "nope"), None);
        assert!(cargo_cached_names(&home.path().join("missing")).is_empty());
    }
}
