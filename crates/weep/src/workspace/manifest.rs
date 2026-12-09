//! Help in a build tool's manifest (M9 as the crates lane, M12 for any
//! build tool's; `docs/rust-tools.md`): completion, the hints and the
//! findings with their fixes, from the manifest's `weep_crates::Helper`.
//! With cargo: a `Cargo.toml`'s completion (crate names, versions,
//! features, keys, table headers), the hint after each crates.io
//! dependency's version, and the warnings on an outdated, unmatched or
//! unknown one with the fix that updates it. No language server serves a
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
//!   (the problem card's fixes, an accepted name).
//! - `Workspace::manifest_complete`, from `Workspace::complete` when
//!   `completion_lane` says the view is a manifest's (typed or
//!   Ctrl+Space): no server is asked.
//!
//! The network (decision 4): a registry is asked only while its help's
//! key is true ([`network`]; cargo's: `weep.cargo.registryLookups`). Off
//! (the default), every answer comes from WEEP's cache of earlier lookups
//! and, for crates.io, from cargo's own cache of the index under
//! `$CARGO_HOME`, which is read, never written. All lookups run on the
//! background executor.
//!
//! Where it draws: the hints are the document's inlay hints and the
//! findings its problems (`Document::set_inlay_hints`, `set_diagnostics_from`,
//! with the parser's errors kept beside them), so both skins show them as
//! they show a server's; completion is the editor's popup.
//!
//! Which files are manifests with help is the language table's to say
//! (`pack::manifest_help`: a row's `manifests` and `build_tool`, the help
//! found by the build tool's name in `weep_crates::help`). M12: what the
//! help works out is asked of its `Helper`, one per build tool, opened on
//! first use with its registry's cache under WEEP's cache folder; this
//! file names no registry, and a second one stands beside crates.io as
//! another `Help`.

use super::*;
use crate::document::{DocumentEvent, Problem, Severity};
use crate::editor::smart::Candidate;
use gpui::{Subscription, Task, WeakEntity};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use weep_crates::complete;
use weep_crates::survey::{self, Finding, Survey};
use weep_crates::{Help, Helper, Network};
use weep_lsp::inlay::{Hint, Side};
use weep_lsp::lsp_types::{self as lsp, CompletionItem, CompletionItemLabelDetails};

/// The command an accepted crate name carries: ask for its version next.
const VERSIONS_COMMAND: &str = "weep.manifest.versions";
/// How long after the last edit a manifest's hints are worked out again.
const SURVEY_DELAY: Duration = Duration::from_millis(400);
/// How long typing must pause before a name is searched in a registry.
const SEARCH_DELAY: Duration = Duration::from_millis(300);

/// The workspace's side of the manifests' completion and hints.
#[derive(Default)]
pub(super) struct ManifestState {
    /// Each build tool's helper, made on first use with its registry's
    /// cache under WEEP's cache folder.
    helpers: Vec<(&'static str, Arc<dyn Helper>)>,
    docs: Vec<Watched>,
    editors: Vec<(WeakEntity<EditorView>, Subscription)>,
    /// Bumped by each completion request; a slower answer to an older one
    /// is dropped.
    completion_epoch: Arc<AtomicU64>,
    settings_watch: Option<Subscription>,
    /// The view whose last completion a language server of the file gave,
    /// the help having nothing to say there: its accepted and resolved
    /// items are the server's.
    served: Option<WeakEntity<EditorView>>,
}

/// The name the manifest help's findings are kept under among a
/// document's problems, beside a language server's of the same file
/// (`package.json`'s JSON server).
const FINDINGS_SOURCE: &str = "weep-manifest-help";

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
    /// Whether a server ran on the file when the findings were handed over
    /// (else the parser's errors went with them, which a server that
    /// starts later publishes too).
    served: bool,
    /// A survey asked for by the document's own change (below) has not
    /// handed anything over yet.
    restoring: bool,
}

