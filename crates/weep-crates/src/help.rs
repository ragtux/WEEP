//! Help in a build tool's manifest, behind one seam (`docs/roadmap.md`,
//! M12): a [`Help`] is found by the build tool's name in the language table
//! and opens a [`Helper`], which holds its registry and answers what the
//! editor asks of any manifest: the hints and findings of a text
//! ([`Helper::survey`]) and the completion at a caret ([`Helper::plan`],
//! [`Helper::complete`]). The app keeps one helper per build tool and
//! knows nothing of what is behind it; cargo's ([`CratesIo`]: this crate's
//! `survey` and `complete` over the crates.io [`Registry`]) is the first,
//! and a second registry stands beside it as another row of [`helps`].

use crate::complete::{self, Item, Need};
use crate::registry::{Config, Network, Registry};
use crate::survey::{self, lookup_with, Survey};
use crate::{context, name_candidates, Lockfile};
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Help in a build tool's manifest, by the name the language table gives
/// the build tool (`weep_lang::Language::build_tool`; the manifests' file
/// names are the row's `manifests`).
#[derive(Clone, Copy, Debug)]
pub struct Help {
    /// The table's name for the build tool.
    pub build_tool: &'static str,
    /// The file beside a manifest, or in a folder above it, that says
    /// which versions were resolved.
    pub lock_file: &'static str,
    /// The folder of its registry's answers under WEEP's cache folder.
    pub cache: &'static str,
    /// The settings key that lets it ask its registry over the network
    /// (rule 4 of admission: off unless the user turns it on).
    pub lookups_key: &'static str,
    /// The chars after which a manifest's view asks for completion by
    /// itself.
    pub triggers: &'static [char],
    /// Its helper, with the registry's cache in the given folder.
    pub open: fn(&Path) -> Arc<dyn Helper>,
}

/// What the editor asks about a manifest's text. Every position is a char
/// offset. Each call may block (a disk cache, the network when allowed):
/// call it off the UI thread.
pub trait Helper: Send + Sync {
    /// The hints and findings of a manifest. `lock` is the text of the
    /// lock file that covers it.
    fn survey(&self, text: &str, lock: Option<&str>, network: Network) -> Survey;

    /// What completion at `caret` will do; `None` where there is nothing
    /// to complete. Does not block.
    fn plan(&self, text: &str, caret: usize) -> Option<Plan>;

    /// The completion at `caret`. `search` allows the registry's search
    /// by name over the network ([`Plan::searches`]).
    fn complete(&self, text: &str, caret: usize, network: Network, search: bool) -> Completion;

    /// [`Helper::survey`] for the manifest at `manifest` in the workspace
    /// on `root`, for a helper that reads what lies beside it (the
    /// installed packages, whichever lock file its package manager wrote),
    /// never above `root`. The web pack widened the seam by this: cargo's
    /// needs the text alone.
    fn survey_at(
        &self,
        _manifest: &Path,
        _root: &Path,
        text: &str,
        lock: Option<&str>,
        network: Network,
    ) -> Survey {
        self.survey(text, lock, network)
    }

    /// [`Helper::complete`] for the manifest at `manifest` in the
    /// workspace on `root`.
    fn complete_at(
        &self,
        _manifest: &Path,
        _root: &Path,
        text: &str,
        caret: usize,
        network: Network,
        search: bool,
    ) -> Completion {
        self.complete(text, caret, network, search)
    }

    /// The text the popup matches what is typed against, for an item's
    /// label (a registry that reads `-` and `_` alike says so here).
    fn filter_text(&self, label: &str, _typed: &str) -> String {
        label.to_string()
    }
}

/// What a completion will do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The items come from lists cut short: typing on asks again.
    pub incomplete: bool,
    /// With the network on, the registry is searched by what is typed, so
    /// the request waits for a pause in the typing.
    pub searches: bool,
}

/// A completion's items, and what was typed of the name they complete.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completion {
    pub typed: String,
    pub items: Vec<Item>,
}

/// Every manifest help WEEP has.
pub fn helps() -> &'static [Help] {
    static HELPS: [Help; 1] = [Help {
        build_tool: "cargo",
        lock_file: "Cargo.lock",
        cache: "crates-io",
        lookups_key: "weep.cargo.registryLookups",
        triggers: &['"', '.', '-', '[', ','],
        open: open_crates_io,
    }];
    &HELPS
}

/// The manifest help of the build tool with this name.
pub fn help(build_tool: &str) -> Option<&'static Help> {
    helps().iter().find(|h| h.build_tool == build_tool)
}

