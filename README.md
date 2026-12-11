<p align="center">
  <img src="docs/img/marks/weep.svg" alt="WEEP" width="112" height="112">
</p>

<h1 align="center">WEEP</h1>

<p align="center"><strong>Fleet's shape, the IDEs' tools, native.</strong></p>

<p align="center">
  <img alt="100% Rust" src="https://img.shields.io/badge/100%25-Rust-2A7DEB?style=flat-square&logo=rust&logoColor=white">
  <img alt="Linux, Windows, macOS" src="https://img.shields.io/badge/Linux%20%7C%20Windows%20%7C%20macOS-2b2b2b?style=flat-square">
  <img alt="MIT licensed" src="https://img.shields.io/badge/license-MIT-2b2b2b?style=flat-square">
  <img alt="v0.6.0" src="https://img.shields.io/badge/release-v0.6.0-EC5D6F?style=flat-square">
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
light editor Fleet set out to be. Today Rust has the full set (Smart Mode, the debugger,
tests, Cargo, coverage), and TypeScript and JavaScript have a language server and ESLint;
see the [roadmap](#roadmap).

<img src="docs/img/app/workspace.png" alt="The WEEP window on its own repository on macOS: the Files tool on the left with git status, a Rust file from the language-server crate in the editor, the Git tool docked below with a commit field, changed files and unsynced commits, and Text Search results for 'edit' grouped by file on the right.">

*WEEP on its own source: the Files tree with git status, a Rust file in the editor, the Git
tool docked below with its commit field and changed files, and find-in-files results on the
right — Fleet's islands at Fleet's sizes, in Fleet Dark's colors, on macOS.*

## Status

The Fleet base is closed: milestones M0 to M10 are built, and M10 went back over the
standing estimates with Fleet 1.48 running beside WEEP. WEEP clones Fleet as it behaves
without Smart Mode first (the shell, the editor, Files, Goto, Search, Git, Terminal, Run,
Settings, themes and keymaps), then adds Smart Mode through language servers in place of
Fleet's IntelliJ backend, and the debugger through a debug adapter. Against the tables
Fleet 1.48.261 ships, WEEP binds 174 of its 203 default-chord action ids, reads 112 of its
430 `settings.json` keys and paints 243 of its 684 theme color keys
(`tools/fleet-probe/coverage.py`).

Past Fleet, M9 added the Rust tools Fleet lacks, after a probe of RustRover: a test runner,
call hierarchy, a Cargo tool, coverage, `Cargo.toml` help, and memory, disassembly and
parallel stacks in the debugger. None of those could be measured against Fleet; they are
built from pieces that were. M11 then put everything WEEP knows about a language into one
table, so a second language is rows rather than code, and proved it with TypeScript and
JavaScript: highlighting, a TypeScript server and ESLint on the same file. M12 built the
tools every JetBrains IDE has, once and with no language's name in them: Problems for the
workspace, Symbols, Bookmarks, TODO, recent locations, and Tests, Coverage and the build
tool's tool behind seams a second language can fill. Beside them came the first pack after
Rust, the database tools, after a probe of DataGrip: connections to SQLite, DuckDB and
PostgreSQL, a Database tool, a `.sql` file run against a connection, results in a grid
that can be edited, completion from the catalog, and a CSV file as a table
(`docs/databases.md`). M10 was measured and M11 and M12 built on Linux; on macOS and
Windows WEEP builds and passes its tests and M12's tools were looked at on a screen, with
nothing measured there again since.

> **Keep your work in version control.** WEEP is v0.6.0. It saves
> files in place and autosaves by default, as Fleet does; many sizes on the newest surfaces
> are still estimates until their probe scenes run against Fleet.

## The window

Fleet's frame: a toolbar along the top, the editor island in the middle, and left, bottom
and right panels around it, each an island with its own tab row of tools, draggable
splitters and remembered widths. Editor tabs with preview tabs, drag to reorder and Fleet's
close commands; splits that share one document per file, each view keeping its own carets,
folds and scroll. Tabs and tools drag as Fleet's do: an editor tab onto a side of a split
makes a new split, nested in both directions, a tool moves between panels or into the
editor area, and a panel divides into two halves. `zoomLevel` scales every metric by one
factor. On Windows WEEP draws Fleet's own caption; elsewhere it keeps the desktop's title
bar, as Fleet does. With no path WEEP opens Fleet's startup page or the last session's
workspaces.

<img src="docs/img/app/resize-highlight.gif" alt="An animation of the WEEP window with left, bottom and right panels open. The pointer moves along the gap between two islands and a thin blue line appears in the gap, brightest at the pointer and fading toward both ends; when the gap is dragged to resize a panel the line turns bright blue and moves with it.">

*Fleet's resize highlight: a 2 px line in the gap between two islands, brightest at the
pointer, turning to the full accent while the gap is dragged. Its width, colors and ramp
were read off Fleet's pixels (`docs/fleet-probe.md`, "The resize highlight").*

There is a second skin. `"weep.skin": "tui"` (or `--skin tui`) draws the same program as a
terminal would show it, on one grid of character cells with box-drawing frames, while it
stays a GPU app with the mouse and every tool (`docs/tui-skin.md`). Fleet's look is the
default and the one that is measured.

<img src="docs/img/app/resize-tui.gif" alt="An animation of the same WEEP window in the tui skin: monospaced text on a grid, panels drawn as thin box-drawing frames with their titles set into the top edge. The pointer moves along the empty column between two frames, where two blue strokes appear, and drags the gaps to resize the left, bottom and right panels a whole cell at a time.">

*The same window and the same pointer path in the tui skin: islands are frames a cell
apart, the hovered gap shows two strokes in place of Fleet's gradient line, and a drag moves
it by whole cells.*

## The editor

Everything Fleet does to a plain text file: multiple carets (add above and below, select
next and all occurrences, Alt+click), find and replace with case, word and regex toggles,
folding with the gutter chevrons and sticky lines, expand and shrink selection, bracket
matching, indent guides, soft wrap, the indenter and auto-pairs, `.editorconfig`, trailing
space trimming, autosave, line-ending and case commands, paste from history, snippets
(Fleet's `snippets.json` and VS Code's `.code-snippets`) and complete statement.
Highlighting is tree-sitter (Rust, JSON, TOML, Markdown, JavaScript with JSX, TypeScript
and TSX) mapped onto Fleet's `textAttributes` keys, so a Fleet theme colors it unchanged.
The tree is parsed off the main thread and again from its old self after each edit, and
only the rows in view are highlighted, so a long file opens and types without a pause.

A Markdown file has Fleet's preview beside the editor, in Fleet's three layouts, painted
natively rather than in a browser: it follows the editor by line, opens links only on a
click and loads images only from inside the workspace. Fleet's `markdown/*` editing actions
work in the text.

A file gone from disk, a read-only file and a file too big to edit show as Fleet shows
them: a struck-through tab, a card, an empty state.

## The tools

- **Goto** — Fleet's popup with its Goto, Actions, Tools and Text Search tabs and a preview
  under the list: files, symbols, every action with its chord, recent files and workspaces.
- **Text Search** — find and replace across the workspace with Fleet's query fields, through
  open documents and on disk; the Search tool shows the same results as a tree.
- **Files** — compact folders, git status, multi-select, drag and drop, hidden files,
  inline rename, the right-click menu and Fleet's keyboard highlight mode. Ctrl+O opens a
  folder or a file from a path prompt that completes as you type.
- **Git and History** — status in the tree and the gutter, staging and commit, unsynced
  commits with Push, history with its filter chips, blame as a column, the side-by-side
  Changed Files tab with staging and Revert of a file or of one change, pull, fetch and the
  branch menu. A conflicted file opens in Fleet's three panes with Accept on each change,
  and the Git tool offers Continue, Skip and Abort for the merge or rebase.
- **Terminal** — a shell on a real PTY through `alacritty_terminal`, with Fleet's
  `terminal.profiles`, in tabs, with a find bar, clickable paths and URLs, and the mouse
  reported to full-screen programs. Closing a window closes its terminals, without asking, and
  what runs in them ends. A program that ignores its terminal closing can run on, past
  quitting WEEP too.
- **Run** — `.fleet/run.json` in Fleet's format with its variables and `dependsOn` chains,
  the gutter's run icons, a Run tab per configuration with its output, and the problems
  widget.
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
  writing your `settings.json`, or the workspace's `.fleet/settings.json`, which overrides
  yours for every key. Menus, confirm dialogs, toasts and the Notifications popup are
  Fleet's too; on macOS Fleet's nine menus sit in the system menu bar.
- **Toolchains** — Fleet's `toolchains` setting and its selector: the Rust toolchain every
  tool of the workspace runs with, chosen from the status bar.
- **Snapshots** — local history: the workspace's files, unsaved text included, kept as
  snapshots to compare with and restore from. Fleet's own tool could not be reached in
  1.48, so this one is WEEP's design.
- **Symbols, Bookmarks, Problems, TODO** — the tools every JetBrains IDE has, built once
  with no language's name in them. Symbols is Fleet's own tool: the file's outline as a
  tree that follows the caret. Bookmarks keep to their lines through edits and come back
  after a restart. Problems lists the whole workspace's, from the servers, the open files
  and the last build. TODO finds `TODO` and `FIXME` in comments, unsaved text included.
  Goto also finds run configurations, branches, commits, snapshots and snippets, and
  Recent Locations lists the places you were with the code around them.

<img src="docs/img/app/symbols-bookmarks.png" alt="The WEEP window on macOS with the Symbols tool in the left panel beside Search, Git, History and Bookmarks tabs: a tree of a Rust file's struct with its three fields, its impl with two methods, and main, each row with a round kind badge. The editor shows the same file with a bookmark in the gutter on line 1 and a code vision row of implementations and references over the struct.">

*The Symbols tool on a Rust file, with a bookmark on line 1: Fleet's tool, Fleet's badges.*

<img src="docs/img/app/todo-hierarchy.png" alt="The WEEP window on macOS with three panels open: Files on the left, the TODO tool below the editor listing two results in two files, a TODO and a FIXME comment each highlighted under its file, and the Hierarchy tool on the right showing the callers of a function. The editor's code vision rows name each declaration's author.">

*TODO below and the call hierarchy on the right; the code vision rows over each declaration
carry its author from git blame (`weep.editor.showCodeAuthor`).*

## Smart Mode

The lightning in the toolbar attaches the language servers of the files in the workspace:
rust-analyzer for Rust (also what Fleet's own Rust Smart Mode runs), a TypeScript server
and ESLint for TypeScript and JavaScript. With it on: diagnostics and quick fixes with a
preview in the problems widget, semantic highlighting over tree-sitter's, completion with
additional edits and snippets, parameter info, documentation on hover, go to declaration
and type declaration, find usages, back and forward, inline rename across files, optimize
imports, reformat and format on save, code vision, inlay hints. A file may have several
servers (a type checker and a linter); their diagnostics and quick fixes are laid together.

A server is looked for in the chosen toolchain, the project's `node_modules/.bin`, WEEP's
own folder and `PATH`. WEEP downloads nothing unasked: when a server is missing, a
notification says where it looked and offers to install it into WEEP's own folder on a
click.

The debugger runs over DAP through lldb-dap: breakpoints in the gutter, the Debug,
Breakpoints and Debugger Console tools, stepping, watches and the floating debug panel.

## Measured against Fleet

Fleet is the reference, and "looks like Fleet" is measured rather than felt. A probe scene
is played into Fleet and into WEEP with real input, both are captured at the same zoom, and
`tools/fleet-probe/compare.py` holds every island, tab-row and status-bar edge to within one
logical pixel and every color to the theme's exact value. Every size lives in one table
(`metrics` in `crates/weep/src/theme.rs`), and `docs/fleet-probe.md` records where each
value came from or marks it as an estimate. `tools/fleet-probe/inventory.py` and
`coverage.py` count what Fleet ships and how much of it WEEP covers.

JetBrains stopped Fleet in December 2025, so 1.48 is the last version there will be to
measure. On Linux the probe runs unattended (`tools/fleet-probe/xprobe.py`): each editor on
a virtual display of its own at two device pixels per logical pixel, Fleet offline in a
sandbox with a scratch home. Windows and macOS have drivers that send real input to a
window on the desktop.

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

A stable toolchain (1.100+) builds it on Linux (with a Vulkan driver), on Windows with the
MSVC Build Tools, and on macOS with Xcode's command line tools. When the repository sits on
a network share or volume, point `CARGO_TARGET_DIR` at a local disk.

## Packaging

One script per platform builds the release archive into `dist/`, each with the binary and
the licenses of what it bundles:

| Platform | Command | Archive |
| --- | --- | --- |
| Linux | `tools/linux/package.sh` (`just package-linux`) | `weep-<version>-linux-x64.tar.gz`, with the `.desktop` entry, its icons and `install-desktop.sh` |
| macOS | `tools/macos/package.sh` (`just package-macos`) | `weep-<version>-macos-universal.zip`, a `WEEP.app` for both arches |
| Windows | `pwsh tools/windows/package.ps1` (`just package-windows`) | `weep-<version>-windows-x64.zip` |

`.github/workflows/release.yml` runs the three on a `v*` tag and attaches the archives,
with their `.sha256` files, to the release; Linux is built on Ubuntu 22.04, so the tarball
needs that glibc or newer. Nothing is signed or notarized: on macOS the first launch needs
right-click > Open.

On Linux the window's icon comes from a desktop entry named after WEEP's app id, `weep`:
without one Plasma and GNOME show a generic icon. `./install-desktop.sh` in the unpacked
tarball (or `tools/linux/install-desktop.sh path/to/weep` from a checkout) installs it with the
logo for the current user, `--uninstall` removes it; the action "Install Desktop Entry"
(`weep/install-desktop-entry`) does the same from a running WEEP.

On Windows a release build is a GUI program with its icon and version resource
(`crates/weep/build.rs`) and a static C runtime (`.cargo/config.toml`), so it needs no
Visual C++ Redistributable; started from a terminal it still prints `--help` and its
diagnostics there.

Some Windows builds of LLDB require a specific Python DLL. If `lldb-dap.exe`
reports a missing DLL such as `python310.dll`, extract the matching Python
embeddable package into an `lldb-python` folder next to `weep.exe`.
WEEP appends that folder to the `PATH` of `lldb-dap` alone; a program it launches gets the `PATH` it would have had without it.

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
| `weep-lang` | The language table: a row per language and per language server, which the other crates look up by name |
| `weep-syntax` | tree-sitter highlighting onto Fleet's `textAttributes` keys, folds, brackets, symbols (no gpui) |
| `weep-markdown` | Markdown as blocks for the preview, and Fleet's `markdown/*` edits |
| `weep-spell` | Fleet's spellchecker: Hunspell dictionaries (SCOWL's `en_US` bundled), what of a file is checked, the project dictionary, WEEP's autocorrect (no gpui) |
| `weep-theme` | Fleet theme JSON: palette resolution and cascading attribute lookup |
| `weep-keymap` | Fleet keymap JSON: per-platform chords and their gpui spelling |
| `weep-settings` | Fleet `settings.json` layered over Fleet's own, `.editorconfig`, a change watcher |
| `weep-search` | The Goto matcher, the file index, find and replace in files |
| `weep-git` | Git through the `git` binary: status, staging, history, blame, diffs, push and pull |
| `weep-terminal` | A shell on a PTY through `alacritty_terminal` |
| `weep-run` | Fleet's `.fleet/run.json` and the processes it starts |
| `weep-lsp` | A language server on its pipes: transport, requests, positions, edits, semantic tokens |
| `weep-dap` | A debug adapter on its pipes: breakpoints, stepping, memory, disassembly, every thread's stack |
| `weep-cargo` | Cargo for the Rust tools: metadata, features, compiler messages, coverage |
| `weep-crates` | `Cargo.toml` help from the crates.io index and cargo's own cache |
| `weep-toolchain` | Fleet's `toolchains`: finding a language's toolchains and starting every tool through the chosen one |
| `weep-history` | The Snapshots tool's store: a workspace's files kept per snapshot, pruned, restored |

Every crate but `weep` is free of gpui and tested on its own — git, the terminal, run and
cargo against the real binaries, `weep-lsp` against a real rust-analyzer (and a real
TypeScript server and ESLint when they are installed) and `weep-dap` against a real
lldb-dap.

## Roadmap

| Milestone | Covers | Status |
| --- | --- | --- |
| M0 Scaffold | Toolbar, Files, editor, status bar, Fleet's theme and keymap formats | Done |
| M1 Shell fidelity | Zoom, panels, tabs, splits, tooltips, scrollbars, live settings | Done |
| M2 Editor core | Carets, find and replace, folding, wrap, the indenter, autosave | Built |
| M3 Workbench tools | Goto, Text Search, Files, menus, dialogs, notifications, Settings | Built |
| M4 Git | Status, gutter, Git and History tools, blame, Changed Files, push and pull | Built |
| M5 Terminal | PTY tabs, Fleet's profiles | Built |
| M6 Run and problems | `.fleet/run.json`, the Run tool, the problems widget | Built |
| M7 Smart Mode via LSP | Diagnostics, completion, navigation, rename, quick fixes, formatting | First pass built |
| M8 Debugger via DAP | Breakpoints, the debug tools | Built; batch 13 run on Fleet |
| M9 Rust tools | Tests, call hierarchy, Cargo, coverage, `Cargo.toml` help, debugger views | Built; not against Fleet, which has none of it |
| M10 Close the Fleet base | A Fleet pass over the standing estimates; toolchains, snippets, the three-way diff, local history | Done on Linux; macOS and Windows not looked at again |
| M11 The language seam | A table of languages in place of Rust by name; several servers per file; TypeScript with ESLint as the proof | Built on Linux; builds and passes its tests on macOS and Windows |
| M12 The common tools | What every JetBrains IDE has: Problems, Structure, Bookmarks, TODO; Tests, Coverage and the build tool for any language | Built on Linux; builds and passes its tests on macOS and Windows |
| Language packs | After Rust: databases, the web, then C# and F#, Python, Go, Java and Kotlin | Databases built; the rest planned, in that order |

M0 to M8 and M10 are the Fleet base, measured against Fleet. From M9 on WEEP takes what the other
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
Google. The spellchecker's `en_US` dictionary is SCOWL's (Kevin Atkinson's permission notice
with Ispell's BSD licence and WordNet's, [its notice](crates/weep-spell/dictionaries/en_US/LICENSE)),
read with [spellbook](https://github.com/helix-editor/spellbook) (MPL-2.0, used unmodified). The bundled themes are value tables in Fleet's file format carrying the colors
Fleet 1.48 renders with; see `docs/fleet-probe.md`. JetBrains and Fleet are trademarks of
JetBrains s.r.o.
