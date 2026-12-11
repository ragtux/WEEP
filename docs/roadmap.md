# Roadmap: a Fleet base, then the JetBrains IDEs' tools

Revised 2026-12-02 (M10 recorded). WEEP has one goal in two phases.

**The goal.** One native program a developer can stay in for many languages:
Fleet's editor and frame, with the tools the other JetBrains IDEs give each
language added to it, so that the work RustRover, CLion, GoLand, PyCharm,
WebStorm, IntelliJ IDEA, Rider and DataGrip are each opened for can be done
in one window.

**Phase 1, the Fleet base (M0 to M8, built; closed by M10, which measured it against Fleet once more).** A faithful clone of JetBrains
Fleet 1.48: the shell, the editor, Files, Search, Goto, Git, Terminal, Run,
Settings, themes and keymaps, then Smart Mode and the debugger fed by LSP and
DAP servers instead of Fleet's IntelliJ backend. Fleet stays the reference
for every surface Fleet has.

**Phase 2, the IDEs' tools (M9 onward).** What the IDEs have and Fleet lacks,
taken one language at a time and rebuilt on open servers and tools. M9 (the
Rust tools, from a probe of RustRover) was the first of these and set the
method. "Phase 2" below holds the rules, what the IDEs share, and the order.

Collaboration, remote workspaces, the JetBrains account, AI and telemetry are
out of scope in both phases.

## What stays simple

Fleet's own aim was this one: a light editor that opens at once on a folder
and becomes an IDE, for whatever language is in it, when Smart Mode goes on.
Fleet 1.48 already names settings keys for Python, Go, Java, Node.js, PHP,
.NET and clangd. So phase 2 carries on what Fleet set out to do. What made
Fleet simple was never a short feature list. It was that the tools stay out
of sight until asked for, and that there is no project model, no wizard and
no settings tree per language. Phase 2 keeps that, and "Rules of admission"
below makes it checkable: with no file of a language in the workspace, WEEP
looks and costs exactly what the Fleet base does.

## How "done" is measured

In phase 1 "faithful" is measured, not felt. A milestone ends when:

