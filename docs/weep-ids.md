# Ids of WEEP's own

Fleet's action ids and settings keys are WEEP's, verbatim (`CLAUDE.md`, "Ground rules").
Where Fleet 1.48 has no id or key for something WEEP does, the id is WEEP's own: an action
under `weep/`, a settings key under `weep.`. No Fleet id or key starts with either. This is
every one of them, whatever language or milestone it came with (moved here from
`docs/rust-tools.md` in M11, when a second language began to add rows).

One row per id: the id, what it does, why Fleet has none. A milestone that adds an id adds
its row here before it ends (`docs/roadmap.md`, "When a phase 2 milestone ends"), and Fleet's
inventory (`tools/fleet-probe/out/`) is searched first: an id Fleet has is never given a
`weep/` twin.

## The base

| Id | Kind | Does |
|---|---|---|
| `weep.skin` | setting, `"fleet"` or `"tui"`, default `"fleet"` | How WEEP draws itself: Fleet's look, or a terminal's on a grid of character cells (`docs/tui-skin.md`). Fleet has one look |

## Rust (M9), and what M10 added

| Id | Kind | Does |
|---|---|---|
| `weep/tests/jump-to-tool` | action | Shows the Tests tool. Fleet has no tests tool |
| `weep/tests/rerun-failed` | action | Runs the last run's failed tests again. Fleet's `run/rerun*` ids rerun a whole configuration |
| `weep/call-hierarchy` | action | The callers and callees of the function at the caret, in the Call Hierarchy tool. Fleet has none |
| `weep/call-hierarchy/jump-to-tool` | action | Shows the Call Hierarchy tool |
| `weep/expand-macro` | action | The expansion of the macro call at the caret, in a popup. Fleet has none |
| `weep/go-to-implementations` | action | The implementations of the item at the caret, as a gutter mark's click lists them. Fleet's inventory has no implementation id |
| `weep/linter/run` | action | Runs the linter (rust-analyzer's check) now |
| `weep/linter/cancel` | action | Stops the check that is running |
| `weep/linter/use-check` | action | Sets Fleet's `rust-analyzer.check.command` to `check` |
| `weep/linter/use-clippy` | action | Sets Fleet's `rust-analyzer.check.command` to `clippy` |
| `weep/debug/memory/jump-to-tool` | action | Shows the Memory tool. Fleet's debugger has no memory view |
| `weep/debug/disassembly/jump-to-tool` | action | Shows the Disassembly tool |
| `weep/debug/parallel-stacks/jump-to-tool` | action | Shows the Parallel Stacks tool |
| `weep/debug/add-data-breakpoint` | action | A data breakpoint on the variable selected in the Debug tool |
| `weep/debug/show-in-memory` | action | The Memory tool at the selected variable's address |
| `weep/cargo/jump-to-tool` | action | Shows the Cargo tool. Fleet has none |
| `weep/cargo/refresh` | action | Reads the workspace's packages again (`cargo metadata`) |
| `weep/coverage/jump-to-tool` | action | Shows the Coverage tool. Fleet has no coverage |
| `weep/coverage/run` | action | Runs the tests under coverage |
| `weep/coverage/clear` | action | Forgets the last coverage run, the gutter's stripes with it |
| `weep/run/apply-fix` | action | Applies the compiler's suggested fix for the message selected in a run tool's output |
| `weep.cargo.registryLookups` | setting, bool, default `false` | Lets WEEP ask crates.io for crate names and versions (decision 4) |
| `weep.editor.showInlineProblems` | setting, bool, default `true` | A problem's message at its line's end and the labels on its related spans |
| `weep.editor.showGutterMarks` | setting, bool, default `true` | The gutter's marks on implemented, implementing and recursive items |
| `weep.coverage.showInGutter` | setting, bool, default `true` | The last coverage run's stripes in the gutter |
| `weep.tests.runner` | setting, `"cargo"` or `"nextest"`, default `"cargo"` | What runs a test configuration for the Tests tool |
| `weep.debugger.skipStdlibInStepping` | setting, bool, default `false` | A step into std, core or alloc carries on out of it. Fleet has no step filter |
| `weep.debugger.skipDependenciesInStepping` | setting, bool, default `false` | The same for the crates `Cargo.lock` takes from a registry or git |
| `weep/insert-live-template` | action, no chord (M10) | A list of the file's snippets in the Goto frame, filtered as you type; Enter inserts one at every caret with a session. The IDEs' Insert Live Template; Fleet has no snippet list (its `insert-snippet` expands the prefix at the caret) |
| `snippets/` in WEEP's config folder | file location (M10) | The user's snippets in Fleet's `snippets.json` format: `<language>.json`, and `*.code-snippets` files with a `scope`. Fleet has no user snippet file at all (the forms probe, `docs/fleet-probe.md` "Snippets") |

Fleet's own ids M9 uses: the action `run/test/show-comparison-failure` (the assert diff), the
settings `rust-analyzer.check.command` and `rust-analyzer.cargo.features`. `select-toolchain`
and the `toolchains` key are Fleet's too; M10 built them for Rust (`weep-toolchain`,
`docs/fleet-probe.md`, "M10: toolchains"), with no chord, as in Fleet's keymaps.

The seven tool names (Tests, Call Hierarchy, Cargo, Coverage, Memory, Disassembly, Parallel
Stacks) are WEEP's own as well; a tool has no id beyond its jump-to-tool action.

## The language seam (M11) and the web languages' servers

Fleet has `nodejs.eslint` and `nodejs.typescript` (the paths of the two packages) and no key
for a server's own settings, so each server's settings live under a prefix of WEEP's own, the
one its row in the language table names (`crates/weep-lang/src/table.rs`). The keys below a
prefix are the server's, passed through as they are.

| Id | Kind | Does |
|---|---|---|
| `weep.vtsls.*` | settings, a prefix | The TypeScript server's own section (`vtsls`), when the server is vtsls: `weep.vtsls.autoUseWorkspaceTsdk` reaches it as `vtsls.autoUseWorkspaceTsdk` |
| `weep.typescript.*` | settings, a prefix | The `typescript` section a TypeScript server asks for (VS Code's keys: `weep.typescript.inlayHints.parameterNames.enabled`) |
| `weep.typescript.disableAutomaticTypeAcquisition` | setting, bool, default `true` | Under that prefix, and the one key WEEP sets itself: a TypeScript server left alone fetches `@types` packages through npm for what a file imports. WEEP downloads nothing unasked, so it is off; `false` lets the server do it (VS Code's key and default are the other way round) |
| `weep.javascript.*` | settings, a prefix | The same server's `javascript` section |
| `weep.eslint.*` | settings, a prefix | ESLint's server's settings over WEEP's defaults for them (the VS Code extension's keys without their `eslint.`: `weep.eslint.run`, `weep.eslint.nodePath`, `weep.eslint.workingDirectory`) |
| `servers/` in WEEP's config folder | file location | Where a language server is installed on the user's click (rule 4 of admission), a folder per server: `servers/eslint/node_modules/...`. Read for a server before `PATH`, after the project's own `node_modules/.bin`; nothing there is updated by WEEP |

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

