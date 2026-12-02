//! What an editor shows on a manifest: a hint after each crates.io dependency's version (the
//! version `Cargo.lock` resolved, and the latest when the requirement does not reach it), and
//! the findings (an outdated, unmatched, yanked-only or invalid requirement, a crate the index
//! does not have) with the fix that updates an outdated one.

use crate::index::CrateInfo;
use crate::lockfile::Lockfile;
use crate::manifest::Manifest;
use crate::registry::{Failure, Network, Origin, Registry};
use crate::versions::{bump, check, requirement, Edit, Problem};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// What the index says about a crate, for a survey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Info(Arc<CrateInfo>),
    /// The index (or WEEP's copy of its answer) has no such crate.
    Missing,
    /// Nothing known: lookups are off and no cache has it, or the request failed.
    Unknown,
}

/// A label drawn after a char offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    pub offset: usize,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// A problem with a dependency, and its fix when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub range: Range<usize>,
    pub message: String,
    pub severity: Severity,
    /// The fix's title and edit.
    pub fix: Option<(String, Edit)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Survey {
    pub hints: Vec<Annotation>,
    pub findings: Vec<Finding>,
}

/// Looks up each crate once through the registry, with or without the network.
pub fn lookup_with(registry: &Registry, network: Network) -> impl FnMut(&str) -> Lookup + '_ {
    let mut seen: HashMap<String, Lookup> = HashMap::new();
    move |name: &str| {
        seen.entry(name.to_ascii_lowercase())
            .or_insert_with(|| match registry.crate_info(name, network) {
                Ok(found) => match found.info {
                    Some(info) => Lookup::Info(info),
                    // Cargo's cache never says a crate does not exist.
                    None if found.origin != Origin::Cargo => Lookup::Missing,
                    None => Lookup::Unknown,
                },
                Err(Failure::Offline | Failure::Request(_)) => Lookup::Unknown,
            })
            .clone()
    }
}

