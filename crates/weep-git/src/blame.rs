//! The blame column's words and shade, as Fleet draws them (M10 git pass,
//! `blame-01`, `blame-02`): a commit of today reads `16:21`, one of this
//! year `Jan 1`, an older one `Dec 31, 2025`; the bar fades with the
//! commit's age.
//!
//! M12: the author as code vision (`weep.editor.showCodeAuthor`): who
//! wrote a declaration, from the same blame (`code_author`).

use crate::{civil_from_days, git, tz_seconds, BlameLine, Repo, MONTHS};

/// A local date and time as `Repo::blame` swaps it in (`2026-12-02T16:21`,
/// git's `format-local`): year, month, day, and the minutes of the day.
fn parse_local(local: &str) -> Option<(i64, u32, u32, i64)> {
    let (date, time) = local.split_once('T').unwrap_or((local, ""));
    let mut parts = date.split('-');
    let y = parts.next()?.parse().ok()?;
    let m = parts.next()?.parse().ok()?;
    let d = parts.next()?.parse().ok()?;
    let mut hm = time.split(':');
    let h: i64 = hm.next().and_then(|h| h.parse().ok()).unwrap_or(0);
    let min: i64 = hm.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    Some((y, m, d, h * 60 + min))
}

/// Days since 1970-01-01 of a civil date (the inverse of `civil_from_days`).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let (m, d) = (m as i64, d as i64);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The machine's offset from UTC in seconds at `unix`, read off git's local
/// rendering of that instant (`local`, minutes precision).
pub fn local_offset(unix: i64, local: &str) -> Option<i64> {
    let (y, m, d, minutes) = parse_local(local)?;
    let local_secs = days_from_civil(y, m, d) * 86_400 + minutes * 60;
    // git dropped the seconds: round the difference to whole minutes.
    let diff = local_secs - unix.div_euclid(60) * 60;
    Some(diff.div_euclid(60) * 60)
}

/// A commit's date as Fleet's blame column prints it, against `now` (unix
/// seconds): `16:21` on the day it was made, `Jan 1` later that year,
/// `Dec 31, 2025` after. `local` is the commit's local time from git
/// (`2026-01-01T00:00`); `offset` the machine's offset, which also gives
/// today's date.
pub fn blame_date(local: &str, offset: i64, now: i64) -> Option<String> {
    let (y, m, d, minutes) = parse_local(local)?;
    let (ty, tm, td) = civil_from_days((now + offset).div_euclid(86_400));
    let month = MONTHS[(m.clamp(1, 12) - 1) as usize];
    Some(if (y, m, d) == (ty, tm, td) {
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    } else if y == ty {
        format!("{month} {d}")
    } else {
        format!("{month} {d}, {y}")
    })
}

/// How strong a blame bar is for a commit `age` seconds old: full today,
/// falling in a straight line to `floor` at `span_days`, and `floor` after.
pub fn age_fade(age: i64, span_days: f32, floor: f32) -> f32 {
    if span_days <= 0. {
        return floor;
    }
    let days = age.max(0) as f32 / 86_400.;
    (1. - (1. - floor) * days / span_days).max(floor)
}

impl BlameLine {
    /// The column's date for this line against `now`; nothing for an
    /// uncommitted line. Before `Repo::blame` swapped in the local time the
    /// date is `author-time` and the author's zone stands in for the
    /// machine's.
    pub fn date_label(&self, now: i64) -> Option<String> {
        if self.uncommitted {
            return None;
        }
        if let Ok(unix) = self.date.parse::<i64>() {
            let offset = tz_seconds(&self.tz);
            let local = unix + offset;
            let (y, m, d) = civil_from_days(local.div_euclid(86_400));
            let minutes = local.rem_euclid(86_400) / 60;
            let iso = format!(
                "{y:04}-{m:02}-{d:02}T{:02}:{:02}",
                minutes / 60,
                minutes % 60
            );
            return blame_date(&iso, offset, now);
        }
        let offset = local_offset(self.time, &self.date).unwrap_or(0);
        blame_date(&self.date, offset, now)
    }
}

/// A declaration's author as its code vision entry names it (M12): the
/// author of the most of its committed lines, how many other authors wrote
/// the rest, and whether some of its lines are not committed yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeAuthor {
    /// None: no line of it is committed (a new declaration).
    pub name: Option<String>,
    pub others: usize,
    pub modified: bool,
}

impl CodeAuthor {
    /// As the IDEs' entry reads (the live probe, section 8): `Probe`,
    /// `Probe +2` when two more authors wrote lines of it, and `new *` for
    /// a declaration none of whose lines is committed. A committed one with
    /// uncommitted lines in it ends in ` *` (`Probe +1 *`).
    pub fn label(&self) -> String {
        let Some(name) = &self.name else {
            return "new *".into();
        };
        let mut label = name.clone();
        if self.others > 0 {
            label.push_str(&format!(" +{}", self.others));
        }
        if self.modified {
            label.push_str(" *");
        }
        label
    }
}

