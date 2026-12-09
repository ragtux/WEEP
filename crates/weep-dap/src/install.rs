//! An adapter that comes as a release archive (web pack,
//! `docs/web/debug.md`): vscode-js-debug publishes its DAP server on
//! GitHub as `js-debug-dap-v<version>.tar.gz`. WEEP downloads nothing
//! unasked (rule 4 of admission): [`install`] runs only on the user's
//! click, fetches the one pinned archive, checks its size and SHA-256
//! against the values written here, and unpacks it into WEEP's own
//! adapters folder, `<folder>/<adapter>/<version>/`. Nothing is ever
//! updated there: a newer adapter is a newer WEEP with a newer pin.
//!
//! What is sent: one HTTPS GET to github.com (which redirects to its
//! release storage) with WEEP's user agent, nothing else.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

/// A pinned release archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// The adapter's name ([`crate::JS_DEBUG`]).
    pub adapter: &'static str,
    pub version: &'static str,
    pub url: &'static str,
    /// The archive's bytes and their SHA-256, in hex.
    pub size: u64,
    pub sha256: &'static str,
    /// The file the archive must hold, relative to where it is unpacked.
    pub entry: &'static str,
}

/// vscode-js-debug's DAP server (MIT), 1.117.0: the version nixpkgs
/// carried when the lane was built, the one `tests/js.rs` ran against.
/// The size and hash are of the archive downloaded on 2026-12-08.
pub const JS_DEBUG_RELEASE: Release = Release {
    adapter: crate::JS_DEBUG,
    version: "1.117.0",
    url: "https://github.com/microsoft/vscode-js-debug/releases/download/v1.117.0/js-debug-dap-v1.117.0.tar.gz",
    size: 1_216_795,
    sha256: "ad8d04ede9d4b75cc290fd5438a65047a06f786d04f604b6112485b36f090772",
    entry: "js-debug/src/dapDebugServer.js",
};

/// The release WEEP can install for an adapter, when it has one.
pub fn release(adapter: &str) -> Option<&'static Release> {
    (adapter == crate::JS_DEBUG).then_some(&JS_DEBUG_RELEASE)
}

/// What the user agent says ("weep/0.4.2").
pub const USER_AGENT: &str = concat!("weep/", env!("CARGO_PKG_VERSION"));

/// The most an archive may be (estimate: ten times js-debug's).
const SIZE_LIMIT: u64 = 16 * 1024 * 1024;

/// How old a partial folder must be before it counts as left by an
/// unpack that never finished (estimate: an unpack takes under a second).
const STALE_PARTIAL: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// One unpack at a time in this process: two clicks (two windows) on the
/// same release would otherwise move folders under each other.
static UNPACKING: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Release {
    /// Where the release is unpacked in WEEP's adapters folder `own`.
    pub fn folder(&self, own: &Path) -> PathBuf {
        own.join(self.adapter).join(self.version)
    }

    /// The release's entry file in `own`, when it is installed.
    pub fn installed(&self, own: &Path) -> Option<PathBuf> {
        let entry = self.folder(own).join(self.entry);
        entry.is_file().then_some(entry)
    }
}

