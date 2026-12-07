//! Git for WEEP, M4's first piece: the branch the toolbar shows and the
//! per-file status the Files tree colours (`editor.gitDiff.text.*`,
//! `icon.background.*`, `docs/fleet-probe.md`, eighth pass), a file's
//! changed lines for the gutter, its history and its blame, the index for
//! the Git tool (stage, unstage, commit), push, pull and revert, the line
//! diff behind the Changed Files tab (ninth pass), and its single hunks
//! staged, unstaged or reverted through `git apply` (`Repo::stage_hunk`).
//! `conflict` (M10) reads an unmerged file's three stages, merges them
//! three ways and resolves it region by region, and makes branches. Everything
//! shells out to the `git` on the path, as Fleet does
//! (`git.discoverGitManually`); when there is no git, there is no repository
//! and nothing is coloured.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod blame;
pub mod branches;
pub mod conflict;
pub mod refs;
pub mod words;
pub use blame::{age_fade, blame_date, code_author, local_offset, CodeAuthor};
pub use branches::{BranchRow, RefRow, RemoteBranch};
pub use conflict::{
    has_markers, mark_plan, marker_blocks, merge3, sanitize_branch_name, Chunk, ChunkKind,
    ConflictKind, FileConflict, MarkPlan, MarkerBlock, MarkerChoice, Merge, MergeState, Operation,
    Region, Resolution, Side, Stages,
};
pub use refs::{parse_refs, HistoryRef};
pub use words::{line_pieces, word_diff, WordChange};

/// What `git status` says about a file, folded to the states Fleet colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    /// Staged as new (`A`).
    Added,
    /// Changed in the index or the work tree (`M`, `T`).
    Modified,
    /// Staged as renamed or copied (`R`, `C`); the new path carries it.
    Renamed,
    /// Deleted in the index or the work tree.
    Deleted,
    /// Not tracked (`??`).
    Untracked,
    /// An unmerged path (`U` on either side, `AA`, `DD`).
    Conflict,
    /// Ignored (`!!`, only with `--ignored`).
    Ignored,
}

impl Status {
    /// The two columns of a porcelain v1 entry.
    pub fn from_xy(x: u8, y: u8) -> Option<Status> {
        Some(match (x, y) {
            (b'?', b'?') => Status::Untracked,
            (b'!', b'!') => Status::Ignored,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => Status::Conflict,
            (b'R', _) | (b'C', _) => Status::Renamed,
            (b'A', _) => Status::Added,
            (b'D', _) | (_, b'D') => Status::Deleted,
            (b'M', _) | (b'T', _) | (_, b'M') | (_, b'T') => Status::Modified,
            _ => return None,
        })
    }
}

/// One changed file as the Git tool lists it: its status, whether the index
/// holds it (the row's checkbox) and, for a rename, the old path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: PathBuf,
    pub status: Status,
    /// The index holds a change of the file.
    pub staged: bool,
    /// The work tree holds one the index does not (an untracked file too).
    /// Both at once: a file with single hunks staged, or edited again.
    pub unstaged: bool,
    pub old_path: Option<PathBuf>,
}

impl StatusEntry {
    /// All of the file's change is in the index: its checkbox is checked,
    /// and a click unstages it. With some of it staged the box shows the
    /// file half staged, and a click stages the rest.
    pub fn fully_staged(&self) -> bool {
        self.staged && !self.unstaged
    }
}

/// A repository found above a workspace folder.
#[derive(Clone, Debug)]
pub struct Repo {
    /// The work tree's top level, absolute.
    pub root: PathBuf,
}

/// `git <args>` in `dir`. On Windows git is a console program and a release WEEP is
/// not (no console to share), so without CREATE_NO_WINDOW every call would flash a
/// console window of its own in front of the editor.
fn git_command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// git's global option that takes the paths after `--` as names, not
/// patterns: a file called `a*.rs` or `[x].txt` is that file alone.
const LITERAL: &str = "--literal-pathspecs";

fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = git_command(dir, args)
        .output()
        .with_context(|| format!("git {}", args.join(" ")))?;
    if !output.status.success() {
        anyhow::bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

impl Repo {
    /// The repository holding `dir`, if git is on the path and `dir` is in
    /// a work tree.
    pub fn discover(dir: &Path) -> Option<Repo> {
        let out = git(dir, &["rev-parse", "--show-toplevel", "--show-prefix"]).ok()?;
        let text = String::from_utf8_lossy(&out);
        let mut lines = text.lines();
        let top = lines.next()?.trim();
        if top.is_empty() {
            return None;
        }
        let prefix = lines.next().unwrap_or("").trim();
        Some(Repo {
            root: root_spelled_like(dir, top, prefix),
        })
    }
}

/// The work tree's top level spelled the way `dir` is: git prints a mapped
/// network drive as its UNC path (`//server/share/repo`), which never equals
/// the workspace's `Z:\repo\...` paths, so the statuses keyed by it would
/// colour no row. `prefix` is `dir` relative to the top level (git's
/// `--show-prefix`), so the root is `dir` less that many components; `top`
/// itself when they do not line up.
fn root_spelled_like(dir: &Path, top: &str, prefix: &str) -> PathBuf {
    let depth = Path::new(prefix)
        .components()
        .filter(|c| matches!(c, std::path::Component::Normal(_)))
        .count();
    let dir = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(dir))
            .unwrap_or_else(|_| dir.to_path_buf())
    };
    let same_name = |a: &Path, b: &Path| {
        a.file_name()
            .zip(b.file_name())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    match dir.ancestors().nth(depth) {
        Some(root) if same_name(root, Path::new(top)) => root.to_path_buf(),
        _ => PathBuf::from(top),
    }
}

impl Repo {
    /// The checked-out branch, or the short commit id when detached.
    pub fn branch(&self) -> Option<String> {
        let out = git(&self.root, &["rev-parse", "--abbrev-ref", "HEAD"]).ok()?;
        let name = String::from_utf8_lossy(&out).trim().to_string();
        if name.is_empty() {
            return None;
        }
        if name == "HEAD" {
            let out = git(&self.root, &["rev-parse", "--short", "HEAD"]).ok()?;
            return Some(String::from_utf8_lossy(&out).trim().to_string());
        }
        Some(name)
    }

    /// Every file with a status, by absolute path. Folders are not listed;
    /// Fleet colours only files.
    pub fn status(&self) -> Result<HashMap<PathBuf, Status>> {
        let out = git(
            &self.root,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        )?;
        Ok(parse_status(&out, &self.root))
    }
}

/// One changed run of lines in a file against HEAD, for the gutter's line
/// status (`editor.showLineStatus`). Rows are zero-based in the current
/// text; a deletion is the row the removed lines sat before, with no rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub row: usize,
    pub rows: usize,
    pub kind: HunkKind,
    /// The lines HEAD had there (what Revert puts back).
    pub old: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkKind {
    Added,
    Modified,
    Deleted,
}

impl Repo {
    /// The file's changed lines against HEAD (index and work tree together,
    /// as Fleet's gutter marks them); an untracked file has none.
    pub fn line_status(&self, path: &Path) -> Result<Vec<Hunk>> {
        let rel = path
            .strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let out = git(
            &self.root,
            &[
                LITERAL,
                "diff",
                "-U0",
                "--no-color",
                "--no-ext-diff",
                "HEAD",
                "--",
                &rel,
            ],
        )?;
        Ok(parse_hunks(&String::from_utf8_lossy(&out)))
    }
}

impl Repo {
    /// A changed file's hunks against HEAD for the Changed Files tab: as
    /// [`Repo::line_status`], but a rename is followed to its old path so
    /// the diff is of the contents, not a whole file added.
    pub fn file_diff(&self, entry: &StatusEntry) -> Result<Vec<Hunk>> {
        let rel = self.relative(&entry.path);
        let mut args = vec![
            LITERAL,
            "diff",
            "-U0",
            "--no-color",
            "--no-ext-diff",
            "-M",
            "HEAD",
            "--",
            &rel,
        ];
        let old;
        if let Some(old_path) = &entry.old_path {
            old = self.relative(old_path);
            args.push(&old);
        }
        let out = git(&self.root, &args)?;
        Ok(parse_hunks(&String::from_utf8_lossy(&out)))
    }
}

/// The rows of a side-by-side view from git's own hunks, so the pairing
/// is git's (and Fleet's) rather than a second diff's; None when the hunks
/// do not fit texts of these lengths.
pub fn ops_from_hunks(hunks: &[Hunk], old_len: usize, new_len: usize) -> Option<Vec<LineOp>> {
    let mut ops = Vec::new();
    let (mut o, mut n) = (0, 0);
    for h in hunks {
        while n < h.row {
            if o >= old_len || n >= new_len {
                return None;
            }
            ops.push(LineOp::Keep(o, n));
            o += 1;
            n += 1;
        }
        if n != h.row {
            return None;
        }
        for _ in 0..h.old.len() {
            if o >= old_len {
                return None;
            }
            ops.push(LineOp::Remove(o));
            o += 1;
        }
        for _ in 0..h.rows {
            if n >= new_len {
                return None;
            }
            ops.push(LineOp::Add(n));
            n += 1;
        }
    }
    while n < new_len {
        if o >= old_len {
            return None;
        }
        ops.push(LineOp::Keep(o, n));
        o += 1;
        n += 1;
    }
    (o == old_len).then_some(ops)
}

/// Parses the `@@ -a,b +c,d @@` lines of a unified diff with no context.
pub fn parse_hunks(diff: &str) -> Vec<Hunk> {
    let mut hunks: Vec<Hunk> = Vec::new();
    for line in diff.lines() {
        let Some(rest) = line.strip_prefix("@@ -") else {
            if let Some(old) = line.strip_prefix('-') {
                if !line.starts_with("---") {
                    if let Some(h) = hunks.last_mut() {
                        h.old.push(old.to_string());
                    }
                }
            }
            continue;
        };
        let Some((old, rest)) = rest.split_once(" +") else {
            continue;
        };
        let Some((new, _)) = rest.split_once(" @@") else {
            continue;
        };
        let range = |s: &str| -> Option<(usize, usize)> {
            match s.split_once(',') {
                Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
                None => Some((s.parse().ok()?, 1)),
            }
        };
        let (Some((_, old_len)), Some((new_start, new_len))) = (range(old), range(new)) else {
            continue;
        };
        let (kind, row, rows) = if new_len == 0 {
            // `+c,0`: the lines were removed after line c (c is 0 at the top).
            (HunkKind::Deleted, new_start, 0)
        } else if old_len == 0 {
            (HunkKind::Added, new_start - 1, new_len)
        } else {
            (HunkKind::Modified, new_start - 1, new_len)
        };
        hunks.push(Hunk {
            row,
            rows,
            kind,
            old: Vec::new(),
        });
    }
    hunks
}

