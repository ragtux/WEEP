# Web: what WEEP takes from WebStorm

Probed 2026-12-02 with WebStorm; step 1 built in M11 (2026-12-03 and 05), steps 2 to 6 built
on 2026-12-08 and 09 in five lanes at once, merged and wired on `web` the same days, then
reviewed and fixed; step 7 (the frameworks) built on 2026-12-09 in a base lane and four
framework lanes on `keyboard`, reviewed, fixed and closed the same day. This is the record of the web pack (`docs/roadmap.md`, "The packs", entry
3): the plan, the decisions, the files and what each owns, each step's status and what is left
of it, what was seen on a screen, the network, and what is out and why. Keep it current: a step
that gains or drops something says so in its own section below, and a surface seen on a screen
changes its row in "What was seen" and nothing else.

The detailed record stays in `docs/web/`, a document per lane and one for the wiring:
`format.md` (step 2), `markup.md` (step 3), `package.md` (step 4), `tests.md` (step 5),
`debug.md` (step 6), `wiring.md` (the five put together), `closing.md` (the pack's closing
pass) and, for step 7, `frameworks.md` with a document per framework lane (`vue.md`,
`tailwind.md`, `svelte.md`, `astro.md`). Each lists its files, its ids,
its estimates, what it saw and what it left, with the commands that test it. This document is
the summary over them and the one to keep current; where a lane's document was written before
the wiring or the review, "Where a lane's document is behind the code" below says what
changed.

## Sources

- **The WebStorm probe**, outside this repo at `../jetbrains-probe/webstorm/reports/` (start
  with `00-synthesis.md`). WebStorm 2026.3.0.1 (build 263.7307.348), 2026-12-02, three lanes:
  two static (`01-lang.md`: the TypeScript engines, inspections, intentions, refactorings,
  HTML, CSS, JSON, the frameworks, the open servers asked for their capabilities;
  `02-run-tools.md`: Node and the package managers, run configurations, test reporters, the
  debugger, linters and formatters) and a live one on a scratch TypeScript project with ESLint,
  Prettier and Vitest (`live.md`). It records behaviour: defaults, command lines, what runs
  when. Where the live lane saw something, it wins over the static reports. Read for behaviour
  only (rule 6 of admission); no word, size, colour or picture of it is in this repo, and no
  JetBrains reporter script or class file was read.
- **Fleet 1.48's own data**: its `documentation.yaml` for the run.json types and their fields
  (`npm`, `node`, `nodeAttach`, `browser`, `vitest`, `jest`, `mocha`) and the keys `prettier.*`,
  `nodejs.editor.formatOnSave.*`, `nodejs.interpreters`, `toolchains`
  (`tools/fleet-probe/out/documentation.yaml.md`, `settings.txt`); its theme files for the
  HTML and CSS `textAttributes` keys (`theme-text-attributes.txt`); its "On reformat" Settings
  page as the forms pass shot it (`tools/fleet-probe/out/m10/fleet-shots/start-forms/
  settings-workspace-scope-on-reformat.png` and `-end.png`); and Fleet itself, looked at under
  `xprobe.py` by the markup lane. Class files of Fleet's distribution are listed by name and
  never opened; what the format lane first took from them was withdrawn (review A1, below).
- **The tools themselves, each run here**: vtsls and ESLint (M11); Prettier 3.8.3, Stylelint
  17.11.0, ESLint 10.3.0; `vscode-langservers-extracted` 1.116 (the HTML, CSS and JSON servers);
  Node 24.22.3, npm, pnpm, yarn and bun; Vitest 5.1.2, Jest 30.5.2, Mocha 12.0.3, node:test, c8
  12.0.0 and `@vitest/coverage-v8` 5.1.2; vscode-js-debug 1.117.0 and Chromium 158. Every claim
  the pack stands on about a tool was checked by running it, and the library tests run the
  real tools where they are installed (skipping with a message where not).
- **Fleet has no id or key** for HTML, CSS, JSON, schemas, colours, the npm registry, test
  reporters or a debug server: those of the pack are WEEP's own (`docs/weep-ids.md`, "The web
  pack").

## The one fact that sorts everything

WebStorm runs two engines on every JavaScript or TypeScript file, and WEEP has one. WebStorm's
own index engine does navigation, rename, every refactoring, the formatter, intentions and most
inspections; beside it a TypeScript service gives the compiler's errors, types, completion and
hints. WEEP has only the second kind, and here it is strong: of 74 language features 38 ride on
what the open servers send, 21 are native work, 15 need WebStorm's engine and are out. Around
the code (running, tests, debugging, linters, formatters) nothing needs JetBrains' engine:
WebStorm's own tools there are a reporter script per test runner, a helper process for ESLint
and Prettier and a debugger client, each of which has an open counterpart. So the pack is
servers and the projects' own tools behind the common tools M11 and M12 cut, with native work
where the outputs are uneven (the test reporters) or nothing open exists (a debug session per
child process). The web stack is in seven of the eight IDEs, so what the pack builds serves
every later pack that has a web side.

## Decisions

The owner's, from the probe's synthesis (2026-12-02):

1. **The TypeScript server is a rule, not a name**: vtsls over a TypeScript 6 by default, the
   project's own compiler where it has one, the TypeScript 7 server as a choice (TypeScript 7
   ships no `tsserver` and offers no refactorings or type hierarchy). M11 built the first two;
   the choice is left (step 1).
2. **Installing servers**: WEEP downloads nothing unasked; beside the line that installs a
   missing server it may offer to run that install into a folder of its own, on the user's
   click only, and never updates one. Rule 4 of admission says so; the pack added a second
   kind of install under the same rule, a pinned release archive (decision 25).
3. **Test reporters of WEEP's own**, shipped with WEEP and passed to the user's test run, with
   the runners' own outputs as the fallback (step 5).
4. **Child debug sessions in `weep-dap`** before Node debugging (step 6).
5. **Formatting**: Prettier where the project has it, otherwise a server's formatter; no
   formatter of WEEP's own (step 2).
6. **Network**: registry lookups for `package.json` are off unless a `weep.` key turns them
   on, as `weep.cargo.registryLookups` is (`weep.npm.registryLookups`).
7. **Frameworks**, in this order: Vue, Tailwind, Svelte, Astro. React needs nothing beyond
   TypeScript; Angular is not planned (step 7, built and closed on 2026-12-09).

