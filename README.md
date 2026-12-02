<p align="center">
  <img src="docs/img/marks/weep.svg" alt="WEEP" width="112" height="112">
</p>

<h1 align="center">WEEP</h1>

<p align="center"><strong>Fleet's shape, the IDEs' tools, native.</strong></p>

<p align="center">
  <img alt="100% Rust" src="https://img.shields.io/badge/100%25-Rust-2A7DEB?style=flat-square&logo=rust&logoColor=white">
  <img alt="Linux, Windows, macOS" src="https://img.shields.io/badge/Linux%20%7C%20Windows%20%7C%20macOS-2b2b2b?style=flat-square">
  <img alt="MIT licensed" src="https://img.shields.io/badge/license-MIT-2b2b2b?style=flat-square">
  <img alt="Pre-release, v0.2.0" src="https://img.shields.io/badge/status-pre--release%20·%20v0.2.0-EC5D6F?style=flat-square">
</p>

<p align="center">
  <a href="#status">Status</a> ·
  <a href="#the-window">The window</a> ·
  <a href="#the-editor">Editor</a> ·
  <a href="#the-tools">Tools</a> ·
  <a href="#smart-mode">Smart Mode</a> ·
  <a href="#measured-against-fleet">Measured</a> ·
  <a href="#build-and-run">Build</a> ·
  <a href="#roadmap">Roadmap</a> ·
  <a href="https://weep.cc">Manual</a>
</p>

