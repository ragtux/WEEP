# Web pack, lane `tests`: the test runners

Built 2026-12-08 and 09 on Linux. This is the record of step 5 of the web pack
(`docs/roadmap.md`, "The packs", entry 3: "WEEP's own small reporter for each runner (Vitest,
Jest, Mocha, node:test), shipped with WEEP and passed to the user's test run as WebStorm
passes its own, since the runners' own outputs are uneven, with those outputs as the fallback;
the gutter icons from the syntax tree"). The merger folds it into the pack's document.

Sources: the WebStorm probe (`../jetbrains-probe/webstorm/reports/`: `00-synthesis.md`,
decision 3; `02-run-tools.md`, section 4; `live.md`, section 9), for behaviour only; the
runners' public reporter interfaces and their own behaviour, checked by running them (the
versions are under "Tested against"); Fleet's `documentation.yaml` for the run.json types
(`tools/fleet-probe/out/documentation.yaml.md`, `fleet.plugins.javascript.frontend`). No
JetBrains reporter script was read: the four reporters are WEEP's own, written from what each
runner documents and from what the runs printed.

## What was built, and where

| File | Owns |
| --- | --- |
| `crates/weep-run/src/testing/web.rs` | The four runners (`VITEST`, `JEST`, `MOCHA`, `NODE_TEST`) behind the M12 seam: which commands each takes, a row's command (`row_command`), the plan (`WebPlan`: the reporter passed, the rerun of the failed tests, the fallback), the name patterns, the gutter's rows (`claims_source`, `from_source`), the row that debugs one test, the reporters compiled in and written out (`install_reporters`), the coverage form of a run (`covered`), the row of a whole project (`whole_project`), `node_program` |
| `crates/weep-run/src/testing/web/reporters/*.{mjs,cjs}` | The four reporters, one a runner |
| `crates/weep-run/src/testing/web/protocol.rs` | The protocol's description and its reader (`ProtocolReader`) |
| `crates/weep-run/src/testing/web/fallback.rs` | The readers of the runners' own outputs (`JsonFileReader`, `MochaStreamReader`, `TapReader`) |
| `crates/weep-run/src/testing/web/detect.rs` | Which runner a project has, from its files |
| `crates/weep-run/src/testing/web/tests.rs` | The tests against the real runners, and the plain ones |
| `crates/weep-run/src/testing/{runner,event,tree}.rs` | The seam, widened (below) |
| `crates/weep-run/src/config.rs` | `RunConfig::command` hands `vitest`, `jest`, `mocha` and `node` rows to `row_command` |
| `crates/weep-syntax/src/testcalls.rs` | `describe` / `it` / `test` calls read off the tree (`SyntaxTree::test_calls`), a file's imports (`SyntaxTree::imports`) |
| `crates/weep-lang/src/table.rs` | The web rows' `test_runners` and `run_types` |
| `crates/weep-cargo/src/runner_cover.rs` | `COVERER`: a coverage run by the test runner itself, lcov into the common `Coverage` |
| `crates/weep/src/run_icons.rs` | `source_owner`, `source_rows`, `RunIcons::from_source`: test calls as run icons |
| `crates/weep/src/workspace/test_icons.rs` | Keeps a document's test icons up: at open, 250 ms after an edit, at a save |
| `crates/weep/src/document.rs` | `source_icons`: the syntax tree's icons, shown where no server gave any |

The app's Tests tool (`test_tool.rs`, `workspace/tests.rs`) is unchanged: it names no runner,
and a JavaScript run goes through it as a Rust one does.

## Decisions

1. **The protocol goes over the run's standard output**, one line a record: `##weep-test:`
   and a JSON object. The synthesis said "over a socket"; this is why not. Standard output is
   the one channel that is there on every platform without WEEP opening anything: a child
   gets descriptors 0 to 2 on Windows and no others through Rust's `Command`, a socket needs
   a listener and a reader thread per run and a port or path handed to the runner, a file has
   to be polled and has no end. It needed nothing new in `weep_run::Run` or the seam's
   `Reader`, and the records keep their order against what the tests print. What it must
   survive is the runners' own handling of output, and it does (checked by running each):
   Vitest and Jest rewrite `console` in the workers that run tests and print through
   `process.stdout` in the main process, where the reporter lives and writes descriptor 1
   with one synchronous `fs.writeSync` a record; Mocha's reporter lives with the tests and
   writes the same way; Node's runner hands a reporter's lines to the destination itself
   (`--test-reporter-destination=stdout`). A record that follows text on its line (a test
   that printed without a newline) is found after the text, which goes to the console; a line
   that is no record goes to the console as it is. Not covered: a test that itself prints
   `##weep-test:` and JSON is believed.
