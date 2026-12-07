//! One open connection, the same for every driver, and the thread it lives
//! on. A [`Session`] blocks; a [`Worker`] owns one on a thread of its own and
//! answers through a channel, `wake` telling the owner to [`Worker::poll`]
//! (the way `weep-cargo`'s `Job` and `weep-lsp`'s client deliver theirs).
//!
//! Nothing here opens a connection by itself: the app starts a worker when
//! the user asks for one.
//!
//! # Results kept for their later pages
//!
//! [`Session::run_kept`] runs a statement as [`Session::run`] does and keeps
//! what it has beyond the first page under a key of the caller's (one per
//! result tab), so [`Session::fetch`] reads any later page of the same
//! result instead of running the statement again, and [`Session::count`]
//! counts its rows (only when asked: it reads the result to its end).
//! - SQLite: the statement stays open on the worker's thread and its rows
//!   are read as pages are asked for; those read are kept. A statement that
//!   writes is read whole at once (an open one would hold SQLite's write
//!   lock), and so are the open ones before a statement that changes what
//!   the database holds (SQLite refuses to drop a table a statement reads).
//! - DuckDB: the same over its streamed result, but DuckDB runs nothing else
//!   on a connection with a result open, so the session reads an open one
//!   to its end before any other statement, a catalog read, a commit or a
//!   rollback. The keep-alive query is skipped meanwhile.
//! - PostgreSQL: a cursor, `DECLARE ... SCROLL CURSOR WITH HOLD`, read with
//!   `MOVE ABSOLUTE` and `FETCH`; the server keeps the rows. A cursor needs a
//!   transaction: inside the user's (manual mode, or a `BEGIN` of their own)
//!   it is declared there, and outlives a commit (the server then keeps the
//!   rest of the result whole) but not a rollback. In auto mode the session
//!   begins a transaction of its own for it, which is no transaction of the
//!   user's ([`Session::transaction`] says idle), and commits it before
//!   anything that is not a page, a count or another kept result: so a later
//!   statement first waits while the server keeps the rest whole. A
//!   statement that writes and gives rows (`INSERT ... RETURNING`) and one a
//!   cursor cannot hold run to their end and are kept whole.
//!
//! What closes a kept result: [`Session::discard`], another `run_kept` under
//! its key, the session's end (a disconnect, the idle disconnect, a lost
//! connection), and on PostgreSQL the rollback of the transaction it was
//! declared in, on SQLite a rollback while it is open. A page of a closed
//! result is an error that says so.

use crate::catalog::Catalog;
use crate::connections::{Auth, Driver, Options, ServerInfo, Target, Transactions};
use crate::duck::{self, DuckDb};
use crate::pg::{self, Postgres};
use crate::script::{self, Control, Kind};
use crate::sqlite::{self, Sqlite};
use crate::value::{Column, Error, Notice, Outcome, ResultSet, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Stops the statement a session is running, from any thread. Without one
/// running it does nothing a later statement would notice (SQLite and DuckDB
/// clear the flag at the next statement; PostgreSQL ignores the request).
#[derive(Clone)]
pub struct Canceller(pub(crate) Arc<dyn Fn() + Send + Sync>);

impl Canceller {
    pub fn cancel(&self) {
        (self.0)()
    }
}

/// How the user is known to a server. A file database takes none.
#[derive(Clone, Copy, Debug, Default)]
pub struct Credentials<'a> {
    pub auth: Auth,
    pub password: Option<&'a str>,
}

enum Inner {
    Sqlite(Sqlite),
    DuckDb(DuckDb),
    Postgres(Postgres),
}

/// Where the session's transaction is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransactionState {
    /// None is open: each statement commits by itself.
    #[default]
    Idle,
    Open,
    /// Open, and PostgreSQL's or DuckDB's aborted state: nothing but a
    /// rollback runs until it ends.
    Failed,
}

/// How a [`Session::commit`] or [`Session::rollback`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Committed,
    /// Rolled back as asked, or in place of a commit because the
    /// transaction had failed.
    RolledBack,
    /// No transaction was open: nothing was sent.
    Nothing,
}

/// The savepoint round each statement of a PostgreSQL transaction in manual
/// mode, so a failing one leaves the transaction as it was.
const SAVEPOINT: &str = "weep_statement";

/// The savepoint round a cursor's `DECLARE` and each read of it inside a
/// transaction, so a failing one leaves the transaction as it was.
const CURSOR_SAVEPOINT: &str = "weep_cursor";

/// PostgreSQL's `in_failed_sql_transaction`.
const IN_FAILED_TRANSACTION: &str = "25P02";

/// PostgreSQL's `feature_not_supported`: a query a cursor cannot hold (a
/// write inside `WITH`, `FOR UPDATE` with `SCROLL`).
const NOT_SUPPORTED: &str = "0A000";

/// What a page of a closed result says.
pub const CLOSED_RESULT: &str = "the result is closed: run the statement again";

/// Where the rest of a kept result comes from.
enum Rest {
    /// Read to its end: every row is in `Kept::rows`.
    Done,
    Sqlite(sqlite::Stream),
    Duck(duck::Stream),
    /// The server keeps the rows. `pending`: declared in a transaction
    /// still open, so a rollback would take it.
    Cursor {
        cursor: pg::Cursor,
        pending: bool,
    },
}

/// A result kept for its later pages.
struct Kept {
    columns: Vec<Column>,
    /// The rows read so far in order, from the first (a cursor's too, so
    /// a page seen again is the same rows).
    rows: Vec<Vec<Value>>,
    rest: Rest,
    total: Option<u64>,
}

