//! The three-way merge and the result on its own, then real repositories
//! stopped in a merge, a rebase, a cherry-pick and a stash pop.

use super::*;
use std::process::Command;

fn kinds(chunks: &[Chunk]) -> Vec<ChunkKind> {
    chunks.iter().map(|c| c.kind).collect()
}

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// The merge of three "texts" of one-letter lines.
fn m3(base: &str, ours: &str, theirs: &str) -> Vec<Chunk> {
    merge3(&chars(base), &chars(ours), &chars(theirs))
}

#[test]
fn merges_three_ways() {
    use ChunkKind::*;
    assert_eq!(kinds(&m3("abc", "abc", "abc")), vec![Unchanged]);
    let c = m3("abcde", "aXcde", "abcdY");
    assert_eq!(kinds(&c), vec![Unchanged, Ours, Unchanged, Theirs]);
    assert_eq!((c[1].base.clone(), c[1].ours.clone()), (1..2, 1..2));
    assert_eq!((c[3].base.clone(), c[3].theirs.clone()), (4..5, 4..5));
    assert_eq!(
        kinds(&m3("abc", "aXc", "aXc")),
        vec![Unchanged, Same, Unchanged]
    );
    let c = m3("abc", "aXc", "aYc");
    assert_eq!(kinds(&c), vec![Unchanged, Conflict, Unchanged]);
    assert_eq!(
        (c[1].base.clone(), c[1].ours.clone(), c[1].theirs.clone()),
        (1..2, 1..2, 1..2)
    );
    // Lines added and removed move the later rows.
    let c = m3("abcdef", "aXYbcdef", "abcdf");
    assert_eq!(
        kinds(&c),
        vec![Unchanged, Ours, Unchanged, Theirs, Unchanged]
    );
    assert_eq!(c[1].ours, 1..3);
    assert_eq!(
        (c[3].base.clone(), c[3].ours.clone(), c[3].theirs.clone()),
        (4..5, 6..7, 4..4)
    );
    // Changes with no unchanged line between them conflict, as in git.
    assert_eq!(
        kinds(&m3("abcd", "aXcd", "abYd")),
        vec![Unchanged, Conflict, Unchanged]
    );
    assert_eq!(
        kinds(&m3("abc", "ac", "aXc")),
        vec![Unchanged, Conflict, Unchanged]
    );
    // A conflict is not narrowed: no base, one conflict over both texts.
    assert_eq!(kinds(&m3("", "abcX", "abcY")), vec![Conflict]);
    // The rows always add up, and two changes never touch.
    for (b, o, t) in [
        ("abcde", "bXde", "abYYe"),
        ("", "ab", "ac"),
        ("abc", "", "abc"),
        ("abc", "", ""),
        ("abcabc", "abXabc", "abcabYc"),
    ] {
        let c = m3(b, o, t);
        let (mut bb, mut oo, mut tt) = (0, 0, 0);
        for (ix, chunk) in c.iter().enumerate() {
            assert_eq!(
                (chunk.base.start, chunk.ours.start, chunk.theirs.start),
                (bb, oo, tt)
            );
            (bb, oo, tt) = (chunk.base.end, chunk.ours.end, chunk.theirs.end);
            if ix > 0 {
                assert!(chunk.kind == Unchanged || c[ix - 1].kind == Unchanged);
            }
        }
        assert_eq!((bb, oo, tt), (b.len(), o.len(), t.len()), "{b} {o} {t}");
    }
}

#[test]
fn parses_the_stages() {
    let out = [
        "100644 aaa 1\tboth.txt",
        "100644 bbb 2\tboth.txt",
        "100644 ccc 3\tboth.txt",
        "100644 ddd 2\tdir é/sp ace.txt",
        "100644 eee 3\tdir é/sp ace.txt",
        "100644 fff 1\tgone",
        "100644 ggg 3\tgone",
        "",
    ]
    .join("\0");
    let root = Path::new("/w");
    let files = parse_unmerged(out.as_bytes(), root);
    assert_eq!(files.len(), 3);
    assert_eq!(files[0].1.kind(), Some(ConflictKind::BothModified));
    assert_eq!(files[0].1.ours.as_deref(), Some("bbb"));
    assert_eq!(files[1].0, root.join("dir é/sp ace.txt"));
    assert_eq!(files[1].1.kind(), Some(ConflictKind::BothAdded));
    assert_eq!(files[2].1.kind(), Some(ConflictKind::DeletedByUs));
    assert_eq!(Stages::default().kind(), None);
}

fn resolutions(m: &Merge) -> Vec<Resolution> {
    m.regions.iter().filter_map(|r| r.resolution).collect()
}

/// The changes' indexes among the regions.
fn changes(m: &Merge) -> Vec<usize> {
    (0..m.regions.len())
        .filter(|&ix| m.regions[ix].resolution.is_some())
        .collect()
}

const BASE: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n";
const OURS: &str = "one\nTWO ours\nthree\nfour\nfive\nsix\nseven\neight\nNINE ours\nten\n";
const THEIRS: &str =
    "one\nTWO theirs\nthree\nfour\nFIVE theirs\nsix\nseven\neight\nNINE theirs\nmore\nten\n";
/// Theirs for the first conflict, theirs' own change, both for the last.
const MIXED: &str = "one\nTWO theirs\nthree\nfour\nFIVE theirs\nsix\nseven\neight\nNINE ours\nNINE theirs\nmore\nten\n";

