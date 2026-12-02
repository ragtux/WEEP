//! Answers about a dependency from its crate's versions: the latest, the latest its
//! requirement accepts, whether it is outdated, the features on offer, completion candidates,
//! and the edit that moves a requirement to the latest version.
//!
//! Requirements are matched by the `semver` crate, which is what cargo matches with: a bare
//! `1.2` is `^1.2`, a pre-release matches only a comparator that names a pre-release of the
//! same `major.minor.patch`, and cargo never picks a yanked version for a new resolution.

use crate::index::{CrateInfo, Release};
use crate::manifest::Dependency;
use semver::{Op, Version, VersionReq};
use std::ops::Range;

/// A requirement as cargo reads it (surrounding blanks ignored).
pub fn requirement(text: &str) -> Result<VersionReq, semver::Error> {
    VersionReq::parse(text.trim())
}

impl CrateInfo {
    /// The newest version that is not yanked: the newest stable one, or the newest
    /// pre-release when the crate has no stable version.
    pub fn latest(&self) -> Option<&Release> {
        let live = || self.releases.iter().rev().filter(|r| !r.yanked);
        live()
            .find(|r| r.version.pre.is_empty())
            .or_else(|| live().next())
    }

    /// The newest version that is not yanked and that `req` accepts.
    pub fn latest_matching(&self, req: &VersionReq) -> Option<&Release> {
        self.releases
            .iter()
            .rev()
            .find(|r| !r.yanked && req.matches(&r.version))
    }

    pub fn release(&self, version: &Version) -> Option<&Release> {
        self.releases.iter().find(|r| &r.version == version)
    }

    /// The versions that are not yanked, newest first.
    pub fn live_newest_first(&self) -> impl Iterator<Item = &Release> {
        self.releases.iter().rev().filter(|r| !r.yanked)
    }
}

/// What is wrong with a requirement, if anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The requirement does not parse (the message is semver's).
    Invalid(String),
    /// No published version matches (`CrateVersionInvalid` in RustRover).
    NoMatch,
    /// Only yanked versions match: a fresh resolution fails.
    OnlyYanked,
    /// A newer version exists that the requirement does not accept
    /// (`NewCrateVersionAvailable`).
    Outdated,
}

/// A requirement checked against a crate's versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// [`CrateInfo::latest`].
    pub latest: Option<Version>,
    /// The newest version the requirement accepts and cargo would pick.
    pub compatible: Option<Version>,
    pub problem: Option<Problem>,
}

/// Checks a requirement's text against a crate's versions.
pub fn check(requirement_text: &str, info: &CrateInfo) -> Check {
    let latest = info.latest().map(|r| r.version.clone());
    let req = match requirement(requirement_text) {
        Ok(r) => r,
        Err(e) => {
            return Check {
                latest,
                compatible: None,
                problem: Some(Problem::Invalid(e.to_string())),
            }
        }
    };
    let compatible = info.latest_matching(&req).map(|r| r.version.clone());
    let problem = match (&compatible, &latest) {
        (None, _) if info.releases.iter().any(|r| req.matches(&r.version)) => {
            Some(Problem::OnlyYanked)
        }
        (None, _) => Some(Problem::NoMatch),
        (Some(c), Some(l)) if l > c && !req.matches(l) => Some(Problem::Outdated),
        _ => None,
    };
    Check {
        latest,
        compatible,
        problem,
    }
}

/// An edit of a manifest's text: a char range and what replaces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// The requirement text that accepts `to`, spelled like `old`: the same operator and as many
/// parts as it had (`0.4` becomes `1.0`, `^1` becomes `^2`, `~1.2.3` becomes `~2.0.1`). A
/// requirement of another shape (`>=1, <2`, `*`, a pre-release) becomes the full version.
pub fn bumped(old: &str, to: &Version) -> String {
    let full = to.to_string();
    let Ok(req) = requirement(old) else {
        return full;
    };
    let [c] = req.comparators.as_slice() else {
        return full;
    };
    if !c.pre.is_empty() || !to.pre.is_empty() {
        return full;
    }
    let op = match c.op {
        Op::Caret | Op::Tilde | Op::Exact => {
            let t = old.trim_start();
            let ops = t.len() - t.trim_start_matches(['^', '~', '=']).len();
            &t[..ops]
        }
        _ => return full,
    };
    let parts = 1 + usize::from(c.minor.is_some()) + usize::from(c.patch.is_some());
    let number = match parts {
        1 => to.major.to_string(),
        2 => format!("{}.{}", to.major, to.minor),
        _ => format!("{}.{}.{}", to.major, to.minor, to.patch),
    };
    let text = format!("{op}{number}");
    // `0` would not move `0.3` users to `0.4`, nor `1` keep `1.2` from accepting `1.1`:
    // if fewer parts change what is accepted below `to`, keep them all.
    match requirement(&text) {
        Ok(r) if r.matches(to) && (parts == 3 || to.major > 0 || parts == 2 && to.minor > 0) => {
            text
        }
        _ => format!("{op}{full}"),
    }
}

