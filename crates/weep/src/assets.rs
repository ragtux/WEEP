//! What the binary carries: the icons, the two font families and the
//! bundled themes and keymap.
//!
//! Icons come from three places, all drawn on a 16-unit grid with 1 px
//! strokes so they mix in one toolbar: JetBrains' Apache-licensed `expui`
//! set (`assets/icons/expui`, each file with its own copyright header),
//! WEEP's own drawings (`assets/icons/weep`) and the logo from Noto
//! Emoji (`assets/icons/noto`, Apache-licensed too). gpui paints an SVG as a mask in
//! the current text colour, so every icon is monochrome; only the toolbar's
//! logo is drawn as an image, in its own colours (`toolbar::logo`). The fonts are Inter
//! and JetBrains Mono, both SIL OFL, the two faces Fleet's UI and editor use.

use anyhow::Result;
use gpui::{px, svg, AssetSource, Hsla, SharedString, Styled, Svg};
use std::borrow::Cow;

pub struct Assets;

macro_rules! bundle {
    ($($path:literal),* $(,)?) => {
        const FILES: &[(&str, &[u8])] = &[
            $(($path, include_bytes!(concat!("../assets/", $path)))),*
        ];
    };
}

bundle!(
    // The toolbar's logo, in colour (`toolbar::logo`, through `img`).
    "icons/noto/logo-toolbar.svg",
    // The toolbar's main menu and search, fitted to Fleet's ink (2026-12-09).
    "icons/weep/menu.svg",
    "icons/weep/search.svg",
    "icons/weep/lightning-filled.svg",
    "icons/weep/panel-left.svg",
    "icons/weep/folder.svg", // M10: the startup page's outlined folder
    "icons/weep/panel-bottom.svg",
    "icons/weep/panel-right.svg",
    // The toggles of an open panel: Fleet stripes the panel's band.
    "icons/weep/panel-left-open.svg",
    "icons/weep/panel-bottom-open.svg",
    "icons/weep/panel-right-open.svg",
    "icons/weep/grid.svg",
    "icons/weep/terminal.svg",
    "icons/weep/user-add.svg",
    "icons/weep/git-branch.svg",
    "icons/weep/caption-minimize.svg",
    "icons/weep/caption-maximize.svg",
    "icons/weep/caption-restore.svg",
    "icons/weep/caption-close.svg",
    "icons/weep/panel-left-24.svg",
    "icons/weep/panel-bottom-24.svg",
    "icons/weep/panel-right-24.svg",
    "icons/weep/breakpoint.svg",
    "icons/weep/console.svg",
    "icons/weep/diff.svg",
    "icons/weep/revert-change.svg",
    "icons/weep/reset.svg",
    "icons/weep/snapshot.svg",
    "icons/weep/preview.svg",
    "icons/weep/check.svg",
    "icons/weep/warning-filled.svg",
    "icons/weep/arrow-up.svg",
    "icons/weep/arrow-down.svg",
    "icons/weep/match-case.svg",
    "icons/weep/whole-word.svg",
    "icons/weep/regex.svg",
    "icons/weep/sliders.svg",
    // M10 (search-forms): the Search tool's outlined sliders and folder, and
    // the Notifications popup's crossed bell (WEEP's own drawings).
    "icons/weep/sliders-outline.svg",
    "icons/weep/folder-outline.svg",
    "icons/weep/notifications-off.svg",
    "icons/weep/circle.svg",
    "icons/weep/exclamation.svg",
    "icons/weep/run-gutter.svg",
    // M8 (batch 13): the toolbar's Run & Debug button, outlined as Fleet draws it.
    "icons/weep/run-outline.svg",
    // M8: the Debug tool's watch rows (Fleet's `debugger-nodes/watch`).
    "icons/weep/watch.svg",
    // The zoom indicator's minus, beside expui's `add` (`zoom.rs`).
    "icons/weep/minus.svg",
    // M9: the Rust tools' own marks (`rust_tools.rs`).
    "icons/weep/tests.svg",
    "icons/weep/hierarchy.svg",
    "icons/weep/cargo.svg",
    // The web pack: npm's kind of project in the build tool's tool.
    "icons/weep/npm.svg",
    "icons/weep/coverage.svg",
    "icons/weep/memory.svg",
    "icons/weep/disassembly.svg",
    "icons/weep/stacks.svg",
    // The databases pack: the Database tool's marks (`database_tool.rs`).
    "icons/weep/database.svg",
    "icons/weep/table.svg",
    "icons/weep/column.svg",
    "icons/weep/key.svg",
    // The data grid's last-page button (`data_grid.rs`).
    "icons/weep/last-page.svg",
    // M9: the gutter's marks (`editor/annotate.rs`).
    "icons/weep/mark-implemented.svg",
    "icons/weep/mark-implementing.svg",
    "icons/weep/mark-recursive.svg",
    // M8: the floating debug panel's pause, restart, step over and last
    // button, drawn to batch 13's shot (`debug_panel.rs`).
    "icons/weep/debug-pause.svg",
    "icons/weep/debug-restart.svg",
    "icons/weep/debug-step-over.svg",
    "icons/weep/debug-output.svg",
    // M8: the empty Debug tool's bug, drawn to the twenty-fourth pass's shot.
    "icons/weep/bug.svg",
    // M8: the gutter's execution arrows (the top frame, a caller frame).
    "icons/weep/file-rust.svg",
    "icons/weep/file-toml.svg",
    "icons/weep/file-json.svg",
    "icons/weep/file-markdown.svg",
    // M11: the web languages' (Fleet's "JS" and "TS" tiles and its React
    // atom for both `.jsx` and `.tsx`, as outlines).
    "icons/weep/file-javascript.svg",
    "icons/weep/file-typescript.svg",
    "icons/weep/file-react.svg",
    // The web pack's markup: angle brackets for HTML, a hash for the
    // style sheets (CSS, SCSS and Less).
    "icons/weep/file-html.svg",
    "icons/weep/file-css.svg",
    // The web pack's step 7: the components, a letter each in outline.
    "icons/weep/file-vue.svg",
    "icons/weep/file-svelte.svg",
    "icons/weep/file-astro.svg",
    // C and C++: a C, and a C with two pluses, as Fleet's tiles say them.
    "icons/weep/file-c.svg",
    "icons/weep/file-cpp.svg",
    "icons/weep/file-text.svg",
    "icons/expui/general/menu.svg",
    "icons/expui/general/search.svg",
    "icons/expui/general/settings.svg",
    "icons/expui/general/chevronDown.svg",
    "icons/expui/general/chevronRight.svg",
    "icons/expui/general/chevronUp.svg",
    "icons/expui/general/chevronLeft.svg",
    "icons/expui/general/closeSmall.svg",
    "icons/expui/general/close.svg",
    "icons/expui/general/add.svg",
    "icons/expui/general/moreHorizontal.svg",
    "icons/expui/general/moreVertical.svg",
    "icons/expui/general/splitVertically.svg",
    // The Markdown preview's layouts (`workspace/markdown.rs`).
    "icons/expui/general/splitHorizontally.svg",
    "icons/weep/preview-only.svg",
    "icons/weep/badge-diamond.svg", // a constant's badge in the symbol rows
    "icons/expui/general/copy.svg",
    "icons/expui/general/export.svg", // the data grid's Export to CSV
    "icons/expui/general/edit.svg",
    "icons/expui/general/delete.svg",
    "icons/expui/general/filter.svg",
    "icons/expui/general/collapseAll.svg",
    "icons/expui/general/expandAll.svg",
    "icons/expui/general/refresh.svg",
    "icons/expui/general/undo.svg",
    "icons/expui/general/redo.svg",
    "icons/expui/general/pin.svg",
    "icons/expui/general/locked.svg",
    // M10: the big-file empty state's error circle (`file_states.rs`).
    "icons/expui/status/errorOutline.svg",
    "icons/expui/status/infoOutline.svg",
    "icons/expui/general/show.svg",
    "icons/expui/general/hide.svg",
    "icons/expui/general/user.svg",
    "icons/expui/general/history.svg",
    "icons/expui/general/layout.svg",
    "icons/expui/general/questionMark.svg",
    "icons/expui/run/run.svg",
    "icons/expui/run/debug.svg",
    "icons/expui/run/stop.svg",
    "icons/expui/run/rerun.svg",
    "icons/expui/run/restart.svg",
    // M8: the floating debug panel's buttons (agent E).
    "icons/expui/run/resume.svg",
    "icons/expui/run/pause.svg",
    "icons/expui/run/stepOver.svg",
    "icons/expui/run/stepInto.svg",
    "icons/expui/run/stepOut.svg",
    // M8: the Breakpoints tool's exception breakpoints (agent A).
    "icons/expui/breakpoints/breakpointException.svg",
    "icons/expui/breakpoints/breakpointExceptionDisabled.svg",
    "icons/expui/actions/lightning.svg",
    "icons/expui/actions/replace.svg",
    "icons/expui/toolwindows/notifications.svg",
    "icons/expui/toolwindows/problems.svg",
    "icons/expui/toolwindows/find.svg",
    "icons/expui/toolwindows/project.svg",
    "icons/expui/toolwindows/structure.svg",
    "icons/expui/toolwindows/vcs.svg",
    "icons/expui/toolwindows/commit.svg",
    "icons/expui/toolwindows/build.svg",
    "icons/expui/toolwindows/todo.svg", // M12: the TODO tool
    "icons/expui/nodes/folder.svg",
    "icons/expui/nodes/module.svg",
    "icons/expui/nodes/symlink.svg",
    "icons/expui/nodes/unknown.svg",
    // M7: the completion rows' kind icons and the problems widget's
    // weak-warning icon.
    "icons/expui/nodes/function.svg",
    "icons/expui/nodes/method.svg",
    "icons/expui/nodes/field.svg",
    "icons/expui/nodes/property.svg",
    "icons/expui/nodes/variable.svg",
    "icons/expui/nodes/class.svg",
    "icons/expui/nodes/interface.svg",
    "icons/expui/nodes/enum.svg",
    "icons/expui/nodes/constant.svg",
    "icons/expui/nodes/parameter.svg",
    "icons/expui/nodes/tag.svg",
    "icons/expui/status/warningOutline.svg",
    "icons/expui/fileTypes/toml.svg",
    "icons/expui/fileTypes/json.svg",
    "icons/expui/fileTypes/markdown.svg",
    "icons/expui/fileTypes/text.svg",
    "icons/expui/fileTypes/yaml.svg",
    "icons/expui/fileTypes/html.svg",
    "icons/expui/fileTypes/css.svg",
    "icons/expui/fileTypes/javaScript.svg",
    "icons/expui/fileTypes/typeScript.svg",
    "icons/expui/fileTypes/shell.svg",
    "icons/expui/fileTypes/archive.svg",
    "icons/expui/fileTypes/image.svg",
    "icons/expui/fileTypes/xml.svg",
    "icons/expui/fileTypes/gitignore.svg",
    "icons/expui/fileTypes/unknown.svg",
    "icons/expui/fileTypes/anyType.svg",
    "icons/expui/fileTypes/config.svg",
    "icons/expui/fileTypes/properties.svg",
    "icons/expui/fileTypes/csv.svg",
    "icons/expui/fileTypes/sql.svg",
    "icons/expui/fileTypes/font.svg",
    "icons/expui/fileTypes/docker.svg",
    "icons/expui/status/error.svg",
    "icons/expui/status/warning.svg",
    "icons/expui/status/info.svg",
    "icons/expui/status/success.svg",
    "icons/expui/gutter/bookmark.svg",
    "icons/expui/gutter/fold.svg",
    "icons/expui/gutter/unfold.svg",
);

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(FILES
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

/// The static faces registered at startup, so both families resolve on a
/// machine that has neither installed.
pub fn fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Italic.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-BoldItalic.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf")),
        Cow::Borrowed(include_bytes!(
            "../assets/fonts/JetBrainsMono-BoldItalic.ttf"
        )),
    ]
}