impl Kept {
    /// Reads on until `wanted` rows are in, or the result ends.
    fn read_to(&mut self, wanted: usize) -> Result<(), Error> {
        let missing = wanted.saturating_sub(self.rows.len());
        if missing == 0 {
            return Ok(());
        }
        let rows = match &mut self.rest {
            Rest::Sqlite(stream) => stream.next(missing)?,
            Rest::Duck(stream) => stream.next(missing)?,
            Rest::Done | Rest::Cursor { .. } => return Ok(()),
        };
        if rows.len() < missing {
            self.rest = Rest::Done;
            self.total = Some(self.rows.len() as u64 + rows.len() as u64);
        }
        self.rows.extend(rows);
        Ok(())
    }

    /// Rows `from..from + limit`, with whether more follow.
    fn page(&self, from: usize, limit: usize) -> ResultSet {
        let end = from.saturating_add(limit).min(self.rows.len());
        let rows = self
            .rows
            .get(from.min(end)..end)
            .unwrap_or_default()
            .to_vec();
        ResultSet {
            columns: self.columns.clone(),
            more: self.rows.len() > end,
            rows,
        }
    }

    fn is_stream(&self) -> bool {
        matches!(self.rest, Rest::Sqlite(_) | Rest::Duck(_))
    }
}

/// Whether a PostgreSQL cursor can hold the statement: a query (`DECLARE`
/// takes a `SELECT`, `VALUES`, `TABLE` or a `WITH` round one).
fn cursor_holds(sql: &str) -> bool {
    let first = crate::value::first_word(sql);
    matches!(first.as_str(), "select" | "values" | "table" | "with")
        && script::kind(sql) == Kind::Reads
}

pub struct Session {
    /// Dropped before `inner`: a SQLite or DuckDB stream borrows the
    /// connection.
    results: HashMap<u64, Kept>,
    inner: Inner,
    mode: Transactions,
    state: TransactionState,
    /// PostgreSQL: the transaction the session began for a cursor in auto
    /// mode is open.
    hidden: bool,
    next_cursor: u64,
}

/// Runs `read` inside a savepoint where a transaction is open, so a failing
/// read leaves the transaction as it was (and the cursor it failed on
/// closed, as PostgreSQL has it).
fn guarded<T>(
    session: &mut Postgres,
    in_transaction: bool,
    read: impl FnOnce(&mut Postgres) -> Result<T, Error>,
) -> Result<T, Error> {
    if !in_transaction {
        return read(session);
    }
    session.batch(&format!("SAVEPOINT {CURSOR_SAVEPOINT}"))?;
    let result = read(session);
    let release = format!("RELEASE SAVEPOINT {CURSOR_SAVEPOINT}");
    if result.is_err() {
        let _ = session.batch(&format!("ROLLBACK TO SAVEPOINT {CURSOR_SAVEPOINT}"));
    }
    let _ = session.batch(&release);
    result
}

/// A stream's first page; the stream is kept under `key` where it has more.
fn keep_stream(
    results: &mut HashMap<u64, Kept>,
    key: u64,
    columns: Vec<Column>,
    rest: Rest,
    limit: usize,
) -> Result<Outcome, Error> {
    let mut kept = Kept {
        columns,
        rows: Vec::new(),
        rest,
        total: None,
    };
    kept.read_to(limit.saturating_add(1))?;
    let page = kept.page(0, limit);
    if page.more {
        results.insert(key, kept);
    }
    Ok(Outcome::Rows(page))
}

/// A result read whole: its first page, the rest kept under `key`.
fn keep_whole(
    results: &mut HashMap<u64, Kept>,
    key: u64,
    outcome: Outcome,
    limit: usize,
) -> Outcome {
    let Outcome::Rows(whole) = outcome else {
        return outcome;
    };
    let kept = Kept {
        total: Some(whole.rows.len() as u64),
        columns: whole.columns,
        rows: whole.rows,
        rest: Rest::Done,
    };
    let page = kept.page(0, limit);
    if page.more {
        results.insert(key, kept);
    }
    Outcome::Rows(page)
}

impl Session {
    /// Connects. The connection's `readOnly`, `isolation`, `timeZone` and
    /// `startupScript` are applied here (a file database has no time zone or
    /// isolation level of its own to set).
    pub fn open(
        driver: &Driver,
        target: &Target,
        options: &Options,
        credentials: &Credentials,
    ) -> Result<Session, Error> {
        Session::open_in(driver, target, options, credentials, None)
    }

    /// [`Session::open`] with the folder relative paths in a statement are
    /// also looked for in ([`Open::home`]).
    pub fn open_in(
        driver: &Driver,
        target: &Target,
        options: &Options,
        credentials: &Credentials,
        home: Option<&Path>,
    ) -> Result<Session, Error> {
        let inner = match driver {
            Driver::Sqlite => Inner::Sqlite(Sqlite::open(target, options)?),
            Driver::Duckdb => Inner::DuckDb(DuckDb::open(target, options, home)?),
            Driver::Postgresql => Inner::Postgres(Postgres::open(target, options, credentials)?),
            Driver::Other(id) => return Err(Error::new(format!("WEEP has no driver for `{id}`"))),
        };
        let mut session = Session {
            results: HashMap::new(),
            inner,
            mode: options.transactions,
            state: TransactionState::Idle,
            hidden: false,
            next_cursor: 0,
        };
        session.refresh();
        Ok(session)
    }

    fn driver(&self) -> Driver {
        match &self.inner {
            Inner::Sqlite(_) => Driver::Sqlite,
            Inner::DuckDb(_) => Driver::Duckdb,
            Inner::Postgres(_) => Driver::Postgresql,
        }
    }

    /// A statement run for its effect alone.
    fn execute(&mut self, sql: &str) -> Result<(), Error> {
        match &mut self.inner {
            Inner::Sqlite(session) => session.batch(sql),
            Inner::DuckDb(session) => session.batch(sql),
            Inner::Postgres(session) => session.batch(sql),
        }
    }

    /// The transaction mode: the connection's `transactions` until
    /// [`Session::set_transactions`].
    pub fn transactions(&self) -> Transactions {
        self.mode
    }

