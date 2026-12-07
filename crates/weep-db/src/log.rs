//! The console's output log: an entry per thing a connection did (a
//! connect, a statement, a commit or rollback, a mode change, a disconnect)
//! with the server's notices that came with it, and the words each entry is
//! shown in. The words are WEEP's own, plain and short.

use crate::connections::{ServerInfo, Transactions};
use crate::session::{Closed, Ended};
use crate::value::{Error, ErrorKind, Notice, Outcome};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What a statement gave, without its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Summary {
    /// Rows fetched; `more` when the statement had more than the page.
    Rows {
        fetched: usize,
        more: bool,
    },
    Changed(u64),
    Done,
}

impl Summary {
    pub fn of(outcome: &Outcome) -> Summary {
        match outcome {
            Outcome::Rows(rows) => Summary::Rows {
                fetched: rows.rows.len(),
                more: rows.more,
            },
            Outcome::Changed(count) => Summary::Changed(*count),
            Outcome::Done => Summary::Done,
        }
    }
}

/// A statement's error, with where in the file it points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub error: Error,
    /// The error's position as a char offset in the file, where the
    /// database gave one and the statement came from a file.
    pub at: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Connected {
        info: ServerInfo,
        took: Duration,
    },
    NotConnected(Error),
    Ran {
        /// The statement's first line, shortened ([`first_line`]).
        statement: String,
        result: Result<Summary, Failure>,
        took: Duration,
    },
    /// A commit (`commit`) or a rollback.
    Ended {
        commit: bool,
        result: Result<Ended, Error>,
        took: Duration,
    },
    Mode(Transactions),
    /// The connection closed with a transaction of the user's open, which
    /// was rolled back unasked (the idle disconnect, a lost connection, the
    /// connection gone from its file).
    RolledBack,
    Closed(Closed),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub at: SystemTime,
    /// The connection's name.
    pub connection: String,
    pub what: What,
    /// The server's notices that came with it, in order.
    pub notices: Vec<Notice>,
}

/// What the console keeps of a statement it handed a worker, until the
/// result comes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub connection: String,
    /// The text sent.
    pub sql: String,
    /// Where that text starts in the file, as a char offset (the
    /// statement's `range.start`); none when it came from no file.
    pub start: Option<usize>,
}

/// The entries of a console, the oldest dropped past a limit.
#[derive(Clone, Debug)]
pub struct Log {
    entries: VecDeque<Entry>,
    limit: usize,
    /// Notices held for the request they came with, until its result.
    pending: HashMap<u64, Vec<Notice>>,
}

/// How many entries a log keeps unless told otherwise.
pub const LIMIT: usize = 1000;

impl Default for Log {
    fn default() -> Log {
        Log::new(LIMIT)
    }
}