pub const UI_FONT: &str = "Inter";
pub const MONO_FONT: &str = "JetBrains Mono";

/// Bundled themes by the name `--theme` takes.
pub const THEMES: &[(&str, &str)] = &[
    ("dark", include_str!("../assets/themes/dark.json")),
    (
        "dark_purple",
        include_str!("../assets/themes/dark_purple.json"),
    ),
    ("light", include_str!("../assets/themes/light.json")),
];

pub const DEFAULT_KEYMAP: &str = include_str!("../assets/keymap/default.json");

/// WEEP's own actions' chords in a keymap preset (Fleet's file names them
/// not): the IDE's defaults, in Fleet's keymap format, each bound only where
/// the preset leaves it free (`weep_keymap::Keymap::merge_preset`).
pub fn preset_extras(preset: &str) -> Option<&'static str> {
    match preset {
        "intellij" => Some(include_str!("../assets/keymap/intellij-weep.json")),
        _ => None,
    }
}

/// An icon by its path under `assets/icons`, `size` pixels square, painted in `color`.
pub fn icon(path: &str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{path}.svg")))
        .size(px(size))
        .flex_shrink_0()
        .text_color(color)
}

/// A `.txt` file's icon (the scratch files' too), as Fleet's.
pub const TEXT_FILE_ICON: &str = "expui/fileTypes/text";

