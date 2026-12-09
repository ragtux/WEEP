# The web pack, closing pass: the quiet test and the surfaces the lanes did not see

Step 7 (the frameworks: Vue, Tailwind, Svelte, Astro) came after this pass and was closed on
its own the same day, with the same method: `docs/web/frameworks.md`, "The closing pass".

The pass `docs/roadmap.md`'s "When a phase 2 milestone ends" asks for, on Linux, 2026-12-09,
after the five lanes and the wiring (`wiring.md`) were merged on `web`. Everything ran through
`tools/fleet-probe/xprobe.py` (Xvfb, scale 2, the release build), with `HOME`, `CARGO_HOME`,
`WEEP_CONFIG_DIR`, the `XDG_*` folders, `XDG_RUNTIME_DIR`, `npm_config_cache` and a short
`TMPDIR` scratch. The tools: vtsls 0.3.0, ESLint 10.3, `vscode-langservers-extracted` 1.116,
Prettier 3.8.3, Stylelint 17.11, vscode-js-debug 1.117.0 from nixpkgs on `PATH`; Node 24.22.3;
the runners (Vitest 5.1.2, Jest 30.5.2, Mocha 12.0.3, c8) from a scratch `node_modules`
(`tests.md`'s line). Shots stay in the session's scratch (`close/shots`, `close/qa`, `close/qc`,
`close/qd`), not in the repo.

## The quiet test

**Method.** `tools/fleet-probe/quiet.py` as M11 and the databases pack ran it: every scene
file with WEEP steps but the pack's own `web-markup` (46 scenes, 335 shots a build), each on a
fixture made anew, WEEP under `strace -f -e trace=execve`, each shot compared by `compare.py`
with Fleet 1.48's shots of the databases' pass (2026-12-06; Fleet has not changed). Three runs:

- **qa**: `c1e3df4` (v0.4.2, the commit before the pack) beside `web` as it stood (`85c7dfe`),
  `PATH` as the machine has it (`node` and `npm` on it, no web server).
- **qc**: `c1e3df4` beside the tree with this pass' fixes, same `PATH`.
- **qd**: the fixed tree alone with every web tool on `PATH` (the servers, Prettier, Stylelint,
  ESLint, js-debug; `node` and `npm` as always).

Both builds were built from source: `c1e3df4` from `git archive` into a target folder of its
own, so a difference names the build that made it.

**Verdicts.**

| What | Result |
|---|---|
| `compare.py`, qa and qc | the same verdict on all 335 shots for both builds: 15 pass, 178 differ, 113 without scans, 29 without a Fleet shot. The same verdict as the databases' quiet run on all 325 shots both have (its pass set is the same 15); the 10 more are `goto-hover`'s, a newer scene |
| Equal to the pixel, qc | 261 of 335 |
| Not equal, qc | the fixture's path (the empty pane's recent rows, the terminal's prompt), the moment `cargo check` and the inlay hints arrived (`scroll`, `splits`), the caret's blink, the attach list's process ids; and the bell's count with the JSON server's "not found" notification in `tabs`, `tab-drag` and `run`, whose scenes open the fixture's own `data/config.json` and `misc/broken.json` (below) |
| Programs, qa and qc | the same set from both builds: `git`, `cargo` (and nixpkgs' `.cargo-wrapped`), `rustc`, `rust-analyzer` and its proc-macro server, `rustup`, the terminal scenes' `bash`, `sh`, `ps`, `clear`, `dircolors`, `seq`, `less`. No `node`, no npm, no server. `rustup` shows in one build's scene and not the other's at random (its one call a run, as in M11's table) |
| Programs, qd (web tools on `PATH`) | the same, and `node` running `vscode-json-language-server` in the three scenes that open a project JSON file (`tabs`, `tab-drag`: `data/config.json`; `run`: `misc/broken.json`). No TypeScript server, ESLint, Prettier, Stylelint, CSS or HTML server, js-debug or npm in any scene |

**Found and fixed.** In qa the `web` build showed the bell's count and the toast "JSON was not
found: no vscode-json-language-server in the project's node_modules/.bin, in WEEP's servers
folder, ..." in `debug`, `debug-rest` and `run` (its `run-json` shot): Edit Run Configurations
opens `.fleet/run.json`, which is JSON, so a Rust workspace was asked to install a JSON server
for Fleet's own configuration file; with the server on `PATH` it was started (qd's first run).
A language's optional server is now not asked for the editor's own files: outside the
workspace (WEEP's `settings.json`, as before) or in its `.fleet` folder
(`workspace/smart.rs`, `editors_own`, tested). After it, `debug` and `debug-rest` are equal to
`c1e3df4` but for the process ids, and qd starts no server in them.

**Left for the owner.** A JSON file of the project itself (`data/config.json` in a Rust
workspace) opened with no JSON server on the machine shows the notification once on that
machine (`markup.md`'s decision, `install.rs`'s `said_before`), and with the server present
starts it. That is the rule of admission read literally (a file of the language is in the
workspace and opened); the bell's count is what Fleet's scenes now show beside `c1e3df4`.

### The traces

`strace -f -e trace=execve` of a session (open, a file opened, 20 s, the `+` chooser, Goto's
Actions typed "npm"), the fixed tree, every web tool on `PATH` (the servers, Prettier,
Stylelint, ESLint, js-debug, Chromium; `node` and `npm` as always):

| Workspace | Started | Shown |
|---|---|---|
| The Fleet fixture (the 46 scenes, qd) | above | above |
| Rust only (`Cargo.toml`, `src/main.rs`), `main.rs` opened | `cargo`, `rustc`, `rust-analyzer` (and its proc-macro server), `git`; nothing else | "Rust 1.95.0", "cargo check"; Cargo, Coverage, Disassembly in the chooser, no npm; Actions "npm": only "Next Problem" by its letters |
| Rust with `data/config.json` never opened | the same | the same |
| Rust with `data/config.json` opened | the same, and `node` with `vscode-json-language-server --stdio` | the file with no problem and no notification (the server answered) |

Seen on the way, older than the pack (the same counts from `c1e3df4` in qa): a Rust session
of 40 s runs `git` about 4,000 times (`rev-parse --abbrev-ref HEAD` 958, `log -n200` 795,
`status --porcelain` 540) and `rustc` about 1,200 times (`--print=file-names` and `-vV`, from
cargo under rust-analyzer). Not looked into; for the owner.

## What was seen

On a web fixture made for the pass: `package.json` (scripts `start: node main.js`,
`test: vitest run`, `lint: eslint .`; `left-pad` listed and not installed; Vitest, its v8
coverage, Prettier and ESLint installed), `main.js`, `util.js`, `test/util.test.js` (Vitest),
`messy.js`, `.prettierrc` (no semicolons, single quotes), `crlf/win.js` with CRLF endings and
its own `.prettierrc` (`endOfLine: crlf`, semicolons), `page.html`, `style.css`, `data.json`,
`.nvmrc` (`22`), `.fleet/run.json` (a `node` row, a `browser` row on
`http://127.0.0.1:8731/page.html`, a `gradle` row), and three projects of their own: `jestp`
(Jest), `mochap` (Mocha), `nodet` (`node --test`). A scratch nvm folder held `v20.18.0` and
`v22.11.0`, each a link to the machine's `node`. `S` below is
`/tmp/claude-1000/-home-ragtux-bstore2-raga-1-proj-11-software-projects-11-14-weep-cc-weep/b63d6144-3055-4f22-871e-4516ee940d41/scratchpad/close/shots`.

| Surface | Fleet skin | tui skin |
|---|---|---|
| The Toolchains selector with a pinned `.nvmrc`: "Node.js 22.11.0" in the status bar; "Add Node.js Interpreter...", "Edit in settings.json", both nvm versions with their paths, the check on 22.11.0 | seen, `S/w01-open.png`, `S/w02-toolchains.png` | seen, `S/t05-tui-toolchains.png` |
| The `+` chooser: "npm" with its icon (in Cargo's place, between Build Output and Coverage) | seen, `S/w03-chooser.png` | not looked at |
| The npm tool: four projects, the root's scripts with their command lines; on a row, Run and Debug | seen, `S/w04-npm.png` | seen, `▶` and `●` on every script row, `S/t02-tui-npm.png` |
| The npm tool's Debug on `start` with a breakpoint in `main.js`: threads `npm [pid]` and `main.js [pid]`, stopped in `add` on line 2, frames, scopes | seen, `S/w06-npmdebug-start.png` | not looked at |
| A `node` row debugged from the Run & Debug popup (Alt+Enter): 150 ms after the key the session row, "Running", the run tab "main" with its launch mark; then stopped on the breakpoint | seen, `S/w15-start-150.png`, `S/w17-main-stopped.png` | seen stopped, `S/t07-tui-debug-stopped.png` |
| "Starting…" itself | not seen: the session was running within 150 ms | no |
| Hover on a variable while stopped (`sum = 3 number`, Add to Watches) | seen, `S/w08-hover.png` | not seen (the pointer's hover did not take in the scene) |
| Quick evaluate on a selection (`a + b = 3 number`), from Goto's Actions | seen, `S/w21-qe.png`; Ctrl+Alt+F8 sent by `xdotool` did nothing (not looked into) | no |
| The Debugger Console: "Launching: npm", `a` evaluated to 1 | seen, `S/w10-console.png` | seen, `S/t10-tui-console.png` |
| The Breakpoints tool: `main.js:2` alone, no panic row | seen, `S/w11-breakpoints.png` | seen, `S/t09-tui-breakpoints.png` |
| The popup's `gradle` row: Run only, no Debug (the refusal itself is not reachable from it) | seen, `S/w13-gradle-menu.png` | no |
| A browser session on the page served from 127.0.0.1: js-debug started Google Chrome (the machine's, before the Chromium put on `PATH`) with a profile in WEEP's scratch config folder (`browser-profiles/chrome`), stopped in `add` with the thread `127.0.0.1:8731/page.html`; Stop closed the browser, nothing left running | seen, `S/w23-browser-stopped.png`, `S/w24-browser-ended.png` | no |
| `package.json`: the hints (`not installed`, `5.1.2`, `3.8.3`, `10.3.0`) and the run icons on the scripts | seen, `S/w25-package-json.png` | seen, `S/t03-tui-package-json.png` |
| `package.json` with the JSON server running beside the help: the server's "Colon expected" and "Expected comma" under the line; in `dependencies`, the help's completion (`mocha 12.0.3`, `jest-mock`, `@vitest/mocker`), accepted, then the versions (`^12.0.3 installed`, `~12.0.3`, `12.0.3`) | seen, `S/w29-pj-complete-moc2.png`, `S/w30-pj-accepted.png` | seen, `S/t04-tui-pj-complete.png` |
| `package.json` completion at the top level (outside the dependency tables): the JSON server is asked and offers nothing (no schema, downloads off) | seen (no popup), `S/w26-pj-complete-top.png` | no |
| Settings, "On reformat" (Tools): Run Prettier "If detected (run if found in the project)", Path to Prettier binary | seen, `S/w33-settings-prettier.png` | seen, `S/t06-tui-settings-prettier.png` |
| The same search in a Rust-only workspace: nothing matches | seen, `S/s-rust-settings-prettier.png` | no |
| The npm lookups row ("Look up packages on the npm registry", under Run and Debug) in the web workspace; absent from the Rust one | seen, `S/s-web-settings-registry.png`, `S/s-rust-settings-registry.png` | no |
| A range reformat: two lines of `messy.js` selected, Alt+Shift+F: only the function reformatted by Prettier | seen, `S/w36-messy-range.png` | no |
| The whole file reformatted by `.prettierrc` (no semicolons, single quotes) | seen, `S/w37-messy-whole.png` | no |
| A CRLF file through Prettier with `endOfLine: crlf`: reformatted with semicolons, saved, CRLF on disk, "CRLF" in the status bar | seen, `S/w38-crlf-reformatted.png` (and `od -c`) | no |
| A save while typing (`editor.formatOnSave` on, keys typed right after Ctrl+S): the saved part reformatted on disk, the keys typed after it kept in the buffer and the tab modified | seen, `S/w39-save-while-typing.png` | no |
| HTML: completion of `<sec`, the hover on `div` (MDN's text), the Symbols tool (`html`, `head`, `title`, `link`, `body`, `div#app.card`, `p`, `section`, `h1`, `script`) | seen, `S/w40-html-complete.png`, `S/w41-html-hover.png`, `S/w42-html-symbols.png` | Symbols seen, `S/t13-tui-html-hover-symbols.png` |
| HTML rename of `div` (after the fix below): "Renaming 'div' 1 usage", both tags renamed to `span` | seen, `S/f02-html-rename-open.png`, `S/f03-html-renamed.png` | the rename open, `S/t12-tui-html-rename.png` |
| CSS: completion of `back` (`background`, ...) | seen, `S/w45-css-complete.png` | no |
| CSS rename of `--accent` (after the fix): the declaration and `var(--accent)` both `--tone` | seen, `S/f04a-css-rename-typing.png`, `S/f04-css-renamed.png` | no |
| CSS hover | not seen (the pointer was not on a word) | no |
| JSON completion and hover in `data.json` | not looked at | no |
| Jest: the run icons, "Run 'sum'", "Debug 'sum'"; run: "1 failed 1 passed", the tree, the failure's expected and received | seen, `S/w49-jest-menu.png`, `S/w50-jest-run.png` | no |
| Mocha: "2 passed", `mocha.js --grep=^calc` | seen, `S/w52-mocha-run.png` | no |
| `node:test`: "2 passed", `node --test --test-name-pattern=^math` | seen, `S/w54-nodetest-run.png` | seen, `S/t02-tui-npm.png` (the Tests tool beside) |
| Coverage on the web project, from the Vitest file: "Running 'util' under coverage...", then `util.js` 3/4, 75 %, "through vitest --coverage" | seen, `S/w61-cov-300.png`, `S/w62-cov-done.png` | seen, `S/t01-tui-coverage.png` |
| Coverage from `util.js` after a `node:test` run in `nodet` (the fix below): "The last run measured no file of this workspace..." | seen, `S/f05-coverage-nofile.png` | seen, `S/t11-tui-coverage-nofile.png` |

Not looked at: the light theme; the missing-adapter notification and its install; the attach
popup on a Node process; watches; a `vitest`, `jest` or `mocha` row written in `run.json`; the
"On reformat" rows' other choices; the notification card of a failed formatter; Stylelint in
the app; SCSS and Less; ESLint's fixes on reformat (seen by the format lane); macOS and
Windows.

## What was fixed

- **A14's remainder.** The refusal of a configuration type WEEP does not debug names the
  types debugged among the languages present, then `command` ("WEEP debugs 'cargo' and
  'command' configurations, not 'gradle' ('build all')" in a Rust workspace, the seven web
  types in a web one, `'command'` alone where neither is): `Present::debug_types`, every row
  whose adapter is a present language's (a TypeScript file brings the JavaScript row's types).
  `pack::adapter` takes the presence; `workspace/debug.rs` passes it. Tested in `pack.rs`.
- **No JSON server for Fleet's own files** (the quiet test, above): `workspace/smart.rs`,
  `editors_own`, tested.
- **Rename where the server has no `prepareRename`.** The HTML and CSS servers rename but do
  not answer `prepareRename`; F2 asked it anyway, got an error, said "Nothing to rename here",
  and the keys typed meanwhile went into the text (`dispanv`). Now a server that does not
  provide it is not asked: the name is the word at the caret, as LSP's default behaviour has
  it, hyphens included (`--accent`, `my-element`), and the server is asked for the edit alone
  (`workspace/smart/rename.rs`, `name_at`, tested). Rust's and TypeScript's servers still
  answer `prepareRename` as before.
- **A hover's images.** The HTML server's hover starts with a Markdown image (its Baseline
  icon); it read "!Baseline icon Widely available...". An image is now left out of the lines
  (`weep-lsp`'s `markup.rs`, tested on the server's text).
- **A coverage run that measured no file** left the Coverage tool exactly as before any run
  ("Run with Coverage to see..."), so it looked as if the button did nothing. It now says the
  last run measured no file and how to aim one (`coverage.rs`, `empty_words`, tested; WEEP's
  own words, an estimate for `docs/fleet-probe.md`). The tui skin draws it through the same
  empty state.

## The leftovers fixed (2026-12-09, after the pass)

Six points of "What is left" below, fixed on a branch off `keyboard`, each seen under
`xprobe.py` (scale 2, every home scratch) in both skins unless said:

- **The coverage target.** Run with Coverage now measures the project of the configuration it
  runs (the run icon at the caret, else the last run: the first a coverer takes), by the
  row's `file`, else `packageFile`, else `workingDir`; the active file decides only when the
  row names no place (`workspace/cargo.rs`, `coverage_anchor`, tested). Seen: `nodet/`'s
  `describe('math')` run from its icon, then `style.css` (the root project's) active, Run with
  Coverage: "'math', through node --experimental-test-coverage", `calc.js nodet 9/11 81.8%`
  (Fleet skin; the tool's drawing is unchanged in the tui skin).
- **The thread rows.** js-debug's ids (0 or 1 in every process) are no longer shown; its
  thread names carry the process id: `1: "main.js [200877]"` (Fleet skin) and
  `1: "main.js [202545]"` (tui skin), a `node` row stopped on its breakpoint. lldb-dap's rows
  keep `tid=` (`DebugSession::thread_ids`, `debug_tool.rs`'s `thread_label`, tested).
- **The browser's order.** Decided: the user's own choice first (the row's
  `browserExecutablePath`), then `PATH` in its own order, so a Chromium in a folder before
  Chrome's is the one started, then the usual install places (`weep-dap`'s `js.rs`,
  `Browser::find` and `first_in`, tested on folders of stand-in programs). WebStorm starts the
  browser its settings name (the probe's `02-run-tools.md`, 5.4), Fleet the one its row names;
  neither puts an installed Chrome over a choice. Not seen on screen: a browser session would
  start whatever is found on this machine's `PATH`, its Chrome among them; the order is the
  unit test's alone. `debug.md` records the rule.
- **The JS Symbols tool** names a test call's row by the call and its title as written,
  `describe('util')`, `it('adds areas')`, ``test.skip(`later`)``, `it.each('doubles %i')` (a
  table's call left out), the callback's own rows under it and no `function()` row for it
  (`weep-syntax`'s `script.rs`, `test_call`, on `testcalls`' reading; tested). Goto and the
  declarations' readers see none of them. WEEP's: Fleet 1.48 lists the callback as
  `function()`. Seen in both skins on `test/util.test.js` and `nodet/math.test.js`.
- **Settings search** finds a group by its title: "reformat" shows "Reformat code on save"
  and the whole "On reformat" group (count 8), the title's match lit as a label's is, in both
  skins (`settings_view.rs`, `found`, tested). "lookups" still finds neither lookups row: their
  labels say "Look up", and keys are not searched.
- **The `+` chooser** lists the tools by the names they show, so the build tool's tool called
  "npm" stands between Notifications and Parallel Stacks, not in Cargo's place; "Cargo" and
  "Cargo and npm" keep it where it was (`workspace.rs`, `by_title`, for the chooser and Goto's
  Tools; tested). Seen in both skins. Only the build tools present name it, as before.

Seen on the way: with a `TMPDIR` of 150-odd characters (the lane's scratch folder) a `node`
row's Debug started js-debug and nothing more: no session, no output, no error, the run tab
left with the adapter's command line. With `TMPDIR=/tmp/...` the same row stopped at once.
WEEP's own socket falls back to `/tmp` (`server.rs`); js-debug's own sockets under the
temporary folder are the likely cause. Not looked into further.

## What is left

- **"Starting…"** was not seen: js-debug had a session within 150 ms of the key.
- **A browser session's keys** go to the browser's window while it is up (Shift+F5 did not
  stop the session; the Stop button did); its profile is WEEP's (`browser-profiles/`).
- **A long `TMPDIR` leaves a js-debug session unstarted** and unsaid (above).
- **The Tests tool** shows four rows of its tree above the output in the default bottom
  panel; the fifth (the second test) is below the fold until scrolled (Fleet skin; the tui
  skin shows it). Older than the pack, by its look; not compared with `c1e3df4`.
- **Settings search** "lookups" finds neither lookups row (their labels say "Look up"; keys
  are not searched).
- **Ctrl+Alt+F8** sent by `xdotool` did not open quick evaluate; the action from Goto did. Not
  looked into (a key the X server may take).
- **The JSON notification in a Rust workspace** for the project's own JSON file (the quiet
  test, "Left for the owner").
- **`git` and `rustc` run thousands of times** in a short Rust session, in `c1e3df4` as now
  (the traces).
- Everything the lanes' "Left" lists keep that this pass did not touch; macOS and Windows
  unseen.

## Commands

`C` is the pass' scratch folder; `quiet.sh` and `xs.sh` there wrap the two drivers with every
home scratch (above) and, for qd and the traces, the web tools' `bin` folders first on `PATH`.

```sh
git archive c1e3df4 | tar -x -C $C/base
(cd $C/base && nix-shell <repo>/shell.nix --run "CARGO_TARGET_DIR=$C/base-target cargo build --release -p weep")
nix-shell shell.nix --run 'cargo build --release -p weep'
# the quiet test (inside shell.nix, then nix-shell -p python3Packages.pillow strace), scratch HOME etc.:
python3 tools/fleet-probe/quiet.py --weep $C/bin/base/weep,$C/bin/fix/weep --displays 171 --jobs 6 \
  --scenes <every scene but web-markup> --fleet-shots <the databases pass' fleet shots> $C/qc
# the same with the web tools on PATH, the fixed build alone: $C/qd
# the traces: xprobe.py open weep <fixture> with WEEP_EXE a wrapper running
#   strace -f -qq -s 256 --seccomp-bpf --kill-on-exit -e trace=execve -o <log> <weep>
cargo test --offline -p weep-lsp --lib markup
nix-shell shell.nix --run 'cargo test --offline -p weep --bins -- rename editors_own debug_types cargo_and_command_rows_are_debugged'
nix-shell shell.nix --run 'cargo clippy --offline -p weep -p weep-lsp --all-targets'
nix-shell shell.nix --run 'cargo test --offline --workspace'      # scratch HOME, XDG_*, WEEP_CONFIG_DIR, npm cache
```

After every session `pgrep -af 'node|dapDebugServer|chromium|vtsls|eslint|prettier'` showed
nothing of the pass' (the one `node` seen once was a quiet run's JSON server, still playing).
