//! A JSON schema the JSON server asks the client for (the web pack,
//! `docs/web/markup.md`). Left to itself the server fetches a schema's
//! `http:` or `https:` address; its row tells it to read `file:` alone
//! (`handledSchemaProtocols`), so every other address comes here as a
//! `vscode/content` request ([`crate::Event::Content`]) and WEEP decides
//! (rule 4 of admission: nothing goes to the network unless a `weep.` key
//! turns it on):
//!
//! - with `weep.json.schemaDownload.enable` on, it is fetched (one GET of
//!   the address, nothing of the file or the project in it) and kept in
//!   WEEP's cache folder; when the fetch fails, the kept copy answers;
//! - with the key off, a copy kept from an earlier fetch answers;
//! - else an address the server's row itself associates with a file name
//!   (`package.json`'s, `tsconfig.json`'s: WEEP's doing, not the user's)
//!   is answered with the empty schema, which accepts everything: no help
//!   and no complaint;
//! - else (a file's own `$schema`, an association the user wrote) the
//!   request is refused with the reason, which the server shows as a
//!   warning at the top of the file.
//!
//! The server keeps what it was answered until it restarts.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a fetch may take. An estimate.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// The largest schema read. An estimate (the largest on SchemaStore are
/// well under a megabyte).
pub const MAX_BODY: u64 = 8 << 20;

/// What a refusal says when downloads are off.
pub const DOWNLOADS_OFF: &str =
    "schema downloads are off (weep.json.schemaDownload.enable turns them on)";

/// What a `vscode/content` request is answered with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The text.
    Text(String),
    /// An error with this message.
    Refused(String),
    /// Fetch it ([`fetch`], off the main thread) and answer with that.
    Fetch,
}