    /// Changes the mode. Refused while a transaction is open (commit or roll
    /// back first), as DataGrip locks its switch then.
    pub fn set_transactions(&mut self, mode: Transactions) -> Result<(), Error> {
        self.settle(false);
        self.refresh();
        if mode != self.mode && self.state != TransactionState::Idle {
            return Err(Error::new(
                "a transaction is open: commit or roll back first",
            ));
        }
        self.mode = mode;
        Ok(())
    }

    /// Whether a transaction of the user's is open (the one manual mode
    /// opens, or one the user began), as the database last said: SQLite's
    /// autocommit flag, the status of PostgreSQL's last ReadyForQuery,
    /// DuckDB's answer to `txid_current()` (`DuckDb::transaction`). The
    /// transaction the session begins for a cursor is not the user's.
    pub fn transaction(&self) -> TransactionState {
        self.state
    }

    /// Asks the database where the transaction is.
    fn refresh(&mut self) {
        let streaming = self.results.values().any(Kept::is_stream);
        self.state = match &mut self.inner {
            Inner::Sqlite(session) if session.in_transaction() => TransactionState::Open,
            Inner::Sqlite(_) => TransactionState::Idle,
            Inner::Postgres(session) => match session.status() {
                pg::Status::Idle => TransactionState::Idle,
                pg::Status::InTransaction if self.hidden => TransactionState::Idle,
                pg::Status::InTransaction => TransactionState::Open,
                pg::Status::Failed => TransactionState::Failed,
            },
            // A statement that gives rows leaves the transaction as it was,
            // and DuckDB answers nothing while it is open.
            Inner::DuckDb(_) if streaming => self.state,
            Inner::DuckDb(session) => session.transaction().unwrap_or(self.state),
        };
    }

    /// Before a statement that is no page of a kept result: DuckDB's open
    /// result is read to its end (or SQLite's, before a definition), and
    /// the transaction of PostgreSQL's cursors is committed, the server
    /// then keeping their rows.
    fn settle(&mut self, definition: bool) {
        let drain = match &self.inner {
            Inner::DuckDb(_) => true,
            Inner::Sqlite(_) => definition,
            Inner::Postgres(_) => false,
        };
        if drain {
            let mut failed = Vec::new();
            for (key, kept) in &mut self.results {
                if kept.is_stream() && kept.read_to(usize::MAX).is_err() {
                    failed.push(*key);
                }
            }
            for key in failed {
                self.results.remove(&key);
            }
        }
        self.commit_hidden();
    }

    /// Commits the transaction the session began for cursors.
    fn commit_hidden(&mut self) {
        if !self.hidden {
            return;
        }
        self.hidden = false;
        let committed = self.execute("COMMIT");
        for kept in self.results.values_mut() {
            if let Rest::Cursor { pending, .. } = &mut kept.rest {
                *pending = false;
            }
        }
        if committed.is_err() {
            self.prune_cursors();
        }
    }

    /// Commits the session's own transaction once no cursor needs it.
    fn end_hidden_if_unused(&mut self) {
        let used = self
            .results
            .values()
            .any(|kept| matches!(kept.rest, Rest::Cursor { pending: true, .. }));
        if self.hidden && !used {
            self.commit_hidden();
        }
    }

    /// Drops the kept results whose cursor the server no longer has (after
    /// a transaction ended other than by a commit).
    fn prune_cursors(&mut self) {
        let Inner::Postgres(session) = &mut self.inner else {
            return;
        };
        if !self
            .results
            .values()
            .any(|kept| matches!(kept.rest, Rest::Cursor { .. }))
        {
            return;
        }
        let open = session.cursors().unwrap_or_default();
        self.results.retain(|_, kept| match &mut kept.rest {
            Rest::Cursor { cursor, pending } => {
                *pending = false;
                open.contains(&cursor.name)
            }
            _ => true,
        });
    }

    /// After a request: the state asked again, and the cursors a
    /// transaction's end took dropped.
    fn after(&mut self, before: TransactionState) {
        self.refresh();
        if before != TransactionState::Idle && self.state == TransactionState::Idle {
            self.prune_cursors();
        }
    }

    /// The server's notices since the last call (PostgreSQL's; the other
    /// two send none), in the order they came.
    pub fn notices(&mut self) -> Vec<Notice> {
        match &mut self.inner {
            Inner::Postgres(session) => session.notices(),
            _ => Vec::new(),
        }
    }

    /// Commits the open transaction; one that had failed is rolled back
    /// instead.
    pub fn commit(&mut self) -> Result<Ended, Error> {
        self.end(true)
    }

    pub fn rollback(&mut self) -> Result<Ended, Error> {
        self.end(false)
    }

    fn end(&mut self, commit: bool) -> Result<Ended, Error> {
        self.settle(false);
        self.refresh();
        let before = self.state;
        let (sql, ended) = match self.state {
            TransactionState::Idle => return Ok(Ended::Nothing),
            TransactionState::Open if commit => ("COMMIT", Ended::Committed),
            _ => ("ROLLBACK", Ended::RolledBack),
        };
        let result = self.execute(sql);
        // A commit that fails ends the transaction in PostgreSQL and DuckDB;
        // SQLite's may leave it open (a busy database), and says so.
        if commit {
            for kept in self.results.values_mut() {
                if let Rest::Cursor { pending, .. } = &mut kept.rest {
                    *pending = false;
                }
            }
        }
        self.after(before);
        if !commit || result.is_err() {
            self.prune_cursors();
        }
        result.map(|()| ended)
    }

    /// Ends the session: a transaction of the user's still open is rolled
    /// back (as closing the connection would), and the rollback's result
    /// returned; `None` where none was open.
    pub fn close(mut self) -> Option<Result<(), Error>> {
        self.results.clear();
        if self.state == TransactionState::Idle {
            return None;
        }
        Some(self.execute("ROLLBACK"))
    }

