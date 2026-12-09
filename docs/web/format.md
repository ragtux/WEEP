# Web pack, lane `format`: Prettier, Stylelint, ESLint's fix and the reformat's steps

What is left of the web pack's step 2 (`docs/roadmap.md`, "The packs", entry 3): "ESLint as a
second server on the file, Prettier on its CLI, and the on-save pipeline (Stylelint, ESLint,
Prettier, in that order, all off by default as in WebStorm)". ESLint as a second server was
M11's. Built 2026-12-08 on Linux, in the worktree branch `worktree-agent-abad87cfe039e3f30`.
For the merger: this file is to be folded into the pack's document; the ids and keys below go
into `docs/weep-ids.md` and the estimates into `docs/fleet-probe.md`.

## Sources

- The WebStorm probe (`../jetbrains-probe/webstorm/reports/`): `02-run-tools.md` 6.1 to 6.6
  (the helper process, ESLint's, Prettier's and Stylelint's pages, the Actions on Save rows
  and their fixed order), `live.md` 6 (Reformat Code gave Prettier's output byte for byte;
  "Automatic" Prettier and ESLint, "Run on save" off, every Actions on Save row off) and the
  synthesis' decision 5 ("Prettier where the project has it; otherwise the TypeScript
  server's formatter. No formatter of WEEP's own."). Behaviour only; no words were taken.
