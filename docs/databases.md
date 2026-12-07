# Databases: what WEEP takes from DataGrip

Started 2026-12-02 with a probe of JetBrains DataGrip; steps 1 and 2 built 2026-12-03, steps 3
to 8 on 2026-12-06. This is the record of the databases pack (`docs/roadmap.md`, "The packs",
entry 2): the plan, the decisions, the files and what each owns, each step's status and what is
left of it, what was seen on a screen, and what is out and why. Keep it current: a step that
gains or drops something says so in its own section below, and a surface seen on a screen
changes its row in "What was seen" and nothing else.

## Sources

- **The DataGrip probe**, outside this repo at `../jetbrains-probe/datagrip/` (start with
  `reports/00-synthesis.md`). DataGrip 2026.3.0.1 (build 263.7307.336), 2026-12-02, three
  lanes: two static (`01-db-core.md`: data sources, drivers, introspection, the explorer,
  sessions, settings, actions; `02-sql-grid.md`: the console, the SQL language, the grid,
  import and export) and a live one on SQLite, DuckDB and a scratch PostgreSQL server
  (`live.md`). It records behaviour: defaults, statements sent, what is drawn where. Where the
  live lane saw something, it wins over the static reports. Its `help/` and the screenshots
  under `live/` are JetBrains' copyrighted material: read them, never copy text or images from
  them into this repo (rule 6 of admission: behaviour from the probe, looks from Fleet).
- **The driver crates and the databases themselves.** `rusqlite` 0.43 (MIT; SQLite compiled
  in), `duckdb` 1.20001 (MIT; compiled in, with its JSON functions and Parquet), `tokio-postgres`
  0.7 (MIT or Apache-2.0). Each claim the pack stands on was checked in the crate's source or
  against the engine, and every library test runs the real engine (PostgreSQL's on a scratch
  cluster, below).
- **Other clients**, checked 2026-12-06 by a web search of DataGrip's help for 2026.3,
  Microsoft's PostgreSQL extension for VS Code, SQLTools' settings and VS Code's API reference
  ("Checked against other clients", below).
- **Fleet 1.48** has no data source, connection, SQL execution or grid id, key or file. Every
  id of the pack is WEEP's own (`docs/weep-ids.md`, "Databases").

## The one fact that sorts everything

No server gives any of this. DataGrip is a JDBC client: drivers are Java archives run in a JVM
per connection, what a database holds comes from its own catalog queries per DBMS, and SQL is
understood by its own parser and resolver per dialect. So nearly all of the pack is native work
that stands alone, on Rust drivers and each database's own catalog, and what needs JDBC is out.
The cost is breadth, not depth: DataGrip covers 29 DBMSs and 35 dialects; WEEP does three
databases well. All eight JetBrains IDEs bundle these tools (`DatabaseTools` with
`grid-plugin`), so every later pack gains from them. The pack needs nothing of M11 or M12 and was
built beside them, straight after M10.

## Decisions

