//! Whether a server's edit still fits a file, or was made for an older text.
//!
//! The versions of `didOpen` and `didChange` are WEEP's own count, not the
//! buffers' versions: one number for every document and server, going up
//! with each text sent and each `didClose`. None is ever used twice, also
//! when a file is opened again or its server started again, and a
//! [`Moment`] in the count tells what was sent before and after it. The
//! owner notes the buffer version that was sent last beside its number.
//!
//! An edit that names its version fits the text sent with that number. One
//! that names none (the server sends none, or does not have the file open)
//! fits when nothing has changed since the request it answers. A server
//! reads the files it does not have open from the disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The versions sent to the servers.
#[derive(Debug, Default)]
pub struct Versions {
    last: i32,
    /// When each file's last `didClose` was.
    closed: HashMap<PathBuf, i32>,
}

impl Versions {
    /// The version of a text that is sent now.
    pub fn advance(&mut self) -> i32 {
        self.last += 1;
        self.last
    }

    /// `didClose` is sent for `path`, or its server is gone.
    pub fn close(&mut self, path: &Path) {
        let version = self.advance();
        self.closed.insert(path.to_path_buf(), version);
    }

    /// Now, for a request that is sent now.
    pub fn moment(&self) -> Moment {
        Moment {
            sent: self.last,
            at: SystemTime::now(),
            applied: HashMap::new(),
        }
    }
}

/// When a request was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    /// The last version sent before it.
    sent: i32,
    at: SystemTime,
    /// The files that edits of the request itself have changed since, and
    /// when: its next edits are for the text they left.
    applied: HashMap<PathBuf, (i32, SystemTime)>,
}

impl Moment {
    /// An edit of the request was applied to `path` (and sent, when open).
    pub fn applied(&mut self, path: &Path, versions: &Versions) {
        let now = (versions.last, SystemTime::now());
        self.applied.insert(path.to_path_buf(), now);
    }
}

/// How an edit came.
#[derive(Clone, Copy, Debug)]
pub enum Source<'a> {
    /// In the answer to a request sent then.
    Answer(&'a Moment),
    /// `workspace/applyEdit`, which does not say what it is for: perhaps
    /// for the command in flight since then.
    Request(Option<&'a Moment>),
}

/// A document as its server has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    /// The version of `didOpen`, and the last one sent.
    pub opened: i32,
    pub version: i32,
    /// The text is still the one sent.
    pub current: bool,
}

/// A file an edit is for, as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileState {
    /// `None` when the server does not have it open.
    pub sent: Option<Sent>,
    /// WEEP has it open with another text than the disk's.
    pub unsaved: bool,
    /// The file's modification time.
    pub modified: Option<SystemTime>,
}