#[test]
fn the_result_starts_as_the_base_and_takes_sides() {
    use Resolution::*;
    let m = Merge::new(BASE, OURS, THEIRS, BASE);
    // two / FIVE (theirs alone) / nine
    assert_eq!(resolutions(&m), vec![Unresolved; 3]);
    assert_eq!((m.conflicts(), m.unresolved()), (2, 2));
    assert_eq!(m.simple_left(None), 1);
    assert_eq!(m.simple_left(Some(Side::Ours)), 0);
    assert_eq!(m.simple_left(Some(Side::Theirs)), 1);
    let c = changes(&m);
    assert!(!m.is_simple(c[0], None) && m.is_simple(c[1], None));
    assert_eq!(m.regions[c[0]].result, 1..2);

    // Ours for the first: only its row changes.
    let text = m.take(c[0], Ours).unwrap();
    assert_eq!(text, BASE.replace("two\n", "TWO ours\n"));
    let m = Merge::new(BASE, OURS, THEIRS, &text);
    assert_eq!(resolutions(&m), vec![Ours, Unresolved, Unresolved]);
    assert_eq!(m.unresolved(), 1);
    // "Merge Simple Changes": theirs' own change, and no conflict.
    let text = m.take_simple(None);
    assert_eq!(
        text,
        BASE.replace("two\n", "TWO ours\n")
            .replace("five\n", "FIVE theirs\n")
    );
    let m = Merge::new(BASE, OURS, THEIRS, &text);
    assert_eq!(resolutions(&m), vec![Ours, Theirs, Unresolved]);
    assert_eq!(m.simple_left(None), 0);
    assert_eq!(m.take_simple(None), text);
    // Theirs, both, the base again.
    let text = m.take(c[0], Theirs).unwrap();
    let text = Merge::new(BASE, OURS, THEIRS, &text)
        .take(c[2], OursTheirs)
        .unwrap();
    assert_eq!(text, MIXED);
    let m = Merge::new(BASE, OURS, THEIRS, &text);
    assert_eq!(resolutions(&m), vec![Theirs, Theirs, OursTheirs]);
    assert_eq!(m.regions[c[2]].result, 8..11);
    let text = m.take(c[2], Unresolved).unwrap();
    assert!(text.ends_with("eight\nnine\nten\n"));
    // Typed by hand.
    let text = text.replace("nine\n", "nine of both\n");
    let m = Merge::new(BASE, OURS, THEIRS, &text);
    assert_eq!(resolutions(&m), vec![Theirs, Theirs, Edited]);
    assert_eq!(m.unresolved(), 0);
    // No such change; an unchanged region; `Edited` cannot be taken.
    assert_eq!(m.take(99, Ours), None);
    assert_eq!(m.take(0, Ours), None);
    assert_eq!(m.take(c[0], Edited), None);
    // A side's non-conflicting changes alone.
    let m = Merge::new(
        "a\nb\nc\nd\ne\n",
        "A\nb\nc\nd\ne\n",
        "a\nb\nc\nd\nE\n",
        "a\nb\nc\nd\ne\n",
    );
    assert_eq!(m.take_simple(Some(Side::Ours)), "A\nb\nc\nd\ne\n");
    assert_eq!(m.take_simple(Some(Side::Theirs)), "a\nb\nc\nd\nE\n");
    assert_eq!(m.take_simple(None), "A\nb\nc\nd\nE\n");
}

#[test]
fn follows_edits_outside_the_changes() {
    use Resolution::*;
    // An unchanged line changed, another removed, one added at the end.
    let edited = BASE
        .replace("three\n", "THREE by hand\n")
        .replace("seven\n", "")
        + "eleven\n";
    let m = Merge::new(BASE, OURS, THEIRS, &edited);
    assert_eq!(resolutions(&m), vec![Unresolved; 3]);
    let c = changes(&m);
    let text = m.take(c[0], Ours).unwrap();
    let text = Merge::new(BASE, OURS, THEIRS, &text)
        .take(c[2], Theirs)
        .unwrap();
    assert_eq!(
        text,
        "one\nTWO ours\nTHREE by hand\nfour\nfive\nsix\neight\nNINE theirs\nmore\nten\neleven\n"
    );
    let m = Merge::new(BASE, OURS, THEIRS, &text);
    assert_eq!(resolutions(&m), vec![Ours, Unresolved, Theirs]);
    // The line right before a change removed: the change keeps its rows.
    let m = Merge::new(BASE, OURS, THEIRS, &BASE.replace("eight\n", ""));
    assert_eq!(resolutions(&m), vec![Unresolved; 3]);
    let text = m.take(c[2], Ours).unwrap();
    assert!(text.ends_with("six\nseven\nNINE ours\nten\n"), "{text}");
    // Lines alike all through: each change still finds its own rows.
    let m = Merge::new(
        "x\nb\nx\nb\nx\n",
        "x\nO\nx\nO\nx\n",
        "x\nT\nx\nT\nx\n",
        "x\nO\nx\nT\nx\n",
    );
    assert_eq!(resolutions(&m), vec![Ours, Theirs], "{:?}", m.regions);
}

#[test]
fn keeps_line_endings() {
    use Resolution::*;
    let crlf = |s: &str| s.replace('\n', "\r\n");
    let m = Merge::new(&crlf(BASE), &crlf(OURS), &crlf(THEIRS), &crlf(BASE));
    let c = changes(&m);
    let text = m.take(c[0], Theirs).unwrap();
    assert!(text.starts_with("one\r\nTWO theirs\r\nthree\r\n"));
    assert!(!text.replace("\r\n", "").contains('\n'));
    // No final newline on either side: the conflict is the last line.
    let (base, ours, theirs) = ("a\nb", "a\nours", "a\ntheirs");
    let m = Merge::new(base, ours, theirs, base);
    assert_eq!(resolutions(&m), vec![Unresolved]);
    let c = changes(&m);
    assert_eq!(m.take(c[0], Ours).unwrap(), "a\nours");
    assert_eq!(m.take(c[0], OursTheirs).unwrap(), "a\nours\ntheirs");
    assert_eq!(
        resolutions(&Merge::new(base, ours, theirs, "a\nours\ntheirs")),
        vec![OursTheirs]
    );
    // An empty side: taking it removes the lines.
    let (base, ours, theirs) = ("a\nb\nc\n", "a\nc\n", "a\nB\nc\n");
    let m = Merge::new(base, ours, theirs, base);
    let c = changes(&m);
    assert_eq!(m.take(c[0], Ours).unwrap(), "a\nc\n");
    assert_eq!(
        resolutions(&Merge::new(base, ours, theirs, "a\nc\n")),
        vec![Ours]
    );
    // One conflict over the whole file: the result is the base, then a side.
    let m = Merge::whole("a\nb\n", "a\nB\n", "", "a\nb\n");
    assert!(m.whole);
    assert_eq!(resolutions(&m), vec![Unresolved]);
    assert_eq!(m.take(0, Ours).unwrap(), "a\nB\n");
    assert_eq!(m.take(0, Theirs).unwrap(), "");
    assert_eq!(
        resolutions(&Merge::whole("a\nb\n", "a\nB\n", "", "")),
        vec![Theirs]
    );
    // No base (both added): nothing at first.
    let m = Merge::whole("", "x\n", "y\n", "");
    assert_eq!(resolutions(&m), vec![Unresolved]);
    assert_eq!(m.take(0, OursTheirs).unwrap(), "x\ny\n");
}

