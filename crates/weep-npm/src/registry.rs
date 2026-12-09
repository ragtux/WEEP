//! The npm registry's client: a package's versions and distribution tags
//! from its abbreviated metadata, and name search.
//!
//! Every call blocks; the app runs them off the UI thread. **Nothing goes
//! out unless the caller passes [`Network::On`]**, which it does only
//! while the user turned `weep.npm.registryLookups` on (the owner's
//! decision 6 of the WebStorm probe; `weep.cargo.registryLookups` is the
//! pattern). With [`Network::Off`] the answers come from WEEP's own cache
//! of earlier lookups and from npm's (`_cacache` under `npm_config_cache`
//! or `~/.npm`), which is read and never written.
//!
//! What goes out, when it does: `GET <registry>/<name>` with `Accept:
//! application/vnd.npm.install-v1+json` (the abbreviated document npm's
//! own installs ask for), and for a name being typed `GET
//! <registry>/-/v1/search?text=<typed>&size=<n>`. The User-Agent is
//! `weep/<version>`: no user, host or contact detail. No token is ever
//! sent, and only the public registry is asked: a package whose scope a
//! `.npmrc` gives another registry, or any package once a `.npmrc` names
//! another default registry, is not looked up at all ([`Npmrc`]).
//!
//! Caching: a small in-memory map, then one file per package under the
//! folder the caller passes: a header line (`ETag`, `Last-Modified`, when
//! it was fetched) and only what WEEP reads of the document (the tags,
//! each version and whether it is deprecated), so a package of a thousand
//! versions costs kilobytes. An entry younger than the time-to-live is
//! used as it is; an older one is revalidated, so an unchanged package
//! costs a `304`. When a request fails, a stale entry or npm's cache
//! still answers.

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use weep_crates::{Failure, Network};
use weep_toolchain::node::range::Version;

/// The public registry.
pub const PUBLIC: &str = "https://registry.npmjs.org/";

/// One published version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub deprecated: bool,
}

/// What the registry says of a package.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    /// The distribution tags (`latest`, `next`), in the document's order.
    pub tags: Vec<(String, Version)>,
    /// Every version, ascending.
    pub releases: Vec<Release>,
}

impl Package {
    /// Reads a registry document, abbreviated or whole. `None` for what
    /// is no package document.
    pub fn parse(text: &str) -> Option<Package> {
        let json: Value = serde_json::from_str(text).ok()?;
        let versions = json.get("versions")?.as_object()?;
        let mut releases: Vec<Release> = versions
            .iter()
            .filter_map(|(v, meta)| {
                Some(Release {
                    version: Version::parse(v)?,
                    // A reason, or `true`; an empty reason is none.
                    deprecated: match meta.get("deprecated") {
                        Some(Value::String(s)) => !s.is_empty(),
                        Some(Value::Bool(b)) => *b,
                        _ => false,
                    },
                })
            })
            .collect();
        releases.sort_by(|a, b| a.version.cmp(&b.version));
        let tags = json
            .get("dist-tags")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(tag, v)| Some((tag.clone(), Version::parse(v.as_str()?)?)))
            .collect();
        Some(Package {
            name: json
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            tags,
            releases,
        })
    }

    /// What WEEP keeps of it, as a document [`Package::parse`] reads.
    fn to_text(&self) -> String {
        let versions: serde_json::Map<String, Value> = self
            .releases
            .iter()
            .map(|r| {
                let meta = if r.deprecated {
                    serde_json::json!({"deprecated": true})
                } else {
                    serde_json::json!({})
                };
                (r.version.to_string(), meta)
            })
            .collect();
        let tags: serde_json::Map<String, Value> = self
            .tags
            .iter()
            .map(|(t, v)| (t.clone(), Value::String(v.to_string())))
            .collect();
        serde_json::json!({"name": self.name, "dist-tags": tags, "versions": versions}).to_string()
    }

    pub fn tag(&self, tag: &str) -> Option<&Version> {
        self.tags.iter().find(|(t, _)| t == tag).map(|(_, v)| v)
    }

    /// The version `latest` names, else the highest that is no
    /// pre-release, else the highest.
    pub fn latest(&self) -> Option<&Version> {
        self.tag("latest")
            .or_else(|| {
                self.releases
                    .iter()
                    .rev()
                    .map(|r| &r.version)
                    .find(|v| !v.is_prerelease())
            })
            .or_else(|| self.releases.last().map(|r| &r.version))
    }

    pub fn has(&self, version: &Version) -> bool {
        self.releases.iter().any(|r| &r.version == version)
    }

    pub fn is_deprecated(&self, version: &Version) -> bool {
        self.releases
            .iter()
            .any(|r| &r.version == version && r.deprecated)
    }

    /// The versions that are not deprecated, ascending.
    pub fn live(&self) -> impl DoubleEndedIterator<Item = &Version> {
        self.releases
            .iter()
            .filter(|r| !r.deprecated)
            .map(|r| &r.version)
    }
}

/// Where an answer came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The registry, in this call or within the time-to-live.
    Registry,
    /// WEEP's cache, older than the time-to-live.
    Stale,
    /// npm's own cache.
    Npm,
}

/// A package, or `None` when the registry has no such package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub package: Option<Arc<Package>>,
    pub origin: Origin,
}

