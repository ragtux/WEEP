//! Help in a `package.json` (`weep_crates::Helper`, the manifest help's
//! seam): the hint after each registry dependency's version, the findings
//! with the fix that updates one, and completion of names and versions.
//!
//! **Without the network** (the default): the version a dependency has
//! comes from `node_modules`, else from the lock file ([`crate::installed`]);
//! what the registry says comes from WEEP's cache of earlier lookups and
//! from npm's own cache, read only. A dependency nothing is known of gets
//! no hint and no finding. **With `weep.npm.registryLookups` on**, the
//! public registry is asked for the abbreviated document of each
//! dependency it may be asked about ([`crate::registry::Npmrc`]).
//!
//! What is helped: a value that is a semver range or a distribution tag,
//! of the package itself or of an `npm:` alias. What is left alone:
//! `workspace:`, `file:`, `link:`, git and tarball URLs, GitHub
//! shorthands, pnpm's `catalog:`.
//!
//! - **Hint**: the version in use (installed, else locked, else the
//!   highest the range accepts), and `latest: x` when the range does not
//!   reach the registry's `latest`.
//! - **Findings**: a value that is no range (error); an installed or
//!   locked version outside the range; a range no version matches; a
//!   range that does not reach `latest` (with the fix that updates it,
//!   keeping the operator and the number of parts written); a tag the
//!   package does not have; a range whose every match is deprecated; a
//!   package the registry does not have.
//! - **Completion**: in a name, the packages installed for this package
//!   and, with lookups on, the registry's search; in a version, with
//!   nothing typed `^latest`, `~latest` and `latest` itself, then the tags
//!   and the older versions; with an operator or digits typed, the
//!   versions that go on from them.

use crate::installed::{self, Lock, Source};
use crate::manifest::{self, Context, Dependency, Manifest, Section};
use crate::registry::{Config, Npmrc, Package, Registry};
use crate::spec::{valid_name, Spec};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use weep_crates::complete::Item;
use weep_crates::survey::{Annotation, Finding, Severity, Survey};
use weep_crates::{Completion, Edit, Help, Helper, Network, Plan};
use weep_toolchain::node::range::{Range, Version};

/// The row `weep_crates::help` has no entry for: `package.json`'s.
pub const HELP: Help = Help {
    build_tool: "npm",
    // The helper finds the lock itself: which file it is depends on the
    // package manager.
    lock_file: "",
    cache: "npm-registry",
    lookups_key: "weep.npm.registryLookups",
    triggers: &['"', '^', '~', '.', '-', '@', '/'],
    open,
};

fn open(cache: &Path) -> Arc<dyn Helper> {
    Arc::new(NpmHelp::new(Registry::new(Config::new(cache))))
}

/// What the registry says about a package, for a survey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Info(Arc<Package>),
    /// The registry has no such package.
    Missing,
    /// Nothing known: lookups are off and no cache has it, the request
    /// failed, or the package is another registry's.
    Unknown,
}

/// `package.json` help over the npm registry.
pub struct NpmHelp {
    registry: Registry,
}

impl NpmHelp {
    pub fn new(registry: Registry) -> NpmHelp {
        NpmHelp { registry }
    }

    fn lookup(&self, name: &str, npmrc: &Npmrc, network: Network) -> Lookup {
        if !valid_name(name) {
            return Lookup::Unknown;
        }
        // Another registry's package is never asked of the public one,
        // and what a cache holds of its name is not its.
        if !npmrc.public(name) {
            return Lookup::Unknown;
        }
        match self.registry.package(name, network) {
            Ok(found) => match found.package {
                Some(package) => Lookup::Info(package),
                None => Lookup::Missing,
            },
            Err(_) => Lookup::Unknown,
        }
    }
}

/// What lies beside a manifest: the installed versions and the lock.
struct Beside<'a> {
    dir: Option<&'a Path>,
    lock: Option<Lock>,
    modules: bool,
}

