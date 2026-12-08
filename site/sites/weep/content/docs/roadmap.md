---
title: Roadmap
description: WEEP's milestones — the Fleet base, from the shell to the debugger, then the tools of the other JetBrains IDEs, language by language — and where each stands.
---

# Roadmap

Two phases. The first is the Fleet base: a milestone ends when its probe scenes pass the
comparison against Fleet, the coverage script shows every action, setting and theme key it
claims, and each new constant has its source recorded. The second takes what the other
JetBrains IDEs have and Fleet lacks, on open servers and tools, in Fleet's forms, unseen
until its language is in the workspace. Full plan:
[`docs/roadmap.md`](https://github.com/ragtux/WEEP/blob/main/docs/roadmap.md).

| Milestone | Covers | Status |
|---|---|---|
| M0 Scaffold | Toolbar, Files, editor with tabs, status bar, Fleet's theme and keymap formats | Done |
| M1 Shell fidelity | Zoom, panels and splitters, tab behavior, splits, tooltips, scrollbars, live settings, the light theme | Done |
| M2 Editor core | Multiple carets, find and replace, folding, soft wrap, the indenter, `.editorconfig`, autosave | Built |
| M3 Workbench tools | Goto, Text Search, Files tool, menus, dialogs, notifications, Settings, keymap presets | Built |
| M4 Git | Status, gutter, Git and History tools, blame, Changed Files, push, pull, revert | Built |
| M5 Terminal | A PTY per tab, Fleet's profiles, keys, selection, colors | Built |
| M6 Run and problems | `.fleet/run.json`, the Run tool, the problems widget | Built |
| M7 Smart Mode via LSP | Diagnostics, completion, navigation, rename, quick fixes, formatting | First pass built |
| M8 Debugger via DAP | Breakpoints, the debug tools, the floating debug panel | Built |
| M9 Rust tools | Tests, call hierarchy, Cargo, coverage, `Cargo.toml` help, debugger views | Built; not against Fleet, which has none of it |
| M10 Close the Fleet base | A Fleet pass over the standing estimates; toolchains, snippets, the three-way merge, local history | Done on Linux; macOS and Windows not looked at again |
| M11 The language seam | A table of languages in place of Rust by name; several servers per file; TypeScript with ESLint as the proof | Built on Linux; builds and passes its tests on macOS and Windows |
| M12 The common tools | What every JetBrains IDE has: Problems, Structure, Bookmarks, TODO; Tests, Coverage and the build tool for any language | Built on Linux; builds and passes its tests on macOS and Windows |
| Language packs | After Rust: databases, the web, then C# and F#, Python, Go, Java and Kotlin | Databases built; the rest planned, in that order |

## Coverage against Fleet 1.48.261

Fleet describes most of its surface as data; a script counts it. As of 2026-12-05:

| Table | Fleet | WEEP covers |
|---|---|---|
| Action ids with a default chord | 203 | 174 |
| `settings.json` keys | 430 | 112 |
| Theme `colors` keys | 684 | 243 |
| Theme `textAttributes` keys | 157 | 54 |

## Later or never

Vim mode, the spellchecker, Docker, SSH and WSL workspaces, collaboration, AI, Toolbox,
plugin management and surveys.
