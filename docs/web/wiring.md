# The web pack, wiring: the five lanes put together

The five lanes (`format.md`, `tests.md`, `markup.md`, `package.md`, `debug.md`) were built in
parallel and merged on `web`; each left stand-ins marked `// web pack merge:` and notes "for
the merger". This document records how each was wired, what was decided and why, and what is
left. Settled before this step (the merges' own commits): every web run type (`npm`, `node`,
`nodeAttach`, `browser`, `vitest`, `jest`, `mocha`) is the JavaScript row's in
`weep-lang/src/table.rs`, one row a type; the test runners are on the four web rows; those rows
have `toolchain: Some("node")` and `adapter: Some("js-debug")`; a `node` row passing `--test`
is built by `testing::web::row_command`, any other `node` or `npm` row by `weep-run`'s
`node.rs`.

No `// web pack merge:` marker is left in the code.

## 1. One Node

Every web process starts under the workspace's Node.js toolchain (the chosen or pinned one,
`weep_toolchain::node`), with its environment (its `bin` first on `PATH`), not only its
program:

| Process | How |
|---|---|
| Prettier, Stylelint (`weep-format`) | `weep_format::node_runtime(root)` (was `node_program`) is `weep_toolchain::node::runtime`; `Request::with_env` sets the runtime's variables on the tool's process, a script's and a program's alike (a `.cmd` or a wrapper finds the same `node` on `PATH`). `weep-format` now depends on `weep-toolchain`. |
| The test runners (`weep-run`) | `testing::web::node_program` stays the bare `node`, on purpose: `Run::spawn` and the coverer start every process through `weep_toolchain::command`, which replaces a bare `node` with the toolchain's and sets its `PATH`, as for `node.rs`'s rows. A bare name keeps the run tab's command line reading `node …`. |
| js-debug's server (`weep-dap`) | `Server::start` starts the adapter through `weep_toolchain::command` in the debuggee's folder, so the server, and every debuggee it starts, inherits the toolchain's `PATH`; a server run by `node` (the release in WEEP's folder) runs on `js::node(dir)`. |
| The debuggee (`weep-dap`, the app) | `js::node(dir)` is `weep_toolchain::node::runtime(dir)` (was the `node` on `PATH`): a `node` row's `runtimeExecutable`, and the `node` that runs `process._debugProcess` before an attach by id. A command line debugged under Node (below) has its bare program resolved by `weep_toolchain::resolve` and the toolchain's `PATH` set unless the row sets its own. |

Dependency direction: `weep-toolchain` depends on nothing of WEEP's; `weep-run`, `weep-dap`
and now `weep-format` depend on it. No cycle.

## 2. Debugging npm scripts and tests

`js_debug::debug_command` ("debug this command line under Node") is no longer dead code.
`js_debug::start`, which `pack::debug_start` hands every row of the JavaScript row's types,
now debugs:

- `node` (without `--test`), `nodeAttach`, `browser`: js-debug's own launch and attach, as the
  debug lane built them;
- every other type (`npm`, `vitest`, `jest`, `mocha`, and a `node` row passing `--test`):
  the command line a run of the row starts (`RunConfig::command`: the package manager and its
  script, the runner's entry with the anchored name pattern and the file), under Node.
  js-debug's bootloader in `NODE_OPTIONS` gives every Node process of it a session, so the
  runners' workers (Vitest's pool of forks, Jest's workers) and an npm script's `node` stop
  at breakpoints. What the run would refuse (a runner not installed) is the debug's refusal.

So every Debug entry the types show starts something: the Run & Debug popup's Debug button
and rows (`run_popup::debuggable`, `debug_button`), a test's gutter icon (`run_icons.rs`,
`source_rows`), the Tests tool's Debug (`Runner::debug_one`'s row), a script's gutter icon
and its row in the build tool's tool. With js-debug missing, each says so with the install
link, as for any adapter.

The npm side (`weep-npm/src/project.rs`): a script's row has a Debug action beside Run
("Debug '<script>'"), `launch` answers `debug` with the same `npm` row, and `Launch::debug` is
true there and in `places` (the debugger debugs what the row runs). `run_icons::place_icons`
still asks `pack::debuggable` too.

Tested: `js_debug`'s `the_other_web_rows_are_debugged_as_their_runs_command` (an `npm` row,
a `vitest` row with its pattern, a `node --test` row, a `jest` row whose runner is missing);
`pack.rs`'s `the_web_rows_are_debugged_by_their_own_adapter` (every web type has a start);
`weep-npm`'s project test (the Debug action, its launch); `run_icons`' places test; and
against the real js-debug 1.117.0 (`weep-dap/tests/js.rs`):
`a_vitest_test_stops_in_the_runners_fork` and `a_jest_test_stops`: the command line the row
makes, a breakpoint in the test file, the stop in the file at that line, a value evaluated.