2. **The reporters ship inside the binary** (`include_str!`) and are written into
   `test-reporters/` under WEEP's cache folder at a runner's first run in a window
   (`Runner::setup`), as libtest's helper script is; a file that is already right is left
   alone. They are passed by path: `--reporter=<path>` (Vitest, Mocha), `--reporters=<path>`
   (Jest), `--test-reporter=<file URL>` (Node, a URL so that a Windows path is taken).
   Vitest's and Node's are ES modules (`.mjs`), Jest's and Mocha's CommonJS (`.cjs`): each
   loads in a project of either kind, whatever its `package.json` says.
3. **Node's own runner hangs on Fleet's `node` type**, not on a type of WEEP's own: `node
   --test a.test.js` is a `node` row with `--test` among its `nodeOptions`, and the runner
   says of each `node` row's command whether it is a test run (`Runner::is_test`), as
   libtest does of `cargo` rows. A `node` row without `--test` runs in a run tab.
4. **A row runs the project's own runner, started by node**: `node
   <project>/node_modules/vitest/vitest.mjs --run ...`, `.../jest/bin/jest.js`,
   `.../mocha/bin/mocha.js`, as the probe saw WebStorm start Vitest. The project is the row's
   `workingDir`, else the nearest folder with a `package.json` above the row's `file`, else
   the workspace's root; `node_modules` is looked for from there upwards. A runner that is
   not there is an error naming it and the folder. Nothing is fetched, `npx` is never used.
5. **The fields are Fleet's, read loosely.** `file`, `testNames`, `nodeOptions`,
   `vitestOptions` / `jestOptions` / `mochaOptions`, and for `node` rows `appOptions` and
   `nodeExecutablePath`. Fleet's documentation gives each a sentence and no type, so an
   options field is read as an array of strings or as one string split at spaces (quotes
   kept whole), `testNames` as an array of titles or one title. `isRerun` ("Reserved for
   internal use") is kept and not read.
6. **Name patterns are anchored regular expressions**, as the probe saw: one test is
   `^math adds$`, a group `^math ` (its tests' names go on), a row's `testNames` either
   (`^math adds(?: |$)`: the field does not say whether its last title is a group's). The
   titles are escaped. Vitest's is `^ ?math(?: > | )adds$` where its version is not known:
   Vitest 2 joined the titles with spaces after a leading one (hence WebStorm's `^ ?`), Vitest
   5.1.2 joins them with ` > ` (found by running it: the probe's pattern matches nothing
   there). Where the project's `node_modules/vitest/package.json` says 3 or later, ` > ` alone:
   `^math > adds$` (review A9). A group's pattern for a runner that joins with a space is kept
   from a sibling whose title goes on from its own (`parse` beside `parse errors`) by a
   JavaScript look-ahead: `^parse (?!(?:errors)(?: |$))`; a test of the group whose title starts
   as a sibling's rest (`parse` › `errors x`) is then left out too, the name alone cannot tell
   them apart. Checked with node's regular expressions (`a_groups_pattern_takes_no_longer_
   siblings_tests`), not with the runners themselves.
7. **A run that watches is not followed.** `--watch` (and Jest's `--watchAll`, Vitest's
   `watch`, `dev`, `bench`, `--ui`) makes a row an ordinary run tab's: the Tests tool reads
   runs that end. A `vitest` row gets `--run` unless it asks to watch.
8. **The fallback is the same run with the runner's own report**, taken when the reporters
   could not be written (no cache folder) or the reporter said nothing by the run's end (a
   runner older than the reporter's interface: the Vitest reporter speaks only when Vitest 3's
   `onTestRunStart` calls it; a reporter that died before its first record). How far it
   goes is "The fallback" below. A reporter that dies in the middle of a run is not run
   again: what it said stands, the rest shows as stopped.
9. **Which runner a file's tests are for** is read, never run: what the file imports
   (`node:test`, `vitest`, `@jest/globals`, `mocha`), else from the file's folder up to the
   workspace's root the first folder that says: a configuration file (`vitest.config.*`,
   `vitest.workspace.*`, `jest.config.*`, `.mocharc.*`), a `jest` or `mocha` key in
   `package.json`, a dependency (`vitest`, then `jest`, then `mocha` when several are named).
   A file whose project names none gets no icons.
10. **The gutter's source is the runner, asked through the seam**, not a server's flag: a
    language whose row has test runners and whose grammar shows test calls is watched, the
    row's runners are asked in order which claims the file (`Runner::claims_source`), and the
    one that does makes each call a row (`Runner::from_source`). Rust's stay rust-analyzer's
    (libtest claims nothing), and a server's icons win where both exist.
11. **Coverage is the runner's own, through the common Coverage tool's `Coverer`**:
    Vitest's `--coverage.enabled` (the project's `@vitest/coverage-v8` or `-istanbul`), Jest's
    `--coverage`, Node's `--experimental-test-coverage`, and for Mocha, which measures
    nothing, the project's `c8` or else `nyc` around it; each writes lcov into a scratch
    folder, read by `weep_cargo::coverage::parse_lcov`. A missing package fails with the
    runner's own last lines (Vitest's "MISSING DEPENDENCY ... @vitest/coverage-v8"), or for
    Mocha with WEEP's sentence naming c8 and nyc; nothing is installed and nothing offered,
    as the probe saw.

## The seam, widened

`weep_run::testing::runner` was cut after libtest and a line protocol. Three things were
still libtest's shape:

- **Why a test failed came only from its output** (`Dialect::failure` parses a panic). A
  reporter knows the message, the place and the two sides apart from any text. New:
  `TestEvent::Failure { suite, name, failure }`, sent after the test's `Finished`; the tree
  keeps it (`TestData::failure`) and `TestTree::failure` gives it before asking the dialect.
  libtest and the line protocol send none and are read as before.
- **A source file's tests came only from a language server** (rust-analyzer's runnables).
  New on `Runner`: `claims_source` (is this file's tests mine, and where is its project;
  reads the project's files, asked at open and save) and `from_source` (the rows for the
  calls found; reads nothing, asked after edits), with `SourceFile`, `SourceTest` and
  `SourceTitle`. libtest and the line protocol claim nothing.
- **A language had one run type with a runner.** The table already allowed several
  (`test_runners` is a list); `weep-lang`'s test that no run type belongs to two languages now
  lets languages that are one family (the four web rows) share theirs, when their runners and
  build tool are the same.

Kept as they were: `Plan`, `Reader`, `Prepared`, `Dialect` (the web one splits names at
` › `, calls the sides `expected` and `actual`, and reads no output), `Runner::variants`
(the four have none: `weep.tests.runner` is libtest's).

## The protocol

`crates/weep-run/src/testing/web/protocol.rs` has it in full. A record is one line on
standard output: `##weep-test:` then a JSON object whose `e` is its kind. `file` is an
absolute path, `path` the titles from the outermost group to the test, `line` and `column`
count from 1.