/// Whether an edit of `path`, for `version` of it when the server named
/// one, is for another text than the file has now.
pub fn is_stale(
    path: &Path,
    version: Option<i32>,
    source: Source,
    versions: &Versions,
    file: &FileState,
) -> bool {
    // As other clients do: below zero is no version.
    let version = version.filter(|v| *v >= 0);
    let moment = match source {
        Source::Answer(moment) => Some(moment),
        Source::Request(moment) => moment.filter(|_| version.is_none()),
    };
    let since = moment.map(|m| m.applied.get(path).copied().unwrap_or((m.sent, m.at)));
    let closed = versions.closed.get(path);
    if since.is_some_and(|(sent, _)| closed.is_some_and(|closed| *closed > sent)) {
        return true;
    }
    if let Some(now) = file.sent {
        if !now.current || version.is_some_and(|v| v != now.version) {
            return true;
        }
        if since.is_none_or(|(sent, _)| now.version <= sent) {
            return false;
        }
        // Sent since: only fine as `didOpen`, with the disk's text.
        if now.version != now.opened {
            return true;
        }
    } else if version.is_some() {
        return true;
    }
    // A time still to come says nothing (another machine's clock).
    let written = since
        .zip(file.modified)
        .is_some_and(|((_, at), modified)| modified > at && modified <= SystemTime::now());
    file.unsaved || written
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const A: &str = "/w/a.rs";

    /// A file only on disk, last written long ago.
    const DISK: FileState = FileState {
        sent: None,
        unsaved: false,
        modified: Some(SystemTime::UNIX_EPOCH),
    };

    fn open(opened: i32, version: i32) -> FileState {
        FileState {
            sent: Some(Sent {
                opened,
                version,
                current: true,
            }),
            ..DISK
        }
    }

    fn stale(version: Option<i32>, source: Source, versions: &Versions, file: &FileState) -> bool {
        is_stale(Path::new(A), version, source, versions, file)
    }

    #[test]
    fn a_named_version_must_be_the_last_one_sent() {
        let mut versions = Versions::default();
        let opened = versions.advance();
        let changed = versions.advance();
        let moment = versions.moment();
        let mut file = open(opened, changed);
        for source in [
            Source::Answer(&moment),
            Source::Request(None),
            Source::Request(Some(&moment)),
        ] {
            assert!(!stale(Some(changed), source, &versions, &file));
            assert!(stale(Some(opened), source, &versions, &file));
            // Not open there any more, whatever is on disk.
            assert!(stale(Some(changed), source, &versions, &DISK));
        }
        // An edit the server has not been sent yet.
        file.sent.as_mut().unwrap().current = false;
        for version in [Some(changed), None] {
            for source in [Source::Answer(&moment), Source::Request(None)] {
                assert!(stale(version, source, &versions, &file));
            }
        }
    }

    #[test]
    fn without_a_version_nothing_may_change_after_the_request() {
        let mut versions = Versions::default();
        let opened = versions.advance();
        let before = versions.moment();
        let file = open(opened, opened);
        // Another document's edits do not count.
        versions.advance();
        for version in [None, Some(-1)] {
            for source in [Source::Answer(&before), Source::Request(Some(&before))] {
                assert!(!stale(version, source, &versions, &file));
            }
        }
        let file = open(opened, versions.advance());
        let after = versions.moment();
        for (moment, expected) in [(&before, true), (&after, false)] {
            for source in [Source::Answer(moment), Source::Request(Some(moment))] {
                assert_eq!(stale(None, source, &versions, &file), expected);
            }
        }
        // Nothing says what this one was made for, but it is in the text sent.
        assert!(!stale(None, Source::Request(None), &versions, &file));
        // The answer's position or range is for the older text, whichever
        // the server applied it to. Its own request only has the version.
        let version = file.sent.map(|s| s.version);
        assert!(stale(version, Source::Answer(&before), &versions, &file));
        let own = Source::Request(Some(&before));
        assert!(!stale(version, own, &versions, &file));
    }

    #[test]
    fn a_commands_later_edits_are_for_what_its_first_left() {
        let mut versions = Versions::default();
        let opened = versions.advance();
        let mut command = versions.moment();
        let edited = open(opened, versions.advance());
        command.applied(Path::new(A), &versions);
        let source = Source::Request(Some(&command));
        assert!(!stale(None, source, &versions, &edited));
        // Not for one the user made since, nor in another file.
        let typed = open(opened, versions.advance());
        assert!(stale(None, source, &versions, &typed));
        let other = Path::new("/w/b.rs");
        assert!(is_stale(other, None, source, &versions, &edited));
    }

    #[test]
    fn a_file_that_is_not_open_is_the_disks() {
        let versions = Versions::default();
        let moment = versions.moment();
        let answer = Source::Answer(&moment);
        let at = |modified| FileState {
            modified: Some(modified),
            ..DISK
        };
        assert!(!stale(None, answer, &versions, &DISK));
        assert!(!stale(None, answer, &versions, &at(moment.at)));
        // Written after the request.
        std::thread::sleep(Duration::from_millis(2));
        let written = at(moment.at + Duration::from_millis(1));
        assert!(stale(None, answer, &versions, &written));
        assert!(!stale(None, Source::Request(None), &versions, &written));
        let ahead = at(SystemTime::now() + Duration::from_secs(3600));
        assert!(!stale(None, answer, &versions, &ahead));
        let mut command = moment.clone();
        command.applied(Path::new(A), &versions);
        let own = Source::Request(Some(&command));
        assert!(!stale(None, own, &versions, &written));
        // Open in WEEP, but not in the server (a Cargo.toml).
        let unsaved = FileState {
            unsaved: true,
            ..DISK
        };
        for source in [answer, Source::Request(None)] {
            assert!(stale(None, source, &versions, &unsaved));
        }
    }

    #[test]
    fn a_file_opened_or_closed_after_the_request() {
        let mut versions = Versions::default();
        let before = versions.moment();
        let opened = versions.advance();
        let answer = Source::Answer(&before);
        // Opened with the text the disk had all along.
        let mut file = open(opened, opened);
        assert!(!stale(None, answer, &versions, &file));
        assert!(!stale(Some(opened), answer, &versions, &file));
        file.unsaved = true;
        assert!(stale(None, answer, &versions, &file));
        let changed = open(opened, versions.advance());
        assert!(stale(None, answer, &versions, &changed));

        // Closed, perhaps without saving what the server had.
        let open_then = versions.moment();
        let version = changed.sent.unwrap().version;
        versions.close(Path::new(A));
        let closed_then = versions.moment();
        assert!(stale(None, Source::Answer(&open_then), &versions, &DISK));
        assert!(!stale(None, Source::Answer(&closed_then), &versions, &DISK));

        // Open again: its old versions do not come back.
        let reopened = versions.advance();
        let again = open(reopened, reopened);
        assert!(reopened > version);
        for old in [opened, version] {
            let own = Source::Request(None);
            assert!(stale(Some(old), own, &versions, &again));
        }
        assert!(stale(None, Source::Answer(&open_then), &versions, &again));
        assert!(!stale(
            None,
            Source::Answer(&closed_then),
            &versions,
            &again
        ));
    }
}