    /// The database's name and version.
    pub fn info(&mut self) -> Result<ServerInfo, Error> {
        match &mut self.inner {
            Inner::Sqlite(session) => session.info(),
            Inner::DuckDb(session) => session.info(),
            Inner::Postgres(session) => session.info(),
        }
    }

    /// Whether the connection to a server is gone, with the words why: a
    /// database in the process is never lost.
    pub fn lost(&self) -> Option<Error> {
        match &self.inner {
            Inner::Postgres(session) => session.lost(),
            Inner::Sqlite(_) | Inner::DuckDb(_) => None,
        }
    }

    /// A keep-alive query, and how long its answer took.
    pub fn ping(&mut self) -> Result<Duration, Error> {
        let started = Instant::now();
        let streaming = self.results.values().any(Kept::is_stream);
        match &mut self.inner {
            Inner::Sqlite(session) => session.ping(),
            // DuckDB is in the process, and runs nothing beside an open
            // result.
            Inner::DuckDb(_) if streaming => Ok(()),
            Inner::DuckDb(session) => session.ping(),
            // A failed transaction refuses the query, but the server answered.
            Inner::Postgres(session) => session.ping().or_else(|e| {
                if e.code.as_deref() == Some(IN_FAILED_TRANSACTION) {
                    Ok(())
                } else {
                    Err(e)
                }
            }),
        }?;
        Ok(started.elapsed())
    }

    /// Runs one statement and keeps its first `limit` rows.
    ///
    /// In manual transaction mode a transaction is opened first where none
    /// is and the statement needs one ([`script::needs_transaction`]), and
    /// on PostgreSQL the statement runs inside a savepoint, released after
    /// it and rolled back to when it fails, so the transaction goes on as
    /// it was. A user's own `BEGIN`, `COMMIT` and `ROLLBACK` run as typed in
    /// either mode; the state is asked of the database after each.
    pub fn run(&mut self, sql: &str, limit: usize) -> Result<Outcome, Error> {
        self.statement(sql, limit, None)
    }

    /// Runs one statement as [`Session::run`] does, and keeps its result
    /// under `key` (replacing what was kept there) where it has more than
    /// `limit` rows, for [`Session::fetch`] and [`Session::count`]. See the
    /// module's notes for each database.
    pub fn run_kept(&mut self, key: u64, sql: &str, limit: usize) -> Result<Outcome, Error> {
        self.discard(key);
        self.statement(sql, limit, Some(key))
    }

    /// Rows `from..from + limit` (from 0) of the result kept under `key`,
    /// with whether more follow. A failed read closes it.
    pub fn fetch(&mut self, key: u64, from: usize, limit: usize) -> Result<ResultSet, Error> {
        let in_transaction = self.in_any_transaction();
        let Session { results, inner, .. } = self;
        let Some(kept) = results.get_mut(&key) else {
            return Err(Error::new(CLOSED_RESULT));
        };
        let read = match (&kept.rest, inner) {
            // Read on from where the rows kept end: kept too, so a page
            // seen is the same when seen again (a cursor read again would
            // compute a volatile function again).
            (Rest::Cursor { cursor, .. }, Inner::Postgres(session)) if from <= kept.rows.len() => {
                let wanted = from.saturating_add(limit).saturating_add(1);
                let missing = wanted.saturating_sub(kept.rows.len());
                let all = kept
                    .total
                    .is_some_and(|total| total as usize <= kept.rows.len());
                let read = if missing == 0 || all {
                    Ok(Vec::new())
                } else {
                    guarded(session, in_transaction, |session| {
                        session.fetch(cursor, kept.rows.len(), missing)
                    })
                };
                read.map(|rows| {
                    if rows.len() < missing {
                        kept.total = Some((kept.rows.len() + rows.len()) as u64);
                    }
                    kept.rows.extend(rows);
                    kept.page(from, limit)
                })
            }
            // A page past them (the last, once counted): read alone.
            (Rest::Cursor { cursor, .. }, Inner::Postgres(session)) => {
                guarded(session, in_transaction, |session| {
                    session.fetch(cursor, from, limit.saturating_add(1))
                })
                .map(|mut rows| {
                    let more = rows.len() > limit;
                    rows.truncate(limit);
                    ResultSet {
                        columns: kept.columns.clone(),
                        rows,
                        more,
                    }
                })
            }
            _ => kept
                .read_to(from.saturating_add(limit).saturating_add(1))
                .map(|()| kept.page(from, limit)),
        };
        if read.is_err() {
            self.discard(key);
        }
        self.refresh();
        read
    }

    /// The number of rows of the result kept under `key`: PostgreSQL's
    /// server counts them; SQLite's and DuckDB's result is read to its end
    /// (and kept, so every page is there after).
    pub fn count(&mut self, key: u64) -> Result<u64, Error> {
        let in_transaction = self.in_any_transaction();
        let Session { results, inner, .. } = self;
        let Some(kept) = results.get_mut(&key) else {
            return Err(Error::new(CLOSED_RESULT));
        };
        let counted = match (&kept.total, &kept.rest, inner) {
            (Some(total), _, _) => Ok(*total),
            (None, Rest::Cursor { cursor, .. }, Inner::Postgres(session)) => {
                guarded(session, in_transaction, |session| session.count(cursor))
            }
            _ => kept.read_to(usize::MAX).map(|()| kept.rows.len() as u64),
        };
        match &counted {
            Ok(total) => kept.total = Some(*total),
            Err(_) => self.discard(key),
        }
        self.refresh();
        counted
    }

