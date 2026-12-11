//! What Fleet's Settings tool shows, page by page, read off its pages on
//! 2026-11-02 (batch 8, `docs/fleet-probe.md` seventh pass): the sections
//! and groups of its left tree, each row's label, the `settings.json` key it
//! writes (from `documentation.yaml`), the kind of control and Fleet's
//! default as the page displayed it. Rows whose key Fleet's documentation
//! does not name (the AI rows, inlay hints, the scrollbar toggles, the shell
//! integration rows, the collaboration username) are left out rather than
//! bound to a guessed key.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A list of (JSON value, label) pairs.
    Dropdown(&'static [(&'static str, &'static str)]),
    Text,
    Number,
    Checkbox,
    /// "Edit in settings.json": the value has no control.
    Link,
    /// M10: a toolchain kind's choice (the workspace scope's Toolchains
    /// section): a dropdown showing the toolchain in use, which opens the
    /// "Toolchains" selector. Shown only while a file of the kind is in the
    /// workspace, as Fleet shows its Node.js row.
    Toolchain(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub label: &'static str,
    pub key: &'static str,
    pub kind: Kind,
    /// Fleet's default, as a JSON literal.
    pub default: &'static str,
    /// The secondary line under a checkbox.
    pub description: Option<&'static str>,
    /// Drawn a step in (Fleet indents "Tooltip delay" under its checkbox).
    pub indent: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Group {
    /// None for a section with a single, untitled group (General).
    pub title: Option<&'static str>,
    pub items: &'static [Item],
}

#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub title: &'static str,
    pub groups: &'static [Group],
}

const fn item(label: &'static str, key: &'static str, kind: Kind, default: &'static str) -> Item {
    Item {
        label,
        key,
        kind,
        default,
        description: None,
        indent: false,
    }
}

const fn described(
    label: &'static str,
    key: &'static str,
    default: &'static str,
    description: &'static str,
) -> Item {
    Item {
        label,
        key,
        kind: Kind::Checkbox,
        default,
        description: Some(description),
        indent: false,
    }
}

const fn check(label: &'static str, key: &'static str, default: &'static str) -> Item {
    item(label, key, Kind::Checkbox, default)
}

const fn link(label: &'static str, key: &'static str) -> Item {
    item(label, key, Kind::Link, "null")
}

/// `editor.guides`' link row: its default `[]` as Fleet's reset tooltip
/// names it ("Reset to default: []", Linux probe 2026-12-09).
const fn guides() -> Item {
    item("Visual guides position", "editor.guides", Kind::Link, "[]")
}

const SKINS: &[(&str, &str)] = &[("\"fleet\"", "Fleet"), ("\"tui\"", "Terminal (TUI)")];
// M9, WEEP's own (`weep.tests.runner`).
const TEST_RUNNERS: &[(&str, &str)] = &[
    ("\"cargo\"", "cargo test"),
    ("\"nextest\"", "cargo nextest"),
];
// The web pack's step 2: the mode's choices. The first two labels as
// Fleet's "On reformat" page shows them (`settings-workspace-scope-on-
// reformat.png`); the third was not seen and is WEEP's words. The JSON
// values are an estimate (`docs/web/format.md`).
const TOOL_MODES: &[(&str, &str)] = &[
    ("\"Auto\"", "If detected (run if found in the project)"),
    ("\"Disabled\"", "Never"),
    ("\"Enabled\"", "On every file it takes"),
];
const THEMES: &[(&str, &str)] = &[
    ("\"dark\"", "Fleet Dark"),
    ("\"light\"", "Fleet Light"),
    ("\"dark_purple\"", "Fleet Dark Purple"),
];
/// Fleet's zoom steps are not documented; these are the values the probe
/// has seen it accept (estimate), and past Fleet's 2.0 WEEP's own up to its
/// 3.0 (`weep_settings::ZOOM_MAX`).
const ZOOMS: &[(&str, &str)] = &[
    ("0.7", "70%"),
    ("0.8", "80%"),
    ("0.9", "90%"),
    ("1.0", "100%"),
    ("1.1", "110%"),
    ("1.25", "125%"),
    ("1.5", "150%"),
    ("1.75", "175%"),
    ("2.0", "200%"),
    ("2.5", "250%"),
    ("3.0", "300%"),
];
const KEYMAPS: &[(&str, &str)] = &[
    ("\"fleet\"", "Fleet"),
    ("\"intellij\"", "IntelliJ IDEA"),
    ("\"ij-classic\"", "IntelliJ IDEA Classic"),
    ("\"visual-studio\"", "Visual Studio"),
    ("\"vscode\"", "VS Code"),
    ("\"sublimeText\"", "Sublime Text"),
    ("\"eclipse\"", "Eclipse"),
    ("\"emacs\"", "Emacs"),
];
const AUTO_SAVE: &[(&str, &str)] = &[
    ("\"Off\"", "Off"),
    ("\"OnFocus\"", "On focus change"),
    ("\"AfterDelay\"", "After delay"),
];
const FONTS: &[(&str, &str)] = &[
    ("\"JetBrains Mono\"", "JetBrains Mono"),
    ("\"Cascadia Mono\"", "Cascadia Mono"),
    ("\"Consolas\"", "Consolas"),
    ("\"Courier New\"", "Courier New"),
];
const WHITESPACE: &[(&str, &str)] = &[("false", "None"), ("true", "All")];
const LINE_NUMBERS: &[(&str, &str)] = &[
    ("\"On\"", "On"),
    ("\"Off\"", "Off"),
    ("\"Relative\"", "Relative"),
];
const INDENT: &[(&str, &str)] = &[("\"Spaces\"", "Spaces"), ("\"Tabs\"", "Tabs")];
// Fleet's values as its Settings dropdown writes them (sixteenth pass): Block,
// Outline, Underline, Vertical (the default) and VerticalThin; WEEP draws the
// three listed.
const CARETS: &[(&str, &str)] = &[
    ("\"Vertical\"", "Vertical"),
    ("\"Block\"", "Block"),
    ("\"Underline\"", "Underline"),
];
const CLICKS: &[(&str, &str)] = &[
    ("\"Single\"", "Single click"),
    ("\"Double\"", "Double click"),
];
const TERMINAL_CARETS: &[(&str, &str)] = &[
    ("null", "Same as in the editor"),
    ("\"Vertical\"", "Vertical"),
    ("\"Block\"", "Block"),
    ("\"Underline\"", "Underline"),
];

/// The web pack's step 2: Fleet's "On reformat" group (Tools), its keys
/// from `documentation.yaml`, its labels and defaults as Fleet's page shows
/// them (`settings-workspace-scope-on-reformat.png` and `-end.png`, the
/// forms pass) but Prettier's mode, which is WEEP's `Auto` where Fleet's
/// page shows "Never" (the owner's decision 5). Shown only while the
/// workspace holds a file a row's glob takes (`settings_view`,
/// [`formatting_key`]).
const ON_REFORMAT: Group = Group {
    title: Some("On reformat"),
    items: &[
        item(
            "Run Prettier",
            "prettier.mode",
            Kind::Dropdown(TOOL_MODES),
            "\"Auto\"",
        ),
        item(
            "Run for files",
            "prettier.applicableFilesGlob",
            Kind::Text,
            "\"{**/*,*}.{js,ts,jsx,tsx,vue,svelte,astro}\"",
        ),
        item(
            "Path to Prettier binary",
            "prettier.specificBinary",
            Kind::Text,
            "\"\"",
        ),
        item(
            "Run ESLint",
            "nodejs.editor.formatOnSave.eslint.mode",
            Kind::Dropdown(TOOL_MODES),
            "\"Auto\"",
        ),
        item(
            "Run for files",
            "nodejs.editor.formatOnSave.eslint.glob",
            Kind::Text,
            "\"{**/*,*}.{js,ts,jsx,tsx,vue,svelte,astro}\"",
        ),
        item(
            "Run StyleLint",
            "nodejs.editor.formatOnSave.stylelint.mode",
            Kind::Dropdown(TOOL_MODES),
            "\"Auto\"",
        ),
        item(
            "Run for files",
            "nodejs.editor.formatOnSave.stylelint.glob",
            Kind::Text,
            "\"{**/*,*}.{css, less, scss}\"",
        ),
    ],
};

/// Whether `key` is one of the "On reformat" rows' (a formatter row's key
/// in `weep_lang::formatters`), which show only where a tool may run.
pub fn formatting_key(key: &str) -> bool {
    weep_lang::formatters::FORMATTERS
        .iter()
        .any(|row| row.mode_key == key || row.glob_key == key || row.binary_key == Some(key))
}

pub const SECTIONS: &[Section] = &[
    Section {
        title: "General",
        groups: &[Group {
            title: None,
            items: &[
                item("Theme", "theme", Kind::Dropdown(THEMES), "\"dark\""),
                // WEEP's own row: Fleet has no skin (`weep.skin`).
                item("Skin", "weep.skin", Kind::Dropdown(SKINS), "\"fleet\""),
                item("Zoom", "zoomLevel", Kind::Dropdown(ZOOMS), "1.0"),
                item("Keymap", "keymap", Kind::Dropdown(KEYMAPS), "\"fleet\""),
                item("Auto save", "autoSave", Kind::Dropdown(AUTO_SAVE), "\"OnFocus\""),
                // WEEP's own row: Fleet has no frame rate overlay (`frame_meter.rs`).
                described(
                    "Show the frame rate",
                    "weep.showFrameRate",
                    "true",
                    "Count the frames the window paints in a second, with the last frame's time, the longest of that second and a graph of the rate, in its corner",
                ),
                // WEEP's own row: Linux's caption drawn by WEEP (`window_frame.rs`).
                described(
                    "Custom title bar",
                    "weep.window.customTitleBar",
                    "true",
                    "On Linux, the toolbar is the window's title bar, with WEEP's own caption buttons, where the system allows it; off, the system's title bar",
                ),
                // Fleet's row as its General page shows it (the vim probe,
                // `21-settings-vim.png`); Fleet links "limited features".
                described(
                    "Enable Vim emulation",
                    "vimEmulationEnabled",
                    "false",
                    "Experimental version with limited features",
                ),
                // WEEP's own rows: vim mode beyond the editor (`crate::vim`).
                described(
                    "Vim keys in lists",
                    "weep.vim.lists",
                    "true",
                    "With Vim emulation, j and k, gg and G, Ctrl+D and Ctrl+U and / move in the tools' lists and the Files tree, and Ctrl+W moves between the panels and the editor",
                ),
                described(
                    "Vim normal mode in fields",
                    "weep.vim.fields",
                    "true",
                    "With Vim emulation, Escape in a single-line field (find, Goto, the prompts) goes to normal mode; a second Escape closes it",
                ),
            ],
        }],
    },
    Section {
        title: "Editor",
        groups: &[
            Group {
                title: Some("Font"),
                items: &[
                    item("Font", "editor.fontFamily", Kind::Dropdown(FONTS), "\"JetBrains Mono\""),
                    item("Font size", "editor.fontSize", Kind::Number, "13.0"),
                    item("Line height", "editor.lineSpacing", Kind::Number, "1.7"),
                    check("Enable ligatures", "editor.ligatures", "true"),
                ],
            },
            Group {
                title: Some("Appearance"),
                items: &[
                    check("Enable soft wraps", "editor.softWrapEnabled", "false"),
                    item("Show whitespace", "editor.renderWhitespace", Kind::Dropdown(WHITESPACE), "false"),
                    check("Show indent guides", "editor.showIndentGuides", "true"),
                    described(
                        "Show code interlines",
                        "editor.showCodeVision",
                        "true",
                        "Show markers in the code with the number of usages and implementations (code vision)",
                    ),
                    described(
                        "Show sticky lines",
                        "editor.showStickyLines",
                        "true",
                        "Show the nested scopes at the top of the editor while scrolling",
                    ),
                    check("Show inspections status in the top-right corner", "editor.showFileStatus", "true"),
                    check(
                        "Show Gradle / Maven project auto-import widget in the top-right corner",
                        "editor.showAutoImportWidget",
                        "true",
                    ),
                    check("Show run icons in the gutter", "editor.renderRunInGutter", "true"),
                    // M8: the label is the documentation's line (estimate: Fleet's page unprobed).
                    check("Show breakpoints in the gutter", "editor.showBreakpoints", "true"),
                    // M9, WEEP's own rows (`docs/rust-tools.md`): Fleet has none of the three.
                    described(
                        "Show problems at line ends",
                        "weep.editor.showInlineProblems",
                        "true",
                        "Show a line's worst problem after its end, and the labels of the spans related to a problem",
                    ),
                    described(
                        "Show implementation and recursion marks in the gutter",
                        "weep.editor.showGutterMarks",
                        "true",
                        "Mark items that have implementations, items that implement a trait's, and recursive calls",
                    ),
                    // M12, WEEP's own: Fleet's code vision names no author.
                    described(
                        "Show the code author",
                        "weep.editor.showCodeAuthor",
                        "false",
                        "Name the author of most of a declaration's lines, from Git, in its code interline",
                    ),
                    check("Show coverage in the gutter", "weep.coverage.showInGutter", "true"),
                    item("Line numbers", "editor.lineNumbers", Kind::Dropdown(LINE_NUMBERS), "\"On\""),
                    check("Show visual guides", "editor.showVisualGuides", "true"),
                    guides(),
                    check(
                        "Show problems and documentation tooltip on hover",
                        "editor.showTooltipOnHover",
                        "true",
                    ),
                    Item {
                        label: "Tooltip delay",
                        key: "editor.hoverTooltipDelayMs",
                        kind: Kind::Number,
                        default: "500",
                        description: None,
                        indent: true,
                    },
                ],
            },
            Group {
                title: Some("Code"),
                items: &[
                    item("Indent using", "editor.indentStyle", Kind::Dropdown(INDENT), "\"Spaces\""),
                    item("Tab size", "editor.tabSize", Kind::Number, "4"),
                    described(
                        "Automatically detect indentation based on file content",
                        "editor.autoDetectIndentation",
                        "true",
                        "Overrides tab size and indentation style settings",
                    ),
                    check("Auto-indent on code editing", "enableIndenter", "true"),
                    check("Reformat code on save", "editor.formatOnSave", "false"),
                    check("Remove trailing spaces on save", "trimTrailingSpacesOnSave", "true"),
                    check("Preselect symbol name on rename refactoring", "rename.selectOnRename", "true"),
                    described(
                        "Honor \"CamelHumps\" and \"snake_case\"",
                        "editor.honorCamelHumps",
                        "false",
                        "Treat word parts as separate words in camel- and snake-case identifiers and literals",
                    ),
                ],
            },
            // Fleet's spellchecker has no row on Fleet's page (probed 2026-12-10:
            // "spell" finds nothing); these are WEEP's, at the owner's ask, the
            // switch on Fleet's own key and default, the labels estimates.
            Group {
                title: Some("Spelling"),
                items: &[
                    described(
                        "Check spelling",
                        "spellchecker.daemon.enable",
                        "false",
                        "Underline misspelled words in text files, Markdown, and the comments and strings of code",
                    ),
                    Item {
                        label: "Correct common misspellings while typing",
                        key: "weep.autocorrect.enabled",
                        kind: Kind::Checkbox,
                        default: "true",
                        description: Some("In text files and Markdown, as a word is ended by a space or punctuation"),
                        indent: true,
                    },
                    item("Custom dictionaries", "spellchecker.dictionaries.hunspell", Kind::Link, "[]"),
                    item("Autocorrect replacements", "weep.autocorrect.replacements", Kind::Link, "{}"),
                ],
            },
            // M7: the Smart Mode rows. Fleet's page for them was not shot
            // (batch 12); the labels are estimates, the keys and defaults
            // from `documentation.yaml`.
            Group {
                title: Some("Smart Mode"),
                items: &[
                    described(
                        "Semantic highlighting",
                        "editor.semanticHighlighting",
                        "true",
                        "Highlight code based on its semantics, as the language server resolves it",
                    ),
                    item("Completion auto popup delay", "completion.autoPopupDelay", Kind::Number, "100"),
                    check("Rename symbol usages automatically when typing", "rename.autoRenameOnTyping", "true"),
                ],
            },
            Group {
                title: Some("Tabs"),
                items: &[
                    check("Show editor tabs", "editor.showTabs", "true"),
                    item("Tab limit", "editor.tabLimit", Kind::Number, "10"),
                    check("Enable preview tab", "editor.previewTab", "true"),
                ],
            },
            Group {
                title: Some("Caret"),
                items: &[
                    check("Enable caret blinking", "editor.caretBlinkingEnabled", "true"),
                    check("Enable smooth caret animation", "editor.caretSmoothAnimation", "true"),
                    item("Caret shape", "editor.caretShape", Kind::Dropdown(CARETS), "\"Vertical\""),
                ],
            },
            Group {
                title: Some("New File"),
                items: &[
                    check(
                        "Create temporary file using New File action",
                        "createScratchOnNewFile",
                        "true",
                    ),
                    check(
                        "Suggest file templates for new files",
                        "editor.showFileTemplatesSuggestion",
                        "true",
                    ),
                ],
            },
        ],
    },
    Section {
        title: "Tools",
        groups: &[
            Group {
                title: Some("Gradle"),
                items: &[check(
                    "Automatically import project model when build script is saved",
                    "gradle.autoImportOnSave",
                    "true",
                )],
            },
            ON_REFORMAT,
            Group {
                title: Some("Files"),
                items: &[
                    described(
                        "Enable compact folders",
                        "files.compactDirectories",
                        "true",
                        "Display nested subfolders in a compact, single-line view to save vertical space",
                    ),
                    check("Select open file in Files tool", "files.selectOpenedFile", "true"),
                    item("Open file on", "files.openFileMode", Kind::Dropdown(CLICKS), "\"Single\""),
                    item("Expand folder on", "files.toggleFolderMode", Kind::Dropdown(CLICKS), "\"Double\""),
                    link("Exclude", "files.exclude"),
                ],
            },
            // M12, WEEP's own (`weep.todo.patterns`): the TODO tool's patterns.
            Group {
                title: Some("TODO"),
                items: &[link("Patterns", "weep.todo.patterns")],
            },
            Group {
                title: Some("Run and Debug"),
                items: &[
                    check("Show floating debug toolbar", "editor.showFloatingDebugPanel", "false"),
                    // M9, WEEP's own rows (`docs/rust-tools.md`).
                    item("Run tests with", "weep.tests.runner", Kind::Dropdown(TEST_RUNNERS), "\"cargo\""),
                    described(
                        "Don't step into the standard library",
                        "weep.debugger.skipStdlibInStepping",
                        "false",
                        "A step into std, core or alloc carries on out of it",
                    ),
                    described(
                        "Don't step into dependencies",
                        "weep.debugger.skipDependenciesInStepping",
                        "false",
                        "A step into a crate that Cargo.lock takes from a registry or git carries on out of it",
                    ),
                    described(
                        "Look up crates on crates.io",
                        "weep.cargo.registryLookups",
                        "false",
                        "On: the crate names you type or list in Cargo.toml are sent to crates.io to complete them and to show their versions. Off: WEEP sends nothing",
                    ),
                    // The web pack, WEEP's own row (`docs/web/package.md`).
                    described(
                        "Look up packages on the npm registry",
                        "weep.npm.registryLookups",
                        "false",
                        "On: the package names you type or list in package.json are sent to registry.npmjs.org to complete them and to show their versions. Off: WEEP sends nothing",
                    ),
                ],
            },
            Group {
                title: Some("Git"),
                items: &[
                    check("Auto-fetch repositories", "git.autoFetch", "true"),
                    Item {
                        label: "Auto-fetch interval",
                        key: "git.fetchInterval",
                        kind: Kind::Number,
                        default: "15.0",
                        description: None,
                        indent: true,
                    },
                    check("Show changes in the gutter", "editor.showLineStatus", "true"),
                    check("Show confirmation on push", "git.push.confirm", "true"),
                    check("Show confirmation on revert", "git.revert.confirm", "true"),
                    check(
                        "Show conflicts in 3 sides view",
                        "git.enable3WayDiffView",
                        "false",
                    ),
                ],
            },
            Group {
                title: Some("Terminal"),
                items: &[
                    item("Font", "terminal.fontFamily", Kind::Dropdown(FONTS), "\"JetBrains Mono\""),
                    item("Font size", "terminal.fontSize", Kind::Number, "13.0"),
                    item("Line height", "terminal.lineSpacing", Kind::Number, "1.7"),
                    item("Caret shape", "terminal.caretShape", Kind::Dropdown(TERMINAL_CARETS), "null"),
                    check("Clear terminal on ⌘K", "terminal.clearTerminalOnCmdK", "false"),
                    check("Focus editor on Esc", "terminal.enableFocusEditorOnEsc", "false"),
                    check("Copy to clipboard on selection", "terminal.copyOnSelection", "false"),
                    check("Terminal bell", "terminal.bell", "true"),
                    check("Launch terminal in new workspaces", "launchTerminalOnOpen", "false"),
                    item("Default profile", "terminal.profile.default", Kind::Text, "\"pwsh\""),
                    link("Terminal profiles", "terminal.profiles"),
                ],
            },
            Group {
                title: Some("Docker"),
                items: &[item(
                    "Docker executable",
                    "docker.executable.path",
                    Kind::Text,
                    "\"docker\"",
                )],
            },
        ],
    },
    Section {
        title: "Application",
        groups: &[
            Group {
                title: Some("Appearance"),
                items: &[
                    check("Enable UI animations", "animationEnabled", "true"),
                    // Fleet's keys (its page's place for them was not seen);
                    // the time is WEEP's own (`smooth_scroll.rs`).
                    described(
                        "Smooth scrolling",
                        "smoothScrolling",
                        "false",
                        "Animate the scroll of a mouse wheel's notch; a touchpad's scroll is left as it is",
                    ),
                    Item {
                        label: "Smooth scrolling time, ms",
                        key: "weep.smoothScrolling.duration",
                        kind: Kind::Number,
                        default: "150",
                        description: None,
                        indent: true,
                    },
                    item("Scroll sensitivity", "scrollSensitivity", Kind::Number, "1.0"),
                    // WEEP's own (`zoom.rs`): Fleet has no wheel zoom.
                    described(
                        "Zoom with Ctrl+mouse wheel",
                        "weep.mouseWheelZoom",
                        "true",
                        "Cmd on macOS. The text under the pointer, a split's editors or a terminal; with Alt (Option) too, the whole window",
                    ),
                    check("Show key combinations when using shortcuts", "showShortcuts", "false"),
                ],
            },
            Group {
                title: Some("Status Bar"),
                items: &[
                    check(
                        "Show file language, encoding, and current line",
                        "editor.showFileDetails",
                        "true",
                    ),
                    check("Show navigation breadcrumbs", "editor.showNavBar", "true"),
                ],
            },
            Group {
                title: Some("Window"),
                items: &[
                    check("Reopen workspaces on startup", "restoreWorkspacesOnStartup", "true"),
                    check(
                        "Show startup page when closing the last window",
                        "showEmptyStateOnLastClosedWindow",
                        // WEEP's default, not Fleet's (`weep-settings::workbench`).
                        "false",
                    ),
                    check("Confirm before quitting", "warn.before.quitting", "false"),
                ],
            },
        ],
    },
];

/// M10: the workspace scope (`settings-workspace-scope.png`,
/// `f-ws-*.png`): what Fleet's page shows for the workspace's
/// `.fleet/settings.json`, less what WEEP does not do. Left out: General's
/// "Exclude folders from workspace" (`excluded`, which WEEP does not read)
/// and "Run and Debug" ("Reload classes after compilation": the JVM's).
/// Tools' "On reformat" came with the web pack's step 2.
pub fn workspace_sections() -> &'static [Section] {
    static SECTIONS: std::sync::OnceLock<Vec<Section>> = std::sync::OnceLock::new();
    SECTIONS.get_or_init(|| {
        let mut sections = WORKSPACE_FIXED.to_vec();
        sections.insert(1, toolchains_section(&crate::pack::toolchain_kinds()));
        sections
    })
}