Taken in the lanes and the wiring (each lane's document gives the why at length):

8. **One mechanism for Reformat Code and a save** (`format.md`): Fleet's model, where the web
   formatters are "On reformat" tools, and `editor.formatOnSave` (off) reformats before a save.
   The steps are WebStorm's order: the server's formatting, Stylelint's fix, ESLint's fix-all
   code action, Prettier, which stands in for the server's formatting where it runs. Which tool
   runs is decided by Fleet's keys, the glob and the project, never a language's name. Autosave
   runs none of it.
9. **Prettier's default mode is `Auto`** where Fleet's page shows "Never" (decision 5 and
   WebStorm's default over Fleet's): a departure, confirmed by the owner on 2026-12-09. ESLint's and
   Stylelint's are Fleet's `Auto`, so Reformat Code also applies ESLint's fixes where the
   project has ESLint (WebStorm's does not); also for the owner.
10. **A tool's answer becomes the smallest edits** of the open text (`weep_git`'s Myers over
    lines, then chars), so carets, folds and marks outside the change stay. An answer for a
    text the user has since changed is dropped. A failure is said once per tool and file.
11. **HTML, CSS, SCSS and Less: syntax errors are not problems** (`markup.md`), as SQL's: the
    grammars misread too much valid markup (counted in a corpus); the servers say what is
    wrong.
12. **Embedded languages are layers** of a host's `SyntaxTree` (`weep-syntax`'s `layers`),
    named by the host's injection query; nothing in the mechanism is HTML's, and hosts are
    opt-in, so Rust's macros and Markdown fences are as they were.
13. **The markup servers are optional**: a missing HTML, CSS or JSON server is said once on a
    machine as information, not each session as an error, since every language's projects hold
    JSON files; and they start only for a file inside the workspace.
14. **WEEP answers the JSON server's schema requests** (`vscode/content`): from its cache, a
    fetch only with `weep.json.schemaDownload.enable`, the empty schema for the row's default
    associations, else a refusal the server shows as a warning. The keys that make anything
    download are read from the user's own settings only (review A10).
15. **A colour in the text is underlined in itself**, at a problem's underline's place and
    thickness (Fleet has no swatch form); the one place WEEP paints a colour that is no theme
    token, since it is the user's text.
16. **Two new crates**: `weep-format` (finding and running the CLI tools, their edits) and
    `weep-npm` (`package.json` behind the common build tool and manifest help). The package
    manager and the `npm` and `node` rows are `weep-run`'s, npm's ranges `weep-toolchain`'s
    (below every other crate, no dependency: the `semver` crate reads cargo's flavour).
17. **Node.js follows the workspace's pin** (`Kind::follows_pin`): a bare `node` reads no
    `.nvmrc`, so the detected toolchain is applied once a web file is in the workspace, where
    M10's rule was "nothing chosen changes nothing".
18. **A script is an `npm` row**, Fleet's own form, the package manager detected when it runs;
    the `--` before a script's arguments for npm alone.
19. **Only the public registry**, and nothing for a package another registry, Yarn, Bun or the
    workspace itself owns (review A12).
20. **The test protocol goes over the run's standard output** (`##weep-test:` and a JSON
    object a line), not over a socket as the synthesis had it: standard output is there on
    every platform without WEEP opening anything, and it survives each runner's handling of
    output (checked by running each).
21. **The reporters ship in the binary** and are written to `test-reporters/` in WEEP's cache
    folder at a runner's first run; Node's own runner hangs on Fleet's `node` type with
    `--test`; a row runs the project's own runner by `node`, and nothing is fetched (`npx` is
    never used).
22. **The gutter's test icons come from the syntax tree through the runner seam**
    (`Runner::claims_source`, `from_source`); a server's icons win where both exist.
23. **Coverage is the runner's own** (Vitest's, Jest's, Node's; c8 or nyc around Mocha),
    lcov through the common Coverage tool; nothing installed or offered when a package is
    missing.
24. **One debug session, its processes as threads** (`debug.md`): the session tree lives in
    `weep-dap`; a child's ids carry its session's number above bit 40 (aliases for ids that do
    not fit), so the Debug tool, Parallel Stacks and both skins needed no new form. Stops are
    shown one at a time.
25. **js-debug as a server on a private Unix socket**, never a TCP port where a socket can be
    had (any local user could reach a port); installed on a click from its pinned GitHub
    release, size and SHA-256 checked; a browser found, never downloaded, with a profile of
    WEEP's own.
26. **Memory, Disassembly and data breakpoints stand on a rung of their own**
    (`Rung::NativeDebug`), offered unless every language present with an adapter has another
    adapter than the native one.
27. **One Node for every web process** (`wiring.md`): Prettier, Stylelint, the test runners,
    js-debug and its debuggees start under the workspace's Node.js toolchain with its `PATH`.
28. **Every Debug entry starts something**: an `npm` row, a test row and `node --test` are
    debugged as the command line their run starts, under Node, js-debug's bootloader giving
    each Node process a session.
29. **`package.json`: the manifest help answers where it has something to say, the JSON
    server elsewhere and beside it**; the two lists of problems are kept apart.
30. **Ids**: Fleet's wherever Fleet has one (the run.json types and fields, `prettier.*`,
    `nodejs.*`, `toolchains`); WEEP's own under `weep.` otherwise. No action id was added.

## Steps and files