1. **SQLite, PostgreSQL and DuckDB** (the owner's, 2026-12-02). DuckDB over MySQL: it is
   embedded, reads CSV and Parquet, and can attach the other two and join across them. MySQL is
   a later fourth.
2. **No password in a file** (the owner's, 2026-12-02). Neither connection file holds one. A
   password is kept in the system's keyring, and asked for each time where there is none. One
   found in a hand-written file (a URL, `properties`) is reported, kept out of what WEEP writes
   and never handed to a driver.
3. **The console is a plain `.sql` file** in the workspace attached to a connection (the
   owner's, 2026-12-02). None is kept in WEEP's config folder or opened unasked, as DataGrip's
   are.
4. **Quiet** (the owner's, 2026-12-02; rule 4 of admission). No connection is opened and
   nothing is read from a database until the user asks. DuckDB is told not to install extensions
   by itself (`autoinstall_known_extensions`), since a statement naming a URL or another
   database would otherwise download one unasked. What makes the tools show is under "What makes
   the tools show".
5. **Driver crates per database** (2026-12-03, by checking): step 7 needs each result column's
   origin table, so the driver layer was chosen for it ("Before step 2", below).
6. **Editing only where the row's key is known** (2026-12-02, from the live probe). DataGrip also
   edits a join's rows keyed by a column's old values, unwarned; WEEP does not.
7. **SQL's syntax errors are not problems** (2026-12-06). The grammar is one dialect and fails
   on much valid SQL ("SQL as a language", below); the database says what is wrong when a
   statement runs.
8. **Submit follows the connection's mode** (2026-12-06; step 7). `transactions: auto`: the
   pending statements run in one transaction that is committed. `manual`: they run inside the
   open transaction, left to Commit and Roll back.
9. **Ids**: all WEEP's own, under `weep/` and `weep.`; a driver's name is DataGrip's driver id
   (`sqlite`, `postgresql`, `duckdb`), so its data sources can be imported by name.
10. **Sizes and colours** are existing metrics and theme tokens wherever they can be; Fleet's
    themes have no table keys. Every new constant is an estimate in `docs/fleet-probe.md`, "The
    database tools (WEEP's own, 2026-12-06)". No DataGrip size, colour, word or picture was
    taken.

## Steps and files

| # | Step | Library (no gpui, `crates/weep-db`) | App side (`crates/weep/src`) | State |
|---|---|---|---|---|
| 1 | The connection file | `connections`, `url`, `secrets` | `database_store.rs`, `workspace/databases.rs` | Built 2026-12-03 |
| 2 | Drivers and connecting | `session`, `value`, `sqlite`, `duck`, `pg` | `database_store.rs` | Built 2026-12-03 |
| 3 | Introspection and its cache | `catalog`, `cache`, `introspect` in `sqlite`, `duck`, `pg` | `database_store.rs` | Built 2026-12-06 |
| 4 | The explorer | | `database_tool.rs`, `workspace/databases.rs` | Built 2026-12-06 |
| 5 | The console | `script`, `log`, `session` (manual transactions, kept results) | `workspace/console.rs`, `query_output.rs` | Built 2026-12-06 |
| 6 | The grid, read-only, and CSV files | `grid`, `csv` | `data_grid.rs`, `workspace/tables.rs` | Built 2026-12-06 |
| 7 | The grid's editing | `edit` (DuckDB's parse read in `duck`) | `data_grid.rs`, `workspace/grid_edits.rs`, `query_output.rs` | Built 2026-12-06 |
| 8 | Completion and the first inspections | `complete`, `inspect` | `workspace/sql_complete.rs` | Built 2026-12-06 |
| | SQL as a language (for the console) | `weep-lang` (`sql`, `csv`, `tsv` rows), `weep-syntax` (`tree-sitter-sequel`) | | Built 2026-12-06 |

### What each file owns

`crates/weep-db` (`Cargo.toml`: `rusqlite` with `bundled`, `column_metadata` and
`column_decltype`; `duckdb` with `bundled`, `json` and `parquet`; `tokio-postgres` with a tokio
runtime on the session's own thread):

- `connections`: the two files and their twin pair in WEEP's config folder, parsed with unknown
  keys kept and written with only what differs from the default; what a connection resolves to
  for a driver (`Target`); `SharedFile::problems` and `leaks` (a password found).
- `url`: libpq's URI (`postgresql://`, `postgres://`), `sqlite:` and `duckdb:`, each also with
  `jdbc:` in front; a password cut out of the text.
- `secrets`: the keyring's name for a password (`weep://connection/<id>`) and the two decisions
  round a connect (`Step`, `Keep`). The keyring itself is gpui's credentials.
- `session`: one `Session` over the three drivers and a `Worker` owning one on its own thread,
  answered through `poll`; connect, statements, cancel, close, the keep-alive query, the idle
  disconnect, manual transactions, notices as events, results kept for their later pages.
  `sqlite`, `duck` and `pg` are its private drivers.
- `value`: typed values, a result's columns with each one's origin table, an error with the
  database's code and, where it gives one, its place.
- `catalog`: what a database holds, the same shape for the three; `cache`: the catalog as one
  JSON file per connection under `db-cache/` in WEEP's config folder.
- `script`: a text split into statements per dialect by a lexer of WEEP's own, the statement at
  the caret, a statement's kind; `log`: the output log's entries and words.
- `grid`: the data grid's model (cell text, widths, selection, copy, CSV export, a page's sort,
  paging); `csv`: a tolerant CSV and TSV reader that parses a page from its own bytes.
- `edit`: whether a result can be edited, the pending changes, the statements they become,
  their submit.
- `complete`: what the caret is in per dialect, the tables in scope, the items from the catalog;
  `inspect`: four inspections, silent unless sure.

`crates/weep/src`:

- `database_store.rs`: one store a workspace. Reads the four connection files (looking at them
  every 2 s), writes only the per-user file's `server` and `schemas`, owns a `Worker` per open
  connection, carries out the password decisions with gpui's credentials, holds the catalog and
  writes its cache, and is what the console and the grid run statements through (`run`,
  `run_kept`, `fetch`, `count`, `apply`, `commit`, `rollback`).
- `database_tool.rs`: the Database tool (right panel), the explorer tree.
- `workspace/databases.rs`: the store and the tool in the workspace, the `weep/database/*`
  actions of step 4, the password dialog, Open Connections File and its skeleton, Test
  Connection's notification, and the visibility rule (`shows`).
- `workspace/console.rs`: a `.sql` file on a connection: the status bar item and the
  connection list, runs, the gutter's run icons, the marks that follow edits, results and their
  pages, transactions and the questions before a close.
- `query_output.rs`: the Query Output tool (bottom panel): the log and the result tabs.
- `data_grid.rs`: the grid's view in both skins, its cell editor and the marks of pending
  changes.
- `workspace/grid_edits.rs`: a result grid's table found from the catalog, its submit through
  the store, the questions before pending changes are dropped.
- `workspace/sql_complete.rs`: a SQL file's completion from its connection's catalog in the
  editor's popup, and the inspections as its problems.
- `workspace/tables.rs`: a CSV or TSV file as a table, and a grid's export to a file.
- `layout.rs`: `sqlConnections` (each SQL file's connection) and `databaseTree` (the tool's
  folds and selection) in `layout.json`.
- Icons, WEEP's own drawings: `weep/database`, `weep/table`, `weep/column`, `weep/key`,
  `weep/console`, `weep/last-page`.

## What makes the tools show

Rule 4 of admission, as built on 2026-12-06 (`shows` in `workspace/databases.rs`, tested;
`offered_tools` in `workspace.rs`; `offers_query_output` and `console_status` in
`workspace/console.rs`). The roadmap had it as "not written down"; this is it.

- **The Database tool and the `weep/database/` actions.** The tool is offered in the `+`
  chooser and Goto's Tools, and every action whose id starts with `weep/database/` is listed in
  Goto's Actions, only while the workspace holds one of:
  - a file whose last extension is `.sql`, `.sqlite`, `.sqlite3`, `.db` or `.duckdb` (case
    ignored; `shop.db.bak` does not count). The names looked at are the file index's (hidden
    files included; gitignored files and `files.exclude` left out) and the files in the
    workspace's root folder itself, read directly, so an ignored database file at the root
    counts and one below it does not;
  - the file `.fleet/weep.connections.json`.

  It is looked at again whenever the file index is built (at open, and after WEEP creates,
  renames, moves or deletes a file) and whenever the store sees the connection files change.
  A connection in WEEP's config folder does not count, nor does the per-user
  `.fleet/weep.connections.local.json` alone, nor a `.ddl`, `.csv`, `.tsv` or `.tab` file.
  A tool already in a panel is not taken out when the rule turns false; panels' tools are not
  kept in `layout.json`, so this lasts until WEEP quits.
- **Query Output** is offered once a statement was run, a table's rows were asked for, or a
  commit or rollback was sent in that window (`console.ran`), whatever the rule above says; it
  is not kept across a restart. Its action, `weep/database/output/jump-to-tool`, is under
  `weep/database/` and so hidden in Goto with the others while the rule is false.
- **A SQL file**, whatever the rule says. A SQL file is one the language table's `sql` row
  takes (`.sql` and `.ddl`). While one is the active editor the status bar shows its
  connection item ("No connection" where it has none). Its view gets completion (keywords alone
  without a connection) and the inspections (an `UPDATE` or `DELETE` without `WHERE` even with
  no connection). Ctrl+Enter runs there.
- **Run icons** sit on a SQL file's statements only while the file has a connection: the one
  chosen for it, else the only connection the store has (a workspace's or WEEP's config
  folder's).
- **A CSV file's table button** sits on any `.csv`, `.tsv` or `.tab` file's editor in the Fleet
  skin, whatever the rule says.
- **The grid's and the CSV table's actions** (`hidden` in `workspace/databases.rs`, tested
  over the real action ids): `weep/csv/*` is listed in Goto's Actions once the workspace holds
  a `.csv` or `.tsv` file, `weep/grid/*` once it holds one of those or the rule above is true.
  Until 2026-12-06 both were listed in every workspace, which the quiet test found.
- **Only Goto and the chooser are gated.** An action still answers from a user's keymap in a
  workspace with nothing of the pack (`weep/database/jump-to-tool` opens the tool), as M11
  recorded for `weep/tests/*`, `weep/cargo/*` and `weep/coverage/*`.
- **Nothing connects unasked.** A connection opens on Connect, Refresh, Test Connection, a
  double click or Enter on a closed connection's row, a statement run, a table's rows, or a
  Submit. The keyring is read only at a connect of a server connection whose `savePassword` is
  `forever`; a file database never touches it.

Seen on screen 2026-12-06, a scratch workspace per trigger: the tool and its actions show for
`migrations/001_init.sql`, `data/shop.sqlite`, `shop.db`, an empty `lake.duckdb`, the
connections file alone and a git-ignored `app.db` in the root; they do not for a CSV file alone
(its tab has the table button), a git-ignored `data/app.db`, a connection in WEEP's config
folder, or a `.sql` file outside the workspace opened with Ctrl+O (which still gets
"SQL  No connection" in the status bar). A connections file written from outside is seen within
two seconds (the store looks for it every two seconds, in every workspace); a `.sql` file
written from outside is not seen until WEEP's own next file operation or a restart, the file
index having no watcher (the Fleet base's limit, M11's language presence has it too).

### The quiet test (2026-12-06)

Run as scenes with `tools/fleet-probe/quiet.py`, as M11's: every scene on the commit before the
pack's app side (`a3d4717`), on the pack (`8dd3b2f`) and on the tree with the fix below, 325
shots a build, each compared with Fleet's shots taken anew that day (Fleet 1.48 offline through
`xprobe.py`; M10's were gone from the machine). The same `compare.py` verdict on all 325 between
`a3d4717` and the fixed tree: 41 pass, 152 differ, 113 without scans, 19 without a Fleet shot;
the 41 are M11's. 287 shots are equal to the pixel between the builds, the rest the fixture's
own path, the caret's blink phase, the process list and the moment Smart Mode's answers arrived.

- One leak found and fixed: Goto's Actions listed the grid's and the CSV table's 21 actions in a
  workspace with nothing for them (`rings`' `actions` shot); see the rule above.
- Under an execve trace the three builds start the same programs on the Fleet fixture (`git`,
  `cargo`, `rustc`, `rust-analyzer`, `rustup`, the terminal scenes' shells). In an idle session
  of 30 s `8dd3b2f` has the same threads, descriptors, children and config files as `a3d4717`,
  with no `db-cache/`, no worker thread and no keyring call: its whole trace is four failed
  opens of the connection files.
- A scene aimed at the places a row could leak (the `+` chooser, Goto's Tools, the right-click
  menus, both panels, Actions typed "database", "sql", "connection", "transaction") is equal to
  the pixel between the builds; Ctrl+Enter in a Rust file still inserts a line.
- Left, for the owner to judge: a database file git ignores below the root does not show the
  tools (databases are commonly ignored; a walk through ignored folders has its cost); the
  status bar's connection item shows for a `.sql` file opened from outside the workspace, where
  the tool stays hidden; the two-second look for the connection files in every workspace; the
  actions answering from a keymap.

## Ids of WEEP's own

In `docs/weep-ids.md`, "Databases (the pack so far)": the three file locations, the keyring's
name, `db-cache/`, 16 actions under `weep/database/`, 19 under `weep/grid/`, 2 under `weep/csv/`
and `sqlConnections` in `layout.json` (`rust_tool_ids_are_fleets_or_weeps_own` in `keymap.rs`
counts them). The keys inside the connection files are listed where they are read,
`crates/weep-db/src/connections.rs`. No settings key of the pack exists yet: nothing is on a
Settings page.

## Status

### Before step 2: the driver check (2026-12-03)

Step 7 needs each result column's origin table. Checked in the crates' sources, a run for
SQLite, DuckDB's own parse for DuckDB; PostgreSQL read, not run against a server at the time.

- SQLite, `rusqlite` with `bundled` and `column_metadata`: `Statement::columns_with_metadata()`
  gives the database, table and column of each result column. Run on joins, aliases, a view and
  a subquery: every plain column comes with its base table (through the view and the subquery
  too, `rowid` as the key column it is), an expression or a window function with none.
- PostgreSQL, `tokio-postgres`: `Column::table_oid()` and `Column::column_id()`, from the
  server's row description; the names are two catalog lookups.
- DuckDB, `duckdb`: no origin for a result column, in the crate or in DuckDB's C API (548
  functions). DuckDB does give its parse of a statement, `json_serialize_sql`: the select list
  and the tables in `FROM` with their aliases. So step 7 for DuckDB is a resolver of WEEP's own
  over that tree, editable only where it can be sure.

### Step 1: the connection file

**Built** (2026-12-03, `connections`, `url`, `secrets`). `.fleet/weep.connections.json`, meant
for version control: `id`, `name`, `driver`, `file` or `host`, `port`, `database`, or one `url`;
`options` (`readOnly`, `transactions`, `isolation`, `switchSchema`, `timeZone`,
`keepAliveSeconds`, `autoDisconnectSeconds`, `startupScript`, `autoSync`), `ssl`, `ssh`,
`properties`, `folder`, `color`, `comment`. Its per-user twin
`.fleet/weep.connections.local.json`: `user`, `auth` (`password`, `none`, `pgpass`),
`savePassword` (`forever`, `untilRestart`, `never`), `schemas`, `server`. The same pair
(`connections.json`, `connections.local.json`) in WEEP's config folder for connections of no
workspace. The split is DataGrip's (`dataSources.xml` and its `.local` twin); the format is
WEEP's.

- A hand-written connection needs a name, a driver and a file or a host; WEEP gives the ones it
  makes an id, so a rename keeps the user's part and the password.
- Only what differs from the default is written, a file inside the workspace by its relative
  path, unknown keys are kept, a file is written beside and renamed over, and a file that does
  not parse is named and never written over. The Database tool shows each file's problems.
- A URL may stand for the fields: libpq's, `sqlite:`, `duckdb:`, each also with DataGrip's
  `jdbc:` in front.
- The keyring is gpui's (`cx.write_credentials`: the Secret Service, Keychain Services, the
  Credential Manager), so it costs no dependency. `secrets` holds the two decisions as tested
  functions: before a connect (a file database takes no password; the keyring read only for
  `forever`; otherwise ask), and after it (a typed password kept where `savePassword` says only
  after the server took it; with no keyring, `forever` asks each time and keeps nothing).

**Left.** No form or completion inside the connections file and no prompt that writes a row
(SQLTools ships a form; within rule 5 the form is completion and checking in the file, or a
prompt). `folder` and `color` are read and ignored; so are `switchSchema` (no schema is set on a
session) and `autoSync` (the catalog is read again after every definition whatever it says,
`workspace/console.rs`). The local file is not put into `.gitignore` by WEEP. DataGrip's
`dataSources.xml` is not imported, although the driver names were chosen for it.

### Step 2: drivers and connecting

**Built** (2026-12-03, `session`, `value`, `sqlite`, `duck`, `pg`). One `Session` over the three
drivers and a `Worker` that owns one on its own thread and answers through `poll`: the connect
with Test Connection's facts (the database, its version, a small query's time), statements in
order with their time, cancel, close, the keep-alive query (`keepAliveSeconds`, unset none) and
the idle disconnect (`autoDisconnectSeconds`, unset never).

- A statement gives rows (typed values, each column's type name and, for SQLite and PostgreSQL,
  its origin table), a count of changed rows, or done. An error has the database's code, and
  PostgreSQL's its place in the statement.
- A page is `limit` rows and says whether there were more: DuckDB's result is streamed; a
  PostgreSQL statement that only reads is cancelled once the page is full, one that writes runs
  to its end.
- `readOnly`, `isolation`, `timeZone` and `startupScript` are applied at the connect;
  `~/.pgpass` is read as libpq reads it. A PostgreSQL connect times out after 10 s.
- PostgreSQL's socket is WEEP's own (`pg.rs` dials it and hands it to `tokio-postgres` through
  `connect_raw`); a cancel goes over a socket of its own.
- Tested with the real engines; PostgreSQL's test makes a scratch cluster and is skipped
  without `initdb` and `postgres` on `PATH` (seen on 17.12). DuckDB's first build takes
  minutes.

**Left.** An encrypted connection (`ssl`) and an SSH tunnel (`ssh`) are read from the file and
refused at the connect ("not built yet", `pg.rs`). DuckDB's time zones need its ICU extension,
which is not compiled in, so a `TIMESTAMPTZ` shows in UTC. What the two compiled-in engines add
to the binary is not measured (the app links `weep-db` since step 4; the size is unknown).

### Step 3: introspection and its cache

**Built** (2026-12-06, `catalog`, `cache`). One `Catalog` for the three databases: schemas (with
the database above them where there are two levels, known as `database:schema`, the spelling of
the connection's `schemas`), their tables, views, materialized views, virtual and foreign tables
with columns (type, not null, default, generated, comment), the primary key and unique
constraints, foreign keys with their actions, the indexes no constraint owns, checks, triggers,
the source where the database keeps one, and routines and sequences.

- `Session::introspect` reads it on the connection's own session (a second one would not see an
  in-memory database or a temporary table); a `Worker` queues it between statements; cancel
  stops it.
- SQLite: `PRAGMA database_list`, `table_list`, `table_xinfo`, `index_list`, `index_xinfo`,
  `foreign_key_list` and `sqlite_master`; an object that cannot be read (a view that no longer
  compiles) is left without that part; a table with a rowid says which alias no column hides.
  DuckDB: its `duckdb_*()` functions, attached databases included, macros as the routines.
  PostgreSQL: eight statements over `pg_catalog` however many schemas, every name spelled with
  its schema (DataGrip sent about 175).
- A schema is loaded or only named. With none chosen: every schema of a file database but the
  system's, and for PostgreSQL the ones on the search path (DataGrip selects only `public`).
  One schema is refreshed by reading it alone and laying it over what was known
  (`Catalog::refreshed`).
- The cache: `db-cache/<root, flattened>/<key, flattened>.json` in WEEP's config folder, never
  in the workspace; a file of another version or another connection is no cache. Tested with
  the real engines (PostgreSQL 17 on the scratch cluster).

**Left.** DataGrip's three levels (names only; all but sources; everything) are not built, a
schema being loaded whole or not at all. One table is not read again alone. Nothing knows without
a full read that nothing changed (SQLite's `PRAGMA schema_version`, PostgreSQL's `xmin`).
PostgreSQL's types (enums, domains, composites), extensions and roles are not read, and
partitions show as tables of their own. A SQLite CHECK is only in the table's source. DuckDB
gives no row id that stays, and a foreign key's schema only in its text. The system catalogs come
from the server when asked for, not from snapshots shipped with WEEP. The columns query names
`attgenerated`, which PostgreSQL has from 12 on (no older server was tried). A cancel in the
middle of a read is built and not tested.

### Step 4: the explorer

**Built** (2026-12-06, `database_store.rs`, `database_tool.rs`, `workspace/databases.rs`).

- **The store** reads the four connection files, owns a `Worker` per open connection, shows the
  cached catalog before a connect, reads the catalog after one and writes the cache after each
  read. It writes the per-user file, and only it, in two places: `server`, what the server said
  at a connect, and `schemas`, once the user loads a schema by hand (its row opened, or Refresh
  on it), so the choice lives on without the cache. Its own write is no change from outside.
- **The password**: a file database never touches the keyring; for a server `secrets` decides,
  and a refused password is forgotten (the keyring's too) and asked for again with the server's
  words, in Fleet's confirm dialog with a masked field and, where the password can be kept, a
  check box ("Save in the system's keyring" or "Remember until WEEP quits").
- **The tree**: connection (its state in the note: the database's name and version,
  "connecting…", or the database's own error), database where the catalog has that level more
  than once (DuckDB), schema (a schema only named marked so and read on its expand), the groups
  with counts (Tables, Views, Routines, Sequences), a table's parts (Columns, Keys, Foreign Keys,
  Indexes, Checks, Triggers) and their rows, in the file tree's row form. A right-click menu and
  the file tree's keys; a double click or Enter on a closed connection opens it, on a table or a
  view shows its rows (step 5).
- **Actions**: Connect, Disconnect, Refresh, Cancel, Test Connection (a notification: what
  answered and how fast), Copy Name, Copy Qualified Name (quoted, after its schema and DuckDB's
  database; a column after its table; a key, a check or a trigger has none; tested), Open
  Connections File (written only on that action where the workspace has none: a row per database
  file found, eight at most, or one in-memory SQLite row; never a row naming a file that is not
  there, which SQLite would create).
- An open connection whose row changes on disk in what its connect uses says so in a
  notification and keeps the settings it was opened with (tested). The tool's folds and
  selection are kept in `layout.json` (`databaseTree`, tested).

**Left.** No speed search, multi-select or drag. A gitignored database file below the root is not
seen. Once `schemas` is written, a schema new on the search path is only named until loaded by
hand. No Reconnect button in the notification of a changed row. No go to an object and no DDL of
an object (both in the probe's step 4).

### Step 5: the console

**Built** (2026-12-06; library `script`, `log`, `session`; app `workspace/console.rs`,
`query_output.rs`).

- **The library.** `script` splits a text into statements per dialect (strings, quoted names,
  comments nested where the dialect nests them, dollar quotes, a SQLite trigger's body,
  PostgreSQL's `BEGIN ATOMIC`), in char ranges, never panicking on half-typed text. The statement
  at the caret is the one holding it, else the one before while the caret is on its line after
  the `;` or on a blank line right under it, else the next (DataGrip's default outside a
  statement is nothing, and it asks whether to run the statement or the script). A selection is
  split alone. A statement's kind comes from its first words.
- **Manual transactions** (`transactions: manual`): a transaction opens before the first
  statement that needs one; commit and rollback are requests; on PostgreSQL every statement runs
  in a savepoint, so a failing one leaves the transaction open (DataGrip starts at the second).
  A user's own `BEGIN` in auto mode is followed. The transaction's state is asked of the
  database after every request, never counted: SQLite's autocommit flag; PostgreSQL's status
  byte of each ReadyForQuery, read off WEEP's own socket, the Query and Sync messages counted so
  the status is never read before an error's own ReadyForQuery; DuckDB's `txid_current()` asked
  twice (the crate's `is_autocommit` always says yes). Tested where the words mislead: a failed
  `PREPARE TRANSACTION` is a rollback, SQLite's `INSERT OR ROLLBACK` ends one, DuckDB's error
  aborts one. A session closing with a transaction of the user's open rolls it back and says so,
  and the store says the same where it drops a worker with one open.
- **The console.** A SQL file runs on a connection chosen in a status bar item (the toolchain
  item's form, a list in the Goto frame), kept per file in `layout.json` (`sqlConnections`),
  never in the workspace's shared files; with one connection it is the offer. `weep/database/run`
  (Ctrl+Enter, Cmd+Return, in a SQL file only; elsewhere the key stays Fleet's
  `editor/insert-new-line-below`) runs the statement at the caret or the selection's statements
  in order up to the first error; `run-file` the file's. A run icon sits on each statement's
  first line where the file has a connection. The running statement is marked in the editor; an
  error's place, where the database gives one, is a problem at that char until the next run or
  an edit at it. A statement's range, its error's place and the statements a run has still to
  send follow the edits made meanwhile (`console::follow`, tested). After a definition the
  catalog is read again.
- **Query Output** (bottom panel, WEEP's name): the log (each entry's time, statement, words and
  notices; a failed one in the error colour, a click on it going to its place) and result tabs
  holding the grid, the first tab not pinned taken by the next result. A double click on a table
  or a view in the Database tool shows its first page the same way, the name quoted per dialect.
  Commit, rollback and the mode's toggle are actions, the state shows in the status item and the
  tool's strip, and a disconnect, a closed window and a quit ask first with one open.
- **Results kept for their later pages** (`Session::run_kept`, `fetch`, `count`, one key per
  result tab). SQLite: the statement stays open on the worker's thread, a statement that writes
  is read whole, open ones are read to their end before a definition. DuckDB: its streamed
  result the same way, but DuckDB runs nothing beside an open result, so one is read to its end
  before any other statement, catalog read, commit or rollback, and the keep-alive waits.
  PostgreSQL: `DECLARE ... SCROLL CURSOR WITH HOLD`, read with `MOVE ABSOLUTE` and `FETCH`; in the
  user's transaction it outlives a commit but not a rollback; in auto mode the session begins a
  transaction of its own for it and commits it before anything but a page, a count or another
  kept result. A query a cursor will not hold and a write that gives rows are kept whole. What
  closes a result: the tab's next run, the tab closed, the connection's end, a rollback of its
  transaction; a page asked after says so. The row count only on a click (the paging label
  `1–500+`, or Last Page while no total is known; `console::page_step`, tested). Tested with the
  three real engines.

**Left.**
- A count or Last Page on a large SQLite or DuckDB result holds every row in memory
  (PostgreSQL's server keeps them).
- PostgreSQL's last page read alone computes a volatile column again, and a page between it and
  those read in order is read alone too.
- In auto mode on PostgreSQL an open result holds a transaction (and its locks) until the next
  statement or the idle disconnect.
- SQLite gave no error position in the runs seen. (`sqlite.rs` reads SQLite's byte offset where
  `rusqlite` reports an input error; no test covers it. DuckDB's errors never carry a place,
  `duck.rs`.)
- `EXPLAIN ANALYZE` of a write counts as a read; `SELECT INTO` is not seen as a write.
- A notice arriving while idle waits for the next request.
- The log's text is not selected by the pointer (an entry is selected whole and copied);
  long lines are cut.
- The choice does not follow a renamed file, nor do the run icons (an editor's driver is set
  when it opens and when the connections or a choice change).
- A result as an editor tab beside the file (SQLTools' way) can be an action later, as the
  tiling already lets a tool be.
- The query plan as a third kind of tab (DataGrip's Database Output) can come later.

### Step 6: the grid, read-only, and CSV files

**Built** (2026-12-06; `grid`, `csv`; `data_grid.rs`, `workspace/tables.rs`).

- `grid` is the model: a cell's text (`NULL` apart from an empty string, numbers to the right,
  line ends and tabs shown, text cut at 200 chars, a blob as its first 16 bytes and its length),
  widths from the content (4 to 40 chars, 2 to 400 by a drag), a selection of cells, rows,
  columns or all with the keys' moves, copy (one cell as it is, several as TSV), export as RFC
  4180 CSV, a sort of the loaded page that says it is of the page only, pages of 500.
- `csv` reads CSV and TSV tolerantly in one pass (the delimiter among `,` `;` tab `|`, a guessed
  header, BOM, any line end, ragged rows) and parses a page from its own bytes, with no limit on
  size.
- `data_grid.rs` paints only the cells in view, the header and the row numbers frozen, both
  scrollbars, a column resized by a drag or fitted on a double click, a sort on a header's click,
  a detail area for a cell that is cut, the paging, Last Page and Export in a footer, cells on
  the grid in the tui skin. Every colour is an existing token.
- A `.csv`, `.tsv` or `.tab` file opens as text; a button in the Markdown layout button's place,
  or `weep/csv/toggle-table`, shows it as a table from the document's text (unsaved text
  included, read again when it changes). `weep/csv/toggle-header` overrides the header's guess.
- Export (`weep/grid/export-csv`) asks for a file name in the prompt under the toolbar and never
  writes over an existing file.

**Left.** No hover card. A drag selects without autoscroll. Export is of the loaded page or the
selection, never all pages. A file too big for an editor gets no table (`CsvFile` pages from disk
and is not used). The table's state is not kept in `layout.json`. The table button covers the
last header's end when scrolled fully right. Widths count chars, so wide glyphs are clipped. No
way to choose the delimiter. Text sorts char by char. A CSV file's table stays read-only. From
the probe's step 6, not built: a `WHERE` and `ORDER BY` field, copy as Markdown or `INSERT`s, a
record view, the status bar's position and aggregate items.

### Step 7: the grid's editing

**Built** (2026-12-06; `edit`; `data_grid.rs`, `workspace/grid_edits.rs`).

- **What is editable** (`edit::target`): every column that is a table's comes from one base
  table (by the origin SQLite and PostgreSQL give; for DuckDB by WEEP's own reading of
  `json_serialize_sql`'s parse, run in an in-memory DuckDB of its own: one `SELECT` from one base
  table, plain column references and `*`, the `*` taken from the catalog and checked against the
  result's names), that table is a table in the catalog, and its primary key, else a unique key
  of columns that are not null, else SQLite's `rowid`, is among the columns. A loaded row whose
  key is NULL or comes twice makes the page read-only. A join, a `UNION`, a view, a grouped row,
  a `WITH`, a subquery and a statement that writes are read-only with the words why; a computed
  column of an editable result is the one read-only column.
- **Editing**: a cell in place (Enter, F2, a double click, or typing on it; Enter keeps, Tab
  keeps and moves, Escape drops), checked by its column's type where WEEP can (whole numbers,
  numbers, booleans, bytes as `\x` hex, SQLite's affinity), everything else going as text;
  `NULL` and the column's default as actions; rows added after the others and deleted (marked
  until the submit); a cell, the selection's rows, or all reverted. Marks in the diff colours,
  the row numbers in the git colours, `DEFAULT` dim where an added row's cell takes it.
- **Statements**: each row one statement by its key's loaded values (`UPDATE ... WHERE key =
  old`, `INSERT`, `DELETE`), names quoted, values as literals of the dialect, so the preview
  (`weep/grid/preview`) shows exactly what runs. An `UPDATE` and an `INSERT` return the row
  (`RETURNING`), shown as the database holds it; a statement that changed no row or more than
  one fails the submit.
- **Submit** (decision 8): one request on the connection's worker (`Worker::apply`), its
  statements and words in the log. Auto: one transaction, committed; any failure rolls all back
  and the changes stay pending with the database's words. Manual: inside the open transaction
  (opened if none); a failure takes back the submit's own statements through a savepoint
  (SQLite, PostgreSQL), while DuckDB, which has none, says how many stay in the transaction.
  A connection that is not open is connected first.
- The result tab counts its pending changes, is kept like a pinned one, and asks before its
  cross, another page, the window's close or a quit drop them; a disconnect does not ask, the
  changes staying pending. Tested with the three real engines (`tests/edit.rs`, PostgreSQL on a
  scratch cluster).

**Left.** The values go as literals, not bound parameters (the drivers' run takes none; literals
are what the preview shows; DataGrip sends prepared statements). A value over several lines, or
with a tab, is not edited in place. No text editor for a long value, no date picker, no paste of
several cells. DuckDB's `*` with `EXCLUDE` or `REPLACE`, a qualified `*` of an alias, a view, a
`WITH` and a subquery stay read-only. A join is read-only even where each side's key is there
(DataGrip edits it since 2025.2). After a submit a computed column of the row keeps its old value
until the statement is run again. An added row sorts with the others on a later sort. Undo is the
revert; there is no undo stack. A page asked for while changes are pending drops them after the
question; they are not kept across pages. A DuckDB failure inside an open manual transaction
keeps the statements before it (said, not taken back). Escape in the cell editor drops the edit
without a question.

### Step 8: completion and the first inspections

**Built** (2026-12-06; `complete`, `inspect`; `workspace/sql_complete.rs`).

- **Completion** stands on `script`'s lexer and splitter, not on the grammar, and is tolerant of
  half-typed text (a test completes at every char of a broken script in all three dialects).
  What the caret is in: a statement's start, a table's place (after `FROM`, `JOIN`, `INTO`,
  `UPDATE`, `TABLE`, `REFERENCES`, a `FROM` list's comma, `CREATE INDEX ... ON`), an
  expression's (the select list, `WHERE`, `ON`, `SET`, `ORDER BY`, `GROUP BY`, `HAVING`,
  `RETURNING`, a function's brackets), an insert's column list, after `q.` or `s.t.`, after a
  table or an expression; nothing in a string, a comment, a number or a new name.
- **The scope**: `FROM`, `JOIN`, `UPDATE`, `INTO`, `DELETE ... USING` with aliases, CTEs with
  their columns, subqueries in `FROM` with theirs, table functions by name; the caret's query
  level first, an outer one after, set operators splitting a level.
- **Items** from the catalog only: the CTEs, the current schemas' tables and views, the other
  schemas' names, then their tables qualified; columns with their type at the right; the
  aliases; the current schemas' routines; the dialect's keywords and common functions; after
  `JOIN`, a table a foreign key ties to one in scope with its `ON` condition, after `ON` the
  condition itself. PostgreSQL's names fold to lower case unquoted; names are quoted only where
  they need it; keywords follow the case typed. The order is the Goto matcher's score.
- **In the app**: Fleet's completion popup with `.` as its trigger, Ctrl+Space included; the
  auto popup only after a name's char or a dot. The catalog is the store's for the file's
  connection (the cache's before a connect); with none, keywords only; nothing connects.
- **Inspections** (`inspect`), as problems under their own source, 500 ms after an edit rests
  and whenever a catalog changes: an unknown table (every schema it could be in read; not a
  system name, a CTE, or made, renamed or attached in the script); an unknown column of `t.c`
  where all of `t`'s columns are known; an ambiguous unqualified column (two or more known tables
  of its level have it, no `USING` or `NATURAL`, no output alias of that name); an `UPDATE` or
  `DELETE` without `WHERE` as a weak warning, also with no connection. Only queries and changes
  are inspected.

**Left.** No column completion with nothing in scope (DataGrip offers every table's and adds the
`FROM`). `*` over a table function leaves a CTE's columns unknown. A lateral column alias is not
offered. No completion of types, of `INSERT`'s `VALUES` by the column list, of a routine's
arguments, of the dialect's `PRAGMA` names or settings. The keyword lists and the common
functions are WEEP's own picks, not a dialect's full set. DuckDB's unqualified lookup is taken as
wider than it is (every loaded schema), so an unknown table there can go unsaid. An unknown
unqualified column is not inspected. The other 40 or so of the 44 inspections a syntax tree and
the schema can carry are not built (of DataGrip's 68: 30 need only a tree, 14 the tree and the
schema, 13 a type system, 6 are MongoDB's, 5 could come from an open lint tool), nor quick fixes
for these.

### SQL as a language (for the console)

**Built** (2026-12-06). A row in `weep-lang` (`sql`: `.sql` and `.ddl`, `--` and `/* */`, no
server or tool; `csv` and `tsv` rows with no grammar, so those files are known by language and
still open as plain text) and the eighth grammar in `weep-syntax`, `tree-sitter-sequel` 0.3.13
(MIT; 45 MB of C, slow to build the first time): colours through the keys the other grammars
use, folds (a block comment, a statement over several rows, a bracketed list, a dollar-quoted
body), brackets, expand and shrink, `complete-statement`, and the outline of what a script
creates. The grammar is one dialect: of 45 valid statements pinned in a test, 23 parse with an
error (none of the 11 common ones, 4 of 12 of PostgreSQL's, all 9 of SQLite's, 10 of 13 of
DuckDB's). Hence decision 7; the outline parses each statement again alone where the top level
has an error, or takes the name from the words after `CREATE`.

**Left.** No file icon of its own for `.sql`, `.csv` or `.tsv`. Colours inside the statements
the grammar does not know are only partly right. No SQL inside dollar quotes or other languages'
strings. An index without a name has no outline row. In 1 of 1,750 rounds a broken SQL text
parsed again from its old tree differed from a fresh parse (accepted in the test only when both
have errors).

### Across the steps

**Left.**
- The visibility rule's edges, as built ("What makes the tools show"): `.ddl` files and the
  per-user connections file alone do not make the tools show, nor a database git ignores below
  the root.
- Everything under "The closing pass", "Left".
- The probe's points on the console not taken yet: parameters (`?`, `:name`; DataGrip pastes
  them as text, WEEP could bind them), history (DataGrip: one SQL file per data source), the
  query plan (`EXPLAIN QUERY PLAN`, `EXPLAIN (FORMAT JSON)`).

## The closing pass (2026-12-06)

Seven lanes on one day, each on its own build under `xprobe.py`: PostgreSQL on screen (a
scratch 17.12 with trust auth, four schemas, 2,300 rows, a table of 37 types), DuckDB on screen
(files, memory, a `duckdb:` URL, CSV and Parquet), the password prompt and the keyring
(scram-sha-256 and a scratch Secret Service: a private `dbus-daemon` with `gnome-keyring-daemon`
on it, given to WEEP through `XPROBE_BUS`), the tui skin on SQLite, the quiet test (above), the
completion lanes, and this document. What each fixed is in the code's history; what changed in
behaviour is here.

**Fixed, PostgreSQL.**
- `COPY ... FROM STDIN` and `TO STDOUT` are refused before they are sent (`script::client_copy`,
  tested; the session does not speak the copy protocol). They used to leave the statement
  running and the connection of no use.
- A connection the server ends is found lost by the request that meets it: the worker ends with
  the server's words and the next run connects again. Before, every later statement failed with
  "connection closed", the tool showed the connection open, and the first statement took 5 s.
- After `JOIN` the tables a foreign key ties are offered from every loaded schema, written with
  their schema where it is not a current one; a key naming no schema means its own table's.
- A file is inspected again when it is given a connection, not only at its next edit.

**Fixed, DuckDB.**
- A row that is a URL and names no `driver` takes the driver of the URL's scheme (it was taken
  as SQLite and refused); a written driver is never overruled.
- Every session on one DuckDB file shares one database, opened once a process. A second open
  was a second database on the file, blind to the first and writing beside it (two connections
  naming one file, Test Connection beside an open one). A read-only open beside a writable one
  is refused with words. An `ATTACH` on one such connection is therefore seen by the other.
- A relative path a statement reads (`read_csv`, `read_parquet`, `FROM 'file'`) is looked for
  in the connection file's folder (`file_search_path`), as the connection's own `file` is; it
  was the folder WEEP was started from.
- The catalog is read again after `ATTACH`, `DETACH` and `USE` (`script::reshapes`), and those
  three give no result tab. A `BIT` reads as its digits. An index's columns are read from
  DuckDB's printed list (quoted names unquoted, an expression kept whole). A read-only database
  in memory also opens with `autoinstall_known_extensions` off.
- After a submit the page's count follows the rows added and deleted ("1-4 of 3" before). A
  refused value's words go with its editor on Escape. A half-typed `sales.` is no longer an
  unknown table.

**Fixed, passwords.**
- The keyring's entry is kept with the account it is for (`user@host:port`, the tunnel's host
  after it; `secrets::keyring_account`, tested) and counts for that account alone. Its name is
  the connection's key alone, so another workspace's file giving the key to another host was
  sent the stored password without a prompt.
- The store writes the per-user file alone (`Connections::save_local`). A connect used to
  rewrite the shared file in WEEP's own layout.
- An entry is deleted when its connection is gone from its file or its `savePassword` is no
  longer `forever` (`secrets::forgets`, tested); before, only a refusal deleted one. This is
  the way to have a password forgotten: there is no action for it.
- A refused stored password is deleted before the keyring is asked again (the two raced, and
  the prompt that followed had no check box).
- A `password` key beside `host`, or in the per-user file, is reported like one in a URL and
  never written back. A URL's parse error quotes nothing of the URL. The prompt names a user
  that came from the URL.
- Dialogs with a field, every one: the keys stay in the field after a click beside it (a click
  on the check box sent Enter's empty password), and the focus goes back to the workspace when
  such a dialog closes over no editor (the keyboard was dead until a click).

**Fixed, the tui skin.** The forms are now in `docs/tui-skin.md`, "Databases": the footer's
words on whole cells and in two rows when narrow, `[ Submit ]` as the skin's button, the areas
under the grid behind a rule row, the cell editor's text in its column, the header rule ending
on the last column's line, the result tabs filled and parted by painted lines, and every tui
dialog's buttons in the Fleet skin's order.

**Left.**
- PostgreSQL: a table made from outside WEEP is unknown to the inspections and read-only in the
  grid until Refresh; a table of a schema that is only named is read-only until the schema is
  loaded (WEEP could load it itself); `COPY` through the client is refused, not built
  (`tokio-postgres` has `copy_in` and `copy_out`), and the log cuts the refusal's words; a
  float's infinity reads `inf`; after a submit an added row's computed column shows NULL; a
  pending value in a domain or `oid` column is left-aligned until submitted.
- DuckDB: a relative path in `ATTACH` and `COPY ... TO` is still the folder WEEP was started
  from; one attached database that cannot be read fails the whole catalog read until `DETACH`;
  a `TIMETZ` loses its offset; `COPY ... TO` and `CREATE TABLE AS` come back as a count's row
  logged "1 row fetched"; the unqualified lookup stays wider than DuckDB's (the current schema
  is known only as of the last catalog read, so the narrow rule would speak falsely after a
  `USE`); DuckDB loads extensions installed under the user's `~/.duckdb`.
- The grid and the output: "Export to CSV..." chosen in the Actions list does nothing (the
  grid loses the focus to it; the footer's button works); the console's own total does not
  follow a submit, so a later page shows the old one (read in the code); under a failed submit
  the words and the preview leave the grid a row; the transaction strip shows the active SQL
  file's connection beside another connection's result tab; a log entry's time is the
  statement's end, and "connected", "rolled back" and "committed" name no connection; the
  connection chooser's count includes its "Open Connections File" row; the connection row's
  tooltip says "Connect" once connected, until the pointer moves; a disconnected connection
  with a cached catalog looks like a connected one.
- Passwords: gpui labels every keyring entry `zed-github-account`; the prompt after a refusal
  ticks the check box again; a failing keyring write or delete is silent; two workspaces giving
  one key to two servers overwrite each other's entry (safe, asked at each switch); a password
  the user wrote into the shared file stays there, only reported; a file that does not parse
  shows serde's message, which can quote a value (read in the code); nothing in memory is
  zeroized.
- The tui skin: the three faults at the end of its section in `docs/tui-skin.md`.
- `switchSchema` and `autoSync` are read and written and used by nothing.

## What was seen

What has been looked at in the running app as of 2026-12-06, all under
`tools/fleet-probe/xprobe.py` on Linux (Xvfb, scratch config), PostgreSQL on scratch 17.12
clusters. "Tests" means the library or a plain function is tested and the surface was not looked
at. "Fleet" and "tui" name the skin; the tui skin was looked at on SQLite alone. A file database
takes no password, so the password rows are PostgreSQL's alone.

| Surface | SQLite | DuckDB | PostgreSQL | Notes |
|---|---|---|---|---|
| Connect from the connections file, nothing connecting unasked | Seen, both skins | Seen, Fleet: a relative file, a `duckdb:` URL, memory | Seen, Fleet | |
| Database tool: tree, states, menu, empty state | Seen, both skins | Seen, Fleet: schemas, keys, indexes, checks, views, macros, a sequence, an attached DuckDB file | Seen, Fleet: a schema loaded on its expand, columns, keys, foreign keys, indexes, checks, the routine and sequence groups | No sequence or view row was opened on PostgreSQL |
| Refresh, and the catalog read again after a definition | Not seen | Seen: `CREATE`, `ATTACH`, `DETACH`, `USE` | Seen: `CREATE TABLE`, Refresh after a table made from outside | |
| Loaded schemas kept across a restart | n/a | Not seen | Seen (from the per-user file) | |
| Double click on a table | Not seen | Seen | Seen | `xprobe.py`'s `click double` reaches it |
| Open Connections File and its skeleton | Seen, both skins | Not seen | n/a | |
| Test Connection | Not seen | Seen | Seen, through the prompt | |
| Copy Qualified Name, a changed row's notification | Tests; the toast seen in tui | Tests | Tests | |
| Password prompt: masked, refused and asked again, cancel, asked at each connect without a keyring | n/a | n/a | Seen, Fleet | No password found in either file, the cache, `layout.json`, `session.json` or the log |
| Keyring: found, the check box, written after the server took the password, found at the next connect and after a restart, a stale one deleted, deleted with `savePassword` changed and with the connection removed | n/a | n/a | Seen, Fleet, on a private bus with gnome-keyring | Not seen: a locked keyring, a failing write, `pgpass`, the prompt replaced by another dialog |
| `savePassword`: `untilRestart`, `never` | n/a | n/a | Seen | |
| Idle disconnect and the reconnect, with and without a keyring | Not seen | Not seen | Seen (`autoDisconnectSeconds: 15`) | The keep-alive was not seen |
| A password in a URL, in `properties`, as a key | n/a | n/a | Seen: named in red, never used, never written back | |
| Console: the connection chooser, run icons, the statement at the caret | Seen, both skins | Seen | Seen | |
| Console: an error with its place, notices, the log | Seen, both skins | Seen | Seen: the code and place, a `DO` block's notice and warning | |
| Console: cancel | Not seen | Seen | Seen (`pg_sleep`) | The running mark was not caught in tui |
| Console: a connection the server ended | n/a | n/a | Seen: found lost, the next run connects | |
| Result tabs: the next result in another tab | Seen, both skins | Seen | Seen | |
| Manual transactions: the state, a failed statement, Commit, Roll back | Seen, both skins (the words) | Seen: a failed submit, roll back, commit | Seen: the savepoint a statement, Commit seen from psql only after it | |
| Quit, window close or disconnect with a transaction open | Not seen | Not seen | Seen: each asks | |
| Log: copy, click on an error entry | Not seen | Not seen | Not seen | |
| Kept results: next and last page, the count on a click | Not seen past page 1 | Seen | Seen, through the held cursor (2,300 rows) | |
| Grid: cells, selection, sort, copy | Seen, both skins | Seen: lists, structs, maps, decimals, timestamps, blobs, NULL, unions | Seen: 37 types | |
| Export to CSV | Not seen | Seen (the footer's button) | Seen | Not from the Actions list, which does not reach it |
| CSV file as a table | n/a | n/a | n/a | Seen, both skins, 100,000 rows and 40 columns included |
| Grid editing: a cell, a refused value, delete, add, the marks, the preview, submit | Seen, both skins | Seen: which statements are editable, a submit failed by a foreign key and rolled back whole, in memory too | Seen: a submit refused by the server (23502), one with the row returned, 36 types typed and submitted, a submit with the cursor open | |
| Read-only results and their words | Seen | Seen: no key, a view, a subquery, a join, `* EXCLUDE`, `UNION ALL`, `WITH` | Seen: a join, a computed column, a keyless table, a schema not loaded | |
| Grid editing in manual mode | Not seen | Seen | Seen | |
| The questions: a tab's close, the window's, another page with changes pending | The tab's, both skins | Not seen | Seen, all three | Not seen anywhere: a submit on a closed connection, a quit with changes pending |
| Double click on a cell | Not seen | Not seen | Not seen | Built |
| Completion: select list, `JOIN` with its foreign-key rows, `c.`, a schema's tables | Seen, both skins | Seen | Seen | |
| Inspections | Seen, both skins | Seen, the four | Seen, the four | |
| The tools' visibility, a workspace per trigger | Seen | Seen | n/a | "What makes the tools show" |
| SQL highlighting, folds, outline | Not seen | Not seen | Not seen | Tested in `weep-syntax` |
| Light theme | Not seen | Not seen | Not seen | |
| A second window on one workspace | Not seen | Not seen | Not seen | |
| macOS, Windows (and their keyrings) | Not seen | Not seen | Not seen | |

## Out, and why

- **Any database reached only through JDBC**, and everything JDBC: driver management, the
  driver property table, generic JDBC introspection, the non-SQL stores behind JDBC facades. WEEP
  has no JVM; each database is a Rust driver of its own. ODBC is the open stand-in if generic
  reach is ever wanted.
- **Exact errors and full resolution in every dialect** (DataGrip's 35). That is a parser and a
  resolver per dialect; the database itself says what is wrong when a statement runs (decision
  7).
- **The 13 inspections that need a type system** or flow analysis, the procedural and
  type-level ones. Nothing WEEP runs gives types.
- **Database debuggers** (DataGrip's one is Oracle's PL/SQL debugger): none of the three
  databases has one over an open protocol.
- **The SQL call hierarchy** (registered in DataGrip, off by default).
- **JetBrains' services and formats**: data source templates in the JetBrains Account,
  compatibility with DataGrip's Groovy extractor scripts, the AI and MCP tools.
- **The geo viewer, cloud explorers and the big-data tools** (DataGrip's own; the roadmap's
  table of IDEs lists cloud explorers and big-data tools as out).
- **DataGrip's tree of modal dialogs** (rule 5): connections are a JSON file, not the Data
  Sources dialog; WEEP keeps no console of its own and opens none.

## Not taken yet

From the probe's tiers (`00-synthesis.md`), neither built nor out:

- Tier 1: native export and restore (`pg_dump`, `pg_restore`, `sqlite3 .dump`), joins across
  data sources through DuckDB attaching the others, running a tool inside a container.
- Tier 2, "later": modify-table forms and an `ALTER` generator, schema compare, diagrams,
  charts, import from a file, scripted extractors.
- MySQL, the fourth database.

## Checked against other clients

2026-12-06: a web search of DataGrip's help for 2026.3, Microsoft's PostgreSQL extension for VS
Code, SQLTools' settings and VS Code's API reference; 22 claims held, 3 did not. The order of the
steps stands, and the tools need no category of their own: DataGrip and VS Code both keep such
tools away by showing them on a condition (Database Output opens on the first run; a view's
`when` clause), which is rule 4. What the check added, and where it went:

- What makes the tools show was not written down. Written down: "What makes the tools show".
- Step 5: the log and the result tabs are one tool, opened by the first run; the result tab is
  used again by the next run and can be pinned (DataGrip's default; a tab per query is a setting
  there). Built (Query Output). The query plan as a third kind of tab: left.
- Step 5: a result in the panel, as in DataGrip and Microsoft's extension; SQLTools puts it in
  an editor tab beside the file. Built in the panel; an editor tab is left as a later action.
- Step 6: export from the grid, CSV at least. Built (`weep/grid/export-csv`).
- Step 7: show the statements pending changes become before the submit (DataGrip's DML
  preview). Built (`weep/grid/preview`).
- Step 7: what Submit means, to be decided first. Decided 2026-12-06 (decision 8).
- Step 1: SQLTools keeps its connections as JSON too, but ships a form that writes it. Within
  rule 5 that is completion and checking inside the connections file, or a prompt that writes a
  row. Left (step 1); the Database tool shows the files' problems.
- Join results became editable in DataGrip only in 2025.2, and a union, a self-join and a
  computed column still are not: step 7's "only where the row's key is known" is the order
  DataGrip took.

## Not found out

- What users call clutter in DataGrip and DBeaver and like in TablePlus or Beekeeper Studio
  (forum threads were read; no claim from them was checked).
- How Zed, DBeaver, DbGate, Harlequin and lazysql do any of this.
- How a client other than DataGrip picks the statement at the caret.
- Which transaction mode the simpler clients default to.
- The probe's own gaps (`00-synthesis.md`, "Still open"; `live.md`, "Not determined"): native
  export, multi-column sort by click, editing nested DuckDB values, DuckDB's explain, plan
  diagrams, an export or import actually run, PostgreSQL's isolation levels.

## Seen on the way, not the pack's

Left for their owners, untouched:

- A JavaScript text whose reparse after random edits differs from a fresh parse
  (`weep-syntax`).
- Ctrl+Space in a `Cargo.toml` going past the crates lane was already mended in `8dd3b2f`;
  since 2026-12-06 typing and the `completion` action ask the lanes through one decision
  (`completion_lane` in `workspace/smart.rs`, tested).
- A file created from outside WEEP shows in neither the file tree nor Goto's file index (seen
  by two passes on 2026-12-06).
- A toast clips a long path at its right edge; "Nothing found" in the Actions popup is cut at
  the bottom; the start page's and the empty pane's tiles are clipped, not centred again, in a
  narrow pane; the completion popup is clipped by a short editor pane; a tooltip stays painted
  under a dialog; a one-line SQL statement gets a fold chevron; in the tui skin the empty right
  panel's title has the frame's line through it.
