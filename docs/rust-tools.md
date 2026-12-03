# Rust tools: what WEEP takes from RustRover

Started 2026-12-01. This is the record of milestone M9 (`docs/roadmap.md`): the Rust features
WEEP builds after a probe of JetBrains RustRover 2026.3.1.1. It holds the plan, the decisions,
who owns which files while the work is in flight, and each lane's status. Keep it current: a
lane that finishes or drops something says so in its own section below.

## Sources

- **The RustRover probe**, outside this repo at `../rust-rover-probe/` (start with
  `reports/00-synthesis.md`). A static pass over the install's descriptors and a live pass on a
  scratch profile. It records behaviour: labels, defaults, command lines, what is drawn where.
  No class file was read. `../rust-rover-probe/help/` and the screenshots under `live/` are
  JetBrains' copyrighted material: read them, never copy text or images from them into this repo.
- **openidea** (`github.com/l0ng-ai/openidea`, Apache-2.0): an IDEA-shaped editor on the same
  architecture as WEEP (rust-analyzer over LSP, a DAP debugger). It shows what is reachable
  without RustRover's private engine. Its Rust crates may be read. Write WEEP's own code; if a
  piece is taken from it anyway, name the file and commit in a comment and in this document.
- **rust-analyzer, lldb-dap, cargo and libtest themselves.** Every request or flag named in the
  probe reports' WEEP columns came from general knowledge. Check it against the versions
  installed here before building on it, and test against the real tool as the other crates do.

## The one fact that sorts everything

RustRover has its own Rust analysis engine and its own LLDB front end; it uses neither LSP nor
DAP. WEEP uses rust-analyzer and lldb-dap. So nothing is ported: each feature is rebuilt on the
data WEEP's servers and cargo already give. What needs RustRover's engine (borrow errors while
typing, Change Signature, full expression evaluation) is out of scope.

## Decisions

1. **Ids Fleet lacks.** Check `tools/fleet-probe/out/actions.txt` and `settings.txt` first and
   use Fleet's id where one exists (`run/test/show-comparison-failure`, `select-toolchain`,
   `rust-analyzer.check.command`, `rust-analyzer.cargo.features` do). Otherwise an action id is
   WEEP's own under `weep/` and a settings key under `weep.`, neither of which Fleet uses. This
   extends the ground rule that so far covered `weep.skin` only. Every such id is listed in
   "Ids of WEEP's own" below.
2. **Sizes and colours.** Fleet has none of these surfaces, so nothing can be measured against
   it. Build them from the pieces WEEP already measured (tree rows, list items, the tool frame,
   the Goto frame, interline blocks, `empty_state`) and from existing theme keys. A new constant
   is an estimate and is listed as one in `docs/fleet-probe.md`. Do not take RustRover's sizes.
3. **Both skins.** A new surface draws in the `tui` skin as well (`docs/tui-skin.md`).
4. **The network.** WEEP sends nothing by itself. Looking up crates on crates.io is off unless
   `weep.cargo.registryLookups` is true.
5. **No new process by default.** Tests, coverage and the Cargo tool run cargo only when the
   user asks. The on-save check stays rust-analyzer's own.

## Features and lanes

| # | Feature | Library (no gpui) | App side | Lane |
|---|---|---|---|---|
| 1 | Diagnostic messages at line ends; labels on related spans | `weep-lsp` (related information as data) | editor element, `document.rs` | lsp, then editor |
| 2 | Test runner: tree, states, rerun failed, assert diff | `weep-run::testing` | `test_tool.rs` | tests |
| 3 | Linter status and control (check or clippy, run, cancel) | `weep-lsp::flycheck` | status bar / lightning menu | lsp |
| 4 | Macro expansion popup | `weep-lsp::expand` | `editor/smart.rs` popup | lsp, then editor |
| 5 | Gutter marks: implemented, implementing, recursion | `weep-lsp` | editor gutter | lsp, then editor |
| 6 | Call hierarchy | `weep-lsp::hierarchy` | `hierarchy_tool.rs` | lsp |
| 7 | Break on panic on every lldb-dap | `weep-dap` | none | dap |
| 8 | Debugger: memory, disassembly, data breakpoints, parallel stacks | `weep-dap` | `debug_tool.rs` and new views | dap |
| 9 | Cargo tool: packages, targets, features | `weep-cargo::metadata` | `cargo_tool.rs` | cargo |
| 10 | Coverage: gutter stripes, per-file table | `weep-cargo::coverage` | `coverage.rs`, editor gutter | cargo, then editor |
| 11 | `Cargo.toml`: crate and version completion, outdated hints | `weep-crates` | completion and inlay sources | crates |
| 12 | Build output: apply the compiler's suggested fix | `weep-cargo::messages` | `run_tool.rs` | cargo |

Out of scope: borrow and type errors while typing, Change Signature, Introduce Parameter, Move
with a dialog, full Rust expression evaluation, the profiler, RustRover's settings tree and
tool-window chrome, JetBrains' debugger formatters.

## How the work is split

Two phases, as M8 was built: libraries first, then the app over a skeleton of shared types.

**Phase 1 (parallel).** Each lane owns a crate or module and nobody else edits it:

| Lane | Owns |
|---|---|
| skeleton | `crates/weep/**`: the actions, ids, settings keys, empty tools and hook points for phase 2. No feature logic |
| tests | `crates/weep-run/src/testing.rs` and `testing/` |
| lsp | `crates/weep-lsp/**` |
| dap | `crates/weep-dap/**` |
| cargo | `crates/weep-cargo/**` (new) |
| crates | `crates/weep-crates/**` (new) |

The root `Cargo.toml` is shared: add your member and dependency lines with a narrow edit and
touch nothing else in it.

**Phase 2 (parallel, after the skeleton).** Each lane fills the app files the skeleton made for
it. `editor.rs`, the editor element and `document.rs` belong to the editor lane alone; a lane
that needs something drawn in the editor hands the editor lane data through the types the
skeleton declared.

## Rules for every lane

- Do not commit, stage or stash. Do not switch branches. Leave other lanes' files alone; if you
  need a change in one, write it under "Requests" in your section here.
- Other lanes build in the same tree. A compile error in a file that is not yours is probably
  work in flight: wait and retry before concluding anything.
- Logic lives in gpui-free code with tests, and tests run against the real tool
  (`cargo`, `rust-analyzer`, `lldb-dap`) where there is one, as the existing crates do.
- Running WEEP itself: inside `nix-shell`, with a scratch `WEEP_CONFIG_DIR` and scratch
  `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`. Never the real config.
- This machine: NixOS, no rustup; cargo, rustc 1.95.0 and rust-analyzer are on `PATH`; lldb-dap
  comes from `nix-shell -p lldb`; `llvm-cov` and `llvm-profdata` 21 are on `PATH` (the cargo lane
  found them; the probe had said otherwise); cargo-nextest and cargo-llvm-cov are not installed
  (`nix-shell -p cargo-nextest cargo-llvm-cov` brings them in without a system change).
- Before finishing: `cargo fmt --all`, `cargo clippy` on what you touched, your crate's tests,
  and your section below filled in (what is done, what is an estimate, what is left).

## Looking at WEEP on a virtual display

How a lane looks at its own surface without the user's desktop or real config (used for the
skeleton, 2026-12-01). WEEP draws on an Xvfb display through Mesa's software Vulkan
(lavapipe, `lvp_icd` under `/run/opengl-driver`); input goes in with `xdotool`, shots come
out with ImageMagick's `import`.

**Each lane uses its own display number and its own scratch folder, named after the lane.**
The session's scratchpad is shared by every lane: two lanes once both wrote `look/look.sh`
there and each ran the other's script. So the folder is `<scratchpad>/<lane>-lane/`
(`tests-lane/`, `lsp-lane/`, `dap-lane/`, `cargo-lane/`, `crates-lane/`, `editor-lane/`),
and nothing of yours goes outside it: scripts, shots, config folders, fixtures. Displays:
tests `:91`, lsp `:92`, dap `:93`, cargo `:94`, crates `:95`, editor `:97`. Never `:0`,
never an unset `DISPLAY`, and never without the four scratch variables below.

```sh
# Once per lane: a scratch folder (your session's scratchpad, not the repo), the X tools'
# directories, a debug build. Build in the repo's nix-shell; the tools come from nixpkgs.
L=<scratchpad>/<lane>-lane; N=<your display number>      # e.g. .../cargo-lane and 94
mkdir -p $L/shots $L/cfg $L/xc $L/xd $L/xcache
nix-shell -p xvfb xdotool imagemagick openbox --run \
  'for t in Xvfb xdotool import openbox; do dirname "$(command -v $t)"; done' \
  | sort -u | paste -sd: > $L/tools.path
nix-shell --run 'cargo build -p weep'        # in the repo; needs every crate to compile

# One look, as a script file run inside the repo's nix-shell (it supplies the libraries
# gpui dlopens): nix-shell --run "$L/look.sh"
export PATH="$(cat $L/tools.path):$PATH"
export WEEP_CONFIG_DIR=$L/cfg XDG_CONFIG_HOME=$L/xc XDG_DATA_HOME=$L/xd XDG_CACHE_HOME=$L/xcache
export DISPLAY=:$N XDG_SESSION_TYPE=x11; unset WAYLAND_DISPLAY
export VK_DRIVER_FILES=/run/opengl-driver/share/vulkan/icd.d/lvp_icd.x86_64.json
export VK_ICD_FILENAMES=$VK_DRIVER_FILES
Xvfb :$N -screen 0 1400x900x24 -nolisten tcp >$L/xvfb.log 2>&1 & XV=$!
sleep 1; openbox >$L/openbox.log 2>&1 & OB=$!; sleep 1
target/debug/weep --skin fleet --size 1300x820 <fixture dir> <fixture file> >$L/weep.log 2>&1 & W=$!
sleep 6                                              # the first frame under lavapipe
xdotool key ctrl+shift+k; sleep 0.8                  # Go to Action
xdotool type --delay 20 "Jump to Tests Tool"; sleep 0.8; xdotool key Return; sleep 1.2
import -window root $L/shots/tests.png               # then Read the png
kill $W; sleep 0.5; kill $OB $XV
```

- `--skin tui` for the other skin; look at both. `--theme light` for the light theme.
- Keys are Fleet's Linux chords from `assets/keymap/default.json` (`ctrl+shift+k` Go to
  Action, `ctrl+t` Go to Tool, `ctrl+p` Go to File). An action without a chord is reached by
  typing its title into Go to Action. The pointer: `xdotool mousemove X Y click 1` in
  screen pixels (the window is centred on the 1400x900 screen; read a shot for
  coordinates). Give a hover a second before the shot.
- A shot is 1400x900 device pixels at zoom 1.0, so sizes can be read off it directly.
- The fixture is a small cargo project of your own in your scratch folder. Opening it starts
  rust-analyzer on it (Smart Mode is on); it writes `target/` there. Kill WEEP when done
  and check `pgrep -af "$L"` leaves nothing behind.
- If another lane's file does not compile, build your binary from a copy: `git archive HEAD`
  into scratch, your files copied over it, `CARGO_TARGET_DIR` inside the copy.
- `libEGL warning: DRI3 error` in the log is expected. An all-black shot means the first
  frame was not out yet: wait longer.
- Tests too: `cargo test -p weep` with the four scratch variables exported.

## Ids of WEEP's own

Filled in by the skeleton lane and kept current. One row per id: the id, what it does, why
Fleet has none.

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

## Status

### Lane skeleton

Done 2026-12-01, in `crates/weep/**` and `crates/weep-settings`. No feature logic: every
tool opens as Fleet's empty tool, every action is answered by a stub in its lane's file.

**What is there**

- **Seven tools** in `Tool` (`workspace.rs`), each a view in a file of its own: Tests
  (`test_tool.rs`), Call Hierarchy (`hierarchy_tool.rs`), Cargo (`cargo_tool.rs`), Coverage
  (`coverage.rs`), Memory (`memory_tool.rs`), Disassembly (`disassembly_tool.rs`), Parallel
  Stacks (`stacks_tool.rs`). They are in the `+` chooser, in Go to Tool, and each has a
  jump-to-tool action. `rust_tools.rs` holds what they share: `ToolShell` (focus, the tui
  grid, the tui scroll bars; `root` is a view's root element in either skin, `empty` Fleet's
  empty tool in it), `ToolEvent` (the debugger tools' `DebugViewEvent`: open a file at a
  line, show a menu; the workspace already answers it) and `RustTools` (the set a workspace
  keeps, `Workspace::rust_tools`). A tool has one view; a second tab of it shows the same
  view, as the debugger tools do. There is no `new-tool` action for them.
- **22 actions** (`actions.rs`, the `rust` block) with their ids and titles in `keymap.rs`.
  None has a chord in the bundled keymap. See "Ids of WEEP's own".
- **Settings** (`weep-settings`): `weep_cargo_registry_lookups`,
  `weep_editor_show_inline_problems`, `weep_editor_show_gutter_marks`,
  `weep_coverage_show_in_gutter`, `weep_tests_runner` (`TestRunner`), and for Fleet's own
  keys `rust_analyzer_check_command` and `rust_analyzer_cargo_features` (`CargoFeatures`).
  Write a key with `crate::settings::set_value`. None is on a Settings page yet
  (`settings_schema.rs`): left for whoever wants the row.