/// The icon a file row and a tab show for `name`. gpui paints an SVG as a
/// single-colour mask, so only outline drawings survive: the expui
/// file-type icons are filled shapes and would come out as blobs, hence
/// WEEP's own monograms and one generic document for everything else. The
/// language comes from the language table (`weep_lang`), by the file's
/// name or extension.
pub fn file_icon(name: &str) -> &'static str {
    match file_language(name) {
        Some("rust") => "weep/file-rust",
        Some("toml") => "weep/file-toml",
        Some("json" | "jsonc") => "weep/file-json",
        Some("markdown") => "weep/file-markdown",
        Some("javascript") => "weep/file-javascript",
        Some("typescript") => "weep/file-typescript",
        // Fleet shows the React atom for both.
        Some("javascriptreact" | "typescriptreact") => "weep/file-react",
        Some("html") => "weep/file-html",
        Some("css" | "scss" | "less") => "weep/file-css",
        Some("vue") => "weep/file-vue",
        Some("svelte") => "weep/file-svelte",
        Some("astro") => "weep/file-astro",
        Some("c") => "weep/file-c",
        Some("cpp") => "weep/file-cpp",
        _ if extension(name) == "json5" => "weep/file-json",
        // A plain text file, the scratch files New File makes among them:
        // Fleet's text icon is the expui set's four lines, which as lines
        // survive the single-colour mask.
        _ if extension(name) == "txt" => TEXT_FILE_ICON,
        _ => "weep/file-text",
    }
}

