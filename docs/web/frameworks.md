# The web pack, step 7: the frameworks (Vue, Tailwind, Svelte, Astro)

Step 7 of the web pack (`docs/web.md`; the roadmap's "The packs", entry 3): Vue, Tailwind CSS,
Svelte and Astro, a server each, on the layers and the several-servers machinery of steps 1 and
3. Researched on 2026-12-09 (each server driven by hand against a scratch project), decided by
the owner the same day, then built in two stages: a **base lane** alone, making every shared
change, then **four framework lanes** in parallel, each in its own files (merge order Vue,
Tailwind, Svelte, Astro). This is the step's record: the decisions, the facts each lane stands
on, what the base lane built, where each lane works, and the status. Keep "Status" current; a
lane's own record goes in `docs/web/<lane>.md` (`vue.md`, `tailwind.md`, `svelte.md`,
`astro.md`).

## Status

| Part | State |
|---|---|
| Base lane (S1–S5) | Built 2026-12-09 on `keyboard`. Each framework has a working minimum: its files open with HTML's colours and script and style layers, its server starts under its rule with its arguments, tsdk and plugins, Vue's relay works, Tailwind starts only by decision 2. Seen on screen ("What was seen") |
| Vue lane | Built 2026-12-09 (`docs/web/vue.md`): the template's colours measured against Fleet, decision 9 (a TypeScript layer per directive value, none for `{{ }}`), the hybrid mode tested against the real servers, the Vue server's pulled diagnostics (registered, not advertised), find usages laid together from every server. Seen in both skins |
| Tailwind lane | Built 2026-12-09 (`docs/web/tailwind.md`): decision 6, Fleet's `editor` keys for its `editor` section, watched files through WEEP (no `watchman`), colours asked again on its notifications, colour swatches in completion, the marker checked on version 4, version 3, a monorepo and none. Seen in both skins. No Restart (Fleet has no id) |
| Svelte lane | Built 2026-12-09 (`docs/web/svelte.md`): the queries on Fleet's keys, every `{…}` a TypeScript fragment layer (`weep.fragment`, shared with Astro) (decision 9, measured), the blocks' folds, the snippets as symbols; the server's nine sections at its start and pushed, `isTrusted`, a script file's unsaved text told; tested against the real server (Svelte 4 and 5, without Svelte, vtsls' plugin); seen in both skins |
| Astro lane | Built 2026-12-09 (`docs/web/astro.md`): Astro's colours on Fleet's keys, the `{…}` expressions as TSX fragments (decision 9 measured: layers), folds and symbols; the server checked against the real one (tsdk fallbacks, `@astrojs/ts-plugin` in vtsls, the dead proxy, its two warnings said once in WEEP's words), Reformat Code with the project's Prettier and plugin; the completion popup matching each item against its own edit's text. Seen in both skins |
| The review: start rules and the quiet rule | Fixed 2026-12-09 ("The review" below): Tailwind's marker read strictly, the markers in two parts off the main thread and asked again on a save, servers stopped when their reason goes, watched files by the registered watchers, Svelte told by root after a pause. Checked under `strace` |
| Closing (the quiet test on the whole step, the docs' summary in `docs/web.md`) | Done on Linux 2026-12-09 ("The closing pass" below): the quiet test against `f8177b5` with the framework servers on `PATH` (the same verdict on all 335 shots, the same programs, no framework server, `node`, `sh` or `watchman` started), every pixel difference accounted for, the six scenes seen in both skins, the Settings page and the other merged work checked on screen; no fault found |

## The owner's decisions (2026-12-09)

1. **Grammars**: `tree-sitter-vue-next` 0.1.0 and `tree-sitter-astro-next` 0.1.1 from crates.io,
   after checking that `tree-sitter generate` from the pinned upstream `grammar.js`
   (tree-sitter-grammars/tree-sitter-vue @ ce8011a, virchau13/tree-sitter-astro @ 213f6e6)
   reproduces their `parser.c`; Svelte: `tree-sitter-svelte-ng` 1.0.2. The check is recorded
   below ("The grammars' check"): all three reproduce byte for byte.
2. **Tailwind starts** (for a file of a host language: HTML, CSS, SCSS, Less, the four script
   rows, Vue, Svelte, Astro; Smart Mode on) when any holds: (a) a `package.json` at or above the
   file (not ignored) lists `tailwindcss` or `@tailwindcss/*` in `dependencies`,
   `devDependencies` or `peerDependencies`; (b) a file named
   `{tailwind,tailwind.config,tailwind.*.config,tailwind.config.*}.{js,cjs,ts,mjs,mts,cts}` is in
   the index; (c) a style sheet in the index (`*.{css,scss,sass,less,pcss}`, its first 64 KB)
   holds version 4's `@import "tailwindcss"` (or a path inside it) or
   `@theme|plugin|utility|custom-variant|variant|reference`, or version 3's `@tailwind …;` or
   `@config|apply`. Ignored files and `node_modules` are left out.
3. **Volar's http(s) fetch** (Vue, Astro): the server's `http` settings section is answered with
   a proxy no one listens on unless `weep.json.schemaDownload.enable` is on in the user's own
   settings (`USER_ONLY`). Tested; in `docs/web.md`, "The network". **The race** (the review):
   the client sends the queued `didOpen` right after `initialized`, and Volar sets
   request-light's proxy only when its `workspace/configuration` request for `http` is
   answered, so a component's `http:` file read on its first open (a `$schema` in an `<i18n
   lang="json">` block, an Astro entry's schema) went out directly. request-light 0.7.0 reads
   `HTTP_PROXY`/`http_proxy` for an `http:` address and `HTTPS_PROXY`/`https_proxy`, then the
   former, for an `https:` one while it has no proxy of its own, and no `NO_PROXY`; so the
   server's process gets the section's proxy in those four variables, `NO_PROXY` and
   `no_proxy` removed (`ServerCommand::set_proxy_env`); with downloads on and no proxy of the
   user's, its environment is left as it is. Tested with a listener on 127.0.0.1 for Vue and
   Astro, the section never answered: nothing read with the variables, the address read
   without them (the control).
4. **The formatters' globs widened as WebStorm's**: Prettier's and ESLint's default globs gain
   `.vue`, `.svelte`, `.astro`; a departure from the globs Fleet's page shows, recorded in
   `docs/web.md` beside the Prettier-mode departure.
5. (Taken by default) **Project code runs as ESLint's does**: Svelte's `isTrusted`, Tailwind's
   configuration, Astro's Prettier run when Smart Mode is on.
6. **`tailwindcss.languageServerPath`** (Fleet's key) is read from the user's own settings only.
7. **Vue needs vtsls**: with another TypeScript server Vue's server is not started (said once).
   Since the review the refusal waits for a TypeScript server that loads plugins and Vue's
   server starts with the next one (vtsls installed on the user's click, say); a refusal for
   want of a TypeScript stays with the missing servers (`SmartMode::absent`).
8. **The install lines pin `typescript@6`** (vtsls' too): plain `typescript` is now 7.0.2, which
   has no `tsserver` for the plugins to load in.
9. **Template expressions as layers or semantic tokens only**: the Vue lane measures, then
   decides, and records it.
10. **Project checkers** (`vue-tsc`, `svelte-check`, `astro check`) are out of step 7 (with
    `tsc --noEmit`, later).

## The facts each lane stands on

Each seen by driving the server by hand (`vue_relay5.py` ran the Vue relay end to end against
the real vtsls and Vue server); the base lane's tests in `crates/weep-lsp/src/frameworks/` hold
the first of each.

### Vue: `@vue/language-server` 3.4.1, `@vue/typescript-plugin` 3.4.1 (MIT; the plugin is the server's dependency)

- Started `vue-language-server --stdio --tsdk=<folder with typescript.js>`.
- **The relay**: the server sends the notification `tsserver/request` with `[[id, command,
  args]]`; the client asks vtsls `workspace/executeCommand` with `typescript.tsserverRequest`
  and `[command, args, {isAsync: true, lowPriority: true}]`, then notifies the server
  `tsserver/response` with `[[id, body]]` (`null` on a failure). Commands seen:
  `_vue:projectInfo`, `_vue:getComponentNames`, `_vue:getElementNames`,
  `_vue:getAutoImportSuggestions`.
- vtsls' `vtsls` section: `tsserver.globalPlugins = [{name: "@vue/typescript-plugin", location,
  languages: ["vue"], configNamespace: "typescript", enableForWorkspaceTypeScriptVersions:
  true}]`, and vtsls gets `didOpen` for a `.vue` file (language id `vue`). `location` is the
  folder `node_modules/@vue/typescript-plugin` resolves from: the project's, else the server's
  package folder.
- **The trap**: `workspace/didChangeConfiguration` with `settings: null` wipes vtsls'
  configuration and the plugin never loads. Its settings are always sent whole.
- Hover: vtsls answers in the script and in `{{ }}`; the Vue server's own hover is `null` there,
  so the two servers' answers are taken in turn.
- No writes, no telemetry. Volar reads an `http:` or `https:` file a component names through
  request-light, with the `http` section's proxy (decision 3).

### Tailwind CSS: `@tailwindcss/language-server` 0.16.0 (MIT, no dependencies, Tailwind 4 bundled as its fallback)

- `tailwindcss-language-server --stdio`; sections `tailwindCSS` and `editor`. Its own
  notifications `@/tailwindCSS/{projectInitialized, projectReloaded, projectsDestroyed,
  clearColors, serverReady}`; none needed for the basics. Works without dynamic registration.
- Idle (`null` answers) without a project. A CSS-only version 4 project (`@import
  "tailwindcss"`, nothing installed) served 19 227 completions.
- Runs the project's `tailwind.config.*` and `@plugin` files. No telemetry found.
- Fleet's key: `tailwindcss.languageServerPath`.

### Svelte: `svelte-language-server` 0.18.8 (peer `typescript` ^5.9.2 || ^6.0.2), `typescript-svelte-plugin` 0.3.53 (MIT)

- `svelteserver --stdio`. A TypeScript of its own inside, no relay. The vtsls plugin
  `{name: "typescript-svelte-plugin", location, enableForWorkspaceTypeScriptVersions: true}` (no
  languages) teaches `.ts` files the `.svelte` files they import.
- Settings through `initializationOptions.configuration.{svelte, typescript, javascript, css,
  scss, less, html, emmet, prettier}`, then `didChangeConfiguration`.
- Client to server `$/onDidChangeTsOrJsFile {uri, changes?}` when a `.ts` or `.js` file changes
  (no `changes`: read again from the disk). Requests `html/tag`, `$/getEditsForFileRename`,
  `$/getFileReferences`, `$/getCompiledCode`.
- `isTrusted` is `true` by default (runs `svelte.config.js`, the preprocessors, the project's
  Prettier and its plugins); `false` uses the bundled Prettier.
- TypeScript 7's mapper (`tsGoContentMapperOptions`) is off unless sent. No writes, no network.

### Astro: `@astrojs/language-server` 2.17.3, `@astrojs/ts-plugin` 1.11.0 (MIT; Node ^20.19 or >=22.12)

- `astro-ls --stdio`; `initializationOptions.typescript.tsdk` is **required** (initialize fails
  without), a folder with `typescript.js` or `tsserverlibrary.js` (TypeScript 6 or older).
- The vtsls plugin `{name: "@astrojs/ts-plugin", location, enableForWorkspaceTypeScriptVersions:
  true}`.
- Volar's http(s) reading as Vue's. Loads the project's Prettier and `prettier-plugin-astro`
  (peer dependencies). `window/showMessage` warnings when Astro or Prettier is missing in the
  project: to be quieted. `contentIntellisense` is off by default.

### Packages

| | nixpkgs (tests) | Installed into WEEP's folder (the row's line) |
|---|---|---|
| Vue | `vue-language-server` 3.2.9 (an ELF wrapper: the plugin's folder cannot be found from the binary) | `@vue/language-server typescript@6` |
| Svelte | `svelte-language-server` 0.17.31 (no TypeScript plugin); `svelte-check` | `svelte-language-server typescript-svelte-plugin typescript@6` |
| Astro | `astro-language-server` 2.16.7 (the ts-plugin not resolvable by name) and `typescript` 5.9.3 | `@astrojs/language-server @astrojs/ts-plugin typescript@6` |
| Tailwind | `tailwindcss-language-server` 0.14.29 | `@tailwindcss/language-server` |

nixpkgs also has `vtsls` 0.3.0; no `vue-tsc` or `astro check`. The tests use a scratch
`node_modules` (`WEEP_TEST_NODE_MODULES`) for Vue, Svelte and Astro.

### Grammars (tree-sitter 0.25.10, ABI 13 to 15; each on `tree-sitter-language` 0.1, MIT)

- Vue `tree-sitter-vue-next` 0.1.0 (ABI 15): upstream ce8011a's `grammar.js` and `scanner.c`
  byte for byte. Parses the template.
- Svelte `tree-sitter-svelte-ng` 1.0.2 (ABI 14, the tree-sitter-grammars organisation). The crate
  has no LICENSE file; the repository is MIT.
- Astro `tree-sitter-astro-next` 0.1.1 (ABI 14, `MIT OR Apache-2.0` in its Cargo.toml) =
  virchau13 213f6e6. The crate ships Apache-2.0's text only; upstream is MIT.
- The shipped queries are Neovim's (`; inherits: html_tags`): WEEP writes its own on Fleet's
  `textAttributes` keys, as `markup.rs` did.
- Injections onto `weep-syntax`'s layers: `<script>` JavaScript, or TypeScript, TSX or JSX by
  `lang`; `<style>` CSS, or SCSS, Less by `lang` (`postcss` read as SCSS); Astro's frontmatter
  TypeScript; Astro's `{…}` TSX. Vue's `{{ }}` and directives and Svelte's `{…}`: many small
  layers, measured first (decision 9). `pug`, `stylus`, `sass` (indented) make no layer.

### Fleet 1.48 and WebStorm

- Fleet: Vue's and Svelte's frontend plugins at rung 0 (parsers of its own, no server);
  Tailwind's server bundled, the key `tailwindcss.languageServerPath`; nothing of Astro. No theme
  keys, actions or run.json types for any. Fleet's file-type pictures are not usable. Fleet's
  colours for `.vue` and `.svelte` and its status bar's names can be measured under `xprobe.py`.
- WebStorm: Vue's server bundled (its hybrid mode), "Vue Service" Auto, Classic or Disabled;
  Tailwind's bundled, started on the npm dependency, with a Restart action; Svelte and Astro not
  bundled.

### Run, test, debug

- In: a dev server is an npm script (already run and debugged); the rows `vue`, `svelte` and
  `astro` have the adapter `js-debug` and the toolchain `node`, so breakpoints in those files map
  through source maps. Out: Vitest's browser mode, Cypress' and Playwright's component tests.

## The base lane (S1 to S5): what it built

Tests: `cargo test -p weep-lang -p weep-syntax -p weep-lsp` (plain); against the real servers
`WEEP_TEST_NODE_MODULES=<scratch>/node_modules` with a scratch `HOME`, XDG folders and npm cache,
inside `nix-shell -p vtsls` for Vue's: `target/debug/deps/weep_lsp-<hash> frameworks::` (one
`node_modules` per framework was used; a test whose server is missing skips with a message).

### S1 `weep-lang`: the rows and the fields

- **Language rows** `vue`, `svelte`, `astro` (names "Vue", "Svelte", "Astro"; HTML's block
  comment marks; `toolchain: node`, `adapter: js-debug`; no run types, which stay JavaScript's).
  Servers in the order asked: `.vue` `["typescript", "vue", "eslint", "tailwind"]`, `.svelte`
  `["svelte", "eslint", "tailwind"]`, `.astro` `["astro", "eslint", "tailwind"]`. `tailwind` was
  added last on `html`, `css`, `scss`, `less` and the four script rows.
- **Server rows** `vue`, `svelte`, `astro`, `tailwind` (each the lane's to refine), with the
  install lines above; vtsls' install line now `@vtsls/language-server typescript@6`
  (decision 8). Vue's and Astro's rows carry the `http` section (`HTTP_SECTION`, decision 3).
- **New fields of `Server`**, each on every row through `Server::BLANK` (a row now writes only
  what it has):
  - `marker: Marker` in place of `needs_marker`: `Always`, `RootMarker` (ESLint's, as before),
    `Dependency {manifest, names}`, `Files(patterns)`, `Text(Text {files, at_rules, imports})`,
    `Any(&[Marker])`. Tailwind's is `Any` of the three of decision 2. `Marker::holds` asks a
    `Project` (the disk, the index, a manifest's dependencies, a file's first 64 KB); the
    patterns are plain functions (`matches_name`, `Text::finds`), no regular expression, as
    the table has no dependency.
  - `ts_plugin: Option<TsPlugin {name, languages, config_namespace}>`.
  - `type_server_relay: bool` (Vue's).
  - `tsdk: Tsdk::{None, Arg("--tsdk="), InitOption("typescript.tsdk")}` (Vue's, Astro's).
  - `told_of: Option<ToldOf {languages, method}>` (Svelte's: `$/onDidChangeTsOrJsFile` for the
    four script languages).
  - `watched_files: bool` (Tailwind's): `workspace/didChangeWatchedFiles` sent to it.
  - `settings_in_change: bool` (vtsls'): a settings change sent whole, never `null` (the trap).
  - `Program::plugins_at: Option<&str>`: where in a program's own section the plugins go;
    vtsls' `/tsserver/globalPlugins`, `typescript-language-server`'s none.
- `formatters.rs`: Prettier's and ESLint's default globs widened (decision 4); the Settings
  page's defaults (`settings_schema.rs`) with them.
- Tested as plain functions (`crates/weep-lang/src/lib.rs`, module `frameworks`): the rows, the
  servers' needs, the patterns, the style sheet texts (12 that hold and 8 that do not), and
  Tailwind's start on a workspace in memory for each of (a), (b), (c), `node_modules` and the
  64 KB bound.

### S2 `weep-syntax`: the grammars

- The three crates in `Cargo.toml` and `Cargo.lock` at once, pinned with `=`.
- `Language::{Vue, Svelte, Astro}`, `LANGUAGES` 15, every exhaustive arm; their syntax errors are
  no problems (`reports_syntax_errors`, as HTML's: the servers say what is wrong, a script's
  layer still reports its own). Folds, symbols and comments as HTML's (the same node names;
  `template_element` folds too).
- **A file per framework** for its lane: `src/vue.rs`, `src/svelte.rs`, `src/astro.rs`, each
  with its highlight query (HTML's, then a few patterns of its own: Vue's `{{ }}` and
  directives, Svelte's block words, Astro's `---` and braces; Astro's grammar has no `entity`
  node, so HTML's line for it is left out) and its injection query (`<script>` and `<style>` by
  `lang`, Astro's frontmatter and script TypeScript). `layers::embeds` and `compile` point at
  them. `Language::from_injection` gained `postcss` (read as SCSS).
- Tested in `tests/components.rs`: the layers of each and their languages, `language_at`, a
  few colours, folds; the random-edit and highlight-reference tests of `tests/trees.rs` are not
  yet extended to the three (the lanes').

### The grammars' check (decision 1)

Done 2026-12-09 in a scratch folder: each upstream fetched as a tarball at its commit, the HTML
grammar it requires at the version its lock file names (extracted, no install script run), and
`tree-sitter generate` run with a fresh `HOME`, XDG folders and npm cache.

| Grammar | Upstream | CLI | Result | `parser.c` SHA-256 |
|---|---|---|---|---|
| Vue | tree-sitter-grammars/tree-sitter-vue ce8011a414fd, tree-sitter-html 0.23.2 | 0.26.8, ABI 15 | Identical; `grammar.js`, `scanner.c`, `grammar.json` identical to upstream's too | `770f6ec2…d5577ce` |
| Svelte | tree-sitter-grammars/tree-sitter-svelte v1.0.2 (774a65aea563), tree-sitter-html 0.23.0 | 0.23.2, ABI 14 | Identical (0.26.8: layout only, same counts; 0.23.0: states numbered otherwise) | `76778ca4…516d2ef03` |
| Astro | virchau13/tree-sitter-astro 213f6e6973d9, tree-sitter-html b5d9758e | 0.25.10, ABI 14 (the version its header names) | Identical; `scanner.c` identical to upstream's (the crate ships no `grammar.js`) | `7935187a…9e55387e` |

Licences: the Svelte crate has no LICENSE file and the Astro crate only Apache-2.0's text,
though both upstreams are MIT. Should WEEP ever ship their sources, upstream's MIT notices go
with them; as dependencies built from crates.io nothing more is needed.

### S3 `weep-lsp`: what a framework's server needs

- `servers::tsdk(root, program, own)`: the project's `node_modules/typescript/lib` at the root
  or above, else beside the server's program (its links followed), else WEEP's folder; a folder
  counts only with `typescript.js` or `tsserverlibrary.js` (TypeScript 7 has neither).
- `servers::plugin_location(name, root, program, own)`: the folder `node_modules/<name>`
  resolves from, in the same order.
- `servers::plugin_rows(present)` (the rows whose plugin is wanted: a language of theirs is in
  the workspace), `servers::global_plugins(...)` (the JSON list), `servers::set_plugins`
  (since the review: after the user's own entries, a plugin the user names keeping theirs).
- `ServerCommand::set_tsdk` (an argument or an `initializationOptions` path, the row's way;
  `init_patch` holds the latter), `settings_in_change`, `program_row`.
- `servers::trusted`: the `http` section's dead proxy goes only when the user's own settings
  turn downloads on and name no proxy; `weep.http.proxy` is in `USER_ONLY`.
- `client`: `Event::Notification {method, params}` for a server's own notifications (LSP's `$/`
  and `telemetry/` ones still dropped), `Client::notify_raw`, `Client::request_raw`; a change
  of settings sent whole for a row with `settings_in_change`.
- `relay.rs`: the relay as plain functions (`requests`, `execute_params`, `response_params`),
  tested.
- `src/frameworks/{mod,vue,svelte,astro,tailwind}.rs`: a test per framework against the real
  server, started as the app starts it (`mod.rs` holds the shared start). Vue: vtsls with the
  plugin and the Vue server, the relay done by hand (`_vue:*` requests relayed with bodies),
  vtsls' hover in the script, the template's completion of `MyButton` through the relay.
  Svelte: completion in a component's script. Astro: started with its tsdk, completion in the
  frontmatter. Tailwind: `bg-red-500` completed in a page of a CSS-only version 4 project.

### S4 the workspace (`crates/weep/src/workspace/smart.rs`, `smart/frameworks.rs`, `smart/markup.rs`)

- **Several servers answering one request**: completion asks every server on the file that
  completes and shows their items together in the row's order (`request_completion_of` per
  server, gathered as the code actions are, with their wait; since the review an empty early
  answer waits for the others, up to 20 s); hover and go to declaration ask
  in the row's order until an answer is not empty (`ask_in_turn`); colours are every server's
  together (`ColourRequests::land`).
- **`smart/frameworks.rs`**: markers against the index (`marker_holds`, kept per row and folder
  until the index changes); a start's tsdk, a TypeScript server's plugins (computed from the
  languages present and the plugins found, none in a workspace without a framework's file),
  the refusal of a relaying server without vtsls (decision 7, said once; since the review it
  waits for the next TypeScript server that loads plugins); the relay
  (`tsserver/request` passed to the server with plugins, its answer back, `null` at once when
  none runs, and `null` when that server exits with the request in flight); the plugins kept
  in its settings, after the user's own `globalPlugins`, on a change (`flycheck.rs`'s
  `server_config_changed`) and sent again when a framework's file comes or goes; a save told
  to the servers `told_of` names; `workspace/didChangeWatchedFiles` for a save and for what the
  index gained or lost (`reindex` hands its old entries over, so whatever watcher ends in
  `reindex` feeds it); the open documents offered to the servers wanted after the index
  changed. (Since the review: the markers in two parts, the documents and servers following
  only what changed, servers stopped, watchers and roots respected; "The review" below.)
- The formatters' globs (S1) need nothing here: the reformat reads the row's default.

### S5 icons

`weep/file-vue`, `weep/file-svelte`, `weep/file-astro`: WEEP's own outline letters (V, an S
curve, A) on the 16 grid with 1 px strokes, as the other monograms; in the tui skin `V` green,
`S` red, `A` yellow (`skin::file_glyph`, `list_popup`'s icon glyphs).

## Where each lane works

Each lane touches only its own files, its own rows and the app files where only its own
behaviour lives; anything shared goes back to the base lane's files by agreement.

| Lane | Files |
|---|---|
| Vue | `crates/weep-syntax/src/vue.rs` (+ `tests/components.rs`'s Vue cases or `tests/vue.rs`), `crates/weep-lsp/src/frameworks/vue.rs`, `crates/weep-lang/src/table.rs`'s `VUE_SERVER` and the `vue` language row, `docs/web/vue.md`; decision 9's measurement. App: the relay's edge cases in `smart/frameworks.rs`'s `relay` only if needed, the said-once words |
| Tailwind | `crates/weep-lsp/src/frameworks/tailwind.rs`, `table.rs`'s `TAILWIND_SERVER` (its marker's lists), `docs/web/tailwind.md`; decision 6 (`tailwindcss.languageServerPath`, user's settings only: a field of the row read in `start_server`, or the lane's own lookup), the `@/tailwindCSS/*` notifications if wanted (`server_notification` in `smart/frameworks.rs` hands them over), Restart |
| Svelte | `crates/weep-syntax/src/svelte.rs`, `crates/weep-lsp/src/frameworks/svelte.rs`, `table.rs`'s `SVELTE_SERVER` and the `svelte` row (its `initializationOptions.configuration`), `docs/web/svelte.md`; `$/onDidChangeTsOrJsFile` with `changes` if wanted |
| Astro | `crates/weep-syntax/src/astro.rs` (the `{…}` TSX layers), `crates/weep-lsp/src/frameworks/astro.rs`, `table.rs`'s `ASTRO_SERVER` and the `astro` row, `docs/web/astro.md`; the quieting of its "Astro/Prettier missing" messages |

## What makes the tools show (the step's rows for `docs/web.md`)

| Thing | Shows or runs when |
|---|---|
| A component's colours, layers, folds, icon | A `.vue`, `.svelte` or `.astro` file opened |
| Vue's server | A `.vue` file opened with Smart Mode on, vtsls running for the workspace (else said once, not started) |
| Svelte's, Astro's server | A file of theirs opened with Smart Mode on |
| vtsls' plugins (`globalPlugins`) | vtsls started (or the index changed) in a workspace holding a file of the plugin's framework, the plugin found in the project, beside its server or in WEEP's folder |
| Tailwind's server | A file of a host language opened with Smart Mode on, and decision 2's marker holds (each at-rule in Tailwind's form, outside comments: "The review"); stopped when it no longer holds |
| `$/onDidChangeTsOrJsFile` | A script file under a running Svelte server's root saved, edited (its text, 300 ms after the last edit) or closed after an edit |
| `workspace/didChangeWatchedFiles` | A save, or the index rebuilt, while Tailwind's server runs, for a file one of its registered watchers names |

## The review: the start rules and the quiet rule (2026-12-09)

The step's review found the markers, the servers' start and stop and what they are told
looser than the quiet rule allows. Fixed in `weep-lang` (`Text`, `Marker`), `weep-lsp`
(`Client::file_watchers`) and `workspace/smart/frameworks.rs`; Tailwind's side in
`docs/web/tailwind.md` ("The review's fixes"), Svelte's in `docs/web/svelte.md` ("A script
file's text: what it costs").

- **Decision 2's (c), read strictly**: an at-rule counts only in the form Tailwind writes it,
  outside comments; a Less or SCSS variable (`@theme: dark;`) and Less's own `@plugin` count for
  nothing. Tailwind's row is `optional` (a missing server said once, as information).
- **The marker in two parts**: the index part (b, c) read once an index off the main thread and
  kept by row; the folder part (a) kept by row and folder. Asked again on a save of a file a
  marker reads (a `package.json`, a style sheet; a reload from the disk counts) and on a new
  index, which also forgets the folder part (a package manager's install renames its lock file
  into the folder: the folder watcher's reindex). A `package.json` another program changes
  while it is not open reaches WEEP only so.
- **Following the answer**: a document is offered to a server only when the server is now
  wanted for it and does not have it (no text copied otherwise), closed on one no longer wanted;
  a server without a reason is stopped (`shutdown`, `exit`, killed after 5 s), keeping its place
  in the list: Tailwind's when its marker stops holding, any server when no file of its
  languages is left (the index outside `node_modules`, and the open documents). vtsls' plugins
  follow the index as before; the languages present for them leave `node_modules` out too.
- **Told only what was asked for**: `workspace/didChangeWatchedFiles` only for the files a
  server's registered watchers name (globs through `weep_format::find::Glob`), and colours asked
  again only after one was sent; a script file's text to Svelte's servers whose root holds it,
  300 ms after the last edit (measured: `docs/web/svelte.md`).
- **Tests**: `weep-lang`'s `a_style_sheet_that_uses_tailwind_is_known_by_its_text` (with the
  negatives), `a_less_project_without_tailwind_starts_nothing`,
  `a_markers_answer_is_its_folders_part_or_its_index_part`; `weep-lsp`'s
  `registrations_and_folders` (the watchers kept and dropped) and Tailwind's real-server test
  (its watchers); `weep`'s `smart::frameworks::tests` (`follow`, `has_reason`, `Watchers`, the
  index part read from a folder).
- **Seen under `strace`** (`xprobe.py`, the release build): a Less project with `@theme:`
  variables and no Tailwind started nothing but `git rev-parse` with Tailwind's server on
  `PATH`; `@import 'tailwindcss';` typed and saved started it; the line deleted and saved ended
  it with `exit_group(0)`.

## The network

| Request | Where to | Gate |
|---|---|---|
| A file a Vue or Astro component names by an `http:`/`https:` address, read by the server | That address | The server is given a proxy at `127.0.0.1:9` (nothing listens) unless the user's own `weep.json.schemaDownload.enable` is on, in its `http` section and, for what it reads before the section is asked for, in its environment (decision 3's race); `weep.http.proxy` is the user's alone |
| A missing framework server's install | npm's registry through `PATH`'s `npm` | The user's click, into `servers/<row>` |

What does not reach the network: Svelte's and Tailwind's servers fetch nothing (checked); vtsls'
type acquisition stays off (step 1); the base lane's tests run only servers already installed.

## The quiet rule

A workspace with no framework file and no Tailwind marker starts nothing new and sends vtsls no
plugin: held as plain functions (`weep_lang`'s `tailwind_starts_where_the_project_uses_it`,
`weep_lsp::servers`' `plugins_are_given_only_where_a_frameworks_file_is`) and checked once under
`xprobe.py` with `strace` ("What was seen").

## Departures and estimates

- **The formatters' globs** (decision 4): Fleet's page shows `{**/*,*}.{js,ts,jsx,tsx}` for
  Prettier and ESLint; WEEP's default adds `vue,svelte,astro`.
- **The dead proxy** (decision 3): `http://127.0.0.1:9`, an estimate (the discard port, closed
  on a usual machine).
- `Text::HEAD` 64 KB (decision 2's), the markers' answers kept as "The review" says, the
  plugins' until the index changes, a script file's text told 300 ms after the last edit, a
  stopped server killed after 5 s, completion of several servers waiting as the code actions do (1.5 s), the
  components' names in the status bar ("Vue", "Svelte", "Astro", not measured in Fleet), their
  colours as HTML's, the icons: estimates in `docs/fleet-probe.md`, "The web pack, step 7".
- **Several servers**: rename, links and inlay hints still go to the first server that answers
  the method; references are every server's laid together (the Vue lane), every server waited
  for up to 20 s, what was found shown after 1.5 s and grown by later answers, "No usages
  found" said only once all answered (the review); the lanes take what they need.
- **What tsserver loads** (the review): `weep.typescript.tsdk`, `.npm`, `.tsserver.nodePath`,
  `.tsserver.pluginPaths`, `weep.vtsls.tsserver.globalPlugins` and
  `weep.vtsls.typescript.globalTsdk` are read from the user's own settings only (`USER_ONLY`):
  a workspace never chooses a module or a program vtsls runs.
- `version 3`'s `@tailwind …;` is read as the at-rule `@tailwind` followed by a char that is no
  part of a name (no regular expression in the table).

## Left

Each lane's own "Left" is in its record (`vue.md`, `tailwind.md`, `svelte.md`, `astro.md`).
Across the step:

- The colours against Fleet for Svelte (Fleet's Svelte plugin, rung 0, not measured) and for
  Tailwind's surfaces (Fleet's server is bundled and the probes run Fleet offline); Fleet has
  no Astro. Vue's are measured.
- Several servers on one file: rename, links and inlay hints still go to the first server that
  answers; the template's completion of a tag shows vtsls' names beside Vue's (`vue.md`).
- The project checkers (`vue-tsc`, `svelte-check`, `astro check`): decision 10, out of the step.
- macOS and Windows: nothing of the step run there.

## The closing pass (Linux, `xprobe.py`, 2026-12-09)

`docs/roadmap.md`'s "When a phase 2 milestone ends", over step 7 and everything else merged on
`keyboard` since `f8177b5` (the Settings tab's Reset to default and group-title search, the
panels' hold at their minimum, the toolbar's logo and icons at their measured sizes, a panel
hidden at the first click on its toggle, the folder look for files made by other programs, the
neutral build tool ids, the web pack's leftovers). Both builds from source in their own target
folders (`target-closing-base` from `git archive f8177b5`, `target-closing-tip` at `f1b3472`),
release, inside `shell.nix`. Every run with a scratch `HOME`, `XDG_*`, `CARGO_HOME`, `GOCACHE`,
`GOMODCACHE`, npm cache and a short `TMPDIR`; `xprobe.py` gives WEEP its own
`WEEP_CONFIG_DIR`. The servers: vtsls 0.3.0 (nixpkgs), `@vue/language-server` 3.4.1,
`svelte-language-server` 0.18.8, `@astrojs/language-server` 2.17.3 and
`@tailwindcss/language-server` 0.16.0 from the lanes' scratch installs (read only). Shots and
logs stay in the session's scratch folder (`closing/`), not in the repo.

### The quiet test

`tools/fleet-probe/quiet.py` on the 46 scenes the web and keyboard closing passes ran (every
scene with WEEP steps but `web-markup` and step 7's six), 335 shots a build, WEEP under
`strace -f -e trace=execve`, **the five framework servers and vtsls first on `PATH`** in both
runs, each shot compared with Fleet 1.48's shots of the databases' pass. The two builds were
played on displays of their own (280–287, 290–297) and compared afterwards with
`quiet.py --compare-only`.

| What | Result |
|---|---|
| `compare.py` | the same verdict for both builds on all 335 shots: 15 pass, 178 differ, 113 without scans, 29 without a Fleet shot (the web closing pass' counts exactly) |
| Programs | the same set from both: `git`, `cargo` (and `.cargo-wrapped`), `rustc`, `rust-analyzer` and its proc-macro server, `rustup`, the terminal scenes' `bash`, `sh` (`sh -c exit 3`, in both, the terminal scenes'), `ps`, `clear`, `dircolors`, `seq`, `less`. No `node`, no vtsls, no Vue, Svelte, Astro or Tailwind server, no `watchman`, no other `sh`. `rustup` shows in one build's scene and not the other's at random in 13 scenes, as in every pass |
| Equal to the pixel | none: every shot carries the toolbar's new sizes |

Every pixel difference, accounted for:

- **The toolbar** (all 335; 98 shots differ in nothing else, 2,051 device px): the colour logo
  at 16 px and the main menu, tools grid, separator and search icon at Fleet's measured ink
  (`d3817fc`).
- **`target/` and `Cargo.lock` in the Files tree, `Cargo.lock` in Goto** (212 shots together
  with the toolbar, about 14,000 px more): the scenes' `cargo check` makes both while WEEP runs,
  and the folder look now shows what another program creates (`6ad896f`, `d7fe29e`); before, they
  showed only after WEEP's own next file operation. `target/` stays out of Goto (git ignores
  it). Where a scene clicks the tree by position the click now lands a row lower, so a scene
  opens or drags another file than before: `panels` `plus-popup` and `left-hidden` (`target`
  selected where `.editorconfig` was opened), `splitters` `right-min`, `leftovers` `file-menu`
  (the menu on `.hidden`), `tabs` `drag`, `split`, `overflow`, `preview` (`target/` expanded,
  `.hidden` or `settings.toml` opened where `Cargo.toml` was), `goto-hover` `files` and
  `files-hover` (`Cargo.lock` among the found files). The Fleet shots, in Preview, run no
  `cargo check` and show neither.
- **A Settings group found by its title** (`rings` `settings-typed`, `settings` `search-font`):
  "font" shows the whole Font group (Line height and Enable ligatures too, the title lit) and
  counts 6 (`51e3c56`).
- **The harness' noise**: the terminal's prompt naming each build's fixture path (`terminal`,
  `terminal2`, `terminal-linux`, `terminal-scroll`), the attach list's process ids (`debug`
  `attach`, `attach-filtered`), the caret's blink and the moment `cargo check` and the inlay
  hints arrived.

Not shown by any scene, and checked by hand below: the panels' hold (the scenes drag a panel
past 100 at once), a toggle's first click, a reset button. No scene's mark changed: the
fixture sets no key whose value is Fleet's default.

