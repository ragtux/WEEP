# WEEP

Native Rust/GPUI code editor in the shape of JetBrains Fleet, growing the tools of the other
JetBrains IDEs onto that base, language by language (`docs/roadmap.md`: phase 1 is the Fleet
base, phase 2 the IDEs' tools).

## Ground rules

- Fleet is the reference. Sizes and colours come from measurements and from Fleet's own
  theme files, never from memory; `docs/fleet-probe.md` records each value's source and
  which are still estimates. When WEEP and Fleet disagree, measure again and fix the constant
  in `crates/weep/src/theme.rs` (`metrics`).
- Fleet's file formats are WEEP's: themes (`weep-theme`) and keymaps (`weep-keymap`) use Fleet's
  keys and action ids verbatim, so Fleet files load unchanged. Add a key only with the string
  Fleet uses. A setting Fleet has no key for is WEEP's own and lives under `weep.`, an action
  Fleet has no id for under `weep/`; no Fleet key or id uses either. `docs/rust-tools.md` lists
  them (M9, the Rust tools Fleet lacks).
- Phase 2 (what an IDE has and Fleet lacks) follows the roadmap's "Rules of admission": Fleet's
  form, id or key wherever Fleet has one; a tool every IDE has is built once with no language's
  name in it; only on LSP, DAP and the language's own tools; nothing of a language shows or
  runs until a file of it is in the workspace, and WEEP downloads nothing
  unasked (a missing server may be installed into WEEP's own folder on the user's click); no project model,
  wizard or modal dialog tree; a probe of an IDE gives behaviour, never its sizes, colours,
  words or pictures; each new constant is an estimate listed in `docs/fleet-probe.md`.
- Skins: `fleet` (the default, measured against Fleet) and `tui` (`crates/weep/src/skin.rs`:
  a terminal's look on a grid of character cells). Tui-only drawing goes behind
  `Skin::current(cx) == Skin::Tui`, leaving the Fleet branch untouched.
- Clean room on the binary: nothing from the Fleet distribution except what is openly
  licensed (the OFL fonts). Icons are JetBrains' Apache-licensed expui set or WEEP's own
  drawings; the logo is Noto Emoji's U+1F972, Apache-licensed
  (`crates/weep/assets/icons/*/LICENSE.txt`).
- One text model (`weep-text`) and one highlighter (`weep-syntax`), both free of gpui and tested
  on their own.

## Layout

```
crates/weep          GPUI app (bin): main, workspace (panels, splits, tabs, status bar, prompts, autosave; workspace/workbench holds the M3 tools: Goto, Search, menus, dialogs, notifications, recent workspaces; workspace/closing asks about unsaved changes before tabs or a window close and, once for all windows, before quitting: what keeps from writing meanwhile, one file open in several windows, the runs stopped on quit, all decided by tested plain functions), toolbar (with the Windows caption), file_tree (multi-select, drag and drop, hidden files, the right-click menu), document (one per file, shared by its views: buffer, syntax tree, folds, problems, indent, save), editor (carets, folds and a display map on a document, with the code vision rows laid between lines at their own height; the element paints it, with the run icons, the error underlines, the status badge and the problems widget), find (the find/replace bar; a terminal hosts it detached, without replace), goto (the Goto panel with its preview), search_tool (find/replace in files), git_tool (the Git tool: commit field, changed files with staging, filter, Push, unsynced commits; the History tool with its chips), diff_view (the Changed Files tab: cards per changed file with git's hunks side by side, staging of the file or of one change, Revert; `diff/two-files` and `diff/with-clipboard` reuse it), settings_schema + settings_view (Fleet's Settings pages as data and as a tab), terminal (the Terminal tool: a view per shell painting weep-terminal's grid, keys and the text input to the PTY, its find bar; workspace/terminals holds its tabs, profiles, menu and actions), run_tool (the run tool: a tab per started configuration, its command line, output and rerun button) + run_popup (the Run & Debug popup; workspace/runs holds the actions, run.json editing and the recents), menu (context and main menus, the branch tag's), dialog (Fleet's confirm dialog and buttons), empty_state (Fleet's empty tool: icon, title, text, button), notifications (toasts and the Notifications popup), input (a single-line field), popup (prompts under the toolbar), theme (Metrics = sizes x zoom), settings (globals, live reload, zoom), layout (panels, recent files, recent workspaces), tooltip, scrollbar, drag_ghost (drag ghosts, on cells in the tui skin), keymap (the action table: bindings, `goto/action`, menus), assets. M9 (`docs/rust-tools.md`): rust_tools (what the seven Rust tools share), annotations (what other code hands the editor: span labels, gutter marks, coverage lines), `editor/annotate.rs` (their drawing and the problems at line ends) and `editor/expansion.rs` (the macro expansion popup)
crates/weep-text     Buffer (ropey) with an edit log and the document's Indent, Cursor + TextEditor (one or more selections, undo grouping, every edit command, auto-pairs and the indenter), analysis (identifier occurrences, bracket match, indent guides), search (the find bar's queries, on regex), indent (detection)
crates/weep-syntax   tree-sitter grammars (rust, json, toml, markdown) -> Fleet textAttributes keys; structure (SyntaxTree: expand/shrink, folds, bracket pairs, errors and problems with messages); symbols (the file outline for goto/symbol)
crates/weep-theme    Fleet theme JSON: palette resolution, typed Color, cascading attribute lookup
crates/weep-keymap   Fleet keymap JSON: per-platform chord resolution, gpui keystroke spelling
crates/weep-settings Fleet settings.json: WEEP's file over Fleet's, typed accessors with Fleet's defaults, a change watcher; editorconfig (.editorconfig lookup); workbench (the M3 keys)
crates/weep-search   Workspace search without gpui: fuzzy (the Goto matcher), files (the file index, walked with `ignore`), grep (find/replace in files with Fleet's query fields)
crates/weep-terminal A shell on a PTY through `alacritty_terminal` (no gpui): profiles (Fleet's `terminal.profiles` rows and the machine's shells), key encoding (xterm sequences; printable keys stay with the text input), the 256-colour table, search (the find bar's matches over the screen and scrollback through Alacritty's regex search, followed as output arrives), and Terminal (spawn, write, paste, resize, scroll, selection, search, a Snapshot of cells with resolved colours and the matches in view); tested with a real shell
crates/weep-run      Fleet's `.fleet/run.json` as data (RunFile, RunConfig with Fleet's field names, the `"type"` line of each row for the gutter), the Command a row resolves to (`command` and `cargo` rows, environment files, a typed shell line), cargo (the executable a cargo row builds, for the debugger) and Run (a child process whose lines and exit arrive through a channel); tested with real processes; testing (M9: the command a test configuration starts so libtest answers in JSON on a stable toolchain, through a runner helper, with text as the fallback and nextest; the event parser, the test tree kept across reruns, rerun failed, assert comparisons and panic locations). Its app side is `test_tool.rs` and `workspace/tests.rs`
crates/weep-lsp      A language server on its pipes (no gpui), Fleet's Smart Mode (M7): transport (JSON-RPC framing on two threads), client (the handshake, typed requests answered through `poll`, the server's own requests, progress, shutdown), position (UTF-8/16/32 columns against char offsets), edits (text and workspace edits as char-range changes), snippet (an LSP snippet as plain text), semantic (tokens decoded and mapped onto Fleet's textAttributes keys), lens (code lenses as Fleet's code vision rows: runnables left to the gutter, the locations a click lists), inlay (inlay hints as labels at char offsets, each with the side of the text it belongs to), runnables (rust-analyzer's `experimental/runnables` as data, for the run icons), servers (rust-analyzer on PATH or through rustup), markup (Markdown as plain lines); tested against the real rust-analyzer. The app side is `editor/inlay.rs` (the inlay hints in the display map and lines, and every mapping past them), `workspace/smart/inlay.rs` (asking for them), `editor/rename.rs` (the inline rename's field over the name, in the element's frame) with `editor/name_edit.rs` (its typing, as a tested value) and `workspace/smart/rename.rs` (when it opens, ends and is done), `workspace/smart.rs` (the servers, document sync, diagnostics, tokens, code lenses, every M7 action, the navigation history, the inline usages) and `editor/smart.rs` (the completion, parameter info and documentation popups); `run_icons.rs` (a source file's run icons: their rows through edits, the in-memory RunConfig each starts; tested plain functions) with `workspace/smart/runnables.rs` (the requests, the last one started); `usages.rs` is the inline usages panel (laid between lines through the editor's interline blocks); `list_popup` is the Goto-framed list multiple declarations use. M9 added related (a diagnostic's related spans, origin and role), flycheck (run, cancel, clear, the check's status), expand (macro expansion), hierarchy (call hierarchy, recursion), impls (the gutter marks' targets) and editing (rust-analyzer's small extension requests); their app side is `workspace/smart/{flycheck,marks,hierarchy}.rs` and `hierarchy_tool.rs`
crates/weep-dap      A debug adapter on its pipes (no gpui), Fleet's debugger (M8): transport (Content-Length framing on worker threads), protocol (the JSON both ways, 0-based lines), client (the handshake with line, function and exception breakpoints and configurationDone, queued requests, drop-frame, runInTerminal answered by the app, stop/kill, events through `poll`), adapters (lldb-dap on PATH or through xcrun, Rust's pretty printers); tested against the real lldb-dap. The app side is `breakpoints.rs` (one store keyed by path plus the exception breakpoints, edits followed through move-line and undo, kept in layout.json), `debugger.rs` (Debugger and DebugSession), `workspace/debug.rs` (sessions from run.json, the debug actions), `debug_tool.rs`, `breakpoints_tool.rs` (with the selected breakpoint's properties), `debug_console.rs` (the three tools), `debug_panel.rs` (the floating panel, hosting quick evaluate from `editor/debug.rs` and `attach_popup.rs`). M9 added memory (read and write), disassembly, data breakpoints, stacks (every thread's stack merged for Parallel Stacks), step_filter, remote and wait-for attach, and the panic breakpoint as an LLDB regex breakpoint; their app side is `memory_tool.rs`, `disassembly_tool.rs`, `stacks_tool.rs` and `workspace/debug_tools.rs`
crates/weep-cargo    Cargo for the M9 tools (no gpui): metadata (`cargo metadata --no-deps` as packages, targets, features, the cargo line a target runs), features (the check boxes' state and rules, cargo's flags, rust-analyzer's `cargo.features`), messages (cargo's JSON compiler messages, the suggested fixes as char-range changes checked against the text), coverage (the tools found, the `cargo llvm-cov` and bare llvm routes, lcov as per-line hits), job (a worker thread answered through `poll`); tested against real cargo. The app side is `cargo_tool.rs`, `coverage.rs` and `workspace/cargo.rs`
crates/weep-crates   `Cargo.toml` help (no gpui): toml (a line-tolerant reader for half-typed manifests), manifest (every dependency with the char ranges of its name and version), context (what the caret is in), index and registry (the crates.io sparse index, cargo's own cache read-only, a disk cache; nothing sent unless the caller passes `Network::On`), versions (cargo's requirement matching, outdated checks, the bump edit), survey and complete (hints, findings, completion items), lockfile. The app side is `workspace/manifest.rs`
crates/weep-git      Git through the `git` binary (no gpui): branch and branches, per-file status with the index state, stage/unstage/commit, line status against HEAD, a file's diff and HEAD's text, history, blame, fetch, push, pull, revert and ahead/behind (Repo, Status, StatusEntry, Hunk, Commit, BlameLine, Branch); one hunk staged, unstaged or reverted through `git apply` of a patch built from git's `-U0` diffs against the index (FilePatch, IndexDiff, Change, Staging); a Myers line diff and git's hunks as side-by-side rows (LineOp), dates as Fleet prints them; the parsers are tested without git
crates/ztracing      WEEP's MIT no-op for Zed's GPL-3.0 `ztracing`, put in through `[patch]` in `Cargo.toml` (gpui -> sum_tree needs only `#[instrument]`); write it from the Apache-licensed callers, never from Zed's source
docs/                fleet-probe.md (measurements and provenance), roadmap.md (the goal, both phases, milestones, the rules of admission), probe-plan.md (method and harnesses, for Fleet and for the IDEs), tui-skin.md (the tui skin: rules and every element's form), rust-tools.md (M9: the Rust tools taken from a probe of RustRover, each lane's status, the ids of WEEP's own)
tools/fleet-probe    scripts: inventory Fleet's actions/settings/theme keys, coverage vs WEEP, extract themes, measure screenshots
tools/icons          make_icons.py (weep.ico, weep.icns and weep.png from the logo in assets/icons/noto, through rsvg-convert)
tools/linux          package.sh (release build, checks, dist/ tar.gz with the .desktop entry)
tools/macos          package.sh (release build of both arches, WEEP.app, dist/ zip)
tools/windows        package.ps1 (release build, checks, dist/ zip)
.github/workflows    release.yml (a v* tag builds all three and attaches them to the release)
```

## Commands

On NixOS run the gpui commands inside `nix-shell` (`shell.nix` supplies X11, Wayland and Vulkan).
On Windows the MSVC Build Tools suffice; when the repo sits on a network share, set
`CARGO_TARGET_DIR` to a local disk (the probe driver reads `WEEP_EXE` for the binary).
On macOS Xcode (or its command line tools) suffices. The development checkout sits on an SMB
share (`/Volumes/raga`) that a Linux machine also builds in, and macOS smbfs has no fcntl
locks, which incremental compilation needs. So `build.build-dir` in the Mac's own
`~/.cargo/config.toml` keeps intermediate artifacts on the local disk, and final binaries
still land in `target/`. Never put a Mac path in a file on the share: Linux reads it too.
gpui is a git dependency pinned to a Zed release commit (see `Cargo.toml`); bump it one release
at a time and run on a real GPU before committing.
After a bump, check that the `ztracing` patch is still used and no GPL crate has come in (see `Cargo.toml`).

```
cargo test --workspace --exclude weep      # library tests (fast)
cargo check -p weep                        # the app (pulls gpui, slow the first time)
cargo run --release -p weep -- <path>      # open a folder or a file
cargo run --release -p weep -- --theme dark_purple --zoom 1.5 <path>
cargo fmt --all && cargo clippy --workspace --all-targets
```

Settings come from `~/.config/weep/settings.json` (`%APPDATA%\weep` on Windows) over Fleet's own
file; `WEEP_CONFIG_DIR` relocates WEEP's folder (the probes use a scratch one). The probe driver
`tools/fleet-probe/winprobe.py` sends real input to the foreground window: run it in the
foreground only, never as a background task.

## Conventions

- Positions in `weep-text` are char offsets; the editor element maps them to display bytes per line.
- Theme tokens in `crates/weep/src/theme.rs` are named after the Fleet key they read, in the field's
  comment.
- Fleet action ids map to gpui actions in `crates/weep/src/keymap.rs`; an action WEEP lacks is simply
  not bound, never renamed.