#[test]
fn makes_names_git_takes() {
    for (typed, made) in [
        ("bad name..", "bad_name_"),
        ("fine/name-1.0", "fine/name-1.0"),
        ("  two  words ", "two_words"),
        ("a~b^c:d?e*f[g\\h", "a_b_c_d_e_f_g_h"),
        ("-dash", "dash"),
        ("ends.lock", "ends_"),
        ("ends/", "ends_"),
        ("a@{b", "a_b"),
        ("é-branch", "é-branch"),
    ] {
        assert_eq!(sanitize_branch_name(typed), made, "{typed}");
    }
}

/// A scratch repository with its own identity and settings.
struct T {
    _dir: tempfile::TempDir,
    repo: Repo,
}

/// A file's text in the base, in ours and in theirs (None: no file there).
type Three<'a> = (&'a str, Option<&'a str>, Option<&'a str>, Option<&'a str>);

impl T {
    fn new() -> Option<T> {
        if Command::new("git").arg("--version").output().is_err() {
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        // Without the `\\?\` Windows resolves to: git takes it for a host.
        let root = dir.path().canonicalize().unwrap();
        let root = match root.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
            Some(plain) => plain.into(),
            None => root,
        };
        let repo = Repo { root };
        let t = T { _dir: dir, repo };
        t.git(&["init", "-q", "-b", "trunk"]);
        for (key, value) in [
            ("user.email", "weep@example.com"),
            ("user.name", "WEEP"),
            ("core.autocrlf", "false"),
            ("commit.gpgsign", "false"),
            ("merge.conflictStyle", "merge"),
            ("rerere.enabled", "false"),
        ] {
            t.git(&["config", key, value]);
        }
        Some(t)
    }

    fn run(&self, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .args(args)
            .current_dir(&self.repo.root)
            .env("GIT_EDITOR", "true")
            .output()
            .unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.repo.root.join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }

    /// Sets each file to its text (None removes it) and commits.
    fn commit(&self, message: &str, files: &[(&str, Option<&str>)]) {
        for (name, text) in files {
            match text {
                Some(text) => self.write(name, text),
                None => {
                    let _ = std::fs::remove_file(self.path(name));
                }
            }
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
    }

    /// A repository stopped in a merge of `feature` into `trunk`.
    fn merging(files: &[Three]) -> Option<T> {
        let t = T::new()?;
        t.diverge(files);
        assert!(!t.run(&["merge", "feature"]).status.success());
        Some(t)
    }

    /// `trunk` with ours' texts and `feature` with theirs', from one base.
    fn diverge(&self, files: &[Three]) {
        let pick = |which: usize| -> Vec<(&str, Option<&str>)> {
            files
                .iter()
                .map(|f| (f.0, [f.1, f.2, f.3][which]))
                .collect()
        };
        self.write("keep.txt", "kept\n");
        self.commit("base", &pick(0));
        self.git(&["checkout", "-q", "-b", "feature"]);
        self.commit("theirs' subject", &pick(2));
        self.git(&["checkout", "-q", "trunk"]);
        self.commit("ours' subject", &pick(1));
    }

    fn conflict(&self, name: &str) -> FileConflict {
        self.repo.conflict(&self.path(name), None).unwrap().unwrap()
    }

    /// The file resolved as Fleet's buttons do it: each change made what
    /// `to` says, then "Mark Resolved".
    fn resolve(&self, name: &str, to: &[Resolution]) {
        let path = self.path(name);
        let mut text = self.conflict(name).merge.text();
        for (k, to) in to.iter().enumerate() {
            let c = self.repo.conflict(&path, Some(&text)).unwrap().unwrap();
            text = c.merge.take(changes(&c.merge)[k], *to).unwrap();
        }
        self.repo.resolve_text(&path, &text).unwrap();
    }

    fn unmerged(&self) -> String {
        self.git(&["ls-files", "-u"])
    }

    fn status(&self) -> String {
        self.git(&["status", "--porcelain=v1"])
    }
}

const F: [Three<'static>; 1] = [("f.txt", Some(BASE), Some(OURS), Some(THEIRS))];

#[test]
fn resolves_a_merge_and_continues() {
    use Resolution::*;
    let Some(t) = T::merging(&F) else {
        return;
    };
    let repo = &t.repo;
    let path = t.path("f.txt");
    let state = repo.merge_state().unwrap();
    assert_eq!(state.operation, Operation::Merge);
    assert_eq!(
        (state.ours.as_str(), state.theirs.as_str()),
        ("trunk", "feature")
    );
    assert_eq!(state.subject, "theirs' subject");
    assert_eq!(state.tag(), "Merging");
    assert!(!state.can_skip());
    // The Git tool's row: a conflict, nothing of it staged.
    let entry = repo
        .status_entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path == path)
        .unwrap();
    assert_eq!(entry.status, crate::Status::Conflict);
    assert!(!entry.staged && entry.unstaged);

    // The result starts as the base, whatever git wrote to the file.
    let c = t.conflict("f.txt");
    assert_eq!(c.kind, ConflictKind::BothModified);
    assert!(c.on_disk && !c.binary && !c.merge.whole);
    assert_eq!(c.merge.text(), BASE);
    assert!(t.read("f.txt").contains("<<<<<<<"));
    // Nothing can continue while a file is unmerged.
    assert!(repo.continue_operation("merged").is_err());
    t.resolve("f.txt", &[Theirs, Theirs, OursTheirs]);
    assert_eq!(t.unmerged(), "");
    assert_eq!(repo.conflict(&path, None).unwrap(), None);
    assert_eq!(t.read("f.txt"), MIXED);
    assert_eq!(t.status(), "M  f.txt\n");
    // Continue: a merge commit with the message given.
    repo.continue_operation("Merged by hand").unwrap();
    assert_eq!(repo.merge_state(), None);
    assert_eq!(t.git(&["show", "HEAD:f.txt"]), MIXED);
    assert_eq!(
        t.git(&["log", "-1", "--format=%s %p"]).split(' ').count(),
        5
    );
    assert!(t
        .git(&["log", "-1", "--format=%s"])
        .starts_with("Merged by hand"));
    assert!(repo.continue_operation("again").is_err());
    assert!(repo.abort_operation().is_err());
}

#[test]
fn marks_resolved_as_it_is_and_aborts() {
    let Some(t) = T::merging(&F) else {
        return;
    };
    // Mark Resolved with nothing accepted: the base's text, no question.
    let text = t.conflict("f.txt").merge.text();
    t.repo.resolve_text(&t.path("f.txt"), &text).unwrap();
    assert_eq!(t.git(&["show", ":f.txt"]), BASE);
    // Abort: the merge undone, ours' text back.
    t.repo.abort_operation().unwrap();
    assert_eq!(t.repo.operation(), None);
    assert_eq!(t.read("f.txt"), OURS);
    assert_eq!(t.status(), "");
    assert_eq!(t.repo.branch().as_deref(), Some("trunk"));
}

#[test]
fn names_the_sides_of_a_rebase_and_skips() {
    use Resolution::*;
    // A rebase of feature onto trunk: ours is trunk, theirs the commit replayed.
    let Some(t) = T::new() else {
        return;
    };
    t.diverge(&F);
    t.git(&["checkout", "-q", "feature"]);
    assert!(!t.run(&["rebase", "trunk"]).status.success());
    let state = t.repo.merge_state().unwrap();
    assert_eq!(state.operation, Operation::Rebase);
    assert_eq!(
        (state.ours.as_str(), state.theirs.as_str()),
        ("trunk", "feature")
    );
    assert_eq!(state.tag(), "Rebasing feature");
    assert_eq!(state.subject, "theirs' subject");
    assert!(state.can_skip());
    let c = t.conflict("f.txt");
    assert_eq!(c.merge.ours.concat(), OURS);
    assert_eq!(c.merge.theirs.concat(), THEIRS);
    t.resolve("f.txt", &[Theirs, Theirs, Theirs]);
    t.repo.continue_operation("ignored in a rebase").unwrap();
    assert_eq!(t.repo.operation(), None);
    assert_eq!(t.read("f.txt"), THEIRS);
    assert_eq!(t.repo.branch().as_deref(), Some("feature"));
    assert_eq!(
        t.git(&["log", "-1", "--format=%s"]).trim(),
        "theirs' subject"
    );

    // Skip: the commit left out, the branch is trunk's text.
    let t = T::new().unwrap();
    t.diverge(&F);
    t.git(&["checkout", "-q", "feature"]);
    assert!(!t.run(&["rebase", "trunk"]).status.success());
    t.repo.skip_operation().unwrap();
    assert_eq!(t.repo.operation(), None);
    assert_eq!(t.read("f.txt"), OURS);
    // Abort: feature as it was.
    let t = T::new().unwrap();
    t.diverge(&F);
    t.git(&["checkout", "-q", "feature"]);
    assert!(!t.run(&["rebase", "trunk"]).status.success());
    t.repo.abort_operation().unwrap();
    assert_eq!(t.read("f.txt"), THEIRS);
    assert_eq!(t.repo.branch().as_deref(), Some("feature"));

    // A cherry-pick of feature's commit onto trunk, continued.
    let t = T::new().unwrap();
    t.diverge(&F);
    assert!(!t.run(&["cherry-pick", "feature"]).status.success());
    let state = t.repo.merge_state().unwrap();
    assert_eq!(state.operation, Operation::CherryPick);
    assert_eq!(state.ours, "trunk");
    assert_eq!(t.conflict("f.txt").merge.unresolved(), 2);
    t.resolve("f.txt", &[Ours, Theirs, Ours]);
    t.repo.continue_operation("").unwrap();
    assert_eq!(t.repo.operation(), None);

    // A stash popped onto a commit that changed the same lines: no
    // operation, the file resolved all the same.
    let t = T::new().unwrap();
    t.commit("base", &[("f.txt", Some(BASE))]);
    t.write("f.txt", THEIRS);
    t.git(&["stash", "push", "-q"]);
    t.commit("ours", &[("f.txt", Some(OURS))]);
    assert!(!t.run(&["stash", "pop"]).status.success());
    assert_eq!(t.repo.merge_state(), None);
    assert_eq!(t.conflict("f.txt").merge.theirs.concat(), THEIRS);
    t.resolve("f.txt", &[Ours, Theirs, Ours]);
    assert_eq!(t.unmerged(), "");
    assert_eq!(t.read("f.txt"), OURS.replace("five\n", "FIVE theirs\n"));
}

#[test]
fn resolves_files_added_or_deleted_on_a_side() {
    use Resolution::*;
    let files = [
        ("new.txt", None, Some("ours\n"), Some("theirs\n")),
        ("by-them.txt", Some("a\nb\n"), Some("a\nB ours\n"), None),
        ("by-us.txt", Some("a\nb\n"), None, Some("a\nB theirs\n")),
        ("keep-ours.txt", Some("a\nb\n"), Some("a\nB ours\n"), None),
        (
            "drop-theirs.txt",
            Some("a\nb\n"),
            None,
            Some("a\nB theirs\n"),
        ),
        ("typed.txt", Some("a\nb\n"), Some("a\nB ours\n"), None),
    ];
    let Some(t) = T::merging(&files) else {
        return;
    };
    let repo = &t.repo;
    let status = t.status();
    assert!(
        status.contains("UD by-them.txt")
            && status.contains("DU by-us.txt")
            && status.contains("AA new.txt"),
        "{status}"
    );
    // No base: one conflict, the result empty at first.
    let c = t.conflict("new.txt");
    assert_eq!(c.kind, ConflictKind::BothAdded);
    assert!(c.merge.whole && c.merge.text().is_empty());
    assert_eq!(resolutions(&c.merge), vec![Unresolved]);
    t.resolve("new.txt", &[TheirsOurs]);
    assert_eq!(t.read("new.txt"), "theirs\nours\n");
    // Deleted by them: one conflict, theirs' pane empty, the base in the middle.
    let c = t.conflict("by-them.txt");
    assert_eq!(c.kind, ConflictKind::DeletedByThem);
    assert!(c.merge.whole && c.has(Side::Ours) && !c.has(Side::Theirs));
    assert_eq!(c.merge.text(), "a\nb\n");
    assert!(c.merge.theirs.is_empty());
    // "Accept All from" the deleting side stages the deletion; from the
    // other side the file.
    repo.resolve_with(&t.path("by-them.txt"), Side::Theirs)
        .unwrap();
    assert!(!t.path("by-them.txt").exists());
    repo.resolve_with(&t.path("by-us.txt"), Side::Theirs)
        .unwrap();
    assert_eq!(t.read("by-us.txt"), "a\nB theirs\n");
    repo.resolve_with(&t.path("keep-ours.txt"), Side::Ours)
        .unwrap();
    assert_eq!(t.read("keep-ours.txt"), "a\nB ours\n");
    repo.resolve_with(&t.path("drop-theirs.txt"), Side::Ours)
        .unwrap();
    assert!(!t.path("drop-theirs.txt").exists());
    // Ours' lines accepted with the arrow, then Mark Resolved.
    t.resolve("typed.txt", &[Ours]);
    assert_eq!(t.git(&["show", ":typed.txt"]), "a\nB ours\n");
    assert_eq!(t.unmerged(), "");
    let status = t.status();
    assert!(status.contains("D  by-them.txt"), "{status}");
    assert!(status.contains("A  by-us.txt"), "{status}");
    repo.continue_operation("merged").unwrap();
    assert_eq!(repo.operation(), None);
}

#[test]
fn resolves_crlf_files_odd_names_and_bytes() {
    use Resolution::*;
    let crlf = |s: &str| s.replace('\n', "\r\n");
    let (base, ours, theirs) = (crlf(BASE), crlf(OURS), crlf(THEIRS));
    let name = "dir é/sp ace [xy].txt";
    let Some(t) = T::merging(&[
        ("crlf.txt", Some(&base), Some(&ours), Some(&theirs)),
        ("open.txt", Some("a\nb"), Some("a\nours"), Some("a\ntheirs")),
        (name, Some(BASE), Some(OURS), Some(THEIRS)),
        // A name the one above would match as a pattern.
        (
            "dir é/sp ace x.txt",
            Some("a\n"),
            Some("ours\n"),
            Some("theirs\n"),
        ),
    ]) else {
        return;
    };
    let repo = &t.repo;
    t.resolve("crlf.txt", &[Theirs, Theirs, OursTheirs]);
    assert_eq!(t.read("crlf.txt"), crlf(MIXED));
    assert_eq!(t.git(&["show", ":crlf.txt"]), crlf(MIXED));
    t.resolve("open.txt", &[TheirsOurs]);
    assert_eq!(t.git(&["show", ":open.txt"]), "a\ntheirs\nours");
    t.resolve(name, &[Ours, Unresolved, Ours]);
    // The other file is untouched by it.
    assert_eq!(repo.unmerged().unwrap().len(), 1);
    assert_eq!(t.conflict("dir é/sp ace x.txt").merge.unresolved(), 1);
    repo.resolve_with(&t.path("dir é/sp ace x.txt"), Side::Theirs)
        .unwrap();
    assert_eq!(t.read("dir é/sp ace x.txt"), "theirs\n");
    assert_eq!(t.unmerged(), "");
    assert_eq!(t.read(name), OURS);

    // `core.autocrlf`: the index holds LF; the result is the index's text.
    let t = T::new().unwrap();
    t.git(&["config", "core.autocrlf", "true"]);
    t.diverge(&[("auto.txt", Some(&base), Some(&ours), Some(&theirs))]);
    assert!(!t.run(&["merge", "feature"]).status.success());
    assert_eq!(t.conflict("auto.txt").merge.text(), BASE);
    t.resolve("auto.txt", &[Theirs, Theirs, Theirs]);
    assert_eq!(t.git(&["show", ":auto.txt"]), THEIRS);
    assert_eq!(t.unmerged(), "");

    // Bytes that are no text: only a whole side can be taken.
    let t = T::new().unwrap();
    let write = |bytes: &[u8]| {
        std::fs::write(t.path("blob.bin"), bytes).unwrap();
        t.git(&["add", "-A"]);
        t.git(&["commit", "-q", "-m", "bin"]);
    };
    write(b"\x00\x01base");
    t.git(&["checkout", "-q", "-b", "feature"]);
    write(b"\x00\x01theirs\xff");
    t.git(&["checkout", "-q", "trunk"]);
    write(b"\x00\x01ours\xfe");
    assert!(!t.run(&["merge", "feature"]).status.success());
    let c = t.conflict("blob.bin");
    assert!(c.binary && c.merge.whole);
    t.repo
        .resolve_with(&t.path("blob.bin"), Side::Theirs)
        .unwrap();
    assert_eq!(
        std::fs::read(t.path("blob.bin")).unwrap(),
        b"\x00\x01theirs\xff"
    );
    assert_eq!(t.unmerged(), "");
}

#[test]
fn nothing_typed_is_overwritten_by_mark_resolved() {
    // The rule on its own.
    // Nothing chosen: the file as it stands is added, git's or typed.
    assert_eq!(mark_plan(true, false, "f"), MarkPlan::AddFile);
    assert_eq!(mark_plan(false, false, "f"), MarkPlan::AddFile);
    // Chosen: written over git's own file, never over a typed one.
    assert_eq!(mark_plan(true, true, "f"), MarkPlan::WriteResult);
    assert!(matches!(mark_plan(false, true, "f"), MarkPlan::Refuse(_)));
    assert!(has_markers(b"a\n<<<<<<< HEAD\nb\n"));
    assert!(has_markers(b"a\r\n>>>>>>>\r\n"));
    assert!(!has_markers(b"a\n=======\n<<<<<<<<<< ten\n"));
    // Unsaved edits in an editor are typed text too (the card checks).
    assert!(matches!(MarkPlan::unsaved("f"), MarkPlan::Refuse(why) if why.contains("unsaved")));

    let files = [
        ("f.txt", Some(BASE), Some(OURS), Some(THEIRS)),
        ("new.txt", None, Some("ours\n"), Some("theirs\n")),
        ("by-them.txt", Some("a\nb\n"), Some("a\nB ours\n"), None),
        ("by-us.txt", Some("a\nb\n"), None, Some("a\nB theirs\n")),
    ];
    let Some(t) = T::merging(&files) else {
        return;
    };
    let repo = &t.repo;
    // As git left them, every kind is untouched, whatever the marker style.
    for (name, ..) in files {
        assert!(repo.work_untouched(&t.conflict(name)).unwrap(), "{name}");
    }
    // One character typed, a line ending changed aside.
    let typed = t.read("f.txt").replace("three\n", "three, by hand\n");
    t.write("f.txt", &typed.replace('\n', "\r\n"));
    assert!(!repo.work_untouched(&t.conflict("f.txt")).unwrap());
    t.write("f.txt", &t.read("f.txt").replace("three, by hand", "three"));
    assert!(repo.work_untouched(&t.conflict("f.txt")).unwrap());
    // Resolved by hand in an editor: not git's file any more.
    t.write("f.txt", MIXED);
    assert!(!repo.work_untouched(&t.conflict("f.txt")).unwrap());
    t.write("by-them.txt", "a\nB ours, and more\n");
    assert!(!repo.work_untouched(&t.conflict("by-them.txt")).unwrap());
    std::fs::remove_file(t.path("by-us.txt")).unwrap();
    assert!(!repo.work_untouched(&t.conflict("by-us.txt")).unwrap());
    // Nothing of the check is left behind in the git directory.
    let left: Vec<_> = std::fs::read_dir(repo.root.join(".git/weep"))
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");

    // `merge.conflictStyle = diff3`: git's file has the base in it.
    let t = T::new().unwrap();
    t.git(&["config", "merge.conflictStyle", "diff3"]);
    t.diverge(&F);
    assert!(!t.run(&["merge", "feature"]).status.success());
    assert!(t.read("f.txt").contains("|||||||"));
    assert!(t.repo.work_untouched(&t.conflict("f.txt")).unwrap());
}

#[test]
fn keeps_the_result_beside_the_repository() {
    let Some(t) = T::merging(&F) else {
        return;
    };
    let repo = &t.repo;
    let c = t.conflict("f.txt");
    assert_eq!(repo.load_result(&c.stages), None);
    let text = c.merge.take_simple(None);
    repo.save_result(&c.stages, &text).unwrap();
    // Read again as a tab opened later would: the choice is there.
    let stages = repo.stages(&t.path("f.txt")).unwrap().unwrap();
    let kept = repo.load_result(&stages).unwrap();
    assert_eq!(kept, text);
    let again = repo
        .conflict(&t.path("f.txt"), Some(&kept))
        .unwrap()
        .unwrap();
    assert_eq!(again.merge.simple_left(None), 0);
    // git does not see it.
    assert!(!t.status().contains("weep"));
    // Other stages, another result; resolved, it is forgotten.
    assert_eq!(repo.load_result(&Stages::default()), None);
    repo.drop_result(&stages);
    assert_eq!(repo.load_result(&stages), None);
}

#[test]
fn creates_and_checks_out_branches() {
    let Some(t) = T::new() else {
        return;
    };
    t.commit("base", &[("f.txt", Some("a\n"))]);
    let repo = &t.repo;
    for good in ["feature", "fix/issue-12", "é-branch", "v1.0"] {
        repo.check_branch_name(good)
            .unwrap_or_else(|e| panic!("{good}: {e}"));
    }
    for bad in [
        "",
        "two words",
        "-dash",
        "a..b",
        "ends.lock",
        "ends/",
        "a~b",
        "a:b",
        "@{-1}",
        "HEAD",
    ] {
        let e = repo.check_branch_name(bad).expect_err(bad);
        assert!(!format!("{e}").contains("fatal:"), "{e}");
    }
    // What Fleet makes of a bad name passes git's check.
    for typed in ["bad name..", "two words", "a~b:c", "ends.lock", "x//y"] {
        let made = sanitize_branch_name(typed);
        repo.check_branch_name(&made)
            .unwrap_or_else(|e| panic!("{typed} -> {made}: {e}"));
    }
    t.write("f.txt", "edited\n");
    assert!(!repo.branch_exists("fix/issue-12"));
    let report = repo.create_branch("fix/issue-12").unwrap();
    assert_eq!(report, "Switched to a new branch 'fix/issue-12'");
    assert!(repo.branch_exists("fix/issue-12"));
    assert_eq!(repo.branch().as_deref(), Some("fix/issue-12"));
    // The work tree's change comes along.
    assert_eq!(t.read("f.txt"), "edited\n");
    let e = repo.create_branch("trunk").unwrap_err();
    assert!(format!("{e}").contains("already exists"), "{e}");
    assert_eq!(
        repo.checkout_report("trunk").unwrap(),
        "Switched to branch 'trunk'"
    );
    assert!(repo.checkout_report("no-such").is_err());
    assert!(repo.remote_branches().is_empty());
    // Before the first commit a branch can be named too.
    let t = T::new().unwrap();
    t.repo.create_branch("start").unwrap();
    assert_eq!(t.git(&["symbolic-ref", "--short", "HEAD"]).trim(), "start");
}

/// A checkout git refuses keeps the branch and the work tree's change; a
/// remote branch's row checks out its local name, which git makes as a
/// branch tracking it, slashes in the name included.
#[test]
fn refused_and_remote_checkouts() {
    let Some(t) = T::new() else {
        return;
    };
    t.commit("base", &[("f.txt", Some("a\n"))]);
    t.git(&["checkout", "-q", "-b", "feature/one"]);
    t.commit("one", &[("f.txt", Some("b\n"))]);
    t.git(&["checkout", "-q", "trunk"]);
    t.write("f.txt", "c\n");
    let e = t.repo.checkout_report("feature/one").unwrap_err();
    assert!(format!("{e:#}").contains("would be overwritten"), "{e:#}");
    assert_eq!(t.repo.branch().as_deref(), Some("trunk"));
    assert_eq!(t.read("f.txt"), "c\n");
    t.git(&["checkout", "--", "f.txt"]);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clone");
    t.git(&[
        "clone",
        "-q",
        &t.repo.root.to_string_lossy(),
        &path.to_string_lossy(),
    ]);
    let clone = Repo { root: path };
    let remote = clone
        .remote_branch_rows()
        .into_iter()
        .find(|r| r.name == "origin/feature/one")
        .expect("origin/feature/one");
    assert_eq!(remote.local_name(), "feature/one");
    let report = clone.checkout_report(remote.local_name()).unwrap();
    assert!(report.contains("feature/one"), "{report}");
    assert_eq!(clone.branch().as_deref(), Some("feature/one"));
    assert_eq!(clone.upstream().as_deref(), Some("origin/feature/one"));
}

#[test]
fn draws_only_a_side_taken_as_resolved() {
    let base = "a\nb\nc\n";
    let m = Merge::new(base, "a\nB\nc\n", "a\nb2\nc\n", base);
    assert!(!m.is_taken(1));
    assert_eq!(m.changed_rows(), vec![false; 3]);
    // Typed into the conflict: still a conflict (Fleet's merge-27); the
    // typed rows marked.
    let m = Merge::new(base, "a\nB\nc\n", "a\nb2\nc\n", "a\nb typed\nx\nc\n");
    assert_eq!(m.regions[1].resolution, Some(Resolution::Edited));
    assert!(!m.is_taken(1));
    assert_eq!(m.changed_rows(), vec![false, true, true, false]);
    // Ours taken: resolved; both, too.
    let m = Merge::new(
        base,
        "a\nB\nc\n",
        "a\nb2\nc\n",
        &m.take(1, Resolution::Ours).unwrap(),
    );
    assert!(m.is_taken(1));
    let both = m.take(1, Resolution::OursTheirs).unwrap();
    assert_eq!(both, "a\nB\nb2\nc\n");
    let m = Merge::new(base, "a\nB\nc\n", "a\nb2\nc\n", &both);
    assert!(m.is_taken(1));
    assert_eq!(m.changed_rows(), vec![false, true, true, false]);
    // Line endings aside.
    let m = Merge::new("a\r\nb\r\n", "a\r\nb\r\n", "a\r\nb\r\n", "a\nb\n");
    assert_eq!(m.changed_rows(), vec![false, false]);
}

#[test]
fn finds_the_marker_blocks_and_takes_their_sides() {
    let text = "keep\n<<<<<<< HEAD\nours\n=======\ntheirs 1\ntheirs 2\n>>>>>>> feature\nmid\n\
                <<<<<<< HEAD\no\n||||||| base\nb\n=======\nt\n>>>>>>> feature\n\
                <<<<<<< lone\nno end\n";
    let lines: Vec<&str> = text.lines().collect();
    let blocks = marker_blocks(&lines);
    assert_eq!(
        blocks,
        vec![
            MarkerBlock {
                start: 1,
                base: None,
                middle: 3,
                end: 6
            },
            MarkerBlock {
                start: 8,
                base: Some(10),
                middle: 12,
                end: 14
            },
        ]
    );
    let b = blocks[0];
    assert_eq!(b.ours_rows(), 1..3);
    assert_eq!(b.theirs_rows(), 4..7);
    assert_eq!(b.take(&lines, MarkerChoice::Yours), vec!["ours"]);
    assert_eq!(
        b.take(&lines, MarkerChoice::Both),
        vec!["ours", "theirs 1", "theirs 2"]
    );
    assert_eq!(blocks[1].take(&lines, MarkerChoice::Theirs), vec!["t"]);
    assert_eq!(blocks[1].ours_rows(), 8..10);
    // A marker needs its space: `<<<<<<<<` is text.
    assert!(marker_blocks(&["<<<<<<<<", "=======", ">>>>>>> x"]).is_empty());
    // No separator: not a block.
    assert!(marker_blocks(&["<<<<<<< a", "x", ">>>>>>> b"]).is_empty());
    // A second start inside a block starts it over.
    let again = ["<<<<<<< a", "<<<<<<< a", "o", "=======", "t", ">>>>>>> b"];
    assert_eq!(marker_blocks(&again)[0].start, 1);
    // diff3 with CRLF endings left on the lines, an empty ours side and no
    // final newline.
    let crlf: Vec<&str> = "<<<<<<< HEAD\r\n||||||| base\r\nb\r\n=======\r\nt\r\n>>>>>>> x"
        .split('\n')
        .collect();
    let blocks = marker_blocks(&crlf);
    assert_eq!(
        blocks,
        vec![MarkerBlock {
            start: 0,
            base: Some(1),
            middle: 3,
            end: 5
        }]
    );
    assert!(blocks[0].take(&crlf, MarkerChoice::Yours).is_empty());
    assert_eq!(blocks[0].take(&crlf, MarkerChoice::Theirs), vec!["t\r"]);
    assert_eq!(MarkerChoice::Both.label(), "Accept Both");
}

impl T {
    /// The stage-0 text the index holds for `name` once resolved (None:
    /// the index no longer has the path), after checking no stage is left.
    fn staged(&self, name: &str) -> Option<String> {
        let unmerged = self.git(&["ls-files", "-u", "--", name]);
        assert_eq!(unmerged, "", "{name} is still unmerged");
        let listed = self.git(&["ls-files", "-s", "--", name]);
        (!listed.is_empty()).then(|| self.git(&["show", &format!(":{name}")]))
    }