/// Downloads the release and unpacks it into `own`; the entry file's
/// path. Blocking: call it off the main thread.
pub fn install(release: &Release, own: &Path) -> Result<PathBuf, String> {
    if let Some(entry) = release.installed(own) {
        return Ok(entry);
    }
    let bytes = download(release.url)?;
    unpack(release, &bytes, own)
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(SIZE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{url}: {e}"))?;
    Ok(bytes)
}

/// The archive's SHA-256 in hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Checks `bytes` against the release's size and hash and unpacks them
/// into a folder beside the final one, moved into place only when the
/// entry file is there: a half-unpacked archive is never found installed.
pub fn unpack(release: &Release, bytes: &[u8], own: &Path) -> Result<PathBuf, String> {
    if bytes.len() as u64 != release.size {
        return Err(format!(
            "the download is {} bytes where {} {} has {}",
            bytes.len(),
            release.adapter,
            release.version,
            release.size
        ));
    }
    let hash = sha256_hex(bytes);
    if hash != release.sha256 {
        return Err(format!(
            "the download's SHA-256 is {hash} where {} {} has {}",
            release.adapter, release.version, release.sha256
        ));
    }
    let _one = UNPACKING.lock().unwrap_or_else(|e| e.into_inner());
    // Another click got there first.
    if let Some(entry) = release.installed(own) {
        return Ok(entry);
    }
    let folder = release.folder(own);
    let parent = folder.parent().unwrap_or(own);
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    remove_stale_partials(parent, release.version);
    let partial = parent.join(partial_name(release.version));
    let unpacked = (|| -> Result<(), String> {
        std::fs::create_dir_all(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
        // `unpack` keeps every entry inside the folder (no `..`, no
        // absolute path, no link out of it).
        archive
            .unpack(&partial)
            .map_err(|e| format!("the archive did not unpack: {e}"))?;
        if !partial.join(release.entry).is_file() {
            return Err(format!("the archive has no {}", release.entry));
        }
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::rename(&partial, &folder).map_err(|e| format!("{}: {e}", folder.display()))
    })();
    if let Err(e) = unpacked {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(e);
    }
    release
        .installed(own)
        .ok_or_else(|| format!("the archive has no {}", release.entry))
}

/// A partial folder's name no other unpack has: the version, this
/// process, a count and the clock.
fn partial_name(version: &str) -> String {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{version}.partial-{}-{n}-{nanos:x}", std::process::id())
}

/// Removes the partial folders of `version` an unpack left (a crash, a
/// kill) once they are [`STALE_PARTIAL`] old; a younger one may be
/// another WEEP's unpack under way.
fn remove_stale_partials(parent: &Path, version: &str) {
    let prefix = format!("{version}.partial-");
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(&prefix) {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= STALE_PARTIAL);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `.tar.gz` holding `files`.
    fn archive(files: &[(&str, &str)]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for (path, text) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, path, text.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    fn pinned(bytes: &[u8], hash: &'static str) -> Release {
        Release {
            adapter: "x-debug",
            version: "1.0.0",
            url: "",
            size: bytes.len() as u64,
            sha256: hash,
            entry: "x/src/server.js",
        }
    }

    #[test]
    fn a_checked_archive_is_unpacked_into_its_versions_folder() {
        let bytes = archive(&[("x/src/server.js", "// server"), ("x/LICENSE", "MIT")]);
        let hash: &'static str = Box::leak(sha256_hex(&bytes).into_boxed_str());
        let release = pinned(&bytes, hash);
        let own = tempfile::tempdir().unwrap();
        assert_eq!(release.installed(own.path()), None);
        let entry = unpack(&release, &bytes, own.path()).unwrap();
        assert_eq!(entry, own.path().join("x-debug/1.0.0/x/src/server.js"));
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), "// server");
        assert_eq!(release.installed(own.path()), Some(entry));
        // Nothing half-made is left beside it.
        let left: Vec<_> = std::fs::read_dir(own.path().join("x-debug"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from("1.0.0")]);
    }

    #[test]
    fn another_archive_is_refused_whole() {
        let bytes = archive(&[("x/src/server.js", "// server")]);
        let own = tempfile::tempdir().unwrap();
        // Another hash.
        let wrong = pinned(&bytes, "00");
        let e = unpack(&wrong, &bytes, own.path()).unwrap_err();
        assert!(e.contains("SHA-256"), "{e}");
        // Another size.
        let hash: &'static str = Box::leak(sha256_hex(&bytes).into_boxed_str());
        let mut short = pinned(&bytes, hash);
        short.size += 1;
        let e = unpack(&short, &bytes, own.path()).unwrap_err();
        assert!(e.contains("bytes"), "{e}");
        // The right bytes without the entry file.
        let other = archive(&[("x/README", "no server")]);
        let hash: &'static str = Box::leak(sha256_hex(&other).into_boxed_str());
        let e = unpack(&pinned(&other, hash), &other, own.path()).unwrap_err();
        assert_eq!(e, "the archive has no x/src/server.js");
        assert!(std::fs::read_dir(own.path())
            .unwrap()
            .flatten()
            .all(|e| std::fs::read_dir(e.path()).unwrap().next().is_none()));
    }

    #[test]
    fn two_unpacks_at_once_both_end_installed() {
        let bytes = archive(&[("x/src/server.js", "// server")]);
        let hash: &'static str = Box::leak(sha256_hex(&bytes).into_boxed_str());
        let release = pinned(&bytes, hash);
        let own = tempfile::tempdir().unwrap();
        // An old partial left by a crash, and a young one (another WEEP's).
        let parent = own.path().join("x-debug");
        let old = parent.join("1.0.0.partial-1");
        let young = parent.join("1.0.0.partial-2");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&young).unwrap();
        // (A folder's time is set through a handle Windows does not open.)
        #[cfg(unix)]
        std::fs::File::open(&old)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - STALE_PARTIAL * 2)
            .unwrap();
        let entries: Vec<PathBuf> = std::thread::scope(|s| {
            let a = s.spawn(|| unpack(&release, &bytes, own.path()));
            let b = s.spawn(|| unpack(&release, &bytes, own.path()));
            [a.join().unwrap(), b.join().unwrap()]
                .into_iter()
                .map(Result::unwrap)
                .collect()
        });
        assert_eq!(entries[0], entries[1]);
        assert!(entries[0].is_file());
        assert!(young.exists());
        #[cfg(unix)]
        assert!(!old.exists());
        assert_ne!(partial_name("1.0.0"), partial_name("1.0.0"));
    }

    #[test]
    fn the_pin_is_js_debugs() {
        let r = release(crate::JS_DEBUG).unwrap();
        assert!(r
            .url
            .ends_with(&format!("js-debug-dap-v{}.tar.gz", r.version)));
        assert!(r
            .url
            .starts_with("https://github.com/microsoft/vscode-js-debug/releases/"));
        assert_eq!(r.sha256.len(), 64);
        assert_eq!(release(crate::LLDB_DAP), None);
    }
}