impl Log {
    pub fn new(limit: usize) -> Log {
        Log {
            entries: VecDeque::new(),
            limit: limit.max(1),
            pending: HashMap::new(),
        }
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> + ExactSizeIterator {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Adds an entry, with the notices held for `id` (a worker event's id;
    /// 0 is the connect's).
    pub fn push(&mut self, id: Option<u64>, mut entry: Entry) {
        if let Some(held) = id.and_then(|id| self.pending.remove(&id)) {
            let mut notices = held;
            notices.append(&mut entry.notices);
            entry.notices = notices;
        }
        self.entries.push_back(entry);
        while self.entries.len() > self.limit {
            self.entries.pop_front();
        }
    }

    /// Holds a notice for the result of the request `id`, which comes after
    /// it ([`crate::Event::Notice`]).
    pub fn notice(&mut self, id: u64, notice: Notice) {
        self.pending.entry(id).or_default().push(notice);
    }

    /// A statement's result ([`crate::Event::Ran`]).
    pub fn ran(
        &mut self,
        id: u64,
        sent: &Sent,
        result: &Result<Outcome, Error>,
        took: Duration,
        at: SystemTime,
    ) {
        let result = match result {
            Ok(outcome) => Ok(Summary::of(outcome)),
            Err(error) => Err(Failure {
                at: position(sent.start, &sent.sql, error),
                error: error.clone(),
            }),
        };
        let entry = Entry {
            at,
            connection: sent.connection.clone(),
            what: What::Ran {
                statement: first_line(&sent.sql, STATEMENT_CHARS),
                result,
                took,
            },
            notices: Vec::new(),
        };
        self.push(Some(id), entry);
    }

    /// How many notices are held for results that have not come.
    pub fn pending(&self) -> usize {
        self.pending.values().map(Vec::len).sum()
    }
}

/// How long a statement's line in the log may be.
pub const STATEMENT_CHARS: usize = 80;

/// A statement's first line that has text, without the `;` and white
/// space round it, cut at `max` chars; `…` says something was left out
/// (the line's rest or the lines after it).
pub fn first_line(sql: &str, max: usize) -> String {
    let text = sql.trim();
    let text = text.strip_suffix(';').unwrap_or(text).trim_end();
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    let more = lines.next().is_some();
    let count = first.chars().count();
    if count > max {
        let cut: String = first.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    } else if more {
        format!("{first} …")
    } else {
        first.to_string()
    }
}

/// An error's position as a char offset in the file: the statement's start
/// there plus the position the database gave inside the text sent, kept
/// within that text.
pub fn position(start: Option<usize>, sql: &str, error: &Error) -> Option<usize> {
    let start = start?;
    let inside = error.position?.min(sql.chars().count());
    Some(start + inside)
}

/// A char offset's line and column, both from 1, as a person counts them.
pub fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut column = 1;
    for c in text.chars().take(offset) {
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

/// `1 row`, `3 rows`.
pub fn rows(count: u64) -> String {
    if count == 1 {
        "1 row".to_string()
    } else {
        format!("{count} rows")
    }
}

/// A time taken: `0 ms`, `12 ms`, `1.2 s`, `2 min 5 s`.
pub fn duration(took: Duration) -> String {
    let ms = took.as_millis();
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        let tenths = (ms + 50) / 100;
        if tenths % 10 == 0 {
            format!("{} s", tenths / 10)
        } else {
            format!("{}.{} s", tenths / 10, tenths % 10)
        }
    } else {
        let seconds = (ms + 500) / 1_000;
        format!("{} min {} s", seconds / 60, seconds % 60)
    }
}

/// The time of day an entry was made, `HH:MM:SS.mmm`, at `utc_offset`
/// seconds from UTC (the app knows the local one).
pub fn clock(at: SystemTime, utc_offset: i64) -> String {
    let ms = match at.duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_millis()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_millis()).unwrap_or(i64::MAX),
    };
    let in_day = (ms + utc_offset * 1_000).rem_euclid(86_400_000);
    let seconds = in_day / 1_000;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        seconds / 3_600,
        seconds / 60 % 60,
        seconds % 60,
        in_day % 1_000
    )
}

/// What a statement gave, or why it gave nothing.
pub fn result_words(
    result: &Result<Summary, Failure>,
    took: Duration,
    file: Option<&str>,
) -> String {
    let took = duration(took);
    match result {
        Ok(Summary::Rows {
            fetched,
            more: false,
        }) => {
            format!("{} fetched in {took}", rows(*fetched as u64))
        }
        Ok(Summary::Rows {
            fetched,
            more: true,
        }) => {
            format!(
                "first {} fetched in {took}, more not fetched",
                rows(*fetched as u64)
            )
        }
        Ok(Summary::Changed(count)) => format!("{} changed in {took}", rows(*count)),
        Ok(Summary::Done) => format!("done in {took}"),
        Err(failure) if failure.error.kind == ErrorKind::Cancelled => {
            format!("cancelled after {took}")
        }
        Err(failure) => {
            let mut words = format!("failed: {}", failure.error);
            if let (Some(at), Some(file)) = (failure.at, file) {
                let (line, column) = line_column(file, at);
                words.push_str(&format!(" (line {line}, column {column})"));
            }
            words
        }
    }
}

/// A notice's lines: the severity in lower case and the message, then its
/// detail and hint where it has them.
pub fn notice_lines(notice: &Notice) -> Vec<String> {
    let mut lines = vec![format!(
        "{}: {}",
        notice.severity.to_lowercase(),
        notice.message
    )];
    lines.extend(
        notice
            .detail
            .as_ref()
            .map(|detail| format!("detail: {detail}")),
    );
    lines.extend(notice.hint.as_ref().map(|hint| format!("hint: {hint}")));
    lines
}

impl Entry {
    /// The statement the entry is about, for its own line above the result
    /// (`connection> statement`); none for the other entries.
    pub fn heading(&self) -> Option<String> {
        match &self.what {
            What::Ran { statement, .. } => Some(format!("{}> {statement}", self.connection)),
            _ => None,
        }
    }