- **The hand-off to the editor**, `annotations.rs` (gpui-free but for the store at its
  end, tested):
  - `SpanLabel` (a related span's label), `GutterMark` with `MarkKind` (`Implemented`,
    `Implementing`, `Recursive`), `LineMessage`: char offsets in a document at a buffer
    version. They live in the document: `Document::set_span_labels(version, ..)`,
    `set_gutter_marks(version, ..)`, `set_line_messages(version, ..)`, read back moved
    through later edits by `span_labels()`, `gutter_marks()`, `line_messages()`.
    `clear_server_state` forgets them. `version` is the buffer version the text was sent to
    the server at (`Synced::buffer_version` in `smart.rs`).
  - `FileCoverage` / `LineCoverage` / `Covered`: 0-based lines of a file on disk, in the
    app-wide `CoverageStore` (`CoverageStore::global(cx)`, `set`, `clear`, `file(path)`,
    `files()`, `generation()`), for files open or not.
  - `MacroExpansion`: handed to the view, `EditorView::show_macro_expansion`
    (`editor/expansion.rs`).
  - A click on a gutter mark comes back as `EditorEvent::GutterMark { mark, anchor }`,
    routed to `Workspace::gutter_mark_clicked` (`workspace/smart/marks.rs`).
- **Seven icons**, WEEP's own drawings in `assets/icons/weep` (`tests`, `hierarchy`,
  `cargo`, `coverage`, `memory`, `disassembly`, `stacks`), bundled in `assets.rs`.

**Decided here, because the plan did not**

- Which tools exist for the dap lane: Memory, Disassembly, Parallel Stacks, as three tools
  of their own. Data breakpoints get no tool: they belong in the Breakpoints tool
  (`breakpoints_tool.rs`, `breakpoints.rs`), which the dap lane owns.
- Where each tool opens (`workbench::tool_side`): Tests, Memory and Disassembly in the
  bottom panel; Call Hierarchy, Cargo, Coverage and Parallel Stacks in the right one.
- No chords, and no `new-tool` actions.
- A problem's message at its line's end needs no hand-off: the editor reads
  `Document::problems`. The lsp lane hands over the related spans only.
- The caret-reading actions (`weep/call-hierarchy`, `weep/expand-macro`,
  `weep/go-to-implementations`) are in the keymap's Editor context and answered by the
  workspace, as M7's are. The two debugger ones that read the Debug tool's selection
  (`weep/debug/add-data-breakpoint`, `weep/debug/show-in-memory`) are in the Workspace
  context so that Go to Action reaches them.