fn open_crates_io(cache: &Path) -> Arc<dyn Helper> {
    Arc::new(CratesIo::new(Registry::new(Config::new(cache))))
}

/// `Cargo.toml` help over crates.io.
pub struct CratesIo {
    registry: Registry,
    /// The crate names in cargo's cache, read once.
    local_names: OnceLock<Vec<String>>,
}

impl CratesIo {
    pub fn new(registry: Registry) -> CratesIo {
        CratesIo {
            registry,
            local_names: OnceLock::new(),
        }
    }
}

impl Helper for CratesIo {
    fn survey(&self, text: &str, lock: Option<&str>, network: Network) -> Survey {
        let lock = lock.map(Lockfile::parse);
        survey::survey(text, lock.as_ref(), lookup_with(&self.registry, network))
    }

    fn plan(&self, text: &str, caret: usize) -> Option<Plan> {
        let need = complete::need(&context(text, caret)?);
        Some(Plan {
            incomplete: matches!(need, Need::Names(_)),
            searches: matches!(&need, Need::Names(p) if p.len() >= 2),
        })
    }

    fn complete(&self, text: &str, caret: usize, network: Network, search: bool) -> Completion {
        let Some(ctx) = context(text, caret) else {
            return Completion::default();
        };
        match complete::need(&ctx) {
            Need::Names(prefix) => {
                let local = self.local_names.get_or_init(|| {
                    self.registry
                        .config()
                        .cargo_home
                        .as_deref()
                        .map(crate::index::cargo_cached_names)
                        .unwrap_or_default()
                });
                let net = if search { network } else { Network::Off };
                let hits = self.registry.search(&prefix, 20, net).unwrap_or_default();
                let names = name_candidates(&prefix, local, &hits, 60);
                let data = complete::Data {
                    names: &names,
                    info: None,
                };
                Completion {
                    items: complete::items(text, &ctx, data),
                    typed: prefix,
                }
            }
            Need::Crate(name) => {
                let info = self
                    .registry
                    .crate_info(&name, network)
                    .ok()
                    .and_then(|f| f.info);
                let data = complete::Data {
                    names: &[],
                    info: info.as_deref(),
                };
                Completion {
                    typed: String::new(),
                    items: complete::items(text, &ctx, data),
                }
            }
            Need::Nothing => Completion {
                typed: String::new(),
                items: complete::items(text, &ctx, complete::Data::default()),
            },
        }
    }

