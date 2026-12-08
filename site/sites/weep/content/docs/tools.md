---
title: The window and its tools
description: WEEP's islands, tabs and splits, the tui skin, and the tools built so far — Files, Goto, Search, Git, History, Terminal, Run, Settings, Smart Mode, the debugger and the Rust tools.
---

# The window and its tools

![The WEEP window on its own repository, with the Files tool, a Rust file, the Git tool and Text Search results.](/assets/img/app/workspace.png)

Fleet's window: a toolbar on top, the editor island in the middle, left, bottom and right
panels around it, each with its own tab row. Splitters resize panels and their widths
persist; `+` adds a tool. The status bar shows path, caret, line endings, encoding,
language and the toolchain. With no path, WEEP opens Fleet's startup page or the last
session's workspaces.

![The pointer moves along the gap between two islands and a thin blue line appears, brightest at the pointer; dragging the gap turns it bright blue and resizes the panel.](/assets/img/app/resize-highlight.gif)

The gap between two islands is the splitter. Hovered, it shows Fleet's resize highlight: a
2 px line, brightest at the pointer, turning to the full accent while it is dragged.

## Editor tabs and splits

Tabs show the modified state, close on hover, scroll when they overflow and drag to
reorder; a single click opens a preview tab (`editor.previewTab`). `split-right` puts a
second view beside the first. Every view of a file shares one document — an edit shows in
all of them, each keeping its own carets, folds and scroll.

Tabs and tools drag as Fleet's do. An editor tab dropped on a side of a split makes a new
split there, nested in either direction; a tool moves to another panel or into the editor
area as a tab; an editor tab docks in a panel; and a panel divides into two halves.

## The tui skin

![The same window in the tui skin: monospaced text on a grid, panels as thin frames; the pointer hovers and drags the gaps between them.](/assets/img/app/resize-tui.gif)

`"weep.skin": "tui"` in `settings.json`, or `--skin tui`, draws WEEP as a terminal program
would look: everything on one grid of character cells, islands as box-drawing frames a
cell apart, marks from the mono font in place of icons. It is still the same GPU app, with
the mouse and every tool. Fleet's look is the default, and the only one measured against
Fleet.

## The editor

Multiple carets, find and replace, folding with sticky lines, expand and shrink selection,
bracket matching, indent guides, soft wrap, the indenter and auto-pairs, `.editorconfig`,
autosave, complete statement, and snippets from Fleet's `snippets.json` or VS Code's
`.code-snippets`. Highlighting is tree-sitter for Rust, JSON, TOML, Markdown, JavaScript
with JSX, TypeScript and TSX.

A Markdown file has Fleet's preview beside the editor in Fleet's three layouts
(`toggle-split-preview`), painted natively. It follows the editor by line, opens a link
only on a click and loads images only from inside the workspace.

A file gone from disk shows a struck-through tab, a read-only file a card, and a file too
big to edit an empty state, as in Fleet.

## Files

Compact folders, git status colors and badges, multi-select, drag and drop, hidden files on
a toggle, inline rename, Fleet's right-click menu. `files.keyboardNavigation` gives Fleet's
highlight mode. Ctrl+O opens a folder or a file from a path prompt that completes as you
type.

## Goto and Text Search

`goto/everything` opens Fleet's four tabs — Goto, Actions, Tools, Text Search — with a
preview under the list: files, symbols in the current file, every bound action with its
chord, recent files. A name takes `:line`. `find-in-path` opens the Text Search tab: match case, whole words,
regex, folder and file mask, Replace and Replace All through open documents and on disk. The
Search tool shows the same results as a tree.

## Git and History

Status in the tree and the gutter; the Git tool with a commit field, changed files with
staging and unsynced commits with Push; History with its filter chips; blame as a column
(`git/toggle-blame`); and the Changed Files tab, git's hunks side by side with staging and
Revert of a file or of one change. The toolbar's branch tag opens Fleet's branch menu.

A conflicted file opens in Fleet's three panes, with Accept on each change and the result
an editor of its own; the Git tool offers Continue, Skip and Abort for the merge or
rebase.

## Terminal

A shell on a real PTY with Fleet's `terminal.profiles`, in tabs, with selection,
scrollback, paste, the 256-color palette, a find bar, and paths and URLs that open on a
click. Full-screen programs get the mouse. Closing a window closes its terminals without
asking.

## Run and problems

`.fleet/run.json` in Fleet's format: `command` and `cargo` rows, environment files,
Fleet's variables, `dependsOn` chains that stop at a failed step, a gutter run icon, and a
Run tool tab per configuration with its command line, output and a rerun button. Errors
are underlined in the editor and listed in the problems widget. Stop ends everything the
run started, and so does quitting WEEP.

## Smart Mode

The toolbar's lightning starts the language servers of the files in the workspace:
rust-analyzer for Rust, a TypeScript server and ESLint for TypeScript and JavaScript. With
it on: diagnostics and quick fixes with a preview, semantic highlighting, completion,
parameter info, hover documentation, go to declaration and type declaration, find usages,
back and forward, inline rename, optimize imports, reformat and format on save, code
vision and inlay hints. A file may have several servers; their diagnostics and quick fixes
are laid together.

A server is looked for in the chosen toolchain, the project's `node_modules/.bin`, WEEP's
own folder and `PATH`. WEEP downloads nothing unasked: a missing server gets a notification
that says where it looked and offers to install it into WEEP's own folder.

## The debugger

Over DAP, through lldb-dap: breakpoints in the gutter with conditions, log messages and
hit counts, the Debug, Breakpoints and Debugger Console tools, stepping, watches, quick
evaluate, attach to a process, and Fleet's floating debug panel.

## The Rust tools

What RustRover has and Fleet lacks, in Fleet's forms: the Tests tool with rerun failed, the
Call Hierarchy tool, the Cargo tool with features as check boxes, the Coverage tool with
per-line hits in the gutter, help in `Cargo.toml` (versions, outdated dependencies,
completion), macro expansion, and the Memory, Disassembly and Parallel Stacks tools in the
debugger. None of them shows until a Rust file is in the workspace.

## The common tools

The tools every JetBrains IDE has, built once with no language's name in them.

![The Symbols tool in the left panel: a tree of a Rust file's struct, its impl and main with kind badges; a bookmark in the editor's gutter on line 1.](/assets/img/app/symbols-bookmarks.png)

Symbols is Fleet's own tool: the file's outline as a tree that follows the caret. Bookmarks
keep to their lines through edits and come back after a restart. Problems lists the whole
workspace's, from the servers, the open files and the last build.

![The TODO tool below the editor with a TODO and a FIXME under their files, the call hierarchy on the right, and each declaration's author in the code vision rows.](/assets/img/app/todo-hierarchy.png)

TODO finds `TODO` and `FIXME` in comments, unsaved text included. Goto also finds run
configurations, branches, commits, snapshots and snippets, and Recent Locations lists the
places you were with the code around them. `weep.editor.showCodeAuthor` adds a
declaration's author to its code vision row, from git blame.

## Toolchains and Snapshots

The status bar's toolchain item opens Fleet's "Toolchains" selector; every tool of the
workspace runs with the one chosen (`toolchains` in `settings.json`).

The Snapshots tool is local history: the workspace's files, unsaved text included, kept as
snapshots to compare with and restore from. Fleet's own could not be reached in 1.48, so
this one is WEEP's design.

## Settings

`open-settings` opens Fleet's Settings pages as a tab; every row is bound to its
`settings.json` key and writes it, for you or for the workspace. See
[Settings](/docs/settings/).