impl<'a> Beside<'a> {
    /// What lies beside `manifest` in the workspace on `top`: the lock may
    /// be a workspace's, in any folder above up to `top`, never further
    /// (a lock file in the home folder is not the project's).
    fn of(manifest: Option<&'a Path>, top: Option<&Path>) -> Beside<'a> {
        let dir = manifest.and_then(Path::parent).filter(|d| d.is_dir());
        Beside {
            dir,
            lock: dir
                .zip(top)
                .and_then(|(d, top)| installed::lock_for(d, top)),
            modules: dir.is_some_and(installed::has_node_modules),
        }
    }

    /// The version in use of the dependency `name`, asked for as `spec`.
    fn resolved(&self, name: &str, spec: &str) -> Option<(Version, Source)> {
        let installed = self
            .dir
            .and_then(|d| installed::in_node_modules(d, name))
            .and_then(|v| Version::parse(&v))
            .map(|v| (v, Source::Installed));
        installed.or_else(|| {
            let lock = self.lock.as_ref()?;
            let version = Version::parse(lock.resolved(name, spec)?)?;
            Some((version, Source::Lock(lock.file.clone())))
        })
    }
}

/// The range text that accepts `to`, spelled like `old`: the same
/// operator (`^`, `~`, `>=`, none) and as many parts as were written
/// (`^1.2` becomes `^2.0`, `~1` becomes `~2`, `1.2.3` becomes `2.0.1`). A
/// range of another shape (several comparators, `x`, a hyphen) becomes
/// `^` and the whole version, npm's own default.
pub fn bumped(old: &str, to: &Version) -> String {
    let old = old.trim();
    let digits = old.trim_start_matches(['^', '~', '=', '>', 'v']);
    let op = old[..old.len() - digits.len()].trim_end_matches('v');
    let simple = matches!(op, "" | "^" | "~" | ">=" | "=")
        && !digits.is_empty()
        && digits
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if !simple || to.is_prerelease() {
        return format!("^{to}");
    }
    let parts = [to.major, to.minor, to.patch];
    let written = digits.split('.').count().min(3);
    let text: Vec<String> = parts[..written].iter().map(u64::to_string).collect();
    format!("{op}{}", text.join("."))
}

/// The edit that makes a dependency accept `to`: its version text
/// rewritten, an alias's name kept.
pub fn bump(dep: &Dependency, to: &Version) -> Option<Edit> {
    let spec = dep.spec.as_ref()?;
    let text = match spec.value.trim().strip_prefix("npm:") {
        Some(alias) => {
            let at = alias.char_indices().skip(1).find(|(_, c)| *c == '@');
            match at {
                Some((ix, _)) => format!("npm:{}@{}", &alias[..ix], bumped(&alias[ix + 1..], to)),
                None => format!("npm:{alias}@^{to}"),
            }
        }
        None => bumped(&spec.value, to),
    };
    Some(Edit {
        range: spec.inner.clone(),
        text,
    })
}

/// The hints and findings of a `package.json`'s text. `lookup` answers
/// per package name.
fn survey(text: &str, beside: &Beside, mut lookup: impl FnMut(&str) -> Lookup) -> Survey {
    let mut out = Survey::default();
    let mut seen: HashMap<String, Lookup> = HashMap::new();
    for dep in Manifest::parse(text).dependencies {
        // A string still being typed (not closed, or empty) is left alone.
        let Some(value) = dep
            .spec
            .as_ref()
            .filter(|v| v.closed && !v.value.trim().is_empty())
        else {
            continue;
        };
        let finding = |range: &std::ops::Range<usize>, message: String| Finding {
            range: range.clone(),
            message,
            severity: Severity::Warning,
            fix: None,
        };
        let spec = Spec::parse(&value.value);
        match spec {
            Spec::Workspace(_) | Spec::Elsewhere => continue,
            Spec::Invalid => {
                out.findings.push(Finding {
                    severity: Severity::Error,
                    ..finding(
                        &value.literal,
                        format!("Invalid version range \"{}\"", value.value),
                    )
                });
                continue;
            }
            Spec::Range(_) | Spec::Tag(_) | Spec::Alias { .. } => {}
        }
        if !valid_name(&dep.name) {
            continue;
        }
        let package = spec.package(&dep.name).to_string();
        let info = match seen
            .entry(package.clone())
            .or_insert_with(|| lookup(&package))
            .clone()
        {
            Lookup::Info(info) => Some(info),
            Lookup::Missing => {
                out.findings.push(finding(
                    &dep.name_range,
                    format!("No package `{package}` on the npm registry"),
                ));
                None
            }
            Lookup::Unknown => None,
        };
        // A peer is whoever installs this package's to bring; what
        // happens to be installed here says little about it.
        let resolved = (dep.section != Section::PeerDependencies)
            .then(|| beside.resolved(&dep.name, &value.value))
            .flatten();
        let latest = info.as_ref().and_then(|i| i.latest().cloned());
        let mut shown = resolved.as_ref().map(|(v, _)| v.clone());
        let mut outdated = None;
        if let Some(range) = spec.range() {
            if let Some((version, source)) = resolved.as_ref().filter(|(v, _)| !range.matches(v)) {
                let what = match source {
                    Source::Installed => "The installed version".to_string(),
                    Source::Lock(file) => format!("The version in {file}"),
                };
                out.findings.push(finding(
                    &value.literal,
                    format!(
                        "{what} of `{}`, {version}, does not match \"{}\"",
                        dep.name, value.value
                    ),
                ));
            }
            if let Some(info) = &info {
                let compatible = range.max_satisfying(info.releases.iter().map(|r| &r.version));
                let live = range.max_satisfying(info.live());
                shown = shown.or_else(|| live.or(compatible).cloned());
                match (compatible, &latest) {
                    (None, _) => {
                        let mut f = finding(
                            &value.literal,
                            format!("No version of `{package}` matches \"{}\"", value.value),
                        );
                        f.fix = latest.as_ref().and_then(|l| {
                            bump(&dep, l).map(|e| (format!("Update version to {l}"), e))
                        });
                        out.findings.push(f);
                        outdated = latest.clone();
                    }
                    // The range stops short of `latest`.
                    (Some(best), Some(l)) if !range.matches(l) && l > best => {
                        let mut f = finding(
                            &value.literal,
                            format!("A newer version of `{package}` is available: {l}"),
                        );
                        f.fix = bump(&dep, l).map(|e| (format!("Update version to {l}"), e));
                        out.findings.push(f);
                        outdated = Some(l.clone());
                    }
                    (Some(_), _) if live.is_none() => out.findings.push(finding(
                        &value.literal,
                        format!(
                            "Every version of `{package}` that matches \"{}\" is deprecated",
                            value.value
                        ),
                    )),
                    _ => {}
                }
            }
        } else if let (Some(tag), Some(info)) = (spec.tag(), &info) {
            match info.tag(tag) {
                Some(version) => shown = shown.or_else(|| Some(version.clone())),
                None => out.findings.push(finding(
                    &value.literal,
                    format!("`{package}` has no tag \"{tag}\""),
                )),
            }
        }
        let missing = shown.is_none() && beside.modules && resolved.is_none();
        let label = match (&shown, &outdated) {
            (Some(s), Some(l)) => Some(format!("{s}, latest: {l}")),
            (Some(s), None) => Some(s.to_string()),
            (None, Some(l)) => Some(format!("latest: {l}")),
            (None, None) if missing && dep.section != Section::PeerDependencies => {
                Some("not installed".to_string())
            }
            (None, None) => None,
        };
        if let Some(label) = label {
            out.hints.push(Annotation {
                offset: value.literal.end,
                label,
            });
        }
    }
    out.findings.sort_by_key(|f| (f.range.start, f.range.end));
    out
}

/// Version candidates for what is typed of a dependency's value, the
/// insert text and what the row says beside it.
fn version_candidates(info: &Package, typed: &str) -> Vec<(String, Option<String>)> {
    let t = typed.trim_start();
    let digits = t.trim_start_matches(['^', '~', '=', '<', '>', ' ']);
    let op = &t[..t.len() - digits.len()];
    let tag_of = |v: &Version| -> Option<String> {
        let tags: Vec<&str> = info
            .tags
            .iter()
            .filter(|(_, tv)| tv == v)
            .map(|(t, _)| t.as_str())
            .collect();
        (!tags.is_empty()).then(|| tags.join(", "))
    };
    let latest = info.latest();
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    if t.is_empty() {
        // Nothing typed: the latest in the three ways it is written, the
        // tags by name, then the older versions under npm's default `^`.
        if let Some(l) = latest {
            out.push((format!("^{l}"), tag_of(l)));
            out.push((format!("~{l}"), None));
            out.push((l.to_string(), None));
        }
        out.extend(
            info.tags
                .iter()
                .map(|(tag, v)| (tag.clone(), Some(v.to_string()))),
        );
        out.extend(
            info.live()
                .rev()
                .filter(|v| Some(*v) != latest && !v.is_prerelease())
                .map(|v| (format!("^{v}"), tag_of(v))),
        );
        return out;
    }
    // A word being typed: the tags that go on from it.
    if op.is_empty() && !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return info
            .tags
            .iter()
            .filter(|(tag, _)| tag.starts_with(digits))
            .map(|(tag, v)| (tag.clone(), Some(v.to_string())))
            .collect();
    }
    info.live()
        .rev()
        .filter(|v| v.to_string().starts_with(digits))
        // A pre-release only once its own version is being typed.
        .filter(|v| !v.is_prerelease() || digits.contains('-') || Some(*v) == latest)
        .map(|v| (format!("{op}{v}"), tag_of(v)))
        .collect()
}