    /// Closes the result kept under `key`, if any.
    pub fn discard(&mut self, key: u64) {
        let Some(kept) = self.results.remove(&key) else {
            return;
        };
        if let (Rest::Cursor { cursor, .. }, Inner::Postgres(session)) =
            (kept.rest, &mut self.inner)
        {
            // In a failed transaction the server refuses; its end drops it.
            let _ = session.batch(&format!("CLOSE {}", cursor.name));
        }
        self.end_hidden_if_unused();
    }

    /// The keys of the results kept.
    pub fn kept(&self) -> Vec<u64> {
        let mut keys: Vec<u64> = self.results.keys().copied().collect();
        keys.sort_unstable();
        keys
    }

    /// A transaction is open on the server, the user's or the session's.
    fn in_any_transaction(&self) -> bool {
        self.hidden || self.state != TransactionState::Idle
    }

    fn statement(&mut self, sql: &str, limit: usize, keep: Option<u64>) -> Result<Outcome, Error> {
        let driver = self.driver();
        let controls: Vec<Control> = script::split(sql, &driver)
            .iter()
            .filter_map(|statement| script::control(statement.text(sql)))
            .collect();
        let cursor = keep.is_some()
            && matches!(self.inner, Inner::Postgres(_))
            && controls.is_empty()
            && cursor_holds(sql);
        // A query on a cursor leaves the others' transaction alone.
        if !cursor {
            self.settle(script::kind(sql) == Kind::Definition);
        }
        self.refresh();
        let before = self.state;
        let manual = self.mode == Transactions::Manual;
        if manual && self.state == TransactionState::Idle && script::needs_transaction(sql, &driver)
        {
            self.execute("BEGIN")?;
            self.state = TransactionState::Open;
        }
        let savepoint = manual
            && matches!(self.inner, Inner::Postgres(_))
            && self.state == TransactionState::Open
            && controls.is_empty();
        if savepoint {
            self.execute(&format!("SAVEPOINT {SAVEPOINT}"))?;
        }
        let outside = self.state == TransactionState::Idle;
        let result = if cursor {
            self.declare(keep.unwrap_or_default(), sql, limit, outside)
        } else {
            let Session { results, inner, .. } = &mut *self;
            match (inner, keep) {
                (Inner::Sqlite(session), Some(key)) => match session.start(sql) {
                    Ok(sqlite::Started::Rows(columns, stream)) => {
                        keep_stream(results, key, columns, Rest::Sqlite(stream), limit)
                    }
                    Ok(sqlite::Started::Did(outcome)) => {
                        Ok(keep_whole(results, key, outcome, limit))
                    }
                    Err(e) => Err(e),
                },
                (Inner::DuckDb(session), Some(key)) => match session.start(sql) {
                    Ok(duck::Started::Rows(columns, stream)) => {
                        keep_stream(results, key, columns, Rest::Duck(stream), limit)
                    }
                    Ok(duck::Started::Did(outcome)) => Ok(keep_whole(results, key, outcome, limit)),
                    Err(e) => Err(e),
                },
                (Inner::Postgres(session), Some(key)) => {
                    // Run to its end, every row kept.
                    session.cut_reads = false;
                    session
                        .run(sql, usize::MAX)
                        .map(|outcome| keep_whole(results, key, outcome, limit))
                }
                (Inner::Sqlite(session), None) => session.run(sql, limit),
                (Inner::DuckDb(session), None) => session.run(sql, limit),
                (Inner::Postgres(session), None) => {
                    // A read cut at a full page is cancelled, which aborts a
                    // transaction; the savepoint takes that back.
                    session.cut_reads = outside || savepoint;
                    session.run(sql, limit)
                }
            }
        };
        if savepoint {
            let release = format!("RELEASE SAVEPOINT {SAVEPOINT}");
            if result.is_err() || self.execute(&release).is_err() {
                let _ = self
                    .execute(&format!("ROLLBACK TO SAVEPOINT {SAVEPOINT}"))
                    .and_then(|()| self.execute(&release));
            }
        }
        self.after(before);
        result
    }

    /// A query on a PostgreSQL cursor ([`Postgres::declare`]), in the
    /// user's transaction or, `outside` one, in the session's own. Its
    /// first `limit` rows are the answer; where that is all of them the
    /// cursor is closed at once. A query the server will not hold in a
    /// cursor is run to its end and kept whole.
    fn declare(
        &mut self,
        key: u64,
        sql: &str,
        limit: usize,
        outside: bool,
    ) -> Result<Outcome, Error> {
        if outside && !self.hidden {
            self.execute("BEGIN")?;
            self.hidden = true;
        }
        self.next_cursor += 1;
        let name = format!("weep_result_{}", self.next_cursor);
        let Session { results, inner, .. } = &mut *self;
        let Inner::Postgres(session) = inner else {
            return Err(Error::new("a cursor is PostgreSQL's"));
        };
        let declared = guarded(session, true, |session| {
            session.declare(&name, sql, limit.saturating_add(1))
        });
        let result = match declared {
            Ok((cursor, columns, mut rows)) => {
                let more = rows.len() > limit;
                let read = rows.clone();
                rows.truncate(limit);
                if more {
                    results.insert(
                        key,
                        Kept {
                            columns: columns.clone(),
                            rows: read,
                            rest: Rest::Cursor {
                                cursor,
                                pending: true,
                            },
                            total: None,
                        },
                    );
                } else {
                    let _ = session.batch(&format!("CLOSE {name}"));
                }
                Ok(Outcome::Rows(ResultSet {
                    columns,
                    rows,
                    more,
                }))
            }
            Err(e) if e.code.as_deref() == Some(NOT_SUPPORTED) => {
                session.cut_reads = false;
                session
                    .run(sql, usize::MAX)
                    .map(|outcome| keep_whole(results, key, outcome, limit))
            }
            Err(e) => Err(e),
        };
        self.end_hidden_if_unused();
        result
    }