/// Whether `path` names a manifest this lane helps in: one of a build
/// tool the language table names (`manifests`, `build_tool`) that has
/// manifest help (`pack::manifest_help`; cargo's `Cargo.toml`).
pub(super) fn is_manifest(path: &Path) -> bool {
    crate::pack::manifest_help(path).is_some()
}

/// The network a manifest help's lookups may use: on only while the user
/// turned its key on (cargo's: `weep.cargo.registryLookups`).
pub(super) fn network(help: &Help, settings: &weep_settings::Settings) -> Network {
    if settings.bool(help.lookups_key).unwrap_or(false) {
        Network::On
    } else {
        Network::Off
    }
}

/// WEEP's cache folder for a registry's answers: `weep/<folder>`
/// (crates.io's: `weep/crates-io`) under `%LOCALAPPDATA%` on Windows,
/// `~/Library/Caches` on macOS, else `$XDG_CACHE_HOME` or `~/.cache`.
fn cache_dir(folder: &str, var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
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
    Some(base.join("weep").join(folder))
}

/// The text of the lock file that covers a manifest (`Cargo.lock`, as its
/// build tool's help names it): beside it, or in the nearest folder above
/// (a workspace's). None for a help that names no lock file: its helper
/// finds its own (npm's kind: which file it is depends on the package
/// manager).
fn lock_for(manifest: &Path) -> Option<String> {
    let name = crate::pack::manifest_help(manifest)?.lock_file;
    if name.is_empty() {
        return None;
    }
    manifest
        .ancestors()
        .skip(1)
        .find_map(|dir| std::fs::read_to_string(dir.join(name)).ok())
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
/// accepted name asks for its version. `filter` is the text the popup
/// matches what is typed against (`Helper::filter_text`).
fn candidates(items: Vec<complete::Item>, filter: impl Fn(&str) -> String) -> Vec<Candidate> {
    items
        .into_iter()
        .enumerate()
        .map(|(i, it)| {
            let filter = filter(&it.label);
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
    /// The help of the manifest at `path` and its helper, opened on first
    /// use.
    fn manifest_helper(&mut self, path: &Path) -> Option<(&'static Help, Arc<dyn Helper>)> {
        let help = crate::pack::manifest_help(path)?;
        if let Some((_, helper)) = self
            .manifest
            .helpers
            .iter()
            .find(|(tool, _)| *tool == help.build_tool)
        {
            return Some((help, helper.clone()));
        }
        let dir = cache_dir(help.cache, |k| std::env::var_os(k))?;
        let helper = (help.open)(&dir);
        self.manifest
            .helpers
            .push((help.build_tool, helper.clone()));
        Some((help, helper))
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
        // Smart Mode going off or the file's server ending clears the
        // document's server state, the hints and findings set here
        // included: they are put back. A server that started on the file
        // since publishes the parser's errors too: the findings are handed
        // over again without them.
        let observe = cx.observe(doc, |this, doc, cx| {
            let served = doc
                .read(cx)
                .path
                .as_deref()
                .is_some_and(|p| !this.servers_of(p).is_empty());
            let d = doc.read(cx);
            let Some(w) = this
                .manifest
                .docs
                .iter_mut()
                .find(|w| w.doc == doc.downgrade())
            else {
                return;
            };
            let lost = (w.hints > 0 && d.inlay_hints().is_empty())
                || (!w.findings.1.is_empty() && !d.has_diagnostics_from(FINDINGS_SOURCE))
                || (w.epoch > 0 && w.served != served);
            if lost && !w.restoring {
                w.restoring = true;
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
            served: false,
            restoring: false,
        });
        self.manifest_survey(doc, Duration::ZERO, cx);
    }

    /// Works out a manifest's hints and findings after `delay`: first from
    /// the caches alone, then, if lookups are on, from crates.io.
    fn manifest_survey(&mut self, doc: &Entity<Document>, delay: Duration, cx: &mut Context<Self>) {
        let path = doc.read(cx).path.clone();
        let Some((help, helper)) = path.and_then(|p| self.manifest_helper(&p)) else {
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
        let root = self.root.clone();
        w.task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let Ok(Some((text, version, path, net))) = this.update(cx, |_, cx| {
                let d = doc.read(cx);
                let path = d.path.clone()?;
                let net = network(help, Self::settings(cx));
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
                let (text, path, helper, lock, root) = (
                    text.clone(),
                    path.clone(),
                    helper.clone(),
                    lock.clone(),
                    root.clone(),
                );
                let survey = cx
                    .background_spawn(async move {
                        let lock: &Option<String> = lock.get_or_init(|| lock_for(&path));
                        // By its path: a helper may read what lies
                        // beside the manifest (the web pack's reads what
                        // is installed and its own lock file).
                        helper.survey_at(&path, &root, &text, lock.as_deref(), pass)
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
        // A server of the file's language runs on it (the web pack:
        // `package.json` has the JSON server): the findings go beside its
        // problems, which stay, as do its other answers.
        let served = doc
            .read(cx)
            .path
            .as_deref()
            .is_some_and(|p| !self.servers_of(p).is_empty());
        let Some(w) = self
            .manifest
            .docs
            .iter_mut()
            .find(|w| w.doc == doc.downgrade())
        else {
            return false;
        };
        w.hints = hints.len();
        w.findings = (version, survey.findings.clone());
        w.served = served;
        w.restoring = false;
        doc.update(cx, |d, cx| {
            let findings = survey.findings.iter().map(problem);
            if served {
                d.set_diagnostics_from(FINDINGS_SOURCE, version, findings.collect(), cx);
            } else {
                // The parser's errors stay, beside the findings. Kept as a
                // source of their own, so a server that starts on the file
                // later adds its problems to them.
                d.clear_server_state(cx);
                let mut problems = d.problems(markup).to_vec();
                problems.extend(findings);
                d.set_diagnostics_from(FINDINGS_SOURCE, version, problems, cx);
            }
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
        let triggers = path
            .as_deref()
            .and_then(crate::pack::manifest_help)
            .map(|help| help.triggers.to_vec())
            .unwrap_or_default();
        editor.update(cx, |e, cx| e.set_smart(true, triggers, Vec::new(), cx));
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

    /// Whether `editor`'s last completion was a server's (the help had
    /// nothing to say at the caret).
    pub(super) fn manifest_served(&self, editor: &Entity<EditorView>) -> bool {
        self.manifest
            .served
            .as_ref()
            .is_some_and(|e| *e == editor.downgrade())
    }

    pub(super) fn set_manifest_served(&mut self, editor: &Entity<EditorView>, served: bool) {
        if served {
            self.manifest.served = Some(editor.downgrade());
        } else if self.manifest_served(editor) {
            self.manifest.served = None;
        }
    }

    fn manifest_editor_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &EditorEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::Accepted {
                command: Some(command),
            } if command.command == VERSIONS_COMMAND => {
                self.manifest_complete(editor, false, cx);
            }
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
    /// `false` when the help has nothing to say at the caret.
    pub(super) fn manifest_complete(
        &mut self,
        editor: &Entity<EditorView>,
        explicit: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = editor.read(cx).document.read(cx).path.clone() else {
            return false;
        };
        let Some((help, helper)) = self.manifest_helper(&path) else {
            return false;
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
        let Some(plan) = helper.plan(&text, caret) else {
            return false;
        };
        // Names come from lists cut short: typing on asks again.
        let incomplete = plan.incomplete;
        let net = network(help, Self::settings(cx));
        let latest = self.manifest.completion_epoch.clone();
        let editor = editor.clone();
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let search = plan.searches && net == Network::On;
            if search {
                cx.background_executor().timer(SEARCH_DELAY).await;
                if latest.load(Ordering::SeqCst) != epoch {
                    return;
                }
            }
            let candidates = cx
                .background_spawn(async move {
                    let done = helper.complete_at(&path, &root, &text, caret, net, search);
                    candidates(done.items, |label| helper.filter_text(label, &done.typed))
                })
                .await;
            if latest.load(Ordering::SeqCst) != epoch {
                return;
            }
            let _ = this.update(cx, |_, cx| {
                editor.update(cx, |e, cx| {
                    e.show_completions(candidates, version, incomplete, explicit, cx)
                })
            });
        })
        .detach();
        true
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

    fn cargo() -> &'static Help {
        crate::pack::manifest_help(Path::new("/w/Cargo.toml")).unwrap()
    }

    #[test]
    fn lookups_follow_the_setting() {
        let off = weep_settings::Settings::parse("{}").unwrap();
        assert_eq!(network(cargo(), &off), Network::Off);
        let on = weep_settings::Settings::parse(r#"{"weep.cargo.registryLookups": true}"#).unwrap();
        assert_eq!(network(cargo(), &on), Network::On);
        // Each help has its own key: cargo's turns no other registry on.
        let other = Help {
            lookups_key: "weep.other.registryLookups",
            ..*cargo()
        };
        assert_eq!(network(&other, &on), Network::Off);
        // The typed accessor and the help name the same key.
        assert!(on.weep_cargo_registry_lookups() && !off.weep_cargo_registry_lookups());
    }

    /// With the setting at its default, a manifest's survey and every kind
    /// of completion lookup reach no server, asked through the seam as the
    /// workspace asks: a listener stands in for crates.io and must see no
    /// connection.
    #[test]
    fn nothing_is_sent_with_lookups_off() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let cache = Scratch::new("cache");
        let home = Scratch::new("home");
        use weep_crates::{Config, CratesIo, Registry};
        let registry = Registry::new(Config {
            index_url: url.clone(),
            api_url: format!("{url}api/v1/"),
            cache_dir: cache.path().into(),
            cargo_home: Some(home.path().into()),
            ttl: Duration::from_secs(60),
            timeout: Duration::from_secs(2),
            search_interval: Duration::ZERO,
        });
        let net = network(cargo(), &weep_settings::Settings::parse("{}").unwrap());
        let text =
            "[dependencies]\nserde = \"1\"\ntokio = { version = \"1\", features = [\"rt\"] }\nser";
        let helper: Arc<dyn Helper> = Arc::new(CratesIo::new(registry.clone()));
        let s = helper.survey(text, None, net);
        assert!(s.hints.is_empty());
        // A name's completion would search; a version's would ask the index.
        let end = text.chars().count();
        assert!(helper.plan(text, end).is_some_and(|p| p.searches));
        let _ = helper.complete(text, end, net, false);
        let in_version = text.find("\"1\"").unwrap() + 2;
        let _ = helper.complete(text, in_version, net, false);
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
                cache_dir("crates-io", env(&[("LOCALAPPDATA", "C:\\L")])),
                Some(PathBuf::from("C:\\L").join("weep").join("crates-io"))
            );
        } else if cfg!(target_os = "macos") {
            assert_eq!(
                cache_dir("crates-io", env(&[("HOME", "/h")])),
                Some(PathBuf::from("/h/Library/Caches/weep/crates-io"))
            );
        } else {
            assert_eq!(
                cache_dir(
                    cargo().cache,
                    env(&[("XDG_CACHE_HOME", "/x"), ("HOME", "/h")])
                ),
                Some(PathBuf::from("/x/weep/crates-io"))
            );
            assert_eq!(
                cache_dir("crates-io", env(&[("HOME", "/h")])),
                Some(PathBuf::from("/h/.cache/weep/crates-io"))
            );
            // A second registry's answers go beside crates.io's.
            assert_eq!(
                cache_dir("npm", env(&[("HOME", "/h")])),
                Some(PathBuf::from("/h/.cache/weep/npm"))
            );
        }
        assert_eq!(cache_dir("crates-io", env(&[])), None);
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
        let lock = weep_crates::Lockfile::parse(&lock);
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
        let helper = weep_crates::CratesIo::new(weep_crates::Registry::new(
            weep_crates::Config::new(std::env::temp_dir().join("weep-manifest-unused")),
        ));
        let c = candidates(items, |label| helper.filter_text(label, "serde-j"));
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
