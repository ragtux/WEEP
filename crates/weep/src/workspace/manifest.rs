//! The crates lane's side of the workspace (M9, `docs/rust-tools.md`):
//! a `Cargo.toml`'s completion (crate names, versions, features, keys,
//! table headers), the hint after each crates.io dependency's version, and
//! the warnings on an outdated, unmatched or unknown one with the fix that
//! updates it, all through `weep-crates`. No language server serves a
//! manifest, so these come in beside Smart Mode's requests.
//!
//! The hooks the shared files call:
//!
//! - `Workspace::manifest_document_opened`, from `document_for`
//!   (`workspace.rs`): a manifest's document is watched; each change asks
//!   for its hints and findings again (debounced).
//! - `Workspace::manifest_editor_created`, from `smart_editor_created`
//!   (`workspace/smart.rs`): a manifest's view gets the completion popup
//!   and its trigger chars, and this module subscribes to its events
//!   (completion, the problem card's fixes, an accepted name).
//! - `Workspace::manifest_completion`, from `on_smart_editor_event`: says
//!   the view is a manifest's, so no server is asked; the subscription
//!   answers.
//!
//! The network (decision 4): crates.io is asked only while
//! `weep.cargo.registryLookups` is true ([`network`]). Off (the default),
//! every answer comes from WEEP's cache of earlier lookups and from cargo's
//! own cache of the index under `$CARGO_HOME`, which is read, never
//! written. All lookups run on the background executor.
//!
//! Where it draws: the hints are the document's inlay hints and the
//! findings its problems (`Document::set_inlay_hints`, `set_diagnostics`,
//! with the parser's errors kept beside them), so both skins show them as
//! they show a server's; completion is the editor's popup.
//!
//! M11: which files are manifests with help is the language table's to
//! say (`pack::manifest_help`: a row's `manifests` and `build_tool`, the
//! help found by the build tool's name in `weep_crates::help`). What the
//! help works out is asked of `weep-crates` as before, the only one.

use super::*;
use crate::document::{DocumentEvent, Problem, Severity};
use crate::editor::smart::Candidate;
use gpui::{Subscription, Task, WeakEntity};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use weep_crates::complete::{self, Need};
use weep_crates::survey::{self, lookup_with, Finding, Survey};
use weep_crates::{context, name_candidates, Config, Lockfile, Network, Registry};
use weep_lsp::inlay::{Hint, Side};
use weep_lsp::lsp_types::{self as lsp, CompletionItem, CompletionItemLabelDetails};

/// The command an accepted crate name carries: ask for its version next.
const VERSIONS_COMMAND: &str = "weep.crates.versions";
/// The chars after which a manifest's view asks for completion by itself.
const TRIGGERS: [char; 5] = ['"', '.', '-', '[', ','];
/// How long after the last edit a manifest's hints are worked out again.
const SURVEY_DELAY: Duration = Duration::from_millis(400);
/// How long typing must pause before a name is searched on crates.io.
const SEARCH_DELAY: Duration = Duration::from_millis(300);

/// The workspace's side of the manifests' completion and hints.
#[derive(Default)]
pub(super) struct ManifestState {
    /// Made on first use, with its cache under WEEP's cache folder.
    registry: Option<Registry>,
    docs: Vec<Watched>,
    editors: Vec<(WeakEntity<EditorView>, Subscription)>,
    /// The crate names in cargo's cache, read once in the background.
    local_names: Arc<OnceLock<Vec<String>>>,
    /// Bumped by each completion request; a slower answer to an older one
    /// is dropped.
    completion_epoch: Arc<AtomicU64>,
    settings_watch: Option<Subscription>,
}

/// A manifest's document and what was last shown on it.
struct Watched {
    doc: WeakEntity<Document>,
    _events: Subscription,
    _observe: Subscription,
    epoch: u64,
    task: Option<Task<()>>,
    /// The findings shown, at the buffer version they were worked out at.
    findings: (u64, Vec<Finding>),
    /// How many hints were handed to the document.
    hints: usize,
}