| # | Step | Library (no gpui) | App side (`crates/weep/src`) | State |
|---|---|---|---|---|
| 1 | JavaScript, TypeScript and TSX at rungs 0 and 1 | `weep-lang` (the web rows), `weep-syntax` (the grammars), `weep-lsp` (`web.rs`) | `workspace/smart.rs` (several servers on a file) | Built 2026-12-03 and 05 (M11's proof); the TypeScript 7 choice left |
| 2 | ESLint beside the type server, Prettier, Stylelint, the reformat's steps | `weep-lang` (`formatters`), `weep-format` | `workspace/smart/format.rs`, `settings_schema.rs`, `settings_view.rs` | ESLint as a second server M11's; the rest built 2026-12-08 |
| 3 | HTML, CSS (SCSS, Less) and JSON, with CSS and script inside HTML | `weep-lang` (rows), `weep-syntax` (`layers`, `markup`), `weep-lsp` (`schemas`, `color`, `links`) | `workspace/smart/markup.rs`, `workspace/smart/install.rs`, `editor.rs`, `annotations.rs` | Built 2026-12-08 |
| 4 | `package.json`: scripts, Node.js as the toolchain, version help | `weep-toolchain` (`node`), `weep-run` (`node`), `weep-npm` | `pack.rs`, `workspace/toolchains.rs`, `workspace/cargo.rs`, `workspace/manifest.rs`, `run_icons.rs` | Built 2026-12-08 |
| 5 | Tests: WEEP's reporters, the gutter's icons, coverage | `weep-run` (`testing::web`), `weep-syntax` (`testcalls`), `weep-npm` (`cover`) | `run_icons.rs`, `workspace/test_icons.rs`, `document.rs` | Built 2026-12-08 and 09 |
| 6 | Debugging Node and Chrome through vscode-js-debug | `weep-dap` (`server`, `tree`, `js`, `install`, `adapters`) | `js_debug.rs`, `pack.rs`, `debugger.rs`, `workspace/debug.rs` | Built 2026-12-08 |
| | The wiring: one Node, debugging every web row, coverage, `package.json`'s two lanes | `weep-run` (`RunConfig::place`, `node::node_fields`), `weep-npm` (`cover`) | `js_debug.rs`, `pack.rs`, `workspace/smart.rs` | Done 2026-12-08 |
| 7 | The frameworks: Vue, Tailwind, Svelte, Astro | `weep-lang` (the rows, `Marker`, `Text`, `Reworded`, the servers' new fields), `weep-syntax` (`vue`, `svelte`, `astro`, `layers`' `weep.fragment`), `weep-lsp` (`relay`, `servers::tsdk`, `plugin_location`, `pull::pulls`, `frameworks/`) | `workspace/smart.rs` (several servers' answers), `workspace/smart/frameworks.rs`, `workspace/smart/markup.rs`, `editor/smart.rs` (the colour swatch) | Built and closed 2026-12-09 (`docs/web/frameworks.md`): the base lane, the four lanes, two reviews, the closing pass |

### What each file owns

New crates:

- `crates/weep-format` (depends on `weep-lang`, `weep-git`, `weep-text`, `weep-toolchain`;
  `globset`; `libc` on Unix): `find` (a project's own tool, by `package.json` and `node_modules` walked up from
  the file; a named program; `PATH`; Fleet's globs; `present`, what shows the settings rows;
  `node_runtime`), `run` (a tool on unsaved text through standard input, both outputs read on
  threads, timeout and cancel killing its process group, a worker answered through `poll`),
  `edit` (`minimal_edits`, `tool_text`: a CRLF answer read as the buffer holds text), `plan`
  (the steps for a file, `Notices`), `real` (the tests against the real Prettier and
  Stylelint).
- `crates/weep-npm` (depends on `weep-cargo`'s `build`, `weep-crates`' `help`, `weep-run`,
  `weep-toolchain`; `ureq`, `sha2` and `base64` for npm's cache): `manifest` (a `package.json` read tolerantly with char ranges),
  `spec` (what a dependency's value asks for), `installed` (the version in use from
  `node_modules` and the lock files of npm, pnpm, Yarn and Bun), `registry` (the registry's
  abbreviated documents with a disk cache, npm's own `_cacache` read only, name search, the
  registry settings of every package manager read so that only the public registry is asked),
  `help` (`NpmHelp`: hints, findings with the bump fix, completion), `project` (`NpmProject`:
  the package, its scripts, the workspaces' packages; the scripts' places in the text for the
  gutter), `cover` (the test runners' own coverage as lcov, `NPM.coverage`), `lib` (`NPM`,
  `build_tool`, `manifest_help`).

In the existing crates:

- `weep-lang`: the rows `html`, `css`, `scss`, `less`; the JSON server on `json` and `jsonc`,
  `tsconfig.json` and its kin as `jsonc`; the server rows `html`, `css`, `json`, with the
  fields `push_settings` and `optional` and `Server::install_folder` (rows of one package share
  a folder); on the four script rows the test runners (`vitest`, `jest`, `mocha`, `node-test`),
  the toolchain kind `node` and the adapter `js-debug`; on JavaScript's row the build tool
  `npm`, the manifest `package.json` and the run types `npm`, `node`, `nodeAttach`, `browser`,
  `vitest`, `jest`, `mocha`; `formatters` (Stylelint, ESLint, Prettier as rows: Fleet's mode,
  glob and binary keys, how each runs, its install line).
- `weep-syntax`: the grammars of HTML, CSS, SCSS and Less; `layers` (embedded languages through
  injection queries, followed through edits); `markup` (their highlight queries on Fleet's
  keys, symbols, the corpus of syntax errors); `testcalls` (`describe`, `it` and `test` calls
  and a file's imports).
- `weep-lsp`: `schemas` (what a schema's address is answered with, the fetch), `color`
  (`textDocument/documentColor`), `links` (`textDocument/documentLink`), `servers::USER_ONLY`
  and `trusted` (the values only the user's settings give), the client's `vscode/content`
  event and pushed settings, `web_markup` (the three servers against the real ones), `web`
  (ESLint's fix-all action).
- `weep-dap`: `server` (an adapter that is a server: a Unix socket in a private folder, its
  process group, the watchdog), `tree` (`Client`: one session over every child the adapter
  starts, ids, breakpoints, stops; `prepare` off the owner's thread and `open`), `client`
  (`Connection`, one session on one link), `js` (js-debug's launch and attach for Node and the
  browsers, a command line under Node, the attach check), `install` (the pinned release),
  `adapters` (`js-debug` beside `lldb-dap`, `attach_to`).
- `weep-run`: `node` (the package manager, Fleet's `npm` and `node` rows, `node_fields`,
  `script_row`), `testing::web` (the four runners behind the seam, the reporters, the protocol,
  the fallback readers, detection, the anchored name patterns), `RunConfig::place` (a row's
  folder and environment for every type); the seam gained `TestEvent::Failure` and
  `Runner::claims_source`/`from_source`.
- `weep-toolchain`: `node` (the Node.js kind: the version managers' folders, the pins, the
  probe with its timeout and the shims left unrun, `runtime(dir)`), `node::range` (npm's
  ranges); `Kind` gained `noun`, `list_key`, `follows_pin`.
- `weep-cargo`: `BuildTool::places` (what in a manifest's text starts something).
  `weep-crates`: `Helper::survey_at` and `complete_at` (the manifest's path and the workspace's
  root). `weep-settings`: `weep.npm.registryLookups`, `nodejs.interpreters`.

`crates/weep/src`:

- `workspace/smart/format.rs`: the reformat's steps one after the other, each checked against
  the text it was asked about, the CLI step off the main thread, ESLint's code action, the
  timeouts, the end of a save by the closing dialogs' rule.
- `workspace/smart/markup.rs`: the schema requests, the colours asked for, a link followed.
- `workspace/smart/install.rs`: an optional server's missing notification said once a machine;
  one install serving every row of its package.
- `js_debug.rs`: a `node`, `nodeAttach` or `browser` row as js-debug's start, the browser's
  profile folder, `debug_command` for the other web rows.
- `workspace/test_icons.rs` and `run_icons.rs` (`source_rows`, `place_icons`): the test calls'
  and the scripts' run icons; `document.rs`'s `source_icons`.
- `pack.rs`: the build tools and manifest helps by name across `weep-cargo`, `weep-crates`
  and `weep-npm`; the build tool's tool's title ("Cargo", "npm", "Cargo and npm"); the lookups
  keys by presence; `debug_start`, `adapters_dir`, `adapter_to_install`, `Rung::NativeDebug`.
- `workspace/toolchains.rs`: the kind's noun in the words, `nodejs.interpreters`, `applied`
  (the detected toolchain of a kind that follows the pin).
- `workspace/manifest.rs`: `survey_at`, `complete_at`, the help's findings as a source of their
  own beside the JSON server's. `workspace/smart.rs`: the completion falling through to the
  server in `package.json`, a late server answer dropped.
- `editor.rs`: the comment toggles by the language at the caret; `BoxKind::Colour`.
  `annotations.rs`: `ColourSwatch`.
- `debugger.rs`: the adapter started off the main thread ("Starting…"), an end without an exit
  code. `breakpoints_tool.rs`: the Rust panic's row only where native programs are debugged.
- `settings_schema.rs`, `settings_view.rs`: Fleet's "On reformat" group (Tools) and the
  registry lookups rows, each shown by presence.
- Icons, WEEP's own drawings: `weep/file-html`, `weep/file-css`, `weep/npm`. The bundled themes
  gained Fleet's 22 CSS and HTML keys with Fleet's values.

## What makes the tools show

Rule 4 of admission, as built. Nothing of the pack shows, runs or is read until a file of it is
in the workspace's file index or its root folder; nothing starts a process before the user asks
or Smart Mode is on; nothing goes to the network unless a key in the user's own settings turns
it on ("The network", below).

| Thing | Shows or runs when |
|---|---|
| The Node.js status item, the "Toolchains" selector's Node.js rows, the Settings page's Node.js row; reading the version managers' folders and the pin files; applying the detected toolchain | A file of a script language (`.js`, `.mjs`, `.cjs`, `.jsx`, `.ts`, `.mts`, `.cts`, `.tsx`) is in the index. A `package.json` alone does not (Fleet shows the item in those files and in no JSON file) |
| `node --version` | Smart Mode on with a web file present, or the selector opened; never on a version manager's shim |
| The build tool's tool in the `+` chooser and Goto's Tools, `weep/build/*` (until 2026-12-09 `weep/cargo/*`, now an alias) in Goto's Actions and the keymap | A `package.json` in the index or the root folder (or a `Cargo.toml`); never one under what git ignores, so none in `node_modules` |
| Tests and `weep/tests/*` | A language present with a test runner: any web script file, or a `package.json` |
| Coverage and `weep/coverage/*` | JavaScript present with its build tool (npm's kind measures coverage through the test runner) |
| Memory, Disassembly, data breakpoints, Show in Memory | Not in a folder whose every language with an adapter has another adapter than the native one (a JavaScript-only folder); a folder of no known language keeps them |
| The Rust panic's exception breakpoint row | Only where native programs are debugged |
| The "On reformat" group in Settings | A file one of the rows' default globs takes (`.js`, `.ts`, `.jsx`, `.tsx`, `.css`, `.less`, `.scss`); `weep_lang::present` and `weep_format::present` agree, tested |
| The registry lookups rows (`weep.npm.registryLookups`, `weep.cargo.registryLookups`) | Their build tool present (review A13) |
| Prettier, Stylelint, ESLint's fix | Reformat Code, or an explicit save with `editor.formatOnSave` on; under `Auto` only where the project's `package.json` lists the tool and it is installed |
| The HTML, CSS, JSON servers | A file of their language opened in an editor, inside the workspace (review A15), with Smart Mode on. A missing one is said once on the machine |
| Run icons on a test file's calls | A web file whose imports or project name a runner (a configuration file, a `package.json` key or dependency); read at open, 250 ms after an edit and at a save; a file with no test call reads nothing from the disk |
| Run icons on scripts, hints, findings and completion in `package.json` | The file opened in an editor |
| A package manager, `node`, a test runner, js-debug | The user runs or debugs a script, a row or a test |
| The js-debug choice in the attach dialog | A process called `node`, with JavaScript present |
| Step 7: Vue's, Svelte's, Astro's server | A file of theirs opened with Smart Mode on; Vue's only beside vtsls (else said once) |
| Step 7: vtsls' plugins | A framework's file in the index and its plugin found |
| Step 7: Tailwind's server | A host language's file opened with Smart Mode on, and a `package.json` at or above it listing Tailwind, a Tailwind configuration file in the index, or a style sheet importing or configuring it in Tailwind's own forms, outside comments (decision 2, read strictly since the review); stopped when that no longer holds. Its program from `PATH` or Fleet's `tailwindcss.languageServerPath` in the user's own settings |
| Step 7: a framework server stopped | Its marker no longer holds, or no file of its languages is left in the index or the open documents |
| Step 7: `$/onDidChangeTsOrJsFile` to Svelte's server | A script file under its root saved, closed after an edit, or edited (its text 300 ms after the last edit) |
| Step 7: `workspace/didChangeWatchedFiles` to Tailwind's server | A save, or the index rebuilt, for a file one of its registered watchers names (so it runs no `watchman` and no watcher of its own) |

The quiet test for the whole pack was run in the closing pass (below), and again over step 7 in
its own closing pass (`docs/web/frameworks.md`, "The closing pass": the framework servers on
`PATH`, none started on the Fleet fixture). Before it: the package lane traced a Rust-only workspace (`strace -f -e trace=execve`: `cargo`,
`rustc`, `rust-analyzer` and its proc-macro server, `git`; no `node`, `npm` or package
manager), and `pack.rs`'s tests hold that a Rust-only workspace gets no web type's module, no
attach choice and keeps the native tools.

## The network

Every request the pack can make, and what gates it. None is made by a test unless asked
(review A16).

| Request | Where to | Gate |
|---|---|---|
| A package's abbreviated document (`Accept: application/vnd.npm.install-v1+json`), revalidated with `If-None-Match` after 30 min | `https://registry.npmjs.org/<name>` | `weep.npm.registryLookups` (default off), from the user's settings. Never for a package whose scope another registry serves, never once any source names another default registry (npm's environment and every `.npmrc` up to the global one, Yarn's `.yarnrc.yml` and `.yarnrc`, Bun's `bunfig.toml`), never for the workspace's own packages or what `node_modules` links outside itself. No token, cookie or credential is sent |
| A name search while typing (20 hits, at most once a second) | `https://registry.npmjs.org/-/v1/search` | The same |
| A JSON schema the JSON server asks for (one GET, 10 s, 8 MB, kept in `schemas/`) | The schema's own `http:` or `https:` address | `weep.json.schemaDownload.enable` (default off), and remote entries of `weep.json.schemas`, from the user's settings only: a workspace's `.fleet/settings.json` cannot turn either on (review A10). The server fetches nothing itself (`handledSchemaProtocols: ["file"]`) |
| js-debug's release archive (one GET, 120 s, at most 16 MiB) | `github.com`, redirected to GitHub's release storage | The user's click on "Install into WEEP's folder"; the version pinned in the source, its size and SHA-256 checked, never updated |
| A missing server's install (M11's; now also the HTML, CSS and JSON servers, one package for the four rows) | npm's registry, through the `npm` on `PATH` | The user's click; into `servers/<folder>` |
| A TypeScript server's type acquisition (npm, for `@types` packages) | npm's registry | Off unless `weep.typescript.disableAutomaticTypeAcquisition` is `false` in the user's own settings (review A10; a workspace cannot turn it back on) |
| Step 7: a file a Vue or Astro component names by an `http:`/`https:` address, read by Volar | That address | Through a proxy no one listens on (`weep.http.proxy`, `http://127.0.0.1:9`) unless the user's own `weep.json.schemaDownload.enable` is on, in the `http` section and the process's `HTTP_PROXY`/`HTTPS_PROXY` (read before the section is asked for; decision 3; `docs/web/frameworks.md`) |
| Step 7: a missing framework server's install (Vue, Svelte, Astro, Tailwind; each with `typescript@6` where it needs one) | npm's registry, through the `npm` on `PATH` | The user's click; into `servers/<row>`. Svelte's and Tailwind's servers fetch nothing themselves; vtsls' type acquisition stays off |

What does not reach the network: the Node.js probe runs no version manager's shim (Volta, asdf,
mise and nodenv can install a missing Node.js when run) and sets mise's auto-install switches
off on its call (review A11); a tool not installed is an error naming it, never fetched, and no
`npx`; a browser is found, never downloaded; the attach check asks 127.0.0.1:9229 only; the
version help without the key reads `node_modules`, the lock files, WEEP's cache and npm's own
cache (read, never written); a lock file above the workspace's root is not read. What the user
runs (a script, a package manager, a test runner, a browser page) reaches what it reaches; WEEP
adds nothing to it.

The tests: `WEEP_TEST_NPM_INSTALL=1` lets `weep-run`'s and `weep-npm`'s tests `npm install`
the runners into a temporary folder, `WEEP_NPM_ONLINE=1` lets `weep-npm`'s ask the real
registry and each package manager's lock file; without them no test reaches the network, so
`cargo test --workspace` and CI download nothing.

## Ids of WEEP's own

In `docs/weep-ids.md`, "The web pack": the settings prefixes `weep.html.*`, `weep.css.*`,
`weep.scss.*`, `weep.less.*`, `weep.json.*` with `weep.json.schemas` and
`weep.json.schemaDownload.enable`; `weep.npm.registryLookups`; the run.json fields
`weep.port`, `weep.host`, `weep.webRoot` and the values `browserKind: "edge"` and
`packageManagerKind: "bun"`; the folders `adapters/`, `schemas/`, `browser-profiles/`,
`test-reporters/`, `npm-registry/` and the file `servers/missing-said`; the environment variables
`WEEP_DAP_TCP`, `WEEP_TEST_NODE_MODULES`, `WEEP_TEST_NPM_INSTALL`, `WEEP_NPM_ONLINE`. No action
id was added: Fleet's `reformat-code`, `comment-line`, `comment-block`, `go-to-declaration`,
`run/test/show-comparison-failure` and the `debug/*` actions carry the pack, and the M9 ids
`weep/cargo/*`, `weep/tests/*`, `weep/coverage/*` now answer in a web workspace.

## Status

### Step 1: JavaScript, TypeScript and TSX at rungs 0 and 1 (M11)

Built as M11's proof (`docs/roadmap.md`, M11): the grammars on Fleet's keys, vtsls (else
typescript-language-server) and ESLint's server on one file, each running the project's own
TypeScript where it has one; the file icons and `complete-statement`. Type acquisition is off.
Left: the TypeScript 7 server as a choice (decision 1); the TypeScript version shown nowhere;
`complete-statement` always ends with `;`.

### Step 2: Prettier, Stylelint, ESLint's fix (`docs/web/format.md`)

Built: the "On reformat" rows of Fleet (`prettier.mode`, `prettier.applicableFilesGlob`,
`prettier.specificBinary`, `nodejs.editor.formatOnSave.eslint.*`,
`nodejs.editor.formatOnSave.stylelint.*`), the steps in WebStorm's order, a selection reformatted
by Prettier's range alone, a timeout of 5 s a step. The CLI's start was measured: Prettier's
median 132 ms, Stylelint's 304 ms on a quiet machine. With the CSS server's row, a style sheet's
plan is the server, then Stylelint. Left: the rows not seen on a screen; Fleet's sub-headings
and its "run on save" line under each mode not drawn; the mode's JSON values and the third
choice's label not known; a range through a server; Prettier on paste; ESLint's step skipped
on a save before its server is ready; Windows.

### Step 3: HTML, CSS and JSON (`docs/web/markup.md`)

Built: four grammars with layers (a `<style>`'s CSS, a `<script>`'s JavaScript, a `type` or
`lang` attribute's language), their colours on Fleet's keys set against Fleet's screen by eye,
folds, symbols, comment marks by the language at the caret (`comment-line` in a language with
block marks alone sets the line between them, as Fleet does); the three servers with what each
needs to work (settings sections answered as objects, the JSON server's pushed); colours as
underlines; links followed by `go-to-declaration`; the schema answers. Random-edit tests hold
the incremental trees and layers equal to a fresh parse, and the highlight equal to
tree-sitter-highlight's own walk. Left: closing a tag and linked editing while typing (need a
hook on typed text), a colour picker, Emmet, folding and selection ranges from the servers, a
Settings row for the schema key, the unanswered `textDocument/diagnostic` request, class and id
links between HTML and CSS, three colours that differ from Fleet's (the doctype, an entity, a
bare number in a function).

### Step 4: `package.json` (`docs/web/package.md`)

Built: Node.js as the second toolchain kind (found in the folders of nvm, fnm, Volta, asdf,
mise, n and nvm-windows and on `PATH`, pinned by `.nvmrc`, `.node-version`, `.tool-versions`,
`mise.toml`, `volta.node`, `engines.node`; Fleet's words "Select Node.js Interpreter..." and
`nodejs.interpreters`); the package manager detected from `packageManager` and the lock files;
Fleet's `npm` and `node` rows; npm's kind of project behind the common build tool's tool (the
package, its scripts, the workspaces' members), the tab named by the build tools present; the
scripts as run icons; the version help (hints, findings, the bump, completion) from what is
installed and locked, and from the registry only with the key on. Left: Fleet's
`run/run-anything/npm run` (its form unseen); `nodejs.terminal.addNodeModules`; a
`package.json`-only workspace shows no Node.js item; the version managers' layouts recalled,
not checked against an install; a shim's version shown unknown; the install into WEEP's folder
runs `PATH`'s `npm`; `npm install` and `npm outdated` routes; Yarn Plug'n'Play, `bun.lockb`,
`overrides` and the like; a custom registry looks nothing up.

### Step 5: tests (`docs/web/tests.md`)

Built: four reporters of WEEP's own (Vitest and Node's as ES modules, Jest's and Mocha's as
CommonJS) speaking one protocol on standard output, its reader, the fallback to each runner's
own report, the rows' commands with anchored name patterns (Vitest's by its version, a group's
kept from a longer sibling's tests by a look-ahead), detection of a file's runner, the gutter
icons from the syntax tree, rerun failed, a failure's expected and actual for Show Difference,
the runners' own coverage. The seam gained a failure event and the source-file questions.
Left: the last result on a gutter icon (as for Rust); snapshot updates; `npm test` or
`npx vitest` in a row not followed as a test run; Rerun Failed narrows by name only; titles
holding ` › ` split there; a call with a named callback gets no icon; Jest on ES modules,
runners older than those tried, Node 20 and 22.

### Step 6: debugging (`docs/web/debug.md`)

Built: the session tree in `weep-dap` (a child session per Node process, a thread each, the
ids carried above bit 40, breakpoints to every session, stops one at a time); js-debug as a
server on a Unix socket; its install from the pinned release; Fleet's `node`, `nodeAttach` and
`browser` rows with WEEP's own `weep.port`, `weep.host`, `weep.webRoot`; source maps through
js-debug's `__workspaceFolder`; attach by process id with the check that the inspector port
answers for that process; the step filter; the adapter started off the main thread. 17 tests
against the real js-debug, a headless Chromium among them. Left: on Windows the server is a
TCP port any local user can reach and nothing reaps what it starts (B5, B6: both need code
that cannot be built here; `debug.md` says what would close them); set variable; js-debug's
rich output as text; `skipFiles` in a live session; breakpoints in `.html` and `.vue`; Node's
"Debugger attached." in the run tab; the attach-by-id test's flake with four threads.

### The wiring (`docs/web/wiring.md`)

Done: every web process under one Node; every web type debugged (`npm`, test rows and
`node --test` as their command line under Node; tested against the real js-debug, a Vitest
test stopping in the runner's fork and a Jest test); the coverer moved into `weep-npm` as
npm's build tool's coverage, so `weep-cargo` no longer depends on `weep-run`; `package.json`'s
manifest help and JSON server side by side; a style sheet's reformat starting with its server's
formatting. No `// web pack merge:` stand-in is left.

### Step 7: the frameworks (`docs/web/frameworks.md`)

Built and closed on 2026-12-09. The owner's ten decisions of 2026-12-09 and the facts per server are in `frameworks.md`. The
base lane built every shared change on 2026-12-09: the language rows and server rows, the
servers' new fields (a TypeScript plugin, the relay, the tsdk, files told of, watched files,
settings sent whole, markers by dependency, file name and style sheet text), the three
grammars (each `parser.c` generated again from its pinned upstream and found the same), the
relay, plugins and tsdk in `weep-lsp` with a real-server test per framework, several servers'
answers in the workspace (completion together, hover and declaration in turn, colours
together), the icons. Each framework has a working minimum. Then the four lanes, each in its
own files and record: **Vue** (`vue.md`: the template's colours measured against Fleet, a
TypeScript layer per directive value, the hybrid mode against the real servers, the Vue
server's pulled diagnostics, find usages from every server), **Tailwind** (`tailwind.md`:
`tailwindcss.languageServerPath` from the user's own settings, watched files through WEEP so
it runs no `watchman`, colours asked again as projects build, colour swatches in completion),
**Svelte** (`svelte.md`: blocks, runes and directives on Fleet's keys, every `{…}` a quiet
TypeScript layer, the nine settings sections pushed, a script file's unsaved text told) and
**Astro** (`astro.md`: components and directives on Fleet's keys, its expressions as TSX
layers, the server in all three parts, its two warnings said once in WEEP's words, completion
matched per item's own edit). Two reviews followed: the start rules and the quiet rule
(Tailwind's marker read strictly, markers off the main thread, servers stopped when their
reason goes, watched files by the registered watchers) and requests and settings (find usages
waiting for every server, the dead proxy in Volar's environment from the first open, what
tsserver loads read from the user's own settings only). **The closing pass**
(`frameworks.md`, "The closing pass"): the quiet test against `f8177b5` with every framework
server on `PATH` gave both builds the same verdict on all 335 shots and the same programs, no
framework server, `node`, `sh` or `watchman`; the pixel differences are the toolbar's sizes,
`target/` and `Cargo.lock` shown by the folder look, and the Settings group search; the six
scenes were seen in both skins. Nothing found to fix.

**Two departures** (step 7's decisions 3 and 4): Prettier's and ESLint's default globs take
`.vue`, `.svelte` and `.astro` where Fleet's page shows `{**/*,*}.{js,ts,jsx,tsx}`, as
WebStorm's do; and Vue's and Astro's servers are given a proxy no one listens on (`weep.http`),
so a component naming an `https:` file fetches nothing unless the user's own
`weep.json.schemaDownload.enable` is on.

## The review (2026-12-08) and its fixes

Three independent read-only reviews of the branch found 26 points, in two lanes; each was
checked against the code before it was fixed.

- **A1, the clean room.** The format lane had read value types, defaults and labels from Fleet's
  settings class files with `javap`, and the debug lane named "the task classes of its
  JavaScript plugin" as a source. Both withdrawn (`544e6eb`): the keys stay where Fleet's
  `documentation.yaml` gives them, the defaults and labels are those Fleet's own page shows
  in the forms pass' shots, the mode's JSON values are marked an estimate, the third choice's
  label is WEEP's, and no run.json field depended on the classes.
- **The reformat** (`8a5a363`, `7d0f844`): a CRLF file no longer written with `\r\r\n` after a
  tool (A2); a reformat while a save's steps ran no longer loses the save (A3); a save whose
  step timed out no longer writes a file a "Save changes?" dialog holds (A4); a CLI tool runs
  in a process group of its own, killed whole, and the run waits on no pipe a grandchild holds
  (A5). Then a save with no formatter to run is written at once again, as before.
- **`package.json` and the JSON server** (`b92b83b`, `72865a0`): the help's findings kept when
  the server starts or stops (A6); a late server completion dropped (A7); the public registry
  asked about nothing another registry, Yarn, Bun or the workspace owns, and no lock file read
  above the workspace (A12).
- **Quiet and the network** (`72865a0`, `c598e5d`, `bacd8d3`, `01cd3e3`): schema downloads and
  type acquisition only from the user's own settings (A10); a shim left unrun by the Node.js
  probe, with a timeout (A11); no JSON server for a file outside the workspace (A15); no test
  installing from the network unless asked (A16); the registry rows shown only where their
  build tool is (A13); the debug refusal no longer naming the web types in every workspace
  (A14; its second half, the types of the languages present, came in the closing pass).
- **Correctness**: a partial `>` range no longer admits pre-releases (A8); a Vitest group's run
  icon no longer runs a sibling group's tests (A9).
- **The debugger** (`9fbe0dc` to `759781d`, merged in `85c7dfe`): every process a test starts
  killed when the test fails, so none is left with Node's inspector open (B1); the adapter
  started off the main thread (B2); an installed js-debug found when Node comes only from the
  workspace's toolchain (B3); an attach by process id refused when the inspector port answers
  for another process (B4); a private Unix socket under `/tmp` where the usual folders' paths
  are too long, instead of TCP (B5 on Unix); two install clicks at once both ending installed
  (B7); a child's ids that do not fit routed through aliases (B8); a launch shown with the
  launch icon (B9); a stop between a file's new breakpoints and their answer still named, and
  an old answer never taken for the new list's (B10). Left: B5 on Windows and B6 (above).

## The closing pass

Done on Linux on 2026-12-09; the record, with the full table of what was seen per surface and
skin, is `docs/web/closing.md`.

- **The quiet test**: `quiet.py` on 46 scenes (all but `web-markup`), 335 shots a build, under
  `strace -f -e trace=execve`, the pack against `c1e3df4`, the commit before it. The
  `compare.py` verdict is the same on every shot for both builds (and the same as the databases
  pass on the 325 both share); 261 shots are pixel-equal, the rest differ by fixture paths,
  timing, process ids and the bell where a scene opens the project's own JSON file. Both builds
  start the same programs; no `node`, `npm` or server. One leak found and fixed: opening
  `.fleet/run.json` (Edit Run Configurations) showed the missing JSON server's notice, or
  started the server (`1579cb4`: no server for files in `.fleet/`).
- **The traces**, with every web tool, node, npm and js-debug on `PATH`: a Rust-only workspace,
  and one with a `.json` file never opened, start cargo, rustc, rust-analyzer and git alone; one
  with the `.json` file opened adds the JSON server. **For the owner:** that last one is the
  admission rule read literally (a file of the language is in the workspace and open).
- **Fixed there**: the debug refusal names the debugged types of the languages present, plus
  `command` (A14's second half, `a3a6401`); rename with a server that has no `prepareRename`
  (the HTML and CSS servers; `821a924`); a hover's Markdown image left out of its lines
  (`9f7f840`); the Coverage tool saying when a run measured no file (`2bc6bf0`).
- **Seen, Fleet skin**: the npm tool and its Debug; a `node` row debugged from Run & Debug;
  hover, quick evaluate, the console and Breakpoints without the panic row; a browser session
  on 127.0.0.1; `package.json`'s hints, problems and completion beside the JSON server; the On
  reformat and npm lookups rows (absent in a Rust workspace); a range reformat, a CRLF file
  through Prettier kept CRLF, a save while typing; HTML completion, hover, rename and Symbols;
  CSS completion and rename; Jest, Mocha and node:test in the Tests tool; Coverage on a Vitest
  project; the Toolchains selector with a pinned `.nvmrc`. **Tui skin**: the npm tool,
  `package.json`, Toolchains, the Settings rows, a debug session, the console, Breakpoints,
  Tests, Coverage, the HTML rename and Symbols.
- **Not looked at**: "Starting…" (the session ran within 150 ms); in the tui skin the hover, a
  browser session, the formatters and CSS; CSS hover, JSON completion and hover, SCSS, Less,
  Stylelint in the app; the missing adapter's install; attaching to a Node process; watches;
  hand-written test rows; the light theme.
- **Step 7's own closing pass** (2026-12-09, after the frameworks were built) is recorded in
  `docs/web/frameworks.md`, "The closing pass".

## What was seen

On Linux under `tools/fleet-probe/xprobe.py` (Xvfb, scale 2, scratch config, a scratch `HOME`
and npm cache where npm or node ran), 2026-12-08 and 09. "Tested" means the library or a plain
function is tested and the surface was not looked at.

| Surface | Fleet skin | tui skin |
|---|---|---|
| Reformat Code with ESLint's fixes, then Prettier's layout by `.prettierrc` | Seen | The reformatted text the same; nothing drawn |
| A save with `editor.formatOnSave` running Stylelint on a `.css` file | Seen | Not seen |
| A tool's failure said once (the bell's count) | Seen | Not seen |
| The "On reformat" rows, a range reformat, a save while typing | Not seen | Not seen |
| A page's colours, a style's CSS and a script's JavaScript by their own grammars | Seen | Seen |
| The file marks of HTML and the style sheets | Seen | Seen |
| The HTML server's problems in a page (the style's, the script's) | Seen | Seen |
| A colour's underline in the colour | Seen | Seen |
| `comment-line` inside a `<style>`, the crumb | Seen | Not seen |
| `go-to-declaration` on an `@import` | Seen | Not seen |
| A missing markup server: one notification after two files | Seen (the bell's count) | Not seen |
| Completion, hover, rename, usages in HTML, CSS and JSON; a schema fetched; the Symbols rows | Tested against the real servers | Not seen |
| A script's run icons, menu and run in a run tab | Seen | Icons seen |
| Hints and findings from `node_modules` and npm's cache | Seen | Seen |
| The Node.js status item and the "Toolchains" selector | Seen | Seen |
| The npm tool: the chooser's row, the tab, the tree, the note; a script run from it | Seen | Tree seen |
| Goto's "Jump to npm Tool", "Refresh npm Projects"; completion of a name and its versions | Seen | Not seen |
| A workspace with both manifests: "Cargo and npm" | Seen | Not seen |
| A Rust-only workspace: no Node.js item, no `node` or `npm` under strace | Seen | Not seen |
| Test calls' run icons; a group run from its icon, the Tests tool's tree and failure | Seen | Seen |
| Show Difference on a failed assertion | Seen | Not seen |
| Jest, Mocha and node:test in the app; Rerun Failed; the fallback's note | Tested with the real runners | Not seen |
| A `node` row debugged: the stop, the thread `main.js [pid]`, frames, scopes; a fork's second thread; Stop leaving no process | Seen | Not seen |
| A Vitest test and an npm script debugged from their icons, stopping in the fork and in `main.js` | Seen | Not seen |
| "Memory" not found in Goto's Actions in a JavaScript-only folder | Seen | Not seen |
| A browser session, the attach dialog on a node process, the missing adapter's notification and install | Tested (a headless Chromium, the install's archive) | Not seen |
| The npm tool's Debug row, `package.json`'s completion beside the JSON server, Coverage on a web project, the registry rows' presence | Tested | Not seen |
| macOS, Windows | Not seen | Not seen |

Against Fleet (the markup lane, Fleet 1.48 offline under `xprobe.py`, by eye): the style
sheet's colours agree but a bare number inside a function; the page's agree but the doctype
and an entity; Fleet colours a `<style>` and a `<script>` by their own languages without Smart
Mode, as WEEP does; `comment-line` sets a CSS or HTML line between the block marks, with other
columns than WEEP's, and moves the caret down, which WEEP's does not. `docs/fleet-probe.md`,
"The web pack", has the rest.

## Where a lane's document is behind the code

The lane documents were written before the wiring and the review; where they and the code
disagree, the code is right:

- `tests.md` names `crates/weep-cargo/src/runner_cover.rs`: the coverer is
  `crates/weep-npm/src/cover.rs`, and `weep-cargo` does not depend on `weep-run`. Its "Left"
  items "Debugging a test" and "The Coverage tool waits for the merge" are done.
- `package.md`, "What makes the tools show", says Coverage stays away from npm's kind: npm's
  build tool measures coverage now, so Coverage shows where JavaScript is present with it. Its
  "Left" item on debugging (no Debug action on a script) is done.
- `debug.md`'s "Left" items on the `npm` and test rows' Debug and on the refusal naming the
  web types in every workspace are done (the second by review A14's first half); `js.rs`'s
  `node` is no longer a stand-in.
- `format.md`'s `node_program` is `node_runtime`, the workspace's Node.js toolchain.
- `wiring.md`, "Left": a `package.json` whose server starts after the first survey no longer
  keeps the parser's errors in the help's list (review A6).

## Left

Each step's own "Left" is in its section above and at length in its lane's document. Across
the pack:

- The tui skin: not seen for the hover, a browser session, the formatters or CSS (the closing
  pass).
- From the closing pass (`docs/web/closing.md`, "What is left"): a js-debug session left
  unstarted and unsaid under a long `TMPDIR`; settings search does not find the lookups rows
  by "lookups"; the browser's order seen only in its unit test. The pass' six other points
  were fixed afterwards ("The leftovers fixed" there): coverage measures the project of the
  configuration it runs, js-debug's thread rows show no `tid=`, a browser is taken from
  `PATH` in its order after the row's own choice, test calls are named in the Symbols tool,
  settings search finds a group by its title, and the `+` chooser sorts "npm" by its name.
- macOS and Windows: nothing of the pack run there. On Windows the debug server's port and its
  reaping (B5, B6), a formatter's leftovers once the tool has exited, `npm.cmd` in the server
  install.
- The ids that named cargo for something common: renamed on 2026-12-09, the old ones kept as
  aliases (`weep/cargo/*` is `weep/build/*`, `layout.json`'s `cargoFeatures` is
  `buildChoices`); `weep.cargo.registryLookups` stays, crates.io's alone beside npm's key
  (`docs/weep-ids.md`). The tab and Goto's titles name the build tools present.
- Step 7 (`docs/web/frameworks.md`, "Left", and each lane's record): Svelte's colours and
  Tailwind's surfaces not measured against Fleet; rename, links and inlay hints still go to
  the first server on a file; vtsls' names among a Vue template's tag completion; the project
  checkers (decision 10).

## Out, and why

- **What needs WebStorm's engine**: the refactoring dialogs (Change Signature, Pull Up and Push
  Down, Extract Superclass, Introduce Parameter and Field, Safe Delete), about 110 of its 157
  intentions, the inspections that need its model of untyped JavaScript, method hierarchy,
  return-type hints along call chains. The servers give what they give.
- **The formatter's 250 options and the rearranger**: Prettier stands in, else a server's
  formatter (decision 5); WebStorm's own Reformat Code gave Prettier's output byte for byte.
- **Live Edit, hot swap and profiling** in the debugger: they need a DevTools Protocol client
  of WEEP's own.
- **Remote, WSL and Docker runtimes** (the probe's "large, defer"); **downloading Node.js**
  (rule 4); **Bun and Deno as runtimes** (Bun is a package manager here).
- **Karma, Protractor, Nodeunit, Playwright, Cypress, Cucumber.js**: no Fleet type and not in the
  roadmap's step. **Watch mode in the Tests tool**: it reads runs that end.
- **Grunt and Gulp task trees; vulnerability checks** (WebStorm's are a JetBrains service);
  **lookups in a custom registry** (they would mean reading tokens).
- **Angular** (decision 7: its server needs a TypeScript 6 beside it); **Figma and the Chrome
  connector**, WebStorm's own.

## Not taken yet

From the probe's tiers, neither built nor out: project-wide TypeScript errors from
`tsc --noEmit`; the colour picker; postfix templates and surround-with beyond what the server
sends; class and id links between HTML and CSS; the SchemaStore catalog; snapshot updates;
`npm outdated` and "Run 'npm install'"; the HTTP client and a static preview server (the
roadmap's Services); the project checkers `vue-tsc`, `svelte-check` and `astro check` (step 7's
decision 10).
