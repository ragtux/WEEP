//! The crates.io client: a crate's versions from the sparse index, and name search.
//!
//! Every call blocks; the app runs them off the UI thread (gpui's background executor). Nothing
//! goes out unless the caller passes [`Network::On`], which it does only when the user enabled
//! `weep.cargo.registryLookups` (decision 4 in `docs/rust-tools.md`). With [`Network::Off`] the
//! answers come from WEEP's own cache and cargo's (`$CARGO_HOME/registry/index`), which is no
//! network access at all.
//!
//! Caching: a small in-memory map, then one file per crate under the directory the caller
//! passes (the index file as served, behind one header line with its `ETag`, `Last-Modified`
//! and when it was fetched). An entry younger than the time-to-live is used as is; an older
//! one is revalidated with `If-None-Match`/`If-Modified-Since`, so an unchanged crate costs a
//! `304`. When a request fails, a stale entry or cargo's cache still answers.
//!
//! Name search: the sparse index has none. [`Registry::search`] asks the crates.io web API
//! (`/api/v1/crates?q=`), at most once a second as crates.io's crawler policy asks; the names
//! in cargo's cache ([`crate::index::cargo_cached_names`]) need no network.
//!
//! The User-Agent is `weep/<version>`: no user, host or contact detail.

use crate::index::{cargo_cached, index_path, parse_index, CrateInfo};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Whether a call may use the network. Off unless the user turned lookups on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Network {
    #[default]
    Off,
    On,
}

/// Where an answer came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The index, in this call or within the time-to-live (in memory or on disk).
    Index,
    /// WEEP's cache, older than the time-to-live, because the network was off or failed.
    Stale,
    /// Cargo's own cache.
    Cargo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The network is off and nothing is cached.
    Offline,
    /// The request failed and nothing is cached.
    Request(String),
}

/// A crate's versions, or `None` when the index has no such crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub info: Option<Arc<CrateInfo>>,
    pub origin: Origin,
}

/// A row of a name search.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SearchHit {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub max_version: Option<String>,
    #[serde(default)]
    pub max_stable_version: Option<String>,
    #[serde(default)]
    pub downloads: u64,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// The sparse index, ending in `/`.
    pub index_url: String,
    /// The web API, ending in `/`.
    pub api_url: String,
    /// WEEP's cache directory for index files.
    pub cache_dir: PathBuf,
    /// Cargo's home, for its cache; `None` leaves it out.
    pub cargo_home: Option<PathBuf>,
    /// How long a fetched crate is used without asking again.
    pub ttl: Duration,
    /// For one request, from connecting to the last byte.
    pub timeout: Duration,
    /// The least time between two searches.
    pub search_interval: Duration,
}

impl Config {
    /// crates.io, cached under `cache_dir`, with cargo's cache from [`crate::index::cargo_home`].
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Config {
            index_url: "https://index.crates.io/".into(),
            api_url: "https://crates.io/api/v1/".into(),
            cache_dir: cache_dir.into(),
            cargo_home: crate::index::cargo_home(),
            ttl: Duration::from_secs(30 * 60),
            timeout: Duration::from_secs(10),
            search_interval: Duration::from_secs(1),
        }
    }
}

/// The User-Agent of every request.
pub const USER_AGENT: &str = concat!("weep/", env!("CARGO_PKG_VERSION"));

/// How many crates the memory keeps.
const MEMORY: usize = 256;
/// The largest index file or search answer read.
const MAX_BODY: u64 = 32 << 20;

struct Remembered {
    found: Found,
    /// When the index last confirmed it (`None`: never in this run, or not from the index).
    checked: Option<Instant>,
}

struct Inner {
    config: Config,
    agent: ureq::Agent,
    memory: Mutex<HashMap<String, Remembered>>,
    searches: Mutex<HashMap<String, (Instant, Vec<SearchHit>)>>,
    last_search: Mutex<Option<Instant>>,
}

