//! The blame column's words and shade, as Fleet draws them (M10 git pass,
//! `blame-01`, `blame-02`): a commit of today reads `16:21`, one of this
//! year `Jan 1`, an older one `Dec 31, 2025`; the bar fades with the
//! commit's age.

use crate::{civil_from_days, tz_seconds, BlameLine, MONTHS};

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
}
