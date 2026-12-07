//! The URL forms a connection's `url` may take, read by hand (no `url`
//! crate: three schemes, and a password has to be cut out of the text as it
//! stands). Each driver's own form, and the same with DataGrip's `jdbc:` in
//! front so a URL copied from there works:
//!
//! - `postgresql://[user[:password]@][host][:port][/database][?key=value&...]`,
//!   also `postgres://` (libpq's URI);
//! - `sqlite:<path>` and `duckdb:<path>`, with `:memory:` or nothing for a
//!   database in memory.

use std::collections::BTreeMap;

/// A URL taken apart. `scheme` is lower case, without `jdbc:`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub scheme: String,
    /// A file scheme's path, as written (`:memory:` and the empty path too).
    pub path: String,
    pub user: Option<String>,
    pub password: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub database: Option<String>,
    /// The query's pairs, `user` and `password` among them when given there.
    pub params: BTreeMap<String, String>,
}

/// `url` without a leading `jdbc:`, split at the scheme's colon.
fn scheme(url: &str) -> Option<(String, &str)> {
    let url = url.trim();
    let url = match url.get(..5) {
        Some(head) if head.eq_ignore_ascii_case("jdbc:") => &url[5..],
        _ => url,
    };
    let (scheme, rest) = url.split_once(':')?;
    let named = !scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    named.then(|| (scheme.to_ascii_lowercase(), rest))
}

/// Whether the scheme has an authority (`//user@host:port/...`).
fn has_authority(scheme: &str) -> bool {
    matches!(scheme, "postgresql" | "postgres")
}

/// Takes `url` apart, or says what is wrong with it.
pub fn parse(url: &str) -> Result<Parts, String> {
    // No message quotes the URL's text: a password may be anywhere in one
    // that does not parse.
    let (scheme, rest) = scheme(url).ok_or_else(|| "the URL has no scheme".to_string())?;
    let mut parts = Parts {
        scheme,
        ..Parts::default()
    };
    if !has_authority(&parts.scheme) {
        // `sqlite:data/shop.db`, `sqlite:///abs/shop.db`, `duckdb::memory:`.
        // A file path keeps its `?` and `%`: a file may be named with them.
        parts.path = match rest.strip_prefix("//") {
            Some(path) if path.starts_with('/') => path.to_string(),
            _ => rest.to_string(),
        };
        return Ok(parts);
    }
    let rest = rest
        .strip_prefix("//")
        .ok_or_else(|| format!("`{}:` is followed by `//`", parts.scheme))?;
    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, Some(query)),
        None => (rest, None),
    };
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, Some(path)),
        None => (rest, None),
    };
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((userinfo, hostport)) => (Some(userinfo), hostport),
        None => (None, authority),
    };
    if let Some(userinfo) = userinfo {
        let (user, password) = match userinfo.split_once(':') {
            Some((user, password)) => (user, Some(password)),
            None => (userinfo, None),
        };
        parts.user = Some(decode(user)).filter(|user| !user.is_empty());
        parts.password = password.map(decode);
    }
    if hostport.contains(',') {
        return Err("a URL with several hosts is not supported".to_string());
    }
    let (host, port) = if let Some(inner) = hostport.strip_prefix('[') {
        // An IPv6 address in brackets.
        let (host, after) = inner
            .split_once(']')
            .ok_or_else(|| "`[` without `]` in the host".to_string())?;
        (host, after.strip_prefix(':'))
    } else {
        match hostport.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (hostport, None),
        }
    };
    parts.host = Some(decode(host)).filter(|host| !host.is_empty());
    if let Some(port) = port.filter(|port| !port.is_empty()) {
        parts.port = Some(
            port.parse()
                .map_err(|_| "what follows the host's `:` is not a port".to_string())?,
        );
    }
    parts.database = path.map(decode).filter(|database| !database.is_empty());
    for pair in query.unwrap_or_default().split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        parts.params.insert(decode(key), decode(value));
    }
    Ok(parts)
}

/// `url` with its password cut out, and the password: from the user info
/// (`user:secret@`) and from a `password` pair of the query. The rest of the
/// text stays as the user wrote it. A URL without one comes back unchanged.
pub fn strip_password(url: &str) -> (String, Option<String>) {
    let Some((name, _)) = scheme(url) else {
        return (url.to_string(), None);
    };
    if !has_authority(&name) {
        return (url.to_string(), None);
    }
    let Some(start) = url.find("//").map(|at| at + 2) else {
        return (url.to_string(), None);
    };
    let (head, rest) = url.split_at(start);
    let (before_query, query) = match rest.split_once('?') {
        Some((before, query)) => (before, Some(query)),
        None => (rest, None),
    };
    let mut found = None;
    let mut out = head.to_string();
    let authority_end = before_query.find('/').unwrap_or(before_query.len());
    let (authority, path) = before_query.split_at(authority_end);
    match authority.rsplit_once('@') {
        Some((userinfo, hostport)) => {
            let user = match userinfo.split_once(':') {
                Some((user, password)) => {
                    found = Some(decode(password));
                    user
                }
                None => userinfo,
            };
            // `:secret@host` leaves no user, so the `@` goes too.
            if !user.is_empty() {
                out.push_str(user);
                out.push('@');
            }
            out.push_str(hostport);
        }
        None => out.push_str(authority),
    }
    out.push_str(path);
    if let Some(query) = query {
        let mut kept = Vec::new();
        for pair in query.split('&') {
            let key = pair.split_once('=').map_or(pair, |(key, _)| key);
            if decode(key).eq_ignore_ascii_case("password") {
                let value = pair.split_once('=').map_or("", |(_, value)| value);
                found = Some(decode(value));
            } else {
                kept.push(pair);
            }
        }
        if !kept.is_empty() {
            out.push('?');
            out.push_str(&kept.join("&"));
        }
    }
    (out, found)
}