/// A row of a name search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub name: String,
    pub description: Option<String>,
    pub version: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// The registry, ending in `/`.
    pub url: String,
    /// WEEP's cache folder for package documents.
    pub cache_dir: PathBuf,
    /// npm's cache folder (the one that holds `_cacache`); `None` leaves
    /// it out.
    pub npm_cache: Option<PathBuf>,
    /// How long a fetched package is used without asking again.
    pub ttl: Duration,
    /// For one request, from connecting to the last byte.
    pub timeout: Duration,
    /// The least time between two searches.
    pub search_interval: Duration,
}

impl Config {
    /// The public registry, cached under `cache_dir`, with npm's own
    /// cache where npm keeps it.
    pub fn new(cache_dir: impl Into<PathBuf>) -> Config {
        Config {
            url: PUBLIC.into(),
            cache_dir: cache_dir.into(),
            npm_cache: npm_cache_dir(),
            ttl: Duration::from_secs(30 * 60),
            timeout: Duration::from_secs(10),
            search_interval: Duration::from_secs(1),
        }
    }
}

/// Where npm keeps its cache: `npm_config_cache`, else `~/.npm`
/// (`%LOCALAPPDATA%\npm-cache` on Windows).
pub fn npm_cache_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(dir) = var("npm_config_cache").or_else(|| var("NPM_CONFIG_CACHE")) {
        return Some(PathBuf::from(dir));
    }
    if cfg!(windows) {
        return var("LOCALAPPDATA").map(|d| PathBuf::from(d).join("npm-cache"));
    }
    var("HOME").map(|h| PathBuf::from(h).join(".npm"))
}

/// The User-Agent of every request.
pub const USER_AGENT: &str = concat!("weep/", env!("CARGO_PKG_VERSION"));

/// How many packages the memory keeps.
const MEMORY: usize = 256;
/// The largest document read (a package of many versions is megabytes).
const MAX_BODY: u64 = 64 << 20;

struct Remembered {
    found: Found,
    checked: Option<Instant>,
}

struct Inner {
    config: Config,
    agent: ureq::Agent,
    memory: Mutex<HashMap<String, Remembered>>,
    searches: Mutex<HashMap<String, (Instant, Vec<Hit>)>>,
    last_search: Mutex<Option<Instant>>,
}

/// The client. Cheap to clone; share one per app.
#[derive(Clone)]
pub struct Registry {
    inner: Arc<Inner>,
}

/// The header line of a cached package.
#[derive(Serialize, Deserialize, Default)]
struct Meta {
    etag: Option<String>,
    last_modified: Option<String>,
    /// Seconds since the epoch.
    fetched: u64,
    /// `false` when the registry answered that there is no such package.
    found: bool,
}