impl NpmHelp {
    fn complete_in(
        &self,
        manifest: Option<&Path>,
        root: &Path,
        text: &str,
        caret: usize,
        network: Network,
        search: bool,
    ) -> Completion {
        let Some(context) = manifest::context(text, caret) else {
            return Completion::default();
        };
        let dir = manifest.and_then(Path::parent).filter(|d| d.is_dir());
        let npmrc = dir.map(|d| Npmrc::read(d, root)).unwrap_or_default();
        match context {
            Context::Name {
                section,
                prefix,
                replace,
                has_version,
                closed,
            } => {
                let present: Vec<String> = Manifest::parse(text)
                    .dependencies
                    .iter()
                    .filter(|d| d.section == section && d.name_range != replace)
                    .map(|d| d.name.clone())
                    .collect();
                let mut names: Vec<(String, Option<String>)> = Vec::new();
                if let Some(dir) = dir {
                    for name in installed::installed_names(dir) {
                        if name.contains(prefix.as_str()) {
                            let version = installed::in_node_modules(dir, &name);
                            names.push((name, version));
                        }
                    }
                }
                // What starts with the typed text leads.
                names.sort_by_key(|(n, _)| (!n.starts_with(prefix.as_str()), n.clone()));
                // The registry's search, where the public registry is the
                // one to ask (a scope of another registry's is not sent).
                let own_scope = prefix.starts_with('@')
                    && !prefix.contains('/')
                    && npmrc.scopes.iter().any(|s| s.starts_with(prefix.as_str()));
                if search && npmrc.public(&prefix) && !own_scope {
                    for hit in self
                        .registry
                        .search(&prefix, 20, network)
                        .unwrap_or_default()
                    {
                        // The registry matches whole words anywhere in a
                        // package's text: only names that hold what was
                        // typed are of use here.
                        let fits = hit.name.contains(prefix.as_str());
                        if fits && !names.iter().any(|(n, _)| *n == hit.name) {
                            names.push((hit.name, hit.description.or(hit.version)));
                        }
                    }
                }
                names.retain(|(n, _)| !present.contains(n));
                names.truncate(60);
                // The whole name is replaced, its closing quote with it
                // when the value is still to come.
                let range = if closed && !has_version {
                    replace.start..replace.end + 1
                } else {
                    replace.clone()
                };
                let items = names
                    .into_iter()
                    .map(|(name, detail)| Item {
                        insert: if has_version {
                            name.clone()
                        } else {
                            format!("{name}\": \"$0\"")
                        },
                        label: name,
                        detail,
                        replace: range.clone(),
                        then_versions: !has_version,
                    })
                    .collect();
                Completion {
                    typed: prefix,
                    items,
                }
            }
            Context::Version {
                name,
                prefix,
                replace,
                ..
            } => {
                // An alias, a protocol, a path: not completed.
                if prefix.contains(':') || prefix.contains('/') || !valid_name(&name) {
                    return Completion::default();
                }
                let item = |insert: String, detail: Option<String>| Item {
                    label: insert.clone(),
                    insert,
                    detail,
                    replace: replace.clone(),
                    then_versions: false,
                };
                let items = match self.lookup(&name, &npmrc, network) {
                    Lookup::Info(info) => version_candidates(&info, &prefix)
                        .into_iter()
                        .map(|(text, detail)| item(text, detail))
                        .collect(),
                    // Nothing known of the registry's: what is installed.
                    _ => match dir.and_then(|d| installed::in_node_modules(d, &name)) {
                        Some(v) if prefix.trim().is_empty() => vec![
                            item(format!("^{v}"), Some("installed".into())),
                            item(format!("~{v}"), None),
                            item(v, None),
                        ],
                        _ => Vec::new(),
                    },
                };
                Completion {
                    typed: String::new(),
                    items,
                }
            }
        }
    }
}