    /// Whether the entry is an error, to be shown as one.
    pub fn failed(&self) -> bool {
        matches!(
            &self.what,
            What::NotConnected(_)
                | What::Ended { result: Err(_), .. }
                | What::Closed(Closed::Lost(_))
                | What::RolledBack
        ) || matches!(&self.what, What::Ran { result: Err(failure), .. } if failure.error.kind != ErrorKind::Cancelled)
    }

    /// The entry in words. `file` is the console's text, for an error's
    /// line and column.
    pub fn words(&self, file: Option<&str>) -> String {
        match &self.what {
            What::Connected { info, took } => format!(
                "connected to {} {} in {}",
                info.product,
                info.version,
                duration(*took)
            ),
            What::NotConnected(error) => format!("could not connect: {error}"),
            What::Ran { result, took, .. } => result_words(result, *took, file),
            What::Ended {
                commit,
                result,
                took,
            } => match result {
                Ok(Ended::Committed) => format!("committed in {}", duration(*took)),
                Ok(Ended::RolledBack) if *commit => {
                    "rolled back: the transaction had failed".to_string()
                }
                Ok(Ended::RolledBack) => format!("rolled back in {}", duration(*took)),
                Ok(Ended::Nothing) => "no transaction was open".to_string(),
                Err(error) if *commit => format!("commit failed: {error}"),
                Err(error) => format!("rollback failed: {error}"),
            },
            What::Mode(Transactions::Manual) => {
                "manual transactions: commit or roll back by hand".to_string()
            }
            What::Mode(Transactions::Auto) => {
                "auto transactions: each statement commits".to_string()
            }
            What::RolledBack => {
                "the open transaction was rolled back: the connection closed".to_string()
            }
            What::Closed(Closed::Asked) => "disconnected".to_string(),
            What::Closed(Closed::Idle) => "disconnected after being idle".to_string(),
            What::Closed(Closed::Lost(error)) => format!("connection lost: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::ResultSet;

    fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    #[test]
    fn a_statement_shows_its_first_line() {
        assert_eq!(first_line("  select 1;  ", 80), "select 1");
        assert_eq!(
            first_line("\n  select *\n  from t\n  where a = 1;", 80),
            "select * …"
        );
        assert_eq!(first_line("select 1234567890", 10), "select 12…");
        assert_eq!(first_line("", 10), "");
        assert_eq!(first_line("éééé", 3), "éé…");
    }

    #[test]
    fn times_read_short() {
        assert_eq!(duration(ms(0)), "0 ms");
        assert_eq!(duration(ms(12)), "12 ms");
        assert_eq!(duration(ms(999)), "999 ms");
        assert_eq!(duration(ms(1_000)), "1 s");
        assert_eq!(duration(ms(1_240)), "1.2 s");
        assert_eq!(duration(ms(59_960)), "60 s");
        assert_eq!(duration(ms(125_400)), "2 min 5 s");
        assert_eq!(rows(1), "1 row");
        assert_eq!(rows(0), "0 rows");
        let at = UNIX_EPOCH + Duration::from_millis(1_796_300_645_087);
        assert_eq!(clock(at, 0), "12:24:05.087");
        assert_eq!(clock(at, 3_600), "13:24:05.087");
        assert_eq!(clock(at, -13 * 3_600), "23:24:05.087");
    }

    #[test]
    fn an_error_points_into_the_file() {
        let file = "select 1;\n\nselect nope\n  from t;";
        let start = file.find("select nope").unwrap();
        let mut error = Error::new("column \"nope\" does not exist");
        error.code = Some("42703".to_string());
        error.position = Some(7);
        let sql = "select nope\n  from t";
        let at = position(Some(start), sql, &error);
        assert_eq!(at, Some(start + 7));
        assert_eq!(line_column(file, at.unwrap()), (3, 8));
        // Past the text sent, it is kept at its end; no file, no place.
        error.position = Some(500);
        assert_eq!(position(Some(start), sql, &error), Some(start + 20));
        assert_eq!(position(None, sql, &error), None);
        error.position = None;
        assert_eq!(position(Some(start), sql, &error), None);
        assert_eq!(line_column("", 0), (1, 1));
        assert_eq!(line_column("ab", 99), (1, 3));
    }

    #[test]
    fn a_run_becomes_an_entry_with_its_notices() {
        let mut log = Log::new(3);
        let notice = Notice {
            severity: "NOTICE".to_string(),
            message: "table \"t\" does not exist, skipping".to_string(),
            code: Some("00000".to_string()),
            detail: None,
            hint: Some("look again".to_string()),
        };
        log.notice(7, notice.clone());
        assert_eq!(log.pending(), 1);
        let sent = Sent {
            connection: "shop".to_string(),
            sql: "drop table if exists t".to_string(),
            start: Some(0),
        };
        let at = UNIX_EPOCH;
        log.ran(7, &sent, &Ok(Outcome::Done), ms(4), at);
        assert_eq!(log.pending(), 0);
        let entry = log.entries().next().unwrap();
        assert_eq!(entry.notices, std::slice::from_ref(&notice));
        assert_eq!(
            entry.heading().as_deref(),
            Some("shop> drop table if exists t")
        );
        assert_eq!(entry.words(None), "done in 4 ms");
        assert!(!entry.failed());
        assert_eq!(
            notice_lines(&notice),
            [
                "notice: table \"t\" does not exist, skipping",
                "hint: look again"
            ]
        );

        let page = ResultSet {
            rows: vec![vec![]; 500],
            more: true,
            ..ResultSet::default()
        };
        log.ran(8, &sent, &Ok(Outcome::Rows(page)), ms(1_240), at);
        log.ran(9, &sent, &Ok(Outcome::Changed(1)), ms(3), at);
        let mut error = Error::new("syntax error at or near \"tabel\"");
        error.code = Some("42601".to_string());
        error.position = Some(5);
        log.ran(10, &sent, &Err(error), ms(1), at);
        let file = "drop tabel t";
        let words: Vec<String> = log.entries().map(|entry| entry.words(Some(file))).collect();
        // The limit dropped the first.
        assert_eq!(
            words,
            [
                "first 500 rows fetched in 1.2 s, more not fetched",
                "1 row changed in 3 ms",
                "failed: [42601] syntax error at or near \"tabel\" (line 1, column 6)",
            ]
        );
        assert!(log.entries().last().unwrap().failed());

        let mut cancelled = Error::new("canceling statement due to user request");
        cancelled.kind = ErrorKind::Cancelled;
        log.ran(11, &sent, &Err(cancelled), ms(3_000), at);
        let last = log.entries().last().unwrap();
        assert_eq!(last.words(None), "cancelled after 3 s");
        assert!(!last.failed());
        log.clear();
        assert!(log.is_empty());
    }

    #[test]
    fn the_other_entries_in_words() {
        let entry = |what| Entry {
            at: UNIX_EPOCH,
            connection: "shop".to_string(),
            what,
            notices: Vec::new(),
        };
        let words = |what| entry(what).words(None);
        assert_eq!(
            words(What::Connected {
                info: ServerInfo {
                    product: "PostgreSQL".to_string(),
                    version: "17.2".to_string()
                },
                took: ms(12)
            }),
            "connected to PostgreSQL 17.2 in 12 ms"
        );
        assert_eq!(
            words(What::NotConnected(Error::new("refused"))),
            "could not connect: refused"
        );
        let ended = |commit, result| What::Ended {
            commit,
            result,
            took: ms(2),
        };
        assert_eq!(
            words(ended(true, Ok(Ended::Committed))),
            "committed in 2 ms"
        );
        assert_eq!(
            words(ended(true, Ok(Ended::RolledBack))),
            "rolled back: the transaction had failed"
        );
        assert_eq!(
            words(ended(false, Ok(Ended::RolledBack))),
            "rolled back in 2 ms"
        );
        assert_eq!(
            words(ended(false, Ok(Ended::Nothing))),
            "no transaction was open"
        );
        assert_eq!(
            words(ended(true, Err(Error::new("busy")))),
            "commit failed: busy"
        );
        assert!(entry(ended(true, Err(Error::new("busy")))).failed());
        assert_eq!(
            words(What::Mode(Transactions::Manual)),
            "manual transactions: commit or roll back by hand"
        );
        assert_eq!(
            words(What::RolledBack),
            "the open transaction was rolled back: the connection closed"
        );
        assert!(entry(What::RolledBack).failed());
        assert_eq!(
            words(What::Closed(Closed::Idle)),
            "disconnected after being idle"
        );
        assert_eq!(
            words(What::Closed(Closed::Lost(Error::new("reset")))),
            "connection lost: reset"
        );
        assert_eq!(entry(What::Closed(Closed::Asked)).heading(), None);
    }
}