enum Fetched {
    Body(String, Meta),
    NotModified,
    Missing,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A package's name as the registry's path has it: a scope's slash
/// escaped.
pub fn url_name(name: &str) -> String {
    name.replace('/', "%2f")
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Registry {
    pub fn new(config: Config) -> Registry {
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

    /// A package's versions and tags. A name the registry cannot have is
    /// answered as not found, without a request.
    pub fn package(&self, name: &str, network: Network) -> Result<Found, Failure> {
        if !crate::spec::valid_name(name) {
            return Ok(Found {
                package: None,
                origin: Origin::Registry,
            });
        }
        let ttl = self.inner.config.ttl;
        if let Some(r) = self.inner.memory.lock().unwrap().get(name) {
            let fresh = r.checked.is_some_and(|t| t.elapsed() < ttl);
            if fresh || network == Network::Off {
                return Ok(r.found.clone());
            }
        }
        let disk = self.read_disk(name);
        if let Some((meta, package)) = &disk {
            let age = now_secs().saturating_sub(meta.fetched);
            let fresh = age < ttl.as_secs();
            if fresh || network == Network::Off {
                let found = Found {
                    package: package.clone().map(Arc::new),
                    origin: if fresh {
                        Origin::Registry
                    } else {
                        Origin::Stale
                    },
                };
                let checked = fresh
                    .then(|| Instant::now().checked_sub(Duration::from_secs(age)))
                    .flatten();
                self.remember(name, found.clone(), checked);
                return Ok(found);
            }
        }
        if network == Network::Off {
            return self.npm_answer(name).ok_or(Failure::Offline);
        }
        match self.fetch(name, disk.as_ref().map(|(m, _)| m)) {
            Ok(Fetched::Body(text, mut meta)) => {
                let package = Package::parse(&text);
                meta.found = package.is_some();
                let kept = package.as_ref().map(Package::to_text).unwrap_or_default();
                self.write_disk(name, &meta, &kept);
                let found = Found {
                    package: package.map(Arc::new),
                    origin: Origin::Registry,
                };
                self.remember(name, found.clone(), Some(Instant::now()));
                Ok(found)
            }
            Ok(Fetched::NotModified) => {
                let (mut meta, package) = disk.expect("a 304 answers a conditional request");
                meta.fetched = now_secs();
                let kept = package.as_ref().map(Package::to_text).unwrap_or_default();
                self.write_disk(name, &meta, &kept);
                let found = Found {
                    package: package.map(Arc::new),
                    origin: Origin::Registry,
                };
                self.remember(name, found.clone(), Some(Instant::now()));
                Ok(found)
            }
            Ok(Fetched::Missing) => {
                let meta = Meta {
                    fetched: now_secs(),
                    found: false,
                    ..Meta::default()
                };
                self.write_disk(name, &meta, "");
                let found = Found {
                    package: None,
                    origin: Origin::Registry,
                };
                self.remember(name, found.clone(), Some(Instant::now()));
                Ok(found)
            }
            Err(message) => {
                if let Some((_, package)) = disk {
                    return Ok(Found {
                        package: package.map(Arc::new),
                        origin: Origin::Stale,
                    });
                }
                self.npm_answer(name).ok_or(Failure::Request(message))
            }
        }
    }

    /// What npm's own cache has of the package.
    fn npm_answer(&self, name: &str) -> Option<Found> {
        let cache = self.inner.config.npm_cache.as_deref()?;
        let package = npm_cached(cache, &self.inner.config.url, name)?;
        let found = Found {
            package: Some(Arc::new(package)),
            origin: Origin::Npm,
        };
        self.remember(name, found.clone(), None);
        Some(found)
    }

    fn remember(&self, key: &str, found: Found, checked: Option<Instant>) {
        let mut memory = self.inner.memory.lock().unwrap();
        if memory.len() >= MEMORY && !memory.contains_key(key) {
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

    fn disk_path(&self, name: &str) -> PathBuf {
        let file = format!("{}.json", name.replace('/', "__"));
        self.inner.config.cache_dir.join("packages").join(file)
    }

    fn read_disk(&self, name: &str) -> Option<(Meta, Option<Package>)> {
        let text = std::fs::read_to_string(self.disk_path(name)).ok()?;
        let (head, body) = text.split_once('\n').unwrap_or((&text, ""));
        let meta: Meta = serde_json::from_str(head).ok()?;
        let package = if meta.found {
            Some(Package::parse(body)?)
        } else {
            None
        };
        Some((meta, package))
    }

    /// Best effort: a cache that cannot be written only costs a later
    /// request.
    fn write_disk(&self, name: &str, meta: &Meta, body: &str) {
        let file = self.disk_path(name);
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

    fn fetch(&self, name: &str, cached: Option<&Meta>) -> Result<Fetched, String> {
        let url = format!("{}{}", self.inner.config.url, url_name(name));
        let mut req = self.inner.agent.get(&url).header(
            "Accept",
            "application/vnd.npm.install-v1+json; q=1.0, application/json; q=0.8",
        );
        if let Some(meta) = cached.filter(|m| m.found) {
            if let Some(etag) = &meta.etag {
                req = req.header("If-None-Match", etag);
            } else if let Some(lm) = &meta.last_modified {
                req = req.header("If-Modified-Since", lm);
            }
        }
        let mut res = req.call().map_err(|e| e.to_string())?;
        match res.status().as_u16() {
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
            404 | 410 | 451 => Ok(Fetched::Missing),
            s => Err(format!("{url}: HTTP {s}")),
        }
    }

    /// Package names for what is typed, as the registry ranks them, at
    /// most `limit`. Answers from memory when the same was asked within
    /// the time-to-live; otherwise waits until the interval has passed
    /// since the previous search.
    pub fn search(&self, query: &str, limit: usize, network: Network) -> Result<Vec<Hit>, Failure> {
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
            "{}-/v1/search?text={}&size={}",
            self.inner.config.url,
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
        if res.status().as_u16() != 200 {
            return Err(Failure::Request(format!("{url}: HTTP {}", res.status())));
        }
        let text = res
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .map_err(|e| Failure::Request(e.to_string()))?;
        let json: Value =
            serde_json::from_str(&text).map_err(|e| Failure::Request(e.to_string()))?;
        let hits: Vec<Hit> = json
            .get("objects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|o| {
                let p = o.get("package")?;
                let word = |key: &str| p.get(key).and_then(Value::as_str).map(str::to_string);
                Some(Hit {
                    name: word("name")?,
                    description: word("description").filter(|d| !d.is_empty()),
                    version: word("version"),
                })
            })
            .collect();
        self.inner
            .searches
            .lock()
            .unwrap()
            .insert(key, (Instant::now(), hits.clone()));
        Ok(hits)
    }
}

/// A package's document in npm's own cache (`<cache>/_cacache`, cacache's
/// layout): the entry of the request's key in `index-v5`, in the file
/// named by the key's SHA-256, each line a hash, a tab and the entry's
/// JSON; the last one with content names it by its `integrity`, and the
/// content is under `content-v2/<algorithm>/` by that hash in hex. Read
/// only; `None` for whatever is not there or not as expected.
pub fn npm_cached(cache: &Path, registry: &str, name: &str) -> Option<Package> {
    let root = cache.join("_cacache");
    let key = format!(
        "make-fetch-happen:request-cache:{registry}{}",
        url_name(name)
    );
    let hash = hex(&Sha256::digest(key.as_bytes()));
    let bucket = root
        .join("index-v5")
        .join(&hash[..2])
        .join(&hash[2..4])
        .join(&hash[4..]);
    let index = std::fs::read_to_string(bucket).ok()?;
    let integrity = index
        .lines()
        .rev()
        .filter_map(|line| line.split_once('\t'))
        .filter_map(|(_, json)| serde_json::from_str::<Value>(json).ok())
        .filter(|entry| entry.get("key").and_then(Value::as_str) == Some(key.as_str()))
        .find_map(|entry| entry.get("integrity")?.as_str().map(str::to_string))?;
    // `sha512-<base64>`; several may be listed, the first is used.
    let (algorithm, digest) = integrity.split_whitespace().next()?.split_once('-')?;
    if !algorithm.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let digest = base64::engine::general_purpose::STANDARD
        .decode(digest)
        .ok()?;
    let digest = hex(&digest);
    if digest.len() < 5 {
        return None;
    }
    let content = root
        .join("content-v2")
        .join(algorithm)
        .join(&digest[..2])
        .join(&digest[2..4])
        .join(&digest[4..]);
    if std::fs::metadata(&content).ok()?.len() > MAX_BODY {
        return None;
    }
    let mut package = Package::parse(&std::fs::read_to_string(content).ok()?)?;
    if package.name.is_empty() {
        package.name = name.to_string();
    }
    Some(package)
}

/// The folder Node.js is installed in (`bin/node`'s parent's parent; on
/// Windows `node.exe`'s own folder), npm's default prefix.
fn node_prefix(path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let node = weep_toolchain::find_on("node", path)?;
    let real = std::fs::canonicalize(&node).unwrap_or(node);
    let bin = real.parent()?;
    if cfg!(windows) {
        Some(bin.to_path_buf())
    } else {
        bin.parent().map(Path::to_path_buf)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the package managers' settings say about registries: whether the
/// default one is another than the public, and the scopes that have their
/// own; and the workspace's own packages. WEEP asks the public registry
/// alone and sends no token, so what these cover is not looked up.
///
/// Read from npm's environment (`npm_config_registry`), every `.npmrc`
/// (the package's folders up, the user's, the global `$PREFIX/etc/npmrc`),
/// Yarn's `.yarnrc.yml` (`npmRegistryServer`, `npmScopes`) and `.yarnrc`
/// (`registry`), and Bun's `bunfig.toml` (`[install]`'s `registry`,
/// `[install.scopes]`), in the package's folders up and the home folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Npmrc {
    /// The default registry: the first another than the public any source
    /// sets (none of them is asked), else the nearest one set.
    pub registry: Option<String>,
    /// The scopes with a registry of their own (`@scope`).
    pub scopes: Vec<String>,
    /// The workspace's own packages: its members and what `node_modules`
    /// links to outside any `node_modules` (a private name the public
    /// registry may know nothing of, or someone else's).
    pub own: Vec<String>,
}

fn is_public(registry: &str) -> bool {
    registry.trim_end_matches('/') == PUBLIC.trim_end_matches('/')
}

/// The value of a `key = value` or `key: value` line, its quotes taken off.
fn unquoted(value: &str) -> String {
    value.trim().trim_matches(['"', '\'']).trim().to_string()
}

impl Npmrc {
    pub fn parse(text: &str) -> Npmrc {
        let mut out = Npmrc::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with(['#', ';']) {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim().trim_matches(['"', '\'']));
            if key == "registry" {
                out.registry = Some(value.to_string());
            } else if let Some(scope) = key.strip_suffix(":registry") {
                if scope.starts_with('@') {
                    out.scopes.push(scope.to_string());
                }
            }
        }
        out
    }

    /// Yarn 2's `.yarnrc.yml`: `npmRegistryServer` and the scopes under
    /// `npmScopes` (any scope listed there, its server set or not).
    pub fn parse_yarnrc_yml(text: &str) -> Npmrc {
        let mut out = Npmrc::default();
        let mut in_scopes = false;
        let mut child_indent = None;
        for line in text.lines() {
            let body = line.trim_start();
            if body.is_empty() || body.starts_with('#') {
                continue;
            }
            let indent = line.len() - body.len();
            if indent == 0 {
                in_scopes = body.trim_end() == "npmScopes:";
                child_indent = None;
                if let Some(value) = body.strip_prefix("npmRegistryServer:") {
                    out.registry = Some(unquoted(value));
                }
                continue;
            }
            if !in_scopes || *child_indent.get_or_insert(indent) != indent {
                continue;
            }
            if let Some((key, _)) = body.split_once(':') {
                let scope = unquoted(key);
                out.scopes
                    .push(format!("@{}", scope.trim_start_matches('@')));
            }
        }
        out
    }

    /// Yarn 1's `.yarnrc`: `registry "<url>"` and `"@scope:registry" "<url>"`.
    pub fn parse_yarnrc(text: &str) -> Npmrc {
        let mut out = Npmrc::default();
        for line in text.lines().map(str::trim) {
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once(char::is_whitespace) else {
                continue;
            };
            let key = unquoted(key);
            if key == "registry" {
                out.registry = Some(unquoted(value));
            } else if let Some(scope) = key.strip_suffix(":registry") {
                if scope.starts_with('@') {
                    out.scopes.push(scope.to_string());
                }
            }
        }
        out
    }

    /// Bun's `bunfig.toml`: `[install]`'s `registry` (a string, or a table
    /// with `url`) and the keys of `[install.scopes]`.
    pub fn parse_bunfig(text: &str) -> Npmrc {
        let mut out = Npmrc::default();
        let mut section = String::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                section = line.trim_matches(['[', ']']).trim().to_string();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = unquoted(key);
            match section.as_str() {
                "install" if key == "registry" => {
                    let value = value.trim();
                    out.registry = Some(match value.strip_prefix('{') {
                        // `{ url = "...", token = ... }`
                        Some(table) => table
                            .split(',')
                            .filter_map(|kv| kv.split_once('='))
                            .find(|(k, _)| k.trim() == "url")
                            .map(|(_, v)| unquoted(v.trim_end_matches('}')))
                            .unwrap_or_else(|| "a registry of its own".into()),
                        None => unquoted(value),
                    });
                }
                "install.scopes" => {
                    out.scopes.push(format!("@{}", key.trim_start_matches('@')));
                }
                _ => {}
            }
        }
        out
    }

    /// Lays `one` (a source further away) under what was read so far.
    fn add(&mut self, one: Npmrc) {
        let keep = self.registry.as_deref().is_some_and(|r| !is_public(r));
        if let Some(registry) = one.registry {
            if self.registry.is_none() || (!keep && !is_public(&registry)) {
                self.registry = Some(registry);
            }
        }
        self.scopes.extend(one.scopes);
        self.own.extend(one.own);
    }

    /// What applies to the package in `dir` of the workspace on `top`.
    pub fn read(dir: &Path, top: &Path) -> Npmrc {
        Npmrc::read_with(dir, top, &|k| std::env::var_os(k), weep_toolchain::home())
    }

    /// [`Npmrc::read`] with the environment's variables from `var` and the
    /// home folder `home`.
    pub fn read_with(
        dir: &Path,
        top: &Path,
        var: &dyn Fn(&str) -> Option<std::ffi::OsString>,
        home: Option<PathBuf>,
    ) -> Npmrc {
        let text = |k: &str| {
            var(k)
                .map(|v| v.to_string_lossy().trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let mut out = Npmrc {
            registry: text("npm_config_registry").or_else(|| text("NPM_CONFIG_REGISTRY")),
            ..Npmrc::default()
        };
        let user = var("npm_config_userconfig")
            .or_else(|| var("NPM_CONFIG_USERCONFIG"))
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".npmrc")));
        let prefix = var("npm_config_prefix")
            .or_else(|| var("NPM_CONFIG_PREFIX"))
            .map(PathBuf::from)
            .or_else(|| node_prefix(var("PATH").as_deref()));
        let global = var("npm_config_globalconfig")
            .or_else(|| var("NPM_CONFIG_GLOBALCONFIG"))
            .map(PathBuf::from)
            .or_else(|| prefix.map(|p| p.join("etc").join("npmrc")));
        let read = |file: PathBuf| std::fs::read_to_string(file).ok();
        let folders: Vec<&Path> = dir.ancestors().chain(home.as_deref()).collect();
        let npmrcs = dir
            .ancestors()
            .map(|d| d.join(".npmrc"))
            .chain(user)
            .chain(global);
        for text in npmrcs.filter_map(read) {
            out.add(Npmrc::parse(&text));
        }
        for folder in folders {
            if let Some(text) = read(folder.join(".yarnrc.yml")) {
                out.add(Npmrc::parse_yarnrc_yml(&text));
            }
            if let Some(text) = read(folder.join(".yarnrc")) {
                out.add(Npmrc::parse_yarnrc(&text));
            }
            for name in ["bunfig.toml", ".bunfig.toml"] {
                if let Some(text) = read(folder.join(name)) {
                    out.add(Npmrc::parse_bunfig(&text));
                }
            }
        }
        out.own = crate::installed::own_packages(dir, top);
        out
    }

    /// Whether the public registry may be asked about `name`.
    pub fn public(&self, name: &str) -> bool {
        let default_is_public = self.registry.as_deref().is_none_or(is_public);
        let scope = name
            .split_once('/')
            .map(|(s, _)| s)
            .filter(|s| s.starts_with('@'));
        default_is_public
            && scope.is_none_or(|s| !self.scopes.iter().any(|x| x == s))
            && !self.own.iter().any(|own| own == name)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// The abbreviated document the registry sends for a package.
    pub const LEFT_PAD: &str = r#"{"name": "left-pad", "modified": "2026-01-01T00:00:00.000Z",
        "dist-tags": {"latest": "1.3.0", "next": "2.0.0-beta.1"},
        "versions": {
            "0.0.3": {"name": "left-pad", "version": "0.0.3", "dist": {}},
            "1.0.0": {"name": "left-pad", "version": "1.0.0", "deprecated": "use String.prototype.padStart()"},
            "1.1.3": {"name": "left-pad", "version": "1.1.3"},
            "1.3.0": {"name": "left-pad", "version": "1.3.0"},
            "2.0.0-beta.1": {"name": "left-pad", "version": "2.0.0-beta.1"},
            "1.2.0": {"name": "left-pad", "version": "1.2.0", "deprecated": ""}
        }}"#;

    type Route = (u16, Vec<(String, String)>, String);
    type Requests = Arc<Mutex<Vec<(String, HashMap<String, String>)>>>;

    /// A local HTTP server answering from a table, one request per
    /// connection, recording each request's path and headers. Nothing
    /// reaches the real network.
    pub struct Server {
        pub url: String,
        routes: Arc<Mutex<HashMap<String, Route>>>,
        pub requests: Requests,
    }

    impl Server {
        pub fn start() -> Server {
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

        pub fn route(&self, path: &str, status: u16, headers: &[(&str, &str)], body: &str) {
            let headers = headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            self.routes
                .lock()
                .unwrap()
                .insert(path.to_string(), (status, headers, body.to_string()));
        }

        pub fn count(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
    }

    pub fn config(url: &str, cache: &Path, npm: Option<&Path>) -> Config {
        Config {
            url: url.to_string(),
            cache_dir: cache.to_path_buf(),
            npm_cache: npm.map(Path::to_path_buf),
            ttl: Duration::from_secs(60),
            timeout: Duration::from_secs(2),
            search_interval: Duration::ZERO,
        }
    }

    /// An entry in a cache folder laid out as npm's (`cacache`): the
    /// index line under the key's SHA-256, the content under its
    /// integrity's hex.
    pub fn write_npm_cache(cache: &Path, registry: &str, name: &str, body: &str) {
        use sha2::Sha512;
        let key = format!(
            "make-fetch-happen:request-cache:{registry}{}",
            url_name(name)
        );
        let digest = Sha512::digest(body.as_bytes());
        let integrity = format!(
            "sha512-{}",
            base64::engine::general_purpose::STANDARD.encode(digest)
        );
        let digest = hex(&digest);
        let content = cache
            .join("_cacache/content-v2/sha512")
            .join(&digest[..2])
            .join(&digest[2..4]);
        std::fs::create_dir_all(&content).unwrap();
        std::fs::write(content.join(&digest[4..]), body).unwrap();
        let hash = hex(&Sha256::digest(key.as_bytes()));
        let bucket = cache
            .join("_cacache/index-v5")
            .join(&hash[..2])
            .join(&hash[2..4]);
        std::fs::create_dir_all(&bucket).unwrap();
        let entry =
            serde_json::json!({"key": key, "integrity": integrity, "time": 1, "size": body.len()});
        // As cacache writes it: a line break, the entry's own hash, a tab.
        std::fs::write(
            bucket.join(&hash[4..]),
            format!("\n0000\t{{\"key\":\"other\",\"integrity\":null}}\n1111\t{entry}"),
        )
        .unwrap();
    }

    #[test]
    fn a_package_document_is_its_tags_and_versions() {
        let p = Package::parse(LEFT_PAD).unwrap();
        assert_eq!(p.name, "left-pad");
        let versions: Vec<String> = p.releases.iter().map(|r| r.version.to_string()).collect();
        assert_eq!(
            versions,
            ["0.0.3", "1.0.0", "1.1.3", "1.2.0", "1.3.0", "2.0.0-beta.1"]
        );
        assert_eq!(p.latest().unwrap().to_string(), "1.3.0");
        assert_eq!(p.tag("next").unwrap().to_string(), "2.0.0-beta.1");
        assert!(p.is_deprecated(&Version::new(1, 0, 0)));
        // An empty reason is no deprecation.
        assert!(!p.is_deprecated(&Version::new(1, 2, 0)));
        assert_eq!(p.live().count(), 5);
        // What WEEP keeps reads back the same.
        assert_eq!(Package::parse(&p.to_text()).unwrap(), p);
        // Without a `latest`: the highest release.
        let bare = Package::parse(r#"{"versions": {"1.0.0": {}, "2.0.0-rc.1": {}}}"#).unwrap();
        assert_eq!(bare.latest().unwrap().to_string(), "1.0.0");
        assert_eq!(Package::parse(r#"{"error": "not found"}"#), None);
        assert_eq!(Package::parse("not json"), None);
    }

    #[test]
    fn nothing_is_asked_while_the_network_is_off() {
        let server = Server::start();
        server.route("/left-pad", 200, &[], LEFT_PAD);
        let cache = tempfile::tempdir().unwrap();
        let reg = Registry::new(config(&server.url, cache.path(), None));
        assert_eq!(reg.package("left-pad", Network::Off), Err(Failure::Offline));
        assert_eq!(reg.search("left", 5, Network::Off), Err(Failure::Offline));
        assert_eq!(server.count(), 0);
        // On: asked once, with npm's abbreviated form and no detail of
        // the user's; then remembered, in memory and on disk.
        let found = reg.package("left-pad", Network::On).unwrap();
        assert_eq!(found.origin, Origin::Registry);
        assert_eq!(
            found.package.unwrap().latest().unwrap().to_string(),
            "1.3.0"
        );
        let _ = reg.package("left-pad", Network::On).unwrap();
        assert_eq!(server.count(), 1);
        {
            let requests = server.requests.lock().unwrap();
            let headers = &requests[0].1;
            assert!(headers["accept"].starts_with("application/vnd.npm.install-v1+json"));
            assert_eq!(headers["user-agent"], USER_AGENT);
            assert!(!headers.contains_key("authorization"));
            assert!(!headers.contains_key("cookie"));
        }
        let again = Registry::new(config(&server.url, cache.path(), None));
        let found = again.package("left-pad", Network::Off).unwrap();
        assert_eq!(found.origin, Origin::Registry);
        assert!(found.package.is_some());
        assert_eq!(server.count(), 1);
        // The file holds what WEEP reads, not the document.
        let kept = std::fs::read_to_string(cache.path().join("packages/left-pad.json")).unwrap();
        assert!(!kept.contains("padStart") && kept.contains("1.3.0"));
    }

    #[test]
    fn a_scoped_name_a_missing_package_and_a_name_no_registry_has() {
        let server = Server::start();
        server.route(
            "/@scope%2fpkg",
            200,
            &[],
            r#"{"name": "@scope/pkg", "versions": {"1.0.0": {}}}"#,
        );
        let cache = tempfile::tempdir().unwrap();
        let reg = Registry::new(config(&server.url, cache.path(), None));
        let found = reg.package("@scope/pkg", Network::On).unwrap();
        assert_eq!(found.package.unwrap().name, "@scope/pkg");
        assert!(cache.path().join("packages/@scope__pkg.json").is_file());
        // Not there: remembered as missing.
        let gone = reg.package("no-such-package", Network::On).unwrap();
        assert_eq!((gone.package, gone.origin), (None, Origin::Registry));
        let n = server.count();
        let _ = reg.package("no-such-package", Network::On).unwrap();
        assert_eq!(server.count(), n);
        // Not a name at all: no request.
        assert_eq!(
            reg.package("Not A Name", Network::On).unwrap().package,
            None
        );
        assert_eq!(
            reg.package("../etc/passwd", Network::On).unwrap().package,
            None
        );
        assert_eq!(server.count(), n);
    }

    #[test]
    fn an_old_entry_is_revalidated_and_a_failure_falls_back() {
        let server = Server::start();
        server.route("/left-pad", 200, &[("ETag", "\"v1\"")], LEFT_PAD);
        let cache = tempfile::tempdir().unwrap();
        let mut cfg = config(&server.url, cache.path(), None);
        cfg.ttl = Duration::ZERO;
        let reg = Registry::new(cfg.clone());
        reg.package("left-pad", Network::On).unwrap();
        reg.package("left-pad", Network::On).unwrap();
        {
            let requests = server.requests.lock().unwrap();
            assert_eq!(requests.len(), 2);
            assert_eq!(
                requests[1].1.get("if-none-match").map(String::as_str),
                Some("\"v1\"")
            );
        }
        // Off, the old entry answers as stale.
        reg.clear_memory();
        assert_eq!(
            reg.package("left-pad", Network::Off).unwrap().origin,
            Origin::Stale
        );
        // A server that fails: the stale entry still answers.
        server.route("/left-pad", 500, &[], "");
        reg.clear_memory();
        let found = reg.package("left-pad", Network::On).unwrap();
        assert_eq!(found.origin, Origin::Stale);
        assert!(found.package.is_some());
        // Nothing cached and a failure: said.
        server.route("/other", 500, &[], "");
        assert!(matches!(
            reg.package("other", Network::On),
            Err(Failure::Request(_))
        ));
    }

    #[test]
    fn npms_own_cache_answers_and_is_not_written() {
        let npm = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        write_npm_cache(npm.path(), PUBLIC, "left-pad", LEFT_PAD);
        write_npm_cache(
            npm.path(),
            PUBLIC,
            "@scope/pkg",
            r#"{"dist-tags": {"latest": "2.0.0"}, "versions": {"2.0.0": {}}}"#,
        );
        let listing = |dir: &Path| -> Vec<PathBuf> {
            fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
                for e in std::fs::read_dir(dir).unwrap().flatten() {
                    if e.path().is_dir() {
                        walk(&e.path(), out);
                    } else {
                        out.push(e.path());
                    }
                }
            }
            let mut out = Vec::new();
            walk(dir, &mut out);
            out.sort();
            out
        };
        let before = listing(npm.path());
        // An address nothing listens on: only the caches can answer.
        let reg = Registry::new(config(
            "http://127.0.0.1:9/",
            cache.path(),
            Some(npm.path()),
        ));
        assert_eq!(reg.package("left-pad", Network::Off), Err(Failure::Offline));
        // npm's key holds the registry it was fetched from.
        let reg = Registry::new(Config {
            url: PUBLIC.into(),
            ..config("", cache.path(), Some(npm.path()))
        });
        let found = reg.package("left-pad", Network::Off).unwrap();
        assert_eq!(found.origin, Origin::Npm);
        assert_eq!(
            found.package.unwrap().latest().unwrap().to_string(),
            "1.3.0"
        );
        let scoped = reg.package("@scope/pkg", Network::Off).unwrap();
        assert_eq!(scoped.package.unwrap().name, "@scope/pkg");
        assert_eq!(reg.package("absent", Network::Off), Err(Failure::Offline));
        assert_eq!(listing(npm.path()), before, "npm's cache is only read");
        assert!(!cache.path().join("packages").exists());
        assert!(npm_cached(Path::new("/nonexistent"), PUBLIC, "left-pad").is_none());
    }

    #[test]
    fn names_are_searched_only_with_the_network_on() {
        let server = Server::start();
        server.route(
            "/-/v1/search?text=left-p&size=5",
            200,
            &[],
            r#"{"objects": [
                {"package": {"name": "left-pad", "version": "1.3.0", "description": "String left pad"}},
                {"package": {"name": "left-pad-cli", "version": "0.1.0", "description": ""}}],
               "total": 2}"#,
        );
        let cache = tempfile::tempdir().unwrap();
        let reg = Registry::new(config(&server.url, cache.path(), None));
        let hits = reg.search(" left-p ", 5, Network::On).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].name, "left-pad");
        assert_eq!(hits[0].description.as_deref(), Some("String left pad"));
        assert_eq!(hits[1].description, None);
        // Asked once; off, the memory still answers.
        assert_eq!(reg.search("left-p", 5, Network::On).unwrap().len(), 2);
        assert_eq!(reg.search("left-p", 5, Network::Off).unwrap().len(), 2);
        assert_eq!(server.count(), 1);
        assert_eq!(reg.search("", 5, Network::On).unwrap(), []);
        assert_eq!(encode("@scope/a b"), "%40scope%2Fa%20b");
    }

    #[test]
    fn what_another_registry_covers_is_not_the_public_ones_to_ask() {
        let none = Npmrc::default();
        assert!(none.public("left-pad") && none.public("@scope/pkg"));
        let scoped = Npmrc::parse(
            "# ours\n@corp:registry=https://npm.corp.example/\n//npm.corp.example/:_authToken=secret\nsave-exact = true\n",
        );
        assert_eq!(scoped.scopes, ["@corp"]);
        assert!(scoped.public("left-pad") && scoped.public("@types/node"));
        assert!(!scoped.public("@corp/internal"));
        let other = Npmrc::parse("registry = \"https://npm.corp.example/\"\n");
        assert!(!other.public("left-pad") && !other.public("@scope/pkg"));
        let same = Npmrc::parse("registry=https://registry.npmjs.org\n");
        assert!(same.public("left-pad"));
        // The nearest file wins; a file above adds its scopes.
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("a/b");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(
            dir.path().join(".npmrc"),
            "@up:registry=https://x.example/\n",
        )
        .unwrap();
        std::fs::write(inner.join(".npmrc"), "registry=https://y.example/\n").unwrap();
        let none = |_: &str| None;
        let read = Npmrc::read_with(&inner, dir.path(), &none, None);
        assert_eq!(read.registry.as_deref(), Some("https://y.example/"));
        assert!(read.scopes.contains(&"@up".to_string()));
    }

    /// Every source a package manager takes its registry from: npm's
    /// environment and global file, Yarn's and Bun's files. Any that names
    /// another registry keeps what it covers from the public one.
    #[test]
    fn yarn_bun_the_environment_and_the_global_npmrc_name_registries_too() {
        let yml = Npmrc::parse_yarnrc_yml(
            "nodeLinker: node-modules\nnpmRegistryServer: \"https://npm.corp.example\"\nnpmScopes:\n  corp:\n    npmRegistryServer: \"https://x.example\"\n    npmAlwaysAuth: true\n  \"@other\":\n    npmAuthToken: t\n",
        );
        assert_eq!(yml.registry.as_deref(), Some("https://npm.corp.example"));
        assert_eq!(yml.scopes, ["@corp", "@other"]);
        let classic = Npmrc::parse_yarnrc(
            "# yarn lockfile v1\nregistry \"https://y.example/\"\n\"@corp:registry\" \"https://z.example/\"\n",
        );
        assert_eq!(classic.registry.as_deref(), Some("https://y.example/"));
        assert_eq!(classic.scopes, ["@corp"]);
        let bun = Npmrc::parse_bunfig(
            "[install]\nregistry = { url = \"https://b.example/\", token = \"t\" }\n\n[install.scopes]\ncorp = \"https://c.example/\"\n\"@two\" = { url = \"https://d.example/\" }\n",
        );
        assert_eq!(bun.registry.as_deref(), Some("https://b.example/"));
        assert_eq!(bun.scopes, ["@corp", "@two"]);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        let pkg = root.join("app");
        std::fs::create_dir_all(&pkg).unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        // The environment's registry.
        let env = |k: &str| (k == "npm_config_registry").then(|| "https://e.example/".into());
        let read = Npmrc::read_with(&pkg, &root, &env, Some(home.clone()));
        assert!(!read.public("left-pad"));
        // The global file, by npm's prefix.
        let prefix = dir.path().join("prefix");
        std::fs::create_dir_all(prefix.join("etc")).unwrap();
        std::fs::write(prefix.join("etc/npmrc"), "@g:registry=https://g.example/\n").unwrap();
        let env = |k: &str| (k == "npm_config_prefix").then(|| prefix.clone().into_os_string());
        let read = Npmrc::read_with(&pkg, &root, &env, Some(home.clone()));
        assert!(read.public("left-pad") && !read.public("@g/x"));
        // A nearer file naming the public registry does not undo a
        // further one's other registry.
        std::fs::write(pkg.join(".npmrc"), "registry=https://registry.npmjs.org/\n").unwrap();
        std::fs::write(
            home.join(".yarnrc.yml"),
            "npmRegistryServer: https://h.example\n",
        )
        .unwrap();
        let read = Npmrc::read_with(&pkg, &root, &|_| None, Some(home.clone()));
        assert!(!read.public("left-pad"));
    }

    /// The real registry, only when asked for: `WEEP_NPM_ONLINE=1 cargo
    /// test -p weep-npm the_real_registry -- --nocapture`.
    #[test]
    fn the_real_registry_answers() {
        if std::env::var_os("WEEP_NPM_ONLINE").is_none() {
            eprintln!("skipped: set WEEP_NPM_ONLINE=1 to ask registry.npmjs.org");
            return;
        }
        let cache = tempfile::tempdir().unwrap();
        let reg = Registry::new(Config {
            npm_cache: None,
            ..Config::new(cache.path())
        });
        let found = reg.package("left-pad", Network::On).unwrap();
        let package = found.package.expect("left-pad is published");
        assert_eq!(package.name, "left-pad");
        assert!(package.has(&Version::new(1, 3, 0)));
        assert!(package.latest().is_some());
        let scoped = reg.package("@types/node", Network::On).unwrap();
        assert!(scoped.package.is_some_and(|p| p.releases.len() > 100));
        let none = reg
            .package("weep-no-such-package-9f2c1e", Network::On)
            .unwrap();
        assert_eq!(none.package, None);
        // The search matches words, not their beginnings: a whole name.
        let hits = reg.search("left-pad", 5, Network::On).unwrap();
        assert!(hits.iter().any(|h| h.name == "left-pad"), "{hits:?}");
    }
}
