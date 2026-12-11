//! Fleet's spellchecker in the app (`spellchecker.daemon.enable`, off by
//! default as Fleet's; `spellchecker.dictionaries.hunspell`) and WEEP's
//! autocorrect (`weep.autocorrect.*`): one global holding the dictionaries
//! (`weep-spell`'s bundled `en_US` and the setting's files, loaded off the
//! main thread the first time a document asks and again when the setting
//! changes) and each workspace's project dictionary.
//!
//! Fleet's "Add '<word>' to the project dictionary" writes the word to
//! `<workspace>/.fleet/project-dictionary.txt`, one a line (probed
//! 2026-12-10); WEEP reads and writes the same file, and reads it again
//! when another program changes it. A file in no workspace keeps its words
//! in WEEP's config folder ([`LOOSE_WORDS`], WEEP's own).
//!
//! Documents check their own text (`document/spell.rs`) with
//! [`speller_for`]; [`generation`] goes up whenever what a speller knows
//! changes, which tells them to check again.

use crate::settings::AppSettings;
use gpui::{App, AppContext, Global, Task};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use weep_spell::{Autocorrect, Dictionary, Speller, WordList};

/// Fleet's project dictionary, under a workspace's root.
pub const PROJECT_DICTIONARY: &str = ".fleet/project-dictionary.txt";

/// The words added in a file outside every workspace, in WEEP's config
/// folder (WEEP's own; Fleet has no file outside a workspace).
pub const LOOSE_WORDS: &str = "project-dictionary.txt";

#[derive(Default)]
pub struct Spelling {
    /// The dictionaries alone, no added words.
    base: Option<Speller>,
    /// The bundled dictionary, parsed once a process.
    bundled: Option<Arc<Dictionary>>,
    /// What `base` was (or is being) loaded for.
    loaded_for: Option<Vec<PathBuf>>,
    loading: Option<Task<()>>,
    /// Bumped whenever a speller changes.
    generation: u64,
    /// The files of `spellchecker.dictionaries.hunspell` that did not load,
    /// with why (told once each on stderr).
    failed: Vec<(PathBuf, String)>,
    /// Each dictionary file's words and the speller with them, by the file.
    projects: HashMap<PathBuf, Project>,
    /// The autocorrect list and the person's pairs it was made with.
    autocorrect: Option<(Replacements, Arc<Autocorrect>)>,
}

/// `weep.autocorrect.replacements` as read.
type Replacements = Vec<(String, String)>;

struct Project {
    stamp: Option<SystemTime>,
    /// The generation the speller was made at.
    made_at: u64,
    speller: Speller,
}

impl Global for Spelling {}

fn state(cx: &mut App) -> &mut Spelling {
    if !cx.has_global::<Spelling>() {
        cx.set_global(Spelling::default());
    }
    cx.global_mut::<Spelling>()
}

/// Whether the spellchecker is on for a file (`spellchecker.daemon.enable`,
/// the workspace's own file over the user's).
pub fn enabled_for(path: Option<&Path>, cx: &App) -> bool {
    if !cx.has_global::<AppSettings>() {
        return false;
    }
    match path {
        Some(p) => crate::settings::for_path(cx, p).spellchecker_daemon_enable(),
        None => cx
            .global::<AppSettings>()
            .settings
            .spellchecker_daemon_enable(),
    }
}

/// The dictionary file the words added in `path` go to: the project
/// dictionary of the workspace that holds it, else [`LOOSE_WORDS`].
pub fn dictionary_file(path: Option<&Path>, cx: &App) -> Option<PathBuf> {
    match path.and_then(|p| crate::settings::root_of(cx, p)) {
        Some(root) => Some(root.join(PROJECT_DICTIONARY)),
        None => weep_settings::weep_config_dir().map(|d| d.join(LOOSE_WORDS)),
    }
}

