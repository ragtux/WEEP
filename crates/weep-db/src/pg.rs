//! PostgreSQL through `tokio-postgres`, on a runtime of the session's own
//! thread. A statement is described first (the columns' types and the table
//! each comes from), then run in the simple protocol, whose values arrive in
//! the server's own text form for every type and as a stream that can be
//! left after a page.
//!
//! The socket is WEEP's own (`dial`), read through [`Sniff`], which keeps the
//! transaction status every ReadyForQuery message carries: `I` idle, `T` in
//! a transaction, `E` in a failed one. The session asks that, not the
//! statements it ran. A result kept for its later pages is a cursor
//! (`DECLARE ... SCROLL CURSOR WITH HOLD`), read a page at a time with
//! `MOVE ABSOLUTE` and `FETCH`; the session decides the transaction round it.

use crate::catalog::{
    self, action, chosen, flag, name, text, Catalog, Check, ForeignKey, Index, Key, Routine,
    RoutineKind, Row, Schema, Table, TableKind, Trigger,
};
use crate::connections::{Auth, Isolation, Options, ServerInfo, ServerTarget, Target};
use crate::script::ClientCopy;
use crate::session::{Canceller, Credentials};
use crate::value::{
    only_reads, Column, Error, ErrorKind, Notice, Origin, Outcome, ResultSet, Value,
};
use futures::TryStreamExt;
use std::collections::HashMap;
use std::error::Error as _;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::runtime::{Builder, Runtime};
use tokio_postgres::error::ErrorPosition;
use tokio_postgres::{AsyncMessage, CancelToken, Client, Config, NoTls, SimpleQueryMessage};

/// A socket to the server, TCP or Unix.
trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

/// How long a connect may take before it is given up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the server listens, for the connect and for a cancel request
/// (which goes over a socket of its own).
#[derive(Clone, Debug)]
struct Place {
    host: String,
    port: u16,
}

impl Place {
    /// A Unix socket where the host is a folder, as libpq has it.
    async fn dial(&self) -> std::io::Result<Box<dyn Io>> {
        #[cfg(unix)]
        if self.host.starts_with('/') {
            let path = format!("{}/.s.PGSQL.{}", self.host, self.port);
            return Ok(Box::new(tokio::net::UnixStream::connect(path).await?));
        }
        let stream = tokio::net::TcpStream::connect((self.host.as_str(), self.port)).await?;
        stream.set_nodelay(true)?;
        Ok(Box::new(stream))
    }

    async fn dial_in_time(&self) -> Result<Box<dyn Io>, Error> {
        let fail = |cause: String| Error {
            message: format!(
                "error connecting to server at {}:{}: {cause}",
                self.host, self.port
            ),
            ..Error::default()
        };
        match tokio::time::timeout(CONNECT_TIMEOUT, self.dial()).await {
            Ok(Ok(socket)) => Ok(socket),
            Ok(Err(e)) => Err(fail(e.to_string())),
            Err(_) => Err(fail("timed out".to_string())),
        }
    }

    /// Asks the server to stop what the connection of `token` runs.
    async fn cancel(&self, token: &CancelToken) {
        if let Ok(socket) = self.dial_in_time().await {
            let _ = token.cancel_query_raw(socket, NoTls).await;
        }
    }
}

/// The protocol's messages as frames (a type byte, a length that counts
/// itself, the body), followed only far enough to see their types: the
/// backend's ReadyForQuery (`Z`) with its status byte, the frontend's Query
/// (`Q`) and Sync (`S`), each of which the server answers with one
/// ReadyForQuery. The frontend's first message (the startup) has no type
/// byte.
#[derive(Debug, Default)]
pub struct Frames {
    header: [u8; 5],
    have: usize,
    left: usize,
    ready: bool,
    started: bool,
    backend: bool,
}

/// What a stretch of bytes held.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Messages a ReadyForQuery answers (frontend) or ReadyForQuerys
    /// (backend).
    pub cycles: u64,
    /// The last ReadyForQuery's status byte.
    pub status: Option<u8>,
}

impl Frames {
    /// The frontend's side: its first message is the untyped startup.
    pub fn frontend() -> Frames {
        Frames::default()
    }

    /// The backend's side.
    pub fn backend() -> Frames {
        Frames {
            started: true,
            backend: true,
            ..Frames::default()
        }
    }

    /// Follows `bytes`.
    pub fn feed(&mut self, bytes: &[u8]) -> Seen {
        let mut seen = Seen::default();
        let mut at = 0;
        while at < bytes.len() {
            if self.left == 0 {
                // The startup message: a length and no type.
                let size = if self.started { 5 } else { 4 };
                self.header[5 - size + self.have] = bytes[at];
                self.have += 1;
                at += 1;
                if self.have == size {
                    let length = u32::from_be_bytes([
                        self.header[1],
                        self.header[2],
                        self.header[3],
                        self.header[4],
                    ]);
                    self.left = (length as usize).saturating_sub(4);
                    let startup = !self.started;
                    let tag = if self.started { self.header[0] } else { 0 };
                    self.started = true;
                    self.ready = tag == b'Z';
                    let cycle = match self.backend {
                        true => tag == b'Z',
                        // The startup is answered by one too, after the
                        // authentication.
                        false => startup || matches!(tag, b'Q' | b'S'),
                    };
                    if cycle {
                        seen.cycles += 1;
                    }
                    self.have = 0;
                }
            } else {
                if self.ready {
                    seen.status = Some(bytes[at]);
                    self.ready = false;
                }
                let take = self.left.min(bytes.len() - at);
                self.left -= take;
                at += take;
            }
        }
        seen
    }
}

