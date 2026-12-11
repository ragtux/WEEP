//! Linux: WEEP's desktop entry and icon for the current user, written only
//! on the user's word (`weep/install-desktop-entry`, `weep/uninstall-desktop-entry`;
//! `docs/weep-ids.md`).
//!
//! gpui sets no window icon; WEEP's window has the app id `weep`, and on
//! Wayland the compositor takes the icon from the desktop entry of that name.
//! Without `weep.desktop` Plasma shows a generic icon in the title bar and the
//! task manager. These are the files `tools/linux/install-desktop.sh` writes,
//! from the binary's own copies of the logo, into `$XDG_DATA_HOME` (or
//! `~/.local/share`): the entry with `Exec=` this binary, the small drawing in
//! hicolor's 16, 22 and 24 px folders, the full one as `scalable`, and the
//! 256 px PNG (hicolor lists `256x256/apps` before `scalable/apps`, from 64 px).
//! The script's comment says why each is there; a test holds its entry to
//! this one's. Plain functions, tested in a scratch folder.

use std::io;
use std::path::{Path, PathBuf};

/// The logo's small drawing, for 24 px and below (`make_icons.py`'s rule).
const SMALL: &[u8] = include_bytes!("../assets/icons/noto/logo-small.svg");
/// The logo as Noto Emoji publishes it.
const FULL: &[u8] = include_bytes!("../assets/icons/noto/emoji_u1f972.svg");
/// `make_icons.py`'s 256 px rendering of `FULL`.
const PNG: &[u8] = include_bytes!("../assets/icons/weep/weep.png");

/// The entry, under the data folder.
pub const ENTRY: &str = "applications/weep.desktop";

/// The icons, under the data folder, with their bytes.
pub const ICONS: &[(&str, &[u8])] = &[
    ("icons/hicolor/16x16/apps/weep.svg", SMALL),
    ("icons/hicolor/22x22/apps/weep.svg", SMALL),
    ("icons/hicolor/24x24/apps/weep.svg", SMALL),
    ("icons/hicolor/scalable/apps/weep.svg", FULL),
    ("icons/hicolor/256x256/apps/weep.png", PNG),
];

/// Where they go: `$XDG_DATA_HOME` when it is an absolute path (the base
/// directory spec ignores any other), else `~/.local/share`.
pub fn data_home() -> Option<PathBuf> {
    data_home_from(
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

fn data_home_from(xdg: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    match xdg {
        Some(dir) if dir.is_absolute() => Some(dir),
        _ => Some(home?.join(".local/share")),
    }
}

/// The folders searched for an entry named `weep.desktop`: the data home,
/// then `$XDG_DATA_DIRS` (by default `/usr/local/share:/usr/share`).
pub fn data_dirs() -> Vec<PathBuf> {
    let listed = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = data_home().into_iter().collect();
    let system: Vec<PathBuf> = std::env::split_paths(&listed)
        .filter(|d| d.is_absolute())
        .collect();
    if system.is_empty() {
        dirs.extend(["/usr/local/share", "/usr/share"].map(PathBuf::from));
    } else {
        dirs.extend(system);
    }
    dirs
}

/// Whether any of `dirs` holds an entry for WEEP's app id.
pub fn entry_found(dirs: &[PathBuf]) -> bool {
    dirs.iter().any(|d| d.join(ENTRY).is_file())
}

/// A path as the program of an `Exec` line: bare when it has only plain
/// characters, else in double quotes with `"`, `` ` ``, `$` and `\` escaped;
/// then backslashes doubled (the value is a string) and `%` doubled.
pub fn exec_quote(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._+,:@=-".contains(c);
    if !path.is_empty() && path.chars().all(plain) {
        return path.to_string();
    }
    let mut quoted = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\").replace('%', "%%")
}

/// The entry for the binary at `exe`. Its lines are the script's
/// (`tools/linux/install-desktop.sh`, `entry`).
pub fn entry_text(exe: &str) -> String {
    let exec = exec_quote(exe);
    let try_exec = exe.replace('\\', "\\\\");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=WEEP\n\
         GenericName=Code Editor\n\
         Comment=A native code editor in the shape of JetBrains Fleet\n\
         Exec={exec} %F\n\
         TryExec={try_exec}\n\
         Icon=weep\n\
         Terminal=false\n\
         Categories=Development;IDE;TextEditor;\n\
         MimeType=text/plain;text/x-rust;application/json;text/x-toml;text/markdown;inode/directory;\n\
         StartupWMClass=weep\n"
    )
}

/// Every file `install` writes, under `data`.
pub fn files(data: &Path) -> Vec<PathBuf> {
    std::iter::once(ENTRY)
        .chain(ICONS.iter().map(|(path, _)| *path))
        .map(|path| data.join(path))
        .collect()
}

/// Writes the entry for `exe` and the icons under `data`; the files written.
pub fn install(data: &Path, exe: &Path) -> io::Result<Vec<PathBuf>> {
    let exe = exe
        .to_str()
        .filter(|p| exe.is_absolute() && !p.contains('\n'))
        .ok_or_else(|| {
            let what = format!("{} cannot be an Exec line", exe.display());
            io::Error::new(io::ErrorKind::InvalidInput, what)
        })?;
    let entry = entry_text(exe);
    let writes = std::iter::once((ENTRY, entry.as_bytes())).chain(ICONS.iter().copied());
    let mut written = Vec::new();
    for (path, bytes) in writes {
        let path = data.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, bytes)?;
        written.push(path);
    }
    Ok(written)
}