- A running rust-analyzer reads its `rust-analyzer.*` keys once, at start
  (`config_from_settings` in `ensure_server`). So whoever writes one (the linter's
  check/clippy switch, the Cargo tool's features) must call
  `Workspace::rust_analyzer_config_changed` (`workspace/smart/flycheck.rs`), a stub the
  lsp lane fills in.
- The seven tools' names, icons, empty-state words, tui glyphs and panels are estimates
  (`docs/fleet-probe.md`, "M9 skeleton").

**Looked at** (2026-12-01, a debug build on a virtual X display with Mesa's software
Vulkan, scratch config): in both skins each of the seven tools opened from Go to Action
by its "Jump to X Tool" row, in the panel named above, as the empty tool with its icon
(its glyph in the tui skin), title and words; Go to Tool lists all seven. Seen there and
not the skeleton's to fix: in the tui skin a panel's tab row does not scroll, so with
four tools in the right panel at 1300 px the active fourth tab's label was cut off.
**Not verified**: the status bar's linter item (nothing sets it yet), the light theme,
macOS and Windows.

**Shared files: nobody edits these in phase 2 without a line under "Requests" in their
section.** `workspace.rs`, `workspace/workbench.rs`, `workspace/terminals.rs`,
`workspace/runs.rs`, `actions.rs`, `keymap.rs`, `main.rs`, `assets.rs`, `rust_tools.rs`,
`annotations.rs`, `empty_state.rs`, `theme.rs`, `skin.rs`, `menu.rs`, `crates/weep-settings`.
Three narrow edits are expected and allowed without asking, each one line or one block at
the marked place:

- A new action: one name in the `rust` block of `actions.rs`, one row under the `// M9`
  comment in `keymap.rs`'s table, one title under the `// M9` comment in `action_title`,
  and the count in `rust_tool_ids_are_fleets_or_weeps_own` if the id is `weep/`. Its
  `on_action` goes in your own `actions` function, not in `workspace.rs`.
- A new size: a constant in `theme.rs`'s `metrics`, added at the end of the M8 block with
  a comment saying it is an M9 estimate, and a line in `docs/fleet-probe.md`.
- A new icon: the file, its line in `assets.rs` under the `// M9` comment, a word in
  `assets/icons/weep/LICENSE.txt`.

Edit with exact-string replacements on a fresh read, never by rewriting the file: another
lane may have changed it a minute ago.

#### Phase 2, lane tests

- **Owns**: `test_tool.rs`, `workspace/tests.rs`.
- **Hooks**: `tests::actions` (called from `Workspace::render`) registers the lane's
  actions; `Workspace::init_tests` (from `Workspace::new`) is for subscriptions to
  `self.rust_tools.tests`; `Workspace::run_as_tests(&RunConfig) -> bool` is called first
  thing in `launch_config` (`workspace/runs.rs`), which both run.json rows and the source
  files' run icons (`run_generated`) go through: return `true` to take the run into the
  Tests tool. Debug runs do not pass through it. `TestsState` (`Workspace::tests`) is for
  state. `Workspace::jump_to_tool(Tool::Tests, ..)` shows the tool.
- **Actions**: `TestsJumpToTool`, `TestsRerunFailed`, `TestShowComparisonFailure`.
- **Settings**: `Settings::weep_tests_runner()`.
- **The assert diff**: reuse `diff_view.rs` (M4's, no M9 lane edits it) as
  `diff/with-clipboard` does (`diff_with_clipboard` in `workbench.rs`):
  `DiffView::custom(title, vec![DiffSource::texts(title, None, left, right)], cx)`, then
  `self.open_diff_tab(view, cx)`.
- **Must not edit**: the shared files; `run_tool.rs` and `run_icons.rs` (cargo's and
  nobody's); `workspace/runs.rs` beyond what is there.

#### Phase 2, lane lsp

- **Owns**: `hierarchy_tool.rs`, `workspace/smart.rs`, `workspace/smart/*` (new:
  `hierarchy.rs`, `flycheck.rs`, `marks.rs`).
- **Hooks**: each of the three new files has an `actions` function called from
  `Workspace::render`. `Workspace::init_hierarchy` (from `Workspace::new`).
  `Workspace::linter_status() -> Option<LinterStatus>` is drawn by the status bar in both
  skins, left of the line ending; a click calls `Workspace::linter_status_clicked(position)`.
  The Smart Mode card (`render_smart_card`) is yours for the same controls.
  `Workspace::rust_analyzer_config_changed` is yours to fill in and the cargo lane's to call.
  `Workspace::gutter_mark_clicked(editor, mark, anchor)` receives the editor's mark clicks.
- **Hands the editor**: `Document::set_gutter_marks`, `Document::set_span_labels`,
  `EditorView::show_macro_expansion` (see `workspace/smart/marks.rs`'s header).
- **Actions**: `CallHierarchy`, `CallHierarchyJumpToTool`, `ExpandMacro`,
  `GoToImplementations`, `LinterRun`, `LinterCancel`, `LinterUseCheck`, `LinterUseClippy`.
- **Two hooks in your `smart.rs` are the crates lane's; keep them**: the
  `manifest_editor_created` call at the top of `smart_editor_created` and the
  `manifest_completion` arm in `on_smart_editor_event`.
- **Must not edit**: the shared files; `editor.rs`, `editor/*`, `document.rs`.

#### Phase 2, lane dap

- **Owns**: `memory_tool.rs`, `disassembly_tool.rs`, `stacks_tool.rs`,
  `workspace/debug_tools.rs`, and M8's `debugger.rs`, `debug_tool.rs`, `debug_console.rs`,
  `debug_panel.rs`, `breakpoints.rs`, `breakpoints_tool.rs`, `attach_popup.rs`,
  `workspace/debug.rs`.
- **Hooks**: `debug_tools::actions` (from `Workspace::render`);
  `Workspace::init_debug_tools` (from `Workspace::new`) for subscriptions to
  `self.rust_tools.memory`, `.disassembly`, `.stacks`; `DebugToolsState`
  (`Workspace::debug_tools`). The views follow `Debugger::global` themselves, as the Debug
  tool does (`Follow` in `debug_tool.rs`).
- **Actions**: `DebugMemoryJumpToTool`, `DebugDisassemblyJumpToTool`,
  `DebugParallelStacksJumpToTool`, `DebugAddDataBreakpoint`, `DebugShowInMemory`.
- **Must not edit**: the shared files; `editor.rs` and `editor/*` (`editor/debug.rs`
  included: ask the editor lane).

#### Phase 2, lane cargo

- **Owns**: `cargo_tool.rs`, `coverage.rs`, `workspace/cargo.rs`, `run_tool.rs` (for
  "apply fix").
- **Hooks**: `cargo::actions` (from `Workspace::render`); `Workspace::init_cargo` (from
  `Workspace::new`) for subscriptions to `self.rust_tools.cargo` and `.coverage`;
  `CargoState` (`Workspace::cargo`).
- **Hands the editor**: `CoverageStore::global(cx).update(cx, |s, cx| s.set(files, cx))`
  with absolute paths and 0-based lines; the table reads the same store.
- **Actions**: `CargoJumpToTool`, `CargoRefresh`, `CoverageJumpToTool`, `CoverageRun`,
  `CoverageClear` (already clears the store), `RunApplyFix`.
- **Settings**: `Settings::rust_analyzer_cargo_features()`; after writing the key, call
  `Workspace::rust_analyzer_config_changed`.
- **`run_tool.rs`** has two users: yours ("apply fix") and, through `RunView`, the debug
  sessions' run tabs (dap, M8). Keep `RunView`'s public functions as they are. A fix is
  applied to a file through the workspace: emit a new `RunViewEvent` variant and answer it
  in `add_run_tab` (`workspace/runs.rs`); that one match arm is the narrow edit you may
  make there.
- **Must not edit**: the shared files otherwise; `editor.rs`, `document.rs`.

#### Phase 2, lane crates

- **Owns**: `workspace/manifest.rs`.
- **Hooks**: `Workspace::manifest_document_opened(doc)` (from `document_for` in
  `workspace.rs`, as a document is first read); `Workspace::manifest_editor_created(editor)
  -> bool` (top of `smart_editor_created`); `Workspace::manifest_completion(editor, explicit)
  -> bool` (the `Completion` arm of `on_smart_editor_event`); `ManifestState`
  (`Workspace::manifest`); `manifest::is_manifest(path)`.
- **Hands the editor**: completions through `EditorView::show_completions` with
  `editor::smart::Candidate`s; version hints through `Document::set_inlay_hints` with
  `weep_lsp::inlay::Hint`s. Both are drawn already.
- **Settings**: `Settings::weep_cargo_registry_lookups()`; ask crates.io only when it is true.
- **Known gap**: a completion that is accepted or resolved comes back as
  `EditorEvent::Accepted` / `ResolveCompletion` into `on_smart_editor_event` (lsp's file),
  which finds no server for a TOML file and does nothing. If you need either, ask the lsp
  lane for one more `manifest_*` arm there.
- **Must not edit**: the shared files; `workspace/smart.rs`; `editor/*`; `document.rs`.

#### Phase 2, lane editor

- **Owns**: `editor.rs`, `editor/*` (new: `expansion.rs`), `document.rs`.
- **Reads**: `Document::span_labels()`, `gutter_marks()`, `line_messages()`,
  `Document::problems` (the line-end messages), `CoverageStore::try_global(cx)` (observe
  it for repaints; compare `generation()`). What was built is under "Lane editor (phase 2)".
- **Emits**: `EditorEvent::GutterMark { mark, anchor }` on a mark's click.
- **Settings**: `weep_editor_show_inline_problems`, `weep_editor_show_gutter_marks`,
  `weep_coverage_show_in_gutter`; they belong in `ViewOptions`.
- **Notes on `editor.rs` for this work**:
  - The gutter's columns are fields of `TextMetrics` (`run_icon_x`, `gutter_number_right`,
    `line_status_x`, `fold_chevron_x`, `breakpoint_hint_x`; the tui skin's are set in cells
    in `TextMetrics::on_grid`, `TUI_GUTTER_EXTRA` columns besides the digits). The run icon
    sits at `run_icon_left()`, or after the numbers with `ff.runIconsAfterLineNumbers`. A
    gutter mark and a coverage stripe each need a column in both layouts; the stripe can
    share the line status's (`line_status_x`, the git hunk bar) only if the two never show
    together, so it more likely sits beside it.
  - Per-row gutter facts are gathered in prepaint into `LaidOutRow` (`run_icon: bool` is
    the model) and painted in the Fleet branch around the line numbers and in `paint_tui`.
    Clicks are resolved in the mouse-down handler by x against those columns (see how
    `run_left` and `line_status_hit` are tested) and through `Hit`.
  - Run icon rows come from `Document::run_icon_rows()` once per frame; the marks'
    `gutter_marks()` allocates a moved copy, so read it once per frame too.
  - Text after a line's end has a precedent in the blame column and the inlay hints
    (`editor/inlay.rs` maps display columns past inserted text). A line-end message is
    simpler: it is painted after the row's last glyph and takes no part in the display map,
    but soft wrap and the folded mark (`FoldedMarkLayout`) both end a row and must be
    cleared.
  - Problems are painted as underlines by `paint_underline` from the ranges of
    `Document::problems`; a related span's label is anchored the same way.
  - The macro popup's nearest relative is the documentation popup in `editor/smart.rs`
    (frame, scrolling, Escape closing it through `close_smart_popups`).
  - Coverage lines are those of the file on disk at the run. Whether they follow unsaved
    edits or hide on a dirty buffer is this lane's decision (an estimate either way).

### Lane tests

Phase 1 done 2026-12-01: `crates/weep-run/src/testing.rs` and `testing/` (`command`, `event`,
`tree`, `failure`, `tests`), plus `pub mod testing;` in `lib.rs`. No new dependency, no public
signature of `weep-run` changed. 79 tests, of them 4 against real `cargo test` runs of a
two-package workspace made in a temp dir (and a fifth that runs only where cargo-nextest is on
`PATH`; it passed under `nix-shell -p cargo-nextest`, 0.9.136).

**What is there**

- `TestPlan::new(&Command, &Setup)`: from a configuration's resolved command (`RunConfig::command`:
  a `cargo` row, or what a gutter icon generates) the command to start. `is_test` says whether a
  command is `cargo test`, `cargo bench` or `cargo nextest run`. `plan.list()` is the `--list` run
  (each test with the line and column of its name), `plan.rerun_failed(&tree.failed())` the rerun,
  `plan.human()` the fallback, `to_nextest(&Command)` a `cargo test` as `cargo nextest run`
  (for `weep.tests.runner`).
- `Parser` (`plan.parser()`): lines of stdout and stderr in, `TestEvent`s out. Reads cargo's JSON
  build messages, libtest's JSON, libtest's text, nextest's JSON, WEEP's markers; several binaries
  in one run; doctests; benches; everything else passes through as `Text` for the console.
- `TestTree`: package, binary, module path, test. States queued, running, passed, failed, ignored
  and stopped (the run ended first). Counts per state on every node, kept as events arrive. Times:
  a test's own, a binary's as libtest measured it, sums above. Node ids last as long as the tree,
  through reruns, and a test that is gone and comes back gets its id again; `key`/`find` give the
  same across trees. `begin_run(Rerun::All | Failed | Partial)`, `apply(&event)`,
  `finish_run(completed)`.
- `failure`: panics in a test's output (`thread '..' (id) panicked at path:line:col:`, with or
  without the id), the two sides of `assert_eq!`/`assert_ne!`/`assert_matches!` with the
  assertion's own message, values over several lines kept whole, `unquoted` for a string's
  `Debug`. `tree.failure(id)` and `tree.jump(id)` (file, line, column: where it failed, else where
  it stands) are what `run/test/show-comparison-failure` and a double click need.

**The command lines, each flag checked against cargo and libtest 1.95.0 here**

```
cargo test <the row's arguments> --no-fail-fast --message-format=json-render-diagnostics \
    --config "target.<triple>.runner=['<helper>', '--weep-test-runner']" \
    -- <the row's test arguments> --format=json -Z unstable-options --show-output --report-time
    # env: RUSTDOC=<helper> WEEP_TEST_RUSTDOC=<the RUSTDOC there was, or empty>
cargo test <...> --no-fail-fast --message-format=json-render-diagnostics -- <...> --show-output
    # the text format, without a helper
cargo nextest run <...> --no-fail-fast --message-format libtest-json-plus
    # env: NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1
```

- `--format=json -Z unstable-options` on stable: refused ("the option `Z` is only accepted on the
  nightly compiler") unless the test process has `RUSTC_BOOTSTRAP` set. Through the runner it
  works and nothing is rebuilt ("Finished ... in 0.01s").
- `--report-time` (unstable too) gives `exec_time` per test; `--show-output` gives a passed test's
  output in its `stdout` field; `-- --list --format=json` gives `discovered` events with
  `source_path`, `start_line`, `start_col` (empty for doctests).
- Doctests: rustdoc checks the flag itself, so it needs the variable; cargo starts `$RUSTDOC`. The
  helper passes everything to the real rustdoc. cargo also hands the runner to rustdoc
  (`--test-runtool`), so each doctest executable goes through the helper too; it prints no marker
  there. Edition 2024's merged doctests work the same.
- rustdoc splits every `--test-args` value at spaces and has no escape for it (tried: a backslash
  ends in "Unrecognized option"). A doctest's name always has spaces, so `--exact` never matches
  one. Hence the rerun of a failed doctest reruns its file, and the helper drops `--exact` for
  rustdoc.
- `-p a -p b --lib --test integ` runs where only one of the packages has `integ`. `--doc` cannot
  be mixed with other target flags, so a rerun with a failed doctest among others names no targets.
- nextest: needs the variable, names tests `<package>::<binary>$<test>`, interleaves binaries,
  reports a suite's start and end more than once, and says "started" of tests it then skips
  without a result. `-E '(package(=p) & binary(=b) & test(=name)) | ...'` reruns exactly those.

**The approach for stable toolchains, and why**

The runner. A helper program is set as cargo's runner for the run's target and as `RUSTDOC`; it
gives `RUSTC_BOOTSTRAP=1` to the test process only and prints one marker line on stdout before
each binary (`##weep-test-binary<TAB>package<TAB>manifest dir<TAB>executable`). On Unix the helper
is a shell script the library writes (`install_helper(dir)`); on Windows WEEP itself has to be the
helper, by calling `testing::helper_main` first thing in `main` (wired: `Setup::helper` is WEEP's own path there).

- Against setting the variable on cargo: every rustc of the build would accept unstable features,
  and crates whose build scripts watch `RUSTC_BOOTSTRAP` (`rerun-if-env-changed`) would rebuild,
  back and forth with every build from a terminal or rust-analyzer. The rebuild is not measured:
  the fixture has no such crate and did not rebuild with the variable set.
- Against the text format alone: no time per test, and the binary's name comes on stderr, through
  another pipe than the results, so their order is not fixed. It stays as the fallback
  (`Reporting::Human`): used without a helper, and after a run whose binaries refused the flags
  (`tree.json_refused()`, then `plan.human()`). There the parser pairs cargo's "Running" lines with
  suites in order and holds a suite's lines until its line has come.
- The marker also answers "which binary is this", which libtest's JSON never says.

What it costs: the test process and what it starts see `RUSTC_BOOTSTRAP=1` (a test that runs cargo
or rustc builds with unstable features allowed); a doctest's own compilation too. A project's own
`target.<triple>.runner` is overridden for the run. `RUSTDOC` from cargo's config
(`build.rustdoc`) is not seen, only the environment's.

**Estimates**

- `--no-fail-fast` is added to every run (a Tests tool wants all binaries); a row that wants to
  stop at the first failing binary cannot say so.
- The tree's order: modules before tests, by name with numbers by value; packages and binaries in
  the order they ran.
- A test left running when its binary reported its end is put back as it was (nextest's false
  starts); one that waited from before the run and was not seen is removed, or stopped when its
  binary did not finish.
- The text format with a target that has its own harness (`harness = false`): it prints no
  "running N tests", so the suites after it take the wrong names.

**Left, and known gaps**

- Windows: WEEP's own executable is the helper (`main` calls `helper_main`, `test_setup` in
  `workspace/tests.rs` hands `current_exe` over as `Setup::helper`); not run on Windows yet.
- `CARGO_BUILD_TARGET` or `build.target` in a config: the runner is set for the host, the binaries
  refuse the flags, and the fallback takes over. A `--target` in the row is followed.
- The assert format before Rust 1.73 (`assertion failed: `(left == right)``) and the
  `pretty_assertions` crate's diff are not read as comparisons; the panic's place still is.
- Doctest reruns are by file; a file path with a space is left out of the filter.
- `--nocapture` in the row: the tests' output is no longer in the events, it arrives as plain
  `Text` lines belonging to no test.
- Benches are parsed (both formats, from recorded lines of a real `cargo bench`); no fixture runs
  them, since `#[bench]` needs a nightly feature. No rerun for them.
- nextest: no listing, no doctests (it runs none); `to_nextest` refuses `--doc`.
- openidea's test tree was not read; nothing is taken from it.
- `cargo fmt --all` was not run over the other lanes' files in flight (weep-dap and weep-lsp had
  unformatted changes); only `weep-run` was formatted.

#### Phase 2: the Tests tool (2026-12-01)

Built in `test_tool.rs` and `workspace/tests.rs`; no shared file edited, no new action,
size or icon. In `weep-run::testing` since phase 1: `to_nextest`, and a tree that takes
back nextest's false starts (both tested).

**What is there**

- `run_as_tests`: a configuration that is `cargo test`, `cargo bench` or `cargo nextest run`
  (run.json rows and the source run icons alike) runs in the Tests tool, which is shown
  without taking the focus. The helper is written to `$XDG_CACHE_HOME/weep` (else
  `~/.cache/weep`, `~/Library/Caches/weep` on macOS) and the host triple asked once a window.
  `weep.tests.runner = "nextest"` turns a `cargo test` into `cargo nextest run` (not `--doc`).
- The tool: counts, tests done of those known, the time; a line that fills while the run
  goes on; the tree (run, package when there are several, binary, modules, tests) with state
  marks and times; the selected row's output beside it (under it when narrow): a test's
  captured output (the word "Running" while it runs), a group's tests' outputs, the whole
  console for the run's row. Buttons: Rerun, Rerun Failed, Stop, previous and next failed,
  Show Difference, Debug. Arrows, Home, End, page keys; Enter or a double click jumps to where
  a test failed, else to where it stands; on a group they fold it.
- The same configuration run again keeps its tree, so folds and selection stay. A finished
  run with failures selects the first failed test.
- After a whole run through the helper a silent `cargo test ... -- --list` gives every test
  its place, so a passed test jumps too. It costs one more cargo start per run (decision 5:
  only ever after a run the user asked for).
- A run whose binaries refuse the JSON flags starts over in the text format, with a line in
  the console saying so.
- `run/test/show-comparison-failure`: the selected failed test's two sides (else the run's
  first failed comparison) in a diff tab, strings as their text.
- Debug: the selected test as a `cargo` configuration naming its package, target and exact
  name, through `Workspace::debug_config`. Not for doctests or nextest runs.
- The tool's process is stopped when the tool is dropped and when WEEP quits.

**For the cargo lane**: `Workspace::last_test_configuration() -> Option<&RunConfig>`
(`workspace/tests.rs`) is the test configuration last started, as its row or icon gave it.

**Looked at** on display `:91` (debug build, scratch config and cache) in both skins, on a
workspace of two packages with failing tests: started from the Run & Debug popup; the line
filling and `17 of 18 tests` while a slow test ran; Stop (`6 stopped`); the console; a
test's panic; Enter opening `a/src/lib.rs` at the panic's `20:33`; Show Comparison Failure
as a diff tab (`3` against `4`); Rerun Failed Tests. The helper was in the scratch cache
folder and the tests had times, so the JSON path ran.
**Not seen on a screen**: Debug from the tree (no lldb-dap there; the configuration it
makes is tested), the stacked form of a narrow panel, the text fallback in the app (tested
in `weep-run` against real cargo), nextest in the app, a run from a source file's run icon
(it goes through the same `launch_config`), the light theme, macOS, Windows.

**Light theme** (M10, 2026-12-02, both skins; "Light-theme pass" below): the tree with
passed, failed and ignored rows, a failed test's panic beside it, Show Comparison Failure as a
diff tab. Nothing to fix: the marks and counts are `text.positive`/`text.dangerous` and the
`icon.*` keys, which Fleet's light theme sets.

**Estimates**: the whole form (`docs/fleet-probe.md`, "M9: the Tests tool";
`docs/tui-skin.md`, "The Rust tools"); that a run does not take the focus; that another
configuration's run replaces the tree instead of joining it.

**Left**

- `run/rerun`, `run/stop` and `stop-run-configurations` (in `workspace/runs.rs`) know run
  tabs only: they neither rerun nor stop a test run. The tool's own buttons do.
- Closing the window or quitting does not ask about a running test run as it asks about
  running run tabs (`workspace/closing.rs`); the run is stopped.
- No filter or sort of the rows, no fold-all, no following of the console's end.
- A running test's own elapsed time; a line diff inside the output pane.
- Windows: the helper is WEEP itself (wired 2026-12-03); not run there yet.

**Requests**

- skeleton or editor lane (`main.rs`), for Windows: before anything else in `main`,
  `if let Some(code) = weep_run::testing::helper_main(&args_after_argv0) { std::process::exit(code) }`,
  and then `Setup::helper` can be WEEP's own executable there (`workspace/tests.rs`,
  `test_setup`). It answers only to `--weep-test-runner` as first argument or to
  `WEEP_TEST_RUSTDOC` in the environment.
- editor lane (`run_icons.rs`, the element): the gutter's run icon of a test showing its
  last result. The tool can hand over, per file, the 1-based lines of tests with their
  `State` (from `TestTree`: `jump` for a failed test, `TestData::location` after the
  listing); the element would paint the mark in place of the run triangle. Not built.
- whoever owns `workspace/runs.rs`: `run/rerun` and the stop actions reaching the Tests tool
  when it ran last (`TestTool::rerun`, `TestTool::stop` are public).
- A note for every lane: the session scratchpad is shared between lanes. `look/look.sh`
  there was written by two lanes in turn (this one and the crates lane) and each ran the
  other's once; this lane now keeps to `tests-lane/`. The recipe's `L` should be a folder
  named after the lane.

### Lane lsp

