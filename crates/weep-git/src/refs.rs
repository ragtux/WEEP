//! What the History tool's chips and the main menu's Git rows read (M10 git
//! pass): every local and remote ref with the ones at HEAD's commit marked,
//! the user's own name ("me"), the tracked paths, and `git init`, Fetch and
//! Sync.

use crate::{git, git_report, Repo};
use anyhow::Result;
use std::path::Path;

/// A branch the History tool's branch chip offers: a local branch or a
/// remote one (`origin/main`, `origin/HEAD`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryRef {
    /// `main`, `origin/main`: what `git log` takes.
    pub name: String,
    pub remote: bool,
    /// The ref points at HEAD's commit: Fleet writes `* main` (history-02).
    pub at_head: bool,
}

impl HistoryRef {
    /// The menu row: `* main` for a ref at HEAD's commit, the name else.
    pub fn label(&self) -> String {
        if self.at_head {
            format!("* {}", self.name)
        } else {
            self.name.clone()
        }
    }
}

/// Parses `git for-each-ref --format=%(refname)%00%(objectname)` over
/// `refs/heads` and `refs/remotes`, and orders the refs as Fleet's branch
/// chip lists them (history-02: `* main`, `feature`, `* origin/HEAD`,
/// `* origin/main`, `origin/feature`): local before remote, and in each the
/// refs at HEAD's commit first, then by name.
pub fn parse_refs(out: &str, head: &str) -> Vec<HistoryRef> {
    let mut refs: Vec<HistoryRef> = out
        .lines()
        .filter_map(|line| {
            let (refname, id) = line.split_once('\0')?;
            let (name, remote) = if let Some(n) = refname.strip_prefix("refs/heads/") {
                (n, false)
            } else if let Some(n) = refname.strip_prefix("refs/remotes/") {
                (n, true)
            } else {
                return None;
            };
            (!name.is_empty()).then(|| HistoryRef {
                name: name.to_string(),
                remote,
                at_head: !head.is_empty() && id.trim() == head,
            })
        })
        .collect();
    refs.sort_by(|a, b| {
        a.remote
            .cmp(&b.remote)
            .then(b.at_head.cmp(&a.at_head))
            .then(a.name.cmp(&b.name))
    });
    refs
}

impl Repo {
    /// Every local and remote branch, ordered for the branch chip.
    pub fn history_refs(&self) -> Result<Vec<HistoryRef>> {
        let head = git(&self.root, &["rev-parse", "HEAD"])
            .map(|o| String::from_utf8_lossy(&o).trim().to_string())
            .unwrap_or_default();
        let out = git(
            &self.root,
            &[
                "for-each-ref",
                "--format=%(refname)%00%(objectname)",
                "refs/heads",
                "refs/remotes",
            ],
        )?;
        Ok(parse_refs(&String::from_utf8_lossy(&out), &head))
    }

    /// `user.name` as this repository's config resolves it: whose commits
    /// the author chip's "me" keeps.
    pub fn user_name(&self) -> Option<String> {
        let out = git(&self.root, &["config", "user.name"]).ok()?;
        let name = String::from_utf8_lossy(&out).trim().to_string();
        (!name.is_empty()).then_some(name)
    }

    /// The tracked files, relative to the root with `/` between parts (the
    /// path chip's field searches them).
    pub fn tracked_files(&self) -> Result<Vec<String>> {
        let out = git(&self.root, &["ls-files", "-z"])?;
        Ok(String::from_utf8_lossy(&out)
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect())
    }

    /// `git/fetch` (the main menu's Fetch): every remote, git's report.
    pub fn fetch_report(&self) -> Result<String> {
        git_report(&self.root, &["fetch", "--all"])
    }

    /// `git/pull-and-push` (the main menu's Sync, the Git tool's "Pull &
    /// Push"): a pull, then a push when the pull went through; both reports.
    pub fn pull_and_push(&self) -> Result<String> {
        let pulled = self.pull()?;
        let pushed = self.push()?;
        Ok([pulled, pushed]
            .into_iter()
            .filter(|r| !r.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// `git/init` ("Create Git Repository..."): a repository in `dir`.
    pub fn init(dir: &Path) -> Result<Repo> {
        git(dir, &["init", "--quiet"])?;
        Repo::discover(dir).ok_or_else(|| anyhow::anyhow!("git init made no repository"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs_are_ordered_as_the_branch_chip_lists_them() {
        let head = "aaaa";
        let out = "refs/heads/feature\0bbbb\nrefs/heads/main\0aaaa\nrefs/remotes/origin/HEAD\0aaaa\nrefs/remotes/origin/feature\0bbbb\nrefs/remotes/origin/main\0aaaa\nrefs/tags/v1\0aaaa\n";
        let labels: Vec<String> = parse_refs(out, head)
            .iter()
            .map(HistoryRef::label)
            .collect();
        assert_eq!(
            labels,
            [
                "* main",
                "feature",
                "* origin/HEAD",
                "* origin/main",
                "origin/feature"
            ]
        );
        // Without a HEAD (an empty repository) nothing is marked.
        assert!(parse_refs(out, "").iter().all(|r| !r.at_head));
        assert!(parse_refs("", head).is_empty());
    }

    /// Against the real git, when there is one: init, refs with a local
    /// bare repository as the remote, the user's name.
    #[test]
    fn reads_refs_from_a_repository() {
        use std::process::Command;
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let bare = dir.path().join("origin.git");
        std::fs::create_dir(&work).unwrap();
        let run = |cwd: &Path, args: &[&str]| {
            let ok = Command::new("git")
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {}", args.join(" "));
        };
        let repo = Repo::init(&work).expect("git init");
        assert!(repo.history_refs().unwrap().is_empty(), "no commit yet");
        run(&work, &["config", "user.email", "weep@example.com"]);
        run(&work, &["config", "user.name", "WEEP Test"]);
        run(&work, &["checkout", "-q", "-b", "main"]);
        std::fs::write(work.join("a.txt"), "a\n").unwrap();
        run(&work, &["add", "a.txt"]);
        run(&work, &["commit", "-q", "-m", "one"]);
        run(dir.path(), &["init", "-q", "--bare", "origin.git"]);
        run(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
        run(&work, &["push", "-q", "-u", "origin", "main"]);
        run(&work, &["branch", "feature"]);
        std::fs::write(work.join("b.txt"), "b\n").unwrap();
        run(&work, &["add", "b.txt"]);
        run(&work, &["commit", "-q", "-m", "two"]);
        let labels: Vec<String> = repo
            .history_refs()
            .unwrap()
            .iter()
            .map(HistoryRef::label)
            .collect();
        assert_eq!(labels, ["* main", "feature", "origin/main"]);
        assert_eq!(repo.user_name().as_deref(), Some("WEEP Test"));
        assert_eq!(repo.tracked_files().unwrap(), ["a.txt", "b.txt"]);
        // Sync: nothing to pull, one commit pushed. (A newer git's pull may
        // also set `origin/HEAD`, which then points at HEAD's commit too.)
        repo.pull_and_push().expect("sync");
        let labels: Vec<String> = repo
            .history_refs()
            .unwrap()
            .iter()
            .map(HistoryRef::label)
            .filter(|l| l != "* origin/HEAD")
            .collect();
        assert_eq!(labels, ["* main", "feature", "* origin/main"]);
        repo.fetch_report().expect("fetch");
    }
}
