//! Fleet's `open` (Ctrl+O) and `empty-workspace/initiate-opening-file-or-folder`
//! as WEEP answers them (`docs/fleet-probe.md`, "Leftover gaps:
//! start-gaps"). Fleet opens its own file dialog (a tree with back, forward
//! and up buttons, a filter, New Folder, Cancel and Open); WEEP has no
//! file chooser and asks for the path in the prompt under the toolbar
//! (`popup.rs`, `PromptKind::OpenPath`), with the folder's entries as rows
//! that Tab completes. A folder opens as a workspace, a file as a tab, and
//! a path that does not exist keeps the prompt open with Fleet's words. The
//! plain parts, tested here: what the typed text names, what it is, and
//! the completions.

use std::path::{Path, PathBuf};

/// Fleet's words under its path field for a path that does not exist.
pub const NOT_FOUND: &str = "File not found";

/// What a typed path names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Folder(PathBuf),
    File(PathBuf),
    Missing,
}

/// The path `text` names: `~` and `~/…` are the home folder, a relative
/// path is taken from `base` (the workspace's root, or the home folder on
/// the startup page). None for nothing typed, or `~` with no home.
pub fn resolve(text: &str, base: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let path = if text == "~" {
        home?.to_path_buf()
    } else if let Some(rest) = text.strip_prefix("~/") {
        home?.join(rest)
    } else {
        PathBuf::from(text)
    };
    Some(if path.is_absolute() {
        path
    } else {
        base.join(path)
    })
}

/// What `text` opens: a folder, a file, or nothing there.
pub fn target(text: &str, base: &Path, home: Option<&Path>) -> Target {
    match resolve(text, base, home) {
        Some(path) if path.is_dir() => Target::Folder(path),
        Some(path) if path.is_file() => Target::File(path),
        _ => Target::Missing,
    }
}

/// The field's text split at its last `/`: the folder typed so far (with
/// the slash) and the start of a name in it.
fn split(text: &str) -> (&str, &str) {
    match text.rfind(['/', std::path::MAIN_SEPARATOR]) {
        Some(i) => text.split_at(i + 1),
        None => ("", text),
    }
}

/// The rows under the field: the entries of the folder typed so far whose
/// names start with what follows the last `/` (any case), folders first and
/// ending in `/`, then files, each by name; hidden entries only once the
/// name typed starts with `.`. `list` reads a folder as (name, is a
/// folder) pairs.
pub fn completions(
    text: &str,
    base: &Path,
    home: Option<&Path>,
    list: impl Fn(&Path) -> Vec<(String, bool)>,
) -> Vec<String> {
    let (folder, start) = split(text.trim_start());
    let dir = if folder.is_empty() {
        base.to_path_buf()
    } else {
        match resolve(folder, base, home) {
            Some(dir) => dir,
            None => return Vec::new(),
        }
    };
    let start = start.to_lowercase();
    let mut rows: Vec<(bool, String)> = list(&dir)
        .into_iter()
        .filter(|(name, _)| !name.starts_with('.') || start.starts_with('.'))
        .filter(|(name, _)| name.to_lowercase().starts_with(&start))
        .map(|(name, folder)| (!folder, name))
        .collect();
    rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    rows.into_iter()
        .map(|(file, name)| if file { name } else { format!("{name}/") })
        .collect()
}

/// The field's text with its last name replaced by the row Tab took.
pub fn complete(text: &str, row: &str) -> String {
    let (folder, _) = split(text.trim_start());
    format!("{folder}{row}")
}