/// The client. Cheap to clone; share one per app.
#[derive(Clone)]
pub struct Registry {
    inner: Arc<Inner>,
}

/// The header line of a cached index file.
#[derive(Serialize, Deserialize, Default)]
struct Meta {
    etag: Option<String>,
    last_modified: Option<String>,
    /// Seconds since the epoch.
    fetched: u64,
    /// `false` when the index answered that there is no such crate.
    found: bool,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Registry {
    pub fn new(config: Config) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(config.timeout))
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .build()
            .into();
        Registry {
            inner: Arc::new(Inner {
                config,
                agent,
                memory: Mutex::new(HashMap::new()),
                searches: Mutex::new(HashMap::new()),
                last_search: Mutex::new(None),
            }),
        }
    }

    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    /// A crate's versions. A name crates.io cannot have is answered as not found.
    pub fn crate_info(&self, name: &str, network: Network) -> Result<Found, Failure> {
        let Some(path) = index_path(name) else {
            return Ok(Found {
                info: None,
                origin: Origin::Index,
            });
        };
        let key = name.to_ascii_lowercase();
        let ttl = self.inner.config.ttl;
        if let Some(r) = self.inner.memory.lock().unwrap().get(&key) {
            let fresh = r.checked.is_some_and(|t| t.elapsed() < ttl);
            if fresh || network == Network::Off {
                return Ok(r.found.clone());
            }
        }
        let disk = self.read_disk(&path);
        if let Some((meta, info)) = &disk {
            let age = now_secs().saturating_sub(meta.fetched);
            let fresh = age < ttl.as_secs();
            if fresh || network == Network::Off {
                let found = Found {
                    info: info.clone().map(Arc::new),
                    origin: if fresh { Origin::Index } else { Origin::Stale },
                };
                let checked = fresh
                    .then(|| Instant::now().checked_sub(Duration::from_secs(age)))
                    .flatten();
                self.remember(&key, found.clone(), checked);
                return Ok(found);
            }
        }
        if network == Network::Off {
            return self.cargo_answer(name, &key).ok_or(Failure::Offline);
        }
        match self.fetch(&path, disk.as_ref().map(|(m, _)| m)) {
            Ok(Fetched::Body(text, mut meta)) => {
                let info = parse_index(&text);
                meta.found = info.is_some();
                self.write_disk(&path, &meta, &text);
                let found = Found {
                    info: info.map(Arc::new),
                    origin: Origin::Index,
                };
                self.remember(&key, found.clone(), Some(Instant::now()));
                Ok(found)
            }
            Ok(Fetched::NotModified) => {
                let (mut meta, info) = disk.expect("a 304 answers a conditional request");
                meta.fetched = now_secs();
                if let Ok(text) = self.read_disk_body(&path) {
                    self.write_disk(&path, &meta, &text);
                }
                let found = Found {
                    info: info.map(Arc::new),
                    origin: Origin::Index,
                };
                self.remember(&key, found.clone(), Some(Instant::now()));
                Ok(found)
            }
            Ok(Fetched::Missing) => {
                let meta = Meta {
                    fetched: now_secs(),
                    found: false,
                    ..Meta::default()
                };
                self.write_disk(&path, &meta, "");
                let found = Found {
                    info: None,
                    origin: Origin::Index,
                };
                self.remember(&key, found.clone(), Some(Instant::now()));
                Ok(found)
            }
            Err(message) => {
                if let Some((_, info)) = disk {
                    return Ok(Found {
                        info: info.map(Arc::new),
                        origin: Origin::Stale,
                    });
                }
                self.cargo_answer(name, &key)
                    .ok_or(Failure::Request(message))
            }
        }
    }

    fn cargo_answer(&self, name: &str, key: &str) -> Option<Found> {
        let info = cargo_cached(self.inner.config.cargo_home.as_deref()?, name)?;
        let found = Found {
            info: Some(Arc::new(info)),
            origin: Origin::Cargo,
        };
        self.remember(key, found.clone(), None);
        Some(found)
    }

    fn remember(&self, key: &str, found: Found, checked: Option<Instant>) {
        let mut memory = self.inner.memory.lock().unwrap();
        if memory.len() >= MEMORY && !memory.contains_key(key) {
            // Drop the entry checked longest ago (never-checked ones first).
            if let Some(old) = memory
                .iter()
                .min_by_key(|(_, r)| r.checked)
                .map(|(k, _)| k.clone())
            {
                memory.remove(&old);
            }
        }
        memory.insert(key.to_string(), Remembered { found, checked });
    }

    /// Forgets what the memory holds (the disk cache stays).
    pub fn clear_memory(&self) {
        self.inner.memory.lock().unwrap().clear();
        self.inner.searches.lock().unwrap().clear();
    }

    fn disk_path(&self, path: &str) -> PathBuf {
        self.inner.config.cache_dir.join("index").join(path)
    }

    fn read_disk_body(&self, path: &str) -> std::io::Result<String> {
        let text = std::fs::read_to_string(self.disk_path(path))?;
        Ok(text.split_once('\n').map_or("", |(_, b)| b).to_string())
    }

    fn read_disk(&self, path: &str) -> Option<(Meta, Option<CrateInfo>)> {
        let text = std::fs::read_to_string(self.disk_path(path)).ok()?;
        let (head, body) = text.split_once('\n').unwrap_or((&text, ""));
        let meta: Meta = serde_json::from_str(head).ok()?;
        let info = if meta.found {
            Some(parse_index(body)?)
        } else {
            None
        };
        Some((meta, info))
    }

    /// Best effort: a cache that cannot be written only costs a later request.
    fn write_disk(&self, path: &str, meta: &Meta, body: &str) {
        let file = self.disk_path(path);
        let Some(dir) = file.parent() else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let Ok(head) = serde_json::to_string(meta) else {
            return;
        };
        let tmp = file.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&tmp, format!("{head}\n{body}")).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
        let _ = std::fs::remove_file(&tmp);
    }

    fn fetch(&self, path: &str, cached: Option<&Meta>) -> Result<Fetched, String> {
        let url = format!("{}{path}", self.inner.config.index_url);
        let mut req = self.inner.agent.get(&url);
        if let Some(meta) = cached.filter(|m| m.found) {
            if let Some(etag) = &meta.etag {
                req = req.header("If-None-Match", etag);
            } else if let Some(lm) = &meta.last_modified {
                req = req.header("If-Modified-Since", lm);
            }
        }
        let mut res = req.call().map_err(|e| e.to_string())?;
        let status = res.status().as_u16();
        match status {
            200 => {
                let header = |name: &str| {
                    res.headers()
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string)
                };
                let meta = Meta {
                    etag: header("etag"),
                    last_modified: header("last-modified"),
                    fetched: now_secs(),
                    found: true,
                };
                let text = res
                    .body_mut()
                    .with_config()
                    .limit(MAX_BODY)
                    .read_to_string()
                    .map_err(|e| e.to_string())?;
                Ok(Fetched::Body(text, meta))
            }
            304 if cached.is_some_and(|m| m.found) => Ok(Fetched::NotModified),
            // What cargo reads as "no such crate".
            404 | 410 | 451 => Ok(Fetched::Missing),
            s => Err(format!("{url}: HTTP {s}")),
        }
    }

    /// Crate names for a query, as crates.io ranks them, at most `limit`. Answers from memory
    /// when the same query was asked within the time-to-live; otherwise waits until a second
    /// has passed since the previous search.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        network: Network,
    ) -> Result<Vec<SearchHit>, Failure> {
        let query = query.trim();
        let key = format!("{limit}:{}", query.to_ascii_lowercase());
        if let Some((at, hits)) = self.inner.searches.lock().unwrap().get(&key) {
            if network == Network::Off || at.elapsed() < self.inner.config.ttl {
                return Ok(hits.clone());
            }
        }
        if network == Network::Off {
            return Err(Failure::Offline);
        }
        if query.is_empty() {
            return Ok(Vec::new());
        }
        {
            let mut last = self.inner.last_search.lock().unwrap();
            if let Some(t) = *last {
                let wait = self
                    .inner
                    .config
                    .search_interval
                    .saturating_sub(t.elapsed());
                std::thread::sleep(wait);
            }
            *last = Some(Instant::now());
        }
        let url = format!(
            "{}crates?q={}&per_page={}",
            self.inner.config.api_url,
            encode(query),
            limit.clamp(1, 100)
        );
        let mut res = self
            .inner
            .agent
            .get(&url)
            .header("Accept", "application/json")
            .call()
            .map_err(|e| Failure::Request(e.to_string()))?;
        let status = res.status().as_u16();
        if status != 200 {
            return Err(Failure::Request(format!("{url}: HTTP {status}")));
        }
        #[derive(Deserialize)]
        struct Answer {
            crates: Vec<SearchHit>,
        }
        let text = res
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .map_err(|e| Failure::Request(e.to_string()))?;
        let answer: Answer =
            serde_json::from_str(&text).map_err(|e| Failure::Request(e.to_string()))?;
        let mut hits = answer.crates;
        hits.truncate(limit);
        self.inner
            .searches
            .lock()
            .unwrap()
            .insert(key, (Instant::now(), hits.clone()));
        Ok(hits)
    }
}