/// The edit that makes a dependency's requirement accept `to`: its version string's content
/// replaced. `None` when it has no version string.
pub fn bump(dependency: &Dependency, to: &Version) -> Option<Edit> {
    let v = dependency.version.as_ref()?;
    Some(Edit {
        range: v.range.clone(),
        text: bumped(&v.value, to),
    })
}

/// Version candidates for a requirement being typed, newest first, yanked ones left out. The
/// operator typed (`^`, `~`, `=`, `>=`, ..) stays in front of each; what follows it filters
/// by prefix.
pub fn version_candidates(info: &CrateInfo, typed: &str) -> Vec<String> {
    let t = typed.trim_start();
    let digits = t.trim_start_matches(['^', '~', '=', '<', '>', ' ']);
    let op = &t[..t.len() - digits.len()];
    info.live_newest_first()
        .map(|r| r.version.to_string())
        .filter(|v| v.starts_with(digits))
        .map(|v| format!("{op}{v}"))
        .collect()
}

/// Feature candidates: the release's features starting with `typed`, without those already
/// listed, in name order.
pub fn feature_candidates(release: &Release, typed: &str, present: &[String]) -> Vec<String> {
    release
        .feature_names()
        .filter(|f| f.starts_with(typed) && !present.iter().any(|p| p == f))
        .map(str::to_string)
        .collect()
}