Phase 1 done (2026-12-01) in `crates/weep-lsp`, gpui-free, checked against **rust-analyzer
2026-06-01** (the one on `PATH`; its extension docs read at that tag). Tests: unit tests per
module, plus `src/live.rs`, two tests that run the real server on fixture crates
(`m9_requests_against_rust_analyzer`, `flycheck_against_rust_analyzer`, the second with
`cargo check` and `cargo clippy` for real). No `Event` variant was added: the app matches
`Event` exhaustively, so new state is read from the client instead.

**What is there, by feature**

1. **Diagnostics' details** (`related`). `related::detail(&Diagnostic, &uri, &LineIndex,
   enc) -> Detail`: `headline` (first line, for the line end), `more` (the other lines),
   `code`, `link` (`codeDescription.href`), `origin` (`Native` = rust-analyzer's own,
   `Rustc`, `Clippy`), `rendered` (`data.rendered`, ANSI stripped), `role` and `notes`
   (each related entry with its location, file, char span when in the same file, message,
   kind `Label` / `Macro` / `Original`). `Detail::labels()` gives the spans to label.
   What the server sends for a borrow error from the check: the primary at the exact span
   with the primary label as the message's second line ("borrow of moved value: `s`" /
   "value borrowed here after move"), related entries "value moved here", "move occurs
   because ...", "consider cloning ...: `.clone()`", and, inside `println!`, "Actual error
   occurred here" (in std's `macros.rs`) and "Error originated from macro call here". It
   also publishes a hint diagnostic per related entry (back-linked "original diagnostic":
   `Role::Echo`) and one at the macro call ("Exact error occurred here": `Role::MacroCall`):
   an editor drawing the primary's labels skips both. The client now declares
   `codeDescriptionSupport` and `dataSupport` (rust-analyzer sends both regardless).
2. **Flycheck** (`flycheck`). Notifications `RunFlycheck` (a document's workspace, or all),
   `CancelFlycheck`, `ClearFlycheck`. The last two must go with null params (`()`): the
   documented `{}` is dropped by the server as malformed. Progress token
   `rust-analyzer/flycheck/<n>`, title `cargo check` / `cargo clippy` (with ` (#n)` when
   there are several workspaces), a report per crate, an end on finish and on cancel.
   `flycheck::is_flycheck(token)` tells it from indexing; `Client::flycheck() -> &Status`
   (`is_running`, `running()` with title and current crate, `finished`, `last_title`) is
   kept by the client from the same progress. Settings: `check.command`
   (`rust-analyzer.check.command`) and `checkOnSave` (`rust-analyzer.checkOnSave`, a bool);
   `flycheck::command/on_save` read them, `with_command/with_on_save` write them into the
   config. **A change reaches the running server** through `Client::set_config(config)`
   (new): it sends `workspace/didChangeConfiguration`, the server asks
   `workspace/configuration` again and the next check uses the new command; no restart.
   The answer is given when the app polls, so a run sent right after `set_config` without a
   poll in between still runs the old command. The check runs once after the workspace
   loads, on every save while `checkOnSave` is on, and on `RunFlycheck` even when it is off.
   The check reads the files on disk. Clippy's own lints (source `clippy`, e.g.
   `bool_comparison`, linked to the lint list) show only once the crate has no errors: a
   borrow error stops `cargo clippy` before its lints run. A cancelled check reports its
   end within seconds, even with a build script still sleeping.
3. **Macro expansion** (`expand`). `ExpandMacro` (`rust-analyzer/expandMacro`, not in the
   capabilities but answered): `Expanded { name, expansion }`, recursive and formatted;
   `null` outside a macro call.
4. **Call hierarchy** (`hierarchy`). `prepare_params`, `incoming_params`,
   `outgoing_params`; `items`, `incoming`, `outgoing` -> `Item { name, kind, detail, uri,
   path, range, selection, raw }` and `Call { item, sites }` (incoming sites are in the
   caller's file, outgoing ones in the asked function's); `spans` turns sites into char
   ranges. Items carry no `data`, so `item_for_symbol` builds one from an outline symbol
   without a prepare. `recursive_sites(item, &outgoing)` is the recursion mark.
5. **Implementation marks** (`impls`). Source: the nested outline (the client now declares
   `hierarchicalDocumentSymbolSupport`; the app did not use document symbols before) gives
   the candidates (`targets`: `Trait`, `TraitItem`, `Type`, `ImplItem` of a trait impl);
   `textDocument/implementation` on a trait's, trait item's or type's *name* gives its
   implementations (`[]` on the keyword, `[]` for a default method nobody overrides; for a
   type both trait and inherent impls); `textDocument/declaration` on an impl item's name
   gives the trait item it implements (an inherent item's declaration is itself, which
   `mark` drops). `Target::ask()/params()`, `mark(target, uri, answer) -> Option<Mark>`.
   The code lenses cover traits and types only and need a resolve each, so they save
   nothing. Cost: one outline request plus one per candidate. Recursion: one
   outgoing-calls request per function (a tree-sitter scan would be cheaper but cannot
   tell a method of another type or a shadowed name from recursion).
6. **Smaller ones** (`editing`), all advertised under `experimental` (`offers(caps,
   name)`): `JoinLines`, `MoveItem` (snippet edits, `[]` at the edge), `MatchingBrace`,
   `OnEnter` (continues a line comment from inside it; `null` at a comment's end and in
   code), `ExternalDocs` (with `localDocs`, now declared: `{web, local}`; `docs()` reads
   either shape). `snippet_changes` makes snippet edits into char changes plus the caret.
   **Exit points need nothing new**: `documentHighlight` on `fn` or `return` answers the
   `fn` keyword, each `return` and the tail expression.

Not offered or not used: `experimental/serverStatus` exists, but declaring
`serverStatusNotification` would move the server's error messages from `showMessage` (the
app's toasts) to that notification, so it is not declared. Different from the probe
reports: the flycheck control is notifications, not requests, and two of them need null
params; the server also pushes pull-model `workspace/diagnostic/refresh` requests after each
check (the client answers them already).

**Left for phase 2 (the app)**: call `set_config` from `rust_analyzer_config_changed`;
filter `is_flycheck` tokens out of the indexing progress and draw `Client::flycheck()` as
the linter status (off = `!on_save(config)` and nothing running); send the three
notifications from `LinterRun`/`LinterCancel` and the check/clippy switch; turn
`related::detail` into `SpanLabel`s (skipping `Echo`/`MacroCall` diagnostics); ask the
outline and the goto requests after each change for `GutterMark`s; the Call Hierarchy
tool over `hierarchy`; the macro popup over `expand`.

#### Phase 2 (2026-12-02): the app side

**Built** (`workspace/smart/{flycheck,marks,hierarchy}.rs`, `hierarchy_tool.rs`, small
edits in `workspace/smart.rs` and `smart/inlay.rs`; logic in tested plain functions):

- **Settings reach the server.** `rust_analyzer_config_changed` compares each server's
  configuration with what the settings make now and sends it (`Client::set_config`) when it
  differs; the same runs on every settings change (`watch_server_config`, started from
  `watch_inlay_hints`), so the cargo lane's calls, the linter's writes and hand edits of
  `settings.json` all arrive. The server's `workspace/configuration` request wakes the pump,
  which answers it on the next poll.
- **Linter.** A check's progress no longer counts as indexing (the lightning stays on). The
  status bar item: `cargo check` / `Clippy`, `<name>: checking <crate>` while a check runs
  (crate cut at 24 chars), `<name>: off` when the on-save check is off; the tooltip says
  what runs. Its click opens a menu: Run Linter, Cancel Linter (enabled while a check
  runs), Lint with cargo check / Lint with Clippy (the current one disabled), Turn Off/On
  the Check on Save (`rust-analyzer.checkOnSave`). The four actions do the same.
- **Diagnostics.** rust-analyzer's echo and macro-call hints are left out of the problems,
  so a borrow error is one problem; each primary's related spans in the same file become
  `SpanLabel`s in its severity (`Document::set_span_labels`, same buffer version as the
  problems). `Problem::message` keeps the whole text; its first line is the headline.
- **Gutter marks.** 400 ms after a file opens or changes: the outline, then one request per
  candidate (implementation or declaration) and one outgoing-calls request per function
  for recursion. **Pacing: debounced with a cap**, at most 4 requests out at once per file
  and at most 300 per file (outline order; later items get no mark), all for the text at
  the buffer version the outline was asked at; a newer change drops the round. A round
  with a "content modified" answer is asked again (up to 3 times in a row) and keeps the
  marks shown meanwhile: without that, the round that ran while the workspace finished
  loading replaced the full set with one missing the recursion mark. Tooltips: "Has N
  implementations…", "Implements fn area(&self) -> f64" (the trait item's line, or its
  file), "Recursive call". A click asks again at the mark: implemented → one target opens,
  several go to the inline usages panel under the line (titled Implementations);
  implementing → the trait's item; recursive → the function's definition.
  `weep/go-to-implementations` is the implemented click at the caret.
- **Call Hierarchy tool.** `weep/call-hierarchy` prepares at the caret and shows "Callers of
  <fn>" (or a notice "No function at the caret"); a header button switches to callees and
  back (the tree starts over). Each node is asked for when first opened; a function that is
  its own ancestor gets no chevron. A click opens the call site (a caller's in its file, a
  callee's in its caller's), a double click or the chevron opens/closes; Up/Down/Left/Right/
  Enter work (bound once from the tool, as `main.rs` is shared). Rows: name, `file:line`,
  `N calls` when more than one, `loading…`; the tooltip is the signature and path.
- **Macro expansion.** `weep/expand-macro` asks at the caret and hands `MacroExpansion` with
  the call's range (`call_range`: from the name to its closing bracket) to the editor's
  popup; "No macro call at the caret" otherwise. Dropped if the buffer changed meanwhile.
- **Editing requests: none wired.** Fleet has `join-lines`, `move-line-up/down` and
  `editor/move-caret-to-matching-bracket`, and WEEP already implements all three locally
  and synchronously. rust-analyzer's join removes a one-expression block's braces and its
  move swaps whole items, which is better, but it is a round trip and a different
  operation (move item, not move line); left as is. External docs and on-enter have no
  Fleet id: left for a later `weep/` action if wanted.
- **Crates lane requests, both in:** `apply_primary_quick_fix` asks `manifest_primary_fix`
  first (its `#[allow(dead_code)]` removed), and a manifest view's `Accepted`,
  `ResolveCompletion`, `ProblemFixes` and `ApplyProblemFix` events are not handled by the
  server path in `on_smart_editor_event` (its own subscription answers them).

**Looked at** (2026-12-02, display `:92`, a debug build, scratch config, a fixture with a
trait, two impls, a recursive function and a moved value; both skins): the
implemented/implementing marks on the trait, its method, both structs and both impl
methods, the recursion mark on `n * fact(n - 1)`; the status item `cargo check`; its menu
with Cancel and "Lint with cargo check" disabled; the borrow error as one problem (the
badge says 1) with "value moved here", "move occurs because…", "consider cloning…" on
their lines and the headline "borrow of moved value: `s`" at the line's end; the Call
Hierarchy tool with "Callers of fact", the recursive `fact` row without a chevron and
`helper main.rs:30 2 calls`. **Not looked at**: the `checking <crate>` text (the checks on
the fixture finish within the 70 s wait), opening a node, Show Callees, clicks on marks,
the macro popup (the editor lane draws it), the light theme.

**Light theme** (M10, 2026-12-02, both skins): the marks, the borrow error's notes and
labels, the status item and its menu (Run Linter, the check/Clippy rows), Call Hierarchy on a
recursive function. Fixed: a warning's note at the line's end (the editor lane's
`annotate::note_color`, see "Light-theme pass"). Not seen: `checking <crate>` (the check
on the fixture ended before a shot).

**Estimates** (`docs/fleet-probe.md`, "M9: the lsp lane's surfaces"): the tool's layout and
words, the 400 ms delay, the pacing numbers, the 24-char crate cut, every label.

**Requests**: none outstanding. To the editor lane, for information: a problem's line-end
message is the first line of `Problem::message` (rust-analyzer puts the primary label on
the second line).

**Left**: the Smart Mode card's linter controls (the menu covers them); marks requested
only while `weep.editor.showGutterMarks` is on, so turning it on shows marks after the next
change; viewport-first pacing.

### Lane dap

Phase 1 done (2026-12-01). Everything in `crates/weep-dap`, additive (no public signature
or event variant changed; `cargo check -p weep` passes), tested against nixpkgs' lldb-dap
21.1.8 (`nix-shell -p lldb`) with rustc 1.95.0 from nixpkgs. Tests: before, 23 unit + 12
lldb tests, 2 of them failing (and `attach_to_a_running_process` passing only because it
skips itself here: Yama's `ptrace_scope` is 1, so lldb-dap may not attach to a process it
did not start); after, 34 unit + 19 lldb tests, all passing, the same one skipping.
Without lldb-dap on `PATH` every lldb test skips.