/// M12: the workspace scope's Toolchains section: the "Add toolchain"
/// link, then a titled row per toolchain kind the language table's rows
/// name (each shown only while a file of the kind is in the workspace).
/// Built once and kept for the program's life.
fn toolchains_section(kinds: &[&'static weep_toolchain::Kind]) -> Section {
    const ADD: &[Item] = &[link("Add toolchain", "toolchains")];
    let mut groups = vec![Group {
        title: None,
        items: ADD,
    }];
    for kind in kinds {
        let row = item(kind.name, "toolchains", Kind::Toolchain(kind.id), "null");
        groups.push(Group {
            title: Some(kind.name),
            items: Box::leak(Box::new([row])),
        });
    }
    Section {
        title: "Toolchains",
        groups: Box::leak(groups.into_boxed_slice()),
    }
}

/// The workspace scope's sections but Toolchains, which
/// [`workspace_sections`] puts second.
const WORKSPACE_FIXED: &[Section] = &[
    Section {
        title: "General",
        groups: &[Group {
            title: None,
            items: &[item(
                "Auto save",
                "autoSave",
                Kind::Dropdown(AUTO_SAVE),
                "\"OnFocus\"",
            )],
        }],
    },
    Section {
        title: "Editor",
        groups: &[
            Group {
                title: Some("Appearance"),
                items: &[guides()],
            },
            Group {
                title: Some("Code"),
                items: &[check(
                    "Reformat code on save",
                    "editor.formatOnSave",
                    "false",
                )],
            },
        ],
    },
    Section {
        title: "Tools",
        groups: &[
            Group {
                title: Some("Gradle"),
                items: &[check(
                    "Automatically import project model when build script is saved",
                    "gradle.autoImportOnSave",
                    "true",
                )],
            },
            ON_REFORMAT,
            Group {
                title: Some("Files"),
                items: &[link("Exclude", "files.exclude")],
            },
        ],
    },
];

/// The label of a dropdown option for a JSON value, or the value's own text.
pub fn option_label(options: &[(&str, &str)], value: &serde_json::Value) -> String {
    for (json, label) in options {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
            if values_equal(&v, value) {
                return (*label).to_string();
            }
        }
    }
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Equality that treats `1` and `1.0` as the same number and compares
/// strings without case.
pub fn values_equal(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value::*;
    match (a, b) {
        (Number(x), Number(y)) => {
            (x.as_f64().unwrap_or(f64::NAN) - y.as_f64().unwrap_or(f64::NAN)).abs() < 1e-9
        }
        (String(x), String(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_and_keys_are_unique() {
        let mut keys = Vec::new();
        for s in SECTIONS {
            for g in s.groups {
                for i in g.items {
                    serde_json::from_str::<serde_json::Value>(i.default)
                        .unwrap_or_else(|e| panic!("{}: {e}", i.key));
                    assert!(!keys.contains(&i.key), "duplicate {}", i.key);
                    keys.push(i.key);
                    if let Kind::Dropdown(options) = i.kind {
                        let default: serde_json::Value = serde_json::from_str(i.default).unwrap();
                        assert!(
                            options.iter().any(|(json, _)| {
                                values_equal(&serde_json::from_str(json).unwrap(), &default)
                            }),
                            "{}: default not among its options",
                            i.key
                        );
                    }
                }
            }
        }
        assert_eq!(option_label(ZOOMS, &serde_json::json!(1)), "100%");
    }

    #[test]
    fn the_on_reformat_rows_are_the_formatter_rows_keys_and_defaults() {
        let of = |key: &str| ON_REFORMAT.items.iter().find(|i| i.key == key);
        for row in weep_lang::formatters::FORMATTERS {
            let mode = of(row.mode_key).unwrap();
            assert_eq!(
                mode.default,
                format!("\"{}\"", row.mode_default.key()),
                "{}",
                row.id
            );
            let glob = of(row.glob_key).unwrap();
            assert_eq!(
                glob.default,
                format!("\"{}\"", row.glob_default),
                "{}",
                row.id
            );
            assert_eq!(
                row.binary_key.is_some(),
                row.binary_key.and_then(of).is_some()
            );
        }
        assert!(ON_REFORMAT.items.iter().all(|i| formatting_key(i.key)));
        assert!(!formatting_key("editor.formatOnSave"));
    }

    #[test]
    fn the_workspace_scope_uses_the_global_keys() {
        let global: Vec<&str> = SECTIONS
            .iter()
            .flat_map(|s| s.groups.iter().flat_map(|g| g.items.iter().map(|i| i.key)))
            .collect();
        for s in workspace_sections() {
            for g in s.groups {
                for i in g.items {
                    assert!(
                        global.contains(&i.key) || i.key == "toolchains",
                        "{} is not a key of the Global scope",
                        i.key
                    );
                }
            }
        }
        // Fleet's order of sections in the workspace scope.
        let titles: Vec<&str> = workspace_sections().iter().map(|s| s.title).collect();
        assert_eq!(titles, ["General", "Toolchains", "Editor", "Tools"]);
    }
}
