//! What Fleet shows for an open file's state (M10; the forms probe,
//! `docs/fleet-probe.md`, "Local history and banners"): no `banner.*` band,
//! but three forms of its own.
//!
//! - **Gone from disk**: the tab's title is struck through and nothing
//!   else changes; the text stays editable (`Document::is_gone`, the tab in
//!   `workspace.rs`).
//! - **Read-only**: typing shows a popup-coloured card under the caret's
//!   line, from the text column's start: a lock and "Read-only file.
//!   Changes cannot be made." It stays until the caret moves
//!   (`editor/read_only.rs` draws it with [`read_only_card`]).
//! - **Too big** (past `localBigFileMinimumThreshold`): the file is not
//!   read; the editor area is an empty state, a red error circle, "The file
//!   is 60 MB and can take some time to open." and two links, "Open in
//!   <the file manager>" (the focused one, outlined) and "Open in
//!   associated application". No link opens it in the editor.
//!
//! Sizes are `metrics::READ_ONLY_HINT_*` and `metrics::BIG_FILE_*`, measured
//! on the probe's shots. The tui skin draws the card as a box of three rows
//! (no lock: the mono font has none) and the empty state as centred rows.

use crate::assets::icon;
use crate::skin::Cell;
use crate::theme::{Metrics, Theme};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, BoxShadow, FontWeight, Pixels, Point,
    SharedString, Window,
};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The card's words, Fleet's.
pub const READ_ONLY_TEXT: &str = "Read-only file. Changes cannot be made.";

/// The second link's words, Fleet's.
pub const OPEN_ASSOCIATED: &str = "Open in associated application";

/// Whether the file cannot be written: no write permission bit is set
/// (`chmod 444`, a read-only attribute on Windows). A file only its owner
/// may write, owned by someone else, is not caught (estimate).
pub fn read_only(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().readonly())
}

/// A size in Fleet's whole megabytes: the probe's 63 000 000-byte file read
/// "60 MB", so mebibytes, rounded (estimate between rounding and flooring).
pub fn size_mb(bytes: u64) -> u64 {
    (bytes as f64 / (1024. * 1024.)).round() as u64
}

/// The empty state's sentence, Fleet's words.
pub fn big_file_text(bytes: u64) -> String {
    format!(
        "The file is {} MB and can take some time to open.",
        size_mb(bytes)
    )
}

/// The first link's words: "Open in Dolphin" on the probe's KDE desktop.
pub fn reveal_text() -> String {
    format!("Open in {}", file_manager_name())
}

/// The `Name=` of a desktop entry's `[Desktop Entry]` group.
pub fn desktop_entry_name(text: &str) -> Option<String> {
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry {
            if let Some(name) = line.strip_prefix("Name=") {
                let name = name.trim();
                return (!name.is_empty()).then(|| name.to_string());
            }
        }
    }
    None
}

/// The desktop's file manager by name: Finder, Explorer, else the default
/// handler of folders (`xdg-mime query default inode/directory`, its
/// desktop entry's name), else "File Manager". Read once.
pub fn file_manager_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        if cfg!(target_os = "macos") {
            return "Finder".into();
        }
        if cfg!(windows) {
            return "Explorer".into();
        }
        linux_file_manager().unwrap_or_else(|| "File Manager".into())
    })
}

fn linux_file_manager() -> Option<String> {
    let out = std::process::Command::new("xdg-mime")
        .args(["query", "default", "inode/directory"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let entry = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if entry.is_empty() {
        return None;
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) => dirs.push(PathBuf::from(d)),
        None => {
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(PathBuf::from(home).join(".local/share"));
            }
        }
    }
    let system =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    dirs.extend(
        system
            .split(':')
            .filter(|d| !d.is_empty())
            .map(PathBuf::from),
    );
    dirs.iter()
        .find_map(|d| std::fs::read_to_string(d.join("applications").join(&entry)).ok())
        .filter(|text| is_file_manager(text))
        .and_then(|text| desktop_entry_name(&text))
}

/// M10: whether a desktop entry says it is a file manager (`FileManager`
/// among its `Categories`). Without a desktop session's own default (no
/// `XDG_CURRENT_DESKTOP`, no `mimeapps.list` entry) `xdg-mime` answers the
/// first program that opens folders, RawTherapee on this machine, which is
/// no file manager: the link then says "File Manager".
pub fn is_file_manager(text: &str) -> bool {
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if let Some(list) = line.strip_prefix("Categories=").filter(|_| in_entry) {
            return list.split(';').any(|c| c.trim() == "FileManager");
        }
    }
    false
}

/// The read-only card in Fleet's skin, its top-left at `at` (relative to
/// the editor element).
pub fn read_only_card(at: Point<Pixels>, theme: &Theme, m: &Metrics) -> AnyElement {
    div()
        .absolute()
        .left(at.x)
        .top(at.y)
        .occlude()
        .h(px(m.read_only_hint_height))
        .pl(px(m.read_only_hint_pad_left))
        .pr(px(m.read_only_hint_pad_right))
        .flex()
        .items_center()
        .gap(px(m.read_only_hint_gap))
        .whitespace_nowrap()
        .font_family(theme.ui_font.clone())
        .text_size(px(m.ui_font_size))
        .text_color(theme.text_primary)
        .rounded(px(m.read_only_hint_radius))
        .border_1()
        .border_color(theme.popup_border)
        .bg(theme.popup_bg)
        .shadow(vec![BoxShadow {
            color: theme.shadow_medium,
            offset: point(px(0.), px(m.popup_shadow_offset_y)),
            blur_radius: px(m.popup_shadow_blur),
            spread_radius: px(0.),
            inset: false,
        }])
        .child(icon(
            "expui/general/locked",
            m.icon_size,
            theme.icon_primary,
        ))
        .child(READ_ONLY_TEXT)
        .into_any_element()
}

