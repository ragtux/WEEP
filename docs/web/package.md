# The web pack, lane `package`: `package.json`

Step 4 of the web pack (`docs/roadmap.md`, "The packs", entry 3): "`package.json`: scripts as
run icons, the Node runtime as the toolchain, version help on the pattern of `weep-crates`".
Built 2026-12-08 on Linux from the WebStorm probe's written reports (`02-run-tools.md` sections
2, 3 and 9, `live.md` sections 7 and 8, the synthesis's decisions); no IDE was started. Behaviour
is the probe's, the forms are the ones WEEP already has from Fleet, and every word below that
is not Fleet's is WEEP's own.

No new tool, popup or panel was built. Node.js is a second row in the toolchains' table, npm's
kind of project a second build tool behind the common tool, `package.json` a second manifest
behind the common help, and `npm` and `node` two more types of `.fleet/run.json` rows.

## Hand-over: where the lane stands

Branch `worktree-agent-a0ac380f1e52f9e35`. Everything below "What was built" is built,
committed and passes its tests; the app compiles without a warning and its 679 tests pass.

**Done:** the Node.js kind and npm's ranges (`weep-toolchain`), the `npm` and `node` rows and
the package manager (`weep-run`), `weep-npm` (project, registry, help), the two widened seams,
the table's rows, the app side (titles, run icons, `survey_at`/`complete_at`, the toolchain
selector's three kind fields, the Settings row, the icon).

**The look at a screen is done as far as "What was seen" says**, in both skins, with the
Rust-only trace. What a next hand would take up, in order: the items under "Not seen" there
(first the add row, "Edit in settings.json" and the "Update version" fix, which are clicks on
what already shows), then `tools/fleet-probe/quiet.py`, then "Left". The tui skin is
`"weep.skin": "tui"` in the scratch `settings.json`, with `XPROBE_KEEP_CONFIG=1` so `xprobe.py`
keeps the file.

**Commands.** Library tests (no network; real `node` and `npm` from `PATH`; each test sets its
own scratch `HOME`, `npm_config_cache` and XDG folders):

```sh
cargo test --offline -p weep-toolchain -p weep-run -p weep-npm -p weep-cargo -p weep-crates \
  -p weep-lang -p weep-settings
cargo test --workspace --exclude weep                 # everything but the app
nix-shell --run 'cargo check -p weep'                 # the app (gpui needs the repo's shell)
nix-shell --run 'cargo test -p weep'
# pnpm, yarn and bun (skipped when absent): run the built test binaries inside a shell that has them
nix-shell -p pnpm yarn bun --run 'target/debug/deps/weep_run-<hash> node::tests::the_other --nocapture'
# The real registry and every manager's real lock file, only when asked for:
nix-shell -p pnpm yarn bun --run \
  'WEEP_NPM_ONLINE=1 target/debug/deps/weep_npm-<hash> real --nocapture --test-threads=1'
```

The screen, headless (`docs/probe-plan.md`, "Linux, headless"). `xprobe.py` scratches WEEP's
config and the XDG folders but **not `HOME` and not npm's cache**, and a script run from WEEP
starts the real npm, so both are set by hand (`S` is a scratch folder):

```sh
nix-shell --run 'cargo build --release -p weep'
nix-shell --run "HOME=$S/home npm_config_cache=$S/npm-cache npm_config_update_notifier=false \
  python3 tools/fleet-probe/xprobe.py --scratch $S/x --display 141 open weep $S/fx/web"
# then one step at a time with the same variables: key ctrl+k | type x | move X Y | click left |
# wait MS | shot NAME, and `close` at the end. A click is `move X Y` then `click left`.
```

The fixtures were made by a throwaway script (a `package.json` with three scripts, two
dependencies installed at versions of which one is outside its range, a workspace member, a
lock file; and an npm cache folder in cacache's layout holding three packages' documents, so
the hints show with the network off). `weep-npm`'s tests build the same cache layout
(`registry::tests::write_npm_cache`).

## What was built, and where

### The Node.js runtime as a toolchain (`crates/weep-toolchain/src/node/`)

`node::KIND` is the second row of `weep_toolchain::kinds()`, beside Rust's.

