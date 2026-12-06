---
title: What WEEP is
description: WEEP is a native Rust/GPUI code editor that clones JetBrains Fleet's interface and file formats, measured against a running copy, with language servers in place of Fleet's backend, and then adds the tools of the other JetBrains IDEs.
---

# What WEEP is

A code editor in Rust on [GPUI](https://gpui.rs), Zed's GPU-accelerated toolkit. The base
is a faithful clone of JetBrains Fleet 1.48 — the same islands, tools, sizes, colors and
file formats — in one native binary. The goal is one program to stay in for many
languages: onto Fleet's frame come the tools the other JetBrains IDEs give each language.

## Fleet, without the parts that need a backend first

First came Fleet **without Smart Mode** — the shell, the editor, Files, Search, Goto, Git,
Terminal, Run, Settings, themes and keymaps. Smart Mode came after, over
[LSP](https://microsoft.github.io/language-server-protocol/) and DAP instead of Fleet's
IntelliJ backend. Fleet's Rust Smart Mode runs rust-analyzer too, so for Rust both editors
answer from the same server. JetBrains stopped Fleet in December 2025, so 1.48 is the last
version; the base was closed against it while a running copy could still be had.

## Past Fleet

Fleet is the base, not the end. The other JetBrains IDEs are one platform with a plugin
per language, so what they add is a common layer and a pack per language: RustRover's
tools for Rust first, then DataGrip's for databases and WebStorm's for the web, then
Rider's, PyCharm's, GoLand's and IntelliJ IDEA's. The rules they come in under:

- **Fleet's form.** Where Fleet has the feature, its look, action id and settings key are
  used. An IDE is probed for what a tool does, never for its sizes, colors or words.
- **Open servers and tools only.** LSP, DAP and the language's own tools.
- **Quiet until needed.** Nothing of a language shows or runs until a file of it is in the
  workspace, and WEEP downloads nothing unasked.
- **No project model, wizard or dialog tree.** A folder is opened.

Rust has its pack today; see the [roadmap](/docs/roadmap/).

## What carries over from Fleet

- **Themes.** A Fleet theme JSON loads unchanged; the three bundled ones carry Fleet 1.48's
  colors.
- **Keymaps.** Fleet's format, action ids and defaults; Fleet presets and your overrides load
  as they are.
- **Settings.** Fleet's keys, falling back to Fleet's own `settings.json`, so a Fleet setup
  carries over.
- **Run configurations.** `.fleet/run.json`, with Fleet's field names.
- **A workspace's settings.** `.fleet/settings.json` in a folder overrides yours there.

## Deliberate departures

Everything not listed here follows Fleet.

| Fleet | WEEP | Why |
|---|---|---|
| TextMate grammars | tree-sitter | Same colors through Fleet's `textAttributes` keys, plus expand/shrink selection, folding and bracket matching without a backend |
| IntelliJ backend | LSP and DAP | Smart Mode becomes "a language server is attached"; the lightning, its states and colors stay Fleet's |
| Chromium (JCEF) Markdown preview | Painted natively | No embedded browser |
| JVM, account, telemetry | None | Nothing phones home and nothing needs a login |

## What WEEP is not

Out of scope: collaboration, remote workspaces, the JetBrains account, Toolbox, AI. Later
or never: Vim mode, Docker, SSH and WSL workspaces, the spellchecker, plugin management.

## Clean room

Nothing comes from the Fleet distribution but the openly licensed fonts (Inter and
JetBrains Mono, SIL OFL). Icons are JetBrains' Apache-licensed `expui` set or WEEP's own.
Sizes and colors come from screenshots of a running Fleet and from Fleet's theme files — see
[how WEEP is measured](/docs/measured/).

## A second skin

`"weep.skin": "tui"` draws the same program as a terminal would show it, on a grid of
character cells. Fleet's look stays the default and the one that is measured; see
[the window and its tools](/docs/tools/#the-tui-skin).