/// Removes what `install` writes under `data`, and no folder; the files removed.
pub fn uninstall(data: &Path) -> io::Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    for path in files(data) {
        match std::fs::remove_file(&path) {
            Ok(()) => removed.push(path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(removed)
}

/// Asks the desktop to read the folders again, as the script does: KDE's
/// sycoca, and GTK's icon cache and the MIME cache only where `data` has
/// one already. A tool that is missing or fails is passed over. Blocks;
/// run it off the main thread.
pub fn refresh_caches(data: &Path) {
    let run = |program: &str, args: &[&std::ffi::OsStr]| {
        std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok()
    };
    if !run("kbuildsycoca6", &[]) {
        run("kbuildsycoca5", &[]);
    }
    let hicolor = data.join("icons/hicolor");
    if hicolor.join("icon-theme.cache").is_file() {
        let flags = ["-q", "-f", "-t"].map(std::ffi::OsStr::new);
        run(
            "gtk-update-icon-cache",
            &[&flags[..], &[hicolor.as_os_str()]].concat(),
        );
    }
    let applications = data.join("applications");
    if applications.join("mimeinfo.cache").is_file() {
        run(
            "update-desktop-database",
            &["-q".as_ref(), applications.as_os_str()],
        );
    }
}

/// What the confirmation says: the files, by folder.
pub fn installed_text(data: &Path, exe: &Path) -> String {
    format!(
        "{}, starting {}\n{}: 16x16, 22x22, 24x24 and scalable apps/weep.svg, \
         256x256/apps/weep.png\nWindows opened from now on show the logo.",
        data.join(ENTRY).display(),
        exe.display(),
        data.join("icons/hicolor").display(),
    )
}

/// The marker in WEEP's config folder that the offer was made once.
pub const OFFERED: &str = "desktop-entry-offered";

/// Whether to offer the entry at start: on Linux, only to a WEEP that runs
/// with its own config folder (the probes and tests set `WEEP_CONFIG_DIR`,
/// and their scratch data folder never has the entry), when no data folder
/// has one and the offer was not made before.
pub fn offer_wanted(linux: bool, config_dir_set: bool, found: bool, offered: bool) -> bool {
    linux && !config_dir_set && !found && !offered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("weep-desktop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    // Unix alone: the entry is Linux's, and `/opt/...` is absolute only there.
    #[cfg(unix)]
    #[test]
    fn install_writes_the_entry_and_the_icons_and_uninstall_removes_just_them() {
        let data = scratch("install");
        let exe = Path::new("/opt/weep 0.4/weep");
        let written = install(&data, exe).unwrap();
        assert_eq!(written, files(&data));
        let entry = std::fs::read_to_string(data.join(ENTRY)).unwrap();
        assert!(
            entry.contains("\nExec=\"/opt/weep 0.4/weep\" %F\n"),
            "{entry}"
        );
        assert!(entry.contains("\nTryExec=/opt/weep 0.4/weep\n"), "{entry}");
        assert!(entry.contains("\nIcon=weep\n") && entry.contains("\nStartupWMClass=weep\n"));
        let small = std::fs::read(data.join("icons/hicolor/16x16/apps/weep.svg")).unwrap();
        assert_eq!(small, SMALL);
        let png = std::fs::read(data.join("icons/hicolor/256x256/apps/weep.png")).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert!(entry_found(std::slice::from_ref(&data)));
        // Another program's icon beside it stays.
        let other = data.join("icons/hicolor/16x16/apps/other.svg");
        std::fs::write(&other, "<svg/>").unwrap();
        assert_eq!(uninstall(&data).unwrap(), files(&data));
        assert!(other.is_file() && !entry_found(std::slice::from_ref(&data)));
        assert!(files(&data).iter().all(|f| !f.exists()));
        assert_eq!(uninstall(&data).unwrap(), Vec::<PathBuf>::new());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_relative_binary_is_refused() {
        let data = scratch("relative");
        assert!(install(&data, Path::new("target/release/weep")).is_err());
        assert!(!data.exists());
    }

    #[test]
    fn exec_lines_quote_as_the_desktop_entry_spec_asks() {
        assert_eq!(
            exec_quote("/home/u/11.14-weep.cc/target/release/weep"),
            "/home/u/11.14-weep.cc/target/release/weep"
        );
        assert_eq!(exec_quote("/a b/weep"), "\"/a b/weep\"");
        // `$` escaped for the Exec parser, that backslash doubled for the string.
        assert_eq!(exec_quote("/a$b/weep"), "\"/a\\\\$b/weep\"");
        assert_eq!(exec_quote("/100%/weep"), "\"/100%%/weep\"");
    }

    // Unix alone: `/x` is an absolute `XDG_DATA_HOME` only there.
    #[cfg(unix)]
    #[test]
    fn the_data_home_is_xdg_data_home_when_absolute() {
        let home = Some(PathBuf::from("/home/u"));
        let local = Some(PathBuf::from("/home/u/.local/share"));
        assert_eq!(
            data_home_from(Some("/x".into()), home.clone()),
            Some("/x".into())
        );
        assert_eq!(data_home_from(Some("rel".into()), home.clone()), local);
        assert_eq!(data_home_from(None, home), local);
        assert_eq!(data_home_from(None, None), None);
    }

    /// The script writes the same entry: its `entry` heredoc, with `$1` and
    /// `$2` the quoted program and the path.
    #[test]
    fn the_scripts_entry_is_this_one() {
        // A Windows checkout may hold the script with CRLF line ends.
        let script = include_str!("../../../tools/linux/install-desktop.sh").replace("\r\n", "\n");
        let body = script
            .split_once("cat <<ENTRY\n")
            .and_then(|(_, rest)| rest.split_once("\nENTRY\n"))
            .map(|(body, _)| body)
            .expect("the script's entry heredoc");
        for exe in ["/usr/bin/weep", "/a b/$c/weep"] {
            let filled = body
                .replace("$1", &exec_quote(exe))
                .replace("$2", &exe.replace('\\', "\\\\"));
            assert_eq!(format!("{filled}\n"), entry_text(exe));
        }
    }

    #[test]
    fn the_offer_is_made_only_to_a_plain_run_without_an_entry() {
        assert!(offer_wanted(true, false, false, false));
        assert!(!offer_wanted(false, false, false, false));
        assert!(!offer_wanted(true, true, false, false), "a probe's run");
        assert!(!offer_wanted(true, false, true, false));
        assert!(!offer_wanted(true, false, false, true));
    }
}