/// What the sniffed socket has seen, shared with the session.
#[derive(Debug, Default)]
struct Wire {
    /// The last ReadyForQuery's status byte (`I` before the first).
    status: AtomicU8,
    /// Query and Sync messages sent.
    asked: AtomicU64,
    /// ReadyForQuery messages received.
    answered: AtomicU64,
}

/// The socket, both ways through [`Frames`].
struct Sniff {
    inner: Box<dyn Io>,
    read: Frames,
    written: Frames,
    wire: Arc<Wire>,
}

impl AsyncRead for Sniff {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let poll = Pin::new(&mut this.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &poll {
            let seen = this.read.feed(&buf.filled()[before..]);
            if let Some(status) = seen.status {
                this.wire.status.store(status, Ordering::SeqCst);
            }
            this.wire.answered.fetch_add(seen.cycles, Ordering::SeqCst);
        }
        poll
    }
}

impl AsyncWrite for Sniff {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(written)) = &poll {
            let seen = this.written.feed(&buf[..*written]);
            this.wire.asked.fetch_add(seen.cycles, Ordering::SeqCst);
        }
        poll
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// The transaction status of the last ReadyForQuery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    InTransaction,
    Failed,
}

/// A cursor kept for a result's later pages: its name and the type each
/// column's text is read as.
pub struct Cursor {
    pub name: String,
    bases: Vec<String>,
}

pub struct Postgres {
    runtime: Runtime,
    client: Client,
    place: Place,
    wire: Arc<Wire>,
    /// A table's OID and a column's number to their names (`None`: not a
    /// table's own column), until a statement that may have changed them.
    origins: HashMap<(u32, i16), Option<Origin>>,
    /// The server's notices since they were last taken, put here by the
    /// connection's task.
    notices: Arc<Mutex<Vec<Notice>>>,
    /// Why the connection's task ended, once it has: the error that broke
    /// the connection, or the server closing it.
    ended: Arc<Mutex<Option<String>>>,
    /// Whether a read is cancelled once its page is full. Inside a
    /// transaction the cancel would abort it, so the session turns this off
    /// there unless a savepoint is round the statement.
    pub cut_reads: bool,
}

fn notice(db: &tokio_postgres::error::DbError) -> Notice {
    Notice {
        severity: db.severity().to_string(),
        message: db.message().to_string(),
        code: Some(db.code().code().to_string()),
        detail: db.detail().map(str::to_string),
        hint: db.hint().map(str::to_string),
    }
}

fn error(e: tokio_postgres::Error) -> Error {
    if let Some(db) = e.as_db_error() {
        let code = db.code().code();
        return Error {
            message: db.message().to_string(),
            code: Some(code.to_string()),
            position: match db.position() {
                // 1-based, in characters.
                Some(ErrorPosition::Original(position)) => {
                    usize::try_from(*position).ok().map(|p| p.saturating_sub(1))
                }
                _ => None,
            },
            kind: match code {
                // invalid_password, invalid_authorization_specification.
                "28P01" | "28000" => ErrorKind::Auth,
                "57014" => ErrorKind::Cancelled,
                _ => ErrorKind::Other,
            },
        };
    }
    // The crate's own message names the stage; the cause says what happened.
    let mut message = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    Error {
        // The server asked for a password and there was none to send.
        kind: if message.contains("password missing") {
            ErrorKind::Auth
        } else {
            ErrorKind::Other
        },
        message,
        ..Error::default()
    }
}

/// Refuses a `COPY` to or from the client before it is sent. The session
/// sends statements and reads their answers; after such a `COPY` the server
/// speaks the copy protocol instead (it waits for rows, or sends them), the
/// statement never ends and the connection is of no more use.
fn refuse_client_copy(sql: &str) -> Result<(), Error> {
    let words = match crate::script::client_copy(sql) {
        None => return Ok(()),
        Some(ClientCopy::In) => {
            "COPY ... FROM STDIN reads its rows from the client, which WEEP does not send: \
             copy from a file on the server, or run it in psql (\\copy)"
        }
        Some(ClientCopy::Out) => {
            "COPY ... TO STDOUT sends its rows as copy data, which WEEP does not read: \
             run the query itself, copy to a file on the server, or run it in psql (\\copy)"
        }
    };
    Err(Error::new(words))
}

fn runtime() -> Result<Runtime, Error> {
    Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| Error::new(e.to_string()))
}

/// The operating system's user, libpq's default for the database's.
fn os_user() -> Option<String> {
    ["PGUSER", "USER", "LOGNAME", "USERNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok())
        .filter(|user| !user.is_empty())
}

/// A libpq keyword's value quoted for a connection string.
fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// What the connection is opened with. The connection's own parameters go
/// through the crate's connection-string reader, so each keyword it knows
/// works and one it does not is an error naming it.
fn config(server: &ServerTarget, user: &str, password: Option<&str>) -> Result<Config, Error> {
    let text: Vec<String> = server
        .params
        .iter()
        .map(|(key, value)| format!("{key}={}", quoted(value)))
        .collect();
    let mut config: Config = text.join(" ").parse().map_err(error)?;
    if server.host.starts_with('/') {
        #[cfg(unix)]
        config.host_path(&server.host);
    } else {
        config.host(&server.host);
    }
    config.port(server.port).user(user);
    if let Some(database) = &server.database {
        config.dbname(database);
    }
    if let Some(password) = password {
        config.password(password);
    }
    if config.get_application_name().is_none() {
        config.application_name("WEEP");
    }
    if config.get_connect_timeout().is_none() {
        config.connect_timeout(Duration::from_secs(10));
    }
    Ok(config)
}

/// The password `~/.pgpass` has for a connection: the first line whose four
/// fields match, `*` matching anything (libpq's rule and escapes).
pub fn pgpass(text: &str, host: &str, port: u16, database: &str, user: &str) -> Option<String> {
    let wanted = [host, &port.to_string(), database, user];
    text.lines().find_map(|line| {
        if line.starts_with('#') {
            return None;
        }
        let mut fields = vec![String::new()];
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => fields.last_mut()?.push(chars.next()?),
                ':' if fields.len() < 5 => fields.push(String::new()),
                c => fields.last_mut()?.push(c),
            }
        }
        let matches = fields.len() == 5
            && fields
                .iter()
                .zip(wanted)
                .all(|(field, wanted)| field == "*" || field == wanted);
        matches.then(|| fields.remove(4))
    })
}