**The installed adapter.** `initialize` advertises: conditional, hit-conditional, function,
instruction and data breakpoints, log points, `breakpointLocations`, `cancel`,
`completions`, `configurationDone`, delayed stack loading, `disassemble`, hover evaluation,
exception filter options and `exceptionInfo` (filters: C++ and Objective-C catch/throw
only, no Swift, no Rust), `modules`, `readMemory`, `writeMemory`, `setVariable`, stepping
granularity, value formatting, `terminateDebuggee`; a `capabilities` event after the
launch adds `stepInTargets` and `restart` (x86-64). Not offered: `restartFrame`,
`gotoTargets`/`goto`, `setExpression`, `dataBreakpointBytes` (watching an arbitrary
address range: only variables and expressions), `terminate` (stop goes through
`disconnect`). Launch keys it reads (from the binary's strings, then tried):
`waitFor`, `gdb-remote-port`, `gdb-remote-hostname`, `attachCommands`, `coreFile`,
`enableAutoVariableSummaries`, `sourceMap`, `commandEscapePrefix`, the `*Commands` lists.

**Break on panic (both failing tests).**
- `a_panic_stops_on_the_rust_panic_breakpoint`. Cause: nixpkgs' std is built without
  debug info, so `__rustc::rust_panic` exists only in the ELF symbol table, mangled the
  v0 way (`_RNvCs…_7___rustc10rust_panic`). LLDB 21 indexes symbol-table names for base
  and full name lookup only through its C++ (Itanium) demangler, so `breakpoint set -n
  rust_panic` and `-n __rustc::rust_panic` both stay pending, as lldb-dap's
  `setFunctionBreakpoints` (which is `BreakpointCreateByName`) does; the mangled name and
  `breakpoint set -r` bind. A std with debug info (rustup's) binds by base name through
  DWARF, which is why the test passed on the Mac. Fix: with LLDB, a function breakpoint
  named `rust_panic` (`weep_dap::RUST_PANIC`, what `breakpoints.rs` already sends) is set
  by the client as LLDB's regex breakpoint `(^|::)rust_panic(::h[0-9a-f]{16})?$`
  (`RUST_PANIC_REGEX`: the plain symbol of old toolchains, `__rustc::rust_panic`, a legacy
  mangling's hash) through the command channel, named `weep_rust_panic`. The rest of the
  list goes to lldb-dap; the answer merges both in the order sent, the panic's slot with
  the LLDB breakpoint's id, which the stop's `hitBreakpointIds` names, so the app's
  `panic_breakpoints` logic works unchanged. All parts are written at once, so a panic
  breakpoint sent before `configurationDone` is bound before the program runs; switching
  it off deletes the LLDB breakpoint.
- The same test then failed on the panicking frame having no file. Cause: lldb-dap
  decides a frame's source by LLDB's `stop-disassembly-display` (default `no-debuginfo`),
  looking the line up at the frame's pc, which for a caller is the return address; after
  a call that never returns (`panic!` ending `boom`, x86-64) that address is past the
  function's lines, so the frame got a disassembly source instead of `main.rs`. Fix: the
  client's `initCommands` add `settings set stop-disassembly-display never`; frames take
  their own line entry, frames without debug info still have no file (the
  `deemphasize` hint they carried is gone; the app's `library_frame` treats a frame
  without a file as library code anyway).
- `rust_expressions_through_lldb`. The formatters do load under nixpkgs' lldb-dap: the
  toolchain's `lldb_lookup.py` and `lldb_commands` are found through `rustc --print
  sysroot` (no rustup needed) and the build's Python 3.13 imports them (`label` reads
  `"points"`, a `Vec` `size=2`, an `Option` `Some({x:5, y:6})`). What failed is
  `&points[0]` read as `0x… {x:1, y:2}`: the pointee summary after a pointer is lldb-dap's
  "auto summary", off by default in LLVM's lldb-dap (Xcode's shows it). Fix: launch and
  attach send `enableAutoVariableSummaries: true` (a struct without a formatter now reads
  `{x:5, y:6}` instead of its type name). With it lldb-dap 21 names a pointer variable
  `first->*first` in `evaluateName`; the client cleans that to `first`.

**New API, by feature** (requests answer through `poll` as before; the client refuses at
once what the adapter's capabilities lack):
- Memory: `Client::read_memory(reference, offset, count)` → `Response::ReadMemory(Memory
  { address, data, unreadable })`; `write_memory(reference, offset, &[u8])` →
  `Response::WriteMemory { bytes_written }`; `Client::memory_reference(container_ref,
  name)`: a variable's `memoryReference` from the last `variables` answer since the stop
  (the client now declares `supportsMemoryReferences`). `weep_dap::memory`:
  `parse_address`, `reference(u64)`, base64. lldb-dap's references are hex addresses, so
  `reference + offset` arithmetic is fine; an unmapped page reads as zero bytes and
  `unreadable = count`.
- Disassembly: `Client::disassemble(reference, instruction_offset, count)` and
  `disassemble_frame(frame_id, before, count)` (around the frame's pc;
  `instruction_pointer(frame_id)` from the last `stackTrace` since the stop) →
  `Response::Disassemble(Vec<Instruction>)`: address, bytes, text (lldb-dap appends `;
  symbol at file:line` to branches), path and 0-based line carried forward (lldb-dap
  names a line only on the first instruction of each line-table row: `line_start`).
  `step_over_instruction` / `step_into_instruction` (`granularity: instruction`; stops with
  reason "step", description "instruction step over").
- Data breakpoints: `data_breakpoint_info(container_ref, name)` and
  `data_breakpoint_info_at(expression, frame_id)` → `Response::DataBreakpointInfo { data_id,
  description, access_types, can_persist }` (lldb-dap: `"<hex>/<size>"`, all three access
  types; by expression it watches the address the expression yields, so `&total`);
  `set_data_breakpoints(&[DataBreakpoint { data_id, access_type, condition,
  hit_condition }])` → `Response::SetDataBreakpoints` (verdicts carry no id). lldb-dap
  reports a hit as reason "breakpoint", description "watchpoint 1", no hit ids; the client
  reports reason "data breakpoint". The hardware allows 4 (LLDB's `watchpoint list`).
- Parallel stacks: `Client::all_stacks()` → `Response::AllStacks(Vec<ThreadStack>)` (the
  threads, then every `stackTrace` written at once); `weep_dap::parallel_stacks(&stacks)
  -> Vec<StackGroup>`: groups of frames shared by a set of threads, outermost first, with
  children where they part; frames match by function and file, each thread's own
  `StackFrame` kept. lldb-dap answers the first `threads` after `configurationDone` from a
  snapshot taken then (the protocol's "baseline", so a client can name a thread while the
  program runs), once: asked first at a stop it missed every later thread (the
  roadmap's 2026-12-01 note). The client now spends that answer on a dropped `threads` of
  its own when the first `threads` after a stop would get it.
- Step filters: `weep_dap::step_avoid_regex(&crates) -> Option<String>` (`STD_CRATES` =
  std, core, alloc; dependencies by crate name) and `Client::set_step_filter(Some(regex) |
  None)`, LLDB's `target.process.thread.step-avoid-regexp` through the command channel
  (`None` restores LLDB's default `^std::`; sent before `configurationDone` when made
  early). The regex takes LLDB's three spellings of Rust names: paths, legacy-escaped
  (`_$LT$alloc..string..String$u20$as$u20$…`) and impl paths (`<str>::as_bytes`, blanket
  impls `<I as core::…>`); a user type implementing a std trait stays steppable. Checked
  live: with it, step into `v.push(1)`, `String::from` and `*cell.borrow_mut() += 1` stays
  in `main`, including the inlined `Cell::replace` RustRover's own filter stepped into
  (the probe's note); step into the user's `helper` enters it. lldb-dap has no option of
  its own. A quoted value (`'…'`) never matches: `settings set` keeps the quotes.
- Registers: lldb-dap gives a `Registers` scope (General Purpose, Floating Point, AVX
  sets, values in hex); `Scope::is_registers()`.
- Attach: `Start::AttachWait { program }` (`waitFor`) and `Start::Remote { program, host,
  port }` (gdb-remote); `Client::is_attach()` is true for both. Remote is tested with
  `lldb-server gdbserver` running a fixture; `waitFor` could not be tested here (Yama
  refuses the attach, as for a pid) and is protocol only.

Estimates and limits: `parallel_stacks` merges by function and file, an assumption about
what the view wants (lines differ per thread). The panic regex also catches a user
function named `rust_panic` (unlikely). Not built: instruction breakpoints (offered),
`stepInTargets` (offered on x86), core files, `restart`.

Phase 1's requests to the app are done in phase 2 (below): `attached` for every start but
a launch, the `rust_panic` comment, the "data breakpoint" stop.

**For the roadmap (M8's "left for later")**: Rust's value formatters and the panic
breakpoint now work under nixpkgs' lldb-dap on Linux. The formatters always loaded; what
differed was lldb-dap's auto summaries (now on) and, for the panic, a regex breakpoint in
place of lookup by name. Both of M8's failing lldb tests pass.

#### Phase 2 (2026-12-01): the app side

Built in the files the skeleton gave the lane (`memory_tool.rs`, `disassembly_tool.rs`,
`stacks_tool.rs`, `workspace/debug_tools.rs`) and M8's (`debugger.rs`, `debug_tool.rs`,
`breakpoints_tool.rs`); one more fix in `weep-dap` (a frame whose line is 0, as after an
instruction step mid-line, has no file: the editor no longer jumps to line 1). No shared
file edited. Sizes and colours: `docs/fleet-probe.md`, "M9: Memory, Disassembly, Parallel
Stacks, data breakpoints" (no new metric; everything is a measured piece reused or an
estimate listed there).

- **Session (`debugger.rs`)**: `DebugSession::request` sends any client request and hands
  the answer back (the three tools' reads); `client()` exposes what the client keeps;
  `stop_count` tells the views a new stop came; `select_thread_frame` (Parallel Stacks);
  `step_over_instruction` / `step_into_instruction`; `attached` for every non-launch start;
  the step filter sent at the start and on every settings change. Fixed on the way (M8):
  selecting another frame kept the last frame's variables (lldb-dap numbers every frame's
  scopes from 1), so a worker's frame showed `main`'s locals.
- **Memory tool**: Show in Memory on a variable or watch (the Debug tool's row menu,
  `weep/debug/show-in-memory`: the variable's `memoryReference`, else the expression looked
  up: a pointer's value, else `&expr`), or the field (an address in hex or decimal, or an
  expression). Rows of 16 bytes, hex and ASCII, read 1 KiB at a time as rows come into view,
  2048 rows each way; read again on each stop with the changed bytes marked; unreadable
  bytes `??`. **Read-only**: the client has `write_memory`, but a byte editor was not built;
  the console writes values.
- **Disassembly tool**: 40 instructions before the selected frame's and 120 in all, each
  source line heading its instructions (the text from the file; a click opens it), the
  frame's instruction marked; read again on each stop and frame change (it follows the Debug
  tool and Parallel Stacks). With the tool focused, `debug/step-over` and `debug/step-into`
  step one instruction (its own `on_action`s, so elsewhere they step lines as before).
- **Data breakpoints**: the Debug tool's row menu (variables and watches) offers Add Data
  Breakpoint for Write, Read and Read/Write; `weep/debug/add-data-breakpoint` adds a Write
  one on the selected variable. The Breakpoints tool lists them under "Data Breakpoints"
  (always, not behind `SHOW_BREAKPOINT_EXTRAS`) with the check box, Space, Delete, and a row
  menu (Remove, Disable/Enable, Break on …). They belong to the session: a restart or the end
  clears them (the data id is an address of that process; with ASLR off the same address may
  hold the same variable again, but nothing promises it). A stop on one reads "Data
  breakpoint: counter (Write)": LLDB's watchpoint number is looked up (`watchpoint list N`)
  and matched by address and size, since lldb-dap renumbers its watchpoints on every set in
  no order the request gives.
- **Parallel Stacks tool**: on each stop `all_stacks` through `parallel_stacks`, drawn as a
  tree of groups (the threads, then their shared frames outermost first, children one level
  in), library frames dimmed, names without the legacy hash; a click on a frame selects that
  thread and frame in the Debug tool, the editor and the Disassembly tool following.
- **Step filter**: read from `weep.debugger.skipStdlibInStepping` and
  `weep.debugger.skipDependenciesInStepping` through `Settings::bool` (the keys are
  constants in `debugger.rs`); dependencies are the `Cargo.lock` packages with a `source`.
  Off (both false) is LLDB's own `^std::`.

Tests: `cargo test -p weep` 321 passed (the lane's: byte rows, page reading and changed
bytes, the field's targets, instruction rows, stack rows, watchpoint words, data
breakpoints from the adapter's answers and their stop, the step filter's regex and
`Cargo.lock`), `cargo test -p weep-dap` 34 + 19 passed inside `nix-shell -p lldb`. Clippy
clean on the lane's files.

**Looked at** (a debug build on display :93, scratch config, a fixture cargo project built
in scratch, nixpkgs' lldb-dap on WEEP's `PATH`), in both skins, in real stopped sessions:
the Debug tool's new menu rows; Show in Memory on `counter` (its 8 bytes first); a write
data breakpoint listed in the Breakpoints tool, a resume stopping on it ("Data breakpoint:
counter (Write)", the value 1, then 3 with the changed bytes in the modified colour); the
Disassembly tool at a stop, after a frame picked in Parallel Stacks, and after an
instruction step with it focused; Parallel Stacks with main and three workers (merged, then
parted into `inner` and `sleep`), a click selecting a worker's frame. Seen and not the
lane's: F5 and F10 sent by `xdotool` did nothing in either skin (Ctrl+' stepped), so the
function keys' bindings on Linux may want a look; the step filter's effect was not checked
on screen (the lldb tests cover it).

**Light theme** (M10, 2026-12-02, both skins, nixpkgs' lldb-dap in real stops): Show in
Memory, a write data breakpoint in the Breakpoints tool and its stop ("Data breakpoint:
counter (Write)", the changed bytes in `editor.gitDiff.text.modified`), Disassembly at the
stop, Parallel Stacks with four threads, the step filter's two Settings rows. Fixed, in both
themes: the secondary tints of the three tools' rows never showed (addresses, the bytes, source
rows, library frames and places all came out in `text.primary`); see "Light-theme pass".

Requests:
- **Settings (skeleton or editor lane, `weep-settings` and `settings_schema.rs`)**: two
  WEEP keys, bool, default `false`: `weep.debugger.skipStdlibInStepping` ("Don't step into
  the standard library (std, core, alloc)") and `weep.debugger.skipDependenciesInStepping`
  ("Don't step into dependencies"), with accessors
  `Settings::weep_debugger_skip_stdlib_in_stepping()` and
  `weep_debugger_skip_dependencies_in_stepping()`, rows on the Debugger page (or Tools, Run
  and Debug), and both in "Ids of WEEP's own". Until then `debugger.rs` reads them with
  `Settings::bool` under the same names; once the accessors exist the dap lane switches.

Left: a byte editor in the Memory tool; instruction breakpoints from the disassembly
gutter; Parallel Stacks as a graph; RustRover's "Return Value" row after a step out;
`waitFor` and gdb-remote starts from the UI (the client has them; no run.json key or
dialog asks for them yet).

### Lane cargo

Phase 1 done (2026-12-01): `crates/weep-cargo`, gpui-free, depending on serde and serde_json only
(tempfile for tests). Nothing was taken from openidea; the lcov parser and the metadata reading
are WEEP's own. `cargo test -p weep-cargo`: 17 unit tests, 13 integration tests (12 run real tools).

**Modules.**
- `command`: `CargoCommand` (program, args, cwd, env: the fields of `weep_run::Command`, so the
  app converts one in a line), `output()` to run one to the end, `find_on_path`.
- `job`: `Job<T>`, a worker thread whose result comes through a channel and a `wake` callback,
  then `poll()` (as `Run` and the LSP client deliver).
- `metadata`: `cargo metadata --format-version 1 --no-deps` as `Workspace` (root, target dir, member
  `Package`s with `Target`s: kind, src path, `required-features`; `features` as written plus
  cargo's implicit ones; direct `Dependency`s with kind, rename, optional, default features,
  features, path). `load(dir, wake) -> Job`, `load_blocking`, `member_of`, `package_of_file`,
  `target_of_file`. `run_target` / `test_target` give a row's `TargetRun` (name as rust-analyzer
  labels runnables, `cargo_args`, working dir = workspace root, `debug`) for the in-memory
  `RunConfig` that `run_icons.rs` builds: bin and example `run --package p --bin|--example n`, lib
  and proc-macro `build --lib`, test `test --test n`, bench `bench --bench n`, build script none;
  required features are added to the package's chosen ones.
- `features`: `FeatureState` (per package: default features on or off, the ticked features),
  `resolve` (what is on and every reason: ticked, default, listed by a feature, asked for by
  another member's dependency or feature; `dep:`, `x/f`, weak `x?/f`, implicit features; members
  unified as a `--workspace --all-targets` build: normal and dev dependencies, not build ones),
  `rows` (a checkbox per feature, `default` first, with `can_toggle`), `toggle` (refused with the
  reason when something else keeps it on), `all_features`, `no_default_features`, `reset`,
  `package_args` (one package), `workspace_args` (exact, `package/feature`), `to_rust_analyzer` /
  `from_rust_analyzer` (Fleet's `rust-analyzer.cargo.features` and `.noDefaultFeatures`).
- `messages`: `parse_line` (compiler-message, compiler-artifact with its features and executable,
  build-script-executed, build-finished, other reasons, text), `Diagnostic` with spans (bytes,
  lines, char columns, the lines' text, macro expansions), children, rendered; `fixes()` /
  `machine_applicable_fixes()`: one `Fix` per child with replacements, the weakest applicability
  of its parts; `Fix::changes_in(file, text)` (char-range `TextChange`s, the shape of
  `weep_lsp::edits::TextChange`), `file_changes`, `apply_to_files`; `BuildLog` (deduplicated
  diagnostics, error and warning counts, grouped by package then file); `strip_ansi` (also OSC 8).
- `coverage`: `detect(&Lookup) -> Tools` (rustc's LLVM version; `llvm-cov` and `llvm-profdata` from
  `LLVM_COV`/`LLVM_PROFDATA`, the toolchain's `llvm-tools`, `PATH`, or `PATH`'s `llvm-cov-<major>`,
  each checked for rustc's LLVM major; `cargo-llvm-cov` on `PATH` or in `$CARGO_HOME/bin`),
  `route()` (cargo llvm-cov, else bare, else a `CoverageError` that says what to install or set),
  `Tools::cargo_llvm_cov` (the command), `BarePlan` (test command with `-C instrument-coverage`
  into `<target>/weep-coverage`, profiles there, merge and export commands, `finish()`),
  `parse_lcov` -> `Report` of `FileCoverage` (line hits, `BRDA` branches, functions;
  records of one file merged), `summary`/`totals` with `Count::percent`, `row_status` for the
  gutter (covered, partial, not covered).

**Verified against real tools** (cargo and rustc 1.95.0, LLVM 21.1.8, fixtures in temp dirs with
path dependencies only):
- metadata: the shape of `--no-deps` output, targets and kinds, `required-features`, implicit
  features (cargo 1.95 lists them itself), renamed and dev dependencies, no lockfile written, the
  error text of a broken manifest; every `TargetRun` is run by cargo and succeeds, and the example
  without its required feature fails as cargo says.
- features: for eight states (defaults, cross-member `x/f`, weak features on and off, an
  implicit feature, no defaults, all), `resolve` equals the features cargo reports on each
  member's artifact under `cargo check --workspace --all-targets` with `workspace_args`, and with
  the flags rust-analyzer's check passes for `to_rust_analyzer`'s output; the settings read back
  to the same features. cargo rejects `package/feature` for a package a command does not select
  (`-p other`, or run inside another member's directory).
- messages: both formats from real builds (warnings on lines with `é` and `😀`, a file with CRLF
  and a BOM, an E0308 error); rustc's byte offsets count the BOM and CRs, its columns are 1-based
  chars without them; every machine-applicable fix applied in a loop until the build is clean,
  with CRLF and the BOM kept; stale fixes refused (lines moved, a line changed, the bytes before
  shifted, the file gone).
- coverage: the bare route end to end (`llvm-cov` and `llvm-profdata` 21.1.8 are on `PATH` here,
  contrary to the note above); `cargo llvm-cov` 0.8.7 end to end inside
  `nix-shell -p cargo-llvm-cov` (that test skips, saying so, without it). The lcov in
  `tests/data/` was recorded from that run. Branch records (`BRDA`) and lcov 2's `FN` with an end
  line are tested on hand-written lcov only: branch coverage needs a nightly rustc.

**Decisions the plan left open.**
- Features per workspace: the state is per package, as the UI needs; rust-analyzer takes one list.
  Its check (`cargo check --workspace`) honours `package/feature`, but its runnables keep only the
  plain names the package has (rust-analyzer's `target_spec.rs`), and with
  `noDefaultFeatures` every member loses its defaults. So `to_rust_analyzer` writes a plain name
  when it means exactly the packages that ticked it, `package/feature` otherwise, and when any
  package turns its defaults off it sets `noDefaultFeatures` and names `default` for those that keep
  theirs. What run icons will then build differently is returned as `caveats` for the UI to show.
  With `rust-analyzer.check.workspace = false` (not the default) cargo rejects qualified names on a
  per-package check: not handled.
- A feature kept on by something else (another feature, the defaults, a member depending on the
  package) cannot be unticked; the row says why. Unticking one that only `default` enables means
  turning `default` off first (no "defaults but one" shortcut).
- Metadata runs with `--no-deps`: the Cargo tool lists members and what they declare, not the
  resolved graph, so it never writes a lockfile or touches the network. `default_member` reflects
  the directory `cargo metadata` ran in: load it from the workspace root.
- A fix is placed by rustc's lines and char columns and checked against the lines' text it
  carries, so it applies to an open document's LF text as to the file; on disk the byte offsets
  must agree too. Overlapping fixes of different diagnostics are not merged: apply one, rebuild.
- Coverage builds into `<target>/weep-coverage` so the normal build is not invalidated. Doctests
  are not covered.
- `weep-cargo` does not depend on `weep-run` (in flight). Duplication to merge later:
  `messages::Artifact` reads what `weep_run::cargo::Artifact` reads (and `features`, `fresh`,
  `filenames`); `CargoCommand` has `weep_run::Command`'s fields.

**What the app side needs (phase 2).**
- Cargo tool: `metadata::load` from the workspace root on open, on refresh and after a
  `Cargo.toml` save; tree = packages > targets (`sorted_targets`), features as checkboxes from
  `FeatureState::rows`; double-click = `run_target` turned into a `RunConfig` (`type: cargo`,
  `cargoArgs`, `workingDir`) and run through the run tool; Debug where `debug` is set.
- The feature state must be kept somewhere (layout.json per workspace, or derived from the
  settings with `from_rust_analyzer`) and written to `rust-analyzer.cargo.features` and
  `rust-analyzer.cargo.noDefaultFeatures` with `to_rust_analyzer` (keys removed when
  `is_default`), then rust-analyzer restarted or told about the configuration change; caveats
  shown under the list.
- Build output: run cargo with `--message-format=json-diagnostic-rendered-ansi`, feed stdout lines
  to `BuildLog::push`, show `rendered` (ANSI) per diagnostic, and an "Apply fix" on each
  `machine_applicable_fixes()`: an open document takes `changes_in(file, its text)` through its
  cursor as one undo step, a closed file `apply_to_files(workspace root)`. `file_name` is relative
  to the workspace root.
- Coverage: `coverage::detect` in a `Job`; show `route()`'s error as the empty state; run
  `cargo_llvm_cov` or the bare plan's `test_command` in the run tool, then `finish()` (or
  `parse_lcov` of the file) in a `Job`; the table from `Report::files` with `summary()` and
  `totals()`, gutter stripes from `row_status`.

**Requests.** None open (see phase 2's edits outside the lane's files below).

#### Phase 2 (2026-12-01): the app side

Done in `cargo_tool.rs`, `coverage.rs`, `workspace/cargo.rs`, `run_tool.rs`, with additions to
`weep-cargo` (`FeatureState::to_json`/`from_json`, `messages::with_json_messages`,
`workspace_root_of`, `Fix::file_change`, `coverage::test_args`, `run_blocking`, `Outcome`).

- **Cargo tool.** `cargo metadata --no-deps` on the background executor when the workspace
  opens with a root `Cargo.toml`, on `weep/cargo/refresh` (and the tool's Refresh), and when an
  open `Cargo.toml` is saved (the workspace observes itself and subscribes to each such
  document's `Saved`). Tree from `cargo_tool::tree_rows` (tested): packages > targets by kind >
  a Features group of check boxes from `FeatureState::rows`, a locked one dimmed with its
  reason. A target's row (double click, Enter, its Run and Debug buttons, its right-click
  menu) becomes a `type: cargo` `RunConfig` (`workspace::cargo::run_config`) and goes through
  `run_generated` / `debug_generated`, the run icons' path; so the tests lane's `run_as_tests`
  takes a test target's run (seen: it opened the Tests tool). The "⋯" menu holds the presets.
- **Features.** Kept per workspace in `layout.json` under `cargoFeatures`. A change writes
  `rust-analyzer.cargo.features` / `.noDefaultFeatures` with `settings::set_value` (only keys
  that differ, `settings_writes`, tested) and calls `rust_analyzer_config_changed`, **a stub
  until the lsp lane fills it**: until then rust-analyzer reads the new keys only when it
  restarts. A workspace with no saved choice shows what the settings say
  (`from_rust_analyzer`) and writes nothing; one whose saved choice differs from the settings
  writes them when its packages are read. WEEP's settings are not per workspace, so the last
  workspace to change them or to open with its own choice sets them for every window: an
  honest limit until there is a workspace settings file. The caveats show under the list.
  **Settled in M10 (leftovers lane):** a change now writes the two keys into the workspace's
  `.fleet/settings.json` (`settings::set_workspace_value`; `workspace_writes`, tested: only
  keys that differ from what the user's settings give, and a key taken out again when the
  choice comes back to the user's value). The server's configuration, at start and on a
  change, comes from `settings::for_root`, so the user's own values are the fallback. On open
  the choice comes from the workspace's keys; `layout.json`'s `cargoFeatures` stays only for
  the per-package detail the two keys cannot hold (one package without its defaults) and is
  used while it agrees with them. Seen with two WEEP processes on one config folder: ticking
  `extra` in `feat-a` wrote `"rust-analyzer.cargo.features": "all"` to `feat-a/.fleet/settings.json`
  and nothing to WEEP's file; `feat-a`'s rust-analyzer then ran `cargo check ... --all-features`
  on save, `feat-b`'s ran it without.
- **Coverage.** `weep/coverage/run` covers the run icon's configuration at the caret when it
  tests, else the last run icon run when it tested, else `cargo test --workspace`; `detect`
  and `run_blocking` on the background executor (no live output: the tool says it runs, then
  shows the result, or the tests' failure over the table, or why it cannot run as the empty
  tool); the report into `CoverageStore` (`store_files`, tested: 0-based lines, a line with an
  untaken branch partial) and the table (`coverage::table`, tested) with totals; a row opens
  its file at the first missed line. `weep/coverage/clear` clears both.
- **Apply fix.** A `cargo` row whose subcommand compiles runs with
  `--message-format=json-diagnostic-rendered-ansi` added after the subcommand; the run tool
  prints each diagnostic's `rendered` (ANSI stripped, deduplicated) where cargo would, hides
  the other JSON lines, and adds a fix row per machine-applicable suggestion. A click or
  `weep/run/apply-fix` (the first offered fix in the shown run tab, else the latest tab's)
  emits `RunViewEvent::ApplyFix`; `apply_compiler_fix` places every part first (an open
  document in its buffer text, a closed file on disk with rustc's byte offsets checked too),
  writes closed files, edits open ones through their editor (`replace_ranges_in_place`, one
  undo step), and answers the tab, which shows "Fix applied" or "Fix not applied: why" (also
  a notification). The tab's header keeps the configured command line.
- **Both skins** (`docs/tui-skin.md`, Rust tools). Estimates in `docs/fleet-probe.md`, "M9:
  the Cargo tool, the Coverage tool, apply fix". No new size, icon or action.

**Edits outside the lane's files**, each narrow: `workspace/runs.rs`, the one `ApplyFix` arm in
`add_run_tab` (granted); `layout.rs`, `cargoFeatures` kept with the breakpoints when the entry is
saved, and `load_cargo_features` / `save_cargo_features` (not a listed shared file; nobody's
lane); `crates/weep/Cargo.toml`, the `weep-cargo` dependency line. The list keys of both tools
are bound once from the tools themselves (`cargo_tool::bind_keys_once`) to leave `main.rs` alone.

**Looked at** on display `:94` in both skins (see `docs/fleet-probe.md` for the list).

**Light theme** (M10, 2026-12-02, both skins): the Cargo tool unfolded with its feature check
boxes (the locked ones at half opacity) and a target's Run on hover, a bin run's output with
its "Apply fix" row, a coverage run's table with the stripes. Nothing to fix. Seen on the way,
not the light theme's: with cargo-llvm-cov on `PATH` a run whose tests fail ends in "Coverage
cannot run" (cargo llvm-cov stops at the failing test and writes no report), where the bare
route gives the table with "Tests failed; the table covers what ran."; and a workspace opened
through a path with `..` in it gets no stripes and absolute folders in the table (the report's
paths are cargo's resolved ones, the workspace root is kept as typed).

**Left.** Live output of a coverage run (it would need a run tab of its own: `add_run_tab` is
private to `runs.rs`); a per-workspace settings file for the feature keys; "defaults but one"
for a feature only `default` enables; refreshing on a `Cargo.toml` changed outside WEEP; the
light theme; Debug started from the tool on a machine with lldb-dap.

### Lane crates

Phase 1 done 2026-12-01: `crates/weep-crates` (no gpui, 36 tests), plus its member line and
the `semver` and `ureq` lines in the root `Cargo.toml`. Nothing taken from openidea
(`crates/ide-workspace/src/dependencies/cargo.rs` was read; it parses with `toml_edit` and
gives nothing on a broken file, which settled the parser question below).

**What it gives** (every position a char offset):

- `Manifest::parse(text)`: each dependency in `[dependencies]`, `[dev-dependencies]`,
  `[build-dependencies]` (and the `_` spellings), `[target.'..'.dependencies]` and
  `[workspace.dependencies]`, in every spelling (`foo = "1"`, inline table,
  `[dependencies.foo]`, `foo.version = ".."`, `dependencies.foo` at the top). Per entry: the
  section, the key and its range, `package`, the version text with its content and literal
  ranges, `features` with each item's range, the source (registry, path, git,
  `workspace = true`), `optional`, `default-features`, the spelling, the whole entry's range.
  `Dependency::crate_name()`, `on_crates_io()`.
- `context(text, caret)`: `Header`, `DependencyName`, `DependencyKey`, `Version`, `Feature`
  (with the features already listed) or `Key`, each with the prefix typed, the range a
  candidate replaces and whether the caret is inside quotes already.
- `index`: the sparse index's paths, its lines as `CrateInfo`/`Release` (features and
  `features2` merged, plus each optional dependency's implicit feature; lines of an unknown
  `v` skipped as cargo skips them), and cargo's own cache (`$CARGO_HOME/registry/index/*/.cache`,
  its binary format read, never written): one crate's versions and every cached name.
- `Registry::crate_info(name, Network)` and `Registry::search(query, limit, Network)`:
  blocking calls for the background executor. Memory cache (256 crates), then one file per
  crate under the directory the caller passes, used without asking for `ttl` (30 min), then
  revalidated with `If-None-Match`/`If-Modified-Since`; 404/410/451 is "no such crate" and is
  cached too. On a failed request a stale entry or cargo's cache answers. 10 s timeout per
  request. `Network::Off` (the default) sends nothing and answers from WEEP's cache or
  cargo's; `Origin` says which.
- `versions`: `CrateInfo::latest` (newest non-yanked stable, else newest pre-release),
  `latest_matching(req)`, `check(req, info)` (`Problem::{Invalid, NoMatch, OnlyYanked,
  Outdated}`), `version_candidates` (newest first, keeps a typed operator),
  `feature_candidates`, `release_for`, `bumped`/`bump` (the edit to the latest, keeping the
  requirement's operator and precision: `"0.4"` becomes `"1.0"`).
- `name_candidates(typed, local, hits, limit)`: cargo's cached names and search hits merged,
  `-` and `_` alike.
- `Lockfile::parse(text).resolved(crate, req)`: the version `Cargo.lock` resolved, for the
  hint `0.4.8, latest: 1.0.19` that RustRover draws.

**Choices.**

- *Parser: WEEP's own tolerant reader* (`src/toml.rs`, ~600 lines). TOML is line-shaped, so a
  damaged statement is cut at its line's end and the next line reads normally; only arrays
  and `"""` strings may span lines, and an unclosed array stops at the next header or `key =`
  line. tree-sitter-toml-ng was tried first: its recovery reaches across lines (`serde = "1.0`
  followed by `tokio = "1"` read as `serde = "1"` with tokio gone; an unclosed
  `features = ["de` swallowed every later section). `toml_edit` is exact on valid text and
  gives nothing on broken text, which is what a manifest is while it is being typed.
- *Requirement matching: the `semver` crate*, which is what cargo matches with (caret default,
  pre-release rules). Yanked versions are never offered or picked, as in a fresh resolve.
- *Name completion: cargo's cache always, crates.io's search API when lookups are on.* The
  sparse index cannot search, and probing it per prefix is not a search. Cargo's cache lists
  what this machine already builds with (1708 names here) and needs no network. The web API
  (`/api/v1/crates?q=`) ranks by relevance and gives the descriptions RustRover shows; its
  crawler policy asks for at most one request a second, which `search` enforces (and the app
  should debounce typing). Its policy also asks for contact details in the User-Agent; WEEP
  sends `weep/<version>` and nothing else, and crates.io answered that.
- *HTTP: `ureq` 3* (blocking, no async runtime, rustls with ring and webpki-roots, gzip).

**New dependencies**: `semver` (MIT/Apache-2.0, already in the lock); `ureq` (MIT/Apache-2.0)
bringing `rustls` (Apache-2.0/ISC/MIT), `ring` (Apache-2.0 AND ISC), `rustls-webpki` and
`untrusted` (ISC), `webpki-roots` (CDLA-Permissive-2.0), `subtle` (BSD-3-Clause),
`flate2` and the rest MIT/Apache. No GPL in `cargo tree -p weep-crates`.

**Verified**: tests use recorded index lines (`semver`'s, from cargo's cache) and a local HTTP
server started in the test; none touches the network or the real `~/.cargo`. By hand, once,
on 2026-12-01: `crate_info("semver", On)` against index.crates.io (66 releases, 21 yanked,
latest 1.0.28 with `rust_version` 1.68; the ETag matched cargo's cached copy, so the format is
the recorded one), and one `search("semver", 3, On)` (semver, cargo-semver-checks,
lenient_semver).

#### Phase 2 (the app), 2026-12-01

Built in `workspace/manifest.rs` (the only app file touched), plus one line
`weep-crates.workspace = true` in `crates/weep/Cargo.toml`, and two more gpui-free modules in
the crate: `survey` (a manifest's hints and findings with their fixes) and `complete` (the
items for each context). 42 tests in `weep-crates`, 6 in `workspace::manifest`.

- **Hints and warnings.** Each manifest document is watched (`manifest_document_opened`). On
  open and 400 ms after the last change or a save, a background survey runs: first from the
  caches only, then, while `weep.cargo.registryLookups` is true, again with the network. Per
  crates.io dependency, a hint after the version string: the version the nearest `Cargo.lock`
  (beside the manifest or above it) resolved, and `, latest: X` when the requirement does not
  reach the latest (`0.4.8, latest: 1.0.19`); without a lock entry, the newest the requirement
  accepts. Findings become the document's problems, the parser's errors kept beside them: a
  warning on an outdated requirement (with the fix "Update version to X", which keeps the
  requirement's spelling), on one no version matches (with the same fix), on one only yanked
  versions match, on a crate the index does not have (only from an index answer, never from
  cargo's cache missing it); an error on a requirement that does not parse. A string still
  being typed (unclosed or empty) is left alone. Hints follow `editor.showInlayHints` as the
  editor draws them; when Smart Mode going off clears every document's server state, the
  manifest's hints and problems are worked out again.
- **Completion** in the editor's popup (`manifest_editor_created` turns it on with the
  triggers `"` `.` `-` `[` `,`, whatever Smart Mode's state): crate names (cargo's cached
  names; plus a crates.io search 300 ms after typing stops, while lookups are on, with the
  descriptions as grey detail); accepting a name as a new key inserts `name = "|"` and asks for
  the versions at once; versions newest first (a typed `^`, `~`, `=` kept); features of the
  version the requirement selects, without those listed; a dependency's keys (`version = "|"`,
  `features = [|]`, ..); table headers; `[package]` and `[workspace]` keys. Lookups for a
  completion run on the background executor; a slower answer to an older request is dropped.
- **The fix** applies from the problem card's row (the editor's `ProblemFixes` /
  `ApplyProblemFix` events, answered by this module's own subscription to the manifest's
  views) as one undo step, the caret staying where it was.
- **The network.** `network(settings)` is `On` only with `weep.cargo.registryLookups: true`.
  The test `nothing_is_sent_with_lookups_off` runs a survey and every lookup kind with the
  default settings against a listener standing in for crates.io and sees no connection. With
  lookups off everything above works from cargo's cache under `$CARGO_HOME` (read, never
  written) and WEEP's own cache of earlier answers.
- **WEEP's cache folder** (new): `weep/crates-io` under `$XDG_CACHE_HOME` (else `~/.cache`),
  `~/Library/Caches` on macOS, `%LOCALAPPDATA%` on Windows. Nothing else in WEEP had a cache
  folder yet.

**Looked at** (debug build on Xvfb `:95`, scratch config and XDG folders, lookups off, a
fixture with `itoa = "0.4"`, `semver = "0.9"`, `serde`, `regex`, `anyhow` and a hand-written
lock): in both skins the hints (`0.4.8, latest: 1.0.19`, `1.0.200`, `1.13.2`, `1.0.105` from
cargo's cache), the yellow underlines and the editor lane's line-end messages; Ctrl+E's card
with "Update version to 1.0.19", whose click made it `itoa = "1.0"  1.0.19`; `reg` listing
regex, regalloc2, regex-lite..; Enter giving `regex = "|"` with 1.13.2, 1.13.1, .. open;
tokio's features after `features = ["`; `version = ""` after `log = { ver` + Ctrl+Space;
`[bu` offering `build-dependencies`. Not looked at on a screen: lookups on (the network path
is tested against a local server only), the light theme, macOS and Windows.

**Light theme** (M10, 2026-12-02, both skins, lookups off): the version hints, the outdated
warnings and their card with "Update version to …", name completion (`reg`) and version
completion. The outdated warning's note took the warning note's fix ("Light-theme pass").

**Requests**

- *lsp lane*, `workspace/smart.rs`: (1) in `apply_primary_quick_fix`, first thing after
  taking the editor: `if self.manifest_primary_fix(&editor, cx) { return; }` (the function
  exists, `#[allow(dead_code)]` until then): Shift+Alt+Enter on an outdated version does
  nothing today. (2) in `on_smart_editor_event`, an arm before `ResolveCompletion`:
  `EditorEvent::ResolveCompletion(_) if self.manifest_owns(editor) => {}`. Today a manifest's
  popup with the documentation pane open would be handed the last server completion's
  documentation for the same index (`smart.completion_items` is not per view). The other
  events are harmless for a manifest (no server is located for TOML).
- *editor lane*, `editor/smart.rs`: the problem card keeps its fixes by problem index
  (`fixes_for`), so after the problems change (a fix applied, an edit) the card at the same
  index shows the previous problem's fixes. Seen: after "Update version to 1.0.19" the card
  showed semver's warning with itoa's row. Asking again when the document's problems change
  (or keying by range and message) fixes it for servers too. Until then this module clears the
  row after applying a fix.

**Left**: `[features]` values (`"serde/derive"`), `workspace = true` entries resolved against
the workspace manifest, a crate's documentation link and the full description in the docs
pane, unused-dependency and unknown-key checks, other registries, a Settings row for
`weep.cargo.registryLookups`. A duplicated key (two `regex` lines) is read as one dependency.

### Lane editor (phase 2)

Built 2026-12-01 in `editor.rs`, `editor/annotate.rs` (new), `editor/expansion.rs`,
`editor/smart.rs`, `document.rs`, `annotations.rs`, plus the Settings rows
(`settings_schema.rs`), two sizes (`theme.rs`) and three icons. Everything drawn is behind
its setting and off in a bare view (a preview). The logic is in plain functions with tests
(`editor::annotate`: 4, `editor::expansion`: 3, `annotations`: 5).

**1. Problems at line ends** (`weep.editor.showInlineProblems`). After a row's last glyph,
two cells on: the worst problem that starts on the row (the first of equals), its message's
first line, in the problem's underline colour. Cut with `…` at the view's right edge, never
wrapped; with less than six cells of room nothing is drawn (so a line that already reaches
the edge shows none). A soft-wrapped row carries it on its last display row; a folded
block's head after the block's tail; rows hidden in a fold show none. It is painted after
the text and takes no part in the display map, so the caret and selection are unaffected.
The source is `Document::problems`: nothing for a lane to do.

**2. Related spans** (same setting). A `SpanLabel`'s range gets a thin underline in its
severity's colour (half the problem underline's thickness; dotted on the tui grid) and its
text joins the row's line-end notes after the problem's, two cells apart. The lsp lane
fills them with `Document::set_span_labels`. Not drawn: a connector from the span to its
problem (`SpanLabel::primary` is carried but unused), and labels of spans in other files.
`Document::set_line_messages` joins the same row of notes.

**3. Gutter marks** (`weep.editor.showGutterMarks`). One per row, in the run icon's place
and so instead of the line number, as Fleet's run icon is: an arrow down from a ring
(implemented), an arrow up from one (implementing), a loop (recursive); `↓ ↑ ∞` in the tui
skin's first cell. A row with a run icon shows the run icon and no mark; a breakpoint
hides the mark. Of several marks on a row the first kind in `MarkKind`'s order shows.
Hover says `GutterMark::tooltip`; a click emits `EditorEvent::GutterMark { mark, anchor }`
with the anchor a run icon's menu gets, and does not toggle a breakpoint there.

**4. Coverage stripes** (`weep.coverage.showInGutter`). A 2.67 px bar at the gutter's right
edge, 2 px before the text; the right third of the line-status cell on the tui grid. Green
covered, yellow partial, red missed. **The choice for a changed buffer: the stripes follow
edits.** When a run arrives the document takes its lines only if the buffer holds the
saved text (not dirty, not changed on disk); otherwise it shows none until the next run.
After that each line is kept by its end offset and its trimmed text
(`annotations::CoverageAnchors`): lines above or below being added or removed move it; a
line whose own text changes loses its stripe (what is there is not what ran) and gets it
back on undo; once the edit log no longer reaches back, none. The cargo lane only calls
`CoverageStore::set` / `clear`; the views repaint by observing the store.

**5. Macro expansion popup** (`EditorView::show_macro_expansion`). In the documentation
popup's frame, under the call (above without room): a title row "Expansion of name!" with
"1-13 of 44" when it scrolls, a separator, the expansion highlighted as Rust by
tree-sitter, a line a row, long lines cut at the frame. Scrolls by rows: the wheel over
it, Up, Down, Page Up, Page Down. Escape, an edit or a click in the text closes it. A box
on the grid in the tui skin, the title in its top edge.

**Seen on a screen** (virtual display, 1300x820, a debug build of this lane's files over the
skeleton's state of the others, fed by a scratch-only stand-in for
`workspace/smart/marks.rs`): all five in both skins, dark theme; the line-end notes, marks
and stripes also in the light theme and with soft wrap on. Real rust-analyzer diagnostics
gave the problems; the labels, marks, coverage and expansion were set by hand through the
documented calls. The mark's tooltip and click, the popup's wheel and Page Down, and a
folded block were exercised. Then once in the real tree's build (Fleet skin), with the lsp
lane's own feed: its implementation marks and a related span's label ("expected due to
this", underlined, after "mismatched types") drew as above.

**Light theme** (M10, 2026-12-02, both skins, the real lanes' feeds): marks, recursion mark,
stripes from a real coverage run, error notes and related labels, the expansion of `vec!`.
Fixed: a warning's note was `problem.warning`'s underline colour, `#CD984D` in Fleet's light
theme, 2.6:1 on the white island; it is now the terminal's yellow text
(`terminal.ansiColors.foreground.ansiYellow`, `#81712F`, 4.8:1; in the dark themes `#FAD075`
for `#FACB66`). The expansion popup's title separator (`popup.separator`) is as faint in light
as in dark: Fleet's own values, left.

**State** (real tree, 2026-12-01): `cargo check -p weep` passes, clippy has no warning in
this lane's files, `cargo test -p weep` 321 passed, `cargo fmt -p weep --check` differs
only in another lane's file.

**Estimates** (`docs/fleet-probe.md`, "M9, the editor's annotations"): every form and
colour above; `COVERAGE_STRIPE_X`, `COVERAGE_STRIPE_WIDTH`; the Settings rows' labels.

**Left.**
- The connector between a related span and its problem; labels for other files.
- A folded head does not summarise the problems hidden under it.
- No tooltip on a coverage stripe (hits are carried in `LineCoverage`, unused here).
- A mark and a run icon on one row: only the run icon shows.
- Not looked at: recursion marks and coverage from the real lanes (the lsp lane's feed
  gave implementation marks and a related label; no recursion mark came for the fixture's
  `fact`, and no coverage run was made), the popup from a real `expandMacro`, macOS and
  Windows.
- `#[allow(dead_code)]` stays on what only other lanes call: `Document::set_span_labels`,
  `set_gutter_marks`, `set_line_messages`, `EditorView::show_macro_expansion`, and in
  `annotations.rs` `CoverageStore::{global, set, files, is_empty}`,
  `FileCoverage::{line, totals}`, `Layer::is_empty`. The lane that starts calling one
  removes its line (the narrow edit is allowed).

**Served requests.** tests: `weep_run::testing::helper_main` is called first thing in
`main` (`main.rs`).

### Closing pass (2026-12-02)

One pass over the whole tree after every lane had reported. It supersedes the "Requests"
and the matching "Left" lines above where it says served.

**Served.**
- dap: `weep.debugger.skipStdlibInStepping` and `weep.debugger.skipDependenciesInStepping`
  have typed accessors (`weep-settings`), `debugger.rs` reads them through those, both have
  Settings rows (Tools, Run and Debug) and rows in "Ids of WEEP's own".
- crates: the Settings row for `weep.cargo.registryLookups` was there (Tools, Run and Debug);
  its words now say that turning it on sends the crate names to crates.io. The problem
  card keeps its fixes by the problem itself (`FixKey` in `editor/smart.rs`: index, range
  and message) and asks again when that changes, for servers and manifests alike; the
  manifest module's workaround is gone.
- tests: `run/rerun` and `run/stop` go to the Tests tool while it has the keyboard, or
  while a panel shows it and no run tab is the shown one (`run_target` in
  `workspace/runs.rs`, tested); `stop-run-configurations` stops its run too. A quit stops a
  test run with the run tabs (`stop_runs`), and so does closing its window. There is no
  question to ask as for run tabs: `workspace/closing` asks about unsaved files only and has
  never asked about a running run.
- lsp: turning `weep.editor.showGutterMarks` on asks for the open files' marks at once
  (`watch_gutter_marks` in `workspace/smart/marks.rs`).
- Every `#[allow(dead_code)]` M9 added is gone. What they covered and nothing used was
  removed with them: `LineMessage` and `Document::set_line_messages` (no lane had a message
  that was not a problem), `Layer::is_empty`, `FileCoverage::line`, `CoverageStore::is_empty`,
  the tools' unused `root` fields, `DebugToolsState`, `last_test_configuration`.
- `layout.rs`: the cargo lane's `cargoFeatures` edit follows the breakpoints' pattern and
  stays; its comments were brought in line and the kept-keys test covers it.
- The display recipe names the scratch folder after the lane.

**Found and fixed while verifying.**
- A test started from a source file's run icon showed "No output" for a failed test, and
  so no assert comparison: rust-analyzer ends its runnables in `--nocapture`, which makes
  libtest print a panic to the console instead of handing it to the test. The Tests tool's
  command now drops `--nocapture` / `--no-capture` (`captured` in `workspace/tests.rs`,
  tested); the debug command keeps the row's own arguments.
- The macro expansion popup was as narrow as the room right of the call; it now keeps its
  width and moves left.
- `weep-lsp`'s `flycheck_against_rust_analyzer` failed once in a full run: on a warm cache a
  check's end is polled with its begin, and the test asserted "running" after reading only
  the begin. It now accepts an end already polled.
- Three clippy warnings (two large enum variants boxed, a test module renamed).

**Not built.** The gutter's run icon showing a test's last result: it needs the tests'
lines per file from the tool, a state per icon through `run_icons.rs`, and new marks in both
skins; not cheap, left.

**State.** `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets` no
warning; `cargo test --workspace` 781 passed, 0 failed, 0 ignored, with lldb-dap 21.1.8 on
`PATH` (the 19 lldb tests ran) and scratch config folders.

**Seen** on the virtual display, the real tree's build, both skins, two small crates: a
borrow error with its message at the line's end and the labels of its related spans; the
implementation and recursion marks; a test module run from its run icon in the Tests tool
(1 failed, 2 passed, the failed test's panic in the output pane); the Cargo tool; a coverage
run with the table and the stripes; `weep/expand-macro` on `vec!`; Call Hierarchy on a
recursive function.

**Looks wrong, left.**
- A note at the end of the first row runs under the problems badge in the Fleet skin (the
  badge lies over the text's top right corner, as it always has over long first lines).
- The Tests tool shows `0 ms` for every test of a run whose total it reports.
- In the tui skin a panel's tab row does not scroll (seen in the skeleton pass).


### Light-theme pass (M10, 2026-12-02)

Every M9 surface in `--theme light`, in both skins, on a virtual display (a debug build,
scratch config, a two-package workspace with a trait, a recursive function, failing tests, a
borrow error in an example and a cargo bin with threads; nixpkgs' lldb-dap for the debugger;
the crates lane's `Cargo.toml` fixture with lookups off). Then the shared paths again in dark,
and a sample in `dark_purple`, the third bundled theme.

**Seen in light, both skins**: line-end notes (error, warning) and related-span labels;
implemented, implementing and recursion marks; coverage stripes; the macro expansion popup;
Tests (tree, a failed test's output, the comparison diff tab); Call Hierarchy; Cargo
(packages, targets, feature check boxes); Coverage (the table); Memory, Disassembly,
Parallel Stacks; a data breakpoint in the Breakpoints tool and its stop; the linter's status
item and menu; "Apply fix" in a cargo run's output; `Cargo.toml` hints, outdated warnings and
completion; the step filter's Settings rows. **Not seen**: the linter's `checking <crate>`
text (the check ends first), the partial-coverage stripe (the fixture had no partly run
line), the step filter's effect (tested against lldb-dap, as before).

Every colour these surfaces paint comes from a theme key; there is no hard-coded colour, no
dark-only icon (the icons are one-colour masks), and no key the light theme lacks that dark
has. (19 keys `theme.rs` reads are in none of the bundled themes although Fleet's own files
have them: `make-weep-themes.py` keeps colours by prefix and attributes by list, and
`button.dangerous.*`, `button.warning.*`, `dragAndDrop.*`, `editor.rename.*`,
`parameterInfo.match.text`, `problem.warning.weak`, `scrollToBottom.*`,
`settings.modified.indicator` and `toast.*` fall outside both, so their fallbacks show in
every theme. None is an M9 surface's; left for whoever owns those surfaces, since adding them
changes the dark look too.) Two defects, both fixed at the cause:

- **A warning's note at a line's end** (`editor/annotate.rs`, `note_color`) was drawn in
  `problem.warning`'s underline colour. Fleet's light theme sets it to `#CD984D`, a colour
  for a 2 px line: 2.6:1 as text on the white island. It is now
  `terminal.ansiColors.foreground.ansiYellow`, Fleet's yellow for text on each theme's
  background: `#81712F` in light (4.8:1); `#FAD075` in dark and dark purple, beside the
  `#FACB66` it replaces. It reaches `Cargo.toml`'s outdated warnings too. Errors, weak
  warnings and infos keep their underline colours (4.7:1, 4.0:1, 4.0:1 on white).
- **The secondary tints of Memory, Disassembly and Parallel Stacks never showed, in any
  theme** (`memory_tool.rs`, `styled`). gpui blends a highlight's colour over the text's own,
  and the keys used (`editor.lineNumber.default`, `text.secondary`, `text.disabled`) are
  translucent in every bundled theme, so each came out as `text.primary`. Each tint is now
  laid over `island.background` first, as `find.rs` and `search_tool.rs` already lay
  `inputField.background`. Seen after in light and dark, both skins: addresses, the bytes,
  source rows, library frames and places in their tints; the changed bytes'
  `editor.gitDiff.text.modified` (opaque) were never affected.

**Dark purple** (both skins, a sample: the editor's marks and notes, Cargo, Tests' empty
tool): nothing wrong. Its file has no `icon.primary` or `icon.secondary`, so icons take the
fallbacks (`text.primary`, `#7A7F86`); they read well on its background.

**Seen and not the light theme's** (left): cargo-llvm-cov's route ends in "Coverage cannot
run" when a test fails (see the cargo lane); a workspace opened through a path with `..` gets
no coverage stripes; the tui Call Hierarchy leaves out "2 calls"; the Debug tool still shows
the legacy `::h<hash>` that Parallel Stacks strips; of the keys above,
`problem.warning.weak` touches the notes: weak warnings take the fallback `#7A7F86`, where
Fleet has `Neutral_130` (`#C3C5C9`, 1.7:1 on white, too pale for a note) in light and
`Neutral_80` in dark, so adding it wants the note on another key, as the warning's is.
