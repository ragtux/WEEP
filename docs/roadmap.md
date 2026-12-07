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
   default).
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
| Search Everywhere (files, symbols, actions, text) | Goto with its four tabs | Have; run configurations and Git's commits and branches, in every IDE's, are missing |
| Find in Files | Text Search, the Search tool | Have |
| Commit, the Git log, annotate, diff | Git, History, blame, Changed Files | Have, with branches and the three-way merge (M10); stash left (Fleet has no form for it) |
| Run configurations, the run widget, gutter run icons | `.fleet/run.json`, Run & Debug, the gutter | Have; types beyond `command` and `cargo` come with their packs |
| The debugger's tool window | Debug, Breakpoints, Debugger Console over DAP | Have |
| Inspections and Alt+Enter | Diagnostics in the problems widget, quick fixes | Have |
| Completion, parameter info, quick documentation, inlay hints, code vision | Smart Mode over LSP | Have |
| Navigation bar | The status bar's symbol crumbs | Have |
| Status bar: position, line ending, encoding, branch, read-only, indent | The status bar | Have but the read-only mark; the indent to check |
| Status bar, per language: the toolchain, the checker | The linter's item, the toolchain's item | Rust |
| Code vision: the author from VCS | A code vision row from blame | Missing |
| The test runner's tree | The Tests tool | Rust |
| Coverage | The Coverage tool, gutter stripes | Rust |
| The build tool's window (Cargo, Gradle, Maven, npm, CMake) | The Cargo tool | Rust |
| Help in the dependency manifest | `Cargo.toml` help | Rust |
| Hierarchy | Call Hierarchy; type hierarchy missing | Rust |
| SDK, interpreter or toolchain chooser | Fleet's `toolchains`, `select-toolchain`, `python.interpreters`, `nodejs.interpreters`, `java.runtimes` | Rust (M10: `weep-toolchain`'s kinds, the selector) |
| Problems for the whole project | A Problems tool beside the per-file widget | Missing |
| Structure | A Structure tool (`show-file-symbols` is the popup) | Missing |
| Bookmarks | A Bookmarks tool, gutter marks | Missing |
| TODO | A TODO tool on Text Search's engine | Missing |
| Recent locations | Beside `goto/recent-file` | Missing |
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
forms on rung 1 (M11's proof). JSON, TOML and Markdown on rung 0.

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
Rust's shape, below); M12 follows. The
database tools need neither and can run beside them; the other packs follow
M12, in the order below.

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
  is the web pack's step 2). The labels per server and the code actions'
  wait were seen on 2026-12-05 (the type server's related label beside
  ESLint's problems; with a stand-in linter that never answers, the popup
  between 1.5 and 2.0 s with the other server's fixes). Seen then and not
  settled: the problem hover card stays beside an open quick fixes popup,
  and a two-row popup's preview is cut to its width.
- The web languages have no `weep-toolchain` kind (Node is the web pack's
  step 4). TypeScript's version is whatever the server finds. Their
  `complete-statement` always ends a statement with `;`, whatever the
  project's style.
- macOS and Windows unseen; on Windows npm is `npm.cmd`, which the install
  finds on `PATH` but has not run.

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
   (`../jetbrains-probe/datagrip/reports/00-synthesis.md`; two static lanes
   and a live one on SQLite, DuckDB and PostgreSQL). No server gives any of
   this: DataGrip is a JDBC client with its own catalog queries and its own
   SQL engine per dialect, so nearly all of it is native work that stands
   alone, and what needs JDBC is out. The cost is breadth (29 DBMSs, 35
   dialects), not depth, so the pack is three databases done well: SQLite,
   PostgreSQL and DuckDB (the owner's choice over MySQL, 2026-12-02; DuckDB
   is embedded, reads CSV and Parquet, and can attach the other two and
   join across them). MySQL is a later fourth. Fleet has no id or key for any of
   it; every id is WEEP's own. It needs nothing of M11 or M12, so it can
   start beside them, straight after M10. In order:
   1. the connection file, `.fleet/weep.connections.json` with a per-user
      twin and no password in either: a password is kept in the system's
      keyring, and asked for each time where there is none;
   2. drivers and connecting (SQLite and DuckDB compiled in, so no
      download);
   3. introspection from each database's own catalog, with a cache;
   4. the explorer tree;
   5. the console: a plain `.sql` file in the workspace attached to a
      connection (none is kept in WEEP's config or opened unasked, as
      DataGrip's are), the statement at the caret run, an output log, one
      result tab;
   6. the grid, read-only, 500 rows a page, also the viewer for CSV files;
   7. the grid's editing, changes pending until submitted, and only where
      the row's key is known (DataGrip also edits a join's rows by their old
      values, unwarned; WEEP does not);
   8. completion from the schema, then the inspections a syntax tree and
      the schema can carry (44 of DataGrip's 68).

   Before step 2: check that the driver crate hands up each result
   column's origin table, without which step 7 cannot be built. Checked
   2026-12-03 (the crates' sources, a run for SQLite, DuckDB's own parse
   for DuckDB; PostgreSQL read, not run against a server):
   - SQLite, `rusqlite` 0.43 (MIT) with `bundled` and `column_metadata`:
     `Statement::columns_with_metadata()` gives the database, table and
     column of each result column. Run on joins, aliases, a view and a
     subquery: every plain column comes with its base table (through the
     view and the subquery too, `rowid` as the key column it is), an
     expression or a window function with none. Enough for step 7.
   - PostgreSQL, `tokio-postgres` 0.7 (MIT or Apache-2.0):
     `Column::table_oid()` and `Column::column_id()`, the table's OID and
     the attribute number the server's row description carries; the names
     are then two catalog lookups. Enough for step 7.
   - DuckDB, `duckdb` 1.x (MIT): **no origin for a result column**, in the
     crate or in DuckDB's C API (548 functions: a column's name and type,
     and `duckdb_get_table_names` for the tables a statement names). What
     DuckDB does give is its parse of a statement, `json_serialize_sql`: the
     select list (a plain column reference or not, with its alias) and the
     tables in `FROM` with theirs. So for DuckDB step 7 needs a resolver of
     WEEP's own over that tree, and a result is editable only where it can
     be sure: plain column references to one base table whose key is among
     them; `*`, views and subqueries are read-only until the resolver
     expands them. Out: exact
   errors in every dialect, the 13 inspections that need a type system,
   database debuggers, any database reached only through JDBC. All eight
   IDEs bundle these tools, so every later pack gains from them.
   **Built so far** (steps 1 and 2 on 2026-12-03, step 3 on 2026-12-06 in
   `crates/weep-db`, no gpui; steps 4 and 6 and the library side of step 5
   on 2026-12-06, from when it is in the app).
   - Step 1, the connection file. `.fleet/weep.connections.json` and its
     per-user twin `.fleet/weep.connections.local.json` (the user name, how
     the password is kept, the schemas chosen, what the server said it is),
     and the same pair in WEEP's config folder for connections of no
     workspace. A hand-written connection needs a name, a driver and a file
     or a host; WEEP gives the ones it makes an id, so a rename keeps the
     user's part and the password. Only what differs from the default is
     written, a file inside the workspace by its relative path, unknown keys
     are kept, and a file that does not parse is named and never written
     over. A connection may be a URL instead of fields (libpq's, `sqlite:`,
     `duckdb:`, each also with DataGrip's `jdbc:` in front). No password in
     either file: one found in a URL or in `properties` is reported, kept
     out of what WEEP writes and never handed to a driver. The keyring is
     gpui's (`cx.write_credentials`: the Secret Service, Keychain Services,
     the Credential Manager), so it costs no dependency; `weep-db` holds the
     name a password is kept under and the two decisions round a connect as
     tested functions (`savePassword`: `forever`, `untilRestart`, `never`;
     with no keyring, `forever` asks each time and keeps nothing).
   - Step 2, drivers and connecting. One `Session` over `rusqlite` (SQLite
     compiled in), `duckdb` (compiled in, with its JSON functions and
     Parquet) and `tokio-postgres`, and a `Worker` that owns one on its own
     thread and answers through `poll`: the connect with Test Connection's
     facts (the database, its version, a small query's time), statements in
     order with their time, cancel, close, the keep-alive query and the idle
     disconnect. A statement gives rows (typed values, each column's type
     name and, for SQLite and PostgreSQL, its origin table), a count of
     changed rows, or done; an error has the database's code, and
     PostgreSQL's its place in the statement. A page is `limit` rows and
     says whether there were more: DuckDB's result is streamed, a
     PostgreSQL statement that only reads is cancelled once the page is
     full and one that writes runs to its end. `readOnly`, `isolation`,
     `timeZone` and `startupScript` are applied at the connect; `~/.pgpass`
     is read as libpq reads it. DuckDB is told not to install extensions by
     itself (`autoinstall_known_extensions`), since a statement naming a URL
     or another database would otherwise download one unasked. Tested with
     the real engines; PostgreSQL's test makes a scratch cluster and is
     skipped without `initdb` and `postgres` on `PATH` (seen on 17.12).
   - Left of step 2: an encrypted connection (`ssl`) and an SSH tunnel
     (`ssh`) are read from the file and refused at the connect, not built;
     DuckDB's time zones need its ICU extension, which is not compiled in,
     so a `TIMESTAMPTZ` shows in UTC; the local file is not put into
     `.gitignore` by WEEP. (`transactions: manual` and the server's notices
     came with step 5's library side, below.) What the two compiled-in engines add to
     the binary is not measured yet (the app does not link the crate);
     DuckDB's first build takes minutes.
   - Step 3, introspection and its cache. One `Catalog` for the three
     databases: schemas (with the database above them where there are two
     levels, known as `database:schema`, the spelling of the connection's
     `schemas`), their tables, views, materialized views, virtual and foreign
     tables with columns (type, not null, default, generated, comment), the
     primary key and unique constraints, foreign keys with their actions,
     the indexes no constraint owns, checks, triggers, the source where the
     database keeps one, and routines and sequences. `Session::introspect`
     reads it on the connection's own session (a second one would not see an
     in-memory database or a temporary table), and a `Worker` queues it
     between statements; cancel stops it. SQLite: `PRAGMA database_list`,
     `table_list`, `table_xinfo`, `index_list`, `index_xinfo`,
     `foreign_key_list` and `sqlite_master`, an object that cannot be read
     (a view that no longer compiles) left without that part; a table with a
     rowid says which alias no column hides. DuckDB: its `duckdb_*()`
     functions, attached databases included, macros as the routines.
     PostgreSQL: eight statements over `pg_catalog` however many schemas, every
     name spelled with its schema (DataGrip sent about 175). A schema is
     loaded or only named: with none chosen, every schema of a file database
     but the system's, and for PostgreSQL the ones on the search path. One
     schema is refreshed by reading it alone and laying it over what was
     known (`Catalog::refreshed`). The cache is one JSON file per connection,
     `db-cache/<root>/<key>.json` in WEEP's config folder, never in the
     workspace; a file of another version or another connection is no cache.
     Tested with the real engines (PostgreSQL 17 on the scratch cluster).
   - Left of step 3: DataGrip's three levels (names only; without sources)
     are not built, a schema being loaded whole or not at all; one table
     read again alone; knowing without a full read that nothing changed
     (SQLite's `PRAGMA schema_version`, PostgreSQL's `xmin`); PostgreSQL's
     types (enums, domains, composites), extensions and roles, and partitions
     shown as tables of their own; a SQLite CHECK is only in the table's
     source; DuckDB gives no row id that stays, and a foreign key's schema
     only in its text; the system catalogs come from the server when asked
     for, not from snapshots shipped with WEEP; the columns query names
     `attgenerated`, which PostgreSQL has from 12 on (no older server was
     tried); a cancel in the middle of a read is built and not tested.

   - Step 4, the explorer (2026-12-06). `database_store.rs` is one store a
     workspace: it reads the four connection files (looking at them every
     2 s, writing none), owns a `Worker` per open connection, shows the
     cached catalog before a connect, reads the catalog after one and
     writes the cache after each read, and is what the console and the grid
     run statements through (`run` gives an id, the result comes as an
     event; on a closed connection it connects first). A password: a file
     database never touches the keyring; for a server `weep-db::secrets`
     decides, the keyring is read only for `forever`, a typed password is
     kept only after the server took it, and a refused one is forgotten and
     asked for again with the server's words, in Fleet's dialog with a
     masked field. `database_tool.rs` is the Database tool (right panel):
     connection, database where there are two levels, schema, the groups
     (tables, views, routines, sequences), a table's columns, keys, foreign
     keys, indexes, checks and triggers, in the file tree's row form, with
     the connection's state on its row (the database's own words on an
     error), a right-click menu, the keys of the file tree, and a schema
     only named read on its expand. Rule 4 as a tested function: the tool
     and its actions are offered once the workspace has a `.sql` file, a
     database file (`.sqlite`, `.sqlite3`, `.db`, `.duckdb`) or its own
     connections file; a connection in WEEP's config folder alone does not
     count. Nothing connects unasked. Open Connections File writes the file
     only on that action: a row per database file found, never one naming a
     file that is not there (SQLite would create it). Seen under `xprobe.py`
     on a SQLite fixture, both skins.
     Then (2026-12-06): the store writes the per-user file, and only it,
     in two places: `server`, what the server said at a connect, and
     `schemas`, once the user loads a schema by hand (its row opened, or
     Refresh on it), the loaded schemas' keys, so the choice lives on
     without the cache (a file that does not parse is never written over;
     its own write is no change from outside). Copy Qualified Name
     (`weep/database/copy-qualified-name`) beside Copy Name: quoted, after
     its schema and DuckDB's database (PostgreSQL's is the connection's), a
     column after its table, an index, a routine or a sequence after its
     schema; a key, a check or a trigger has none (tested). An open
     connection whose row changes on disk in what its connect uses (its
     shared row but a rename, the user's part but what WEEP writes) says so
     in a notification and keeps the settings it was opened with (tested).
     The tool's folds and selection are kept in `layout.json`
     (`databaseTree`, a word per step of a row's way down; tested).
   - Left of step 4: the password prompt, the keyring, PostgreSQL and DuckDB
     were not seen in the running app (plain decisions and hand-made
     catalogs are tested); `folder` and `color` are ignored; no speed search,
     multi-select or drag; a gitignored database file below the root is
     not seen; once `schemas` is written, a schema new on the search path
     is only named until loaded by hand; no Reconnect button in the
     notification of a changed row.
   - Step 5's library side (2026-12-06, `weep-db`; the console is the
     entry after the grid's). `script`: a text split into statements per dialect by a
     lexer of WEEP's own (strings, quoted names, comments nested where the
     dialect nests them, dollar quotes, a SQLite trigger's body,
     PostgreSQL's `BEGIN ATOMIC`), in char ranges, never panicking on
     half-typed text; the statement at the caret is the one holding it,
     else the one before while the caret is on its line after the `;` or
     on a blank line right under it, else the next (DataGrip's default
     outside a statement is nothing); a selection is split alone; a
     statement's kind by its first words. `transactions: manual`: a
     transaction opens before the first statement that needs one, commit
     and rollback are requests, the session says whether one is open or
     failed, and on PostgreSQL every statement runs in a savepoint, so a
     failing one leaves the transaction open (DataGrip starts at the
     second). A user's own `BEGIN` in auto mode is followed. Notices come
     as events with their statement. `log`: the output log's entries and
     their words. Tested with the three real engines.
     Then (2026-12-06), the transaction's state is asked of the database
     after every request, never counted from the statements run: SQLite's
     autocommit flag; PostgreSQL's status byte of each ReadyForQuery (`I`,
     `T`, `E`), read off WEEP's own socket (`pg.rs` dials it and hands it to
     `tokio-postgres` through `connect_raw`; a cancel goes over a socket of
     its own), which also counts the Query and Sync messages sent against
     the ReadyForQuerys come, so the status is never read before an error's
     own ReadyForQuery is in; DuckDB's `txid_current()` asked twice (the
     same id inside a transaction, a new one outside, an error in a failed
     one; the crate's `is_autocommit` always says yes). Tested where the
     words mislead: a failed `PREPARE TRANSACTION` is a rollback (the
     server says idle), SQLite's `INSERT OR ROLLBACK` ends one, DuckDB's
     error aborts one. A session closing with a transaction of the user's
     open rolls it back itself and says so (`Event::RolledBack`, the log's
     "the open transaction was rolled back: the connection closed"), and
     the store says the same where it drops a worker with one open (a
     disconnect, the connection gone from its file).
   - Left there: `EXPLAIN ANALYZE` of a write counts as a read, `SELECT
     INTO` is not seen as a write; a notice arriving while idle waits for
     the next request.
   - Step 6, the grid, read-only (2026-12-06). `weep-db::grid` is the model:
     a cell's text (NULL apart from an empty string, numbers to the right,
     line ends and tabs shown, text cut at 200 chars, a blob as its first
     16 bytes and its length), widths from the content, a selection of
     cells, rows, columns or all with the keys' moves, copy (one cell as it
     is, several as TSV), export as RFC 4180 CSV, a sort of the loaded page
     that says it is of the page only, pages of 500. `weep-db::csv` reads
     CSV and TSV tolerantly in one pass (the delimiter among `,` `;` tab
     `|`, a guessed header, BOM, any line end, ragged rows) and parses a
     page from its own bytes, with no limit on size. `data_grid.rs` paints
     it: only the cells in view, the header and the row numbers frozen,
     both scrollbars, a column resized by a drag or fitted on a double
     click, a sort on a header's click, a detail area for a cell that is
     cut, the paging and Export in a footer, cells on the grid in the tui
     skin. Fleet's themes have no table keys, so every colour is an
     existing token. A `.csv`, `.tsv` or `.tab` file opens as text; a
     button in the Markdown layout button's place, or
     `weep/csv/toggle-table`, shows it as a table from the document's text.
     Seen under `xprobe.py` in both skins, 100,000 rows and 40 columns
     included.
   - Left of step 6: no hover card; a drag selects without autoscroll; export
     is of the loaded page or the selection, never all pages; a file too
     big for an editor gets no table (`CsvFile` pages from disk and is not
     used); the table's state is not kept in `layout.json`; the table
     button covers the last header's end when scrolled fully right; widths
     count chars, so wide glyphs are clipped; no way to choose the
     delimiter; text sorts char by char.

   - Step 5, the console (2026-12-06; `workspace/console.rs`,
     `query_output.rs`). A `.sql` file runs on a connection chosen in a
     status bar item (the toolchain item's form, a Goto-framed list) and
     remembered per file in `layout.json` (`sqlConnections`), never in the
     workspace's shared files; with one connection it is the offer, and
     still nothing connects before a run. `weep/database/run` runs the
     statement at the caret, or the selection's statements in order up to
     the first error; `run-file` the file's. The chord is Ctrl+Enter
     (Cmd+Return), in a SQL file only: in Fleet's keymap it is
     `editor/insert-new-line-below` in an editor, which it stays everywhere
     else, the action letting the key pass on outside a SQL file. The
     running statement is marked in the editor; an error's place, where the
     database gives one, is a problem at that char until the next run or
     edit. The Query Output tool (bottom panel, WEEP's name) is offered from
     the first run on: the log (`weep-db::log`'s entries with their
     notices) and result tabs holding the grid, the first tab not pinned
     taken by the next result. A double click on a table or view in the
     Database tool shows its first page the same way, the name quoted per
     dialect. Manual transactions: commit, rollback and the mode's toggle
     as actions, the state in the status item and the tool's strip; a
     disconnect, a closed window and a quit ask first with one open. Seen
     under `xprobe.py` on SQLite, DuckDB (the database level, CSV and
     Parquet) and a scratch PostgreSQL 17.12: the password prompt with its
     masked field, a refused password asked again, notices, an error's
     place, transactions, the cached catalog after a restart, a connection
     added to the file from outside.
     Then (2026-12-06): **a result stays open for its later pages**
     (`weep-db::session`, `Session::run_kept`, `fetch`, `count`, one key
     per result tab). SQLite: the statement stays open on the worker's
     thread, its rows read as pages are asked and kept, so a page seen
     again is the same rows; a statement that writes is read whole at once
     (an open one would hold the write lock), and open ones are read to
     their end before a definition (SQLite will not drop a table a
     statement reads). DuckDB: its streamed result the same way, but DuckDB
     runs nothing beside an open result ("connection has an open result"),
     so one is read to its end before any other statement, catalog read,
     commit or rollback, and the keep-alive query waits. PostgreSQL: `DECLARE
     ... SCROLL CURSOR WITH HOLD`, pages read on with `MOVE ABSOLUTE` and
     `FETCH` and kept, a page past them (the last) read alone; in the
     user's transaction (manual mode, or a `BEGIN` of their own) it is
     declared there and outlives a commit (the server then keeps the rest
     whole) but not a rollback; in auto mode the session begins a
     transaction of its own for it (no transaction of the user's: the
     status item says nothing) and commits it before anything but a page,
     a count or another kept result, so the statement after waits while
     the server keeps the rest whole (a cancel stops that and closes the
     result). Each `DECLARE` and each read inside a transaction runs in a
     savepoint, so a failing page closes its result alone; an error's
     place is the statement's, not the `DECLARE`'s. A query a cursor will
     not hold (a write inside `WITH`) and a write that gives rows run to
     their end and are kept whole, every page there. What closes a result:
     the tab's next run, the tab closed, the connection's end (disconnect,
     idle, lost), a rollback of the transaction it was declared in; a page
     asked after says so. The row count only on a click: the paging label
     (`1–500+`) or Last Page while no total is known (`console::page_step`,
     tested); the server counts a cursor's rows (`MOVE FORWARD ALL`), a
     SQLite or DuckDB result is read to its end. The grid's footer has a
     Last Page button (WEEP's own drawing, `weep/last-page.svg`). Tested
     with the three real engines (a volatile column comes back the same).
     A run icon in the gutter on each statement's first line of a SQL file
     that has a connection (the run.json icons' form; rows from
     `weep-db::script` per version, the first of a line's statements),
     starting that statement. An error's mark is moved through edits by
     the document and goes when an edit touches its char; a statement's
     range and its error's place follow the edits made while it ran, and
     the statements a run has still to send follow those made since it
     began (`console::follow`, tested). The log says when a transaction
     was rolled back unasked.
   - Left of step 5: a count or Last Page on a large SQLite or DuckDB
     result holds every row in memory (PostgreSQL's server keeps them);
     PostgreSQL's last page read alone computes a volatile column again,
     and a page between it and those read in order is read alone too;
     in auto mode on PostgreSQL an open result holds a transaction (and
     its locks) until the next statement or the idle disconnect; SQLite
     gave no error position. The
     log's text is not selected by the pointer, long lines are cut. The
     choice does not follow a renamed file, nor do the run icons (an
     editor's driver is set when it opens and when the connections or a
     choice change). Not seen: the keyring found, written and deleted (the
     probe has no Secret Service: only the path without one), a quit with
     a transaction open, the log's copy and the click on an error entry,
     export from a result tab, the catalog read again after a definition
     (built, after DuckDB answered `CREATE TABLE AS` with a count's row).

   - SQL as a language (2026-12-06; for the console, no step's own). A row
     in `weep-lang` (`sql`: `.sql` and `.ddl`, `--` and `/* */`, no server
     or tool; `csv` and `tsv` rows with no grammar, so those files are
     known by language and still open as plain text) and the eighth grammar
     in `weep-syntax`, `tree-sitter-sequel` 0.3.13 (MIT; its parser is
     45 MB of C, slow to build the first time): colours through the keys
     the other grammars use, folds (a block comment, a statement over
     several rows, a bracketed list, a dollar-quoted body), brackets,
     expand and shrink, `complete-statement`, and the outline of what a
     script creates (a table with its columns, views, indexes, functions
     and procedures, triggers, types, schemas, sequences). The grammar is
     one dialect: of 45 valid statements pinned in a test, 23 parse with
     an error (none of the 11 common ones, 4 of 12 of PostgreSQL's, all 9
     of SQLite's, 10 of 13 of DuckDB's). So **SQL's syntax errors are not
     problems**: nothing is underlined from the tree, the database says
     what is wrong when a statement runs; and the outline parses each
     statement again alone where the top level has an error, or takes the
     name from the words after `CREATE`.
   - Left there: no file icon of its own for `.sql`, `.csv` or `.tsv`;
     colours inside the statements the grammar does not know are only
     partly right; no SQL inside dollar quotes or other languages'
     strings; an index without a name has no outline row; in 1 of 1,750
     rounds a broken SQL text parsed again from its old tree differed
     from a fresh parse (accepted in the test only when both have errors).
     Seen on the way and not touched: a JavaScript text whose reparse
     after random edits differs from a fresh parse.

   - Step 7, the grid's editing (2026-12-06; `weep-db::edit`,
     `data_grid.rs`, `workspace/grid_edits.rs`). **What Submit means,
     decided**: it follows the connection's `transactions` mode. Auto: the
     pending statements run in one transaction that is committed; any
     failure rolls all of it back and the changes stay pending with the
     database's words. Manual: they run inside the open transaction (one is
     opened if none is), which is left to Commit and Roll back; a failure
     takes back the submit's own statements through a savepoint (SQLite,
     PostgreSQL), while DuckDB, which has none, says how many stay in the
     transaction. A result is editable only where each row's key is known
     (`edit::target`): every column that is a table's comes from one base
     table (by the origin SQLite and PostgreSQL give; for DuckDB by WEEP's
     own reading of `json_serialize_sql`'s parse, run in an in-memory
     DuckDB of its own: one `SELECT` from one base table, plain column
     references and `*`, the `*` taken from the catalog and checked
     against the result's names), that table is a table in the catalog,
     and its primary key, else a unique key of columns that are not null,
     else SQLite's `rowid` is among the columns; a loaded row whose key is
     NULL or comes twice makes the page read-only. A join, a `UNION`
     (SQLite gives its first branch's origins, so the words are looked
     for), a view (SQLite gives a view's base table; the statement naming
     a view is enough), a grouped row, a `WITH`, a subquery, a statement
     that writes, are read-only with the words why; a computed column of
     an editable result is the one read-only column. A cell is edited in
     place (Enter, F2, a double click, or typing on it; Enter keeps,
     Tab keeps and moves, Escape drops) and checked by its column's type
     where WEEP can (whole numbers, numbers, booleans, bytes as `\x` hex,
     SQLite's affinity), everything else going to the database as text;
     `NULL` and the column's default are actions; rows are added after the
     others and deleted (marked until the submit); a cell, the
     selection's rows, or all are reverted. Marks: a changed cell in
     `diff_modified_bg`, an added row in `diff_added_bg`, a deleted one in
     `diff_deleted_bg` struck through, the row numbers in the git colours,
     `DEFAULT` dim where an added row's cell takes it. Each row is one
     statement by its key's loaded values (`UPDATE ... WHERE key =
     old`, `INSERT`, `DELETE`), names quoted, values as literals of the
     dialect (an `E''` string for a PostgreSQL text with a backslash,
     `X''`, `'\x..'::bytea`, `'\x..'::BLOB`), so the preview under the grid
     shows exactly what runs; an `UPDATE` and an `INSERT` return the row
     (`RETURNING`), which the grid then shows as the database holds it
     (an id given by the database, a default, a trigger's change), and a
     statement that changed no row or more than one fails the submit
     ("changed no row: it was changed or deleted since it was read").
     The submit runs on the connection's worker as one request
     (`Worker::apply`), its statements and words in the output log. The
     result tab counts its pending changes, is kept like a pinned one
     (the next result opens another tab), and asks before its cross,
     another page, the window's close or a quit drop them; a disconnect does not
     ask, the changes staying pending for the next connect. A CSV file's
     table stays read-only. Tested with the three real engines
     (`tests/edit.rs`, PostgreSQL on a scratch cluster). Seen under
     `xprobe.py` on SQLite in both skins (edits by typing and F2, a value
     refused by its type, NULL, a row deleted and one added, the preview,
     the submit and the rows returned, a join's words, the tab's question,
     the next result in another tab) and on DuckDB (an edit refused by
     DuckDB's own conversion error, then submitted).
   - Left of step 7: the values go as literals, not bound parameters (the
     drivers' run takes none; literals are what the preview shows); a
     value over several lines, or with a tab, is not edited in place; no
     text editor for a long value, no date picker, no paste of several
     cells; DuckDB's `*` with `EXCLUDE` or `REPLACE`, a qualified `*` of
     an alias, a view, a `WITH` and a subquery stay read-only; a join is
     read-only even where each side's key is there (DataGrip edits it
     since 2025.2); after a submit a computed column of the row keeps its
     old value until the statement is run again; an added row sorts with
     the others on a later sort; Undo is the revert, there is no undo
     stack; a page asked for while changes are pending drops them after
     the question, it does not keep them across pages; a DuckDB failure
     inside an open manual transaction keeps the statements before it
     (said, not taken back); Escape in the cell editor drops the edit
     without a question. Not seen in the running app: PostgreSQL, manual
     mode, a submit on a closed connection, the window's close and the
     quit with changes pending, the paging question (all built; the
     library side of the first two is tested). A double click is built
     and not seen: the probe's two clicks come too far apart.

   - Step 8, completion (2026-12-06; `weep-db::complete`,
     `workspace/sql_complete.rs`). Built on `script`'s lexer and splitter,
     not on the grammar: the statement at the caret is read per dialect,
     tolerant of half-typed text (a test completes at every char of a
     broken script in all three dialects). What the caret is in: a
     statement's start, a table's place (after `FROM`, `JOIN`, `INTO`,
     `UPDATE`, `TABLE`, `REFERENCES`, a `FROM` list's comma, `CREATE INDEX
     ... ON`), an expression's (the select list, `WHERE`, `ON`, `SET`,
     `ORDER BY`, `GROUP BY`, `HAVING`, `RETURNING`, a function's
     brackets), an insert's column list, after `q.` or `s.t.`, after a
     table or an expression (keywords, the clause's own first), and
     nothing in a string, a comment, a number, a new name (`CREATE TABLE
     x`, `AS x`). The scope: `FROM`, `JOIN`, `UPDATE`, `INTO`, `DELETE
     ... USING` with aliases, CTEs with their columns (a column list, or
     the body's select list where its items are plain, `*` expanded from a
     known table), subqueries in `FROM` with theirs, table functions by
     name; the caret's query level first, an outer one after (a CTE's
     body and a subquery in `FROM` see nothing outside), set operators
     splitting a level. Items from the catalog only: the CTEs, the
     current schemas' tables and views, the other schemas' names, then
     their tables qualified; a schema only named gives its name alone;
     columns with their type at the right (with the alias where two
     tables are in scope, and written qualified where both have the
     name), the aliases, the current schemas' routines, the dialect's
     keywords and common functions; after `JOIN`, a table a foreign key
     ties to one in scope with its `ON` condition, after `ON` the
     condition itself. PostgreSQL's names fold to lower case unquoted;
     names are quoted only where they need it; keywords follow the case
     of what is typed, else of the statement's keywords. The order is the
     editor's: the Goto matcher's score, ties in the order given. In the
     app a SQL file's view gets Fleet's completion popup with `.` as its
     trigger, Ctrl+Space (`completion`) included; the auto popup comes
     only after a name's char or a dot. The catalog is the store's for the
     file's connection (the cache's before a connect); with none, keywords
     only; nothing connects. Seen under `xprobe.py` on a SQLite fixture
     (three tables, a view, foreign keys) in both skins: the select list,
     `JOIN` with its foreign-key rows, `ON`, `c.`, a column place.
   - Step 8, the first inspections (`weep-db::inspect`), as problems
     under their own source, after an edit has rested 500 ms and whenever
     a catalog changes: an unknown table (every schema it could be in
     read, not the database's own `sqlite_`/`pg_`/`duckdb_` names, not a
     CTE, not made, renamed or attached anywhere in the script), an
     unknown column of `t.c` where all of `t`'s columns are known (not a
     system column such as `rowid` or `ctid`, not a view read without
     its columns), an ambiguous unqualified column (two or more tables of
     its level have it, all known, no `USING` or `NATURAL`, no output
     alias of that name), and an `UPDATE` or `DELETE` without `WHERE` as
     a weak warning (also with no connection). Only queries and changes
     are inspected. Seen in both skins.
   - Left of step 8: no column completion with nothing in scope (DataGrip
     offers every table's and adds the `FROM`); `*` over a table
     function leaves a CTE's columns unknown; a lateral
     column alias is not offered; no completion of types, of `INSERT`'s
     `VALUES` by the column list, of a routine's arguments, of the
     dialect's `PRAGMA` names or settings; the keyword lists and the
     common functions are WEEP's own picks, not a dialect's full set;
     DuckDB's unqualified lookup is taken as wider than it is (every
     loaded schema), so an unknown table there can go unsaid; an unknown
     unqualified column is not inspected; the other 40 or so of
     DataGrip's inspections are not built, nor quick fixes for these;
     PostgreSQL and DuckDB were seen in tests only, not on screen.
     Seen on the way and not touched: Ctrl+Space in a `Cargo.toml` goes
     past the crates lane to the snippets alone (`completion` calls
     `request_completion` without asking the lane first).

   **Checked against other clients** (2026-12-06; a web search of
   DataGrip's help for 2026.3, Microsoft's PostgreSQL extension for VS Code,
   SQLTools' settings and VS Code's API reference; 22 claims held, 3 did
   not). The order above stands, and the tools need no category of their
   own: DataGrip and VS Code both keep such tools away by showing them on a
   condition (Database Output opens on the first run; a view's `when`
   clause), which is rule 4. What it adds to steps 4 to 7, none of it built
   or decided yet:
   - What makes the tools show is not written down: a `.sql` file, a
     `.sqlite` or `.duckdb` file, or a connections file.
   - Step 5: the log and the result tabs are one tool (DataGrip's Database
     Output holds both, with the query plan a third kind of tab, which can
     come later), opened by the first run. The result tab is used again by
     the next run and can be pinned; DataGrip's default, a tab per query
     being a setting.
   - Step 5: a result in the panel, as in DataGrip and Microsoft's
     extension; SQLTools puts it in an editor tab beside the file. Opening
     one as an editor tab can be an action later, as the tiling already
     lets a tool be.
   - Step 6: export from the grid (CSV at least), which DataGrip and
     Microsoft's extension have and the plan lacked.
   - Step 7: before the changes are submitted, show the statements they
     become (DataGrip's DML preview).
   - Step 7: what Submit means is to be decided first. DataGrip has two
     modes: Auto commits at each submit, Manual keeps the changes in a
     transaction until Commit or Roll back. `transactions: manual` is read
     from the connection and not built. (Decided 2026-12-06: Submit follows the
     connection's mode; step 7's entry above.)
   - Step 1: SQLTools keeps its connections as JSON too, but ships a form
     that writes it. Within rule 5 that is completion and checking inside
     the connections file, or a prompt that writes a row.
   - Join results became editable in DataGrip only in 2025.2, and a union,
     a self-join and a computed column still are not: step 7's "only where
     the row's key is known" is the order DataGrip took.

   Not found out: what users call clutter in DataGrip and DBeaver and like
   in TablePlus or Beekeeper Studio (forum threads were read, no claim from
   them was checked); how Zed, DBeaver, DbGate, Harlequin and lazysql do
   any of this; how a client other than DataGrip picks the statement at the
   caret; which transaction mode the simpler clients default to.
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
are not in the order: C and C++ would be cheap to rungs 1 and 4 (clangd, the
adapter WEEP already runs) if wanted; PHP and Ruby wait for an install to
probe.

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
leftovers: markdown-port"), spellchecker, SSH and WSL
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