/// Percent-decoding; a `%` not followed by two hex digits stays as it is.
pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((high * 16 + low) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_postgres_uri_gives_every_part() {
        let parts = parse(
            "postgresql://ann:s%40cret@db.example:6543/shop?sslmode=require&application_name=WEEP",
        )
        .unwrap();
        assert_eq!(parts.scheme, "postgresql");
        assert_eq!(parts.user.as_deref(), Some("ann"));
        assert_eq!(parts.password.as_deref(), Some("s@cret"));
        assert_eq!(parts.host.as_deref(), Some("db.example"));
        assert_eq!(parts.port, Some(6543));
        assert_eq!(parts.database.as_deref(), Some("shop"));
        assert_eq!(parts.params["sslmode"], "require");
        assert_eq!(parts.params["application_name"], "WEEP");
    }

    #[test]
    fn the_short_forms_leave_parts_out() {
        let parts = parse("postgres://localhost").unwrap();
        assert_eq!(parts.host.as_deref(), Some("localhost"));
        assert_eq!((parts.port, parts.database, parts.user), (None, None, None));
        let parts = parse("postgresql:///shop").unwrap();
        assert_eq!(parts.host, None);
        assert_eq!(parts.database.as_deref(), Some("shop"));
        let parts = parse("postgresql://").unwrap();
        assert_eq!((parts.host, parts.database), (None, None));
    }

    #[test]
    fn datagrip_urls_are_read_too() {
        let parts = parse("jdbc:postgresql://127.0.0.1:55432/shop").unwrap();
        assert_eq!(parts.scheme, "postgresql");
        assert_eq!(parts.host.as_deref(), Some("127.0.0.1"));
        assert_eq!(parts.port, Some(55432));
        let parts = parse("jdbc:sqlite:identifier.sqlite").unwrap();
        assert_eq!(
            (parts.scheme.as_str(), parts.path.as_str()),
            ("sqlite", "identifier.sqlite")
        );
        let parts = parse("JDBC:duckdb:").unwrap();
        assert_eq!((parts.scheme.as_str(), parts.path.as_str()), ("duckdb", ""));
    }

    #[test]
    fn an_ipv6_host_keeps_its_colons() {
        let parts = parse("postgresql://[::1]:5433/shop").unwrap();
        assert_eq!(parts.host.as_deref(), Some("::1"));
        assert_eq!(parts.port, Some(5433));
        let parts = parse("postgresql://[fe80::1]/shop").unwrap();
        assert_eq!(parts.host.as_deref(), Some("fe80::1"));
        assert_eq!(parts.port, None);
    }

    #[test]
    fn a_file_url_keeps_its_path_as_written() {
        assert_eq!(parse("sqlite:data/shop.db").unwrap().path, "data/shop.db");
        assert_eq!(
            parse("sqlite:///var/lib/shop.db").unwrap().path,
            "/var/lib/shop.db"
        );
        assert_eq!(
            parse("sqlite:/var/lib/shop.db").unwrap().path,
            "/var/lib/shop.db"
        );
        assert_eq!(parse("duckdb::memory:").unwrap().path, ":memory:");
        assert_eq!(parse("sqlite:what?100%.db").unwrap().path, "what?100%.db");
    }

    #[test]
    fn what_is_wrong_is_said() {
        assert!(parse("shop.db").unwrap_err().contains("no scheme"));
        assert!(parse("postgresql:shop").unwrap_err().contains("//"));
        assert!(parse("postgresql://host:port/shop")
            .unwrap_err()
            .contains("not a port"));
        assert!(parse("postgresql://a,b/shop")
            .unwrap_err()
            .contains("several hosts"));
    }

    #[test]
    fn a_password_is_cut_out_and_the_rest_left_alone() {
        assert_eq!(
            strip_password("postgresql://ann:s%40cret@db.example:6543/shop?sslmode=require"),
            (
                "postgresql://ann@db.example:6543/shop?sslmode=require".to_string(),
                Some("s@cret".to_string())
            )
        );
        assert_eq!(
            strip_password("jdbc:postgresql://localhost/shop?user=ann&password=pw&ssl=true"),
            (
                "jdbc:postgresql://localhost/shop?user=ann&ssl=true".to_string(),
                Some("pw".to_string())
            )
        );
        assert_eq!(
            strip_password("postgres://:pw@localhost?password=pw"),
            ("postgres://localhost".to_string(), Some("pw".to_string()))
        );
    }

    #[test]
    fn a_url_that_does_not_parse_is_not_quoted() {
        // A typo in the scheme, no scheme, and a password with an unescaped `/`.
        for url in [
            "postgresql ://ann:hunter2@localhost/shop",
            "//ann:hunter2@localhost/shop",
            "postgresql://ann:hunter2/x@localhost/shop",
        ] {
            let said = parse(url).unwrap_err();
            assert!(!said.contains("hunter2"), "{said}");
        }
    }

    #[test]
    fn a_url_without_a_password_is_unchanged() {
        for url in [
            "postgresql://ann@localhost/shop?sslmode=require",
            "postgresql://localhost",
            "sqlite:a:b@c.db",
            "not a url",
            "",
        ] {
            assert_eq!(strip_password(url), (url.to_string(), None), "{url}");
        }
    }

    #[test]
    fn decoding_leaves_a_stray_percent() {
        assert_eq!(decode("a%20b"), "a b");
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz%4"), "%zz%4");
        assert_eq!(decode("%C3%A9"), "é");
    }
}