    /// `serde-j` must find `serde_json`, which cargo reads alike.
    fn filter_text(&self, label: &str, typed: &str) -> String {
        match label.get(..typed.len()) {
            Some(head) if head.replace('-', "_") == typed.replace('-', "_") => {
                format!("{typed}{}", &label[typed.len()..])
            }
            _ => label.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survey::{Annotation, Finding, Severity};
    use std::time::Duration;

    #[test]
    fn manifest_help_is_found_by_the_build_tools_name() {
        let cargo = help("cargo").unwrap();
        assert_eq!(cargo.lock_file, "Cargo.lock");
        assert_eq!(cargo.cache, "crates-io");
        assert_eq!(cargo.lookups_key, "weep.cargo.registryLookups");
        assert!(cargo.triggers.contains(&'"'));
        assert!(help("npm").is_none());
    }

    fn offline(cache: &Path, home: &Path) -> CratesIo {
        // An address nothing listens on: a request would fail, not hang.
        let url = "http://127.0.0.1:9/".to_string();
        CratesIo::new(Registry::new(Config {
            index_url: url.clone(),
            api_url: format!("{url}api/v1/"),
            cache_dir: cache.into(),
            cargo_home: Some(home.into()),
            ttl: Duration::from_secs(60),
            timeout: Duration::from_secs(1),
            search_interval: Duration::ZERO,
        }))
    }

    #[test]
    fn cargos_helper_answers_through_the_seam() {
        let cache = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let helper = offline(cache.path(), home.path());
        let text = "[dependencies]\nserde = \"1\"\nbad = \"not a version\"\n\n[package]\nna";
        // Nothing cached and no network: no hint, but what the text alone
        // says is found.
        let s = helper.survey(text, None, Network::Off);
        assert!(s.hints.is_empty());
        assert_eq!(s.findings.len(), 1);
        assert!(s.findings[0].message.starts_with("Invalid version"));
        // A fixed list needs no lookup; a name does and is cut short.
        let end = text.chars().count();
        assert_eq!(
            helper.plan(text, end),
            Some(Plan {
                incomplete: false,
                searches: false
            })
        );
        let keys = helper.complete(text, end, Network::Off, false);
        assert!(keys.items.iter().any(|i| i.label == "name"));
        let typing = "[dependencies]\nser";
        let at = typing.chars().count();
        assert_eq!(
            helper.plan(typing, at),
            Some(Plan {
                incomplete: true,
                searches: true
            })
        );
        assert_eq!(
            helper.complete(typing, at, Network::Off, false).typed,
            "ser"
        );
        assert_eq!(helper.filter_text("serde_json", "serde-j"), "serde-json");
        assert_eq!(helper.filter_text("tokio", "ser"), "tokio");
    }

    /// A second registry, small enough to live in a test: a manifest of
    /// `name = version` lines against a table of latest versions. It
    /// answers the same questions with nothing of cargo's behind it.
    struct Pinned(&'static [(&'static str, &'static str)]);

    impl Pinned {
        fn lines(text: &str) -> impl Iterator<Item = (usize, &str, &str)> {
            let mut at = 0;
            text.lines().filter_map(move |line| {
                let start = at;
                at += line.chars().count() + 1;
                let (name, version) = line.split_once(" = ")?;
                Some((start, name, version))
            })
        }
    }

    impl Helper for Pinned {
        fn survey(&self, text: &str, lock: Option<&str>, _: Network) -> Survey {
            let mut out = Survey::default();
            for (start, name, version) in Self::lines(text) {
                let end = start + name.chars().count() + 3 + version.chars().count();
                match self.0.iter().find(|(n, _)| *n == name) {
                    Some((_, latest)) if *latest != version => out.hints.push(Annotation {
                        offset: end,
                        label: format!("latest {latest}"),
                    }),
                    Some(_) => {}
                    None => out.findings.push(Finding {
                        range: start..start + name.chars().count(),
                        message: format!("No package `{name}`"),
                        severity: Severity::Warning,
                        fix: None,
                    }),
                }
            }
            if let Some(lock) = lock {
                out.hints.push(Annotation {
                    offset: 0,
                    label: format!("locked: {}", lock.trim()),
                });
            }
            out
        }

        fn plan(&self, text: &str, caret: usize) -> Option<Plan> {
            (caret == text.chars().count()).then_some(Plan {
                incomplete: false,
                searches: false,
            })
        }

        fn complete(&self, text: &str, caret: usize, _: Network, _: bool) -> Completion {
            let typed = text.lines().last().unwrap_or("").to_string();
            let from = caret - typed.chars().count();
            Completion {
                items: self
                    .0
                    .iter()
                    .filter(|(name, _)| name.starts_with(&typed))
                    .map(|(name, latest)| Item {
                        label: name.to_string(),
                        insert: format!("{name} = {latest}$0"),
                        detail: None,
                        replace: from..caret,
                        then_versions: false,
                    })
                    .collect(),
                typed,
            }
        }
    }

    #[test]
    fn a_second_registry_stands_beside_it() {
        let helpers: Vec<(&str, Arc<dyn Helper>)> = vec![
            (
                "pinned",
                Arc::new(Pinned(&[("left", "2.0"), ("right", "1.1")])),
            ),
            ("cargo", {
                let dir = tempfile::tempdir().unwrap();
                Arc::new(offline(dir.path(), dir.path()))
            }),
        ];
        let pinned = &helpers[0].1;
        let text = "left = 1.0\nright = 1.1\nup = 3\nri";
        let s = pinned.survey(text, Some("left 1.0\n"), Network::Off);
        let hints: Vec<(usize, &str)> = s
            .hints
            .iter()
            .map(|h| (h.offset, h.label.as_str()))
            .collect();
        assert_eq!(hints, [(10, "latest 2.0"), (0, "locked: left 1.0")]);
        assert_eq!(s.findings.len(), 1);
        assert_eq!(s.findings[0].range, 23..25);
        let end = text.chars().count();
        assert!(pinned.plan(text, end).is_some() && pinned.plan(text, 0).is_none());
        let done = pinned.complete(text, end, Network::Off, false);
        assert_eq!(done.typed, "ri");
        assert_eq!(done.items.len(), 1);
        assert_eq!(done.items[0].insert, "right = 1.1$0");
        assert_eq!(done.items[0].replace, end - 2..end);
        // The default: the label is what the popup matches.
        assert_eq!(pinned.filter_text("right", "ri"), "right");
        // Each manifest is asked of its own helper, by the same calls.
        for (_, helper) in &helpers {
            let _ = helper.survey("", None, Network::Off);
        }
    }
}