- **Found from files** (`discover`): the versions in the folders of nvm, fnm, Volta, asdf, mise,
  n and nvm-windows, each version read from its folder's name, and the `node` on `PATH` (a
  nix profile's, a distribution's, a manager's shim), unless that one is a manager's own
  (nvm puts the version's `bin` itself on `PATH`). No process starts.
- **Detected**: the workspace's pin, from its folder up, the nearest first: `.nvmrc`,
  `.node-version`, `.tool-versions` (`nodejs <v>`), `.mise.toml` and `mise.toml` (`node =`
  under `[tools]`), `package.json`'s `volta.node`. A pin is a version whole or in part
  (`22`, `v22.3`), `node`/`stable`/`latest`, `system`, or an nvm alias read from nvm's own
  alias files. With no pin: the `node` on `PATH`, unless the workspace's own `package.json`
  names in `engines.node` a range it does not satisfy and an installed version does. With no
  `node` on `PATH`: what satisfies `engines.node`, nvm's or Volta's default, the highest
  installed. A pin or range nothing installed satisfies is `Discovery::missing`, shown as a
  "not installed" row with the managers' install lines; WEEP installs nothing.
- **Probed** (`probe`, the one place a process starts: `node --version`): for the toolchains
  whose folder does not say their version (`PATH`'s, an added folder's), run in the
  workspace's folder, with a 5 s timeout (estimate) after which the process is killed. A
  version manager's shim (Volta's, a link to `volta-shim` or in `$VOLTA_HOME/bin`; asdf's,
  mise's or nodenv's, in a `shims` folder) is **not run** (review A11): a shim whose pin names
  a Node.js not installed may download it (Volta does), and the probe runs unasked. Its version
  stays unknown; the managers' own folders are read for theirs. mise's switches for installing
  a missing tool (`MISE_AUTO_INSTALL`, `MISE_EXEC_AUTO_INSTALL`, `MISE_NOT_FOUND_AUTO_INSTALL`)
  are set off on the call as well; none of this was tried against a real shim (none is on this
  machine): the shim test writes shell scripts in those places. The pin is then matched again
  (a pin `PATH`'s own node satisfies is `PATH`'s).