    /// Reads the catalog (`crate::catalog`): every schema's name, and the
    /// objects of those in `schemas` (the connection's choice, as
    /// [`crate::catalog::Schema::key`] spells them) or, with none chosen, of
    /// the driver's default ones.
    pub fn introspect(&mut self, schemas: &[String]) -> Result<Catalog, Error> {
        if matches!(self.inner, Inner::DuckDb(_)) {
            self.settle(false);
        }
        match &mut self.inner {
            Inner::Sqlite(session) => session.introspect(schemas),
            Inner::DuckDb(session) => session.introspect(schemas),
            Inner::Postgres(session) => session.introspect(schemas),
        }
    }

    pub fn canceller(&self) -> Canceller {
        match &self.inner {
            Inner::Sqlite(session) => session.canceller(),
            Inner::DuckDb(session) => session.canceller(),
            Inner::Postgres(session) => session.canceller(),
        }
    }
}

/// What a worker is started with: everything a connect needs, owned.
#[derive(Clone)]
pub struct Open {
    pub driver: Driver,
    pub target: Target,
    pub options: Options,
    pub auth: Auth,
    pub password: Option<String>,
    /// The folder the connection's own relative `file` was resolved in (the
    /// workspace): where DuckDB also looks for a relative path a statement
    /// reads (`read_csv('data/a.csv')`), which is otherwise looked for in
    /// the folder WEEP was started from alone.
    pub home: Option<PathBuf>,
}

/// The password is not printed.
impl std::fmt::Debug for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Open")
            .field("driver", &self.driver)
            .field("target", &self.target)
            .field("auth", &self.auth)
            .finish_non_exhaustive()
    }
}

enum Request {
    Run {
        id: u64,
        sql: String,
        limit: usize,
        keep: Option<u64>,
    },
    Fetch {
        id: u64,
        key: u64,
        from: usize,
        limit: usize,
    },
    Count {
        id: u64,
        key: u64,
    },
    Discard(u64),
    Apply {
        id: u64,
        statements: Vec<String>,
    },
    Introspect {
        id: u64,
        schemas: Vec<String>,
    },
    End {
        id: u64,
        commit: bool,
    },
    Mode(Transactions),
    Ping,
    Close,
}

/// Why a worker's connection is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Closed {
    /// [`Worker::close`], or the worker was dropped.
    Asked,
    /// `autoDisconnectSeconds` passed with nothing to do.
    Idle,
    /// The keep-alive query failed.
    Lost(Error),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The first event: the connect's result, with Test Connection's facts
    /// (the database and its version, the time of one small query). After a
    /// failure the worker has ended.
    Opened(Result<(ServerInfo, Duration), Error>),
    /// A [`Worker::run`]'s result, by the id it returned.
    Ran {
        id: u64,
        result: Result<Outcome, Error>,
        took: Duration,
    },
    /// A [`Worker::introspect`]'s result, by the id it returned.
    Introspected {
        id: u64,
        result: Result<Catalog, Error>,
        took: Duration,
    },
    /// A [`Worker::ping`]'s result.
    Pinged(Result<Duration, Error>),
    /// A [`Worker::commit`]'s or [`Worker::rollback`]'s result, by the id it
    /// returned.
    Ended {
        id: u64,
        result: Result<Ended, Error>,
        took: Duration,
    },
    /// A notice of the server's, sent before the result of the request it
    /// came with (by that request's id; 0 for the connect and its startup
    /// script).
    Notice { id: u64, notice: Notice },
    /// The transaction mode or state changed: after the request that
    /// changed it, a statement, a commit or rollback, or
    /// [`Worker::set_transactions`] (sent then even when refused, with the
    /// mode unchanged).
    Transaction {
        mode: Transactions,
        state: TransactionState,
    },
    /// A [`Worker::apply`]'s result, by the id it returned
    /// (`crate::edit::submit`).
    Applied {
        id: u64,
        result: Result<crate::edit::Applied, crate::edit::Failed>,
        took: Duration,
    },
    /// A [`Worker::fetch`]'s page, by the id it returned.
    Fetched {
        id: u64,
        result: Result<ResultSet, Error>,
        took: Duration,
    },
    /// A [`Worker::count`]'s answer, by the id it returned.
    Counted {
        id: u64,
        result: Result<u64, Error>,
        took: Duration,
    },
    /// The connection is closing with a transaction of the user's open,
    /// which was rolled back (or is, by the server, where the rollback
    /// failed): sent just before [`Event::Closed`].
    RolledBack,
    /// The last event.
    Closed(Closed),
}

/// A connection on its own thread.
pub struct Worker {
    requests: Sender<Request>,
    events: Receiver<Event>,
    canceller: Arc<Mutex<Option<Canceller>>>,
    next_id: u64,
}

impl Worker {
    /// Starts the thread, which connects first. `wake` runs on it after
    /// every event.
    pub fn spawn(open: Open, wake: impl Fn() + Send + 'static) -> Worker {
        let (requests, inbox) = channel();
        let (outbox, events) = channel();
        let canceller = Arc::new(Mutex::new(None));
        let shared = canceller.clone();
        std::thread::spawn(move || {
            let send = |event| {
                // A receiver gone means nobody waits.
                let sent = outbox.send(event).is_ok();
                if sent {
                    wake();
                }
                sent
            };
            serve(open, inbox, shared, send);
        });
        Worker {
            requests,
            events,
            canceller,
            next_id: 0,
        }
    }

    /// Queues a statement; its [`Event::Ran`] carries the id returned.
    pub fn run(&mut self, sql: &str, limit: usize) -> u64 {
        self.next_id += 1;
        let _ = self.requests.send(Request::Run {
            id: self.next_id,
            sql: sql.to_string(),
            limit,
            keep: None,
        });
        self.next_id
    }