/// Who wrote a declaration, from the blame of its rows: the author with
/// the most committed lines, then the count of the other authors. A row
/// that is not committed (git's all-zero commit, or `None`: a row typed
/// since the blame was read) counts for nobody and marks the declaration
/// modified. A tie goes to the author whose newest line is newer, then to
/// the name first in order. Nothing for no rows.
pub fn code_author<'a>(
    rows: impl IntoIterator<Item = Option<&'a BlameLine>>,
) -> Option<CodeAuthor> {
    // By author: lines, newest time.
    let mut authors: Vec<(&str, usize, i64)> = Vec::new();
    let mut any = false;
    let mut modified = false;
    for row in rows {
        any = true;
        let Some(line) = row.filter(|l| !l.uncommitted) else {
            modified = true;
            continue;
        };
        match authors.iter_mut().find(|a| a.0 == line.author) {
            Some(a) => {
                a.1 += 1;
                a.2 = a.2.max(line.time);
            }
            None => authors.push((&line.author, 1, line.time)),
        }
    }
    if !any {
        return None;
    }
    let top = authors
        .iter()
        .min_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(b.0)));
    Some(CodeAuthor {
        name: top.map(|t| t.0.to_string()),
        others: authors.len().saturating_sub(1),
        modified,
    })
}

