//! One open connection, the same for every driver, and the thread it lives
//! on. A [`Session`] blocks; a [`Worker`] owns one on a thread of its own and
//! answers through a channel, `wake` telling the owner to [`Worker::poll`]
//! (the way `weep-cargo`'s `Job` and `weep-lsp`'s client deliver theirs).
//!
//! Nothing here opens a connection by itself: the app starts a worker when
//! the user asks for one.

use crate::catalog::Catalog;
use crate::connections::{Auth, Driver, Options, ServerInfo, Target};
use crate::duck::DuckDb;
use crate::pg::Postgres;
use crate::sqlite::Sqlite;
use crate::value::{Error, Outcome};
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

pub struct Session {
    inner: Inner,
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
        let inner = match driver {
            Driver::Sqlite => Inner::Sqlite(Sqlite::open(target, options)?),
            Driver::Duckdb => Inner::DuckDb(DuckDb::open(target, options)?),
            Driver::Postgresql => Inner::Postgres(Postgres::open(target, options, credentials)?),
            Driver::Other(id) => return Err(Error::new(format!("WEEP has no driver for `{id}`"))),
        };
        Ok(Session { inner })
    }

    /// The database's name and version.
    pub fn info(&mut self) -> Result<ServerInfo, Error> {
        match &mut self.inner {
            Inner::Sqlite(session) => session.info(),
            Inner::DuckDb(session) => session.info(),
            Inner::Postgres(session) => session.info(),
        }
    }

    /// A keep-alive query, and how long its answer took.
    pub fn ping(&mut self) -> Result<Duration, Error> {
        let started = Instant::now();
        match &mut self.inner {
            Inner::Sqlite(session) => session.ping(),
            Inner::DuckDb(session) => session.ping(),
            Inner::Postgres(session) => session.ping(),
        }?;
        Ok(started.elapsed())
    }

    /// Runs one statement and keeps its first `limit` rows.
    pub fn run(&mut self, sql: &str, limit: usize) -> Result<Outcome, Error> {
        match &mut self.inner {
            Inner::Sqlite(session) => session.run(sql, limit),
            Inner::DuckDb(session) => session.run(sql, limit),
            Inner::Postgres(session) => session.run(sql, limit),
        }
    }

    /// Reads the catalog (`crate::catalog`): every schema's name, and the
    /// objects of those in `schemas` (the connection's choice, as
    /// [`crate::catalog::Schema::key`] spells them) or, with none chosen, of
    /// the driver's default ones.
    pub fn introspect(&mut self, schemas: &[String]) -> Result<Catalog, Error> {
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
    Run { id: u64, sql: String, limit: usize },
    Introspect { id: u64, schemas: Vec<String> },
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
    let opened = Session::open(&open.driver, &open.target, &open.options, &credentials).and_then(
        |mut session| {
            let info = session.info()?;
            let took = session.ping()?;
            Ok((session, info, took))
        },
    );
    let mut session = match opened {
        Ok((session, info, took)) => {
            if let Ok(mut slot) = canceller.lock() {
                *slot = Some(session.canceller());
            }
            if !send(Event::Opened(Ok((info, took)))) {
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
    let closed = loop {
        let request = match next_timer(last_request, last_alive, keep_alive, disconnect) {
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some((at, _)) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
        };
        match request {
            Ok(Request::Run { id, sql, limit }) => {
                let started = Instant::now();
                let result = session.run(&sql, limit);
                let took = started.elapsed();
                last_request = Instant::now();
                last_alive = last_request;
                if !send(Event::Ran { id, result, took }) {
                    break Closed::Asked;
                }
            }
            Ok(Request::Introspect { id, schemas }) => {
                let started = Instant::now();
                let result = session.introspect(&schemas);
                let took = started.elapsed();
                last_request = Instant::now();
                last_alive = last_request;
                if !send(Event::Introspected { id, result, took }) {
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
    drop(session);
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
        };
        assert!(!format!("{open:?}").contains("hunter2"));
    }
}
