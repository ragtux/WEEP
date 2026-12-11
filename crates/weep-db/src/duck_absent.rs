//! DuckDB's place in a build without it (the `duckdb` feature off, the
//! default while the binary's size is looked at: DuckDB compiled in is some
//! 49 MB of it). The same names as `duck.rs`, so `session` is the same code
//! either way: `open` says that this build has no DuckDB, and since no
//! session of it can be made, nothing else here can be reached.

use crate::catalog::Catalog;
use crate::connections::{Options, ServerInfo, Target};
use crate::session::{Canceller, TransactionState};
use crate::value::{Column, Error, Outcome, Value};
use std::convert::Infallible;
use std::path::Path;

/// What a DuckDB connection is answered with in this build.
pub const ABSENT: &str =
    "This build of WEEP has no DuckDB: it was compiled without the `duckdb` feature";

pub struct DuckDb(Infallible);

pub struct Stream(Infallible);

impl Stream {
    pub fn next(&mut self, _limit: usize) -> Result<Vec<Vec<Value>>, Error> {
        match self.0 {}
    }
}

// Never made here; `session` matches on both.
#[allow(dead_code)]
pub enum Started {
    Rows(Vec<Column>, Stream),
    Did(Outcome),
}

impl DuckDb {
    pub fn open(
        _target: &Target,
        _options: &Options,
        _home: Option<&Path>,
    ) -> Result<DuckDb, Error> {
        Err(Error::new(ABSENT))
    }

    pub fn info(&mut self) -> Result<ServerInfo, Error> {
        match self.0 {}
    }

    pub fn ping(&mut self) -> Result<(), Error> {
        match self.0 {}
    }

    pub fn batch(&mut self, _sql: &str) -> Result<(), Error> {
        match self.0 {}
    }

    pub fn transaction(&mut self) -> Option<TransactionState> {
        match self.0 {}
    }

    pub fn canceller(&self) -> Canceller {
        match self.0 {}
    }

    pub fn start(&mut self, _sql: &str) -> Result<Started, Error> {
        match self.0 {}
    }

    pub fn run(&mut self, _sql: &str, _limit: usize) -> Result<Outcome, Error> {
        match self.0 {}
    }

    pub fn introspect(&mut self, _keys: &[String]) -> Result<Catalog, Error> {
        match self.0 {}
    }
}