/// The read-only card in the tui skin: a box of three rows, the words one
/// cell in, its top-left cell at `at`.
pub fn read_only_card_tui(at: Point<Pixels>, theme: &Theme, m: Metrics, cell: Cell) -> AnyElement {
    let cols = Cell::text_cols(READ_ONLY_TEXT) + 4;
    div()
        .absolute()
        .left(at.x)
        .top(at.y)
        .occlude()
        .child(crate::skin::boxed(
            cell,
            cols,
            3,
            Vec::new(),
            Vec::new(),
            div()
                .pl(px(cell.w))
                .whitespace_nowrap()
                .text_color(theme.text_primary)
                .child(READ_ONLY_TEXT)
                .into_any_element(),
            theme.popup_bg,
            theme.popup_border,
            theme,
            m,
        ))
        .into_any_element()
}

/// The big-file empty state: fills the editor's area. `focused` outlines
/// the first link, as Fleet's focus does.
pub fn big_file(
    path: PathBuf,
    bytes: u64,
    focused: bool,
    tui: Option<Cell>,
    theme: &Theme,
    m: &Metrics,
) -> AnyElement {
    let reveal = path.clone();
    let open = path;
    let link = |id: &'static str, label: SharedString, outlined: bool| {
        div()
            .id(id)
            .flex_shrink_0()
            .whitespace_nowrap()
            .cursor_pointer()
            .text_color(theme.link)
            .hover(|s| s.underline())
            .child(label)
            .map(|d| match tui {
                Some(_) => d.when(outlined, |d| d.bg(theme.list_bg_focused)),
                None => d
                    .h(px(m.big_file_line))
                    .flex()
                    .items_center()
                    .px(px(m.big_file_link_pad_x))
                    .border_1()
                    .rounded(px(m.button_radius / 2.))
                    .border_color(if outlined {
                        theme.border_focused
                    } else {
                        gpui::transparent_black()
                    }),
            })
    };
    let first = link("big-file-reveal", reveal_text().into(), focused)
        .on_click(move |_, _: &mut Window, cx: &mut App| cx.reveal_path(&reveal));
    let second = link("big-file-open", OPEN_ASSOCIATED.into(), false)
        .on_click(move |_, _: &mut Window, cx: &mut App| cx.open_with_system(&open));
    let text: SharedString = big_file_text(bytes).into();
    match tui {
        Some(cell) => div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .child(
                div()
                    .h(px(cell.h))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.icon_red)
                    .child("(!)"),
            )
            .child(div().h(px(cell.h)))
            .child(
                div()
                    .h(px(cell.h))
                    .text_color(theme.text_primary)
                    .child(text),
            )
            .child(div().h(px(cell.h)))
            .child(first)
            .child(second)
            .into_any_element(),
        None => div()
            .size_full()
            // The block's centre 1 under the island's (tab row included):
            // centred in the area under the tab row with the row's height,
            // less 2, kept free below (matched on the shots).
            .pb(px((m.editor_tab_bar_height - 2. * m.zoom).max(0.)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .child(icon(
                "expui/status/errorOutline",
                m.big_file_icon,
                theme.icon_red,
            ))
            .child(
                div()
                    .mt(px(m.big_file_icon_gap))
                    .h(px(m.big_file_line))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .text_color(theme.text_primary)
                    .child(text),
            )
            .child(div().mt(px(m.big_file_links_gap)).child(first))
            .child(second)
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_fleet_prints_them() {
        assert_eq!(size_mb(63_000_000), 60);
        assert_eq!(size_mb(20 * 1024 * 1024), 20);
        assert_eq!(
            big_file_text(63_000_000),
            "The file is 60 MB and can take some time to open."
        );
    }

    #[test]
    fn desktop_entry_names() {
        let text = "[Desktop Entry]\nType=Application\nName=Dolphin\nName[de]=Dolphin\n";
        assert_eq!(desktop_entry_name(text).as_deref(), Some("Dolphin"));
        let actions = "[Desktop Action new]\nName=New Window\n[Desktop Entry]\nName=Files\n";
        assert_eq!(desktop_entry_name(actions).as_deref(), Some("Files"));
        assert_eq!(desktop_entry_name("Name=Loose\n"), None);
    }

    #[test]
    fn only_a_file_manager_names_the_link() {
        let dolphin =
            "[Desktop Entry]\nName=Dolphin\nCategories=Qt;KDE;System;FileTools;FileManager;\n";
        assert!(is_file_manager(dolphin));
        let photos = "[Desktop Entry]\nName=RawTherapee\nCategories=Graphics;Photography;\n";
        assert!(!is_file_manager(photos));
        assert!(!is_file_manager("[Desktop Entry]\nName=Loose\n"));
    }

    #[test]
    fn read_only_follows_the_permission_bits() {
        let dir = std::env::temp_dir().join(format!("weep-file-states-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("f.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(!read_only(&file));
        let mut perms = std::fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&file, perms.clone()).unwrap();
        assert!(read_only(&file));
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&file, perms).unwrap();
        assert!(!read_only(&dir.join("missing")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