| `e` | Fields | Means |
| --- | --- | --- |
| `run` | `runner`, `version`, `root` | The reporter is alive (without it the run is unreadable in this form) |
| `file` | `file`, `count?` | A file of tests starts |
| `found` | `file`, `path`, `line?`, `column?`, `skip?` | A test the file has (Vitest, after collecting) |
| `suite`, `suite-end` | `file`, `path`, `line?`, `column?`, `ms?`, `errors?` | A group starts, ends (read past: the tree makes its groups from the tests' paths) |
| `start` | `file`, `path`, `line?`, `column?` | A test starts |
| `out` | `file?`, `path?`, `stream`, `text` | Output: a test's with `path`, else the console's |
| `end` | `file`, `path`, `state` (`pass`, `fail`, `skip`), `ms?`, `note?`, `line?`, `column?`, `errors` | A test is done |
| `file-end` | `file`, `ms?`, `errors` | The file is done; its errors (it did not load, a hook failed) become a row `(file)` |
| `done` | `errors` | The run is done; its errors (an unhandled rejection) go to the console |

An error is `message`, `stack?`, `expected?` and `actual?` (as text, only where the runner
compared), `file?`, `line?`, `column?` (the first frame of the stack in the test's file) and
`hook?`. A reader passes over a kind or a field it does not know.

What each runner gives through it:

| | Vitest | Jest | Mocha | Node's own |
| --- | --- | --- | --- | --- |
| A test's place | at collection (`--includeTaskLocation`) | with the result (`--testLocationInResults`) | none (Mocha has no lines) | at start |
| Running state | live | live (`onTestCaseStart`) | live | live (`test:dequeue`) |
| Output per test | yes (`onUserConsoleLog` names the task) | no: a file's console at its end, to the console | yes when the tests run in the reporter's process (it holds `stdout` / `stderr` while a test runs); not under `--parallel` | no: `test:stdout` names the file only, to the console |
| Expected and actual | the error's `expected` / `actual` (already text) | `matcherResult.expected` / `.actual`, as JSON | `err.expected` / `err.actual`, as JSON, unless `showDiff` is false | the cause's `expected` / `actual`, as JSON |
| Where it failed | `error.stacks` | the first stack frame in the file | the same (a CommonJS frame is against the folder) | the same |
| Tests the name pattern left out | not said (the reporter tests the pattern itself: Vitest calls them skipped) | not said (`pending` and not matching) | Mocha does not report them | Node does not report them |

## The fallback

| Runner | Its own report | What is lost |
| --- | --- | --- |
| Vitest | `--reporter=json --outputFile=<scratch>` | Nothing shows until the run ends; no expected and actual (the message holds Vitest's own diff); a test the pattern left out reads as skipped |
| Jest | `--json --outputFile=<scratch>` | The same |
| Mocha | `--reporter=json-stream` | No groups (everything above a test's own title is one row), no places for tests, skipped tests not said at all, no expected and actual |
| Node's own | `--test-reporter=tap` | All files in one suite `tests`; a place only for a failed test; expected and actual only where each is one line |

The report file is in the reporters' folder (else the system's temporary one), named by
process and count, read and removed when the run ends. No plain-text form beyond these: a
run whose own report cannot be read either shows its console and an empty tree.

## Ids and keys

All Fleet's; the lane adds none of WEEP's own.

- run.json types `vitest`, `jest`, `mocha`, `node`, with Fleet's fields (decision 5).
- Actions: Fleet's `run/test/show-comparison-failure`, WEEP's `weep/tests/jump-to-tool` and
  `weep/tests/rerun-failed` (M9), `weep/coverage/run` (M9) once the build tool carries the
  coverer. A web workspace now answers the two `weep/tests/` ids (it has a language with a
  test runner).
- Settings: `editor.renderRunInGutter` (Fleet's) hides the icons as it hides every run icon.
  `weep.tests.runner` is libtest's alone.

## Constants and words

No new size or colour: the icons are the run icons, the tree is the Tests tool's. New
estimates:

- 250 ms after the last edit before a file's test calls are read again (the delay a
  server's runnables have).
- A test before the group that starts on its row, when both would have the icon (as Rust's
  test before its module).
- WEEP's own words: the row `(file)` for a file that failed as a whole; the fallback's note
  "WEEP's test reporter said nothing; running again with the runner's own report."; the
  errors "'<name>': <runner> is not installed in <folder> (no node_modules/<runner> there or
  above it)" and "Mocha measures no coverage itself: it needs c8 or nyc, and neither is
  installed in <folder> ..."; "No test runner is named in <folder>"; the coverage run's name
  "the project's tests"; the suite `tests` of Node's TAP.
- A generated row is named by the test's own title.

## Drawing and the tui skin

Nothing new is drawn. The gutter's icon, its menu and the Tests tool have their tui forms
already (`docs/tui-skin.md`); a test icon is the run icon.

## Tested against

Vitest 5.1.2, Jest 30.5.2, Mocha 12.0.3 (npm's latest on 2026-12-08), Node 24.22.3 for its own
runner; c8 12.0.0 and `@vitest/coverage-v8` 5.1.2 for coverage. Projects: Vitest in an ES module
project with a TypeScript test; Jest in a CommonJS project; Mocha in a CommonJS project, with
an `.mjs` test beside it; Node's own in an ES module project, with a `.cjs` test beside it.
Not tried: Jest on ES modules (it needs `--experimental-vm-modules`), Vitest older than 5
(the reporter uses the interface Vitest 3 brought and falls back before it), Jest older than
30 and Mocha older than 12 (the reporters use only what Jest 27 and Mocha 8 have, unverified),
Node 20 and 22 (the reporter needs `testId` on its events for a test's start and path at
start, which Node 24 has; without them it says results only), Windows and macOS.

## What was seen

On Linux, 2026-12-09, through `xprobe.py` (Xvfb, scale 2, the release build), in a scratch
Vitest 5.1.2 workspace (`package.json` naming vitest, `test/util.test.ts` with two groups, a
table, a skipped and a failing test), with no TypeScript server installed (Smart Mode's
"not found" notification showing):

| Surface | Fleet skin | tui skin |
| --- | --- | --- |
| Run icons on every `describe`, `it`, `it.skip`, `it.each` and `test` row, none elsewhere, without any language server | seen | seen |
| The icon's menu ("Run 'adds areas'", the hint line; no Debug row) | seen | not looked at |
| Shift+click on `describe('util')`: the Tests tool opens with "1 failed 3 passed 1 ignored", the tree run > `test/util.test.ts` > `util` > `edges` > `takes 0`, `takes 1`, then `adds areas`, `is not ready` (ignored), `summarises a circle` (failed, selected) with the assertion's message and stack in the output pane; `top level`, outside the group, did not run | seen | seen |
| Show Difference on the failed test: a tab "util › summarises a circle: expected and actual", expected left, actual right, the two changed lines marked | seen | not seen |

Not seen on a screen: Jest, Mocha and Node's own in the app (the library tests run them
through the same seam), a run.json row started from the Run & Debug popup, Rerun Failed in
the app, the fallback's note, a jump from a tree row, the Coverage tool on a web project
(waits for the merge), Windows and macOS.

Quiet: a Rust file's document is not watched (its grammar has no test calls) and libtest
claims no file; a web file with no test call reads nothing from the disk; opening the test
file started no process (the run began only at the click). The lane adds no tool, action,
status item or setting. What changes for a web workspace: the Tests tool and the two
`weep/tests/` actions are now offered there (its languages have test runners).

## Left

- **The last result on the gutter's icon.** The brief asked for it "as Rust's do"; Rust's do
  not (`docs/rust-tools.md`, "Not built": it needs the tests' lines per file from the tool, a
  state per icon and new marks in both skins). Not built here either: one piece of work for
  both, through `run_icons.rs`.
- **Snapshot updates** (`-u` on a failed snapshot test). Left: it needs an action on a test
  row and a way to tell a snapshot failure from another.
- **Debugging a test.** `Runner::debug_one` gives the row for one test; nothing starts it
  under a debugger yet ("For the merger").
- A `command` row or an npm script that starts a runner (`npm test`, `npx vitest`) is not
  followed: only node starting the runner's own file is. A `vitest` or `jest` row with no
  `file` runs the whole project.
- Rerun Failed narrows by name only and keeps the run's files: a test with the same full
  name in another of the run's files runs again with it.
- Titles that hold ` › ` split there in the tree.
- Vitest's `test.for` and `describe.for` are read as tables like `.each`; a title that is no
  literal (a variable, a function) gets an icon that runs every test of its group.
- A call counts as a test only when it is given a function expression (or is a `.todo`): `it(
  'x', helper)` with a named callback gets no icon.
- A test file outside every project that names a runner gets no icons, also where the
  runner is installed globally.
- The Coverage tool for a web project waits for the merge (below); its library side is
  tested against the real runners.

## Out

- Karma, Protractor, Nodeunit (deprecated or fading), Playwright, Cypress, Cucumber.js: no
  Fleet type, and not in the roadmap's step.
- Watch mode in the Tests tool.

## For the merger

Every stand-in is marked `// web pack merge:` in the code:

1. `weep_run::testing::web::node_program` (`web.rs`): returns `node`, found on `PATH` when
   the run starts. Wire to lane `package`'s node toolchain (the chosen interpreter and its
   environment for the root, `nodejs.interpreters`). It is the only place the lane names the
   node program; a `node` row's `nodeExecutablePath` wins over it.
2. `weep_run::testing::web::is_row` / `row_command` (`web.rs`, called from
   `config.rs`): they make the command of `node` rows too, since Node's own runner needs
   one. Lane `package` owns the `node` row: keep one of the two. What the runner needs of a
   `node` row is only that `--test` among `nodeOptions` comes before the file in the
   command's arguments (`entry_at`).
3. `crates/weep-lang/src/table.rs`, the `WEB` rows: `test_runners` and `run_types` are set
   in one place; lane `package` adds `npm` to `run_types` (and its build tool) there.
4. `weep_cargo::runner_cover::COVERER`: set it as the `coverage` of lane `package`'s build
   tool for `package.json`. `workspace/cargo.rs` then covers the test row at the caret (a
   gutter icon's row) or the whole project, with no change there. `weep-cargo` now depends
   on `weep-run` for it.
5. Debugging (`web.rs`, `debug_one`; `run_icons.rs`, `source_rows`): the row to debug is of
   the same type as the run (`vitest`, `jest`, `mocha`, `node`) with `file` and the one
   test's anchored pattern in its options. Its command, from `RunConfig::command`, is what the
   debugger must start: `node <project>/node_modules/vitest/vitest.mjs --run
   --testNamePattern=^ ?math(?: > | )adds$ <file>` (and the like for the others; `node --test
   --test-name-pattern=... <file>` for Node's own). The runners run tests in child processes
   (Vitest's pool, Jest's workers unless `--runInBand`, Node's one process a file), so the
   adapter's child sessions are needed, or the options that keep one process
   (`--no-file-parallelism --pool=threads` for Vitest, `--runInBand` for Jest,
   `--test-isolation=none` for Node). An icon's menu shows "Debug" as soon as
   `run_popup::debuggable` says the row's type can be debugged.

## Hand-over: state, next steps, commands

State on 2026-12-09 (branch `worktree-agent-ace9c02b5e0923549`): everything under "What was
built" is committed, builds and passes. Nothing is half done in the code.

Done and tested: the four reporters, the protocol and its reader, the fallback readers, the
rows' commands, the runners and plans (run, rerun failed, fallback, the row to debug), the
detection, `weep-syntax`'s test calls, the gutter icons in the app, the coverer (library
side). Seen in the running app: "What was seen".

Next, in order:

1. One run of the library tests with npm's own install (`WEEP_TEST_NPM_INSTALL=1`, without
   `WEEP_TEST_NODE_MODULES`), to prove the install path; without either variable they skip.
2. `cargo test --workspace --exclude weep`, `cargo test -p weep`, `cargo fmt --all --check`,
   `cargo clippy --workspace --all-targets` on what the lane touched.
3. Keep "What was seen" and "Tested against" current; commit.

Commands (NixOS; `S` is a scratch folder; cargo itself keeps the real `HOME`, since its
registry is there, and runs `--offline`; the tests give every node process a scratch home):

```sh
# the real runners, once, into scratch (scratch HOME and npm cache)
mkdir -p $S/fx && cd $S/fx && echo '{"private":true}' > package.json && \
  HOME=$S/home XDG_CACHE_HOME=$S/home/.cache XDG_CONFIG_HOME=$S/home/.config \
  XDG_DATA_HOME=$S/home/.local npm_config_cache=$S/npmcache \
  npm install --no-audit --no-fund --save-dev vitest jest mocha @vitest/coverage-v8 c8
# library tests against them (without the variable they are skipped with a message; with
# WEEP_TEST_NPM_INSTALL=1 instead they run `npm install` themselves into a temporary folder,
# the only way a test reaches the registry: review A16, so `cargo test --workspace` and CI
# download nothing)
WEEP_TEST_NODE_MODULES=$S/fx/node_modules cargo test --offline -p weep-run -p weep-cargo \
  -p weep-syntax -p weep-lang
# the app (gpui: inside the repo's nix-shell), scratch config folders
XDG_CACHE_HOME=$S/cfg/cache XDG_CONFIG_HOME=$S/cfg/config XDG_DATA_HOME=$S/cfg/data \
  WEEP_CONFIG_DIR=$S/cfg/weep-config nix-shell --run 'cargo test --offline -p weep'
nix-shell --run 'cargo build --release --offline -p weep'
# a look: a Vitest workspace (package.json naming vitest, test/util.test.ts, node_modules
# linked to $S/fx/node_modules), played headless; a scratch HOME for the node it starts
nix-shell --run "HOME=$S/home npm_config_cache=$S/npmcache python3 \
  tools/fleet-probe/xprobe.py --scratch $S/x --display 87 run <scene.json> weep $S/webfx $S/out"
# WEEP_SKIN=tui in front of python3 for the tui skin
```

In a scene: Ctrl+K, the file's name, Enter; the run icons stand at x 405 in the Fleet skin
(rows 22 px apart, line 4 at y 153) and x 387 in the tui skin (line 4 at y 110); Shift+click
runs.
