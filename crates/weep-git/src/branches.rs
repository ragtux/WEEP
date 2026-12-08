//! What the branch tag's menu reads and does (M10, the branch-menu lane;
//! `docs/fleet-probe.md`, "M10 forms: branch-menu"): the local branches in
//! Fleet's order with their upstreams, the remote branches with
//! `origin/HEAD` kept, and a branch row's "⋮" submenu: a new branch from it,
//! Push, Fetch, Delete (and the toast's Restore).

use crate::{git, git_report, parse_ahead_behind, AheadBehind, Repo};
use anyhow::Result;

/// A local branch as the branch menu shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchRow {
    pub name: String,
    pub current: bool,
    /// The upstream's short name (`origin/main`), when it has one.
    pub upstream: Option<String>,
    /// The upstream's remote and its branch there (`origin`, `main`).
    pub remote: Option<(String, String)>,
    /// Ahead of and behind the upstream; None without one.
    pub counts: Option<AheadBehind>,
    /// The commit's committer time (unix seconds): the order of the
    /// branches never checked out.
    pub time: i64,
}

impl BranchRow {
    /// Fleet's "↑0 ↓0", shown for a branch without an upstream too.
    pub fn counts_text(&self) -> String {
        let c = self.counts.unwrap_or(AheadBehind {
            ahead: 0,
            behind: 0,
        });
        format!("↑{} ↓{}", c.ahead, c.behind)
    }

    /// Whether the row's Push does something: always without an upstream
    /// (Fleet then asks for the remote branch's name, more-05), else with
    /// commits to push (more-07: grey at ↑0).
    pub fn can_push(&self) -> bool {
        self.upstream.is_none() || self.counts.is_some_and(|c| c.ahead > 0)
    }

    /// Whether the row's Fetch does something: only with an upstream
    /// (more-03 grey, more-07 live).
    pub fn can_fetch(&self) -> bool {
        self.remote.is_some()
    }
}

/// The branches checked out most recently first, from `git reflog` lines
/// of HEAD (`... checkout: moving from main to feature`): each branch once,
/// at its latest arrival or departure.
pub fn checkout_order(reflog: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for line in reflog.lines() {
        let Some((_, moved)) = line.split_once("checkout: moving from ") else {
            continue;
        };
        let Some((from, to)) = moved.trim().split_once(" to ") else {
            continue;
        };
        for name in [to.trim(), from.trim()] {
            if !name.is_empty() && !seen.iter().any(|s| s == name) {
                seen.push(name.to_string());
            }
        }
    }
    seen
}

