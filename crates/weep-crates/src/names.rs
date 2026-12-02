//! Crate name candidates: the names in cargo's cache (what this machine already builds with,
//! no network) and, when lookups are on, a crates.io search, merged into one list.

use crate::registry::SearchHit;

/// Where a name candidate came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameSource {
    /// Cargo's cache of the index: a crate this machine has resolved before.
    Local,
    /// crates.io's search.
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameCandidate {
    pub name: String,
    pub description: Option<String>,
    /// The newest stable version the search reported.
    pub version: Option<String>,
    pub source: NameSource,
}

/// Cargo treats `-` and `_` in a name as the same, and case does not matter.
fn normal(s: &str) -> String {
    s.to_ascii_lowercase().replace('-', "_")
}

/// The candidates for a typed prefix, at most `limit`: an exact name first, then the local
/// names that start with it (shortest first), then the search's other hits in its order.
/// A search hit that is also local lends the local row its description.
pub fn name_candidates(
    typed: &str,
    local: &[String],
    hits: &[SearchHit],
    limit: usize,
) -> Vec<NameCandidate> {
    let t = normal(typed.trim());
    let hit = |name: &str| hits.iter().find(|h| normal(&h.name) == normal(name));
    let row = |name: &str, source| {
        let h = hit(name);
        NameCandidate {
            name: h.map_or(name, |h| h.name.as_str()).to_string(),
            description: h.and_then(|h| h.description.clone()),
            version: h.and_then(|h| h.max_stable_version.clone().or(h.max_version.clone())),
            source,
        }
    };
    let mut locals: Vec<&String> = local.iter().filter(|n| normal(n).starts_with(&t)).collect();
    locals.sort_by(|a, b| {
        let exact = |n: &str| normal(n) != t;
        exact(a)
            .cmp(&exact(b))
            .then(a.len().cmp(&b.len()))
            .then(a.cmp(b))
    });
    let mut out: Vec<NameCandidate> = Vec::new();
    if let Some(h) = hits.iter().find(|h| normal(&h.name) == t) {
        if !locals.iter().any(|n| normal(n) == t) {
            out.push(row(&h.name, NameSource::Search));
        }
    }
    for n in locals {
        out.push(row(n, NameSource::Local));
    }
    for h in hits {
        if !out.iter().any(|c| normal(&c.name) == normal(&h.name)) {
            out.push(row(&h.name, NameSource::Search));
        }
    }
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(name: &str, description: &str) -> SearchHit {
        SearchHit {
            name: name.into(),
            description: Some(description.into()),
            max_version: Some("2.0.0-rc.1".into()),
            max_stable_version: Some("1.0.0".into()),
            downloads: 0,
        }
    }

    #[test]
    fn merged() {
        let local: Vec<String> = ["serde_json", "serde", "serde_derive", "semver", "regex"]
            .map(String::from)
            .to_vec();
        let hits = [hit("serde-xml", "XML"), hit("serde", "A framework")];
        let c = name_candidates("Serde", &local, &hits, 10);
        let names: Vec<_> = c.iter().map(|c| (c.name.as_str(), c.source)).collect();
        assert_eq!(
            names,
            [
                ("serde", NameSource::Local),
                ("serde_json", NameSource::Local),
                ("serde_derive", NameSource::Local),
                ("serde-xml", NameSource::Search),
            ]
        );
        assert_eq!(c[0].description.as_deref(), Some("A framework"));
        assert_eq!(c[0].version.as_deref(), Some("1.0.0"));
        assert_eq!(c[1].description, None);
        assert_eq!(name_candidates("serde", &local, &hits, 2).len(), 2);
        // An exact search hit comes first when no local name is it; `-` matches `_`.
        let c = name_candidates("serde-x", &local, &[hit("serde_x", "X")], 10);
        assert_eq!(c[0].name, "serde_x");
        assert!(name_candidates("zzz", &local, &[], 10).is_empty());
    }
}