    /// Queues a statement whose result is kept under `key` past its first
    /// page ([`Session::run_kept`]); its [`Event::Ran`] carries the id
    /// returned.
    pub fn run_kept(&mut self, key: u64, sql: &str, limit: usize) -> u64 {
        self.next_id += 1;
        let _ = self.requests.send(Request::Run {
            id: self.next_id,
            sql: sql.to_string(),
            limit,
            keep: Some(key),
        });
        self.next_id
    }

    /// Queues the read of a kept result's rows ([`Session::fetch`]); its
    /// [`Event::Fetched`] carries the id returned.
    pub fn fetch(&mut self, key: u64, from: usize, limit: usize) -> u64 {
        self.next_id += 1;
        let _ = self.requests.send(Request::Fetch {
            id: self.next_id,
            key,
            from,
            limit,
        });
        self.next_id
    }

    /// Queues the count of a kept result's rows ([`Session::count`]); its
    /// [`Event::Counted`] carries the id returned.
    pub fn count(&mut self, key: u64) -> u64 {
        self.next_id += 1;
        let _ = self.requests.send(Request::Count {
            id: self.next_id,
            key,
        });
        self.next_id
    }

    /// Closes a kept result ([`Session::discard`]); nothing answers.
    pub fn discard(&self, key: u64) {
        let _ = self.requests.send(Request::Discard(key));
    }

    /// Queues a grid's changes as statements run in one transaction
    /// ([`crate::edit::submit`]); its [`Event::Applied`] carries the id
    /// returned.
    pub fn apply(&mut self, statements: Vec<String>) -> u64 {
        self.next_id += 1;
        let _ = self.requests.send(Request::Apply {
            id: self.next_id,
            statements,
        });
        self.next_id
    }

    /// Queues a read of the catalog ([`Session::introspect`]), in order with
    /// the statements; its [`Event::Introspected`] carries the id returned.
    /// [`Worker::cancel`] stops it as it stops a statement.
    pub fn introspect(&mut self, schemas: &[String]) -> u64 {
        self.next_id += 1;
        let _ = self.requests.send(Request::Introspect {
            id: self.next_id,
            schemas: schemas.to_vec(),
        });
        self.next_id
    }

    pub fn ping(&self) {
        let _ = self.requests.send(Request::Ping);
    }

    /// Queues a commit ([`Session::commit`]); its [`Event::Ended`] carries
    /// the id returned.
    pub fn commit(&mut self) -> u64 {
        self.end(true)
    }

    /// Queues a rollback ([`Session::rollback`]); its [`Event::Ended`]
    /// carries the id returned.
    pub fn rollback(&mut self) -> u64 {
        self.end(false)
    }

    fn end(&mut self, commit: bool) -> u64 {
        self.next_id += 1;
        let _ = self.requests.send(Request::End {
            id: self.next_id,
            commit,
        });
        self.next_id
    }

    /// Queues a change of the transaction mode ([`Session::set_transactions`]),
    /// answered by an [`Event::Transaction`].
    pub fn set_transactions(&self, mode: Transactions) {
        let _ = self.requests.send(Request::Mode(mode));
    }

    /// Stops the statement that is running; it ends with an error whose kind
    /// is `Cancelled`. Those queued behind it still run.
    pub fn cancel(&self) {
        if let Some(canceller) = self.canceller.lock().ok().and_then(|c| c.clone()) {
            canceller.cancel();
        }
    }

    /// Closes the connection once what is queued has run.
    pub fn close(&self) {
        let _ = self.requests.send(Request::Close);
    }