/// Whether `path` names a manifest this lane helps in: one of a build
/// tool the language table names (`manifests`, `build_tool`) that has
/// manifest help (`pack::manifest_help`; cargo's `Cargo.toml`).
pub(super) fn is_manifest(path: &Path) -> bool {
    crate::pack::manifest_help(path).is_some()
}

/// The network a lookup may use: on only while the user turned
/// `weep.cargo.registryLookups` on.
pub(super) fn network(settings: &weep_settings::Settings) -> Network {
    if settings.weep_cargo_registry_lookups() {
        Network::On
    } else {
        Network::Off
    }
}

/// WEEP's cache folder for crates.io answers: `weep/crates-io` under
/// `%LOCALAPPDATA%` on Windows, `~/Library/Caches` on macOS, else
/// `$XDG_CACHE_HOME` or `~/.cache`.
fn cache_dir(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let home = || {
        var("HOME")
            .or_else(|| var("USERPROFILE"))
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("LOCALAPPDATA").map(PathBuf::from).or_else(home)?
    } else if cfg!(target_os = "macos") {
        home()?.join("Library").join("Caches")
    } else {
        var("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".cache")))?
    };
    Some(base.join("weep").join("crates-io"))
}

/// The lock file that covers a manifest (`Cargo.lock`, as its build
/// tool's help names it): beside it, or in the nearest folder above (a
/// workspace's).
fn lock_for(manifest: &Path) -> Option<Lockfile> {
    let name = crate::pack::manifest_help(manifest)?.lock_file;
    manifest.ancestors().skip(1).find_map(|dir| {
        let text = std::fs::read_to_string(dir.join(name)).ok()?;
        Some(Lockfile::parse(&text))
    })
}

/// A survey's hints as inlay hints, after each version string.
fn hints(survey: &Survey) -> Vec<Hint> {
    survey
        .hints
        .iter()
        .map(|h| Hint {
            offset: h.offset,
            label: h.label.clone(),
            side: Side::Previous,
            padding_left: true,
            padding_right: false,
        })
        .collect()
}

fn problem(f: &Finding) -> Problem {
    Problem {
        range: f.range.clone(),
        message: f.message.clone(),
        severity: match f.severity {
            survey::Severity::Error => Severity::Error,
            survey::Severity::Warning => Severity::Warning,
        },
        unused: false,
        deprecated: false,
        diagnostic: None,
    }
}

/// The editor's candidates for completion items: each replaces its range
/// with its snippet, keeps the items' order on equal scores, and an
/// accepted crate name asks for its version.
fn candidates(items: Vec<complete::Item>, typed: &str) -> Vec<Candidate> {
    items
        .into_iter()
        .enumerate()
        .map(|(i, it)| {
            // The editor matches what is typed against the filter text:
            // `serde-j` must find `serde_json`, which cargo reads alike.
            let filter = match it.label.get(..typed.len()) {
                Some(head) if head.replace('-', "_") == typed.replace('-', "_") => {
                    format!("{typed}{}", &it.label[typed.len()..])
                }
                _ => it.label.clone(),
            };
            Candidate {
                item: CompletionItem {
                    label: it.label,
                    label_details: it.detail.map(|d| CompletionItemLabelDetails {
                        detail: None,
                        description: Some(d),
                    }),
                    sort_text: Some(format!("{i:05}")),
                    filter_text: Some(filter),
                    insert_text: Some(it.insert),
                    insert_text_format: Some(lsp::InsertTextFormat::SNIPPET),
                    command: it.then_versions.then(|| lsp::Command {
                        title: String::new(),
                        command: VERSIONS_COMMAND.into(),
                        arguments: None,
                    }),
                    ..Default::default()
                },
                server: None,
                replace: Some(it.replace),
                additional: Vec::new(),
            }
        })
        .collect()
}

/// A char offset moved through edits.
fn moved(edits: &[weep_text::Edit], offset: usize) -> usize {
    edits.iter().fold(offset, |o, e| e.adjust(o))
}

impl Workspace {
    fn manifest_registry(&mut self) -> Option<Registry> {
        if self.manifest.registry.is_none() {
            let dir = cache_dir(|k| std::env::var_os(k))?;
            self.manifest.registry = Some(Registry::new(Config::new(dir)));
        }
        self.manifest.registry.clone()
    }

    pub(super) fn manifest_document_opened(
        &mut self,
        doc: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        if !doc.read(cx).path.as_deref().is_some_and(is_manifest) {
            return;
        }
        if self.manifest.settings_watch.is_none() {
            // Lookups or `editor.showInlayHints` switched: work the hints out again.
            let watch = cx.observe_global::<AppSettings>(|this, cx| {
                let docs: Vec<WeakEntity<Document>> =
                    this.manifest.docs.iter().map(|w| w.doc.clone()).collect();
                for doc in docs.iter().filter_map(|d| d.upgrade()) {
                    this.manifest_survey(&doc, Duration::ZERO, cx);
                }
            });
            self.manifest.settings_watch = Some(watch);
        }
        let events = cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| {
            if matches!(event, DocumentEvent::Changed | DocumentEvent::Saved) {
                this.manifest_survey(&doc, SURVEY_DELAY, cx);
            }
        });
        // Smart Mode going off clears every document's server state, the
        // hints and problems set here included: they are put back.
        let observe = cx.observe(doc, |this, doc, cx| {
            let lost = this.manifest.docs.iter().any(|w| {
                w.doc == doc.downgrade()
                    && ((w.hints > 0 && doc.read(cx).inlay_hints().is_empty())
                        || (!w.findings.1.is_empty() && doc.read(cx).cached_problems().is_empty()))
            });
            if lost {
                this.manifest_survey(&doc, Duration::ZERO, cx);
            }
        });
        self.manifest.docs.retain(|w| w.doc.upgrade().is_some());
        self.manifest.docs.push(Watched {
            doc: doc.downgrade(),
            _events: events,
            _observe: observe,
            epoch: 0,
            task: None,
            findings: (0, Vec::new()),
            hints: 0,
        });
        self.manifest_survey(doc, Duration::ZERO, cx);
    }

    /// Works out a manifest's hints and findings after `delay`: first from
    /// the caches alone, then, if lookups are on, from crates.io.
    fn manifest_survey(&mut self, doc: &Entity<Document>, delay: Duration, cx: &mut Context<Self>) {
        let Some(registry) = self.manifest_registry() else {
            return;
        };
        let Some(w) = self
            .manifest
            .docs
            .iter_mut()
            .find(|w| w.doc == doc.downgrade())
        else {
            return;
        };
        w.epoch += 1;
        let epoch = w.epoch;
        let doc = doc.clone();
        w.task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let Ok(Some((text, version, path, net))) = this.update(cx, |_, cx| {
                let d = doc.read(cx);
                let path = d.path.clone()?;
                let net = network(Self::settings(cx));
                Some((d.buffer.text(), d.buffer.version(), path, net))
            }) else {
                return;
            };
            let passes: &[Network] = match net {
                Network::Off => &[Network::Off],
                Network::On => &[Network::Off, Network::On],
            };
            let lock = Arc::new(OnceLock::new());
            for &pass in passes {
                let (text, path, registry, lock) =
                    (text.clone(), path.clone(), registry.clone(), lock.clone());
                let survey = cx
                    .background_spawn(async move {
                        let lock = lock.get_or_init(|| lock_for(&path));
                        survey::survey(&text, lock.as_ref(), lookup_with(&registry, pass))
                    })
                    .await;
                let current = this
                    .update(cx, |this, cx| {
                        this.manifest_publish(&doc, epoch, version, survey, cx)
                    })
                    .unwrap_or(false);
                if !current {
                    return;
                }
            }
        }));
    }

    /// Hands a survey to the document, unless a newer one was asked for.
    fn manifest_publish(
        &mut self,
        doc: &Entity<Document>,
        epoch: u64,
        version: u64,
        survey: Survey,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(w) = self
            .manifest
            .docs
            .iter_mut()
            .find(|w| w.doc == doc.downgrade())
        else {
            return false;
        };
        if w.epoch != epoch || doc.read(cx).buffer.version() != version {
            return false;
        }
        let markup = Self::settings(cx).editor_markup_without_smart_mode();
        let hints = hints(&survey);
        w.hints = hints.len();
        w.findings = (version, survey.findings.clone());
        doc.update(cx, |d, cx| {
            // The parser's errors stay, beside the findings.
            d.clear_server_state(cx);
            let mut problems = d.problems(markup).to_vec();
            problems.extend(survey.findings.iter().map(problem));
            d.set_diagnostics(version, problems, cx);
            d.set_inlay_hints(version, hints, cx);
        });
        true
    }

    /// Whether `editor` shows a manifest and was set up for it here.
    pub(super) fn manifest_editor_created(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) -> bool {
        let path = editor.read(cx).document.read(cx).path.clone();
        if !path.as_deref().is_some_and(is_manifest) {
            return false;
        }
        editor.update(cx, |e, cx| {
            e.set_smart(true, TRIGGERS.to_vec(), Vec::new(), cx)
        });
        self.manifest.editors.retain(|(e, _)| e.upgrade().is_some());
        if !self.manifest_owns(editor) {
            let sub = cx.subscribe(editor, |this, editor, event: &EditorEvent, cx| {
                this.manifest_editor_event(&editor, event, cx)
            });
            self.manifest.editors.push((editor.downgrade(), sub));
        }
        true
    }

    pub(super) fn manifest_owns(&self, editor: &Entity<EditorView>) -> bool {
        let weak = editor.downgrade();
        self.manifest.editors.iter().any(|(e, _)| *e == weak)
    }

    /// Whether the completion `editor` asks for is a manifest's. The
    /// subscription made in `manifest_editor_created` answers it.
    pub(super) fn manifest_completion(
        &mut self,
        editor: &Entity<EditorView>,
        _explicit: bool,
        _cx: &mut Context<Self>,
    ) -> bool {
        self.manifest_owns(editor)
    }

    fn manifest_editor_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &EditorEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::Completion { explicit } => self.manifest_complete(editor, *explicit, cx),
            EditorEvent::Accepted {
                command: Some(command),
            } if command.command == VERSIONS_COMMAND => self.manifest_complete(editor, false, cx),
            EditorEvent::ProblemFixes(ix) => {
                let titles: Vec<String> = self
                    .manifest_fix(editor, *ix, cx)
                    .map(|(title, _)| vec![title])
                    .unwrap_or_default();
                editor.update(cx, |e, cx| e.set_fixes(*ix, titles, cx));
            }
            EditorEvent::ApplyProblemFix { problem, fix: 0 } => {
                if let Some((_, edit)) = self.manifest_fix(editor, *problem, cx) {
                    // The card asks for the fixes again once the problems
                    // change (`editor/smart.rs`, `FixKey`).
                    editor.update(cx, |e, cx| e.replace_ranges_in_place(vec![edit], cx));
                }
            }
            _ => {}
        }
    }

    /// The fix of the problem `ix` of a manifest's view: its title, and the
    /// edit in the current text.
    fn manifest_fix(
        &mut self,
        editor: &Entity<EditorView>,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> Option<(String, (Range<usize>, String))> {
        let problem = editor.update(cx, |e, cx| e.problems(cx).get(ix).cloned())?;
        let doc = editor.read(cx).document.clone();
        let w = self
            .manifest
            .docs
            .iter()
            .find(|w| w.doc == doc.downgrade())?;
        let (version, findings) = &w.findings;
        let edits = doc.read(cx).buffer.edits_since(*version)?;
        findings.iter().find_map(|f| {
            let range = moved(&edits, f.range.start)..moved(&edits, f.range.end);
            if range != problem.range || f.message != problem.message {
                return None;
            }
            let (title, edit) = f.fix.clone()?;
            let r = moved(&edits, edit.range.start)..moved(&edits, edit.range.end);
            Some((title, (r, edit.text)))
        })
    }

    /// `apply-primary-quick-fix` in a manifest's view: the fix of the finding
    /// at the caret. `false` when the view is not a manifest's (a request
    /// to the lsp lane: `apply_primary_quick_fix` asks here first).
    pub(super) fn manifest_primary_fix(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.manifest_owns(editor) {
            return false;
        }
        let caret = editor.update(cx, |e, cx| e.caret(cx));
        let doc = editor.read(cx).document.clone();
        let fix = self
            .manifest
            .docs
            .iter()
            .find(|w| w.doc == doc.downgrade())
            .and_then(|w| {
                let (version, findings) = &w.findings;
                let edits = doc.read(cx).buffer.edits_since(*version)?;
                findings.iter().find_map(|f| {
                    let range = moved(&edits, f.range.start)..moved(&edits, f.range.end);
                    let (_, edit) = f
                        .fix
                        .clone()
                        .filter(|_| range.contains(&caret) || range.end == caret)?;
                    let r = moved(&edits, edit.range.start)..moved(&edits, edit.range.end);
                    Some((r, edit.text))
                })
            });
        match fix {
            Some(edit) => editor.update(cx, |e, cx| e.replace_ranges_in_place(vec![edit], cx)),
            None => self.notify(
                Level::Info,
                "Quick Fixes",
                Some("No fixes available".into()),
                cx,
            ),
        }
        true
    }

    /// Completion at the caret of a manifest's view: the items for what the
    /// caret is in, with what they need looked up in the background.
    pub(super) fn manifest_complete(
        &mut self,
        editor: &Entity<EditorView>,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(registry) = self.manifest_registry() else {
            return;
        };
        let (text, caret, version) = editor.update(cx, |e, cx| {
            let caret = e.caret(cx);
            let b = &e.document.read(cx).buffer;
            (b.text(), caret, b.version())
        });
        let epoch = self
            .manifest
            .completion_epoch
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        let Some(ctx) = context(&text, caret) else {
            return;
        };
        let need = complete::need(&ctx);
        // Names come from lists cut short: typing on asks again.
        let incomplete = matches!(need, Need::Names(_));
        let net = network(Self::settings(cx));
        let names = self.manifest.local_names.clone();
        let latest = self.manifest.completion_epoch.clone();
        let editor = editor.clone();
        cx.spawn(async move |this, cx| {
            let search = matches!(&need, Need::Names(p) if p.len() >= 2) && net == Network::On;
            if search {
                cx.background_executor().timer(SEARCH_DELAY).await;
                if latest.load(Ordering::SeqCst) != epoch {
                    return;
                }
            }
            let (typed, items) = cx
                .background_spawn(async move {
                    let (typed, items) = match &need {
                        Need::Names(prefix) => {
                            let local = names.get_or_init(|| {
                                registry
                                    .config()
                                    .cargo_home
                                    .as_deref()
                                    .map(weep_crates::index::cargo_cached_names)
                                    .unwrap_or_default()
                            });
                            let net = if search { Network::On } else { Network::Off };
                            let hits = registry.search(prefix, 20, net).unwrap_or_default();
                            let names = name_candidates(prefix, local, &hits, 60);
                            let data = complete::Data {
                                names: &names,
                                info: None,
                            };
                            (prefix.clone(), complete::items(&text, &ctx, data))
                        }
                        Need::Crate(name) => {
                            let info = registry.crate_info(name, net).ok().and_then(|f| f.info);
                            let data = complete::Data {
                                names: &[],
                                info: info.as_deref(),
                            };
                            (String::new(), complete::items(&text, &ctx, data))
                        }
                        Need::Nothing => (
                            String::new(),
                            complete::items(&text, &ctx, complete::Data::default()),
                        ),
                    };
                    (typed, items)
                })
                .await;
            if latest.load(Ordering::SeqCst) != epoch {
                return;
            }
            let candidates = candidates(items, &typed);
            let _ = this.update(cx, |_, cx| {
                editor.update(cx, |e, cx| {
                    e.show_completions(candidates, version, incomplete, explicit, cx)
                })
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    /// A scratch folder removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("weep-manifest-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_manifest_is_named_cargo_toml() {
        assert!(is_manifest(Path::new("/w/Cargo.toml")));
        assert!(is_manifest(Path::new("crates/a/Cargo.toml")));
        assert!(!is_manifest(Path::new("/w/Cargo.lock")));
        assert!(!is_manifest(Path::new("/w/cargo.toml.bak")));
        assert!(!is_manifest(Path::new("/w/src")));
    }

    #[test]
    fn lookups_follow_the_setting() {
        let off = weep_settings::Settings::parse("{}").unwrap();
        assert_eq!(network(&off), Network::Off);
        let on = weep_settings::Settings::parse(r#"{"weep.cargo.registryLookups": true}"#).unwrap();
        assert_eq!(network(&on), Network::On);
    }

    /// With the setting at its default, a manifest's survey and every kind
    /// of completion lookup reach no server: a listener stands in for
    /// crates.io and must see no connection.
    #[test]
    fn nothing_is_sent_with_lookups_off() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let cache = Scratch::new("cache");
        let home = Scratch::new("home");
        let registry = Registry::new(Config {
            index_url: url.clone(),
            api_url: format!("{url}api/v1/"),
            cache_dir: cache.path().into(),
            cargo_home: Some(home.path().into()),
            ttl: Duration::from_secs(60),
            timeout: Duration::from_secs(2),
            search_interval: Duration::ZERO,
        });
        let net = network(&weep_settings::Settings::parse("{}").unwrap());
        let text =
            "[dependencies]\nserde = \"1\"\ntokio = { version = \"1\", features = [\"rt\"] }\n";
        let s = survey::survey(text, None, lookup_with(&registry, net));
        assert!(s.hints.is_empty());
        assert!(registry.crate_info("serde", net).is_err());
        assert!(registry.search("serde", 20, net).is_err());
        assert!(matches!(
            listener.accept(),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
        ));
        // The same calls with lookups on do reach it.
        let _ = registry.crate_info("serde", Network::On);
        assert!(listener.accept().is_ok());
    }

    #[test]
    fn the_cache_follows_the_platform_folders() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        if cfg!(windows) {
            assert_eq!(
                cache_dir(env(&[("LOCALAPPDATA", "C:\\L")])),
                Some(PathBuf::from("C:\\L").join("weep").join("crates-io"))
            );
        } else if cfg!(target_os = "macos") {
            assert_eq!(
                cache_dir(env(&[("HOME", "/h")])),
                Some(PathBuf::from("/h/Library/Caches/weep/crates-io"))
            );
        } else {
            assert_eq!(
                cache_dir(env(&[("XDG_CACHE_HOME", "/x"), ("HOME", "/h")])),
                Some(PathBuf::from("/x/weep/crates-io"))
            );
            assert_eq!(
                cache_dir(env(&[("HOME", "/h")])),
                Some(PathBuf::from("/h/.cache/weep/crates-io"))
            );
        }
        assert_eq!(cache_dir(env(&[])), None);
    }

    #[test]
    fn lock_beside_or_above() {
        let dir = Scratch::new("lock");
        let member = dir.path().join("crates/a");
        std::fs::create_dir_all(&member).unwrap();
        std::fs::write(
            dir.path().join("Cargo.lock"),
            "[[package]]\nname = \"x\"\nversion = \"1.2.3\"\nsource = \"sparse+https://index.crates.io/\"\n",
        )
        .unwrap();
        let lock = lock_for(&member.join("Cargo.toml")).unwrap();
        assert_eq!(lock.packages[0].version.to_string(), "1.2.3");
        assert!(lock_for(Path::new("/nonexistent/Cargo.toml")).is_none());
    }

    #[test]
    fn candidates_for_the_popup() {
        let items = vec![complete::Item {
            label: "serde_json".into(),
            insert: "serde_json = \"$0\"".into(),
            detail: Some("JSON".into()),
            replace: 3..10,
            then_versions: true,
        }];
        let c = candidates(items, "serde-j");
        let item = &c[0].item;
        assert_eq!(item.filter_text.as_deref(), Some("serde-json"));
        assert_eq!(item.command.as_ref().unwrap().command, VERSIONS_COMMAND);
        assert_eq!(c[0].replace, Some(3..10));
        assert_eq!(
            weep_lsp::snippet::plain(item.insert_text.as_deref().unwrap()).text,
            "serde_json = \"\""
        );
    }
}