### The new scenes

Each of step 7's six scenes on the tip, the lanes' fixtures copied fresh, the servers on `PATH`
(Tailwind's through `tailwindcss.languageServerPath` in the user's settings, as its scene wants),
under an execve trace. `web-astro-bare` was also played in the tui skin (a copy of the scene
with `weep.skin` set first); the others end in the tui skin.

| Scene | Fleet skin | tui skin |
|---|---|---|
| `web-frameworks` | the Vue component's script, template and SCSS style (its colour underlined); vtsls' string methods in its script; Tailwind's `bg-red-50` to `900` with swatches in a page; the Svelte component with its unused-variable hint and `toFixed`… in its script; the Astro component with its Less colour | the Vue component, Tailwind's completion (`■` swatches) |
| `web-vue` | both servers' problems (the compiler's `v-else`, `nope` counted); `(property) count: number` in `{{ }}`; `<My` completing `MyButton` first (with vtsls' names after, as `vue.md` leaves it); ` v-` completing directives; usages of `useCount`: "5 in 3 files" | the component; the template's completion |
| `web-tailwind` | the class colours underlined with `cssConflict` warnings; the swatches; `.bg-red-500`'s CSS as documentation; `bg-mint` in a Vue template; `@apply bg-mint text-white` | the completion |
| `web-svelte` | runes, blocks, `{…}` as TypeScript, the three parts' problems and "Runes mode"; `greet` after `lib.`; `background…` in the style; Ctrl+B from `main.ts` into `Counter.svelte` ("Legacy mode"); `lib.ts` edited unsaved and `bee` completed; `{#each}` and `{#if}` folded | the page; `bee` beside `greet` |
| `web-astro` | frontmatter, `Card`, `client:load`, the expressions' TSX, the SCSS colour; Emmet's row and TypeScript's methods after `{title.` and `{title.to`; Reformat Code by the project's Prettier and plugin; the missing Astro said once in WEEP's words | the reformatted page |
| `web-astro-bare` | Reformat Code twice, the text unchanged; "Astro's formatter needs Prettier and its Astro plugin in the project: npm install --save-dev prettier prettier-plugin-astro" once in Notifications | the same two reformats, the bell's count 1; the scene's click for the bell lands on the tui toolbar's search (Goto opened): the popup itself not looked at |

Programs (the traces): `web-frameworks` started vtsls (and its `tsserver`), Vue's server with
its `--tsdk`, Tailwind's, Svelte's, Astro's and `node --version`, each once; `web-vue` vtsls
and Vue's; `web-tailwind` Tailwind's from the configured path, vtsls and Vue's (the scene opens
`App.vue`); `web-svelte` Svelte's and vtsls; `web-astro` Astro's and `node prettier
--stdin-filepath`; `web-astro-bare` Astro's alone. No `sh`, no `watchman`, no `npm`; nothing
written to the scratch `HOME` or npm cache.

