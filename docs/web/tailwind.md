# The web pack, step 7: Tailwind CSS (the Tailwind lane)

The Tailwind lane of step 7 (`docs/web/frameworks.md`: the owner's decisions, the facts, the
base lane's seams). Built 2026-12-09 on the base lane's merge (bb8bb8b), against
`@tailwindcss/language-server` 0.16.0 (MIT; its own Tailwind 4.1.18 and 3.4.18 bundled).

## What was built

- **Decision 6, `tailwindcss.languageServerPath`** (Fleet's key, its documentation: "Path to
  the tailwindcss language server executable"). A new field of a server row,
  `Server::program_key`, names it on Tailwind's row alone; `weep_lsp::servers::configured`
  reads it from the **user's own settings only** (`start_server` passes
  `Self::settings(cx)`, WEEP's file over Fleet's, never `settings::for_root`), so a cloned
  repository's `.fleet/settings.json` cannot name a program WEEP runs. A leading `~` is the
  home folder. When set, it is the program, with the row's arguments (`--stdio`); a path that
  is not there fails the start with the path in the words ("Smart Mode: Tailwind CSS: cannot
  start …"), rather than another server starting in its place. Unset, the server is looked
  for as every row is (the project's `node_modules/.bin`, WEEP's `servers/tailwind`, `PATH`).
  It is not a `USER_ONLY` entry: those are pointers inside a server's settings tree, and this
  key is in none.
- **The settings.** The server merges what it is sent over its own defaults (read from its
  bundle: `emmetCompletions` already off, `classAttributes` `class`, `className`, `ngClass`,
  `class:list`, every lint rule, `colorDecorators` and `hovers` on). It already knows `vue`,
  `svelte` and `astro` as language ids, so no `includeLanguages` is sent. The row's
  `tailwindCSS` section stays `weep.tailwindCSS.*` (Fleet has no key for them); its `editor`
  section is now Fleet's own `editor.*` keys (`editor.tabSize`, the indent of a hover's CSS),
  default 4 as Fleet's, where the base lane had WEEP's `weep.tailwindCSS.editor.*` with 2.
- **Watched files through WEEP.** Without the client's
  `workspace.didChangeWatchedFiles.dynamicRegistration`, the server ignores
  `workspace/didChangeWatchedFiles` entirely (the base lane's notifications went unread) and
  watches the workspace itself with `@parcel/watcher`, whose first step is
  `sh -c "watchman --output-encoding=bser get-sockname"`. The client now declares dynamic
  registration for a row with `watched_files` only (`client::watches_files`;
  `ServerCommand::watched_files`): the server registers its globs (configuration files, lock
  files, style sheets, `tsconfig`/`package.json`, then each project's own files) and rebuilds
  its project on WEEP's notifications. rust-analyzer and the other servers are told nothing
  new and keep their own watching.
- **Colours.** The base lane lays every server's colours together; the lane adds
  `Server::colours_again`: the server's own notifications after which the colours of its
  open files are asked again. Tailwind's are `@/tailwindCSS/projectInitialized` (its project
  is built after the first file opened, whose first answer is empty),
  `@/tailwindCSS/projectReloaded` (sent only in its test mode, kept for when it is not) and
  `@/tailwindCSS/clearColors` (after a settings change). A rebuild after a watched file's
  change says nothing, so after WEEP tells such a server of changed files its colours are
  asked again 1.5 s later (`REBUILT_AFTER`, an estimate).
- **Completion with colours.** A colour item (`kind` 16) whose documentation is `#rgb`,
  `#rrggbb` or `#rrggbbaa` (Tailwind's `bg-red-500` gives `#fb2c36`; the CSS server does the
  same) shows a swatch of that colour in the disc's place (`editor/smart.rs`, `colour_of`);
  in the tui skin a `■` in the colour. `completionItem/resolve` adds the declaration as the
  item's detail (`background-color: oklch(…)`), which the popup shows already.
- **Hover**: the class's CSS (`.bg-red-500 { background-color: var(--color-red-500) /* … =
  #fb2c36 */; }`), asked in turn by the base lane's `ask_in_turn`; `show-documentation`
  shows it at the caret.

## Tests

Plain (always run) and against the real server (skipped without it), in
`crates/weep-lsp/src/frameworks/tailwind.rs`:

- `the_marker_holds_on_each_kind_of_project_and_not_without_tailwind`: decision 2's marker
  on real folders: version 4 CSS-only (every host file), version 3 with `tailwind.config.js`
  and `package.json`, a monorepo of two projects (every file: one server at the workspace's
  root), none (a `vite` manifest and plain CSS), and Tailwind only inside `node_modules`.
- `the_program_is_the_one_the_users_own_settings_name`, `a_workspace_cannot_name_the_program`,
  `the_editor_section_is_fleets_own_keys`.
- Real server: `a_version_4_project_gives_colours_hover_and_coloured_completion` (watchers
  registered with WEEP, `projectInitialized`, the three colours, the hover's CSS, `bg-red-500`
  of kind 16 with `#fb2c36`), `colours_show_in_every_host_language` (`class` in Vue, Svelte,
  Astro; `@apply` in CSS, and its hover), `a_style_sheet_changed_is_read_again_through_watched_files`
  (a new `@theme` colour after `didChangeWatchedFiles`), `a_version_3_project_runs_its_configuration`,
  `one_server_serves_both_projects_of_a_monorepo` (each project its own theme),
  `without_a_project_the_server_is_idle`, and the base lane's completion test.
- `weep-lsp`'s `client::tests::capabilities_serialize` (no server but a `watched_files` row
  is told WEEP watches files); `weep` `editor::smart::colour_item_tests`.

```
cargo test -p weep-lang -p weep-lsp
cargo test -p weep-lsp --no-run      # then, with a scratch HOME, XDG folders and npm cache:
WEEP_TEST_NODE_MODULES=<scratch>/node_modules target/debug/deps/weep_lsp-<hash> frameworks::tailwind
nix-shell --run 'cargo test -p weep colour_item'
```

The 11 Tailwind tests took 5 s; the scratch HOME, cache, npm cache and state folders stayed
empty.

## The marker against real projects

| Project | WEEP's marker | The server |
|---|---|---|
| Version 4, CSS only (`@import "tailwindcss"`, nothing installed) | holds (c) | its bundled 4.1.18; colours, hover, 19 227 completions |
| Version 3: `tailwind.config.js` and a `package.json` listing `tailwindcss`, nothing installed | holds (a), (b) and (c) | its bundled 3.4.18, running the project's configuration (a theme colour of it seen) |
| A monorepo: a root manifest naming no Tailwind, `packages/a` version 4, `packages/b` version 3 | holds for every file of the workspace (b and c read the index) | one server finds both projects; each file answered by its own project's theme |
| None (`vite` only, plain CSS) | does not hold: nothing starts | started anyway by hand: `null` answers, no project |

A file of a package without Tailwind in a monorepo where another package has it still starts
the server (the marker reads the whole index); the server answers nothing for it. Left so: the
cost is one idle process in a repository that uses Tailwind.

## `watchman`

`@parcel/watcher`'s Linux backend first asks Watchman for its socket through
`sh -c "watchman --output-encoding=bser get-sockname"`. Seen under `strace` with a scratch
HOME and XDG folders: **watchman absent**, `sh` runs and fails, nothing written, inotify used;
**watchman present** (nixpkgs' 2026.01.19), it creates `$XDG_STATE_HOME/watchman/<user>-state`
(in a real home `~/.local/state/watchman/<user>-state`), starts no daemon here, and parcel
falls back to inotify. Either way the server would watch the whole workspace itself. With the
dynamic registration above, the server never loads its watcher: under WEEP neither `sh` nor
`watchman` runs (the scene's `strace` below has no `watchman`). An older server or a client
without it is not WEEP's case, so no `WATCHMAN_SOCK` is set.

## Restart

Not added. Fleet has no action id for restarting a language server (its inventory,
`tools/fleet-probe/out/actions.txt`), and WEEP's own restart (`restart_servers`, used when a
toolchain is chosen) has no action of its own; toggling Smart Mode off and on restarts every
server. WebStorm's "Restart Tailwind CSS Language Server" would need a WEEP id: left for the
owner.

## What was seen

Under `tools/fleet-probe/xprobe.py` (display 245, scale 2), the release build, the scene
`tools/fleet-probe/scenes/web-tailwind.json` on a version 4 fixture (`src/app.css` with an
`@theme` colour and an `@apply`, `src/index.html`, `src/App.vue`), a scratch HOME, XDG folders
and npm cache, and Tailwind's server **not** on `PATH`: the scene set
`tailwindcss.languageServerPath` to `~/tw/tailwindcss-language-server` in the user's settings
and the server started from there (`strace`: `execve` of that path; no `watchman`, no `sh`).

| Surface | Fleet skin | tui skin |
|---|---|---|
| The page's class colours underlined (`text-sky-300` in its blue; `bg-red-500` and `bg-mint` under the server's `cssConflict` warning, the problem's underline over the colour's) | Seen | Seen |
| Completion of `bg-red-` with a swatch per item, `bg-red-50` to `bg-red-900` | Seen | Seen (`■` per item in its colour) |
| `show-documentation` on `bg-red-500`: the class's CSS | Seen | Not seen |
| A Vue component's `class="bg-mint"` underlined in the `@theme` colour | Seen | Not seen |
| `@apply bg-mint text-white` underlined in a style sheet | Seen | Not seen |
| A colour asked again after a style sheet's save | Tested against the server | Not seen |

The Vue and TypeScript servers were absent from that run and said so, as they should.

## Departures and estimates

`docs/fleet-probe.md`, "The web pack, step 7": the completion swatch, `REBUILT_AFTER` 1.5 s,
the `editor` section's default 4. Fleet's own Tailwind surfaces were not probed (its plugin
needs its bundled server; Fleet runs offline in the probes).

## Shared files touched

`weep-lang/src/lib.rs` (the fields `program_key`, `colours_again`; the prefix test allows
Fleet's `editor`), `weep-lsp/src/client.rs` (`watches_files`, applied in `spawn`),
`weep-lsp/src/servers.rs` (`configured`, `ServerCommand::watched_files`),
`weep/src/workspace/smart.rs` (`start_server` reads the key; the save hook gets `cx`),
`weep/src/workspace/smart/markup.rs` (`send_colours_request_to` made `pub(super)`),
`weep/src/editor/smart.rs` (the colour swatch), `docs/tui-skin.md`.

## Left

- Fleet's own Tailwind surfaces, measured, once a probe can run its server.
- A restart action, if the owner wants a WEEP id for it.
- Colours after an external change to a style sheet (not saved in WEEP) arrive only when the
  index is rebuilt for a created or deleted file; a changed file outside WEEP is not yet a
  watched-file event.