/// One commit of a history (`git/history/*`, `git/file-history`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub short_id: String,
    pub author: String,
    /// ISO 8601, as `%aI` prints it.
    pub date: String,
    pub summary: String,
    /// The parents' full ids (`%P`): none for a root, two or more for a merge.
    pub parents: Vec<String>,
}

/// Who last changed one line (`git/toggle-blame`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameLine {
    pub short_id: String,
    pub author: String,
    /// `author-time`: unix seconds as parsed; `Repo::blame` replaces it
    /// with the local time (`2025-12-31T18:00`).
    pub date: String,
    /// `author-tz`: `+0100`.
    pub tz: String,
    pub summary: String,
    /// An uncommitted line (the all-zero commit).
    pub uncommitted: bool,
    /// `author-time`, unix seconds, kept once `date` is local (the bar's
    /// fade by age; `blame::BlameLine::date_label`).
    pub time: i64,
}

/// Five NUL-ended fields; the date in the machine's zone, as Fleet shows it
/// (the fixture's `2026-01-01T00:00:00Z` commit reads `18:00 Dec 31, 2025`
/// in Fleet's rows, ninth pass).
const LOG_FORMAT: &str = "--format=%H%x00%h%x00%an%x00%ad%x00%s%x00%P%x00";
const LOG_DATE: &str = "--date=format-local:%Y-%m-%dT%H:%M:%S";

impl Repo {
    /// The newest `limit` commits of the repository, or of one file.
    pub fn history(&self, path: Option<&Path>, limit: usize) -> Result<Vec<Commit>> {
        self.history_of(None, path, limit)
    }

    /// The same on another branch (the History tool's branch chip); None
    /// is HEAD.
    pub fn history_of(
        &self,
        branch: Option<&str>,
        path: Option<&Path>,
        limit: usize,
    ) -> Result<Vec<Commit>> {
        let limit = format!("-n{limit}");
        let mut args = vec!["log", LOG_FORMAT, LOG_DATE, &limit];
        if let Some(branch) = branch {
            args.push(branch);
        }
        let rel;
        if let Some(path) = path {
            rel = self.relative(path);
            args.push("--follow");
            args.push("--");
            args.push(&rel);
        }
        let out = git(&self.root, &args)?;
        Ok(parse_log(&String::from_utf8_lossy(&out)))
    }

    /// One entry per line of the file as it is on disk, each commit's
    /// time in the machine's zone (`2026-01-01T00:00`).
    pub fn blame(&self, path: &Path) -> Result<Vec<BlameLine>> {
        let rel = self.relative(path);
        let out = git(&self.root, &["blame", "--line-porcelain", "--", &rel])?;
        let mut lines = parse_blame(&String::from_utf8_lossy(&out));
        let mut ids: Vec<String> = lines
            .iter()
            .filter(|l| !l.uncommitted)
            .map(|l| l.short_id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        if !ids.is_empty() {
            let mut args = vec![
                "log",
                "--no-walk=unsorted",
                "--format=%h%x00%ad%x00",
                "--date=format-local:%Y-%m-%dT%H:%M",
            ];
            args.extend(ids.iter().map(String::as_str));
            if let Ok(out) = git(&self.root, &args) {
                let text = String::from_utf8_lossy(&out);
                let mut fields = text.split('\0').map(|s| s.trim_start_matches('\n'));
                let mut days: HashMap<String, String> = HashMap::new();
                while let (Some(id), Some(day)) = (fields.next(), fields.next()) {
                    if id.is_empty() {
                        break;
                    }
                    days.insert(id.to_string(), day.to_string());
                }
                for line in &mut lines {
                    if let Some(day) = days.get(&line.short_id) {
                        line.date = day.clone();
                    }
                }
            }
        }
        Ok(lines)
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }
}

/// A local branch (`git branch`), for the branch tag's menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    /// Ahead of and behind its upstream, when it has one.
    pub upstream: Option<AheadBehind>,
}

impl Repo {
    /// The local branches, the checked-out one marked.
    pub fn branches(&self) -> Result<Vec<Branch>> {
        let out = git(
            &self.root,
            &[
                "branch",
                "--format=%(refname:short)%00%(HEAD)%00%(upstream:short)",
            ],
        )?;
        let text = String::from_utf8_lossy(&out);
        let mut branches = Vec::new();
        for line in text.lines() {
            let mut parts = line.split('\0');
            let (Some(name), Some(head), Some(upstream)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let upstream = if upstream.is_empty() {
                None
            } else {
                let range = format!("{name}...{upstream}");
                git(&self.root, &["rev-list", "--left-right", "--count", &range])
                    .ok()
                    .and_then(|o| parse_ahead_behind(&String::from_utf8_lossy(&o)))
            };
            branches.push(Branch {
                name: name.to_string(),
                current: head == "*",
                upstream,
            });
        }
        Ok(branches)
    }

    /// `git checkout <branch>`.
    pub fn checkout(&self, branch: &str) -> Result<()> {
        git(&self.root, &["checkout", "--quiet", branch]).map(|_| ())
    }
}

/// Commits ahead of and behind the upstream branch (`git.autoFetch` feeds
/// this: "incoming/outgoing commits in the Git panel").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AheadBehind {
    pub ahead: usize,
    pub behind: usize,
}

impl Repo {
    /// `git fetch` from every remote, quietly; the work of `git.autoFetch`.
    pub fn fetch(&self) -> Result<()> {
        git(&self.root, &["fetch", "--all", "--quiet"]).map(|_| ())
    }

    /// How far HEAD is from its upstream; None without an upstream.
    pub fn ahead_behind(&self) -> Option<AheadBehind> {
        let out = git(
            &self.root,
            &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
        )
        .ok()?;
        parse_ahead_behind(&String::from_utf8_lossy(&out))
    }

    /// The upstream branch's short name (`origin/main`), if HEAD has one.
    pub fn upstream(&self) -> Option<String> {
        let out = git(
            &self.root,
            &[
                "rev-parse",
                "--abbrev-ref",
                "--symbolic-full-name",
                "@{upstream}",
            ],
        )
        .ok()?;
        let name = String::from_utf8_lossy(&out).trim().to_string();
        (!name.is_empty()).then_some(name)
    }

    /// `git/push`: to the upstream, or with `--set-upstream origin <branch>`
    /// when there is none yet (the Git tool's "Push N commits to a new
    /// remote branch"). Returns what git printed.
    pub fn push(&self) -> Result<String> {
        if self.upstream().is_some() {
            return git_report(&self.root, &["push"]);
        }
        let branch = self
            .branch()
            .ok_or_else(|| anyhow::anyhow!("no branch to push"))?;
        git_report(&self.root, &["push", "--set-upstream", "origin", &branch])
    }

    /// `git/pull`. Returns what git printed.
    pub fn pull(&self) -> Result<String> {
        git_report(&self.root, &["pull"])
    }

    /// The file's text in HEAD, or None when HEAD does not have the path
    /// (an added or untracked file).
    pub fn head_text(&self, path: &Path) -> Option<String> {
        let spec = format!("HEAD:{}", self.relative(path));
        let out = git(&self.root, &["show", &spec]).ok()?;
        Some(String::from_utf8_lossy(&out).into_owned())
    }

    /// `git/revert` on one changed file: HEAD's version comes back for a
    /// tracked file (index and work tree alike), a rename is undone, and a
    /// new file leaves the index and goes to the system trash (Fleet deletes
    /// without a dialog elsewhere; the trash keeps WEEP's revert recoverable).
    pub fn revert(&self, entry: &StatusEntry) -> Result<()> {
        let rel = self.relative(&entry.path);
        match entry.status {
            Status::Untracked => trash_file(&entry.path),
            Status::Added => {
                git(
                    &self.root,
                    &[LITERAL, "rm", "--quiet", "--cached", "--force", "--", &rel],
                )?;
                trash_file(&entry.path)
            }
            Status::Renamed => {
                let old = entry
                    .old_path
                    .as_ref()
                    .map(|p| self.relative(p))
                    .ok_or_else(|| anyhow::anyhow!("a rename without its old path"))?;
                git(&self.root, &[LITERAL, "reset", "--quiet", "--", &old, &rel])?;
                git(
                    &self.root,
                    &[LITERAL, "checkout", "--quiet", "HEAD", "--", &old],
                )?;
                if entry.path.exists() {
                    trash_file(&entry.path)?;
                }
                Ok(())
            }
            Status::Modified | Status::Deleted | Status::Conflict => {
                let _ = git(&self.root, &[LITERAL, "reset", "--quiet", "--", &rel]);
                git(
                    &self.root,
                    &[LITERAL, "checkout", "--quiet", "HEAD", "--", &rel],
                )
                .map(|_| ())
            }
            Status::Ignored => Ok(()),
        }
    }
}

fn trash_file(path: &Path) -> Result<()> {
    trash::delete(path).with_context(|| format!("trash {}", path.display()))
}

/// Runs git for its report (push and pull write theirs to stderr), failing
/// with that report when the command does.
fn git_report(dir: &Path, args: &[&str]) -> Result<String> {
    let output = git_command(dir, args)
        .output()
        .with_context(|| format!("git {}", args.join(" ")))?;
    let mut text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !err.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&err);
    }
    if output.status.success() {
        Ok(text)
    } else {
        anyhow::bail!("git {}: {text}", args.join(" "))
    }
}

/// `git <args>` with `input` on its standard input (`git apply -`).
fn git_stdin(dir: &Path, args: &[&str], input: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = git_command(dir, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("git {}", args.join(" ")))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input)?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        anyhow::bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

// ---- single hunks: staging, unstaging and reverting one change ---------------------

/// One file's part of a unified diff, kept byte for byte as git printed it
/// (a CRLF line keeps its CR, `\ No newline at end of file` stays after its
/// line), so that some of its hunks can be fed back to `git apply`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePatch {
    /// The lines before the first hunk (`diff --git`, `index`, the modes,
    /// `---`, `+++`), each with its newline.
    pub header: Vec<Vec<u8>>,
    pub hunks: Vec<PatchHunk>,
}

/// One `@@ -a,b +c,d @@` hunk and its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchHunk {
    /// As git numbers them: 1-based starts, and for an empty side the line
    /// before the change (0 at the top).
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
    /// The body as git printed it, newlines included.
    pub lines: Vec<Vec<u8>>,
}

/// Zero-based rows from git's numbering; an empty side is the empty range
/// at the row the change sits before.
fn zero_based(start: usize, len: usize) -> Range<usize> {
    if len == 0 {
        start..start
    } else {
        start - 1..start - 1 + len
    }
}

impl PatchHunk {
    /// The rows of the old side, zero-based.
    pub fn old_rows(&self) -> Range<usize> {
        zero_based(self.old_start, self.old_len)
    }