    /// The card's result made by taking `to` for the file's first change.
    fn taken(&self, name: &str, to: Resolution) -> String {
        let c = self.conflict(name);
        c.merge.take(changes(&c.merge)[0], to).unwrap()
    }
}

#[test]
fn marks_resolved_as_fleet_does_for_every_kind() {
    // The merge-editor lane's second pass in Fleet 1.48: with nothing
    // chosen the work tree's file is added as git left it, nothing
    // written; with anything chosen or typed the result is written.
    use Resolution::*;
    let both = Some("a\nb\n");
    let files = [
        ("uu.txt", Some(BASE), Some(OURS), Some(THEIRS)),
        ("uu-partial.txt", Some(BASE), Some(OURS), Some(THEIRS)),
        ("aa.txt", None, Some("ours\n"), Some("theirs\n")),
        ("ud.txt", both, Some("a\nB ours\n"), None),
        ("du.txt", both, None, Some("a\nB theirs\n")),
        ("ud-taken-theirs.txt", both, Some("a\nB ours\n"), None),
        ("ud-taken-ours.txt", both, Some("a\nB ours\n"), None),
        ("du-typed.txt", both, None, Some("a\nB theirs\n")),
        ("ud-undone.txt", both, Some("a\nB ours\n"), None),
        ("hand.txt", Some(BASE), Some(OURS), Some(THEIRS)),
        ("hand-chosen.txt", Some(BASE), Some(OURS), Some(THEIRS)),
    ];
    let Some(t) = T::merging(&files) else {
        return;
    };
    let repo = &t.repo;
    let mark = |name: &str, text: &str| repo.mark_card_resolved(&t.path(name), text, name);
    let base = |name: &str| t.conflict(name).merge.text();

    // Both modified, nothing chosen: git's file with its markers is added
    // (Fleet: stage 0 holds the work tree's blob, the markers in it).
    let on_disk = t.read("uu.txt");
    assert!(has_markers(on_disk.as_bytes()));
    mark("uu.txt", &base("uu.txt")).unwrap();
    assert_eq!(t.staged("uu.txt").as_deref(), Some(on_disk.as_str()));
    assert_eq!(t.read("uu.txt"), on_disk);
    // One conflict taken, the others left: the result is written, the
    // base's lines where nothing was taken.
    let partial = t.taken("uu-partial.txt", Ours);
    mark("uu-partial.txt", &partial).unwrap();
    assert_eq!(t.read("uu-partial.txt"), partial);
    assert_eq!(
        t.staged("uu-partial.txt").as_deref(),
        Some(partial.as_str())
    );
    // Both added, nothing chosen: the markers (merge-12).
    let on_disk = t.read("aa.txt");
    mark("aa.txt", "").unwrap();
    assert!(has_markers(t.staged("aa.txt").unwrap().as_bytes()));
    assert_eq!(t.read("aa.txt"), on_disk);
    // Modify/delete, nothing chosen: the side that kept the file, as git
    // left it on disk; the base the pane showed is not written.
    mark("ud.txt", &base("ud.txt")).unwrap();
    assert_eq!(t.staged("ud.txt").as_deref(), Some("a\nB ours\n"));
    assert_eq!(t.read("ud.txt"), "a\nB ours\n");
    mark("du.txt", &base("du.txt")).unwrap();
    assert_eq!(t.staged("du.txt").as_deref(), Some("a\nB theirs\n"));
    // The deleting side taken with its arrow: an empty file is written
    // and added, not the deletion.
    let empty = t.taken("ud-taken-theirs.txt", Theirs);
    assert_eq!(empty, "");
    mark("ud-taken-theirs.txt", &empty).unwrap();
    assert_eq!(t.staged("ud-taken-theirs.txt").as_deref(), Some(""));
    assert_eq!(t.read("ud-taken-theirs.txt"), "");
    // The keeping side taken: its text.
    let ours = t.taken("ud-taken-ours.txt", Ours);
    mark("ud-taken-ours.txt", &ours).unwrap();
    assert_eq!(
        t.staged("ud-taken-ours.txt").as_deref(),
        Some("a\nB ours\n")
    );
    // Typed into the result: what was typed, written and added.
    mark("du-typed.txt", "a TYPED\nb\n").unwrap();
    assert_eq!(t.read("du-typed.txt"), "a TYPED\nb\n");
    assert_eq!(t.staged("du-typed.txt").as_deref(), Some("a TYPED\nb\n"));
    // Typed, then undone back to the base (another line ending aside):
    // nothing chosen.
    mark("ud-undone.txt", "a\r\nb\r\n").unwrap();
    assert_eq!(t.staged("ud-undone.txt").as_deref(), Some("a\nB ours\n"));
    // Resolved by hand in an editor, nothing chosen in the card: the
    // hand's text is added. Something chosen too: refused, nothing
    // written, the file still unmerged and as the hand left it.
    t.write("hand.txt", MIXED);
    mark("hand.txt", &base("hand.txt")).unwrap();
    assert_eq!(t.staged("hand.txt").as_deref(), Some(MIXED));
    t.write("hand-chosen.txt", MIXED);
    let chosen = t.taken("hand-chosen.txt", Theirs);
    let e = mark("hand-chosen.txt", &chosen).unwrap_err();
    assert!(format!("{e}").contains("edited outside the card"), "{e}");
    assert_eq!(t.read("hand-chosen.txt"), MIXED);
    assert!(!t
        .git(&["ls-files", "-u", "--", "hand-chosen.txt"])
        .is_empty());
    assert!(result_chosen(
        &t.conflict("hand-chosen.txt").merge.base,
        &chosen
    ));

    // Deleted on both (a rename to two names): nothing on disk, the path
    // leaves the index; the names each side gave are added as they stand.
    let t = T::new().unwrap();
    t.commit("base", &[("old.txt", Some("one\ntwo\nthree\n"))]);
    t.git(&["checkout", "-q", "-b", "feature"]);
    t.git(&["mv", "old.txt", "b.txt"]);
    t.git(&["commit", "-q", "-m", "theirs"]);
    t.git(&["checkout", "-q", "trunk"]);
    t.git(&["mv", "old.txt", "a.txt"]);
    t.git(&["commit", "-q", "-m", "ours"]);
    assert!(!t.run(&["merge", "feature"]).status.success());
    let c = t.conflict("old.txt");
    assert_eq!(c.kind, ConflictKind::BothDeleted);
    let repo = &t.repo;
    repo.mark_card_resolved(&t.path("old.txt"), &c.merge.text(), "old.txt")
        .unwrap();
    assert_eq!(t.staged("old.txt"), None);
    assert!(!t.path("old.txt").exists());
    let a = t.conflict("a.txt");
    repo.mark_card_resolved(&t.path("a.txt"), &a.merge.text(), "a.txt")
        .unwrap();
    assert_eq!(t.staged("a.txt").as_deref(), Some("one\ntwo\nthree\n"));
}