    /// The events since the last call, in order.
    pub fn poll(&mut self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    /// Waits for the next event (tests, and callers already on a worker).
    pub fn wait(&mut self, timeout: Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }
}

/// When the thread should next wake by itself, and for which of the two
/// timers: the keep-alive query after `keep_alive` without one, the
/// disconnect after `disconnect` without a request.
fn next_timer(
    last_request: Instant,
    last_alive: Instant,
    keep_alive: Option<Duration>,
    disconnect: Option<Duration>,
) -> Option<(Instant, bool)> {
    let alive = keep_alive.map(|every| (last_alive + every, false));
    let idle = disconnect.map(|after| (last_request + after, true));
    match (alive, idle) {
        (Some(alive), Some(idle)) => Some(if idle.0 <= alive.0 { idle } else { alive }),
        (alive, idle) => alive.or(idle),
    }
}

/// Sends the session's notices as the request `id`'s; false once nobody
/// listens.
fn notices(session: &mut Session, id: u64, send: &impl Fn(Event) -> bool) -> bool {
    session
        .notices()
        .into_iter()
        .all(|notice| send(Event::Notice { id, notice }))
}

/// Sends the transaction's mode and state when either changed since `last`.
fn changed(
    session: &Session,
    last: &mut (Transactions, TransactionState),
    send: &impl Fn(Event) -> bool,
) -> bool {
    let now = (session.transactions(), session.transaction());
    if now == *last {
        return true;
    }
    *last = now;
    send(Event::Transaction {
        mode: now.0,
        state: now.1,
    })
}

fn serve(
    open: Open,
    inbox: Receiver<Request>,
    canceller: Arc<Mutex<Option<Canceller>>>,
    send: impl Fn(Event) -> bool,
) {
    let credentials = Credentials {
        auth: open.auth,
        password: open.password.as_deref(),
    };
    let opened = Session::open_in(
        &open.driver,
        &open.target,
        &open.options,
        &credentials,
        open.home.as_deref(),
    )
    .and_then(|mut session| {
        let info = session.info()?;
        let took = session.ping()?;
        Ok((session, info, took))
    });
    let mut session = match opened {
        Ok((mut session, info, took)) => {
            if let Ok(mut slot) = canceller.lock() {
                *slot = Some(session.canceller());
            }
            if !send(Event::Opened(Ok((info, took)))) || !notices(&mut session, 0, &send) {
                return;
            }
            session
        }
        Err(e) => {
            send(Event::Opened(Err(e)));
            return;
        }
    };
    let seconds = |count: Option<u32>| {
        count
            .filter(|count| *count > 0)
            .map(|count| Duration::from_secs(count.into()))
    };
    let keep_alive = seconds(open.options.keep_alive_seconds);
    let disconnect = seconds(open.options.auto_disconnect_seconds);
    let mut last_request = Instant::now();
    let mut last_alive = last_request;
    let mut transaction = (session.transactions(), session.transaction());
    let closed = loop {
        // A request that found the connection gone has had its answer; the
        // session is of no more use, and the next request connects anew.
        if let Some(e) = session.lost() {
            break Closed::Lost(e);
        }
        let request = match next_timer(last_request, last_alive, keep_alive, disconnect) {
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some((at, _)) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
        };
        match request {
            Ok(Request::Run {
                id,
                sql,
                limit,
                keep,
            }) => {
                let started = Instant::now();
                let result = match keep {
                    Some(key) => session.run_kept(key, &sql, limit),
                    None => session.run(&sql, limit),
                };
                let took = started.elapsed();
                last_request = Instant::now();
                last_alive = last_request;
                if !notices(&mut session, id, &send)
                    || !send(Event::Ran { id, result, took })
                    || !changed(&session, &mut transaction, &send)
                {
                    break Closed::Asked;
                }
            }
            Ok(Request::Fetch {
                id,
                key,
                from,
                limit,
            }) => {
                let started = Instant::now();
                let result = session.fetch(key, from, limit);
                let took = started.elapsed();
                last_request = Instant::now();
                last_alive = last_request;
                if !notices(&mut session, id, &send)
                    || !send(Event::Fetched { id, result, took })
                    || !changed(&session, &mut transaction, &send)
                {
                    break Closed::Asked;
                }
            }
            Ok(Request::Count { id, key }) => {
                let started = Instant::now();
                let result = session.count(key);
                let took = started.elapsed();
                last_request = Instant::now();
                last_alive = last_request;
                if !notices(&mut session, id, &send)
                    || !send(Event::Counted { id, result, took })
                    || !changed(&session, &mut transaction, &send)
                {
                    break Closed::Asked;
                }
            }
            Ok(Request::Discard(key)) => {
                session.discard(key);
                if !changed(&session, &mut transaction, &send) {
                    break Closed::Asked;
                }
            }
            Ok(Request::Apply { id, statements }) => {
                let started = Instant::now();
                let result = crate::edit::submit(&mut session, &open.driver, &statements);
                let took = started.elapsed();
                last_request = Instant::now();
                last_alive = last_request;
                if !notices(&mut session, id, &send)
                    || !send(Event::Applied { id, result, took })
                    || !changed(&session, &mut transaction, &send)
                {
                    break Closed::Asked;
                }
            }
            Ok(Request::End { id, commit }) => {
                let started = Instant::now();
                let result = if commit {
                    session.commit()
                } else {
                    session.rollback()
                };
                let took = started.elapsed();
                last_request = Instant::now();
                last_alive = last_request;
                if !notices(&mut session, id, &send)
                    || !send(Event::Ended { id, result, took })
                    || !changed(&session, &mut transaction, &send)
                {
                    break Closed::Asked;
                }
            }
            Ok(Request::Mode(mode)) => {
                let _ = session.set_transactions(mode);
                last_request = Instant::now();
                transaction = (session.transactions(), session.transaction());
                let (mode, state) = transaction;
                if !send(Event::Transaction { mode, state }) {
                    break Closed::Asked;
                }
            }
            Ok(Request::Introspect { id, schemas }) => {
                let started = Instant::now();
                let result = session.introspect(&schemas);
                let took = started.elapsed();
                last_request = Instant::now();
                last_alive = last_request;
                if !notices(&mut session, id, &send)
                    || !send(Event::Introspected { id, result, took })
                    || !changed(&session, &mut transaction, &send)
                {
                    break Closed::Asked;
                }
            }
            Ok(Request::Ping) => {
                let result = session.ping();
                last_request = Instant::now();
                last_alive = last_request;
                if !send(Event::Pinged(result)) {
                    break Closed::Asked;
                }
            }
            Ok(Request::Close) | Err(RecvTimeoutError::Disconnected) => break Closed::Asked,
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                match next_timer(last_request, last_alive, keep_alive, disconnect) {
                    Some((at, true)) if at <= now => break Closed::Idle,
                    Some((at, false)) if at <= now => {
                        if let Err(e) = session.ping() {
                            break Closed::Lost(e);
                        }
                        last_alive = Instant::now();
                    }
                    _ => {}
                }
            }
        }
    };
    if let Ok(mut slot) = canceller.lock() {
        *slot = None;
    }
    // Closing would roll it back without a word: the log is told.
    if session.close().is_some() {
        send(Event::RolledBack);
    }
    send(Event::Closed(closed));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearer_timer_wins() {
        let now = Instant::now();
        let s = Duration::from_secs;
        assert_eq!(next_timer(now, now, None, None), None);
        assert_eq!(
            next_timer(now, now, Some(s(60)), None),
            Some((now + s(60), false))
        );
        assert_eq!(
            next_timer(now, now, None, Some(s(300))),
            Some((now + s(300), true))
        );
        assert_eq!(
            next_timer(now, now, Some(s(60)), Some(s(300))),
            Some((now + s(60), false))
        );
        // Kept alive since, with no request: the disconnect comes first.
        assert_eq!(
            next_timer(now, now + s(290), Some(s(60)), Some(s(300))),
            Some((now + s(300), true))
        );
    }

    #[test]
    fn an_open_prints_no_password() {
        let open = Open {
            driver: Driver::Postgresql,
            target: Target::Memory,
            options: Options::default(),
            auth: Auth::Password,
            password: Some("hunter2".to_string()),
            home: None,
        };
        assert!(!format!("{open:?}").contains("hunter2"));
    }
}