impl Helper for NpmHelp {
    fn survey(&self, text: &str, _lock: Option<&str>, network: Network) -> Survey {
        let npmrc = Npmrc::default();
        survey(text, &Beside::of(None, None), |name| {
            self.lookup(name, &npmrc, network)
        })
    }

    fn survey_at(
        &self,
        manifest: &Path,
        root: &Path,
        text: &str,
        _lock: Option<&str>,
        network: Network,
    ) -> Survey {
        let npmrc = manifest
            .parent()
            .map(|d| Npmrc::read(d, root))
            .unwrap_or_default();
        survey(text, &Beside::of(Some(manifest), Some(root)), |name| {
            self.lookup(name, &npmrc, network)
        })
    }

    fn plan(&self, text: &str, caret: usize) -> Option<Plan> {
        Some(match manifest::context(text, caret)? {
            Context::Name { prefix, .. } => Plan {
                incomplete: true,
                searches: prefix.len() >= 2,
            },
            Context::Version { .. } => Plan {
                incomplete: false,
                searches: false,
            },
        })
    }

    fn complete(&self, text: &str, caret: usize, network: Network, search: bool) -> Completion {
        self.complete_in(None, Path::new("/"), text, caret, network, search)
    }

    fn complete_at(
        &self,
        manifest: &Path,
        root: &Path,
        text: &str,
        caret: usize,
        network: Network,
        search: bool,
    ) -> Completion {
        self.complete_in(Some(manifest), root, text, caret, network, search)
    }
}