/// The release a dependency's features come from: the newest its requirement accepts, else the
/// latest.
pub fn release_for<'a>(info: &'a CrateInfo, requirement_text: Option<&str>) -> Option<&'a Release> {
    requirement_text
        .and_then(|t| requirement(t).ok())
        .and_then(|r| info.latest_matching(&r))
        .or_else(|| info.latest())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{parse_index, tests::SEMVER};
    use std::collections::BTreeMap;

    /// A crate with these versions; a trailing `!` marks a yanked one.
    fn info(versions: &[&str]) -> CrateInfo {
        let mut releases: Vec<Release> = versions
            .iter()
            .map(|v| Release {
                version: Version::parse(v.trim_end_matches('!')).unwrap(),
                yanked: v.ends_with('!'),
                features: BTreeMap::new(),
                rust_version: None,
            })
            .collect();
        releases.sort_by(|a, b| a.version.cmp(&b.version));
        CrateInfo {
            name: "x".into(),
            releases,
        }
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn matching_as_cargo_does() {
        let crate_ = info(&[
            "0.1.0",
            "0.1.5",
            "0.2.0",
            "0.2.3!",
            "1.0.0-alpha.1",
            "1.0.0",
            "1.2.0",
            "1.2.7",
            "1.3.0-beta.2",
            "2.0.0!",
            "1.9.9",
        ]);
        // requirement, newest accepted (not yanked), or "-"
        let table = [
            ("0.1", "0.1.5"),
            ("0.1.0", "0.1.5"),
            ("^0.1.0", "0.1.5"),
            ("=0.1.0", "0.1.0"),
            ("~0.1", "0.1.5"),
            ("0.2", "0.2.0"), // 0.2.3 is yanked
            ("0.2.3", "-"),   // only a yanked version matches
            ("0", "0.2.0"),
            ("1", "1.9.9"),
            ("1.0", "1.9.9"),
            ("1.2", "1.9.9"), // caret: anything below 2
            ("~1.2", "1.2.7"),
            ("~1.2.3", "1.2.7"),
            ("=1.2.0", "1.2.0"),
            (">=1.2, <1.3", "1.2.7"),
            (">=1.0.0", "1.9.9"), // 2.0.0 is yanked
            ("<1", "0.2.0"),
            ("*", "1.9.9"),
            ("1.*", "1.9.9"),
            ("1.2.*", "1.2.7"),
            ("  1.2  ", "1.9.9"),
            // A pre-release matches only a comparator naming the same major.minor.patch.
            ("1.0.0-alpha.1", "1.9.9"),
            ("=1.0.0-alpha.1", "1.0.0-alpha.1"),
            ("~1.3.0-beta.1", "1.3.0-beta.2"),
            ("1.3.0-beta.1", "1.9.9"),
            ("3", "-"),
        ];
        for (req, want) in table {
            let r = requirement(req).unwrap();
            let got = crate_
                .latest_matching(&r)
                .map_or("-".to_string(), |r| r.version.to_string());
            assert_eq!(got, want, "{req}");
        }
        assert!(requirement("1.2.3.4").is_err());
        assert!(requirement("^").is_err());
        assert!(requirement("").is_err());
    }

    #[test]
    fn latest_skips_yanked_and_prereleases() {
        assert_eq!(
            info(&["1.0.0", "1.1.0", "2.0.0!"])
                .latest()
                .unwrap()
                .version,
            v("1.1.0")
        );
        assert_eq!(
            info(&["1.0.0", "2.0.0-rc.1"]).latest().unwrap().version,
            v("1.0.0")
        );
        assert_eq!(
            info(&["0.1.0-a", "0.1.0-b"]).latest().unwrap().version,
            v("0.1.0-b")
        );
        assert_eq!(info(&["1.0.0!"]).latest(), None);
    }

    #[test]
    fn checks() {
        let c = info(&["0.4.8", "1.0.0", "1.0.19", "2.0.0-rc.1", "0.9.0!"]);
        let check_ = |r: &str| check(r, &c);
        let ok = check_("1");
        assert_eq!(ok.problem, None);
        assert_eq!(ok.latest, Some(v("1.0.19")));
        assert_eq!(ok.compatible, Some(v("1.0.19")));
        let old = check_("0.4");
        assert_eq!(old.problem, Some(Problem::Outdated));
        assert_eq!(old.compatible, Some(v("0.4.8")));
        assert_eq!(check_("=1.0.0").problem, Some(Problem::Outdated));
        assert_eq!(check_(">=0.4").problem, None);
        assert_eq!(check_("5").problem, Some(Problem::NoMatch));
        assert_eq!(check_("0.9").problem, Some(Problem::OnlyYanked));
        assert!(matches!(check_("1.x.y").problem, Some(Problem::Invalid(_))));
        // A requirement on the pre-release is ahead of the latest stable: not outdated.
        assert_eq!(check_("2.0.0-rc.1").problem, None);
    }

    #[test]
    fn bumps_keep_the_spelling() {
        let table = [
            ("0.4", "1.0.19", "1.0"),
            ("1", "2.3.4", "2"),
            ("1.0", "2.3.4", "2.3"),
            ("1.0.0", "2.3.4", "2.3.4"),
            ("^1.0", "2.3.4", "^2.3"),
            ("~1.2.3", "2.0.1", "~2.0.1"),
            ("=1.2.3", "2.0.1", "=2.0.1"),
            ("0.3", "0.4.2", "0.4"),
            ("0", "0.4.2", "0.4.2"),
            ("0.0", "0.0.7", "0.0.7"),
            (">=1, <2", "2.1.0", "2.1.0"),
            ("*", "2.1.0", "2.1.0"),
            ("1.0.0-rc.1", "1.0.0", "1.0.0"),
            ("1.2", "2.0.0-rc.1", "2.0.0-rc.1"),
            ("junk", "1.0.0", "1.0.0"),
        ];
        for (old, to, want) in table {
            let got = bumped(old, &v(to));
            assert_eq!(got, want, "{old} -> {to}");
            assert!(
                requirement(&got).unwrap().matches(&v(to)),
                "{got} accepts {to}"
            );
        }
    }

    #[test]
    fn bump_edit() {
        let text = "[dependencies]\nitoa = { version = \"0.4\" }\n";
        let m = crate::manifest::Manifest::parse(text);
        let e = bump(&m.dependencies[0], &v("1.0.19")).unwrap();
        assert_eq!(e.text, "1.0");
        let mut chars: Vec<char> = text.chars().collect();
        chars.splice(e.range.clone(), e.text.chars());
        let after: String = chars.into_iter().collect();
        assert_eq!(after, "[dependencies]\nitoa = { version = \"1.0\" }\n");
    }

    #[test]
    fn candidates() {
        let s = parse_index(SEMVER).unwrap();
        assert_eq!(
            version_candidates(&s, ""),
            ["1.0.28", "1.0.27", "1.0.0-rc.1", "0.9.0"]
        );
        assert_eq!(version_candidates(&s, "1.0.2"), ["1.0.28", "1.0.27"]);
        assert_eq!(version_candidates(&s, "^0"), ["^0.9.0"]);
        assert_eq!(version_candidates(&s, "=1.0.27"), ["=1.0.27"]);
        let latest = s.latest().unwrap();
        assert_eq!(latest.version, v("1.0.28"));
        assert_eq!(
            feature_candidates(latest, "", &["std".into()]),
            ["default", "serde"]
        );
        assert_eq!(feature_candidates(latest, "s", &[]), ["serde", "std"]);
        let old = release_for(&s, Some("0.9")).unwrap();
        assert_eq!(feature_candidates(old, "", &[]), ["ci", "default", "serde"]);
        assert_eq!(release_for(&s, Some("bad")).unwrap().version, v("1.0.28"));
        assert_eq!(release_for(&s, None).unwrap().version, v("1.0.28"));
    }
}
