---
title: Settings
description: Where WEEP's settings.json lives, how it layers over Fleet's own settings file, a workspace's own settings, zoom and the skin.
---

# Settings

WEEP reads `settings.json` with Fleet's keys. There are two files, read in order:

1. **WEEP's own**, `~/.config/weep/settings.json` (`%APPDATA%\weep\settings.json` on
   Windows; `$XDG_CONFIG_HOME/weep` when that is set).
2. **Fleet's**, `~/.config/JetBrains/Fleet/settings.json` (`%APPDATA%\JetBrains\Fleet`
   on Windows), if you have Fleet installed.

WEEP's file wins; a key only Fleet has still applies; anything in neither takes Fleet's
default. WEEP never writes Fleet's file, and picks up changes to either while running.

A workspace's `.fleet/settings.json` overrides both, for every key, while that folder is
open.

`WEEP_CONFIG_DIR` relocates WEEP's whole folder.

A setting Fleet has no key for is WEEP's own and starts with `weep.`; no Fleet key does.

## The Settings tab

`open-settings` shows Fleet's Settings pages as an editor tab. Each control is bound to its
key, shows Fleet's default, marks a change and writes it to WEEP's `settings.json`, or
with the workspace scope chosen to the workspace's `.fleet/settings.json`. The Plugins and
AI pages are not built.

## Zoom

`zoomLevel` scales every size by one factor. `zoom-in`, `zoom-out`, `reset-zoom` and
`--zoom` change it.

## Skin

`"weep.skin"` is `"fleet"`, the default, or `"tui"`; `--skin` sets it for one run. See
[the tui skin](/docs/tools/#the-tui-skin).

## What else lives in the folder

| File | What it holds |
|---|---|
| `settings.json` | Your settings, in Fleet's keys |
| `keymap.json` | Your key bindings, over Fleet's defaults |
| `keymaps/` | Keymap presets named by the `keymap` setting |
| `themes/` | Fleet-format themes |
| `snippets/` | Your snippets, in Fleet's `snippets.json` or VS Code's `.code-snippets` format |
| `servers/` | Language servers you let WEEP install |
| `layout.json` | Panel sizes, breakpoints, recent files and recent workspaces |