/// Whether the server's settings (its own section's tree) turn schema
/// downloads on: `schemaDownload.enable`, VS Code's key.
pub fn downloads_enabled(config: &Value) -> bool {
    config
        .pointer("/schemaDownload/enable")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The addresses a row's default settings associate with file names
/// (`schemas[].url` of `weep_lang::Server::defaults`).
pub fn associated(defaults: &str) -> Vec<String> {
    let defaults: Value = serde_json::from_str(defaults).unwrap_or(Value::Null);
    let schemas = defaults.get("schemas").and_then(Value::as_array);
    schemas
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("url").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// The file a schema fetched from `url` is kept in, under `cache`: the
/// address with every char a file name may not hold set to `_`, and a
/// hash of the whole of it, so two addresses never share a file.
pub fn cache_file(cache: &Path, url: &str) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let name: String = rest
        .chars()
        .take(120)
        .map(|c| match c {
            c if c.is_ascii_alphanumeric() || c == '.' || c == '-' => c,
            _ => '_',
        })
        .collect();
    cache.join(format!("{name}-{hash:016x}.json"))
}

/// Whether WEEP fetches `url` at all: `http:` and `https:` alone.
fn fetchable(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// What to answer a request for `url`, without touching the network.
/// `config` is the asking server's own settings tree, `defaults` its
/// row's default settings, `cache` WEEP's folder for fetched schemas.
pub fn decide(url: &str, config: &Value, defaults: &str, cache: Option<&Path>) -> Answer {
    if !fetchable(url) {
        let scheme = url.split(':').next().unwrap_or_default();
        return Answer::Refused(format!("WEEP reads no schema from a {scheme}: address"));
    }
    if downloads_enabled(config) {
        return Answer::Fetch;
    }
    if let Some(kept) = cache.and_then(|c| std::fs::read_to_string(cache_file(c, url)).ok()) {
        return Answer::Text(kept);
    }
    if associated(defaults).iter().any(|a| a == url) {
        return Answer::Text("{}".into());
    }
    Answer::Refused(DOWNLOADS_OFF.into())
}

/// Fetches `url` and keeps it under `cache`. On a failure the copy kept
/// from an earlier fetch answers, else the failure's words. Blocks: call
/// it off the main thread. Only what parses as JSON is kept or returned.
pub fn fetch(url: &str, cache: Option<&Path>) -> Result<String, String> {
    let kept = || cache.and_then(|c| std::fs::read_to_string(cache_file(c, url)).ok());
    match get(url) {
        Ok(text) => {
            if let Some(cache) = cache {
                let file = cache_file(cache, url);
                // A cache that cannot be written is no failure of the fetch.
                let _ = std::fs::create_dir_all(cache).and_then(|()| std::fs::write(file, &text));
            }
            Ok(text)
        }
        Err(e) => kept().ok_or(e),
    }
}

fn get(url: &str) -> Result<String, String> {
    if !fetchable(url) {
        return Err("not an http address".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .user_agent(concat!("weep/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("Accept", "application/schema+json, application/json")
        .call()
        .map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("the server answered {status}"));
    }
    let text = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    if serde_json::from_str::<Value>(&text).is_err() {
        return Err("the answer is not JSON".into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};

    const PACKAGE: &str = "https://json.schemastore.org/package.json";

    fn json_row() -> &'static weep_lang::Server {
        weep_lang::server("json").unwrap()
    }

    #[test]
    fn nothing_is_fetched_unless_the_key_is_on() {
        let row = json_row();
        let off = crate::servers::config(row, &Default::default());
        assert!(!downloads_enabled(&off));
        // WEEP's own association: the empty schema, no complaint.
        assert!(associated(row.defaults).contains(&PACKAGE.to_string()));
        assert_eq!(
            decide(PACKAGE, &off, row.defaults, None),
            Answer::Text("{}".into())
        );
        // A schema the file itself names: refused, with the key's name.
        let own = "https://example.org/own.schema.json";
        assert_eq!(
            decide(own, &off, row.defaults, None),
            Answer::Refused(DOWNLOADS_OFF.into())
        );
        assert!(DOWNLOADS_OFF.contains("weep.json.schemaDownload.enable"));
        // The user's key turns it on, for both.
        let mut settings = serde_json::Map::new();
        settings.insert("weep.json.schemaDownload.enable".into(), json!(true));
        let on = crate::servers::config(row, &settings);
        assert!(downloads_enabled(&on));
        assert_eq!(decide(PACKAGE, &on, row.defaults, None), Answer::Fetch);
        assert_eq!(decide(own, &on, row.defaults, None), Answer::Fetch);
        // No other scheme is read, whatever the key says.
        for url in [
            "ftp://example.org/a.json",
            "vscode://schemas/x",
            "javascript:1",
        ] {
            assert!(
                matches!(decide(url, &on, row.defaults, None), Answer::Refused(_)),
                "{url}"
            );
        }
    }

    #[test]
    fn a_schema_fetched_once_answers_without_the_network() {
        let dir = tempfile::tempdir().unwrap();
        let row = json_row();
        let off = crate::servers::config(row, &Default::default());
        let own = "https://example.org/a/own.schema.json?v=1";
        let file = cache_file(dir.path(), own);
        assert_eq!(file.parent(), Some(dir.path()));
        let name = file.file_name().unwrap().to_str().unwrap().to_string();
        assert!(name.starts_with("example.org_a_own.schema.json_v_1-") && name.ends_with(".json"));
        // Two addresses never share a file, however alike they are made.
        assert_ne!(
            file,
            cache_file(dir.path(), "https://example.org/a/own.schema.json?v_1")
        );
        std::fs::write(&file, "{\"type\": \"object\"}").unwrap();
        assert_eq!(
            decide(own, &off, row.defaults, Some(dir.path())),
            Answer::Text("{\"type\": \"object\"}".into())
        );
        // And a kept copy of an associated one is used before the empty schema.
        std::fs::write(cache_file(dir.path(), PACKAGE), "{\"title\": \"p\"}").unwrap();
        assert_eq!(
            decide(PACKAGE, &off, row.defaults, Some(dir.path())),
            Answer::Text("{\"title\": \"p\"}".into())
        );
    }

    /// A one-request HTTP server on this machine, answering `body`.
    fn serve(status: &'static str, body: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        format!("http://127.0.0.1:{port}/schema.json")
    }

    #[test]
    fn a_fetch_is_kept_and_a_failed_one_falls_back_on_the_kept_copy() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("schemas");
        let url = serve("200 OK", "{\"title\": \"fetched\"}");
        assert_eq!(
            fetch(&url, Some(&cache)).as_deref(),
            Ok("{\"title\": \"fetched\"}")
        );
        assert_eq!(
            std::fs::read_to_string(cache_file(&cache, &url)).unwrap(),
            "{\"title\": \"fetched\"}"
        );
        // Nothing listens there any more: the kept copy answers.
        assert_eq!(
            fetch(&url, Some(&cache)).as_deref(),
            Ok("{\"title\": \"fetched\"}")
        );
        // Without a copy, the failure's words; neither is kept.
        let missing = serve("404 Not Found", "{}");
        assert_eq!(
            fetch(&missing, Some(&cache)),
            Err("the server answered 404".into())
        );
        let page = serve("200 OK", "<html>not a schema</html>");
        assert_eq!(
            fetch(&page, Some(&cache)),
            Err("the answer is not JSON".into())
        );
        assert!(!cache_file(&cache, &missing).exists() && !cache_file(&cache, &page).exists());
        assert!(fetch("file:///etc/passwd", None).is_err());
    }
}