- the probe scenes for its surfaces pass `tools/fleet-probe/compare.py`
  (edges within 1 logical px of Fleet, colours exactly the theme's values),
- `tools/fleet-probe/coverage.py` shows every action, settings key and
  theme key the milestone claims,
- `docs/fleet-probe.md` records where each new constant came from.

`docs/probe-plan.md` describes the probes and harnesses this depends on.

A phase 2 surface has no Fleet to be measured against, so its test is
another one ("When a phase 2 milestone ends", below).

## Where the numbers come from

Fleet's distribution describes most of its own surface as data, and the
inventory script reads it (`tools/fleet-probe/inventory.py`, output in the
gitignored `tools/fleet-probe/out/`). Fleet 1.48.261 has:

| Table | Count | WEEP covers (2026-11-03, after the first M7 pass) |
| --- | --- | --- |
| Action ids with a default chord (`fleet/keymap/fleet.json`) | 203 | 145 |
| Action ids described in plugin `documentation.yaml` files | 204 (385 with the above) | – |
| `settings.json` keys described in `documentation.yaml` files | 430 | 104 |
| Theme `colors` keys | 684 | 199 |
| Theme `textAttributes` keys | 157 | 43 |
| Icons (`frontend/icons/dark`) | 441 | mapped by hand so far |
| Keymap presets shipped | 8 (fleet, intellij, ij-classic, visual-studio, vscode, sublimeText, eclipse, emacs) | format only |

The colour keys group by UI component and are the best available map of
Fleet's widget set. Each milestone names the groups it consumes:

```
button 108   editor 43    problemsWidget 36  terminal 32   tileButton 32   inputField 30
toggleButton 30  ghostButton 28  vim 21  checkbox 20  tab 19  combobox 18  banner 16
dropdown 16  snippetProgress 16  ai 16  listItem 15  notification 14  pillButton 14  popup 12
chat 10  remote 10  snippet 10  icon 9  link 9  text 8  survey 8  tooltip 8  gitBranchTag 6
scrollbar 6  scrollToBottom 4  progressBar 4  highlight 4  shadow 4  tree 4  dragAndDrop 3
smartMode 3  search 3  statusBar 3  toast 3  background 2  border 2  completion 2  diff 2
settings 2  shortcut 2  tag 2  focusOutline island layout parameterInfo progressSpinner
progressInline separator
```

## Deliberate departures

Kept short on purpose; everything not listed here follows Fleet.

- **tree-sitter, not TextMate.** Fleet's non-Smart highlighting is TextMate
  grammars; WEEP uses tree-sitter mapped onto Fleet's `textAttributes` keys,
  which gives the same colours with better scoping and also powers
  expand/shrink selection, folding and bracket matching without a backend.
- **LSP and DAP, not the IntelliJ backend.** Smart Mode becomes "a language
  server is attached"; the lightning icon, states and colours stay Fleet's.
- **Native Markdown preview.** Fleet renders previews in an embedded
  Chromium (JCEF); WEEP paints Markdown itself (`markdown_preview.rs`, parsed
  by `weep-markdown`), fetching nothing: raw HTML shows as its source, a
  remote image or one outside the workspace as a box with its alt text.
- **Settings file.** WEEP reads `~/.config/weep/settings.json` with Fleet's
  keys, falling back to Fleet's own `~/.config/JetBrains/Fleet/settings.json`
  so an existing Fleet setup carries over.
- **No JVM, no telemetry, no account.** Nothing phones home; nothing needs a
  login.
- **Junctions.** Where an upright gap between islands meets a level one (a
  T or a cross), a press drags every gap meeting there at once, each along
  its own axis, as tiling window managers do; Fleet takes one gap at a time.
  No setting or action (`tiling::junctions`, `workspace/junctions.rs`;
  `docs/fleet-probe.md`, "Junctions").

## Built so far: the Fleet base (M0 to M8) and M9

Sizes: S is a day or two, M a week, L a few weeks, XL longer.

### M0 Scaffold (done, commit 883cb9e)

Toolbar, Files island, editor island with tabs, status bar, Fleet theme and
keymap formats, four gpui-free library crates, measured constants at zoom 2.0.

### M1 Shell fidelity (done, 2026-11-02)

The frame looks right in every static configuration before more surfaces
are added to it. Batches 1–3 ran against Fleet and WEEP on Windows
(`docs/fleet-probe.md`, third pass); the `editor` and `light` scenes pass
`compare.py` on every island, tab-row and status-bar edge. Left for later:
shared buffers across splits (a split-right copy is its own editor until
M2), the overflow glyph in a narrow panel's tab row, Fleet's zoom step (WEEP
steps by 0.1), the Windows caption on the other platforms (they keep the
desktop's title bar, as Fleet does), and the island shadow, which Fleet
does not draw (the `shadow.*` keys are the popups').

- `zoomLevel` support: one scale factor applied to every metric, with the
  `zoom-in`, `zoom-out`, `reset-zoom` actions; this is also what lets probes
  at zoom 2.0 be compared with WEEP at 1.0.
- Panels: left, bottom and right islands with draggable splitters, minimum
  sizes, persisted widths, `hide-active-panel`, panel tab rows with more than
  one tool, the `+` tool chooser. Since the tab-drag pass (2026-12-05,
  `docs/fleet-probe.md`, "Tab dragging and splits"): a panel splits once into
  two halves (top and bottom for the left and right panels, left and right
  for the bottom one), tool tabs drag within a row, to another panel or half,
  and among the editor's tabs; halves, tab places and tool places are not
  kept across a restart yet.
- Editor tabs: hover and modified states, close button (`ff.tabCloseButtonOnTheLeft`),
  overflow scrolling, drag to reorder (Fleet's drag since the tab-drag pass:
  the 6 px threshold, the live gap, the five drop zones of a split, a drop
  on a panel), `tabs/close-other-tabs`,
  `tabs/close-tabs-to-the-right`, `tabs/close-saved-tabs`, `tabs/reopen-closed-tab`,
  preview tab (`editor.previewTab`).
- Splits: `split-right`, `unsplit`, `focus-*-split`, `move-tab-to-*-split`.
  Since the tab-drag pass the editor region is a split tree, nested in both
  directions (`tiling.rs`), and the `left`, `right`, `top` and `bottom` forms
  of both actions go by direction.
- Tooltips (`tooltip.*`), focus outline (`focusOutline`), scrollbars
  (`scrollbar.*`) on every scrolling surface, separators, island shadow.
- Light theme pass and theme switching at runtime; `themes/*.json` from
  `~/.config/JetBrains/Fleet/themes` and `~/.config/weep/themes`.
- Settings: `weep-settings` crate reading Fleet's keys (start with `theme`,
  `zoomLevel`, `editor.*` display keys, `files.*`), live reload.
- Probes: batches 1–3 in `docs/probe-plan.md`.

Theme groups: `tab`, `tooltip`, `scrollbar`, `focusOutline`, `island`,
`layout`, `separator`, `shadow`, `border`, `background`, `text`, `icon`.

### M2 Editor core (built 2026-11-02; the M2 scenes run against Fleet on the Mac, fifteenth and sixteenth passes)

Everything Fleet's editor does to a plain text file. Built in one pass on
2026-11-02 against the batch 5 measurements (`docs/fleet-probe.md`, fourth
and fifth passes). What batch 5 did not measure is marked "estimate" in
`theme.rs::metrics` and in the probe record; the scenes `find`, `fold` and
`wrap` ran on both editors on the Mac (`docs/fleet-probe.md`, fifteenth to
seventeenth passes) and corrected the find bar, the replace row, the fold mark's
click, rendered spaces, the wrap rule, the find bar's Tab order and focus
ring, its current match on reopening, when it pushes the text down, the text
it hides, the status badge under it and the fields' focus border (1 px on
whole device pixels), its width, the query's font, the toggles' glyphs and the
soft wrap's width; the eighteenth pass the gutter's width against the font
size and the line count. Still open from them: the Outline and VerticalThin carets, the status badge's cut-out over wrapped
text (square corners, a shaded word), and the
sticky lines (the fixture has no Rust file longer than the window). Left for later: the smooth caret (`editor.caretSmoothAnimation`
is read, not animated), an "in selection" button on the find bar (the mode
engages by itself when the bar opens on a multi-line selection; whether
Fleet also shows a toggle is unprobed), the breakpoint hint circle in the
hovered gutter (M8), the `editor.guides` ruler colour (no theme key names
it; it uses `editor.indentGuide`), and the spacing and error
details of the "Jump to" card (`goto/line`, M7).

- Done: one document per open file (`crates/weep/src/document.rs`), shared by
  every tab and split that shows it; each view keeps its own cursor, folds
  and scroll, which follow the other views' edits through the buffer's edit
  log (`weep-text`'s `Cursor::sync`). Undo and the dirty state are the
  document's. The `splits` scene (WEEP only) shows it.
- Done (batch 5, `surface` and `surface2` scenes): the editor surface
  measured and drawn as Fleet does: rounded selection rows with the newline
  cell and the empty-row stub, the current-line wash under a selection,
  `identifier.underCaret` boxes on every whole-word occurrence,
  `editor.brace.match` on the bracket pair (the grammar's pair first, the
  text scan's for plain text), indent guides with the caret block's in
  `.current`, the caret-line (`editor.currentLine.scrollbarMark`) and
  search-match scrollbar marks.
- Done: multiple carets (`editor/add-caret-above|below`,
  `editor/add-carets-to-ends-of-selected-lines`, `select-next-occurrence`,
  `select-all-occurrences`, `unselect-occurrence`, Alt+click), every edit
  at every caret in one undo step; a paste of N lines into N carets.
- Done: the find and replace bar (`crates/weep/src/find.rs`; `find`,
  `replace`, `replace-one`, `replace-all`, `next-occurrence`,
  `prev-occurrence`) at batch 5's geometry, with the match-case, words and
  regex toggles (`inputField.*`, `toggleButton.*`), the match counter, the
  search kept to a multi-line selection, `editor.useSelectionForSearch`, and
  `$1` groups in regex replacements (`weep-text`'s `search` module, on the
  `regex` crate).
- Done: `expand-selection` (the camel hump, the word, then the enclosing
  syntax nodes), `shrink-selection` (back through the same steps),
  `editor/move-caret-to-matching-bracket`, folding (`editor/expand-folding`,
  `editor/collapse-folding`, the gutter chevrons on hover, the `{…}` mark
  from `editor.foldedMark.*`, `editor.showFoldings`) and the sticky lines
  (`editor.showStickyLines`, `stickyLinesMaxCount`), all from tree-sitter
  (`weep-syntax`'s `structure` module: `SyntaxTree::expand|shrink|folds|
  matching_bracket|errors`).
- Done: rendering options from settings: soft wrap (`editor.softWrapEnabled`,
  `editor.guideToSoftWrapBy`; word-wrapped at the view's width through a
  display map of buffer rows to display rows), `editor.guides` and
  `showVisualGuides`, `showIndentGuides`, `renderWhitespace`, `lineNumbers`
  on/relative/off, `caretShape` (line, block, underline) and
  `caretBlinkingEnabled`, `activeLineHighlightEnabled`, `showScrollbarMarks`,
  `distractionFreeMode` (no tabs, the editor area centred),
  `centerEditorHorizontally`, `lineSpacing`, `fontFamily|Size|Weight|
  Features|ligatures`.
- Done: editing behaviour: the indenter (`enableIndenter`: a level after an
  opener, the closer on its own line, a typed closer re-indented),
  auto-pairs (insert, step over, wrap a selection, backspace both),
  `editor.tabSize`, `editor.indentStyle`, `editor.autoDetectIndentation`,
  `.editorconfig` (`weep-settings`'s `editorconfig` module: indent style and
  size, end of line, trim and final newline), `trimTrailingSpacesOnSave`
  (caret rows kept), `autoSave` and `autoSave.delay`,
  `editor/change-line-endings` (also a click on the status bar's LF/CRLF),
  encoding and language in the status bar, `toggle-case`, `wrap-line`,
  `comment-block`, `editor/paste-from-history` (the editor's own copy
  history), `goto/line`, the big-file confirmation
  (`localBigFileMinimumThreshold`).
- Done: scratch files (`createScratchOnNewFile`, `--scratch`, in WEEP's
  `scratches/` folder), `new-file` (a name prompt, the file created in the
  Files tree's folder), `files/rename`, `files/delete` (confirmed) on the
  tree's selection or the active tab's file.
- Probes: batch 5 (`surface`, `surface2`, run); `find`, `fold`, `wrap`
  (WEEP's side run, Fleet's side and the comparison still to do).

Theme groups: `editor` (43), `highlight`, `inputField`, `toggleButton`,
`ghostButton`, most `textAttributes`.

### M3 Workbench tools (built 2026-11-02; batches 6, 7 and 8 measured)

The tools Fleet has without a backend, each in Fleet's island. Built in one
pass on 2026-11-02 from what Fleet's own files say (its local storage holds
the Goto panel's view state and the Search tool's query model,
`docs/fleet-probe.md`, sixth pass) and from the popups batch 5 caught, then
rebuilt the same day to what the `goto` and `popups` scenes showed on Fleet:
the Goto popup is 680 wide with four tab chips (Goto, Actions, Tools, Text
Search), filter buttons under the field, 26 px rows and the preview under
the list; `find-in-path` opens its Text Search tab; menus have 28 px rows
and submenus. The dialogs, toasts and the panel's Search tool are still
estimates (Fleet's help site was retired in December 2025, so its pages are
no longer a source). The Settings tool followed from batch 8 the same day
(`docs/fleet-probe.md`, seventh pass): Fleet's pages as an editor tab, every
row bound to its key with the default read off the page, and the
Notifications popup under the bell replaced the panel tool; the same pass
added the inline rename, "Open in Split", the changed-on-disk pill, the
find bar's push-down and the gutter's breakpoint hint. Left for later:
the Settings tool's Plugins and AI pages and the
workspace scope (the ninth pass settled `autoSave`'s three values, the
modified-value mark, the shortcut overlay and the dialog-less Delete, all
built), the `showShortcuts`
overlay and `inputSequenceTimeoutMilliseconds` (gpui owns chord timing),
a notification's actions
and the `banner.*` bands (the on-disk change is a popup-coloured pill, built),
and Goto's typed mode prefixes,
which no source shows. (The Snapshots tool, `restoreWorkspacesOnStartup` with
the empty state, and the Search tool's path scope were built in M10; the Files
tool's "Find in Files..." on a folder scoping Text Search to it came with the
audit of the old leftovers branch.)

- Done: the Goto panel (`crates/weep/src/goto.rs`): `goto/everything`,
  `goto/file`, `goto/symbol` and `show-file-symbols` (tree-sitter symbols,
  `weep-syntax`'s `symbols` module), `goto/action` (every action id WEEP binds,
  with its chord), `goto/tool`, `goto/recent-file` (the recent files lead the
  empty list, as Fleet's `RecentNavigationEntity` rows do),
  `show-recent-workspaces`, `toggle-goto-preview` (a read-only editor under
  the list, shown by default as Fleet stores it), `goto_panel.showShortcuts`,
  `ff.previewAndPrioritiseFileSymbolsInGotoEverywhere`; Shift+Enter opens in
  a split, Tab switches lists. The matcher and the file index are
  `weep-search` (`fuzzy`, `files`), the index walked with the `ignore` crate.
- Done: `find-in-path` and `replace-in-path` as the Goto popup's Text
  Search tab (Fleet's own place for them): the match-case, words and regex
  toggles, the folder and file-mask fields, Fleet's limit of 100, one row
  per match with the matches in `search.match.*`, open documents searched
  with their unsaved text, Replace and Replace All through the documents
  (one undo step each) and on disk for the rest,
  `ff.searchInBigUnindexedFiles`; the Search tool in the panel
  (`crates/weep/src/search_tool.rs`, `search/jump-to-tool`) shows the same
  results as a tree. The engine is `weep-search`'s `grep` module.
- Done: the Files tool: `files/new-folder`, multi-select (Ctrl and Shift),
  `files/delete` on every selected row, drag and drop onto a folder
  (`dragAndDrop.*`), `toggle-hidden-files`, `files.keyboardNavigation`
  (highlight mode with its cursor rectangle), `open-in-associated-application`,
  `files/show-in-file-manager`, `copy-path`, the right-click menu and
  `show-context-menu`.
- Done: popups and chrome (`menu.rs`, `dialog.rs`, `notifications.rs`):
  context menus for the tree, the tabs and the editor with Fleet's rows and
  submenus (`Open In ›`, `Go To ›`), the main menu with Fleet's nine
  submenus (`popup.*`, `listItem.*`), Fleet's confirm dialog for
  deletes, big files, unsaved changes and `warn.before.quitting`
  (`button.primary|secondary|dangerous.*`), toasts and the Notifications tool
  (`toast.*`, `notification.*`) fed by what used to go to stderr, the
  unread dot on the toolbar's bell.
- Done: windows: `show-recent-workspaces` opens another window on a root
  from `layout.json`; the toolbar's buttons dispatch their actions.
- Done: keymap presets: the `keymap` setting names a preset file copied to
  `~/.config/weep/keymaps/<name>.json`, merged over Fleet's defaults.
- Done: `local-history/make-snapshot` writes a copy under WEEP's
  `local-history/` folder.
- Probes: batches 6, 7 and 8 as the `goto`, `popups`, `settings` and
  `dialogs` scenes, run on both editors (the `compare.py` pass is still to
  be run on the popups and settings pairs; the confirm dialog is still to
  be caught).
- Done: the Settings tool (`open-settings`): `settings_schema.rs` holds
  Fleet's pages (sections, groups, labels, keys, control kinds, defaults);
  `settings_view.rs` draws them at the measured values and writes each
  change to WEEP's `settings.json` through `settings::set_value`.

- Goto panel: `goto/everything`, `goto/file`, `goto/symbol` (file symbols
  via tree-sitter, `show-file-symbols`), `goto/action`, `goto/tool`, recent
  files, `goto_panel.showShortcuts`, `toggle-goto-preview`.
- Search tool: `find-in-path`, `replace-in-path`, `search/replace`, result
  tree, preview, `ff.searchInBigUnindexedFiles` behaviour; a ripgrep-style
  engine over the workspace (`grep-searcher`/`ignore` crates).
- Files tool completion: `files/new-folder`, rename, delete, drag and drop
  (`dragAndDrop.*`), `toggle-hidden-files`, `files.exclude`,
  `files.compactDirectories`, `files.selectOpenedFile`, `files.openFileMode`,
  `files.toggleFolderMode`, `files.keyboardNavigation`, multi-select,
  `open-in-associated-application`, `show-context-menu`.
- Popups and chrome: context menus and the main menu (`popup.*`,
  `listItem.*`, `shortcut.*`), notifications and the notifications tool
  (`notification.*`, `toast.*`), banners (`banner.*`), confirm dialogs
  (`confirm-dialog`, `alternative-confirm`), `warn.before.quitting`.
- Windows: recent workspaces / empty state (`show-recent-workspaces`,
  `restoreWorkspacesOnStartup`, `showEmptyStateOnLastClosedWindow`),
  `toggle-full-screen`, `minimize-window`, multiple windows.
- Settings tool, the rest: the Plugins and AI pages, the modified-value
  mark (`settings.modified.indicator`), the workspace scope, `tileButton`
  and `pillButton` states, the rows whose keys the documentation does not
  name.
- Keymap presets: load any of Fleet's eight preset files from the user's
  config; `keymap` setting; `showShortcuts` overlay;
  `inputSequenceTimeoutMilliseconds` for chords.
- Local history (`local-history/make-snapshot`, snapshots tool).
- Probes: batches 6–8.

### M4 Git (built 2026-11-02; batch 10 measured)

Begun with what the shots on hand show (`docs/fleet-probe.md`, eighth
pass): the `weep-git` crate (branch and per-file status through the `git`
binary) and the Files tree's names coloured and badged by status. Batch 10
ran that evening (ninth pass) and gave the gutter's line-status bars with
their popup and the branch tag's menu, then the Git tool (status rows with
staging, commit, unsynced commits) and the History tool
(`git/file-history`). The rest followed the same night (tenth pass): the
blame column (`git/toggle-blame`), the Changed Files tab (`diff_view.rs`:
cards per changed file, git's hunks paired side by side with the file's
syntax colours, staging, Revert, the Copy menu), `diff/two-files` and
`diff/with-clipboard` on the same view, `git/push` and `git/pull` off the
main thread with `git.push.confirm`, `git/revert` with `git.revert.confirm`,
the Git tool's filter and chip menus, the History tool's chips, the Git
submenus, Fleet's two-chord git shortcuts in the keymap, and dates in the
machine's zone.

Single hunks followed on 2026-12-01 without Fleet (`docs/fleet-probe.md`,
"Single hunks staged"): each change in the Changed Files tab has its own
checkbox, on its first row in the new numbers' column, that stages or
unstages that change alone and shows it half staged when the index holds
part of it (`[x]` `[-]` `[ ]` in the tui skin). `weep-git` builds a patch
of the chosen `-U0` hunks and feeds it to `git apply --cached` (with
`--reverse` to unstage), and `Repo::revert_hunk` reverses one on disk
(no control calls it yet: Fleet's form for it is unknown). Tested on real
repositories for new, deleted and renamed files, no final newline, CRLF
with and without `core.autocrlf`, and names with spaces, quotes and
non-ASCII. Looked at on WEEP's screen on Linux (2026-12-01, not against
Fleet): each change staged and unstaged alone, checked against `git diff
--cached`, half staged once edited again, the tui marks, an untracked
file added from its change. That fixed the file's own checkbox, which
showed a half-staged file as checked and unstaged it all on a click, and
a new or deleted file's extra empty row. The checkbox's form is the ninth
pass's; one per change rather than per row is an estimate.

"Create New Branch...", the three panes for a conflict and a change's "»"
reverting it came with M10, in Fleet's measured forms. Left for later: a Fleet pass over the estimates the tenth pass lists
(the filter and chip menus, the dialogs' wording, the fold's wave) and over
the hunk checkbox.

- Status colours in the tree and tabs (`vcs/*` icons, `tree.*`), line
  status in the gutter (`editor.showLineStatus`), branch tag in the toolbar
  (`gitBranchTag.*`), `git.autoFetch` and `git.fetchInterval`.
- Git tool: changes view, commit (`git/commit/*`), history
  (`git/history/*`, `git/file-history`), `git/toggle-blame`, `git/pull`,
  `git/push`, `git/revert` with `git.revert.confirm` and `git.push.confirm`.
- Diff viewer (`diff.*`, `diff/two-files`, `diff/with-clipboard`,
  `new-diff-tab-tool`, `git.enable3WayDiffView`), `ff.expandGitDiffByDefault`.
- Shell out to `git` as Fleet does (`git.discoverGitManually`); `git2` only
  if speed demands it.
- Probes: batch 10.

### M5 Terminal (built 2026-11-02; batch 9 measured)

Built in one evening (`docs/fleet-probe.md`, eleventh pass): the
`weep-terminal` crate wraps `alacritty_terminal` 0.25 (the PTY, the parser,
the grid, the scrollback and the selection are Alacritty's; ConPTY on
Windows) behind a gpui-free API of profiles, key encoding, a grid snapshot
and the 256-colour table, tested on its own including a real shell. The
app's `terminal.rs` paints the snapshot at `terminal.fontSize` x
`terminal.lineSpacing` with the 32 `terminal.ansiColors.*` keys, takes
typed text through the platform's text input and every other key through
`weep_terminal::keys`, and the workspace keeps one tab per shell in the
bottom panel (`workspace/terminals.rs`). Batch 9 ran on Fleet twice the
same evening (the `terminal` and `terminal2` scenes): the grid's inset, the
tab's icon, title, close cross and focused colours, the selection's extent,
the right-click menu and the toggle were measured or read off the shots and
the `terminal` pair passes `compare.py` on the island, tab-row and
first-row edges.

Closing a window closes its terminals without asking (on macOS the last
one too, where the app stays open). Nothing more is sent or waited for: a
program that ignores its terminal closing can run on, past a quit too.

- Done: `terminal/new-tool`, `terminal/toggle` (hides the panel when its
  terminal has the focus, else shows one focused), `terminal/jump-to-tool`,
  `terminal/new-with-profile` (a menu of the profiles), `terminal/select-
  default-profile` (the Settings tool at Tools > Terminal),
  `terminal/edit-profiles`, and on a focused terminal `terminal/copy`,
  `terminal/paste` (bracketed when the program asked), `select-all-terminal`
  and `terminal/clear`; Fleet's five terminal keymap rows added to the
  bundled keymap, which is a subset of Fleet's file; the `+` chooser and
  Goto's Tools list open a terminal; `close-tab`, the tab's cross, its menu
  and the shell's exit close one.
- Done: profiles: `terminal.profiles` rows (Fleet's `{name, program,
  args}`) plus the shells found on the machine (`pwsh`, `powershell`, `cmd`;
  `$SHELL`, `bash`, `zsh`, `fish`, `sh`), `terminal.profile.default` by
  name, `launchTerminalOnOpen`.
- Done: settings: `terminal.fontFamily|fontSize|lineSpacing|fontWeight|
  fontFeatures`, `terminal.caretShape` (null is the editor's),
  `terminal.lineCapacity` (the scrollback), `terminal.copyOnSelection`,
  `terminal.enableFocusEditorOnEsc` and `enableFocusPanelsInApps`,
  `terminal.clearTerminalOnCmdK` (the Goto chord clears instead),
  `terminal.useMacOptionAsMeta`, `terminal.bell` (sounded since the
  terminal-port lane).
- Done: the tab as batch 9 shows it: the tool icon, "Terminal", a close
  cross, the `selectedFocused` colours while the shell has the focus (every
  panel tab now takes them while its panel is focused), a tooltip with the
  profile and the folder; the selection washes only the row's text; the
  right-click menu with Fleet's rows and chords (Page Up/Down on
  Shift+PageUp/PageDown, Line Up/Down on Alt+Up/Down); the caret from the
  editor's colour; `scrollToBottom.*` on a button shown only while output
  arrives behind a scrolled-back view.
- Probes: batch 9 as the `terminal` and `terminal2` scenes, both editors;
  the driver gained a `wheel` step.
- Done later (2026-12-01): the terminal's search bar, Fleet's `find` on a
  focused terminal (Ctrl+F, Cmd+F on a Mac; the menu's Find row): the
  editor's find bar hosted by the terminal (`FindBar::detached`, no replace
  row), searching the screen and the scrollback through Alacritty's grid
  regex search (`weep_terminal::Terminal::search`), with match case, whole
  words and regex, the counter, next and previous round the ends, the view
  scrolled to the current match, every match painted and kept right as
  output arrives. Fleet's own bar was never shot: its look is the editor's
  bar in the terminal's corner, an estimate (`docs/fleet-probe.md`, eleventh
  pass). Looked at on WEEP's screen on Linux (2026-12-01, not against
  Fleet): opening, the counter over screen and scrollback, stepping round
  and scrolling back, the toggles, a bad regex's message, new output,
  Escape, the menu's Find row, the editor's own bar, and the tui skin's
  command line. A step now keeps the current match clear of the bar, which
  had hidden one in the grid's top-right corner.
- Done later (2026-12-02, ported from `roadmap-leftovers`): mouse reporting
  to a full-screen program that set xterm's 1000, 1002 or 1003, in the
  legacy, UTF-8 (1005) or SGR (1006) bytes, the wheel one report a notch
  through the same encoder (`weep_terminal::mouse`), cells from the pixel
  placement; Shift keeps the mouse WEEP's, the right button opens WEEP's
  menu as Fleet's does (`docs/fleet-probe.md`, "Ported leftovers:
  terminal-port").
- Done later (2026-12-02, ported from `roadmap-leftovers`): paths and URLs
  as links, in Fleet's form (a URL or a relative path with a line
  underlined and opened by a click, an absolute path in `link`'s colour and
  opened by Ctrl+click, a file at its `:line:column` through Goto's parser),
  and `terminal.bell` sounded through the platform's bell
  (`weep_terminal::links`; `docs/fleet-probe.md`, "Ported leftovers:
  terminal-port").

Left for later: pixel scrolling (Fleet shows a part row at the bottom
after a wheel notch; the amount per notch was not pinned down), the caret's
blink (no shot caught Fleet's caret), the tooltip on one line with an ellipsis, the
cross's hover colour, Fleet's profile chooser popup (WEEP shows a menu), the
keys without an effect in WEEP (`terminal.fontHinting`, `fontSmoothing`,
`TypeAheadLatency`, `enableTypeAheadInTerminal`, `shellIntegration`,
`outputBufferLines`, `terminal.tool`, `ff.alignTerminalByGrid`: WEEP always
aligns by the grid), and Fleet's empty editor state, which batch 9 caught in
passing (three shortcut cards over "No recent files").

### M6 Run and problems (built 2026-11-02; batch 11 measured)

Built in one night from the `run` scene (`docs/fleet-probe.md`, twelfth
pass), which ran on Fleet first: the `weep-run` crate holds Fleet's
`.fleet/run.json` as data (serde over Fleet's field names, unknown keys
kept, a scan for each row's `"type"` line) and runs a configuration as a
child process whose lines arrive through a channel; the app's `run_tool.rs`
is the tab per started configuration in the bottom panel, `run_popup.rs`
the Run & Debug popup in the Goto popup's frame, and `workspace/runs.rs`
the actions. Problems come from tree-sitter's `ERROR` and `MISSING` nodes
(`weep-syntax`'s `SyntaxTree::problems`, cached per document): the
underline, the scrollbar mark, the status badge, the widget and
`editor/go-to-next|previous-problem` read them. On the `run` pair,
`compare.py` finds the badge, the gutter's run icon and the bottom island's
edges within 0.7 of Fleet's (one inner edge of the check mark's stroke at
1.3); the popup's and the card's edges were measured by hand to the same
tolerance (`docs/fleet-probe.md`, twelfth pass). The fixture gained two `command` rows and a `cargo` row in run.json
and `misc/broken.json`, `misc/broken.rs`.

- Done: `.fleet/run.json` (`name`, `type`, `program`, `args`, `cargoArgs`,
  `workingDir`, `environment`, `environmentFile`, `dependsOn`,
  `allowParallelRun`); `command` rows run their program, `cargo` rows run
  `cargo`, other types say so in a notification; `run.environmentFile` as
  the default environment file; the Run & Debug popup (`run-and-debug`,
  the toolbar's run button): the field runs a typed line through the shell,
  Recent rows (`run.recentConfigurationsSize`, 3 as Fleet's, persisted in
  `layout.json`), the workspace's rows sorted by name as Fleet sorts them
  (run-gaps) with Run and a "..." menu (Edit Configuration, Delete
  Configuration), "Edit Run Configurations..." (the file written from a
  template when absent), `run/delete-configuration` (Shift+Delete) through
  the open document or the file; `run/run-in-context` (the row at the caret
  in run.json, else the last run, else the popup), `run/rerun` (the shown
  tab's command again in the same tab), `run/stop`,
  `stop-run-configurations`; the run tab's icon per type with a badge when
  the exit code was not 0, its close cross, `close-tab`; the gutter's run
  icons (`editor.renderRunInGutter`, `ff.runIconsAfterLineNumbers`), a
  click on one running the row.
- Done: problems: the 2 px underline and the scrollbar mark from
  `problem.error`, the status badge (`editor.showFileStatus`) with Fleet's
  tooltips, the widget with its tag, sliders and close buttons, the card,
  the expanded row and the hints, `editor/go-to-next-problem` (Ctrl+E) and
  `editor/go-to-previous-problem`, Escape closing the widget,
  `editor.markupWithoutSmartMode`, `editor.showTooltipOnHover` with
  `editor.hoverTooltipDelayMs`.
- Probes: batch 11 as the `run` scene, run on both editors.
- Done later (ported leftovers, run-port): `dependsOn` and
  `allowParallelRun` as Fleet 1.48 does them, probed on both editors: the
  dependencies run first, depth first and each once (`weep_run::run_order`),
  in the one run tab whose title follows the configuration running, the
  next one after each end (after an exit 0 only: run-gaps, below), nothing more after a Stop,
  a window's close or a quit; Rerun orders the row again; a row with a
  cycle or an unknown name is greyed in the popup; a running row without
  `allowParallelRun` asks "Stop and Rerun" and its tab takes the start, one
  with it gets a tab of its own; debugging a row runs its dependencies first
  (`docs/fleet-probe.md`, "Ported leftovers: run-port").

Left for later: Fleet's Build Output tool (the project-import log, nothing
without a backend), the sliders
button's menu (unknown), the hovered error's tooltip against Fleet, a click
on the gutter icon against Fleet, the "..." icon's size, and LSP
diagnostics (M7). Paths in the output are links since the terminal-port
lane (2026-12-02), as the terminal shows them.

### M7 Smart Mode via LSP (XL; first pass built 2026-11-03, batch 12 half run)

Built in one pass without Fleet, then corrected the same night from the
`smart` scene played into the user's Fleet (`docs/fleet-probe.md`,
thirteenth pass): the completion popup, its documentation pane, the
parameter info card, the Smart Mode card under the lightning and the status
bar's symbol crumbs now follow Fleet's measurements; the declaration,
usages and diagnostics surfaces stay estimates (the Fleet run derailed on
the Jump-to prompt before them). Fleet's Rust Smart Mode turned out to be
rust-analyzer as well, so WEEP and Fleet answer from the same server.
the `weep-lsp` crate speaks the Language Server Protocol to a server on its
pipes (JSON-RPC framing on two threads, the handshake, typed requests whose
answers come back with their ids, the server's own requests answered or
handed up, positions in whichever of UTF-8, UTF-16 or UTF-32 the server
negotiated, edits as char-range changes, snippets as plain text, semantic
tokens decoded and mapped onto Fleet's `textAttributes` keys, Markdown as
plain lines), tested against the real rust-analyzer (ready, hover,
definition, completion, tokens, shutdown). The app's `workspace/smart.rs`
runs one server per language (rust-analyzer, found on `PATH` or through
rustup), feeds it the open documents (what changed on every edit, see
below) and asks on the editors' behalf; `editor/smart.rs` paints the popups. Every size of the
new surfaces is an estimate until the `smart` scene runs on Fleet with Smart
Mode on (the fixture now has a `Cargo.toml` so both sides can load it).

- Done: the lightning (`smartMode.background.enabled|error`,
  `smartMode.border.loading`): off, starting (the server's progress in the
  tooltip), on, failed; its menu (Enable/Disable, Restart Language Servers;
  the choice kept per workspace in `layout.json`); the server's messages as
  notifications; `rust-analyzer.*` settings keys handed to the server as
  its configuration.
- Done: diagnostics as the documents' problems (`problem.error|warning|
  warning.weak|info`, the widget's warning and weak cards and tags, the
  badge following the worst severity, the quick fixes of the expanded
  problem as rows under its message), semantic highlighting
  (`editor.semanticHighlighting`) laid over tree-sitter's spans and moved
  through edits until the next answer.
- Done: `completion` and `smart-completion` (the popup at the word, rows
  with a kind icon, the label with the matched chars in
  `completion.match.text`, the detail right-aligned, filtered by the Goto
  matcher as you type, Enter or Tab accepting with the item's edit, its
  additional edits (imports) in the same undo step and a snippet's first
  tabstop selected, the auto popup after `completion.autoPopupDelay` on a
  word or trigger char), `show-documentation` (the popup's documentation
  pane, else the hover at the caret; also on the pointer resting on a
  symbol after `editor.hoverTooltipDelayMs`), `show-parameter-info` (the
  active parameter in `parameterInfo.match.text`, re-asked as the caret
  moves, opened by `(` and `,`).
- Done: `go-to-declaration` (also Ctrl+click), `go-to-type-declaration`,
  `find-usages` as Fleet's inline usages (the fifteenth pass: a panel laid
  between the caret's line and the next through the display map's interline
  blocks, the usages without the declaration grouped by file in its left
  third, the selected one in a read-only preview on the right with the path
  under it; `editor.interline.*`; ↑ ↓ ← → Enter and Escape, a double click
  opens; `crates/weep/src/usages.rs`),
  code vision (`editor.showCodeVision`, the fifteenth pass's "4
  implementations" over `pub struct Record`: the server's code lenses,
  resolved, as 18.5 px rows above their lines that the display map lays
  between the 22 px ones, the title in 10.2 px Inter from the line's first
  non-blank column in `editor.interline.text.default`, `.hovered` under the
  pointer; a click lists the lens's locations in the inline usages panel
  headed "Implementations", or goes straight to the only one; rust-analyzer
  is told WEEP handles `rust-analyzer.showReferences` so it sends them, and
  its runnables are left to the gutter's run icon; asked again on
  `workspace/codeLens/refresh` and after a "content modified" answer, an
  older answer never replacing a newer one),
  `back` and `forward` over the positions jumped from, `rename` (inline,
  below; the server's edit applied across open documents and files on
  disk), `quick-fixes` (a menu
  at the caret), `apply-primary-quick-fix`, `optimize-imports`
  (`source.organizeImports`), `reformat-code` and `editor.formatOnSave`,
  `workspace/applyEdit` from the server.
- Menus: the editor menu's Quick Fixes..., Refactor ›, Go To ›, Reformat
  Code and Git › rows; the main menu's Code rows.
- `goto/line` as Fleet's "Jump to" card in the Goto frame
  (`crates/weep/src/jump_to.rs`): `(+/-)line:(+/-)column`, signed values from
  the caret, and Fleet's error for a value that does not fit (what the probe
  did not settle is listed in `docs/fleet-probe.md`, "Jump to, built without
  Fleet").
- Done (2026-12-01): run icons in Rust sources (`editor.renderRunInGutter`),
  from rust-analyzer's `experimental/runnables` (`weep_lsp::runnables`), asked
  for with the code lenses: at `fn main`, tests, test modules, doctests and
  benches, one to a row. They move with their lines, and one whose name is
  edited hides until the next answer; only the last request's answer, about
  the text as it still is, is shown (`run_icons.rs`,
  `workspace/smart/runnables.rs`). Icon, menu and clicks are run.json's; each
  starts a configuration made in memory, named after the server's label
  ("run debuggee"), its arguments kept separate.
  `docs/fleet-probe.md`, "Run icons in Rust sources", lists the estimates
  (all of it but the icon, its menu and `fn main`'s name). Looked at on
  WEEP's screen on Linux (2026-12-01, not against Fleet): icons at `fn
  main`, the test module, each test, a doctest (on its doc comment's first
  line) and a bench; they moved with their lines, the menu opened, Shift+click
  and Ctrl+Shift+R ran with the right `cargo` lines.
- Probes: batch 12 as the `smart` scene (run on WEEP and partly on Fleet,
  thirteenth pass; the declaration, usages and diagnostics shots are still
  to take on Fleet).

- Done: inlay hints (`textDocument/inlayHint`, `editor.showInlayHints`),
  asked for the whole file when the server is ready, after an edit, on
  `workspace/inlayHint/refresh` and when the setting goes on (never while
  it is off), and moved with the text until the answer, or hidden where
  an edit leaves their place unknown.
  They are in the text the shaper gets, never in the buffer; everything that
  maps a column to a place, or a place to a column, goes through
  `crates/weep/src/editor/inlay.rs`, wrapping and vertical movement too.
- Done (2026-12-01): the inline rename, as a field over the name
  (`editor/rename.rs`; the typing is in `editor/name_edit.rs`, when it opens,
  ends and is done in `workspace/smart/rename.rs`). A field, not new text in
  the line: the wrapping, the hints, the carets, the clicks and the input
  method all map the buffer's line, and would each need a second mapping.
  The server's edit is only good for the text `prepareRename` was asked
  about, so the name stays out of the buffer. The field closes as soon as
  the text or the run of the server is another one, and the edit's own
  checks (`weep_lsp::stale`) are as they were. `rename.selectOnRename`
  selects the name; the server's other occurrences in the file are marked
  (`editor.rename.entries`). All of its look and behaviour is an estimate
  (`docs/fleet-probe.md`, "Inline rename"). Looked at on WEEP's screen on
  Linux (2026-12-01, not against Fleet): placement beside hints, on a
  wrapped row and at zoom 1.5, `rename.selectOnRename` both ways, typing,
  the other occurrences, Enter across two files, Escape, a click outside
  and a change on disk. That found and fixed two defects: the caret jumped
  to the last replaced occurrence after Enter (a server's edits now leave
  the carets in place), and a reload put the caret at the file's end (it
  now replaces only what differs).
- Done (2026-12-01): incremental `didChange` (`weep_lsp::sync`) for a server
  that takes it: one range and its new text, found by comparing the text
  the server has with the buffer's, in the server's encoding, never
  splitting a char or a CRLF. The whole text is sent until the server is
  ready, to any other server (also one whose sync kind is None or missing),
  and when a lone CR comes before the range's end (servers disagree on
  whether it ends a line). Edits far apart send what is between them too.
- Done (2026-12-02, ported from `roadmap-leftovers`): Home and End by the wrapped row
  first, then by the line, as Fleet's go; Fleet has no caret at a wrapped row's end (one
  offset, drawn at the next row's start, as WEEP's) and adds carets by the line while it
  moves them by the wrapped row, as WEEP does (`docs/fleet-probe.md`, "Ported leftovers:
  smart-port").
- Done (2026-12-02, ported from `roadmap-leftovers`): `complete-statement` without a
  server, from the line and the syntax tree (`weep_syntax::complete_statement`; Fleet 1.48
  does nothing visible with it on this machine, so every form is IntelliJ's, an estimate:
  `docs/fleet-probe.md`, "Ported leftovers: smart-port"); a statement over several lines is
  read whole, from where the tree says it starts, and nothing is done inside a string or a
  comment (`docs/fleet-probe.md`, "Leftover gaps: editor-gaps").

Left for later: a Fleet pass over the inlay hints' estimates
(`docs/fleet-probe.md`, "Inlay hints"), their tooltips, links and edits
(the server's `tooltip`, label parts' `location` and `textEdits` are not
read; Fleet 1.48 shows, follows and writes none of them, so they wait for a probe of
an IDE: `docs/fleet-probe.md`, "Ported leftovers: smart-port"), asking for the rows in view alone in a large file,
a probe of Fleet's run icons at tests,
a probe of Fleet's inline rename (its look, `editor.rename.current|entries`
and `editor.renamePostline.*`, whether the other occurrences change as the
name is typed), `rename.autoRenameOnTyping` (a row in Settings that does
nothing: only its key and default are recorded, not what it does), Fleet's
own panel for a code vision click (unprobed: WEEP's is the inline usages
panel) and the separator between two lenses on one row, `insert-snippet` (Fleet's
`snippets.json` format is unread),
`show-quick-fixes-preview`, `go-to-next|prev-history-item` (what Fleet's
history items are is unprobed), the inline completion keys (AI), `toolchains`, servers for the other
languages, a `cargo check` run's diagnostics shown as they arrive (the
server's `checkOnSave` runs; its progress shows in the lightning's tooltip),
and Fleet's Smart Mode popup under the lightning (WEEP shows a menu).

### M8 Debugger via DAP (L; built 2026-11-04, batch 13 run 2026-11-05, the rest built 2026-11-05)

Built in one pass without Fleet, by five agents split by file ownership over
a skeleton of shared types (`docs/fleet-probe.md`, nineteenth pass, lists
every estimate). The `weep-dap` crate speaks the Debug Adapter Protocol to an
adapter on its pipes (Content-Length framing on worker threads, the
initialize / launch or attach / initialized / setBreakpoints /
configurationDone handshake, requests queued until it is done, 0-based lines
against the protocol's 1-based ones, Rust's pretty printers loaded from the
toolchain), tested against the real lldb-dap (Xcode's on macOS; `PATH`, the
versioned LLVM paths and `lldb-dap.exe` elsewhere, unverified). Line
breakpoints live in one app-wide store (`breakpoints.rs`) keyed by path; the
debug sessions in `debugger.rs`; `workspace/debug.rs` starts them from run
configurations.

- Done: breakpoints in the gutter (a click, `debug/toggle-breakpoint`,
  `toggle-enabled-breakpoint`, `remove-breakpoint`, `editor.showBreakpoints`):
  enabled, disabled and not-verified looks with tooltips, lines that follow
  edits (a deleted line takes its breakpoint), kept per workspace in
  `layout.json`; the execution point (`debug.currentFrame` and an arrow, top
  frame and caller).
- Done: sessions from `.fleet/run.json`: a `cargo` row is built with JSON
  messages (its output in the Debugger Console) and its bin or test
  executable launched (`weep_run::cargo`); a `command` row's program launched
  directly; `debug/debug-in-context`; Debug in the Run & Debug popup (a
  button on cargo rows, Shift+Enter); the toolbar's debugging state;
  `debugger/attach-to-process` (the user's processes in a Goto-framed list).
  On a stop: the threads, the stack, the first scope expanded, the watches
  re-evaluated, the frame's file opened and the Debug tool shown.
- Done: `resume`, `pause`, `step-over`, `step-into`, `force-step-into`
  (lldb's step-into), `step-out`, `stop`; the Debug tool (frames, variables,
  watches with `add-watch`, `edit-watch`, `delete-watch`), the Breakpoints
  tool, the Debugger Console (output and an evaluate field); their
  `jump-to-tool` and `new-tool` actions; the floating debug panel
  (`editor.showFloatingDebugPanel`); `quick-evaluate-expression` and the
  value on hover while stopped. Both skins.
- Done (2026-11-05, the rest of the list, three agents; `docs/fleet-probe.md`,
  twenty-third pass): conditions, log messages and hit counts (`hitCondition`)
  and exception breakpoints (the adapter's `exceptionBreakpointFilters`, WEEP's
  own "Rust: on panic" as a function breakpoint on `rust_panic`, off by
  default) in the store, the protocol and `layout.json`; a panic stop reads
  "Panic: <message>" and selects the first frame of the user's code;
  `debug/drop-frame` (Backspace/Delete in the frames list: `restartFrame`
  where the adapter has it, else LLDB's `thread return`, which returns to the
  caller after the call rather than re-running it); expanded variables kept
  across stops (by their names' path under the function); `runInTerminal`
  answered with a Terminal tab (WEEP never asks for it: Fleet has no run.json
  key, and Xcode's lldb-dap launcher cannot be attached to on macOS); undo
  brings back a deleted line's breakpoint and move-line carries breakpoints
  with their text.
- Done (2026-11-05, twenty-fourth pass, `debug-rest` scene, run on both):
  the gutter run icon as Fleet's: a click opens Run '<name>' (⇧⌘R) / Debug
  '<name>' (⌥⌘R) with the "⇧Click on icon to Run, ⌥Click to Debug" hint,
  Shift+click runs, Alt+click debugs, a right click does nothing; Alt+click
  in the editor always adds a caret (Fleet has no quick evaluate on a click,
  and `debug/quick-evaluate-expression-with-click` is not offered, so WEEP
  binds none); the Breakpoints tool lists line breakpoints only, as Fleet's
  (the properties pane and the exception group stay in the code behind
  `SHOW_BREAKPOINT_EXTRAS`), with a row menu (Remove Breakpoint ⌫, Disable
  Breakpoint); Fleet's empty tool for Breakpoints and Debug (`empty_state.rs`,
  the Debug tool's "Run & Debug ⌘R" button), the Debug tool back to it once
  every session has ended; no dimmed library frames; no tooltip over an open
  menu.
- Done (2026-12-01): Debug on the source files' run icons (M7), for cargo
  runnables that build one named target: a single test debugs its own test
  executable with its filter as the arguments. Doctests, benches and other
  programs' runnables have Run alone. Run on Linux (2026-12-01) with
  nixpkgs' lldb-dap 21.1.8 (`nix-shell -p lldb`) on `PATH`, which
  `weep-dap` found: Alt+click on a test's icon built it, launched it and
  stopped at a line breakpoint in the test. The thread shown was first the
  harness's main one: lldb-dap's first `threads` answer after the stop
  missed the test's thread, and the session preferred that list to the
  thread the stop named (fixed). With that lldb-dap, two of `weep-dap`'s
  own lldb tests fail (`rust_expressions_through_lldb`: no Rust value
  formatters on `&points[0]`; `a_panic_stops_on_the_rust_panic_breakpoint`:
  the `rust_panic` function breakpoint is not verified); the other ten pass.
- Probes: batch 13 as the `debug` scene (twentieth to twenty-second passes)
  and batch 13b as `debug-rest` (twenty-fourth). Fleet 1.48's quick evaluate
  shows nothing for Rust (Go to Action or ⌥⌘E), so WEEP's popup stays an
  estimate.
- Done later (ported leftovers, run-port): undo and redo are symmetric for
  breakpoints: a line an undo deleted (the typing of a line that then got a
  breakpoint) brings its breakpoint back on the redo, as the undo of a
  delete did, each while its step is on its stack (a new typed edit forgets
  the redo's), and a line coming back after a move-line was undone first is
  found by its text in what the undo or redo put in (`breakpoints::Removed`).

Rust's value formatters and the panic breakpoint under nixpkgs' lldb-dap on
Linux were fixed in M9 (an LLDB regex breakpoint in place of the function
breakpoint; with lldb-dap 21.1.8 all 19 of `weep-dap`'s lldb tests pass).

Left for later: adapters for other languages (none installed here, and Fleet's
run.json keys for them are unknown); `java.debugger.*` (Java, likely never).

### M9 Rust tools (L; the first of phase 2; built 2026-12-01 and 02, not against Fleet)

Fleet has none of this. The features come from a probe of JetBrains RustRover
2026.3.1.1 (outside the repo, `../rust-rover-probe/`), rebuilt on what
rust-analyzer, lldb-dap and cargo give: RustRover's own engine and debugger
front end are not used and nothing of it is copied. `docs/rust-tools.md` is
the milestone's record: the sources, the decisions, each lane's status, what
was seen on a screen and what is left. Built in two phases by six agents split
by file ownership: the gpui-free libraries first, then the app over a skeleton
of shared types, as M8 was. Every form, word and colour of the new surfaces is
an estimate (`docs/fleet-probe.md`, the M9 sections), made from pieces already
measured against Fleet. An id Fleet lacks is WEEP's own: an action under
`weep/`, a settings key under `weep.` (the table is in `docs/weep-ids.md`).

- Done, in the editor: a line's worst problem at its end
  (`weep.editor.showInlineProblems`) and the related spans of a diagnostic
  labelled ("value moved here"), rust-analyzer's echo hints left out so an
  error counts once; gutter marks for implemented, implementing and recursive
  items (`weep.editor.showGutterMarks`); coverage stripes
  (`weep.coverage.showInGutter`); the macro expansion popup
  (`weep/expand-macro`).
- Done, tools: Tests (`weep-run::testing`: libtest's JSON on a stable
  toolchain through a runner helper, text as the fallback, nextest; the tree,
  rerun failed, `run/test/show-comparison-failure` as a diff tab, debug a
  test); Call Hierarchy; Cargo (`weep-cargo`: packages, targets, features as
  check boxes written to `rust-analyzer.cargo.features`); Coverage (through
  `cargo llvm-cov` or the bare llvm tools, a table per file); Memory,
  Disassembly and Parallel Stacks beside the Debug tool; data breakpoints in
  the Breakpoints tool.
- Done, elsewhere: the linter's status and menu in the status bar (check or
  Clippy, run, cancel; a settings change reaches the running server without a
  restart); "Apply fix" rows under the compiler's machine-applicable
  suggestions in a cargo run's output; `Cargo.toml` help (`weep-crates`:
  version hints, outdated warnings with a fix, completion of names, versions,
  features and keys, from cargo's local cache alone unless
  `weep.cargo.registryLookups` is on); a step filter for the standard library
  and dependencies.
- Fixed on the way, from M8: the panic breakpoint and the pointer summaries
  under nixpkgs' lldb-dap (both of M8's failing lldb tests pass), the first
  stop's stale thread list, another frame's variables shown after selecting a
  frame.

Left for later: what each lane lists under "Left" in `docs/rust-tools.md`;
the cargo feature keys are global while the choice is per workspace (WEEP has
no per-workspace settings file); a cargo run row's output now passes through
cargo's JSON messages and is not compared with Fleet's run tab again; light
theme, macOS and Windows unseen; out of scope by design: borrow and type
errors while typing, Change Signature, full Rust expression evaluation, the
profiler.

## Phase 2: the IDEs' tools

### The fact that sorts everything

The JetBrains IDEs are one program, the IntelliJ Platform, with a language
plugin and a customization plugin each. Read off the installs on 2026-12-02
(bundled plugin folders; eight IDEs on build 263: CLion, DataGrip, GoLand,
IntelliJ IDEA, PyCharm, Rider, RustRover, WebStorm):

- **48 plugins are in all eight.** Among them the platform's own tools
  (`platform-structureView`, `-problemView`, `-bookmarks`, `-todo`,
  `-recentFiles`, `-navbar`, `-testRunner`, `-execution-serviceView`, `-vcs`,
  `-tasks`, `-structuralSearch`, `-ssh`), `vcs-git`, `terminal`,
  `DatabaseTools` with `grid-plugin`, `profiler-asyncOne`, `textmate`,
  `json`, `yaml`, `xml`, `markdown`.
- **The web stack is in seven of the eight** (JavaScript and its debugger,
  CSS, HTML, ESLint, React, the HTTP client, Docker, GitHub and GitLab), and
  in six Node.js, Vue, Tailwind, Prettier and Vite. DataGrip leaves all of
  them out, GoLand the second group.
- **What is one IDE's own is small or far off.** RustRover: its
  customization plugin alone. GoLand 8 plugins, PyCharm 9, WebStorm 8,
  DataGrip 8, CLion 25 (clangd, the test frameworks, CMake's neighbours,
  embedded boards), Rider 38 (the .NET front end, game engines, profilers),
  IntelliJ IDEA 57 (Kotlin, Gradle, Maven, JUnit, then mostly Spring and
  Jakarta EE).

The same installs' descriptors were then compared id by id (the platform
diff, `../jetbrains-probe/platform/reports/00-platform-diff.md`; read, never
run, and no class file opened):

- **The frame is shared, what runs is not.** Of 5,190 action ids, 2,739 are
  in all eight; of 409 settings pages, 106; of 59 status bar items, 34. But
  of 130 run configuration types 4 are, of 42 breakpoint types 1, of 2,905
  inspections 171.
- **Three slots recur for every language:** a tool window for its build tool
  or package manager (Cargo, make, Gradle, NuGet, Python Packages, Vcpkg), a
  status bar item for its toolchain or engine, and one for its checker.
- **The IDEs run language servers and debug adapters themselves** where
  JetBrains has no engine of its own to prefer. By the names of the
  registering classes: the TypeScript server in seven of eight, Tailwind and
  Vue in six, Pyright, Pyrefly, Ruff, ty and Zuban in PyCharm, and debugpy
  over DAP in PyCharm with launch providers for pytest, unittest, tox,
  Django, Flask and FastAPI. Rust, Go, Java, Kotlin, C# and C++ show none.
- **The IDEs overlap more than their names say.** CLion bundles the Rust
  plugin and the Python plugin whole.

So "covering the IDEs" is two kinds of work. A **common layer**, built once
and for every language, and a **language pack** per language, which is small
where an open server, debug adapter and test runner exist. And as M9 found
for Rust: the IDEs' language support runs on JetBrains' own engines, not on
LSP or DAP, so nothing is ported. Each feature is rebuilt on what WEEP's
servers and the language's own tools give, and what needs the engine is out.

### Rules of admission

A feature from an IDE comes in when it passes all of these.

1. **Fleet first.** Where Fleet 1.48 has the feature, the form, the action id
   or the settings key, WEEP takes Fleet's. That reaches further than phase 1
   used: Fleet names `python.*`, `go.*`, `java.*`, `nodejs.*`, `php.*`,
   `dotnet.*`, `lsp.clangd.*`, `toolchains`, `docker/*` and 26 `dotnet/*`
   actions (`tools/fleet-probe/out/`). Only what Fleet lacks is WEEP's own,
   under `weep/` and `weep.`.
2. **Common before particular.** A tool every IDE has is built once, without
   a language's name in it. A pack supplies data to it.
3. **Open data only.** It is built on LSP, DAP, or the language's own tools
   (the test runner's machine output, the build tool's metadata). What needs
   a JetBrains engine is out, and the pack's document says so.
4. **Quiet until needed.** Nothing of a language shows (no tool, menu row,
   status bar item, settings page or gutter mark) until the workspace holds a
   file of it. No server starts before Smart Mode is on, no other process
   before the user asks, nothing goes to the network unless a `weep.` key
   turns it on, and WEEP downloads no server or adapter by itself: it finds
   what is installed and says what is missing. Beside the line that installs
   it, WEEP may offer to run that install into a folder of its own; it does
   so only on the user's click, once per server, and never updates one
   unasked (decided 2026-12-02, for the web servers, which no machine has by
   default). Where no package manager installs a tool, the offer may fetch
   one release archive the source pins, checked against its size and SHA-256
   before it is unpacked into that folder, on the click alone and never
   updated: a newer one comes with a newer WEEP (2026-12-08, vscode-js-debug
   for the web pack, `docs/web.md`). A key that turns on the network is read
   from the user's own settings, never from a workspace's
   `.fleet/settings.json`, which a cloned repository brings.
5. **Fleet's forms, not the IDE's.** No project model: a folder is opened. No
   wizard and no tree of modal dialogs. What an IDE asks in a dialog is a
   JSON file in Fleet's format (as `run.json` is), a list in the Goto frame,
   a panel between lines, or a tool in a panel with Fleet's empty state. One
   Settings tool, a page per language only while that language is present.
6. **Behaviour from the probe, looks from Fleet.** A probe of an IDE says
   what a feature does: its defaults, its command lines, what is drawn where.
   Its sizes, colours, words and pictures are not taken. The surface is made
   of pieces already measured against Fleet, and each new constant is listed
   as an estimate in `docs/fleet-probe.md`.
7. **Both skins**, as now.
8. **No plugin system.** Packs are built in. A pack is data wherever it can
   be, so a language is not a milestone of new app code.

### What the IDEs share, and its form in WEEP

The platform's concepts, each with the Fleet form that carries it. "Have"
means built; "Rust" means built for Rust alone and to be made common.

| In every IDE | Fleet's form in WEEP | Status |
| --- | --- | --- |
| Tool windows on three sides | Panels as islands with tool tabs and the `+` chooser | Have |
| Project view | Files | Have |
| Search Everywhere (files, symbols, actions, text) | Goto with its four tabs | Have, with run configurations, Git's branches and commits, snapshots and snippets as groups (M12) |
| Find in Files | Text Search, the Search tool | Have |
| Commit, the Git log, annotate, diff | Git, History, blame, Changed Files | Have, with branches and the three-way merge (M10); stash left (Fleet has no form for it) |
| Run configurations, the run widget, gutter run icons | `.fleet/run.json`, Run & Debug, the gutter | Have; types beyond `command` and `cargo` come with their packs |
| The debugger's tool window | Debug, Breakpoints, Debugger Console over DAP | Have |
| Inspections and Alt+Enter | Diagnostics in the problems widget, quick fixes | Have |
| Completion, parameter info, quick documentation, inlay hints, code vision | Smart Mode over LSP | Have |
| Navigation bar | The status bar's symbol crumbs | Have |
| Status bar: position, line ending, encoding, branch, read-only, indent | The status bar | Have but the read-only mark; the indent to check |
| Status bar, per language: the toolchain, the checker | The linter's item, the toolchain's item | Have, as slots a language's row fills (M12); Rust fills them |
| Code vision: the author from VCS | An entry in the code vision row, from blame | Have (M12; `weep.editor.showCodeAuthor`, off by default) |
| The test runner's tree | The Tests tool | Have, common (M12); libtest, and since the web pack Vitest, Jest, Mocha and node:test through reporters of WEEP's own (`docs/web.md`) |
| Coverage | The Coverage tool, gutter stripes | Have, common (M12); cargo's, and the web test runners' own as lcov through npm's build tool (the web pack) |
| The build tool's window (Cargo, Gradle, Maven, npm, CMake) | The Cargo tool | Have, common (M12); cargo and npm's kind of project (the web pack), the tab named by the build tools present ("Cargo", "npm", "Cargo and npm"); the ids still name cargo |
| Help in the dependency manifest | `Cargo.toml` and `package.json` help | Have, common (M12); crates.io and, since the web pack, npm's public registry, each behind its own `weep.` key |
| Hierarchy | The Hierarchy tool: calls and types | Have (M12); no server in the table answers a type hierarchy yet |
| SDK, interpreter or toolchain chooser | Fleet's `toolchains`, `select-toolchain`, `python.interpreters`, `nodejs.interpreters`, `java.runtimes` | Rust (M10: `weep-toolchain`'s kinds, the selector) and Node.js (the web pack, with `nodejs.interpreters`) |
| Problems for the whole project | A Problems tool beside the per-file widget | Have (M12) |
| Structure | Fleet's Symbols tool (`show-file-symbols` is the popup) | Have (M12) |
| Bookmarks | A Bookmarks tool, gutter marks | Have (M12); mnemonics and lists left |
| TODO | A TODO tool on Text Search's engine | Have (M12) |
| Recent locations | Beside `goto/recent-file` | Have (M12) |
| Local history | The Snapshots tool (WEEP's own design: Fleet's is unreachable) | Have |
| Live and postfix templates | Fleet's `insert-snippet`, snippets in completion, `weep/insert-live-template` | Have; postfix templates as far as the server sends them |
| Refactor This | The editor menu's Refactor rows, from the server's code actions | Have, as far as each server goes |
| Database tools and the data grid | None | Missing (its own milestone) |
| Services (running things, Docker, databases, servers in one tree) | Fleet's `docker/*` ids; nothing built | Missing |
| The HTTP client | None | Missing |
| The IntelliJ keymap | Fleet's `intellij` preset | Have; WEEP's own actions take IntelliJ's default chords in that preset |

Left out of the common layer for good: Settings Sync, remote development,
the AI plugins, the issue-tracker tasks, diagrams, localisation, and the
plugin marketplace.

### A language pack

A pack is a ladder. A language is useful from the first rung and each rung
stands on the one below.

| Rung | What | From |
| --- | --- | --- |
| 0 Text | Highlighting on Fleet's `textAttributes` keys, folds, symbols, brackets, indent, comment marks | A tree-sitter grammar and its queries |
| 1 Smart | Diagnostics, completion, navigation, rename, formatting, hints | The language's server or servers, their settings under Fleet's keys |
| 2 Run | `run.json` types, gutter run icons, the toolchain or interpreter | The language's own tools |
| 3 Test | The Tests tool | The test runner's machine output |
| 4 Debug | Breakpoints, stepping, values | A DAP adapter |
| 5 Build | The build tool's tree, help in the manifest | The build tool's metadata, the registry's index |
| 6 The IDE's own | What that IDE adds beyond the above, sorted into tiers as RustRover's was | A probe of the IDE |

Rust stands on rung 6 (M7 to M9). JavaScript, TypeScript and their JSX
forms on rung 5 (M11's proof, then the web pack's steps 2 to 6, 2026-12-08;
the IDE's own tier is the frameworks, step 7, built 2026-12-09). HTML, CSS,
SCSS, Less and JSON on rung 1 (the web pack's step 3); Vue, Svelte and Astro
on rung 1 through their servers, with Tailwind's beside the host languages
(step 7); TOML and Markdown on rung 0. C and C++ on rung 1 through clangd,
with rung 4 as far as a `command` row goes (a contribution, 2026-12-10,
not a pack: see "The packs" below and `docs/c-cpp.md`).

The servers and adapters below are from general knowledge, not from a check
on this machine, except where the platform diff found the IDE itself running
one (Python's servers and debugpy, the TypeScript server, Tailwind, Vue). Each pack starts by checking them against what is
installed, as `docs/rust-tools.md` required for rust-analyzer's requests.

| IDE | Languages | Server, adapter, tests, build (to verify) | Out |
| --- | --- | --- | --- |
| RustRover | Rust | rust-analyzer, lldb-dap, libtest and nextest, cargo | Done (M9); its "out by design" list stands |
| CLion | C, C++ | clangd (Fleet's and CLion's own choice), lldb-dap as now or gdb's DAP, CTest and GoogleTest, CMake's file API and `compile_commands.json` | Embedded boards, the serial monitor, Unreal |
| GoLand | Go | gopls, `dlv dap`, `go test -json`, `go.mod` | Terraform until asked for |
| PyCharm, DataSpell | Python | A type-checking server and Ruff (PyCharm itself offers Pyright, Pyrefly, ty and Zuban; the pack picks), debugpy, pytest, `pyproject.toml` with uv, Poetry and pipenv environments | Django and the other frameworks; R; Jupyter notebooks are their own decision |
| WebStorm | JavaScript, TypeScript, HTML, CSS, then Vue and the rest | The TypeScript server, the HTML, CSS and ESLint servers, Prettier, the JavaScript debugger's DAP, Vitest and Jest, `package.json` scripts | Framework-specific tooling beyond what the servers give; Figma, live edit |
| IntelliJ IDEA | Java, Kotlin | Eclipse's Java server with its debug adapter, JetBrains' Kotlin server, JUnit, Gradle and Maven | Spring, Jakarta EE, Hibernate, the decompiler, Android |
| Rider | C#, F# | A Roslyn server, netcoredbg, `dotnet test`, the solution and project files | Unity, Unreal, Godot, XAML preview, dotTrace, dotMemory, dotCover |
| PhpStorm, RubyMine | PHP, Ruby | Not installed or probed yet | To decide after a probe |
| DataGrip | SQL and the databases themselves | No server gives this: drivers, an explorer, a console and a data grid of WEEP's own | Cloud explorers, big-data tools |
| MPS, Android Studio | | | Out: a projectional editor, and an emulator with a layout designer |

### Milestones

Sizes as above. M10 is done and M11 is built (the Rust tools' seams cut
2026-12-05, as lookups by the table's names; what each hands back is still
Rust's shape, below). M12 is built (2026-12-07, on Linux; its closing
look and quiet test are recorded in its section, with what Windows and
macOS found the same day). The
database tools needed neither and ran beside them (closed 2026-12-06,
`docs/databases.md`); the other packs follow M12, in the order below. The
web pack's steps 2 to 6 were built after M12 (2026-12-08 and 09,
`docs/web.md`).

#### M10 Close the Fleet base (M; built and measured 2026-12-02 on Linux, macOS and Windows unseen)

JetBrains stopped Fleet in December 2025, so 1.48 is the last version and a
running copy is the one thing that cannot be had again later. Before the
weight moved to phase 2, M10 measured the standing estimates against Fleet
and built the Fleet features phase 2 leans on. `docs/fleet-probe.md` holds
the record, one section per lane ("M10 pass: ..." for what was measured,
"M10 forms: ..." for what was rebuilt, "M10: every scene on the merged tree"
and "M10: a walk through the merged tree" for the two checks at the end).

**The method.** Fleet 1.48.261 runs headless on this Linux machine
(`tools/fleet-probe/xprobe.py`, `docs/probe-plan.md`, "Linux, headless"): on
an Xvfb display at 2 device px per logical px, offline, in a sandbox with a
scratch home, its Smart Mode for Rust working from the rust-analyzer in the
user's Fleet cache. The same driver plays the same scene on WEEP. So every
surface was seen in Fleet first, by the lane that then built or corrected it.
Not reachable this way: Fleet's Rust debugger (its archive is not in the
cache, so the Mac passes stay M8's only Fleet source), Fleet's IntelliJ
backend (gone from JetBrains' servers), the AI surfaces (a login).

**What the passes settled.** Several features were first built from Fleet's
data files alone and then found in another form once Fleet was seen; each was
rebuilt to what was measured.

- The frame: Linux Fleet's right margin is 8 (Windows 6), its panel tabs keep
  their places whatever is selected, the popup shadow and the badge's place
  are measured. A zero-blur box shadow paints nothing under gpui's wgpu and
  Direct3D shaders, so no focus ring had ever shown on Linux or Windows:
  every ring is now a border element (`dialog::focus_ring`) on Fleet's pixels.
- The editor (M2): the Outline and VerticalThin carets, the smooth caret, the
  caret's scroll margins, Page Up and Down moving the caret, the wrapped
  line's wash and the badge's cut-out, the find bar's scroll inset and its
  reopening rule, no "in selection" toggle (a multi-line selection seeds the
  query with its first line), occurrence boxes on code identifiers only.
- The workbench (M3, M6): Fleet's confirm dialog with "Do not ask again", a
  folder's Delete asking, toasts and the Notifications popup with its cards'
  time, unread dot and fade, the bell's badge; Goto taking `:line`; the panel
  Search tool rebuilt (one field, the Replace row, Scope and File Mask, Group
  By, the query as the tab's title, its history); the empty pane's tiles; the
  startup page with `showEmptyStateOnLastClosedWindow` and
  `restoreWorkspacesOnStartup`; the Settings tool's workspace scope, a
  workspace's `.fleet/settings.json` overriding the user's for every key; the
  problem hover card, the problems widget's sort menu and expanded card, the
  quick-fix popup with its preview (`show-quick-fixes-preview`).
- Git (M4): a conflicted file as Fleet's three panes whatever
  `git.enable3WayDiffView` says, the result an editor on a document of the
  merge, "Mark Resolved", the Accept menus, the tag reading "Merging" or
  "Rebasing <branch>", Continue, Skip and Abort in the Git tool, the Accept
  chips on marker lines in an ordinary editor; "Create branch and checkout";
  a change's "»" reverting it in the document; rounded washes with word
  highlights; the options menu (group by directory, Amend Commit); Unsynced
  commits with an upstream; the per-change checkbox, the fold's wave and the
  push and revert dialogs' words confirmed; History's chips as filter menus, blame
  as a column as wide as its text with short dates and a bar fading with
  age, the main menu's Git rows (Sync, Fetch and Create Git Repository...
  built; Compare and Clone greyed).
- The terminal (M5): its search bar's size and first-match rule, the caret's
  blink, the tab's tooltip, pixel scrolling at 30 px a notch.
- Smart Mode (M7): the Jump to card, declaration on a declaration, the code
  vision rule, inlay hints in Fleet's pixels with the caret before each, the
  inline rename edited in the text with its pill (`weep_text::Rename`), run
  icons at tests confirmed as they were.
- The file states Fleet draws in place of banners: a struck-through tab for a
  file gone from disk, the read-only card, the big-file empty state.

**The features built.**

- `insert-snippet`: Fleet has no list and no user file. The action and Tab
  expand the prefix at the caret, snippets are rows of the completion popup,
  and a session frames its tabstops (`weep_text::Session`); rust-analyzer's
  snippet completions run one too. WEEP's own list is
  `weep/insert-live-template`, and it reads a user's `snippets/` folder.
- `toolchains` and `select-toolchain`: Fleet 1.48 lists toolchains for
  Node.js and TypeScript only, so the Rust row is WEEP's own in that form
  (the status item, the "Toolchains" selector, the Settings section).
  `weep-toolchain` holds the kinds and one resolver through which
  rust-analyzer, runs, tests, the Cargo tool, coverage and the debugger's
  build start. The choice is written to the workspace's settings file; Fleet
  keeps it in a store WEEP does not have.
- The Snapshots tool: Fleet's cannot be reached in 1.48, so WEEP's is its own
  design on the History tool's rows (`weep-history`: the whole workspace,
  restore through the editor as one undo step, delete).
- The `banner.*` bands as Fleet's component, shown on the devkit Gallery
  tool's page: no Fleet surface WEEP has uses one.
- M9's surfaces in the light theme, both skins: a warning's line-end note and
  the debugger tools' tints fixed. The cargo feature keys are now per
  workspace. The 19 theme keys WEEP read and the bundled themes lacked are
  generated from Fleet's.

**How it ended.** All 43 scenes were run on the merged tree: the M10 and M2
editor scenes pass `compare.py`; the older Windows and Mac scenes that still
fail do so on recorded form differences or on steps written for another
platform. A walk through the merged program fixed nine defects where lanes
met (a menu that swallowed every key after Escape, a per-change checkbox that
staged a whole file) and listed the rest. A fixes lane then closed that list
(Settings in a narrow pane, the Notifications popup's closing, a document
dirty only while its text differs from the saved one), and "Mark Resolved"
was brought to Fleet's one rule, read off the git index for every kind of
conflict: the result is written only when it is no longer the base's text,
else the file is staged as it stands. The branch tag's menu has Fleet's form
(branches by last checkout, a "⋮" per row, "Remote Branches" with a search
field). `coverage.py`: 166 of 203 bound
actions, 239 of 684 colour keys, 54 of 157 text attributes, 111 of 430
settings keys.

**Departures kept, each recorded where it is made.** Ctrl+N with no snippet
prefix is New File (Fleet does nothing); closing a tab with unsaved changes
asks (Fleet closes and lets autosave write); the toolchain choice is written
to settings; "Open..." (and `open`, Ctrl+O, in a workspace too) and "Add Rust
Toolchain..." are path prompts (no file chooser; `open`'s completes the path);
the Plugins tab is left out (Fleet's is a marketplace); Goto's
`file:line:column` goes to that line and column (Fleet takes the last number
as the line); a `dependsOn` chain ends at a step that exits non-zero,
cannot start or is ended by a signal, and the run tab says which step, how,
and what did not run (Fleet runs the next step whatever the exit code; the
user's decision, `docs/fleet-probe.md`, "Leftover gaps: run-gaps").

**Left.** macOS and Windows: nothing of M10 has been seen there, and the
values measured on Linux alone are marked as such. A client-side caption on
Linux (Fleet draws three round buttons and a border; what it takes is
written up in `docs/fleet-probe.md`, "M10 forms: editor-probe"). The usages
panel's "open in tool" mark, the problems badge's stacked form,
`rename.autoRenameOnTyping`, Fleet's frozen wrap during a rename, the conflict
result as an editor in the tui skin, a Compare tool (the Compare rows and
Clone... are greyed), the scroll-to-bottom button Fleet does not show, the soft wrap's
continuation indent (its break is Fleet's; Markdown wraps always, as Fleet's does:
`docs/fleet-probe.md`, "Leftover gaps: editor-gaps"), the Search tool's match fill (`#6C4B18`, no key gives it), and
the open list of the walk. M8's estimates wait for a Fleet debugger.

**Ported after M10.** The Markdown preview beside a `.md` file's editor, in
Fleet's three layouts (right, below, alone) with its layout button and
`toggle-split-preview`, and Fleet's five `markdown/*` edits as Fleet makes
them (`docs/fleet-probe.md`, "Ported leftovers: markdown-port"); the page
itself stays an estimate, since Fleet's JCEF never painted on the probe's display. Seen
since in the light and `dark_purple` themes, at zoom 0.8 and 1.5, in a split and a second
window, its images, lines and Below layout fixed (`docs/fleet-probe.md`, "Leftover gaps:
editor-gaps").

#### M11 The language seam (L; built 2026-12-03, the tools' seams 2026-12-05 on Linux; built and tested on macOS and Windows 2026-12-05)

WEEP knows one server, one adapter, one test runner and one build tool, each
by name. This milestone makes the place a second one goes, with nothing new
on the screen.

- A language table in a gpui-free crate: names and file patterns, grammar and
  queries, comment marks, servers, adapter, test runner, build tool,
  manifest, toolchain kinds, `run.json` types. Rust is its first row, moved
  in with no change of behaviour.
- More than one server on a file (a type checker and a linter), their
  answers merged; a server per workspace root.
- The seams M9 left Rust-shaped (`rust_tools.rs`, `weep-cargo`,
  `weep-crates`, `weep-run::testing`) behind what the common tools ask for:
  a test protocol, a build tool, a manifest.
- A missing server or adapter: what was looked for, where, and the line that
  installs it, with an offer to run that line into WEEP's own folder.
  Nothing downloaded unasked.
- The table of WEEP's own ids moves out of `docs/rust-tools.md` into a
  document of its own.
- Proof: TypeScript and JavaScript to rungs 0 and 1, with a TypeScript
  server (chosen per project, see the web pack) and ESLint together on one
  file. It is the first step of the web
  pack, the second priority, and it tries the seam where it is hardest: two
  servers on a file. The adapter's side of the seam is not proved here; the
  web pack's debugger does that.

**Built** (2026-12-03, branch `m11`; `docs/fleet-probe.md`, "M11").

- The table is `crates/weep-lang`, with no dependency: a row per language
  and a row per server. Rust is the first row and behaves as before (seen
  with the real rust-analyzer: diagnostics with their related labels,
  inlay hints, code vision, run icons, the linter's item, quick fixes with
  the preview, completion typed and asked for). `weep-syntax` takes a
  file's grammar, name and comment marks from it, `weep-lsp` a file's
  language id and a server's lookup, settings and install line, the app
  which servers a file gets.
- Several servers on a file (`workspace/smart.rs`): each of the language's
  rows is started in its root (a row says whether that is the workspace or
  the outermost folder with one of its markers, tested; every row so far
  says the workspace) and looked up there, its toolchain the one chosen
  for the deepest root holding it (tested in `weep-lsp`'s `servers.rs`),
  all are told the text, a request goes to the first
  that answers its method, diagnostics and their related spans' labels
  are kept per server by the document and shown together in document
  order, code actions are asked of every
  server that offers them and applied through the one that offered each
  (quick fixes before the other kinds when several answer; of several,
  those in after 1.5 s are shown without the rest, and a later answer is
  dropped, tested). A server that
  exits keeps its place in the list, so a reply's index still names it.
  A server that publishes nothing by itself is asked
  (`textDocument/diagnostic`, `weep_lsp::pull`): ESLint's does.
- A missing server: one notification with what was looked for and where
  and the row's install line; where the row names a package manager that
  installs into a folder and it is on `PATH`, a link, "Install into WEEP's
  folder", runs it into `servers/<id>` in WEEP's config folder on the
  click and starts the server for the open files. A linter's row may say
  it runs only where the project has its configuration
  (`Server::needs_marker`), so ESLint is neither started nor missed
  elsewhere. A TypeScript server's own download of `@types` packages is
  off unless `weep.typescript.disableAutomaticTypeAcquisition` is false.
- The ids table is `docs/weep-ids.md`.
- The tools' seams (2026-12-05; decided to cut now, before the second
  user). The fields of a row are read: `crates/weep/src/pack.rs` is the one
  place where `test_runner`, `build_tool`, `manifests`, `adapter`,
  `run_types` and `toolchain` reach code, each name looked up in the crate
  that implements it, as a toolchain kind already was in `weep-toolchain`:
  `weep_run::testing::runner` (a `Runner`: is this command a test run, the
  command the tool starts for it, what the machine offers, the plan that
  reads the run, the configuration that debugs one test),
  `weep_cargo::build_tool` (a `BuildTool`: the packages, a build's
  machine-read messages, coverage), `weep_crates::help` (manifest help),
  `weep_run::cargo::debug_build` (the build before a debug session) and
  `weep_dap::find_adapter`. So the Tests tool follows a configuration with
  the runner of its type's language (a `command` row is asked of each
  runner), the build tool's tool reads the build tool whose manifest is at
  the root, manifest help goes to a file some row calls a manifest, a run
  tab asks a type's build tool for its messages, the debugger takes the
  adapter of the type's language (LLDB's for a `command` row and an
  attach, as the adapter for a program of no known language) and builds
  first where the type's build tool says so, the Run & Debug popup's
  Debug button and a configuration's icon come from the type's row, and
  the toolchain kinds are the ones rows name. No tool names libtest,
  cargo or lldb-dap to find them. Rule 4: Tests, Coverage and the build
  tool's tool are in the `+` chooser and Goto's Tools only where the
  workspace holds a file (or a manifest) of a language that has the rung;
  the debugger's tools and Call Hierarchy need no language and stay.
  Deliberately thin: Rust's are the only implementations, and what each
  hands back keeps its own shape (libtest's plan and events, cargo's
  packages, targets and features, crates.io's survey), drawn by the same
  files as before (`test_tool.rs`, `cargo_tool.rs`, `workspace/cargo.rs`,
  `workspace/manifest.rs`). Making those shapes common is M12's, with the
  second user in hand. Seen (`xprobe.py`, release build, scratch profile):
  on a Rust fixture the Cargo tool with the package's four targets, a
  `cargo test --lib` row run in the Tests tool through the helper (2
  passed, 1 ignored, the tree), a `cargo` row debugged (the build with its
  JSON messages, then lldb-dap's line, the Debug tool opened), the
  toolchain's item, and in a folder with a `Cargo.toml` the version hints
  and crate names' completion; in a folder with Markdown, TypeScript and a
  `package.json` and no Rust file, Goto's Tools without Cargo and
  Coverage, no toolchain item and no child process of WEEP's. The `+`
  chooser reads the same list, seen on 2026-12-05 in both skins: without
  the three on a web fixture, with them on a Rust one and, within 4 s of
  the start, on one whose only Rust package is in a subfolder.
- The proof: JavaScript (with JSX), TypeScript and TSX at rung 0 (the
  grammars' highlighting on Fleet's keys, folds, the outline's symbols,
  comment marks, fences in the Markdown preview) and rung 1 with vtsls
  (else typescript-language-server) and ESLint's server on one file. Tested
  against the real servers (`weep-lsp`'s `web.rs`) and seen in the app: a
  checked `.js` file with the type server's error and ESLint's two, one
  popup with both servers' fixes, ESLint's fix applied through its own
  command.
- The web languages' file icons and `complete-statement` (2026-12-05):
  WEEP's own outline monograms "JS" and "TS" and an atom for `.jsx` and
  `.tsx`, as Fleet's tiles and atom are, chosen by the file's row in the
  table; in the tui skin `▲` yellow and blue and `⊛`. `complete-statement`
  takes Rust's form with the web languages' words: the `;`, the `,` of a
  list's item, a block head's body (`if`, `for`, `function`, `class`, a
  method in a class body, ...), statements over several lines; a line of
  JSX only opens the line below (`weep-syntax`'s `complete.rs`, tested).
  Both seen in the app in both skins.

**Left.**

- Of the tools' seams. Where the web pack will bend them: a row has one
  `test_runner`, and JavaScript has three (`jest`, `vitest`, `mocha`, each
  its own `run.json` type), so the runner must hang on the type, not the
  language; a `Runner`'s plan, parser and events are libtest's (packages
  and binaries in the tree's upper levels, `Setup`'s helper and triple),
  and a second runner makes them an enum or a trait; `BuildTool::load`
  gives cargo's `Workspace` (target kinds, features), where `package.json`
  has scripts and no features; one build tool a workspace root, where a
  repository may hold a `Cargo.toml` and a `package.json`; manifest help's
  survey and completion are called in `weep-crates` directly, with the
  crates.io registry in the workspace's state. Still Rust's by name: the
  run icons of a source file (`run_icons.rs` reads rust-analyzer's
  `experimental/runnables`, behind the server row's `rust_analyzer` flag),
  the Cargo tool's own words and its `rust-analyzer.cargo.features` keys,
  the file and field names `rust_tools`, the Settings page's "Rust"
  toolchain row, and `weep.tests.runner`'s values. Not gated by presence:
  the actions of the three tools in Goto's Actions and the keymap
  (`weep/tests/*`, `weep/cargo/*`, `weep/coverage/*`), which still answer
  in a workspace with no Rust file.
  **Settled** by M12 and the web pack (2026-12-08, `docs/web.md`): the
  runner hangs on the type (`vitest`, `jest`, `mocha`, and `node` with
  `--test`, beside `cargo`); the plan, reader and events are neutral, and
  four web runners use them, with a failure event and the source-file
  questions added; `package.json` is a `Project` of scripts beside cargo's
  packages; a repository with both manifests shows both projects under one
  tab, "Cargo and npm"; manifest help is called through
  `Helper::survey_at`/`complete_at`, each registry inside its helper; a
  source file's run icons come from the runner seam where no server gives
  them (`run_icons.rs`'s `source_rows`); the actions are gated by presence
  (M12). Still Rust's by name: the files and fields named `rust_tools` and
  `cargo`, the ids, and `weep.tests.runner`'s values (libtest's alone).
- The quiet test, run as scenes on 2026-12-05 (`tools/fleet-probe/quiet.py`;
  `docs/fleet-probe.md`, "M11's end"): every scene on the tree and on the
  commit before that day's lanes, 311 shots each, the same `compare.py`
  verdict on all and the same as M10's table but `light`'s four, whose
  scan now crosses text that inlay hints lengthen (older than M11's end; the
  scan is to move). Under an execve trace neither build starts `node`, a
  TypeScript server or ESLint on the Fleet fixture. Left: Fleet's shots are
  M10's, not taken again.
- With the build tool read at the root only, a workspace whose Cargo
  package sits in a subfolder offers the Cargo tool (the language is
  present) and the tool shows its empty state.
- A server's root other than the workspace's (`Roots::Marker`) is tested
  and used by no row (rust-analyzer keeps one server per workspace).
- A second server's formatting is never asked for (the on-save pipeline
  is the web pack's step 2; **settled** 2026-12-08: Reformat Code and a
  save run the reformat's steps, the first server that formats, then
  Stylelint, ESLint's fix-all action through its own server and Prettier,
  `docs/web.md`, step 2). The labels per server and the code actions'
  wait were seen on 2026-12-05 (the type server's related label beside
  ESLint's problems; with a stand-in linter that never answers, the popup
  between 1.5 and 2.0 s with the other server's fixes). Seen then and not
  settled: the problem hover card stays beside an open quick fixes popup,
  and a two-row popup's preview is cut to its width.
- The web languages have no `weep-toolchain` kind (Node is the web pack's
  step 4; **settled** 2026-12-08: `weep_toolchain::node`, the four web rows
  naming the kind `node`, `docs/web.md`). TypeScript's version is whatever
  the server finds. Their `complete-statement` always ends a statement
  with `;`, whatever the project's style.
- macOS and Windows unseen; on Windows npm is `npm.cmd`, which the install
  finds on `PATH` but has not run. (The web pack ran nothing there either.)

What an older branch showed (`roadmap-leftovers`, `de958dc`, built before
this milestone was written and not merged; looked at again 2026-12-02). It
ran eight servers from a table in `weep_lsp::servers`: rust-analyzer,
`vscode-json-language-server --stdio`, `taplo lsp stdio`, `marksman server`,
clangd, gopls, `basedpyright-langserver` else `pyright-langserver --stdio`,
and `typescript-language-server --stdio`, each tested against the real
server. Taken from it: `Client::provides` and `client::advertises` (a
request goes only to a server whose capabilities or a later
`client/registerCapability` say it answers; registrations are kept by id),
and `workspace/workspaceFolders` answered with the folders `initialize`
sent. Worth taking when the table is built: a server per row and root, the
root being the outermost folder in the workspace holding one of the row's
markers (`Cargo.toml`, `go.mod`, `tsconfig.json`), else the workspace, so a
Cargo workspace keeps one rust-analyzer and a Go module in a subfolder gets
its own gopls; a file outside the workspace going to a running server of
its row; a server's own section answered as `{}` rather than `null` when
the user set nothing (gopls and pyright want an object; pyright also asks
for basedpyright's sections); rust-analyzer's experimental client
capabilities sent to it alone; the JSON server advertising no formatting
unless `initializationOptions.provideFormatter` is set, and gopls sending
no semantic tokens unless `semanticTokens` is on. To avoid: one server per
file (the first row matching wins), per-server behaviour as `match` on the
server's name instead of fields of the row, servers looked up on `PATH`
beside `weep-toolchain`'s resolver, settings under `weep.lsp.<section>.*`
where Fleet has keys (`lsp.clangd.arguments`, `python.*`, `go.*`), and a
missing server shown as a "not installed" line in the lightning's tooltip
where Fleet's form is a notification with actions and rule 4 wants the
install line.

#### M12 The common tools (L)

The "Missing" and "Rust" rows of the table above that every pack will want:
Tests, Coverage and the build tool's tool made common; Problems for the
workspace; Structure; Bookmarks; TODO; type hierarchy and implementations
for any server; recent locations; the snapshots list; snippets; run
configurations and Git's commits and branches in Goto; the author as code
vision; the per-language slots in the language table (the build tool's tool,
the toolchain's and the checker's status bar items). The list is the
platform diff's; a live pass on two IDEs at once says what each does, so
that only what both do is taken as the platform's.

**Built 2026-12-07 on Linux**, in ten lanes at once, each in a worktree of
its own and merged after. The live pass ran RustRover 2026.3 and WebStorm
2026.3 side by side on all of it
(`../jetbrains-probe/platform/reports/01-common-tools-live.md`, 166 shots);
each lane took what both do and looked at Fleet first for a form. Ids are in
`docs/weep-ids.md` ("The common tools (M12)"), estimates in
`docs/fleet-probe.md` (a section per tool), the tui forms in
`docs/tui-skin.md`.

- **The Tests tool made common** (`weep_run::testing::runner`). A runner
  hangs on a `run.json` type, not on a language (`Language::test_runners`,
  Rust's `[("cargo", "libtest")]`), so a language may have several; a
  `command` row is still asked of each. What a runner hands back is a
  `Plan`, a `Reader`, neutral `TestEvent`s (suites, not binaries) and a
  `Dialect` (how a name splits into rows, what the two sides of a failed
  comparison are called, the benchmark unit); the tree's levels are the rows
  above a suite, the suite, the groups a name gives, the test.
  `test_tool.rs` names no runner. Rerun Failed is something a runner offers
  (in the live pass RustRover had it and `node:test` did not), and the
  button shows only then. A second runner in `weep-run`'s tests (a line
  protocol a shell script speaks) uses every part of the seam against a
  real process. `weep/tests/*` leave Goto's Actions and the keymap where no
  language present has a runner. One change it forced: output sent while a
  test runs is kept when the result brings none.
- **The build tool's tool, Coverage, manifest help and the three slots**
  (`weep_cargo::build`). A build tool reads a `Project`: a tree of `Node`s
  with what each starts, optional check boxes and presets, the settings
  keys its choices are written to, and a coverage run as per-line hits.
  Cargo's is one (`weep_cargo::project`), a scripts manifest in tests the
  second. Manifests are found below the root (the root's files and the
  file index, so not what git ignores), the shallowest first, skipping what
  a read project covers, eight per build tool; a package in a subfolder
  shows, and several projects each get a row. Manifest help is a `Helper`
  per build tool with its registry inside (`weep_crates::help`). The
  checker's status item is a `weep_lsp::checker::Checker` named by the
  row's new `checker` field; the toolchain's item and the Settings rows
  take their words from the kind. Neither IDE shows a toolchain item, so
  that one rests on Fleet's `toolchains` alone. `weep/cargo/*` (now
  `weep/build/*`),
  `weep/coverage/*` and `weep/linter/*` are gated by presence.
- **Problems for the workspace** (`problem_store.rs`, `problems_tool.rs`,
  `workspace/problems.rs`). One store: what servers publish for any file,
  open or not, by server; open documents' problems as the document has
  them; the last build's compiler messages; merged so that a problem shows
  once. Rows by file with the widget's tags as counts and filter (errors
  cannot be hidden, as in both IDEs), the widget's "Sort by". Fleet has no
  such tool. One list, not the IDEs' File and Project Errors tabs: the File
  tab is Fleet's widget; every severity a server sends is listed. The tool
  starts nothing.
- **Structure, as Fleet's Symbols tool** (`weep_syntax::outline`,
  `structure_tool.rs`). Fleet 1.48 has it (`new-symbols-tree-tool`,
  `jump-to-symbols-tree-tool`), so the ids, the name and the behaviour are
  Fleet's, seen in Fleet through `xprobe.py`: every node open, source
  order, the caret's node selected, a click or an arrow moving the caret
  with the focus kept, Enter handing the focus to the editor, the indent
  measured (24 px). From the IDEs, two switches Fleet lacks:
  `weep/symbols-tree/sort-alphabetically` (off) and
  `weep/symbols-tree/follow-caret` (on, Fleet's way; off in both IDEs).
  The symbols are the popup's, so the two cannot disagree.
- **Bookmarks** (`bookmarks.rs`, `bookmarks_tool.rs`,
  `editor/bookmarks.rs`). A store on the breakpoints' pattern, whose
  edit-following code is now generic (`breakpoints::OnLine`): lines
  followed through edits, a deleted line's bookmark kept as invalid and
  restored by undo (both IDEs), renames and deletes through WEEP, kept in
  `layout.json`. `weep/toggle-bookmark` at every caret, next and previous
  in line order with wrap, the gutter's right-click menu, a mark in the
  fold column beside a breakpoint, the tool by file with a description
  renamed in place. IntelliJ's chords in the `intellij` preset
  (`assets/keymap/intellij-weep.json`).
- **TODO** (`weep_search::todo`, `todo_tool.rs`). On Text Search's walk and
  rows; both IDEs' patterns (`\btodo\b.*`, `\bfixme\b.*`,
  case-insensitive; `weep.todo.patterns`), comments only (the syntax tree's
  comments, `SyntaxTree::comments`; every match in a file of no known
  language), a block comment one row, indented lines below part of the
  same TODO. Follows unsaved text; a file rescanned 300 ms after its
  edits. The editor paints TODOs with Fleet's `comment.todo`.
- **Goto's other kinds** (`weep_search::everywhere`, `goto/kinds.rs`).
  Fleet's Goto has none of them (seen). A typed query adds groups after
  "Found": Run Configurations, Branches, Snapshots, Snippets, Commits, five
  rows each; a branch that starts with the query leads, as in both IDEs.
  Enter on a branch shows it in History and never checks out, a commit
  matches by hash prefix only and opens History on it (both as the IDEs),
  a run row runs and Alt+Enter debugs (the Run & Debug popup's keys).
  `weep/goto/git` is the titled list. No `git` process before a query is
  typed.
- **Recent locations** (`recent_locations.rs`, `goto/locations.rs`).
  `weep/recent-locations` in the Goto frame: the file, the enclosing
  symbol, how long ago and five highlighted lines a place, newest first,
  25 at most, a "Changed" chip the same action toggles, Delete removing a
  row, typing filtering on the code; Ctrl+Shift+E in the `intellij`
  preset. Recorded where the navigation history records, when an editor
  is left and on every edit; a place's line follows the edit log; kept in
  `layout.json`.
- **Type hierarchy and the marks for any server** (`weep_lsp::hierarchy`,
  `impls`, `weep_syntax::relations`). The three type hierarchy requests,
  shown in the Hierarchy tool (the Call Hierarchy tool renamed) with a
  switch between subtypes and supertypes; `weep/type-hierarchy`. The
  gutter marks no longer read rust-analyzer's outline: which declarations
  get one comes from the syntax tree (Rust and the web grammars), the
  targets from `textDocument/implementation`, a declaration request or a
  walk up the supertypes, each asked of the first server that provides it;
  overridden and overriding added. Fleet's `go-to-sub` and `go-to-super`
  are bound, and M9's `weep/go-to-implementations` is gone for the first.
  **No server in the table answers a type hierarchy on this machine**
  (rust-analyzer has none; vtsls 0.3.0 says so and refuses, against the
  WebStorm report's note): the protocol is tested against the real gopls
  and the app's side was seen through a stand-in before vtsls. Checked
  again on 2026-12-07 over stdio, each server's `initialize` and a real
  prepare request: vtsls 0.3.0, typescript-language-server 5.3.0 and
  6.1.0 (over TypeScript 5.9.3) and TypeScript 7.0.2's own server
  (`tsgo --lsp`) all refuse it, and the 7.1 release candidate's server
  registers call hierarchy alone. It will not come through `tsserver`
  (microsoft/TypeScript#63052 was refused for the JavaScript
  implementation), so the one to watch is the TypeScript 7 server
  (microsoft/TypeScript#45877): a TypeScript server's `initialize` saying
  `typeHierarchyProvider` is the sign, and WEEP asks by that alone.
- **The author as code vision** (`weep_git::blame::code_author`,
  `code_author.rs`, `workspace/authors.rs`). An entry in the code vision
  row over a declaration the outline knows: the owner of most lines, `+N`,
  `new *` for uncommitted ones, as both IDEs word it; a click is Fleet's
  `git/toggle-blame`. One `git blame` a file, off the main thread, again
  when HEAD or the file changed. `weep.editor.showCodeAuthor`, **off by
  default** where both IDEs have it on: Fleet shows no author, and off
  keeps Fleet's scenes as they were.

**The closing look** (2026-12-07; the merged tree as a release build,
`xprobe.py`, a Rust fixture with a nested package and two authors' commits
and a web fixture with no Rust). Every surface above was opened in one
session in the fleet skin and, less far, in the tui skin (not exercised
there: next and previous bookmark, the type hierarchy and the two go-to
ids, the author entry's click, Goto's commit, run, snapshot and snippet
rows, a target run, Rerun Failed). On the web fixture neither Tests, Cargo
nor Coverage is in Goto's Tools, none of their actions nor the linter's in
Goto's Actions, no toolchain or checker item shows, and Symbols,
Bookmarks, Problems, TODO and recent locations work. Bookmarks,
breakpoints and recent locations come back after a restart. Found and
fixed: WEEP stopped ("cannot read Workspace while it is already being
updated") on Refresh TODO and on any file created, renamed or deleted once
the TODO tool had scanned, the scan reading the workspace from inside its
own update (now deferred, `workspace/todo.rs`); Goto listed a Snippets
group for almost any query, a snippet's short key matching scattered
letters (now only a key the query is, starts or holds as a word).

**The quiet test** (`tools/fleet-probe/quiet.py`, the merged build against
the commit the branch started from, both release; Fleet's shots are M10's):
45 scenes, 325 shots a build, `compare.py`'s verdict the same on every one
(40 pass, 133 differ, 81 with no Fleet shot, 71 with no scan), 282 of them
the same to the pixel. What differs by M12: the new tools' rows in Goto's
Tools and the `+` chooser, the Settings pages with the two new rows, and
the Snippets group since removed. Under an execve trace both builds start
the same programs and no `node`; the merged build alone runs
`git for-each-ref` in 11 scenes, Goto reading the branches once a query is
typed (the same program, a new subcommand; not narrowed to its call).

**Left.**

- **The gaps closed after the closing look** (2026-12-07, each seen on a
  screen in both skins; `docs/fleet-probe.md` and `docs/tui-skin.md` have
  the forms). A panel's tab row too narrow for its tabs scrolls under its
  `+` as Fleet's does (measured in Fleet: nothing shrinks, a cut end
  fades, a clicked or opened tab is brought in whole; `tiling::RowScroll`,
  `workspace/tab_strip.rs`). The focus rests on something on screen after
  a restart, so keys answer with the file tree not shown. The tui `+`
  chooser stays inside the window and scrolls. A warning that went
  missing after a save was WEEP's doing since M11: rust-analyzer publishes
  and also answers a pull, without the check's diagnostics, and the
  answer replaced the published list; the two are now two lists. The
  Symbols tool, its popup and Goto's symbol rows draw Fleet's badge for a
  kind and Fleet's label for an impl. The Tests tool's tui toolbar fits a
  narrow panel. The tui code vision row separates its entries; glyphs the
  tui font lacks are gone from the TODO tool and the snapshot row. WEEP's
  own chords in the `intellij` preset come one way
  (`intellij-weep.json`, `weep_keymap::Keymap::merge_preset`). The
  closing look's "Tests tree drops the passed row after Rerun Failed" was
  no defect: the row was below the fold of a stacked tool.
- **A second round and the final look** (2026-12-07). Closed: only
  glyphs the bundled JetBrains Mono has are drawn, seven it lacks
  replaced (`↵` in every hint row by `⏎`; `skin::glyph_tests` reads the
  fonts and fails on a literal they lack); a recent location's time kept
  whole and its symbol cut; the Search, TODO and Snapshots rows' blank
  cells; the tools ordered by name ignoring case; a narrow Tests header
  giving way before its buttons; the Symbols tool listing what Fleet's
  lists for Rust, TypeScript, JavaScript, TSX, TOML, JSON and Markdown,
  each seen in Fleet first, with Goto's symbol search still finding what
  the tool leaves out and the Symbols in File popup listing the tool's
  rows as Fleet's does; the crumbs Fleet's one name, the innermost symbol
  holding the caret, where WEEP showed the chain to it
  (`docs/fleet-probe.md`, "The Symbols tool against Fleet's, per
  language"). The final tree's release build was then looked at in both
  skins, every fix above and M12's own surfaces again. Found there and
  fixed: WEEP stopped on a file renamed, created or deleted while the
  Search tool held results (the TODO tool's fault of the closing look,
  in the Search tool and Goto's Text Search since before M12; their
  rescans are deferred too). The quiet test again, this build against
  `main`: 45 scenes, 325 shots, `compare.py`'s verdict equal on every
  one, 210 the same to the pixel; of the 115 others 64 are the crumbs now
  one name, the rest the Settings rows, the new tools' rows, badges in
  Goto, the focus now kept after Goto closes, and noise. Both builds
  start the same programs; the new one alone runs `git for-each-ref`, in
  the 11 scenes that type into Goto.
- Still open from the final look: a syntax error is listed twice after a
  save, once as rust-analyzer's own and once as the check's from rustc,
  with the editor's badge counting 2 (two true reports the pull's answer
  used to wipe one of; whether to fold them is not settled, and Fleet was
  not seen on it); once, not again, a closed file's check warning was
  missing from the Problems tool for some seconds; in a narrow panel the
  tui headers of the TODO, Search and Problems tools and the Snapshots
  row run their button into the words, the fleet skin's Tests header
  shows a bare `…` for each count and at the narrowest lets the buttons
  past the edge, and the fleet skin's Problems row drops its message and
  cuts its place; the Settings search field's tui prompt has no blank
  cell. Older than M12: in the tui skin an island's frame line runs
  through the active tab's text; a keymap preset is applied at startup
  only; the recent files list keeps a renamed file's old name; which
  tools a panel held is not kept across a restart. Still different from
  Fleet in the Symbols tool: a TypeScript type alias keeps its name
  (Fleet's row reads `interface`), the popup keeps Goto's indent, a JSX
  badge's `<>` is the font's ligature.
- The second user is still to come: each seam has one real implementation
  and one in tests. `rust_tools.rs`, `cargo_tool.rs`, `CargoState` and the
  crate `weep-cargo` keep their names though what they hold is common; the
  build tool's tab reads "Cargo" for any build tool. For the owner to
  decide, ids that name cargo or a Rust command for something common:
  `weep/cargo/jump-to-tool`, `weep/cargo/refresh`,
  `weep.cargo.registryLookups`, `weep/linter/use-check`,
  `weep/linter/use-clippy`, `layout.json`'s `cargoFeatures`.
  **Decided** 2026-12-09: neutral ids with the old ones as aliases;
  `weep/build/jump-to-tool`, `weep/build/refresh` and `buildChoices`,
  `weep.cargo.registryLookups` kept as crates.io's own
  (`docs/weep-ids.md`).
  The second user came with the web pack (2026-12-08, `docs/web.md`):
  four test runners, npm's build tool with its coverage and manifest help,
  the Node.js toolchain kind. The tab and Goto's titles now name the build
  tools present; the names and ids above stay for the owner.
- Tests: Show Passed and Show Ignored, export, gutter icons taking a
  test's status; a test that is also a container (Go's subtests). Of
  several projects of one build tool only the first keeps its choices.
  Coverage runs one project. Problems: quick fixes on a row, a count on
  the tab. Symbols: no button for the two switches, which last a session.
  Bookmarks: mnemonics (both IDEs' grid popup has no Fleet form), lists.
  TODO: the IDEs' other tabs and filters. Goto: no "more" row past five.
  Recent locations: a deleted row stays in back and forward. A member
  that both implements and is overridden shows one mark.
- Not determined by the live pass: the bookmark chords (F11 reached the
  IDEs as Alt+F11 under Xvfb), how far apart two recent places must be
  (WEEP merges within 3 lines, an estimate), whether Project Errors keeps
  a closed file, the Coverage view (not observed in either IDE).
- **Windows** (2026-12-07): the release build packaged
  (`tools/windows/package.ps1`, its checks passing) and CI's Windows
  recipe run, which leaves the adapter tests out (no `lldb-dap` there):
  1,563 passed and 6 failed, all six fixed in `d4bac8c`. After the fixes
  the three crates they touch passed, and the whole recipe was run again
  at `bdfe718`, the Mac's two fixes in it, from a clone on the machine's
  own disk: 1,570 passed, none failed. One fault was
  WEEP's own and not only a test's: a drive letter went to a server in
  upper case where rust-analyzer answers in lower, so its locations did
  not equal WEEP's (three live tests; now written in lower case). The
  rest were the tests': paths compared as text, cargo's names with the
  `\\?\` prefix, a `CARGO_TARGET_DIR` in the environment. Seen on a
  screen in the fleet skin, through `winprobe.py` on a generated Rust
  fixture (38 shots in three scenes): the new tools in Goto's Tools;
  Symbols following the caret; bookmarks toggled, in the gutter and in
  the tool, next bookmark; TODO with a TODO and a FIXME; the Problems
  tool with the check's warning; Goto's branch row and `weep/goto/git`;
  the Cargo tool's targets; the code vision row, the gutter marks and the
  two status items; a module's tests run from its symbol with the tree
  and the panic text; Rerun Failed keeping the passed row; the call
  hierarchy with a caller in `benches/`; recent locations after an edit
  with the Changed chip; and a bookmark and the recent locations back
  after a restart. Not covered there: the tui skin, a web-only workspace,
  the author entry, the type hierarchy, a coverage run, the debugger.
- **macOS** (2026-12-07): built, the whole test suite passing (1,613
  tests in 49 targets, the app's among them) after two faults the tests
  found, both fixed, and the release build looked at. DuckDB's
  statement parser was a connection a thread, closed by the thread's
  destructors after DuckDB's own thread-local state was gone (a crash in
  `duckdb_edits` on every run; now one connection for the process, never
  closed, `3d1fe5b`). The M9 debug fixture's main stopped before both
  workers had settled, so the parallel stacks test now and then found
  three stacks (main waits 150 ms first, `e48fffb`; the race is made
  narrow, not removed). Seen on a screen in the fleet skin, through the
  Mac's probe driver on a generated Rust fixture (39 shots in two
  scenes): the checker's and the toolchain's status items; a bookmark
  toggled, its gutter mark and its row in the tool; the Symbols tree; the
  Cargo tool's package with its targets; Goto's Branches group and
  `weep/goto/git`'s branch and commit; the Problems tool empty on a clean
  fixture; TODO with a TODO and a FIXME in two files; a test run from its
  function with the tree, the time and cargo's line; the call hierarchy
  with its callers; recent locations after three jumps with symbol, time
  and preview; a snapshot made and listed; a bundled snippet leading the
  completion; the author entry in the code vision row with
  `weep.editor.showCodeAuthor` on. Coverage did not run: the `llvm-cov`
  on PATH was LLVM 21 against rustc's LLVM 23, and the tool said so and
  named `LLVM_COV`, so the stripes and the per-file rows are unseen
  there. `weep/type-hierarchy` on a struct left the call tree in the
  Hierarchy tool and raised a notification, which was not opened. Toggle
  Bookmark also brought the Bookmarks tool to the front; whether it
  should is not settled. Not covered there: the tui skin, a web-only
  workspace, Rerun Failed, manifest help (the fixture has no
  dependencies), run configurations in Goto, a restart, the debugger.
  Both machines' shots are kept beside the checkout, in
  `../weep-probe/m12/` (`macos`, `windows`).
- Found on Windows, none of them Windows': a jump through Goto (Symbols in
  File, a symbol row, Text Search) within one file adds no recent location
  and no `back` entry, `open_goto_target` never recording the place it
  leaves (Fleet not yet seen on it); the open files are not kept across a
  restart (`layout.json` has no field for them); in a narrow editor
  region the empty pane's tiles and recent files are cut at the left edge
  (not looked into; thought older than M12).

#### The packs (each M to XL)

Each climbs the ladder for its language and ends with its own document, as
`docs/rust-tools.md` is M9's. The order is the owner's (set 2026-12-02):
Rust, databases and the web first, then C#, Python, Go and Java.

1. **Rust** (RustRover). Done to rung 6 in M9. What stays is the "Left"
   lists in `docs/rust-tools.md` and, from the probe's tiers, what was not
   taken yet: the paste handlers, surround-with and complete statement,
   structural search and replace, a profiler's views. Rust stays the pack
   every common tool is tried on first.
2. **Databases** (DataGrip; XL). Probed 2026-12-02
   (`../jetbrains-probe/datagrip/reports/00-synthesis.md`). Steps 1 to 8
   built 2026-12-03 to 2026-12-06 in `crates/weep-db` and the app, and the
   pack closed on 2026-12-06; the record is `docs/databases.md`. No server
   gives any of this, so it is native work that stands alone, and what
   needs JDBC is out. Three databases done well: SQLite, PostgreSQL and
   DuckDB (the owner's choice over MySQL, 2026-12-02; DuckDB is embedded,
   reads CSV and Parquet, and attaches the other two); MySQL is a later
   fourth. Every id is WEEP's own. The eight steps: the connection file
   with no password in it, drivers and connecting, introspection with a
   cache, the explorer, the console on a plain `.sql` file, the grid (also
   a CSV file's viewer), the grid's editing where the row's key is known,
   completion and the first inspections.
   - Closed as "When a phase 2 milestone ends" asks, on Linux
     (2026-12-06): PostgreSQL, DuckDB, the password prompt and the keyring
     seen in the running app, every surface seen in the tui skin on
     SQLite and its forms written in `docs/tui-skin.md`, and the quiet
     test run (one leak found and fixed: the grid's and the CSV table's
     actions listed in Goto in every workspace). The passes fixed what
     they found, among it a stored password sent to another server under
     the same connection key, two sessions on one DuckDB file being two
     databases, and a lost PostgreSQL connection never noticed;
     `docs/databases.md`, "The closing pass", has all of it.
   - What stays is that document's "Left" lists and its "What was seen"
     table (macOS and Windows unseen, their keyrings too), four points left
     for the owner in its quiet test (a database git ignores below the
     root, the status item for a `.sql` file from outside, the two-second
     look for the connection files, actions answering from a keymap), and,
     from the probe's tiers, what was not taken yet: native export and
     restore, joins across connections through DuckDB, parameters,
     history, the query plan, schema compare, diagrams, import.
   - Out, as that document says: exact errors in every dialect, the 13
     inspections that need a type system, database debuggers, any
     database reached only through JDBC. All eight IDEs bundle these
     tools, so every later pack gains from them.
3. **Web** (WebStorm, and what seven of eight IDEs bundle; XL). Probed
   2026-12-02 (`../jetbrains-probe/webstorm/reports/00-synthesis.md`; two
   static lanes and a live one). After M11, whose proof is its first step.
   WebStorm runs two engines on every file: its own, for navigation,
   refactorings, the formatter and most inspections, and a TypeScript
   service for errors, types, completion and hints. WEEP has the second
   kind only, and here it is strong: of 74 language features 38 ride on
   what the open servers send, 21 are native work, 15 need WebStorm's
   engine. Around the code (running, tests, debugging, linters) nothing
   needs it. Fleet already has the `run.json` types (`npm`, `node`, `jest`,
   `vitest`, `mocha`, `nodeAttach`, `browser`) and the keys (`nodejs.*`,
   `prettier.*`). In order:
   1. JavaScript, TypeScript and TSX at rungs 0 and 1. The server is a
      rule, not a name: TypeScript 7 ships no `tsserver` and offers no
      refactorings or type hierarchy yet, and every framework plugin needs
      a TypeScript 6, so `vtsls` over a TypeScript 6 is the default, the
      project's own compiler is used where it has one, and the TypeScript 7
      server is a choice (all checked against the packages);
   2. ESLint as a second server on the file, Prettier on its CLI, and the
      on-save pipeline (Stylelint, ESLint, Prettier, in that order, all
      off by default as in WebStorm);
   3. HTML, CSS and JSON through their servers, with CSS and script inside
      HTML;
   4. `package.json`: scripts as run icons, the Node runtime as the
      toolchain, version help on the pattern of `weep-crates`;
   5. tests: WEEP's own small reporter for each runner (Vitest, Jest,
      Mocha, node:test), shipped with WEEP and passed to the user's test
      run as WebStorm passes its own, since the runners' own outputs are
      uneven, with those outputs as the fallback; the gutter icons from the
      syntax tree;
   6. debugging Node and Chrome through vscode-js-debug over DAP, which
      needs a session per child process in `weep-dap`;
   7. the frameworks, a server each, in the owner's order: Vue, Tailwind,
      Svelte, Astro. React needs nothing beyond TypeScript. Angular is not
      planned (its server needs a TypeScript 6 beside it).

   Out: the refactoring dialogs (Change Signature, Pull Up, Extract
   Superclass, Safe Delete), about 110 of WebStorm's intentions, its
   formatter's 250 options (Prettier stands in; without it the TypeScript
   server's formatter), Live Edit. None of these servers is on a machine
   by default, which is what rule 4's asked-for install is for.
   - **Built.** Step 1 with M11 (2026-12-03 and 05); steps 2 to 6 on
     2026-12-08 and 09, in five lanes at once (format, markup, package,
     tests, debug), merged and wired on the branch `web` the same days,
     then reviewed by three independent passes and fixed (2026-12-08 and
     09). The record is `docs/web.md`, with each lane's own in
     `docs/web/`. Two new crates, `weep-format` (Prettier and Stylelint on
     unsaved text, their answers as minimal edits) and `weep-npm`
     (`package.json` behind the common build tool's tool, coverage and
     manifest help); Node.js is a second `weep-toolchain` kind, Fleet's
     seven run.json types run and debug, four reporters of WEEP's own feed
     the Tests tool, js-debug runs as a server with a session per child
     process, HTML, CSS, SCSS and Less have their grammars, with embedded
     languages as layers, and they and JSON their servers. Every web process
     starts under the workspace's Node.js. Nothing goes to the network
     unless a key in the user's own settings turns it on or the user
     clicks an install.
   - The review found 26 points (`docs/web.md`, "The review"): among them
     a clean-room breach (labels and defaults read from Fleet's class
     files, withdrawn and taken again from Fleet's own page), a CRLF file
     written with doubled returns, a save lost or written under a dialog,
     a formatter's grandchild holding a save, private package names sent
     to the public registry, schema downloads a cloned repository could
     turn on, a Vitest group's icon running a sibling's tests, test runs
     installing from the network, and the debugger blocking the window
     while js-debug started. All fixed but two on Windows (the debug
     server's TCP port, its children unreaped).
   - Closed on Linux on 2026-12-09 (`docs/web.md`, "The closing pass"):
     the quiet test as scenes against the commit before the pack, the same
     verdict on all 335 shots and no process of the pack started; one leak
     found and fixed (the JSON server for `.fleet/run.json`), and three
     faults (rename without `prepareRename`, a hover's image, Coverage's
     empty words); the pack's surfaces seen in both skins, less far in the
     tui one.
   - **Step 7 built** on 2026-12-09 on `keyboard` (`docs/web/frameworks.md`,
     with a record per lane): a base lane (the language and server rows,
     markers for Tailwind's start, a TypeScript server's plugins, Vue's
     relay to vtsls, the tsdk, the three grammars generated again from
     their pinned upstreams and found the same, several servers answering
     one request), then Vue, Tailwind, Svelte and Astro in lanes of their
     own, then two reviews (the start rules and the quiet rule; requests
     and settings) and their fixes.
   - **Step 7 closed** on Linux on 2026-12-09 (`docs/web/frameworks.md`,
     "The closing pass"), with everything else merged on `keyboard` since
     `f8177b5`: the quiet test against `f8177b5` with every framework
     server on `PATH`, the same verdict on all 335 shots, the same
     programs and none of the frameworks' (no `node`, `sh` or `watchman`);
     every pixel difference accounted for (the toolbar's sizes, `target/`
     and `Cargo.lock` shown by the folder look, the Settings group
     search); the six framework scenes seen in both skins, the Settings
     page's Tab stops, group search, resets in both scopes and scrolling,
     a panel toggle, the panels' hold and files made outside WEEP checked
     on screen. Nothing found to fix.
   - What stays: `docs/web.md`'s "Left" and each lane's; the TypeScript 7
     server as a choice (step 1); step 7's "Left" (Svelte's colours and
     Tailwind's surfaces not measured against Fleet, rename, links and
     inlay hints from the first server only, the project checkers of
     decision 10); macOS and Windows.
4. **C# and F#** (Rider; XL). Where the open servers are furthest behind
   JetBrains' engine, with Java: it starts with a written list of what will
   be missing. Fleet's 26 `dotnet/*` actions and 8 keys are the forms.
5. **Python** (PyCharm; L). The first pack where the interpreter is a choice
   per workspace. The servers and the adapter are ones PyCharm runs too.
6. **Go** (GoLand; M). One server, one adapter, JSON from the test runner:
   the plainest full climb.
7. **Java and Kotlin** (IntelliJ IDEA; XL). As C#: a list of what will be
   missing first.

**Services** (L: Docker under Fleet's `docker/*` ids, an HTTP client) goes
beside the web pack, where it is used most. C and C++ (CLion), PHP and Ruby
are not in the order; PHP and Ruby wait for an install to probe.

**C and C++, rungs 0, 1 and 4** (a contribution, pull request 5,
2026-12-10; `docs/c-cpp.md` is the user's page). Rows in the table and no
app code of their own, as rule 8 wants, and no probe of CLion: nothing of
that IDE was taken.

- Rung 0: tree-sitter-c and tree-sitter-cpp (MIT) on the grammars' stock
  highlight queries (C++'s after C's, so its patterns have the last word)
  through the capture table every grammar uses, folds, brackets, comment
  marks, the symbols (`weep-syntax`'s `cc`: types, functions, methods,
  operators with the conversion ones, fields, enumerators, namespaces,
  aliases, a file's or a namespace's variables and constants, macros but
  for an include guard's name, also inside templates, `extern "C"` and
  `#if`; a member defined outside its class is a method under its class
  in the Symbols tool when the file declares the class, the class's own
  declaration of it in no list so Goto lands on the definition; macros
  shown in the tool and the kinds `Variable` and `Constant` are WEEP's
  choices, Fleet's C tool unseen) and `complete-statement`. Fleet's
  colours where the stock queries differ from them are patterns laid
  after the queries (`docs/fleet-probe.md`, "C and C++: the colours of a
  file"), and the two languages have file icons of WEEP's own. Their syntax errors
  are not problems: the text is parsed without the preprocessor, so a
  macro before a declaration reads as an error. `.h` is C; `.C` and `.H`
  are C too, extensions being matched without regard to case.
- Rung 1: one `clangd` row for both languages, on `PATH`, started once a
  project root by its markers (`compile_commands.json`,
  `compile_flags.txt`, `.clangd`, `CMakeLists.txt`), else at the workspace.
  Optional, so a missing clangd is said once on a machine as information,
  with no install line: no package manager installs it into a folder and
  WEEP downloads none. `lsp.clangd.arguments`, Fleet's own key
  (`tools/fleet-probe/out/settings.txt`), adds process arguments, from the user's own settings alone
  (rule 4: a cloned repository's `.fleet/settings.json` names nothing WEEP
  runs). Tested against clangd 21 on Linux (`live.rs`).
- Rung 4: a `command` row is debugged by lldb-dap as before; the rows name
  it as their adapter, so the native debugger's tools stay beside a web
  language's when a C or C++ file is present. No run type of their own.
  An attach from a workspace without a Rust file asks the attached LLDB
  once whether the program has a Rust compile unit, and only on a yes
  looks up a toolchain (that of WEEP's working directory, the start
  naming no folder) and loads Rust's formatters; a Rust program stripped
  of its debug information answers no. On Windows a launched program is
  handed WEEP's own `PATH` when lldb-dap's was extended by `lldb-python`
  (compiled and run nowhere but CI).
- Not there: a template parameter's colour where it is used (Fleet
  leaves it plain); in the symbols a qualified function whose class or
  namespace the file does not declare is told as a method, and overloads
  declared without parameter names pair with their definitions by count;
  rung 2 (a run type, run icons, a toolchain kind: the compiler is
  whatever the compilation database names), rung 3 (CTest, GoogleTest),
  rung 5 (CMake); clangd's own extensions (switch between source and
  header, the AST, inactive regions); a `.h` of a C++ project read as
  C++; an install of clangd. Seen on Linux alone: on macOS CI's tests ran
  (the clangd test failed there and was mended, not run again), on
  Windows nothing of this has compiled or run yet.

### When a phase 2 milestone ends

- The library side is a gpui-free crate tested against the real server,
  adapter or tool, as every crate is now.
- Every id of WEEP's own is in the ids table; every new constant is listed
  as an estimate in `docs/fleet-probe.md`.
- Each surface has been looked at on a screen, in both skins, and the
  milestone's document says what was seen and what is left.
- **The quiet test:** on the Fleet fixture, with no file of the new
  language, every Fleet scene still passes `compare.py` and no process the
  Fleet base does not start is started. This is rule 4, measured.
- The pack's document lists what is out and why.

### Later or never

Vim mode (`vim.*`, 21 keys, a plugin in Fleet too), ~~Markdown preview and the
`markdown/*` actions~~ (ported after M10, `docs/fleet-probe.md`, "Ported
leftovers: markdown-port"), ~~spellchecker~~ (ported with WEEP's own autocorrect at the owner's
ask, `docs/fleet-probe.md`, "The spellchecker"), SSH and WSL
workspaces, a profiler's flame graph, Jupyter notebooks, TextMate grammars
as a fallback for languages without a tree-sitter one; never: collaboration,
AI, Toolbox, a plugin marketplace, surveys, Android, MPS, game engines.

## Working order inside a milestone

1. Run `inventory.py` and `coverage.py -v` for the milestone's groups; the
   missing lists are the task list.
2. Probe first (`docs/probe-plan.md`), record the values in
   `docs/fleet-probe.md`, add a compare scene.
3. Build the surface reading only Fleet keys (the lint in the probe plan
   rejects hard-coded colours).
4. Run the scene comparison; fix the constant, not the comparison.

In phase 2 the order is the same with other sources: Fleet's inventory first
for an id or key Fleet already has, then the probe of the IDE
(`docs/probe-plan.md`, "Probing the IDEs"), then the library crate against
the real tool, then the app, then the quiet test.