### The Settings page (both skins)

On the Fleet fixture with the user's `autoSave` `"Off"`, `editor.fontSize` 15 and
`editor.guides` `[100]`, and the workspace's `autoSave` `"AfterDelay"`:

- **Tab**: from the search field the list, Theme, Skin, Zoom, Keymap, Auto save's reset button
  (ringed, the button shown while it or its control has the focus), Auto save, the frame rate's
  reset button, its check box. In the tui skin the same order, the `↩` mark a stop.
- **A group title**: "smart mode" shows the whole Smart Mode group with its title lit (3);
  "caret" the Caret group's three rows and the terminal's Caret shape (4), in both skins.
- **Reset, Global**: Enter on Auto save's button wrote `"autoSave": "OnFocus"` into WEEP's file,
  the mark gone, the focus on the drop-down ("On focus change"); in the tui skin Enter on the
  `↩` did the same.
- **Reset, Workspace**: in the workspace scope the button's tooltip "Reset to default: On focus
  change", a click wrote `"OnFocus"` into `.fleet/settings.json` (Fleet's default, not the
  user's `"Off"`); the same by clicking the tui mark.
- **Scrolling to the stop**: 30 and 45 Tabs down the page (Fleet skin) and 30 and 55 (tui) left
  the focused stop in view each time, the page scrolled under it.