impl Repo {
    /// The commit HEAD names (`git rev-parse HEAD`), nothing on an unborn
    /// branch: what a blame is cached against.
    pub fn head_id(&self) -> Option<String> {
        let out = git(&self.root, &["rev-parse", "--verify", "--quiet", "HEAD"]).ok()?;
        let id = String::from_utf8_lossy(&out).trim().to_string();
        (!id.is_empty()).then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-02T16:21:00Z.
    const NOW: i64 = 1_796_228_460;

    #[test]
    fn dates_read_as_fleet_prints_them() {
        // blame-01: today's commit by its time, one of this year by its day.
        assert_eq!(
            blame_date("2026-12-02T16:21", 0, NOW).as_deref(),
            Some("16:21")
        );
        assert_eq!(
            blame_date("2026-12-02T09:05", 0, NOW).as_deref(),
            Some("09:05")
        );
        assert_eq!(
            blame_date("2026-01-01T00:00", 0, NOW).as_deref(),
            Some("Jan 1")
        );
        assert_eq!(
            blame_date("2025-12-31T18:00", 0, NOW).as_deref(),
            Some("Dec 31, 2025")
        );
        assert_eq!(blame_date("soon", 0, NOW), None);
        // Today is the machine's day: at 16:21 UTC it is already the 3rd in
        // Tokyo, where a commit of the 2nd is "Dec 2".
        assert_eq!(
            blame_date("2026-12-02T23:00", 9 * 3600, NOW).as_deref(),
            Some("Dec 2")
        );
    }

    #[test]
    fn the_offset_comes_from_gits_local_time() {
        assert_eq!(local_offset(NOW, "2026-12-02T17:21"), Some(3600));
        assert_eq!(local_offset(NOW + 59, "2026-12-02T16:21"), Some(0));
        assert_eq!(local_offset(NOW, "2026-12-02T11:21"), Some(-5 * 3600));
        assert_eq!(local_offset(NOW, "2026-12-03T01:21"), Some(9 * 3600));
        assert_eq!(local_offset(NOW, "x"), None);
    }

    #[test]
    fn bars_fade_with_age() {
        assert_eq!(age_fade(0, 330., 0.25), 1.);
        assert_eq!(age_fade(-5, 330., 0.25), 1.);
        // blame-01: an 11-month-old commit at about a quarter.
        let eleven_months = 335 * 86_400;
        assert_eq!(age_fade(eleven_months, 330., 0.25), 0.25);
        let half = age_fade(165 * 86_400, 330., 0.25);
        assert!((half - 0.625).abs() < 1e-4, "{half}");
        assert_eq!(age_fade(10 * 365 * 86_400, 330., 0.25), 0.25);
    }

    #[test]
    fn a_line_labels_itself() {
        let mut line = BlameLine {
            short_id: "abc1234".into(),
            author: "Probe".into(),
            date: "2026-01-01T00:00".into(),
            tz: "+0000".into(),
            summary: "Base".into(),
            uncommitted: false,
            time: 1_767_225_600,
        };
        assert_eq!(line.date_label(NOW).as_deref(), Some("Jan 1"));
        // Unswapped: author-time in the author's zone.
        line.date = "1796228400".into();
        assert_eq!(line.date_label(NOW).as_deref(), Some("16:20"));
        line.uncommitted = true;
        assert_eq!(line.date_label(NOW), None);
    }

    fn by(author: &str, time: i64, uncommitted: bool) -> BlameLine {
        BlameLine {
            short_id: if uncommitted { "0000000" } else { "abc1234" }.into(),
            author: if uncommitted {
                "Not Committed Yet"
            } else {
                author
            }
            .into(),
            date: "2026-01-01T00:00".into(),
            tz: "+0000".into(),
            summary: String::new(),
            uncommitted,
            time,
        }
    }

    #[test]
    fn the_author_of_most_lines_names_a_declaration() {
        let lines = [
            by("Ada Quill", 10, false),
            by("Bo Marsh", 20, false),
            by("Ada Quill", 5, false),
            by("Cy Fenn", 30, false),
        ];
        let author = code_author(lines.iter().map(Some)).unwrap();
        assert_eq!(author.name.as_deref(), Some("Ada Quill"));
        assert_eq!(author.others, 2);
        assert!(!author.modified);
        assert_eq!(author.label(), "Ada Quill +2");
        let one = code_author(lines[..1].iter().map(Some)).unwrap();
        assert_eq!(one.label(), "Ada Quill");
    }

    #[test]
    fn uncommitted_lines_count_for_nobody_and_mark_the_entry() {
        let lines = [
            by("Ada Quill", 10, false),
            by("", 0, true),
            by("", 0, true),
            by("", 0, true),
        ];
        let some = |l: &[BlameLine]| code_author(l.iter().map(Some)).map(|a| a.label());
        assert_eq!(some(&lines).as_deref(), Some("Ada Quill *"));
        // Wholly uncommitted, or typed since the blame: the IDEs' "new *".
        assert_eq!(some(&lines[1..]).as_deref(), Some("new *"));
        assert_eq!(code_author([None, None]).unwrap().label(), "new *");
        assert_eq!(
            code_author([Some(&lines[0]), None]).unwrap().label(),
            "Ada Quill *"
        );
        assert_eq!(code_author(std::iter::empty()), None);
    }

    #[test]
    fn a_tie_goes_to_the_newer_then_the_first_name() {
        let lines = [by("Bo Marsh", 10, false), by("Ada Quill", 20, false)];
        assert_eq!(
            code_author(lines.iter().map(Some)).unwrap().label(),
            "Ada Quill +1"
        );
        let lines = [by("Bo Marsh", 20, false), by("Ada Quill", 10, false)];
        assert_eq!(
            code_author(lines.iter().map(Some)).unwrap().label(),
            "Bo Marsh +1"
        );
        let lines = [by("Bo Marsh", 10, false), by("Ada Quill", 10, false)];
        assert_eq!(
            code_author(lines.iter().map(Some)).unwrap().label(),
            "Ada Quill +1"
        );
    }

    #[test]
    fn a_repository_names_its_declarations_authors() {
        use std::path::Path;
        use std::process::Command;
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path();
        let commit = |name: &str, file: &str| {
            for args in [
                vec!["add", file],
                vec![
                    "-c",
                    &format!("user.name={name}"),
                    "-c",
                    "user.email=probe@example.com",
                    "commit",
                    "-q",
                    "-m",
                    "change",
                ],
            ] {
                let ok = Command::new("git")
                    .args(&args)
                    .current_dir(work)
                    .output()
                    .unwrap()
                    .status
                    .success();
                assert!(ok, "git {}", args.join(" "));
            }
        };
        let repo = Repo::init(work).expect("git init");
        assert_eq!(repo.head_id(), None, "no commit yet");
        let path = work.join("lib.rs");
        std::fs::write(&path, "fn a() {\n    one();\n}\n").unwrap();
        commit("Ada Quill", "lib.rs");
        let first = repo.head_id().expect("a commit");
        std::fs::write(&path, "fn a() {\n    one();\n    two();\n}\n").unwrap();
        commit("Bo Marsh", "lib.rs");
        assert_ne!(repo.head_id().as_ref(), Some(&first));
        std::fs::write(&path, "fn a() {\n    one();\n    two();\n    three();\n}\n").unwrap();
        let lines = repo.blame(Path::new(&path)).unwrap();
        assert_eq!(lines.len(), 5);
        assert!(lines[3].uncommitted);
        // Three lines Ada's, one Bo's, one not committed.
        assert_eq!(
            code_author(lines.iter().map(Some)).unwrap().label(),
            "Ada Quill +1 *"
        );
        assert_eq!(
            code_author(lines[2..3].iter().map(Some)).unwrap().label(),
            "Bo Marsh"
        );
        assert_eq!(
            code_author(lines[2..4].iter().map(Some)).unwrap().label(),
            "Bo Marsh *"
        );
    }
}
