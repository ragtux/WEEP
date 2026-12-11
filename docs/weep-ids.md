# Ids of WEEP's own

Fleet's action ids and settings keys are WEEP's, verbatim (`CLAUDE.md`, "Ground rules").
Where Fleet 1.48 has no id or key for something WEEP does, the id is WEEP's own: an action
under `weep/`, a settings key under `weep.`. No Fleet id or key starts with either. This is
every one of them, whatever language or milestone it came with (moved here from
`docs/rust-tools.md` in M11, when a second language began to add rows).

Chords: an action of WEEP's own has none in Fleet's keymap (WEEP's bundled
`assets/keymap/default.json` binds only `weep/database/run`, in a SQL file's editor; the data
grid's keys are its own context's, `data_grid.rs`). In a preset, WEEP's own actions take that
IDE's default chords from one data file per preset in Fleet's keymap format,
`crates/weep/assets/keymap/<preset>-weep.json` (only `intellij-weep.json` so far, from
RustRover's default keymaps: `$default` for Windows and Linux, "Mac OS X 10.5+" for macOS),
loaded by `weep-keymap` like any Fleet keymap. `Keymap::merge_preset` (`weep-keymap`,
tested) binds each of its chords only where the preset leaves it free on that platform: no
binding of Fleet's preset file holds it, and no binding of Fleet's own keymap does but those
of actions the preset binds elsewhere; such a moved binding is dropped, not left behind. With
no preset file in WEEP's `keymaps/` folder, none of them is bound.

One row per id: the id, what it does, why Fleet has none. A milestone that adds an id adds
its row here before it ends (`docs/roadmap.md`, "When a phase 2 milestone ends"), and Fleet's
inventory (`tools/fleet-probe/out/`) is searched first: an id Fleet has is never given a
`weep/` twin.

## The base

| Id | Kind | Does |
|---|---|---|
| `weep.skin` | setting, `"fleet"` or `"tui"`, default `"fleet"` | How WEEP draws itself: Fleet's look, or a terminal's on a grid of character cells (`docs/tui-skin.md`). Fleet has one look |
| `workspaceName` in `layout.json` | key | The name "Rename Workspace..." (`rename-workspace`, Fleet's id) gave the workspace, shown in the toolbar and the workspace menu's recent rows; absent for the folder's name. Fleet keeps it in its own recent-workspaces store, whose format is not WEEP's |
| `weep/show-smart-mode` | action | What a click on the toolbar's lightning does, by keys: Smart Mode on when it was off, and its card opened with the focus, Tab walking its button and its "Try again" links. Fleet's lightning has no action id |
| `weep/show-workspace-menu` | action | The workspace menu under the toolbar's workspace name, by keys (its rows are Fleet's ids). Fleet's name button has no action id |
| `weep/next-tool-tab` | action | The next tool tab, around the ends, in the panel holding the focus. Fleet's `next-tab` and `prev-tab` are the editor's tabs; the keyboard probe found no chord that walks a panel's tab row |
| `weep/prev-tool-tab` | action | The tool tab before, likewise |
| `weep/close-tool-tab` | action | Closes the active tool tab of the panel holding the focus. Fleet's `close-tab` closes an editor tab (WEEP's closes a focused terminal's too) |
| `weep/install-desktop-entry` | action | Linux only ("Install Desktop Entry"): writes `applications/weep.desktop` (Exec= the running binary) and the logo into hicolor (16, 22 and 24 px the small SVG, `scalable` the full one, the 256 px PNG) under `$XDG_DATA_HOME`, the files `tools/linux/install-desktop.sh` writes, then refreshes KDE's sycoca; a notification says what and where (`desktop_entry.rs`). On Wayland the window's icon comes from the entry named after the app id `weep`. Fleet has no action for it. At start, when no data folder holds `weep.desktop`, a notification offers it once on the machine (a marker in WEEP's config folder), never under `WEEP_CONFIG_DIR` (the probes) |
| `weep/uninstall-desktop-entry` | action | Linux only ("Uninstall Desktop Entry"): removes exactly those six files, no folder, as `install-desktop.sh --uninstall` does |
| `weep/move-tab-into-new-window` | action, no chord | "Move into New Window": every file tab of the active split opens in a window of its own on the same workspace, in their order with the active one active, each caret and unsaved text with them, and they leave this window (the split's Settings or tool tabs stay; a window whose last tab left closes), as a tab dragged out of the window does; its corner at the pointer. A row of the editor tab row's menu (a right click past the last tab, WEEP's own at the owner's ask, VS Code's rows, which act on the whole editor group). Fleet has a tab torn off by the mouse only, with no action id |
| `weep/copy-tab-into-new-window` | action, no chord | "Copy into New Window": the same, the tabs staying here too; the new window reads the files from disk and follows this window's saves (unsaved text stays here) |

## Vim mode

Fleet's `vimEmulationEnabled` turns the mode on (its Settings row, "Enable Vim emulation",
General). Fleet's plugin reaches only the editor; these take it further, and are read only
while `vimEmulationEnabled` is on (`crates/weep-settings/src/vim.rs`). Fleet has no action ids
for vim, and WEEP adds none: the keys go to the engine (`weep-vim`) before the keymap.

| Id | Kind | Does |
|---|---|---|
| `weep.vim.lists` | setting, bool, default `true` | j and k, gg and G, Ctrl+D and Ctrl+U (half a page) and `/` (the type-to-search, where a list has one) in every list (`list.rs`) and the Files tree, where Fleet's j and k open the tree's speed search; Ctrl+W then h/j/k/l/w in a panel moves to the editor or the panel on that side. Fleet's plugin leaves lists alone |
| `weep.vim.fields` | setting, bool, default `true` | Escape in a single-line field (the find bar, Goto, the prompts) goes to vim's normal mode, a second Escape does what one did before; normal mode takes h l w b e 0 $ x, i a A I, dw cw dd cc D C and u (`crate::vim::FieldVim`). Fleet's plugin has no fields |
| `weep.vim.ctrlKeys` | setting, string, default absent | The Ctrl chords vim mode takes from the keymap, as their keys (`"dufbeyorawx["`); absent, the ones Fleet's plugin takes (Ctrl+D U F B E Y O R A X W and Ctrl+[, `weep_vim::FLEET_CTRL_CHORDS`). Adding `v` gives Ctrl+V to visual block mode instead of Fleet's paste. Fleet's plugin has no such choice |

## Rust (M9), and what M10 added

| Id | Kind | Does |
|---|---|---|
| `weep/tests/jump-to-tool` | action | Shows the Tests tool. Fleet has no tests tool. M12: answers (Goto's Actions, the keymap) only where the workspace holds a file of a language with a test runner |
| `weep/tests/rerun-failed` | action | Runs the last run's failed tests again. Fleet's `run/rerun*` ids rerun a whole configuration. M12: gated as the one above |
| `weep/call-hierarchy` | action | The callers and callees of the function at the caret, in the Hierarchy tool. Fleet has none |
| `weep/call-hierarchy/jump-to-tool` | action | Shows the Hierarchy tool (M12: it holds the type hierarchy too; the id is M9's) |
| `weep/type-hierarchy` | action | M12: the subtypes and supertypes of the type at the caret, in the Hierarchy tool, from any server with a type hierarchy. Fleet has none |
| `weep/expand-macro` | action | The expansion of the macro call at the caret, in a popup. Fleet has none |
| `weep/linter/run` | action | Runs the linter (rust-analyzer's check) now |
| `weep/linter/cancel` | action | Stops the check that is running |
| `weep/linter/use-check` | action | Sets Fleet's `rust-analyzer.check.command` to `check` |
| `weep/linter/use-clippy` | action | Sets Fleet's `rust-analyzer.check.command` to `clippy` |
| `weep/debug/memory/jump-to-tool` | action | Shows the Memory tool. Fleet's debugger has no memory view |
| `weep/debug/disassembly/jump-to-tool` | action | Shows the Disassembly tool |
| `weep/debug/parallel-stacks/jump-to-tool` | action | Shows the Parallel Stacks tool |
| `weep/debug/add-data-breakpoint` | action | A data breakpoint on the variable selected in the Debug tool |
| `weep/debug/show-in-memory` | action | The Memory tool at the selected variable's address |
| `weep/build/jump-to-tool` | action | Shows the build tool's tool (M9's Cargo tool). Fleet has none. Titled in Goto by the build tools present ("Jump to Cargo Tool", "Jump to npm Tool"). `weep/cargo/jump-to-tool` until 2026-12-09, now its alias |
| `weep/build/refresh` | action | Reads the workspace's packages again (`cargo metadata`, a `package.json`), titled as the one above ("Refresh npm Projects"). `weep/cargo/refresh` until 2026-12-09, now its alias |
| `weep/cargo/jump-to-tool`, `weep/cargo/refresh` | actions, aliases (2026-12-09) | The old ids of the two above: a keymap naming them binds the same action, its chord shown beside the new id; Goto, menus and WEEP's own keymaps name only the new ids |
| `weep/coverage/jump-to-tool` | action | Shows the Coverage tool. Fleet has no coverage |
| `weep/coverage/run` | action | Runs the tests under coverage |
| `weep/coverage/clear` | action | Forgets the last coverage run, the gutter's stripes with it |
| `weep/run/apply-fix` | action | Applies the compiler's suggested fix for the message selected in a run tool's output |
| `weep.cargo.registryLookups` | setting, bool, default `false` | Lets WEEP ask crates.io for crate names and versions (decision 4). Read from the user's own settings. Its Settings row shows only where cargo's build tool is present (the web pack's review, A13) |
| `weep.editor.showInlineProblems` | setting, bool, default `true` | A problem's message at its line's end and the labels on its related spans |
| `weep.editor.showGutterMarks` | setting, bool, default `true` | The gutter's marks on implemented, implementing and recursive items |
| `weep.coverage.showInGutter` | setting, bool, default `true` | The last coverage run's stripes in the gutter |
| `weep.tests.runner` | setting, a string, default `"cargo"` | What runs a test configuration for the Tests tool. M12: each test runner names the values it takes and passes over the others'; libtest's are `"cargo"` and `"nextest"` |
| `weep.debugger.skipStdlibInStepping` | setting, bool, default `false` | A step into std, core or alloc carries on out of it. Fleet has no step filter |
| `weep.debugger.skipDependenciesInStepping` | setting, bool, default `false` | The same for the crates `Cargo.lock` takes from a registry or git. The web pack: also `**/node_modules/**` in js-debug's `skipFiles` |
| `weep/insert-live-template` | action, no chord (M10) | A list of the file's snippets in the Goto frame, filtered as you type; Enter inserts one at every caret with a session. The IDEs' Insert Live Template; Fleet has no snippet list (its `insert-snippet` expands the prefix at the caret) |
| `weep/goto/git` | action, no chord (M12) | Goto's titled list "Branches and Commits": the local and remote branches, then the newest commits of HEAD (5000 read), a branch by name, a commit by a hash prefix; Enter shows the branch's log or the commit in the History tool (never a checkout). Only in a git repository. Fleet's Goto has no Git rows; the IDEs' Search Everywhere does |
| `snippets/` in WEEP's config folder | file location (M10) | The user's snippets in Fleet's `snippets.json` format: `<language>.json`, and `*.code-snippets` files with a `scope`. Fleet has no user snippet file at all (the forms probe, `docs/fleet-probe.md` "Snippets") |

Fleet's own ids M9 uses: the action `run/test/show-comparison-failure` (the assert diff), the
settings `rust-analyzer.check.command` and `rust-analyzer.cargo.features`. `select-toolchain`
and the `toolchains` key are Fleet's too; M10 built them for Rust (`weep-toolchain`,
`docs/fleet-probe.md`, "M10: toolchains"), with no chord, as in Fleet's keymaps.

M9's `weep/go-to-implementations` is gone (M12): Fleet has the id, `go-to-sub`
(`actions.txt`; Cmd+Alt+B, Alt+Shift+B in its keymap), and `go-to-super` for the other
direction (in six of its preset keymaps, with no chord in its own), and WEEP now binds both.

M12 made the build tool's tool, Coverage, manifest help and the checker's status item common
and added no id. The ids that named cargo for something common were renamed on 2026-12-09 (the
owner's decision: neutral ids, the old ones kept as aliases): `weep/cargo/jump-to-tool` and
`weep/cargo/refresh` are `weep/build/jump-to-tool` and `weep/build/refresh` (the old ids an
alias in `keymap.rs`'s action table, as Fleet's own synonyms are), and `layout.json`'s
`cargoFeatures` is `buildChoices` (the build tool's choices; an entry with the old name is read
and written back under the new). Kept, as Cargo's own: `weep.cargo.registryLookups`, which lets
WEEP ask crates.io and nothing else, beside npm's `weep.npm.registryLookups` (each manifest help
names its own key, `weep_crates::Help::lookups_key`, so a neutral key would have to mean every
registry at once and the user would lose the choice per registry); `weep.tests.runner`'s value
`"cargo"` (libtest's own); the icon `weep/cargo` (Cargo's). Still naming a Rust command for
something common, and not containing `cargo`: `weep/linter/use-check` and
`weep/linter/use-clippy` (the commands of rust-analyzer's check; a checker lists the actions
that choose its commands). `weep/build/*` and `weep/coverage/*` answer, in Goto and from the
keymap, only where a language present has a build tool (for coverage, one that measures it),
`weep/linter/*` only where one has a checker; an alias answers where its new id does.

The seven tool names (Tests, Hierarchy, which was Call Hierarchy until M12, Cargo, Coverage, Memory, Disassembly, Parallel
Stacks) are WEEP's own as well; a tool has no id beyond its jump-to-tool action.

## The language seam (M11) and the web languages' servers

Fleet has `nodejs.eslint` and `nodejs.typescript` (the paths of the two packages) and no key
for a server's own settings, so each server's settings live under a prefix of WEEP's own, the
one its row in the language table names (`crates/weep-lang/src/table.rs`). The keys below a
prefix are the server's, passed through as they are.

| Id | Kind | Does |
|---|---|---|
| `weep.vtsls.*` | settings, a prefix | The TypeScript server's own section (`vtsls`), when the server is vtsls: `weep.vtsls.autoUseWorkspaceTsdk` reaches it as `vtsls.autoUseWorkspaceTsdk`. Since step 7's review `weep.vtsls.tsserver.globalPlugins` and `weep.vtsls.typescript.globalTsdk` are read from the user's own settings only (`USER_ONLY`): a workspace's `.fleet/settings.json` cannot choose the modules tsserver loads. The plugins WEEP gives vtsls for a framework go after the user's own `globalPlugins`; a plugin the user lists by name keeps the user's entry |
| `weep.typescript.*` | settings, a prefix | The `typescript` section a TypeScript server asks for (VS Code's keys: `weep.typescript.inlayHints.parameterNames.enabled`). Since step 7's review `weep.typescript.tsdk`, `weep.typescript.npm`, `weep.typescript.tsserver.nodePath` and `weep.typescript.tsserver.pluginPaths` are read from the user's own settings only (`USER_ONLY`): each chooses a module or a program tsserver loads or runs |
| `weep.typescript.disableAutomaticTypeAcquisition` | setting, bool, default `true` | Under that prefix, and the one key WEEP sets itself: a TypeScript server left alone fetches `@types` packages through npm for what a file imports. WEEP downloads nothing unasked, so it is off; `false` lets the server do it (VS Code's key and default are the other way round). Since the web pack's review (A10) read from the user's own settings only: a workspace's `.fleet/settings.json` cannot turn type acquisition on (`weep_lsp::servers::USER_ONLY`) |
| `weep.javascript.*` | settings, a prefix | The same server's `javascript` section |
| `weep.eslint.*` | settings, a prefix | ESLint's server's settings over WEEP's defaults for them (the VS Code extension's keys without their `eslint.`: `weep.eslint.run`, `weep.eslint.nodePath`, `weep.eslint.workingDirectory`) |
| `servers/` in WEEP's config folder | file location | Where a language server is installed on the user's click (rule 4 of admission), a folder per server: `servers/eslint/node_modules/...`. Read for a server before `PATH`, after the project's own `node_modules/.bin`; nothing there is updated by WEEP. The web pack: rows that install the same packages share the first such row's folder (`Server::install_folder`), so ESLint, HTML, CSS and JSON all live in `servers/eslint/` (`vscode-langservers-extracted`) |

## The web pack (`docs/web.md`)

Fleet has the run.json types and their fields (`npm`, `node`, `nodeAttach`, `browser`,
`vitest`, `jest`, `mocha`, in its `documentation.yaml`), the "On reformat" keys
(`editor.formatOnSave`, `prettier.mode`, `prettier.applicableFilesGlob`,
`prettier.specificBinary`, `nodejs.editor.formatOnSave.eslint.mode` and `.glob`,
`nodejs.editor.formatOnSave.stylelint.mode` and `.glob`), `nodejs.interpreters` and
`toolchains`, so those are Fleet's and WEEP reads them verbatim; the values of the three
`mode` keys (`"Auto"`, `"Disabled"`, `"Enabled"`) are an estimate (`docs/fleet-probe.md`, "The
web pack"). Fleet has no key for the HTML, CSS or JSON servers' settings, schemas, the npm
registry, a debug server or the test reporters: those below are WEEP's own. No action id was
added: Fleet's `reformat-code`, `comment-line`, `comment-block`, `go-to-declaration`,
`run/test/show-comparison-failure` and `debug/*` carry the pack, and `weep/build/*` (then `weep/cargo/*`),
`weep/tests/*` and `weep/coverage/*` (M9) now answer where a web language or a `package.json`
is present.

| Id | Kind | Does |
|---|---|---|
| `weep.html.*` | settings, a prefix | The HTML server's `html` section (VS Code's keys: `weep.html.format.wrapLineLength`). The HTML server also asks for `css` and `javascript`, answered from `weep.css.*` and M11's `weep.javascript.*` |
| `weep.css.*`, `weep.scss.*`, `weep.less.*` | settings, prefixes | The CSS server's three sections, one a dialect (`weep.css.lint.unknownProperties`) |
| `weep.json.*` | settings, a prefix | The JSON server's `json` section over WEEP's defaults (`validate.enable` and `format.enable` true, `schemaDownload.enable` false, the three schema associations below), pushed to the server at its start and at every change |
| `weep.json.schemas` | setting, a list of `{"fileMatch": [...], "url": ...}` | VS Code's `json.schemas`. Replaces WEEP's default associations (`package.json`, `tsconfig.json` and `tsconfig.*.json`, `jsconfig.json` and `jsconfig.*.json` with SchemaStore's addresses, answered with the empty schema while downloads are off). An entry with an `http:` or `https:` address is taken from the user's own settings only; a workspace's other entries are kept beside them (`weep_lsp::servers::USER_ONLY`) |
| `weep.json.schemaDownload.enable` | setting, bool, default `false` | Whether WEEP fetches a schema's `http:` or `https:` address the JSON server asks for (one GET, kept in `schemas/`). VS Code's key name under WEEP's prefix. Read from the user's own settings only: a workspace cannot turn it on |
| `weep.npm.registryLookups` | setting, bool, default `false` | Lets WEEP ask the public npm registry for package documents and name searches in `package.json` (the owner's decision 6, as `weep.cargo.registryLookups`). Read from the user's own settings. Its Settings row ("Look up packages on the npm registry", beside cargo's) shows only where npm's build tool is present |
| `weep.port`, `weep.host` | run.json fields of `nodeAttach` and `browser` rows | Attach to an inspector port (`node --inspect`), or to a browser started with `--remote-debugging-port`, instead of a process id or a launch; host `127.0.0.1` unless said. Fleet's `nodeAttach` has `pid` and `kind` alone |
| `weep.webRoot` | run.json field of `browser` rows | The folder the page's files are served from, for source maps; the row's folder unless said |
| `browserKind: "edge"` | a value of Fleet's field | Edge through js-debug's `pwa-msedge`. Fleet's documentation says only `chrome` is supported |
| `packageManagerKind: "bun"` | a value of Fleet's field | Bun as an `npm` row's package manager. Fleet documents `npm`, `yarn` and `pnpm` |
| `adapters/` in WEEP's config folder | file location | Debug adapters installed on the user's click: `adapters/js-debug/1.117.0/` (the pinned release, unpacked whole). Never updated |
| `schemas/` in WEEP's config folder | file location | JSON schemas fetched with `weep.json.schemaDownload.enable`, a file per address (`<address made a name>-<hash>.json`); they answer later requests also with the key off again |
| `browser-profiles/<kind>` in WEEP's config folder | file location | The browser profile a debugged page runs in (`chrome`, `edge`), kept between sessions; never the user's own profile |
| `servers/missing-said` in WEEP's config folder | file | The package folders whose missing optional server (HTML, CSS, JSON) was said once on this machine |
| `test-reporters/` in WEEP's cache folder | file location | The four test reporters (`weep-vitest-reporter.mjs`, `weep-jest-reporter.cjs`, `weep-mocha-reporter.cjs`, `weep-node-reporter.mjs`), written from the binary at a runner's first run; the runners' own report files of a fallback run, removed after it |
| `npm-registry/` in WEEP's cache folder | file location | Earlier registry answers, `npm-registry/packages/<name>.json`, keeping only tags, versions and deprecations (crates.io's is M9's `crates-io/`) |
| `##weep-test:` | a line's mark on a test run's standard output | Then a JSON object: a record of WEEP's test protocol (`crates/weep-run/src/testing/web/protocol.rs`). A line without it is the console's |
| `weep-manifest-help` | a problems source | The manifest help's findings in `package.json` and `Cargo.toml`, kept apart from a server's problems on the same file (the Problems tool names who reports a problem) |
| `WEEP_DAP_TCP` | environment variable | Makes a server adapter (js-debug) listen on a TCP port on 127.0.0.1 instead of a Unix socket: a way out, not a setting |
| `WEEP_TEST_NODE_MODULES` | environment variable, for tests | A `node_modules` holding `vitest`, `jest`, `mocha`, `@vitest/coverage-v8` and `c8`, linked into the fixtures of `weep-run`'s, `weep-npm`'s and `weep-dap`'s tests against the real runners; without it (or the next) they skip with a message |
| `WEEP_TEST_NPM_INSTALL` | environment variable, for tests | `1`: those tests `npm install` the runners into a temporary folder themselves. The only way a test fetches the runners (the review's A16), so `cargo test --workspace` and CI download nothing |
| `WEEP_NPM_ONLINE` | environment variable, for tests | Set: `weep-npm`'s tests against the real registry and each package manager's real lock file run |

### Step 7: the frameworks (`docs/web/frameworks.md`)

Fleet has `tailwindcss.languageServerPath` (its bundled Tailwind server's path), read verbatim
(from the user's own settings only, decision 6; the Tailwind lane's). Fleet has no key for Vue's,
Svelte's or Astro's servers, nor for Tailwind's settings: those below are WEEP's own. No action
id was added.

| Id | Kind | Does |
|---|---|---|
| `weep.vue.*` | settings, a prefix | Vue's server's `vue` section. The server also asks for `html`, `css`, `typescript`, `javascript` and `emmet`, answered from `weep.html.*`, `weep.css.*`, `weep.typescript.*` (type acquisition off), `weep.javascript.*` and `weep.emmet.*` |
| `weep.emmet.*` | settings, a prefix | The `emmet` section Vue's server asks for |
| `weep.svelte.*` | settings, a prefix | Svelte's server's `svelte` section (VS Code's keys: `weep.svelte.plugin.svelte.compilerWarnings`). The server never asks: its own section and `typescript`, `javascript`, `css`, `scss`, `less`, `html`, `emmet` and `prettier` (from `weep.typescript.*`, type acquisition off, `weep.javascript.*`, `weep.css.*`, `weep.scss.*`, `weep.less.*`, `weep.html.*`, `weep.emmet.*`, `weep.prettier.*`) are sent at its start as `initializationOptions.configuration` and pushed whole at every change. The server lays what it is sent over what it had, so a key removed takes effect at its next start (but `compilerWarnings`, taken whole) |
| `weep.prettier.*` | settings, a prefix | The `prettier` section Svelte's server formats with where the project has no Prettier configuration (VS Code's Prettier keys: `weep.prettier.svelteSortOrder`, `weep.prettier.singleQuote`). Not Fleet's `prettier.mode`, `prettier.applicableFilesGlob` or `prettier.specificBinary`, which say when WEEP runs Prettier itself |
| `WEEP_TEST_SVELTE4` | environment variable, for tests | A `node_modules` holding `svelte@4`, linked into the Svelte 4 project of `weep-lsp`'s `frameworks::svelte` tests; without it that test skips |
| `weep.astro.*` | settings, a prefix | Astro's server's `astro` section |
| `weep.tailwindCSS.*` | settings, a prefix | Tailwind's server's `tailwindCSS` section (VS Code's keys: `weep.tailwindCSS.classAttributes`, `weep.tailwindCSS.lint.cssConflict`; the server's own defaults under them). Its `editor` section is Fleet's own `editor.*` keys (`editor.tabSize`), no key of WEEP's |
| `weep.http.*` | settings, a prefix | The `http` section Vue's and Astro's servers read a component's `http:`/`https:` files through: `weep.http.proxy` defaults to a proxy no one listens on (`http://127.0.0.1:9`), dropped when the user's own `weep.json.schemaDownload.enable` is on. `weep.http.proxy` is taken from the user's own settings only (`USER_ONLY`). The same proxy is set as the server process's `HTTP_PROXY`, `HTTPS_PROXY`, `http_proxy` and `https_proxy` (and `NO_PROXY` removed), which request-light reads until the section is asked for (step 7's review); with downloads on and no proxy of the user's the environment is left as it is |
| `WEEP_TEST_NODE_MODULES` | environment variable, for tests (the web pack's) | Also: a `node_modules` holding a framework's server (`@vue/language-server`, `svelte-language-server`, `@astrojs/language-server`, `@tailwindcss/language-server`, each with `typescript@6`) for `weep-lsp`'s `frameworks::*` tests; without it they look on `PATH`, else skip |
| `WEEP_TEST_VUE2_NODE_MODULES` | environment variable, for tests | A `node_modules` holding `vue@2.7`, for `weep-lsp`'s `frameworks::vue` Vue 2 test (the v3 servers on an Options API component); without it that test skips |
| `weep.fragment` | a tree-sitter injection property, `(#set! weep.fragment)` | WEEP's own, in `weep-syntax`'s injection queries (`layers.rs`): the layer is a piece of an expression in the host's markup (Vue's directive values, Svelte's and Astro's `{…}`), its syntax errors no problems and its comment marks the host's. Not a setting or an action; listed as a `weep.` name of WEEP's own |

## Databases (the pack so far)

Fleet 1.48 has no data source, connection or SQL execution id, key or file
(`docs/roadmap.md`, the databases pack), so all of it is WEEP's own. The keys inside the
files are listed where they are read, `crates/weep-db/src/connections.rs`; a driver's name is
DataGrip's driver id (`sqlite`, `postgresql`, `duckdb`), so its data sources can be imported
by name.

| Id | Kind | Does |
|---|---|---|
| `.fleet/weep.connections.json` | file location | A workspace's database connections, meant for version control: name, driver, the file or the host, options. Never a password. Named with `weep.` because Fleet has no such file beside its `run.json` |
| `.fleet/weep.connections.local.json` | file location | The user's own part of each of those: the user name, how the password is kept, the schemas chosen, what the server said it is. Not meant for version control |
| `connections.json`, `connections.local.json` in WEEP's config folder | file location | The same pair for connections of no workspace |
| `weep://connection/<id>` | the keyring's name for a password | Where a connection's password is kept in the system's keyring, by the connection's id; the entry's user name is the account it is for, `user@host:port`, and it counts for that account alone |
| `db-cache/` in WEEP's config folder | file location | What each connection's database holds, as last read from its catalog: `db-cache/<the workspace's path, flattened>/<the connection's id or name>.json`. Shown before a connect and written after each read; never in the workspace, and deleting it loses nothing |

### The Database tool, the console, the grid and a CSV file as a table (steps 4 to 6)

The tool and every `weep/database/` action show only once the workspace has a `.sql` file, a
database file (`.sqlite`, `.sqlite3`, `.db`, `.duckdb`) or its own connections file; a
connection in WEEP's config folder alone does not make them show. No chord unless one is named.

| Id | Kind | Does |
|---|---|---|
| `weep/database/jump-to-tool` | action | Opens the Database tool (the right panel): connections, schemas, tables and their parts |
| `weep/database/connect` | action | Connects the tool's selected connection (the only one when nothing is selected), reads its catalog |
| `weep/database/disconnect` | action | Closes it |
| `weep/database/refresh` | action | Reads the connection's catalog again, or the selected schema alone |
| `weep/database/cancel` | action | Cancels what the active SQL file's connection is running; else the statement or the read of the tool's selected connection |
| `weep/database/test-connection` | action | Connects on the side and says in a notification what answered, and how fast |
| `weep/database/copy-name` | action | Copies the selected object's name |
| `weep/database/copy-qualified-name` | action | Copies the selected object's name as a statement writes it: quoted, after its schema (and DuckDB's database), a column after its table |
| `weep/database/open-connections` | action | Opens `.fleet/weep.connections.json` in the editor; where the workspace has none it writes one first, a row per database file found (eight at most), or one in-memory SQLite row |
| `weep/database/run` | action, `ctrl-return` (`cmd-return`) in a SQL file's editor | Runs the statement at the caret, or the selection's statements in order up to the first error, on the file's connection. Outside a SQL file the chord stays Fleet's `editor/insert-new-line-below` |
| `weep/database/run-file` | action | Runs every statement of the SQL file, up to the first error |
| `weep/database/attach` | action | Chooses the connection the active SQL file runs on (the status bar item's list) |
| `weep/database/commit`, `weep/database/rollback` | actions | End the connection's open transaction |
| `weep/database/toggle-transaction-mode` | action | Manual transactions on or off for the connection, until WEEP quits (the file's `transactions` is the start) |
| `weep/database/output/jump-to-tool` | action | Opens the Query Output tool (the bottom panel): the log and the result tabs. Offered from the first run on |
| `sqlConnections` in `layout.json` | key | The connection each SQL file runs on, by the file's path in the workspace: `{ "scope": "workspace" or "user", "key": ... }` |
| `weep/grid/copy` | action, `secondary-c` in a grid | Copies the selection: one cell as it is, several as tab-separated rows |
| `weep/grid/select-all`, `weep/grid/select-row`, `weep/grid/select-column` | actions, `secondary-a`, `shift-space`, `ctrl-space` in a grid | Select all, the current row, the current column |
| `weep/grid/sort` | action | Sorts the loaded page by the current column: ascending, descending, off |
| `weep/grid/export-csv` | action | Writes the selection, or the loaded page, as CSV (RFC 4180) to a file named in a prompt; never over an existing file |
| `weep/grid/next-page`, `weep/grid/previous-page`, `weep/grid/first-page`, `weep/grid/last-page` | actions, `alt-pagedown`, `alt-pageup`, `alt-home`, `alt-end` in a grid | The pages of 500 rows |
| `weep/grid/edit-cell` | action, `enter`, `f2` in a grid | Edits the current cell in place (a double click and typing on a cell do too); Enter or Tab keep the value, Escape drops it |
| `weep/grid/set-null`, `weep/grid/set-default` | actions, `secondary-alt-n`, `secondary-alt-d` in a grid | Sets the selection's editable cells to `NULL`, or to their column's default |
| `weep/grid/add-row`, `weep/grid/delete-rows` | actions, `alt-insert`, `secondary-delete` (and `secondary-backspace`) in a grid | Adds a row after the others; marks the selection's rows to be deleted (an added row goes at once) |
| `weep/grid/revert`, `weep/grid/revert-all` | actions, `secondary-alt-z` for the first in a grid | Takes back the selection's pending changes, or all of them |
| `weep/grid/submit` | action, `secondary-enter` in a grid | Runs the pending changes as statements in one transaction: committed with `transactions: auto`, left open with `manual`; any failure takes all back and the changes stay pending |
| `weep/grid/preview` | action | Shows, under the grid, the statements the pending changes become, as they will run |
| `weep/csv/toggle-table` | action | Shows a `.csv`, `.tsv` or `.tab` file as a table in the text's place, and the text again |
| `weep/csv/toggle-header` | action | Whether the file's first record is its header (guessed at first) |


## The common tools (M12)

Built once, with no language's name in them (`docs/roadmap.md`, M12). `weep/goto/git`,
`weep/type-hierarchy` and Fleet's `go-to-sub` and `go-to-super` are in the tables above, beside
the ids they stand next to.

### Symbols (Fleet's tool: `jump-to-symbols-tree-tool`, `new-symbols-tree-tool`)

| Id | Kind | Does |
|---|---|---|
| `weep/symbols-tree/sort-alphabetically` | action | Shows the Symbols tool's siblings by name, or back in source order (off at first, as the IDEs' Structure "Sort Alphabetically"). Fleet's tool has no sorting |
| `weep/symbols-tree/follow-caret` | action | Whether the Symbols tool selects the node under the caret as it moves (on at first, as Fleet's tool does; the IDEs' "Always Select Opened Element", off there) |

### Problems

| Id | Kind | Does |
|---|---|---|
| `weep/problems/jump-to-tool` | action | Shows the Problems tool (the bottom panel): every problem the running servers, the open files' checks and the last build report in the workspace, by file. Fleet has the per-file problems widget alone (`editor/go-to-next-problem`, `editor/close-problems-view`) and no id for a workspace list |


### TODO

Fleet 1.48 has no TODO tool, action or setting (`tools/fleet-probe/out/`: none of
`actions.txt`, `settings.txt`, `documentation.yaml.md` names one; its theme has the
`comment.todo` text attribute, which WEEP paints), so these are WEEP's own.

| Id | Kind | Does |
|---|---|---|
| `weep/todo/jump-to-tool` | action, no chord | Shows the TODO tool (the bottom panel): every TODO and FIXME in the comments of the workspace's files |
| `weep/todo/refresh` | action, no chord | Shows it and scans the workspace again (its refresh button) |
| `weep.todo.patterns` | setting, a list of regexes, default `["\\btodo\\b.*", "\\bfixme\\b.*"]` (both IDEs' defaults) | What the TODO tool lists and the editor paints with `comment.todo`; each matched without regard to case unless it says `(?-i)`, within comments only. An empty list finds nothing. The IDEs keep theirs in a settings page (Editor > TODO); Fleet has no key |


### Recent locations

Fleet 1.48 has no recent-locations list, id or key (its inventory has `goto/recent-file` and
`back`/`forward` only), so these are WEEP's own. No language, no server.

| Id | Kind | Does |
|---|---|---|
| `weep/recent-locations` | action, no chord in Fleet's keymap; `ctrl-shift-e` (`cmd-shift-e`) in the `intellij` preset (`intellij-weep.json`), where that preset moves Fleet's `editor/go-to-previous-problem` to `shift-f2` | The places the caret has recently been, newest first, as a titled list in the Goto frame: each a row (the file, its folder, the enclosing symbol, how long ago) over its five lines of code, the preview under the list. With the list open, the action again switches between all places and the changed ones. The IDEs' Recent Locations |
| `weep/recent-changed-locations` | action, no chord | The same list showing only the places where the text was changed (the IDEs' "edited only") |
| `recentLocations` in `layout.json` | key | The workspace's places, newest first: `{ "path": relative to the root, "line": 0-based, "changed": bool, "at": seconds since the epoch }`, at most 25, written with the layout |


### Bookmarks

Fleet 1.48 has no bookmarks (no action id, key or icon in its inventory), so these are
WEEP's own. No chord in Fleet's keymap (its F11 and Shift+F11 step into and out); the
`intellij` preset gives IntelliJ's defaults where Fleet's `intellij.json` leaves them free
(`intellij-weep.json`, "Chords" at the top; that preset moves step into and out to F7 and
Shift+F8, so F11 and Shift+F11 are the bookmarks' alone).

| Id | Kind | Does |
|---|---|---|
| `weep/toggle-bookmark` | action, `f11` (macOS `f3`) in the `intellij` preset | Adds a bookmark on each caret's line, or removes the one there |
| `weep/next-bookmark`, `weep/previous-bookmark` | actions, no chord (as in IntelliJ) | The next or previous bookmark from the caret, in line order within the file, wrapping (both IDEs, the live pass) |
| `weep/bookmarks/jump-to-tool` | action, `shift-f11` (macOS `cmd-f3`) in the `intellij` preset | Shows the Bookmarks tool (the left panel) |
| `bookmarks` in `layout.json` | key | A workspace's bookmarks: `{ "path": relative, "line": 0-based, "description"?: text }` |

### The code author

| Id | Kind | Does |
|---|---|---|
| `weep.editor.showCodeAuthor` | setting, bool, default `false` | The author of most of a declaration's lines, from git's blame, as a code vision entry over it (`Ada Quill +1`; `code_author.rs`). Fleet 1.48 has only `editor.showCodeVision` and names no author in its rows, so the key is WEEP's own and off by default; it shows only while `editor.showCodeVision` is on too. A click on the entry is Fleet's `git/toggle-blame` |

### The frame rate counter

Fleet 1.48 has no frame rate or performance overlay: no action id or settings key for one
in its inventory (`actions.txt` has only `debug/drop-frame` for "frame", `settings.txt`
nothing for "fps", "frame" or "perf"), so these are WEEP's own. No language, no server.

| Id | Kind | Does |
|---|---|---|
| `weep.showFrameRate` | setting, bool, default `true` (while WEEP is in alpha: the owner, 2026-12-08; it was `false`) | A counter in the window's corner (`frame_meter.rs`; over the status bar's right end, in the `tui` skin two rows of cells there): a graph over `fps  60  frame    4.2 ms  max    9.8 ms`. It counts the frames the window painted, and while it shows asks for the next frame in every frame (gpui paints only when something changed, and a still window read its caret's 2 fps), so the whole window is drawn again at the display's rate and `fps`, the frames finished in the second before the one showing it, is the display's rate when WEEP keeps up, still or busy; that costs a core's work while it is on. `frame` is the last frame's time, from the start of the window's render until gpui has presented it; `max` the longest such time in the second that ended with the last frame. The graph is `fps` taken four times a second over the last half minute, the newest at the right (in the `tui` skin a block character a sample, as many as fit): each bar as tall as its share of the best rate seen in the window, which stands for the display's, and green from 90 % of it (`gitAdded`'s text colour), yellow from 50 % (`problem.warning`), red under that (`problem.error`); the `fps` number has the newest bar's colour. A time with no frame at all (a stall, but a hidden window too) is filled with the rate read after it, so it shows as a red dip. Work before a frame starts (an event handler on the main thread) is in no frame's time and shows as a low `fps` beside short frames. Off, it costs one settings lookup a frame. On the Settings page's General group ("Show the frame rate"). The probe drivers start WEEP with it off |
| `weep.window.customTitleBar` | setting, bool, default `true` | Linux: WEEP asks the compositor for client-side decorations and, where it gets them, the toolbar is the window's caption (Fleet's three round buttons, the empty part moving the window, a resize band along the edges, a hairline round the window, on Wayland rounded corners; `window_frame.rs`, `toolbar::Caption`). Off, or where the compositor insists, the system's title bar. Read live: open windows change too. Nothing on Windows and macOS, whose captions are Fleet's |
| `weep/toggle-frame-rate` | action, no chord | "Toggle Frame Rate Counter" in Goto's Actions: flips the key in WEEP's settings file |

### Smooth scrolling

The switch and the multiplier are Fleet's keys (`smoothScrolling`, "Enables animated transition
of scroll on mouse wheel events", and `scrollSensitivity`, "A multiplier to be used on the deltaX
and deltaY of mouse wheel scroll events": both in Fleet's `documentation.yaml`), so they are not
listed here. Fleet has no key for the animation's time, so that one is WEEP's own. No language,
no IDE probe.

| Id | Kind | Does |
|---|---|---|
| `weep.smoothScrolling.duration` | setting, number, default `150` | The milliseconds in which a wheel notch's glide covers 99 % of its way under `smoothScrolling` (`smooth_scroll.rs`: a critically damped spring, so notches turned quickly run into one motion; kept within 20 to 1000). Read at every notch and frame, so a change in the settings file holds at once. On the Settings page's Application, Appearance group ("Smooth scrolling time, ms", under "Smooth scrolling") |

### Zoom by the wheel

Fleet 1.48 zooms only the whole window, by `zoomLevel` and its `zoom-in`, `zoom-out` and
`reset-zoom` actions, with no wheel for them and no zoom of one split or terminal (nothing in
`actions.txt` or `documentation.yaml` for either), so these are WEEP's own. No language, no IDE
probe.

| Id | Kind | Does |
|---|---|---|
| `weep.mouseWheelZoom` | setting, bool, default `true` (the owner's ask, 2026-12-10) | Ctrl with the wheel (Cmd on macOS) over a split showing an editor zooms that split's editors' text (the font and its line; the gutter's icons, the tab row and the rest keep their size), over a terminal that terminal's text: 50 % to 800 % in steps of 10 %, a notch a step, a touchpad's scroll a step every 40 px. With Alt (Option) too it is `zoomLevel`, the whole window, from 70 % to 300 % (Fleet documents 2.0 as `zoomLevel`'s top; WEEP's reaches 3.0, for the keyboard's `zoom-*` and `--zoom` too, the owner's ask, 2026-12-10) and written to the settings file as the `zoom-*` actions write it. Over anything else Ctrl with the wheel scrolls as it would without. Each change shows the indicator in the window's centre for 1.5 s, longer while the pointer is on it: what changed ("Editor", "Terminal", "Window"), its percentage between minus and plus, and "Reset all", which puts the window's zoom and every split's and terminal's in every window back to 100 % (`zoom.rs`). A new split starts at the zoom of the one it splits. None in the tui skin. On the Settings page's Application, Appearance group ("Zoom with Ctrl+mouse wheel") |
| `editorZoom` in `layout.json` | key | The zoom of the text of the split that was active, left out at 100 %: splits are not kept, so the split a workspace opens with takes it. A terminal's zoom is not kept |

### The spellchecker and autocorrect

Fleet 1.48's spellchecker is its bundled Spellchecker plugin, on Fleet's own keys
(`spellchecker.daemon.enable`, off by default; `spellchecker.dictionaries.hunspell`) and with no
action id (Actions finds nothing for "spell", "dictionary" or "typo"; `docs/fleet-probe.md`, "The
spellchecker"). Fleet has no autocorrect, so its two keys are WEEP's own, at the owner's ask
(Windows Notepad's autocorrect). No language, no IDE probe.

| Id | Kind | Does |
|---|---|---|
| `weep.autocorrect.enabled` | setting, bool, default `true` | While the spellchecker is on (`spellchecker.daemon.enable`), in a plain text or Markdown file (in Markdown only in its text) with one caret, a word of the list typed and ended by a space or closing punctuation (`. , ; : ! ? ) ] } "`) is replaced by its correction, keeping its case (`teh` → `the`, `Teh` → `The`, `TEH` → `THE`; a lone `i` → `I`). The replacement is an undo step of its own after the typing's. A word in the project dictionary is never corrected, nor one in a run with a URL or code character. The list is WEEP's own, 150 common misspellings, each outside the bundled dictionary and its correction inside it (tested, `weep_spell::autocorrect::BUILTIN`). On the Settings page's Editor, Spelling group |
| `weep.autocorrect.replacements` | setting, object, default `{}` | A person's own pairs, `{"teh": "the"}`, over WEEP's list; an empty value takes one of WEEP's pairs away. The Settings page links to it in the file |
| `.fleet/project-dictionary.txt` outside a workspace | file | Fleet's project dictionary is the workspace's; a file in no workspace adds its words to `project-dictionary.txt` in WEEP's config folder |
