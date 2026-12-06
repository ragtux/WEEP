//! WEEP's database tools, free of gpui (`docs/roadmap.md`, the databases
//! pack). Fleet has no id, key or file for any of it, so every name here is
//! WEEP's own (`docs/weep-ids.md`).
//!
//! - [`connections`]: the connection files (a shared one for the workspace
//!   and its per-user twin, the same pair in WEEP's config folder) and what a
//!   connection resolves to for a driver.
//! - [`url`]: the URL forms a connection may be written as.
//! - [`secrets`]: where a password is kept and when it is asked for. It is
//!   never in a connection file.
//! - [`session`]: an open connection, the same for the three drivers
//!   (SQLite and DuckDB compiled in, PostgreSQL over its wire protocol), and
//!   the thread it lives on. [`value`] is what a statement gives back.
//! - [`catalog`]: what a database holds, read from its own catalog through
//!   a session, and [`cache`], the file that keeps it between runs.

pub mod cache;
pub mod catalog;
pub mod connections;
mod duck;
mod pg;
pub mod secrets;
pub mod session;
mod sqlite;
pub mod url;
pub mod value;

pub use cache::Cached;
pub use catalog::Catalog;
pub use connections::{
    Auth, Connection, Connections, Driver, Files, Isolation, Leak, Local, LocalFile, Options,
    ServerInfo, ServerTarget, SharedFile, Ssh, Ssl, SslMode, SwitchSchema, Target, Transactions,
};
pub use secrets::{Keep, Keyring, Memory, SavePassword, Step};
pub use session::{Canceller, Closed, Credentials, Event, Open, Session, Worker};
pub use value::{Column, Error, ErrorKind, Origin, Outcome, ResultSet, Value};