- **What a choice changes**: bare `node`, `npm`, `npx`, `corepack` (and whatever else is in the
  toolchain's `bin`: a `pnpm` or `yarn` installed there) become the toolchain's, and its `bin`
  goes first on `PATH`, so a script's own `node` and an `npm` child's are the same one. The
  `PATH` toolchain changes no `PATH`. No variable is set.
- **`node::range`**: versions and ranges as npm reads them, written without a dependency: `^`,
  `~` (and `~>`), `x`/`*` and partial versions, the comparisons, hyphen ranges, `||`, spaces
  after operators, a leading `v` or `=`, and npm's pre-release rule. `engines.node` is matched
  with it, and `weep-npm` matches dependencies with the same code.

Three fields were added to `weep_toolchain::Kind`, read by the common selector
(`crates/weep/src/workspace/toolchains.rs`), which names no kind:

| Field | Rust | Node.js | What it does |
| --- | --- | --- | --- |
| `noun` | `Toolchain` | `Interpreter` | The tooltip and the add row: "Select Node.js Interpreter...", "Add Node.js Interpreter..." (Fleet's own words, `docs/fleet-probe.md`, "M10: toolchains") |
| `list_key` | none | `nodejs.interpreters` | Fleet's key. Each entry is a toolchain of the kind by its path, beside the ones found; the selector's "Edit in settings.json" opens the **user's** file at that key, as Fleet's link does for Node.js |
| `follows_pin` | `false` | `true` | A bare `node` reads no `.nvmrc` (rustup's `cargo` proxy does read `rust-toolchain.toml`), so where the user chose nothing the **detected** toolchain is applied, once a file of the kind is in the workspace |

**The function the other lanes are wired to:**

```rust
weep_toolchain::node::runtime(dir: &Path) -> Runtime   // { node: PathBuf, env, toolchain }
```

"The `node` program and the environment for processes started in this folder": the chosen (or
pinned) toolchain's `node` and its `PATH`, else the `node` on `PATH` and no variable, else the
bare name. `Runtime::command(args)` is a `std::process::Command` of it. `runtime_with` is the
same against given toolchains, for tests. Anything started as a bare `node`, `npm` or `npx`
through `weep_toolchain::command`/`resolve` (every `Run`, every language server, every job)
gets the same without asking.

The web servers' rows keep `toolchain: None`: that field says the toolchain may *carry the
program* (rustup's `rust-analyzer` component), and takes a lookup that passes over the
project's `node_modules/.bin` and WEEP's own folder. A server still **starts under** the
toolchain (`weep_lsp::Client::spawn` goes through `weep_toolchain::command`), so the `env node`
line of `vtsls` finds the chosen node first on `PATH`. The four web languages' rows name the
kind (`toolchain: Some("node")`).

### The package manager and the `npm` and `node` rows (`crates/weep-run/src/node.rs`)

- `package_manager(dir, top)`: `package.json`'s `packageManager` (Corepack's
  `name@version+hash`) or `devEngines.packageManager`, then the lock file present
  (`pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `bun.lockb`, `package-lock.json`,
  `npm-shrinkwrap.json`), from the package's folder up to the workspace's (a monorepo's lock
  is at its root); npm when nothing says otherwise. A declaration wins over a lock.
- **`npm` rows**, Fleet's fields: `command` (`run` when absent), `scripts`, `packageFile`,
  `commandArguments`, `packageManagerOptions`, `packageManagerExecutable`,
  `packageManagerKind`. The line is `<manager> <options> <command> <script> [--] <arguments>`,
  the `--` for npm alone. Several `scripts` run one after the other through the shell and
  stop at the first failure. The row runs in its `packageFile`'s folder unless it names a
  `workingDir`.
- **`node` rows**, Fleet's fields: `file`, `nodeOptions`, `appOptions`, `nodeExecutablePath`:
  `node <nodeOptions> <file> <appOptions>`.
- The program is a bare name unless the row gives a path, so `Run::spawn` starts it under the
  workspace's Node.js toolchain like every other run.
- `script_row(name, script, package_file, root)`: the `npm` row a script starts, used by the
  gutter and by the build tool's tool. The package manager is not written into it: it is
  detected when the row runs.

`RunConfig` got no new field: the types' fields are read from `rest`, so `config.rs` changed by
one `match` arm.

### `package.json` behind the common tools (`crates/weep-npm`, new, gpui-free)

Depends on the neutral shapes in `weep-cargo` (`build`) and `weep-crates` (`help`); neither
was renamed.

| File | Owns |
| --- | --- |
| `manifest.rs` | A tolerant reader of a `package.json`'s text with char ranges: name, version, each script, each dependency of the four tables with its value, `workspaces`; what the caret is in. It never fails: a half-typed file gives what the rest says |
| `spec.rs` | What a dependency's value asks for: a range, a tag, `workspace:`, an `npm:` alias, or something not the registry's (`file:`, `link:`, git and tarball URLs, GitHub shorthands, `catalog:`, `jsr:`); a package name's validity |
| `installed.rs` | The version in use without the network: `node_modules/<name>/package.json` here or above, else the lock file, read for `package-lock.json` (versions 1 to 3, a workspace member's own copy over the hoisted one), `pnpm-lock.yaml` (importers, and the older single-package form), `yarn.lock` (classic and Berry) and `bun.lock` (text; `bun.lockb` is binary and not read) |
| `registry.rs` | The npm registry: abbreviated metadata with a disk cache that keeps only tags, versions and deprecations; npm's own `_cacache` read only; name search; `.npmrc` (`Npmrc`) |
| `help.rs` | `NpmHelp`, a `weep_crates::Helper`: the hints, the findings with the bump fix, completion |
| `project.rs` | `NpmProject`, a `weep_cargo::build::Project`: the package, its scripts, the workspaces' packages nested; `places` (a text's scripts for the gutter) |
| `lib.rs` | `NPM` (the `BuildTool`), `build_tool(name)`, `manifest_help(name)` |

**The project.** Reading starts no process. The tree is one row for the package (name, version,
the build tool's icon) with its scripts in the file's order (name, command line), then the
members of `workspaces` (`package.json`'s array or `packages`, and `pnpm-workspace.yaml`'s
`packages`; `*`, `?`, `**`, `!` patterns; never into `node_modules` or dot folders; 200 at
most), each with its own scripts. A member's manifest is covered by its root's project, so it
is not read again; a `package.json` no workspace names is a project of its own (the common
`discover`/`load_all` do that). A script's one action is Run. Under the tree a note says which
package manager the scripts run through, when a file said so.

**The version help.** See "The network" below. Hints: the version in use (installed, else
locked, else the highest the range accepts), `, latest: x` when the range stops short of
`latest`, `not installed` where something is installed and this is not. Findings: a value that
is no range (error); an installed or locked version outside the range; no version matches; a
newer version (with "Update version to x", which keeps the operator and the number of parts
written, an alias's name too, and writes `^x` for a range of another shape); a tag the package
lacks; every match deprecated; a package the registry lacks. Completion: names from what is
installed and, with lookups on, the registry's search; versions as `^latest`, `~latest`,
`latest`, the tags, then older ones, or the versions that go on from the operator and digits
typed. `workspace:`, `file:`, git, URL and path values are left alone.

### Two seams widened

- `weep_cargo::BuildTool::places: Option<build::Places>` and `build::Place`: what in a
  manifest's own text starts something. Cargo's is `None` (its targets are the tool's rows and
  the server's runnables).
- `weep_crates::Helper::survey_at` and `complete_at`, default methods that pass the manifest's
  path: npm's helper reads what lies beside the file. The app calls these two. A `Help` with
  an empty `lock_file` finds its own lock (which file it is depends on the package manager).

### The app (`crates/weep`)

| File | Change |
| --- | --- |
| `pack.rs` | `build_tool_named` and the manifest help look in `weep-cargo`/`weep-crates`, then `weep-npm`; `build_tool_of_manifest`; `build_tool_title` and `build_tool_action_titles` (what the build tool's tool is called here) |
| `workspace/toolchains.rs` | The kind's noun in the words; `nodejs.interpreters` entries added to a kind's toolchains; the link opening the user's file at the key (the key goes in as an unsaved edit, nothing is written); `applied` (the detected toolchain for a kind that follows the pin, and a restart of the servers when the probe changes which one that is) |
| `workspace/cargo.rs` | `tool_titles`, `tool_action_titles`; `manifest_places_opened` and `set_manifest_places` (a manifest's run icons, read again on every edit) |
| `run_icons.rs` | `RunIcons::of_places` and `place_icons`: icons from places in the text, on the common path (the document's run icons, the same gutter, menu and clicks as a source file's) |
| `workspace/manifest.rs` | Calls `survey_at` and `complete_at` |
| `workspace.rs`, `goto.rs`, `workspace/terminals.rs`, `workspace/workbench.rs` | `ToolTitles`: the tab, the `+` chooser and Goto's Tools show the build tool's tool by the build tools present; Goto's Actions title its two actions the same way; one line in `document_for` |
| `settings_schema.rs` | The row for `weep.npm.registryLookups` |
| `assets/icons/weep/npm.svg` | WEEP's own drawing for npm's kind of project |

`crates/weep-lang/src/table.rs`: the four web languages name the toolchain kind `node` (in
`WEB`); `build_tool: "npm"`, `manifests: ["package.json"]` and `run_types: ["npm", "node"]`
are on the **JavaScript row alone**. A run type can be one language's only (the table's own
test), a `package.json` then makes JavaScript present whatever the sources are written in, and
a row of these types shows the JavaScript file icon.

## What the build tool's tool is called

The tab read "Cargo" for any build tool. Now `pack::build_tool_title` names it by the build
tools the workspace has: "Cargo" with a `Cargo.toml`, "npm" with a `package.json`, "Cargo and
npm" with both (the first's icon), in the tab, the `+` chooser and Goto's Tools. Goto's Actions
title `weep/cargo/jump-to-tool` and `weep/cargo/refresh` "Jump to npm Tool" and "Refresh npm
Projects" there. The ids keep cargo's name (the owner's to decide, as M12 left it). Inside the
tool each project's rows already spoke with their own build tool's words; with several
projects each gets a header row with its folder and its build tool's name, as M12 built.

## What makes the tools show

Rule 4 of admission. Nothing of this lane shows, runs or is read before one of these is in
the workspace's file index or its root folder:

| Thing | Shows or runs when |
| --- | --- |
| The Node.js status item, the "Toolchains" selector's Node.js rows, the Settings page's Node.js row | A file of a web language is in the workspace: `.js`, `.mjs`, `.cjs`, `.jsx`, `.ts`, `.mts`, `.cts`, `.tsx`. A `package.json` alone does not make it show (Fleet shows the item in those four languages' files and in no JSON file). The item speaks for the active file's kind, else the first kind present (M10's rule, unchanged) |
| Reading the version managers' folders and the pin files | The same: a web file in the index. Before, only the settings are read |
| `node --version` | Smart Mode on with a web file in the workspace, or the selector opened (M10's rule for every kind) |
| The detected toolchain applied to processes | A web file in the index and nothing chosen. A choice in `toolchains` applies from the workspace's opening, as Rust's does |
| The build tool's tool offered (`+`, Goto's Tools), `weep/cargo/*` in Goto's Actions and the keymap | A `package.json` in the index or the root folder (or a `Cargo.toml`, as before). Coverage and the linter's actions stay away: npm's kind has neither |
| A project in the tool | A `package.json` the index holds: not below what git ignores, so never one in `node_modules` |
| Run icons on scripts | A `package.json` opened in an editor |
| Hints, findings, completion | A `package.json` opened in an editor; nothing is sent while `weep.npm.registryLookups` is off |
| A package manager or `node` process | The user runs a script or a row. Nothing else here starts one |

In a Rust-only workspace: `weep_lang::present` has no web language, the Node.js kind is not
present, no manifest of npm's is found, and no `node`, `npm` or package manager starts. See
"What was seen" for the trace.

## The network

Off unless `weep.npm.registryLookups` is `true` (the owner's decision 6; the key follows
`weep.cargo.registryLookups`). Off, the version help uses `node_modules`, the lock file, WEEP's
cache of earlier lookups (`<cache>/weep/npm-registry/packages/<name>.json`) and npm's own cache
(`_cacache` under `npm_config_cache`, else `~/.npm`), which is **read and never written**: the
index entry is found by the SHA-256 of the request's key, the document by the entry's
integrity hash. On, two requests exist:

- `GET https://registry.npmjs.org/<name>` with `Accept: application/vnd.npm.install-v1+json`
  (the abbreviated document), revalidated with `If-None-Match` after 30 minutes;
- `GET https://registry.npmjs.org/-/v1/search?text=<typed>&size=20` for a name being typed,
  after a pause in the typing, at most once a second. The registry matches words, not
  beginnings, so only names that hold what was typed are listed.

The User-Agent is `weep/<version>`. No token, cookie or `.npmrc` credential is ever sent, and
**only the public registry is asked**: a package whose scope a package manager's settings give
a registry of their own is not looked up or searched, and once any of them names another
default registry nothing is. Read (review A12): npm's environment (`npm_config_registry`),
every `.npmrc` (the package's folder and those above it, the user's, the global
`$PREFIX/etc/npmrc` by `npm_config_globalconfig`, `npm_config_prefix` or the prefix of the
`node` on `PATH`), Yarn's `.yarnrc.yml` (`npmRegistryServer`, every scope under `npmScopes`)
and `.yarnrc` (`registry`, `"@scope:registry"`), Bun's `bunfig.toml` and `~/.bunfig.toml`
(`[install]`'s `registry`, the keys of `[install.scopes]`), in the package's folders up and the
home folder. A nearer source naming the public registry does not undo a further one naming
another. **The workspace's own packages are never asked about**: the members of the npm, Yarn,
pnpm or Bun workspace the package is in (by the plain forms of the patterns, `packages/*`, a
folder), its root's own name, and what `node_modules` links to outside any `node_modules`
(`npm link`, a member, a `file:` dependency; pnpm's links into its store are not such). The
lock file is looked for up to the workspace's root, never above it (a lock in the home folder
is not the project's): the help's seam (`weep_crates::Helper::survey_at`, `complete_at`) now
carries the workspace's root. Private names so never reach the public registry. Not read:
`.npmrc`'s `${VAR}` expansions, a pnpm `.npmrc` in a `pnpm-workspace.yaml`'s folder above the
workspace's root, Yarn's `npmRegistries`.

## Ids and keys

| Id or key | Whose | Where |
| --- | --- | --- |
| `nodejs.interpreters` | Fleet's (`settings.txt:215`, "Node.js interpreters") | A list. The entries' shape is not in Fleet's data: WEEP reads a path as a string, or an object with a `path` (estimate). A path is the `node` program, its `bin`, or the folder that holds `bin` |
| `toolchains` | Fleet's | `[{"kind": "node", "key": ...}]`, M10's estimate of the shape. Keys: `PATH`, `<manager>:<version>` (`nvm:22.3.0`), or a folder |
| `npm` rows: `command`, `scripts`, `packageFile`, `commandArguments`, `packageManagerOptions`, `packageManagerExecutable`, `packageManagerKind` | Fleet's (`documentation.yaml.md:1499`) | Names and meanings are Fleet's; the value types and the command line are estimates |
| `packageManagerKind: "bun"` | WEEP's own value | Fleet documents npm, yarn and pnpm |
| `node` rows: `file`, `nodeOptions`, `appOptions`, `nodeExecutablePath` | Fleet's (`:1508`) | The same |
| `weep.npm.registryLookups` | **WEEP's own** setting | Boolean, default `false`. In the Settings page beside cargo's |
| `weep/cargo/jump-to-tool`, `weep/cargo/refresh` | WEEP's own (M9) | Now answer where a `package.json` is; titled by the build tool in Goto. Renamed `weep/build/*` on 2026-12-09, the old ids aliases (`docs/weep-ids.md`) |

No action id was added. Fleet's `run/run-anything/npm run` is not built (see "Left").

## New constants and words (all estimates)

| Estimate | Where |
| --- | --- |
| The tool's words for npm's kind: "npm", "Packages", "More", "Open a folder with a package.json to see its scripts", "package.json was not read", "Reading package.json…", "Not changed" | `weep_npm::project::WORDS` |
| "Cargo and npm": several build tools named by all their names, under the first's icon | `pack::build_tool_title` |
| "Jump to {name} Tool", "Refresh {name} Projects" | `pack::build_tool_action_titles` |
| A member's script is named "{package}: {script}" | `NpmProject::launch` |
| "Scripts run through pnpm (pnpm-lock.yaml)" under the tree | `NpmProject::notes` |
| 200 workspace members read, a `**` looking 6 folders deep | `project.rs` |
| The hint's forms ("1.1.3, latest: 1.3.0", "not installed") and the findings' sentences | `help.rs`; cargo's forms where one existed |
| An outdated dependency is a warning, as cargo's is (WebStorm shows it at a lower level than a warning; WEEP's manifest help has errors and warnings only) | `help.rs` |
| The bump: operator and number of parts kept; `^x` for another shape | `help::bumped` |
| The registry's time-to-live 30 min, timeout 10 s, a search a second, 20 hits, 60 names listed | `registry::Config`, `help.rs` |
| The completion's trigger chars `" ^ ~ . - @ /` | `help::HELP` |
| The `nodejs.interpreters` entry's shape; the link adding the key as an unsaved edit | `workspace/toolchains.rs` |
| The install line shown for a missing version: "nvm install x (fnm install x, volta install node@x)" | `node::KIND.install` |
| "No Node.js interpreter", "No Node.js interpreter there" | `workspace/toolchains.rs` |
| The npm icon: a six-sided box with a gate in it, 16 units, 1 px strokes | `assets/icons/weep/npm.svg` |
| The version managers' folder layouts (recalled, not checked against an install) | `node/mod.rs` |

Fleet's own, not estimates: "Node.js 24.22.3", "Select Node.js Interpreter...", "Add Node.js
Interpreter...", the global file opened at `nodejs.interpreters` (seen in Fleet, M10's forms
probe).

## The tui skin

Nothing new is drawn: the status item, the selector, the build tool's tool, the gutter's run
icon and its menu, the hints, the problems and the completion popup all exist with tui forms
(`docs/tui-skin.md`). One glyph was added: npm's kind of project shows `◇` where cargo's shows
`◆` (`Words::glyph`; in the bundled JetBrains Mono, checked against its `cmap`; the app's glyph
test does not read `weep-npm`, so it was checked by hand).

## Decisions

1. **A new crate `weep-npm`**, as suggested: `weep-cargo` holds the neutral `build` module by
   history, and nothing of npm belongs in a crate that runs `cargo metadata`. The lookup is in
   one place, `pack::build_tool_named`.
2. **The package manager and the row types live in `weep-run`**, which resolves a row to a
   `Command`; `weep-npm` depends on it, not the other way round, so `weep-run` stays light.
3. **npm's ranges live in `weep-toolchain`** (`node::range`), because `engines.node` is matched
   there and `weep-toolchain` is below every other crate. No dependency: the `semver` crate
   reads cargo's flavour, which differs (`||`, hyphens, `x`, a bare version being exact).
4. **`follows_pin`**. M10's rule was "nothing chosen changes nothing". For Node.js that would
   leave an `.nvmrc` unread, since no bare `node` reads one. So the detected toolchain is
   applied, but only once a web file is in the workspace.
5. **A script is an `npm` row, not a `command` row**, so it is Fleet's own form and the package
   manager is detected when it runs.
6. **Only the public registry**, and nothing for what a `.npmrc` gives another registry.
7. **The `--` only for npm**: yarn and pnpm pass a script's arguments on themselves.
8. **The key added as an unsaved edit**: the user's settings file may hold comments a rewrite
   would lose, and WEEP writes nothing the user did not save.

## Tests

Every library test runs without the network. Real tools are used where they are on `PATH`,
with a scratch `HOME`, npm cache and XDG folders set in the tests themselves:

- `weep-toolchain`: the real `node --version`, discovery against the real `PATH` with scratch
  manager folders, the runtime started.
- `weep-run`: a `node` row, an `npm` row with arguments, a member's script in its own folder,
  several scripts stopping at the failing one, through the real `node` and `npm`; the same
  script through pnpm, yarn and bun where each is on `PATH`.
- `weep-npm`: `npm pack` and `npm install --offline` of a tarball in a workspace, then the
  readers on what npm wrote; the registry against a local HTTP server; npm's cache layout
  built in a scratch folder and checked never written.
- Behind `WEEP_NPM_ONLINE=1` only: the real registry, and each manager's real lock file for
  one registry package.

The exact commands and results are in the lane's report.

## What was seen

On a screen, 2026-12-08, the release build through `xprobe.py` (Xvfb, scale 2, scratch config,
scratch `HOME` and npm cache), Linux only. The fixtures: a web workspace (a `package.json`
with three scripts, a workspace member, two dependencies installed of which one is outside its
range, a lock file, a `.js` and a `.ts` file), the same below a Cargo package, and a Cargo
package alone. The scratch npm cache held three packages' documents in npm's own layout, so
the registry's side showed with the network off.

| Seen | Fleet skin | Tui skin |
| --- | --- | --- |
| Run icons on the three scripts' rows; a line put above moves them with their rows | yes | yes (icons; the edit not tried) |
| The icon's menu ("Run 'dev'", no Debug row) and the script run from it: a run tab "dev" with JavaScript's icon, `npm run dev`, npm's banner, the script's output with the node's version | yes | no |
| The hints (`1.1.3`, `0.9.0`, `latest: 3.0.1`) and the two findings (installed version outside the range; no version matches), from `node_modules` and npm's cache alone | yes | yes |
| The status item "Node.js 24.22.3", its tooltip "Select Node.js Interpreter..." | yes | yes (item) |
| The "Toolchains" selector: "Add Node.js Interpreter...", "Edit in settings.json", the row with the check and the program's path | yes | yes |
| "npm" in the `+` chooser with its icon; the tool's tab "npm"; the tree (package, scripts with their command lines, the member folded); the note "Scripts run through npm (package-lock.json)" | yes | yes |
| A script run from the tool by a double click: the tab "fail" with the failure mark | yes | no |
| Goto's Actions: "Jump to npm Tool", "Refresh npm Projects" | yes | no |
| Completion: a name being typed offers the installed package not yet listed, with its version; accepted, the value's quotes are written and the versions follow (`^2.0.0 installed`, `~2.0.0`, `2.0.0`) | yes | no |
| A workspace with both manifests: the tab "Cargo and npm", a header row a project with its folder and build tool, Cargo's package and target above the web folder's package | yes | no |
| A Rust-only workspace: "Rust 1.95.0" and no Node.js item, "Cargo" in the chooser, nothing of npm in Goto's Actions; under `strace -f -e trace=execve` the programs started were `cargo`, `rustc`, `rust-analyzer` (and its proc-macro server) and `git`: no `node`, no `npm`, no package manager | yes | no |

Found there and fixed: the packages in `node_modules` showed as projects of their own where
git does not ignore the folder (the fixture was no git repository); a project now covers
whatever is installed below it.

**Not seen:** the selector's add row and its "Edit in settings.json" clicked; a toolchain
other than `PATH`'s chosen or pinned (the machine has no version manager; that side rests on
the library's tests with scratch manager folders); `nodejs.interpreters` with an entry; the
"Update version" fix applied; the registry's search and lookups with the network on in the
app (the library's online test ran once, by hand); the Settings page's two rows; a `node` or
`npm` row written in `.fleet/run.json` run from the popup (the library's tests run them);
pnpm, yarn and bun in the app (their scripts ran in `weep-run`'s test, their lock files were
read in `weep-npm`'s online test); the light theme; macOS and Windows. Fleet was not started:
its forms are M10's and M12's measurements. The quiet test's scenes (`quiet.py`, 45 scenes
against `compare.py`) were **not run**; only the Rust-only look and trace above.

## Left

- **Debugging** a script or a `node` row: lane `debug`. No row here has a Debug action, and
  `pack::debuggable("node")` is false until the adapter's row is in the table.
- **`run/run-anything/npm run`** (Fleet's action, "Opens run anything tool for npm commands"):
  Fleet's form was not seen. Scripts are not rows of the Run & Debug popup or of Goto's Run
  Configurations group either: those list `.fleet/run.json`, and cargo's targets are not in
  them.
- **`nodejs.terminal.addNodeModules`** (Fleet's key: `node_modules/.bin` on the terminal's
  `PATH`): not read. The terminal does not get the toolchain's `PATH` either, as Rust's does
  not.
- **A `package.json`-only workspace** (no web source file) shows no Node.js item and applies
  no pin; its scripts run with the `node` on `PATH`.
- **A `node_modules` with no `package.json` above it** in the workspace, where git does not
  ignore it: its packages still show as projects (eight at most).
- **`nodejs.interpreters` edited while a window is open** is read at the next discovery (a
  restart), not at once.
- **The pin applied before the index is built**: a file opened in the first moments of a
  window starts its server before the detected toolchain is applied. A probe that changes
  which toolchain is detected restarts the servers.
- **Version managers' layouts** are recalled; the build machine has none of them. A shim on
  `PATH` is no longer run by the probe (review A11), so its version shows unknown; reading the
  version a shim would pick (Volta's `package.json` pin, asdf's `.tool-versions`) from the
  manager's own folders is not built. Not tried against a real shim.
- **The install into WEEP's folder** (`workspace/smart/install.rs`) runs the `npm` on `PATH`,
  not the toolchain's.
- **"Run 'npm install'"** when dependencies are missing or stale, vulnerability checks
  (WebStorm's are a JetBrains service), the `npm outdated` route: not built. A missing
  dependency reads `not installed` in its hint.
- **Yarn Plug'n'Play** has no `node_modules`: versions come from `yarn.lock` alone.
- **`bun.lockb`** (binary) is not read; `bun.lock` is.
- **`overrides`, `resolutions`, `bundleDependencies`, `peerDependenciesMeta`** get no help.
- **A custom registry**: nothing is looked up. Asking it would mean reading tokens.
- **The JSON schema's completion of keys** in `package.json` is lane `markup`'s. The two meet in
  one popup; see the merge notes.
- **Several projects of one build tool**: as M12 left it, only the first keeps choices; npm's
  kind has none.
- macOS and Windows unseen. On Windows `npm` is `npm.cmd`: the toolchain's row lists it, and
  `find_on` finds it on `PATH`; not run.

## Out

- Remote, WSL and Docker runtimes (the probe's Tier 2 "large, defer").
- Downloading Node.js (rule 4).
- Bun and Deno as runtimes: Bun is a package manager here, nothing more.
- Grunt and Gulp task trees.

## For the merger

- **`weep_toolchain::node::runtime(dir)`** is what the `tests`, `debug` and `format` lanes'
  stand-ins should become. Anything they already start as a bare `node`/`npm`/`npx` through
  `weep_toolchain::command` needs no change.
- **`crates/weep-lang/src/table.rs`**: this lane added `toolchain: Some("node")` to `WEB` and
  three fields to the `javascript` row. The `tests` lane's run types (`jest`, `vitest`,
  `mocha`) must also be on one row (the table's test "No run type is two languages'"); the
  `javascript` row's `run_types` is where they join `npm` and `node`. The `debug` lane's
  `adapter` decides `pack::debuggable("node")`.
- **Stand-in, `// web pack merge:`** in `crates/weep-npm/src/project.rs`: a script has no Debug
  action and `Launch::debug` is `false`. With the `debug` lane's adapter in the table, give
  the script rows a Debug action and set `debug` where the adapter debugs an `npm` row.
- **`weep_cargo::BuildTool`** has a new field `places` and **`weep_toolchain::Kind`** three
  (`noun`, `list_key`, `follows_pin`): any `BuildTool { .. }` or `Kind { .. }` literal another
  lane wrote needs them.
- **`package.json` and lane `markup`**: a JSON server's completion and this lane's both answer
  in `package.json`. The manifest's completion lane (`completion_lane` in
  `workspace/smart.rs`) takes a manifest's view whole today, so inside `dependencies` the
  registry's answers show and elsewhere nothing of this lane's does (`plan` is `None`); the
  merger must let the JSON server answer where the helper has no plan.
- **`pack.rs`'s tests** changed where they assumed the web languages had no build tool.
- The tables to fold into: `docs/weep-ids.md` (`weep.npm.registryLookups`), `docs/fleet-probe.md`
  (the estimates above), `docs/tui-skin.md` (the `◇`), `CLAUDE.md`'s layout (`weep-npm`,
  `weep-toolchain`'s `node`, `weep-run`'s `node`), the roadmap's table row "The build tool's
  window" (the tab no longer reads "Cargo" for any build tool) and M11's "Left" (the web
  languages have a toolchain kind; one build tool a workspace root is bent).

## Review fixes (2026-12-08)

- **A8.** A partial version after `>` admitted the next version's pre-releases (`>1.2` was
  `>=1.3.0-0`, so `1.3.0-beta.1` satisfied it); it is `>=1.3.0`, as npm's. Tested.
- **A11, A12**: above ("Probed", "The network").
- **A13.** The settings row "Look up packages on the npm registry" (`weep.npm.registryLookups`)
  showed in every workspace; it, and cargo's `weep.cargo.registryLookups` row, now show only
  where their build tool is present (`pack::Present::lookups_keys`, `pack::is_lookups_key`,
  the settings view's `with_lookups`). Not looked at on a screen.
- **A6.** The manifest help's findings and hints are put back when the file's server exits or
  Smart Mode goes off (they were lost where the file had syntax errors and no hints), and handed
  over again without the parser's errors once a server starts on the file (they were shown
  twice: the help had folded them into its list while no server ran). The document's observer
  in `workspace/manifest.rs` decides it; not seen on a screen.
- **A7.** A late completion answer of the JSON server is dropped once the manifest view's newest
  completion went to the help, so it is not shown in the help's lane nor accepted by it.