/// Whether a range reaches a version: for whoever asks without a survey.
pub fn accepts(range: &str, version: &str) -> Option<bool> {
    Some(Range::parse(range)?.matches(&Version::parse(version)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::tests::{config, write_npm_cache, Server, LEFT_PAD};
    use crate::registry::PUBLIC;

    fn cut(text: &str, r: &std::ops::Range<usize>) -> String {
        text.chars().skip(r.start).take(r.len()).collect()
    }

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn info(name: &str, latest: &str, versions: &[&str]) -> Lookup {
        let listed: Vec<String> = versions
            .iter()
            .map(|v| match v.strip_suffix('!') {
                Some(v) => format!(r#""{v}": {{"deprecated": "old"}}"#),
                None => format!(r#""{v}": {{}}"#),
            })
            .collect();
        let text = format!(
            r#"{{"name": "{name}", "dist-tags": {{"latest": "{latest}", "next": "9.0.0-rc.1"}},
                "versions": {{{}}}}}"#,
            listed.join(", ")
        );
        Lookup::Info(Arc::new(Package::parse(&text).unwrap()))
    }

    const TEXT: &str = r#"{
  "name": "fixture",
  "dependencies": {
    "fresh": "^2.1.0",
    "old": "^1.2",
    "none": "^7.0.0",
    "gone": "1.0.0",
    "tagged": "next",
    "badtag": "beta",
    "broken": "^^1",
    "local": "file:../local",
    "ws": "workspace:*",
    "alias": "npm:old@~1.0.0",
    "dead": "~0.9.0",
    "typing": "
  },
  "peerDependencies": {"old": ">=1"}
}
"#;

    fn lookups(name: &str) -> Lookup {
        match name {
            "fresh" => info("fresh", "2.3.0", &["2.1.0", "2.3.0"]),
            "old" | "none" => info(
                name,
                "3.0.1",
                &["1.0.0", "1.0.5", "1.2.0", "1.9.0", "3.0.1"],
            ),
            "tagged" | "badtag" => info(name, "1.0.0", &["1.0.0", "9.0.0-rc.1"]),
            "dead" => info("dead", "1.0.0", &["0.9.0!", "0.9.1!", "1.0.0"]),
            "gone" => Lookup::Missing,
            _ => Lookup::Unknown,
        }
    }

    #[test]
    fn hints_and_findings_from_what_the_registry_says() {
        let s = survey(TEXT, &Beside::of(None, None), lookups);
        let hints: Vec<(String, &str)> = s
            .hints
            .iter()
            .map(|h| {
                // The hint sits after the value's closing quote.
                let before: String = TEXT.chars().take(h.offset).collect();
                let line = before.rsplit('\n').next().unwrap().trim().to_string();
                (line, h.label.as_str())
            })
            .collect();
        assert_eq!(
            hints,
            [
                ("\"fresh\": \"^2.1.0\"".to_string(), "2.3.0"),
                ("\"old\": \"^1.2\"".to_string(), "1.9.0, latest: 3.0.1"),
                ("\"none\": \"^7.0.0\"".to_string(), "latest: 3.0.1"),
                ("\"tagged\": \"next\"".to_string(), "9.0.0-rc.1"),
                (
                    "\"alias\": \"npm:old@~1.0.0\"".to_string(),
                    "1.0.5, latest: 3.0.1"
                ),
                ("\"dead\": \"~0.9.0\"".to_string(), "0.9.1, latest: 1.0.0"),
                (
                    "\"peerDependencies\": {\"old\": \">=1\"".to_string(),
                    "3.0.1"
                ),
            ]
        );
        let findings: Vec<(String, &str, Severity, Option<String>)> = s
            .findings
            .iter()
            .map(|f| {
                (
                    cut(TEXT, &f.range),
                    f.message.as_str(),
                    f.severity,
                    f.fix
                        .as_ref()
                        .map(|(title, e)| format!("{title} -> {}", e.text)),
                )
            })
            .collect();
        let warn = Severity::Warning;
        assert_eq!(
            findings,
            [
                (
                    "\"^1.2\"".into(),
                    "A newer version of `old` is available: 3.0.1",
                    warn,
                    Some("Update version to 3.0.1 -> ^3.0".into())
                ),
                (
                    "\"^7.0.0\"".into(),
                    "No version of `none` matches \"^7.0.0\"",
                    warn,
                    Some("Update version to 3.0.1 -> ^3.0.1".into())
                ),
                (
                    "gone".into(),
                    "No package `gone` on the npm registry",
                    warn,
                    None
                ),
                (
                    "\"beta\"".into(),
                    "`badtag` has no tag \"beta\"",
                    warn,
                    None
                ),
                (
                    "\"^^1\"".into(),
                    "Invalid version range \"^^1\"",
                    Severity::Error,
                    None
                ),
                (
                    "\"npm:old@~1.0.0\"".into(),
                    "A newer version of `old` is available: 3.0.1",
                    warn,
                    Some("Update version to 3.0.1 -> npm:old@~3.0.1".into())
                ),
                (
                    "\"~0.9.0\"".into(),
                    "A newer version of `dead` is available: 1.0.0",
                    warn,
                    Some("Update version to 1.0.0 -> ~1.0.0".into())
                ),
            ]
        );
        // The fix replaces what is between the quotes.
        let (_, edit) = s.findings[0].fix.as_ref().unwrap();
        assert_eq!(cut(TEXT, &edit.range), "^1.2");
        // Nothing known: nothing said but what the text alone shows.
        let quiet = survey(TEXT, &Beside::of(None, None), |_| Lookup::Unknown);
        assert!(quiet.hints.is_empty());
        assert_eq!(quiet.findings.len(), 1);
        assert_eq!(quiet.findings[0].severity, Severity::Error);
    }

    #[test]
    fn every_match_deprecated_is_said() {
        let text = r#"{"dependencies": {"dead": "0.9.x"}}"#;
        let s = survey(text, &Beside::of(None, None), |_| {
            info("dead", "0.9.1", &["0.9.0!", "0.9.1!"])
        });
        assert_eq!(s.findings.len(), 1);
        assert_eq!(
            s.findings[0].message,
            "Every version of `dead` that matches \"0.9.x\" is deprecated"
        );
        assert_eq!(s.hints[0].label, "0.9.1");
    }

    #[test]
    fn the_bump_keeps_the_spelling() {
        let to = v("3.4.5");
        for (old, new) in [
            ("^1.2.3", "^3.4.5"),
            ("^1.2", "^3.4"),
            ("^1", "^3"),
            ("~1.2.3", "~3.4.5"),
            ("~1", "~3"),
            ("1.2.3", "3.4.5"),
            ("1.2", "3.4"),
            (">=1.2.0", ">=3.4.5"),
            ("=1.0.0", "=3.4.5"),
            ("v1.2.3", "3.4.5"),
            // Another shape: npm's default.
            ("1.x", "^3.4.5"),
            (">=1 <2", "^3.4.5"),
            ("1.0.0 - 1.5.0", "^3.4.5"),
            ("^1 || ^2", "^3.4.5"),
            ("*", "^3.4.5"),
            ("<2", "^3.4.5"),
        ] {
            assert_eq!(bumped(old, &to), new, "{old}");
        }
        assert_eq!(bumped("^1.2", &v("2.0.0-rc.1")), "^2.0.0-rc.1");
        assert_eq!(accepts("^1.2", "1.9.0"), Some(true));
        assert_eq!(accepts("latest", "1.9.0"), None);
    }

    /// What is installed and what the lock says, from real files: the
    /// hint is the version in use, and one outside its range is said.
    #[test]
    fn the_version_in_use_comes_from_node_modules_then_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let text = r#"{"dependencies": {"a": "^1.0.0", "b": "^2.0.0", "c": "^3.0.0", "d": "^4"},
            "devDependencies": {"e": "~5.0.0"}, "peerDependencies": {"a": "*"}}"#;
        std::fs::write(root.join("package.json"), text).unwrap();
        let put = |name: &str, version: &str| {
            let d = root.join("node_modules").join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(
                d.join("package.json"),
                format!(r#"{{"version": "{version}"}}"#),
            )
            .unwrap();
        };
        put("a", "1.4.0");
        put("b", "1.9.0");
        std::fs::write(
            root.join("package-lock.json"),
            r#"{"packages": {"node_modules/a": {"version": "1.0.0"},
                "node_modules/c": {"version": "3.1.0"}, "node_modules/e": {"version": "5.1.0"}}}"#,
        )
        .unwrap();
        let cache = tempfile::tempdir().unwrap();
        let help = NpmHelp::new(Registry::new(config(
            "http://127.0.0.1:9/",
            cache.path(),
            None,
        )));
        let s = help.survey_at(&root.join("package.json"), &root, text, None, Network::Off);
        let labels: Vec<&str> = s.hints.iter().map(|h| h.label.as_str()).collect();
        // Installed wins over the lock; `d` is in neither though
        // something is installed; the peer gets nothing.
        assert_eq!(
            labels,
            ["1.4.0", "1.9.0", "3.1.0", "not installed", "5.1.0"]
        );
        let messages: Vec<&str> = s.findings.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "The installed version of `b`, 1.9.0, does not match \"^2.0.0\"",
                "The version in package-lock.json of `e`, 5.1.0, does not match \"~5.0.0\"",
            ]
        );
        // Without a path there is nothing beside the text.
        assert!(help.survey(text, None, Network::Off).hints.is_empty());
        // A lock above the workspace's root is not its project's.
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("package.json"), text).unwrap();
        let s = help.survey_at(&sub.join("package.json"), &sub, text, None, Network::Off);
        let labels: Vec<&str> = s.hints.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "1.4.0",
                "1.9.0",
                "not installed",
                "not installed",
                "not installed"
            ]
        );
    }

    #[test]
    fn versions_complete_from_what_is_typed() {
        let Lookup::Info(pad) = Lookup::Info(Arc::new(Package::parse(LEFT_PAD).unwrap())) else {
            unreachable!()
        };
        let all = |typed: &str| -> Vec<String> {
            version_candidates(&pad, typed)
                .into_iter()
                .map(|(text, detail)| match detail {
                    Some(d) => format!("{text} ({d})"),
                    None => text,
                })
                .collect()
        };
        assert_eq!(
            all(""),
            [
                "^1.3.0 (latest)",
                "~1.3.0",
                "1.3.0",
                "latest (1.3.0)",
                "next (2.0.0-beta.1)",
                "^1.2.0",
                "^1.1.3",
                "^0.0.3"
            ]
        );
        // The deprecated 1.0.0 is never offered.
        assert_eq!(all("^1"), ["^1.3.0 (latest)", "^1.2.0", "^1.1.3"]);
        assert_eq!(all("~1.1"), ["~1.1.3"]);
        assert_eq!(all("0"), ["0.0.3"]);
        assert_eq!(all(">=2.0.0-"), [">=2.0.0-beta.1 (next)"]);
        assert_eq!(all("n"), ["next (2.0.0-beta.1)"]);
        assert!(all("^9").is_empty());
    }

    #[test]
    fn completion_through_the_seam_without_the_network() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (name, version) in [
            ("left-pad", "1.1.3"),
            ("@scope/left", "2.0.0"),
            ("right", "1.0.0"),
        ] {
            let d = root.join("node_modules").join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(
                d.join("package.json"),
                format!(r#"{{"version": "{version}"}}"#),
            )
            .unwrap();
        }
        let npm = tempfile::tempdir().unwrap();
        write_npm_cache(npm.path(), PUBLIC, "left-pad", LEFT_PAD);
        let cache = tempfile::tempdir().unwrap();
        let help: Arc<dyn Helper> = Arc::new(NpmHelp::new(Registry::new(Config {
            url: PUBLIC.into(),
            ..config("", cache.path(), Some(npm.path()))
        })));
        let file = root.join("package.json");
        // A name being typed, its quote closed by the editor's pair.
        let text = "{\"dependencies\": {\"right\": \"1\", \"left\"}}";
        let caret = text.find("left").unwrap() + 4;
        assert_eq!(
            help.plan(text, caret),
            Some(Plan {
                incomplete: true,
                searches: true
            })
        );
        let done = help.complete_at(
            &file,
            file.parent().unwrap(),
            text,
            caret,
            Network::Off,
            false,
        );
        assert_eq!(done.typed, "left");
        let rows: Vec<(&str, Option<&str>)> = done
            .items
            .iter()
            .map(|i| (i.label.as_str(), i.detail.as_deref()))
            .collect();
        // What starts with the typed text first; `right` is there already.
        assert_eq!(
            rows,
            [("left-pad", Some("1.1.3")), ("@scope/left", Some("2.0.0"))]
        );
        let first = &done.items[0];
        assert_eq!(first.insert, "left-pad\": \"$0\"");
        assert!(first.then_versions);
        // The name and its closing quote go.
        assert_eq!(cut(text, &first.replace), "left\"");
        // A name that has its version: the name alone.
        let renaming = "{\"dependencies\": {\"lef\": \"^1\"}}";
        let caret = renaming.find("lef").unwrap() + 3;
        let done = help.complete_at(
            &file,
            file.parent().unwrap(),
            renaming,
            caret,
            Network::Off,
            false,
        );
        assert_eq!(done.items[0].insert, "left-pad");
        assert!(!done.items[0].then_versions);
        assert_eq!(cut(renaming, &done.items[0].replace), "lef");

        // A version: from npm's own cache, the network off.
        let text = "{\"dependencies\": {\"left-pad\": \"\"}}";
        let caret = text.find("\"\"").unwrap() + 1;
        assert_eq!(
            help.plan(text, caret),
            Some(Plan {
                incomplete: false,
                searches: false
            })
        );
        let done = help.complete_at(
            &file,
            file.parent().unwrap(),
            text,
            caret,
            Network::Off,
            false,
        );
        let labels: Vec<&str> = done.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(&labels[..3], ["^1.3.0", "~1.3.0", "1.3.0"]);
        assert_eq!(done.items[0].detail.as_deref(), Some("latest"));
        assert_eq!(done.items[0].replace, caret..caret);
        // Nothing known of the registry's: what is installed.
        let text = "{\"dependencies\": {\"right\": \"\"}}";
        let caret = text.find("\"\"").unwrap() + 1;
        let done = help.complete_at(
            &file,
            file.parent().unwrap(),
            text,
            caret,
            Network::Off,
            false,
        );
        let labels: Vec<&str> = done.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["^1.0.0", "~1.0.0", "1.0.0"]);
        // Not a dependency table, an alias, a path: nothing.
        let text =
            "{\"scripts\": {\"dev\": \"\"}, \"dependencies\": {\"x\": \"npm:\", \"y\": \"file:\"}}";
        assert_eq!(help.plan(text, text.find("\"\"").unwrap() + 1), None);
        for needle in ["npm:", "file:"] {
            let caret = text.find(needle).unwrap() + needle.len();
            assert!(help
                .complete_at(
                    &file,
                    file.parent().unwrap(),
                    text,
                    caret,
                    Network::Off,
                    false
                )
                .items
                .is_empty());
        }
    }

    /// With lookups on: the registry is asked for the dependencies it may
    /// be asked about and for no other, and a name is searched.
    #[test]
    fn the_network_is_used_only_when_on_and_only_for_the_public_registrys() {
        let server = Server::start();
        server.route("/left-pad", 200, &[], LEFT_PAD);
        server.route(
            "/-/v1/search?text=left&size=20",
            200,
            &[],
            r#"{"objects": [{"package": {"name": "left-pad", "description": "String left pad"}}]}"#,
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join(".npmrc"),
            "@corp:registry=https://npm.corp.example/\n",
        )
        .unwrap();
        let text = r#"{"dependencies": {"left-pad": "^1.1.0", "@corp/secret": "^1.0.0",
            "local": "file:../x", "ws": "workspace:^"}}"#;
        let file = root.join("package.json");
        std::fs::write(&file, text).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let help = NpmHelp::new(Registry::new(config(&server.url, cache.path(), None)));
        let off = help.survey_at(&file, file.parent().unwrap(), text, None, Network::Off);
        assert!(off.hints.is_empty() && off.findings.is_empty());
        assert_eq!(server.count(), 0);
        let on = help.survey_at(&file, file.parent().unwrap(), text, None, Network::On);
        assert_eq!(on.hints.len(), 1);
        assert_eq!(on.hints[0].label, "1.3.0");
        let asked: Vec<String> = server
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        assert_eq!(
            asked,
            ["/left-pad"],
            "nothing of the scope with its own registry"
        );
        // The search, only when the caller allows it.
        let typing = "{\"dependencies\": {\"left";
        let caret = typing.chars().count();
        let quiet = help.complete_at(
            &file,
            file.parent().unwrap(),
            typing,
            caret,
            Network::On,
            false,
        );
        assert!(quiet.items.is_empty());
        assert_eq!(server.count(), 1);
        let found = help.complete_at(
            &file,
            file.parent().unwrap(),
            typing,
            caret,
            Network::On,
            true,
        );
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].label, "left-pad");
        assert_eq!(found.items[0].detail.as_deref(), Some("String left pad"));
        assert_eq!(found.items[0].insert, "left-pad\": \"$0\"");
        // A scope of another registry's is not sent to the search.
        let corp = "{\"dependencies\": {\"@corp/se";
        let n = server.count();
        let _ = help.complete_at(
            &file,
            file.parent().unwrap(),
            corp,
            corp.chars().count(),
            Network::On,
            true,
        );
        assert_eq!(server.count(), n);
        assert_eq!(HELP.lookups_key, "weep.npm.registryLookups");
        assert_eq!(HELP.build_tool, "npm");
    }
}