### The other merged work, on screen

- **A panel toggle**: one click on the left panel's toolbar toggle hid the open, unfocused panel,
  a second showed it, in both skins (`1396a6a`).
- **The hold at the minimum** (`6d03ffa`): the left gap dragged from 370 to 260 left a panel of
  248; at 160 the panel held at 200; at 110 and 90 it was gone; back at 160 it was there again
  at 200, the resize line drawn through the drag, and stayed so on release. In the tui skin the
  same, the collapse a cell later (held at 110, gone at 90).
- **Files made outside WEEP** (`6ad896f`): `src/outside_new.rs` and `made/deeper/outside_deep.txt`
  written by a shell showed in the tree (`made / deeper` folded as one row) and in Goto within the
  three seconds waited, in a git repository and in the same folder without `.git`; Goto's
  "target" found nothing in either (git's ignore inside a repository, `.gitignore` read outside
  one).

### Found, fixed, left

Nothing found that needed fixing in the code. In the docs: `docs/weep-ids.md` lacked
`WEEP_TEST_VUE2_NODE_MODULES` and the injection property `weep.fragment`, now listed; every
constant of the step is in `docs/fleet-probe.md` ("The web pack, step 7" and the lanes' tables),
as are the reset button's, the panels' hold and the folder look's. The docs added since
`f8177b5` name no `javap`, decompiler or class file. Left: the tui notifications popup of `web-astro-bare` not
opened (the scene's coordinates are the Fleet skin's); the rest is "Left" above and each lane's
record.

## What was seen

On Linux under `tools/fleet-probe/xprobe.py` (Xvfb, scale 2), 2026-12-09, the release build of
the base lane, with a scratch `HOME` and npm cache, the servers on `PATH` (vtsls 0.3.0 from
nixpkgs; `@vue/language-server` 3.4.1, `svelte-language-server` 0.18.8,
`@astrojs/language-server` 2.17.3, `@tailwindcss/language-server` 0.16.0 from a scratch install,
each with `typescript@6`), and no HTML, CSS or JSON server. The scene is
`tools/fleet-probe/scenes/web-frameworks.json`; its fixture: `package.json` listing
`tailwindcss`, `tsconfig.json`, `src/App.vue` (a `<script setup lang="ts">` importing
`MyButton.vue`, a template with a comment, a component with `:label` and `@click`, `{{ }}`, a
`<style scoped lang="scss">` with `#3366cc`), `src/MyButton.vue`, `src/main.ts` importing
`App.vue`, `src/Counter.svelte` (`lang="ts"`, `{#if}…{:else}…{/if}`, a style), `src/index.astro`
(frontmatter, `{…}` expressions, `<style lang="less">`), `src/app.css` (`@import
"tailwindcss"`), `src/index.html` (`class="bg-red-"`).

| Surface | Fleet skin | tui skin |
|---|---|---|
| The three components' icons in the tree and the tabs, their names in the status bar ("Vue", "Svelte", "Astro") | Seen | Seen (`V` green, `S` red, `A` yellow) |
| A Vue component: the script as TypeScript, the template as HTML with its directives, the SCSS style by its own grammar, the crumb `script` | Seen | Seen |
| A colour underlined in a Vue `<style>` and an Astro `<style lang="less">` (a framework server's colours) | Seen | Not seen |
| Completion in a Vue component's script (vtsls through `@vue/typescript-plugin`: a string's methods) | Seen | Not seen |
| Tailwind's completion of `bg-red-` in an HTML page (`bg-red-50` to `bg-red-900`) | Seen | Seen |
| A Svelte component: completion in its script (`toFixed`…), its server's problems inline | Seen | Not seen |
| An Astro component: frontmatter and markup coloured, no problem | Seen | Not seen |
| Vue's relay (`_vue:*` requests answered with bodies), the template's completion of `MyButton` | Tested against the real servers (`frameworks::vue`) | Not seen |
| Hover in turn, declaration in turn | Not seen | Not seen |

**The quiet check** (`strace -f -e trace=execve,write` around WEEP under `xprobe.py`, the same
servers on `PATH`): a workspace of `main.ts`, `index.html` and `app.css` with a `package.json`
listing only `vite`, each file opened with Smart Mode on, started `git rev-parse`,
`node --version` (the Node.js probe, step 4's) and vtsls, nothing else, and no write named
`globalPlugins`. The frameworks fixture under the same scene (as the control) started vtsls and
Tailwind's server, and vtsls' settings named `globalPlugins`. Tailwind's server itself runs `sh
-c "watchman --output-encoding=bser get-sockname"` (its own file watcher, absent here); since the
Tailwind lane WEEP declares watched files with dynamic registration and neither runs (`docs/web/tailwind.md`, "`watchman`").