enum Fetched {
    Body(String, Meta),
    NotModified,
    Missing,
}

/// Percent-encodes a query for a URL.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::tests::{cargo_cache_bytes, SEMVER};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::path::Path;

    /// What the test server answers for a path: status, headers, body.
    type Route = (u16, Vec<(String, String)>, String);
    /// Each request's path and headers (names lowercased).
    type Requests = Arc<Mutex<Vec<(String, HashMap<String, String>)>>>;

    /// A local HTTP server answering from a table, one request per connection, recording
    /// each request's path and headers. Nothing reaches the real network.
    struct Server {
        url: String,
        routes: Arc<Mutex<HashMap<String, Route>>>,
        requests: Requests,
    }

    impl Server {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let routes: Arc<Mutex<HashMap<String, Route>>> = Arc::default();
            let requests: Requests = Arc::default();
            let (r, q) = (routes.clone(), requests.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        continue;
                    }
                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let mut headers = HashMap::new();
                    loop {
                        let mut h = String::new();
                        if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                            break;
                        }
                        if let Some((k, v)) = h.trim().split_once(':') {
                            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                        }
                    }
                    q.lock().unwrap().push((path.clone(), headers.clone()));
                    let (status, extra, body) = r.lock().unwrap().get(&path).cloned().unwrap_or((
                        404,
                        vec![],
                        String::new(),
                    ));
                    let status = match (
                        status,
                        headers.get("if-none-match"),
                        extra.iter().find(|(k, _)| k == "ETag"),
                    ) {
                        (200, Some(sent), Some((_, etag))) if sent == etag => 304,
                        _ => status,
                    };
                    let body = if status == 304 { String::new() } else { body };
                    let mut out = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                        body.len()
                    );
                    for (k, v) in &extra {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    out.push_str("\r\n");
                    out.push_str(&body);
                    let _ = stream.write_all(out.as_bytes());
                }
            });
            Server {
                url,
                routes,
                requests,
            }
        }

        fn route(&self, path: &str, status: u16, headers: &[(&str, &str)], body: &str) {
            let headers = headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            self.routes
                .lock()
                .unwrap()
                .insert(path.into(), (status, headers, body.into()));
        }

        fn paths(&self) -> Vec<String> {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .map(|r| r.0.clone())
                .collect()
        }
    }

    fn registry(server: &Server, cache: &Path, cargo_home: Option<PathBuf>) -> Registry {
        Registry::new(Config {
            index_url: server.url.clone(),
            api_url: format!("{}api/v1/", server.url),
            cache_dir: cache.to_path_buf(),
            cargo_home,
            ttl: Duration::from_secs(3600),
            timeout: Duration::from_secs(5),
            search_interval: Duration::from_millis(200),
        })
    }

    #[test]
    fn off_means_no_request() {
        let server = Server::start();
        server.route("/se/mv/semver", 200, &[], SEMVER);
        let cache = tempfile::tempdir().unwrap();
        let reg = registry(&server, cache.path(), None);
        assert_eq!(
            reg.crate_info("semver", Network::Off),
            Err(Failure::Offline)
        );
        assert_eq!(reg.search("serde", 5, Network::Off), Err(Failure::Offline));
        assert!(server.paths().is_empty());
    }

    #[test]
    fn fetch_cache_and_revalidate() {
        let server = Server::start();
        server.route("/se/mv/semver", 200, &[("ETag", "\"v1\"")], SEMVER);
        let cache = tempfile::tempdir().unwrap();
        let reg = registry(&server, cache.path(), None);

        let found = reg.crate_info("semver", Network::On).unwrap();
        assert_eq!(found.origin, Origin::Index);
        assert_eq!(found.info.unwrap().releases.len(), 5);
        let (_, headers) = server.requests.lock().unwrap()[0].clone();
        assert_eq!(headers["user-agent"], USER_AGENT);
        assert!(USER_AGENT.starts_with("weep/"));

        // Within the time-to-live: memory, then disk, without a request.
        reg.crate_info("SEMVER", Network::On).unwrap();
        let again = registry(&server, cache.path(), None);
        assert_eq!(
            again.crate_info("semver", Network::On).unwrap().origin,
            Origin::Index
        );
        assert_eq!(server.paths().len(), 1);

        // Off answers from disk whatever its age.
        let off = registry(&server, cache.path(), None);
        assert!(off
            .crate_info("semver", Network::Off)
            .unwrap()
            .info
            .is_some());

        // Past the time-to-live: a conditional request, answered 304.
        let mut config = reg.config().clone();
        config.ttl = Duration::ZERO;
        let stale = Registry::new(config);
        let found = stale.crate_info("semver", Network::On).unwrap();
        assert_eq!(found.origin, Origin::Index);
        assert_eq!(found.info.unwrap().releases.len(), 5);
        let requests = server.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].1["if-none-match"], "\"v1\"");

        // A changed file comes back whole and replaces the cache.
        let one_line = SEMVER.lines().last().unwrap();
        server.route("/se/mv/semver", 200, &[("ETag", "\"v2\"")], one_line);
        stale.clear_memory();
        let found = stale.crate_info("semver", Network::On).unwrap();
        assert_eq!(found.info.unwrap().releases.len(), 1);
        let off = registry(&server, cache.path(), None);
        let found = off.crate_info("semver", Network::Off).unwrap();
        assert_eq!(found.info.unwrap().releases.len(), 1);
    }

    #[test]
    fn missing_crates_and_failures() {
        let server = Server::start();
        server.route("/3/x/xyz", 500, &[], "");
        let cache = tempfile::tempdir().unwrap();
        let reg = registry(&server, cache.path(), None);
        // 404: no such crate, remembered on disk.
        let found = reg.crate_info("nonexistent-crate", Network::On).unwrap();
        assert_eq!(found.info, None);
        let off = registry(&server, cache.path(), None);
        assert_eq!(
            off.crate_info("nonexistent-crate", Network::Off)
                .unwrap()
                .info,
            None
        );
        // A server error with nothing cached is a failure.
        assert!(matches!(
            reg.crate_info("xyz", Network::On),
            Err(Failure::Request(_))
        ));
        // An impossible name never reaches the server.
        let n = server.paths().len();
        assert_eq!(reg.crate_info("../etc", Network::On).unwrap().info, None);
        assert_eq!(server.paths().len(), n);
        assert_eq!(server.paths(), ["/no/ne/nonexistent-crate", "/3/x/xyz"]);
    }

    #[test]
    fn unreachable_server_falls_back() {
        // A port nothing listens on.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let cache = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let dir = home
            .path()
            .join("registry/index/index.crates.io-1949cf8c6b5b557f/.cache/se/mv");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("semver"), cargo_cache_bytes(SEMVER)).unwrap();
        let reg = Registry::new(Config {
            index_url: format!("http://127.0.0.1:{port}/"),
            api_url: format!("http://127.0.0.1:{port}/api/v1/"),
            cache_dir: cache.path().into(),
            cargo_home: Some(home.path().into()),
            ttl: Duration::from_secs(60),
            timeout: Duration::from_secs(2),
            search_interval: Duration::ZERO,
        });
        // Cargo's cache answers with the network off and when the request fails.
        let off = reg.crate_info("semver", Network::Off).unwrap();
        assert_eq!(off.origin, Origin::Cargo);
        reg.clear_memory();
        let on = reg.crate_info("semver", Network::On).unwrap();
        assert_eq!(on.origin, Origin::Cargo);
        assert!(matches!(
            reg.crate_info("serde", Network::On),
            Err(Failure::Request(_))
        ));
    }

    #[test]
    fn search_names() {
        let server = Server::start();
        let body = r#"{"crates":[{"name":"serde","description":"A serialization framework","max_version":"1.0.229","max_stable_version":"1.0.229","downloads":9,"exact_match":true},{"name":"serde_json","description":null,"max_version":"1.0.1"}],"meta":{"total":2}}"#;
        server.route("/api/v1/crates?q=serde%20js&per_page=10", 200, &[], body);
        let cache = tempfile::tempdir().unwrap();
        let reg = registry(&server, cache.path(), None);
        let start = Instant::now();
        let hits = reg.search("serde js", 10, Network::On).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].name, "serde");
        assert_eq!(
            hits[0].description.as_deref(),
            Some("A serialization framework")
        );
        assert_eq!(hits[1].description, None);
        // The same query again comes from memory, even with the network off.
        assert_eq!(reg.search("Serde js", 10, Network::Off).unwrap(), hits);
        // A second query waits out the interval.
        assert!(matches!(
            reg.search("tokio", 10, Network::On),
            Err(Failure::Request(_))
        ));
        assert!(start.elapsed() >= Duration::from_millis(200));
        assert_eq!(server.paths().len(), 2);
        assert_eq!(
            server.requests.lock().unwrap()[0].1["user-agent"],
            USER_AGENT
        );
    }

    #[test]
    fn a_survey_sends_nothing_with_lookups_off() {
        use crate::survey::{lookup_with, survey};
        let server = Server::start();
        server.route("/se/mv/semver", 200, &[], SEMVER);
        let cache = tempfile::tempdir().unwrap();
        let reg = registry(&server, cache.path(), None);
        let text = "[dependencies]\nsemver = \"0.9\"\nother = \"1\"\n";
        let off = survey(text, None, lookup_with(&reg, Network::Off));
        assert!(off.hints.is_empty() && off.findings.is_empty());
        assert!(server.paths().is_empty());
        let on = survey(text, None, lookup_with(&reg, Network::On));
        assert_eq!(on.hints[0].label, "0.9.0, latest: 1.0.28");
        assert_eq!(server.paths(), ["/se/mv/semver", "/ot/he/other"]);
        // Once fetched, the same survey with lookups off answers from WEEP's cache.
        let again = registry(&server, cache.path(), None);
        let off = survey(text, None, lookup_with(&again, Network::Off));
        assert_eq!(off.hints, on.hints);
        assert_eq!(server.paths().len(), 2);
    }

    #[test]
    fn percent_encoding() {
        assert_eq!(encode("serde json"), "serde%20json");
        assert_eq!(encode("a&b=c/é"), "a%26b%3Dc%2F%C3%A9");
    }
}