/// The hints and findings of a manifest's text. `lookup` answers per crate name.
pub fn survey(
    text: &str,
    lock: Option<&Lockfile>,
    mut lookup: impl FnMut(&str) -> Lookup,
) -> Survey {
    let mut out = Survey::default();
    for dep in Manifest::parse(text).dependencies {
        if !dep.on_crates_io() {
            continue;
        }
        // A string still being typed (not closed, or empty) is left alone.
        let Some(version) = dep
            .version
            .as_ref()
            .filter(|v| v.closed && !v.value.trim().is_empty())
        else {
            continue;
        };
        let crate_name = dep.crate_name().to_string();
        let req = match requirement(&version.value) {
            Ok(r) => r,
            Err(e) => {
                out.findings.push(Finding {
                    range: version.literal.clone(),
                    message: format!("Invalid version requirement: {e}"),
                    severity: Severity::Error,
                    fix: None,
                });
                continue;
            }
        };
        let resolved = lock.and_then(|l| l.resolved(&crate_name, &req)).cloned();
        let info = match lookup(&crate_name) {
            Lookup::Info(info) => Some(info),
            Lookup::Missing => {
                out.findings.push(Finding {
                    range: dep.name_range.clone(),
                    message: format!("No crate `{crate_name}` on crates.io"),
                    severity: Severity::Warning,
                    fix: None,
                });
                None
            }
            Lookup::Unknown => None,
        };
        let checked = info.as_ref().map(|i| check(&version.value, i));
        // The latest, when the requirement does not reach it.
        let outdated = checked
            .as_ref()
            .filter(|c| matches!(c.problem, Some(Problem::Outdated | Problem::NoMatch)))
            .and_then(|c| c.latest.clone());
        let shown = resolved
            .clone()
            .or_else(|| checked.as_ref().and_then(|c| c.compatible.clone()));
        let label = match (&shown, &outdated) {
            (Some(s), Some(l)) => Some(format!("{s}, latest: {l}")),
            (Some(s), None) => Some(s.to_string()),
            (None, Some(l)) => Some(format!("latest: {l}")),
            (None, None) => None,
        };
        if let Some(label) = label {
            out.hints.push(Annotation {
                offset: version.literal.end,
                label,
            });
        }
        let Some(c) = checked else { continue };
        let finding = |message: String| Finding {
            range: version.literal.clone(),
            message,
            severity: Severity::Warning,
            fix: None,
        };
        match c.problem {
            Some(Problem::Outdated) => {
                let latest = c.latest.expect("an outdated check has a latest version");
                let mut f = finding(format!(
                    "A newer version of `{crate_name}` is available: {latest}"
                ));
                f.fix = bump(&dep, &latest).map(|e| (format!("Update version to {latest}"), e));
                out.findings.push(f);
            }
            Some(Problem::NoMatch) => {
                let mut f = finding(format!(
                    "No version of `{crate_name}` matches \"{}\"",
                    version.value
                ));
                f.fix = c.latest.as_ref().and_then(|latest| {
                    bump(&dep, latest).map(|e| (format!("Update version to {latest}"), e))
                });
                out.findings.push(f);
            }
            Some(Problem::OnlyYanked) => out.findings.push(finding(format!(
                "Every version of `{crate_name}` that matches \"{}\" is yanked",
                version.value
            ))),
            Some(Problem::Invalid(_)) | None => {}
        }
    }
    out.findings.sort_by_key(|f| (f.range.start, f.range.end));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::parse_index;

    fn info(name: &str, versions: &[&str]) -> Lookup {
        let lines: Vec<String> = versions
            .iter()
            .map(|v| {
                let (v, yanked) = v.strip_suffix('!').map_or((*v, false), |v| (v, true));
                format!(r#"{{"name":"{name}","vers":"{v}","yanked":{yanked}}}"#)
            })
            .collect();
        Lookup::Info(Arc::new(parse_index(&lines.join("\n")).unwrap()))
    }

    fn cut(text: &str, r: &Range<usize>) -> String {
        text.chars().skip(r.start).take(r.len()).collect()
    }

    const MANIFEST: &str = r#"[dependencies]
itoa = "0.4"
serde = { version = "1.0", features = ["derive"] }
gone = "1"
old = "0.9"
bad = "1.x.y"
yanked = "2"
local = { path = "../local" }
shared = { workspace = true }
unknown = "3"
half = "0.
empty = ""
"#;

    fn lookup(name: &str) -> Lookup {
        match name {
            "itoa" => info("itoa", &["0.4.8", "1.0.19"]),
            "serde" => info("serde", &["1.0.100", "1.0.229"]),
            "gone" => Lookup::Missing,
            "old" => info("old", &["1.0.0"]),
            "yanked" => info("yanked", &["2.0.0!", "1.0.0"]),
            _ => Lookup::Unknown,
        }
    }

    #[test]
    fn hints_and_findings() {
        let lock = Lockfile::parse(
            "[[package]]\nname = \"itoa\"\nversion = \"0.4.8\"\n\
             source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
             [[package]]\nname = \"unknown\"\nversion = \"3.1.0\"\n\
             source = \"sparse+https://index.crates.io/\"\n",
        );
        let s = survey(MANIFEST, Some(&lock), lookup);
        let hints: Vec<(String, String)> = s
            .hints
            .iter()
            .map(|h| {
                let line_start = MANIFEST[..h.offset].rfind('\n').map_or(0, |i| i + 1);
                (MANIFEST[line_start..h.offset].to_string(), h.label.clone())
            })
            .collect();
        assert_eq!(
            hints,
            [
                ("itoa = \"0.4\"".into(), "0.4.8, latest: 1.0.19".into()),
                ("serde = { version = \"1.0\"".into(), "1.0.229".into()),
                ("old = \"0.9\"".into(), "latest: 1.0.0".into()),
                // A lock file alone is enough for the resolved version.
                ("unknown = \"3\"".into(), "3.1.0".into()),
            ]
        );
        let findings: Vec<(String, String, Severity, Option<String>)> = s
            .findings
            .iter()
            .map(|f| {
                (
                    cut(MANIFEST, &f.range),
                    f.message.clone(),
                    f.severity,
                    f.fix.as_ref().map(|(t, e)| format!("{t}: {}", e.text)),
                )
            })
            .collect();
        assert_eq!(
            findings,
            [
                (
                    "\"0.4\"".into(),
                    "A newer version of `itoa` is available: 1.0.19".into(),
                    Severity::Warning,
                    Some("Update version to 1.0.19: 1.0".into())
                ),
                (
                    "gone".into(),
                    "No crate `gone` on crates.io".into(),
                    Severity::Warning,
                    None
                ),
                (
                    "\"0.9\"".into(),
                    "No version of `old` matches \"0.9\"".into(),
                    Severity::Warning,
                    Some("Update version to 1.0.0: 1.0".into())
                ),
                (
                    "\"1.x.y\"".into(),
                    "Invalid version requirement: unexpected character after wildcard in version req".into(),
                    Severity::Error,
                    None
                ),
                (
                    "\"2\"".into(),
                    "Every version of `yanked` that matches \"2\" is yanked".into(),
                    Severity::Warning,
                    None
                ),
            ]
        );
        // The fix's edit replaces the version's content.
        let (_, edit) = s.findings[0].fix.clone().unwrap();
        assert_eq!(cut(MANIFEST, &edit.range), "0.4");
    }

    #[test]
    fn nothing_known_nothing_shown() {
        let s = survey(MANIFEST, None, |_| Lookup::Unknown);
        let msgs: Vec<&str> = s.findings.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(
            msgs,
            ["Invalid version requirement: unexpected character after wildcard in version req"]
        );
        assert!(s.hints.is_empty());
    }
}