/// The language-table id of the file `name`, if the table has its language.
pub fn file_language(name: &str) -> Option<&'static str> {
    weep_lang::of_path(std::path::Path::new(name)).map(|l| l.id)
}

/// `name`'s extension, lower-cased (empty without one).
pub fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_icons_follow_the_language_table() {
        for (name, icon) in [
            ("main.rs", "weep/file-rust"),
            ("Cargo.toml", "weep/file-toml"),
            ("a.json", "weep/file-json"),
            ("a.JSONC", "weep/file-json"),
            ("a.json5", "weep/file-json"),
            ("README.md", "weep/file-markdown"),
            ("app.js", "weep/file-javascript"),
            ("app.mjs", "weep/file-javascript"),
            ("app.cjs", "weep/file-javascript"),
            ("shape.ts", "weep/file-typescript"),
            ("shape.mts", "weep/file-typescript"),
            ("shape.d.ts", "weep/file-typescript"),
            ("view.jsx", "weep/file-react"),
            ("view.TSX", "weep/file-react"),
            ("index.html", "weep/file-html"),
            ("a.HTM", "weep/file-html"),
            ("style.css", "weep/file-css"),
            ("style.scss", "weep/file-css"),
            ("style.less", "weep/file-css"),
            ("tsconfig.json", "weep/file-json"),
            ("App.vue", "weep/file-vue"),
            ("+page.svelte", "weep/file-svelte"),
            ("index.astro", "weep/file-astro"),
            ("list.c", "weep/file-c"),
            ("list.h", "weep/file-c"),
            ("shapes.cpp", "weep/file-cpp"),
            ("shapes.hpp", "weep/file-cpp"),
            ("notes.txt", "expui/fileTypes/text"),
            ("scratch_1.TXT", "expui/fileTypes/text"),
            ("Makefile", "weep/file-text"),
        ] {
            assert_eq!(file_icon(name), icon, "{name}");
        }
        // Every icon named is bundled.
        for icon in [
            "weep/file-javascript",
            "weep/file-typescript",
            "weep/file-react",
            "weep/file-html",
            "weep/file-css",
            "weep/file-vue",
            "weep/file-svelte",
            "weep/file-astro",
            "weep/file-c",
            "weep/file-cpp",
            TEXT_FILE_ICON,
        ] {
            let path = format!("icons/{icon}.svg");
            assert!(FILES.iter().any(|(p, _)| *p == path), "{path}");
        }
    }
}