    /// The rows of the new side, zero-based.
    pub fn new_rows(&self) -> Range<usize> {
        zero_based(self.new_start, self.new_len)
    }
}

/// Parses `@@ -a[,b] +c[,d] @@…` into (a, b, c, d).
fn parse_hunk_header(line: &[u8]) -> Option<(usize, usize, usize, usize)> {
    let text = std::str::from_utf8(line.strip_prefix(b"@@ -")?).ok()?;
    let (old, rest) = text.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let range = |s: &str| -> Option<(usize, usize)> {
        match s.split_once(',') {
            Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
            None => Some((s.parse().ok()?, 1)),
        }
    };
    let (a, b) = range(old)?;
    let (c, d) = range(new)?;
    Some((a, b, c, d))
}

/// Splits a unified diff into its files, each from its `diff --git` line.
pub fn parse_patches(diff: &[u8]) -> Vec<FilePatch> {
    let mut files: Vec<FilePatch> = Vec::new();
    for line in diff.split_inclusive(|&b| b == b'\n') {
        if line.starts_with(b"diff --git ") {
            files.push(FilePatch {
                header: vec![line.to_vec()],
                hunks: Vec::new(),
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if line.starts_with(b"@@ -") {
            if let Some((old_start, old_len, new_start, new_len)) = parse_hunk_header(line) {
                file.hunks.push(PatchHunk {
                    old_start,
                    old_len,
                    new_start,
                    new_len,
                    lines: Vec::new(),
                });
                continue;
            }
        }
        match file.hunks.last_mut() {
            Some(hunk) => hunk.lines.push(line.to_vec()),
            None => file.header.push(line.to_vec()),
        }
    }
    files
}

/// A path as git quotes it in a patch header: always in double quotes, with
/// C escapes for the quote, the backslash and control bytes and octal for
/// every byte past ASCII (which `git apply` reads back), so that spaces,
/// tabs and non-ASCII names survive.
pub fn quote_path(path: &str) -> String {
    let mut out = String::from("\"");
    for &b in path.as_bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out.push('"');
    out
}

impl FilePatch {
    /// The patch creates the file (`new file mode`).
    pub fn is_creation(&self) -> bool {
        self.header.iter().any(|l| l.starts_with(b"new file mode"))
    }

    /// The patch deletes the file (`deleted file mode`).
    pub fn is_deletion(&self) -> bool {
        self.header
            .iter()
            .any(|l| l.starts_with(b"deleted file mode"))
    }

    /// A patch of only the hunks `keep` (indices, in order) for `git apply
    /// --unidiff-zero`, its new sides renumbered as if the others were not
    /// there. A creation or deletion (one hunk: the whole file) keeps git's
    /// header; any other change gets a plain header on `path` (relative to
    /// the work tree, `/`-separated), so a rename's or a mode change's hunk
    /// applies as a change of content alone.
    pub fn subset(&self, keep: &[usize], path: &str) -> Vec<u8> {
        let mut out = Vec::new();
        if self.is_creation() || self.is_deletion() {
            for line in &self.header {
                out.extend_from_slice(line);
            }
        } else {
            let a = quote_path(&format!("a/{path}"));
            let b = quote_path(&format!("b/{path}"));
            out.extend_from_slice(format!("diff --git {a} {b}\n--- {a}\n+++ {b}\n").as_bytes());
        }
        let mut delta: isize = 0;
        for (ix, hunk) in self.hunks.iter().enumerate() {
            if !keep.contains(&ix) {
                continue;
            }
            let before = if hunk.old_len == 0 {
                hunk.old_start
            } else {
                hunk.old_start - 1
            };
            let new_start = (before as isize + delta) as usize + usize::from(hunk.new_len > 0);
            out.extend_from_slice(
                format!(
                    "@@ -{},{} +{},{} @@\n",
                    hunk.old_start, hunk.old_len, new_start, hunk.new_len
                )
                .as_bytes(),
            );
            for line in &hunk.lines {
                out.extend_from_slice(line);
            }
            if hunk.lines.last().is_some_and(|l| !l.ends_with(b"\n")) {
                // The diff's last line came without one; `git apply` wants it.
                out.push(b'\n');
            }
            delta += hunk.new_len as isize - hunk.old_len as isize;
        }
        out
    }
}

/// One change the Changed Files tab shows: a run of changed rows between
/// HEAD's text (`old`) and the work tree's (`new`), zero-based; an empty
/// side is the empty range at the row the change sits before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// The changes of a line diff: each run of removed and added rows.
pub fn changes_from_ops(ops: &[LineOp]) -> Vec<Change> {
    let mut changes: Vec<Change> = Vec::new();
    let (mut o, mut n) = (0, 0);
    let mut open = false;
    for op in ops {
        match *op {
            LineOp::Keep(a, b) => {
                open = false;
                o = a + 1;
                n = b + 1;
            }
            LineOp::Remove(a) => {
                if !open {
                    changes.push(Change {
                        old: a..a,
                        new: n..n,
                    });
                    open = true;
                }
                if let Some(c) = changes.last_mut() {
                    c.old.end = a + 1;
                }
                o = a + 1;
            }
            LineOp::Add(b) => {
                if !open {
                    changes.push(Change {
                        old: o..o,
                        new: b..b,
                    });
                    open = true;
                }
                if let Some(c) = changes.last_mut() {
                    c.new.end = b + 1;
                }
                n = b + 1;
            }
        }
    }
    changes
}

/// Whether two row ranges meet: overlapping rows, or an empty range (a
/// place between rows) at or inside the other's ends.
pub fn ranges_touch(a: &Range<usize>, b: &Range<usize>) -> bool {
    match (a.is_empty(), b.is_empty()) {
        (false, false) => a.start < b.end && b.start < a.end,
        (true, true) => a.start == b.start,
        (true, false) => b.start <= a.start && a.start <= b.end,
        (false, true) => a.start <= b.start && b.start <= a.end,
    }
}

/// `new` with one change reverted: its rows of `new` take `old`'s rows
/// back (the old side's "»" in the Changed Files tab, which edits the
/// document, not the file: the git probe's hunk-05). Rows are `\n`-split
/// as the tab numbers them, the empty row after a final newline included;
/// a CR before a newline is dropped, as the document holds LF.
pub fn revert_change(old: &str, new: &str, change: &Change) -> String {
    let old = old.replace("\r\n", "\n");
    let new = new.replace("\r\n", "\n");
    let old_rows: Vec<&str> = old.split('\n').collect();
    let mut rows: Vec<&str> = new.split('\n').collect();
    let clamp = |r: &Range<usize>, len: usize| r.start.min(len)..r.end.min(len);
    let from = clamp(&change.old, old_rows.len());
    let to = clamp(&change.new, rows.len());
    rows.splice(to, old_rows[from].iter().copied());
    rows.join("\n")
}

/// `git diff-tree -z --name-status` as entries (committed: neither staged
/// nor unstaged): `M\0path\0`, `R100\0old\0new\0`.
pub fn parse_name_status(out: &[u8], root: &Path) -> Vec<StatusEntry> {
    let mut fields = out
        .split(|b| *b == 0)
        .map(|f| String::from_utf8_lossy(f).into_owned());
    let mut entries = Vec::new();
    while let Some(code) = fields.next() {
        let Some(kind) = code.chars().next() else {
            continue;
        };
        let Some(first) = fields.next() else {
            break;
        };
        let (old_path, path) = if matches!(kind, 'R' | 'C') {
            match fields.next() {
                Some(new) => (Some(root.join(&first)), new),
                None => break,
            }
        } else {
            (None, first)
        };
        let status = match kind {
            'A' | 'C' => Status::Added,
            'D' => Status::Deleted,
            'R' => Status::Renamed,
            _ => Status::Modified,
        };
        entries.push(StatusEntry {
            path: root.join(path),
            status,
            staged: false,
            unstaged: false,
            old_path,
        });
    }
    entries
}

/// How much of a change the index holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Staging {
    Unstaged,
    Staged,
    /// Some of it is staged, some not.
    Partly,
}

/// A changed file's two diffs against the index, at git's finest grain
/// (`-U0`): HEAD to the index (what is staged) and the index to the work
/// tree (what is not).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexDiff {
    pub staged: Option<FilePatch>,
    pub unstaged: Option<FilePatch>,
    /// An untracked file: git diffs it against nothing, the whole file is
    /// one unstaged change.
    pub untracked: bool,
}

impl IndexDiff {
    /// The staged hunks within `old` (HEAD's rows).
    pub fn staged_in(&self, old: &Range<usize>) -> Vec<usize> {
        hunks_touching(self.staged.as_ref(), |h| ranges_touch(&h.old_rows(), old))
    }

    /// The unstaged hunks within `new` (the work tree's rows).
    pub fn unstaged_in(&self, new: &Range<usize>) -> Vec<usize> {
        hunks_touching(self.unstaged.as_ref(), |h| ranges_touch(&h.new_rows(), new))
    }

    /// How much of `change` is staged; None when neither diff has a hunk
    /// there (git paired the rows differently, or the file is binary).
    pub fn staging(&self, change: &Change) -> Option<Staging> {
        if self.untracked {
            return Some(Staging::Unstaged);
        }
        let staged = !self.staged_in(&change.old).is_empty();
        let unstaged = !self.unstaged_in(&change.new).is_empty();
        match (staged, unstaged) {
            (false, false) => None,
            (true, false) => Some(Staging::Staged),
            (false, true) => Some(Staging::Unstaged),
            (true, true) => Some(Staging::Partly),
        }
    }
}

fn hunks_touching(patch: Option<&FilePatch>, touch: impl Fn(&PatchHunk) -> bool) -> Vec<usize> {
    patch.map_or_else(Vec::new, |p| {
        p.hunks
            .iter()
            .enumerate()
            .filter(|(_, h)| touch(h))
            .map(|(ix, _)| ix)
            .collect()
    })
}

/// `git diff` for patches to apply: no colour, no external or textconv
/// driver, git's own `a/` `b/` prefixes whatever the user's config says,
/// paths taken literally.
const PATCH_DIFF: [&str; 8] = [
    LITERAL,
    "diff",
    "-U0",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

impl Repo {
    /// The file's staged and unstaged hunks. A rename's staged side is
    /// diffed from its old path, as the Changed Files tab shows it.
    pub fn index_diff(&self, entry: &StatusEntry) -> Result<IndexDiff> {
        if entry.status == Status::Untracked {
            return Ok(IndexDiff {
                untracked: true,
                ..IndexDiff::default()
            });
        }
        let rel = self.relative(&entry.path);
        let old = entry.old_path.as_ref().map(|p| self.relative(p));
        let mut args: Vec<&str> = PATCH_DIFF.to_vec();
        args.push("--cached");
        if old.is_some() {
            args.push("-M");
        }
        args.extend(["--", &rel]);
        if let Some(old) = &old {
            args.push(old);
        }
        let staged = parse_patches(&git(&self.root, &args)?);
        // Without the rename found, the old path's deletion comes too.
        let staged = if staged.len() > 1 {
            staged.into_iter().find(|p| !p.is_deletion())
        } else {
            staged.into_iter().next()
        };
        let mut args: Vec<&str> = PATCH_DIFF.to_vec();
        args.extend(["--", &rel]);
        let unstaged = parse_patches(&git(&self.root, &args)?).into_iter().next();
        Ok(IndexDiff {
            staged,
            unstaged,
            untracked: false,
        })
    }

    /// Stages the unstaged hunks within `change` (`git apply --cached`); an
    /// untracked file is added whole, as its one change is the file.
    pub fn stage_hunk(&self, entry: &StatusEntry, change: &Change) -> Result<()> {
        let diff = self.index_diff(entry)?;
        if diff.untracked {
            return self.stage(std::slice::from_ref(&entry.path));
        }
        let (Some(patch), keep) = (&diff.unstaged, diff.unstaged_in(&change.new)) else {
            return Ok(());
        };
        self.apply_hunks(entry, patch, &keep, &["--cached"])
    }

    /// Takes the staged hunks within `change` out of the index (`git apply
    /// --cached --reverse`); the work tree keeps them.
    pub fn unstage_hunk(&self, entry: &StatusEntry, change: &Change) -> Result<()> {
        let diff = self.index_diff(entry)?;
        let (Some(patch), keep) = (&diff.staged, diff.staged_in(&change.old)) else {
            return Ok(());
        };
        self.apply_hunks(entry, patch, &keep, &["--cached", "--reverse"])
    }

    /// Puts HEAD's rows back for `change`, in the index and the work tree:
    /// its staged part is unstaged, then the whole is reversed on disk. A
    /// new file is one change, so it is reverted whole ([`Repo::revert`]).
    pub fn revert_hunk(&self, entry: &StatusEntry, change: &Change) -> Result<()> {
        if matches!(entry.status, Status::Untracked | Status::Added) {
            return self.revert(entry);
        }
        self.unstage_hunk(entry, change)?;
        let diff = self.index_diff(entry)?;
        let (Some(patch), keep) = (&diff.unstaged, diff.unstaged_in(&change.new)) else {
            return Ok(());
        };
        self.apply_hunks(entry, patch, &keep, &["--reverse"])
    }

    fn apply_hunks(
        &self,
        entry: &StatusEntry,
        patch: &FilePatch,
        keep: &[usize],
        flags: &[&str],
    ) -> Result<()> {
        if keep.is_empty() {
            return Ok(());
        }
        let bytes = patch.subset(keep, &self.relative(&entry.path));
        let mut args = vec!["apply", "--unidiff-zero", "--whitespace=nowarn"];
        args.extend_from_slice(flags);
        args.push("-");
        git_stdin(&self.root, &args, &bytes)
    }
}

// ---- line diffs, for the Changed Files tab -----------------------------------------

/// One row of a line diff: both texts keep the line, or one side alone has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineOp {
    /// The old row and the new row that match.
    Keep(usize, usize),
    /// A row only the old text has.
    Remove(usize),
    /// A row only the new text has.
    Add(usize),
}

/// Past this many edits the two texts count as wholly replaced.
const MAX_EDITS: usize = 1000;

/// A line diff of `old` against `new` (Myers' O(ND) algorithm, the edit
/// script git itself prints), in row order.
pub fn diff_lines<T: PartialEq>(old: &[T], new: &[T]) -> Vec<LineOp> {
    let n = old.len() as isize;
    let m = new.len() as isize;
    let max = (n + m) as usize;
    if max == 0 {
        return Vec::new();
    }
    // k runs -d..=d with d ≤ max; one spare slot each side keeps k ± 1 in range.
    let offset = max as isize + 1;
    let mut v = vec![0isize; 2 * max + 3];
    // For each round d, the frontier before it over k in -d-1..=d+1.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut reached = None;
    'rounds: for d in 0..=max.min(MAX_EDITS) {
        let d = d as isize;
        let lo = (offset - d - 1) as usize;
        let hi = (offset + d + 1) as usize;
        trace.push(v[lo..=hi].to_vec());
        let mut k = -d;
        while k <= d {
            let idx = (k + offset) as usize;
            let mut x = if k == -d || (k != d && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && old[x as usize] == new[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x >= n && y >= m {
                reached = Some(d);
                break 'rounds;
            }
            k += 2;
        }
    }
    let Some(last) = reached else {
        let mut ops: Vec<LineOp> = (0..old.len()).map(LineOp::Remove).collect();
        ops.extend((0..new.len()).map(LineOp::Add));
        return ops;
    };
    let mut ops = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..=last).rev() {
        let v = &trace[d as usize];
        let at = |k: isize| v[(k + d + 1) as usize];
        let k = x - y;
        let prev_k = if k == -d || (k != d && at(k - 1) < at(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let (prev_x, prev_y) = if d == 0 {
            (0, 0)
        } else {
            let px = at(prev_k);
            (px, px - prev_k)
        };
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push(LineOp::Keep(x as usize, y as usize));
        }
        if d > 0 {
            if x == prev_x {
                ops.push(LineOp::Add(prev_y as usize));
            } else {
                ops.push(LineOp::Remove(prev_x as usize));
            }
            x = prev_x;
            y = prev_y;
        }
    }
    ops.reverse();
    ops
}

// ---- dates, as Fleet prints them ---------------------------------------------------

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `+0100` → seconds east of UTC.
fn tz_seconds(tz: &str) -> i64 {
    let (sign, digits) = match tz.chars().next() {
        Some('-') => (-1, &tz[1..]),
        Some('+') => (1, &tz[1..]),
        _ => (1, tz),
    };
    let hours: i64 = digits.get(..2).and_then(|h| h.parse().ok()).unwrap_or(0);
    let minutes: i64 = digits.get(2..4).and_then(|m| m.parse().ok()).unwrap_or(0);
    sign * (hours * 3600 + minutes * 60)
}

/// A unix time in the author's zone as the blame column shows it: `Dec 31, 2025`.
pub fn format_day(unix: i64, tz: &str) -> String {
    let local = unix + tz_seconds(tz);
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    format!("{} {d}, {y}", MONTHS[(m - 1) as usize])
}

/// An ISO 8601 date (`%aI`) as the commit rows show it: `18:00 Dec 31, 2025`.
pub fn format_iso(iso: &str) -> String {
    let (date, rest) = iso.split_once('T').unwrap_or((iso, ""));
    let mut parts = date.split('-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return iso.to_string();
    };
    let month = m
        .parse::<usize>()
        .ok()
        .and_then(|m| MONTHS.get(m.wrapping_sub(1)))
        .copied()
        .unwrap_or(m);
    let day = d.trim_start_matches('0');
    let time = rest.get(..5).unwrap_or("");
    if time.is_empty() {
        format!("{month} {day}, {y}")
    } else {
        format!("{time} {month} {day}, {y}")
    }
}

/// Parses `git rev-list --left-right --count HEAD...@{upstream}`: `ahead\tbehind`.
pub fn parse_ahead_behind(out: &str) -> Option<AheadBehind> {
    let mut parts = out.split_whitespace();
    let ahead = parts.next()?.parse().ok()?;
    let behind = parts.next()?.parse().ok()?;
    Some(AheadBehind { ahead, behind })
}

/// Parses `git log` printed with [`LOG_FORMAT`]: six NUL-ended fields per
/// commit, the last the parents separated by spaces.
pub fn parse_log(out: &str) -> Vec<Commit> {
    let mut fields = out.split('\0').map(|s| s.trim_start_matches('\n'));
    let mut commits = Vec::new();
    while let (Some(id), Some(short_id), Some(author), Some(date), Some(summary), Some(parents)) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) {
        if id.is_empty() {
            break;
        }
        commits.push(Commit {
            id: id.to_string(),
            short_id: short_id.to_string(),
            author: author.to_string(),
            date: date.to_string(),
            summary: summary.to_string(),
            parents: parents.split_whitespace().map(str::to_string).collect(),
        });
    }
    commits
}

/// Parses `git blame --line-porcelain`: a header line `<sha> <orig> <final>
/// [<count>]`, then `key value` lines, then the line itself after a tab.
pub fn parse_blame(out: &str) -> Vec<BlameLine> {
    let mut lines = Vec::new();
    let mut current: Option<BlameLine> = None;
    for line in out.lines() {
        if let Some(text) = line.strip_prefix('\t') {
            let _ = text;
            if let Some(entry) = current.take() {
                lines.push(entry);
            }
            continue;
        }
        match &mut current {
            None => {
                let sha = line.split(' ').next().unwrap_or("");
                if sha.len() < 7 {
                    continue;
                }
                current = Some(BlameLine {
                    short_id: sha[..7].to_string(),
                    author: String::new(),
                    date: String::new(),
                    tz: "+0000".to_string(),
                    summary: String::new(),
                    uncommitted: sha.bytes().all(|b| b == b'0'),
                    time: 0,
                });
            }
            Some(entry) => {
                if let Some(v) = line.strip_prefix("author ") {
                    entry.author = v.to_string();
                } else if let Some(v) = line.strip_prefix("author-time ") {
                    entry.date = v.to_string();
                    entry.time = v.trim().parse().unwrap_or(0);
                } else if let Some(v) = line.strip_prefix("author-tz ") {
                    entry.tz = v.to_string();
                } else if let Some(v) = line.strip_prefix("summary ") {
                    entry.summary = v.to_string();
                }
            }
        }
    }
    lines
}

/// Parses `git status --porcelain=v1 -z`: `XY path\0`, and for a rename or
/// copy `XY new\0old\0`.
pub fn parse_status(out: &[u8], root: &Path) -> HashMap<PathBuf, Status> {
    parse_status_entries(out, root)
        .into_iter()
        .map(|e| (e.path, e.status))
        .collect()
}

/// The same, keeping the index column and a rename's old path.
pub fn parse_status_entries(out: &[u8], root: &Path) -> Vec<StatusEntry> {
    let mut entries = Vec::new();
    let mut fields = out.split(|&b| b == 0);
    while let Some(entry) = fields.next() {
        if entry.len() < 4 {
            continue;
        }
        let (x, y) = (entry[0], entry[1]);
        let path = String::from_utf8_lossy(&entry[3..]).to_string();
        let old_path = if matches!(x, b'R' | b'C') {
            fields
                .next()
                .map(|old| root.join(String::from_utf8_lossy(old).to_string()))
        } else {
            None
        };
        if let Some(status) = Status::from_xy(x, y) {
            // Staged: the index column holds a change (not `?` or `!`).
            // An unmerged path has none staged: its columns say what each
            // side did, and the index holds its stages until it is resolved.
            let conflict = status == Status::Conflict;
            let staged = !conflict && !matches!(x, b' ' | b'?' | b'!');
            // The work tree column likewise (`?` is an untracked file).
            let unstaged = conflict || !matches!(y, b' ' | b'!');
            entries.push(StatusEntry {
                path: root.join(path),
                status,
                staged,
                unstaged,
                old_path,
            });
        }
    }
    entries
}

impl Repo {
    /// Every changed file with its index state, for the Git tool.
    pub fn status_entries(&self) -> Result<Vec<StatusEntry>> {
        let out = git(
            &self.root,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        )?;
        Ok(parse_status_entries(&out, &self.root))
    }

    /// `git add` on the paths (the Git tool's checkboxes).
    pub fn stage(&self, paths: &[PathBuf]) -> Result<()> {
        let rels: Vec<String> = paths.iter().map(|p| self.relative(p)).collect();
        let mut args = vec![LITERAL, "add", "--"];
        args.extend(rels.iter().map(String::as_str));
        git(&self.root, &args).map(|_| ())
    }

    /// `git reset` on the paths.
    pub fn unstage(&self, paths: &[PathBuf]) -> Result<()> {
        let rels: Vec<String> = paths.iter().map(|p| self.relative(p)).collect();
        let mut args = vec![LITERAL, "reset", "--quiet", "--"];
        args.extend(rels.iter().map(String::as_str));
        git(&self.root, &args).map(|_| ())
    }

    /// `git commit -m` with what the index holds.
    pub fn commit(&self, message: &str) -> Result<()> {
        git(&self.root, &["commit", "--quiet", "-m", message]).map(|_| ())
    }

    /// The Git tool's "Amend Commit": `git commit --amend` with what the
    /// index holds and `message` in place of the last commit's.
    pub fn commit_amend(&self, message: &str) -> Result<()> {
        git(
            &self.root,
            &[
                "commit",
                "--quiet",
                "--amend",
                "--allow-empty",
                "-m",
                message,
            ],
        )
        .map(|_| ())
    }

    /// The files the last commit changed, for the Git tool's "Changes from
    /// HEAD" while "Amend Commit" is on (`git diff-tree`, renames found).
    pub fn head_changes(&self) -> Result<Vec<StatusEntry>> {
        let out = git(
            &self.root,
            &[
                "diff-tree",
                "--root",
                "--no-commit-id",
                "-r",
                "-M",
                "-z",
                "--name-status",
                "HEAD",
            ],
        )?;
        Ok(parse_name_status(&out, &self.root))
    }

    /// The last commit's whole message (what "Amend Commit" puts in the
    /// commit field), without its trailing newlines; None before the first.
    pub fn last_commit_message(&self) -> Option<String> {
        let out = git(&self.root, &["log", "-1", "--format=%B"]).ok()?;
        Some(String::from_utf8_lossy(&out).trim_end().to_string())
    }

    /// How many commits HEAD has (the "unsynced" count without an upstream).
    pub fn commit_count(&self) -> usize {
        git(&self.root, &["rev-list", "--count", "HEAD"])
            .ok()
            .and_then(|o| String::from_utf8_lossy(&o).trim().parse().ok())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_keeps_the_callers_spelling() {
        // A mapped drive: git prints the UNC path, the workspace is `Z:`.
        let dir = Path::new(if cfg!(windows) {
            "Z:\\repos\\weep"
        } else {
            "/mnt/z/repos/weep"
        });
        assert_eq!(root_spelled_like(dir, "//server/share/repos/weep", ""), dir);
        let sub = dir.join("crates").join("weep");
        assert_eq!(
            root_spelled_like(&sub, "//server/share/repos/weep", "crates/weep/"),
            dir
        );
        // Components that do not line up fall back to git's answer.
        assert_eq!(
            root_spelled_like(dir, "//server/share/elsewhere", ""),
            PathBuf::from("//server/share/elsewhere")
        );
        assert_eq!(
            root_spelled_like(dir, "//server/share/repos/weep", "deeper/than/dir/"),
            PathBuf::from("//server/share/repos/weep")
        );
    }

    #[test]
    fn parses_porcelain_entries() {
        let out = b" M README.md\0A  src/added.rs\0R  src/renamed.rs\0src/old.rs\0?? notes.txt\0UU both.rs\0D  gone.rs\0";
        let root = Path::new("/w");
        let s = parse_status(out, root);
        assert_eq!(s[&root.join("README.md")], Status::Modified);
        assert_eq!(s[&root.join("src/added.rs")], Status::Added);
        assert_eq!(s[&root.join("src/renamed.rs")], Status::Renamed);
        assert!(!s.contains_key(&root.join("src/old.rs")));
        assert_eq!(s[&root.join("notes.txt")], Status::Untracked);
        assert_eq!(s[&root.join("both.rs")], Status::Conflict);
        assert_eq!(s[&root.join("gone.rs")], Status::Deleted);
        assert_eq!(s.len(), 6);
        let entries = parse_status_entries(out, root);
        let readme = entries
            .iter()
            .find(|e| e.path == root.join("README.md"))
            .unwrap();
        assert!(!readme.staged);
        let added = entries
            .iter()
            .find(|e| e.path == root.join("src/added.rs"))
            .unwrap();
        assert!(added.staged);
        let renamed = entries
            .iter()
            .find(|e| e.path == root.join("src/renamed.rs"))
            .unwrap();
        assert_eq!(renamed.old_path, Some(root.join("src/old.rs")));
        assert!(
            !entries
                .iter()
                .find(|e| e.path == root.join("notes.txt"))
                .unwrap()
                .staged
        );
    }

    #[test]
    fn a_file_half_staged_is_neither_checked_nor_empty() {
        // A single hunk staged, then the rest; an untracked file; a file
        // staged whole; one with nothing staged.
        let out = b"MM part.txt\0?? new.txt\0M  all.txt\0 M none.txt\0AM added.txt\0";
        let root = Path::new("/w");
        let entries = parse_status_entries(out, root);
        let of = |name: &str| {
            let e = entries.iter().find(|e| e.path == root.join(name)).unwrap();
            (e.staged, e.unstaged, e.fully_staged())
        };
        assert_eq!(of("part.txt"), (true, true, false));
        assert_eq!(of("added.txt"), (true, true, false));
        assert_eq!(of("new.txt"), (false, true, false));
        assert_eq!(of("all.txt"), (true, false, true));
        assert_eq!(of("none.txt"), (false, true, false));
    }

    #[test]
    fn folds_the_columns() {
        assert_eq!(Status::from_xy(b'M', b' '), Some(Status::Modified));
        assert_eq!(Status::from_xy(b' ', b'T'), Some(Status::Modified));
        assert_eq!(Status::from_xy(b'A', b'M'), Some(Status::Added));
        assert_eq!(Status::from_xy(b' ', b'D'), Some(Status::Deleted));
        assert_eq!(Status::from_xy(b'!', b'!'), Some(Status::Ignored));
        assert_eq!(Status::from_xy(b' ', b' '), None);
    }

    #[test]
    fn parses_hunk_headers() {
        let diff = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n@@ -3,0 +4,2 @@\n+x\n+y\n@@ -8,2 +10,0 @@\n-p\n-q\n@@ -12,3 +12,4 @@\n";
        let hunks = parse_hunks(diff);
        assert_eq!(
            hunks,
            vec![
                Hunk {
                    row: 0,
                    rows: 1,
                    kind: HunkKind::Modified,
                    old: vec!["a".to_string()],
                },
                Hunk {
                    row: 3,
                    rows: 2,
                    kind: HunkKind::Added,
                    old: vec![],
                },
                Hunk {
                    row: 10,
                    rows: 0,
                    kind: HunkKind::Deleted,
                    old: vec!["p".to_string(), "q".to_string()],
                },
                Hunk {
                    row: 11,
                    rows: 4,
                    kind: HunkKind::Modified,
                    old: vec![],
                },
            ]
        );
        assert!(parse_hunks("").is_empty());
    }

    #[test]
    fn rows_from_hunks() {
        let hunks = vec![
            Hunk {
                row: 1,
                rows: 1,
                kind: HunkKind::Modified,
                old: vec!["b".to_string()],
            },
            Hunk {
                row: 3,
                rows: 0,
                kind: HunkKind::Deleted,
                old: vec!["d".to_string()],
            },
            Hunk {
                row: 3,
                rows: 2,
                kind: HunkKind::Added,
                old: vec![],
            },
        ];
        // old: a b c d e; new: a x c y z e
        assert_eq!(
            ops_from_hunks(&hunks, 5, 6),
            Some(vec![
                LineOp::Keep(0, 0),
                LineOp::Remove(1),
                LineOp::Add(1),
                LineOp::Keep(2, 2),
                LineOp::Remove(3),
                LineOp::Add(3),
                LineOp::Add(4),
                LineOp::Keep(4, 5),
            ])
        );
        assert_eq!(ops_from_hunks(&hunks, 4, 6), None, "the old text is short");
        assert_eq!(
            ops_from_hunks(&[], 2, 2),
            Some(vec![LineOp::Keep(0, 0), LineOp::Keep(1, 1)])
        );
    }

    #[test]
    fn parses_log_and_blame() {
        let log = "abc123def\x00abc123d\x00Ada\x002026-11-02T10:00:00+01:00\x00First\x000f0f0f0f0 1234abcd\x00\n0f0f0f0f0\x000f0f0f0\x00Bo\x002026-11-01T09:00:00+01:00\x00Second line\x00\x00\n";
        let commits = parse_log(log);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].short_id, "abc123d");
        assert_eq!(commits[0].author, "Ada");
        assert_eq!(commits[1].summary, "Second line");
        assert_eq!(commits[0].parents, ["0f0f0f0f0", "1234abcd"], "a merge");
        assert!(commits[1].parents.is_empty(), "a root");
        assert!(parse_log("").is_empty());

        let blame = "abc123def4567890 1 1 1\nauthor Ada\nauthor-mail <a>\nauthor-time 1762074000\nauthor-tz +0100\nsummary First\nfilename f\n\tline one\n0000000000000000000000000000000000000000 2 2 1\nauthor Not Committed Yet\nauthor-time 1762074001\nsummary Version of f from f\nfilename f\n\tline two\n";
        let lines = parse_blame(blame);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].short_id, "abc123d");
        assert_eq!(lines[0].author, "Ada");
        assert_eq!(lines[0].date, "1762074000");
        assert_eq!(lines[0].tz, "+0100");
        assert_eq!(lines[0].summary, "First");
        assert!(!lines[0].uncommitted);
        assert_eq!(lines[0].time, 1_762_074_000);
        // Nov 2, 2025, seen a year later.
        let later = 1_762_074_000 + 400 * 86_400;
        assert_eq!(lines[0].date_label(later).as_deref(), Some("Nov 2, 2025"));
        assert!(lines[1].uncommitted);
        assert_eq!(lines[1].date_label(later), None);
    }

    #[test]
    fn formats_dates() {
        // 2025-12-31T18:00:00+01:00 is 17:00 UTC: 1767200400.
        assert_eq!(format_day(1_767_200_400, "+0100"), "Dec 31, 2025");
        assert_eq!(format_day(1_767_200_400, "+0000"), "Dec 31, 2025");
        // Just before midnight in Tokyo is the next day there.
        assert_eq!(format_day(1_767_200_400, "+0900"), "Jan 1, 2026");
        assert_eq!(format_day(0, "+0000"), "Jan 1, 1970");
        assert_eq!(format_day(-1, "+0000"), "Dec 31, 1969");
        assert_eq!(format_day(951_782_400, "+0000"), "Feb 29, 2000");
        assert_eq!(
            format_iso("2025-12-31T18:00:00+01:00"),
            "18:00 Dec 31, 2025"
        );
        assert_eq!(format_iso("2026-03-05"), "Mar 5, 2026");
        assert_eq!(format_iso("soon"), "soon");
    }

    #[test]
    fn diffs_lines() {
        let old = ["a", "b", "c", "d"];
        let new = ["a", "x", "c", "d", "e"];
        assert_eq!(
            diff_lines(&old, &new),
            vec![
                LineOp::Keep(0, 0),
                LineOp::Remove(1),
                LineOp::Add(1),
                LineOp::Keep(2, 2),
                LineOp::Keep(3, 3),
                LineOp::Add(4),
            ]
        );
        assert_eq!(diff_lines(&["a"], &["a"]), vec![LineOp::Keep(0, 0)]);
        assert_eq!(diff_lines::<&str>(&[], &[]), vec![]);
        assert_eq!(diff_lines(&[], &["a"]), vec![LineOp::Add(0)]);
        assert_eq!(diff_lines(&["a"], &[]), vec![LineOp::Remove(0)]);
        assert_eq!(
            diff_lines(&["a", "b"], &["b", "a"]),
            vec![LineOp::Remove(0), LineOp::Keep(1, 0), LineOp::Add(1)]
        );
        // Every op accounts for every row of both sides, in order.
        let old: Vec<String> = (0..300).map(|i| format!("l{}", i * 3 % 17)).collect();
        let new: Vec<String> = (0..320).map(|i| format!("l{}", i * 5 % 13)).collect();
        let ops = diff_lines(&old, &new);
        let (mut o, mut n) = (0, 0);
        for op in &ops {
            match *op {
                LineOp::Keep(a, b) => {
                    assert_eq!((a, b), (o, n));
                    assert_eq!(old[a], new[b]);
                    o += 1;
                    n += 1;
                }
                LineOp::Remove(a) => {
                    assert_eq!(a, o);
                    o += 1;
                }
                LineOp::Add(b) => {
                    assert_eq!(b, n);
                    n += 1;
                }
            }
        }
        assert_eq!((o, n), (old.len(), new.len()));
    }

    /// git's `-U0` output for a file with a space and an `é` in its name:
    /// two hunks, the second at the end with no final newline, and a CRLF line.
    const TWO_HUNKS: &[u8] = b"diff --git \"a/sp ace \\303\\251.txt\" \"b/sp ace \\303\\251.txt\"\nindex 422c2b7..36ef1ba 100644\n--- \"a/sp ace \\303\\251.txt\"\t\n+++ \"b/sp ace \\303\\251.txt\"\t\n@@ -2 +2 @@ a\n-b\r\n+B\r\n@@ -5,0 +6,2 @@ d\n+x\n+y\n@@ -9,2 +11 @@ g\n-h\n-i\n\\ No newline at end of file\n+I\n\\ No newline at end of file\n";

    #[test]
    fn parses_patches() {
        let files = parse_patches(TWO_HUNKS);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.header.len(), 4);
        assert!(!file.is_creation() && !file.is_deletion());
        assert_eq!(file.hunks.len(), 3);
        assert_eq!(
            (file.hunks[0].old_start, file.hunks[0].old_len),
            (2, 1),
            "a missing count is one"
        );
        assert_eq!(
            file.hunks[0].lines,
            vec![b"-b\r\n".to_vec(), b"+B\r\n".to_vec()]
        );
        assert_eq!(file.hunks[1].old_rows(), 5..5, "an insertion after row 5");
        assert_eq!(file.hunks[1].new_rows(), 5..7);
        assert_eq!(file.hunks[2].old_rows(), 8..10);
        assert_eq!(file.hunks[2].lines.len(), 5, "the markers stay in the body");

        let two = b"diff --git a/x b/x\nnew file mode 100644\nindex 0000000..8ba3a16\n--- /dev/null\n+++ b/x\n@@ -0,0 +1 @@\n+n\ndiff --git a/y b/y\ndeleted file mode 100644\nindex 8ba3a16..0000000\n--- a/y\n+++ /dev/null\n@@ -1 +0,0 @@\n-n\n";
        let files = parse_patches(two);
        assert_eq!(files.len(), 2);
        assert!(files[0].is_creation());
        assert_eq!(files[0].hunks[0].old_rows(), 0..0);
        assert!(files[1].is_deletion());
        assert_eq!(files[1].hunks[0].new_rows(), 0..0);
        assert!(parse_patches(b"").is_empty());
    }

    #[test]
    fn builds_a_patch_of_some_hunks() {
        let file = &parse_patches(TWO_HUNKS)[0];
        // Without the insertion before it, the last hunk's new side starts
        // two rows sooner.
        let patch = file.subset(&[0, 2], "sp ace é.txt");
        assert_eq!(
            String::from_utf8(patch).unwrap(),
            "diff --git \"a/sp ace \\303\\251.txt\" \"b/sp ace \\303\\251.txt\"\n\
             --- \"a/sp ace \\303\\251.txt\"\n\
             +++ \"b/sp ace \\303\\251.txt\"\n\
             @@ -2,1 +2,1 @@\n-b\r\n+B\r\n\
             @@ -9,2 +9,1 @@\n-h\n-i\n\\ No newline at end of file\n+I\n\\ No newline at end of file\n"
        );
        let patch = String::from_utf8(file.subset(&[1], "f")).unwrap();
        assert!(patch.ends_with("@@ -5,0 +6,2 @@\n+x\n+y\n"), "{patch}");
        // A deletion's new side is the row before, shifted the same way.
        let del = &parse_patches(
            b"diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,0 +2,3 @@\n+a\n+b\n+c\n@@ -4 +6,0 @@\n-d\n",
        )[0];
        let patch = String::from_utf8(del.subset(&[1], "f")).unwrap();
        assert!(patch.ends_with("@@ -4,1 +3,0 @@\n-d\n"), "{patch}");
        // A creation keeps git's header.
        let new = &parse_patches(
            b"diff --git a/x b/x\nnew file mode 100755\n--- /dev/null\n+++ b/x\n@@ -0,0 +1 @@\n+n",
        )[0];
        assert_eq!(
            String::from_utf8(new.subset(&[0], "x")).unwrap(),
            "diff --git a/x b/x\nnew file mode 100755\n--- /dev/null\n+++ b/x\n@@ -0,0 +1,1 @@\n+n\n"
        );
    }

    #[test]
    fn quotes_paths() {
        assert_eq!(quote_path("a/b c.rs"), "\"a/b c.rs\"");
        assert_eq!(quote_path("a/\"q\"\\\t"), "\"a/\\\"q\\\"\\\\\\t\"");
        assert_eq!(quote_path("é"), "\"\\303\\251\"");
    }

    #[test]
    fn finds_changes_and_their_staging() {
        // old: a b c d e; new: a x c y z e
        let ops = vec![
            LineOp::Keep(0, 0),
            LineOp::Remove(1),
            LineOp::Add(1),
            LineOp::Keep(2, 2),
            LineOp::Remove(3),
            LineOp::Add(3),
            LineOp::Add(4),
            LineOp::Keep(4, 5),
            LineOp::Add(6),
        ];
        let changes = changes_from_ops(&ops);
        assert_eq!(
            changes,
            vec![
                Change {
                    old: 1..2,
                    new: 1..2
                },
                Change {
                    old: 3..4,
                    new: 3..5
                },
                Change {
                    old: 5..5,
                    new: 6..7
                },
            ]
        );
        assert_eq!(
            changes_from_ops(&[LineOp::Keep(0, 0), LineOp::Remove(1)]),
            vec![Change {
                old: 1..2,
                new: 1..1
            }]
        );
        assert!(ranges_touch(&(1..3), &(2..4)));
        assert!(!ranges_touch(&(1..3), &(3..4)));
        assert!(ranges_touch(&(3..3), &(1..3)), "a place at the end");
        assert!(ranges_touch(&(1..3), &(1..1)), "a place at the start");
        assert!(!ranges_touch(&(4..4), &(1..3)));
        assert!(ranges_touch(&(2..2), &(2..2)));
        assert!(!ranges_touch(&(2..2), &(3..3)));

        let hunk = |old_start, old_len, new_start, new_len| PatchHunk {
            old_start,
            old_len,
            new_start,
            new_len,
            lines: Vec::new(),
        };
        let patch = |hunks| FilePatch {
            header: Vec::new(),
            hunks,
        };
        // HEAD→index changed row 2 (1-based); index→work tree rows 4–5 and 7.
        let diff = IndexDiff {
            staged: Some(patch(vec![hunk(2, 1, 2, 1)])),
            unstaged: Some(patch(vec![hunk(4, 1, 4, 2), hunk(5, 0, 7, 1)])),
            untracked: false,
        };
        assert_eq!(diff.staging(&changes[0]), Some(Staging::Staged));
        assert_eq!(diff.staging(&changes[1]), Some(Staging::Unstaged));
        assert_eq!(diff.unstaged_in(&changes[1].new), vec![0]);
        assert_eq!(diff.staging(&changes[2]), Some(Staging::Unstaged));
        let both = IndexDiff {
            staged: Some(patch(vec![hunk(4, 1, 4, 1)])),
            ..diff.clone()
        };
        assert_eq!(both.staging(&changes[1]), Some(Staging::Partly));
        assert_eq!(IndexDiff::default().staging(&changes[0]), None);
        let untracked = IndexDiff {
            untracked: true,
            ..IndexDiff::default()
        };
        assert_eq!(untracked.staging(&changes[0]), Some(Staging::Unstaged));
    }

    #[test]
    fn parses_ahead_behind() {
        assert_eq!(
            parse_ahead_behind("2\t5\n"),
            Some(AheadBehind {
                ahead: 2,
                behind: 5
            })
        );
        assert_eq!(parse_ahead_behind(""), None);
    }

    /// Against the real git, when there is one.
    #[test]
    fn reads_a_repository() {
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let ok = Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {}", args.join(" "));
        };
        run(&["init", "-q", "-b", "trunk"]);
        run(&["config", "user.email", "weep@example.com"]);
        run(&["config", "user.name", "WEEP"]);
        // Windows installs set `core.autocrlf`; the test compares bytes.
        run(&["config", "core.autocrlf", "false"]);
        std::fs::write(dir.path().join("kept.txt"), "a\n").unwrap();
        run(&["add", "kept.txt"]);
        run(&["commit", "-q", "-m", "one"]);
        std::fs::write(dir.path().join("kept.txt"), "b\n").unwrap();
        std::fs::write(dir.path().join("new.txt"), "n\n").unwrap();
        let nested = dir.path().join("sub");
        std::fs::create_dir(&nested).unwrap();
        let repo = Repo::discover(&nested).expect("a repository above the folder");
        assert_eq!(
            repo.root.canonicalize().unwrap(),
            dir.path().canonicalize().unwrap()
        );
        assert_eq!(repo.branch().as_deref(), Some("trunk"));
        let s = repo.status().unwrap();
        assert_eq!(s[&repo.root.join("kept.txt")], Status::Modified);
        assert_eq!(s[&repo.root.join("new.txt")], Status::Untracked);
        assert_eq!(repo.commit_count(), 1);
        repo.stage(&[repo.root.join("new.txt")]).unwrap();
        let entries = repo.status_entries().unwrap();
        assert!(entries
            .iter()
            .any(|e| e.path.ends_with("new.txt") && e.staged));
        repo.unstage(&[repo.root.join("new.txt")]).unwrap();
        let entries = repo.status_entries().unwrap();
        assert!(entries
            .iter()
            .any(|e| e.path.ends_with("new.txt") && !e.staged));
        let hunks = repo.line_status(&repo.root.join("kept.txt")).unwrap();
        assert_eq!(
            hunks,
            vec![Hunk {
                row: 0,
                rows: 1,
                kind: HunkKind::Modified,
                old: vec!["a".to_string()],
            }]
        );
        assert!(repo
            .line_status(&repo.root.join("new.txt"))
            .unwrap()
            .is_empty());
        let history = repo.history(None, 10).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].summary, "one");
        assert_eq!(history[0].author, "WEEP");
        let for_file = repo.history(Some(&repo.root.join("kept.txt")), 10).unwrap();
        assert_eq!(for_file, history);
        let blame = repo.blame(&repo.root.join("kept.txt")).unwrap();
        assert_eq!(blame.len(), 1);
        assert!(
            blame[0].uncommitted,
            "the work tree's line is not committed"
        );
        assert_eq!(
            repo.head_text(&repo.root.join("kept.txt")).as_deref(),
            Some("a\n")
        );
        assert_eq!(repo.head_text(&repo.root.join("new.txt")), None);
        assert_eq!(repo.upstream(), None);
        // Revert: the modified file takes HEAD's text back.
        let kept = repo.root.join("kept.txt");
        let entry = repo
            .status_entries()
            .unwrap()
            .into_iter()
            .find(|e| e.path == kept)
            .unwrap();
        repo.revert(&entry).unwrap();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "a\n");
        assert!(!repo.status().unwrap().contains_key(&kept));
        std::fs::write(&kept, "b\n").unwrap();
        assert_eq!(repo.ahead_behind(), None, "no upstream yet");
        let branches = repo.branches().unwrap();
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].name, "trunk");
        assert!(branches[0].current);
        assert_eq!(branches[0].upstream, None);

        // A clone has an upstream: one commit behind after the origin moves on.
        let clone_dir = tempfile::tempdir().unwrap();
        let clone_path = clone_dir.path().join("clone");
        let ok = Command::new("git")
            .args([
                "clone",
                "-q",
                &dir.path().to_string_lossy(),
                &clone_path.to_string_lossy(),
            ])
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git clone");
        std::fs::write(dir.path().join("kept.txt"), "c\n").unwrap();
        run(&["commit", "-q", "-am", "two"]);
        let clone = Repo::discover(&clone_path).unwrap();
        assert_eq!(clone.upstream().as_deref(), Some("origin/trunk"));
        clone.fetch().unwrap();
        assert_eq!(
            clone.ahead_behind(),
            Some(AheadBehind {
                ahead: 0,
                behind: 1
            })
        );
        let branches = clone.branches().unwrap();
        assert_eq!(
            branches[0].upstream,
            Some(AheadBehind {
                ahead: 0,
                behind: 1
            })
        );
    }

    /// A temp repository with one commit of `files`, for the hunk tests.
    struct TestRepo {
        _dir: tempfile::TempDir,
        repo: Repo,
    }

    impl TestRepo {
        fn new(files: &[(&str, &str)]) -> Option<TestRepo> {
            if Command::new("git").arg("--version").output().is_err() {
                return None;
            }
            let dir = tempfile::tempdir().unwrap();
            let repo = Repo {
                root: dir.path().to_path_buf(),
            };
            let t = TestRepo { _dir: dir, repo };
            t.git(&["init", "-q", "-b", "trunk"]);
            t.git(&["config", "user.email", "weep@example.com"]);
            t.git(&["config", "user.name", "WEEP"]);
            t.git(&["config", "core.autocrlf", "false"]);
            for (name, text) in files {
                t.write(name, text);
            }
            t.git(&["add", "-A"]);
            t.git(&["commit", "-q", "-m", "one"]);
            Some(t)
        }

        fn git(&self, args: &[&str]) -> String {
            let out = Command::new("git")
                .args(args)
                .current_dir(&self.repo.root)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap()
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.repo.root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.repo.root.join(name)).unwrap()
        }

        /// The index's text of `name`.
        fn index(&self, name: &str) -> String {
            self.git(&["show", &format!(":{name}")])
        }

        fn entry(&self, name: &str) -> StatusEntry {
            let path = self.repo.root.join(name);
            self.repo
                .status_entries()
                .unwrap()
                .into_iter()
                .find(|e| e.path == path)
                .unwrap_or_else(|| panic!("{name} has no status"))
        }

        /// The changes the Changed Files tab shows for `name`, paired as it
        /// pairs them: git's hunks against HEAD, else WEEP's own diff.
        fn changes(&self, name: &str) -> (StatusEntry, Vec<Change>) {
            let entry = self.entry(name);
            let repo = &self.repo;
            let old = match entry.status {
                Status::Untracked | Status::Added => None,
                Status::Renamed => entry.old_path.as_deref().and_then(|p| repo.head_text(p)),
                _ => repo.head_text(&entry.path),
            };
            let new = std::fs::read_to_string(&entry.path).ok();
            let lines = |t: Option<String>| -> Vec<String> {
                t.unwrap_or_default()
                    .split_inclusive('\n')
                    .map(|l| l.trim_end_matches('\n').trim_end_matches('\r').to_string())
                    .collect()
            };
            let (old, new) = (lines(old), lines(new));
            let ops = repo
                .file_diff(&entry)
                .ok()
                .and_then(|h| ops_from_hunks(&h, old.len(), new.len()))
                .unwrap_or_else(|| diff_lines(&old, &new));
            (entry, changes_from_ops(&ops))
        }

        fn staging(&self, name: &str) -> Vec<Option<Staging>> {
            let (entry, changes) = self.changes(name);
            let diff = self.repo.index_diff(&entry).unwrap();
            changes.iter().map(|c| diff.staging(c)).collect()
        }
    }

    const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";

    #[test]
    fn stages_unstages_and_reverts_one_hunk() {
        let Some(t) = TestRepo::new(&[("f.txt", TEN)]) else {
            return;
        };
        let repo = &t.repo;
        t.write("f.txt", "1\nTWO\n3\n4\n5\n6\n7\nEIGHT\nnine\n9\n10\n");
        let (entry, changes) = t.changes("f.txt");
        assert_eq!(changes.len(), 2);
        assert_eq!(
            t.staging("f.txt"),
            vec![Some(Staging::Unstaged), Some(Staging::Unstaged)]
        );
        repo.stage_hunk(&entry, &changes[1]).unwrap();
        assert_eq!(
            t.index("f.txt"),
            "1\n2\n3\n4\n5\n6\n7\nEIGHT\nnine\n9\n10\n"
        );
        assert_eq!(
            t.staging("f.txt"),
            vec![Some(Staging::Unstaged), Some(Staging::Staged)]
        );
        // The staged hunk changed again on disk: partly staged, then whole.
        t.write("f.txt", "1\nTWO\n3\n4\n5\n6\n7\nEIGHT\nNINE\n9\n10\n");
        assert_eq!(
            t.staging("f.txt"),
            vec![Some(Staging::Unstaged), Some(Staging::Partly)]
        );
        let (entry, changes) = t.changes("f.txt");
        repo.stage_hunk(&entry, &changes[1]).unwrap();
        assert_eq!(
            t.index("f.txt"),
            "1\n2\n3\n4\n5\n6\n7\nEIGHT\nNINE\n9\n10\n"
        );
        // Unstaging it gives HEAD's rows back to the index, not the disk.
        let (entry, changes) = t.changes("f.txt");
        repo.unstage_hunk(&entry, &changes[1]).unwrap();
        assert_eq!(t.index("f.txt"), TEN);
        assert_eq!(
            t.read("f.txt"),
            "1\nTWO\n3\n4\n5\n6\n7\nEIGHT\nNINE\n9\n10\n"
        );
        // Reverting the first while it is partly staged clears both sides.
        repo.stage_hunk(&entry, &changes[0]).unwrap();
        t.write("f.txt", "1\nTWO!\n3\n4\n5\n6\n7\nEIGHT\nNINE\n9\n10\n");
        let (entry, changes) = t.changes("f.txt");
        assert_eq!(
            repo.index_diff(&entry).unwrap().staging(&changes[0]),
            Some(Staging::Partly)
        );
        repo.revert_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.read("f.txt"), "1\n2\n3\n4\n5\n6\n7\nEIGHT\nNINE\n9\n10\n");
        assert_eq!(t.index("f.txt"), TEN);
        assert_eq!(t.staging("f.txt"), vec![Some(Staging::Unstaged)]);
    }

    #[test]
    fn stages_hunks_at_the_ends_of_files() {
        let Some(t) = TestRepo::new(&[("open.txt", "a\nb"), ("closed.txt", "a\nb\nc\n")]) else {
            return;
        };
        let repo = &t.repo;
        // A file with no final newline gains a line at its end and one at the top.
        t.write("open.txt", "top\na\nB\nc");
        let (entry, changes) = t.changes("open.txt");
        assert_eq!(changes.len(), 2);
        repo.stage_hunk(&entry, &changes[1]).unwrap();
        assert_eq!(t.index("open.txt"), "a\nB\nc");
        repo.stage_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.index("open.txt"), "top\na\nB\nc");
        repo.unstage_hunk(&entry, &changes[1]).unwrap();
        assert_eq!(t.index("open.txt"), "top\na\nb");
        // A file loses its final newline, and its first line.
        t.write("closed.txt", "b\nc");
        let (entry, changes) = t.changes("closed.txt");
        assert_eq!(changes.len(), 2);
        repo.stage_hunk(&entry, &changes[1]).unwrap();
        assert_eq!(t.index("closed.txt"), "a\nb\nc");
        repo.revert_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.read("closed.txt"), "a\nb\nc");
    }

    #[test]
    fn stages_hunks_of_crlf_files_and_odd_names() {
        // Windows forbids a quote in a name.
        let name = if cfg!(windows) {
            "dir é/sp ace 'q'.txt"
        } else {
            "dir é/sp ace \"q\".txt"
        };
        let Some(t) = TestRepo::new(&[("crlf.txt", "a\r\nb\r\nc\r\nd\r\n"), (name, TEN)]) else {
            return;
        };
        let repo = &t.repo;
        t.write("crlf.txt", "A\r\nb\r\nc\r\nD\r\n");
        let (entry, changes) = t.changes("crlf.txt");
        assert_eq!(changes.len(), 2);
        repo.stage_hunk(&entry, &changes[1]).unwrap();
        assert_eq!(t.index("crlf.txt"), "a\r\nb\r\nc\r\nD\r\n");
        repo.revert_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.read("crlf.txt"), "a\r\nb\r\nc\r\nD\r\n");

        t.write(name, "1\n2\nthree\n4\n5\n6\n7\n8\nnine\n10\n");
        let (entry, changes) = t.changes(name);
        assert_eq!(changes.len(), 2);
        repo.stage_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.index(name), "1\n2\nthree\n4\n5\n6\n7\n8\n9\n10\n");
        repo.unstage_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.index(name), TEN);

        // `core.autocrlf`: the index holds LF, the disk CRLF; git's diffs and
        // `git apply` convert between them.
        t.git(&["config", "core.autocrlf", "true"]);
        t.write("auto.txt", "a\r\nb\r\nc\r\nd\r\n");
        t.git(&["add", "auto.txt"]);
        t.git(&["commit", "-q", "-m", "auto"]);
        assert_eq!(t.index("auto.txt"), "a\nb\nc\nd\n");
        t.write("auto.txt", "A\r\nb\r\nc\r\nD\r\n");
        let (entry, changes) = t.changes("auto.txt");
        assert_eq!(changes.len(), 2);
        repo.stage_hunk(&entry, &changes[1]).unwrap();
        assert_eq!(t.index("auto.txt"), "a\nb\nc\nD\n");
        repo.revert_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.read("auto.txt"), "a\r\nb\r\nc\r\nD\r\n");
    }

    /// Names git would read as patterns: `[ab].txt` matches `a.txt`, `[rs].md`
    /// `r.md` (no `*` or `?`: Windows forbids them in names). Each call
    /// touches the one file named.
    #[test]
    fn takes_paths_literally() {
        let Some(t) = TestRepo::new(&[
            ("[ab].txt", "x\n"),
            ("a.txt", "a\n"),
            ("[rs].md", "s\n"),
            ("r.md", "r\n"),
        ]) else {
            return;
        };
        let repo = &t.repo;
        for (name, text) in [
            ("[ab].txt", "X\n"),
            ("a.txt", "A\n"),
            ("[rs].md", "S\n"),
            ("r.md", "R\n"),
        ] {
            t.write(name, text);
        }
        let staged = |name: &str| t.entry(name).staged;
        repo.stage(&[repo.root.join("[ab].txt"), repo.root.join("[rs].md")])
            .unwrap();
        assert!(staged("[ab].txt") && staged("[rs].md"));
        assert!(!staged("a.txt") && !staged("r.md"));
        repo.stage(&[repo.root.join("a.txt"), repo.root.join("r.md")])
            .unwrap();
        repo.unstage(&[repo.root.join("[ab].txt"), repo.root.join("[rs].md")])
            .unwrap();
        assert!(!staged("[ab].txt") && !staged("[rs].md"));
        assert!(staged("a.txt") && staged("r.md"));
        let hunks = repo.file_diff(&t.entry("[ab].txt")).unwrap();
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].old, vec!["x".to_string()]);
        assert_eq!(
            repo.line_status(&repo.root.join("[rs].md")).unwrap().len(),
            1
        );
        repo.revert(&t.entry("[ab].txt")).unwrap();
        repo.revert(&t.entry("[rs].md")).unwrap();
        assert_eq!(t.read("[ab].txt"), "x\n");
        assert_eq!(t.read("[rs].md"), "s\n");
        assert_eq!(t.read("a.txt"), "A\n", "the pattern's match is untouched");
        assert_eq!(t.read("r.md"), "R\n");
        assert!(staged("a.txt") && staged("r.md"));
        // One change of a pattern-named file.
        t.write("[ab].txt", "x\ny\n");
        let (entry, changes) = t.changes("[ab].txt");
        repo.stage_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.index("[ab].txt"), "x\ny\n");
        assert_eq!(t.index("a.txt"), "A\n");
    }

    #[test]
    fn stages_new_deleted_and_renamed_files_by_hunk() {
        let Some(t) = TestRepo::new(&[("gone.txt", "g\n"), ("old.txt", TEN)]) else {
            return;
        };
        let repo = &t.repo;
        // Untracked: its one change is the file.
        t.write("new.txt", "n\n");
        let (entry, changes) = t.changes("new.txt");
        assert_eq!(changes.len(), 1);
        assert_eq!(t.staging("new.txt"), vec![Some(Staging::Unstaged)]);
        repo.stage_hunk(&entry, &changes[0]).unwrap();
        let (entry, changes) = t.changes("new.txt");
        assert_eq!(entry.status, Status::Added);
        assert_eq!(t.staging("new.txt"), vec![Some(Staging::Staged)]);
        repo.unstage_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.entry("new.txt").status, Status::Untracked);

        // Deleted on disk: staged, unstaged, reverted.
        std::fs::remove_file(repo.root.join("gone.txt")).unwrap();
        let (entry, changes) = t.changes("gone.txt");
        assert_eq!(changes.len(), 1);
        repo.stage_hunk(&entry, &changes[0]).unwrap();
        assert!(t.entry("gone.txt").staged);
        assert_eq!(t.git(&["ls-files", "gone.txt"]), "");
        let (entry, changes) = t.changes("gone.txt");
        repo.unstage_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.index("gone.txt"), "g\n");
        repo.revert_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.read("gone.txt"), "g\n");
        assert!(!repo
            .status()
            .unwrap()
            .contains_key(&repo.root.join("gone.txt")));

        // Renamed with a staged edit: the edit comes out, the rename stays.
        t.git(&["mv", "old.txt", "moved.txt"]);
        t.write("moved.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\nten\n");
        t.git(&["add", "moved.txt"]);
        let (entry, changes) = t.changes("moved.txt");
        assert_eq!(entry.status, Status::Renamed);
        assert_eq!(changes.len(), 1);
        assert_eq!(t.staging("moved.txt"), vec![Some(Staging::Staged)]);
        repo.unstage_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.index("moved.txt"), TEN);
        assert_eq!(t.entry("moved.txt").status, Status::Renamed);
        assert_eq!(t.staging("moved.txt"), vec![Some(Staging::Unstaged)]);
        let (entry, changes) = t.changes("moved.txt");
        repo.stage_hunk(&entry, &changes[0]).unwrap();
        assert_eq!(t.index("moved.txt"), "1\n2\n3\n4\n5\n6\n7\n8\n9\nten\n");
    }

    /// Each change of a line diff reverted alone, by the rows the Changed
    /// Files tab numbers (the empty row after a final newline included).
    #[test]
    fn reverts_one_change_in_a_text() {
        let old = "a\nb\nc\nd\n";
        let new = "a\nB\nc\nx\ny\nd\n";
        let split = |t: &str| t.split('\n').map(str::to_string).collect::<Vec<_>>();
        let changes = changes_from_ops(&diff_lines(&split(old), &split(new)));
        assert_eq!(changes.len(), 2);
        assert_eq!(revert_change(old, new, &changes[0]), "a\nb\nc\nx\ny\nd\n");
        assert_eq!(revert_change(old, new, &changes[1]), "a\nB\nc\nd\n");
        // A deletion comes back; an added last line goes, newline and all.
        let deleted = Change {
            old: 1..2,
            new: 1..1,
        };
        assert_eq!(revert_change("a\nb\nc", "a\nc", &deleted), "a\nb\nc");
        let added = Change {
            old: 1..1,
            new: 1..3,
        };
        assert_eq!(revert_change("a", "a\nb\n", &added), "a");
        // CRLF on disk: the document's LF text comes back.
        let crlf = Change {
            old: 1..2,
            new: 1..2,
        };
        assert_eq!(revert_change("a\r\nb\r\n", "a\nB\n", &crlf), "a\nb\n");
    }

    #[test]
    fn parses_name_status() {
        let root = Path::new("/r");
        let e = parse_name_status(b"M\0src/a.rs\0R087\0old.txt\0new.txt\0D\0gone\0", root);
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].status, Status::Modified);
        assert_eq!(e[1].status, Status::Renamed);
        assert_eq!(e[1].path, root.join("new.txt"));
        assert_eq!(e[1].old_path, Some(root.join("old.txt")));
        assert_eq!(e[2].status, Status::Deleted);
    }

    /// "Amend Commit": the last commit's message, then the commit replaced
    /// with the index and a new message (one commit still).
    #[test]
    fn amends_the_last_commit() {
        let Some(t) = TestRepo::new(&[("a.txt", "a\n")]) else {
            return;
        };
        let repo = &t.repo;
        assert_eq!(repo.last_commit_message().as_deref(), Some("one"));
        // The root commit's files, for "Changes from HEAD".
        let head = repo.head_changes().unwrap();
        assert_eq!(head.len(), 1);
        assert_eq!(head[0].path, repo.root.join("a.txt"));
        assert_eq!(head[0].status, Status::Added);
        t.write("a.txt", "b\n");
        t.git(&["add", "a.txt"]);
        repo.commit_amend("one, amended\n\nwith a body").unwrap();
        assert_eq!(repo.commit_count(), 1);
        assert_eq!(
            repo.last_commit_message().as_deref(),
            Some("one, amended\n\nwith a body")
        );
        assert_eq!(t.git(&["show", "HEAD:a.txt"]), "b\n");
        assert!(repo.status().unwrap().is_empty());
    }
}