/// Fleet's order of the menu's branches (M10 branch-menu lane, more-09 and
/// remote-01): the current branch, then the ones checked out most recently,
/// then the rest by their commit's time, newest first, then by name.
pub fn order_branches(rows: &mut [BranchRow], recent: &[String]) {
    let rank = |r: &BranchRow| recent.iter().position(|n| *n == r.name);
    rows.sort_by(|a, b| {
        b.current
            .cmp(&a.current)
            .then_with(|| match (rank(a), rank(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => b.time.cmp(&a.time),
            })
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Parses `git for-each-ref refs/heads` printed with [`BRANCH_FORMAT`]
/// (the counts are filled in afterwards).
pub fn parse_branch_rows(out: &str) -> Vec<BranchRow> {
    out.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\0').collect();
            let [name, head, upstream, remote, merge, time] = f.as_slice() else {
                return None;
            };
            if name.is_empty() {
                return None;
            }
            let branch = merge.strip_prefix("refs/heads/").unwrap_or(merge);
            Some(BranchRow {
                name: name.to_string(),
                current: *head == "*",
                upstream: (!upstream.is_empty()).then(|| upstream.to_string()),
                remote: (!remote.is_empty() && !branch.is_empty())
                    .then(|| (remote.to_string(), branch.to_string())),
                counts: None,
                time: time.trim().parse().unwrap_or(0),
            })
        })
        .collect()
}

const BRANCH_FORMAT: &str = "--format=%(refname:short)%00%(HEAD)%00%(upstream:short)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(committerdate:unix)";

/// A remote branch row: `origin/main`, or `origin/HEAD` with the branch it
/// points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteBranch {
    /// `origin/feature`, `origin/HEAD`.
    pub name: String,
    /// For `origin/HEAD`: `origin/main`.
    pub target: Option<String>,
    /// The commit's committer time (unix seconds).
    pub time: i64,
}

impl RemoteBranch {
    /// The local branch a click checks out: `feature` for `origin/feature`,
    /// the target's for `origin/HEAD` (estimate: Fleet's click on it was
    /// not tried).
    pub fn local_name(&self) -> &str {
        let name = self.target.as_deref().unwrap_or(&self.name);
        name.split_once('/').map_or(name, |(_, b)| b)
    }
}

/// Parses `git for-each-ref refs/remotes` printed with
/// [`REMOTE_FORMAT`] and orders the rows as Fleet's "Remote Branches ›"
/// did: each remote's `HEAD` first, then the newest commit first, then by
/// name (remote-01: `origin/HEAD`, `origin/main`, `origin/feature` with
/// main's commit the newer; the git probe's branch-03 had feature's).
/// `refname:short` writes `origin/HEAD` as `origin`, which the menu showed
/// as a branch of that name.
pub fn parse_remote_branches(out: &str) -> Vec<RemoteBranch> {
    let mut rows: Vec<RemoteBranch> = out
        .lines()
        .filter_map(|line| {
            let mut f = line.split('\0');
            let name = f.next()?.trim();
            let target = f.next().unwrap_or("").trim();
            let time = f.next().unwrap_or("").trim().parse().unwrap_or(0);
            (!name.is_empty()).then(|| RemoteBranch {
                name: name.to_string(),
                target: (!target.is_empty()).then(|| target.to_string()),
                time,
            })
        })
        .collect();
    let is_head = |r: &RemoteBranch| r.name.ends_with("/HEAD");
    rows.sort_by(|a, b| {
        is_head(b)
            .cmp(&is_head(a))
            .then(b.time.cmp(&a.time))
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

const REMOTE_FORMAT: &str =
    "--format=%(refname:lstrip=2)%00%(symref:lstrip=2)%00%(committerdate:unix)";

impl Repo {
    /// The local branches in Fleet's order, each with its upstream counts.
    pub fn branch_rows(&self) -> Result<Vec<BranchRow>> {
        let out = git(&self.root, &["for-each-ref", BRANCH_FORMAT, "refs/heads"])?;
        let mut rows = parse_branch_rows(&String::from_utf8_lossy(&out));
        for row in &mut rows {
            if row.upstream.is_some() {
                let both = format!("refs/heads/{0}...refs/heads/{0}@{{u}}", row.name);
                row.counts = git(&self.root, &["rev-list", "--left-right", "--count", &both])
                    .ok()
                    .and_then(|o| parse_ahead_behind(&String::from_utf8_lossy(&o)));
            }
        }
        let reflog = git(
            &self.root,
            &["reflog", "show", "--format=%gs", "-n", "1000", "HEAD"],
        )
        .map(|o| String::from_utf8_lossy(&o).into_owned())
        .unwrap_or_default();
        order_branches(&mut rows, &checkout_order(&reflog));
        Ok(rows)
    }

    /// The remote branches, `origin/HEAD` with its target, by name.
    pub fn remote_branch_rows(&self) -> Vec<RemoteBranch> {
        git(&self.root, &["for-each-ref", REMOTE_FORMAT, "refs/remotes"])
            .map(|o| parse_remote_branches(&String::from_utf8_lossy(&o)))
            .unwrap_or_default()
    }

    /// "New Branch from 'feature'": a branch at `start`, checked out, with
    /// git's report.
    pub fn create_branch_from(&self, name: &str, start: &str) -> Result<String> {
        self.check_branch_name(name)?;
        git_report(&self.root, &["checkout", "-b", name, start, "--"])
            .map(|report| {
                report
                    .lines()
                    .find(|l| l.starts_with("Switched"))
                    .unwrap_or("")
                    .to_string()
            })
            .map_err(crate::conflict::sentence)
    }

    /// The commit a local branch points at.
    pub fn branch_commit(&self, name: &str) -> Result<String> {
        let full = format!("refs/heads/{name}");
        let out = git(&self.root, &["rev-parse", "--verify", "--quiet", &full])?;
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }

    /// The row's Delete: `git branch -D`, merged or not, as Fleet's did
    /// (more-04: no question, the toast offers Restore). Returns the commit
    /// it pointed at, which [`Repo::restore_branch`] takes.
    pub fn delete_branch(&self, name: &str) -> Result<String> {
        let commit = self.branch_commit(name)?;
        git_report(&self.root, &["branch", "-D", name]).map_err(crate::conflict::sentence)?;
        Ok(commit)
    }

    /// The toast's Restore: the branch again at its commit.
    pub fn restore_branch(&self, name: &str, commit: &str) -> Result<()> {
        git_report(&self.root, &["branch", name, commit])
            .map(|_| ())
            .map_err(crate::conflict::sentence)
    }

    /// A row's Push: to its upstream, or, without one, to `remote_name` on
    /// `origin` with the upstream set ("Push to a New Remote Branch").
    pub fn push_branch(&self, row: &BranchRow, remote_name: &str) -> Result<String> {
        match &row.remote {
            Some((remote, branch)) => {
                let spec = format!("refs/heads/{}:refs/heads/{branch}", row.name);
                git_report(&self.root, &["push", remote, &spec])
            }
            None => {
                let spec = format!("refs/heads/{}:refs/heads/{remote_name}", row.name);
                git_report(&self.root, &["push", "--set-upstream", "origin", &spec])
            }
        }
        .map_err(crate::conflict::sentence)
    }

    /// A row's Fetch: its upstream's branch from its remote (the
    /// remote-tracking branch follows).
    pub fn fetch_branch(&self, row: &BranchRow) -> Result<String> {
        let Some((remote, branch)) = &row.remote else {
            anyhow::bail!("'{}' has no upstream", row.name);
        };
        git_report(&self.root, &["fetch", remote, branch]).map_err(crate::conflict::sentence)
    }
}

/// A branch as Goto lists it (M12): local and remote in one listing, read
/// with one `git for-each-ref` (no counts, no reflog), so Goto can read it
/// when a query is typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefRow {
    /// `main`, `origin/feature`.
    pub name: String,
    /// The local branch a checkout names: `feature` for `origin/feature`,
    /// as the branch menu's "Remote Branches" rows check out.
    pub checkout: String,
    pub remote: bool,
    pub current: bool,
}

const REF_FORMAT: &str = "--format=%(refname)%00%(HEAD)%00%(symref)";

/// Parses [`REF_FORMAT`] over `refs/heads` and `refs/remotes`: the local
/// branches first (the current one first among them), then the remote ones,
/// each part by name as git sorts it; a remote's `HEAD` (a symbolic ref)
/// is left out, its target being listed already.
pub fn parse_ref_rows(out: &str) -> Vec<RefRow> {
    let mut rows: Vec<RefRow> = out
        .lines()
        .filter_map(|line| {
            let mut f = line.split('\0');
            let full = f.next()?.trim();
            let head = f.next().unwrap_or("").trim();
            let symref = f.next().unwrap_or("").trim();
            if !symref.is_empty() {
                return None;
            }
            if let Some(name) = full.strip_prefix("refs/heads/") {
                return Some(RefRow {
                    name: name.to_string(),
                    checkout: name.to_string(),
                    remote: false,
                    current: head == "*",
                });
            }
            let name = full.strip_prefix("refs/remotes/")?;
            let checkout = name.split_once('/').map_or(name, |(_, b)| b);
            Some(RefRow {
                name: name.to_string(),
                checkout: checkout.to_string(),
                remote: true,
                current: false,
            })
        })
        .filter(|r| !r.name.is_empty())
        .collect();
    rows.sort_by(|a, b| {
        a.remote
            .cmp(&b.remote)
            .then(b.current.cmp(&a.current))
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

impl Repo {
    /// Every local and remote branch for Goto ([`parse_ref_rows`]).
    pub fn ref_rows(&self) -> Result<Vec<RefRow>> {
        let out = git(
            &self.root,
            &["for-each-ref", REF_FORMAT, "refs/heads", "refs/remotes"],
        )?;
        Ok(parse_ref_rows(&String::from_utf8_lossy(&out)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goto_lists_local_branches_then_remote_ones_without_a_remote_head() {
        let out = "refs/heads/main\0 \0\n\
                   refs/heads/feature\0*\0\n\
                   refs/remotes/origin/HEAD\0 \0refs/remotes/origin/main\n\
                   refs/remotes/origin/main\0 \0\n\
                   refs/remotes/origin/team/x\0 \0\n";
        let rows = parse_ref_rows(out);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["feature", "main", "origin/main", "origin/team/x"]);
        assert!(rows[0].current && !rows[1].current);
        assert!(rows[2].remote);
        assert_eq!(rows[2].checkout, "main");
        assert_eq!(rows[3].checkout, "team/x");
    }

    fn row(name: &str, current: bool, time: i64) -> BranchRow {
        BranchRow {
            name: name.into(),
            current,
            upstream: None,
            remote: None,
            counts: None,
            time,
        }
    }

    #[test]
    fn branches_come_in_fleets_order() {
        // more-09: scratch (current), fromscratch, main (checked out
        // before), feature (never, older commit).
        let reflog = "checkout: moving from main to scratch\n\
                      checkout: moving from fromscratch to main\n\
                      checkout: moving from scratch to fromscratch\n\
                      commit: Local work\n\
                      checkout: moving from main to unmerged\n";
        assert_eq!(
            checkout_order(reflog),
            ["scratch", "main", "fromscratch", "unmerged"]
        );
        let mut rows = vec![
            row("feature", false, 10),
            row("fromscratch", false, 20),
            row("main", false, 20),
            row("scratch", true, 20),
            row("zzz", false, 30),
        ];
        order_branches(&mut rows, &checkout_order(reflog));
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["scratch", "main", "fromscratch", "zzz", "feature"]);
    }

    #[test]
    fn rows_and_remotes_parse() {
        let out = "feature\x00 \x00origin/feature\x00origin\x00refs/heads/feature\x00100\n\
                   main\x00*\x00origin/main\x00origin\x00refs/heads/main\x00200\n\
                   local\x00 \x00\x00\x00\x00300\n";
        let rows = parse_branch_rows(out);
        assert_eq!(rows.len(), 3);
        assert!(rows[1].current);
        assert_eq!(
            rows[0].remote,
            Some(("origin".to_string(), "feature".to_string()))
        );
        assert!(rows[2].upstream.is_none() && rows[2].can_push() && !rows[2].can_fetch());
        let mut synced = rows[0].clone();
        synced.counts = Some(AheadBehind {
            ahead: 0,
            behind: 2,
        });
        assert!(!synced.can_push() && synced.can_fetch());
        assert_eq!(synced.counts_text(), "↑0 ↓2");
        assert_eq!(rows[2].counts_text(), "↑0 ↓0");

        let remotes = parse_remote_branches(
            "origin/feature\x00\x00100\norigin/HEAD\x00origin/main\x00200\norigin/main\x00\x00200\n",
        );
        let names: Vec<&str> = remotes.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["origin/HEAD", "origin/main", "origin/feature"]);
        assert_eq!(remotes[0].local_name(), "main");
        assert_eq!(remotes[2].local_name(), "feature");
    }

    /// Against the real git: order, push to a new remote branch, fetch,
    /// delete an unmerged branch and restore it, a branch from a branch.
    #[test]
    fn the_more_menu_works_on_a_repository() {
        use std::path::Path;
        use std::process::Command;
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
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
        run(&work, &["config", "user.email", "weep@example.com"]);
        run(&work, &["config", "user.name", "WEEP Test"]);
        run(&work, &["config", "commit.gpgsign", "false"]);
        run(&work, &["checkout", "-q", "-b", "main"]);
        std::fs::write(work.join("a.txt"), "a\n").unwrap();
        run(&work, &["add", "a.txt"]);
        run(&work, &["commit", "-q", "-m", "one"]);
        run(dir.path(), &["init", "-q", "--bare", "origin.git"]);
        let bare = dir.path().join("origin.git");
        run(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
        run(&work, &["push", "-q", "-u", "origin", "main"]);
        run(&work, &["checkout", "-q", "-b", "unmerged"]);
        std::fs::write(work.join("u.txt"), "u\n").unwrap();
        run(&work, &["add", "u.txt"]);
        run(&work, &["commit", "-q", "-m", "unmerged"]);
        run(&work, &["checkout", "-q", "main"]);
        run(&work, &["branch", "scratch"]);

        let rows = repo.branch_rows().unwrap();
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["main", "unmerged", "scratch"]);
        let main = &rows[0];
        assert_eq!(main.upstream.as_deref(), Some("origin/main"));
        assert!(!main.can_push() && main.can_fetch());

        // Push without an upstream: a new remote branch, tracked.
        let scratch = rows.iter().find(|r| r.name == "scratch").unwrap();
        repo.push_branch(scratch, "scratch").expect("push");
        let rows = repo.branch_rows().unwrap();
        let scratch = rows.iter().find(|r| r.name == "scratch").unwrap();
        assert_eq!(scratch.upstream.as_deref(), Some("origin/scratch"));
        repo.fetch_branch(scratch).expect("fetch");
        let remotes: Vec<String> = repo
            .remote_branch_rows()
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert!(remotes.contains(&"origin/scratch".to_string()));

        // Delete an unmerged branch, then Restore.
        let commit = repo.delete_branch("unmerged").expect("delete");
        assert!(!repo.branch_exists("unmerged"));
        repo.restore_branch("unmerged", &commit).expect("restore");
        assert_eq!(repo.branch_commit("unmerged").unwrap(), commit);

        // New Branch from 'unmerged': checked out at its commit.
        let report = repo.create_branch_from("from-u", "unmerged").expect("new");
        assert!(report.contains("from-u"), "{report}");
        assert_eq!(repo.branch().as_deref(), Some("from-u"));
        assert!(work.join("u.txt").exists());
    }
}