/// The password file's text: `$PGPASSFILE`, else `~/.pgpass`. As libpq, a
/// file others can read is not used.
fn pgpass_file() -> Option<String> {
    let path = std::env::var_os("PGPASSFILE")
        .map(std::path::PathBuf::from)
        .or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".pgpass")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(&path).ok()?.permissions().mode() & 0o077 != 0 {
            return None;
        }
    }
    std::fs::read_to_string(path).ok()
}

/// A type's name with its length or precision, from the name the catalog
/// has and the column's type modifier.
fn type_name(name: &str, modifier: i32) -> String {
    if let Some(element) = name.strip_prefix('_') {
        return format!("{}[]", type_name(element, modifier));
    }
    let sized = modifier >= 4;
    match name {
        "varchar" if sized => format!("varchar({})", modifier - 4),
        "bpchar" if sized => format!("char({})", modifier - 4),
        "bpchar" => "char".to_string(),
        "numeric" if sized => {
            let packed = modifier - 4;
            format!("numeric({},{})", packed >> 16, packed & 0xffff)
        }
        _ => name.to_string(),
    }
}

/// A value from the server's text form, typed where the type's name says.
fn value(text: Option<&str>, type_name: &str) -> Value {
    let Some(text) = text else {
        return Value::Null;
    };
    match type_name {
        "bool" => Value::Bool(text == "t"),
        "int2" | "int4" | "int8" | "oid" => text
            .parse()
            .map_or_else(|_| Value::Other(text.to_string()), Value::Int),
        "float4" | "float8" => text
            .parse()
            .map_or_else(|_| Value::Other(text.to_string()), Value::Float),
        "numeric" => Value::Number(text.to_string()),
        "text" | "varchar" | "bpchar" | "name" | "char" | "citext" => Value::Text(text.to_string()),
        "bytea" => match text.strip_prefix("\\x").and_then(unhex) {
            Some(bytes) => Value::Bytes(bytes),
            None => Value::Other(text.to_string()),
        },
        _ => Value::Other(text.to_string()),
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

/// A text as an SQL string literal.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

struct Described {
    name: String,
    /// The catalog's name, which says how a value is typed.
    base: String,
    shown: String,
    source: Option<(u32, i16)>,
}

impl Postgres {
    pub fn open(
        target: &Target,
        options: &Options,
        credentials: &Credentials,
    ) -> Result<Postgres, Error> {
        let Target::Server(server) = target else {
            return Err(Error::new("PostgreSQL is a server, not a file"));
        };
        if server.ssl.is_some() {
            return Err(Error::new(
                "an encrypted connection (`ssl`) is not built yet",
            ));
        }
        if server.ssh.is_some() {
            return Err(Error::new("an SSH tunnel (`ssh`) is not built yet"));
        }
        let user = server.user.clone().or_else(os_user).ok_or_else(|| Error {
            message: "the connection names no user".to_string(),
            kind: ErrorKind::Auth,
            ..Error::default()
        })?;
        let database = server.database.as_deref().unwrap_or(&user);
        let password = match credentials.auth {
            Auth::Password => credentials.password.map(str::to_string),
            Auth::None => None,
            Auth::Pgpass => pgpass_file()
                .and_then(|text| pgpass(&text, &server.host, server.port, database, &user)),
        };
        let config = config(server, &user, password.as_deref())?;
        let runtime = runtime()?;
        let place = Place {
            host: server.host.clone(),
            port: server.port,
        };
        let wire = Arc::new(Wire {
            status: AtomicU8::new(b'I'),
            ..Wire::default()
        });
        let (client, connection) = runtime.block_on(async {
            let socket = place.dial_in_time().await?;
            let socket = Sniff {
                inner: socket,
                read: Frames::backend(),
                written: Frames::frontend(),
                wire: wire.clone(),
            };
            config.connect_raw(socket, NoTls).await.map_err(error)
        })?;
        // The connection's own task: it moves whenever a call below blocks
        // on this runtime. A notice comes in order with the statement's
        // messages, so it is kept before the statement's result is handed
        // on.
        let notices = Arc::new(Mutex::new(Vec::new()));
        let kept = notices.clone();
        let ended = Arc::new(Mutex::new(None));
        let end = ended.clone();
        let mut connection = connection;
        runtime.spawn(async move {
            let mut why = "the server closed the connection".to_string();
            while let Some(message) =
                futures::future::poll_fn(|cx| connection.poll_message(cx)).await
            {
                match message {
                    Ok(AsyncMessage::Notice(db)) => {
                        if let Ok(mut kept) = kept.lock() {
                            kept.push(notice(&db));
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        why = error(e).to_string();
                        break;
                    }
                }
            }
            if let Ok(mut end) = end.lock() {
                *end = Some(why);
            }
        });
        let mut session = Postgres {
            runtime,
            client,
            place,
            wire,
            origins: HashMap::new(),
            notices,
            ended,
            cut_reads: true,
        };
        let mut setup = Vec::new();
        if options.read_only {
            setup.push("SET default_transaction_read_only = on".to_string());
        }
        let level = match options.isolation {
            Isolation::Default => None,
            Isolation::ReadUncommitted => Some("READ UNCOMMITTED"),
            Isolation::ReadCommitted => Some("READ COMMITTED"),
            Isolation::RepeatableRead => Some("REPEATABLE READ"),
            Isolation::Serializable => Some("SERIALIZABLE"),
        };
        if let Some(level) = level {
            setup.push(format!(
                "SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL {level}"
            ));
        }
        if let Some(zone) = options.time_zone.as_deref().filter(|zone| !zone.is_empty()) {
            setup.push(format!("SET TIME ZONE {}", literal(zone)));
        }
        for statement in setup {
            session.batch(&statement)?;
        }
        if let Some(statement) = &options.startup_script {
            refuse_client_copy(statement)?;
            session.batch(statement)?;
        }
        Ok(session)
    }

    pub fn batch(&mut self, sql: &str) -> Result<(), Error> {
        self.runtime
            .block_on(self.client.batch_execute(sql))
            .map_err(error)
    }

    /// The notices since the last call, in the order they came.
    pub fn notices(&mut self) -> Vec<Notice> {
        self.notices
            .lock()
            .map(|mut kept| std::mem::take(&mut *kept))
            .unwrap_or_default()
    }

    pub fn info(&mut self) -> Result<ServerInfo, Error> {
        let messages = self
            .runtime
            .block_on(self.client.simple_query("SHOW server_version"))
            .map_err(error)?;
        let version = messages.iter().find_map(|message| match message {
            SimpleQueryMessage::Row(row) => row.get(0).map(str::to_string),
            _ => None,
        });
        Ok(ServerInfo {
            product: "PostgreSQL".to_string(),
            // `17.2 (Debian 17.2-1)`: the number is enough.
            version: version
                .unwrap_or_default()
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string(),
        })
    }

    pub fn ping(&mut self) -> Result<(), Error> {
        self.batch("SELECT 1")
    }

    /// Whether the connection is gone (the server closed it, the network
    /// did, or an answer broke the protocol), with the words why. No
    /// statement can be sent on it again.
    pub fn lost(&self) -> Option<Error> {
        if !self.client.is_closed() {
            return None;
        }
        let why = self.ended.lock().ok().and_then(|why| why.clone());
        Some(Error::new(why.unwrap_or_else(|| {
            "the server closed the connection".to_string()
        })))
    }

    /// PostgreSQL cancels through a second connection carrying the first's
    /// key, so the request gets a thread and a runtime of its own.
    pub fn canceller(&self) -> Canceller {
        let token = self.client.cancel_token();
        let place = self.place.clone();
        Canceller(Arc::new(move || {
            let (token, place) = (token.clone(), place.clone());
            std::thread::spawn(move || {
                if let Ok(runtime) = runtime() {
                    runtime.block_on(place.cancel(&token));
                }
            });
        }))
    }

    /// The transaction status the server gave with its last answer. An
    /// error reaches the caller before the server's ReadyForQuery behind
    /// it may have been read, so this waits (a little) until every message
    /// sent has had its answer. On a connection that is gone no answer comes
    /// any more, and there is nothing to wait for.
    pub fn status(&mut self) -> Status {
        let wire = self.wire.clone();
        let client = &self.client;
        let behind = || {
            !client.is_closed()
                && wire.asked.load(Ordering::SeqCst) > wire.answered.load(Ordering::SeqCst)
        };
        if behind() {
            self.runtime.block_on(async {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                while behind() && tokio::time::Instant::now() < deadline {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            });
        }
        match self.wire.status.load(Ordering::SeqCst) {
            b'T' => Status::InTransaction,
            b'E' => Status::Failed,
            _ => Status::Idle,
        }
    }

    /// The names behind the table OIDs and column numbers not yet known.
    /// Only a table's own columns count: a view's is not something an edit
    /// can be written to by its name. A lookup that fails (inside a failed
    /// transaction) leaves the columns without an origin.
    fn learn_origins(&mut self, described: &[Described]) {
        let mut missing: Vec<(u32, i16)> = described
            .iter()
            .filter_map(|column| column.source)
            .filter(|source| !self.origins.contains_key(source))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        if missing.is_empty() {
            return;
        }
        let pairs: Vec<String> = missing
            .iter()
            .map(|(table, column)| format!("({table},{column})"))
            .collect();
        let sql = format!(
            "SELECT c.oid, a.attnum, n.nspname, c.relname, a.attname \
             FROM pg_catalog.pg_attribute a \
             JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relkind IN ('r', 'p') AND (c.oid::int8, a.attnum::int8) IN ({})",
            pairs.join(",")
        );
        let Ok(messages) = self.runtime.block_on(self.client.simple_query(&sql)) else {
            return;
        };
        for source in missing {
            self.origins.insert(source, None);
        }
        for message in messages {
            let SimpleQueryMessage::Row(row) = message else {
                continue;
            };
            let field = |index| row.get(index).unwrap_or_default();
            if let (Ok(table), Ok(column)) = (field(0).parse(), field(1).parse()) {
                self.origins.insert(
                    (table, column),
                    Some(Origin {
                        schema: Some(field(2).to_string()),
                        table: field(3).to_string(),
                        column: field(4).to_string(),
                    }),
                );
            }
        }
    }

    /// A catalog query's rows, every value in the server's text form.
    fn rows(&mut self, sql: &str) -> Result<Vec<Row>, Error> {
        let messages = self
            .runtime
            .block_on(self.client.simple_query(sql))
            .map_err(error)?;
        Ok(messages
            .iter()
            .filter_map(|message| match message {
                SimpleQueryMessage::Row(row) => Some(
                    (0..row.len())
                        .map(|index| row.get(index).map(str::to_string))
                        .collect(),
                ),
                _ => None,
            })
            .collect())
    }

    /// The catalog of the connection's database, from `pg_catalog` alone: a
    /// handful of statements, each over all the schemas to load. With no
    /// schema chosen those are the ones on the search path. Every name is
    /// spelled with its schema, so a search path set by the user's startup
    /// script changes nothing. For PostgreSQL 12 and later (`attgenerated`).
    pub fn introspect(&mut self, keys: &[String]) -> Result<Catalog, Error> {
        let mut schemas: Vec<Schema> = self
            .rows(
                "SELECT pg_catalog.current_database(), n.nspname, \
                 n.nspname = pg_catalog.current_schema(), \
                 n.nspname = ANY (pg_catalog.current_schemas(false)) \
                 FROM pg_catalog.pg_namespace n \
                 WHERE n.nspname !~ '^pg_(toast|temp)' ORDER BY n.nspname",
            )?
            .iter()
            .map(|row| {
                let mut schema = Schema {
                    database: text(row, 0),
                    name: name(row, 1),
                    current: flag(row, 2),
                    ..Schema::default()
                };
                schema.system =
                    schema.name == "information_schema" || schema.name.starts_with("pg_");
                schema.loaded = chosen(keys, &schema, flag(row, 3));
                schema
            })
            .collect();
        let wanted: Vec<String> = schemas
            .iter()
            .filter(|schema| schema.loaded)
            .map(|schema| literal(&schema.name))
            .collect();
        if wanted.is_empty() {
            return Ok(Catalog { schemas });
        }
        // Every query below starts with the schema, and those about a table
        // go on with the table.
        let within = format!("n.nspname IN ({})", wanted.join(", "));
        fn place<'a>(schemas: &'a mut [Schema], row: &Row) -> Option<&'a mut Schema> {
            let wanted = name(row, 0);
            schemas.iter_mut().find(|schema| schema.name == wanted)
        }
        fn table<'a>(schemas: &'a mut [Schema], row: &Row) -> Option<&'a mut Table> {
            let wanted = name(row, 1);
            place(schemas, row)?
                .tables
                .iter_mut()
                .find(|table| table.name == wanted)
        }
        const RELATION: &str = "pg_catalog.pg_class c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace";

        for row in self.rows(&format!(
            "SELECT n.nspname, c.relname, c.relkind, \
             pg_catalog.obj_description(c.oid, 'pg_class'), \
             CASE WHEN c.relkind IN ('v', 'm') THEN pg_catalog.pg_get_viewdef(c.oid, true) END \
             FROM {RELATION} \
             WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {within} ORDER BY c.relname"
        ))? {
            if let Some(schema) = place(&mut schemas, &row) {
                schema.tables.push(Table {
                    name: name(&row, 1),
                    kind: match name(&row, 2).as_str() {
                        "v" => TableKind::View,
                        "m" => TableKind::MaterializedView,
                        "f" => TableKind::Foreign,
                        _ => TableKind::Table,
                    },
                    comment: text(&row, 3),
                    source: text(&row, 4),
                    ..Table::default()
                });
            }
        }

        for row in self.rows(&format!(
            "SELECT n.nspname, c.relname, a.attname, \
             pg_catalog.format_type(a.atttypid, a.atttypmod), a.attnotnull, \
             pg_catalog.pg_get_expr(d.adbin, d.adrelid), a.attgenerated <> '', \
             pg_catalog.col_description(c.oid, a.attnum) \
             FROM pg_catalog.pg_attribute a \
             JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
             WHERE a.attnum > 0 AND NOT a.attisdropped \
             AND c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {within} \
             ORDER BY a.attrelid, a.attnum"
        ))? {
            if let Some(table) = table(&mut schemas, &row) {
                let generated = flag(&row, 6);
                table.columns.push(catalog::Column {
                    name: name(&row, 2),
                    type_name: name(&row, 3),
                    not_null: flag(&row, 4),
                    // A generated column's expression is kept where a
                    // default's is.
                    default: text(&row, 5).filter(|_| !generated),
                    generated,
                    comment: text(&row, 7),
                });
            }
        }

        // A row per constraint and column, in the constraint's order; a
        // check that names no column still has its one row.
        let mut last = None;
        for row in self.rows(&format!(
            "SELECT n.nspname, c.relname, o.conname, o.contype, a.attname, \
             fn.nspname, fc.relname, fa.attname, o.confupdtype, o.confdeltype, \
             CASE WHEN o.contype = 'c' THEN pg_catalog.pg_get_expr(o.conbin, o.conrelid) END, \
             o.oid \
             FROM pg_catalog.pg_constraint o \
             JOIN pg_catalog.pg_class c ON c.oid = o.conrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             LEFT JOIN LATERAL pg_catalog.unnest(o.conkey) WITH ORDINALITY k(attnum, place) \
               ON true \
             LEFT JOIN pg_catalog.pg_attribute a \
               ON a.attrelid = o.conrelid AND a.attnum = k.attnum \
             LEFT JOIN pg_catalog.pg_class fc ON fc.oid = o.confrelid \
             LEFT JOIN pg_catalog.pg_namespace fn ON fn.oid = fc.relnamespace \
             LEFT JOIN pg_catalog.pg_attribute fa \
               ON fa.attrelid = o.confrelid AND fa.attnum = o.confkey[k.place] \
             WHERE o.contype IN ('p', 'u', 'f', 'c') AND {within} \
             ORDER BY o.contype <> 'p', o.conname, o.oid, k.place"
        ))? {
            let id = text(&row, 11);
            let first = last != id;
            last = id;
            let own = name(&row, 0);
            let Some(table) = table(&mut schemas, &row) else {
                continue;
            };
            let constraint = text(&row, 2);
            let column = text(&row, 4);
            match name(&row, 3).as_str() {
                kind @ ("p" | "u") => {
                    if first {
                        table.keys.push(Key {
                            name: constraint,
                            primary: kind == "p",
                            columns: Vec::new(),
                        });
                    }
                    if let Some(key) = table.keys.last_mut() {
                        key.columns.extend(column);
                    }
                }
                "f" => {
                    if first {
                        let words = |index| {
                            action(match name(&row, index).as_str() {
                                "r" => Some("RESTRICT".to_string()),
                                "c" => Some("CASCADE".to_string()),
                                "n" => Some("SET NULL".to_string()),
                                "d" => Some("SET DEFAULT".to_string()),
                                _ => None,
                            })
                        };
                        table.foreign_keys.push(ForeignKey {
                            name: constraint,
                            schema: text(&row, 5).filter(|schema| *schema != own),
                            table: name(&row, 6),
                            on_update: words(8),
                            on_delete: words(9),
                            ..ForeignKey::default()
                        });
                    }
                    if let Some(key) = table.foreign_keys.last_mut() {
                        key.columns.extend(column);
                        key.to.extend(text(&row, 7));
                    }
                }
                _ if first => table.checks.push(Check {
                    name: constraint,
                    expression: name(&row, 10),
                }),
                _ => {}
            }
        }

        // The indexes no constraint owns, a row per key column.
        let mut last = None;
        for row in self.rows(&format!(
            "SELECT n.nspname, c.relname, ic.relname, i.indisunique, \
             pg_catalog.pg_get_indexdef(i.indexrelid), \
             pg_catalog.pg_get_indexdef(i.indexrelid, k.place, true), i.indexrelid \
             FROM pg_catalog.pg_index i \
             JOIN pg_catalog.pg_class ic ON ic.oid = i.indexrelid \
             JOIN pg_catalog.pg_class c ON c.oid = i.indrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             CROSS JOIN LATERAL pg_catalog.generate_series(1, i.indnkeyatts::int4) k(place) \
             WHERE NOT EXISTS (SELECT 1 FROM pg_catalog.pg_constraint o \
               WHERE o.conindid = i.indexrelid AND o.contype IN ('p', 'u', 'x')) AND {within} \
             ORDER BY ic.relname, i.indexrelid, k.place"
        ))? {
            let id = text(&row, 6);
            let first = last != id;
            last = id;
            let Some(table) = table(&mut schemas, &row) else {
                continue;
            };
            if first {
                table.indexes.push(Index {
                    name: name(&row, 2),
                    unique: flag(&row, 3),
                    columns: Vec::new(),
                    source: text(&row, 4),
                });
            }
            if let Some(index) = table.indexes.last_mut() {
                index.columns.push(name(&row, 5));
            }
        }

        for row in self.rows(&format!(
            "SELECT n.nspname, c.relname, t.tgname, pg_catalog.pg_get_triggerdef(t.oid, true) \
             FROM pg_catalog.pg_trigger t \
             JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE NOT t.tgisinternal AND {within} ORDER BY t.tgname"
        ))? {
            if let Some(table) = table(&mut schemas, &row) {
                table.triggers.push(Trigger {
                    name: name(&row, 2),
                    source: text(&row, 3),
                });
            }
        }

        for row in self.rows(&format!(
            "SELECT n.nspname, c.relname FROM {RELATION} \
             WHERE c.relkind = 'S' AND {within} ORDER BY c.relname"
        ))? {
            if let Some(schema) = place(&mut schemas, &row) {
                schema.sequences.push(name(&row, 1));
            }
        }

        // An aggregate has no definition to print.
        for row in self.rows(&format!(
            "SELECT n.nspname, p.proname, p.prokind, \
             pg_catalog.pg_get_function_arguments(p.oid), \
             pg_catalog.pg_get_function_result(p.oid), \
             CASE WHEN p.prokind <> 'a' THEN pg_catalog.pg_get_functiondef(p.oid) END, \
             pg_catalog.obj_description(p.oid, 'pg_proc') \
             FROM pg_catalog.pg_proc p \
             JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
             WHERE {within} ORDER BY p.proname, 4"
        ))? {
            if let Some(schema) = place(&mut schemas, &row) {
                schema.routines.push(Routine {
                    name: name(&row, 1),
                    kind: match name(&row, 2).as_str() {
                        "p" => RoutineKind::Procedure,
                        "a" => RoutineKind::Aggregate,
                        _ => RoutineKind::Function,
                    },
                    arguments: name(&row, 3),
                    returns: text(&row, 4),
                    source: text(&row, 5),
                    comment: text(&row, 6),
                });
            }
        }
        Ok(Catalog { schemas })
    }

    /// A statement's columns, described by the server without running it,
    /// with the tables they come from.
    fn describe(&mut self, sql: &str) -> Result<Vec<Described>, Error> {
        let statement = self
            .runtime
            .block_on(self.client.prepare(sql))
            .map_err(error)?;
        let described: Vec<Described> = statement
            .columns()
            .iter()
            .map(|column| Described {
                name: column.name().to_string(),
                base: column.type_().name().to_string(),
                shown: type_name(column.type_().name(), column.type_modifier()),
                source: column.table_oid().zip(column.column_id()),
            })
            .collect();
        drop(statement);
        self.learn_origins(&described);
        Ok(described)
    }

    fn columns(&self, described: Vec<Described>) -> Vec<Column> {
        described
            .into_iter()
            .map(|column| Column {
                origin: column
                    .source
                    .and_then(|source| self.origins.get(&source).cloned().flatten()),
                name: column.name,
                type_name: column.shown,
            })
            .collect()
    }

    /// The rows of a simple query's answer, typed by `bases`, and the count
    /// of its last command (`MOVE`'s rows passed).
    fn fetch_rows(&mut self, sql: &str, bases: &[String]) -> Result<(Vec<Vec<Value>>, u64), Error> {
        let messages = self
            .runtime
            .block_on(self.client.simple_query(sql))
            .map_err(error)?;
        let mut rows = Vec::new();
        let mut count = 0;
        for message in messages {
            match message {
                SimpleQueryMessage::Row(row) => rows.push(
                    bases
                        .iter()
                        .enumerate()
                        .map(|(index, base)| value(row.get(index), base))
                        .collect(),
                ),
                SimpleQueryMessage::CommandComplete(n) => count = n,
                _ => {}
            }
        }
        Ok((rows, count))
    }

    /// Declares a cursor over a query and reads its first `limit` rows. The
    /// cursor is `SCROLL`, so any page can be read again, and `WITH HOLD`,
    /// so it outlives the transaction it was declared in once that commits
    /// (the server then keeps the rest of the result itself). It needs a
    /// transaction to be declared in; the session sees to that. An error's
    /// place is in the statement, not in the `DECLARE` round it.
    pub fn declare(
        &mut self,
        name: &str,
        sql: &str,
        limit: usize,
    ) -> Result<(Cursor, Vec<Column>, Vec<Vec<Value>>), Error> {
        let described = self.describe(sql)?;
        let head = format!("DECLARE {name} SCROLL CURSOR WITH HOLD FOR ");
        self.batch(&format!("{head}{sql}")).map_err(|mut e| {
            let before = head.chars().count();
            e.position = e.position.and_then(|at| at.checked_sub(before));
            e
        })?;
        let cursor = Cursor {
            name: name.to_string(),
            bases: described.iter().map(|d| d.base.clone()).collect(),
        };
        let (rows, _) =
            self.fetch_rows(&format!("FETCH FORWARD {limit} FROM {name}"), &cursor.bases)?;
        Ok((cursor, self.columns(described), rows))
    }

    /// Rows `from..from + limit` of a cursor's result (from 0).
    pub fn fetch(
        &mut self,
        cursor: &Cursor,
        from: usize,
        limit: usize,
    ) -> Result<Vec<Vec<Value>>, Error> {
        let name = &cursor.name;
        let sql = format!("MOVE ABSOLUTE {from} IN {name}; FETCH FORWARD {limit} FROM {name}");
        Ok(self.fetch_rows(&sql, &cursor.bases)?.0)
    }

    /// The number of rows in a cursor's result, counted by the server.
    pub fn count(&mut self, cursor: &Cursor) -> Result<u64, Error> {
        let name = &cursor.name;
        let sql = format!("MOVE ABSOLUTE 0 IN {name}; MOVE FORWARD ALL IN {name}");
        Ok(self.fetch_rows(&sql, &[])?.1)
    }

    /// The cursors the server has open for this session, by name.
    pub fn cursors(&mut self) -> Result<Vec<String>, Error> {
        Ok(self
            .rows("SELECT name FROM pg_catalog.pg_cursors")?
            .into_iter()
            .filter_map(|row| row.into_iter().next().flatten())
            .collect())
    }

    pub fn run(&mut self, sql: &str, limit: usize) -> Result<Outcome, Error> {
        refuse_client_copy(sql)?;
        let reads = only_reads(sql);
        if !reads {
            // It may rename or drop what the names were learnt from.
            self.origins.clear();
        }
        let described = self.describe(sql)?;

        let client = &self.client;
        let place = &self.place;
        let cut_reads = reads && self.cut_reads;
        let (rows, more, changed) = self.runtime.block_on(async {
            let stream = client.simple_query_raw(sql).await.map_err(error)?;
            futures::pin_mut!(stream);
            let mut rows: Vec<Vec<Value>> = Vec::new();
            let (mut more, mut cut, mut changed) = (false, false, 0);
            loop {
                match stream.try_next().await {
                    Ok(Some(SimpleQueryMessage::Row(row))) => {
                        if rows.len() < limit {
                            rows.push(
                                described
                                    .iter()
                                    .enumerate()
                                    .map(|(index, column)| value(row.get(index), &column.base))
                                    .collect(),
                            );
                        } else if !more {
                            more = true;
                            // The page is full. A statement that only reads
                            // is stopped; any other runs to its end, its
                            // further rows dropped as they come.
                            if cut_reads {
                                cut = true;
                                place.cancel(&client.cancel_token()).await;
                            }
                        }
                    }
                    Ok(Some(SimpleQueryMessage::CommandComplete(count))) => changed = count,
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(e) => {
                        let e = error(e);
                        if cut && e.kind == ErrorKind::Cancelled {
                            break;
                        }
                        return Err(e);
                    }
                }
            }
            Ok((rows, more, changed))
        })?;

        if described.is_empty() {
            return Ok(if crate::value::changes_rows(sql) {
                Outcome::Changed(changed)
            } else {
                Outcome::Done
            });
        }
        let columns = self.columns(described);
        Ok(Outcome::Rows(ResultSet {
            columns,
            rows,
            more,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_find_each_ready_for_query_and_what_asks_for_one() {
        // ReadyForQuery `T`, cut anywhere between reads.
        let mut backend = Vec::new();
        // A ParameterStatus is the backend's `S`, no Sync.
        backend.extend(b"S\0\0\0\x06ab");
        backend.extend(b"C\0\0\0\x0aBEGIN\0");
        backend.extend(b"Z\0\0\0\x05T");
        backend.extend(b"E\0\0\0\x06xx");
        backend.extend(b"Z\0\0\0\x05E");
        for cut in 0..backend.len() {
            let mut frames = Frames::backend();
            let first = frames.feed(&backend[..cut]);
            let second = frames.feed(&backend[cut..]);
            assert_eq!(first.cycles + second.cycles, 2, "{cut}");
            assert_eq!(second.status.or(first.status), Some(b'E'), "{cut}");
        }
        // The frontend: the untyped startup, a password, a query, then the
        // extended protocol's parse, describe and sync.
        let mut frontend = Vec::new();
        frontend.extend(b"\0\0\0\x0a\0\x03\0\0xy");
        frontend.extend(b"p\0\0\0\x06pw");
        frontend.extend(b"Q\0\0\0\x0dselect 1\0");
        frontend.extend(b"P\0\0\0\x05x");
        frontend.extend(b"D\0\0\0\x05x");
        frontend.extend(b"S\0\0\0\x04");
        let mut frames = Frames::frontend();
        let seen: u64 = frontend
            .iter()
            .map(|byte| frames.feed(std::slice::from_ref(byte)).cycles)
            .sum();
        assert_eq!(seen, 3);
    }

    #[test]
    fn pgpass_takes_the_first_line_that_matches() {
        let text = "# hosts\n\
                    db.example:5432:shop:ann:first\n\
                    *:*:shop:ann:second\n\
                    localhost:*:*:bob:pa\\:ss\\\\word\n\
                    broken line\n";
        assert_eq!(
            pgpass(text, "db.example", 5432, "shop", "ann").as_deref(),
            Some("first")
        );
        assert_eq!(
            pgpass(text, "other", 6543, "shop", "ann").as_deref(),
            Some("second")
        );
        assert_eq!(
            pgpass(text, "localhost", 5432, "x", "bob").as_deref(),
            Some("pa:ss\\word")
        );
        assert_eq!(pgpass(text, "localhost", 5432, "x", "carol"), None);
        // A colon in the password itself needs no escape: it is the last field.
        assert_eq!(
            pgpass("*:*:*:*:a:b", "h", 1, "d", "u").as_deref(),
            Some("a:b")
        );
    }

    #[test]
    fn a_types_name_carries_its_size() {
        assert_eq!(type_name("int4", -1), "int4");
        assert_eq!(type_name("varchar", 24), "varchar(20)");
        assert_eq!(type_name("varchar", -1), "varchar");
        assert_eq!(type_name("bpchar", 7), "char(3)");
        assert_eq!(type_name("numeric", ((10 << 16) | 2) + 4), "numeric(10,2)");
        assert_eq!(type_name("_text", -1), "text[]");
    }

    #[test]
    fn text_values_are_typed_by_the_columns_type() {
        assert_eq!(value(None, "int4"), Value::Null);
        assert_eq!(value(Some("t"), "bool"), Value::Bool(true));
        assert_eq!(value(Some("-12"), "int8"), Value::Int(-12));
        assert_eq!(value(Some("1.5"), "float8"), Value::Float(1.5));
        assert!(matches!(value(Some("NaN"), "float8"), Value::Float(v) if v.is_nan()));
        assert_eq!(
            value(Some("12.50"), "numeric"),
            Value::Number("12.50".to_string())
        );
        assert_eq!(
            value(Some("ann"), "varchar"),
            Value::Text("ann".to_string())
        );
        assert_eq!(value(Some("\\x00ff"), "bytea"), Value::Bytes(vec![0, 255]));
        assert_eq!(
            value(Some("2026-12-03 10:00:00+00"), "timestamptz"),
            Value::Other("2026-12-03 10:00:00+00".to_string())
        );
    }

    #[test]
    fn connection_parameters_are_quoted() {
        assert_eq!(quoted("it's a \\ test"), "'it\\'s a \\\\ test'");
        let mut server = ServerTarget {
            host: "localhost".to_string(),
            port: 5433,
            ..ServerTarget::default()
        };
        server
            .params
            .insert("application_name".to_string(), "it's mine".to_string());
        let config = config(&server, "ann", Some("pw")).unwrap();
        assert_eq!(config.get_application_name(), Some("it's mine"));
        assert_eq!(config.get_ports(), [5433]);
        assert_eq!(config.get_user(), Some("ann"));
        server
            .params
            .insert("no_such_keyword".to_string(), "1".to_string());
        assert!(super::config(&server, "ann", None).is_err());
    }
}