/// The speller for a file at `path`: the dictionaries with its project
/// dictionary's words. Asking starts the dictionaries' load (and a reload
/// when their setting changed) and reads the project dictionary again when
/// it changed on disk. None while loading.
pub fn speller_for(path: Option<&Path>, cx: &mut App) -> Option<Speller> {
    ensure(cx);
    let file = dictionary_file(path, cx);
    let s = state(cx);
    let base = s.base.clone()?;
    let Some(file) = file else {
        return Some(base);
    };
    let stamp = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    if let Some(p) = s.projects.get(&file) {
        if p.stamp == stamp && p.made_at == s.generation {
            return Some(p.speller.clone());
        }
        if p.stamp != stamp {
            // Another program wrote it: every document checks again.
            s.generation += 1;
        }
    }
    let speller = base.with_saved(WordList::load(&file));
    let made_at = s.generation;
    s.projects.insert(
        file,
        Project {
            stamp,
            made_at,
            speller: speller.clone(),
        },
    );
    Some(speller)
}

/// What a speller knows has a generation: a document checked with an older
/// one checks again.
pub fn generation(cx: &App) -> u64 {
    cx.try_global::<Spelling>().map_or(0, |s| s.generation)
}

/// Starts loading the dictionaries when none are loaded for the current
/// setting.
fn ensure(cx: &mut App) {
    let paths = cx
        .global::<AppSettings>()
        .settings
        .spellchecker_dictionaries_hunspell();
    if state(cx).loaded_for.as_ref() == Some(&paths) {
        return;
    }
    let bundled = state(cx).bundled.clone();
    let for_paths = paths.clone();
    let task = cx.spawn(async move |cx| {
        let (bundled, base, failed) = cx
            .background_spawn(async move {
                let bundled = bundled.unwrap_or_else(|| Arc::new(Dictionary::bundled()));
                let mut dicts = vec![bundled.clone()];
                let mut failed = Vec::new();
                for p in &paths {
                    match Dictionary::load(p) {
                        Ok(d) => dicts.push(Arc::new(d)),
                        Err(e) => failed.push((p.clone(), e.to_string())),
                    }
                }
                (bundled, Speller::new(dicts, WordList::new()), failed)
            })
            .await;
        cx.update(|cx| {
            for (p, why) in &failed {
                if !state(cx).failed.iter().any(|(f, _)| f == p) {
                    eprintln!("weep: dictionary {} not loaded: {why}", p.display());
                }
            }
            let s = state(cx);
            s.bundled = Some(bundled);
            s.base = Some(base);
            s.failed = failed;
            s.generation += 1;
            s.loading = None;
            cx.refresh_windows();
        });
    });
    let s = state(cx);
    s.loaded_for = Some(for_paths);
    s.loading = Some(task);
}

/// "Add '<word>' to the project dictionary": the word goes on a line of its
/// own at the end of the file (Fleet wrote `wrods\nzxqvbnw`), at once, and
/// every document checks again. The error when the file cannot be written.
pub fn add_word(word: &str, path: Option<&Path>, cx: &mut App) -> Result<(), String> {
    let Some(file) = dictionary_file(path, cx) else {
        return Err("WEEP has no config folder".into());
    };
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let new = weep_spell::words::append_word(&text, word);
    if new != text {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&file, &new).map_err(|e| e.to_string())?;
    }
    // Read again by the next `speller_for`.
    let s = state(cx);
    s.projects.remove(&file);
    s.generation += 1;
    cx.refresh_windows();
    Ok(())
}

/// The autocorrect list for a file at `path` when `weep.autocorrect.enabled`
/// and the spellchecker are on: WEEP's pairs with
/// `weep.autocorrect.replacements` over them, made again when that setting
/// changes.
pub fn autocorrect(path: Option<&Path>, cx: &mut App) -> Option<Arc<Autocorrect>> {
    if !enabled_for(path, cx) {
        return None;
    }
    let settings = match path {
        Some(p) => crate::settings::for_path(cx, p),
        None => &cx.global::<AppSettings>().settings,
    };
    if !settings.weep_autocorrect_enabled() {
        return None;
    }
    let user = settings.weep_autocorrect_replacements();
    let s = state(cx);
    match &s.autocorrect {
        Some((for_user, a)) if *for_user == user => Some(a.clone()),
        _ => {
            let a = Arc::new(Autocorrect::with_user(
                user.iter().map(|(k, v)| (k.as_str(), v.as_str())),
            ));
            s.autocorrect = Some((user, a.clone()));
            Some(a)
        }
    }
}