## 3. `js_debug::folder_and_environment`

It no longer poses as a `command` row. `RunConfig::place(root, env_file, default_cwd)`
(`weep-run/src/config.rs`) is the part of `RunConfig::command` every type shares
(`workingDir`, `environmentFile`, `environment`, Fleet's variables), factored out of it;
`command` calls it, and `js_debug` calls it for the `node`, `nodeAttach` and `browser` rows.
A `node` row's own fields come from `weep_run::node::node_fields` (item 7), the lists split as
a shell splits them, like a run's (they were split at spaces).

## 4. Coverage

`runner_cover.rs` moved from `weep-cargo` to `weep-npm` as `cover.rs` (with its tests, the
real runners' among them), and is `NPM.coverage`. The common Coverage tool now reaches a
`package.json` project as it reaches cargo's: `Rung::Coverage` is had where JavaScript is
present with its build tool, `weep/coverage/*` answer there, and `coverage_target` picks the
npm project of the active file (`pack.rs`'s test changed accordingly). `weep-cargo` no
longer depends on `weep-run`: that dependency was the coverer's alone.

## 5. `package.json`: the manifest help and the JSON server

Decided: the manifest help answers where it has something to say, the JSON server elsewhere
and beside it.

- **Completion.** The manifest's lane is still asked first. Where its helper has no plan at
  the caret (outside the dependency tables) and a server of the file's language runs on the
  file, the server is asked (`Workspace::complete`). The view remembers that its last list
  was the server's (`ManifestState::served`), so an accepted or resolved item of it goes to
  the server; the manifest's own items stay the help's. A server's answer that arrives after
  the view's newest completion went to the help is dropped (review A7). `Cargo.toml` has no server: nothing
  changes there.
- **Problems.** The help's findings are kept as a source of their own
  (`set_diagnostics_from("weep-manifest-help", …)`) beside the server's, and no longer clear
  the server's state: before, each survey wiped the JSON server's problems and tokens, and
  each publish of the server wiped the findings. Where no server runs on the file the parser's
  errors go into the help's list as before (`Cargo.toml` unchanged); once a server starts on
  the file the findings are handed over again without them, and when it ends or Smart Mode goes
  off they are put back (review A6). `Document::set_diagnostics`
  had no other caller and was removed.
- **Fixes** of problems stay the help's (`ProblemFixes`, the problem card): the JSON server
  offers no code action for its own problems.
- **Hover** was already the server's (not intercepted).

Not tested on a screen; `completion_lane`'s test is unchanged, the fall-through is in gpui
code.

## 6. Formatting and CSS

Nothing to rewire: step 1 of a reformat is "the first server on the file that provides
`textDocument/formatting`", and the CSS server's row (lane `markup`) has `provideFormatter`,
so a style sheet's plan is now `server`, then Stylelint (WebStorm's order), Prettier standing
in for the server only where its glob takes the file. `plan.rs`'s test says so.

`weep_lang::present` and `weep_format::present` agree on what shows the "On reformat" group:
`find.rs`'s `the_rows_show_where_the_languages_they_format_are_present` checks it for the
seven languages Fleet's default globs format (`.js`, `.jsx`, `.ts`, `.tsx`, `.css`, `.scss`,
`.less`). Kept separate, not one calling the other: the rows' globs are Fleet's and decide
whether a tool runs; a workspace of only `.mjs` or `.cts` files has JavaScript or TypeScript
present but no file a default glob takes, so no tool runs there and the group stays hidden
(a user widening a glob does it in `settings.json`).

## 7. The `node` row's fields, parsed once

`weep_run::node::node_fields` reads Fleet's `file`, `nodeOptions`, `appOptions` and
`nodeExecutablePath` (Fleet's variables expanded); `node_line` (a `node` row's run),
`testing::web::row_command` (the test rows' and `node --test`'s) and `js_debug` (a `node`
row's launch) all use it. `node::words` and `node::split_words` are the one reading of a list
field (an array, or a string split as a shell splits it); `testing::web::words` and
`split_words` are now those. `node::passes_test` is public and checks the type too; the
coverer and `js_debug` ask it. The working folder stays each row kind's own: a test row's
default is its project's folder (the nearest `package.json` above the file), an `npm` row's
its `packageFile`'s, a `node` row's the root, all through `RunConfig::place`.

## 8. The rest of the lanes' notes

- `tsconfig.json`/`jsconfig.json` as `jsonc`: nothing in the code compares a language id with
  `"json"` for them (the file icons and the tui skin take both ids; the snippet files' naming,
  `weep-settings::snippets::language_id`, is by extension and names snippet files, not
  documents).
- The new `Server` fields (`push_settings`, `optional`) and `Kind` fields (`noun`,
  `list_key`, `follows_pin`) are filled in every literal (the workspace builds).
- `BuildTool::places` is filled for both build tools.
- Prettier before the servers' formatters for HTML and JSON (lane `markup`'s note): Prettier
  stands in for the server wherever it runs; its default glob does not take them.

## Seen on a screen

`xprobe.py`, the Fleet skin, display 187, scratch config, js-debug 1.117.0 (nixpkgs) on
`PATH`, Node 24.22.3 (the toolchain item read "Node.js 24.22.3"), a fixture with
`package.json` (`"start": "node main.js"`, `vitest` in `devDependencies`), `main.js`,
`test/util.test.js` and `node_modules` linked to the scratch runners, 2026-12-08:

- `util.test.js`: run icons on `describe` and `it`; the `it` icon's menu reads "Run 'adds'",
  "Debug 'adds'". Debug with a breakpoint on line 6: the Debug tool opened, the threads read
  `vitest.mjs [pid]` and `forks.js [pid]` (Vitest's fork, a child session), the stop on line
  6 highlighted, the variables' scopes listed, the run tab "adds" showing Vitest's banner.
- `package.json`: the script's icon on `"start"`, its menu "Run 'start'", "Debug 'start'".
  Debug with a breakpoint in `main.js` line 2: threads `npm [pid]` and `main.js [pid]`, the
  stop in `add` on line 2, `main.js` brought forward.
- Found on the way, fixed: a debug start that failed before its first session (the adapter
  ended early) panicked on the `Client`'s drop (`tree.rs`, an index into no sessions); it is
  now a notification. Two harness artifacts, not WEEP's: a nix-shell's `TMPDIR` gone once the
  shell ended, and a `TMPDIR` too long for js-debug's own Unix socket (`listen EINVAL`); the
  look ran with a short `mktemp -d` `TMPDIR`.
- Seen and left: js-debug prints "Could not read source map" for npm's own files into the
  run tab (stderr) when an npm script is debugged; frames inside Vitest read `<anonymous>`.
  An Alt+click on a run icon sent by `xdotool` started nothing in the scene (the menu's
  Debug row did); not looked into.

## Left

- **Not seen on a screen**: the npm tool's Debug row, `package.json`'s completion beside the
  JSON server, the Coverage tool on a web project, the tui skin.
- A server's completion in `package.json` only shows where the file's server runs and the
  schema key gives it something to say (with `json.schemaDownload`-like lookups off, the JSON
  server offers little there).
- A `package.json` whose server starts after the first survey keeps the parser's errors in
  the help's list until the next edit; the server's syntax errors may show twice meanwhile.
- The debug lane's refusal sentence still names the web types in every workspace.
- `workspace/smart/install.rs` still runs the `npm` on `PATH`, not the toolchain's (package
  lane's "Left").
- The tables (`docs/weep-ids.md`, `docs/fleet-probe.md`, `docs/tui-skin.md`, `CLAUDE.md`'s
  layout, the roadmap) are not folded here.

## Tests run

S is a scratch folder; `WEEP_TEST_NODE_MODULES` names a scratch `node_modules` with `vitest`,
`@vitest/coverage-v8`, `jest`, `mocha` and `c8` (installed with a scratch home and npm cache,
`tests.md`'s line). Every run sets `WEEP_CONFIG_DIR`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`,
`XDG_CACHE_HOME`, `XDG_RUNTIME_DIR` and `npm_config_cache` to scratch folders.

```sh
cargo test --offline -p weep-run -p weep-cargo -p weep-npm -p weep-format
cargo test --offline -p weep-dap --test js --no-run
nix-shell -p vscode-js-debug typescript --run 'HOME=$S/home target/debug/deps/js-<hash>'
nix-shell -p prettier stylelint --run 'HOME=$S/home target/debug/deps/weep_format-<hash>'
nix-shell shell.nix --run 'cargo test --offline -p weep'
nix-shell shell.nix --run 'cargo test --offline --workspace'
```

## Review fixes (2026-12-08)

- **A14.** The debug refusal for a type WEEP does not debug listed every type WEEP debugs, the
  web types among them, in a workspace of any language. It now names the row's type alone
  ("WEEP does not debug 'gradle' configurations ('build all')"); `pack::debug_types` went.
  Listing the types of the languages present needs `workspace/debug.rs` to pass the presence,
  which the debugger's fixes own: **left** to the merge.
- **A13, A15**: `package.md` and `markup.md`, "Review fixes" and "What starts a server".