/// A folder's entries as `completions` reads them; nothing when it cannot
/// be read.
pub fn read_folder(dir: &Path) -> Vec<(String, bool)> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| {
                    let folder = e.path().is_dir();
                    (e.file_name().to_string_lossy().into_owned(), folder)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The home folder `~` stands for.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// The text the prompt opens with: `base` and a slash, so its entries are
/// the rows at once, as Fleet's dialog opens on the workspace's folder.
pub fn initial_text(base: &Path) -> String {
    let mut text = base.display().to_string();
    if !text.ends_with('/') && !text.ends_with(std::path::MAIN_SEPARATOR) {
        text.push(std::path::MAIN_SEPARATOR);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_path_expands_home_and_starts_at_the_base() {
        let home = Path::new("/home/u");
        let base = Path::new("/w/ws");
        assert_eq!(
            resolve("~", base, Some(home)),
            Some(PathBuf::from("/home/u"))
        );
        assert_eq!(
            resolve("~/p", base, Some(home)),
            Some(PathBuf::from("/home/u/p"))
        );
        assert_eq!(
            resolve("src/a.rs", base, Some(home)),
            Some(PathBuf::from("/w/ws/src/a.rs"))
        );
        assert_eq!(
            resolve(" /abs ", base, Some(home)),
            Some(PathBuf::from("/abs"))
        );
        assert_eq!(resolve("", base, Some(home)), None);
        assert_eq!(resolve("~/x", base, None), None);
        // `~user` is a name like any other.
        assert_eq!(
            resolve("~x", base, Some(home)),
            Some(PathBuf::from("/w/ws/~x"))
        );
    }

    #[test]
    fn a_path_is_a_folder_a_file_or_missing() {
        let tmp = std::env::temp_dir().join(format!("weep-open-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("d")).unwrap();
        std::fs::write(tmp.join("f.rs"), "").unwrap();
        assert_eq!(target("d", &tmp, None), Target::Folder(tmp.join("d")));
        assert_eq!(target("f.rs", &tmp, None), Target::File(tmp.join("f.rs")));
        assert_eq!(target("nope", &tmp, None), Target::Missing);
        assert_eq!(target("", &tmp, None), Target::Missing);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    fn fixture(dir: &Path) -> Vec<(String, bool)> {
        if dir == Path::new("/w/ws") {
            vec![
                ("src".into(), true),
                ("Cargo.toml".into(), false),
                (".git".into(), true),
                ("README.md".into(), false),
                ("data".into(), true),
                (".hidden".into(), false),
            ]
        } else if dir == Path::new("/w/ws/src") {
            vec![("main.rs".into(), false), ("lib".into(), true)]
        } else {
            Vec::new()
        }
    }

    #[test]
    fn the_rows_are_the_folders_entries_folders_first() {
        let base = Path::new("/w/ws");
        let rows = |text: &str| completions(text, base, None, fixture);
        assert_eq!(rows("/w/ws/"), ["data/", "src/", "Cargo.toml", "README.md"]);
        // What follows the last slash narrows them, any case.
        assert_eq!(rows("/w/ws/c"), ["Cargo.toml"]);
        assert_eq!(rows("/w/ws/S"), ["src/"]);
        // Hidden entries once a dot is typed.
        assert_eq!(rows("/w/ws/."), [".git/", ".hidden"]);
        // Relative to the base, and into a folder.
        assert_eq!(rows(""), ["data/", "src/", "Cargo.toml", "README.md"]);
        assert_eq!(rows("src/"), ["lib/", "main.rs"]);
        assert!(rows("/w/nowhere/").is_empty());
    }

    #[test]
    fn tab_puts_the_row_in_place_of_the_name() {
        assert_eq!(complete("/w/ws/sr", "src/"), "/w/ws/src/");
        assert_eq!(complete("/w/ws/", "Cargo.toml"), "/w/ws/Cargo.toml");
        assert_eq!(complete("s", "src/"), "src/");
        assert_eq!(complete("~/c", "code/"), "~/code/");
    }

    #[test]
    fn the_prompt_opens_on_the_base() {
        // The platform's separator, as the completions spell it.
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(initial_text(Path::new("/w/ws")), format!("/w/ws{sep}"));
        assert_eq!(initial_text(Path::new("/")), "/");
    }
}