- **Fleet's keys, labels and defaults.** The key names from Fleet's `documentation.yaml`
  (`tools/fleet-probe/out/documentation.yaml.md` and `settings.txt`). The labels, the two mode
  choices "If detected (run if found in the project)" and "Never", the line "To run on save,
  enable Code – Reformat on save" and the defaults (Prettier "Never" with its glob field empty
  and `{**/*,*}.{js,ts,jsx,tsx}` greyed in it; ESLint and StyleLint "If detected", their globs
  `{**/*,*}.{js,ts,jsx,tsx}` and `{**/*,*}.{css, less, scss}`) as Fleet's own page shows them in
  the forms pass' shots `tools/fleet-probe/out/m10/fleet-shots/start-forms/settings-workspace-
  scope-on-reformat.png` and `-end.png` (Fleet 1.48, workspace scope). **The mode's JSON values
  (`"Auto"`, `"Disabled"`, `"Enabled"`) are an estimate**: no source WEEP may read names them
  (to confirm: set the dropdown in Fleet under `xprobe.py` and read the `settings.json` it
  writes). The third choice's label was not seen (the dropdown was never opened): WEEP's words,
  "On every file it takes".
- **Withdrawn (review A1, 2026-12-08).** This lane first took the keys' value types, values,
  defaults and the page's labels from Fleet 1.48's settings class files, opened with `javap`.
  That broke the clean room: class files in Fleet's distribution are listed by name, never
  opened. Everything so taken was dropped and taken again from the sources above or marked as
  an estimate: the value spellings (estimate), the third choice's label (WEEP's), the defaults
  and the other labels (Fleet's page, seen), the claim that the page's line came from a class,
  the name of an internal function, and the toolchain keys' inner shape. The code did not
  change otherwise.
- The real tools, each run here: Prettier 3.8.3, Stylelint 17.11.0, ESLint 10.3.0 with
  `vscode-eslint-language-server` from vscode-langservers-extracted 1.116, Node 24.

## Fleet's model, and WEEP's

Fleet has no "on-save pipeline" of its own: its web formatters are **"On reformat" tools**.
`reformat-code` runs every external reformat tool that applies to the file (by its mode and
glob), and `editor.formatOnSave` ("Reformat code on save", off) reformats before a save; the
mode's page says "To run on save, enable Code › Reformat on save". So WEEP does the same, as
one mechanism (`crates/weep/src/workspace/smart/format.rs`): `reformat-code` and a save with
`editor.formatOnSave` on run **the same list of steps** for the file, each with a timeout,
then (for a save) the write. With the key off (the default) nothing runs on save: all off by
default, as in WebStorm. Rust's save and reformat are the same list with one step, its
server's formatting, as before.

The steps, in WebStorm's order of its actions on save (`02-run-tools.md` 6.6: Reformat code,
Stylelint, ESLint, Prettier), `weep_format::plan`:

1. **Reformat**: the language server's formatting (the first server on the file that provides
   `textDocument/formatting`; with vtsls and ESLint on a file, vtsls). Left out where a tool
   that stands in for it runs on the file (Prettier, decision 5): then Prettier is the
   reformat, at its own place, last.
2. **Stylelint**: `stylelint --fix --stdin-filename <file>` on the unsaved text.
3. **ESLint**: its server's `source.fixAll.eslint` code action over the whole text.
4. **Prettier**: `prettier --stdin-filepath <file>` on the unsaved text.

With a selection, `reformat-code` runs only the reformat: Prettier on the selection
(`--range-start`/`--range-end`, in UTF-16 units), else the server's whole-file formatting as
before; no linter's fix.

Which tools run is decided by Fleet's keys and the project, never by a language's name: each
tool is a row of `weep_lang::formatters` (a CLI's package, program, arguments and the reading
of its exit codes; a server tool's server and code action kind). A file runs a row when its
mode is not `Disabled`, its glob (relative to the workspace's root) takes the file, and:

- a CLI tool: under `Auto`, a `package.json` in the file's folder or above lists the package
  (any kind of dependency) and the package is installed in a `node_modules` there or above
  (Node's resolution; WebStorm's "automatic" configuration, Fleet's
  `findFormatterThroughPackageJson`). A package merely installed (hoisted as another tool's
  dependency) is not the project's choice. Under `Enabled` an installed one or one on `PATH`
  also runs. `prettier.specificBinary`, when set, is run whatever else is there.
- a server tool (ESLint): its server runs and is ready on the file (M11 starts it only where
  the project has an ESLint configuration).

## Decisions

1. **One mechanism for reformat and save**, Fleet's model above. No language's name in it;
   the rows and Fleet's keys feed it.
2. **Autosave runs none of it** (as WEEP's `editor.formatOnSave` already did not): it writes the
   text as it is. WebStorm runs its actions on its autosaves too (`02-run-tools.md` 6.6); a
   reformat on `AfterDelay`'s tick would move the text under a typing user. Fleet's behaviour
   under autosave was not checked. Explicit saves (`save`, `save-all`) run the steps.
3. **Prettier's default mode is `Auto`, where Fleet's is "Never"** (Fleet's page, seen). The owner's decision 5 ("Prettier where the project has it") and
   WebStorm's default ("Automatic Prettier configuration", seen) over Fleet's. A departure to
   list beside `showEmptyStateOnLastClosedWindow`'s, confirmed by the owner on 2026-12-09. With it, Reformat
   Code on a file of a project that lists and installs Prettier gives Prettier's output, as
   WebStorm's did; nothing runs on save until `editor.formatOnSave` is on.
4. **ESLint's and Stylelint's default is Fleet's `Auto`.** Following Fleet, Reformat Code on a
   JavaScript or TypeScript file whose project has ESLint set up also applies ESLint's
   fixes (WebStorm's Reformat Code does not; its "Fix ESLint Problems" is a separate
   action). **For the owner** to confirm or to set `Disabled` as WEEP's default.
5. **On the CLI, a process per run** (the roadmap's "on its CLI"), measured below; no
   long-lived helper as WebStorm's `js-language-service.js`.
6. **Whether a file is Prettier's is the glob's** (Fleet's `prettier.applicableFilesGlob`),
   not Prettier's `--file-info`, which would cost a second process per run. Prettier reads
   its configuration and `.prettierignore` itself from the path it is given: an ignored file
   comes back unchanged (checked), so no edit is made.
7. **Edits, not a replaced text.** A CLI tool's answer becomes the smallest edits of the open
   text: `weep_git::diff_lines` (Myers) over lines, then over the chars of each changed run
   (`weep_format::edit`); past the diff's limit, one edit with the common ends left out. No
   third diff algorithm. Carets, folds and marks outside what changed stay; a caret inside an
   unchanged word stays in it (tested on Prettier's real output).
8. **Typed meanwhile.** Each step's answer is used only for the text it was asked about: the
   text changed since (the user typed), the steps left are dropped, a CLI tool still running
   is killed (`Cancel`), and a save writes the text as it is. A new reformat or save of the
   same document replaces the one under way.
9. **Failures are said once.** A tool's failure on a file (a syntax error, a crash, a timeout)
   is one notification, not again for that tool and file until it works there again
   (`weep_format::Notices`). Under `Auto` an absent tool or one the project has not
   configured (Stylelint's exit 78) says nothing. Under `Enabled` an absent one is said once a
   workspace with its install line (`npm install --save-dev prettier`); no install into
   WEEP's folder is offered, since the tool belongs to the project's `package.json`.
10. **Each step is its own undo step** (the edits go through `replace_ranges_in_place`).
    Fleet's grouping was not checked.
11. **A step's timeout is 5 s** (estimate), for every step; the server's formatting before a
    save had none before, so a server that never answered held the save forever. A CLI step
    times out by itself and says so; the app's own timer for it waits 1 s more (`CLI_GRACE`,
    estimate) and kills it (review A5).
12. **Stylelint's exit codes**: 0 or 2 with text on standard output is the fixed text (2:
    problems left that it cannot fix); 2 with nothing is a syntax error; 0 with nothing is an
    ignored file; 78 is no configuration (checked, Stylelint 17).

## What was built, and where

| File | Owns |
| --- | --- |
| `crates/weep-lang/src/formatters.rs` | The rows: Stylelint, ESLint, Prettier in the reformat's order, each with Fleet's mode, glob and binary keys and their defaults, how it runs, whether it stands in for the server's formatter, its install line. `Mode` with Fleet's values. Tested. |
| `crates/weep-format` (new crate, no gpui) | Why a crate: none of the existing ones fits: `weep-run` runs `run.json` rows and streams their output, `weep-lsp` is LSP, `weep-lang` starts nothing. This one finds and runs the tools and turns their output into edits. Depends on `weep-lang`, `weep-git` (the diff), `serde_json`, `globset` (already in the tree through `ignore`). |
| `weep-format/src/find.rs` | A project's tool (`package.json` and `node_modules` walked up from the file; the package's `bin`), a named program, `PATH`; whether the program is a Node script; `Glob` (Fleet's globs, spaces after a brace's commas read away); `present` (what shows the settings rows); `node_program` (the stand-in below). |
| `weep-format/src/run.rs` | `Request` (the row's arguments with the file, the range in UTF-16 units), `run` (text on standard input, both outputs read on their own threads, timeout, cancel kills), `start`/`Running::poll` (a worker answered through `poll` after `wake`, as `weep_cargo::Job`), `Outcome` and `Failure` by the row's reading of exit codes. |
| `weep-format/src/edit.rs` | `minimal_edits` (above), `apply`, `moved` (where a caret lands; tests). |
| `weep-format/src/plan.rs` | `plan` (the steps for a file), `Notices` (said once). |
| `weep-format/src/real.rs` | The tests against the real Prettier and Stylelint. |
| `crates/weep-lsp/src/web.rs` | `eslint_fixes_a_whole_file_through_its_code_action`: the fix-all action against the real ESLint server carries its edit (fixed until nothing more is: `var` to `let` to `const`). |
| `crates/weep/src/workspace/smart/format.rs` | The app's side: `reformat` (the steps for a file, run one after the other, each checked against the text it was asked about and the closing dialogs' rule for a save), the CLI step on a background thread, ESLint's code action applied through `try_workspace_edit`, the timeouts, the notifications, `formatting_indexed`/`formatting_present`. A submodule of `smart.rs`, whose formatting request and edit application it reuses. |
| `crates/weep/src/workspace/smart.rs` | `reformat_code` and `save_editor` call `reformat`; `SmartMode` holds `FormatState`. |
| `crates/weep/src/settings_schema.rs` | The "On reformat" group in Tools, in both scopes (Fleet's workspace scope has it), `formatting_key`. |
| `crates/weep/src/settings_view.rs` | `with_formatting`: the group shows only while the workspace holds a file a row's default glob takes (`.js`, `.ts`, `.jsx`, `.tsx`, `.css`, `.less`, `.scss`). |
| `crates/weep/src/workspace/workbench.rs` | Two lines: the presence after the file index is built, and the settings view's question. |

## Ids and settings keys

All Fleet's key names, verbatim (`documentation.yaml`); no id or key of WEEP's own was added.
The mode's values are an estimate (above); the defaults are those Fleet's page shows.

| Key | Type, values | Default | Source |
| --- | --- | --- | --- |
| `editor.formatOnSave` | bool | false | Fleet's; already read by WEEP. Now runs every step, not only the server's. |
| `prettier.mode` | `"Auto"`, `"Disabled"`, `"Enabled"` (estimate) | **`"Auto"` (WEEP's)**; Fleet's page shows "Never" | key: documentation; default: Fleet's page |
| `prettier.applicableFilesGlob` | glob | `{**/*,*}.{js,ts,jsx,tsx}` (Fleet's page shows it greyed in an empty field) | Fleet's page |
| `prettier.specificBinary` | path | `""` (an empty field) | Fleet's page |
| `nodejs.editor.formatOnSave.eslint.mode` | as `prettier.mode` | `"Auto"` ("If detected") | Fleet's page |
| `nodejs.editor.formatOnSave.eslint.glob` | glob | `{**/*,*}.{js,ts,jsx,tsx}` | Fleet's page |
| `nodejs.editor.formatOnSave.stylelint.mode` | as `prettier.mode` | `"Auto"` ("If detected") | Fleet's page |
| `nodejs.editor.formatOnSave.stylelint.glob` | glob | `{**/*,*}.{css, less, scss}` with Fleet's spaces | Fleet's page |

Fleet's keys not taken: `nodejs.eslint` and `nodejs.stylelint` ("Node.js ESLint" and
"Node.js StyleLint" in the documentation: the tools' packages; lane `package`'s Node toolchain
is where they belong), `editor.formatter` (a string naming the formatter, empty for Fleet's own: WEEP has
no formatter list to choose from). The settings rows' labels are those Fleet's page shows: "Run
Prettier", "Run for files", "Path to Prettier binary", "Run ESLint", "Run StyleLint", and the
mode's choices "If detected (run if found in the project)" and "Never"; the third choice's,
not seen, is WEEP's "On every file it takes". Fleet's page also puts "ESLint" and "StyleLint"
sub-headings and the line "To run on save, enable Code – Reformat on save" under each mode;
WEEP's rows have neither (left).

## Constants (estimates all)

| Constant | Value | Where |
| --- | --- | --- |
| `STEP_TIMEOUT` | 5 s a step | `smart/format.rs` |
| `CLI_GRACE` | 1 s, the app's timer for a CLI step past `STEP_TIMEOUT` | `smart/format.rs` |
| `TICK` | 5 ms, how often a run looks whether its process ended | `weep-format/src/run.rs` |
| `MESSAGE_LINES` | 6, a tool's error in a notification | `run.rs` |
| The notifications' words ("… not found", "… could not format …", "… did not answer in time", "Node.js not found") | WEEP's own | `smart/format.rs` |

## The CLI's start

Measured with `cargo test -p weep-format real:: -- --nocapture` in `nix-shell -p prettier
stylelint` (`the_cli_start_is_measured`), a short file each, five runs through `node` and the
package's `bin` as WEEP runs them, on this machine (128 cores):

| Tool | Median, machine quiet | Median, while another lane's build ran |
| --- | --- | --- |
| Prettier 3.8.3 | 132 ms (122 to 167) | 497 ms (364 to 607) |
| Stylelint 17.11.0 | 304 ms (304 to 314) | 1404 ms (1167 to 2226) |

Usable: the CLI stays (the roadmap's "on its CLI"); a long-lived helper would save the start
only. Stylelint under load is the one that comes nearest the 5 s step timeout.

## Tests run

See the final report of this lane for the exact commands and results; in short:

- `cargo test -p weep-lang` (the rows), `cargo test -p weep-format` (21 tests; the six
  against the real tools are skipped with a message without them) and, in
  `nix-shell -p prettier stylelint`, the same with the real tools: Prettier through standard
  input with the project's `.prettierrc` honoured, a `.prettierignore`d file left alone, a
  selection's range, a syntax error one failure said once, the minimal edit keeping a caret's
  place on Prettier's real output, Stylelint's fix (and its exit codes: problems left, a
  syntax error, an ignored file, no configuration), a run cancelled on its worker, and the
  pipeline's order on a stylesheet where it shows (Stylelint's quotes, then Prettier; the
  other way round Prettier breaks the font family's list over lines first).
- `cargo test -p weep-lsp web::eslint_fixes` in `nix-shell -p vscode-langservers-extracted
  eslint`: the fix-all code action of the real ESLint server.
- `cargo test -p weep` for the settings rows (their keys and defaults are the rows') and the
  app module's settings reading.

## What was seen on a screen

`xprobe.py` (headless, scratch profile, debug build, display 147) on a fixture whose
`package.json` lists Prettier, ESLint and Stylelint with their packages linked into
`node_modules`, `.prettierrc` (no semicolons, single quotes), an ESLint flat config (`no-var`,
`prefer-const`), a `.stylelintrc.json`, and `.fleet/settings.json` with
`editor.formatOnSave: true`; vtsls and the ESLint server on `PATH`:

| What | Skin | Seen |
| --- | --- | --- |
| Reformat Code (Alt+Shift+F) on `util.js` with ESLint's two problems | Fleet | ESLint's fixes (`var` and `let` to `const`) then Prettier's layout by `.prettierrc`; problems gone, the file status a check |
| Save (Ctrl+S) of `styles/site.css` (no language row, no server) | Fleet | Stylelint's fixes written: `#FFFFFF` to `#FFF`, the family quoted; Prettier not run (its default glob takes no `.css`) |
| Save twice of `broken.js` (a syntax error) | Fleet | One notification (the bell's count 1), the file left as it was |
| The reformatted file after switching skins | tui | The same text; nothing of the lane is drawn |

Not seen: the "On reformat" rows in Settings (on a web fixture, and their absence on a Rust
one), the notification's card itself (only the bell's count), a range reformat, a save while
typing. The lane drew nothing new: the rows are the Settings tool's existing controls, the
failures Fleet's notifications.

## Left

- **Seen in the app**, still: the "On reformat" rows in both skins and both scopes, and a
  quiet look on a Rust-only fixture (no process of the lane's, no rows).
- Fleet's Settings page for "On reformat" was seen only in the forms pass' two shots (found
  after the lane was built): its sub-headings per tool and the "To run on save" line under each
  mode are not drawn by WEEP; the mode's JSON values and the third choice's label are not
  known (above).
- Fleet's status bar form for a running or failed formatter: none known; none drawn.
- Range formatting through a server (`textDocument/rangeFormatting`): a selection with no
  Prettier formats the whole file through the server, as before.
- WebStorm's "Run on paste" for Prettier (on by default there): Fleet has no key; not built.
- ESLint's fix through its server waits for the server to be ready; a first save right after
  the workspace opens may come before it and skip ESLint's step.
- macOS and Windows unseen. On Windows a tool's `bin` is run with `node` as on Linux; a tool
  found on `PATH` as a `.cmd` is run directly.

## What the merger must wire

- `weep_format::node_program` (`crates/weep-format/src/find.rs`), marked
  `// web pack merge: wire to weep-toolchain's node kind`: finds `node` on `PATH`. Lane
  `package`'s Node toolchain should answer "the node program and environment for this
  workspace root" here.
- **CSS's row** (lane `markup`): Stylelint runs today by its glob on `.css`, `.less` and
  `.scss` with no language row and no server. Once CSS has a row and a server, nothing needs
  wiring for Stylelint: the glob still decides. If the CSS server provides formatting, step 1
  becomes that server's formatting on a stylesheet (before Stylelint), which is what WebStorm
  does. To check then: that `weep_lang::present` and `weep_format::present` agree about
  stylesheets for the settings rows.
- HTML and JSON (lane `markup`): Prettier formats both, but Fleet's default glob takes only
  `js,ts,jsx,tsx`; a user widens it. Nothing to wire.
- `docs/weep-ids.md`: no WEEP id or key was added; Fleet's keys above may be listed among the
  Fleet keys WEEP reads. `docs/fleet-probe.md`: the constants above, and Prettier's default
  as a departure.
- `Cargo.toml`: the member `crates/weep-format`, `weep-format` and `globset` in
  `[workspace.dependencies]`.

## Review fixes (2026-12-08)

- **A2. A CRLF file.** The buffer holds LF; a tool told to write CRLF (Prettier's `endOfLine`)
  answered with CRLF, and the edits put a `\r` before every `\n`, written as `\r\r\n`. The
  answer is now read as the buffer holds text (`weep_format::tool_text`, `weep_text`'s
  ending normalisation), and an answer with CRLF sets the document's ending to CRLF instead.
  An LF answer chooses nothing (the tool was given LF), so a CRLF file stays CRLF. Tested as a
  plain function; not run against Prettier with `endOfLine: crlf`.
- **A3.** `reformat-code` while a save's steps ran replaced the run and lost the save: the new
  run now writes once its steps are done (`Run::then_save`).
- **A4.** A save whose last step timed out, or whose steps ran out, wrote the document even
  while a "Save changes?" dialog asked about it. The end of every save's steps now goes by the
  closing dialogs' rule as an answer does (`format_arrived`): written, owed to the dialog's
  answer, or dropped.
- **A5.** A CLI tool is started in a process group of its own (Unix); a timeout or a cancel
  kills the group (`taskkill /T` on Windows), and the run waits on no pipe a process the tool
  started holds open: the readers answer on channels until the deadline. Tested on Linux with a
  shell that leaves a child behind. On Windows, once the tool itself has exited, what it left
  is out of `taskkill /T`'s reach; not built or run on Windows.