WEEP is a native code editor written in Rust on [GPUI](https://gpui.rs), built to look and
behave like [JetBrains Fleet](https://www.jetbrains.com/fleet/): the islands layout, the
Files, Search, Git, Terminal and Run tools, Fleet's own theme, keymap and settings files
loaded unchanged, and every size and color read off a running copy rather than guessed at.
No JVM, no account, no telemetry. It is an independent project and is not affiliated with
JetBrains.

Fleet is the base, not the end. The goal is one program to stay in for many languages:
onto Fleet's frame come the tools the other JetBrains IDEs give each language (RustRover's
for Rust first, then DataGrip's for databases and WebStorm's for the web, then Rider's,
PyCharm's, GoLand's and IntelliJ IDEA's), rebuilt on
open language servers, debug adapters and each language's own tools. They stay out of
sight until a file of their language is in the workspace, so an empty WEEP is still the
light editor Fleet set out to be. Today Rust is the one language with more than
highlighting; see the [roadmap](#roadmap).

<img src="docs/img/app/workspace.png" alt="The WEEP window on its own repository on macOS: the Files tool on the left with git status, a Rust file from the language-server crate in the editor, the Git tool docked below with a commit field, changed files and unsynced commits, and Text Search results for 'edit' grouped by file on the right.">

*WEEP on its own source: the Files tree with git status, a Rust file in the editor, the Git
tool docked below with its commit field and changed files, and find-in-files results on the
right — Fleet's islands at Fleet's sizes, in Fleet Dark's colors, on macOS.*

## Status

Milestones M0 to M6 built, M7's first pass, M8 and M9 built. WEEP clones Fleet 1.48 as it behaves without
Smart Mode first — the shell, the editor, Files, Goto, Search, Git, Terminal, Run, Settings,
themes and keymaps — and then adds Smart Mode through language servers in place of Fleet's
IntelliJ backend. Rust uses rust-analyzer, the same server as Fleet. Other languages
share the same Smart Mode tools. Against the tables Fleet 1.48.261 ships, WEEP binds
145 of its 203 default-chord action ids, reads 104 of its 430 `settings.json` keys and
paints 199 of its 684 theme color keys. M9, the first step past Fleet, adds the Rust
tools Fleet lacks, after a probe of RustRover: a test runner, call hierarchy, a Cargo
tool, coverage, `Cargo.toml` help, and memory, disassembly and parallel stacks in the
debugger. None of those could be measured against Fleet; they are built from pieces that
were.

> **Keep your work in version control.** WEEP is v0.2.0, a pre-release. It saves
> files in place and autosaves by default, as Fleet does; many sizes on the newest surfaces
> are still estimates until their probe scenes run against Fleet.

## The window

Fleet's frame: a toolbar along the top, the editor island in the middle, and left, bottom
and right panels around it, each an island with its own tab row of tools, draggable
splitters and remembered widths. Editor tabs with preview tabs, drag to reorder and Fleet's
close commands; splits that share one document per file, each view keeping its own carets,
folds and scroll. `zoomLevel` scales every metric by one factor. On Windows WEEP draws
Fleet's own caption; elsewhere it keeps the desktop's title bar, as Fleet does.

## The editor

Everything Fleet does to a plain text file: multiple carets (add above and below, select
next and all occurrences, Alt+click), find and replace with case, word and regex toggles,
folding with the gutter chevrons and sticky lines, expand and shrink selection, bracket
matching, indent guides, soft wrap, the indenter and auto-pairs, `.editorconfig`, trailing
space trimming, autosave, line-ending and case commands, and paste from history.
Highlighting is tree-sitter (Rust, C, C++, Go, JavaScript/JSX, TypeScript/TSX,
JSON, TOML and Markdown) mapped onto Fleet's
`textAttributes` keys, so a Fleet theme colors it unchanged.

## The tools

- **Goto** — Fleet's popup with its Goto, Actions, Tools and Text Search tabs and a preview
  under the list: files, symbols, every action with its chord, recent files and workspaces.
- **Text Search** — find and replace across the workspace with Fleet's query fields, through
  open documents and on disk; the Search tool shows the same results as a tree.
- **Files** — compact folders, git status, multi-select, drag and drop, hidden files,
  inline rename, the right-click menu and Fleet's keyboard highlight mode.
- **Git and History** — status in the tree and the gutter, staging and commit, unsynced
  commits with Push, history, blame, the side-by-side Changed Files tab with staging and
  Revert, pull, fetch and the branch menu.
- **Terminal** — a shell on a real PTY through `alacritty_terminal`, with Fleet's
  `terminal.profiles`, in tabs. Closing a window closes its terminals, without asking, and
  what runs in them ends. A program that ignores its terminal closing can run on, past
  quitting WEEP too.
- **Run** — `.fleet/run.json` in Fleet's format, the gutter's run icons, a Run tab per
  configuration with its output, and the problems widget.
  Stop ends everything the run started (SIGTERM, then SIGCONT, to its process group;
  `taskkill /T` on Windows), and so does quitting WEEP. On Unix this also works once the
  main process has exited, for as long as something it started holds the run's output
  open. Killing WEEP itself, or Ctrl+C in the terminal it was started from, does not
  stop the runs. Closing one of several windows leaves its runs going until then. A process that
  moves to another group or session is out of reach. On Unix a run has no terminal: opening
  `/dev/tty` (a password prompt, say) fails at once. With unsaved changes, closing a window
  or quitting (for every window at once) asks first; on macOS the Dock's Quit cannot be
  asked about, and unsaved changes are lost (read in gpui's source, not tried; a logout
  looks the same).
- **Settings** — Fleet's Settings pages as an editor tab, every row bound to its key and
  writing your `settings.json`. Menus, confirm dialogs, toasts and the Notifications popup
  are Fleet's too.

## Smart Mode

Click the lightning in the toolbar to enable Smart Mode. Opening files starts the
appropriate servers for that workspace. Depending on the server, Smart Mode provides
completion, parameter info, hover, diagnostics and quick fixes, navigation, cross-file
rename, formatting, semantic highlighting, inlay hints and code vision.

| Source | Language server | Debug adapter |
| --- | --- | --- |
| C and C++ | clangd | lldb-dap |
| Go | gopls | Delve (`dlv dap`) |
| Rust | rust-analyzer (also discovered through rustup) | lldb-dap |
| JavaScript and TypeScript | typescript-language-server or vtsls | Microsoft js-debug with Node.js |
| Python | pyright-langserver, basedpyright-langserver or pylsp | debugpy |
| Lua | lua-language-server | lua-debug with its bundled Lua 5.4 |

WEEP looks up tools on `PATH`. For JavaScript, install the TypeScript SDK alongside
the language server. For debugging, set `WEEP_JS_DEBUG_PATH` to the extracted
standalone js-debug directory or its `src/dapDebugServer.js`. Python uses the
project's `.venv` when present. Additional server mappings are in
[`weep-lsp/src/servers.rs`](crates/weep-lsp/src/servers.rs).

Click the gutter to set a breakpoint. **Debug in Context** (Alt+Shift+R on Windows
and Linux, Cmd+Alt+R on macOS) uses the configuration at the caret, a source
runnable or the remembered debug target. With none selected it debugs the active
source file. Standalone C/C++ and Rust files build with debug information in a
temporary directory. Cargo projects use Cargo, and Go modules use the file's package.
For a multi-file C++ build, point a `.fleet/run.json` command at the built executable.
Node runs JavaScript directly and needs a runtime that supports the TypeScript used
by the script.

## Measured against Fleet

Fleet is the reference, and "looks like Fleet" is measured rather than felt. A probe scene
is played into Fleet and into WEEP with real input, both are captured at the same zoom, and
`tools/fleet-probe/compare.py` holds every island, tab-row and status-bar edge to within one
logical pixel and every color to the theme's exact value. Every size lives in one table
(`metrics` in `crates/weep/src/theme.rs`), and `docs/fleet-probe.md` records where each
value came from or marks it as an estimate. `tools/fleet-probe/inventory.py` and
`coverage.py` count what Fleet ships and how much of it WEEP covers.

Fleet's file formats are WEEP's: themes, keymaps and settings use Fleet's keys and action ids
verbatim, so Fleet files load unchanged, and WEEP falls back to Fleet's own `settings.json` so
an existing setup carries over. The work is clean room on the binary — nothing from the
Fleet distribution ships except the openly licensed fonts.

| Fleet | WEEP |
| --- | --- |
| TextMate grammars | tree-sitter, mapped onto the same `textAttributes` keys |
| The IntelliJ backend | LSP and DAP servers; the lightning and its states stay Fleet's |
| A Chromium (JCEF) Markdown preview | Markdown painted natively |
| JVM, account, telemetry | None of them |

## Download and build

The [latest release](https://github.com/ragtux/WEEP/releases/latest) carries an archive per
platform — `linux-x64.tar.gz`, `macos-universal.zip`, `windows-x64.zip` — each with its
`.sha256`. Nothing is signed; on macOS the first launch needs right-click > Open. From
source:

```
cargo run --release -p weep -- <folder-or-file>
cargo run --release -p weep -- --theme dark_purple --zoom 1.5 <folder-or-file>
nix-shell --run 'cargo run --release -p weep -- <folder-or-file>'   # NixOS: X11, Wayland and Vulkan
cargo test --workspace --exclude weep                               # the library crates, no GPU needed
```

A stable toolchain (1.85+) builds it on Linux (with a Vulkan driver), on Windows with the
MSVC Build Tools, and on macOS with Xcode's command line tools. When the repository sits on
a network share or volume, point `CARGO_TARGET_DIR` at a local disk.

## Packaging

One script per platform builds the release archive into `dist/`, each with the binary and
the licenses of what it bundles:

| Platform | Command | Archive |
| --- | --- | --- |
| Linux | `tools/linux/package.sh` (`just package-linux`) | `weep-<version>-linux-x64.tar.gz`, with the `.desktop` entry and its icon |
| macOS | `tools/macos/package.sh` (`just package-macos`) | `weep-<version>-macos-universal.zip`, a `WEEP.app` for both arches |
| Windows | `pwsh tools/windows/package.ps1` (`just package-windows`) | `weep-<version>-windows-x64.zip` |

`.github/workflows/release.yml` runs the three on a `v*` tag and attaches the archives,
with their `.sha256` files, to the release; Linux is built on Ubuntu 22.04, so the tarball
needs that glibc or newer. Nothing is signed or notarized: on macOS the first launch needs
right-click > Open.

On Windows a release build is a GUI program with its icon and version resource
(`crates/weep/build.rs`) and a static C runtime (`.cargo/config.toml`), so it needs no
Visual C++ Redistributable. When started from a terminal, the editor stays open after
the terminal closes. `weep --help` prints to the terminal. Redirect stderr to a file
to capture editor diagnostics.

`weep --theme dark|dark_purple|light` picks a bundled theme; `--theme path.json` loads any
Fleet-format theme, including one from `~/.config/JetBrains/Fleet/themes`. Settings come
from `~/.config/weep/settings.json` (`%APPDATA%\weep` on Windows) over Fleet's own file;
`WEEP_CONFIG_DIR` relocates WEEP's folder. Keys follow Fleet's defaults
(`crates/weep/assets/keymap/default.json`, in Fleet's keymap format);
`~/.config/weep/keymap.json` overrides them, and the `keymap` setting loads a Fleet preset
from `~/.config/weep/keymaps/`. `weep --help` prints every flag.

## Crates

| Crate | Responsibility |
| --- | --- |
| `weep` | The GPUI app: the window, panels, tabs, the editor element and every tool |
| `weep-text` | Rope buffer with an edit log, carets and selections, undo, every edit command, search (no gpui) |
| `weep-syntax` | tree-sitter highlighting onto Fleet's `textAttributes` keys, folds, brackets, symbols (no gpui) |
| `weep-theme` | Fleet theme JSON: palette resolution and cascading attribute lookup |
| `weep-keymap` | Fleet keymap JSON: per-platform chords and their gpui spelling |
| `weep-settings` | Fleet `settings.json` layered over Fleet's own, `.editorconfig`, a change watcher |
| `weep-search` | The Goto matcher, the file index, find and replace in files |
| `weep-git` | Git through the `git` binary: status, staging, history, blame, diffs, push and pull |
| `weep-terminal` | A shell on a PTY through `alacritty_terminal` |
| `weep-run` | Fleet's `.fleet/run.json` and the processes it starts |
| `weep-lsp` | A language server on its pipes: transport, requests, positions, edits, semantic tokens |
| `weep-dap` | Debug adapters over stdio or loopback TCP, with breakpoints, stepping, variables, memory, disassembly and per-thread stacks |
| `weep-cargo` | Cargo for the Rust tools: metadata, features, compiler messages, coverage |
| `weep-crates` | `Cargo.toml` help from the crates.io index and cargo's own cache |

Every crate but `weep` is free of gpui and tested on its own — git, the terminal, run and cargo
against real binaries. The LSP and DAP tests exercise installed servers and adapters.
With the corresponding toolchains and adapters installed, these commands run the
active-file build examples and the breakpoint, local variable and continue checks:

```
cargo test -p weep-run --test active_file -- --include-ignored
cargo test -p weep-dap --test lldb language_smoke -- --ignored
```

## Roadmap

| Milestone | Covers | Status |
| --- | --- | --- |
| M0 Scaffold | Toolbar, Files, editor, status bar, Fleet's theme and keymap formats | Done |
| M1 Shell fidelity | Zoom, panels, tabs, splits, tooltips, scrollbars, live settings | Done |
| M2 Editor core | Carets, find and replace, folding, wrap, the indenter, autosave | Built; three scenes still to run on Fleet |
| M3 Workbench tools | Goto, Text Search, Files, menus, dialogs, notifications, Settings | Built |
| M4 Git | Status, gutter, Git and History tools, blame, Changed Files, push and pull | Built |
| M5 Terminal | PTY tabs, Fleet's profiles | Built |
| M6 Run and problems | `.fleet/run.json`, the Run tool, the problems widget | Built |
| M7 Smart Mode via LSP | Diagnostics, completion, navigation, rename, quick fixes, formatting | First pass built |
| M8 Debugger via DAP | Breakpoints, the debug tools | Built; batch 13 run on Fleet |
| M9 Rust tools | Tests, call hierarchy, Cargo, coverage, `Cargo.toml` help, debugger views | Built; not against Fleet, which has none of it |
| M10 Close the Fleet base | A Fleet pass over the standing estimates; toolchains, snippets, the three-way diff | Next |
| M11 The language seam | A table of languages in place of Rust by name; several servers per file; TypeScript with ESLint as the proof | Planned |
| M12 The common tools | What every JetBrains IDE has: Problems, Structure, Bookmarks, TODO; Tests, Coverage and the build tool for any language | Planned |
| Language packs | After Rust: databases, the web, then C# and F#, Python, Go, Java and Kotlin | Planned, in that order; databases can start beside M11 |

M0 to M8 are the Fleet base, measured against Fleet. From M9 on WEEP takes what the other
JetBrains IDEs have and Fleet lacks. Those IDEs are one platform with a language plugin
each (48 bundled plugins are common to the eight installs compared), so the work is a
common layer built once and a pack per language. A feature comes in only on open servers
and tools, in Fleet's forms, and unseen until its language is present.

The milestones, what each covers and what is left in each live in `docs/roadmap.md`; how Fleet
and the IDEs are probed is `docs/probe-plan.md`. The manual is published at [weep.cc](https://weep.cc),
built from `site/` in this repository.

## Licenses

WEEP is MIT; see [LICENSE](LICENSE). It bundles Inter and JetBrains Mono (SIL OFL) and icons
from JetBrains' IntelliJ Platform `expui` set (Apache 2.0, header in every file); WEEP's own
icons are MIT. The logo is the 🥲 from Google's
[Noto Emoji](https://github.com/googlefonts/noto-emoji) (copyright 2013 Google, Inc.,
Apache 2.0), with simplified versions for small sizes and the toolbar; see
[its notice](crates/weep/assets/icons/noto/LICENSE.txt). WEEP is not affiliated with
Google. The bundled themes are value tables in Fleet's file format carrying the colors
Fleet 1.48 renders with; see `docs/fleet-probe.md`. JetBrains and Fleet are trademarks of
JetBrains s.r.o.
