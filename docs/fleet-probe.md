# What was read off Fleet, and how

WEEP's shell is written to measurements of JetBrains Fleet 1.48.261 on this
machine (KDE Plasma on Wayland, NVIDIA RTX 3060), taken on 2026-11-01. This
note records where each number and colour came from, so the next pass can
redo it against a newer Fleet instead of trusting this one.

## Sources

Fleet is closed source, but its distribution is a plain tarball
(`Fleet-1.48.261.tar.gz`, also unpacked under the Nix store as
`jetbrains-fleet`) and most of what the shell needs is in it as data:

| What | Where in the distribution | How WEEP uses it |
| --- | --- | --- |
| Themes: `dark`, `dark_purple`, `light` | `fleet/themes/*.json` in `lib/app/code-cache/*/fleet.themes-1.48.261.jar` | the file format is WEEP's theme format (`weep-theme`); the values of the keys WEEP paints from are the bundled themes in `crates/weep/assets/themes` |
| Default keymap | `fleet/keymap/fleet.json` in `fleet.plugins.keymap.frontend-1.48.261.jar` | the file format is WEEP's keymap format (`weep-keymap`); the chords for the actions WEEP has are `crates/weep/assets/keymap/default.json` |
| Fonts | `lib/app/fonts/Inter`, `lib/app/fonts/JetBrainsMono` (both SIL OFL) | bundled as `crates/weep/assets/fonts` (Inter's static faces come from the Inter release, JetBrains Mono from the Fleet tarball with its OFL.txt) |
| Icons | 934 SVGs under `frontend/icons/{dark,light}/...` in `fleet.frontend.resources-1.48.261.jar` | **not copied**: their names and geometry (16 px, 1 px strokes, `#E0E1E4` on dark) told which open-source set to use; WEEP draws from JetBrains' Apache-licensed `expui` set plus its own drawings |
| The user's settings | `~/.config/JetBrains/Fleet/settings.json` (`"theme"`, `"zoomLevel"`) | WEEP defaults to the theme named there, so it opens looking like the user's Fleet |

The theme file has four tables: `meta`, `palette` (named colours), `colors`
(about 684 UI keys such as `tab.background.selectedFocused`, each a hex
colour or a palette name, `#RRGGBBAA` with alpha last) and
`textAttributes` (157 editor and syntax keys such as `keyword`,
`editor.selection.focused`, `problem.error`, each an object with
`foregroundColor`, `backgroundColor`, `fontWeight`, `fontStyle`,
`textDecoration`). `tools/fleet-probe/extract-themes.py` pulls them out and
resolves the palette.

## Layout, measured from screenshots

Fleet was started on a scratch workspace (`jetbrains-fleet <dir>`), the
screen captured with `spectacle -b -n -f`, the window cropped with
ImageMagick and its pixel rows and columns run-length encoded with
`tools/fleet-probe/rle.py`. The shot is at **2.76 device pixels per logical
pixel** (the display's 1.38 scale times Fleet's `zoomLevel` 2.0 from the
user's settings), established from the window's logged logical size
(1280 × 800, `fleet.frontend.ui.root.RootView` in `fleet.log`) against its
rendered width and confirmed by the 14-unit hamburger icon rendering 38 px
wide and Inter's x-height at 13 px rendering 20 px.

| Element | Measured (device px) | Logical | WEEP constant |
| --- | --- | --- | --- |
| Toolbar (window content top to island top) | 98 | 35.5 | `TOOLBAR_HEIGHT` 36, content centred |
| Toolbar icon buttons, centre to centre | 88 | 32 | `TOOLBAR_BUTTON` 28 + `TOOLBAR_GAP` 4 |
| Toolbar icons | 14-unit glyph at 38 px | 16 px icon | `ICON_SIZE` 16 |
| Window edge to island, island to island | 22, 24 | 8, 8.5 | `ISLAND_MARGIN` 8 |
| Island corner | ~22 | ~8 | `ISLAND_RADIUS` 8 |
| Panel tab ("Files"), height incl. 1 px border | 78 | 28.3 | `PANEL_TAB_HEIGHT` 28 |
| Island top to panel tab top | 18 | 6.5 | `PANEL_HEADER_PAD_TOP` 6 |
| Panel tab bottom to first tree row | 14 | 5 | `PANEL_HEADER_PAD_BOTTOM` 5 |
| Tree row pitch (glyph top to glyph top) | 72 | 26.1 | `TREE_ROW_HEIGHT` 26 |
| Selected root row background | 68 | 24.6 | painted full row height (estimate) |
| Root row text from island edge | 56 | 20 | `TREE_ROOT_PAD_LEFT` 14 inside a 6 px inset |
| First-level chevron box from island edge | ~30 | ~11 | `TREE_PAD_LEFT` 5 + 6 px inset |
| First-level text from island edge | 88 | 32 | chevron 16 + `TREE_ICON_GAP` 5 |
| Editor tab bar (island top to current line) | 108 | 39 | `EDITOR_TAB_BAR_HEIGHT` 40 |
| Editor tab height incl. border | 80 | 28.6 | `EDITOR_TAB_HEIGHT` 28 |
| Editor line height (current-line wash) | 60 | 21.4 | `EDITOR_LINE_HEIGHT` 21 (13 px × 1.6) |
| Line numbers, right edge from island edge | 102 | 37 | `GUTTER_NUMBER_RIGHT` 36 |
| Text start from island edge | 170 | 61 | `GUTTER_WIDTH` 60 |
| Island bottom to window bottom (status bar) | 76 | 27.5 | `STATUS_BAR_HEIGHT` 27, text centred |
| UI font | Inter, x-height 20 px | 13 px | `UI_FONT_SIZE` 13 |
| Editor font | JetBrains Mono | 13 px | `EDITOR_FONT_SIZE` 13 |

Still estimated rather than measured after this pass: the radii of panel
tabs, editor tabs and tree rows (6, 6, 4) and the caret width (2). The
second pass below settled the tree indent, the editor tab's padding, the
scrollbar thumb and the left panel's width.

## Second pass: Windows, zoom 1.0, 1.5 device px per logical px (2026-11-01)

Fleet 1.48.261 for Windows (`Fleet-1.48.261/Fleet.exe`, the same build as
the tarball) on Windows 11, a 3840 × 2160 display at 150 %, Fleet's
`zoomLevel` unset (1.0), so **1.5 device px per logical px**: every number
below is device px ÷ 1.5. The harness is `tools/fleet-probe/winprobe.py`
(launch, place the client area at 1280 × 800 logical, drive by `SendInput`,
grab the client area) with `make-fixture.py` for the workspace,
`scenes/editor.json` for the steps and `compare.py` for the scan lines; the
same scene ran unattended against Fleet and against WEEP, and the deltas are
`compare.py`'s. Shots live outside the repo in `~/weep-probe/out/`.

What differs from the KDE pass:

- **Fleet draws its own title bar on Windows.** The toolbar is the caption:
  the window buttons (minimise, maximise, close) sit at its right end, each
  46.67 logical (70 device) wide, so the right icon group ends at 1130 and
  the caption area runs 1140–1280. The toolbar also carries the window
  title: the workspace name, truncated with an ellipsis at about 270 px,
  then a branch icon and the branch name (`main`), the whole group centred
  on the window's centre (640), not between the icon groups. Rows 0–1 of
  the client area (2 device px) are the frame's accent line (`#4C4A48`),
  drawn by the system over the toolbar. gpui's Windows window also has a
  client-area title bar and draws no caption buttons, so WEEP must draw
  them (M1).
- The island margins at this scale are not symmetric: left 7.3 (11 device),
  right 6.0 (9 device), between islands 8.0 (12), top 36.0 (54), bottom
  28.0 (42). Why the right margin is 2 device px narrower than the left is
  not known; WEEP keeps 8 on both sides until a shot at another window size
  says more (batch 2).

Measured along `compare.py`'s scan lines, logical px:

| Element | Fleet | WEEP before | WEEP after | Constant |
| --- | --- | --- | --- | --- |
| Toolbar bottom / island top | 36.0 | 36.0 | 36.0 | `TOOLBAR_HEIGHT` 36 |
| Logo glyph centre | 16.7 (16 px glyph) | 20.0 | 18.0 (WEEP's glyph is 20 px in the same 24 px box) | `TOOLBAR_PAD_X` 4 (was 6) |
| Toolbar button centres (menu, panels) | 50.0, 82.0, 114.0, 146.3 | 52, 84, 116, 148 | 50, 82, 114, 146 | `TOOLBAR_BUTTON` 28 + `TOOLBAR_GAP` 4 |
| Last panel button centre to separator | 22.7 | 24.3 | 22.3 | `TOOLBAR_SEPARATOR_MARGIN` 4 (was 6) |
| Tools grid, collaborator centres | 191.7, 224.0 | 196.7, 229.0 | 190.7, 223.0 | same |
| Left island width | 360.0 (7.3–368.0) | 300.0 | 360.0 | `LEFT_PANEL_WIDTH` 360 (was 300) |
| Files tab (selected) top, bottom at x=18.67 | 43.3, 70.0 | 43.3, 70.0 | same | `PANEL_TAB_HEIGHT` 28 |
| Files tab left edge, right edge at y=56 | 14.7, 56.0 | 14.7, 57.3 | same | `PANEL_TAB_PAD_X` 6 (text width differs by 1.3) |
| Tree row pitch | 26.0 | 26.0 | 26.0 | `TREE_ROW_HEIGHT` 26 |
| Selected tree row background height | 24.0 (336.0–360.0) | 26.0 | 24.0 | `TREE_ROW_INSET` 1 |
| Selected row left, right inside a 7.3–368 island | 14.0, 362.0 | 14.0, 302.0 | 14.0, 362.0 | `PANEL_PAD_X` 6 |
| First-level chevron centre, text start | 27.3, 40.0 | 26.3, 40.0 | same | `TREE_PAD_LEFT` 5 |
| Second-level chevron centre, text start | 43.3, 56.0 | – | – | `TREE_INDENT` 16 (confirmed, was an estimate) |
| Root row text start | 28.0 | 28.0 | 28.0 | `TREE_ROOT_PAD_LEFT` 14 |
| Editor tab top, bottom (border outer) | 42.0, 70.0 | 42.0, 70.0 | same | `EDITOR_TAB_HEIGHT` 28 in a 40 band |
| Editor tab border | 1.33 (2 device px) | 0.67 (1 device px) | 0.67 | not yet: gpui `border_1` is 1 device px at 1.5 |
| Editor tab width for `main.rs` | 91.3 (383.3–474.7) | 106.7 | 91.3 (382.7–474.0) | `EDITOR_TAB_PAD_LEFT` 4, `EDITOR_TAB_ICON_GAP` 5, `EDITOR_TAB_CLOSE_GAP` 2, `EDITOR_TAB_PAD_RIGHT` 2 (was 8 / 6 / 6 / 8) |
| Tab icon glyph, title, close glyph (from tab left) | 5.3–19.3, 25.3–72.7, 77.3–84.7 | 12–20, 30.7–74.7, 86–94 | 8–16, 25.3–69.3, 76.7–84.7 | title is 3 px wider in Fleet: its label is a heavier weight; WEEP's icon glyph is 8 px wide against Fleet's 14 |
| Editor line pitch (current-line wash) | 22.0 (76.0–98.0) | 20.7 | 22.0 | `EDITOR_LINE_HEIGHT` 22 (was 21) |
| Line-number right edge, text start (from island left) | 35.3, 62.0 | 35.3, 61.3 | same | `GUTTER_NUMBER_RIGHT` 36, `GUTTER_WIDTH` 60 (62 since batch 5: the 61.3 was glyph ink, the selection and the boxes put the origin at 62) |
| Scrollbar thumb: width, right edge, top | 6.0, flush at 1274, 76.0 | 6.0, 2 px in, 76.0 | 6.0, flush, 76.0 | `SCROLLBAR_THUMB` 6, no inset |
| Scrollbar thumb length (38-line file) | 523.3 | 334.7 | 334.7 | not yet: Fleet's scroll range past the end is shorter than WEEP's page |
| Island bottom / status bar height | 772.0 / 28.0 | 773.3 / 26.7 | 772.0 / 28.0 | `STATUS_BAR_HEIGHT` 28 (was 27) |
| Status bar left text start | 15.3 | 16.7 | 16.7 | `STATUS_PAD_X` 8 |
| Status bar right text end | 1268.0 | 1263.3 | 1268.0 | `STATUS_PAD_RIGHT` 4 |
| Status bar gaps between right items | 14.7, 11.3, 11.4 | 24 | 12 | `STATUS_GAP` 12 (was 24) |
| Current line wash colour | `#152639` | `#162639` | `#162639` | alpha blend rounds differently by 1 |

Colours sampled at the same points (`compare.py` samples) match exactly:
window background `#090909`, island `#18191B`, selected panel tab
`#28292B`, selected tree row `#363739`, selected tab fill `#142F4D` with
border `#0E4F98`, scrollbar thumb `#363739`.

A single click on a folder's arrow in the Files tree opens or closes it;
elsewhere on the row it only selects (seen in Fleet by the user, 2026-11-30,
not probed). WEEP's click area is an estimate: the arrow's 16 px box at the
row's full height, and its cell in the tui skin.

Behaviour the shots showed that WEEP does not do yet (all M1–M3 items,
listed so the next pass can check them off):

- Opening a file selects it in the Files tree (`files.selectOpenedFile`),
  and the root row loses its selection; WEEP keeps the root row selected.
- The status bar reads, left: the path relative to the root with the
  symbol under the caret appended (`src / main.rs / Record`), no root
  name; right: `LF`, then `1:1`, then `UTF-8`, then `Rust`. WEEP prints the
  root name first and puts `1:1` before `LF`.
- The root row's label is clipped at the island's edge with no ellipsis;
  WEEP clips at the row's inset.
- A green "no problems" check sits in the editor island's top-right corner.
- File icons are per type (Rust gear, Markdown, git, EditorConfig, plain
  text lines); WEEP's placeholders are letters.
- The Trust dialog: Escape leaves Smart Mode off, which is the state every
  probe wants.

## Third pass: M1 batches 1–3 (2026-11-02, Windows, 1.5 device px per logical px)

Scenes `light`, `panels`, `splitters` and `tabs` (`tools/fleet-probe/scenes/`)
ran unattended against Fleet 1.48.261 with `winprobe.py run`; the numbers
below are device px ÷ 1.5 read off the shots with the run-length and
ink-projection snippets, the colours are the shots' pixels checked against
the resolved theme files. "Estimate" marks a value the shots do not pin down.

### Batch 1: light theme, caption, maximised

- **Light theme** (`fleet_settings` `{"theme": "light"}`): window `#EEEFF0`
  (`background.primary`), islands `#FFFFFF` (`island.background`), current
  line `#E6F0FC`, scrollbar thumb `#D1D1D1`. The island edges carry **no
  border and no shadow** in either theme: the fill meets the window colour
  directly (one anti-aliased device px). `shadow.*` is for popups only.
- **Window caption (Windows).** Rows 0–1.33 are the system's accent line
  (`#4C4A48`), drawn over the toolbar in both themes and absent when
  maximised. Three caption buttons, each 46.67 wide, fill the toolbar's
  height (0–36): minimise 1139.3–1186, maximise 1186–1232.7, close
  1232.7–1280. Glyphs are 10 × 10 centred in the button (minimise is a 10 ×
  1.33 line), drawn in `icon.primary`. Hover: close `#C42B1C` with a white
  glyph (Windows' own colour, not a theme key); minimise and maximise
  `#E5E6E7` on the light toolbar, which is `ghostButton.off.background.hovered`
  (`DarkTint_6`). The right toolbar group therefore ends at 1130 and the
  toolbar's own buttons keep their 28 px size.
- **Window title in the toolbar.** Workspace name (`text.primary`, 13 px)
  truncated with an ellipsis at 270 px, 16 px gap, a 16 px branch icon, 8
  px gap, the branch name; the whole group centred on the window's centre
  (471.3–808 around 640), not between the icon groups.
- **Maximised** (2560 × 1392 logical): nothing rescales; the left island
  stays 360, the right margin 6, the toolbar 36, the status bar 26 of which
  the bottom 2 are under the screen edge.

### Batch 2: panels

| Element | Fleet | Constant |
| --- | --- | --- |
| Bottom island (window 800 tall) | 472–772, **300** tall | `BOTTOM_PANEL_HEIGHT` 300 (was 220) |
| Right island | 914–1274, **360** wide | `RIGHT_PANEL_WIDTH` 360 |
| Gap between islands | 8 (368–376, 464–472, 906–914) | `ISLAND_MARGIN` 8 |
| Splitter hit zone | the 8 px gap itself (a drag from x=364 or y=540 did nothing, from 372 and 468 it resized); no hover highlight within 800 ms | `SPLITTER_WIDTH` = gap |
| Left panel minimum | 200 (reopened at 200 after a drag to 0) | `PANEL_MIN_WIDTH` 200 |
| Dragging past the minimum | collapses the panel (left to 0, bottom to the window bottom, right to the window edge all hid it) | measured since ("A panel's gap dragged past its minimum", 2026-12-09): the panel holds at its minimum through a 100 px hold zone first, `PANEL_COLLAPSE_SIZE`; the bottom panel's minimum is 200 too, `PANEL_MIN_HEIGHT` (was 100, an estimate) |
| Bottom panel after a drag to y=250 | island 254–772 (518 tall) | the gap follows the pointer |
| Narrow left panel (200) tab row | `Files Search Git ⁞ +`: tabs clip, an overflow glyph, `+` stays visible | estimate: overflow glyph is `expui/general/moreVertical`. Measured since ("A panel's tab row too narrow for its tabs", 2026-12-07): there is no glyph, the row scrolls and its cut end fades; what read as a glyph was the faded label |

Empty panel (bottom and right open with no tool): a 24 px panel icon, 20
px gap, the title ("Bottom Panel", 16 px semibold, `text.primary`, line
20), 6 px gap, the description ("Open new tool or drag-n-drop tool from
other panels", 13 px `text.secondary`, line 16, wrapping), 10 px gap, a
secondary button "Open Tool ˅" 24 tall × 92 wide (`button.secondary.*`,
`#2C2D2F` fill, text 13 px, estimate: padding 10, chevron 16 with a 4 px
gap, radius 4). The group is vertically centred in the island and
left-aligned inside a box inset **15 % of the island's width** on each
side (54 in 360, 80 in 530, 134 in 898, 158.7 in 1058). When the panel has
just opened its button carries the keyboard focus: a 2 px `focusOutline`
ring (`#224271`) outside a 1 px `border.focused` (`#2A7DEB`) border.

The `+` tool chooser (`panels-fleet-plus-popup`): a popup 166 × 316.7 at
233.3–399.3 × 73.3–390, i.e. its top 2 px below the tab row and its left
edge 6 px left of the `+` button's box; 1 px `popup.border`, `popup.background`
`#252629`, a shadow about 8 px wide and slightly heavier below (estimate:
`shadow.background.medium`, blur 8, offset 0/2). Inside, 6 px padding: a
search field 24 tall (16 px magnifier at x 248, placeholder "Search" at
267.3 in `text.tertiary`), 6 px, a 1 px `popup.separator` inset 6.7 from the
popup edges, 6 px, then 28 px list rows: 16 px icon at x 248 (8 px row
padding), 4 px gap, 13 px label. The list is alphabetical: AI Assistant,
Breakpoints, Debug, Debugger Console, Docker, Empty Diff, Files, Git,
History, Preview, … and scrolls (thumb 4.67 wide, 1.33 inside the border)
because the popup's height is capped at 316.7 (estimate: a fixed cap).

`hide-active-panel` (Shift+Escape) with focus in the Files tree hid the
left island; the editor island then starts at 7.33.

### Batch 3: editor tabs

| Element | Fleet | Constant |
| --- | --- | --- |
| Tab gap | 4 (notes.txt 382–482.7, README.md from 486.7) | `EDITOR_TAB_GAP` 4 |
| Hovered tab | fill `#28292B` = `tab.background.hovered`, no border, 42–70 | |
| Selected, unfocused | fill `#28292B` = `tab.background.selected` (the preview shot, focus in the tree) | |
| Preview tab (`editor.previewTab`, single click in Files) | title in italic, otherwise a normal tab; replaced by the next single-click file | italic |
| Modified tab | title, 2 px, an 8 px box holding a 4 px `tab.text.selectedFocused` dot, then the usual 16 px close box and 2 px pad: the tab grows by 9.3 | `EDITOR_TAB_DOT` 4 in 8 |
| Tooltip on a tab (the file's full path) | appears within 700 ms at the pointer's x (431.3 for a pointer at 430), 2 px below the tab row; `tooltip.background` `#323438`, no border, radius ~4, padding 8, 13 px text on an 18 px line, wraps at 616 wide | estimate: 500 ms, max width 600 |
| Overflow | the row scrolls to keep the active tab visible; a dim 8 px `‹` at x 378–384 (box 376–392) marks hidden tabs to the left, the first tab then starts at 396 | estimate: `›` likewise at the right end |
| Drag | the dragged tab follows the pointer as a 32 px tall ghost: the tab with a 2 px `tab.focusOutline.dragAndDrop` (`#2A7DEB`) ring, radius 6, on `tab.background.hovered`; its old place stays empty at the tab's width until the drop | |
| `split-right` | a second editor island of equal width (376–821.3 and 829.3–1274, gap 8) with its own tab row, holding a copy of the current tab, which it selects and focuses | |

Status bar after the probes: `src / main.rs / Record` (path from the root,
then the symbol under the caret) on the left; `LF · 7:12 · UTF-8 · Rust` on
the right. The symbol needs Smart Mode and tree-sitter later; the order is
M1's.

### WEEP after this pass

The same scenes ran against WEEP (`winprobe.py run <scene> weep`, each launch
in a fresh `WEEP_CONFIG_DIR`). `compare.py` on the `editor` and `light`
scenes: every island, tab-row and status-bar edge within 1 px, every colour
sample equal; the remaining differences on the scan lines are glyphs (WEEP's
file monograms and logo are narrower than Fleet's icons, so edges inside
text runs differ). Read off the WEEP shots with the same ink projection:

| Element | Fleet | WEEP | Constant |
| --- | --- | --- | --- |
| Panel tab labels (Files, Search, Git, History, +) | 20–48.7, 66–109.3, 130.7–147.3, 168–212.7, 234–245.3 | 20.7–49.3, 67.3–109.3, 130–147.3, 168–211.3, 228.7–242 | `PANEL_TAB_PAD_X` 9, `PANEL_TAB_SELECTED_PAD_X` 6, `PANEL_TAB_PLUS_GAP` 4 (was one 6 px pad) |
| Selected editor tab box, title, close glyph | 381.3–474.7, 408.7–456, 461.3–468 | 382–475.3, 408.7–454.7, 460.7–467.3 | `EDITOR_TAB_CLOSE_GAP` 1 (was 2); the selected title is semibold; the 1.33 border lies outside the 4 / 2 padding |
| Tree row pitch | 26 | 26 | the row is 26 with the 24 px wash inside it (a margin on a `uniform_list` item was dropped) |
| Tooltip box for a pointer at (430, 56) | 431.3–1043 × 72–122.7 | 430.7–1030 × 72.7–107.3 (one line: WEEP's path was shorter) | `TOOLTIP_OFFSET_Y` 16, `TOOLTIP_MAX_WIDTH` 616 |
| `+` chooser | 233.3 × 73.3, 166 wide | 230 × 70, 166 wide | `POPUP_OFFSET_X` 8 (the popup's left edge on the glyph's), `POPUP_OFFSET_Y` 2 |
| Caption buttons, hover | 46.67 each, close `#C42B1C` with a white glyph | same | `CAPTION_BUTTON_WIDTH`, `CAPTION_GLYPH` |
| Bottom island (window 800) | 472–772 under the editor only | same | `BOTTOM_PANEL_HEIGHT` 300; the bottom panel sits between the side panels |
| Right island | 914–1274 | 914–1274 | `RIGHT_PANEL_WIDTH` 360 |
| Empty panel group | icon 24, title 16/20, text 13/16, button 24 × 92.7, inset 15 % | same | `EMPTY_PANEL_*`, `BUTTON_PAD_X` 6, `BUTTON_ICON_GAP` 4, `BUTTON_CHEVRON_BOX` 12 |
| Scrollbar thumb right edge | 1274 | 1272 | not yet: Fleet's right window margin is 6, WEEP keeps 8 on both sides |

WEEP's side of the `tabs` scene differs in its steps (no Goto until M3):
three files come from the command line and the preview tab is clicked last,
so it ends the row rather than starting it, and a double-click's first click
replaces the preview tab, so the overflow shot has no preview tab. The
`settings-live` scene (WEEP only) changed `theme`, `zoomLevel` and
`editor.fontSize` on disk while WEEP ran: the window followed within a second
(toolbar 36 → 54 at zoom 1.5, line 22 → 27 at 16 px), and `zoom-out` wrote
`zoomLevel` back to the file. Fleet's zoom step is still unmeasured: WEEP
uses 0.1.

Still different after this pass, for the next one: Fleet's file-type icons
are filled drawings where WEEP paints monograms; Fleet's logo glyph is 16 px
in its 24 px box where WEEP's is 20; the green "no problems" badge (M6); the
overflow glyph a narrow panel's tab row shows before its `+`; the right
window margin of 6; the panel tab padding model (which tab is selected
changes the row by about 1 px); and the tab tooltip's delay, which gpui
fixes at 500 ms.

## Fourth pass: M2 batch 5, the editor surface (2026-11-02, Windows, 1.5 device px per logical px)

Scenes `surface` and `surface2`. Ctrl+R is `run-and-debug` on Windows (the
replace bar is Ctrl+H), which gave the Run & Debug popup as a bonus for M6.

| Element | Fleet | Constant or key |
| --- | --- | --- |
| Selection | `editor.selection.focused` fill (opaque `#6A3D88` in dark_purple, read 106,61,136 on the shot), the full 22 px line, **one shape over its rows** (the user's shot of `make_icons.py`, lines 24-40 selected, scale 2 read off the 44 px pitch; corrects the earlier "each row its own rounded rectangle"): the left edge runs straight from the first row to the last; the outline is rounded only where it turns, convex where a row sticks out past its neighbour, concave in the inner turn, both of about 4 (least-squares fit of a quarter circle to the edge coverage: convex 7.6 device px on two corners, concave 8.0 on three); a row ending exactly at the line's end (Shift+End) ends at the last character; a row the selection runs past gets one character cell more (7.5–8 measured on lines 1 and 3; 15.55 device px on the shot, a monospace cell); an empty selected row shows a stub 8.0 device px wide from the text start (156.6–164.6, the same x as the rows' left edge), and its neighbours turn into it with concave corners of the same radius; the last row's bottom corners are convex; the current-line wash stays under it. **Estimates:** one radius for both kinds (the fits differ by 0.4); two rows' ends closer than twice the radius (none on the shot) each turn with half the step; rows that do not overlap in x, and rows with something laid between them (code vision, inline usages), are separate shapes; the first row's top-left corner (under the caret on the shot) | `SELECTION_RADIUS` 3.8 (the same fit on WEEP's `xprobe` shot read 8.2/8.4 device px at 4.0), `SELECTION_EMPTY_LINE_WIDTH` 4; `editor/selection_shape.rs` |
| Current line with a selection | the wash is painted; the selection paints over it | |
| Identifier under the caret | `identifier.underCaret` box on every whole-word occurrence, the caret's own included: the glyph run wide, 20.67 tall (0.67 in from the line's top and bottom), rounded (AA on the end columns, about 2 px) | `OCCURRENCE_INSET` 0.67, `OCCURRENCE_RADIUS` 2 (estimate) |
| When the boxes appear | with the caret put at 7:12 by Goto they were there; after a click at 7:15 none showed within 2 s. Estimate: when the caret touches an identifier and the view has been idle | |
| Bracket match | `editor.brace.match` box on both brackets when the caret is next to one: the character cell wide, the full line tall | |
| Indent guides | one device px of `editor.indentGuide` ink at the text origin of each tab stop before a line's indent (spread over 3 device px: `#1C1D1F #262729 #222325`, together one pixel of the key's alpha), solid although the key says `DASHED`, continuing through blank lines inside a block (line 17), absent between blocks (line 12): a blank line takes the smaller of its neighbours' indents. The caret's block is drawn over in `editor.indentGuide.current` (peak `#454648`): the innermost block that holds the caret's row or that the caret's row opens (caret on line 7 `pub struct Record {`, at its end or inside its text: lines 8–10 are current) | `INDENT_GUIDE_WIDTH` 1 device px; `analysis::current_block` |
| Caret | 2 px, `editor.caret.background` | `CARET_WIDTH` 2 |
| Scrollbar | the thumb is translucent (`scrollbar.thumb.default` is `#FFFFFF21`): the current-line wash shows through it; a 12 × 2 px mark in the caret colour sits at the caret line, at `row × line height × track / content`, where the content includes the 4-line overscroll (line 7 → 178) | `SCROLLBAR_MARK_WIDTH` 12, `SCROLLBAR_MARK_HEIGHT` 2 |
| Find bar (Ctrl+F) | a field 841.3–1258 × 88–116: 416.7 wide, 28 tall, 16 from the island's right edge, 12 below the tab row, 1.33 `inputField.focusBorder.default` inside a 2 px `inputField.focusOutline.default`; a chevron (16 box, glyph 822.7–832) 10 px to its left opens the replace row. Inside, from the left: text at +6 (placeholder "Search (Alt+Up for history)" in `inputField.hint.default`), the match counter ("3/8") right-aligned at 1093, ↑ and ↓ in 16 px boxes at 1101 and 1123, a separator at 1147.3, the toggles Aa, W and .* at 1156.7, 1179.3 and 1203.3 (pitch 22, `toggleButton.*`, no visible border when off), a separator at 1224.7, the close glyph at 1236.7–1247.3, 8 px right pad. Tab from the field focuses ↑ | `FIND_BAR_*` |
| Matches | `editor.search.results` boxes the full line tall on every match; the current match is selected in the editor (unfocused `editor.selection` while the field has focus) and scrolled into view; a 12 × 2 scrollbar mark per match in `editor.search.results.scrollbarMarkColor` | |
| Replace bar (Ctrl+H) | a second field 6 px under the first (122–150), same width, `inputField.border.default`, with "Replace" and "Replace All" text buttons at its right; the chevron turns down | |
| Gutter hover | a chevron for every foldable line in a 16 px box at 416–432 (8 px glyph: `chevronDown` open, `chevronRight` folded) and, on the hovered line, a 10 px circle at 397.3–408 in a dim breakpoint colour; the chevrons go when the pointer leaves the gutter | `FOLD_CHEVRON_X` 40 from the island edge, `BREAKPOINT_HINT_X` 21.3 |
| Folded block | the lines collapse (7 → 12); the head keeps `{` and `}` with a `{…}` mark between: `editor.foldedMark.background`, 3 characters wide, the full line tall, radius about 3, "..." in `editor.foldedMark.text` | |
| Sticky lines | the enclosing block heads of the first visible line, one row each at the top on the editor's background, a 1 device px `border` line under them and a 3 px shadow fading below; the content scrolls under | `STICKY_SHADOW` 3 (estimate) |
| Run & Debug popup (Ctrl+R, M6) | 687 × 182 at (301.3, 64.7), `popup.background`, a title, a 28 px field with the focus ring, a workspace heading, a 24 px `listItem.background.focused` row with Run and Debug buttons, a separator, "Edit Run Configurations..." | |

Not settled by this pass: caret blink timing (harness G), soft wrap, rendered
whitespace and the `editor.guides` ruler, which need a `fleet_settings`
scene each. Fleet's scrollbar thumb is about 2 % shorter than track² /
content (523 against WEEP's 536 for 36 + 4 lines in a 694 px track) while its
marks scale by track / content; WEEP keeps the simple formula.

WEEP after batch 5 (the `surface` scene replayed, read off with the same
scans): the selection rows land on Fleet's to 0.67 px (438–921.3, 438–441.3,
438–680, 438–441.3, 438–446 against 445.3), the brace boxes at 578–586 and
438–446, the `Record` occurrence box at 500.7–547.3 (Fleet 500–547.3), the
guides at 438 as one device px of `#363739` with the caret block's at
`#6B6C6D` (Fleet's ink spread over three device px sums to the same), the
caret-line scrollbar mark at 178–180. The text origin moved from 60 to 62
(`GUTTER_WIDTH`): glyph ink now starts at 438.7 against Fleet's 438–439.3.

## Fifth pass: the rest of M2, built from batch 5 (2026-11-02)

No new Fleet shots: the find bar, the folds and the sticky lines were built
from the batch 5 rows above, and what those rows do not pin down is an
estimate here until the `find`, `fold` and `wrap` scenes run against Fleet.
WEEP's side of the three scenes ran on 2026-11-02 (shots in
`~/weep-probe/out/{find,fold,wrap}-weep-*.png`): the find field sits at
88–116 with its right edge 16 from the island's, the `{…}` mark folds lines
7–11 of `main.rs` to one row, the 300-column line wraps at the view's edge
with the ruler at column 80, and `fn main() {` pins to the top once the
view starts inside it.

From batch 5, now constants (`theme.rs::metrics`):

| Element | Fleet (batch 5) | Constant |
| --- | --- | --- |
| Find field | 416.7 × 28, right edge 16 from the island's, top 12 below the tab row | `FIND_BAR_WIDTH` 416 (the Mac's crisp 840-1256, seventeenth pass), `FIND_BAR_HEIGHT` 28, `FIND_BAR_RIGHT` 16, `FIND_BAR_TOP` 12 |
| Focus ring | 1.33 `inputField.focusBorder.default` inside 2 px `inputField.focusOutline.default` | `INPUT_FOCUS_BORDER` 1 on whole device pixels (2 device px: 1.33 here, 1 on a 200 % Mac, seventeenth pass), `FOCUS_OUTLINE` 2 |
| Field interior | text at +6; from the right: pad 8, close box 16, 8, separator, 7, toggles Aa W .* (20 wide, 2 apart, pitch 22), 6, separator, 8, ↓ and ↑ boxes 6 apart, 8, the counter | `FIND_BAR_PAD_LEFT` 6, `FIND_BAR_PAD_RIGHT` 8, `FIND_BAR_CLOSE_GAP` 8, `FIND_BAR_SEPARATOR_GAP_RIGHT` 7, `FIND_BAR_TOGGLE` 20, `FIND_BAR_TOGGLE_GAP` 2, `FIND_BAR_SEPARATOR_GAP_LEFT` 6, `FIND_BAR_ARROW_GAP` 6, `FIND_BAR_COUNTER_GAP` 8 (the gaps are back-solved from the glyph positions 1093, 1101, 1123, 1147.3, 1156.7–1203.3, 1224.7, 1236.7, 1258) |
| Replace chevron | 16 box, glyph 10 left of the field | `FIND_BAR_CHEVRON_GAP` 5.33 (box to field) |
| Replace field | 6 under the find field, `inputField.border.default`, "Replace" and "Replace All" at its right | `FIND_BAR_ROW_GAP` 6 |
| Fold chevron | 16 box at 40 from the island's left, on hover; `chevronDown` open, `chevronRight` folded | `FOLD_CHEVRON_X` 40 |
| Folded mark | `editor.foldedMark.background`, 3 cells wide, radius about 3, "…" in `editor.foldedMark.text` | `FOLDED_MARK_CELLS` 3, `FOLDED_MARK_RADIUS` 3 |
| Sticky lines | the enclosing block heads at the top on the island's background, 1 device px `border` under them, a 3 px shadow fading below | `STICKY_SHADOW` 3 |
| Caret-line scrollbar mark | the caret colour | now `editor.currentLine.scrollbarMark` (the same value in the dark theme) |

Estimates introduced by this pass, the first targets for the three scenes:

- `INPUT_RADIUS` 4 (the field's corners), `FIND_BAR_SEPARATOR_HEIGHT` 16,
  `TEXT_BUTTON_PAD_X` 8, the toggle's corner radius (`BUTTON_RADIUS` 4),
  the find field's typeface (the UI face) and the counter's colour
  (`text.secondary`), the input caret at 1 px.
- Soft wrap: continuation rows start at the text origin (`WRAP_INDENT` 0),
  the wrap is at the last blank before the view's edge (less the scrollbar).
- `editor.guides`: a 1 device px line in `editor.indentGuide` (no key names
  the ruler's colour); `editor.renderWhitespace`: `·` and `→` glyphs in
  `editor.whitespaceIndicator`.
- `editor.lineNumbers: Off` keeps the gutter's width; `Relative` shows the
  caret row's own number.
- The caret blinks on a 500 ms half period (`CARET_BLINK_MS`; harness G);
  the block caret is the cell at half opacity under the glyph, the
  underline caret 2 px at the cell's bottom.
- `editor.centerEditorHorizontally` and `distractionFreeMode` centre a
  120-column editor area (`CENTERED_COLUMNS`).
- The prompt popups (`new-file`, `files/rename`, line endings,
  paste history) borrow the Run & Debug popup's shape until batch 6:
  600 wide (`PROMPT_WIDTH`), top at 64.67, 24 px rows, a 28 px field.
- Settings defaults not read off Fleet's Settings tool (batch 8), marked in
  `weep-settings`: `editor.autoDetectIndentation` true, `trimTrailingSpacesOnSave`
  false, `autoSave` false and `autoSave.delay` 1000, `localBigFileMinimumThreshold`
  20, `editor.stickyLinesMaxCount` 5, `editor.caretShape` Line,
  `editor.caretSmoothAnimation` false, `editor.ligatures` true,
  `editor.honorCamelHumps` true, `editor.useSelectionForSearch` true.

## Sixth pass: M3 workbench tools, built from Fleet's state files (2026-11-02)

Fleet's help site was retired in December 2025 (every page redirects to a
blog post), so the first build of the Goto panel, the Search tool, the menus
and the dialogs came from the two sources left, Fleet's own data files
(source 1) and its runtime state (source 2), plus the popups batch 5 caught.
The same day Fleet's side of the `goto` and `popups` scenes ran (the last
subsection) and the estimates below gave way to the measured values; they
are kept as the record of what the state files alone could say.

### What Fleet's state says

Fleet's local storage on this machine (`%APPDATA%\JetBrains\Fleet\localStorage`,
per-workspace `frontend/db.1.48.0.json` and `layout-recovery.6.json`) is a
durable snapshot of its entity store, and three entities describe the M3 tools:

| Entity | Fields and values seen | WEEP |
| --- | --- | --- |
| `fleet.frontend.ui.gotoPanel.GotoPanelViewState` | `isPreviewHidden` false, `isPreviewHorizontal` false, `splitRatioHorizontal` 0.33, `splitRatioVertical` 0.5, `queryHistoryMap` `{"Goto": ["main.rs"]}` | the preview shows by default, beside the list, the list taking 0.33 of the width (`GOTO_LIST_SHARE`); `gotoPreviewHidden` persisted per workspace in `layout.json` |
| `fleet.frontend.navigation.RecentNavigationEntity` | `title`, `iconKey` (`icons.file-types.rust`), `key` (a file address), `location` (document + caret offsets), `timestamp` (a counter), `reachable` | the recent files, most recent first, lead the empty Everything and Files lists; kept in `layout.json` as `recent` |
| Search tool tab (`viewTypeId` `text-search`) | `query` `{text, caseSensitive, words, regex, order 0, limit 100, rootDirectory null, path "", mask ""}`, `replacement`, `searchMode` `FIND`, `hasCloseButton` false | the same toggles, the file mask, the limit of 100 and a replace mode; `order`, `rootDirectory` and `path` are not exposed yet (M10 forms: `path` is the "In folder" field of Filter: Scope) |

The resolved keymap (`localStorage/keymap.0.json`, 241 entries) gives the
chords' presentable spelling (`Ctrl+Alt+Down`), which the menus and the
Goto hints use (`keymap::presentable`), but no action titles: those are
derived from the ids (`keymap::action_title`), with a hand table for the
ones whose words are not English.

### Batches 6 and 7, measured (2026-11-02, Fleet running beside the probe)

Fleet's side of the `goto` and `popups` scenes ran the same day against the
window the user had open (the driver's `run` starts its own Fleet, which a
running one absorbs; `attach.py` in the session's scratchpad plays a scene's
steps into an existing window instead). The values are device px ÷ 1.5 read
off the shots with run-length scans; the colours are the shots' pixels
resolved against the dark theme. They replaced the estimates above in
`theme.rs::metrics` and the Goto panel was rebuilt to this structure.

**The Goto popup** is one popup with four tab chips, not a list with tabs
beneath the field; its preview sits under the list, not beside it
(`isPreviewHorizontal` false means the split is stacked). Ctrl+Shift+F opens
its Text Search tab, not the Search tool in the panel.

| Element | Fleet | Constant or key |
| --- | --- | --- |
| Popup | 300.67–980.67 × 64.67–743.33 with a preview (680 wide, centred; 678.67 tall in an 800 window); Actions, Tools and Recent Workspaces end 2 px under their last row; `popup.background` (`popup.goto.background` has the same value), 1 px `popup.border` | `GOTO_WIDTH` 680, `GOTO_TOP` 64.67, `GOTO_MAX_HEIGHT` 678.67, `GOTO_BOTTOM_PAD` 2 |
| Tab chips | Goto · Actions · Tools · Text Search at 70–98 (28 tall), the first at x 308 (8 in), text 8 in, 6 between chips; the selected one on `tab.background.selectedFocused` inside `tab.border.selectedFocused`; two 24 px icon buttons at the right end (the preview toggle, open in a window) | `GOTO_TAB_TOP` 5.33, `GOTO_TAB_HEIGHT` 28, `GOTO_TAB_PAD_X` 8, `GOTO_TAB_GAP` 6, `GOTO_ICON_BUTTON` 24 |
| Field | 308.67–972.67 × 108–136 (28 tall, 8 in, 10 under the chips) with the 2 px `inputField.focusOutline.default` ring outside it (106–138); text at +8; no magnifier; "Search files, classes, functions, and symbols" | `GOTO_TAB_FIELD_GAP` 10, `GOTO_FIELD_HEIGHT` 28 |
| Filter buttons (Goto tab) | Files · Symbols · Symbols in File at 144–168 (24 tall), 6 under the ring, 10.67 apart: `button.secondary.*` off, `button.primary.*` on | `GOTO_CHIP_HEIGHT` 24, `GOTO_CHIP_TOP_GAP` 6, `GOTO_CHIP_GAP` 10.67 |
| Section header | "Recent" (empty query), "Found", "Active", "New" in `text.secondary`, a 26 px row 8 under the buttons | `GOTO_HEADER_HEIGHT` 26, `GOTO_BLOCK_GAP` 8 |
| Rows | 26 px pitch, a 24 px wash of `listItem.background.focused` (#194474) on the selected row, 8 px row padding, a 16 px icon then 4 to the text; with nothing between the ring and the list (Actions, Recent Workspaces) the first wash starts 10 under the ring; a file's folder follows its name in `listItem.text.secondary`; a symbol's file, an action's shortcut, a match's `file:line` and a workspace's path are right-aligned in `text.secondary`; Actions and Text Search rows carry no icon | `GOTO_ROW_PITCH` 26, `GOTO_ROW_HEIGHT` 24, `GOTO_LIST_FIELD_GAP` 10 |
| Matched letters | a box of `search.match.background` (#9F680C80) behind them, the text in `search.match.text` | |
| Everything | files and symbols only (Actions and Tools are their own tabs); "Recent" holds the recent files, the first selected | |
| Tools | "Active" (the tools in the panels), 8 px, a 1 px `popup.separator`, 4 px, "New" and every tool with its icon | `GOTO_SEPARATOR_ABOVE` 8, `GOTO_SEPARATOR_BELOW` 4 |
| Preview | a box on `island.background` 8 in from the sides, 462–736.67 under the Goto list (0.465 of the height left under the list's top), 6.67 above the popup's edge, holding the editor and a `src / main.rs / Record` breadcrumb at its bottom; `toggle-goto-preview` (Alt+2) removes it and the list runs to the bottom | `GOTO_PREVIEW_SHARE` 0.465, `GOTO_PREVIEW_BOTTOM_PAD` 6.67 |
| Symbols in File | an outline with chevrons: `Record`, then `id: u32`, `new(id: u32, name: &str) → Self` indented about 24; no header, no preview, the popup still full height | `GOTO_TREE_INDENT` 24 (estimate), `Symbol::signature` |
| Recent Workspaces (Ctrl+Alt+W) | the same popup with a bold "Recent Workspaces" title in the tab row's place, "Search workspaces", rows with the path right-aligned | |
| Text Search (Ctrl+Shift+F) | the fourth tab: the field holds Aa · W · .* and a replace toggle at its right; 6 under the ring an "In folder" field 492 wide with a folder icon and a "File mask: *.*" field 164 wide, 8 apart, 28 tall; a 28 px row "8 results in 1 files"; one 26 px row per match with the line (indent stripped) and `main.rs:5` at the right; the preview below. Ctrl+Shift+H adds a Replace field 8 under the ring and "Replace · Replace All" secondary buttons (24 tall, 8.67 apart) 11.33 above the popup's bottom | `SEARCH_MASK_WIDTH` 164, `SEARCH_COUNT_ROW` 28, `GOTO_BUTTONS_PAD` 11.33, `GOTO_BUTTON_GAP` 8.67 |

**Menus.**

| Element | Fleet | Constant |
| --- | --- | --- |
| Position | the top-left corner at the pointer (a right click at (100, 139) gave a menu at 100.67 × 138.67); the main menu at 36.67 × 36.67, its left edge on the menu button's box, 2 under the toolbar | the menu button's x, `TOOLBAR_HEIGHT` + `POPUP_OFFSET_Y` |
| Rows | 28 tall; labels 14.67 in (6 px popup padding, 8 px row padding); shortcuts in `text.secondary` right-aligned 14.67 from the edge; a `›` in `text.secondary` on a submenu row | `MENU_ROW_HEIGHT` 28, `MENU_ROW_PAD_X` 8, `POPUP_PAD` 6 |
| Separator | a 12 px block: the 1 px `popup.separator` with 5.5 above and below | `MENU_SEPARATOR_PAD` 5.5 |
| Width | the longest row: the tree's menu 230.67, the editor's 232, a tab's 170.67, the main menu 139 | measured from the labels at render; `MENU_MIN_WIDTH` 140 |
| Tree menu | New File..., New Folder..., sep, Find in Files..., Open In ›, sep, Rename... F2, Delete... Shift+Delete, sep, Cut, Copy, Copy Path, Copy Relative Path, Paste, sep, Git › | WEEP: the same, with Cut, Copy, Paste and Git greyed (the file clipboard and M4); the seventh pass added Open in Split and dropped Find in Files from a file's menu |
| Tab menu | Close Ctrl+F4, Close Other Tabs, Close All Tabs, Close Saved Tabs, sep, Split Right Ctrl+\, Split Down, Pin, sep, Open In › | WEEP: without Split Down and Pin |
| Editor menu | Quick Fixes... Alt+Enter, sep, AI Actions ›, Refactor ›, Go To ›, Reformat Code Alt+Shift+F, sep, Git ›, sep, Cut, Copy, Paste, sep, Plugins › (greyed) | WEEP: Go To ›, sep, Cut, Copy, Paste (the rest are M4 and M7) |
| Main menu | File, Edit, View, Goto, Code, Run, Git, Window, Help, every row a submenu | WEEP: the nine, Run and Git holding a greyed row |

`compare.py` on the `goto` pairs after the rebuild: the popup's top, the
field, the selected row and the popup's fill within 0.7 px; the preview box
first landed 12.7 px low because its share had been taken of the whole
height under the list's top, where Fleet halves what is left after the 8 px
gap (`splitRatioVertical` 0.5): `GOTO_PREVIEW_SHARE` is now 0.5 of that, which puts WEEP's box top at 459.3
against Fleet's 462 (Fleet's own preview is 1.7 short of an exact half).

The M2 scenes `find`, `fold` and `wrap` ran against Fleet the same way. What
they add to the fifth pass, for the M2 follow-up: the find field's edges sit
2 px left of WEEP's because Fleet's right window margin is 6 (the M1
leftover); with the field open on a file scrolled to its top and a query
typed, Fleet's text moved down 52 px (line 1 from 87 to 139) while the
empty field and the replace form left it in place, a behaviour WEEP does not
have yet; the hovered gutter line carries a red breakpoint hint (#55262F at
398–408.7) and the fold chevron's hover wash reads #2A2C2F where WEEP paints
#53565A (`editor.foldIndicator.background.hovered` resolves differently or
WEEP draws it over a lighter base); every foldable line shows its chevron
while the gutter is hovered, as WEEP's does. The `wrap` scene (run with its
`fleet_settings` through `attach`) confirms `WRAP_INDENT` 0: the
continuation rows of the 300-column line start at the text origin, the
current-line wash covers all three rows of the wrapped line, and the
`editor.guides` ruler stands at column 80 (x 1061.3, WEEP 1062.7).

Still estimated after this pass: the preview box's radius (6) and its
breadcrumb line (24); the outline's indent (24); the confirm dialog (twice the
scene's click on a tree row left the keyboard in Fleet's editor, so
Shift+Delete cut a line there instead, undone each time; Fleet's tree takes
the focus on some other event, to be found before the dialog can be shot;
settled by the M10 pass: a folder's Delete... from the menu);
toasts and the Notifications tool, which no probe step triggers (settled by
the M10 pass); the Search tool in the panel, which no chord opens (its form
recorded in the M10 pass). The Fleet shots carried over to WEEP
with no change to the bundled themes: every colour read off them resolved to
a key already in use.

## Seventh pass: batch 8, the Settings tool, and the dialogs scene (2026-11-02)

The `settings` and `dialogs` scenes were played into the running Fleet
(`winprobe.py attach`, which now applies a scene's `fleet_settings`) with
the fixture open. Device px ÷ 1.5, read with run-length scans; colours are
the shots' pixels resolved against the dark theme.

### The Settings tool

Fleet opens Settings as an editor tab ("Settings", the gear icon) in the
active split, not as a dialog. Inside the tab a 720 px column is centred in
the island (464.7–1184.7 in a 1280 window with the left panel open), and
everything below lives in it:

| element | measured |
|---|---|
| search field | 28 high (ring rows 114–116 and 144–146, `#224271` = `textField.focusOutline`), top 32 under the tab row, full column width; the magnifier at the left, "Search" placeholder |
| scope row | 18 under the field: a 28 px "Global" chip (57.33 wide, 8.67 padding, white semibold text, filled `#0870E440` = `tab.background.selectedFocused` with the tab's focused border), the workspace name 16 after it in secondary text, "Plugins" as a `link.text` at the column's right |
| separator | 1 px `separator.default`, 8.67 under the scope row |
| section tree | 200 wide at the column's left; first row 30 under the separator; rows 34 with a 32 px `listItem.background.selected` wash (`#363739` in the shot); labels 35.33 in, a chevron at 15.33 for sections with groups; children 16.67 further in. Sections: General, Editor (Font, Appearance, Code, Tabs, Caret, New File), Tools (Gradle, Files, Run and Debug, Git, Terminal, Docker), Application (Appearance, Status Bar, Window), then AI. A click on a section's chevron hides or shows its children in the list (the chevron points right while hidden) and neither selects the section nor scrolls the page; a click on the label of a section whose children are hidden selects it and scrolls, the children staying hidden (Linux probe 2026-12-05, 1.48). WEEP the same; a hidden section's count beside its name while a search is typed is an estimate (Fleet not seen in that state) |
| content column | 26 right of the tree, 494.67 wide (690.67–1185.33); the section title 20 px semibold (glyph box 14.67 against WEEP's 17.33 at 24) on a 32 line, 24 under the separator; 12 to the card; a 6 px scrollbar at 1179.33–1185.33 once scrolled |
| card | `background.secondary` (`#252629`, `#242528` at the shot's gradient edge), radius 8 (estimate), 9.33 px top padding (first control 17.33 under the card's top; the bottom padding is taken as the same, estimate), 494.67 wide; the next section's title 20.67 under the card |
| row | 40 pitch; the label 26.67 in (`#E0E1E4`); the control 24 high ending at 1145.33 (40 before the card's right edge) and starting 108 after the label column or 10 after a longer label ("Show whitespace" ends 826.67, its dropdown starts 836.67); dropdowns are `dropdown.background`/`dropdown.border` (`#38393B` fill in the shot) ending in a chevron, text and number fields `inputField.*` (transparent, 1 px border); the keymap row has a pencil (`edit-keymap-file`) 10 from the card's right edge |
| group title | 15 px semibold (F stem 10.67 against WEEP's 11.33 at 16) on a 32 line, 8.67 under the card's padding or a 16 px spacer after the previous group's last row, 1.33 above its first row (page 3: card top to first control centre 71.33, row centre to title centre 60.67, title centre to next row centre 37.33) |
| checkbox | 16 × 16, `checkbox.on.background` (`#0870E4`) with a white tick or `checkbox.off.*`; the label 8 after; rows 40 pitch plus 17 per description line (page 2: 40, 57.33, 74 for none, one, two lines) |
| modified value | `settings.modified.indicator` (`#CDA261` seen as a 6.67 px mark at the row's left when a value differs from Fleet's default) |
| search | typing filters every page: the tree shows a count badge per section, the Global button shows the total, matches are highlighted with `search.match.*` |

The defaults read off the pages, now in `settings_schema.rs` (one row per
page item, with the key `documentation.yaml` gives it) and corrected in
`weep-settings`: `autoSave` is "On focus change" (true), `trimTrailingSpacesOnSave`
true, `createScratchOnNewFile` true, `editor.caretSmoothAnimation` true,
`editor.honorCamelHumps` false, `files.toggleFolderMode` "Double click",
`editor.lineSpacing` 1.7, `editor.tabLimit` 10, `editor.hoverTooltipDelayMs`
500, `git.fetchInterval` 15, the terminal font JetBrains Mono 13 at 1.7
with the caret "Same as in the editor", `terminal.profile.default` `pwsh`.
Rows whose key the documentation does not name (the AI page, inlay hints,
the scrollbar toggles, shell integration, the collaboration username) are
not in the schema.

The first WEEP shot against Fleet's (`compare.py` on the `settings` pair):
the card's controls land within 0.7 px; WEEP's column was 8 px high (its
pane body starts under a shorter tab strip, so the field's offset is 40 in
WEEP for Fleet's 32), its card padding 16 for Fleet's 9.33, its titles 24
and 16 for Fleet's 20 and 15, and Page Down did not scroll. After the fixes
the field bottom, scope row, separator, tree selection, card edges and the
Editor card's controls pair within 0.7 px; the General card's controls sit
1.3–2 px low (the 9.33 px card padding rounds up at 1.5 device px per px).

WEEP's Settings tool (`settings_view.rs`) is the same tab: the column, field,
scope row, tree and cards at these values, dropdowns as a popup list,
checkboxes and number/text fields writing the key to WEEP's `settings.json`
at once through `settings::set_value` (a field on Enter, and when the focus leaves it with
another text: estimate, when Fleet's fields apply was not measured), "Edit in settings.json" links for the
list-valued keys, and the search with per-section counts and highlights.
Not built: the Plugins page, the modified-value mark (WEEP has no record of
which value the user set), the AI page, the workspace scope (WEEP writes the
global file only). (The workspace scope is built in M10: "M10 forms: start-forms".)

### The dialogs scene

- **Notifications** is a popup under the bell, not a panel tool: 318.67
  wide, right edge 6.67 from the window's, top 0.67 under the toolbar
  (y 36.67–173.33 for the empty state), `popup.background` with the
  popup's border and shadow; a 32 px header ("Notifications" 10.67 in,
  two 24 px icon buttons at the right: settings and clear), a 1 px
  separator, then the rows or a 105.33 px "You don't have any unread
  notifications". WEEP's `notifications/toggle` now opens this popup;
  the panel's Notifications tool is gone from the right island.
- **Rename** is inline in the tree: the row turns into a text field with
  the name selected up to the extension, the focus ring (`inputField.focusBorder`)
  around icon and field; no dialog. WEEP now does the same
  (`FileTree::start_rename`; the prompt stays for a file the tree cannot show).
- **The confirm dialog** (Delete) was not captured: the Delete row in the
  tree's context menu did not open it under the driver. The scene now
  walks the menu with the keyboard; it needs another run. (Settled by the
  M10 pass: a folder's Delete asks, a file's does not.)
- **"File has been changed on disk"** appeared when the fixture was
  restored under Fleet with `main.rs` edited: not a `banner.*` band but a
  pill in the popup colours (`#252629`, border, shadow) centred over the
  editor, 374.67 × 34.67 with its top 4.67 under the tab strip; the text 12
  in, 12 to the 24 px `button.primary` buttons Overwrite (77.33 wide) and
  Reload (59.33), 12.67 apart, 11.33 of padding after. WEEP polls its open
  files once a second: a clean document follows the disk, an edited one
  shows this pill (`Workspace::render_banner`). Driven by hand (edit, append
  to the file on disk, wait a poll): WEEP's pill lands at 638–1011.3 × 81.3–114.7
  against Fleet's 638–1012 × 80.7–115.3, the buttons at 86–110 as Fleet's,
  12.67 apart (the 1 px transparent border of WEEP's shared button had made
  each 2.67 wider; the pill drops it).
- **`autoSave`** reads "On focus change" on Fleet's General page, so its
  values are not only true and false; WEEP keeps `autoSave: true` as a save
  `autoSave.delay` ms after the last edit until the other values are read
  (the probe writes `autoSave: false` into its config folder when a test
  needs a dirty document to stay dirty).
- **The tree menu** for a file: New File..., New Folder..., sep, Open in
  Split, Open In ›, sep, Rename... F2, Delete... Shift+Delete, sep, Cut,
  Copy, Copy Path, Copy Relative Path, Paste, sep, Git ›. No "Find in
  Files..." (that is the folder menu's) and no hidden-files toggle. WEEP's
  menu now matches, with Cut, Copy, Paste and Git greyed until M4 and
  "Open in Split" as WEEP's own `open-in-split` (Fleet gives the row no id).

### M2 follow-ups seen in this pass

- Fleet's find bar pushes the text down 52 px only once a query is typed;
  an empty field and the replace form do not move it. WEEP now does the
  same (`FIND_BAR_PUSH`, the pane pads the editor while the query is set).
- Fold hover: Fleet draws a plain chevron (no wash box) and fills the
  breakpoint hint as a red circle (`#50252D` over the island, Fleet's red
  at about 28 %; no theme key names it). WEEP now draws the circle and no
  wash.
- The editor island's right margin is 6, the other three 8; WEEP now uses
  `ISLAND_MARGIN_RIGHT` for the column (the status bar still spans the
  full 8).
- Wrap: `WRAP_INDENT` 0 confirmed; the ruler at column 80 is at x 1061.3
  in Fleet and 1062.7 in WEEP.

## Eighth pass: M4 begun from the shots on hand (2026-11-02)

The fixture is a git repository with one file in each state (`README.md`
modified, `src/added.rs` staged new, `src/old.rs` renamed to
`src/renamed.rs`, `notes.txt` untracked), so every Fleet shot of the Files
tree already shows how Fleet colours git status. Read off
`settings-fleet-settings.png` and `tabs-fleet-tabs.png`:

| element | measured |
|---|---|
| added, untracked | the name in `editor.gitDiff.text.added` (`#69B090`) |
| modified, renamed | the name in `editor.gitDiff.text.modified` (`#71A3EF`) |
| unchanged | `#E0E1E4`, selected or not; folders are never coloured (`src` holds the added file and stays white) |
| badge | at the row's right end, centred 14.3 from the row's edge: a `+` (8.67 × 8) for added, a `?` (6 × 9.33) for untracked, both `icon.background.green` (`#169068`); a 6.67 px dot in `icon.background.blue` (`#2A7DEB`) for modified and renamed |
| tabs | titles stay `tab.text.*` whatever the status (`notes.txt`, `README.md` open beside `main.rs`) |
| branch | the toolbar's branch tag is the M1 title, unchanged |

WEEP's `weep-git` crate shells out to `git` as Fleet does (`rev-parse
--show-toplevel`, `rev-parse --abbrev-ref HEAD`, `status --porcelain=v1
-z --untracked-files=all`), the tree colours names and draws the badges
from these keys (deleted and conflict rows use the matching
`editor.gitDiff.text.*` and `icon.background.red/yellow`, an estimate until
batch 10 shows them; the badge glyph is a 13 px semibold `+`/`?`, also an
estimate), and the status is read again on open, after a save or a file
operation and every fifth disk poll. Still batch 10's: the gutter's line
status (`editor.showLineStatus`), the Git tool, diffs and blame.

## Ninth pass: the M3 leftovers and batch 10, Fleet running (2026-11-02, evening)

The `leftovers`, `git`, `git2`, `git3` and `git4` scenes were played into
the running Fleet with `winprobe.py attach`, and a few states were reached
with the driver's step commands when a scene's route failed (two-chord
shortcuts never arrive as a chord through the driver, Ctrl+F4 with the
focus in a panel tool closes that tool, Goto Tools' Enter takes the
highlighted *active* tool). Device px ÷ 1.5 as before. The fixture had to
be restored twice: a keyboard walk of the tree menu reached Delete, which
Fleet carried out at once.

### The M3 leftovers

| element | measured |
|---|---|
| `autoSave` | the General page's dropdown holds Off, On focus change, After delay; choosing each writes `"autoSave": "Off"`, `"OnFocus"`, `"AfterDelay"` to Fleet's `settings.json` (read off the file after each pick). Default `OnFocus`. |
| modified value | a 2 px bar at the card's left edge (690.67–692.67), 24 tall and centred on the row, `#BD8128` (not `settings.modified.indicator`'s `#CDA261`; no key matches, so WEEP uses that key as the nearest, an estimate) |
| dropdown list | opens under the control: left 2.33 outside the control, 4.67 wider, top 3.33 under the control's bottom; `popup.background`, 4.67 padding, rows 26.67 apart with a 24 px wash inset 4 for the chosen row in `listItem.background.focused` (`#194474` over the popup) |
| shortcut overlay | with `showShortcuts` on, a pill 146.67 × 56 centred on the window (567.33–714 at 1280), its bottom 64 above the window's edge, radius about 8; `#B8B9B9` with the chord in `#090909` at about 18 px (cap height 13.3). Neither `shortcut.background` (`#FFFFFF21`) nor `shortcut.text` gives these; `toast.background` over the island and `toast.text` do (M10 pass, settled) |
| History tool | a "Search commits" field 13.33–361.33 × 76–100 (24 tall), a filter row at y 118 of three chips with chevrons ("main", the folder or file, "all users"; 22–66.67, 80.67–272, 285.33–352.67), then commit rows: a 6.67 px grey dot at x 25.33 (`#69696B`, taken as `text.tertiary`, estimate), the summary at x 44 in `#E0E1E4` on the row's first line (centre 150), the author and date on a secondary second line (centre 169); `git/file-history` opens a second History tab filtered to the file (the folder chip reads the file's name, the tab gets a close box) |
| Delete | "Delete..." on a file removes it at once; no dialog appeared in three runs, so WEEP drops its confirmation and sends the file to the system trash (the folder case: Fleet asks, "Delete Folder", M10 pass) |
| folder menu | New File..., New Folder..., sep, Find in Files... Ctrl+Shift+F, Open In ›, sep, Rename... F2, Delete... Shift+Delete, sep, Cut, Copy, Copy Path, Copy Relative Path, Paste, sep, Git › (no Open in Split) |
| Text Search, idle | with nothing typed the popup is its fields only: it ends 16.67 under the folder row (64.67–188 at 1280 × 800); WEEP had kept the empty list and preview, and its folder and mask fields had collapsed (gpui's `flex_none` keeps the zero flex basis `flex_1` sets, so `.w()` was ignored until a basis was given) |

WEEP after this pass: `autoSave` is the three-valued `AutoSave` (`OnFocus` saves
every dirty document when the window loses the focus, `AfterDelay` after
`autoSave.delay`), the Settings tool shows the mark beside a value WEEP's file
sets and hangs the dropdown list under its control (rows within 0.7 px of
Fleet's), the `showShortcuts` pill lands at 565.33–714.67 × 680–736 against
Fleet's 567.33–714 × 680–736, Delete sends files to the system trash with no
dialog, and the idle Text Search popup collapses to its fields. The probe
scenes' WEEP steps no longer reach Delete: with no dialog the fixture lost a
file per run (restored from the Recycle Bin).

Batch 10 in WEEP, first part: the gutter's line-status bars from `weep-git`'s
hunks (the open hunk washed, ↓ ↑ Revert × working, Diff waiting for the
Changed Files tab), and the branch tag's tooltip and menu (the local
branches from `git branch`, the current one with its counts, a row checks
out). Against Fleet: WEEP's bar is 376–379.33 to Fleet's 375.33–380 (the
island clips the 1.33 Fleet draws outside it), the popup pill 382.67–580 ×
4 above the hunk to Fleet's 382–580 × 4, the hunk wash `#172E28`, the
branch menu 773.33–932.67 × 34.67–105.33 to Fleet's 772.67–952.67 ×
36.67–103.33 (Fleet's rows carry a + and a dot icon; WEEP's are text).

Second part: the Git tool (`git_tool.rs`: the commit field, Commit, the
"Changed files" header with its tri-state checkbox, 26 px rows with the
status glyph, icon, name, a rename's old name struck through and the index
checkbox; the island halved; "Unsynced commits", the Push button, the
branch chip and the commit rows) and the History tool (the "Search commits"
field filtering the summaries, the three filter chips, the commit rows;
`git/file-history` scopes it to the active file). Against Fleet: the
Commit button 108–132 to Fleet's 108.67–132, the header 144–168 to
144–168, the row checkbox 175.33–190 to 175.33–189.33, the split 422 to
423.33, the Push button 30–298.67 × 469.33–494 to 30–300 × 470–494.67, the
History field 75.33–99.33 to 76–100 and its rows within 2 px; the branch
chip is 58.67 wide to Fleet's 41.33 (its chevron, estimate). Not built:
the filter button's menu, Push itself, the AI icon in the commit field,
the filter chips' menus, the Changed Files tab, blame.

### Batch 10: git

Read off `README.md` (modified against HEAD: lines 23–24 added), the Git
tool, the branch tag, blame and the Changed Files tab.

| element | measured |
|---|---|
| line status | an added hunk is a bar in `editor.gitDiff.background.added` (`#14835E`) on the island's left edge, 375.33–380 (4.67 wide, 1.33 outside the island) spanning the hunk's rows (670–714 for lines 23–24); 6.67 wide (to 382) while its popup is open. Fleet drew it only once the status was known (the first shot, 2 s after opening, had none). |
| line-status popup | a click on the bar: the hunk's rows wash in `#172E29` (the added colour at 20 %, `#14835E33`, across the text area to the scrollbar) and a toolbar pill sits above the hunk with its top 39.33 above the hunk's top and its left 6 inside the island: 198 × 35.33, `popup.background`, holding ↓, ↑, a separator, Revert, Diff, a separator, ×, 13 px text; Diff shows a "Show Diff" tooltip and opens the Changed Files tab |
| blame | `git/toggle-blame` adds a column at the island's left: the date and author (`Dec 31, 2025  Probe`, 13 px, secondary) 8.67 in, then a 3.33 px bar at 145.33–148.67 over the chunk's rows, then the gutter and text moved right by the column; the committed chunk's bar is `#9F680C` (`editor.gitDiff.background.conflict`; the age palette is unknown with one commit), the uncommitted lines' bar `#14835E` with no text |
| branch tag | hover: a tooltip "Current Branch: main"; click: a menu 180 wide under the tag (772.67–952.67 × 36.67–103.33) with 28 px rows: "+ Create New Branch..." and "● main ↑0 ↓0" (a 4.67 px `icon.background.blue` dot, the counts from the upstream) |
| Git tool | a commit field 13.33–361.33 × 76–100 with an AI icon at its right; a 24 px secondary "Commit" button at 13.33–76.67 × 108.67–132 and a filter icon button after it; a 24 px header row at 144–168 in `#363739` reading "Changed files" with the count in secondary text and an indeterminate checkbox at 340.67–354 (14 wide, `#0870E4` with a white bar); 26 px rows from 170: a status glyph at x 24–30 (`?` green, `●` blue, `+` green, `−` red `#E1465E` for a deleted file), the file icon at 41.33, the name at 60 in the tree's status colour (a renamed file shows its old name struck through in grey after it), a 14 px checkbox at 340–354.67 (staged files checked); below, "Unsynced commits ↑1" at y 446.67, a 24.67 px secondary button "Push 1 commit to a new remote branch" at 20–280 × 470–494.67 with the first words as a link, a branch chip "main ⌄" bordered in `gitBranchTag.local.border` at 40–81 × 518.67–536, and the commit rows as in the History tool |
| Changed Files tab | the tab "Changed Files"; a header row at y 88–116 with an indeterminate checkbox at 315.33–328.67 and "2/4 files"; one card per changed file 6 inside the island: a 40 px header (128–168) in `listItem.background.focused` (`#123C6B`) for the open one, holding a checkbox at 316.67–327.33, the icon at 338, the name in the status colour at 364, a pencil icon at 1175 and a 24 px "Revert" secondary button at 1200–1260; a 6 px `background.secondary` strip, then the side-by-side diff: the old text at 313.33 with its numbers right-aligned to 764, a 2 px separator at 786–788, the new text's numbers at 816.67 and text at 830; 22 px rows; unchanged runs collapsed to a wavy separator; added rows washed `#172E29` on the new side and an empty washed row with a » expander on the old side; collapsed files are 42 px rows (387, 429) with a checked checkbox at 320, the icon at 340, the name and its folder in secondary text, the pencil and Revert at the same x |
| diff menu | a right click in the diff gives a one-row menu, "Copy Ctrl+C" |
| Markdown | Fleet opens `.md` files with a rendered preview in a split to the right (the editor 565–1240 device, the preview after); not an M4 matter, noted for the editor |

## Tenth pass: the rest of M4, built from the ninth pass (2026-11-02, night)

Built without Fleet, from the batch 10 rows above, and shot on WEEP alone
(`m4-weep-*.png` in the probe's out folder; the driver cannot deliver the
two-chord git shortcuts to WEEP either, so `git/toggle-blame` went through
Goto Actions, while `Ctrl+Shift+G, Ctrl+Shift+A` is bound in the keymap).

| element | WEEP | Fleet |
|---|---|---|
| blame column | text 8.67 in, bar 145.33–148.67, numbers right-aligned to 174.67, text at 201.33 (the gutter moved right by 139.33); the committed chunk's bar `editor.gitDiff.background.blame`, the uncommitted lines' `…added`; dates in the machine's zone (`Dec 31, 2025  Probe`) | 8.67, 145.33–148.67, 174.67, 201.33 |
| commit rows | `Probe, 18:00 Dec 31, 2025` (`git log --date=format-local`; the fixture's commit is `2026-01-01T00:00:00Z`) | the same |
| Changed Files tab | the header row 16 under the tab row (centre 105.33 at WEEP's tab row against Fleet's 102), the first card 12 lower; cards 6 inside the island, a 40 px open header in `listItem.background.focused` with the checkbox 10.67 in, a 6 px `background.secondary` strip, 22 px rows; collapsed files 42 px rows with the checkbox 14 in and a 1 px `separator.default` under each (estimate) | 88–116, 128–168, 42 px rows |
| diff columns | old text 6 in, its numbers ending 24 before the 2 px separator, the new numbers ending 34.67 after it, the new text 42.67 after it; the separator at the card's middle | 7.33, 22, 35.33, 42 |
| diff pairing | git's own hunks (`git diff -U0 -M HEAD`) pair the rows, WEEP's Myers diff only for `diff/two-files` and `diff/with-clipboard`; the trailing empty line after a final newline is paired as context. Against HEAD the fixture's README gains a blank line and "Modified after the commit." (git's `+22,2`); Fleet aligns the blank with the old text's trailing line and shows one added line plus the trailing row washed, WEEP shows both as added | one added row |
| washes | `diff.added` (`#14835E33`), `diff.deleted`, `diff.modified` from the theme's text attributes; an added row's old side is washed too with `»` at its number column; a changed row's new side carries the file's staging checkbox (it stages the whole file: hunks are not staged on their own, estimate; since "Single hunks staged" (2026-12-01) each change's first row stages that change) | `#172E29`, `»`, the hunk checkbox |
| fold | a 1 px zigzag in `separator.default` across the row's middle (Fleet's dashed wave; amplitude and period estimates; settled by the M10 git pass: a sine, period 20, amplitude 2.5, one device px) | a wavy separator |
| diff menu | "Copy Ctrl+C" with the row's text | the same |
| line-status popup | Diff opens the Changed Files tab on the file with its card open, as does a double click on a Git tool row, `git/interline-toolbar/show-diff` and `new-diff-tab-tool`; one tab per workspace, custom diffs in tabs of their own | |
| Push | `git/push` through the tool's button or the chord; with `git.push.confirm` a dialog "Push 1 commit to a new remote branch?" (Push, Cancel; the label reads "to origin/main" with an upstream, estimate); the report as a notification and in the tool | the button |
| Revert | `git/revert` and the cards' Revert: with `git.revert.confirm` a dialog "Revert changes in README.md?" over "Uncommitted changes will be lost." (Revert, Cancel; wording estimate); a tracked file takes HEAD's text, a rename is undone, a new file leaves the index and goes to the trash | |
| Git tool menus | the filter button: "All changes / Staged only / Unstaged only" (estimate; Fleet's menu was not opened); the branch chip: the branch tag's menu; the History tool's chips: the local branches, the repository or the active file, "all users" and each author (estimates) | |
| menus | the Git submenu of the main menu and the tree menu: Commit..., Push, Pull, Show Diff, Revert..., Toggle Blame, Show History, Changed Files (rows estimate) | |

## Eleventh pass: M5, batch 9, the terminal (2026-11-02, night)

The `terminal` scene (Ctrl+` on the fixture, `echo`, a 120-line listing,
three wheel notches, a drag, Ctrl+Shift+` for a second tab, Alt+2) and the
`terminal2` scene (one notch each way, the tab hovered, a click in the
empty editor area, the right-click menu, Ctrl+` twice) ran on Fleet and on
WEEP; `terminal-fleet-*.png` and `terminal2-fleet-*.png` in the probe's out
folder. Logical px at 1.5 device px per px; the shell is pwsh 7.6.9.

| element | measured | WEEP after the pass |
|---|---|---|
| bottom island | top 472 (the editor island ends at 464), the tab row box 478-506 (28), the text 376 in (8 past the island's edge at 368), the first row's "P" ink top at 518.67 and rows 22 apart (JetBrains Mono 13 x 1.7); the grid top is 512.33, 1.33 under the tab row's 5 px bottom padding | the same within 0.7 (`TERMINAL_PAD_TOP` 1.33, was 4) |
| the tab, focused | "Terminal" (every terminal alike) semibold in `tab.text.selected`; the tool icon's ink 389.33-402 (a 16 px icon 6 in from the inner edge), the label from 408, the close cross's ink 468-476 in a 16 px box flush with the right border; a 1.33 px `tab.border.selectedFocused` (`#0E4F98`) at 381.33 and 480 around `tab.background.selectedFocused` (`#142F4D`); 100 wide | the same within 0.7 |
| the tab, selected while the editor has the focus | `tab.background.selected` (`#28292B`) inset 1.33 on every side (575-719 and 719-756 device), no border | the same (the border is laid out in the island's colour) |
| the tab, unselected | the label in `tab.text`, the icon grey (`#969799` over the island), the cross dimmer (`#4E4E50`); the next tab's border 4.67 after the first's, the `+` glyph 14.67 after a tab, both 2.67 more than after a text tab | `PANEL_TAB_CLOSE_MARGIN` 2.67 after a terminal tab; the second tab's border 1.33 short |
| tab tooltip | "Terminal" bold then "pwsh C:\Users\...\probe-fixture-wit..." in secondary text on one line, truncated | two lines, untruncated (estimate) |
| selection | `#225090` (`editor.selection.background` focused), only over the row's text: a drag from the space before "52" to 280 px past it selected "52" | the same; cells past the row's text stay unwashed |
| scroll-to-bottom | no button while scrolled back and idle, nor with the pointer at the island's corner | shown only while output arrives behind a scrolled-back view (estimate) |
| wheel | Fleet scrolls by pixels (a part row at the bottom); three notches moved 61 rows, one notch 88 rows up and the next 1 row down; not pinned down | 3 rows a notch |
| caret | not caught in any shot (the editor's caret blinks; the terminal's presumably too) | the editor's caret colour as a 2 px bar, Block or Underline per `terminal.caretShape`, no blink |
| right-click menu | Ask AI (Ctrl+.), Fix Command (Ctrl+Shift+., greyed), New Terminal (Ctrl+Shift+`), New Terminal With Profile..., Find (Ctrl+F), Copy (Ctrl+Shift+C, greyed without a selection), Paste (Ctrl+Shift+V), Select All (Ctrl+Shift+A), Clear (greyed in the shot), Page Up (Shift+Page Up), Page Down (Shift+Page Down), Line Up (Alt+Up), Line Down (Alt+Down) | the same without the AI rows (Find, the search bar, added later: see below) |
| toggle | Ctrl+` on a focused terminal hides the bottom panel; Ctrl+` again shows it with the terminal focused (its tab blue) | the same |
| output | paths in the output are painted blue (`#2A60D5`-ish) as links | plain text |
| empty editor | Fleet's empty state is three cards (Ctrl+K Go To..., Ctrl+Shift+K Actions..., Ctrl+N New File...) over "No recent files" and "Search files with 'Goto' or create a new file", recentred when the bottom panel hides; a click there leaves the focus in the terminal | WEEP's two lines (M3 leftover); settled: the tiles and the recent files are built ("M10 forms: start-forms") |

Two things about the keys came out of the pass. gpui on Windows and Linux
reports a shifted symbol key as the shifted character without Shift, so
Fleet's `ctrl-shift-graveaccent` must bind as `ctrl-~` (`weep-keymap`
folds it; `graveaccent` itself was unknown to the crate and to the driver
before). And the bundled `assets/keymap/default.json` is a 182-row subset of
Fleet's 280-row file; the five terminal rows were added verbatim.

Later (2026-12-01), the terminal's search bar, the menu's Find row, was
built without a Fleet shot of it (shot in the M10 editor pass, Linux: see there) (Fleet is not on the machine that built
it; WEEP's bar was looked at on a screen afterwards, below). What is Fleet's: the row's
action is `find` with its chord (Ctrl+F on Windows and Linux, as the menu
showed; Cmd+F on a Mac, where Ctrl+F stays the shell's), as Fleet's keymap
has no terminal row of its own for it. Everything else is an estimate, the
least invented form being the editor's measured find bar (fifteenth to
seventeenth passes): the same field, counter, ↑ ↓, the three toggles and the
close box at the same metrics, `inputField.*` and `toggleButton.*` keys, in
the terminal island's top-right corner where the editor's sits, laid over
the grid (the grid is not pushed down); no chevron and no replace row; Enter
and Shift+Enter (and the arrows) step, Escape closes and gives the shell the
keys back; every match washed in `editor.search.results` and the current
one in the selection's colour, as the editor shows a find; the current match
on opening is the newest one on or above the view's last row; a step that
leaves the view scrolls it just far enough; the field seeded with a
one-line selection under `editor.useSelectionForSearch`; Find placed first
in the menu's second group.

Looked at on WEEP's own screen (2026-12-01, Linux, `/bin/sh` in the
terminal, driven by `WEEP_KEYS`; no Fleet to compare): Ctrl+F on the focused
terminal opened the bar over the grid's top-right corner; "line 1" over
`seq 1 200` output found 111 in screen and scrollback ("111/111", the
current one the newest in view); Enter stepped round the end to the oldest
and scrolled back to it; Tab reached the toggles and a click turned regex
on (whole words and match case were not looked at); `match(` with
regex on showed "error: unclosed group" in the counter's place; a line a
background job printed meanwhile was found at once ("10/11"); Escape closed
the bar and the shell took the keys again; the menu's Find row reads "Find
Ctrl+F"; Ctrl+F in an editor still opened the editor's bar with its
chevron. In the tui skin the bar is the command line under the grid
(`/ line 2 … [Aa] [W] [.*] 9/11 ↑ ↓ ×`) under the frame's rule.

Two things were wrong and are fixed. A current match under the bar was
counted as in view and stayed hidden (right-aligned output, the bar over
the top two rows): a step now scrolls the view back until the match is
clear of the bar, as far as the scrollback goes (`Terminal::set_search_cover`,
`weep_terminal::lines_to_uncover`). And the menu's chord hints spelled the
keymap's key names ("Ctrl+Shift+Graveaccent"); they now write the key, as
Fleet's menu here does ("Ctrl+Shift+`", "Ctrl+.").

## Twelfth pass: M6, batch 11, run and problems (2026-11-02, night)

The `run` scene ran on Fleet and on WEEP (`run-fleet-*.png`,
`run-weep-*.png` in the probe's out folder): `.fleet/run.json` opened through
Goto (the fixture now holds two `command` rows, one of which exits 3, and a
`cargo` row), the gutter hovered and clicked, Ctrl+R, Ctrl+Shift+R on a
row, Ctrl+Alt+R, the popup's second row run, then `misc/broken.json` and
`misc/broken.rs` (a syntax error each, new in the fixture) for the status
badge, its hover and click, Ctrl+E, a hover over the error, and
`src/main.rs` for the clean badge. Logical px at 1.5 device px per px; the
editor and bottom islands' left edge is 376 in this layout.

| element | measured | WEEP after the pass |
|---|---|---|
| run icons in run.json | a green triangle (`icon.background.green`) on each configuration's `"type"` line in place of the line number, ink 399.33-409.33 x 147.33-158 on the 142-164 row; the fold chevrons still appear on hover | the same within 0.7 (`RUN_ICON_X` 20.33, WEEP's own `run-gutter.svg`) |
| Run & Debug popup (Ctrl+R) | the Goto popup's frame (680 wide, top 64.67): "Run & Debug" semibold with its ink at 78.67-92, the field's border box 108-136 with the focus ring outside, a "Recent" header (ink 152.67-164.67) over the recent rows in italics once something ran, a separator, the workspace's name as a header, 26 px rows (the wash 170-194, 306.67-975.33) with a type icon at 313.33 and the name, the selected row carrying a `button.secondary` "Run" (895.33-942.67 x 172-192) and a "..." (950.67-976.67), 6 to a separator, 8 to "Edit Run Configurations..." with a pencil, 9 under it (bottom 298.67); the first row selected is a Recent one when there is any | the same within 1.33 except the "..." dots (4.67 right: a 16 px icon where Fleet's dots are 10 apart) and the Run button 2 left on the first pass, 0.67 after `RUN_POPUP_ROWS_PAD_RIGHT` 4 |
| run tab | one tab per started configuration in the bottom panel: the type icon, the name, a close cross, the `+` after it, blue (focused) as the run starts; a failed run's icon gets a red badge | the same within 0.7 (the badge an 8 px dot at the icon's corner, estimate) |
| run tool body | the command line (`cmd /c exit 3`) in `text.secondary` mono at 384 with its ink at 528-540.67, the output in `text.primary` with its ink 561.33 down, a 28 px rerun button (popup colours, 1.33 `popup.border`) at 1230-1258 x 520-548; no exit line is printed | the same within 0.7 (`RUN_TOOL_*`) |
| run/rerun (Ctrl+Alt+R) | the shown tab's command again in the same tab | the same |
| the popup's Enter on another row | a second tab beside the first | the same |
| status badge, clean | a 20 x 20 box 6 under the editor area's top and 22 in from the island's right (1232.67-1252.67 x 82-102), `problemsWidget.tag.success.background` with a check in `.foreground` (its strokes from 4.5,8.7 through 8.7,13.7 to 15.5,5 in the box, about 2 wide); a 6 px margin in the island's colour around the badge (1226.67-1258.67, and 1142-1258.67 around the widget's header) cuts the current line's wash; hover: "No problems found" | the same within 0.7 (WEEP's own `check.svg` drawn from the pixel map); since 2026-12-08 the box is not 6 under the top but in the middle of the first line (`editor::file_status_top`, 1 under the top at a 22 px line), WEEP's own on the user's word: the line's wash then shows the margin evenly above and below the box. The problems widget's header and card move up with it; the Markdown layout button stays |
| status badge, errors | the same box in `problemsWidget.tag.error.background.default` with the count in `.text.default`; hover: "Open Problems Ctrl+E" | the same within 0.7 |
| problems widget (click, Ctrl+E) | the badge becomes a "2 errors" tag (53.33 wide for 48 of text) 8 before two 20 px buttons (sliders, close with "Close Problems Escape"); a popup-coloured card 358.67 wide with its right edge 11.33 in from the island's and its border at 108, 1.33 of padding inside: 36 px rows with a red error icon 8 in, the message 36 in and `:line` 9.33 from the right; the row at the caret expanded to 71.33 in `card.expanded.error` colours, its border on the card's edge, with "No fixes available" under the message; "Next Problem Ctrl+E   Previous Problem Ctrl+Shift+E" in small text right-aligned 18.67 in from the card, 8.67 under it | the same within 1.33 (the card's edges exact); the hint text's size is an estimate (10.33 from the width ratio) and WEEP's "2 errors" tag is 4.67 wider than Fleet's; WEEP's messages are tree-sitter's ("Syntax error", "Missing ']'") where Fleet says "Bad token", and tree-sitter flags the first stray comma where Fleet flags the second |
| Ctrl+E | the caret moves to the next problem (2:10) and the widget opens on it | the same (2:9, the parser's choice) |
| error markup | a 2 px underline (`problem.error`'s colour) under the token, ending 0.67 above the row's bottom, one cell wide for a missing token; a 2 px mark on the scrollbar in `problem.error`'s `scrollbarMarkColor` | the same within 0.7 |
| hover over an error | nothing new in the shot (the widget was open); `editor.showTooltipOnHover` stays an estimate (M10 pass: a popup-coloured card under the token's line, icon and message) | a tooltip-coloured pill with the message after `editor.hoverTooltipDelayMs` → Fleet's card, settled ("M10 forms: problems-forms") |
| run.json gutter hover | the fold chevrons on every foldable row, as batch 5 showed; no breakpoint hint while the pointer is in the text | the same (the hint now needs the pointer in the gutter) |
| gutter-click | the click landed on the fold chevron, so a click on the icon itself is unprobed (M10 pass: a menu, Run 'name' and the Shift/Alt hint) | a click on the icon opens the run icon's menu (M8), the hint whole since the M10 pass |

What the Fleet side also showed: `command` rows run without Smart Mode
through `cmd /c ...` on Windows; the status bar keeps the editor's caret
while the run tab has the focus; the Recent section lists a run by name in
italics; the `cargo` row gets a gear icon and the `command` rows a
console-like one (WEEP draws `weep/file-rust` and `weep/console`, estimates).

## Thirteenth pass: M7, Smart Mode, built without Fleet (2026-11-03)

No Fleet shot yet: batch 12 needs Smart Mode on in Fleet (the Trust dialog
accepted and the backend downloaded for the fixture, which now carries a
`Cargo.toml`), which the earlier passes avoided on purpose. The `smart`
scene (`tools/fleet-probe/scenes/smart.json`) ran on WEEP alone
(`smart-weep-*.png` in the probe's out folder) against rust-analyzer 1.98.1:
the lightning, the semantic colours, the completion popup and its
documentation pane, the parameter info, the documentation popup, the
declaration jump and `back`, the usages popup, the server's diagnostics in
the badge and the widget. Every value below is an estimate until the Fleet
side is shot; the colours are Fleet's keys.

| element | WEEP |
|---|---|
| lightning | the toolbar's button: plain when off; the icon in `text.bright` on `smartMode.background.enabled` when on; a 1.33 ring of `smartMode.border.loading` while a server starts or reports progress (its title and message in the tooltip's second line); `smartMode.background.error` when a server failed; a click opens a menu (the state, Enable/Disable Smart Mode, Restart Language Servers) |
| semantic colours | the server's tokens over tree-sitter's spans through `weep_lsp::semantic::fleet_attribute` (a mutable binding `identifier.variable.mutable`, a field `identifier.field`, a format argument `string.formatItem`, a declared function `identifier.function.declaration`); asked 250 ms after the last edit, the old spans moved through the edits meanwhile |
| completion popup | at the word's first char, 2 under its row (above when the row is near the bottom): 420 wide, 24 px rows (10 at most), 4 of padding, a 16 px kind icon 8 in with the label 6 after it, the matched chars in `completion.match.text`, the label detail (`(x: u32)`) in `listItem.text.secondary` after the label, the description (the type) right-aligned 8 from the edge; the selected row in `listItem.background.focused`; filtered by the Goto matcher, Enter or Tab accept, Escape closes, Up/Down/PageUp/PageDown move; opens by itself `completion.autoPopupDelay` (100 ms, estimate) after a word or trigger char |
| documentation pane | 360 wide beside the popup (right, else left, else the popup moves left), the item's signature in the editor face then its Markdown as lines; `show-documentation` (Ctrl+Shift+I) toggles it while the popup is open |
| parameter info | above the caret's row: the signatures one per 18 px line in the editor face, the active parameter semibold in `parameterInfo.match.text`, 8 x 6 of padding; opened by `(` and `,` or Ctrl+I, re-asked as the caret moves, gone when the server has none |
| documentation popup | above the symbol's row: the hover's Markdown as lines (code in the editor face, rules as `popup.separator`), 616 wide at most, 320 tall at most; Ctrl+Shift+I at the caret, or the pointer resting on a symbol for `editor.hoverTooltipDelayMs` |
| problems | the server's diagnostics replace the parser's errors once it published for the file: `problem.warning` (`#FACB66`, 2 px), `problem.warning.weak` (`Neutral_80`), `problem.info` (1 px) underlines and marks beside `problem.error`'s; the badge and the widget's tag follow the worst severity (`problemsWidget.tag.warning.*`, `.weakWarning.*`), the expanded card its colours (`problemsWidget.card.expanded.warning|weakWarning.*`); the quick fixes of the expanded problem as 18 px rows in `link.text.default` under its message where "No fixes available" stood |
| usages, several declarations | the Goto frame (680 wide at 64.67) with a title row ("Usages of Record", the count at the right) and 26 px rows: the file icon, the line's text, `src/main.rs:13` right-aligned in `listItem.text.secondary`; the active file's rows first, then by file and line |
| rename | a field over the name, built later with estimates ("Inline rename" below; it was a prompt under the toolbar when this pass ran); the server's edit lands in the open documents (one undo step each) and the files on disk |
| quick fixes | Alt+Enter: a context menu at the caret's top-left with the server's actions (disabled ones greyed); Shift+Alt+Enter applies the preferred one, else the first quick fix (M10: Fleet's popup, "M10 forms: problems-forms") |

What the WEEP run also showed: rust-analyzer loads the fixture in about
ten seconds on this machine (the lightning's ring and tooltip meanwhile);
`cargo check` on save (`checkOnSave`) reports as progress too; four undo
steps restore a typed `index.` plus `len(` and the new line (typing groups
by transaction).

### Fleet's side (the same night, `attach` into the open Fleet)

The scene then ran into the user's open Fleet twice (`smart-fleet-*.png`).
The first run found Smart Mode off: the hover gave the tooltip "Smart Mode"
alone, and the click on the lightning *turned Smart Mode on* and opened a
card reading "Enabling Smart Mode..." over "Analyzes code to provide
completion, error detection, fixes, and refactorings" with a secondary
"Disable" button; Fleet's Rust support turned out to be rust-analyzer too
(its own copy, whose proc-macro server does not match the machine's
toolchain, so the lightning settled in the error state with a notification
"LSP (rust-analyzer): Failed spawning proc-macro server..."). The second
run, with Smart Mode on, caught the completion popup, the parameter info
card with the documentation pane and the Smart Mode card; the Jump-to
prompt swallowed a stray space afterwards, so the declaration, usages and
diagnostics shots are not Fleet's and stay estimates. Logical px at 1.5.

| element | Fleet | WEEP after the pass |
|---|---|---|
| lightning, off | the plain icon; hover: the ghost wash and a tooltip "Smart Mode" | the same |
| lightning, error | the icon alone in `smartMode.background.error` (`#E1465E`, 8 px of stroke at x 980.67–987.33); while its card is open the 28 px button filled with that colour under a bright icon | the same; on and starting take `smartMode.background.enabled` the same way (no healthy shot: estimate) |
| Smart Mode card | the Notifications popup's frame (318.67 wide, right 6.67, top 36.67): the title semibold ("Enabling Smart Mode...", "Smart Mode is partially on"), the text in secondary, a 24 px secondary "Disable" button at 971.33–1030.67 x 77.33–101.33 (16.67 in, 10.67 under the text), a separator, then each error as a red icon and two lines of text. Seen again 2026-12-05 in the user's Fleet (a screenshot, not scanned): the title stays "Enabling Smart Mode..." over "Some of Smart Mode functionality didn't start properly" while a part that failed sits beside a server's complaint; a row's source is bold up to its colon ("Failed to download IntelliJ backend:", "LSP (rust-analyzer):"), a row is cut with an ellipsis on its second line, a part that failed has a "Try again" link at the right of its first line (rust-analyzer's own complaint has none), and the separator keeps the card's padding at both ends | the same, "Smart Mode is on/off" for the other states (estimates); the Enable button when off. Since 2026-12-05 (`card_words`, `CardError`, tested): the title is "Enabling Smart Mode..." with the trouble text while an error stands and a server is still starting, "Smart Mode is partially on" once nothing is; every error is a row, "LSP (<server>):" bold, two lines at most (`CARD_ERROR_LINES`); a server that did not start has "Try again" in `link.text.default`, which starts it once more, a running server's own complaint has none; the separator is inset by the card's padding. Seen with rust-analyzer hidden, both skins, and "Try again" clicked; the "Enabling" title beside an error is tested, not seen. Estimates: the link's place and the inset are read off the screenshot, not measured |
| completion popup | 1.33 under the caret's row, 397.33 wide (483.33–880.67), 4.67 of padding; 24 px rows in the editor face: a 14 px red disc with a letter 13.33 in (an "m" for a method, an "f" for a function; `self::`, `crate::`, types and keywords have none), the label 35.33 in (on the completed word's first char), the signature after it in a dimmer colour; the selected row in `listItem.background.focused` inset 4.67 | the same within 0.7 (`COMPLETION_*`) |
| documentation pane | 6.67 right of the popup, 330 wide, its top on the popup's; "No documentation" for an item without any; shown after Ctrl+Shift+I and kept for the next popups | the same (the pane's text layout an estimate) |
| parameter info | a card whose bottom sits on the caret's row and whose left edge is the call's parenthesis: a 32 px strip in `popup.footer.background` (`#323438`) reading "Documentation Ctrl+Shift+I" in secondary text, then a 32 px row with `fn len(&self) → usize` in the editor face, 14.67 of side padding, 186.67 wide for that text; the completion popup opens under the row at the same time (`(` is a trigger) | the same (`SIGNATURE_*`, `SMART_POPUP_PAD_X`); WEEP's row text is the server's label, Fleet draws `->` as an arrow ligature |
| status bar | "src / main.rs / Record" with the caret in `struct Record`: a symbol follows the path (`editor.showNavBar`, on by default, with or without a server). Read then as the chain of enclosing symbols; it is one name, the innermost symbol's ("The crumbs' rule", 2026-12-07) | that one name, from the file's symbols (`weep_syntax::crumb_at`); until 2026-12-07 a chain of the enclosing blocks' symbols |
| inlay hints | parameter names (`k:`, `v:`, `id:`, `name:`) and types (`: <Range<i32> as IntoIterator>::Item`, `r: &Record`) in italic secondary text inside the line; a green run triangle in the gutter at `fn main` | hints built after the pass, with estimates ("Inlay hints" below); the run triangle built later ("Run icons in Rust sources") |
| Jump to | `goto/line` is a card in the Goto frame titled "Jump to" with a 28 px field and, for a bad value, "doesn't match the (+/-)line:(+/-)column pattern" under a dot | the same card (`crates/weep/src/jump_to.rs`); its estimates are under "Jump to, built without Fleet" |

### Inlay hints (built 2026-12-01, not compared with Fleet)

The M10 pass ("M10 pass: Smart Mode") settled the colour and measured the
gaps; "M10 forms: inlay-forms" built the gaps and settled the font, the
background, the padding and the caret; the other rows stand.

From Fleet: the hints are inside the line, italic, in the secondary text
colour (the row above), and a label of 37 chars is whole. The themes have no
key for them, so the colour is `text.secondary`. The documentation names one
setting, `editor.showInlayHints`, without a description, so the Settings tab
has no row for it. Which hints there are is the server's choice: Fleet's
`rust-analyzer.inlayHints.*` keys go to rust-analyzer with its others.

Everything else is an estimate:

| what | WEEP's estimate |
|---|---|
| `editor.showInlayHints` not set | on (the pass showed hints; that its settings left the key out is not recorded) |
| `editor.showInlayHints` changed | off hides the hints at once and asks the server for none; on asks for the open files' |
| font | the editor's face, size and weight, in italic (settled: Fleet's hint glyphs are 7.8 apart at 13 px, as the code's) |
| background | none (settled) |
| padding | settled (M10 forms: inlay-forms): a space of the editor font on the right where the server asks for it; on the left, `: ` for a hint of the text before it (a chain's type, a closing brace's name) and a space otherwise; and Fleet's pixel gaps past the cells (`INLAY_HINT_GAP_*`) |
| long labels | cut short with `…` past 60 chars (`INLAY_HINT_MAX_CHARS`); with soft wrap on, the hints on either side of a char also take at most a third of the row |
| soft wrap | a type stays on the row of the char before it, a parameter's name on the row of the char after it; a hint never breaks |
| tabs | as wide as without the hints before them |
| order at one offset | types, then parameter names, else the server's order |
| a hint of no kind | goes with the text before it when the server pads its left alone, else with the text after it |
| caret at a hint | settled (M10 forms: inlay-forms): before every hint at its char, a type's gap too (`x\|: i32`, `f(\|k: 1)`); typed text goes there. Block and underline carets too |
| Left and Right | a hint is no stop |
| Up and Down | keep the caret's place as drawn, hints counted; add-caret-above and below too. A place inside a hint is the hint's offset |
| a click on a hint | its offset; on a type that ends a wrapped row, the row's last char, as the row's end is drawn on the next one |
| hover and quick evaluate on a hint | nothing |
| selection | from caret to caret as drawn, the hints between them washed; when it goes on to another row, the hints at that end too. One from a wrap point on is on the next row alone |
| matches, occurrences, brackets, problems | without the hints at their ends, over those inside them; a missing token's underline is after a line's last hint |
| indent guides, code vision | past the hints in the line's indent |
| `editor.renderWhitespace` | no marks for a hint's spaces |
| folded block | the hints of the text it shows, on both sides of the mark |
| sticky lines | with their hints |
| previews (the inline usages) | no hints, as with code vision |
| until the server answers an edit | a hint stays beside its own text: typed word chars go on with the word at the caret, and blanks and line breaks go between a hint and the text across from it. One whose place is unknown is hidden: at other text (`.`, `;`, a paste), at a word an undo or a redo puts back, inside a word or replaced text, or with its own text gone |

## Fourteenth pass: macOS, the first Mac build (2026-11-03)

Fleet 1.48.261 beside WEEP on macOS 26.6 (Apple silicon, a 3840x2160 display
at 2x, so values in points are pixels / 2). No probe driver on the Mac yet:
`screencapture` shots measured with a few lines of Pillow, Fleet's welcome
window and a workspace window, both at their default size. macOS refused
synthetic input (no accessibility grant for the terminal), so nothing here
was clicked or typed by the probe.

| element | Fleet | WEEP after the pass |
|---|---|---|
| menu bar | the application menu "Fleet" then nine menus: File, Edit, View, Goto, Code, Run, Git, Window, Help (screenshot of 1.48.261 in a workspace window; the rows under each were not captured, and an earlier pass that saw the application menu alone was wrong for a workspace window) | the "WEEP" application menu (`main.rs`, `app_menu`: About WEEP, Settings… (⌘,), Services, Hide WEEP (⌘H), Hide Others (⌥⌘H), Show All, Quit WEEP (⌘Q); the system's usual rows, an estimate) then the in-window main menu's nine submenus, set when a workspace window takes the focus (`Workspace::set_native_menus`, `menu::native_items`); the startup page keeps the application menu alone. The bar reads "weep" until WEEP runs from an app bundle (the process name) |
| title bar | none: the toolbar is the title bar, the traffic lights at its left end, the window's content up to the top edge | the same (`appears_transparent` on macOS); the toolbar's empty parts drag the window and a double click does the system's title-bar action (zoom by default) |
| toolbar | 38 tall (welcome window 37); no logo and no main menu button: the panel toggles follow the lights | `TOOLBAR_HEIGHT` 38 on macOS (36 elsewhere), the logo and the menu button left out |
| traffic lights | 12 across, 20 apart, the first circle 12 from the top and left edges (centre 17.75, 17.75) | the system draws them at macOS 26's 14 across and 23 apart; WEEP puts the close button's frame at (11, 11) (`TRAFFIC_LIGHT_X/Y`) so the first centre lands on Fleet's 17.75 |
| first icons | glyphs at x 85, 117, 149 (the toggles), the separator, 195 (the grid), 226 (add collaborator); y 12–25.5 | the same to 0.5: `TRAFFIC_LIGHTS_WIDTH` 78 of left padding (not zoomed, as the lights are not) |
| chords | Fleet's macOS tooltips not captured | the system's spelling, an estimate: ⌃⌥⇧⌘ glyphs in that order with no separators, then the key (`⇧⌘F`, `⌘,`, `⌥↑`, `↩`, `⌫`, `⎋`); Fleet's literal texts measured on Windows ("Ctrl+Enter" in the commit field, "Alt+Up" in the find field, the terminal menu's scroll rows) spelled the same way on a Mac (`keymap::chord_text`) |
| text fields | (macOS conventions) | WEEP's single-line input takes ⌘A/C/X/V, ⌥←/→ by words, ⌘←/→ to the ends and ⌥⌫ on macOS, Ctrl elsewhere |
| theme | `dark.json` and `light.json` carry the 7-digit `editor.interline.match.background.secondary: #FFFE248`, and Fleet loads them | WEEP still skips the entry, but says so only for a user's theme file, not for its bundled copies |

## Fifteenth pass: macOS, the first driven run (2026-11-04)

Fleet 1.48.261 and WEEP on the same Mac as the fourteenth pass, both driven by
`tools/fleet-probe/macprobe.py` (CGEvent input and Accessibility window
placement through `macinput.swift`; a scene's Windows chords sent as Fleet's mac
ones through the keymap). The M2 scenes `find`, `fold` and `wrap` and M7's
`smart` ran on both for the first time; values in points.

| what | Fleet | WEEP before → now |
|---|---|---|
| islands' top edge | 37 in 4 of 7 launches, 38 in the other 3 (the same scene, no input before the shot: Fleet's own wobble) | 38 → 37 (`TOOLBAR_HEIGHT` on macOS) |
| window's right margin | 8: the editor island ends at 1272 like the left margin's 8 | 6 (the Windows value) → 8 on macOS (`ISLAND_MARGIN_RIGHT`) |
| focused find field | dark inside, the 1.33 focus border and the 2 px outline outside it | the outline's colour filled the field: gpui paints a box shadow under the whole box and `inputField.background.default` is clear. The find bar's, the Search tool's and the prompts' focused fields are now filled with the background under them |
| find bar's previous/next | ↑ and ↓ arrows (as the Windows batch 5 note says) | the expui magnifier icons → WEEP's own 16 px arrows (`weep/arrow-up`, `arrow-down`) |
| find bar geometry | the field 28 tall, 15 from the island's right edge | the same once the island edge matched |
| hovered gutter row | the breakpoint hint circle replaces the line number | the circle was drawn over the number → the number left out |
| folded mark | `...`, three periods across the mark's three cells | `…` (one glyph, small and low) → `...` |
| `goto/line` | centres the line even when it is already in view (the `smart` jump to 29:5) | centred only a line out of view → always centred |
| wrap scene | soft wrap, relative numbers and the 80 guide from `fleet_settings`; the guide at the same x as WEEP's | the same |
| Smart Mode extras | a code-vision row ("4 implementations") above `pub struct Record`, inlay hints (`: f64`, parameter names), a run triangle at `fn main` | inlay hints built later, with estimates (thirteenth pass, "Inlay hints"); the run triangle built later too ("Run icons in Rust sources"); the `fold` scene's Fleet steps aim one 22 px row lower for the code-vision row |
| code vision | lines 6 and 7 40.5 apart on a 22 pitch (the row 18.5 tall); the text's ink from x 438.5 (the line's first column, `pub`) 88.5 wide, rows 216.5 to 226 (caps 7.5 tall, baseline 15.5 below the row's top), brightest (94, 94, 96): `editor.interline.text.default` (white at 0x59) on the editor; the current line's wash covers line 7 only | measured after the build (WEEP launched on the fixture's `main.rs`, no input): the same 40.5, rows 216.5 to 226, x 438.5, 88 wide, (94, 94, 96) (`CODE_VISION_*`: 18.5 tall, Inter 10.2, baseline 15.5). Estimates: the 12 px gap between two lenses, the hover colour `editor.interline.text.hovered`, and the click (WEEP lists the locations in the inline usages panel) |
| find usages (Cmd+U on `Record`) | an inline panel opened under the line in the editor, 4 below it and 7.5 above the next line, 301.5 tall across the whole editor (`editor.interline.background`): "Usages 6 in 1 file" (the declaration left out) centred 20.5 from its top, the file and its usages as rows 24 tall on a 26 pitch in the left third, the matched word on `editor.interline.match.background`; a preview box (`editor.interline.preview.background`) 8.5 from the top, 8 from the right, 6 from the bottom, with the file's sticky line, the usage's line washed, the path in a 26-tall footer and a close cross; a row whose match ends past about 40 chars starts 17 chars before it; the editor scrolled to show the panel with two lines under it | a Goto-framed popup listing 7 rows → the same panel (`usages.rs`, `USAGES_*`); its height is whole display rows (14 of 22 here, 5 short of Fleet's 313), and the "open in tool" mark at the header's right is not drawn |

Not settled by this pass: Fleet's completion popup (Fleet's rust-analyzer
reported "Failed spawning proc-macro server" for the fixture and no popup opened
after `index.` within the scene's wait), so the completion and documentation
measurements of the thirteenth pass stand; Fleet drops the gutter's hover state
on a keystroke (no chevrons and no hint after the arrows in `folded-caret`)
where WEEP keeps it until the pointer moves; the replace steps of `find`
(Tab in Fleet's find field does not reach the replace field); where Fleet
reads its user settings on macOS (the driver writes both `~/.fleet` and
`~/Library/Application Support/JetBrains/Fleet` for a run, and `wrap` showed
one of them is read).

## Sixteenth pass: macOS, the M2 scenes again (2026-11-04)

The same Mac and versions as the fifteenth pass, the scenes `find`, `fold` and
`wrap` replayed on both editors after two driver fixes, plus a few clicks into
Fleet's Settings for the values its dropdowns write; values in points.

Driver: Fleet 1.48 bundles a rust-analyzer (2025-01-28) older than the stable
toolchain's proc-macro server (protocol 5 against 6), so every run put a "Failed
spawning proc-macro server" toast over the editor's top right corner, on the
find bar. Fleet takes `rust-analyzer.*` keys from the workspace's
`.fleet/settings.json`, not the user's file, so `macprobe.py` now writes
`"rust-analyzer.procMacro.enable": false` there for each Fleet run and removes
it after (the fixture's derives are built in). Fleet's user settings on macOS
are `~/Library/Application Support/JetBrains/Fleet/settings.json` (its log
names the file; `~/.fleet` is not read), now the only one the driver writes.

| what | Fleet | WEEP before → now |
|---|---|---|
| find field's right end | from the border inward: 7, the 16 px close box with a 9 px cross (ink 11, `expui/general/close`), 8, a separator, 6, the three 20 px toggles 2 apart, 6, a separator, 8, ↓ and ↑ 6 apart, 8, the counter | 8 pad, `closeSmall` (ink 8), 7 right of the first separator: everything left of the cross 2.5 to the left → 7, `close`, 6 (`FIND_BAR_PAD_RIGHT`, `FIND_BAR_SEPARATOR_GAP_RIGHT`); within 1 of Fleet after the run |
| replace row | "Replace" ink 1119.5-1168, "Replace All" 1179.5-1247: 11.5 between them and 8 from the border, so buttons padded 5 a side in a field padded 2 | `TEXT_BUTTON_PAD_X` (8, an estimate) and 4: the ink 18 apart and 13.5 from the border → `FIND_BAR_REPLACE_BUTTON_PAD_X` 5, the field's pad 7 - 5; "Replace" starts at 1119.5 like Fleet's |
| find and replace fields | 28 tall, the replace field 6 below the find field (89-117 and 123-151 at x 1000) | the same |
| Tab in the replace field (Ctrl+H focuses it when the query is not empty, so the scene's "Record" was typed there) | moves focus to the ↑ button (a focus ring on it); the scene's "Row" went nowhere | Tab did nothing → Fleet's whole order, seventeenth pass |
| toggles' glyphs | "Aa" 16 wide, "W" 14, ".*" with an 8 × 8 asterisk | Inter text at the UI size: 15.5, 12.5 and 6 × 6 → icons (seventeenth pass) |
| query text | Inter (the UI font) | the editor's mono font → the UI font in the find and replace fields (seventeenth pass: the placeholders' ink from 847 like Fleet's, "Record" within 1; the tui skin's cells stay monospace; the search tool's fields are unprobed and stay mono) |
| click on the folded `{...}` | unfolds and puts the caret just inside the bracket (7:20 on `pub struct Record {`), both brackets matched | unfolded and left the caret where it was → the caret at the fold's inner start |
| fold scene's aim | `pub struct Record` at y 241 below the code-vision row | WEEP draws the code-vision row too now: both editors' steps aim at 241; the unfold click moved from x 560 (on "Record") to 597, on the mark (585-608) |
| code vision 6 s after launch | "4 implementations" | "0 implementations" (not reproduced in the seventeenth pass) |
| `editor.renderWhitespace` | Settings shows a dropdown, All or None, and writes `"All"`; `true` draws nothing | the scene wrote `true` → `"All"` on both sides (WEEP reads any value but none/off) |
| rendered space | a 1.5 dot centred in the space's cell (480-481.5 × 87-88.5 between "short" and "line"), `#4B4B4D` (`editor.whitespaceIndicator`) | the `·` glyph, 3 × 2.5 → a 1.5 dot centred in the cell (`WHITESPACE_DOT`): the same pixels |
| `editor.caretShape` | a dropdown of Block, Outline, Underline, Vertical (the default) and VerticalThin, written as shown | Settings wrote `"Line"` for Vertical → `"Vertical"`; Outline and VerticalThin are not drawn (open; settled in the M10 editor pass: both drawn) |
| soft wrap of the 300-column line | 104 columns here: `col001 … col015` fill the first row, the second starts with the space before `col016` and keeps its trailing space, the third starts at `col030` | a blank that crosses the limit now starts the next row (`wrap_points`, tested on this line); WEEP still counted more columns in the same window (106, its width less the gutter, the scroll bar thumb and the text offset; recorded here as 105 at first) → `WRAP_RESERVE` (seventeenth pass) |
| block caret | a filled cell under the caret (on the wrapped row's leading space) | the same shape |
| ruler at 80, relative numbers | the ruler at x 1062.5; the caret line's own number, 1 and 2 around it | the same |

Not settled by this pass: sticky lines (`main.rs` is 37 lines, shorter than
the window, so `fn main` never leaves the top; the scene needs a longer Rust
file in the fixture); the rest of the open rows above.

## Seventeenth pass: macOS, the find bar's Tab order (2026-11-04)

The scene `find-tab` (Fleet 1.48.261, the same Mac) presses Tab and
Shift+Tab around the find bar with and without the replace row, then Enter
and Space on a focused button; one shot after each key.

| what | Fleet | WEEP before → now |
|---|---|---|
| Tab order | the find field, the replace field (when shown), ↑, ↓, Aa, W, .*, the close box, the chevron, and round to the find field; Shift+Tab the other way (from the find field to the chevron, then to the close box). Replace and Replace All are not stops | Tab went from the find field to the replace field and back with Shift+Tab, nowhere else → Fleet's order (`FindBar::stops`); the tui skin's bar keeps Tab between its two fields |
| a focused button | a 1 px ring in `ghostButton.off.focusBorder` / `toggleButton.*.focusBorder` (`#2A7DEB`, shot as `#456DE4`) on a 20 × 20 box: ↑ 1098-1118, Aa 1153-1173 (the toggle's own box), × 1230-1250, the chevron 816-836, all at y 93-113; no outer outline. The find field keeps its focus border while a button inside it is focused, not while the chevron is | none → the ring 2 outside the 16 px icon boxes and on the toggle's border (`FIND_BAR_FOCUS_RING` 20); the field's border as Fleet's. The rings first came 0.5 left of Fleet's, with all of the field's content: Fleet's focus border is 1 pt here (1255-1256, two device px) against WEEP's 1.33 (three) → 1 px on whole device pixels (`device_line`: 1.33 at 150 % as batch 5 measured, 1 at 200 %), for every field; all seven rings then on Fleet's pixels, the glyphs within 0.5. The field's left edge was then 0.5 left of Fleet's: Fleet's border box is 840-1256 here, 416 wide, focused or not, the chevron's box 6 left of it → `FIND_BAR_WIDTH` 416 and `FIND_BAR_CHEVRON_GAP` 6 (batch 5's 416.67 and 5.33 are within a device pixel at 150 %); both fields' edges, the chevron and every ring then on Fleet's pixels |
| Space on a focused ↑ | steps to the previous match (1/8 → 8/8) | the same (clicks' actions for every button) |
| Enter on a focused ↑ | nothing (the counter stays 1/8) | consumed, nothing |
| Escape on the focused chevron | closes the bar | the same |
| Ctrl+F after the bar closed with the replace row | the bar opens without the replace row | the row stayed → shown only by Ctrl+H, or while the bar is open (Ctrl+F on an open bar with the row is unprobed) |
| the current match on reopening | stays on the selected match, also after Escape in the editor put the caret after it: 1/8 in every shot | one further on each reopen (2/8, 3/8, 4/8, the 2/8 against 3/8 of the sixteenth pass) → the first match ending at or after the caret, from the selection's start: 1/8 in every shot |
| when the text is pushed down | only after a query is typed into the bar (`find-typed`, `f0`: line 1 at 134); a bar opened on a query (from the selection, or Ctrl+H on the last one) lies over the text (line 1 at 82), the replace row never pushes, and typing in the replace field does not either | pushed whenever the bar held a query, the replace row drawn over the text through a transparent field → pushed only once the query is typed (`FindBar::pushes`); line 1 within 1 of Fleet's in all twelve shots |
| the text under the bar | hidden under the island's background from 3 above the field and 8 left of the chevron's box (line 1 cut after "high" in `reopen`) | shown through the fields → the bar painted on `island.background` with that margin (`FIND_BAR_COVER_*`; below the last row an estimate) |
| the status badge | below the bar: its check at y 140-148.5 with the find row, pushed or not, 174-182.5 with the replace row (+34: the row and its gap), 88-96.5 without the bar | at the editor's top, so under the bar when the text was not pushed → set by the bar (`EditorView::set_status_top`): 140, 174 and 88, the check 1 to the left of Fleet's as before |
| Ctrl+F on a word | the query is the word at the caret ("record") | not compared |
| the match counter | "1/8" dimmer, at most `#5E5E60`, its ink 1071-1091 | `text.secondary` (`#FFFFFF85`, at most `#858687`) → `text.tertiary` (`#FFFFFF59`, the dark theme's next step down): at most `#5E5E60` in every shot. The ink was 1073.5-1090.5, 3 narrower than Fleet's: Fleet's "1" is 6.5 wide, Inter's tabular `one.tf` (5.85 of outline at 13 against the default's 3.54; both editors' Inter is 4.0) → the counter with `tnum`: "1/8" glyph for glyph on Fleet's pixels (1071-1077.5, 1078.5-1083, 1084-1091), "8/8" within 0.5 |
| the toggles' glyphs | three 16 px drawings on the icon grid with 1 px strokes, centred in the 20 px boxes (2 in): "Aa" (an A 9 wide and 10 tall, Inter's is 8 at that height, and a two-storey a reaching the icon's right edge), "W" 14 × 10, ".*" a 2 × 2 square at (3, 11) and a six-armed asterisk 8 × 8 around (10.5, 6); at most `#E0E0E0` off. expui's `inline/matchCase` is "Cc" and its `regex` asterisk 6.4 wide, so neither is Fleet's | Inter text at the UI size ("Aa" 15.5 wide, ".*" with a 6 × 6 asterisk) → WEEP's own `weep/match-case`, `weep/whole-word` and `weep/regex`, fitted point by point to Fleet's coverage (rendered through resvg, as gpui does): 7.2, 5.9 and 1.4 px² of coverage difference against 45.7, 41.1 and 24.6 of ink in the app; the same glyphs in the Text Search toggles (`search_tool::toggle_button`, unprobed there) |
| soft wrap's width (scene `wrap` at other window widths and `editor.fontSize`) | 104 columns with the island at 376-1272 (896 wide; text from 438, 7.8 a column), 105 or more at 897, 898 and 900: the step lies between 896 and 897, so Fleet keeps 15-16 px free right of the text. At 16 px (9.6 a column, text from about 442.8: the gutter grows with the font) with the island at 1324, 90 columns (the second row starts with the space before `col014`), where two columns' reserve (19.2) would give 89: a fixed width, not columns | the island less the gutter and the thumb (6): 106 at 896 → `WRAP_RESERVE` 15.5 (the middle; 16 sits on the step and lost it to rounding, 819 / 7.8000007): the rows on Fleet's at 896 and 897, and at 16 px the same words on every row. Seen on the way: at 16 px WEEP's text started 5 left of Fleet's (its gutter stayed 62; settled in the eighteenth pass); still open: around the status badge WEEP's cut-out has square corners where Fleet's are rounded, and WEEP shades the `col015` the badge overlaps, Fleet nothing |

Code vision: the "0 implementations" WEEP showed 6 s after launch in the
sixteenth pass did not come back. WEEP launched on the fixture showed "4
implementations" from 2 s on, and rust-analyzer alone (opened, asked at once,
asked again on each `workspace/codeLens/refresh`) answered 4 within 1.7 s,
so the cause stays unknown. One way the 0 could stick was fixed: an answer's
lenses resolve one by one, so an answer from before the workspace loaded
could finish after a newer one and replace it; now an older answer is dropped
(`lens_order` in `workspace/smart.rs`).

## Eighteenth pass: macOS, the gutter against the font size (2026-11-04)

Scene `gutter`: wide.txt (3 lines), src/main.rs (36) and long/thousand.txt
(1000) opened in turn, once per `editor.fontSize` (10, 13, 16, 20 and 24) in
a 1280 × 800 window, the island's left edge at 376. Measured off the line
numbers' ink and the text's (the caret, on in most shots, sits at the text's
origin), against WEEP's shots of the same files; Goto does not offer
big/big.log, so five digits are unprobed.

| what | Fleet | WEEP before → now |
|---|---|---|
| numbers' right edge and text start, from the island's edge | ink right at 35.5 / 35.5 / 40 / 47.5 / 54 for 3 and 36 lines, 35.5 / 42.5 / 49.5 / 59 / 68.5 for 1000 lines (sizes 10 to 24); the text from 62 / 62 / 66.8 / 74 / 81 and 62 / 69 / 76.5 / 86.5 / 96. Both fit one rule: the numbers' column starts 12 in and holds the line count's digits, at least three, each 0.6 em; its right edge is never left of 36 and the text starts 26 after it (the chevron 4 after it), so 13 px gives 36 and 62 below 1000 lines and 43.2 and 69.2 from 1000; the line numbers in view do not matter (lines 1-17 of thousand.txt sit in the wide gutter) | 36 and 62 at every size and length → `GUTTER_NUMBER_LEFT` 12 with `GUTTER_NUMBER_RIGHT` and `GUTTER_WIDTH` as the least (`TextMetrics::with_number_column`, the measured space's advance): every numbers' edge on Fleet's pixels and the text's glyphs within 0.5 at all five sizes. The breakpoint hint and the run icon stay at 21.3 and 21 (unprobed past 13 px or 999 lines) |
| a new editor's first frame | opens at line 1 | the gutter it now gets differs from the one the view was made with, so the frame's keep-the-first-line step divided by an empty map's zero row height and scrolled thousand.txt to its end (the tui skin did the same on files of 1000 lines) → no row height, no shift |

## Nineteenth pass: M8, the debugger, built without Fleet (2026-11-04)

No Fleet shot: M8 was built in one pass by five agents at once, and probes need
the foreground. Batch 13 (`tools/fleet-probe/scenes/debug.json`) is written,
not run; it stops the fixture's `misc/debuggee.rs` (a second `[[bin]]`, the
`debug fixture` row of run.json) on a breakpoint. WEEP ran it once by hand: the
run popup's Shift+Enter built the bin, Xcode's lldb-dap (lldb-2103) stopped on
line 5, the editor showed the frame's line and arrow, the Debug tool the frames
and the expanded Locals (`points` size=2, `label` "points"), the floating panel
its five buttons. Every value below is an estimate; the colours are Fleet's keys.

| element | WEEP (estimate) |
|---|---|
| breakpoint | in the hint's place and size (10 px at 21.3, batch 5), over the line number: enabled a fill of `icon.background.red`, disabled a 1.5 px ring of it, not verified by the adapter a fill of `icon.secondary`; a click in a 16 px box round the hint toggles it (a run icon on the row keeps the click when the row has no breakpoint); tooltip "Line breakpoint", "(disabled)", "(not verified)", the condition or log message under it |
| execution point | the line's whole width washed with `debug.currentFrame` (half strength for a caller frame), an arrow over the breakpoint's place: WEEP's own filled arrow in `icon.primary` for the top frame, hollow in `icon.secondary` for a caller |
| Debug tool | frames on the left (0.4 of the width, a thread chooser above when there are several), the variables tree on the right (watches first, then the scopes, the first expanded): `name = {type} value`, the type and `=` in `listItem.text.secondary`, the Files tree's 26 px rows and 16 px indent; a status row ("Running", "Process finished with exit code N"); WEEP's own watch icon (expui has none) |
| Breakpoints tool | rows grouped by file (icon and root-relative path), then `line N: <the line's text>` with the Git tool's checkbox; "No breakpoints" when empty |
| Debugger Console | the terminal's mono font: stdout and input (`> expr`) in `text.primary`, stderr and errors in `text.dangerous`, the adapter's lines and results in `text.secondary`; an input field at the bottom with history; the cargo build's output streams here before the launch |
| floating debug panel | `editor.showFloatingDebugPanel` (Fleet's default false): 8 under the active editor's top, centred; 24 px buttons 2 apart, 4 of padding, a 12 px grip that drags it; Resume (Pause while running) in `icon.background.green`, Step Over, Step Into, Step Out, Stop in `icon.background.red`; the `popup.*` frame and `shadow.medium`. Seen covering the end of line 1 at the default placement |
| quick evaluate | Cmd+Alt+E (Ctrl+Alt+F8): the expression at the caret (an identifier with `.`, `::`, `->` qualifiers) or the selection, in a popup under it like the documentation popup: 22 px rows in the editor face, 16 px indent, 12 rows at most, 240 wide at least, an "Add to Watches" link; also on the pointer resting on an identifier for `editor.hoverTooltipDelayMs` while stopped (Smart Mode's hover yields) |
| attach to process | the Goto frame titled "Attach to Process", "Process name or PID", the user's processes newest first (pid, name, command line; 100 at most), a typed pid offered as "Attach to PID n" |
| run popup | a "Debug" button after "Run" on `cargo` rows (batch 5 saw a row with both; batch 11's `command` rows had Run only); Shift+Enter debugs the selected row |
| toolbar | while a session lives, the Run & Debug button shows `expui/run/debug`, green while running, on the pressed wash when stopped |

What lldb-dap does (`crates/weep-dap/tests/lldb.rs`): it answers `launch`
before sending `initialized`; it has no `terminate`, so Stop disconnects and the
debuggee reports exit code 9; `threads` fails while the debuggee runs; breakpoint
events come without a source and flip verified while modules load; a `println!`
line binds two locations; the debuggee's output arrives as `stdout` with CRLF
(a pty); the `repl` context answers in LLDB's format (`(int) $0 = 42`); Rust's
pretty printers load from the toolchain's `lldb_lookup.py`.

## Twentieth pass: macOS, batch 13 against Fleet (2026-11-04)

Scene `debug` played into Fleet 1.48.261 and WEEP on the fixture's
`misc/debuggee.rs` (breakpoint on line 6, the `debug fixture` cargo row).
Fleet debugs Rust with its own `codelldb` (`~/Library/Caches/JetBrains/Fleet/
debug_server/rust-debugger/adapter`), which raises macOS's Developer Tools
Access prompt unless `DevToolsSecurity -enable` was run; Xcode's lldb-dap does
not. Fleet's half of the scene was valid up to `floating-panel-hover`; from
`variables-expanded` on, the guessed coordinates hit nothing in Fleet's layout
(the Debug tool opens in the right panel) and Add Watch's Cmd+N made an
Untitled file, so those shots settle nothing yet. Two runs were spoiled first:
"toggle enabled breakpoint" finds nothing in Fleet's Go to Action, and Fleet's
console step typed into its editor and autosaved, so the fixture must be
regenerated between the Fleet and the WEEP run.

| what | Fleet | WEEP now |
|---|---|---|
| breakpoint | a filled red dot in place of the line number; the hover hint a faint dot in the same place | the same (B's estimate held) |
| breakpoint's right click | a menu: "Remove Breakpoint" (⌫), "Disable Breakpoint", a separator, "View All Breakpoints" | the editor's context menu, under a "Line breakpoint" tooltip |
| action titles | Go to Action for "breakpoint": Disable Breakpoint, Remove Breakpoint (⌫), Toggle Breakpoint (⌘9 shown), Jump to Breakpoints Tool, New Breakpoints Tool | Enable/Disable Breakpoint, Toggle Line Breakpoint, Remove Breakpoint, New Breakpoints Tool, plus the tool row "Breakpoints" |
| run popup | a cargo row's buttons "Run ↩" and "Debug ⌥↩": Debug is Alt+Enter | a Debug button (not on the selected command row) and Shift+Enter |
| where a session shows | the build's output in a bottom-panel tab named after the configuration (the `cargo build` line, then the adapter's command), and the Debug tool in the **right** panel | everything in the Debug tool in the bottom panel; the build output in the Debugger Console |
| Debug tool | three sections: "Processes" (a row of Resume, Pause, Restart, Stop, Step Over, Step Into, Step Out and a layout toggle, then the session "debug fixture"), "Threads & Frames" (a tree: `1: tid=N "main"` expanded, its frames as names only), "Variables" with an "Add Watch" button, the scopes Local, Static, Global, Registers collapsed (Local selected) | frames left, variables right, Locals expanded, no Processes or toolbar |
| stopped line | the row washed (61, 40, 44) on (23, 24, 25) from the gutter's edge, 18 rows tall (189-207 here) like WEEP's; the breakpoint dot stays, no arrow | (51, 36, 54) with the caret on the row (the current line's wash under it, to check), an arrow over the dot |
| floating panel | top right of the editor island, 8 buttons as the Processes row, no grip; a tooltip "Step Into ⌘;" style | top centre, 5 buttons and a grip |
| attach dialog | "Attach to Process", the field's placeholder "Enter host:port or search process", a group header "LLDB", rows "pid name" (no command line), no count | name, command line, the pid right-aligned, the count at the title's right |
| type hints | rust-analyzer's inlay hints (`: Vec<Point>`, `: String`, `: i32`, `&Point`) | built later, with estimates (thirteenth pass, "Inlay hints") |

What WEEP's run also showed: the scene's click on the variables landed on
the second frame (`<fn() as FnOnce>::call_once`), so the watch `total * 2`
failed there with "Expression evaluation in Rust not supported. Falling back
to default language…" (the warning only ever starts a failure). In `main`,
lldb-dap's watch and repl contexts do evaluate arithmetic and paths through
their Objective C++ fallback (`total * 2` = 28, `points[0].x` = 1); the hover
context reads paths only; method calls (`points.len()`), tuple fields
(`pair.0` comes back as a double 0) and an Option payload's fields fail.
`weep-dap` now walks the variables tree for paths LLDB misreads and keeps one
line of LLDB's error (the twenty-first pass's agent A, `crates/weep-dap/src/
eval.rs`). The hover value popup also fired on a word in a comment
(`debugger` in line 1's). Fleet's Rust evaluation is unprobed (its watch step
missed).

## Twenty-first pass: macOS, batch 13 replayed after the corrections (2026-11-05)

The corrections from the twentieth pass (commit 6f2bca7: five agents, one per
owner, each measuring Fleet's shots) replayed with the scene's clicks taken
from Fleet's layout. Fleet ran to the end this time (`DevToolsSecurity`
enabled, the fixture regenerated before each editor). Now the same in both
editors, within the half-scale side-by-side's reading: the gutter breakpoint
and hint, the breakpoint's menu, Go to Action's breakpoint rows and titles,
the run popup's Run ↩ / Debug ⌥↩ buttons, the run tab named after the
configuration with the build's output, the right panel's Debug tool
(Processes with its eight buttons and the session row, Threads & Frames,
Variables with Add Watch, scopes collapsed until opened), the stopped line
with its dot and no arrow, the floating panel at the editor's top right, the
watch row (`total * 2 = {type} 28`), the Breakpoints tool (`Breakpoints 1` with
its check box, `debuggee.rs:6  misc`) and the attach dialog's frame, header and
rows. Fleet's attach list came in a different order from the twentieth
pass's: it is unordered, so WEEP's newest-first stays.

Still different:

| what | Fleet | WEEP |
|---|---|---|
| a variable's row | `name: {type} value` (a colon; watches keep `expr = {type} value`) | `name = {type} value` for both |
| scope names | Local, Static, Global, Registers (codelldb's) | Locals, Globals, Registers (lldb-dap's) |
| Debugger Console | "Console is in 'commands' mode, prefix expressions with '?'." then "Launching: <program>"; an evaluation is a block: the input highlighted as code after a `›`, the result `{long long} 28` dimmed under it, "3ms" and a "rerun" link at the block's right, a rule between blocks | lldb-dap's init commands echoed (`(lldb) command script import …`), `> total * 2` then LLDB's `(int) $2 = 28`, no blocks |
| focus on a stop | the Debug tool focused (its tab in `tab.*.selectedFocused`) with the keyboard in Variables: `Local` in `listItem.background.focused`, the frame row only `.selected`; the editor unfocused, the tree still on run.json | the Debug tool focused but on Threads & Frames (corrected after this pass: Variables first, the tree no longer follows the stop) |
| thread label at the first stop | `1: tid=N "main"` | `1: tid=N`: lldb-dap's first `threads` answer of a session says `Thread 1`, every later one `main` (checked against the adapter); WEEP now asks once more at the first stop |
| run tab | output wrapped at 65 columns (the island less 8 padding a side), the continuation at the line's own indent (`0.08s` at column 5); command lines cut, not wrapped; 22 pitch (not 23: measured on flat-bottomed glyphs); the next command 22 + 55 below the last output row (the old 54 came from `/`'s top) | not wrapped and not clipped at the right padding (corrected after this pass) |
| quick evaluate | unprobed: the scene's click before Go to Line fell in Fleet's right panel (now (640, 300)) | a popup under the expression: `points = size=2 alloc::vec::Vec<…>`, Add to Watches |

## Twenty-second pass: macOS, batch 13 after the last corrections (2026-11-05)

Replayed after d34d387. Now the same in both editors as well: a variable's
`name: {type} value` against a watch's `expr = {type} value`, the thread's
name at the first stop (`1: tid=N "main"`), the run tab's wrapped output with
the continuation indented (`0.08s` / `0.00s` at column 5) and the adapter's
line under it, the Debugger Console's "Launching: <program>" wrapped at the
island and the evaluation block (`›` and the input, the answer, the time in
`text.tertiary` italic and "rerun" at the right, the input band).

Left open:
- Fleet's quick evaluate: Cmd+Alt+E (Fleet's own mac chord for
  `debug/quick-evaluate-expression`) at 5:23 showed nothing within 2 s. WEEP's
  popup (`points = size=2 alloc::vec::Vec<…>`, Add to Watches) stays an
  estimate; next time try the editor's menu or Go to Action.
- WEEP's scene typed `total * 2` without the `?`, which WEEP's commands mode
  now answers like LLDB ("error: 'total' is not a valid command."); the scene
  now types `?total * 2` in both.
- The answers' types differ by adapter: codelldb `{long long} 28` and
  `{i32} 14`, lldb-dap `{int} 28` and `{int} 14`; scope names likewise (Local,
  Static, Global against Locals, Globals).
- Fleet's input shows its parser's red squiggles under `?` and `*`.

## Twenty-third pass: M8's remainder, built without Fleet (2026-11-05)

No Fleet shot: three agents built the rest of the M8 list at once. WEEP ran on
the fixture by hand (`WEEP_KEYS`, a scratch `WEEP_CONFIG_DIR`): stopped on line
5 with the std frames dimmed; the Breakpoints tool listed "Rust: on panic" and
lldb-dap's six filters (C++ Catch/Throw, Objective-C Catch/Throw, Swift
Catch/Throw) under the line breakpoints, and a selected breakpoint's
properties under the list; with the debuggee changed to panic, the session
stopped in `__rustc::rust_panic`, selected `debuggee::main` (scrolled into
view) and the editor's line 7, the status row reading "Panic: points: 14 is
too big". Every value below is an estimate.

| element | WEEP (estimate) |
|---|---|
| breakpoint properties | under the Breakpoints tool's list when a line breakpoint is selected, after the Debug tool's splitter: a title row with its name, an "Enabled" check box, then "Condition", "Log message", "Hit count" in a 104 px label column (6 px between rows) with the find field's 28 px frame; placeholders "Stop only when this is true", "Log instead of stopping: {expr}", "Stop on hit N"; applied on Enter or focus loss, Esc reverts; the gutter tooltip's detail lists all three |
| exception breakpoints | the group "Exception Breakpoints N" after the line breakpoints; expui's `breakpointException` (`breakpointExceptionDisabled` off) in `icon.background.red`, the adapter's label, a check box; WEEP's "Rust: on panic" first (codelldb's label), off by default; kept as `exceptionBreakpoints` in `layout.json` |
| panic stop | "Panic: <message>" (or "Exception: <description>" from `exceptionInfo`) as the Debug tool's status row in `text.dangerous`; the first frame of the user's code selected |
| library frames | no source, a source outside the workspace, or the `subtle`/`deemphasize` hint: drawn in `listItem.text.secondary` |
| drop-frame | "Drop Frame" (IntelliJ's title); refusals "The debuggee is not stopped", "The bottom frame has no caller to return to", "<adapter> cannot drop frames" in a notification "Cannot drop the frame" and a console line "Drop Frame: …" |
| quick evaluate with click | Alt+click on an identifier while stopped (IntelliJ's gesture): the caret moves there and the quick evaluate popup opens; anywhere else Alt+click adds a caret; title "Quick Evaluate Expression with Click" |
| run icon menu | a right click on a run.json run icon: "Run '<name>'", and "Debug '<name>'" on cargo and command rows, with the `run/run-in-context` and `debug/debug-in-context` chords; the caret moves to the icon's line; the left click still runs |
| runInTerminal | a new bottom Terminal tab, not focused, kept after the process exits; `external` treated as `integrated` |

What lldb-dap does (`crates/weep-dap/tests/lldb.rs`): it offers six
exception filters and none for Rust; a function breakpoint on `rust_panic`
binds `__rustc::rust_panic`; it has no `supportsRestartFrame`; its repl runs
in LLDB's own selected frame whatever `frameId` says, so a drop is
`frame select N` then `thread return` (`thread jump` back to the call line
was tried and rejected: at -O0 the line's first instruction relies on
registers set before it); the panic report arrives as `stdout` (the
debuggee's pty); `runInTerminal` launches lldb-dap itself as the launcher,
and macOS refuses an attach to Xcode's signed binary, so only an ad-hoc
signed copy works (the test does that; WEEP never asks for it).

## Twenty-fourth pass: macOS, batch 13b (`debug-rest`) against Fleet (2026-11-05)

The parts of M8 the earlier passes left unprobed, driven in Fleet 1.48 in
stages (`attach`, the scene `tools/fleet-probe/scenes/debug-rest.json` collects
the steps that worked; shots in `~/Library/Caches/weep-probe/out-debug-rest`),
then the scene on WEEP. macinput's `click` now takes modifiers
(`["click", "left", "alt"]`). Most of the twenty-third pass's estimates were
wrong; WEEP now does what Fleet does:

| element | Fleet | WEEP now |
|---|---|---|
| gutter run icon | a left click opens a menu under the icon's row (box 396..669.5 x 126.5..215 for the icon ink 400..409 x 112.5..123): "Run '<name>'" with the green run icon and ⇧⌘R (`run/run-in-context`), "Debug '<name>'" with the green bug and ⌥⌘R (`debug/debug-in-context`), 28 px rows, then "⇧Click on icon to Run, ⌥Click to Debug" in `text.tertiary` with no rule (box ends 18.5 under its top); Shift+click runs, Alt+click debugs; a right click does nothing. The same on run.json rows and on Smart Mode's `fn main` (a generated "run debuggee") | the same (`RUN_ICON_MENU_DX`/`DY`, `MENU_HINT_HEIGHT`; menu.rs's row icons and hint row); in Rust sources since 2026-12-01 ("Run icons in Rust sources", below) |
| Alt+click while stopped | adds a caret ("2 carets"); no quick evaluate; Go to Action offers no `quick-evaluate-expression-with-click` | Alt+click always adds a caret; the action is unbound |
| quick evaluate | Go to Action lists "Quick Evaluate Expression ⌥⌘E" only with the editor focused; run on `total` it shows nothing within 3 s | WEEP's popup stays (an estimate) |
| editor menu while stopped | no debugger rows | unchanged (none) |
| library frames | not dimmed: every frame row (220,221,224) | dimming removed |
| Breakpoints tool | line breakpoints only; selecting a row shows nothing more; a double-click puts the caret on the line in the editor; a right click: "Remove Breakpoint ⌫", "Disable Breakpoint" | extras hidden (`SHOW_BREAKPOINT_EXTRAS`), the row menu added, double-click as Fleet's |
| gutter breakpoint with Alt or Shift | toggles as a plain click | the same |
| empty Breakpoints tool | a block left at 997.5 in the 912..1272 island, centred under the tab row: an 18 px ring (24 box) in `icon.primary`, "Breakpoints" in 14.67 px semibold `text.primary`, "Click on the line numbers in / Editor to toggle breakpoints" in 13 px `text.tertiary` on 16 px lines | `empty_state.rs`, `EMPTY_TOOL_*`; ring top 379.5 in both after `EMPTY_TOOL_DROP` 3.5 |
| empty Debug tool | the same form: Fleet's bug, "Debug", "Create new or run existing / configuration to debug your / code", a 24 px `button.secondary` "Run & Debug ⌘R"; shown again once the debuggee has exited (the Processes list empties) | the same, WEEP's own bug drawing; the tool shows it once every session has ended |
| Rust panic | Fleet does not stop: the panic report prints and the process exits | the panic breakpoint stays off by default |

WEEP's replay also showed a row tooltip drawn over the Breakpoints tool's
context menu; tooltips now draw nothing while a menu is open.

## Jump to, built without Fleet

The M10 pass ("M10 pass: Smart Mode") measured the card: the frame, the
title, the placeholder, the body, the error and when it shows are settled
there and replace the first six rows below; `goto/line` is in Fleet's
navigation history. The rows on how a value is read stand as estimates.

`goto/line` as the card the thirteenth pass saw (`crates/weep/src/jump_to.rs`),
in place of the prompt. No new probe ran. What Fleet showed is the Goto frame,
the title "Jump to", the 28 px field, and the error's words under a dot; that
`goto/line` always centres the line is the fifteenth pass's. All of this is
an estimate:

| what | WEEP (estimate) |
|---|---|
| frame | the Goto popup's width, top, border, shadow and `popup.goto.background` (measured there, on this card only known as "the Goto frame"); it ends 10 under the field (`GOTO_LIST_FIELD_GAP`) |
| title | the Run & Debug popup's title row (`RUN_POPUP_TITLE_HEIGHT` 43.33, `RUN_POPUP_TITLE_LIFT` 6), semibold, at the text of a Goto row |
| field | the Goto field's sides and text inset, its usual focus ring for a bad value too (Fleet's `inputField.*.error` keys are not used); it opens empty; the placeholder "Line:Column", kept from the old prompt |
| dot | 6.67 across (`TREE_BADGE_DOT`), 10 under the field, at the title's left edge, in `text.dangerous` |
| error text | right under the dot in a 26 px row (`GOTO_ROW_PITCH`), the UI font, `text.dangerous`, 2 above the card's edge (`GOTO_BOTTOM_PAD`); the card grows for the two |
| when the error shows | as the value is typed, for any text that does not fit, half-typed signs too; never for an empty field |
| Enter | a bad or an empty value does nothing and the card stays open; a good one jumps, closes the card and focuses the editor |
| closing | Escape or a click outside, and the editor takes the focus, as with the prompts; opening Goto or a prompt closes the card (the symbol rename's too, which opens by itself once the server answers), and the card closes them; `goto/line` again opens an empty card |
| plain numbers | count from 1; 0 is taken as 1 |
| signed numbers | from the primary caret's line or column when Enter is pressed, the line and the column each on its own (`+2:5`, `10:-3`); `+0` and `-0` are the caret's own; lines are the text's (folds and soft wraps do not count) and columns are chars |
| column left out | `42`, `42:`, `+5` and `+5:` go to column 1, a signed line too |
| line left out | `:5` and `:` do not fit the pattern |
| out of range | the line is clamped to the first or last one, then the column to the target line's start or end (a signed column counts from the caret's column before that); a number too big for a `usize` fits the pattern and clamps the same way |
| spaces | none fit, at the ends either: the thirteenth pass's stray space derailed the run, though the notes do not say where in the value it was |
| other text | only ASCII digits, one sign before each number and one colon |
| navigation history | not recorded, as before: `back` and `forward` know only the Smart Mode jumps (whether Fleet records `goto/line` is unprobed) |

## Run icons in Rust sources (built 2026-12-01, no Fleet pass)

The M10 pass ("M10 pass: Smart Mode") saw Fleet's: the lines, the icon, the
names, the menu and the doctest's line are settled as WEEP has them.

Built without Fleet. Known from the passes above: the green triangle at
`fn main` (thirteenth), the menu, its hint and the clicks there, and the name
"run debuggee" (twenty-fourth), which is also rust-analyzer's label for that
runnable. Everything below is an estimate:

| element | WEEP (estimate) |
|---|---|
| which lines | every runnable rust-analyzer places in the file: `fn main`, tests, test modules (a file that is a test module itself on line 1), doctests, benches; on the name's line, not the attribute's |
| icon | `fn main`'s green triangle for all of them, in place of the line number as on run.json rows; a row with a breakpoint shows and clicks the breakpoint, as there |
| several on one row | one icon: the program, then a test, a bench, a doctest, a module |
| names | the server's label ("test tests::adds", "test-mod tests", "doctest add", "bench b"); a whole file's, which has no name there, "test-mod <file>" |
| command | `cargo <cargoArgs> -- <executableArgs>` in the runnable's directory with its environment (over `run.environmentFile`'s); `rust-analyzer.runnables.command` in place of `cargo`, split at spaces; a `shell` runnable's program and arguments as they are |
| Debug | on cargo runnables that build one named binary, example or test target. Not on doctests, benches, `runnables.command` or `shell` runnables, whose menu has Run and the hint's first half |
| while typing | asked again 250 ms after the last edit, as the code lenses; an icon whose name is edited hides until the answer |
| the chords | `run/run-in-context` and `debug/debug-in-context` act on the icon on the caret's row, else start the last configuration again, a generated one too |
| memory | generated configurations are not listed in the Run & Debug popup or among its recents, and are forgotten when the window closes |

What rust-analyzer 2026-06-01 does (asked directly, on a small package): it
announces `experimental.runnables.kinds: ["cargo"]` and needs no client
capability, yet sends `shell` runnables once a `runnables.*.overrideCommand`
is set. Package-wide ones ("cargo check --workspace") have no location. A
whole file's tests are labelled "test-mod " and filtered by an empty
argument. As its workspace loads it answers with no located runnable or
-32801, and asks for the code lenses again (`workspace/codeLens/refresh`);
runnables have no refresh of their own. For a bench with its own `main` it
gives `cargo run --bench`, which cargo rejects: WEEP runs `cargo bench
--bench`. Cargo refuses `--no-run` with `--doc`, so a doctest leaves nothing
to debug.

Looked at on WEEP's own screen (2026-12-01, Linux, KDE on Wayland,
rust-analyzer 2026-06-01, a scratch package with a binary, a library with
a doctest and a test module, and a `harness = false` bench; driven by
`WEEP_KEYS`, shot with spectacle; Fleet not installed, so nothing compared):

- Icons where the server puts them: `fn main` (line 3), the test module's
  `mod tests` line, each `#[test]` fn on its `fn` line (not the
  attribute's), the bench's `fn main`, and the doctest on the first line
  of its doc comment (`/// Adds two numbers.`, five lines above the `fn`:
  rust-analyzer gives a doctest no name range). Where Fleet draws a
  doctest's is unknown.
- A blank line typed above them all moved every icon down with its line.
- A click opened the menu under the icon: "Run 'test tests::adds'" with
  Ctrl+Shift+R, "Debug 'test tests::adds'" with Alt+Shift+R and the hint
  line; on the bench "Run 'run cb'" and the hint's first half only.
- Shift+click ran: a run tab "test tests::adds" with
  `cargo test --package probe --lib -- tests::adds --exact --nocapture
  --include-ignored`, and "run cb" with `cargo bench --package probe
  --bench cb` (rust-analyzer's `cargo run --bench` rewritten). With the
  caret on `fn main`'s row, Ctrl+Shift+R ran "run probe" (`cargo run
  --package probe --bin probe`).
- Alt+click debugged the test (`debug/debug-in-context` from an icon):
  `cargo test --no-run` built the test executable, nixpkgs' lldb-dap
  21.1.8 (`nix-shell -p lldb`, put on `PATH`) was found, and the session
  stopped at a line breakpoint in the test, with the thread
  "tests::adds" selected and the line marked. That first showed the
  harness's main thread in `syscall` instead: lldb-dap's first `threads`
  answer after the stop lists the main thread alone, and the session took
  the first listed over the thread the stop named (fixed in
  `debugger.rs`, `stop_thread`).

Not looked at: the tui skin's icon, an icon with a breakpoint on its row,
`rust-analyzer.runnables.command`, a whole file that is a test module.

## Inline rename (built 2026-12-01, no Fleet pass)

Superseded (M10): WEEP now edits the name in the text, in Fleet's form; "M10 forms: rename"
has what was measured and what stays an estimate. The table below is the field's, kept for
the record.

The M10 pass ("M10 pass: Smart Mode") shot Fleet's: it edits the name in the
text, inside a frame with a halo, with a pill after the line. WEEP's field
over the name is a different form; what was taken over and what is open is
in that pass's table.

Fleet's inline rename was never shot: how it looks and behaves here is an
estimate, apart from the names of its keys. `editor.rename.current` and
`editor.rename.entries` are `textAttributes`, with no suffixes.
They are read from a Fleet theme file that has them. The three bundled themes
do not (`make-weep-themes.py` leaves them out of its list), so these fall
back to `#2A7DEB` and `#14835E`, colours `theme.rs` has had since M7's first
pass without a recorded source: estimates too, in the light theme above
all. `editor.renamePostline.*`, which the bundled themes have, is
unprobed and not used.

| element | WEEP (estimates) |
|---|---|
| the field | over the name, in its row and its font, as wide as the old name or as the new one needs (the caret after it included). A longer name covers what follows, inlay hints too; the line does not move over, and does not wrap again. Near the view's right edge the field moves left; a name wider than the view scrolls in it |
| its look | the editor's background (`island.background`) and plain text colour, in a frame of 1 px in the colour of `editor.rename.current`'s decoration, 1 px outside the name's cells, with the occurrence box's 2 px corners. Which part of that key Fleet draws, and how, is unknown. The caret has `editor.caretShape` and does not blink; the selection is the editor's focused one |
| inlay hints | the field starts after the hints before the name and covers none of those after it, until the new name is wider |
| the other occurrences | in `editor.rename.entries`' background, with the occurrence box's inset and corners. Only those the server gives (`textDocument/documentHighlight`) whose text is the name, in this file, as it was when the field opened; without an answer, none. They keep the old name while the new one is typed. The boxes of the same word elsewhere in the text (`identifier.underCaret`) are hidden in that view meanwhile |
| opening | F2 asks the server (`prepareRename`) first. The field opens if the text is still the same, the editor still the active one, and the focus in it or in the Goto panel, the Jump to card, a prompt or the usages popup, which it closes; never over a dialog. A later F2 replaces an earlier one |
| the caret | `rename.selectOnRename` selects the name; off, the caret stays where it was in it |
| keys | those of WEEP's other fields, in the name alone; Up, Down, Tab, undo and the editor's other keys do nothing. Line breaks and control characters become spaces (pasted text is trimmed first) |
| Enter | asks for the rename, with the spaces around the name left out. An empty name, or the old one, just closes the field. While an input method is composing, Enter only ends that |
| closing | Escape, a click outside, or the focus moving elsewhere in the window (another window being active does not close it); another tab or split, or a rename in any window: all without a message. An edit or a reload of the file, a save that changes the text (trimmed spaces, `editor.formatOnSave`), its server stopping or the file moving: with one |
| out of view | scrolling leaves the field with the name, under the sticky lines. Typing scrolls back to it. Scrolled sideways, the field stays at the view's edge |
| a name on two rows | one wider than a wrapped row: the field is over its first row's part, the rest is still drawn under it |
| after Enter | the field closes and the old name shows until the edit comes. A refusal, an error, no answer, and nothing to rename are notifications |

Looked at on WEEP's own screen (2026-12-01, the same setup as the run
icons above; the rows say what the estimates above look like, not whether
they match Fleet):

- F2 on a local (`second`) opened the field over the name, in its row and
  font, the name selected, a 1 px blue frame round it, the server's two
  other occurrences in the file boxed in green; the `: i32` hint after the
  name was covered once the new name was longer. Typing replaced the
  selection; Enter applied rust-analyzer's edit to every occurrence in one
  step.
- On a name right after a parameter hint (`left: first`) the field began
  after the hint.
- At `--zoom 1.5` with soft wrap on, on the last of a long line's wrapped
  rows: the field on that row, sized and placed at the zoom.
- `rename.selectOnRename: false`: the caret stayed where it was in the
  name (`add|_numbers`); typed text went in there.
- A free function used from another file: `src/lib.rs`, not open, was
  rewritten on disk, `src/main.rs` in its buffer.
- Escape closed the field and the focus went back to the editor, the
  caret where it had been; "zz" typed into a field over `first` stayed in
  a field as wide as `first`.
- A line appended to the file on disk closed the field with "Cancelled:
  the file has changed since"; a click in the text elsewhere closed it
  quietly.

Two defects showed, both fixed: after Enter the caret jumped to the end
of the last occurrence the edit replaced (a server's edits now keep the
carets where they were in the text, `Cursor::replace_ranges_in_place`,
for renames, quick fixes and reformatting alike), and a reload from disk
put the caret at the file's end, so F2 right after found nothing to
rename (`Buffer::set_text` now replaces only what differs).

Not looked at: the tui skin, an input method composing, a second window,
the server stopping meanwhile, a name too wide for the view.

`rename.autoRenameOnTyping` is not built. Its key and default (`true`) are
in the settings page (from `documentation.yaml`); the label there is an
estimate, and nothing recorded says what it does.

## Single hunks staged (built 2026-12-01, no Fleet pass)

Fleet was not installed (WEEP's view was looked at on a screen later; see
the end of this section): what the
ninth pass recorded of the Changed Files tab (the "hunk checkbox" on a
changed row's new side, seen on the fixture's one added row) is the only
Fleet source. No Fleet action id for staging a hunk is known (no inventory
output was on hand), so none is bound.

| element | WEEP now | source |
|---|---|---|
| hunk checkbox | one per change (a run of changed rows), on its first row in the new numbers' column, the other rows of the change keeping their numbers; a deletion's empty new side carries it too. The ninth pass's 14 px checkbox (`git_tool::checkbox`), no new theme key | the form is Fleet's; one per change rather than one per row: settled by the M10 git pass (Fleet draws one per change, 14 px) |
| its state | checked when the index holds all of the change, indeterminate (the header's `–`) when part, empty when none: the change against HEAD set against git's `-U0` hunks HEAD→index and index→work tree. Where those have no hunk (git paired the rows otherwise, a binary file) the box shows and toggles the file, as before | estimate |
| a click | stages what of the change is unstaged (`git apply --cached --unidiff-zero` of those hunks), or unstages it when all is staged (`--reverse`); an untracked file's one change adds the file. git runs off the main thread, then the tab and the Git tool refresh | estimate |
| revert one change | `Repo::revert_hunk` (unstage, then `git apply --reverse` on disk) is built and tested; no control calls it | built in the view as Fleet does it, an edit of the document (M10 forms: diff-forms); `revert_hunk` stays in the library |
| tui skin | `[x]`, `[-]` or `[ ]` in place of the new side's number on the change's first row, clickable, in `text.secondary` | WEEP's own |

Looked at on WEEP's own screen (2026-12-01, Linux, a scratch repository
with a file of four changes, one of them a pure deletion, an untracked file
and a deleted one; the index read with `git diff --cached` after each
click): one checkbox per change on its first row in the new numbers'
column, the deletion's on its empty new side; a click staged that change
alone (`@@ -3 +3 @@` only, then the two added lines as `@@ -20,0 +21,2 @@`)
and showed it checked; the staged line edited again on disk showed the
change half staged; a click on a fully staged change unstaged it; in the
tui skin `[x]`, `[-]` and `[ ]`, the deletion staged from its mark, and an
untracked file's one change added the file (`A  new.txt`).

Two defects showed and are fixed. The file's own checkbox (the card's
header, the Git tool's row and their headers) showed a file with some
changes staged as checked, and a click on it unstaged everything; it now
shows the file half staged and a click stages the rest
(`StatusEntry::unstaged` and `fully_staged`, `CheckState::of`); a click
on it then stages the whole file and the card stays open. And a new or
deleted file's card counted the empty row after its final newline as a
change ("+2" and an empty added row 2 with its own number for a one-line
file); a file on one side only now has no such row (`diff_view::phantoms`).

Not looked at: a rename, CRLF, a binary file, the History tool's diff.

## M9 skeleton: the Rust tools' empty tools (built 2026-12-01, no Fleet pass)

Fleet has none of M9's surfaces (`docs/rust-tools.md`), so nothing here was or can be
measured against it. The skeleton adds seven tools that open as the measured empty tool
(`empty_state.rs`, twenty-fourth pass) and no new size: `metrics` is unchanged. Estimates,
all WEEP's own:

- The tools' names and their place in the chooser's alphabetical list: Call Hierarchy,
  Cargo, Coverage, Disassembly, Memory, Parallel Stacks, Tests.
- Their icons, WEEP's drawings on the 16-unit grid (`assets/icons/weep`: `tests`,
  `hierarchy`, `cargo`, `coverage`, `memory`, `disassembly`, `stacks`), shown at 24 px in
  the empty tool as the Breakpoints ring and the bug are.
- Their empty-state titles and descriptions, and the tui glyphs (`✓ ≡ ◆ ▌ ▒ ≣ ╦`, each
  checked to be in the bundled JetBrains Mono).
- The panel each opens in (`workbench::tool_side`): Tests, Memory and Disassembly below,
  by the run tools; Call Hierarchy, Cargo, Coverage and Parallel Stacks on the right, by
  the Debug tool. Once open, a tool stays in the panel the user put it in, as M8's do.
- The titles of the 22 new actions in Go to Action ("Jump to Tests Tool" after batch 13's
  "Jump to X Tool"; "Show Comparison Failure" for Fleet's own
  `run/test/show-comparison-failure`, whose title in Fleet is unprobed).
- The status bar's linter item (drawn only once the lsp lane has something to say): plain
  status text left of the line ending in the Fleet skin, a ` text ` segment before the
  others in the tui skin. Not seen yet: nothing sets it.

Looked at on a virtual X display (Mesa's software Vulkan, 1300x820, dark theme) in both
skins: every tool opens from its Go to Action row as the empty tool. In the tui skin, four
tools in the right panel overflow its tab row, which does not scroll (as before M9).

## M9, the editor's annotations (built 2026-12-01, no Fleet pass)

Fleet draws none of these, so every form here is WEEP's own and an estimate
(`docs/rust-tools.md`, "Lane editor (phase 2)"; `editor/annotate.rs`, `editor/expansion.rs`).

- **Line-end notes**: the editor's font and size, regular weight, two cells after the row's
  last glyph and two cells apart, in the problem's underline colour (`problem.error`,
  `.warning.weak`, `.info` underline colours as text). Cut with `…`; not drawn
  under six cells of room. A warning's note is `terminal.ansiColors.foreground.ansiYellow`
  (M10 light pass, an estimate): Fleet's light `problem.warning` underline, `#CD984D`, is
  2.6:1 as text on the white island; the terminal's yellow is `#81712F` there (4.8:1) and
  `#FAD075` in dark, next to the underline's `#FACB66`.
- **Related spans**: an underline half as thick as a problem's (`PROBLEM_UNDERLINE / 2`,
  as `problem.info` already is), dotted on the tui grid.
- **Gutter marks**: WEEP's drawings `mark-implemented`, `mark-implementing`,
  `mark-recursive` (16-unit grid, 1 px strokes) in the run icon's 16 px box at
  `RUN_ICON_X`, in place of the line number; `icon.background.green` for the two
  implementation marks, `icon.background.blue` for recursion. Tui: `↓ ↑ ∞` (JetBrains Mono
  has no loop arrow).
- **Coverage stripes**: new sizes `COVERAGE_STRIPE_X = 57.33` and
  `COVERAGE_STRIPE_WIDTH = 2.67` (2 device px at 150 %, ending 2 px before the text at
  `GUTTER_WIDTH`; it moves right with the gutter when the line count widens it).
  `icon.background.green`, `.yellow`, `.red` for covered, partial, missed. Tui: the right
  third of the line-status cell.
- **Macro expansion popup**: the documentation popup's frame and sizes (`smart_popup_*`,
  `completion_gap_y`), a title row in `text.secondary`, a `popup.separator` line, the code
  in the editor's font at `smart_popup_line` a row; the words "Expansion of name!" and
  "1-13 of 44".
- **Settings rows**: "Show problems at line ends", "Show implementation and recursion marks
  in the gutter", "Show coverage in the gutter" (Editor, Appearance); "Run tests with",
  "Look up crates on crates.io" (Tools, Run and Debug).

Looked at on a virtual X display in both skins (dark; the gutter and the notes also light
and with soft wrap). M10 (2026-12-02): all five in light in both skins from the real lanes'
feeds, and the shared paths again in dark (`docs/rust-tools.md`, "Light-theme pass").

## M9: the Tests tool (built 2026-12-01, no Fleet pass)

Fleet has no test tool, so `test_tool.rs` is put together from measured pieces and adds no
size to `metrics`. What is reused: the tree's rows (`TREE_ROW_HEIGHT`, the inset and radius
of the wash, `TREE_INDENT` a level), the Debug tool's row padding and chevron gap, the
Breakpoints tool's title row (`BREAKPOINTS_TOP`, `BREAKPOINTS_HEADER`), the Debug tool's
toolbar buttons (`DEBUG_TOOLBAR_BUTTON`, `DEBUG_TOOLBAR_GAP`) and splitter
(`DEBUG_SPLITTER`, `DEBUG_SPLITTER_GAP`), the run tool's text, padding and wrap. Estimates,
all WEEP's own:

- The arrangement: counts and buttons in the title row, the splitter under it filling as
  tests end (`icon.green`, `icon.red` once a test failed), the tree on 40% of the width
  (`TREE_SHARE`, a ratio in `test_tool.rs`) and the output beside it; under 560 px at zoom 1
  (`STACK_BELOW`) the output goes under the tree, each on half the height.
- The states' marks: WEEP's check in `icon.green`, expui's `general/close` in `icon.red`
  (expui's filled status discs lose their marks in gpui's one-colour masks), `general/refresh`
  in `icon.blue` while running, `general/hide` ignored, WEEP's ring waiting, `run/stop`
  stopped, the last three in `icon.secondary`.
- The buttons' icons: `run/rerun`, the same in `icon.red` for the failed tests, `run/stop`,
  WEEP's arrows, WEEP's diff mark, `run/debug`.
- The words: `10 failed`, `5 passed`, `2 ignored`, `6 stopped`, `17 of 18 tests, 2.9 s`; a
  time as `12 ms`, `1.25 s`, `2 m 05 s`; "Not run yet", "Ignored: why", "No output".
- A single package's row is left out of the tree; everything starts unfolded; a finished run
  with failures selects the first failed test; a run does not take the focus.

Looked at on a virtual X display (1300x820, dark theme) in both skins with a workspace of two
packages and failing tests: a run from the Run & Debug popup, the line filling, Stop, the
console under the run's row, a test's panic, Enter jumping to the panic's line, Show
Comparison Failure as a diff tab, Rerun Failed Tests. Not seen: the narrow (stacked) form,
Debug from the tree (no lldb-dap on the display's PATH), the light theme. M10 (2026-12-02):
the tree, a panic and the comparison tab in light, both skins; nothing changed.

## M9: the Cargo tool, the Coverage tool, apply fix (built 2026-12-01, no Fleet pass)

Fleet has neither tool nor the fix, so the cargo lane's surfaces are put together from
measured pieces and add no size to `metrics`. Reused: the tree's rows (`TREE_ROW_HEIGHT`, the
wash's inset and radius, `TREE_INDENT` a level), the Debug tool's row padding and chevron gap
and section title, the Breakpoints tool's title row (`BREAKPOINTS_TOP`, `BREAKPOINTS_HEADER`,
`BREAKPOINTS_COUNT_GAP`), Git's 14.67 px check box, the run tool's 28 px buttons and text.
Estimates, all WEEP's own:

- Cargo tool: the header `Packages N` with Refresh (`run/rerun`) and `general/moreHorizontal`
  (the features' presets); packages with WEEP's cargo mark; target icons `nodes/module` lib,
  `nodes/function` proc-macro, WEEP's console bin, WEEP's Rust file example, WEEP's tests mark
  test, WEEP's stacks mark bench, `toolwindows/build` build script; WEEP's sliders for the
  Features group; Run (WEEP's gutter run icon) and Debug (`run/debug`) in `icon.green` at a
  target's right end, shown on hover and on the selected row, 20 px boxes; a locked feature's
  check box at half opacity, its name in `list.text.secondary`; the caveats in `text.tertiary`
  under the list; a lone package starts unfolded, the Features group folded.
- The words: "Packages", "Features 2 of 4 on", "example, needs extra", "listed by default, app
  depends on it", "Reading the workspace…", "cargo metadata failed", the menu's "Enable All
  Features", "Disable Default Features", "Reset Features to Cargo's Defaults", the target menu's
  "Run/Build/Test/Bench 'name'", "Debug 'name'", "Run Unit Tests", "Open Source File".
- Coverage tool: the header `Coverage` with the totals and Run (`run/rerun`) and Clear
  (`general/delete`); the numbers' columns 5 and 3.6 UI font sizes wide; the grades (80 % and up
  `text.positive`, under 50 % `text.dangerous`); the state line's words ("Running X under
  coverage…", "X, through cargo llvm-cov / -C instrument-coverage", "Tests failed; the table
  covers what ran."); the empty tool's "Coverage cannot run" with the reason and a "Run with
  Coverage" button; a row opens its file at the first missed line.
- Apply fix: a row `Apply fix: <help>` in `link` under the diagnostic (RustRover puts a chip at
  the end of the help line), `Fix applied: …` in `text.positive`, `Fix not applied: <why>` in
  `text.dangerous`; the header keeps the configured command line, without the
  `--message-format` WEEP adds.

Looked at on a virtual X display (1300x820, dark theme) in both skins with a two-package
workspace: the tree folded and unfolded, features ticked (settings and layout.json written),
the presets' menu, a target's Run and Debug on hover, a test target run (taken into the Tests
tool), a bin run with its warnings and fix rows, a fix applied to a closed file, a stale one
refused with its notification, one applied to an open document (dirty, the file untouched),
coverage of `cargo test --workspace` (the table; the editor lane's stripes showed in the tui
skin), coverage without llvm-cov (the empty tool's reason), a failed `cargo metadata`. Not
seen: the light theme, cargo-llvm-cov's route in the app (tested in `weep-cargo` only), a
caveat-free state after a reset, Debug actually started from the tool (no lldb-dap on the
display's PATH). M10 (2026-12-02): the Cargo tool with its check boxes, a bin run's fix row and
a coverage table with stripes in light, both skins; nothing changed.

## M9: Memory, Disassembly, Parallel Stacks, data breakpoints (built 2026-12-01, no Fleet pass)

Fleet's debugger has none of these (`docs/rust-tools.md`, "Lane dap"), so they are put
together from measured pieces and add no size to `metrics`. Reused: the run tool's output
text (`terminal_text`: the terminal's font size and line spacing) for the Memory and
Disassembly rows, `RUN_TOOL_PAD_X` for their side padding, the Breakpoints tool's title row
(`BREAKPOINTS_TOP`, `BREAKPOINTS_HEADER`) for the Memory field's row, the Debug tool's tree
rows (`TREE_ROW_HEIGHT`, inset and radius of the wash, `DEBUG_ROW_PAD`, `DEBUG_INDENT` a
level, the tui's two cells) for Parallel Stacks, the Breakpoints tool's rows, dot size and
check box for the data breakpoints. Estimates, all WEEP's own:

- **Memory**: the field 220 px wide at zoom 1 (`MEMORY_FIELD_WIDTH` in `memory_tool.rs`), its
  frame `input.border` on `input.background`, rounded 4; the caption "counter at 0x7FFF…"
  after it in `text.secondary`, a failure in `text.dangerous`. A row is `address  8 bytes  8
  bytes  ascii` in the mono font: the address in `line.number`, the ASCII column in
  `text.secondary`, a byte changed since the last stop in the `git.modified` text colour, an
  unreadable byte `??` in `text.disabled`. Pages of 1024 bytes, 2048 rows each way.
- **Disassembly**: `→ address  bytes (21 columns, cut)  instruction`; the frame's instruction
  on `debug.currentFrame`; source rows `main.rs:14  helper(&mut v);` in `text.secondary`; the
  bytes in `text.disabled`, a branch's `; symbol at file` comment in `text.secondary`. 40
  instructions before the frame's, 120 in all.
- **Parallel Stacks**: a group's head semibold (`Thread 1 "m9fx"`, `3 threads: 2, 3, 4`),
  its frames one level in, a child group one level further; `function  main.rs:23` with the
  place in `text.secondary`, library frames all in `text.secondary`; the selected frame on
  `list.background.selected`. Names lose their legacy `::h<hash>`.
- **Data breakpoints** (Breakpoints tool): a group "Data Breakpoints" and its count after the
  line breakpoints; the line breakpoint's 10 px dot made a square (radius 20 %), hollow when
  off, `breakpoint.unverified` when the adapter refused it; the access ("Write", "Read",
  "Read/Write") where a line breakpoint's folder is. Tui `■ □`. The Debug tool's row menu adds
  "Show in Memory" and "Add Data Breakpoint (Write | Read | Read/Write)"; the stop reads
  "Data breakpoint: counter (Write)" in the exception's place and colour.

Looked at on a virtual X display (1300x820, dark theme) in both skins in a real stopped
session (nixpkgs' lldb-dap 21.1.8): Show in Memory on a local, its bytes, then a resume to a
data breakpoint's stop with the changed bytes marked; the Disassembly tool at the stop and
after a frame picked in Parallel Stacks, an instruction step with the tool focused; Parallel
Stacks with four threads (main, and three workers merged then parted); the Breakpoints tool
with a line and a data breakpoint. Not seen: the light theme, an unreadable page on screen
(tested in code), the Memory tool's field used by hand.

M10 light pass (2026-12-02): the row tints above (`editor.lineNumber.default`,
`text.secondary`, `text.disabled`) had never shown in any theme: gpui blends a highlight's
colour over the text colour, and those keys are translucent, so they came out as
`text.primary`. Each is now laid over `island.background` before it is handed to the text
(`memory_tool::styled`, shared by the three tools). Seen after in light and dark, both skins,
with the data breakpoint's stop.

## Three-way diff, built without Fleet (2026-12-02, M10), then reworked to Fleet's form

First built from Fleet's data alone (the key `git.enable3WayDiffView`, the
`diff.conflict*` and `diff.*.resolved` text attributes, no action id for
any of it). The git probe lane then ran Fleet 1.48 headless on a stopped
merge and a stopped rebase; its notes and shots (`merge-01`..`merge-24`,
`rebase-01`..`rebase-04`, kept beside the probe's other shots) replaced
nearly every estimate of the first build. What WEEP does now, and where
each part comes from:

| element | WEEP now | source |
|---|---|---|
| the key | read, and without effect: a conflicted file's card is the three panes whatever it says, as in Fleet 1.48, which showed the same card with the key true and false. With it off WEEP therefore does nothing different (the first build kept the plain diff with markers then; that form is gone) | measured: merge-23, merge-24 |
| toolbar | the branch tag reads "Merging", in a rebase "Rebasing feature" (the branch being rebased); its menu is then one row, "Resolve Conflicts...". "Cherry-picking" and "Reverting" for those operations, and what the row opens (the Changed Files tab on the first conflicted file) | measured: merge-01, merge-13, rebase-03; the two other words and the row's target are estimates |
| Git tool, the field | holds the subject of the commit merged or replayed when the operation stops (Fleet's "Feature changes", not git's `MERGE_MSG`), unless something was typed | measured: merge-02, rebase-01 |
| Git tool, the buttons | "Continue" and "Abort" in Commit's place, "Skip" between them in a rebase, then the options button; Continue is disabled while a conflict is left (no fill, a 1 px `button.secondary.border.disabled` border, `button.secondary.text.disabled`). Each acts at once, no dialog: Continue commits a merge with the field's text (two parents) and continues a rebase, Abort undoes the operation | measured: merge-02, merge-17, merge-19, merge-22, rebase-01, rebase-04. The buttons' gap is the tool's own 8 (Fleet 8.5) |
| Git tool, the sections | "Resolve conflicts N" in the header's place with a 12 px `icon.background.red` circle and a white "!" before it and no checkbox; its rows: "!" in `icon.background.yellow`, the name in `editor.gitDiff.text.conflict`, no checkbox, one click opens the file's card; then "Changed files N" as a second header in the list. While a conflict is left no checkbox shows anywhere (the tool, the tab's header, the cards, the changes) | measured: merge-02, merge-03, merge-17 |
| the card's header | no checkbox (the icon stands in its place); the pencil and a secondary "Mark Resolved" in Revert's place, 109 wide; collapsed conflicted files the same on 42 px rows | measured: merge-03; the 109 and the icon's gap to the name are read off the shot, not in the notes |
| the panes' header | a 36 px `background.secondary` row under the 6 px strip; per pane a 22 px secondary button 7 in: "Accept '<ours>' ⌄", "Merge Simple Changes" (disabled, border only, when no simple change is left), "Accept '<theirs>' ⌄". The names are the stopped operation's: HEAD's branch and the branch merged; in a rebase the branch rebased onto and the branch rebased | measured: merge-03, rebase-02. For a cherry-pick or revert the right name is the commit's short id, and without an operation (a stash popped) "ours" and "theirs": estimates |
| the Accept menus | two rows under the button: "Accept All from 'main' And Mark As Resolved" and "Accept Non-Conflicting Changes from 'main'", the second disabled when that side has none | measured: merge-05, merge-06, merge-16. WEEP's menu is its ordinary menu at the button's bottom left corner (Fleet's is 1.5 lower and 0.5 left, and pushed left to stay in the window) |
| the panes | three, each a third of the card, 2 px rules in the window's colour between: ours, the result, theirs. 22 px rows; ours' text 6.5 in and its numbers right-aligned 16.5 from the pane's right edge; the result's and theirs' numbers right-aligned 35.33 in, text at 42 (Fleet 35.5 and 41.5 in the middle, about 31 and 37 on the right: "about" in the notes, so the two-pane diff's own constants stand). Rows are aligned: a pane with fewer lines in a change gets empty rows. Nothing folds | measured: merge-03 |
| the result | starts as the merge base's text (git's file with its markers is not shown and not read); the middle pane shows it | measured: merge-03, merge-09 |
| a change's washes | a conflict `diff.conflict` on the three panes; a change one side made alone `diff.modified` on that side and on the result; each a rect of radius 4 inset 6 from its pane's edges over that pane's own rows (an empty side is one empty washed row) | measured: merge-03, merge-10, merge-11 |
| the arrows | on a change's first row the number gives way to "»" (ours) or "«" (theirs), in `text.primary`, a 15 x 16 hover square centred 22 from the pane's inner edge; a click puts that side's lines in the result in place of the base's. A change with a result has no arrows (either side's) | measured: merge-04, merge-08. **Settled** (merge-editor lane, merge-25): after "»" the other arrow is gone, hovered too; Fleet has no "both" control, both sides are had by typing in the result. A conflict typed into keeps its wash and both arrows (merge-27) |
| a change with a result | no wash on the sides, a line at its top there (`diff.conflict.resolved`'s border colour; for a simple change `diff.modified.resolved`'s); **no wash on the result's rows** (what merge-08 showed blue was the focused caret's line, `#152639`; merge-25 has `#18191B` there); a 3 px `editor.gitDiff.background.modified` bar at the pane's left edge beside every result row that differs from the base, typed rows too (the result editor's line status, merge-25, merge-27) | measured: merge-08, merge-14, merge-25, merge-27. The line is 0.5 logical px in Fleet (1 device px at scale 2) and `MERGE_RESOLVED_LINE` is 0.5 here, whatever the display rounds it to; the simple change's line colour is an estimate |
| "Merge Simple Changes" | every change one side made alone goes into the result | measured: merge-14 |
| "Mark Resolved" | **settled by the merge-editor lane's second pass** (below, "M10 forms: merge-editor"): with nothing chosen (the result is the base's text) the work tree's file is added as git left it and nothing is written, for every kind; with anything chosen or typed the result is written as it is (a conflict nothing was accepted for keeps the base's lines) and added, an empty result as an empty file. The card becomes the two-pane diff against HEAD | measured: merge-12, merge-15, the merge-editor lane's `resolve-*` |
| the whole-file kinds | both added, deleted by us, deleted by them (and the rename kinds `AU`, `UA`, `DD`): one conflict over the file, the missing side one empty washed row with its arrow, the base in the middle (empty when there is none) | measured: merge-09, merge-10, merge-11; the rename kinds are estimates by the same rule |
| tui skin | three columns of cells with two rules joining the box; a row of `[ Accept 'main' ▾ ]`, `[ Merge Simple Changes ]`, `[ Accept 'feature' ▾ ]`; ours' numbers at its column's right edge; "»" and "«" in the number cells; a wash fills its column's cells (no inset, no rounding, no resolved line, no bar); `[ Open ] [ Mark Resolved ]` in the top edge; the Git tool has `[ Continue ] [ Abort ]`, a "Resolve conflicts" section and no marks while a conflict is left | WEEP's own |

**The middle pane is an editor now** (M10 forms: merge-editor, below):
the earlier gap is closed, and so are the chips on the marker blocks of the
conflicted file opened in an editor (merge-20, merge-21).

**While the result and the file are two texts, nothing typed is overwritten
without a word** (WEEP's own rule, 2026-12-02; Fleet needs none, its result
pane being the editor). "Mark Resolved" and "Accept All from" first ask
whether the work tree's file is still what git's merge left
(`weep_git::Repo::work_untouched`: `git merge-file` run again on the three
stages and compared, line endings and the markers' labels aside; in doubt
the answer is "typed in"). Then (`weep_git::mark_plan`): an untouched file
takes the card's result, as in Fleet; a file edited by hand, with nothing
chosen in the card and no marker left, is itself the result and is added as
it is; a file edited by hand that still has a marker, or one edited by hand
while the card holds choices too, is not written at all, and a notification
says so and what to do. "Accept All from" a side refuses a hand-edited file
the same way. The card's result is also kept beside the repository
(`.git/weep/result-<base>-<ours>-<theirs>`, written with every choice,
removed when the file is resolved), so closing the tab or WEEP loses
nothing. Seen on WEEP's screen: a file resolved by hand was added with its
hand text, a file with a hand edit and a choice in the card was left
untouched under the notification, and a second WEEP showed the first one's
choice.

Also not built: a rename
followed across the three stages; Fleet's defect of a second "Failed to
merge" toast after Continue (not a form to copy).

The merge is WEEP's (`weep_git::merge3`: a diff3 by lines over the index's
three stages; a conflict is the whole region both sides changed, no longer
narrowed). Whether Fleet cuts every file exactly where WEEP does was not
compared; on the probe's `main.rs` (two conflicts, one change each side
alone) Fleet's shot shows the regions a diff3 gives.

### The fixture

`tools`-free, as a snippet (the probe lane's own is `make-conflicts.py`
beside its notes). **The identity goes in the repository's own config**:
Continue commits with it, in Fleet and in WEEP.

```sh
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_EDITOR=true
git init -q -b trunk; git config core.autocrlf false; git config commit.gpgsign false
git config user.name Probe; git config user.email probe@example.com
printf '[package]\nname = "probe"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\nserde = "1.0"\nanyhow = "1.0"\n\n[features]\ndefault = []\nextra = []\n\n[profile.release]\nopt-level = 3\nlto = false\ndebug = false\nstrip = false\n' > both.toml
printf 'one\ntwo\nthree\n' > other.txt; printf 'plain\n' > clean.txt
printf 'kept\nchanged by us\n' > deleted-by-them.txt; printf 'kept\nchanged by them\n' > deleted-by-us.txt
printf '\000\001base' > blob.bin
git add -A; git commit -q -m base

git checkout -q -b feature                                 # theirs
sed -i 's/version = "0.1.0"/version = "0.3.0"/; s/anyhow = "1.0"/anyhow = "1.0"\nthiserror = "2"/; s/lto = false/lto = "fat"/; s/strip = false/strip = "symbols"/' both.toml
printf 'one\nTWO theirs\nthree\n' > other.txt; printf 'plain\nfeature line\n' > clean.txt
git rm -q deleted-by-them.txt; printf 'kept\nCHANGED by them\n' > deleted-by-us.txt
printf 'shared\nTHEIRS\n' > added.txt; printf '\000\001theirs' > blob.bin
git add -A; git commit -q -m "Feature changes"

git checkout -q trunk                                      # ours
sed -i 's/version = "0.1.0"/version = "0.2.0"/; s/edition = "2021"/edition = "2024"/; s/lto = false/lto = "thin"/' both.toml
printf 'one\nTWO ours\nthree\n' > other.txt
printf 'kept\nCHANGED by us\n' > deleted-by-them.txt; git rm -q deleted-by-us.txt
printf 'shared\nOURS\n' > added.txt; printf '\000\001ours' > blob.bin
git add -A; git commit -q -m "Trunk changes"

git merge feature        # stops: UU both.toml other.txt blob.bin, AA added.txt, UD, DU, M clean.txt
# for a rebase instead: git checkout -q feature; git rebase trunk
```

`both.toml` has two conflicts (the version with the edition; `lto`) and two
changes of theirs alone (`thiserror` added, `strip` changed).

### What a Fleet shot would still settle

- A cherry-pick and a revert stopped on a conflict: the tag's text, the
  buttons, the right pane's name (`git cherry-pick feature` on the fixture
  before the merge; `git revert` of a commit the next one touched).
- The tag's "Resolve Conflicts...": click it with the Changed Files tab
  closed and shoot what opens.
- ~~"Mark Resolved" on a deleted-by-them file after "«"~~ settled: an empty file is
  written and added, not the deletion (merge-editor lane, `resolve-g07`).
- A simple change accepted, zoomed: the colour of the line at its top.
- A conflict whose two sides share lines in the middle (both rewrite a
  function, keeping its last line): whether Fleet shows one conflict or two.
- `core.autocrlf` on: what "Mark Resolved" writes (WEEP writes the index's
  LF text and adds it).

## Create New Branch, built without Fleet (2026-12-02, M10), then reworked to Fleet's form

The git probe lane's shots `branch-01`..`branch-11` settled the prompt and
the menu.

| element | WEEP now | source |
|---|---|---|
| the ids | `git/new-branch` for the row, `git/branches` for the menu | the git plugin's `documentation.yaml`; no chord in Fleet's keymap |
| the tag's menu | "Create New Branch..." with a + icon; the current branch first with "●", then the other local branches by name, each with "↑n ↓m" ("↑0 ↓0" without an upstream too); then "Remote Branches ›": "Fetch", a separator, the remote branches (a click checks out the local branch of that name) | measured: branch-02, branch-03, branch-08. Not built: the submenu's Search field, `origin/HEAD`'s row, the counts in secondary text (they are part of the label), the row's "⋮" button and its "Checkout 'feature'" tooltip (branch-10), Fleet's 205 px width (the menu sizes to its rows) |
| checkout from the menu | at once; a toast with the green check: "Checked out feature successfully" over git's line "Switched to branch 'feature'" | measured: branch-11 |
| the prompt | under the toolbar, 679 wide, 64.67 from the top (Fleet 64.5; `PROMPT_WIDTH` is now 679 for every prompt, the notes calling it "like Fleet's other prompts"); a bold title "Create branch and checkout" 16.5 in; the 28 px field 7.5 in with the focus border and outline, placeholder "Enter branch name"; under it "Branch will be created from 'main'" in secondary text; 123 tall | measured: branch-04 |
| a name that exists | Enter keeps the prompt open and adds a row: a 12 px `icon.background.red` circle with a white "!" 9.5 in and "Branch 'feature' already exists" in primary text; the prompt is then 4 taller. Nothing is checked while typing | measured: branch-05, branch-09 |
| a name git would refuse | not refused: made into one git takes, each run of forbidden characters and each `..` becoming one `_` ("bad name.." makes `bad_name_`), then created | measured: branch-06, branch-07, for that one name; `weep_git::sanitize_branch_name`'s other rules (a leading `-`, `.lock`, a trailing `/`, `@{`) are estimates, each tested against `git check-ref-format --branch` |
| what it makes | a branch from the current one, checked out (`git checkout -b`), the work tree's changes carried along; the toast "Checked out f successfully" over "Switched to a new branch 'f'"; the tag follows | measured: branch-07 |
| an empty field | Enter keeps the prompt open (the error row repeats the placeholder) | estimate, not shot |
| what git still refuses | a notification "Cannot create branch" with git's sentence | WEEP's |
| `git/branches` | the same menu under the toolbar's middle | estimate |
| tui skin | the prompt's box with the hint as a row under the field and the error as a row with a red `!` | WEEP's own |

What a Fleet shot would still settle: Enter on an empty field; the "⋮"
button's menu (the notes could not open it); the Search field's behaviour;
a name of only forbidden characters.

## M10 pass: Smart Mode (2026-12-02, Linux, headless, 2 device px per logical px)

Fleet 1.48.261 with Smart Mode on (`xprobe.py --trust`, its own rust-analyzer
2025-01-28, proc macros off for the run) beside WEEP (rust-analyzer 2026-06-01)
on virtual displays, the fixture's `src/main.rs` and, for the run icons and code
vision, the fixture with three files more (a `src/lib.rs` with a doctest, a
trait with two impls, a test module with a nested one, a `harness = false`
bench, and `rust-analyzer.lens.references.*` on in `.fleet/settings.json`;
`tools/fleet-probe/fixture-tests.py` adds them). The `smart` scene now runs to its end
on both. Fleet's shots are in the session's `fleet-shots/smart-probe/`. Values
in logical px.

Two things about Fleet's server colour every row below: it does not resolve the
standard library of this machine's toolchain (the hint on `for i` reads
`<Range<i32> as IntoIterator>::Item`, as on the Mac), and both servers warn
"Variable `None` should have snake_case name" at 34:9, which is the warning the
problem rows use. WEEP's server did not always send it: it was there in the first
session and missing in the scene's three runs 45 to 60 s after the window, so the
scene's WEEP shots of the quick fixes and the problem card are empty.

| surface | Fleet | WEEP before → now |
|---|---|---|
| Jump to, the card | the Goto frame, 211 tall (border at 64 and 275), title in `text.bright`, the field's box 108 to 136, placeholder "line : col"; under the field a body with one line in its middle (ink 204 to 214.5, centred on x 640) in `text.tertiary`: "Go to line:column in \`main.rs\` from 1 to 37" (`jump0-81.png`); with no file open "Open a file to go to a line" | the card ended 10 under the field, placeholder "Line:Column", title in the popup's text colour → the same body and words (`JUMP_TO_*`), border 64.5 and 275, field 109 to 137, the line's ink 204 to 214.5 as Fleet's (`smart-weep-jump-to.png`); "Open a file…" is not built (WEEP opens no card without an editor) |
| Jump to, a bad value | nothing while it is typed; after Enter the hint gives way to a 13 px disc and, 9.5 after it, "12:x doesn't match the (+/-)line:(+/-)column pattern", both in the text's colour, centred; it stays as the text is changed; Escape closes the card (`jerr-81.png`, `smart-fleet-jump-to-error.png`). With no file: "Can't perform 'go to line' — no active file or editor" | a red dot and red words under the field, as typed → Fleet's form and rule (`jump_to.rs`) |
| Jump to, Enter too soon | Enter within about half a second of the last typed char reads the value as it was before: a good "29:23" gives "doesn't match…" with no value named, and the card keeps the error. This is what derailed the thirteenth pass's run, not a stray space | (WEEP reads the field at Enter) |
| Jump to and history | `back` after a jump returns to the caret's place before it (37:1 after "99:999", which clamps to the last line): `goto/line` is recorded | not recorded (open) |
| go to declaration | the caret at the name's start (25:13 from 29:23), the line centred, no flash; `back` returns | the same |
| go to declaration on the declaration | the usages panel, as find usages (`declondecl-81.png`) | nothing → the usages (`workspace/smart.rs`, `goto_definition`) |
| several declarations | not reached: rust-analyzer gave one target wherever asked | WEEP's `list_popup` stays an estimate |
| find usages | the fifteenth pass's inline panel, here too: "Usages 6 in 1 file", the file row with its count, the rows with the matched word washed, the preview with its footer and cross; an "open in tool" mark at the right end of the list's header; Escape closes it | the same panel; the mark is still not drawn (open) |
| code vision, two lenses | "2 implementations \| 2 references": 10 between the two texts' ink, in its middle a 1 px rule in `editor.interline.separator` (`#3F4042` drawn), 12 tall from 6 under the row's top (`lib-81.png`) | 12 apart, no rule → 9 between advances and the rule (`CODE_VISION_GAP`, `CODE_VISION_SEPARATOR_*`); not seen on WEEP's screen (its server was not made to send two lenses) |
| code vision, hover and click | the hovered lens in `editor.interline.text.hovered` (`#4B8DEC`); a click opens the usages panel titled "Implementations 2 in 1 file", its rows the impls' first lines without a wash (the match is the whole block, which the preview washes) (`lens-click-81.png`) | the same panel and title; WEEP washes the whole row's text (open, small) |
| inlay hints, look | the editor's face and size in italic, in `editor.interline.text.default` (`#68696A` on the editor), no background | `text.secondary` (`#909192`) → `editor.interline.text.default` |
| inlay hints, gaps | a type hint starts 4 px after the name (`second : i32`: the name's cell ends at 578.9, the colon's ink starts at 584.5 where a cell would put it at 580.5) and the text after it follows 0.5 later than a cell would; a parameter hint starts in its cell and the argument follows a space and 4.5 px after it (`tests-81.png`, line 37) | whole cells, none of the 4 px → Fleet's gaps in pixels ("M10 forms: inlay-forms") |
| inlay hints, hover | nothing in 2.5 s over a type hint or a parameter hint; clickable parts not tried | tooltips where the server sends them (M9); unchanged |
| inline rename, how it opens | F2 sent by xdotool did nothing in Fleet (nor did F9); "Rename Symbol... F2" from Actions opened it | |
| inline rename, the look | the name itself in the text, selected (`rename.selectOnRename`), in a frame: 1 px in `editor.rename.current`'s border colour around the name's cells and the row's height (1 px outside the cells at the sides, on the row's edges above and below), 2 px of halo outside it (`#253347` on the line), the line in the unfocused current-line wash `#28292B`. After the line's end, 8 from its last char, a pill 18 tall with round ends: 1 px `editor.renamePostline.border`, `editor.renamePostline.background`, "Renaming 'index'" in `.description.text` 8 in, "3 usages" in `.usages.text`, a 12 px settings mark (889 to 1053 for that text). The other occurrences keep the word-under-caret wash (`#363739`), not `editor.rename.entries` (`rename-open-81.png`) | a field over the name with a 1 px frame, the others in `editor.rename.entries` green → the halo (`RENAME_HALO`) and the others in the occurrence wash, neither seen on WEEP's screen (xdotool's F2 reaches neither editor, and opened from Actions the field showed no frame in the shot); the frame is still 1 px taller than the row at each end; the pill is not built (open) |
| inline rename, typing | the text itself is edited: the line moves over, the frame follows the new name, the pill stays, the other occurrences keep the old name until Enter, which renames them all at once (the changed lines get their gutter marks); a name inside a macro's arguments stayed (proc macros off) | the field covers what follows and the line does not move (open: Fleet edits in place, a rebuild of `editor/rename.rs`) |
| inline rename, Escape | with the name still selected the first Escape only drops the selection; the next ends the rename. After typing, one Escape ends it and the typed text stays, the others untouched | one Escape closes the field and nothing is changed (open, with the row above) |
| `rename.autoRenameOnTyping` | typing into a declaration's name without the action started nothing in 2.5 s, with the key at its default; what it does is still unknown for a server-backed language | not built; unchanged |
| run icons in Rust sources | the green triangle on the test module's `mod` line, on each test's `fn` line (not the attribute's), on a nested module, on an ignored test, and for the doctest on the doc comment's first line: where WEEP has them (`tests-81.png`, `lib-81.png`). Hover: "Run 'test tests::adds' Ctrl+Shift+R". Click: "Run 'test tests::adds'" Ctrl+Shift+R, "Debug 'test tests::adds'" Alt+Shift+R, "Shift+Click on icon to Run, Alt+Click to Debug"; a module is 'test-mod tests' (`ticon-menu-81.png`) | the same places, names, menu and hint: settled. The bench's icon and a file that is a test module were not looked at |
| quick fixes (Alt+Enter) | (stepped by hand; in the scene's runs the popup did not open on Fleet) a card under the caret's row: a header with the warning's mark and its message in semibold, a rule, the fixes as rows (the first selected: "Rename to none", "Import \`core::option::Option::None\`", "Add braces to arm expression"), a footer strip "Preview fix Ctrl+P", and under the card a second one with the fixed line ("34 none => eprintln!…", the changed word washed) (`quickfix-popup-81.png`) | a context menu of the server's actions → Fleet's card with the header, the rows, the footer and the preview ("M10 forms: problems-forms") |
| `show-quick-fixes-preview` | the footer's Ctrl+P; the preview card was already shown when the popup opened. Not in the Actions list | built: Ctrl+P while the popup is open toggles the preview |
| problem card, expanded | the row at the caret in the warning's colours with its border, the message wrapped over two lines, `:34` at the right, and the first fix as a split button ("Rename to none", a chevron for the rest) (`widget2.png`, `smart-fleet-problem-card.png`) | the message on one line cut with `…` and "No fixes available" (WEEP's server attaches no fix to this warning); a fix is a link row → the wrapping and the split button ("M10 forms: problems-forms") |
| hover over a warning | nothing in 2.5 s (the problems-forms pass found the card after 4 s with `hover`: the scene's pointer had not settled) | Fleet's card ("M10 forms: problems-forms") |
| Smart Mode popup | a card under the lightning: "Smart Mode is on", "Analyzes code to provide completion, error detection, fixes, and refactorings", a "Disable" button (focused); the lightning is a filled bolt in the enabled colour, and a filled button under the card (`card-81.png`) | the same card and words (`w-card.png`); WEEP's idle bolt is an outline |
| `complete-statement` | "Complete Statement" Ctrl+Shift+Enter; in a Rust file it answers with a tooltip "Completion failed" under the caret | not built: nothing to take for Rust → built from the syntax tree ("Ported leftovers: smart-port") |
| `go-to-next\|prev-history-item` | no action named "History Item" in the Actions list with an editor focused: not an editor action | not built; what the items are stays unknown |
| completion popup | none within 6 s of `index.` on a new line (the thirteenth pass's measurements stand) | |

Platform notes: Fleet's lightning is at x 997 here (its window buttons follow
it), WEEP's at 1134; the `smart` scene has `weep_linux` steps for that.

### The debugger (M8) on this machine

Fleet's Rust debugger is not here. "Debug 'test tests::adds'" built the test
(a run tab "test tests::adds" with `cargo test --package probe-fixture --lib
--message-format=json-diagnostic-rendered-ansi --no-run`) and then failed:
"LLDB Debugger could not be downloaded nor it was found in
~/.cache/JetBrains/Fleet/debug_server/rust-debugger". Fleet wants
`rust-debugger-2023-02-13.tar.zst` from
`plugins.jetbrains.com/fleet-parts/rust-debugger/linux_x64/`; the user's cache
has no `debug_server` folder and the probes run offline, so whether it can
still be had was not tried. Quick evaluate, the breakpoint properties and the
twenty-third pass's estimates stay as they are (the Mac passes are their only
Fleet source).

## M10 forms: Smart Mode (2026-12-02, Linux, headless)

What the Smart Mode pass left "not seen" or open, looked at again on WEEP's
screen beside Fleet's shots (the session's `fleet-shots/smart-probe/`; WEEP's
in the lane's scratch folder). Values in logical px.

| what | Fleet | WEEP, seen |
|---|---|---|
| rename frame | halo 2 px outside the row at both ends (372 to 374 and 396 to 398 for the row 374 to 396, `#1B293D` on the editor), the 1 px border on the row's first and last pixel rows, the selection between; at the sides the border 1 px outside the name's cells with the halo beyond (`rename-open-81.png`) | the same structure (`v-rename.png`: halo 411 to 413, border 413 to 414, fill, border 434 to 435, halo 435 to 437 for the row 413 to 435; sides 528.5 halo, 530.5 border). Two corrections after the first look: the frame was 1 px taller than the row at each end (`RENAME_OUTSET` now at the sides only), and the selection hid the border above and below (the line is painted again over it). The last pass's "no frame in the shot" was not a defect: the action is "Rename Symbol..." in Fleet's Actions list and was "Rename..." in WEEP's, so the probe's typed title found nothing; WEEP's title is now Fleet's |
| other occurrences in a rename | the word-under-caret wash `#363739` | `#363739` (`q1.png`, row 469) |
| code vision, two lenses | ink 447.5 to 527, rule 531.5 to 532.5, ink from 537; the rule 324 to 336 (`lib-81.png`) | ink 447.5 to 526, rule 530.5 to 531.5 (`#404142`), ink from 536, the rule 324 to 336 (`q4.png`; WEEP's text is 1 px narrower, the gaps are Fleet's 4.5, 1, 4.5). WEEP's server sends the second lens with `rust-analyzer.lens.references.*` in WEEP's settings.json |
| code vision click | rows of an "Implementations" panel plain when the match is the whole block | plain (`usages.rs`, `row_is_washed`, tested; `v-lens.png`); a word in a line keeps its wash |
| inlay hints' colour | `#68696A` | `#69696B` (`q3.png`: `editor.interline.text.default` over the editor, one step of rounding) |
| lightning, Smart Mode on | a filled bolt in the enabled colour (`smart-fleet-main.png`); an outline while off | filled while on or starting (`weep/lightning-filled`, the outer contour of the expui bolt: Fleet's own bolt is squatter, its shape is not copied), the outline while off or failed (`v-lib.png`) |
| Jump to with no file | the card with "Open a file to go to a line" in the body; Enter on a good value: "Can't perform 'go to line' — no active file or editor" after the disc; a bad value is named as with a file | the same card and words (`v-nofile.png`, `v-nofile-err.png`; `jump_to.rs`, `answer`, tested) |
| `goto/line` and `back` | `back` returns from a jump | recorded in the navigation history: 37:15, `back`, 1:1 (`v-j1.png`, `v-back.png`) |
| Jump to in the tui skin and the light theme | | looked at: the tui card shows the error after Enter under its rule (`v-jump-err-tui.png`), the light card has the body, the hint and the disc in the theme's colours (`v-jump-err-light.png`) |

Function keys: xdotool, asked for the keysym `F2`, held Alt for it on these
displays, so neither editor ever got a plain F2 or F9 in the earlier pass.
`xprobe.py` sends F1 to F12 by keycode now; F2 opens the rename in both
(`v-f2-81.png`, `v-f2-181.png`).

Still open after this lane, none of it started:

- **The inline rename in Fleet's form** (built by the rename-forms lane: "M10 forms:
  rename"). It can be had without giving up what
  the field was chosen for, by making the rename a tracked range in the
  buffer instead of a field: the name's range follows the buffer's edit log
  as a view's selections do, typing is the editor's own (so wrapping, hints,
  carets, clicks and the input method need nothing new), the frame and the
  pill are drawn from that range, the other occurrences' ranges follow the
  same log, the rename ends when a caret leaves the range or an edit lands
  outside it, and Enter first puts the old name back (so the text is again
  the one `prepareRename` was asked about), asks the server with the typed
  name and applies its edit, the three as one undo step. That is a rebuild
  of `editor/rename.rs`, `editor/name_edit.rs` and
  `workspace/smart/rename.rs` with new drawing in the editor's element; this
  lane did not have the room left to build and verify it in both skins, and
  a half form was not shipped. The snippets lane's `weep_text::Session` is
  snippet-shaped (tabstops, instances, mirrors) and is not in this lane's
  tree; what the rename needs of it is only the range-through-the-edit-log
  step. Fleet's measurements for the frame, the pill and Escape's two steps
  are in "M10 pass: Smart Mode".
- **Inlay hints' gaps in pixels**: built by the inlay-forms lane ("M10 forms:
  inlay-forms").
- **The usages panel's "open in tool" mark**: Fleet's click on it was not
  probed (which tool opens), so nothing was drawn.

## M10 forms: rename (2026-12-02, Linux, headless)

The inline rename rebuilt in Fleet's form: the name is edited in the text itself
(`weep_text::Rename`, `editor/rename.rs`, `workspace/smart/rename.rs`; the field and
`editor/name_edit.rs` are gone). Fleet 1.48 on display 97 (`--trust`), WEEP on 197, the
fixture's `src/main.rs`; Fleet's new shots are in the session's `fleet-shots/rename-forms/`,
WEEP's in `rename-forms-lane/` (`v2-*.png` Fleet skin, dark; `vtl-*.png` tui skin, light).
Values in logical px.

What Fleet does, seen (the rows the earlier passes left open):

| what | Fleet | WEEP now |
|---|---|---|
| typing | the text itself is edited, the line moves over; the other occurrences keep the old name and the word-under-caret wash until Enter; the pill keeps the old name (`rename-pill-at-edge.png`) | the same (`v2-typed.png`) |
| the server meanwhile | the hints of the lines that use the name stay while a new name is typed (`auto-rename-on-typing-true.png`, line 27 keeps `k:` `v:`) and go once the rename ends with it (`auto-rename-escape-keeps-text.png`): the typed name reaches the server only then | the document's changes are held back from the server while the rename runs, and nothing is asked about the file; they are sent when it ends (`v2-esc2.png`: the same hints go) |
| Escape | with the name selected, the first drops the selection (the caret at the name's end, the frame stays: `rename-escape-1-drops-selection.png`), the next ends it (`rename-escape-2-ends.png`); after typing, one Escape ends it and **the typed text stays** (`auto-rename-escape-keeps-text.png`) | the same (`v2-esc1.png`, `v2-esc2.png`). The previous lane's design had Escape restore the old name; Fleet keeps the text, and WEEP follows Fleet: the typed name is then an ordinary edit (dirty, sent, undone by one undo) |
| Enter | every occurrence renamed at once, the caret at the new name's end (25:19); **one undo** brings the old name back everywhere (`auto-rename-enter.png`, `auto-rename-one-undo.png`) | the rename's own typing is undone (the text is again the one `prepareRename` was asked about, under the same server version: nothing is sent), the server asked with the typed name, its edit applied: one undo step (`weep_text::rename` tests; seen on screen: one Ctrl+Z gave `index` back on all five lines) |
| the caret keys | Home goes to the name's start, End to its end, Left at the start and Right at the end stay, Down stays (`rename-home-name-start.png`, `rename-end-key-name-end.png`, `rename-down-stays.png`) | the caret keys stop at the name's ends; Up, Down, Page Up/Down, Tab, Shift+Tab, the new-line keys and adding carets do nothing |
| a click | inside the name moves the caret; outside ends the rename, the typed text kept (`rename-click-outside-ends.png`, `rename-click-outside-keeps-typed.png`) | the same (`v2-click-out.png`); so does any caret or edit outside the name, an undo past its start, the focus leaving the editor, another tab or split |
| F2 during a rename | nothing | nothing |
| the pill's settings mark | opens the Settings tab at its General page (`rename-pill-mark-opens-settings.png`); no tooltip in 1.5 s | opens the Settings tab (`open-settings`), which ends the rename |
| the pill at the window's edge | not moved: cut off at the editor's edge (`rename-pill-at-edge.png`) | the same (`v2-edge.png`) |
| a wrapped line | the line is not wrapped again while the rename runs (it runs past the edge, the pill out of view), and wraps once it ends (`rename-no-rewrap.png`, `rename-ended-rewraps.png`) | the line wraps as it is typed and the pill follows the line's last row (a difference, kept: freezing the wrap would need a second layout) |
| `rename.selectOnRename: false` | the caret stays where it was in the name (`rename-select-off-caret-stays.png`), typed text goes there | the same |
| the line's wash | the unfocused current-line wash `#28292B` while the rename runs | the same (`v2-open.png`) |
| `rename.autoRenameOnTyping` | unset: typing into a declaration's name starts nothing (`auto-rename-default-off.png`; Settings has no row for it, `settings-rename-search.png`). `true`: typing into a declaration's name (at its end or inside it) starts a rename at once, the pill reading "Auto renaming 'index'"; typing into a usage starts none (`auto-rename-not-at-usage.png`); deleting back to the old name keeps it open | not built (off in Fleet unless set; it needs the server to say a name is a declaration before the first typed char is applied) |

The pill, measured on `smart-probe/rename-open-81.png` (row 374 to 396) and WEEP's
`v2-open.png` (row 622.5 to 644.5, WEEP's text 2.5 left of Fleet's on this line, so
WEEP's x below are shifted by 2.5):

| edge | Fleet | WEEP |
|---|---|---|
| top, bottom | 376.5, 393.5 (17 tall, 2.5 under the row's top) | 625, 642 (2.5 under 622.5) |
| left | 889 (4 after the `;`'s cell, 6.5 after its ink) | 889 |
| "Renaming 'index'" ink | 897.5 to 979.5 | 897.5 to 980 |
| "3 usages" ink | 985 to 1028 | 985 to 1029 ("4 usages": WEEP's server counts the `index` in `println!`) |
| settings mark ink | about 1033.5 to 1046 | 1034.5 to 1044.5 (the expui `settings.svg`, not Fleet's own) |
| right end | 1054.5 | 1054.5 |
| frame | halo 372 to 374, border 374 to 375 ... 395 to 396, halo to 398 | halo 620.5 to 622.5, border 622.5 to 623.5 ... 643.5 to 644.5, halo to 646.5 |

Constants: `RENAME_PILL_GAP` 4, `RENAME_PILL_HEIGHT` 17, `RENAME_PILL_PAD` 8,
`RENAME_PILL_PAD_END` 9, `RENAME_PILL_TEXT_GAP` 4, `RENAME_PILL_ICON` 12 (measured);
`RENAME_PILL_FONT` 10.3 in the UI face (fitted to the description's width, an estimate of
Fleet's size). Estimates: "1 usage" for one (not seen), the pill's look on a light theme and
in the tui skin (`vtl-edge.png`: cells after a one-cell gap), what Fleet does when a server
edit or a reload arrives during a rename (WEEP: a server's edit to the file is refused as
stale while the name is held back; an edit outside the name ends the rename).

Saves: autosave passes by a document while a rename runs in it; a save of it (Ctrl+S, the
closing dialogs, format on save) ends the rename first with the typed text kept and sent, so
what is written and formatted is the text the server has. Not compared with Fleet.

Not done in this lane: **inlay hints' gaps in pixels**, since built by the inlay-forms
lane ("M10 forms: inlay-forms").

## M10 forms: inlay-forms (2026-12-02, Linux, headless)

Inlay hints spaced by Fleet's pixels instead of whole cells. Fleet 1.48 on display 100
(`--trust`), WEEP on 200, on the fixture with `fixture-tests.py` and a module of every hint
kind rust-analyzer sends by default appended to `src/lib.rs` (a method chain over four
lines, a closure, a const generic, a line of thirteen nested calls, a 34-line module for its
closing brace; the lane's `add-hints.py`). Fleet's shots are in the session's
`fleet-shots/inlay-forms/`, WEEP's in `inlay-forms-lane/`. Values in logical px; the cell is
7.8 (JetBrains Mono at 13).

What Fleet's rust-analyzer (2025-01-28) sends, asked directly over its pipes: types
`: i32` (kind 1, no padding), chains `Chain` (kind 1, padding left), parameters `by:` (kind
2, padding right), a const generic's `N:` (kind 2, padding right), a closing brace's
`mod hints` (no kind, padding left; only past 25 lines), a closure's parameter `: i32`.
No lifetime, binding-mode, discriminant or adjustment hints with the defaults.

| what | Fleet (`hint-kinds.png`, `tests-81.png`) | WEEP now |
|---|---|---|
| a type's gap | the hint starts 4 to 4.5 after the name's cell, the code after it 4.5 to 5 later than cells would put it (`second : i32`, `c : Chain`, `x : i32`) | 4.25 before, 0.25 after (`INLAY_HINT_GAP_BEFORE`, `_AFTER`) |
| a parameter's gap | the name starts in its cell (no gap before); the argument follows the server's space and 4 to 4.5 more (13 on one line add 4.2 each on average) | 4.25 after (`INLAY_HINT_GAP_PARAMETER`) |
| a chain's type, a closing brace's name | drawn `: Chain`, `: mod hints`: the server's left padding is `: `, not a space, with the type's gap before it (at a line's end too) | the same (`hint_text`); a label with its own colon keeps a space |
| font | the editor's face and size in italic, glyphs 7.8 apart as the code's | unchanged |
| background, radius | none | unchanged |
| a click | anywhere on a hint, its gap included, is the caret before the hint (`click-type-hint.png`: 73:14 drawn right after `x`; `click-parameter-hint.png`: 73:23 drawn right after `(`, before `value:`); the code's halves as usual | the same |
| the caret at a hint | before all hints at its char, a type's gap too: after `x` in `x : i32`, after `(` in `(value: 1` | the same; it was after a parameter's name before |
| Left and Right | a hint is no stop: from after `x`, Right goes before `=`; End stops before a line's last hint (`end-before-chain-hint.png`) | the same |
| a selection | Shift+Left from before `=` over the hint: the hint washed with the text (`select-across-type-hint.png`) | the same |
| soft wrap | the line breaks anywhere and the next rows are indented to the line's code; a parameter's name goes to the next row with its argument (`hints-soft-wrap.png`) | the hint as Fleet's; WEEP's rows break after a blank and are not indented (the wrap's form, not the hints', left as it is) |

On screen, WEEP against Fleet's shots at the same lines (the lane's `pairs.py`: each glyph's
ink left edge, paired in order): `tests-81.png` line 37 against WEEP's (`w-37.png`) within 0.5
on all 34 glyphs; `hint-kinds.png` lines 65 to 73 and 88 (247 glyphs) within 0.5 but for three
at 1.0 (the ends of line 71 and one of line 72's 81, where Fleet's per-hint gap wanders by a
device pixel). Clicks before, on and after both hint kinds (`s-w73.png`), Right and Shift+Left
across a type and a parameter's name, End before a chain's type, Up from a hinted line, a wrapped row with a
parameter's name at a row's start (`s-wr.png`), the rename's frame and pill on a hinted line
and while typing (`s-rn.png`), and a completion's snippet with its tabstops' frames as the
server's hints come in beside them (`s-sn1.png`) were looked at: each caret, frame, wash and
underline is on its glyphs. The light theme and the tui skin (whole cells and no gaps, the
`: ` form kept) were looked at too.

How it is carried: each gap is a char of the hint's text (a space, `inlay::PAD`), and once
the display line is shaped its glyph is made the gap's width (`inlay::pad_layout`; the
arithmetic is `pad_glyphs`, tested). Every x the element reads still comes from that one
shaped line, so the carets, selections, clicks and drags, occurrence and bracket boxes,
problems and their underlines, the snippet's and the rename's frames, the rename's pill, the
conflict washes and the line's end notes need nothing new. What counts cells counts a hint as
its chars without the pads plus the pads in cells (`LineHint::width`): the carets' goals for
Up, Down and added carets (to the nearest cell), the wrap (whole cells, so a row never runs
past its width), the indent guides and the code vision's indent. The tui skin has no gaps:
its hints stay whole cells.

Estimates: the gaps at other `editor.fontSize` values (zoomed, not scaled by the font: only
13 was shot), the `: ` form for another server's left-padded hints, the gaps of kinds Fleet's
server did not send here (lifetimes, binding modes, discriminants, adjustments), and where Up
and Down land when gaps make a caret fall between two cells.


## What the shots showed

- On KDE, Fleet keeps the desktop's own title bar; the first row Fleet draws
  is the toolbar. WEEP does the same (server-side decorations).
- Toolbar, left to right: logo (24 px), menu, panel-left, panel-bottom,
  panel-right, a 1 px separator, the tools grid, "add collaborator", the
  workspace name centred, then smart mode (lightning), run, search,
  notifications, settings.
- The Files island: a tab row "Files · Search · Git · History · +", a root
  row with the folder's name on a selected-row background, then rows with a
  chevron for folders and a file-type icon for files. A folder holding one
  folder shows as `outer / workflows` with the slash in the tertiary text
  colour (Fleet's compact folders).
- The editor island: tabs with a file-type icon, the name and a close
  cross; the selected tab has the `tab.*.selectedFocused` background and
  border. Line numbers right-aligned in a 60 px gutter, the current line
  washed across gutter and text, a 2 px caret, a thin scrollbar at the
  right edge, and a green "no problems" badge in the top-right corner.
- The status bar: the file's path as `a / b / c` breadcrumbs on the left,
  then `line:col`, encoding and language on the right.

## What this does not settle

Interaction details (hover timings, drag thresholds, what double-click does
in the tree), the light theme's rendering, and anything behind a dialog.
The Windows pass answered the zoom 1.0 question and gave the harness that
runs a scene against both editors; the rest is a scene file each (batches
2–12 in `docs/probe-plan.md`).

## M9: the lsp lane's surfaces (built 2026-12-02, no Fleet pass)

Fleet has no linter item, gutter marks of this kind or call hierarchy tool, so all of this
is WEEP's own and an estimate. No new size constant: the Call Hierarchy tool's rows are the
Breakpoints and Debug tools' tree rows (`tree_row_height`, `tree_row_inset`,
`tree_row_radius`, `debug_row_pad`, `debug_indent`, `debug_chevron_gap`, `icon_size`), its
header the Breakpoints tool's (`breakpoints_header`, `breakpoints_top`, `panel_pad_x`,
`debug_section_pad_x`); the tui rows indent two cells a level as the Debug tool's. The
linter item is the status bar's text item; its menu is `menu.rs`'s. Estimates: the
header's "Show Callees"/"Show Callers" text button (`[Callees]` in the tui skin), the
secondary `file:line`, `N calls`, `loading…` texts, the crate name cut at 24 chars, the
marks' 400 ms delay, at most 4 requests out and 300 per file. M10 (2026-12-02): the linter
item and menu, the marks and Call Hierarchy seen in light, both skins; nothing changed.

## M10: toolchains (built 2026-12-02, no Fleet pass)

Fleet's `toolchains` key and `select-toolchain` action, built for Rust (`weep-toolchain`,
`weep-settings::toolchains`, `workspace/toolchains.rs`) without seeing Fleet's.

### What Fleet's data says

- **The key.** `tools/fleet-probe/out/settings.txt:416` lists `toolchains`;
  `documentation.yaml.md:997` (from `fleet.frontend.resources-1.48.261.jar ::
  documentation.yaml`) documents it as "Enable toolchains for the folder or its subfolders".
  No other data gives its value's form or default.
- **The action.** `actions.txt:323` and `actions-documented.txt:181` list `select-toolchain`;
  `documentation.yaml.md:853-855` (from `fleet.plugins.toolchain.frontend-1.48.261.jar ::
  documentation.yaml`): "Show a selector for the toolchain in the current context". No keymap
  in `out/keymaps/` binds it.
- **The neighbours** (WEEP builds none): `python.interpreters` "List of the python
  interpreters installed on your local machine", `nodejs.interpreters` "Node.js
  interpreters", `java.runtimes` "List of JDKs/JREs homes on the local machine",
  `php.interpreters` "List of the manually configured PHP interpreters", `xcode.runtimes`
  "List of the Xcode installations available on your local machine" (lists of what is
  installed, per language), and `java.terminal.addJavaToolchain` "Add workspace java runtime
  binaries to 'PATH' environment variable and set properly 'JAVA_HOME'" (the workspace's
  toolchain reaches the terminal only through a key of the language's own). WEEP's choice is
  a separate entry per kind, so a list of installed interpreters under a language's key can
  sit beside it; the terminal is left alone, as Rust has no such key.
- **The toolchain plugin** (`lib/app/code-cache/*/fleet.plugins.toolchain.{frontend,common,
  workspace,protocol}-1.48.261.jar` in the unpacked distribution). Its only data files are
  the `documentation.yaml` above and rhizomedb's entity lists. The jars' file listings (no
  class file opened) name the parts: the selector is a Goto provider
  (`ToolchainGotoProvider`, rows `ToolchainItem$SingleEntry` and `ToolchainItem$AddToolchain`:
  an "add" row); a toolchain is described by `ToolchainKind`, `ToolchainKey` and
  `ToolchainDescription` (all serialisable); it is bound by media type (`MediaTypeBindRule`,
  i.e. per language) or by configurator, per host or project root (`HostOrRoot`); a worker
  keeps a detected default and an override (`DefaultToolchainWorker`: `detectedToolchain`,
  `overriddenToolchain`); toolchains can come from a setting (`settingToolchainProvider`);
  and two notifications exist, a missing toolchain and an invalid toolchain setting.
- **Statistics metadata** (`fleet.reporting.fus.impl-1.48.261.jar :: BundledMetadata_FLT.json`):
  `toolchains` is among the settings whose values are recorded, checked by a rule of its own
  (`{util#fleet.settings.toolchains}`), so the value is structured, not an enum; there is a
  notification category `toolchains`, and a setting `python.show.interpreters.widget` (Python
  shows its interpreter in a widget, presumably the status bar's).
- **The user's Fleet** (`~/.config/JetBrains/Fleet/settings.json`, `localStorage/`): no
  `toolchains` value anywhere.

### What the forms probe saw (Fleet 1.48 on Linux, 2026-12-02)

The forms probe lane ran Fleet headless (`scratchpad/fleet-shots/forms-probe/toolchains.md`,
shots `toolchains-*.png` beside it; logical px at scale 2). WEEP took from it:

- **Fleet has no Rust toolchain.** With Smart Mode on for Rust, no Rust toolchain shows
  anywhere: the Settings tool's workspace Toolchains section lists TypeScript and Node.js only
  (`toolchains-settings-workspace-full.png`), the status bar of `main.rs` has no toolchain
  item, Go to Action has no `select-toolchain` row (`toolchains-actions-no-match.png`), and
  Fleet's log binds toolchains for Node.js and npm alone. **The Rust row, and with it every
  word of it, is WEEP's own**, made in Node.js's form.
- **The status item** (`toolchains-statusbar-tooltip.png`, `toolchains-popup-node.png`): at
  the status bar's right end, after the language ("JavaScript Node.js 24.22.3"); tooltip
  "Select Node.js Interpreter..."; a click opens the selector (its only door: no chord, no
  Go to Action row). WEEP: "Rust 1.95.0", "Select Rust Toolchain...", at the right end in
  both skins.
- **The selector** (`toolchains-popup-node.png`, `toolchains-popup-add-row-selected.png`):
  the Goto frame, x 300 to 980 (680 wide), top 64; title "Toolchains" (bold) with a back
  arrow button at the right; a search field (27 px inside its focus ring) that filters; rows
  at a 26 px pitch with a 24 px wash inset 7.5: row 1 "Add Node.js Interpreter..." with a
  right-aligned "Edit in settings.json" in `link.text.default`; then each toolchain: a
  check mark on the current one, "Node.js 24.22.3" and its path in `text.secondary`. The
  current row is selected first; Up reaches the add row; no download row. WEEP draws it in
  `toolchain_popup.rs` with the Run & Debug popup's measured pieces on the Goto
  measurements (`goto_width` 680, `goto_top`, `goto_row_pitch` 26, `goto_row_height` 24,
  `popup_row_pad_x`), the check `weep/check` in the row's text colour at `icon_size`; WEEP's
  rows read "Rust 1.100.0" with the path of the toolchain's `cargo`.
- **"Add Node.js Interpreter..."** opens Fleet's own file chooser
  (`toolchains-add-interpreter-file-chooser.png`). WEEP has no file chooser: "Add Rust
  Toolchain..." asks for the folder in the prompt under the toolbar ("Add Toolchain", WEEP's
  title), adds the toolchain found there (`bin/cargo` or `bin/rustc`) and chooses it.
- **"Edit in settings.json"** in the selector opens the *global* file with
  `"nodejs.interpreters": []` (the kind's list of interpreters); the Settings page's "Add
  toolchain" link opens the *workspace* `.fleet/settings.json` with `"toolchains": []`, the
  caret in the brackets (`toolchains-settings-add-toolchain-edit-json.png`). Rust has no
  interpreters key, so WEEP's link does the second: the workspace file with the
  `toolchains` key present, the caret in its brackets.
- **Choosing writes nothing** to either settings file; Fleet keeps the binding in its
  workspace entity store (`localStorage/<host>/workspace/db.1.48.0.json`,
  `ProvidedToolchainsEntity`). WEEP has no such store, so it keeps its entry
  (`[{"kind": "rust", "key": ...}]`) in the workspace's `.fleet/settings.json`, the file
  Fleet's own link names for the key. **The entry's shape stays WEEP's estimate**, and
  writing it on a choice is WEEP's departure.
- **The Settings tool** has a workspace-scope Toolchains section ("Add toolchain" with the
  link, a group per kind with a dropdown "Node.js 24.22.3 Auto-Detected"); the Global scope
  has none. Not built: WEEP's Settings view shows the Global scope only and its link opens
  the global file, so `settings_schema.rs` cannot carry a workspace-only section until the
  view has a workspace scope.

### What WEEP built (and saw on display `:84`)

- **The resolver and the choice**, unchanged from the first pass: with a Rust file in the
  workspace the item shows `Rust 1.95.0` (nixpkgs' cargo on PATH); choosing the rustup
  folder's `Rust 1.100.0` wrote the workspace entry, restarted rust-analyzer with `CARGO`,
  `RUSTC`, `RUSTUP_TOOLCHAIN` and `PATH` of 1.100 (its proc-macro server then from 1.100,
  `ps`), a `cargo` run row printed `cargo 1.100.0`; choosing the detected one again took the
  entry out (and the file, when it held nothing else). The choice applies at the next open
  before the first server starts; a chosen key not on the machine shows `Rust: not found`
  and a notification; a workspace with no Rust file shows no item, starts nothing, writes
  nothing.
- **The selector in Fleet's form**, both skins and the light theme: "Toolchains", the
  field (typing "rustup" left the add row and the 1.100 row), "Add Rust Toolchain..." with
  "Edit in settings.json" (it opened `.fleet/settings.json` with `"toolchains": []` and the
  caret in the brackets), the rows with the check on the one in use. Adding nixpkgs'
  `rustc-wrapper-1.95.0` folder through the prompt wrote it as the entry and checked it.
  In the tui skin: a box titled "Toolchains", the `›` field, a rule, then the rows with a
  `✓` cell, the path dim, the link in the link colour at the add row's end.

No new size or colour: everything above is an existing metric or theme key.

### Estimates, and the Fleet shot that settles each

| Estimate | Fleet steps that settle it |
|---|---|
| Any Rust toolchain at all, and its words ("Rust 1.95.0", "Select Rust Toolchain...", "Add Rust Toolchain...") | A Fleet with rustup installed (the probe machine has none): open a cargo workspace, look at `main.rs`'s status bar and the Settings tool's workspace Toolchains section |
| The entry's shape `[{"kind": "rust", "key": ...}]`, and writing it on a choice (Fleet writes nothing; it keeps the binding in its workspace store) | None can settle it: Fleet stores no choice in settings. What Fleet accepts inside `"toolchains": []` (its completion offers nothing) would need a hand-written entry tried in Fleet and the workspace store read back |
| The selector's back-arrow button (not drawn) | Click it in Fleet's selector and shoot what it opens |
| The add row asking for a folder in WEEP's prompt, titled "Add Toolchain" (Fleet: its file chooser) | None: WEEP has no file chooser by decision |
| The link opening the workspace file with `toolchains` (Fleet's selector link opens the global file with the kind's interpreters key) | Settled for Node.js; a Rust form would need a Fleet that lists Rust |
| The context: the active file's kind, else the first present; "No toolchains" notification where none is present | Click the Node.js item with `Cargo.toml` active in a workspace that has a `.js` file |
| The notification for a missing chosen toolchain ("Toolchain not found", WEEP's words; Fleet has an invalid-setting notification) | Put an unknown interpreter into `nodejs.interpreters`, reopen, shoot the toast |
| A choice restarts the language server | `ps -ef --forest` under Fleet's backend before and after choosing another Node.js |
| What a choice sets (`CARGO`, `RUSTC`, `RUSTUP_TOOLCHAIN`, `PATH`) | `/proc/<pid>/environ` of a run Fleet starts before and after choosing another Node.js (for `PATH`) |
| A `rust-toolchain.toml` pin that is not installed as a row "not installed" with the line that installs it (rule 4) | WEEP's own; Fleet shows no download row |
| The versions asked of the toolchains only once Smart Mode is on or the selector opens (rule 4) | WEEP's own rule |

## Local history and banners (M10, the history lane; built 2026-12-02)

First read from Fleet 1.48.261's data only; then the forms probe ran Fleet headless on Linux
(2026-12-02; its notes `snapshots.md` and `banners.md` with their shots, in the session's
`fleet-shots/forms-probe/` scratch folder) and settled what follows under "What the forms
probe saw". Sources: the unpacked distribution
(`/nix/store/…-fleet-1.48.261-unpacked/lib/app/code-cache/*/`: jar entries other than
classes read as data, class files listed by name only, never opened), the probe's
inventory (`tools/fleet-probe/out/`: `actions.txt`, `actions-documented.txt`,
`documentation.yaml.md`, `settings.txt`, `theme-colors.txt`, `themes/`, `plugins.txt`) and the
user's own Fleet folders (read only).

### Local history: what the data says

- **Ids.** `local-history/make-snapshot` ("Creates a new snapshot in a Local History"),
  `new-snapshots-tool` ("Opens snapshots tool to inspect the local history snapshots"),
  `jump-to-snapshots-tool`: `fleet.plugins.localHistory.frontend-1.48.261.jar`'s
  `documentation.yaml`. None has a chord in Fleet's keymaps. **No setting** names local
  history or snapshots (`settings.txt`, every `documentation.yaml`).
- **Store.** The plugin's class names: `GitLocalHistory` (`fromPath`,
  `ensureShadowBranchExists`, `snapshot`, `restore`), `GitCli` (`run`, `writeObject`),
  `GitTreeNode` (`mktree`, `patchTree`), `GitStatusLine` (`FileChanged`, `FileMoved`),
  `GitLocalHistorySnapshotResult` = `Success | NoUnsavedChanges | Conflict`. So Fleet keeps
  snapshots as commits on a shadow branch made with the `git` binary: a snapshot is the whole
  workspace's tree, the previous tree patched with what changed, open documents written as
  objects. Scope: **the workspace**, not a file. Taking one when nothing changed makes none.
- **Tool.** `LocalHistoryCommitList` (its rows have `menuItems` and are fetched as they come
  into view), `LocalHistoryCommitPresentation`, `RestoreActionButton`,
  `localHistoryFilePlaque`, `LocalHistoryTabEntity`: the tool is a commit list like the
  History tool's, a row shows its files as plaques and has a restore button and a menu, and
  a snapshot opens in a tab. `RestoreDialogEntity`, `RevertDialogKt.FilesToRevert` /
  `FileItem`, `RestoreDialogType`: a restore asks first in a dialog listing the files.
  `LocalHistoryRevertHandler`: the restore itself ("revert" in the plugin's names).
- **Automatic snapshots.** Only the AI plugin takes them (`fleet.plugins.ai.frontend`:
  `localHistory.AiEditSnapshot`, `makeAiEditSnapshotIfPossible`, `AiChatRestoreState`). No
  name or setting points at a snapshot on save, on a change on disk or before a git revert,
  so WEEP takes none of those.
- **The user's Fleet folders.** No snapshot anywhere: nothing local-history-like in
  `~/.config/JetBrains/Fleet/localStorage` (its entity stores name no local-history entity)
  or `~/.cache/JetBrains/Fleet` (`log/fleet.log` never mentions it), and no shadow ref in the
  workspaces Fleet opened (the WEEP repository has heads, remotes and tags only). The store's
  location and the branch's name stay unknown.

### Local history: what WEEP built

- `weep-history` (new crate, no gpui, 17 tests): a store per workspace under
  `<WEEP config>/local-history/workspaces/<root flattened>/`: `index.json` (the root and
  every snapshot: id, time, zone offset, label, changed and removed files, file count),
  `<id>/tree.json` (every file with the snapshot holding its bytes, size, mtime) and
  `<id>/files/…` (the bytes this snapshot saw first). Unchanged files are stored once; a file
  whose size and mtime match is not read again; deleting a snapshot hands its bytes to the
  next one using them and recounts that one's changes; `prune` keeps the newest. The walk is
  the Files tool's (`.gitignore`, `files.exclude`, never the repository folder) with
  `.gitignore` honoured outside a repository too; files past
  `localBigFileMinimumThreshold` are left out. Open documents' unsaved text is taken in
  place of the disk's. The copies `make-snapshot` wrote before M10
  (`local-history/<file flattened>/<time>-<name>`) stay where they are, unlisted.
- `local-history/make-snapshot` takes a workspace snapshot; nothing changed answers "No
  changes since the last snapshot" (Fleet's `NoUnsavedChanges`).
- The Snapshots tool (`snapshots_tool.rs`, `workspace/snapshots.rs`; both Fleet ids): the
  History tool's commit rows (`git_commit_*`), the changed files as the first line, the time
  as the second in Fleet's commit date form (`18:00 Dec 31, 2025`), newest first; a click
  opens the snapshot against the workspace in the diff view (one card per differing file,
  the active file's first); the selected row's Restore button; the menu Show Changes,
  Restore..., Delete...; Delete on the keyboard. Restore asks in the confirm dialog with the
  files listed, takes a "Before restore" snapshot (WEEP's own, so a file restored on disk can
  be had back), then writes each file through its open editor as one undo step (the smallest
  replacement, `minimal_edit`) or on disk; files added since are left. Delete asks in the
  confirm dialog (dangerous). Empty: Fleet's empty tool with a Make Snapshot button.

### Banners: what the data says

- **Keys.** 16 `banner.*` colours (`theme-colors.txt`): `banner.text`,
  `banner.background.{info,dangerous,warning,positive,ai,inline}`,
  `banner.border.{info,dangerous,warning,positive,ai}`, `banner.inline.{background,border,text}`,
  `banner.secondary.background.error`. `banner.background.inline` and
  `banner.inline.background` are equal in the dark themes (`LightTint_9`) and differ in the
  light (`DarkTint_9` against `DarkTint_6`).
- **Component.** `fleet.compose.theme`: `components.banner.Banner`, `BannerStyle`,
  `BannerShape`, `InlineBanner`. The devkit Gallery's page `Banners.kt`
  (`fleet.noria.ui.examples-1.48.261.jar`, `noria/ui/examples/originalSources/`, a source
  file shipped as data) shows the form: `BannerStyle` = `PRIMARY, DANGEROUS, WARNING,
  POSITIVE, AI`; a floating banner has a large shadow in `BannerShape`, `text`, an optional
  `icon`, `showCloseButton`, and `actions`: a plain `Button` and the style's own
  (`PrimaryButton`, `DangerousButton`, `WarningButton`, `AcceptButton`, the AI button style),
  or `Link`s; the text may carry a link; there is a min and a max width. `InlineBanner` has
  text, icon and actions and wraps a long text. The page's spacing: 20 between examples, the
  variations' labels 76 wide and 24 from the banner.
- **Uses.** Classes named for banners are all elsewhere: the AI plugin's licensing and
  connection errors (`AiInlineBanners`, `ConnectionErrorBanner`), the authentication plugin's
  `InlineBanner`s, Compose previews (`mercury`'s `ComposePreviewBanners`), and the welcome
  screen's `CustomizeFleetBanner` and `RecruitBanner` in `fleet.supervisor`
  (`ff.customizeFleetBannerAlwaysVisible` and `ff.recruitBannerVisible` are their feature
  flags). WEEP has none of these.
- **Editor messages are not banners.** "File has been changed on disk" is an editor
  notification (`fleet.frontend.editor.components.EditorNotificationEntity`,
  `SimpleEditorNotificationEntity`, `fleet.frontend.ui.editor.EditorNotificationView`), and
  the seventh pass measured it as a popup-coloured pill: that stays as built
  (`Workspace::render_banner`). A big file opens in its own view
  (`fleet.frontend.layout.BigFileViewEntity`), not under a banner. Missing toolchains and
  failed backends are **notifications** (`SharedMissingToolchainNotificationPayloadEntity`,
  `PythonMissingToolchainExecutableNotificationPayload`,
  `DownloadBackendNotificationPayloadEntity`, `SharedBackendNotificationPayload`), so M11's
  missing server or adapter belongs in a notification with actions, not a banner. Nothing
  names a read-only or deleted-file banner. Notifications and banners do not share a form
  (the same Gallery's `Toasts.kt` is another component).

### Banners: what WEEP built

- `banner.rs`: the component, both kinds, the five styles, icon, close cross, buttons and
  links; its colours read once with the theme (`Theme::banner`). The bundled themes gained
  the `button.{dangerous,warning,positive,ai}.*` keys the styled buttons need (Fleet's
  values; `make-weep-themes.py`'s prefixes extended, nothing else in the files changed).
- No editor surface uses it, since Fleet's data gives none that WEEP has. It shows in Fleet's
  devkit **Gallery tool** (`jump-to-gallery-tool`, `new-gallery-tool`;
  `fleet.plugins.devkit.frontend`'s documentation.yaml), whose Banners page WEEP draws with
  the page's three examples (`gallery_tool.rs`), in the bottom panel.

### What the forms probe saw

- **The Snapshots tool cannot be reached in 1.48.** Go to Action lists none of the three ids,
  Goto's Tools tab has no Snapshots tool, and the ids bound to chords in the user keymap
  (accepted by Fleet's resolved keymap) do nothing when pressed: no tool, no toast, no log
  line. No local-history store appeared on disk after edits and saves, so Fleet takes no
  snapshots by itself either (`snapshots.md`). WEEP's Snapshots tool therefore stands as
  **WEEP's own design** under Fleet's ids: its rows, place, empty state, menu, restore dialog
  and delete are WEEP's, built on the History tool's measured rows; none of it has a Fleet
  shot to compare with, and none can be had.
- **No `banner.*` band showed in any file state** (`banners.md`): the changed-on-disk pill
  again (374 x 34, 4.7 under the tab row, as built), a Trust dialog, toasts and
  notifications. The two `ff.*Banner*` flags showed nothing either. Banners stay as above.
- What Fleet shows instead, built in M10 (`file_states.rs`, `editor/read_only.rs`):
  - **A file deleted on disk while open**: the tab's title is struck through, nothing else;
    the text stays editable (`banners-none-deleted-on-disk-tab-struck.png`). WEEP's disk poll
    marks the document gone (`Document::check_file`) and the tab draws its title with
    `line_through` in both skins; it is plain again once the file is back. Measured: nothing
    but the line. Estimate: the line's 1 px (gpui's) against Fleet's, which looks 1 px at
    scale 2.
  - **Typing into a read-only file** (`chmod 444`): a popup-coloured card under the caret's
    line with a lock and "Read-only file. Changes cannot be made.", until the caret moves
    (`banners-none-readonly-hint.png`). Measured on the shot (logical px): its left edge on
    the text column's start, its top on the caret line's bottom, 40 tall with the 1 px
    `popup.border`, `popup.background`, the lock's 16 px box 11 in from the border, the text
    (`text.primary`, the UI font) 4 after it, 16 after the text, corners about 4.5
    (`metrics::READ_ONLY_HINT_*`). WEEP's card on display :85: left on the text column,
    top on the line's bottom, 40 tall, 304 wide against Fleet's 302.5 (the text's own
    width). Every edit through the editor is refused (`EditorView::edit`); a save of a
    read-only document without edits writes nothing. Estimates: the shadow (the popup's),
    the lock's colour (`icon.primary`), which files count as read-only (no write bit set;
    a file owned by someone else and not writable is not caught), the poll noticing a
    `chmod` within a second.
  - **A file past `localBigFileMinimumThreshold`** (63 MB): the editor area is an empty
    state, a red error circle, "The file is 60 MB and can take some time to open." and the
    links "Open in Dolphin" (focused, outlined) and "Open in associated application"; no link
    opens it anyway (`banners-none-big-file-empty-state.png`). This replaces WEEP's confirm
    dialog: the file is not read, its tab shows the empty state, "Open in <file manager>"
    reveals it (`cx.reveal_path`), the second link opens it with the system
    (`cx.open_with_system`). Measured (logical px, against the editor island): the circle 32
    across in `icon.background.red` (WEEP draws the 16 px `errorOutline` at 36), its top 63
    above the island's centre, the text's 20 px line 28 under the icon's box, the links' 20 px
    lines 8 under it, the focused link outlined 1 px in `border.focused`, links in
    `link.text.default`, the block centred across. WEEP on :85: the circle 63 above the
    centre, the outline's top 28 under it against 27 (±1), the text 306 wide against 309.5
    (font). Estimates: "60" for 63 000 000 bytes read as rounded mebibytes (flooring gives the
    same here), the file manager's name read from the desktop's default folder handler
    ("Dolphin" here; Finder, Explorer elsewhere), the tui forms.

### Estimates, and the Fleet shot that would settle each

Every size is made of measured pieces; no new metric constant (the file states' constants
above are measured). The Gallery's three spacings are the page's own numbers. The Snapshots
tool's rows below can no longer be settled: Fleet's tool is unreachable, so they are WEEP's
own.

| Estimate | Settled by | Steps in Fleet |
|---|---|---|
| The Snapshots tool's rows: the History tool's two-line commit rows, the dot, the changed files as the first line with `+N`, the time as the second | A shot of the tool with two snapshots | Open a folder, edit a file, Go to Action "Make Local History Snapshot"; edit again and make another; Go to Action "Jump to Snapshots Tool" |
| Where the tool opens (left panel), its tab's name "Snapshots" and icon | The same shot | As above |
| The empty state: "No snapshots", its description, the Make Snapshot button | A shot of the tool in a fresh workspace | Open an empty folder, Go to Action "Jump to Snapshots Tool" |
| The Restore button on the selected row only, as a secondary button | A shot with one row hovered and another selected | In the tool, hover one row, click another |
| The row menu: Show Changes, Restore..., Delete... | A shot of the menu | Right-click a row |
| A click opens the diff against the workspace (one card per file, the active file first); the tab's title "Snapshot <time>" | Shots after a click and a double click on a row | Click a row; then double-click one |
| The restore dialog: its title, the files as lines, Restore and Cancel; WEEP's "Before restore" snapshot | A shot of the dialog, then of the list after the restore | Click a row's restore button; confirm; look at the tool |
| Delete exists and asks in a dangerous dialog | A shot of the menu, then of what Delete does | Right-click a row; choose Delete if listed |
| The words after make-snapshot ("Snapshot saved", "No changes since the last snapshot") | A shot of the toast or status after each | Make a snapshot; make another with no edit between |
| `KEEP` = 100 snapshots, `MAX_FILES` = 20 000 files a snapshot (WEEP's own) | No Fleet shot: Fleet's shadow branch keeps everything | — |
| The banner's one-line height, paddings, gaps and 24 px buttons (the on-disk pill's), radius and shadow (the popup's), the close cross (16 px `closeSmall` in a 24 px box), the icon before the text | A shot of the Gallery's Banners page at zoom 1.0 | Go to Action "Jump to Gallery Tool" (the devkit plugin ships in 1.48 as `fleet.plugins.devkit.*`; if the action is missing it is internal-only), pick Banners; shoot "Floating Banners", "Inline Banners", "Banner Variations" |
| The plain button's colours (`button.secondary`, `banner.secondary.background.error` on a dangerous banner) and the icon's (`banner.text`) | The same shots, dark and light | As above, then Settings > Theme > Light |
| The inline banner's colour (`banner.inline.background`, not `banner.background.inline`) | The light theme's inline banner, where the two keys differ | As above in the light theme |
| The Gallery tool's place (bottom panel), its "Banners" title row and its section titles | The Gallery shot | As above |
| The tui forms of all of these | No Fleet shot (WEEP's own skin) | — |

## Snippets (M10, built 2026-12-02; Fleet seen by the forms probe the same day)

First built from Fleet's data alone; then the forms probe ran Fleet 1.48 on Linux
(`<scratchpad>/fleet-shots/forms-probe/snippets.md` with its `snippets-*.png` shots) and WEEP
was corrected to what it saw. "Fleet's data" below is the first pass; "What the forms probe
saw" the second.

### What Fleet's data says

- **Action ids** (`tools/fleet-probe/out/actions.txt`): `insert-snippet`,
  `editor/next-placeholder`, `editor/previous-placeholder`, `editor/activate-placeholder`,
  `editor/drop-placeholder`. Only `insert-snippet` is bound (`actions-bound.txt`); none of
  them has a description in `documentation.yaml`.
- **Chords** (`keymaps/`): `fleet.json` binds `insert-snippet` to `"key": "ctrl-n"` (every
  platform). The same file gives Ctrl+N to `new-file` (Cmd+N on macOS), to
  `debug/add-watch` (Cmd+N on macOS) and on macOS to `arrow-down`; Fleet resolves these by
  context. Other presets: `ij-classic` `cmd-j`, `vscode` `ctrl-n` (Windows, Linux),
  `visual-studio` `ctrl-K X` and `ctrl-K ctrl-X`, `eclipse` `shift-ctrl-alt-j` (Windows,
  Linux), `emacs` `ctrl-j`. The four placeholder ids have no chord in any preset.
- **The file format**: a `snippets/snippets.json` per language plugin, inside the jars of
  `/nix/store/…-fleet-1.48.261-unpacked/lib/app/code-cache/*/`:
  `fleet.plugins.rust.frontend :: fleet/plugins/rust/frontend/snippets/snippets.json`
  (9 snippets), `fleet.plugins.javascript.frontend :: …/snippets/snippets.json` (44),
  `fleet.plugins.kotlin.frontend :: …/snippets/snippets.json`. Each is an array of
  objects with exactly four fields: `prefixes` (an array), `body` (one string), `key` and
  `description`. The bodies are the TextMate snippet syntax VS Code and the LSP use: `$1`,
  `${1:text}`, `${1}`, `$0`, `${0}`, and once a variable in a placeholder
  (`${1:${TM_FILENAME_BASE}}`, javascript). Fleet's own files have no choice and no
  transform. Nothing of them is copied into WEEP.
- **The TextMate bundles** (`fleet.plugins.textmate.frontend ::
  fleet/plugins/textmate/frontend/bundles/*/package.json`) declare VS Code's
  `contributes.snippets`: `.code-snippets` files (an object keyed by the snippet's name,
  `prefix` a string or an array, `body` a string or an array of lines, `description`) for
  bat, coffeescript, c, cpp, csharp, fsharp, groovy, html, java, javascript, markdown,
  php, powershell, swift, typescript, vb, terraform, twig, asciidoc, and two `.tmSnippet`
  plists (kotlin). Whether Fleet loads them is not in its data.
- **Class names** (listed from the jars' indexes, never opened): `fleet.plugins.code.frontend
  :: fleet/frontend/code/snippets/` holds `TextmateSnippet`, `SnippetParser`, `Placeholder`,
  `Choice`, `Variable`, `TextMateVariable`, `TmVariableResolveKt`, `Transform`,
  `FormatString`, `PlaceholderJumping`, `AdvancementDirection`, `SnippetPopupEntity`,
  `SnippetPopupViewKt`, `SnippetPopupActionIds`, `SnippetBorder`, `SnippetWithPrefix`,
  `ExternalSnippetsProvider`, `LineIndentation`, `SnippetFormattingKt`; `fleet.common ::
  fleet/common/document/` has `SnippetPlacementUndoGroupKey` and
  `SnippetPlaceholderJumpUndoGroupKey`; `fleet.plugins.code.protocol ::
  fleet/protocol/code/snippets/` has `SnippetsApi` and `PlacementSnippet`. Read as names
  only: the full TextMate syntax (choices, variables, transforms), the insertion an undo
  group and the jumps their own, a popup of its own for `insert-snippet`, the tabstops
  drawn as a border, the indentation adjusted, snippets that also come by prefix.
- **Where a user's snippets live**: nowhere (the forms probe confirmed it: Fleet has no
  user snippet file). No `snippets` key in `settings.txt`, no file
  in the user's `~/.config/JetBrains/Fleet`.
- **Theme**: the `textAttributes` `snippet` (`border.color`: dark `Neutral_100`, light
  `DarkTint_18`, dark_purple `LightTint_50`) and `snippet.selected` (`Accent_100`;
  dark_purple `Violet`) are the tabstops' frames; WEEP's three bundled themes carry both.
  `weep-theme` now reads a text attribute's `border`. The colour keys `snippet.*`
  (`background`/`border` `.default`, `.positive`, `.dangerous`, `.ai`; `content.*`) and
  `snippetProgress.*` (`collapsed`/`expanded` with `.hovered` and `.pressed`,
  `focusBorder`, `focusOutline`, `content.*`) sit among the AI chat's keys and have `.ai`
  variants: by their names they are the chat's code blocks and progress cards, not the
  editor's tabstops (an estimate). WEEP uses neither group.
- **Settings**: `enableIndenter`'s description names "inserting a snippet" among the edits
  it indents after. `rust-analyzer.completion.snippets.custom` and
  `rust-analyzer.completion.callable.snippets` are rust-analyzer's own.

### What the forms probe saw (Fleet 1.48, Linux, 2026-12-02)

Measured; WEEP follows each row (shots named from `fleet-shots/forms-probe/`):

| element | Fleet | shot |
|---|---|---|
| `insert-snippet` | no list: it expands the snippet whose prefix ends at the caret, as Tab does; Go to Action shows "Insert Snippet" with the shortcut **Tab**, greyed out (disabled) when no prefix is before the caret | `snippets-action-row-disabled.png`, `snippets-action-enabled-after-prefix.png`, `snippets-rust-for-expanded-with-final-stop.png` |
| Ctrl+N with nothing to expand | nothing visible in Fleet | notes, "The headline" |
| where users meet snippets | rows of the completion popup, matched by prefix: the snippet's key as the label, its description after it (`consoleLog Displays a message in the console` for `clo`), also while Smart Mode is starting | `snippets-js-completion-snippet-rows.png` |
| user snippets | none: no file, no setting, no action edits them | `snippets-settings-search-none.png` |
| plain text | no snippets: `for` + Tab inserts a tab | `snippets-plaintext-for-tab-nothing.png` |
| the frames | the text attributes `snippet.selected` (active; its placeholder also selected) and `snippet` (the others): a 1 px line, square corners, the line's full height (22 px at 13 pt), the left edge 1 px left of the first glyph, the right at the last glyph's end; an empty tabstop and `$0` a hollow box one cell wide; boxes on consecutive lines touch; no wash | `snippets-rust-test-expanded.png` |
| `$0` | framed from the start; Tab from the last tabstop lands there and ends the session | `snippets-rust-for-expanded-with-final-stop.png` |
| Tab past the last tabstop (no `$0`) | ends the session, the caret stays where that tabstop was | `snippets-rust-tab-past-last-ends.png` |
| Shift+Tab | the previous tabstop, its text selected | `snippets-rust-shift-tab-back.png` |
| Escape | ends the session at once, the selection kept | `snippets-escape-ends-keeps-selection.png` |
| linked tabstops | every occurrence selected and edited live; the first framed as active, the mirror in `snippet`; the status bar reads "2 carets" | `snippets-js-linked-tabstops.png`, `snippets-js-linked-typed.png` |
| undo | back through the typed text, then the whole expansion in one step, back to the prefix | notes, "Keyboard" |
| server snippets | rust-analyzer's `insert(k, v)`: the same boxes, Tab to `v`, Tab again out after `)` | `snippets-ra-completion-accepted-insert.png` |
| `snippet.*`, `snippetProgress.*` colours | painted by nothing reached; the AI chat's cards by their names | notes |

### What WEEP builds

`weep_text::snippet` parses the syntax (tabstops, placeholders, nested placeholders,
choices, variables with defaults, transforms with `upcase`, `downcase`, `capitalize`,
`camelcase`, `pascalcase` and the conditionals) and expands it for a caret;
`weep_text::Session` keeps the tabstops on their text through edits;
`weep_text::prefix_before` finds the snippet prefix ending at the caret.
`weep_lsp::snippet::plain` runs on the same parser. `weep_settings::parse_snippets` reads
both file shapes. In the app (`editor/snippet.rs`):

- `insert-snippet` (Ctrl+N, Fleet's chord, in the editor's context) and Tab expand the
  snippet whose prefix ends at the caret (at every caret, when all have it), as one undo
  step back to the prefix. With no prefix, `insert-snippet` lets the chord go on to the next
  binding, so Ctrl+N is New File there as before (Fleet did nothing visible: a deliberate
  departure, kept so New File keeps its chord in an editor). Go to Action shows its shortcut
  as Tab, as Fleet does.
- Tab's order: the completion popup's item, then a session's next tabstop, then a prefix,
  then the indent.
- The file's snippets are completion rows (label the key, the description beside it,
  matched by the prefix), merged with a server's items, and alone where no server serves
  the file: on Ctrl+Space and after a typed word, as the server's popup comes. A row
  accepted runs a session, as a server's snippet item does.
- The snippets: WEEP's own small Rust and Markdown sets (`crates/weep/assets/snippets/`, in
  Fleet's shape, of WEEP's own writing), then the user's from `snippets/` in WEEP's config
  folder (WEEP's own: Fleet has none).
- WEEP's own `weep/insert-live-template` (no chord) keeps the list built first: the file's
  snippets in the Goto frame, titled "Insert Live Template" (the IDEs' Insert Live
  Template, which M12's common tools lists).
- The frames as measured (`SNIPPET_BORDER`, `SNIPPET_LEFT_OUTSET`); `$0` framed; the
  active frame on the current tabstop's first occurrence in each copy; several carets show
  "N carets" in the status bar in place of the line and column.

### Estimates left, and the Fleet shot that settles each

| element | WEEP (estimate) | Fleet shot and steps |
|---|---|---|
| Ctrl+N with nothing to expand | New File (Fleet: nothing visible) | the departure is on purpose; to compare, Linux, the caret at a blank line's start, Ctrl+N, then Ctrl+N with the Files tool focused |
| Go to Action's disabled row | drawn since the Actions list got disabled rows (below): greyed and last; whether Insert Snippet is among them follows the editor's listener, not the prefix | `snippets-action-row-disabled.png` gives the look (greyed text); needs a disabled row in the Goto panel |
| prefixes with spaces and word bounds | the longest prefix that ends at the caret; one starting with a word char must start a word | Rust `if let` + Tab; `xfor` + Tab |
| several carets | every caret gets its own copy when all have the prefix; each copy's first occurrence framed as active | two carets after `for` (Ctrl+Alt+Down), Tab, shot |
| the order of snippet rows among a server's | after the server's on equal scores, matched by prefix | Rust, Smart Mode on, type `for`, shot of the popup (does Fleet's own `for` row show?) |
| choices | the completion popup lists them; a pick goes to every occurrence | Markdown's fenced code block (bundled data has a choice): an `.md` file, its prefix, Tab, shot |
| variables | VS Code's list, date ones in UTC; an unknown name inserted as text | a `.js` file named `foo.js`, the snippet with `${1:${TM_FILENAME_BASE}}`, Tab |
| transforms | a mirror rewritten when the session leaves its tabstop | none in Fleet's data; stays an estimate |
| leaving by the caret | a caret outside the snippet's text ends the session | a `for` session, click below it, Tab: indent or jump |
| `editor/drop-placeholder` | ends the session as Escape; `editor/activate-placeholder` not bound | Go to Action in a session: "Drop Placeholder", then "Activate Placeholder" |
| undo of typing over a placeholder | its own step, the typing after it joins (WEEP's typing rule) | a `for` session, type `abc`, Ctrl+Z, shot |
| the mirror's one-cell padding | not drawn (the notes saw the mirror box keep a trailing empty cell) | `snippets-js-linked-typed.png` at full size |
| tui skin | strokes under the cells, an empty stop one cell wide | Fleet has no tui; WEEP's own form |

Colours: the fallbacks of `snippet_border` (`#7A7F86`) and `snippet_selected_border`
(`#2A7DEB`) are the values the probe measured for the two keys in Fleet Dark.

Looked at on WEEP's own screen (2026-12-02, Xvfb `:83`, a small cargo fixture with
rust-analyzer, and a Markdown file no server serves), after the correction:

- Ctrl+N at the end of a blank line: New File opened (no prefix).
- `newtype` typed: rust-analyzer's popup offered the snippet row `newtype  Newtype with a
  From impl…`; Escape, Tab: the snippet replaced the prefix, `Meters` selected in its three
  places, the first framed in `snippet.selected`, the rest, the `f64`s and the `$0` box in
  `snippet`, square and full height; the status bar read "3 carets".
- `Km` typed changed all three; Tab, Tab: through `f64` to `$0`, frames gone. Undo went
  back through the typing; the expansion itself is one step back to the prefix (tested).
- Go to Action "Insert Snippet": the row shows "Tab" at the right.
- `README.md` (no server): `lin` brought up `link  Link around the selection` alone; Enter
  inserted `[text](url)` with `text` selected and framed. The same in the tui skin, as
  strokes; the light theme in `DarkTint_18` and the accent.

Not looked at: a second view of the same file during a session, an input method composing,
zoom other than 1, a user's `snippets/` folder (the parser is tested on both shapes).

## M10 pass: Fleet's forms for snippets, toolchains, snapshots and banners (2026-12-02, Linux)

Fleet 1.48.261 under `xprobe.py` (displays 90 and 190, scale 2, `--trust` for Smart Mode),
probed for the three M10 feature lanes before they saw Fleet; no WEEP side. Shots and full
notes stay in scratch (`fleet-shots/forms-probe/{snippets,toolchains,snapshots,banners}.md`);
the names below are those shots'. Positions in logical px.

- **Snippets.** `insert-snippet` (Ctrl+N; Go to Action shows it as "Insert Snippet" with the
  hint "Tab") opens **no list**: it expands the snippet whose prefix ends at the caret and is
  disabled otherwise (`snippets-action-row-disabled`, `snippets-action-enabled-after-prefix`).
  Snippets are bundled per language (`fleet/plugins/rust/frontend/snippets/snippets.json`,
  TextMate `*.code-snippets`); plain text has none; no user snippet file or editing action
  exists, and the completion popup is where they are offered. Tabstops are painted with the
  **textAttributes** `snippet.selected` (1 px border `#2A7DEB`, the active one, its text
  selected with `editor.selection.focused`) and `snippet` (1 px border `#7A7F86`, the others
  and the empty `$0`, a one-cell box), each box the line's full height (22 at 13 pt), square,
  no fill (`snippets-rust-test-expanded`, `snippets-rust-for-expanded-with-final-stop`).
  Tab / Shift+Tab move, Tab past the last stop or Escape ends the session (Escape keeps the
  selection), the expansion undoes as one step; a linked tabstop is a second caret ("2
  carets") and mirrors live (`snippets-js-linked-typed`). rust-analyzer completions with
  placeholders (`insert(k, v)`) use the same boxes. The colour keys `snippet.*` and
  `snippetProgress.*` were painted by nothing reached: they are the AI chat's code cards.
- **Toolchains.** No Rust toolchain anywhere (no Settings row, no status-bar widget, no
  log binding; nixpkgs cargo, no rustup). For Node.js: the status-bar item `Node.js 24.22.3`
  (tooltip "Select Node.js Interpreter...") opens a Goto-framed popup titled "Toolchains"
  (x 300 to 980, top 64, field ring 108.5 to 135.5, rows 26 apart with a 24 px
  `listItem.background.focused` wash inset 7.5; row 1 "Add Node.js Interpreter..." with a
  right-aligned "Edit in settings.json" link, then the toolchains, the current one with a
  check mark and its path in the secondary colour; `toolchains-popup-node`). Choosing writes
  no settings file (the binding is in the workspace entity store); the links insert
  `"nodejs.interpreters": []` (global file) or `"toolchains": []` (workspace file, from the
  Settings page's "Add toolchain  Edit in settings.json" row). `select-toolchain` has no
  chord and no Go to Action row.
- **Snapshots.** Not reachable: the localHistory plugin is installed but Go to Action and the
  Tools list have no snapshot entry, and the three ids bound in `user.json` do nothing
  (`snapshots-tools-list-no-snapshots`, `snapshots-user-chords-no-effect`). No local-history
  store appeared in the profile after edits and saves. WEEP's Snapshots tool has no Fleet form
  to copy: all of it is an estimate.
- **Banners.** No `banner.*` band in any state tried (changed on disk: the known pill;
  deleted: struck-through tab; read-only: a popup-coloured hint card under the caret line,
  x 70 to 372.5, y 340 to 379.5, lock icon and "Read-only file. Changes cannot be made.";
  a 63 MB file: an empty state "The file is 60 MB and can take some time to open." with two
  links; Smart Mode: toasts; both `ff.*Banner*` flags: nothing seen). The variants
  (`info`, `warning`, `dangerous`, `positive`, `ai`, `inline`) stay unseen; any band WEEP
  draws is an estimate.

Platform: all on Linux; nothing here contradicts an earlier measured value (the changed-on-disk
pill matches the M3 pass). Unprobed: Preview mode after declining trust, Smart Mode failing
with rust-analyzer off PATH, mixed line endings, a Rust toolchain with rustup present.

## M10 pass: git (2026-12-02, Linux, `xprobe.py`, scale 2)

Fleet 1.48 and WEEP each on its own Xvfb (`--display 89` and `189`), Fleet Dark, both at
1280 x 800 logical. The fixtures are `tools/fleet-probe/make-conflicts.py merge|rebase|branch|hunks`
(a merge stopped on UU, AA, DU and UD files; a rebase stopped; branches with a local bare
origin; one commit ahead with three unstaged changes), the identity set in the repository's
own config (Fleet commits with it). The shots and a full description of each form are in the
lane's scratch `fleet-shots/git-probe/` (`NOTES.md`); the `hunks` scene replays the
Changed Files card and the push dialog on both editors.

| element | Fleet | WEEP now | source |
|---|---|---|---|
| per-change checkbox | one per change on its first row in the new side's number column, 14 px (846–860 x 179–193), tooltip "Add"; a click stages that change alone | the same form; 14 px (`DIFF_CHECKBOX`, was 13.33); `hunks` scene: top, bottom within 1 | `hunks-*-card` |
| Changed Files header | the header checkbox 391–405 x 95–109, the first card 128–168 | was 4 lower: `DIFF_HEADER_TOP` 16 -> 12, now 0 to 1 off | `hunks-*-card` |
| card checkbox | 9 in from the card (391) | 10.67 in (Windows ninth pass): 2 right, kept as the Windows value (platform difference) | `hunks-*-card` |
| hunk revert | the old side's "»" on each change's first row (in the number column), tooltip "Revert Ctrl+Shift+G Ctrl+Shift+Z"; reverts in the document, unsaved, no dialog | settled: built to this form (M10 forms: diff-forms) | hunk-01..05 |
| fold | sine, period 20, amplitude 2.5, one device px, `separator.default` | the same (`paint_wave`, a stroked path) | diff-01 |
| washes | rounded rects (radius about 4) inset 6 from the card and the separator; word highlights (`diff.*.word`) inside changed lines | settled: built to this form (M10 forms: diff-forms) | hunk-01 |
| push dialog | "Git Push" / "Do you want to push 1 commit from 'main' to 'origin/main'?" / "Do not ask again" / Cancel, Push (dangerous, focused) / a close x; 400–880 x 64.5–227.5 | the title and question (`GitTool::push_question`), Push dangerous; the frame at the top: 400–880 from 64.5, title ink 89.5–103.5 against 88.5–103, message ink equal; no check box, no x, buttons in WEEP's order: bottom 200 against 227.5 | dialog-01, `hunks-*-push-dialog` |
| revert dialog | "Git Revert" / "Do you want to revert changes in \`main.rs\`?" / the same frame | the same words; several files "...in N files?" estimate | dialog-03 |
| confirm dialog frame | as above (both git dialogs) | `DIALOG_WIDTH` 480, `DIALOG_PAD` 20, `DIALOG_TITLE_LINE` 22, `DIALOG_TITLE_FONT` 19 (estimate from the title's ink), `DIALOG_TITLE_GAP` 10.5, hung at `GOTO_TOP` instead of centred, the title regular and the message in the popup's text colour; this applies to every confirm dialog (quit, unsaved), whose Fleet forms were not seen | dialog-01 |
| three-way conflict view | `NOTES.md` section 1: three panes (ours, the result, theirs), "Accept 'main' ⌄", "Merge Simple Changes", "Accept 'feature' ⌄", "»"/"«" per change, `diff.conflict` / `diff.modified` washes, "Mark Resolved"; `git.enable3WayDiffView` false or true showed the same view | being built by the conflict lane | merge-01..24, rebase-01..04 |
| Create New Branch | `NOTES.md` section 2: "Create branch and checkout" prompt, "Enter branch name", "Branch will be created from 'main'", "Branch 'x' already exists" on Enter, bad names sanitised | being built by the branch lane | branch-01..11 |
| Git tool options button | "Group by / Directory", "Amend Commit" | settled: built (M10 forms: diff-forms) | tool-01 |
| Unsynced commits with an upstream | "Pull & Push"; per branch chip a Push / Pull button and its commits | settled: built (M10 forms: diff-forms) | tool-02 |
| History chips | each menu starts with a filter field; remote branches listed; "me" in the authors; a "Recent" section for paths | **fixed** (git-forms lane, below): the three filter menus, `* ref` rows, "me", "Recent", `hunks (git root)` | history-01..04 |
| blame | width follows the text, text 13 in, `text.tertiary`; "16:21" today, "Jan 1" this year; bar 4 px, colour fading with age (today `#9F680C`, 11 months about 25 %) | **fixed** (git-forms lane, below): width follows the text, Fleet's date forms, the 4 px bar fading with age; the text inset kept at the Windows 8.67 | blame-01, -02 |
| line-status popup | 193 x 31, 37.5 above the hunk, 6.5 in; a modified hunk shows its old lines inline | 198 x 35.33, 39.33 above (Windows measurement): kept, a platform difference to confirm | gutter-01 |
| stash | no form in Fleet 1.48 (no action id, no menu row; only `git.pull.autostash`) | none | menu-01 |

Platform differences seen (Windows values kept): the line-status popup's size and offset,
the card checkbox's inset, the blame column's insets.

## M10 forms: diff-forms (Linux, `xprobe.py` displays 96 and 196, scale 2, 2026-12-02)

The hunk revert, the washes, the Git tool's options button and "Unsynced commits" with an
upstream, rebuilt to the forms the git pass above left "not fixed". Fleet's new shots are in
the lane's scratch `fleet-shots/diff-forms/` (tool-03..06, branch-12..14); the `hunks` scene
now shoots the revert arrow hovered and the change reverted on both editors and scans the
washes (`compare.py tools/fleet-probe/scenes/hunks.json`; run WEEP with
`--hide cargo,rust-analyzer,rustup`, or its flycheck fills the fixture's tree with `target/`).

| element | Fleet | WEEP now | source |
|---|---|---|---|
| hunk revert | the old side's "»" on each change's first row (added, deleted and modified alike), in the old numbers' place; tooltip "Revert Ctrl+Shift+G Ctrl+Shift+Z"; a click reverts the change in the document, unsaved, no dialog, the card following at once; the file need not be open in a tab (the Git tool row reads "main.rs •") | the same: `weep_git::revert_change` (tested) gives the document's new text, set in one edit (one undo step: Ctrl+Z in the editor brought the change back); a file no tab shows gets a document of its own, kept while dirty and written by auto save (`autosave_unshown`), counted by the quit dialog; the card shows each open document's text (`DiffView::set_documents`); a file on one side only (new, deleted) has no "»" (estimate) | hunk-01, -02, -05; `hunks-*-reverted` |
| "»" | two thin chevrons 9 x 10 in `text.primary`, a 15 x 16 hover square centred on the old numbers' right edge | WEEP's drawing `weep/revert-change` (16 px), the square 15 x 16 at the same place (`DIFF_REVERT_ARROW_*`): within 0.5 | `hunks-*-revert-arrow-hover` |
| the `git/revert` chord in the tab | (reverts at the caret, presumably: Fleet's panes are editors) | the change last clicked in the tab, else the files as before (estimate: WEEP's panes have no caret) | |
| washes | a rect over the whole change (a modified change is `diff.modified` on every row, both sides), 7 from the card's outer edge and 6 from the separator, rounded about 4 at the change's ends | the same (`DIFF_WASH_INSET` 6, `DIFF_WASH_EDGE` 7, `DIFF_WASH_RADIUS` 4): old 389–816.5, new 831–1258.5 against Fleet's 389.25–816.5 and 831–1258.5 | hunk-01, `hunks-*-card` |
| changed words | `diff.*.word` full-row rects (radius about 4) over the wash: `3;` against `333; // changed` | `weep_git::word_diff` (words matched, then punctuation next to a matched word or an end; tested on Fleet's case): the same pieces, old 490.5–506 and new width 117 equal to Fleet's | hunk-01 |
| separator | at the card's middle (823–825) | was 3.67 right (the old cell's padding counted in its flex basis): now at the middle | `hunks-*-card` |
| context rows | 4 unchanged rows after a change, 3 before one, the first and last rows always | the same (`DIFF_CONTEXT_AFTER` 4, `DIFF_CONTEXT_LINES` 3; was 3 and 3) | `hunks-fleet-reverted` |
| hunk checkbox tooltip | "Add" | the same | hunk-03 |
| options button | sliders; a menu: "Group by" (secondary), "Directory", separator, "Amend Commit", a check before each that is on; the menu stays open after a click | the same rows (the check `weep/check`, blank room when off); WEEP's menu closes after a click (gap: `menu.rs` is another lane's) | tool-01, -03, -04 |
| grouped by directory | the repository's folder first ("hunks 3 files"), folders before files, a lone-folder chain as one row ("deep/er 1 file"), 16 per level, chevrons, a checkbox per folder over its files | the same (`git_tool::tree_rows`, tested on Fleet's rows); a folder's checkbox stages what is under it; a chevron folds it | tool-03, -05 |
| Amend Commit | the field takes the last commit's message, the button reads "Amend Commit" and works with nothing staged (`git commit --amend`), a "Changes from HEAD N" section lists the commit's files; after the amend the option is off and the field empty | the same (`Repo::commit_amend`, `last_commit_message`, `head_changes`, tested); unchecking gives the field back what it held (estimate) | tool-04, -06 |
| Unsynced commits, upstream | "Unsynced commits ↑1 ↓0" with "Pull & Push" at the right; a row per chip: the open local one with its count and Push (disabled at 0) and its commits (blue dots), the closed upstream one (`gitBranchTag.remote.*`) with Pull | the same (`GIT_SYNC_*`, measured from tool-02 within about 1); "Pull & Push" pulls then pushes with no dialog (estimate); a rebase in progress hides the section | tool-02, hunk-05 |

Branch menu (surface 5, not built here: **settled**, built by the branch-menu lane, "M10 forms: branch-menu" below). What
Fleet showed: hovering a branch row gives it a "⋮" button at its right end (branch-12, -13; the
"Checkout 'feature'" tooltip goes while the pointer is on the button); a click opens a submenu
beside the menu: "New Branch from 'feature'", "Compare with Current Branch", "Show Diff with
Working Tree", separator, "Push", "Fetch" (greyed for a branch without an upstream),
separator, "Delete" in red (branch-14). The Search field of "Remote Branches ›" was not tried.

Seen and left: Fleet's old-side numbers are left-aligned in their column (WEEP right-aligns
them); Fleet's card has a 1 px border; WEEP's chord text reads "Ctrl+Shift+G, Ctrl+Shift+Z"
(with a comma) in the tooltip; a "Commit" button disabled in Fleet is a border only, 63 wide
(WEEP's is filled, 77).

## M10 pass: workbench (dialogs, toasts, notifications, Goto, Search, Settings, M6 leftovers; Linux, 2026-12-02)

`xprobe.py` on displays 88 and 188, scale 2 (device px ÷ 2), Fleet 1.48.261 in its sandbox.
Scenes `confirm`, `toast` and `search-tool` are new; `goto`, `popups` and `settings` were run
again on both editors and `compare.py` run on them (the pass the seventh left open). Shots are in
the session's scratch (`fleet-shots/workbench-probe/`), not in the repo. Platform note: on Linux
Fleet's popups and toasts at the toolbar's right end sit 8 from the window's edge where the
Windows passes measured 6.67 (`NOTIFICATIONS_RIGHT` kept), and its popup borders are one device
px (0.5 here) where WEEP draws 1 logical px.

**The confirm dialog** (settles the estimates of the sixth and seventh passes). Fleet asks before
deleting a *folder* ("Delete Folder"); a file's Delete... still goes at once (ninth pass, seen
again). Reached also as "Git Revert" from the Git tool's row menu (`git.revert.confirm`).
Shots `confirm-fleet-delete-folder.png`, `confirm-revert.png`, `confirm-fleet-cancel-hovered.png`.

| element | Fleet | WEEP after (`dialog.rs`, `theme.rs` `DIALOG_*`) |
|---|---|---|
| frame | 480 wide, centred across the window, top 64 (the Goto popup's), 136 tall for one message line; `popup.background`, `popup.border`, radius 8, the popup shadow; no scrim | 400–880 × 64–201 (the bottom +1: WEEP's 1 px border) |
| title | regular weight, cap height 14 (≈19 px), `popup.text`, cap 89–103, 20 in | `DIALOG_TITLE_FONT` 19 on a 24 line: cap 89.5–103.5 |
| close | a 10 px cross (`popup.closeIcon.default`) centred 30 in from the right and the top | `expui/general/close` in a 20 px box in the padding's corner: 847–853 |
| message | the UI font in `popup.text` (not secondary), cap 123–133 | 11 under the title line, 16 line: cap 123.5–133.5 |
| buttons | Cancel first, the action last and focused; 24 tall at 156–180, 12 apart, 20 from the right and the bottom; at least 60 wide (Cancel 728–788, Delete 800–860); focused: 1 px `button.<kind>.focusBorder` (`#18191B`) inside, a 2 px `button.<kind>.focusOutline` ring outside (`#D73251` for dangerous); hovered Cancel `#3C3D40` (`button.secondary.background.hovered`) | the callers' list drawn reversed; Cancel 726.5–786.5, Delete 799–859, ring 797.5–861 (−1 to −1.5: text widths); colours equal |
| Git Revert | "Git Revert", "Do you want to revert changes in \`main.rs\`?", a "Do not ask again" check box (14 px, its label 8 after) above the buttons (the dialog 64–228), Cancel · Revert (dangerous) | the words; the check box built in M10 forms (search-forms, below) |
| words | "Delete Folder" / "Do you want to delete 'long'? This action cannot be undone." / Cancel · Delete | the same for one folder (WEEP still sends it to the trash); several rows "Delete" / "… N items?" (estimate) |

The bundled themes lacked `button.dangerous.*` (WEEP drew `#C94F4F`); `make-weep-themes.py` now
keeps that prefix and `toast.`. **A box shadow with no blur paints nothing** under gpui's wgpu
renderer (Linux and Windows: `fs_shadow` integrates the blur over a range of zero), so every
focus ring WEEP drew that way was invisible; `dialog::focus_ring` draws the ring as a border
outside the element, used by `button`, `find::frame` (the find bar, Goto's and Text Search's
fields), `popup.rs` and `search_tool.rs`. After it the Goto field's ring pairs exactly (106–109,
136–138) and its fill is clear, as Fleet's (it had been filled with the island's colour to hide
the shadow).

Not reachable on Linux: `warn.before.quitting` (no quit chord in Fleet's Linux keymap and no
Exit in its File menu), `git.push.confirm` (Push is disabled without a remote), the big-file
question (a 2.1 MB file opens without one; `localBigFileMinimumThreshold`'s default stays WEEP's
20, estimate). **Unsaved changes on closing a tab: Fleet does not ask**: the tab closes, the
document keeps its edit (the reopened tab shows the dot) and autosave writes it later; WEEP's
"Save changes before closing?" is a form difference left for the closing code's owner.

**Toasts and the Notifications popup** (settles the estimates of batch 7). A Smart Mode error
(`--trust` with `RUST_SRC_PATH` pointing nowhere) gives `toast-fleet-*.png`:

| element | Fleet | WEEP after (`notifications.rs`, `NOTIFICATION_*`) |
|---|---|---|
| toast | not in a corner: under the bell, flush with the toolbar (top 36), the Notifications popup's width and right edge (952–1272), `popup.background`, `popup.border`, radius and shadow; stays until closed (an error; 25 s and more) | 955–1273.5 × 36.5 (the 3 px are the right margin above); errors stay, others leave after 5 s (estimate) |
| content | the level's icon 12 in, centred on the first line; text 36 in; the title semibold, at most two lines with an ellipsis; the message in `notification.text.primary` too, at most three; 18 px lines; the first line's top 15 under the toast's | the same; `line_clamp(2)` and `(3)` |
| hover | a close cross at the top right; the message's box (4 around the text, to 12 from the right) washes `#2E2F32` (`notification.moreButton.background.hovered`) | the same, wash 988–1260.5 against 984–1260 (the margin), 12 under it as Fleet's 11.5 |
| popup | header 32, the title in regular weight, three icons (a crossed bell, sliders, a bin); a card per notification 6 in from the sides and the separator, filled `#2C2D30` even once read (no key gives it; `notification.background.unread` is `#2E2F32`), with the time ("16:28") and an unread dot at its right | cards in `notification.background.unread`; the title regular; the crossed bell, the time and the dot built in M10 forms (search-forms, below: the `#2C2D30` was the unread fill fading out) |
| bell | a blue count badge ("1", `#2A7DEB`) on the bell | WEEP's unread dot (M10 forms: Fleet's badge, below) |
| `toast.*` | `toast.background` (`#FFFFFFB1`) and `toast.text` are the `showShortcuts` pill's colours: over the island they give the `#B8B9B9` and `#090909` the ninth pass read off the shot | `shortcut_overlay_bg/text` read those keys (settled) |

**`compare.py` on the M3 pairs.** `goto`: every edge of the Goto, Files, Actions and Tools lists
within 0.5 after the ring fix and one change: a list led by a header (Tools' "Active") starts 6
under the ring, a bare list (Actions) 10; WEEP's Tools list was 4 low (`goto.rs` `list_top`).
The popup's left edge reads 284.5 against 287 (the shadow, not the frame). Still different and
not changed (Windows measured otherwise): the filter buttons are outlined on Linux (transparent,
1 px `#414245` = `toggleButton.off.border.default`; 60, 70, 110.5 wide, 8 apart) where the sixth
pass saw `button.secondary` fills 10.67 apart; the empty Everything and Files lists showed no
"Recent" block 1.2 s after opening. `popups`: the tree menu's rows within 1, its width 2 wider in
WEEP (label widths); a folder's menu had "Open in Split", which Fleet's lacks (fixed). The other
menus' scans cross other menus (the scene's scan lines suit the tree menu only). `settings`: the
column, tree selection and card edges within 1; the first control 2 low (card top to control
17.5 against Fleet's 16 here, 17.33 on Windows: kept); the search field has Fleet's ring and
WEEP none (that field draws no focus at all; left open); after Page Down Fleet's section tree
follows the scroll (the selection moves to the page shown), WEEP's stays.

**The Search tool in the panel** (`search-tool-*.png`; the form recorded here, rebuilt in M10 forms: search-forms, below): one field
under the tab row, focused on opening, with a chevron at its left (it opens a Replace field and
"Replace All"), the placeholder "Search (Alt+Up for history)" in the UI font, Aa · W · .* inside;
a sliders button under its right end whose menu is "Filter: Scope, File Mask; Group By: Folder"
(so the query does have a path scope, behind that menu); "Type a search query to find text in
files" at the panel's bottom when empty, "Nothing found" with no match; typed, the tab's title
becomes the query with a magnifier, "8 results in 1 file", then a file row (chevron, icon, name,
folder, a count badge) over its match lines. Enter puts a newline in the field. WEEP's tool does
not take the focus on opening and shows its mask field always.

**Goto's typed prefixes.** `#`, `@` and `>` are plain text ("No files found. Use text search or
enable Smart Mode to search symbols."); `/` matches paths; **`:12` lists the recent files as an
empty query does and Enter opens the first (the active file) at line 12**. WEEP now does the
same (`goto.rs` `line_suffix`, also `name:12`; tested as a plain function, not driven).

**Settings.** The scope row's workspace name switches the page to the workspace's settings:
General (Auto save, Exclude folders from workspace), Toolchains (Add toolchain), Editor ›
Appearance (Visual guides position) and Code (Reformat code on save), Tools (Gradle, On
reformat, Files, Run and Debug), and an "Edit in settings.json" link under the tree. "Plugins"
opens an editor tab: a marketplace search, "Bundled 69", rows with icon, name, vendor and "…",
a detail pane (Remove, Mark as Required for Workspace). The global tree on Linux: Application
holds Appearance, Collaboration, Status Bar, Window; AI is last. Defaults read:
`restoreWorkspacesOnStartup` on, `showEmptyStateOnLastClosedWindow` on (both estimates settled),
`warn.before.quitting` off, `showShortcuts` off. None of the workspace scope, Plugins or AI is
built.

**Closing the last window** (`empty-state-last-window.png`): the window stays with a startup page:
a left list (Workspaces, Connections, COLLABORATION, Join Session; 200 wide at 214), a
"Workspaces" title with a search icon, three tiles 199 × 76 twelve apart (Open..., Clone from
Git..., New File; `tileButton.off.background.default`, hovered `tileButton.off.background.hovered`
`#2C2D2F`), the recent workspaces as 58 px rows (name, path, "⋮"), "Public Preview Version
1.48.261" at the bottom right. The editor's empty pane has the same tiles (200 × 76, 10 apart:
"Ctrl+K Go To...", "Ctrl+Shift+K Actions...", "Ctrl+N New File...", the chord in
`tileButton.off.text.hint.default`) over "No recent files" / "Search files with 'Goto' or create
a new file", or a "Recent Files" list. WEEP has neither (its pane says "No recent files" and its
own hint); not built. (Both built, and the workspace scope: "M10 forms: start-forms" below.)

**M6 leftovers.** The problems widget's sliders button opens "Sort by: ✓ Line Number, Severity"
(built since: "M10 forms: problems-forms"). Hovering an error shows a popup-coloured card, not a tooltip:
its top on the line's bottom, its left on the underline's (524 × 120–160, 40 tall), the red
error icon 12 in, the message 8 after it, 12 at the right (built since, "M10 forms: problems-forms"; the pill was the estimate
it was; `editor.rs` is not this lane's). A click on a run.json row's run icon opens the menu
"Run 'echo hello'  Ctrl+Shift+R" with "Shift+Click on icon to Run, Alt+Click to Debug" under it,
on a `command` row too, which has no Debug row; WEEP's hint now always has both halves
(`run_popup::gutter_run_hint`; the Linux spelling settled). The Run & Debug popup's "…": three
2 px dots 5 apart centred at 956 (the 16 px `moreHorizontal` shape), 18 from the popup's right
edge; WEEP's side not re-shot. Build Output: not in Fleet's Tools list without a backend
(Active: the open tools; New: AI Assistant, Breakpoints, Debug, Debugger Console, Docker, Empty
Diff, Files, Git, History, Preview, Search, Solution, Symbols, Terminal). `dependsOn` was not
probed.

## M10 pass: the editor, the find bar and the terminal (Linux, 2026-12-02)

Fleet 1.48 and WEEP side by side through `xprobe.py` (displays 87 and 187, scale 2, zoom 1,
Fleet in Preview: the scenes press Escape on the Trust dialog). Values are logical px of a
1280 x 800 window; "Linux alone" marks what only this platform showed. Scenes: `editor`,
`find`, `find-tab`, `fold`, `wrap`, `surface`, `surface2` (changed, below), and the new
`caret-outline`, `caret-thin`, `find-selection` and `terminal-linux`. After the fixes
`editor`, `find` (all five shots), `fold` (all but `folded-caret`, below), `wrap`,
`caret-outline` and `caret-thin` pass `compare.py`.

**The frame on Linux.**

| what | Fleet (Linux) | WEEP before → now |
|---|---|---|
| window's right margin | 8: the editor island and the scrollbar thumb end at 1272 (thumb 1266-1272), like the left margin's 8, as on macOS | 6 (the Windows value, 1274) → 8 on every platform but Windows (`ISLAND_MARGIN_RIGHT`). Platform difference: Windows measured 6 |
| window border | a 1 device px `#E2E2E2` line on all four edges, inside Fleet's own window (WEEP's window under the same openbox has none, so it is Fleet's drawing, not the window manager's) | none while the system decorated WEEP's window → since 2026-12-11 a hairline of one device px on each free edge of a window WEEP decorates itself (`window_frame.rs`), in the theme's `border`: Fleet's `#E2E2E2` was read in one dark theme only, so its key is not known (an estimate) |
| toolbar's right end | three round caption buttons drawn by Fleet, 20 across, centres 1177, 1217 and 1257 (40 apart), filled grey with a white glyph (minimise, maximise, close); the five icons sit left of them (the lightning's ink 991.5-1004) | none while WEEP asked the system for decorations → built 2026-12-11 ("The Linux caption" below): three round buttons 20 across, the last 13 from the window's edge (`LINUX_CAPTION_*`), but 8 between and the first 10 after Settings where Fleet has 20 and 27 (the owner's ask, 2026-12-11, a deviation). The fills and the glyph's 8 are estimates |
| scans through text | at scale 2 the gaps between glyphs are runs of 2 logical px and more, so `tab row` (y 56) and `root row` (y 87.33) paired glyph edges | a scene defect: those scans moved above the labels (y 46 and 78), the editor column starts at 30 (under the toolbar, where Fleet's moved icons were) |
| the selected panel tab (Files, its panel unfocused) | a 1 px `tab.border.selected` ring over `tab.background.selected` (`#37383A` round `#28292B`): 14-56 x 42-70 | the ring drawn in `island.background`, so the tab looked 1 smaller each side → `tab.border.selected` |
| a tab's selected border | 2 device px at scale 2 (1 logical), as at 150 % (1.33) | 1.33 logical, 3 device px at scale 2 → 1 px on whole device pixels (`EDITOR_TAB_BORDER` 1 through `device_line`): 2 device px at both scales; Goto's chips likewise |
| the opened file in the tree | revealed and selected (`src` expanded, main.rs washed 336-360) in one run, the root row selected and nothing expanded in another (Fleet's own timing) | WEEP opened the file from the command line; the scene now opens it through Goto on both sides |

**The find bar.**

| what | Fleet | WEEP before → now |
|---|---|---|
| focused field's halo | 2 px of `inputField.focusOutline.default` (`#224271`) outside the 1 px `#2A7DEB` border: 86-88 and 116-118 down x 1050, 838-840 and 1256-1258 along y 102 | WEEP asked for it as a box shadow with no blur, which gpui's Metal shader draws and its wgpu (Linux) and Direct3D shaders do not (they integrate over a zero-wide Gaussian): no halo on Linux or Windows for any focus outline (find bar, Text Search, prompts, dialogs, the empty panel's button) → `RING_BLUR` (0.01 px) in place of 0, since replaced by `dialog::focus_ring` (a border, no shader behaviour; "M10 forms: editor-probe" below) |
| the match-box sample at (520, 219) | between `struct` and `Record` on line 7 in Preview; the match box spans 524-570 | WEEP's code vision row pushed line 7 down 22 (WEEP runs Smart Mode, Fleet Preview): a scene defect. The scenes now turn WEEP's code vision, inlay hints, run icons and gutter marks off; the sample moved into the box (548, 210): `#4C5157` on both while it is a match |
| scrollbar marks under the thumb | the thumb is painted over the marks: the search mark `#D49550` shows as `#DAA367` under it, the caret's `#E0E1E4` as `#E4E5E8` | marks over the thumb → the thumb painted last: the same colours |
| the replace row's chevron | `icon.secondary` (`#7A7F86`) | `icon.primary` → `icon.secondary` |
| Replace, Replace All | semibold (1884 lit device px) | regular (1588) → semibold (1949) |
| "in selection" | no such toggle. A multi-line selection puts its first line into the query ("impl Record {", 1/1) and the whole file is searched ("Record": 3/8) | WEEP searched in the selection silently (1/2) → Fleet's: the first line as the query, no range |
| the text cover above the field | from 84, 4 above the field's border, its top corners rounded | from 85 (`FIND_BAR_COVER_TOP` 3, square). Linux alone, the Mac measured 3: a platform difference, left |
| scroll range while the bar is open | 52 px added at the top: the thumb shrinks (522.5 → 495) and starts at 113 with the view unmoved; the first query scrolls into it (the thumb at the top, line 1 below the bar) | the same lines on screen in every `find` shot, but the thumb's length and place differ, and with a multi-line selection WEEP shows line 1 below the bar where Fleet leaves it under. Open (a form; the `find` scan stops short of the thumb) |
| reopening with a query, the caret on no match | the counter shows "8" (no current match) and the caret stays (`find-selection`, `no-selection`) | 1/8, the caret on line 5's match. Open |

**M2's open list.**

| what | Fleet | WEEP before → now |
|---|---|---|
| `Outline` caret (`caret-outline`) | a 1 px frame (2 device px strokes) round the cell after the caret, the full line tall: 461.5-469.5 x 120-142 after `use`, in the caret colour | a 2 px bar → the frame (`CaretShape::Outline`): 461.5-469 x 120-142, crisp where Fleet's strokes are anti-aliased |
| `VerticalThin` caret (`caret-thin`) | a bar 1 px wide (2 device px), the full line tall | the 2 px bar → 1 px on whole device pixels (`CaretShape::Thin`). Fields, the inline rename and the tui skin draw Outline as Block and Thin as Line; the terminal maps them to a hollow block and a beam |
| smooth caret | End on line 3: 30 ms after the key Fleet's Outline caret was at 664.5 of its way from 461.5 to 672 (in the VerticalThin run it had already arrived) | jumps. Fleet animates, briefly (well under 100 ms); the curve is not pinned down. Open |
| breakpoint hint circle | `#55262F` here (the Mac's was `#50252D`), 397.5-409 along y 219 | `#562630`, 398-408.5: within 1 in each channel, no theme key. Fleet hides it once the keyboard moves the caret (`folded-caret`); WEEP keeps it until the pointer moves: open |
| sticky lines | `main.rs` scrolls far enough: after Ctrl+End and three Ups, line 7 (`pub struct Record {`) sticks over line 9, its border at 97.5 | the same rows, the border at 98, once the scroll margins below were in |
| caret scroll margins | the caret's row is kept 2 rows above the view's bottom and 1 row under its top as it moves (`thousand.txt`: Page Down and Down leave the row's bottom 44 above the island's; Page Up and Up leave it 22 under the text's top; Ctrl+End on `main.rs` leaves two empty rows under 37) | none → `EDITOR_SCROLL_MARGIN_TOP_LINES` 1 and `EDITOR_SCROLL_MARGIN_BOTTOM_LINES` 2 where the view has room. Page Down itself differs: Fleet moves the caret a page and scrolls only as the margin needs (caret 1 → 33, view 4-35); WEEP scrolls a page with the caret: open |
| status badge over a wrapped line | the wrapped line's wash is one box over its rows, 382-1266 (clear of the scrollbar's 6), rounded 4 at all four corners; the badge's cut-out has rounded lower corners; no occurrence box | a wash per display row to 1272, each rounded at the left → one box, the scrollbar's width short of the island's edge, rounded at both ends; the cut-out's lower corners rounded (`FILE_STATUS_RADIUS`). WEEP still boxes `col015` (the word before the caret) in the plain-text file, and `use` (a keyword) in `main.rs`, where Fleet boxes neither: open |
| `editor.guides` ruler | 2 device px (1 logical) at 1061.5-1062.5, `#262729`: white at about 6 % over the island, between `LightTint_4` and `LightTint_7`; no key found | 1 device px of `editor.indentGuide` (`#363739`) at 1062. Stays an estimate |
| selection ending at the line's end (Shift+End) | ends at 916, 2 past the last character (913.7) | ends at the last character (914). Linux alone; the Windows pass measured the character's edge: a platform difference |
| status badge | ink to 1251, 21 in from the island's right edge | 1250 (`FILE_STATUS_RIGHT` 22, Windows' 22 on a 1274 island): within 1, left |

**M5, the terminal** (`terminal-linux`; WEEP ran bash, Fleet zsh, each the profile default in
its sandbox). Fleet's terminal opens and runs offline with the seeded archive; its prompt
(`user@host:path >`, the path in blue) is not the shell's own, so its shell integration ran.

| what | Fleet | WEEP before → now |
|---|---|---|
| search bar | the field without the chevron, 26 wider: 810-1252 x 524-552 (442 wide, 20 from the island's right edge) | the editor's field in the corner, 840-1256 x 523-551 → `FIND_BAR_DETACHED_WIDTH` 442 and `FIND_BAR_DETACHED_RIGHT` 20 (new, measured): 810-1252 |
| search's first match | "1" then "17" over `seq 1 200`: 1/12, the oldest (line 17, the view scrolled up to it); after Escape the match stays selected | 12/12 (the newest in view), nothing selected after Escape. Open (`weep_terminal::search::seat` and its tests) |
| wheel, one notch | 30 px, not row-aligned (the rows at 514 move to 544) | 3 rows (66). Open: pixel scrolling |
| caret | not seen in two shots 600 ms apart with the shell idle | WEEP's bar caret shows. Open |
| tab tooltip | one line under the tab: "Terminal" and, in secondary text, `zsh /tmp/claude-1000/-home-ragtux-bstore2-rag...` cut with an ellipsis | a box of five lines with the path wrapped. Open (as M5 listed) |
| close cross hovered | the tooltip "Close Tab Ctrl+F4" under the cross | the tab's tooltip stays. Open |
| `+` | the tool chooser opens above the `+` when the window has no room below: 496-660 x 160-473 for a `+` at 488-515 x 478.5-506 | it opened downwards, cut by the window → above (`Chooser::bottom`): its bottom at 475 (Fleet 473; its gap is 5.5 against `POPUP_OFFSET_Y` 2). Fleet highlights no row until an arrow key; its list has AI Assistant, Docker, Empty Diff and Preview where WEEP has the M9 tools |
| empty editor (no file open) | three cards 200 x 76, 10 apart, at 514, 724 and 934 (the group centred on the island), y 214-290, filled `#303133` (white at about 10.6 % over the island, `LightTint_11`; no key found), radius about 4; in each the chord in secondary text (`#9C9C9D`, cap top 233, 16 in) and the label in `#E0E1E4` (261-271): Ctrl+K "Go To...", Ctrl+Shift+K "Actions...", Ctrl+N "New File..."; under them, left-aligned at 531, "No recent files" (341-353) and "Search files with 'Goto' or create a new file" (`#909191`, 363.5-374). The tree's root row is selected but unfocused (`#363739`) | a centred title and "Select a file in the Files panel, or press Ctrl+N for a new one"; the tree focused. Not rebuilt here: recorded for the lane that builds it |

Open from this pass (most settled in "M10 forms: editor-probe" below; Linux's client-side caption built 2026-12-11): the find bar's scroll inset and reopening
rule, Page Down, the plain-text and keyword occurrence boxes, the ruler's colour, the smooth
caret's curve, the hint after typing, and the terminal rows marked open above.

## M10 forms: start-forms (the empty pane, the startup page, the Settings scopes; Linux, 2026-12-02)

Built from the workbench pass's shots and a pass of this lane's own (Fleet 1.48.261 under
`xprobe.py`, display 94; WEEP on 194; scale 2, logical px; shots in scratch,
`fleet-shots/start-forms/`, the names below). New metrics in `theme.rs` (`TILE_*`,
`EMPTY_PANE_*`, `RECENT_*`, `START_*`, `SETTINGS_SCOPE_CHIP_GAP`, `SETTINGS_TREE_LINK_*`); new theme
keys `tileButton.*` (`make-weep-themes.py` keeps the prefix now). Scene `empty-pane.json`.

**The editor's empty pane** (`workspace/empty_pane.rs`). Fleet: three tiles 200 × 76, 10 apart,
the row of 620 centred in the island (x 514, 724, 934 at 1280 × 800), radius 6; inside, the chord
(`tileButton.off.text.hint.default`) on a 16 px line 16 down and 16 in, 12, the label
(`tileButton.off.text.default`) on a 16 px line, 16 to the bottom; fill
`tileButton.off.background.default` (`#303133` here), hovered `#2C2D2F`, pressed `#28292B` (the
`.hovered` and `.pressed` keys; `empty-pane-tile-hovered.png`, `-pressed.png`); a click runs the
action and leaves a focus ring on the tile (`empty-pane-tile-clicked-goto.png`). The words "Ctrl+K
Go To...", "Ctrl+Shift+K Actions...", "Ctrl+N New File..." (`goto/everything`, `goto/action`,
`new-file`; WEEP prints each chord from the keymap). Under the tiles either "No recent files"
(semibold, **15 px**: its "N" 11 tall, 9.5 wide, the line 104.5 wide; 16 px gave 12, 10, 111) 47
under the tiles and "Search files with 'Goto' or create a new file" 3.5 under it, both 16 in; or
"Recent Files" (13 px, `text.secondary`, 8 in) 23 under the tiles, 13 over 32 px rows at a 34
pitch across the 620, the first one `listItem.background.focused`, radius 4: icon 12 in, the
name, the full path in the secondary colour shortened in the middle with "..."
(`empty-pane-recent-2.png`, `-recent-5-no-left-panel.png`); Down moves the wash
(`-recent-2-down.png`). **Where the column sits** was measured at three island heights (736, 528,
428: tiles 178, 115.5 and 85.5 under the island's top; `-bottom-panel-*.png`) and with 0, 2 and 5
recent files: 10 from the top, then 30 % of what is left (`EMPTY_PANE_TOP`, `_TOP_SHARE`), every
case within 1 px. WEEP after (`empty-pane-weep-*.png` against `-fleet-*.png`, `compare.py`): every
tile edge within 1 (the tiles 1 lower and, as the island's right edge on Linux, 1 right), the
chords' and labels' cap tops within 0.5, the title and hint within 0.5, the fills equal in all
three states; the recent rows' tops within 0.5. In the light theme the fill is clear and
`tileButton.off.border.default` (`#00000022`) draws the tile; WEEP draws that border over the
fill. Not built: the focus ring a click leaves on a tile (WEEP's tiles take no focus); the cap of
10 recent rows is an estimate (Fleet showed all of its five). The tui skin keeps its welcome
(with the recent files under it since the start-gaps lane).

**The startup page** (`start_page.rs`; `startpage-last-window-closed.png`, the workbench pass's
`empty-state-last-window.png`). Fleet on Linux keeps the window when its last workspace closes:
one island under a bar, a list 200 wide (rows 28: "Workspaces" selected,
`listItem.background.selected`, a 16 px outlined folder 9 in, the label 30 in; Connections,
COLLABORATION, Join Session), 32, a column of 620: "Workspaces" 20 px semibold on a 28 px row with
a search button at its end, 24, three tiles 198.67 × 76 twelve apart (Open..., Clone from Git...,
New File, each with its icon on the chord's line), 24, the recent workspaces as 58 px rows (the
name over the full path, 12 in, `listItem.background.focused` on the selected one; a 20 px "⋮" 12
from the right, 9 down, whose menu is Open in Dolphin, Copy Path, Rename..., Remove from Recents in
the dangerous colour; `startpage-row-menu.png`); the version 10 from the island's right. New
File opens a window with no workspace and an "Untitled1" tab (`startpage-new-file-untitled.png`).
WEEP: the same, less what it cannot do (Connections and Join Session; Clone from Git..., whose
place stays empty; Open in Dolphin, Rename...); every measured edge within 1 (the list and the
row at their places, the tile icon and label within 1, the "⋮" dots within 1; the title's ink 8
wider at the same height). WEEP's own: Open... asks for a path in a field under the tiles (no
file chooser; since the start-gaps lane in `open`'s path prompt, Ctrl+O there too), the search button's field filters the rows, New File opens the scratch folder with
a scratch file, "Version 0.2.0" for Fleet's "Public Preview Version …", "Remove from Recents" in
the menu's plain colour (WEEP's menu has no dangerous row), the bar has the logo only. Estimates:
the page's top (152 under the island's, one window height measured), the window it opens in (the
last workspace window's bounds; X11 placed it elsewhere under Xvfb).

**The two keys.** `showEmptyStateOnLastClosedWindow` (Fleet's default on; WEEP's off since
2026-12-05, a departure the owner chose: closing the last workspace window quits): on, closing the
last workspace window opens the startup page on every platform; off, Linux and Windows quit and macOS
keeps the app without a window. Closing the startup page itself quits where the platform's
convention does (not on macOS). `restoreWorkspacesOnStartup` (default on): `weep` with no path
reopens the workspaces open at the last quit (`session.json` beside `layout.json`; closing the
last window when that quits counts as the session; since the start-gaps lane the file follows every
window's opening and closing, so a kill reopens them too); none, or the key off: the startup page. With a
path WEEP opens it as before. Both decided by tested plain functions (`start_page::startup`,
`after_last`). A workspace is now recent from its opening (its layout entry is written then).

**The Settings tool's workspace scope** (`settings-workspace-scope-*.png`,
`settings-global-scope.png`; the forms pass's `toolchains-settings-*.png`). Fleet's scope row has
two chips 4 apart, the shown one filled with the focused tab's colours (`#142F4D`, border
`#0E4F98`), the other its text alone, both `text.primary`. The workspace scope shows General
(Auto save; Exclude folders from workspace, `excluded`), Toolchains ("Add toolchain  Edit in
settings.json"; a group per kind present: TypeScript, Node.js with a dropdown), Editor ›
Appearance (Visual guides position) and Code (Reformat code on save), Tools › Gradle, On reformat
(Prettier, ESLint, StyleLint), Files (Exclude), Run and Debug (Reload classes after
compilation), and "Edit in settings.json" under the page list. WEEP: the scope row as Fleet's
(chips within 0.5; the column 1.5 right as the island), the workspace scope's pages from
`settings_schema::WORKSPACE_SECTIONS` without `excluded`, On reformat and Run and Debug (WEEP does
none of them), the Rust group while a Rust file is in the workspace ("Rust 1.95.0", a click opens
the Toolchains selector), every control writing the workspace's `.fleet/settings.json`
(`weep_settings::workspace::set_key`), the modified mark for a key that file sets, the links
opening that file with the key's `[]` and the caret in it (`prepare_edit`; `toolchains` as the
selector's link does). `weep-settings` reads the workspace file as a layer over the user's for
every key (`Settings::with_workspace`, tested); the app keeps one layer per open workspace
(`settings::for_root`, `for_path`), followed once a second, and reads through it for `autoSave`,
`editor.formatOnSave`, `files.exclude` (the file index) and the editor's view options
(`editor.guides` and the rest, by the file's workspace). Still read from the user's settings
only: the Files tree's and Search tool's `files.exclude`, and every other reader that does not
know its workspace. The tree's link sits 24 under the last row, 16 in (estimate). Not built: the
toolchain row as Fleet's dropdown list (WEEP opens its Goto-framed selector), the count on both
chips while searching (WEEP counts on the shown one).

**The Plugins tab: left out.** Fleet's is a marketplace (`plugins-tab.png`): "Search
marketplace", "Bundled 69", rows with vendor and "…", a detail pane with Remove and Mark as
Required for Workspace. WEEP has no plugin system by rule; a read-only list of what is built in
would have a search over a market that is not there and buttons that cannot work, so the form
does not carry it honestly. The "Plugins" link stays inert, as it was.

Both skins and the light theme looked at (`w-light-*.png`, `w-sp-tui-light.png` in the lane's
scratch); the tui startup page is a box (`docs/tui-skin.md`), the tui scope row has both scopes.



**The empty pane in a narrow island** (two shots of Fleet 1.48 from the user, scale 2, dark
theme; WEEP's `narrow` scene at windows of 1280, 800, 640, 520, 420 and 352). An island too
narrow for the 620 keeps the column 16 from either side (an island of 200: tiles from 16 to 184,
three of 49.3 at 10 apart; of 288: 16 to 272, three of 78.7), the tiles 76 tall still; the recent
rows take the same width (`EMPTY_PANE_SIDE`). A tile's chord and label are each cut at the end
with "..." ("Ctrl+...", "Go T...", "Actio...", "New ...") and go blank once not even the first
character and the "..." fit (the 49.3 tiles show nothing: `label::Fitted::vanishing`). A recent
row's name keeps its width while the path is cut in its middle, its start and end kept equally
wide around a tight "..." ("~/bstore2/r...rc/client.rs", "~/b....rs", "~...n", "~/...d":
`Fitted::middle`); WEEP's earlier cut, two halves each truncated in a box of its own, left a gap
beside the "..." where whole characters had gone. Estimates: the name cut at its end only once the
path is down to nothing (Fleet's names all fitted), and "No recent files" and its hint cut the
tiles' way (not seen narrow in Fleet); the startup page's tiles share the tile's cut.
## M10 forms: search-forms (the Search tool, the notification cards, the confirm check box; Linux, 2026-12-02)

`xprobe.py` on displays 93 and 193, scale 2, Fleet 1.48.261 in its sandbox. Built from the
workbench pass above, with the states it had no shot of brought up in Fleet first: the sliders
menu and each of its checks, the Replace row, Group By: Folder, "Nothing found", the folder
picker, the Notifications popup at 0.2, 0.8, 2.8 and 8.8 s after opening, Mute, and the Push
dialog's check box ticked. Shots in the session's scratch (`fleet-shots/search-forms/` and the
lane's `out/`), not in the repo. New scenes: `search-forms.json` (fields and results, scans on
the field column, the Replace row and the badge column) and `confirm-check.json` (the Push
dialog on `make-conflicts.py hunks`, scans on the check box and the buttons).

**The Search tool** (`search_tool.rs`; plain logic in `weep-search`'s `tool`: the counter's words,
the result rows, the window a long line shows, the query history; tested). Fleet's, measured
from the island (8–368, top 36), and WEEP after, `compare.py` on `search-forms`:

| element | Fleet | WEEP after (`SEARCH_*` in `theme.rs`) |
|---|---|---|
| query field | 24 tall at 76–100, 40 under the island's top; 32 in from the island, 6 short of its right; the chevron's 16 px box 2 in; placeholder "Search (Alt+Up for history)" in the UI face (`inputField.hint.default`); focused on opening; Aa · W · .* inside | equal (every edge of the field column +0.0; the ring 38–41 and 361–364 as Fleet's) |
| Replace row | the chevron opens it and the query keeps the focus; "Replace" field 40–268.5 and "Replace All", a 24 px secondary button 276.5–362, 8 apart; no tooltip on the chevron | field 41–269, button 277–362 |
| Filter: Scope | an "In folder" field, 28 tall, with a folder button at its right that opens Fleet's own folder picker (Cancel · New Folder · Select) | the field and the button (`weep/folder-outline`); the button opens the platform's folder picker (a folder inside the workspace is written relative to it); the picker's form is not Fleet's (gap) |
| Filter: File Mask | "File mask: \*.\*", 28 tall, 8 under the field above | equal (field column +0.0) |
| sliders menu | a 20 px button at the counter row's right end; a popup whose top is the button's and left 0.5 past it, 139 wide, 6 padding: "Filter" and "Group By" headers 30 tall in `text.secondary`, rows 28 with a check column (check 15 in, label 33.5); the hovered row `listItem.background.focused`; it stays open as rows are checked and moves down with the fields | the same (`render_menu`); rows within 1 |
| counter | 8 under the last field on a 27 px row: "8 results in 1 file", "1 results in 1 file", "21 results in 8 files", "0 results"; ink `#7C7D7F` (= `#FFFFFF6F` over the island, the alpha of `editor.lineNumber.default`, no text key gives it) | the words; `editor.lineNumber.default` |
| results | 4 under the counter; rows 26 apart, the selection 24 tall inside (`listItem.background.selected`, `listItem.background.focused` once the list is clicked); a header row's chevron 5.5 in and 24 further per level; a **row per match** (a line with two is two rows), its text in the UI face 14 in and 16 further per level, only that match in `search.match.*`; a long line shifts left to show its match, with no ellipsis | equal at the field's level (rows 140–164, the badge 342.5–357.5 against 343–357); how far a long line shifts is an estimate (counted in characters: `SEARCH_CHAR_ADVANCE`, `SEARCH_MATCH_MARGIN`) |
| file row | chevron, file icon, the name semibold, the folder in `text.secondary`, a count badge: a 16 px pill in `search.counter.background` (`#404142` on the island, `#595A5B` on a selected row), 4 from the row's end | the same; the Rust icon is WEEP's monogram |
| Group By: Folder | a row for the workspace (`weep/folder-outline`, its name cut off under the badge, no ellipsis), then a folder of several matching files gets its own row (".git/hooks"), a lone file sits under the workspace's row with its folder after its name | the same (the rule for which folders get a row is read off two shots: estimate) |
| empty | "Type a search query to find text in files" (nothing typed), "Nothing found", in `text.tertiary`, centred 3.5 above the middle of the space under the counter | 446–459 against 446.5–459.5 |
| tab | the panel tab's title becomes the query after a magnifier | the same (`workspace.rs`, `tool_tab_label`) |
| history | the placeholder's Alt+Up is `go-to-prev-history-item`, Alt+Down `go-to-next-history-item` in Fleet's keymap; **Alt+Up sent by xdotool did nothing** in Fleet (after typed queries, after Enter, after opening a result; an empty field too), though the same key sent the same way works in WEEP, so Fleet's history fills on something not tried; no shot shows it | bound in the `SearchTool` context (the two chords added to `assets/keymap/default.json` with Fleet's strings; Alt+Up stays `move-line-up` in the editor); a searched query goes in (a query typed on from the last replaces it, no repeats, 50 kept: estimates), Alt+Up steps back from the newest, Alt+Down forward and then to what was typed |

Seen and not built: Fleet searched `.git/hooks` (WEEP's walk skips `.git`); Enter in Fleet's field
puts a newline (WEEP's opens the selected match); switching panel tabs away and back turned
Scope and File Mask off in Fleet and kept Group By (WEEP keeps all three); a click on a match
row in Fleet's grouped list did not open the file in the shot (WEEP opens it).

**The notification cards** (`notifications.rs`, the popup in `workspace/workbench.rs`,
`NOTIFICATION_*`). The `#2C2D30` the workbench pass read is **the unread fill fading out**:
`notifications-fleet-fade-t0/t1` (0.2, 0.8 s after opening) show the card in
`notification.background.unread` over `popup.background` (`#2E2F32`) with a red dot, `t3`
(2.8 s) and later no fill and no dot, and the bell's badge goes at the same time; reopened, the
card stays read. So a card reads `NOTIFICATION_READ_MS` (2 s, estimate between 0.8 and 2.8)
after the popup opens, not on opening.

| element | Fleet | WEEP after |
|---|---|---|
| card | unread: `notification.background.unread`; read: no fill; the title's first line centred 17 under the card's top (8 above an 18 px line) | the same; the title's line where Fleet's is |
| time | "17:08" (the local hour and minute) in a 10 px face (digits 7 tall), `notification.text.secondary`, its right 6 from the card's | the same (`clock`, tested) |
| unread dot | 4 px, `icon.background.red` (`#E1465E`), its right edge 42 from the card's, the same under "16:11" and "17:08" (a column of its own) | the same; whether an info notification's dot is red too was not seen (estimate: red) |
| header | the crossed bell (tooltip "Mute All Notifications", then "Unmute All Notifications"), sliders, a bin; 20 px hover box | `weep/notifications-off` (WEEP's own drawing), `weep/sliders-outline`, the bin |
| muted | the toolbar's bell is crossed; the header button has no fill unless hovered | the same; muted, no toast shows (the cards still come: estimate) |
| bell badge | a 14 px disc of `icon.background.blue` (`#2A7DEB`) on the 28 px button's top edge, its right 1.5 past the button's, the count white (`text.bright`), about 10 px semibold | `notifications::bell_badge`; "99+" past 99 (estimate) |

The card's close cross on hover takes the place of the time and dot in WEEP (estimate: no shot
hovers a card). WEEP's popup sits 1.33 right of Fleet's on Linux (the platform difference the
workbench pass recorded, `NOTIFICATIONS_RIGHT` kept).

**The confirm dialog's check box** (`dialog.rs` `check_box` and `ConfirmDialog::set_check`,
`workspace/workbench.rs` `confirm_checked`, `DIALOG_CHECK_*`). Fleet's Push dialog has the same
row as Revert's (`confirm-check-fleet-push`, now reachable: `make-conflicts.py hunks` has a
remote): 12 under the message's line, a 14 px box at 421–435 × 149–163 in
`checkbox.off.background.default` inside `checkbox.off.border.default`, "Do not ask again" 8
after it, the buttons 20 under the row (184–208). Ticked (`confirm-check-fleet-ticked`) it is
`checkbox.on.background.default` with a white check; the action button keeps the focus ring.
WEEP: every scan edge of the box and the buttons +0.0, both fills equal. Ticked and confirmed,
WEEP turns `git.revert.confirm` (Revert) or `git.push.confirm` (Push) off in its settings file;
Fleet's writing of the key was not watched (no push was made) and Cancel with the box ticked is
taken to change nothing (estimate).

**Both skins and the light theme**: the light theme looked at for all three (the search tool's
menu and results, the ticked Push dialog, the popup's unread card); the tui forms are in
`docs/tui-skin.md` (the menu as two rows under the counter's rule, the dialog's `[ ] Do not ask
again` row, the muted bell `⊘`), looked at in the tui skin.

## M10 forms: editor-probe (Linux, 2026-12-02)

The forms the M10 editor pass recorded, built on the merged tree and run against Fleet 1.48
again (displays 87 and 187, scale 2). After it `editor`, `find` (all five shots), `fold`
(all five, `folded-caret` now too), `wrap`, `caret-outline` and `caret-thin` pass
`compare.py`; the terminal's search bar is on Fleet's 810-1252 (its top 1 px high: 523
against 524).

**Focus rings: one mechanism.** The merge kept `dialog::focus_ring` (a border element just
outside the field's border box) where both lanes had fixed the zero-blur shadow. The `rings`
scene shoots Goto, Actions, the Settings tab's search field and the find bar on both: every
halo is on Fleet's pixels (Goto and Actions 306-972 x 106-137.5, Settings 462-1184 x
114-145.5, find 838-1256 x 86-117.5; the same count of `#224271` pixels each). So
`RING_BLUR` and its last site (the empty panel's "Open Tool" button, `workspace.rs`) went:
that button now draws `focus_ring` too, and no focus ring depends on a shader. Fields with
no ring yet (the Settings tab's text and number controls, the Memory tool's address field,
the Files tree's rename row, which has the border only) were not shot focused in Fleet, so
they are left: a gap.

**The find bar.**

| what | Fleet | WEEP now |
|---|---|---|
| scroll range while open | the bar's band (52, 86 with the replace row) added above the first line; the view does not move on opening; the thumb shrinks and moves (`find`: 113.5-608) | `Editor::top_inset`: the band is room above the text (the view may scroll to minus the band), the thumb and the marks count it (116-621: the thumb 5 longer, as without the bar: WEEP counts one row less of content and overscroll than Fleet, an older difference). The old push (the editor padded down by 52 once a query was typed) is gone |
| a row under the band | counts as out of view: a match there is brought into the band's room (the query's first letter matched line 1 under the bar, so Fleet showed line 1 under it) | the same: `center_cursor` and the caret's margins treat the band as covered (`find`'s line positions match in all five shots) |
| reopening on a kept query | only a match the caret or the selection's start touches is current; elsewhere the counter shows the count ("8") and the caret stays | the same (`first_touching`, tested); the first step from no current match goes from the caret (`step_from`, tested) |
| a multi-line selection | its first line becomes the query and the selection stays | the same: the seeded text's change event no longer reselects. One run of `find-selection` showed WEEP scrolled into the band after typing the query, the next did not; not reproduced since (typing speed) |

**Page Down and Page Up, the margins.** `scroll` on `long/thousand.txt` and, as the second
file, `src/main.rs`: a page is the view's rows with a part row counted (32 in 696 px,
`page_rows`, tested); the caret moves a page and the view scrolls only as the margins need.
The caret's row lands within 4.5 of Fleet's in all eight shots (Fleet's own offsets are not
whole rows: 94, 96.5, 710.5, its scroll animation or pixel scroll); the margins (1 row above,
2 below) hold on the second file. Sticky headers count against the top margin only when they
lie above the caret's line (Page Up from the end of `main.rs` to line 5 had kept a stale
`fn main` header's row). Fleet's Ctrl+End on the 1000-line file was still on its way 1.5 s
later (991-998 on screen): a long jump animates; WEEP jumps.

**Small ones.**

| what | Fleet | WEEP now |
|---|---|---|
| occurrence boxes | none in a plain-text file, none on a keyword | `Document::attribute_at` (the innermost painted span, tested): no box without a language or on a `keyword*` key; `caret-outline` and `caret-thin` pass now |
| breakpoint hint after typing | hidden once the keyboard moves the caret, back when the pointer moves | the same (`after_move` clears the hovered row); `fold`'s `folded-caret` passes |
| smooth caret | an Outline caret's End on line 15 (876 → 2031 device px), frames 44 ms apart: unmoved at 154 ms, 97.6 % of the way at 198 ms, home at 241 ms; a Block caret jumps (frames 100 ms apart, no frame between) | the caret glides with an ease-out cubic over `CARET_GLIDE_MS` 60 (an estimate within what the frames allow), all shapes but Block, one caret only (`glide_step`, tested); seen mid-glide in WEEP's frames. Fleet's frame rate on Xvfb (44 ms) bounds the measurement |
| `editor.guides` ruler | 2 device px at 1061.5-1062.5, `#262729` | `device_line` 1 px centred on the column's edge, `editor.indentGuide` at half opacity: the key's white at 0x21 halved over `#18191B` is `#262729` truncated (`#27282A` rounded), within 1 per channel. The blend is an estimate; no key gives it outright |

**The terminal.**

| what | Fleet | WEEP now |
|---|---|---|
| search's first match | the oldest (1/12 on `17` over `seq 1 200`), brought to the view's middle | `Search::seat` takes the oldest when there is no previous match; `scroll_to_match` centres a match out of view (`centred_offset`, tested); tests changed to match (`steps_round_and_seats_at_the_oldest`, the shell test) |
| Escape | the current match stays selected (`17` in `selection.background`) | `Terminal::close_search_selecting` (tested in the shell test) |
| tab tooltip | one line, "Terminal" and the profile and folder in secondary text cut with an ellipsis, a box 430-833.5 | `Tooltip::one_line` with `TOOLTIP_LINE_MAX_WIDTH` 403.5 (measured): "Terminal bash /tmp/claude-1000/-home-ragtux-bstore2-rag…", box from 431; its top 2-3 lower than Fleet's (within the shot's tolerance, not measured finer) |
| close cross hovered | "Close Tab Ctrl+F4" under the cross, the cross brighter, no wash | the same tooltip (the chord from the keymap); the wash removed |
| caret | a bar 2 px wide (878-881 device px solid), the row's full 22, `#E0E1E4`, blinking: 3 to 4 frames on and as many off at 125 ms a frame (about 500 ms each way) with the shell idle | WEEP's bar was the same size and colour but never blinked → `CARET_BLINK_MS` blink, restarted by a key, off with `editor.caretBlinkingEnabled` false |
| wheel, one notch | 30 px, not row-aligned | not built: pixel scrolling needs the row above the screen in `Snapshot`, the paint, the hit test and the selection all offset by the part row. Left |

**The Linux caption (built 2026-12-11, at gpui 0.3.0).** A window asks for client
decorations through `WindowOptions::window_decorations` (`window_frame::request`, Linux
only). Wayland honours it through `zxdg_decoration` (the compositor may insist on its own
frame; GNOME gives client-side anyway); X11 honours it only when a compositing manager runs
(without one the window stays system-decorated, as under `xprobe.py`'s Xvfb, whose scenes
therefore show no caption). Only when `Window::window_decorations()` says
`Decorations::Client` does WEEP draw anything of it (`toolbar::Caption::of`,
`window_frame::client_decorated`):

| what | Fleet (Linux) | WEEP |
|---|---|---|
| the buttons | three round buttons 20 across, centres 1177, 1217 and 1257 of 1280, filled grey, a white glyph: minimise, maximise, close | the same size and end (`LINUX_CAPTION_BUTTON` 20, `LINUX_CAPTION_END` 13, measured), closer together and to Settings: `LINUX_CAPTION_GAP` 8 for Fleet's 20, `LINUX_CAPTION_LEAD` 10 for Fleet's 27 (the owner's ask, 2026-12-11, a deviation from Fleet). Estimates: the fill (`icon_primary` at 30 %, hovered 45 %, close hovered the Windows caption's red), the glyph's size (`LINUX_CAPTION_GLYPH` 8, the Windows caption's drawings). `WindowControlArea` is hit-tested by Windows alone, so they are clicked: `minimize_window`, `zoom_window`, and the close as the system's close button (`CaptionClose`, the unsaved question first) |
| the bar's empty part | not probed | as on macOS (`empty_part`): a drag past 3 px moves the window (`start_window_move`), a double click maximises or restores, and a right click opens the compositor's window menu (`show_window_menu`). WEEP's own choices |
| resizing | not probed | WEEP's own: a band `RESIZE_BAND` 5 deep along each edge inside the window, its ends within `RESIZE_CORNER` 14 of a corner resizing both ways (`window_frame::bands`, tested), with the resize cursors; none on a tiled side, none maximised or full screen. Estimates. No shadow is drawn |
| the corners | square | WEEP's own: on Wayland round, `WINDOW_CORNER_RADIUS` 10 (an estimate), the window's background transparent behind them; square at a tiled side, maximised, full screen and on X11 (`window_frame::radii`, tested) |
| the switch | none | `weep.window.customTitleBar` (WEEP's own, default on; Settings, General): off asks for the system's title bar, read live in open windows |
| the border | 1 device px `#E2E2E2` on all four edges (one dark theme) | 1 device px in the theme's `border` on each free edge (an estimate: the key is unknown) |
| the window's least width | 352 | with the caption the right group needs more: `least_window_width` counts the caption where the session is Wayland (on X11 the answer comes only with the window, and whole buttons give way as after a zoom) |
| the tui skin | none | the Windows caption's three marks on the bar's one row, clicked |

Seen on a headless weston through `WEEP_KEYS`; not yet on GNOME, on X11 under a compositing
manager, or with a tiled window.

## M10 forms: merge-editor (2026-12-02, Linux, `xprobe.py`, displays 95 and 195)

Fleet 1.48 on the git probe's `make-conflicts.py merge` fixture, then WEEP on the same steps.
New Fleet shots (scratch, `fleet-shots/merge-editor/`): `tag-01`, `tag-02` (the tag's
"Resolve Conflicts..."), `merge-25` (» taken, the other arrow hovered), `merge-26` (undo in
the result pane), `merge-27` (typed into a conflict), `merge-28` (the tab closed and opened
again), `merge-29`, `merge-30` (the file in an editor, "Accept Both" clicked). WEEP's are
beside them in `weep/`.

**What Fleet showed.** The result pane is an editor whose text is the merge's own: Ctrl+Z
there undoes an arrow's accept (merge-26); typing in a conflict leaves it a conflict, washed
`diff.conflict` with both arrows, the typed rows marked by the 3 px line-status bar
(merge-27); closing the Changed Files tab and opening the file's card again keeps the typed
result (merge-28); after "»" the other side's arrow is gone, also under the pointer
(merge-25), so "both" is had by typing; an accepted change's result rows have **no** wash
(merge-25; merge-08's blue was the focused caret line). The file opened by the pencil still
holds git's markers while the card holds its own result (merge-29): two texts in Fleet too.
A chip replaces its block in the document, unsaved, the caret at the block's start
(merge-30). The tag's "Resolve Conflicts..." opens a second **Git tool** tab in the left
panel with the commit field focused and "Resolve conflicts" selected (tag-02), not the
Changed Files tab.

**Built.**

| element | WEEP now | source |
|---|---|---|
| the result | a document of the merge (`diff_view/merge.rs` `MergeResults`: one per conflicted file's three stages, shared by every card, kept with its undo while WEEP runs, written to `.git/weep/result-*` 300 ms after each edit), starting as the base's text | merge-26, merge-28; the delay is WEEP's |
| the middle pane | an `EditorView` on it, hosted at its full height (`editor/embed.rs`: no vertical scroll of its own, no thumb, no folds, wraps, code vision, inlay hints, breakpoints or run icons; its gutter the card's: numbers right at 35.33, text at 42); caret, typing, undo, indent guides; the right click opens the editor's menu (`DiffViewEvent::EditorMenu`); the caret line only while focused | merge-03, merge-07, merge-08. Relative to the pane the numbers and text sit 0.5 left of Fleet's (number ink 28.5 in against 29); the pane itself is 1 left (the card's thirds, not this lane's) |
| filler rows | the card's aligned rows: an empty row in the result is an interline block of the editor's display map after the line before it (`Embed::fillers`), or a gap above the editor before its first line. Chosen over padding the sides around a free-running editor because Fleet's middle pane has the gap rows inside the editor: no number, the indent guide broken there (merge-03, rows 15/16) | merge-03 |
| arrows, "Merge Simple Changes", Accept menus' second rows | edit the document, one undo step each (`Buffer::set_text`, only what differs) | merge-26 |
| the looks | a change is resolved only when a side's lines (or both) are taken whole (`Merge::is_taken`); typed (`Resolution::Edited`) it stays washed with its arrows; resolved result rows are unwashed; the bar beside every result row that differs from the base (`Merge::changed_rows`) | merge-25, merge-27 |
| "Mark Resolved" | `Repo::mark_card_resolved` with the document's text: nothing chosen, the file added as it stands; else the document's text (`text_for_file`, the base's line endings) written and added, but never over a file edited by hand (`work_untouched`, `mark_plan`). The file open in an editor with unsaved edits refuses Mark Resolved and Accept All (`MarkPlan::unsaved`), the toast saying so. The second pass below has every kind | Fleet's, below; the guards are WEEP's rule |
| the editor on a conflicted file | while git holds it unmerged (`Document::merge_conflict`, set with the git status): each marker block's `<<<<<<<` and our lines, their lines and `>>>>>>>`, washed `diff.conflict` (the `=======` and a diff3 `|||||||` part not); a bar in `editor.gitDiff.background.conflict` where the line status stands, the line status itself hidden on the block's rows; chips 8 after the marker text, "Accept Yours" and "Accept Both" on the opening line, "Accept Theirs" on the closing one, 8 apart, solid `editor.gitDiff.background.conflict`, the label 12 px `text.primary` at half strength over it (Fleet's `#BFA477`), 8 padding, 0.5 inside the row; a line-end note gives way to the chips. A click is one undoable edit, caret at the block's start, unsaved | merge-20, merge-21, merge-30; `MARKER_CHIP_*` in `theme.rs` (gap after the text, font, radius and the hover `#9F680C` at 40 % estimates; Fleet's hover is `#67522D`, no key). The bar sits at WEEP's line-status place (the Windows measure, -1.33..3.33); Fleet on Linux draws both at 0..4 |
| tui skin | the editor's chips as `[ Accept Yours ]` cells in `editor.gitDiff.background.conflict`, the block's rows filling their cells `diff.conflict`; the card's result column stays rows of the document's text (arrows and buttons edit it), **not an editor**: a gap | WEEP's own |

**Not done, said plainly.** The tag's "Resolve Conflicts..." still opens the Changed Files
tab (Fleet: a Git tool tab, tag-02; the tag menu belongs to the workspace and `git_tool.rs`
lanes). Not looked at on screen, in Fleet or WEEP: Skip in a rebase, the both-added and binary
cards with the editor, "Accept All" refused (the same guard as Mark Resolved, which was seen
refusing over an unsaved editor). The tab does not scroll to follow the hosted editor's caret
when it leaves the visible part (arrow keys past the bottom). Stale server diagnostics after a
chip stay at their old offsets until rust-analyzer publishes again.

### Second pass: what "Mark Resolved" stages, every kind (displays 95 and 195)

The walkthrough found that "Mark Resolved" on a modify/delete card with nothing chosen wrote
the base's text (`gone_them.txt` lost main's edit), and the fixes lane saw Fleet stage the work
tree's file instead. Fleet 1.48 on a fixture with every kind at once (the session's
`merge-editor-lane/mk2.py`: `make-conflicts.py merge` plus a second modify/delete pair and
`old.txt` renamed to `a.txt` on main and to `b.txt` on feature, which gives DD, AU and UA),
the index (`git ls-files -s`) and the files read before and after each click; shots
`fleet-shots/merge-editor/resolve-*.png`.

| case | Fleet: the index after, the file | WEEP now |
|---|---|---|
| both modified (UU), nothing chosen | stage 0 = the work tree's blob, **git's markers in it** (`6709ccd`); nothing written | the same |
| both modified, one conflict taken with "»", the rest left | the result written (the base's lines where nothing was taken) and added | the same |
| both added (AA), nothing chosen | the file with its markers added (`8b4db7f`), as merge-12 | the same |
| deleted on both (DD, a rename to two names) | the path leaves the index, nothing on disk; the card showed the base in red washes (`resolve-g01`) | the same (`git rm`); the card's washes not compared |
| added by us (AU), nothing chosen | the file as it stands added (ours' blob) | the same |
| modify/delete (UD, DU), nothing chosen | the side that kept the file, as on disk (`148e343`, `23d3ab3`; the fixes lane's m01-m04) | the same |
| modify/delete, the deleting side taken with "«" | **an empty file** written and added (`e69de29`), not the deletion | the same (was: the file removed, an estimate) |
| modify/delete, the keeping side taken with "»" | that side's text written and added | the same |
| modify/delete, typed into the result | the typed text written and added ("deleted on main, edited on feature TYPED\nline two") | the same |
| typed, then undone back to the base | as nothing chosen: the file as git left it (`resolve-g22`) | the same (`result_chosen`: the base's lines, line endings aside) |

So the rule is one: the result is written only when it is no longer the base's text; else
nothing is written and the work tree's file is added (or its absence). WEEP's own guard on
top: a result that is chosen is never written over a file edited by hand (refused, the file
left unmerged), and a file with unsaved edits in an editor refuses either way. A file edited by
hand with nothing chosen is added as the hand left it, as Fleet would. Tests on real
repositories: `weep-git` `conflict::tests::marks_resolved_as_fleet_does_for_every_kind`.
Not run on WEEP's screen this pass (the change is all in `Repo::mark_card_resolved`, which
the card calls with its document's text).

## M10 forms: problems-forms (2026-12-02, Linux, `xprobe.py` scale 2, displays 92 and 192)

Fleet 1.48.261 with Smart Mode (`--trust`) on the fixture with one error added after the `None`
warning (`fn extra() -> u32 { let value: u32 = "a string that is certainly not a number of any
kind"; value }`, line 39), stepped by hand and then as the scene `problems-forms`
(`tools/fleet-probe/scenes/problems-forms.json`); WEEP the same scene (its server sends no `None`
warning; a second run adds an unused variable and a second error for the sort). Fleet's shots
are in the session's `fleet-shots/problems-forms/` (`f-*.png` by hand,
`problems-forms-fleet-*.png` from the scene), not in the repo. Logical px; Fleet's borders are
one device px here, WEEP's 1 logical px, so a padding is the measured distance less 1. The new
sizes are `metrics::PROBLEM_HOVER_*`, `PROBLEMS_EXPANDED_*` (the M10 ones), `PROBLEMS_TAG_GAP`,
`PROBLEMS_ROW_LINE_GAP`, `SPLIT_BUTTON_*`, `QUICK_FIX_*` and `MENU_HEADER_HEIGHT`; the code is
`crates/weep/src/editor/problems.rs`, the preview `weep_lsp::preview`.

| surface | Fleet | WEEP now |
|---|---|---|
| hover card | the pointer resting on a problem: a popup card (`popup.*`) whose top is the row's bottom and whose left is the hovered char's left (765.5 and 695.5 for chars at 765.8 and 695.6; a card that would leave the window moves left), the filled icon (a red disc with a white "!") in a 16 px box 12 in, the message semibold 8 after it on 20 px lines, 10 above and below (one line: 40 tall, `error-hover.png`), at least 324 wide (a short message: 524-848) else 12 right of its widest line. With Smart Mode a line of links under the message: the primary fix in `link.text.default` with its chord 4 after in `text.tertiary` ("Rewrite as raw string Alt+Shift+Enter"), "All fixes... Alt+Enter" 12 after; then 8 under them a 1 px rule in `popup.border` across the card and the server's documentation of the symbol under it, 12 in (`f-hover-err3/4/5.png`) | the same (`render_problem_hover`): left 766, top on the row's bottom, icon ink 778.5-792 (779-791.5), text 802 (802), rule 58 under the top (58), message ink to 1098 (1098.5); the links 2-5 shorter (text widths), so the card ends at 1171.5 against 1178.5; a link applies the fix, "All fixes..." opens the quick fixes popup under the problem; the documentation is WEEP's hover lines. The pill is gone |
| chords | Fleet writes "Alt+Shift+Enter", "Alt+Shift+R", "Ctrl+Shift+E": Ctrl, Alt, Shift, and Return as Enter | `keymap::presentable_on` orders the modifiers so and spells Return "Enter" (was "Shift+Alt+Return") |
| widget header | errors and warnings both: two tags, "1 error" in the error colours and "1 warning" in the warning ones, 4 apart (1079.5-1133.5, 1137.5-1201; `f-widget.png`) | two tags (`PROBLEMS_TAG_GAP`); the "2 errors, 1 warning" estimate is gone. The closed badge with both (a red count with an orange edge behind it, `f-main.png`) is not built |
| widget rows | the other rows' icons are outlines (`errorOutline`, `warningOutline`); a server's multi-line message on one line ("mismatched types expected \`u32\`, foun..."), cut about 8 before `:39` | outline icons; `problems::one_line`; 6 before `:line` (estimate) |
| sliders menu | "Sort by" in `text.secondary` over "Line Number" and "Severity", a check before the current one (16 px box 8 into the row, label 4 after it); the frame 1128.5-1268 x 105-203, 3.5 under the button, its right edge 4 inside the island's; the header 29.5 tall; no tooltip on the button in 1.2 s (`problems-sliders-menu.png`, `f-sliders-menu*.png`) | the same through `menu.rs`'s new `MenuEntry::Header` and a check `MenuIcon` (`workspace/smart.rs` `problems_sort_menu`): 106-205.5 (1 lower at the top: WEEP's borders), 1127.5-1270.5 (WEEP's island ends 2 further right, the known platform difference, and the frame is 3 wider) |
| Severity | errors first, by line within a severity (the error at 39 over the warning at 34, `f-sorted-severity.png`); Ctrl+E still goes by line (34 first, `f-ctrle1.png`); kept for the session | `problems::sorted_order` (tested), a global for every editor (estimate: Fleet has no settings key for it); Ctrl+E unchanged |
| expanded card | 6.5 past the card at each side (901-1261 on 907.5-1254.5) with a 1 px border; first or last its border over the card's, else on the rows' boundary (145); the filled icon; the message wrapped between words only ("found" / "\`&str\`") on 20 px lines, its first ink 15 under the top; `:39` 16 from the right; the first fix as a split button 20 tall 52 under the top (159-179), 14 over the bottom (86 tall for two lines): `button.dangerous.*` for an error, `button.warning.*` for a warning, the label 8 in, a 1 px `separator.default` 2 short of each end, a chevron box of 19.5; tooltips "Apply Primary Quick Fix Alt+Shift+Enter" and "All Fixes"; the chevron opens the fixes popup (no header) under it, 2 lower, and turns up (`f-ctrle2.png`, `f-split-hover.png`, `f-chev-*.png`) | the same (`render_expanded_problem`): 86 tall, the button 52 under the top, text 946 (946), separator 1082 (1084.5: the label 2.5 narrower), `:39` 17.5 from the right (16.5); wrapping between words by laying the words out in a wrapping row (gpui's own wrap broke before a backtick). The card itself keeps its Windows size (358.67 wide, 11.33 in): on Linux Fleet's is 347 wide, 17.5 in, so WEEP's expanded card is 9 wider (platform difference, not changed). The fixes listed are every code action at the problem (Fleet's: "Extract into variable"... after the fix), the server's preferred or first quick fix first (`problems::primary_first`). Weak warnings and infos take `button.secondary.*` (estimate) |
| quick fixes popup | Alt+Enter: a card whose left is the caret's x and whose top is the row's bottom: a header 38 from the outer edge (the filled icon 14 in, the message semibold 8 after it, 63.5 of room after the message), a 1 px `popup.separator`, rows of 26 5 under it (the focused wash 24 tall, 6 in from the edges, the label 12.5 into it), 5 under the last row a 27.5 `popup.footer.background` strip with "Preview fix Ctrl+P" 15 in; 469.5 wide for the warning's message (`quickfix-popup-81.png`, `f-qf39*.png`). Up/Down move, Enter applies, Escape closes; disabled actions greyed (not seen) | the same (`render_quick_fixes`): header 38, separator at 38-39, wash 6 under it 24 tall, footer 27 + 1, 181 tall for four rows (Fleet 155 for three). Over the row when there is no room under it (Fleet's own flip was not seen: estimate) |
| preview | under the popup 10 apart (over it when there is no room under it); its width; the changed lines only (`quickFixes.preview.contextLines` 0), dedented, each with its line number in the new text in the editor's face, the text 8 after it, on the editor's line height 5.5 inside; an inserted word washed `diff.added.word` (`#1C5543` over the card: "r#"), a replaced one `diff.modified.word` (`#164B86`: "none", "const VAR_NAME: &str", the ": " between two changes taken in), an inserted line washed from its first char to its last; with `quickFixes.preview.mergeDeletesInserts` false the deleted words stay in the line in `diff.deleted.word` before the inserted (`f-nomerge-*.png`), so the key's default is true. Shown when the popup opens; Ctrl+P (`show-quick-fixes-preview`) hides and shows it; the chevron popup has it at its left, 10 under its top. None of the `quickFixes.*` keys is on Fleet's Settings pages | the same: the fix's edit resolved first when the server sent none (`codeAction/resolve`, kept for applying), laid out by `weep_lsp::preview` (tested against Fleet's three previews and the unmerged one); the two keys read (`weep-settings`); the hidden state kept for later popups (estimate); Ctrl+P bound in a `QuickFixes` context, so it is `goto/file` elsewhere. `quickFixes.preview.useRealDiff` and `.showByDefault` are not read. The chevron popup's preview width and place are estimates (Fleet's is mostly hidden under the popup) |

What was seen and not built: Fleet's Escape after the chevron's popup left the widget closed in
the scene's run; Fleet's popup opened on "Extract into constant" once (the selection kept from
the chevron's popup?); the light theme was looked at on WEEP only. The tui skin: the widget's
order and a ` ≡ ` sort button on its title, the quick fixes as a box with the preview box under
it (`docs/tui-skin.md`); its hover stays the one-line tooltip with the message.

## M10 forms: leftovers (2026-12-02, Linux, `xprobe.py` displays 101 and 201, scale 2)

**The terminal's pixel scrolling** (scene `terminal-scroll`; Fleet's shots kept as
`fleet-shots/leftovers/terminal-scroll-*.png`). Fleet ran zsh, WEEP bash; `seq 1 200` in both.

| what | Fleet (Linux) | WEEP now |
|---|---|---|
| the rows' room | 512-772 (260 px: 11 rows of 22 and 18 over); a full-screen program's rows start at its top (`less`: cap tops 518 + 22k) | the same: the view runs to the island's bottom (`TERMINAL_PAD_BOTTOM` 4, an estimate, now 0, measured) |
| at the bottom with scrollback | the last row ends on 772; the 18 px left over show a part row of the scrollback at the top, cut by 4 (cap tops 514 + 22k) | the same, 513.5 + 22k (`weep_terminal::pixels::place`, tested) |
| one notch | 30 px, not row-aligned: cap tops 522 (1 notch), 530 (2), 532 (5), 524 (4 after 5 and one back); part rows at the top and bottom | `TERMINAL_WHEEL_LINE_PX` 10 a line gpui reports (3 a notch on Linux): 521.5, 529.5, 531.5, 523.5, all within 0.5. Windows and macOS not seen (estimate: gpui's lines per notch there) |
| as far back as it goes | (not shot) | the scrollback's first row on the view's top |
| output arriving while scrolled back | the view keeps its text (`late` lines arrived below); no scroll-to-bottom button in two runs (`late3`, `hov1`, the pointer over the bottom right too) | the view keeps its text (Alacritty's offset follows) except within the first row back (offset 0); WEEP's button still shows: a difference left open, Fleet's `scrollToBottom.*` keys are drawn somewhere not found |
| a typed key | back to the bottom (`typed` = `long`) | the same |
| a press and a drag over the part row | the selection starts on the part row (`drag`) | the same row (`Terminal::cell_at`, tested against a shell with the selection's text); Fleet paints a multi-row selection to the row's end, WEEP to the text's end: a form difference left |
| the wheel over `less` (no mouse mode) | nothing: no arrow keys, the screen unmoved (`less-wheel`) | the same (WEEP sent arrows before); the tui skin keeps arrows and whole rows |
| the wheel with the mouse asked for (`?1000h`) | one X10 report a notch (`terminal-scroll-mouse`): `ESC [ M a …` for a notch up, 65, where xterm's wheel up is 64 | one report a notch, xterm's buttons (64 up, 65 down; SGR when asked, `keys::wheel_report`, tested). Fleet's 65 for up was not copied: looks like Fleet's own slip, one run |

The search's matches, the caret and the IME box follow the part-row offset (`Snapshot::above`,
`first_y`; `searches_a_shells_scrollback` and `scrolls_by_pixels` tested). A part row is cut
at the rows' top (512), not the island's.

**Theme keys.** Every string literal in `crates/` that is a key of Fleet's resolved themes,
against each bundled theme: 9 colour keys and 10 text attributes missing from all three
(`dragAndDrop.background`, `.border.default`, `.border.highlight`, `parameterInfo.match.text`,
`scrollToBottom.gradient1|2.default|hovered`, `settings.modified.indicator`;
`diff.added|deleted|modified|conflict.resolved`, `diff.conflict`, `editor.rename.current`,
`editor.rename.entries`, `problem.warning.weak`, `identifier.method.static`,
`string.formatItem`). Added through `make-weep-themes.py` (its prefixes and attributes) and
regenerated: only insertions in the three files. Fleet's `dark_purple` has no `scrollToBottom.*`.
What changes (values against the fallbacks they replaced; looked at as values, not on screen):
the drop target's border `#2A7DEB` → `#0870E440` (fainter) in dark and light; the parameter
info's match `#8FBDFF` → `#71A3EF` dark, `#1D61BA` light; the Settings modified mark `#CDA261`
→ `#BD8128`; the scroll-to-bottom button grey → violet `#685AFB` at 15-30 %; the merge editor's
resolved borders and conflict wash unchanged in dark, lighter in light (alpha 0x33-0x4D for
0x80); the inline rename's other entries opaque `#14835E` → `#234939` dark, `#D2E7DB` light; a
weak warning's underline and scrollbar mark, which cascaded to `problem.warning`'s yellow, now
grey (`#646B71` dark, `#C3C5C9` light); static methods and format items in Fleet's colours
instead of their parents'. `editor.rename.current` is a border in Fleet's file; `theme.rs` read
it as an underline (so dark_purple's `#93A6F5` never showed): now read as a border. A weak
warning's line-end note was `problem.warning.weak` (1.7:1 on white in light): now
`text.secondary` (4.7:1 light, 5.6:1 dark), as a warning's note moved to the terminal yellow.

**Resolve Conflicts.** The Merging tag's row opens the Git tool with its commit field focused,
as Fleet's (`tag-02`); Fleet opened a second Git tab for it, WEEP selects its one Git tool.

## M10: a walk through the merged tree (2026-12-02, Linux, `xprobe.py` display 99)

WEEP only, no Fleet: the merged tree of the seventeen M10 lanes used as a person would, to find
what broke where lanes met. Release build, scale 2, scratch `WEEP_CONFIG_DIR` and XDG folders
per run (`XPROBE_KEEP_CONFIG=1`, new in `xprobe.py`, keeps them across launches for session
restore; a workspace of `-` starts WEEP with no argument; `xprobe.py windows [N]` lists the
editor's windows and makes the N-th the one later steps go to). Fixtures from
`make-fixture.py`, `fixture-tests.py` and `make-conflicts.py` (`hunks`, `merge`, `rebase`, a
local bare origin; `target/` excluded in each clone, else rust-analyzer's check fills the Git
tool). Results were read off git, the files and `ps`, not the screen alone. Shots in the
session's scratch, `walkthrough-lane/shots/` (the half-size copies in `shots/v/`).

**Seen working.** The start page with no argument; New File from it (a scratch workspace);
Ctrl+Q with unsaved edits (the dialog; Save All wrote, Don't Save discarded, the process ended);
`session.json` and `weep` with no argument reopening one and two windows; closing the last
window to the start page, Ctrl+Q there writing an empty session; quitting with a run going
(the run's `sleep` was stopped, no question asked); two windows on one file (autosave on the
focus change kept them in step). Typing, undo/redo, Tab through completion, a snippet's
tabstops and a typed prefix, Ctrl+N expanding `impl` and falling through to New File without
a prefix and in the Files tool, Escape ending the snippet session, the quick fixes, the
problems widget; Page Down, the find bar's match under its band, a read-only file (the
tooltip, nothing typed), a file deleted on disk (the struck-through tab), one changed on disk
(reloaded), one past `localBigFileMinimumThreshold` (the empty state). Smart Mode: completion
with a snippet item, rename (F2, typing, Enter, one undo for every occurrence; Ctrl+S during a
rename keeps the typed text and writes it), quick fixes with the preview and Ctrl+P there and
Go to File elsewhere, the hover card, go to declaration and the inline usages, code vision,
inlay hints, the toolchain selector from the status item and from Settings' workspace scope
(choosing 1.100 wrote the workspace entry and restarted rust-analyzer with `CARGO`, `RUSTC`
and `RUSTUP_TOOLCHAIN` of 1.100, `/proc/<pid>/environ`; choosing back removed it). Git:
staging, unstaging and reverting single changes ("»" edits the document, undo in the editor
brings the card's change back), commit, amend, push with "Do not ask again"
(`git.push.confirm: false` written), pull, a new branch, checkout from the branch menu, a merge
resolved through the card (arrows, typing in the result, undo, Mark Resolved, Continue: a
two-parent commit) and through the editor's chips (they show once the git refresh marks the
file unmerged, a second or two after it opens), one aborted, a rebase with Skip, blame, History.
Tools: the panel Search tool (history with Alt+Up, replace field), the popup Text Search, Goto
`file:line`, Snapshots (make, diff, restore with its dialog, delete), toasts, the bell's popup
and mute, the terminal with its search, Tests from a gutter icon (the tree and the output),
the Cargo tool. The tui skin and the light theme looked at for the panels, the rename, the
Changed Files cards and Settings.

**Fixed here** (each small, its cause found):

| what happened | cause | lanes |
|---|---|---|
| After Escape on a menu opened without a view to go back to (the branch menu, the linter item's, the terminal tabs', the bottom panel's `+`) no key reached the window, Goto and typing included | the menu kept the focus as it closed; `open_menu` now gives such a menu the view focused as it opened (`ContextMenu::return_focus_or`) | git-forms (branch menu) meeting the menu's older `None` callers |
| A change's checkbox in Changed Files, while its file's document had an unsaved "»" revert, staged the disk's whole file, the reverted change included (`git diff --cached` showed it), and the card then showed every change staged | `hunk_state` falls back to the file's state while the document differs from the disk, and the click fell through to the file's checkbox; the click now saves the document and stages nothing, the next one stages the change | diff-forms ("»" edits the document) meeting the hunk staging |
| The conflict card's result did not scroll to follow its caret (typed text went off screen) | the hosted editor never scrolls itself and nothing told the tab; the editor now hands its caret row to the host (`take_embed_reveal`), which scrolls (`editor::follow_in`) | merge-editor |
| "Mark Resolved" on a closed conflict card did nothing at all | the act needs the card's loaded three panes; the click now opens the card (marking stays the next click, on a result the user has seen) | merge-editor |
| Typing a space in a comment opened a popup of every snippet | with the server answering nothing, the snippets were added with an empty prefix; now only a typed word or Ctrl+Space brings them | snippets meeting Smart Mode's completion |
| Goto `lib.rs:30` on a file not yet open put the caret on line 30 and left the view at the top | `center_cursor` returned on a view with no height yet; it now centres at the first frame as `center_cursor_always` does | older, seen through the M10 Goto |
| The tui panel strip dropped the active tool's tab once five tools did not fit (Snapshots, the lane-reported suspect) | the strip kept tabs from the first while they fitted; the active one now always shows, in place of the last ones (`tui_tabs_shown`, tested) | history (a fifth tool) meeting the tui strip |
| Ctrl+Enter in the commit field (its placeholder says so) committed nothing | no text field bound it; it submits the field now (Cmd+Enter on macOS) | older |
| The recent files shown since the last panel change were lost on quit: a restored workspace's empty pane said "No recent files" | the layout was written only on panel and run events; it is written as a window closes and as WEEP quits | start-forms (the empty pane's list) meeting the layout |

The comments that named `local.bigFile.minimumThresholdMb` now name the key WEEP reads,
Fleet's `localBigFileMinimumThreshold`.

**Open**, most harmful first:

1. A click where the Git tool's options button stood lands on the widened "Amend Commit"
   button once Amend is on, and amends HEAD at once (a new commit id with nothing staged and
   the message unchanged; `git log`). Fleet's button moves the same way (diff-forms'
   `tool-04-amend-checked.png`); whether Fleet's Amend is enabled with nothing staged was not
   seen. Not changed: the geometry is Fleet's. *Left for the user's decision (fixes lane).*
2. "Mark Resolved" on a modify/delete conflict nothing was chosen for writes the base's text,
   dropping the side that edited the file (`gone_them.txt` lost "line two, edited on main").
   By the merge-editor lane's rule (the result as it stands); now reached only from an open
   card, where the empty choice is visible. *Settled (merge-editor lane, second pass): WEEP
   now adds the work tree's file as git left it when nothing was chosen, as Fleet does.*
3. The Settings tab in a narrow pane (both side panels and the bottom panel open, 528 px):
   its column is centred and cut on the left, so the page list, the search field and the
   scope chips cannot be reached (`shots/v/135-settings.png`). *Settled (fixes lane).*
4. The Notifications popup closes neither with Escape nor when another popup opens; a click
   on the bell while it is open closes and reopens it (the outside click closes, the bell
   toggles), so only a click elsewhere closes it. The mute is not kept across a restart.
   *Settled (fixes lane).*
5. The Snapshot tab stays on the old diff after its snapshot is restored; clicking the row
   again says "No differences" and leaves the stale tab. *Settled (fixes lane).*
6. Enter on the Git tool's selected row does nothing (a double click opens Changed Files).
   *Settled (fixes lane).*
7. Goto `main.rs:25:15` (line and column) finds nothing; `:25` works. *Settled (fixes lane).*
8. Looks: the status bar's breadcrumbs of a scratch file outside the workspace (an absolute
   path starting "/ /") run under the next item; undo back to the saved text keeps the tab's
   dirty dot (so quitting asks); a completion popup opened by a typed character stays open
   after Ctrl+Z removes it; "Group by Directory" with no change shows a root row "hunks 0
   files"; the big-file state offers "Open in Dolphin" whatever the file manager; in the tui
   skin the toasts are see-through (the right panel's text shows through them,
   `shots/v/131-tui-rename.png`); rust-analyzer's "Failed spawning proc-macro server" comes
   twice per start (this machine's nixpkgs server, not WEEP). *All settled by the fixes lane
   except the last (not WEEP's); "Open in Dolphin" was right on this KDE machine.*

Not walked: a debug session (no `lldb-dap` on this machine: WEEP's notification says so),
Alt+click on a run icon (openbox takes Alt+click to move the window; the icon's popup was used),
Coverage (no `cargo llvm-cov`), the Git menu's rows one by one and History's chips (the
git-forms lane is on them).

## M10: every scene on the merged tree (2026-12-02, Linux, `xprobe.py`, displays 98 and 198)

The seventeen lanes' patches merged three-way (`m10-base-11`), built once in release, and every
scene in `tools/fleet-probe/scenes/` played on Fleet 1.48.261 (display 98) and WEEP (198), each
on a fixture made anew: `make-fixture.py`, or `make-conflicts.py hunks` for `hunks` and
`confirm-check`; `--trust` for `smart`, `problems-forms` (with its error line appended to
`src/main.rs`) and Fleet's `toast` (with `RUST_SRC_PATH=/nonexistent/rust-src`); WEEP's `hunks`
and `confirm-check` with `--hide cargo,rust-analyzer,rustup`. Then `compare.py` on every pair
with scan lines, fixes, and the changed scenes played again (Fleet's `confirm`, `dialogs`,
`toast`, `smart`, `problems-forms`, `run`, `goto`, `find-tab`, `terminal-linux`, `fold`, `scroll`
and `empty-pane` twice, `goto` six times; WEEP's whole list twice and the popup scenes a third
time after the shadow). Shots in the session's scratch (`scene-verify-lane/out/r1` to `r10`),
not in the repo.

**What the merge broke: one thing.** `confirm-check` and `hunks` clicked WEEP's Push at
(133, 482), where the search-forms lane found it; the diff-forms lane rebuilt "Unsynced commits"
with Push at the row's right end (320, 482), so on the merged tree WEEP's shots had no dialog.
The scenes' steps are moved (a scene defect born of the two lanes meeting). Nothing else that
two lanes touched (the focus rings, the dialogs, `editor.rs`, `diff_view.rs`, `theme.rs`) fails
where it passed before: `rings`, `editor`, `find` (five shots), `fold` (five), `caret-outline`,
`caret-thin`, `wrap`, `empty-pane`, the frame of `confirm`, the hunk card's washes and words
(`hunks`, within 1) and the Search tool's fields and rows (`search-forms`) pass as their lanes
left them.

**Fixed in WEEP (constants and one rule; each measured here):**

| what | Fleet (Linux) | WEEP before → now |
|---|---|---|
| panel tabs | a text tab keeps its box whether selected or not: labels at 21, 67, 130.5, 168.5 with Files or Git selected; Files 14-56 around its label; Git 121-157 (a short label's tab is 36 wide, centred); 5 between boxes (`git-fleet-git-tool`, `search-forms-fleet-*`) | the selected tab 6 in, the others 9, so selecting Git moved Files and Search right by 3.5 and gave Git 127-157 → `PANEL_TAB_PAD_X` 6 for all, `PANEL_TAB_MARGIN_RIGHT` 3, `PANEL_TAB_MIN_WIDTH` 36 (`PANEL_TAB_SELECTED_PAD_X`, batch 3's estimate, gone): Git 121-157, Files 14-56 (settled) |
| popup shadow | 5.5 above the frame, 13.5 at the sides (less near the top corners), 22 below; darkest (`#050505`) under the bottom edge (`goto-fleet-tools`, `confirm-fleet-delete-folder`) | blur 8 offset 2: 14 above, 16 at the sides, 16 below → `POPUP_SHADOW_BLUR` 6.75, `POPUP_SHADOW_OFFSET_Y` 8 (gpui's blur reaches about twice its radius): Goto's side edge 287 against 287 (was 284.5), the dialog's top 57 against 58.5. Every popup shares it; Fleet's tail below is still about 3 longer (settled within that) |
| file status badge | 21 in from the island's right edge: fill 1231.5-1250.75 on a 1272 island (`run-fleet-clean`) | 22 (Windows' 22 on 1274) → `FILE_STATUS_RIGHT` 21 on Linux, 22 elsewhere (platform difference; the problems widget's header moves with it) |
| toasts and Notifications | 952-1272: 320 wide, 8 from the window's edge (`toast-fleet-toast`) | 955-1273.5 (Windows' 318.67 and 6.67) → `NOTIFICATIONS_WIDTH` 320 and `NOTIFICATIONS_RIGHT` 8 on Linux (platform difference): 952-1272 |
| the bell's tooltip | none while the Notifications popup is open, the pointer still on the bell (`dialogs-fleet-notifications`) | "Notifications" over the popup's header → not shown while it is open (`ToolbarState::notifications_open`, both skins) |

**Scene defects fixed** (the steps or the scan lines, never a comparison): `confirm-check`,
`hunks` (WEEP's Push, above; `hunks` also says WEEP runs with `--hide`, or its flycheck lists
`target/` in the card); `dialogs` (Linux steps: a fresh tree, notes.txt at 400, Fleet's bell at
1094 and WEEP's at 1229, the row selected by a click before F2 because Fleet's right click and
Escape leave the root row selected, no delete step: a file's Delete... has no dialog in Fleet and
the folder's is `confirm`'s; WEEP no longer opens main.rs, whose reveal moved its rows);
`popups` (`fleet_linux` without the delete step: the click at 478 fell below the tree and
Shift+Delete cut line 11 of main.rs in Fleet's editor); `goto` (Fleet waits 3 s after typing,
clicks the editor before Ctrl+Shift+O: in two runs of six Fleet showed "Open a file to see its
symbols", and once the Actions list unfiltered at 1.5 s); `empty-pane` (the row scan at 220,
above the chords, and the column at 520, left of the recent rows' icons); `light` (the tab row
at 46 and the editor column from 30, as `editor`'s); `search-forms` (the fields column at 260
between the text and the toggles, to 215; the Replace row at 110; the results column from 132);
`run` and `smart` (the badge row at 84, above the icon's strokes); `surface` (the selection row at
78.5, above line 1's glyphs).

**The table** (last runs; "frame" = every edge of the surface the scan names within 1;
the rest are the reasons a scan still differs):

| scene | shots | result |
|---|---|---|
| `caret-outline`, `caret-thin` | 3 + 3 | pass |
| `editor` | 1 | pass |
| `empty-pane` | 3 | pass (after the scan fix) |
| `find` | 5 | pass |
| `fold` | 5 | pass |
| `wrap` | 2 | pass |
| `rings`, `find-selection`, `find-tab`, `gutter`, `splitters`, `surface2`, `terminal-linux` | | no scans; samples equal; looked at: as their lanes recorded |
| `light` | 5 | 4 pass (after the scan fix); `maximized` is not comparable (the maximised windows differ in size) |
| `confirm` | 4 | `folder-menu`, `notifications` pass; `delete-folder`, `cancel-hovered`: the frame, the buttons and every fill on Fleet's pixels; left: Cancel 2 wider (728.5 against 726: its label), the scan through the message's glyphs, and Fleet's shadow tail over the tiles (220.5 against 217) |
| `confirm-check` | 2 | the check box, its row and the buttons +0.0 to +1; left: the column crosses the message's glyphs (Fleet 126.5, WEEP 132) |
| `dialogs` | 3 | rename: the field on Fleet's row (Fleet's field has no row wash, white text and no VCS mark: form, left); the tree menu within 1 (Cut, Copy and Paste are disabled in WEEP: not built); the scans were for Windows' delete dialog |
| `hunks` | 5 | the washes, words and check box within 1 (`diff.modified` `#152A44` against `#142A44`: a blend); the push dialog's scans cross its text |
| `search-forms` | 8 | 5 pass; `menu`, `replace`, `scope`: the column meets the sliders icon, a different drawing (3.5) |
| `search-tool` | 8 | `empty` pass; the rest: the match fill `#5C4013` against Fleet's `#6C4B18` (below) and rows through text |
| `goto` | 8 | the field, ring, chips' row and first rows within 0.5; left: WEEP's 1 px popup border (0.5 in Fleet, known), WEEP's preview pane (Fleet shows none in an empty Everything or Files list and when no file is active: form), the Actions list's content (Fleet lists "Close Dialog" first: its actions are the popup's context), Tools' Active order (Fleet's is by use and changed between runs) |
| `popups` | 8 | `editor-menu` pass; tree menu within 1 but 2 wider (labels); the other menus' entries differ (form); recent workspaces: **Fleet lists no current workspace** ("No recent workspace found") where WEEP lists it (form, left) |
| `toast` | 3 | the frame 952-1272 after the fix; the messages differ (WEEP's comes from `/proc/self/mem`) |
| `run` | 18 | `popup-second` pass; the badge within 1 after the fix; left: the gutter scan through line 4's text and the folded `{...}`, Fleet's broken-file badge counts wider |
| `scroll` | 9 | 7 pass; `end` (Fleet still scrolling 1.5 s after Ctrl+End, known) and `main-end` (4 off, as editor-probe recorded) |
| `smart` | 17 | content: Fleet's server sends the `None` warning (amber badge), WEEP's does not (known); Jump to's frame within 1 (WEEP's 1 px border); the lightning card is at 997 in Fleet and 1134 in WEEP (known) |
| `problems-forms` | 9 | content as the lane recorded (one problem in WEEP, two in Fleet); the sliders menu's labels within 0.5 |
| `settings` | 9 | the column, tree and cards within 2 (the first control 2 low, known); WEEP's General card has a Skin row and no "Enable Vim emulation", and a Smart Mode page in the tree, so every later edge moves; after Page Down Fleet's search field keeps its focus ring, WEEP's loses it |
| `leftovers` | 6 | Windows scene (attach); the Settings shot lands on Code with a different scroll (WEEP shows the end of the page above) and wider gaps after a described check box (WEEP 72 between "Overrides tab size…" and the next row, Fleet 56): left for the Settings lane |
| `surface` | 9 | Windows batch 5: Fleet and WEEP reach different states (scroll, caret) from the same steps; `selection` ends 914 against 916 (Fleet's caret drawn after the selection) |
| `terminal`, `terminal2` | 8 + 7 | `hidden`, `toggled` pass; the rest: the scenes type PowerShell, and the column crosses the shells' text (Fleet zsh, WEEP bash). The terminal lanes still work there: reported, not changed |
| `git` | 6 of 10 | Windows batch 10 with attach: Fleet's Markdown opens beside a preview and wraps, the scene's README edit is on line 23 not line 1, and its later chords closed Fleet's Git tool. Fleet marks lines 23-24 for the two added lines where git and WEEP mark 22-23 (form, left). Left for the git lanes |
| `panels`, `tabs` | 7 + 8 | no scans. `panels`: after Alt+3, Alt+2 and Alt+3 Fleet kept both panels open where WEEP closed them (Fleet's toggle may focus an open, unfocused panel: not settled); the drags at Windows' coordinates moved nothing in either. `tabs`: the preview tab's hover sample differs (the scene's own note: WEEP's preview tab sits last) |
| `git2`, `git3`, `git4` | | Fleet only, ran to their ends |
| `settings-live`, `splits` | | WEEP only: theme, zoom and font follow the file; one buffer in two splits (Smart Mode's completion opens over the right split while typing) |
| `debug`, `debug-rest` | 20 + 14 | WEEP only. Fleet's Rust debugger is not on this machine (the Smart Mode pass above: "LLDB Debugger could not be downloaded nor it was found"), and the probes run offline |

Seen and left (forms no lane settled): Fleet's Search tool match fill is `#6C4B18` where
`search.match.background` (`#9F680C80`) over the island gives WEEP's `#5C4013`; the theme's key
does not explain Fleet's colour (WEEP's fallback for a missing key is Fleet's `#6C4B18`).
Fleet's Goto with no recent file is only the header, field and chips; WEEP's shows "Nothing
found" over a full-height popup with an empty preview. Fleet focuses the Git tool's commit
field when the tool opens. Text Search in Goto: Fleet's placeholder is "Search (Alt+Up for
history)", WEEP's "Search in files".

`coverage.py` against `tools/fleet-probe/out/`, before M10 (8d1bc50) → now: actions 162 → 166
of 203 (82 %), colour keys 211 → 239 of 684 (35 %), text attributes 44 → 54 of 157 (34 %),
settings keys 107 → 111 of 430 (26 %). What M10 added:

- actions: `go-to-next-history-item`, `go-to-prev-history-item`, `insert-snippet`,
  `show-quick-fixes-preview`;
- colour keys: `banner.background.inline`, `banner.inline.background`, `banner.inline.border`,
  `banner.inline.text`, `banner.secondary.background.error`, `banner.text`,
  `button.dangerous.focusBorder`, `button.dangerous.focusOutline`, `button.primary.focusBorder`,
  `button.primary.focusOutline`, `button.secondary.border.disabled`,
  `button.secondary.focusBorder`, `button.secondary.focusOutline`,
  `button.secondary.text.disabled`, `editor.gitDiff.background.conflict`,
  `editor.renamePostline.background`, `editor.renamePostline.border`,
  `editor.renamePostline.description.text`, `editor.renamePostline.usages.text`,
  `gitBranchTag.remote.border`, `gitBranchTag.remote.text`, `popup.closeIcon.default`,
  `tileButton.off.background.default`, `tileButton.off.background.hovered`,
  `tileButton.off.background.pressed`, `tileButton.off.border.default`,
  `tileButton.off.text.default`, `tileButton.off.text.hint.default`;
- text attributes: `diff.added.resolved`, `diff.added.word`, `diff.conflict`,
  `diff.conflict.resolved`, `diff.deleted.resolved`, `diff.deleted.word`,
  `diff.modified.resolved`, `diff.modified.word`, `snippet`, `snippet.selected`;
- settings keys: `python`, `quickFixes.preview.contextLines`,
  `quickFixes.preview.mergeDeletesInserts`, `toolchains`.

So M10's "every Fleet scene passing" holds for the M10 scenes and the M2 editor scenes; the
older Windows and Mac scenes (`git`, `panels`, `surface`, `leftovers`, `terminal`, `terminal2`,
`popups`, `settings`) fail on forms and content recorded above, or on steps written for another
platform, not on the merge.

### The git-forms lane: what WEEP built against the shots (2026-12-02)

WEEP on its own Xvfb (`xprobe.py --display 91`, scale 2, 1280 x 800) on a repository made like
the shots' `hunks` (two commits by Probe, "Base" at local midnight on Jan 1 and "Stage one hunk"
now, cloned from a local bare origin so `origin/HEAD` exists, `feature` at Base, line 4 changed
and not committed). Positions are WEEP's ink against Fleet's in the same shot coordinates.

| element | Fleet (shot) | WEEP now | source |
|---|---|---|---|
| chip menus | a 160 px menu 0.5 under its chip, left edges together; a 24 px field 8 inside (2 px `inputField.focusOutline` ring, 1 px focus border), placeholder "Branch" / "Path" / "Author"; 26 px rows from 7 under the field, text 14 in; 11.5 under the last row (6 with a section) | the same (`ContextMenu::with_filter`, `FILTER_MENU_*`): field border 136–160 both, rows' ink 0.5 to 1 higher, the frame's left 1 left of Fleet's (the chip row, below), bottom 307 against 307.5 | history-02..04 |
| branch chip rows | `* main`, `feature`, `* origin/HEAD`, `* origin/main`, `origin/feature` | the same words and order (`weep_git::parse_refs`: local first, refs at HEAD's commit first, then by name; the `*` meaning "at HEAD's commit" is the notes' reading) | history-02 |
| path chip | "Recent" in 10 px `text.tertiary` 8 in, a `popup.border` rule 9 after it to the field's edge; `hunks (git root)` 4 further in | the same, the label 1 lower; typing lists the tracked files that hold the text (estimate: Fleet's typed form was not shot) | history-03 |
| author chip | "all users", "me", "Probe" | the same; "me" keeps `user.name`'s commits and the chip then reads "me" (estimate) | history-04 |
| chips | 19 px box `ghostButton.off.background.hovered` while open, the chevron up; label `text.tertiary` 4 in, chevron `icon.primary` 3 after, 2 from the end, boxes 4 apart, the first box at 18 | the same; labels' ink within 1 (main 23 against 22.5, path 82 against 81, author 206 against 204.5); corner radius 4 an estimate | history-01, -02 |
| blame column | dates right-aligned (ink ending 415), authors from 429, the column ending where the widest author does (465), the bar 471–475, the text `text.tertiary` `#68696A` | 415, 429–464, bar 470.5–474.5, `#69696B`; the inset is the Windows 8.67 (a platform difference kept: Fleet's widest date's ink starts 10.5 in on Linux) and with right-aligned dates the ink lands within 0.5 anyway | blame-01 |
| blame dates | `16:21` today, `Jan 1` this year, `Dec 31, 2025` before | `weep_git::blame_date` (tested); the machine's offset read off git's `format-local` time of each commit | blame-01, -02 |
| blame bar | today `#9F680C`, 335 days `#3A2D17` | the same two pixels exactly: `editor.gitDiff.background.blame` at alpha 1 − 0.75 × age / 330 days, floor 0.25 (`BLAME_FADE_*`; the law between the two points is an estimate) | blame-01 |
| blame chunks | an uncommitted line (4) shows the line status's blue in the bar's place and does not start a chunk (no label on 5); nothing at the island's edge | the same (`blame::chunk_head`; the edge bar is not drawn while the column shows) | blame-01 |
| current line with blame | the wash from 477 (2 past the bar) | from 476.5 (`BLAME_WASH_GAP` 2) | blame-01 |
| main menu Git | Commit..., Sync, Push, Pull, Fetch / Show History, New Branch..., Branches... / Current File › (File History, Toggle Git Blame, Compare with Branch..., Compare with Commit...) / Create Git Repository..., Clone...; Push grey with nothing to push; chords "Ctrl+Shift+G Ctrl+Shift+C" (a space between the two chords) | the same rows and order; Sync (`git/pull-and-push`), Fetch (`git/fetch`) and Create Git Repository... (`git/init`, grey inside a repository as in Fleet) built on git; Compare with Branch..., Compare with Commit... and Clone... grey (not built); File History live (Fleet's was grey in the shot, reason unknown); a sequence now prints with a space as Fleet's | menu-01, -02 |

Estimates left: the fade's law between today and 11 months, the chip box's radius, the
section label's 10 px size (from its 7 px capitals), what the path field lists while typing,
the chip's label after "me", the tui forms (`docs/tui-skin.md`).

## M10: fixes after the walk (2026-12-02, Linux, `xprobe.py` displays 102 and 202, scale 2)

The walkthrough's open list, each reproduced on the merged tree, fixed small and seen on screen
(Fleet skin, and the tui skin where the surface has one). Fleet 1.48 was brought up wherever the
form was a question. Shots in the session's scratch, `fixes-lane/out/` (`f*` Fleet, `w*` WEEP,
`t*` WEEP's tui skin, `m*` Fleet's merge; half-size copies in `out/v/`).

| defect | Fleet | cause and fix |
|---|---|---|
| Settings in a 528 px pane: the column centred and cut on the left | the column takes the pane less 6 at each side, the page list keeps its width, the page gets what is left; "Global" and "Plugins" stay whole, the workspace's name is cut (`f01.png`, `f02.png`: the rule under the scope row 382 to 898 in an island 376 to 904) | the column was a fixed 720; it is now `w_full().max_w(720)` in a pane padded by `SETTINGS_COLUMN_INSET` (6, measured): WEEP's rule 382 to 898, Fleet's to the device px (`w01.png`); "Global" and "Plugins" do not shrink (`w03.png`). The tui form put the search field at no width under the chips in a narrow pane: the workspace's name now gives way (`tui_name_cols`, tested; the field keeps 12 cells down to a 4-cell name, `t03.png`) |
| The Notifications popup: no Escape, not closed by another popup, the bell's click closed and reopened it | the popup holds the focus: Escape closes it (`f11-bell-esc.png`); a click on the bell closes it (`f12-bell-twice.png`); a click anywhere else only closes it, the toolbar's search icon opening nothing (`f16.png`); Ctrl+K while it is open does nothing (`f13-bell-goto.png`, `f14.png`) | it had no focus and closed on `mouse_down_out`, after which the bell's own click toggled it open. Now it takes a focus handle (`notifications_focus`, key context `Popup`), Escape closes it and gives the focus back; it sits on a window-wide backdrop that swallows a click outside and only closes it (`notifications_backdrop`, both skins: `w10`-`w12`, `w14.png`, `t08`/`t09.png`). One difference kept: when another popup takes the focus (Ctrl+K) WEEP closes it and opens Goto (`w13.png`); Fleet ignores the chord. The mute ("Mute All Notifications") is kept per workspace in `layout.json` as `notificationsMuted`, beside the Goto preview's state (Fleet has no settings key for it); seen kept across a restart with `XPROBE_KEEP_CONFIG=1` (`w16.png`) |
| The Snapshot tab kept the old diff after a restore; a second click said "No differences" and left it | (WEEP's own tool) | the tab was a static diff. The workspace keeps the snapshot tabs by id (`HistoryState::tabs`); a restore reads every open one again, a snapshot with no difference left closes its tab, one still differing gets its view replaced in place (`replace_diff_tab`), and a click on the row does the same (`load_snapshot_tab`). Seen: restore closed the tab (`w42`-`w44.png`) |
| Enter on the selected Git tool row did nothing | a click selects the row and opens its card in a preview Changed Files tab; Up and Down move the selection and the preview follows; Enter makes the tab a kept one and focuses it (`f21-git-sel.png`, `f22-git-down.png`, `f23-git-enter.png`) | the row's click never focused the tool and nothing bound Enter. The click focuses it, Enter (`PopupConfirm` in `GitTool`, the commit field keeping its own) opens the card (`w31.png`). Left: the preview-on-click, Up/Down |
| Goto `main.rs:25:15` found nothing | Fleet listed `main.rs` and opened it at **15:1**, taking the last number as the line (`f30-goto.png`, `f31-goto-enter.png`) | `line_suffix` took only one `:N`. It now takes `:line:column` (tested); WEEP opens at 25:15 (`w21.png`). A difference from Fleet kept on purpose, for the user to overrule |
| Undo back to the saved text kept the dirty dot | (not looked at in Fleet) | dirty was "an edit since the save" (a version counter). `Buffer` now keeps the saved text (a rope clone, shared nodes) and is dirty while its text differs: undo to the saved text is clean, undo past a save made in the middle of the history is dirty, redo back to it clean again (tested both ways, `dirty_follows_the_saved_text_through_undo_and_redo`); `w22`/`w23.png` |
| A completion popup stayed after Ctrl+Z took the character that opened it | Ctrl+Z took the typed prefix and the popup (`c4041.png`) | an empty prefix matched everything, so the refilter kept the popup. Undo and Redo now close it and drop an auto popup still waiting (`smart_after_history`); `w24`/`w25.png` (rust-analyzer's popup) |
| A scratch file's crumbs: an absolute path starting "/ /", running under "cargo check" | not seen | the root's `/` was printed as a crumb, and the right-hand items could shrink and spill left. A file outside the workspace shows its name alone (`path_crumbs`, tested; estimate), the right items keep their width and the crumbs clip before them with at least `status_gap` between (`w60.png`, `w64.png`) |
| "Group by Directory" with no change: a root row "hunks 0 files" | | `tree_rows` made the root's row for an empty list; no entries, no rows (tested, `w52.png`) |
| The big-file state's "Open in Dolphin" | | it only looked wrong: Dolphin is this KDE machine's folder handler (`xdg-mime query default inode/directory` → `org.kde.dolphin.desktop`). What was wrong elsewhere: with no desktop session and no `mimeapps.list` default, `xdg-mime` answers the first program that opens folders (RawTherapee here). The name is now taken only from an entry whose `Categories` include `FileManager` (`is_file_manager`, tested), else "File Manager" |
| tui toasts see-through | | the box was filled with `toast.background`, a tint (`LightTint_69`). The tui toast now takes the popup's fill and text colour, as the Fleet skin's toasts do; opaque and readable in the dark and light themes (`t06`/`t07.png`) |

**"Mark Resolved" on a modify/delete conflict with nothing chosen, in Fleet** (left to the user;
`make-conflicts.py merge`, `m01`-`m04.png`, the index read before and after). `gone_them.txt`
(edited on main, deleted on feature): the card's result pane shows the *base*'s two lines and
both sides are offered; with nothing chosen, Mark Resolved left the work tree's file as git had
left it (main's text, "line two, edited on main", untouched on disk) and staged it: the index's
stages 1 and 2 became one stage-0 entry with stage 2's blob (`148e343`, which is the file's
hash). `gone_us.txt` (deleted on main, edited on feature) the same way: the work tree's file
(feature's text) staged as is, stage 0 with stage 3's blob (`23d3ab3`). So Fleet's Mark Resolved
on such a card writes nothing and stages what is on disk, the side that edited the file; it does
not write the base shown in the result pane. *Settled: WEEP now does the same
(`Repo::mark_card_resolved`; "M10 forms: merge-editor", the second pass, has every kind).*

**Seen but not looked at further.** In a narrow pane the empty pane's "Go To... / Actions... /
New File..." cards are centred and cut on the left as Settings was (`w16.png`); not compared with
Fleet. *Settled: "The empty pane in a narrow island" below.* The mute button's tooltip still says "Mute All Notifications" while hovered after the
click (it reads the state when the tooltip opens). Fleet's Settings wraps a label that does not
fit ("Them / e"); WEEP clips it.

**Tests.** `cargo test --workspace --exclude weep`: all 37 suites pass; on the first run
`weep-run`'s `a_listing_names_the_tests_and_a_refused_run_falls_back` failed once (a package
listed as `fx_b` where `fx-b` was expected, a real cargo run) and passed on the rerun; this lane
touched nothing in `weep-run`. `cargo test -p weep`: 361 passed. Clippy clean on `weep` and
`weep-text`.

## M10 forms: branch-menu (Linux, `xprobe.py` displays 103 and 203, scale 2, 2026-12-02)

Two jobs. First, the git-forms lane's late three-way merge seen running on the merged tree (Fleet
skin, tui skin, the light theme); then the branch tag's menu rebuilt to the form Fleet showed
(the diff-forms lane's surface 5, left because `menu.rs` was another lane's). Fleet's new shots
are the lane's scratch `fleet-shots/branch-menu/` (remote-01..05, more-01..13), on the `hunks`
fixture with two more branches (`scratch` at main's commit, `unmerged` one commit ahead), the
identity in the repository's config and a local bare origin.

### The merge, seen running

| surface | seen | result |
|---|---|---|
| History chips | branch, path, author: each opens with its field focused; typing filters (`unm` left `unmerged`; `main` in the path field listed `src/main.rs`); arrows and Enter choose; the list followed (`unmerged`: 3 commits, as `git log unmerged`; "me" kept Probe's); Escape closed and Ctrl+K opened Goto after; a click outside closed and Ctrl+Shift+K opened Actions after; light theme and tui alike | as built |
| blame | old (Jan 1), today (13:21) and uncommitted (line 4: the blue bar, no label on 5) lines, a soft-wrapped line under the current-line wash starting past the bar, inlay hints and the line-status bar beside; toggled off; tui alike | as built |
| main menu Git | Fetch, Pull, Sync (a pull and a push against the bare remote: `git log` shows the merge pushed), Branches... opened the branch menu, Push grey with nothing to push and live one commit ahead, Compare with Branch.../Commit... and Clone... grey, Create Git Repository... grey in a repository; Escape returned the keys | as built; Sync's pull stops on git's "divergent branches" without `pull.rebase` set (git's own answer, shown as git wrote it) |
| editor menu, "Refactor ›", problems "Sort by", Git tool options, terminal tab menu | open, arrows, Escape, keys after | as built |
| branch menu after Escape with nothing focused | Escape (or a row) left the focus on the closed menu, no key reached the window | **fixed**: `ContextMenu::restore_focus` blurs the window when the menu had no view to go back to (the branch tag over an empty pane) |
| Remote Branches › | listed `origin` for `origin/HEAD` (`refname:short` shortens it to the remote's name), a row that checked out "origin" | **fixed** with the rebuild below (`refname:lstrip=2`) |

Seen and left (not the merge, other lanes' files): Goto opened over an empty pane and closed with
Escape leaves no key reaching the window until a click (the same dead focus, in the Goto popup);
the problems widget draws over the Goto popup where they overlap; a toast's unbreakable line
("... -> origin/main") runs past its right edge; the success toast's icon is a filled green
circle where Fleet's has a check (the expui icon's check is lost to the one-colour mask).

### The branch menu

| element | Fleet (shot) | WEEP now | source |
|---|---|---|---|
| order | the current branch, then the ones checked out most recently, then the rest newest commit first (`scratch`, `fromscratch`, `main`, `feature` after checking out `fromscratch`, `main`, `scratch`); remote branches: `origin/HEAD`, then newest commit first | the same (`weep_git::branches::order_branches`, `checkout_order` from HEAD's reflog; `parse_remote_branches`; tested) | more-09, remote-01 |
| rows | the blue dot centred 8 into the icon place, names 4 right of "Create New Branch..." (a 20 px dot place), "↑0 ↓0" in `text.secondary` 6 after the name's ink, "Remote Branches ›" in the names' column | the same (`RowExtra`: `detail`, `dot`, `icon_room`; `MENU_DOT_SLOT`, `MENU_DETAIL_GAP`; a submenu row joins the column when a row keeps the room) | more-09, remote-01 |
| "⋮" | on the hovered row, a 20 px square 4 in from the row's top, 8 from its end, `moreVertical`; `ghostButton.off.background.hovered` (`#FFFFFF16`) under the pointer | the same (`RowExtra::more`, `MENU_MORE_BUTTON`; radius 4 an estimate); the widest row keeps 24 before it (`MENU_MORE_GAP`, more-02: 24.5); Fleet hid the "⋮" in two shots with its menu open and showed it in a third: WEEP shows it on the selected row | more-01..03, diff-forms branch-12..14 |
| tooltip | "Checkout 'feature'" under the pointer over the row, none over the "⋮", none on the current branch | the same (`Tooltip::in_menu`, which shows while a menu does); 4 lower than Fleet's (the tooltip's offset, measured on Windows) | more-01, more-09 |
| a branch's "⋮" | "New Branch from 'x'", "Compare with Current Branch", "Show Diff with Working Tree", rule, Push, Fetch, rule, Delete in `#D73251` | the same rows; New Branch opens the branch prompt "Branch will be created from 'x'" and makes the branch there (`Repo::create_branch_from`); the two Compare rows grey: Fleet opens a Compare tool (a tree of the changed files, more-13) WEEP lacks, as the main menu's "Compare with Branch..." is grey; Delete's colour is `button.dangerous.background.default`'s value (no menu key; the key is an estimate) | more-03, -08, -13 |
| Push, Fetch | without an upstream: Push live, Fetch grey; with one and nothing to push: Push grey, Fetch live | the same (`BranchRow::can_push`, `can_fetch`); Push to the upstream at once, Fetch the upstream's branch from its remote (`Repo::push_branch`, `fetch_branch`) | more-03, -07 |
| "Push to a New Remote Branch" | Push without an upstream asks: the title, "Branch name", a field holding the branch's name, Cancel / Push (primary, unfocused while the field has the keys), no close cross; Enter pushes with the upstream set, toast "Pushed successfully" | the dialog with a field (`ConfirmDialog::set_field`, `DIALOG_FIELD_GAP` 8 an estimate) on WEEP's confirm dialog: its title is larger, it has the close cross and is 10 taller (the frame other lanes measured, left); the push sets the upstream (`git push --set-upstream origin x:name`); the toast is WEEP's "Push" with git's report | more-05, -06 |
| Delete | no question, an unmerged branch too (`git branch -D`); toast "Deleted branch 'x'" with "Restore" in `link.text.default` under the title (line centres 28.5 apart); Restore brings the branch back at its commit and takes the notification away, no toast | the same (`Repo::delete_branch`, `restore_branch`; `Notifications::push_with_link`, `NOTIFICATION_LINK_GAP` 10.5); the link is in the toast and in the Notifications popup's card (and in the tui toast) | more-04, -11, -12 |
| the current branch's "⋮" | Push (grey at ↑0), Pull, Pull & Push, Fetch, with their chords | the same rows (the Git actions) | more-10 |
| "Remote Branches ›" | a submenu headed by a search row: the magnifier at the rows' inset, "Search", a rule, then Fetch, a rule, the remote branches with their counts; 203.5 wide typed into or not; frame 46.5 above the parent row's top | `MenuEntry::filtered_submenu` (a filter menu in the search row's form, `popup_field_height` and the pads of the tool chooser's): the same rows; `SEARCH_MENU_MIN_WIDTH` 203.5; its first row is level with the parent row (44.5 above: 2 lower than Fleet, whose rule is not known); remote rows show the counts of the local branch tracking them, "↑0 ↓0" else (estimate: Fleet's were all zero) | remote-01 |
| typing in it | hovering the row opens it without the keys (Fleet's typing then went nowhere and closed it); a click in the field (WEEP: also Right) gives them; typing keeps the rows holding the text, separators and Fetch go, the first row selected, the matched letters washed; Escape clears the text keeping the selected row; a second Escape closes every menu | the same, but for the matched letters' wash (not built); Enter checks the row's branch out | remote-02..05 |

New constants: `MENU_MORE_BUTTON`, `MENU_MORE_RADIUS` (estimate), `MENU_DOT`, `MENU_DOT_SLOT`,
`MENU_DETAIL_GAP`, `MENU_MORE_GAP`, `SEARCH_MENU_MIN_WIDTH` (a least width: estimate),
`DIALOG_FIELD_GAP` (estimate), `NOTIFICATION_LINK_GAP`. Not seen in Fleet: what a click on
`origin/HEAD` does (WEEP checks out the branch it points at), the "⋮" from the keyboard, Fleet's
light-theme Delete colour, the toast after New Branch from a branch with an upstream.

## Ported leftovers: servers-port (2026-12-02)

`de958dc` (servers for other languages) was not ported as a feature: M11 builds the language
table it anticipated, and its form for a missing server (a tooltip line) is not Fleet's (a
notification with actions, "Local history and banners" above). Only the client's capability
check came over (`Client::provides`, `client/registerCapability` kept by id,
`workspace/workspaceFolders` answered), with no surface: nothing new is drawn, so nothing here
was measured and no constant was added. What the old branch showed is kept in
`docs/roadmap.md`, M11.

## Ported leftovers: audit-port (Linux, `xprobe.py` displays 115 and 215, scale 2, 2026-12-02)

The old `roadmap-leftovers` branch's M3 and M4 commits (branches, the three-way view, one change
reverted; the search scope; the Snapshots tool; the startup restore and empty state; their docs)
were checked item by item against today's tree before the branch was dropped. M10 had built each
again in Fleet's form; what it had not:

- **"Find in Files..." on a folder** (the Files tool's menu, Ctrl+Shift+F with one folder selected
  in the tree). Fleet (`f02`): Goto's Text Search opens with the folder in "In folder", spelled
  relative to the workspace (`src`), and searches it ("7 results in 4 files" on the fixture).
  WEEP now does the same (`weep_search::scope_text`, `GotoPanel::set_folder`; `w02`, tui `w06`:
  the same count). Whether Ctrl+Shift+F from the tree with a folder selected scopes too is an
  estimate (only the menu row was clicked).
- **What the "In folder" field takes** (Fleet, the same pass): a file (`src/main.rs`: that file's
  matches only), `..` and an absolute folder outside the workspace (both searched: a file put
  beside the fixture was found), a missing name ("Nothing found"). Today's engine already did
  all four; `grep`'s tests now hold them. The old branch refused paths outside the workspace
  with a message: not Fleet's.
- **Not built**: Fleet's empty Text Search under a scope that finds nothing shrinks the popup to
  "Nothing found" over a `link.text` "Search in the whole project" (`f04b`); WEEP's keeps its
  height and says "No results" (settled: "Leftover gaps: start-gaps"). Fleet's `open` (Ctrl+O in its keymap) and
  `empty-workspace/initiate-opening-file-or-folder` stay unbound: Fleet answers them with its own
  file picker, and WEEP's departure (a path field, the startup page's "Open...") has no place in
  a workspace window yet (settled: both bound to a path prompt, "Leftover gaps: start-gaps").

## Ported leftovers: smart-port (2026-12-02, Linux, `xprobe.py` displays 112 and 212, scale 2)

### Home and End where lines wrap

Ported from `roadmap-leftovers` (`aa2d78d`, its wrapped-row half), after a look at Fleet 1.48
with `editor.softWrapEnabled` on, `wrap.txt` of the fixture (a short line, two lines of 60
words, `end`), both editors wrapping the long lines at the same places (rows 1 to 5: `word00`
to `word14`, ` word15` to `word28 `, `word29` to `word43`, ` word44` to `word57 `, `word58
word59`). Positions are the status bar's, 1-based.

| step | Fleet | WEEP before → now |
|---|---|---|
| End from the middle of row 2 | 2:203, before row 2's last char (its trailing blank) | the line's end, 2:420 → 2:203 |
| End again | 2:420, the line's end | → the same |
| Home from the last row | 2:407, the row's start | the line's Home, 2:1 → 2:407 |
| Home again | 2:1 (the line's Home: first non-blank, then column 1) | → the same |
| End on row 1 (its last char a letter, `4` of `word14`) | 2:104, before that letter | → the same |
| a click past row 2's end | 2:204: the wrap point, the caret drawn at row 3's start | the same, before and now |
| Down from 2:104 (row 1), aiming past row 2's end | 2:204, row 3's start; a second Down then skips row 3 to row 5's start (2:407), and Up from there stays at 2:407 | before row 2's last char, and on row by row (unchanged: Fleet's caret goes by its offset alone, so it skips and sticks; WEEP keeps its own) |
| Ctrl+Alt+Down from row 1, twice | a caret on line 3 and one on line 4, at the same column: by the line, not the wrapped row | the same (unchanged) |

So Fleet has no caret at a wrapped row's end: a wrap point is one place, the next row's
start, as in WEEP. The old commit's affinity (`RowEnds`, a caret drawn after a row's last
char) and its adding of carets by the wrapped row are not taken; what is taken is Home and
End by the row, then the line (`DisplayMap::home_end` in `editor/inlay.rs`, tested), Shift
too, every caret, both skins (seen on WEEP's screen: the six positions above match Fleet's;
Shift+End washes to the row's end; in the tui skin End and Home go by its own rows). A click
on an inlay hint that ends a wrapped row still puts the caret before the row's last char,
to stay on it (the inlay-forms lane's choice): Fleet was not seen with a hint at a wrap
point. Estimates: Home and End on a folded line (the line's), on a wrapped row that starts
with a hint.

### Inlay hints: tooltips, links and edits (not ported)

`aa2d78d` and `949299a` resolved hints (`inlayHint/resolve`) to show a hint's tooltip, or
its part's place's hover, after the hover delay, to underline a part with a place under Ctrl
and go there on Ctrl+click, and to write the hint into the text on a double click. Fleet
1.48 with Smart Mode on (`--trust`), on `let rec = Record::new(1, "x");` showing
`: Record`, `id:` and `name:`:

| gesture | Fleet |
|---|---|
| the pointer on `: Record`, 4.5 s | nothing (the hover card does come over `Record` in the code) |
| the pointer on `id:`, 4.5 s | nothing |
| Ctrl down with the pointer on `Record` of the hint, 3 s | no underline, no change |
| Ctrl+click on it | the caret before the hint (25:12), as a plain click; no jump to the struct |
| a double click on the hint | the word before it (`rec`) selected; nothing written |

Fleet does none of the three, and two of the gestures already do something else in Fleet
(Ctrl+click is a click, a double click selects the word), which WEEP has. Rule 1 of the
roadmap's "Rules of admission" keeps Fleet's form there, and a tooltip on a hint would be an
IDE's behaviour without a probe of that IDE (rule 6), so neither half is ported, the library
half (`weep-lsp`'s resolve support) neither: without its app half it would be unused. The
hints stay as M10 left them.

### `complete-statement`

Ported from `roadmap-leftovers` (`eedfd3c`). Fleet 1.48 was asked first, Ctrl+Shift+Enter at the
end of an unfinished line in each language WEEP highlights:

| file | Fleet, Smart Mode off (Preview) | Fleet, Smart Mode on (`--trust`) |
|---|---|---|
| Rust | (the M10 pass) | "Completion failed" under the caret |
| JSON (`"a": 1` before another member, `[1, 2` and `{"x": 1` unclosed, `"str` unclosed) | | nothing: no card, no edit, the caret stays (the file on disk unchanged) |
| TOML (`name = "x`, `v = [1, 2`, `t = { a = 1`, `[dep`) | | nothing, as JSON |
| Markdown, plain text | the card "Complete Statement is not available" with "Enable Smart Mode" and a cross, over the editor's first row | the card "Please wait for Smart Mode to start" (those languages' Smart Mode is the IntelliJ backend, which this machine does not have: `fleet-backend-252`, "M10" above) |

So Fleet's action does nothing visible anywhere here, and there is no Fleet result to match.
WEEP's is built on the line's text and the tree-sitter tree (`weep_syntax::complete_statement`,
tested), in the form of IntelliJ's Complete Current Statement, which is what the id names;
every row is an estimate. It needs no server, so it works in Preview too, where Fleet shows
its card. Fleet's id and chord (Ctrl+Shift+Enter, ⌘⇧Enter, the numpad Enter), no new surface:
WEEP shows no card where it has nothing to do (a complete line opens the line below).

| case | WEEP |
|---|---|
| Rust statement without `;` | `;` at the code's end (before a trailing comment, trailing blanks dropped), caret after it |
| Rust list item (match arm, field, argument, element, by the nearest enclosing list in the tree) | `,` instead of `;` |
| unclosed `(`, `[`, string, char on the line; a `{` not at its end | closed (` }` when the `{` is followed by a space), then the `;` or `,` |
| `if`/`while`/`for`/`loop`/`match`/`fn`/`impl`/`struct`/`enum`/`trait`/`else`/`unsafe` head without a body | ` {`, an indented line with the caret, `}` at the line's indentation; a tuple struct and `mod x` take `;` |
| a line ending in `{` (JSON: `{` or `[`; TOML: either in a value) | an indented line inside; the closer added when the next code line is neither deeper nor that closer |
| a complete line (`;`, `,`, `}`, an attribute, an operator that goes on, a blank line) | a new line below at the line's indentation (a comment line: nothing, "Leftover gaps: editor-gaps") |
| JSON member before another member | `,`; strings, arrays and objects on the line closed |
| TOML | strings, arrays, inline tables and table headers closed; else the line below; a `"""` string left alone |
| Markdown, plain text | the line below |
| several carets | each caret's line once (carets on one line make one edit), all in one undo step |
| a snippet session | the edit is made; the session follows it, and ends as any session does once a caret leaves the snippet |
| the inline rename | nothing (the rename catches the action, as it does Enter's neighbours) |
| a read-only or too large file | nothing (the editor's own refusal) |

Seen on WEEP's screen (`src/main.rs` with Smart Mode on, both skins): `foo(1, 2` → `foo(1, 2);`,
`vec![1, 2` → `vec![1, 2];`, `if a > 1` → a body with the caret inside, two carets on `"abc` and
`3` → `"abc";` and `3;` and one Ctrl+Z took both back; in a rename the text stayed; on a
snippet's `todo!()` tabstop → `todo!();`; in the tui skin a complete line opened the line
below. The saved file was read back each time. Fleet binds the chord to
`insert-newline-character` too, after it; WEEP's bundled keymap lists `complete-statement`
last so it wins in the editor (gpui lets the later binding win; tested). A statement over
several lines is read by its last line alone (open; settled: "Leftover gaps: editor-gaps").

## Ported leftovers: run-port (`dependsOn` and `allowParallelRun`; Linux, `xprobe.py` displays 111 and 211, scale 2, 2026-12-02)

Ported from `roadmap-leftovers`' `fa26cd4`, whose rules were all estimates; this pass probed Fleet
1.48.261 first (the M10 workbench pass had not) and the form changed with it. The fixture: a
`.fleet/run.json` of `command` rows running `sh -c` that append their name and a timestamp to a
`log` file: `deploy` on `["build", "lint"]` with `build` on `lint` (2 s and 3 s sleeps), `after
fail` on `failing` (exit 3), `client` on `server` (a 30 s sleep), `uses par` on `par`
(`allowParallelRun: true`, a 20 s sleep), `cycle a` and `cycle b` on each other, `unknown dep` on
`nope`; Fleet in Preview (no Smart Mode). Results read off the `log` and `pgrep`, shots in the
session's scratch. Values in logical px.

| element | Fleet 1.48 | WEEP now |
|---|---|---|
| order | `lint`, `build`, `deploy`: depth first, in the listed order, `lint` once although reached twice; each starts after the last one's end (timestamps) | the same (`weep_run::run_order`; the log the same) |
| tab | **one** run tab for the whole start, its title the configuration running (`lint`, `build`, then `deploy`) with its type icon; each configuration's command line in `text.secondary` opens a block under the last one's output, the next block's command line 55 under the last output row's top (ink tops 561.5 and 616.5); the Stop and Rerun buttons stay beside the first command line | the same (`RunView` steps); `RUN_TOOL_STEP_GAP` 33 (measured: 562.5 and 617.5 in WEEP), not the debug block's 55 |
| a failed dependency | **does not stop the chain**: `failing` exited 3 and `after fail` ran; no notification; the tab's badge follows the last command's exit (none when `after fail` exits 0, red when it exits 5) | the same when ported; **settled later as a departure** (the user's decision): WEEP's chain ends at the failed step and says so ("Leftover gaps: run-gaps") |
| Stop mid-chain | Stop during `lint`: neither `build` nor `deploy` started; the tab keeps `lint`'s name with the error badge | the same; also closing the tab, `run/stop`, `stop-run-configurations` |
| Rerun on a chain tab | the whole chain again from a cleared tab, run.json read anew (an edited `after fail` ran its new command) | the same (`RunViewEvent::Rerun`, ordered again in the same tab) |
| cycle, unknown name | the rows are greyed in the Run & Debug popup (`cycle a`, `cycle b`, `unknown dep`; behind "More..." for the last) and cannot be selected; no tooltip on hover | greyed in `text.disabled` (icon too) and skipped by the keys and the pointer (`weep_run::unrunnable`); started another way (run-in-context, a gutter icon) a "Cannot run" notification names the cycle or the name (WEEP's words) |
| a running dependency without `allowParallelRun` | `client` while `server` ran: a dialog "Stop and Rerun ‘server’" / "‘server’ is not allowed to run in parallel. Do you want to stop the running one?" / Cancel · **Stop and Rerun** (primary, focused); Stop and Rerun killed the running `server` and ran the chain (a new `server`, then `client`) in that tab, titled `server` then `client`; Escape started nothing. `server` itself started again asks the same | the same, Fleet's confirm dialog (`dialog.rs`) with Fleet's words and curly quotes; checked with `pgrep` (one `sleep 30` after the restart) |
| a running dependency with `allowParallelRun` | `uses par` while `par` ran: a new tab with a second `par` (two `sleep 20`), then `uses par` | the same |
| a running dependency reused | never: a running non-parallel one is stopped and started again, a parallel one gets a copy | the same |
| finished tabs | a new start of another name opened a new tab beside finished ones | M6's rule kept: a finished tab of the configuration's name is reused (by the name the start was for) |

WEEP's own, not seen in Fleet: debugging a row with `dependsOn` runs its dependencies in a run
tab as above, then starts the session in a tab of its own (seen on display 211 with nixpkgs'
lldb-dap 21.1.8: `lint` ran, then `dbg`'s session; Fleet's Rust debugger cannot run on this
machine, so Fleet's form is unknown). Closing a window while a dependency runs stops it and
starts nothing more (`closing::left_going`; a configuration's own run is still left going until
the quit, as before), and a quit stops everything and starts nothing (seen: `lint` killed, no
`build`). A test configuration the Tests tool runs (M9) did not run its `dependsOn` (settled: "Leftover gaps: run-gaps"). The tui
skin showed the chain's command lines as rows on the grid with no gap (settled: a blank row,
"Leftover gaps: run-gaps").
New constant: `RUN_TOOL_STEP_GAP` (measured).

Also ported in this lane, from `6f2d98f`: a breakpoint whose line an undo deleted comes back on
the redo (`breakpoints::Removed`, tested in the store's plain style). No Fleet pass: Fleet's
debugger cannot run here, and the behaviour has no form of its own (the gutter's breakpoint as
M10 drew it).

## Leftover gaps: run-gaps (Linux, `xprobe.py` displays 120 and 220, scale 2, 2026-12-02)

**A failing dependency stops the chain: a departure, the user's decision.** Fleet 1.48 runs the
next configuration of a `dependsOn` chain whatever the last one's exit code and says nothing (the
run-port probe: `failing` exited 3 and `after fail` ran). The user chose otherwise, knowing that;
so WEEP's chain ends at a step that exits non-zero, cannot start or is ended by a signal, as it
already ended at the user's Stop. The gate is one plain function, `weep_run::next_step` (the next
step only after an exit 0), with `weep_run::StepEnd` (exit code, signal, not started, stopped)
and `weep_run::halt_note` (the words), tested on each end, the last step and a real `sh` chain
through `Run::spawn` whose middle step exits 3 and whose last step's file is never written. Every
way a chain starts goes through the run tab's one gate (`RunView::ended`): the Run & Debug popup,
the gutter icon, `run/run-in-context`, `run/rerun` and the button (the whole chain again from
the first step, run.json read anew), "Stop and Rerun". The debug path counts the session as one
more step: a failed dependency starts no session and says so.

The form (WEEP's own; Fleet has none): the tab's title and its error badge stay on the failed
step (they already followed the step running), and a row where the next block's command line
would have been, the same `RUN_TOOL_STEP_GAP` above it, names the step, how it ended, and what
did not run, in WEEP's words with Fleet's curly quotes (as its "Stop and Rerun" dialog has them):

| end | the row | colour |
|---|---|---|
| exit code | ‘build’ exited with code 3, so ‘deploy’ did not run | `text.dangerous` |
| signal | ‘killed’ was ended by a signal, so ‘after killed’ did not run | `text.dangerous` |
| not started | ‘missing’ could not start, so ‘after missing’ did not run (under the "Could not start: ..." row) | `text.dangerous` |
| debugging | ‘build’ exited with code 3, so ‘dbg’ was not debugged | `text.dangerous` |
| the user's Stop | Stopped during ‘slow’: ‘after slow’ did not run | `text.secondary` |

A row in the tab rather than a notification: the tab is where the chain's output is, it is shown
as the chain starts, and the badge on its title already marks the failure when another tab is in
front; a toast would say the same once more and go. A step with nothing after it (a single run,
the last step) adds no row: the badge says it, as in Fleet. The row is not read for links. Seen
on display 220 in both skins against the fixture's `log` and files: `deploy` on `build` (exit 3)
and `lint` ran `lint`, `build` and not `deploy` (no `deploy-ran`), `run/rerun` on the tab the same
again; Stop during `slow` killed its `sleep 30` (`pgrep`) and started nothing; debugging `dbg` on
`build` started no `lldb-dap`, debugging `dbgok` on `lint` started it (nixpkgs' lldb-dap 21.1.8).
Estimates: the row's words, its colours, the gap above it.

**A test configuration's `dependsOn`.** Fleet 1.48 (display 120, Smart Mode on, a crate with one
test and a `.fleet/run.json` whose `cargo` row `tests` (`cargoArgs: ["test"]`) depends on a
`command` row `prep` that sleeps 2 s and writes a `log`): Fleet has no Tests tool, so the row ran
as any chain does, in one run tab titled `prep`, then `tests` with the `cargo test` output as the
next block; `prep` ended before `cargo test` began (the `log`). WEEP's Tests tool (M9, its own)
runs the tests, so WEEP runs the dependencies first in a run tab, as every chain, through the
same gate, and starts the Tests tool's run only when they all ended well (`Then::Tests`, the
debug path's `Then::Debug` beside it); a failed one adds the row (‘failing’ exited with code 3,
so ‘tests after fail’ did not run) and no test runs. The dependencies' output stays in their run
tab beside the Tests tool, where a run's output is. The tool's Rerun (its button, `run/rerun`)
runs the dependencies again first, with the row read anew from run.json; Rerun Failed runs only
the failed tests (estimate: Fleet has no such button). Seen on display 220: `prep` in a run
tab then the Tests tool's tree (1 passed), the tool's Rerun writing a second `prep` to the
`log`, and `tests after fail` stopping at `failing` with no test run.

**The tui skin's gap between a chain's blocks.** The Fleet skin's `RUN_TOOL_STEP_GAP` (33,
measured) has a blank row as its tui form (`docs/tui-skin.md`, "Run tool"): before each further
step's command line, before a debug session's further command lines, and before the chain's end
row (`run_tool::block_starts`, tested, shared by both skins). A blank row rather than a rule,
as the tui skin parts the Markdown preview's blocks. Seen on display 220 with `deploy` in the
tui skin, `build` running in `sub`: the paths its steps print still open at each step's folder
(a click on `src/only.rs:1` in `build`'s block opened `sub/src/only.rs`).

**The Run & Debug popup's order.** Fleet 1.48 (display 120) on a run.json whose file order is
not its name order (`tests`, `prep`, `tests after fail`, `failing`, `Zeta`, `alpha`, `Beta`,
`cycle` on itself, `10 ten`, `9 nine`, `_under`): the workspace's section listed `10 ten`,
`9 nine`, `Beta`, `Zeta`, `_under`, `alpha`, `cycle` (greyed, in its place), `failing`, `prep`,
`tests`, then "More..." for `tests after fail`. So by name, char by char: case-sensitive
(capitals before `_` before small letters) and not numeric (`10` before `9`). After running
`Zeta`, `alpha`, `Beta`: a Recent section `Beta`, `alpha`, `Zeta` (most recent first, not
sorted), and those three **left out of the workspace's section**; after a fourth run (`_under`)
Recent held `_under`, `Beta`, `alpha` and `Zeta` was back in its sorted place below. So
`run.recentConfigurationsSize` defaults to 3 (WEEP's estimate was 5). Typing a filter lists the
workspace's matches under its name (seen with `tests`, which had not run). WEEP now does all of
it (`run_popup::config_order`, tested on this fixture; the configuration at run.json's caret
still leads, batch 13); while a filter is typed WEEP shows no Recent section, so the matches
are all under the workspace's name (Fleet's typed form with a recent match: not seen). Left as
it was: Fleet's "More..." after ten rows (WEEP lists them all). Seen in WEEP on display 220 in
both skins.

## Ported leftovers: terminal-port (2026-12-02, Linux, `xprobe.py` displays 110 and 210, scale 2)

**Mouse reporting** (ported from `roadmap-leftovers` 7f4f8ea; the wheel part of it was
superseded by M10's `keys::wheel_report`, now folded into the one encoder,
`weep_terminal::mouse`). A script in the fixture set the modes, read the terminal's bytes for
a few seconds with `cat` and printed them through `cat -v`; the same clicks, drags and
notches went to Fleet and to WEEP (cells 1-based, column;row):

| what | Fleet (zsh) | WEEP |
|---|---|---|
| a click, 1002 + 1006 | `<0;3;5M` `<0;3;5m` | `<0;3;4M` `<0;3;4m` (y 600 is a row edge; Fleet's rows hit about 1 px higher) |
| a drag, 1002 + 1006 | the press and the release only (`<0;3;5M` `<0;10;7m`), no motion | the press, `<32;..M` on every new cell, the release (xterm's 1002) |
| 1003 + 1006, the pointer moved over three cells | nothing | `<35;3;4M` `<35;5;4M` `<35;8;5M` |
| the right button with a mode on | Fleet's terminal menu, nothing reported | the same: WEEP's menu, nothing reported |
| Ctrl+click | `<16;18;5M`/`m` | `<16;18;4M`/`m` |
| Shift+click, Ctrl+Shift+click | reported with Shift's bit (`<4;..`, `<20;..`) | not reported: Shift keeps the mouse WEEP's, a selection (xterm's and Alacritty's rule, kept on the lane brief's word; a difference left open) |
| the wheel, 1000 (legacy) | one `ESC [ M a` (65) for four notches up, down, up, up | one report a notch, 64 up and 65 down (as M10 decided) |
| the wheel, 1000 + 1006, and on the alternate screen | nothing | one report a notch |
| 1000 + 1005 (UTF-8), a click | the legacy bytes (cells under 95) | the same |
| xterm's 9 (X10) alone | nothing | nothing (Alacritty's parser drops 9) |
| no mode: a drag, the wheel | a selection, the view scrolls | the same (`nomode-drag`, copy on selection unchanged) |

Alt+click was not seen on either side (openbox takes Alt with the left button). On WEEP's
screen: nvim with `mouse=a` took a click, a drag as a visual selection and two notches in the
Fleet skin, and a drag in the tui skin; the middle button was not driven. Fleet's wheel
reports look broken (one report, always 65), and its 1002/1003 send no motion: WEEP follows
xterm there, as programs that ask for drags (a visual selection in vim, tmux's panes) need
them. Estimates: Shift's rule, motion reports, the wheel buttons.

## Ported leftovers: markdown-port (2026-12-02, Linux, `xprobe.py` displays 113 and 213, scale 2)

Ported from `roadmap-leftovers` 2c4edd3 (the Markdown preview and the `markdown/*` edits), onto
M10's tabs, find bar, status badge and workspace settings. Fleet 1.48 ran offline in the sandbox
on a fixture with `docs/sample.md` (every block kind, a local, an outside and a remote image, raw
HTML) and scratch files for the edits; WEEP the same, the same steps.

**Fleet's preview does not paint here.** Opening a `.md` file splits the tab and the preview half
shows a spinner, still turning after a minute; `toggle-split-preview` twice and the layout buttons
change nothing. Fleet's log has `CefApplicationEntity: Starting CEF application` (once disposed
"due to cancellation" and started again) and JCEF's `initialized stderr logger`, then nothing; no
`jcef_helper` or `cef_server` process ever starts. The seeded `fleet-jcef-linux-x64-122.1.9.886`
is in the scratch cache and its libraries are all in Fleet's FHS root, so the cause is not a
missing archive; not chased further. So nothing of the page itself (type sizes, spacing, code
blocks, tables, colours, scroll sync) could be measured: the old commit's `metrics::MD_*` stay
estimates, as does the default of `markdown.preview.scroll.on.editor.selection` (WEEP: true).

What Fleet does show, and WEEP now does:

| element | Fleet 1.48 (Linux) | WEEP |
|---|---|---|
| placement | a `.md` file opens with the preview to the right inside the tab: halves of 447 on an 896 island with 2 px of `background.primary` (#090909) between | the same: halves, `MD_SPLIT_LINE` 2 in `background.primary` (was a 1 px `separator.default`); since 2026-12-06 draggable, with the resize highlight, and ending short of the island's edge ("The Markdown split dragged") |
| layouts | "Show Preview on the Right", "Show Preview Below" (the text above, the preview under it), "Show Preview Only" | the three; `toggle-split-preview` (Alt+P, ⌥⌘P from Fleet's keymap) hides the preview and shows it again in the layout it had (Fleet: Below, hidden, Below again) |
| layout button | under the status badge at the tab body's top right: the layout's 16 px icon in `text.tertiary` (#FFFFFF59); the pointer on it draws a 31 × 31 box, 1 device px `border` (#FFFFFF21), radius 4, on the island's colour; with the preview hidden it opens leftwards into a 79 × 31 group of three 24 px cells (Below, Only, Right), padded 3.5, the cell under the pointer lit (`text.primary`); right edge 15.5 in from the body's, top 40.5 under it (14.5 under the badge's box); tooltips "Show Preview Below", "Show Preview Only", "Show Preview on the Right", each with `Alt+P` | the same sizes and words (`MD_LAYOUT_*`); a click on the shown layout's cell hides the preview, any other shows that layout. Icons: expui `splitHorizontally`, `splitVertically` and WEEP's own `weep/preview-only` (a picture frame; Fleet's is filled). The colour keys are read off the values (several keys share them): an estimate of which key Corrected 2026-12-08 from the user's screencast of Fleet 1.48: the group opens under the pointer with the preview shown too; it slides open leftwards in about 100 ms (three frames at 30 a second), the other two buttons fading in, and shut as fast; the layout's own button is the right end, swapped there with Right (Below, Only, Right; Below, Right, Only for Only; Right, Only, Below for Below); the icon is `text.primary` while its preview shows, pointer or not; a click shuts the group until the pointer has left the box. WEEP: the same (`follow_layout_groups`, `MD_LAYOUT_SLIDE_MS` 100, an estimate; the curve is the drawer's) |
| status badge | at the island's top right, over the preview when it is on the right; the find bar (Ctrl+F) opens over the text half, the badge stays up | the badge (and the problems widget it opens) moves to the preview's top right (`EditorView::set_status_beside`); the find bar is laid inside the text half |
| text half | Fleet soft-wraps a Markdown editor | WEEP's editor wrapped by `editor.softWrapEnabled` alone (settled: "Leftover gaps: editor-gaps") |

The edits, read back from disk after each pass (`markdown/*` chords from Fleet's keymap: Ctrl+B,
Ctrl+I, Ctrl+Shift+S, Ctrl+Shift+C, Ctrl+Shift+U):

| action | Fleet 1.48 (and WEEP now) | the old commit |
|---|---|---|
| bold, strikethrough | `**` / `~~` round the selection, which stays selected inside; a selection inside the markers loses them; nothing selected: the empty pair at the caret, the caret between, even inside a word or inside markers already there | took the word at the caret, and took markers off with nothing selected |
| italic | `_` round a selection between spaces, `*` where a letter or digit touches either end (`alpha be*\|*ta`, `_b*\|*eta_`, `**\|beta**` → `***\|*beta**`, but `alpha _\|_ gamma`); `*x*` or `_x_` selected inside loses them | always `*` |
| code | a selection within a line: backticks (off again when selected inside); nothing selected: a backtick pair; across lines: a fence on lines of its own (a line break added where the selection starts or ends inside a line), no language, the text left selected | fenced the caret's line with nothing selected |
| link | a selection (a URL too) becomes `[text](\|)`; nothing selected: `[](\|)` with the caret in the parentheses; a caret inside a link's text takes the link off | caret in the brackets; a selected URL became the destination |
| several carets | each caret gets its edit | the primary only |

Ported `e.md` (21 edits on 25 lines) and `e3.md` (four italic carets) end byte for byte as Fleet's;
`e2.md`, where each edit is followed by typing `X` to show the selection, differs on two lines
where Fleet's own run landed two edits on one line (its completion popup took the next Down).

**Safety.** The preview fetches nothing: gpui's `img` gets a path, never a URL. An image shows only
when it is a PNG, JPEG, GIF, WebP or BMP that is, links resolved, inside the workspace (an SVG
could reference files of its own); a remote one, one outside (`../../outside.png` in the fixture)
and a missing one draw a box in `border` with the alt text in `text.secondary`, sized to the text.
A link acts only on a click: `#anchor` scrolls the preview, a file opens in WEEP (the path
normalised, so `../README.md` opens README.md once), an `http`, `https` or `mailto` URL goes to the
desktop's handler, anything else (other schemes, folders) does nothing. In the run the stand-in
`xdg-open` logged `https://example.org/page` for one click and nothing else; no browser started.
Raw HTML shows as its source in `text.tertiary`. Note for the harness: xprobe drops
`DBUS_SESSION_BUS_ADDRESS` but not `XDG_RUNTIME_DIR`, and gpui falls back to the desktop portal
over D-Bus when `xdg-open` fails; the stand-in always succeeds, so it was not reached. (Closed:
"Leftover gaps: editor-gaps" and `docs/probe-plan.md`, "Nothing opens outside".)

**Two parsers.** `weep-syntax`'s tree-sitter-md stays the editor's highlighter; the preview parses
with `pulldown-cmark` (MIT, `default-features = false`: no HTML writer; its dependencies were in
the lock already), because tree-sitter-md's block and inline grammars give syntax nodes, not
CommonMark's emphasis, link and list-tightness rules, which the page needs resolved.

**Seen on the screen** (WEEP, both skins): the three layouts and Alt+P, the hover group and its
tooltips, the badge over the preview, local and placeholder images, the raw HTML line, a URL and a
file link clicked, the preview following the caret to the end, a split (each editor its own
preview), the tui skin (the old commit's form, kept). A link needs a frame between press and
release (gpui's `InteractiveText`): xdotool's instant click is lost, a press, 150 ms and a release
works (now the driver's default click). Not seen: session restore and a second window (every editor gets its preview through the one
creation path, so a restored or second window's `.md` editor opens with the preview on the right),
the light theme, zoom, macOS and Windows. (Settled but macOS and Windows: "Leftover gaps:
editor-gaps".) New constants: `MD_SPLIT_LINE` (2, measured),
`MD_LAYOUT_BUTTON`, `MD_LAYOUT_CELL`, `MD_LAYOUT_PAD`, `MD_LAYOUT_RIGHT`, `MD_LAYOUT_TOP` (measured),
`MD_LAYOUT_RADIUS` (4, read off an anti-aliased corner: an estimate); the `MD_*` page sizes and the
tables' column width (now 0.72 of the font size per char, no wrapping in a cell) are estimates.

**Links and the bell** (ported from `roadmap-leftovers` 6b59bef, whose rule, Ctrl+hover to
underline and Ctrl+click to open every link, Fleet does not follow). Fleet's terminal with zsh
in `src`, lines printed with `printf`, the pointer moved by `xdotool`; then the same on WEEP
(bash), side by side in the lane's scratch shots:

| what | Fleet 1.48 (Linux) | WEEP |
|---|---|---|
| `https://example.org/a`, `http://localhost:8080/x?y=1.`, `(https://example.org/b)` | underlined in the text's own colour, no modifier; the `.` and the brackets left out | the same (`Kind::Underlined`) |
| `   --> lib/mod.rs:1:4` (relative to the shell's folder) | underlined in the text's colour | the same; the folder from `/proc/<pid>/cwd` on Linux, else the one the shell started in |
| `main.rs:3:5`, `lib/mod.rs`, `./main.rs:2`, `../notes.txt:1`, `../Cargo.toml`, `Cargo.toml:1` (root's, not the shell's folder), `nope/x.rs:1:2` (no such file) | nothing | nothing |
| `/abs/src/main.rs`, `/abs/src/main.rs:2:1`, `/etc/hostname:1`, `file:///etc/hostname` | `link.text.default` (#4B8DEC in dark), not underlined; a wrapped path read whole | the same (`Kind::Path`) |
| Ctrl held over a link | `link.hovered`: #4B8DEC, underlined in it, every row of a wrapped one | the same (`link.underline` for the line) |
| a plain click on an underlined link | a URL went to `xdg-open` (the stand-in's log); `lib/mod.rs:1:4` opened in a preview tab, caret at 1:4, the tree following | the same (`xdg-open.log`, `w-07-path-click`) |
| a plain click on an absolute path | nothing | nothing |
| Ctrl+click on an absolute path | opened at its line (2:1) | the same |
| `printf 'bell\a'` | nothing drawn (frames 0 to 1.8 s identical but the caret) | nothing drawn; `Window::play_system_bell`, at most once in 150 ms (estimate), not heard on Xvfb |

The run tool's rows take the terminal's form and rules, in every step of a `dependsOn` chain
(relative paths against the folder of the step that printed them, then cargo's workspace
roots, then the workspace's root; command lines and "Apply fix" rows have none), seen in both
skins with a chain of two `command` rows, one with its own `workingDir`, each printing a
`dir/file:line` of its own folder, and a URL; Fleet's run tool was not
shot for links (estimate). The tui skin's terminal shows and opens them the same way. Not
seen in Fleet: the pointer's shape (WEEP's pointing hand over a link a click opens: estimate),
OSC 8 hyperlinks (WEEP: underlined, opened by a click), `~/` paths, a link under a program's
mouse mode (WEEP: Ctrl+click is the program's, as Fleet reported it).

## Leftovers: a walk through the branch (walk2; Linux, `xprobe.py` display 123, scale 2, 2026-12-02)

WEEP only, no Fleet: the `leftovers` branch (the six port lanes picked together) used as a person
would, release build, scratch `WEEP_CONFIG_DIR` and XDG folders, a fixture of `make-fixture.py`
plus `dependsOn` chains (`lint` → `build` → `deploy`, `failing` → `after fail`, `long` →
`after long`, a step with its own `workingDir`, a cargo row with a compile error and then a
warning with a fix, a debug row on `lint`), Markdown files with local, missing and remote
images and links between files, and shell scripts printing URLs and paths. Results read off the
files, the run log the steps append to, `pgrep`, the stand-in `xdg-open`'s log and the
clipboard (`xclip` on the run's display). Shots in the session's scratch,
`walk2-lane/shots/` (half-size copies in `shots/v/`).

**Seen working.** Run tool: `deploy`'s chain in one tab, a block per step, in order (the log's
timestamps); Rerun mid-chain (one `sleep` left, the chain from the start); closing the tab
mid-chain (the step killed, the next never started); a step's own `workingDir` resolving its
relative path, the next step resolving against the root; a click on a step's path opening it at
2:3 and on its URL going to `xdg-open`; cargo's rendered error with `src/main.rs:37:18`
underlined, then a warning's "Apply fix" row beside its link, clicked: the file on disk lost its
`mut`, the row turned "Fix applied". Debug: `debug fixture` from the popup (Alt+Enter) with
nixpkgs' lldb-dap ran `lint` in a tab, then stopped at a breakpoint on a line typed, undone and
redone (the redo brought the breakpoint back, and lldb-dap stopped there); Stop ended lldb-dap
and the debuggee (`pgrep`). Terminal: the wheel by pixels with part rows; typing while scrolled
back snaps to the bottom; nvim with `mouse=a`: the wheel scrolled it, a click moved its caret,
Shift+drag selected WEEP's way and Ctrl+Shift+C copied it ("Record {", read back with xclip);
URLs and `src/main.rs:3:1` underlined, an absolute path in the link colour and opened by
Ctrl+click (also in the tui skin), the terminal's find bar and its Escape. Markdown: the preview
with the local image, a missing image's box turning into the image once the file was copied in,
the remote one as a box, `#anchor` scrolling the preview, `other.md` opening from a link, Alt+P
in the editor; `markdown/*` chords in a Markdown file (Ctrl+B, Ctrl+I, Ctrl+Shift+U read back
from disk), and the same chords' other actions elsewhere (Ctrl+B went to the declaration in
Rust, Ctrl+Shift+U toggled case, Ctrl+Shift+C copied in the terminal). Smart Mode after the
servers port: inlay hints, code vision, the run gutter, go to declaration, the inline rename
(five usages, one undo). Editor: Ctrl+Shift+Enter during a rename does nothing; in the commit
field and the find bar's field it does nothing and reaches no editor; Home and End in those
fields. Text Search from the Files tool's "Find in Files..." on `docs` (11 results in one
file), then Ctrl+Shift+F elsewhere opened unscoped. The tui skin (preview, terminal links,
run tabs) and the light theme for a sample.

**Fixed here** (each small, its cause found):

| what happened | cause | lanes |
|---|---|---|
| Escape in the terminal moved the focus to the editor, with nvim or less running too: they never got an Escape, and the keys typed next (`:q`, a command) went into the open file | the keymap's `focus-editor` on Escape, bound in the whole workspace, is tried by gpui before the terminal's key handler, so `terminal.enableFocusEditorOnEsc` (false by default) never decided; Escape is now disabled for bindings in the terminal's context (gpui's `NoAction`), and the handler decides | older (M5's binding), met through the mouse port's full-screen programs |
| Alt+P in the terminal never reached the shell or vim (`cat -v` showed nothing), and with a Markdown tab active it hid and showed that file's preview | `toggle-split-preview` is bound in the whole workspace and kept the key everywhere; it now acts only with the focus in the active Markdown editor or its preview and passes the key on elsewhere | markdown-port meeting the terminal |
| Ctrl+Shift+Enter did nothing at all in a plain text file (the smart-port table says: the line below) | `complete-statement` returned for a file without a grammar and still held the chord; it now opens the line below | smart-port |
| Ctrl+A during the inline rename selected the whole file; typing replaced it and the rename ended (Ctrl+S then wrote `Entry;` as `src/main.rs`) | the rename caught the caret keys but not Select All; Select All now selects the name (estimate: Fleet's form not seen) | older (M10 rename), met through `complete-statement` in a rename |

**Open**, most harmful first:

1. *(Settled: "Leftovers: fixes after the walk".)* F2 shows the rename about 2 s later (rust-analyzer's answer); keys typed before it lands go
   to the document as plain typing (Ctrl+A then selects the file). Older than the branch.
2. *(Settled: "Leftovers: fixes after the walk".)* A click on the sliver of a part row at the terminal's top edge (y ≈ 507 here, just under the
   tab row) left no view taking the keys: what was typed next went nowhere. Cause not found.
3. *(Settled: "Leftovers: fixes after the walk".)* A link to another file with an anchor (`guide.md#second-part`) opens the file at its top:
   the preview drops the fragment (markdown-port, by its doc).
4. *(Settled: "Leftovers: fixes after the walk".)* A wrapped absolute path whose first row is scrolled above the view shows the rest as plain
   text and cannot be Ctrl+clicked (links read the rows on screen; terminal-port meeting M10's
   pixel scroll).
5. *(Settled: "Leftovers: fixes after the walk".)* A `workingDir` the run cannot enter (`$PROJECT_DIR$/sub`: WEEP expands no macros) says "Could
   not start: No such file or directory (os error 2)" without naming the folder. Older.
6. *(Settled, as Fleet's: "Leftovers: fixes after the walk".)* Looks: a debug tab's Stop and Rerun buttons cover its command line in a narrow panel; the
   Markdown layout button sits over the text's last column when the preview is hidden.

Not walked: Alt+click (openbox takes it), the middle button, `less --mouse`,
a chain closed by closing the window, a file renamed or deleted under an open preview, the
very long Markdown file (walked since: "Leftover gaps: md-perf"). In the other lanes' hands (noted only): stop-on-failure (`after fail`
ran after `failing` exited 3, as Fleet), the scoped search's empty form.

## Leftover gaps: editor-gaps (2026-12-02, Linux, `xprobe.py` displays 122 and 222, scale 2)

Gaps the markdown-port and smart-port lanes left. Fleet 1.48 ran offline in the sandbox on
`make-fixture.py`'s fixture plus `docs/sample.md` (every block kind, a 160 × 60 PNG, a remote
image, raw HTML), `docs/long.md`, `wrap.txt` and `src/long.rs` (lines of 60 words); WEEP the same.
Shots in the lane's scratch.

### The Markdown preview in the states nobody had seen

Fleet's page still only spins (above), so the preview was judged against the editor beside it:

| state | seen in WEEP | fixed |
|---|---|---|
| light theme, `dark_purple` | every colour follows the theme (code on `background.primary`, links in `link`, task boxes in the checkbox keys, which `dark_purple` makes purple); legible in both | the rule (`---`) never showed in any theme: an empty div in the page's column has no width and shrank to nothing in a page taller than the view (`w_full`, `flex_shrink_0`) |
| zoom 1.5 and 0.8 | the text, gaps, code, tables, task boxes, the layout button's box and group scale | the image stayed at its pixel size (gpui sizes an image by its pixels): now its header's size times the zoom (`imagesize`, which gpui's `usvg` brings already); the 1 px lines (rule, h1/h2 rule, table and placeholder borders, the open task box, underline and strikethrough) were 1 logical px at every zoom: now the zoom's px on whole device pixels (`device_line`), the task box's radius zoomed; at 1.5 the status badge, which sits over the preview, went under a code block scrolled there: the Right layout is now laid right to left so the text half, and its badge, paint last |
| Below | the text half was 0 px wide (a percentage width of the column), so the top half was empty and took no clicks; the separator too | the halves and the line stretch across the column instead |
| a click on the layout buttons with the preview hidden | the click also moved the caret in the text under the button (3:96 after choosing Only) | the button's box occludes and keeps the mouse-down |
| a split, a second window | each editor its own preview and scroll; a split's new editor starts at the top, its preview with it | a preview's first follow came on the editor's first notify (a theme change, say) and scrolled it back to the editor's top: it now starts at the editor's top row once laid out, and later follows only the caret and the editor's scrolling |
| session restore (`XPROBE_KEEP_CONFIG=1`) | WEEP reopens the session's workspaces with no editor tabs (no folds, no scroll), so no preview comes back: consistent with the editor's per-view state, nothing to restore | — |

Fleet's own restore of a tab's split and layout was not seen: the probe makes Fleet's config
folder new for every run (estimate). Not seen either: macOS, Windows, a GIF (gpui animates it).

### "Show Preview Only": the badge, the find bar and the keys

Fleet (`sample.md`, the group's middle button): the tab body shows the preview (spinning) and
the layout button where it always is; **no status badge**. Ctrl+F then showed nothing and
changed nothing (no find bar, the layout kept); typing `XYZ` changed nothing (no modified dot,
the status bar's caret stayed at 7:1, the file on disk unchanged): the focus is on the page,
which takes no keys. Alt+P hid the preview and brought the text back, unedited. A file with
problems was not tried: the badge is gone in this layout whatever it would say.

WEEP did the same for the badge (the editor is not laid out), but its Ctrl+F opened the pane's
find bar on the hidden editor (laid nowhere, its field taking the keys), and any path that
focuses the active editor (a tab switched back to, a popup closed) put the keys into text
nobody could see. Now: the find bar and its replace and occurrence actions do nothing while the
active editor shows its preview alone, and a hidden editor that gets the focus hands it to its
preview at once (`Workspace::keep_focus_off_hidden_text`). Seen: Ctrl+F, typing, a switch to
another tab and back with typing: no find bar, no edit, no modified dot; Alt+P back to the text.

### Markdown soft-wraps, whatever the setting

Fleet, the same files, the setting changed live (it applies live: `wrap.txt` wrapped as soon as
it was set true) and then set false before Fleet started:

| `editor.softWrapEnabled` | `.md` (preview shown) | `.md` (preview hidden, Alt+P) | `wrap.txt`, `src/long.rs` |
|---|---|---|---|
| unset | wraps | wraps | do not wrap |
| `true` | wraps | wraps | wrap |
| `false` | wraps | wraps | do not wrap |

So Markdown wraps always, preview or not, and no key turns it off: Fleet's settings list
(`tools/fleet-probe/out/settings.txt`) has `editor.softWrapEnabled` and
`editor.guideToSoftWrapBy` alone, and the Markdown plugin's documentation lists two keys
(`markdown.preview.scroll.on.editor.selection`, `markdown.code.fence.editor.highlighting`), no
wrap; there is no language override in Fleet's documented settings. WEEP now wraps a Markdown
editor whatever the key says (`editor::always_wraps`, by the document's language, not the file
name; tested), in both skins; plain text and Rust follow the key as before. Seen: `sample.md`
and `long.md` wrap at the half's width beside the preview and at the body's width without it.

The wrap's form, measured on the same files: Fleet breaks after a blank where one is in reach
(`src/long.rs`: the row ends `sixth_value +`, the next starts `seventh_value`); a blank that
would cross the edge starts the next row (`wrap.txt`, `long.md`: rows of 15 words end at the
edge and the next begins with the blank before `word15`); a run with no blank breaks at the edge
(`[link](https://example.org/page)` / `.`; `~~` / `strike~~`). WEEP's `wrap_points` already
breaks so. **Continuation rows are indented to the line's own indentation** (the indented code
block in `long.md` and the string in `src/long.rs`: every row at the line's 4 or 8 columns; a
list item `- word…`: its rows at column 0, the line's indentation, not under the text after
`- `); WEEP's start at column 0. Not built: every row's x would shift by its line's indent, which
`editor/inlay.rs`'s map does not hold today (a segment is a char range at x 0), and the element's
caret, selection, click, hint, guide and scrollbar code each reads a row's x from it; done
properly it is the map carrying an x offset per segment and every one of those reading it, with
the wrap width reduced by the indent. Left (estimate of size: the map and the element's row code).

### `complete-statement` over several lines

Fleet's action does nothing visible here in any language ("Ported leftovers: smart-port"), so
the forms stay WEEP's own, extended from the single-line ones (`weep_syntax::complete_statement`,
tested in Rust, JSON and TOML). The statement is now where the tree says it starts: the item of
the nearest block, or of the nearest list that closes after the caret's line (a list the
statement leaves open, the tree's `MISSING` closer, is part of it); where error recovery joined
two statements, a later line as far left as the statement's own (not a closer or a `.`) starts
the next one. Then:

| case | WEEP |
|---|---|
| brackets opened on earlier lines and closed nowhere below | closed after the caret line's own: inline when the opener had more on its line (`foo(1,` / `2` → `2);`), else on a line of their own at the opener's indentation after a `,` in Rust and TOML (`let v = vec![` / `1,` / `2` → `2,` / `];`); JSON adds no `,` before such a closer (`2` / `],` when a member follows) |
| a bracket closed below (a closer at its opener's indentation, or one the tree closes after the line) | the caret's line is an item of it: the single-line form (`h(1` above `);` → `h(1),`) |
| the terminator | the statement's head decides: `;`, or `,` in a match arm, field, argument or element (`None => foo(1,` / `2` → `2),`); a block head over several lines (`if a &&` / `b`) takes its body at the head's indentation |
| a method chain, a block left open several lines up | the line's form (`.c()` → `.c();`; `h()` in an unclosed `if x {` → `h();`; a block's `{` is never closed) |
| a comment after the caret's code | stays on the caret's line, before a closer moved below |
| several carets | each its own statement, all in one undo step; a caret in a string or a comment stays where it is |
| inside a string (a closed one, or one from an earlier line) or a comment with no code before it on its line, in all three languages | nothing at all (was: a comment line opened a line below; a block comment's or a multi-line string's lines were completed as code). A string the line leaves open is still closed, and a comment after code still lets the code be finished |

Seen on WEEP's screen (both skins): `let v = vec![` / `1,` / `2` above `}` → `2,` / `];`, and a
match arm `None => foo(1,` / `2` → `2),`, the saved files read back. Estimates, all of it.

### The harness: no bus, no opener, a click gpui's links take

`xprobe.py` now gives a WEEP run a runtime folder of its own and a session bus address that
leads nowhere, puts recording stand-ins for all six programs gpui's `open_url` tries (`xdg-open`,
`gio`, `gnome-open`, `kde-open6`, `kde-open5`, `kde-open`) first on PATH, and with
`XPROBE_NO_OPENER=1` hides them all; its click holds the button 100 ms (`docs/probe-plan.md`,
"Linux, headless"). Seen: WEEP starts and draws with them; with no opener, a click on the
preview's `https://example.org/page` link left WEEP with no child and no socket but the X
server's; with the stand-ins, the same click logged the URL once. One run before `gio` and the
KDE openers were covered (only `xdg-open` hidden) reached them and started the user's Chrome
on the real profile, which aborted on its own profile lock without opening a window; nothing
else of the user's was touched that the lane could see. The `editor`, `find`, `rings` and
`tabs` scenes ran through on WEEP with the new click.


## Leftover gaps: start-gaps (Linux, `xprobe.py` displays 121 and 221, scale 2, 2026-12-02)

Shots in the session's scratch, `start-gaps-lane/out/` (`f-*` Fleet, `w-*` WEEP).

- **A snapshot restored into an open document** (no Fleet probe: WEEP's own Snapshots tool). The
  conversion the restore did inside gpui code (the snapshot's CRLF pairs to LF, then
  `minimal_edit`) is now `weep_history::restore_edit`, tested on a real buffer: a CRLF snapshot
  into an LF document stays LF and replaces only the line that differs, an LF snapshot into a
  CRLF document is saved as CRLF, a lone CR stays (as a document opening a file keeps one), no
  final newline in the snapshot leaves none, bytes that are not UTF-8 read lossily.
- **The session after a crash or a kill.** It was written only at the quit, so a kill restored
  nothing. Fleet (`f-kill-restore.png`): killed with `kill -9` with two workspaces open, it
  started on its startup page and restored neither; stopped (SIGTERM) with one open, the same;
  quit from its startup page (its last window closed to the page, then the page closed: Fleet on
  Linux has no Quit, its Ctrl+Q and the Actions list's "quit" find nothing), the startup page
  again (`f-sp-quit-restore.png`). A Fleet that restores after a clean quit with windows open
  could not be brought about on Linux. Losing every open workspace to a crash reads as a defect
  of Fleet's, not a form, so WEEP keeps `restoreWorkspacesOnStartup`'s promise across a kill:
  `session.json` is written at every window's opening and closing, through a temporary file
  renamed over it (`layout.json` too), each window's root kept beside its entry so no
  workspace is read mid-update. The rule at the quit stays: Ctrl+Q writes what is open, the last
  window closing into a quit is the session, and the quit's own closings write nothing after it
  (`start_page::session_after`, tested); the last window closing to the startup page writes an
  empty session, as Fleet's start page after a quit there. Seen in WEEP (display 221, release
  build, `XPROBE_KEEP_CONFIG=1`): two windows open (the second through
  `show-recent-workspaces`), `kill -9`, `weep` with no argument: both windows came back (the X
  window names `probe-fixture-…` and `second`, `session.json` listing both); Ctrl+Q with both:
  both kept; Ctrl+Shift+F4 on one: the other alone; on the last: the startup page and `[]`;
  Ctrl+Q there: `[]`. `xprobe.py` now keeps Fleet's config folder too under
  `XPROBE_KEEP_CONFIG=1`, and starts Fleet with no argument for a workspace of `-`.
- **The recent files on the tui welcome** (no Fleet probe: the tui skin is WEEP's own). The
  welcome lists the Fleet skin's rows (`empty_pane_rows`) under its chords: `Recent Files`, then
  the name and the path cut in its middle (`fit_middle`, tested), the selected row filled
  (`docs/tui-skin.md`). Up, Down and Enter now sit on the element that holds the pane's focus in
  both skins: on the empty pane's own child they were never on gpui's dispatch path, so the Fleet
  skin's Down and Enter did nothing either once the pane had the focus (the start-forms pass saw
  the wash move only before). Seen on display 221 in both skins (`w-tui-keys.png`,
  `w-fleet-keys.png`, `w-enter-tabs.png`): three files opened and closed, a click on the pane,
  Down Down to `Cargo.toml`, Up to `notes.txt`, Enter opened `notes.txt`.
- **Text Search that finds nothing** (Fleet `f-ts1` to `f-ts8`, WEEP `w-fleet-ts*`, `w-tui-ts*`).
  Fleet's Goto Text Search with a query and no match drops its count row and shrinks to the
  fields and "Nothing found" (`text.tertiary`), with or without a scope: 232 tall at 1280 × 800
  (the folder row's bottom at 172, the popup's at 296), the words centred, cap top 233.5. With a
  filter set a link in `link.text.default` sits on a line 18 under the words (cap tops 225.5 and
  243.5), its words by the filter: "Search in the whole project" ("In folder"), "Search without
  file mask" (the mask), "Search without filters" (both); a click empties those fields, the
  folder field keeping the focus, and searches again (21 results back). The panel's Search tool
  says "Nothing found" in its own space with no link, scoped or not (`f-st4`, `f-st5`), as WEEP's
  already did. WEEP: the same (`weep_search::Widen`, tested; `SEARCH_NOTHING_*` in `theme.rs`):
  the popup's bottom edge on Fleet's (device row 592), the words' and the link's ink within 0.5
  (cap tops 450 / 487 device against 451 / 487, unscoped 468 against 467), the link's colour
  equal; blank while the next search runs, so typing does not make the popup jump. The tui skin:
  the box shrinks to the fields over the rule and the two rows, `Nothing found` in
  `text_tertiary` and the link in `link`, each centred, a click on the link as above.
- **`open` (Ctrl+O) and `empty-workspace/initiate-opening-file-or-folder`.** Fleet (`f-open1` to
  `f-open15`): a full file dialog in the window, not a list: back and forward buttons, the path
  field (opening on the workspace's folder with a trailing `/`, later on the last folder used),
  an up button and a filter button over a tree of the folder (chevrons to expand, hidden entries
  listed in a dim colour), Cancel, New Folder and Open (blue, disabled while the path is not
  there). Typing completes in a dropdown under the field (folder and file rows with icons), a
  missing path shows "File not found" in a red band under the field at once. A file opened as a
  tab in this window; a folder (selected, Open) opened in a new window, the first one kept; from
  the startup page a workspace opens in the page's place. Not seen: Tab in the field, a file
  outside the workspace, `~` (the sandbox's home is a scratch one). A tree of modal parts with
  its own navigation is the dialog the roadmap's rules keep out, so the departure stays and both
  ids are bound (`open` | `empty-workspace/initiate-opening-file-or-folder`, in a workspace and
  on the startup page) to WEEP's prompt under the toolbar, `PromptKind::OpenPath`
  (`open_path.rs`, tested): "Open" over a field that starts on the workspace's folder and a
  slash (the home folder on the startup page), the folder's entries as rows (folders first with
  `/`, then files, by name, narrowed by the name typed in any case, hidden ones once a `.` is
  typed: estimates), Tab or a click puts the selected row in place of the name (a file's click
  opens it), Enter opens the typed path: a folder as a workspace in a new window (this one
  stays; from the startup page in its place), a file as a tab (from the startup page, in its
  folder's workspace), `~` the home folder, a relative path from the workspace's folder, and a
  path that is not there keeps the prompt with Fleet's words "File not found" under the field
  (the branch prompt's red circle). Every text field now keeps its caret in view: a text longer
  than the field shifts left (`input::scroll_to_show`, tested), as Fleet's path field showed
  its end. The startup page's "Open..." tile and button show the same prompt in place of its
  field. Seen on display 221 in both skins (`w-fleet-open.png`, `w-tui-open.png`,
  `w-fleet-sp.png`): the rows, `sr` Tab `ma` Tab, Enter opened `main.rs`; `~/definitely-…` said
  "File not found"; `../second` opened a second window (X names `main.rs — probe-fixture-…` and
  `second`); on the startup page a missing path, then `…/second/` Tab Enter opened `lib.rs` in a
  `second` window in the page's place. "Add Rust Toolchain..." (`workspace/toolchains.rs`)
  should use the same prompt (a folder with completion is what it asks for); it is left as it
  is.

## Leftovers: fixes after the walk (walk-fixes; Linux, `xprobe.py` displays 124 and 224, scale 2, 2026-12-02)

The walk's six open entries, worst first. Fleet 1.48 seen through `xprobe.py`'s sandbox; the
server's timing read off a stand-in `rust-analyzer` that logs every LSP message with a timestamp
and can hold the answer to `prepareRename` back (in Fleet's scratch cache for Fleet, first on
`PATH` for WEEP). Shots in the session's scratch, `walk-fixes-lane/shots/`.

**1. F2, and the keys typed before the rename opens.** Where the time goes: WEEP sends
`prepareRename` 6-8 ms after F2 (the pending `didChange` flushed first) and rust-analyzer
answered in under 1 ms when idle, also right after an edit; `documentHighlight` follows the
answer by 12 ms. None of the two seconds is WEEP's: they are the server's while it is busy (the
walk had cargo builds and a debug session going). Fleet, with its server held back 3 s: the
keys typed meanwhile go into the document at the caret (`RecAord`), and the rename then opens
on the whole word with them in it ("Renaming 'Record'" over `RecAbcord`), so what was typed
ends up in the new name; on `u32` (refused: "No references found at position") the typing stayed
in the file and nothing said why. WEEP now holds the keys from F2 to the answer instead of typing
them into the document (a keystroke interceptor, `workspace/smart/rename.rs` `Held`): text is
typed into the name once the rename opens (over the name when `rename.selectOnRename` selects
it), Enter after it asks for the rename, Backspace takes the last char back, Escape gives up,
anything else (Ctrl+A, the caret keys, chords) is dropped; focus leaving the editor ends the hold.
A refusal drops them, and its "Nothing to rename here" says so; the hold lasts 3 s at most
(`RENAME_WAIT`, an estimate), after which "Not renamed: the language server did not answer in
time" shows, a late answer opens nothing and keys are the editor's again. Seen with the server
held 2 s: F2, `Entry` typed at once, then the rename opened with `Entry` and Enter renamed all
six; F2, `Item` and Enter all typed before the answer renamed all six (read back from disk); F2
on `pub` with `zz` typed: the notification, nothing typed, the next key typed as usual; held 5 s:
the bound's message at 3 s and nothing opened at 5 s. Fleet types the early keys into the file
first, which a refusal leaves there; WEEP does not, by the walk's rule.

**2. The dead click at the terminal's top edge.** Bisected by clicking every logical pixel from
495 to 512 with the editor focused first and typing a marker: 495-510 took the keys nowhere, 511
on went to the terminal. Those pixels are not the terminal's: they are the tool panel's tab row
(`PANEL_HEADER_PAD_BOTTOM`, 5 px under the tabs) and its empty stretch beside them; the rows'
room, where a part row is cut, starts 1.33 lower. gpui focuses an element that tracks a focus
handle on a press inside it, and the island tracks the panel's handle, which holds no keys. Fleet,
the same clicks (495 and 508) with its editor focused: the editor kept the focus and took the
typing. A press on the tab row now leaves the focus where it was (`render_panel_tabs`); in the
tui skin the panel's frame does the same (its top line round the labels and its bottom line were
dead too: typed `echo AT490`/`AT769` reached nothing; now the editor, or the Files tool when it
had the focus, keeps it). Seen after: 495-510 keep the editor's focus, 509 and 511-512 and the
bottom edge (769, 771) give the terminal the keys, scrolled back or not, with the find bar open
(507 kept the editor, 512 the terminal), and with `nvim -u NONE -c 'set mouse=a'` a press on its
top row after one on the strip let `:q!` end it (`pgrep`).

**3. A link cut by the view's edges.** `grid_links` read lines from the snapshot's rows only, so
a wrapped path whose first row had scrolled above the view was read from its middle (no `/` in
front: plain text). The snapshot now also carries the rows past its edges that belong to its
first and last lines (`Snapshot::lead`, the rows above that wrap into the first row, and
`Snapshot::tail`, the rows below while the last one wraps on; 16 at most each way, an estimate:
a link is not longer), not painted; `grid_links` reads each cut line whole and keeps the spans on
the rows shown, a link wholly past the edges being none. OSC 8 hyperlinks cut so keep their URI;
underlined URLs and the `link`-coloured paths alike. Tested on its own (`links.rs`) and with a
real shell (`a_link_cut_by_the_views_top`, three rows of a path over 16 columns). Seen: an
absolute `src/main.rs:3:1` path over two rows, one notch back so only its second row showed, in
the link colour and opened at 3:1 by Ctrl+click; a URL over two rows with only a sliver of its
first row at the view's bottom, a plain click handed the whole URL (to `/end`) to the stand-in
`xdg-open`; the tui skin, the second row of a path at the frame's top, Ctrl+click opened 5:1.
Fleet was not looked at for this: its terminal reads a wrapped path whole (terminal-port lane),
and a link that vanishes when its first row scrolls off is a defect, not a form.

**4. A link to another file's heading.** The preview's `link_target` dropped the `#` part of a
file link. It now keeps it (`LinkTarget::File(path, anchor)`); the workspace opens the file and,
for a Markdown file, takes the heading's line from `Markdown::anchor_line`, the function the
preview's own `#anchor` links already use (GitHub's slugs, repeats numbered `-1`, `-2`, any
script, `%`-escapes decoded; tested in `weep-markdown`): the caret goes to that line, centred,
and the file's preview scrolls the heading to its top once laid out, in place of the editor's
top row a preview otherwise starts at (the editor gaps lane's start, kept for every other open),
and stays there while the editor settles round it, until the caret leaves the line. A missing
anchor opens the file at its top. In "Show Preview Only" the preview scrolls the same and the
text stays out of reach (the editor gaps lane's rule: the focus goes to the preview). Fleet could
not be looked at: offline its preview (JCEF) shows only its spinner (as the markdown-port lane
found), so the form is the brief's. Seen on the branch with the editor gaps lane's preview:
`other.md`'s `guide.md#second-part` opened `guide.md` at 183:1 with "Second part" in the
preview, also with `guide.md`'s preview already shown Below, Only (then `zzz`, Enter, Backspace,
Ctrl+S left the file's checksum as it was) and on the Right; `uni.md#über-straße-1` went to the
second "Über Straße" (87:1, its heading at the preview's top); `guide.md#nope` opened it at 1:1;
a plain open of `long.md` started its preview at the editor's top row. The tui skin: the same
three links in its one layout (it has no layout buttons).

**5. `workingDir` and Fleet's variables.** Fleet's data documents no list: the only variables in
its bundled files are `$PROJECT_DIR$` and `$USER_HOME$`, in the Java plugin's `run.json`
examples (`documentation.yaml`); the run plugin's own documentation names none. So Fleet was run:
a fixture whose rows print what they get to files (`printf '%s|' "$@"`, `env`, `pwd`), every
field tried, each row started from the Run popup. Fleet expanded `$PROJECT_DIR$` and
`$WORKSPACE_DIR$` (both the workspace's folder) and `$USER_HOME$` (the home), inside a longer
string too (`a$PROJECT_DIR$b`), in `program`, `args`, `cargoArgs` (`cargo locate-project
--manifest-path $PROJECT_DIR$/Cargo.toml` found it), `workingDir`, `environment`'s values and
`environmentFile`'s path, but not inside the environment file (`V=$PROJECT_DIR$` arrived as
written); the command line at the output's top shows the expanded words. Left as written:
`$FOO$`, `$HOME$`, `$PROJECT_NAME$`, `$FileDir$`, `$ProjectFileDir$`, `${PROJECT_DIR}`, `$$`,
`$PROJECT_DIR`. WEEP now expands exactly those three, in `weep-run`
(`config::expand_variables`, applied by `RunConfig::command`, which every run goes through: the
popup's rows, a chain's dependencies, the gutter's rows made in memory, the debugger's and the
Tests tool's), tested; the same fixture run in WEEP wrote the same files as Fleet's. A
`workingDir` that cannot be entered: Fleet said "Error: Failed to spawn command 'sh': No such
file or directory (os error 2)", which names the program, not the folder, the same words as a
missing program; WEEP now says "Could not start: the working directory /…/nope/dir does not
exist" (or "is not a folder"), naming it, and keeps the OS's words for every other failure
(`process::spawn_error`). Not settled here: what Fleet does with `$USER_HOME$` when no home is
known (WEEP leaves it as written).

**6. Looks: left as they are, because Fleet draws them the same.** A run tab's buttons in Fleet
1.48 sit over the command line's end on their own boxed background, and the command line runs
on under them and shows again past them (`margs`, whose expanded command line is longer than
the panel: `…project` under the rerun button, `-` after it); while a row runs, Stop and Rerun
are one boxed group at the same place (`long`). WEEP's debug tab in the walk's shot is that
form. The Markdown layout button with the preview hidden: Fleet soft-wraps the text at the
editor's edge, not before the button, and an unbreakable line's row runs under the button,
which covers the last columns with its own background (`…qrstuvw` under it, a 300-letter line).
WEEP's button over the text's last column is that form.

Left after this lane: the 3 s hold before a rename is given up (`RENAME_WAIT`) and the folder
messages' words are estimates; Fleet's preview could not be seen offline, so where a cross-file
heading lands in it is the brief's form; `$USER_HOME$` without a known home stays as written
(not seen in Fleet).

## Leftover gaps: md-perf (Linux, `xprobe.py` display 125, scale 2, 2026-12-02)

A walk lane found WEEP unusable with a 40,000-line Markdown file active and its preview shown.
WEEP only (Fleet's preview does not paint here: "Ported leftovers: markdown-port"). Fixture: a
generated `docs/long.md` of 40,000 lines and 1.9 MB (2,819 headings, paragraphs with links,
emphasis and code spans, lists with tasks, `rust` fences, tables, quotes, rules, a local PNG;
10,583 top-level blocks), and the same generator at 1,000 and 10,000 lines. Release builds,
timed by a probe build of the lane's own (not committed) that logs, to stderr, the time from
the window's render to the end of its paint ("frame"), a key's arrival, and the preview's parse;
CPU from `/proc/<pid>/stat`; a driver sending keys and wheel notches with `xdotool` on the run's
display. `perf` is not allowed on this machine (`perf_event_paranoid` 2).

**Where the time went** (before):

| file | frame (idle) | preview's own render (elements built) | its parse |
|---|---|---|---|
| `short.md` (3 lines) | 1.6 ms | 0.0 ms | 0.0 ms |
| 1,000 lines | 92 ms | 1.2 ms | 0.7 ms |
| 10,000 lines | 1.33 s | 12 ms | 7 ms |
| 40,000 lines | 4.9-6.7 s | 45-80 ms | 36 ms |

The preview was one flex column holding every block, in a scrolling `div`: each frame gpui laid
out (taffy), shaped and wrapped, and painted all 10,583 blocks, whatever showed. That is 98 % of
the frame; building the elements and parsing are the rest. The window draws a frame on every
notification, and the editor's caret blinks every 500 ms, so with the file idle a frame of 5-6 s
began as soon as the last ended: 113 % CPU with nothing typed, a key taken 1.5-10 s after it was
sent, a tab switch shown 2.5-6.5 s late, the first frame 9.1 s after launch.

**Fixed: the blocks are a virtual list.** The page is gpui's `list`: each top-level block an
item, laid out only in view and 400 px past either edge (`OVERDRAW`, an estimate), measured as it
comes into view, its height kept until an edit changes it. After a parse the blocks are compared
with the last parse's (`weep_markdown::changed_blocks`, tested: the common head and tail by kind
and text, the lines aside) and the list measures again only what changed (in place) or splices it
(a block typed into at the top of the view keeps its place). The page's padding and the gaps are
the items' own. A scroll to a line goes to its block by index whether or not it was ever laid
out: at once when its height is known, else to its top, then into it on the next frame. A
reveal (the caret's line) asks whether the block shows from the list's last layout. Heights are
measured again when the zoom, the text size or the skin changes. The tui skin still snaps the
offset to whole rows.

| 40,000 lines, preview shown | before | after the list |
|---|---|---|
| frame, idle | 4.9 s | 10.6 ms (10.5 with the preview hidden) |
| CPU, idle 10 s | 113 % | 23 % (`short.md`: 21 %) |
| first frame after launch | 9.1 s | 2.7 s |
| a tab switch, to and from | 2.5-6.5 s | 23-32 ms (`short.md`: 11-20 ms) |
| 20 wheel notches on the preview | 2 frames of 1.35 s | 25 frames, 12.9 ms each |
| a key typed into the editor | frame 6.3 s, shown 14-16 s later | frame 1.2 s (below) |

The rest of the idle 21-23 % is the caret's blink drawn through Mesa's software Vulkan at 2560 x
1600, as with `short.md`: the same with no preview.

**Fixed: the preview parses off the main thread, and only when the text changed.** It parsed
in its render (36 ms for 40,000 lines, plus the code blocks' highlighting the first time) and
asked for a frame on every notification of the editor's, the caret's blink included. Now the
document's change starts a parse in the background (the rope shared, made a string there), with
the code highlighted there too and the changed range worked out there; one parse runs at a
time, and when it lands and the text has changed meanwhile the next starts on the newest text,
so an older parse never replaces a newer one and the editor never waits. No debounce: a parse
lasts as long as a debounce would. The preview asks for a frame only when a parse lands or it
scrolled (following the caret or the editor's top row). Typing shows in the preview on the
frame after the parse lands (40 ms here). A link's `#anchor` to another file still parses that
file once on the main thread to find the heading's line (36 ms for 40,000 lines, once per click).

After both fixes, the same driver (frames are the window's, the editor's included):

| | 1,000 lines | 10,000 lines | 40,000 lines | 40,000, preview hidden |
|---|---|---|---|---|
| frame, idle (before) | 2.3 ms (92 ms) | 3.8 ms (1.33 s) | 10.0 ms (4.9 s) | 9.8 ms |
| CPU, idle 10 s (before) | 24 % (30 %) | 22 % (111 %) | 22 % (113 %) | 22 % |
| tab switch to the file | 22-24 ms | 23-25 ms | 27-31 ms | 30-32 ms |
| wheel, frames of | 2.7 ms | 5.0 ms | 11.8 ms (preview), 10.8 (editor) | 11.5 ms |
| a key typed: frame | 30 ms | 300 ms | 1.17 s | 1.17 s |

Goto on the 40,000-line file: the panel's first frame 73 ms, Enter onto another file 14 ms (2 s
and more before). The find bar: typing `section` gave frames of 31 ms on average, 147 ms at
most (the search over the whole text per key). The problems widget: the parser's problems are
computed once per edit, under 2 ms here.

**Left: a key typed into a long Markdown file waits for the editor, not the preview.** The
1.17 s per key is the same with the preview hidden and grows with the file (30 ms at 1,000
lines, 300 ms at 10,000); a `.txt` copy of the same file types in 7 ms. Timed in the probe
build: `Document::syntax` parses the whole text again from scratch (518 ms; weep-syntax's
incremental `reparse_edited` is there but unused), the folds read the new tree (34 ms),
`Document::syntax_spans` highlights the whole text again, tree-sitter-highlight parsing it a
second time with the inline grammar injected (607 ms), and the display map rebuilds every row's
wrap (48 ms; Markdown always wraps). Older than the preview, and the same for any grammar on a
long file. What it takes: an incremental reparse (an `InputEdit` from the old and new text's
common head and tail), highlights of the rows in view from that tree (or the whole text
highlighted off the main thread, the last spans moved through the edits meanwhile, as the
semantic tokens already are), and the map rewrapping only the rows an edit touched. Not done
here: each touches every feature that reads the tree or the spans. *Settled by editor-perf
(below): an incremental reparse off the main thread, the rows in view highlighted from the
tree, the rewrap of the rows an edit touched.*

**Idle CPU** stays at 21-24 % with or without a preview, with a 3-line file too, and with
`editor.caretBlinkingEnabled` false: WEEP draws a frame about once a second with nothing
happening (10 frames in 10 s in every run), each presented through software Vulkan at 2560 x
1600. Its cause is not the preview's and was not chased. *Settled by editor-perf (below): the
settings poll took the settings global mutably every second.*

Tested: `a_long_document_parses_in_time` (40,000 generated lines within 5 s in a test build;
about 35 ms in a release build) and `changed_blocks_keep_what_an_edit_left` (nine edits, from a
letter typed to a fence left open: the old blocks with the range replaced are the new parse's).
Measured by hand only: everything gpui does (frames, the list, the background parse). Seen on
the screen (both skins): the preview at the file's top and following the caret to the end and
to line 20,001 (revealed a third of the way down), `[to part 40](#part-40)` scrolling to a
heading 29,000 lines down that was never laid out, Alt+P hiding and showing, a typed `ZZZ` in
the preview's heading, the tui skin's rows on the grid after a jump to line 29,120. The other
layouts, a split and a second window go through the same code and were not walked again.

## Leftover gaps: editor-perf (Linux, `xprobe.py` displays 126 and 226, scale 2, 2026-12-02)

What md-perf left: a key typed into a long file with a grammar waits for the editor. WEEP only,
release builds, timed by a probe build of the lane's own (not committed: timers to stderr from
the window's render to the end of the editor's paint, a key's arrival, and named steps inside
them; `perf` is not allowed here). Fixtures from a generator of the lane's: 40,000-line files of
each grammar (`long.md` 1.7 MB with headings, paragraphs of 120 words, lists with tasks, `rust`
fences, tables, quotes, rules; `long.rs` 1.0 MB of structs and impls with doc comments,
attributes, macros and strings, which parses without an error; `long.json` 0.5 MB, 33,344
lines; `long.toml` 0.6 MB of `[[item]]` tables), and 10,000 and 1,000 lines of each. Keys typed
at 1:1 with `xdotool` on the run's display, three per run; rust-analyzer hidden (`--hide`)
unless said.

**Before** (per key; ms; every step is per key and grows with the file):

| 40,000 lines | frame | parse again (`Document::syntax`) | folds from the tree | highlight (`syntax_spans`) | display map |
|---|---|---|---|---|---|
| Markdown | 1,007 | 455 (from scratch) | 20 | 511 (a second parse inside) | 43 (always wrapped) |
| Rust | 497-516 | 160-170 | 13 | 294-303 | 1.4 |
| JSON | 160-168 | 51 | 9 | 90-96 | 1.2 |
| TOML | 282-292 | 91-95 | 12 | 154-160 | 1.3 |

Besides: the identifier occurrences under the caret are searched in the whole text once per
key (`occurrences`, 2-10 ms), and every idle frame of the 40,000-line files takes 10 ms,
1.5 ms of it the editor's prepaint.

### A document parses again from its old tree

The buffer's edit log now keeps each change in bytes and in the points a parser counts (rows at
`\n` only, columns in bytes; counted from the text when it holds another line break, a lone CR
or U+2028, where a rope's rows are not a parser's): `Buffer::byte_edits_since`. The document
tells its tree every edit since the tree's text, in order, and parses again from the old tree
(`SyntaxTree::edit`, `reparse_source`), reading the rope in pieces instead of a string of the
whole text. A full parse is left only for a tree the log no longer reaches back to. Every path
that changes the text goes through the buffer's one `apply`, so typing at one caret or several,
undo and redo, a reload, a server's or a rename's edits, a snippet, a restore and a conflict's
resolution all reach it.

Tested: `byte_edits_tell_a_parser_each_change` (weep-text: 1,600 random edits, undo and redo
over multi-byte chars, CR, U+2028; each edit's bytes and points against the texts before and
after it), `incremental_trees_equal_fresh_parses` (weep-syntax: every grammar, seven seeds of
250 rounds each from a sample text and one from an empty file; one edit or up to four before a
reparse, at the ends and anywhere, inserts, deletions and replacements of pieces with
multi-byte chars, CRLF and each grammar's delimiters; every node's kind, bytes, points and
error state equal to a fresh parse's, and the S-expression), `a_rope_parses_as_its_string`, and
`the_syntax_tree_follows_every_edit_incrementally` (weep: a document of each grammar through
1,600 random typed keys at one and two carets, backspaces, line breaks, undo, redo, a replaced
text, edits at ranges, a trim on save; the tree, its folds and its problems equal a fresh
parse's). Markdown's grammar is tree-sitter-md's block grammar only, in the tree and in the
highlighting (the inline grammar is never parsed: the highlighter's injection callback answers
no language, so neither the inline nodes nor a fence's code were ever coloured by it; the
md-perf section's "with the inline grammar injected" was not so).

What the reparse costs, per key in the 40,000-line files (ms; a letter, a line break and a `{`
at a line's start near the file's start, middle and end): Rust 9-20, TOML 8-10 (46 for a line
break at the top), JSON 0.02-2.8, and Markdown 270: the block grammar's external scanner lets
tree-sitter reuse little, a third less than parsing from scratch. Before and after in the app,
per key: Rust's parse 160-170 → 11-15, TOML's 91-95 → 10-11.5, JSON's 51 → under 0.05,
Markdown's 455 → 110-270. Hence the parse leaves the main thread below.

### Only the rows in view are highlighted, from the document's tree

The document highlighted the whole text on every key through tree-sitter-highlight, which
parses the text a second time to do it. Now a view asks for the spans of the rows it shows
(runs of whole rows, a folded block's hidden rows left out; a sticky line's row on its own)
and the document reads them off the tree it keeps (`Highlighter::highlight_tree`, weep-syntax's
`highlight`): a query cursor limited to those bytes, with tree-sitter-highlight's own query
(its injection patterns included, so the captures come the same) and its rules for a single
layer (the innermost open capture colours a byte, a later pattern on the same node wins, an
injection's match is dropped). The server's semantic tokens are laid over them for the same
bytes. The spans are kept until the text, the tokens or the rows change, so an idle frame
reads them again for nothing. `Document::attribute_at` (the occurrence boxes' keyword test)
answers from the painted spans when the byte is among them, else from the tree.

Tested: `spans_from_the_tree_equal_tree_sitter_highlights` (every grammar, a sample text
three times over edited at random 150 times, broken texts too; the spans of the whole text and
of twelve random ranges each round equal tree-sitter-highlight's cut to the range; the test
fails when the "last pattern wins" rule is left out). Shots (below) of a screen of each grammar
in three looks, before and after a typed quote and its undo: identical to the pixel.

| per key, 40,000 lines (ms) | before | after |
|---|---|---|
| highlight, Markdown | 511 | 0.06 |
| highlight, Rust | 294-303 | 0.14-0.18 |
| highlight, JSON | 90-96 | 0.06 |
| highlight, TOML | 154-160 | 0.07 |
| frame, Rust / JSON / TOML | 497-516 / 160-168 / 282-292 | 48-51 / 19-21 / 38-39 |
| frame, Markdown | 1,007 | 164-379 (the parse, below) |

### The parse runs off the main thread; what acts on the tree parses now

Markdown's reparse (270 ms) and Rust's (9-20 ms) are still more than a frame. Now an edit (and
a view's first frame) starts a parse in the background from the tree told the edits since, one
at a time; when it lands and the text has moved on, the next starts on the newest text, as the
Markdown preview's parse does. The parse brings back what was computed from the tree at every
key before: the folds, the syntax errors and the symbols (`Analysis`). Meanwhile:

- **Drawn from the last tree, told the edits**: the colours of the rows in view, the bracket
  pair's boxes (`Document::edited_tree`). The tree's places are the current text's; only the
  structure an edit changed waits for the parse (a typed quote recolours the rest of the line
  when it lands, 2-300 ms later by the file).
- **Shown as the last parse found them, moved through the edits since** (`moved`: a place
  inside a replaced stretch goes to its end; text typed where a node starts goes before it, where
  one ends after it): the folds (the gutter's chevrons, the sticky lines' heads, the
  crumbs' blocks), the parser's syntax errors (underlines, the problems widget and badge and the
  problem navigation), the symbols (the status bar's crumbs, Goto's symbols). Each is moved once per
  buffer version and parse, no longer computed per frame: the crumbs walked the whole tree for
  the symbols on every frame (13 ms in Rust, 4 ms in Markdown).
- **Parsed now, on the main thread, when the last parse is older**: what edits the text by the
  tree or hides text by it: `complete-statement`, expand and shrink selection, go to the
  matching bracket, a fold made (the chevron, `collapse-folding`, fold all) (`Document::syntax`,
  `exact_folds`). A wrong tree never makes their edit; at worst they wait one parse.
- **Unchanged**: the diff view, the merge card's sides, the Markdown preview's code blocks, the
  macro expansion and the debug console highlight their own text whole, as before; the
  semantic tokens, the server's diagnostics, inlay hints, code vision, run icons and gutter
  marks follow the edits as before; the occurrence boxes' keyword test reads the painted spans;
  quick evaluate's code test reads its row's spans; the indent guides and the problems from the
  server do not read the tree.

A document no view has drawn (tests, a file read for Goto) parses on the main thread when
asked, as before. Opening a 40,000-line file no longer parses on the first frame: the text
shows at once, its colours and folds when the parse lands.

Tested: `a_late_parse_is_shown_moved_through_the_edits_since` (folds moved by two rows typed
above while the parse ran; the bracket pair from the told tree; a structural edit shown only
after the parse, `exact_folds` parsing at once; a parse of an older text landing late changes
nothing), `late_problems_and_symbols_move_with_the_text`, `a_place_moves_through_byte_edits`.
Shots of every grammar in three looks after the parse lands: identical to the pixel.

| per key, 40,000 lines (ms) | frame before | frame now | key to frame now |
|---|---|---|---|
| Markdown | 1,007 | 13-20 | 52-63 (the display map, below) |
| Rust | 497-516 | 19 | 20 |

### A rewrap keeps the rows no edit touched

The display map wrapped every row of a soft-wrapped file again on every key (Markdown always
wraps: 40-48 ms a key at 40,000 lines; any file with `editor.softWrapEnabled` the same). Now a
rebuild keeps a row's wrap when the edits since the last wrap left its text (the rows before
the first place any edit touched keep their index, those after the last move by the change in
rows: `UnchangedRows`, from the edit log) and its inlay hints take the same cells, and the
width and tab width are the same; the rest are wrapped as before. Several carets far apart
make one span between them, wrapped again whole. Markdown's rebuild a key: 40-48 ms → 0.3 ms.

Tested: `a_rewrap_after_edits_equals_a_whole_wrap` (300 random edits at one and two carets,
undo, redo, a replaced text, with a closed fold: every row's display start and segments, and
the total, equal a wrap of every row; it fails with the last edited row taken as unchanged),
`unchanged_rows_are_those_no_edit_touched`.

### No frame while nothing changes

md-perf's idle 21-24 % was a frame a second: the settings poll took the settings global mutably
every second to ask whether a file had changed, and gpui tells every observer of a global taken
mutably, which repaints (the toolchain popup's observer, the debug panel's and others notify).
The poll now only reads the global to look at the files' times (`Watcher::has_changed`, and
each workspace's own file's stamp), and takes it mutably only when one changed. The disk poll
already repainted only on a change. Idle, the window untouched, with the 40,000-line files and
a 3-line one: 10-11 frames in 10 s and 19-27 % CPU before, no frame and 0 % now (the caret's
blink, once a key started it, draws its own two frames a second, a change on the screen).

### The occurrences and the crumbs per key

Two more steps grew with the file on every key. The occurrence boxes searched the whole text
for the word under the caret char by char, through a vector of every char (2-12 ms at 40,000
lines): the text is now searched by bytes (`str::match_indices`), each match's ends checked for
word chars and its char offset counted from the last match (tested against the old scan,
`occurrences_by_bytes_equal_the_char_scan`); 0.5-4 ms. The status bar's crumbs went through
every fold and every symbol for the caret's row (13 ms a key in the TOML file of 28,572
symbols, and every frame before the symbols were kept): the chain is now made from the folds
whose rows enclose the row and the symbols on their heads, and kept for the row, the text and
the parse (`Document::symbol_chain`, tested against the chain from all of them on every row of
a file of each grammar).

### Smart Mode: what rides on each edit

The Rust file in a cargo package, rust-analyzer on (it indexes the file and the standard
library in about 90 s here; measured after that). Per key before this lane: a frame of 539-579
ms and the key handler 13-14 ms; with nothing typed, about 50 ms a frame. Once the lane's
earlier steps were in, what was left of Smart Mode's:

| step | where | before | now |
|---|---|---|---|
| `didChange` (the text diffed against the server's copy, sent whole or as a range) | per key | 0.8 ms | the same |
| code vision rows (`Document::code_vision`: every lens moved through the edits and cloned with its command's JSON arguments, asked 3 times a frame) | per frame | 8.5 ms a call | kept per buffer version and lens answer, the command shared: 1.2 ms once a key |
| semantic tokens (the answer read from JSON and mapped onto the text) | per answer, after 250 ms of quiet | 68-80 ms on the main thread | off it: 0.2 ms |
| inlay hints (the same) | per answer | 11-13 ms | off it: 0.1 ms |
| code lenses | per answer | 5-7 ms | the same |
| diagnostics | per answer | 1.1-1.6 ms | the same |
| the inlay hints laid out (`inlay::Hints::new`) | per key | 2-3 ms | the same |

A token or hint answer read off the thread is dropped when a newer one was set meanwhile (the
tokens by the buffer version they are of, the hints by their request's number). With rust-analyzer
on, per key: frame 10-12 ms, key to frame 15-21 ms; with nothing typed, no frame (each frame,
when one is drawn, 3.5 ms).

### The find bar

md-perf saw the find bar search the whole text on each key (31 ms on average, 147 at most).
After the steps above the search itself takes 1-6 ms a key in the 40,000-line Markdown file
(the regex over the text and its char offsets, measured in the probe build), so it stays on the
main thread: a search off it would have to make Enter, replace and replace-all wait for it, for
little. What was felt was the frame: with a one-letter query (`s`, 42,284 matches) every frame
placed every match's scrollbar mark (16 ms) and boxed every match, in view or not. Now the
marks' rows are kept per search result and per layout of the rows (`search_mark_rows`, the map's
rebuilds counted), and only the matches and occurrences in the rows in view are boxed: the
editor's prepaint with that query open 20 ms → 1.5 ms. Shots of the bar on the long Markdown
and Rust files with `s`, `section` and after Enter: identical to before.

Left: painting those 30,000 marks, a quad each, still takes 30-45 ms a frame through software
Vulkan while such a query is open. Merging marks into fewer quads changes the pixels where
their blended edges meet in one pixel row, so it was not done; Fleet's own cap on marks, if it
has one, was not probed.

### Opening a long file, and where the lane ends

The first frame of a 40,000-line file parsed it on the main thread even after the parse moved
off it: the crumbs asked for the folds before the editor's first prepaint started the
background parse. A view now starts its document's parse when it is made. First frame after
opening (release, probe build): Markdown 555 → 65 ms (41 of them the first wrap of every row),
Rust 235 → 27 ms, JSON 82 ms and TOML 155 ms before; the colours and folds come with the parse,
0.1-0.5 s later.

**After every step** (40,000 lines, rust-analyzer hidden, three keys at 1:1; ms):

| | frame a key before | frame a key now | key to frame now | idle CPU before / now |
|---|---|---|---|---|
| Markdown | 986-1,007 | 7.6-12 | 8-14 | 21-27 % / 0 % |
| Rust | 497-516 | 9.0-9.7 | 10.4-11.2 | 19-22 % / 0 % |
| JSON | 160-168 | 7.4-7.8 | 8.6-8.9 | 19-23 % / 0 % |
| TOML | 282-292 | 13.6-14.7 | 14.9-16.1 | 22-23 % / 0 % |
| Rust, rust-analyzer on | 548-579 | 10-12 | 15-21 | 25 % / 0 % |

Targets: a key's frame under 16 ms without Smart Mode in every grammar (TOML's key to frame
at 16.1 ms once: its 28,572 symbols' crumbs are worked out per key, 2-3 ms); Smart Mode's answers
no longer hold a frame (each under 2 ms on the main thread); no frame and no CPU while nothing
changes. **Shots**: a screen of each grammar (a 1,000-line file) in the Fleet skin, the tui
skin and the light theme, then the caret four rows down, a typed quote (auto-paired, with its
syntax error) and its undo, 48 shots taken with the build before the lane (`0049460`) and with
the last: identical to the pixel; the find bar's six shots too.

**Left**, besides the find marks' painting above: Markdown's parse costs 270 ms of a
background thread per edit (its block scanner), so a structure typed (a fence opened, a heading
made) recolours and refolds that much later; tree-sitter's changed ranges would let the
background recompute fewer folds but nothing on the main thread waits for them. The first wrap
of a long soft-wrapped file is whole (41 ms); several carets far apart rewrap everything between
them. A long file's Fleet was not timed: the lane's measuring is WEEP's own.

## M11: the language seam, and the web languages' first two rungs (Linux, `xprobe.py` displays 131 to 133, scale 2, 2026-12-03)

M11 puts nothing new on the screen but what a second language needs to be seen at all: its
name in the status bar, its colours, its problems, and a notification where a server is
missing. Fleet 1.48 was looked at for the first two (its sandbox, offline, Smart Mode off, a
fixture of one `.js`, `.ts`, `.jsx` and `.tsx` file with a `tsconfig.json` and a
`package.json`); the rest is WEEP's own and listed as estimates. Shots in the session's
scratch (`fl-1.png` to `fl-4.png` Fleet, `web-*.png` and `rs-*.png` WEEP).

**Seen in Fleet.**

- The status bar's language names: "JavaScript" (`.js`), "TypeScript" (`.ts`), "JavaScript
  React" (`.jsx`), "TypeScript React" (`.tsx`). WEEP's rows carry these four
  (`crates/weep-lang/src/table.rs`).
- Right of the name, a toolchain item, "Node.js 24.22.3" (the `node` on `PATH`), in every
  one of the four and in no JSON file: Fleet's `toolchains` form for Node, which M10 found
  listed for Node.js and TypeScript only. WEEP shows none yet: Node as a `weep-toolchain`
  kind is the web pack's step 4.
- File icons in the tree and on the tabs: a yellow "JS" tile, a blue "TS" tile, the React
  atom for both `.jsx` and `.tsx`. WEEP draws its own outline monograms "JS" and "TS" and
  an atom of three orbits for both (`weep/file-javascript`, `file-typescript`,
  `file-react`; gpui paints an SVG as a one-colour mask, so neither Fleet's tiles nor the
  expui set's filled `javaScript.svg` and `typeScript.svg` would read), chosen by the
  file's row in `weep-lang`; the tui skin's glyphs are `▲` yellow, `▲` blue and `⊛` blue.
- Colours without Smart Mode (`shape.ts`, `view.tsx`; by eye, not by pixel): keywords and
  the builtin types `string` and `number` in the keyword colour, the names of interfaces
  and classes in the type colour, a property and a field in the field colour, a function's
  and a method's name (declared or called) in the function colour, `this` in its own,
  strings and numbers as elsewhere, a JSX tag's name in the tag colour and its attributes
  in the field colour. WEEP's come from the tree-sitter grammars' own queries on the same
  Fleet keys and were not compared pixel by pixel: that comparison is the web pack's.

**Estimates** (WEEP's own; Fleet has no form for any of them).

| What | Value | Why |
|---|---|---|
| A missing server's notification | Title "Smart Mode", then "`<name>` was not found: no `<program>` [or `<program>`] in the project's node_modules/.bin, in WEEP's servers folder or on PATH" (for Rust: "in the chosen toolchain, on PATH or through rustup") and "Install it with: `<line>`" | Fleet's Smart Mode for these languages is its own backend, which it downloads itself; a server that is looked for and not found has no Fleet form. The card is Fleet's notification with a link (M10, "Deleted branch" with "Restore") |
| The link's words | "Install into WEEP's folder" | Rule 4 of admission: only on the user's click |
| The install's notifications | "Installing `<name>`...", "Installed `<name>`", "`<name>` was not installed" with the command's last four lines | |
| The delay before a server that only answers is asked for diagnostics | 250 ms after the last change | The semantic tokens' delay (M7) |
| The order of several servers' code actions | Quick fixes of all servers first, then the rest, each in the servers' order | The linter's fix for the problem at the caret came below the type server's refactorings otherwise. One server's order is left as it is |
| The wait for several servers' code actions | 1500 ms after asking; then what arrived is shown if any of it offers something, else the first answer that does (or all, once all are in); a later answer is dropped; given up at 20 s (step 7's review, "Step 7's review: requests and settings") | A server that never answers (busy, or gone) held the others' back. One server alone is waited for as before. Not measured against a slow server |
| The settings prefixes `weep.vtsls`, `weep.typescript`, `weep.javascript`, `weep.eslint` | `docs/weep-ids.md` | Fleet's `nodejs.eslint` and `nodejs.typescript` are package paths, not the servers' settings |
| ESLint's default settings | The VS Code extension's defaults, with `workingDirectory` `{"mode": "auto"}` | The server reads each of them without a fallback |
| `complete-statement` in JavaScript, TypeScript and TSX (2026-12-05) | Rust's form ("Ported leftovers: smart-port" and "`complete-statement` over several lines") with the web languages' words: `;` after a statement (also an interface's member and a class field), `,` after an item of arguments, parameters, an array, an object, a pattern, imports, exports or an enum's body; a body for `if`, `else`, `for` (`for await`), `while` (not a do-while's `} while (x)`), `do`, `switch`, `try`, `catch`, `finally`, `function`, `class`, `interface`, `enum`, `namespace` and a method in a class body, but not after `if (a) b()` nor for what is `declare`d or `abstract`; `'` and `` ` `` strings and `/* */` comments closed and skipped as Rust's are; a line of JSX (an element from another line, or one the tree could not close) opens the line below | Not seen in Fleet: its action did nothing visible in any language tried ("Ported leftovers: smart-port"), and the web languages were not tried. The `;` is always added (IntelliJ's default style); a project without semicolons gets them |
| The web languages' file icons and tui glyphs | Above, "Seen in Fleet" | WEEP's own drawings in Fleet's shapes; the glyphs' colours follow the tiles' |
| Which tools wait for a language (2026-12-05, the tools' seams) | Tests and Coverage for a language present with a test runner, Cargo for one with a build tool; present means a file of the language or a manifest of its build tool in the file index or in the root folder. Left out of the `+` chooser and Goto's Tools until then; their actions still answer | Rule 4 of admission; Fleet has none of the three tools |
| The Coverage tool with no build tool at the root and no language present that has one | "Nothing in this workspace runs tests under coverage." in the tool's failed state | WEEP's own words; before, cargo's own error from a folder without a manifest |

**Seen in WEEP** (release build, both servers from nixpkgs on `PATH`, ESLint 10.3 through
`weep.eslint.nodePath` in the fixture's `.fleet/settings.json`).

- Rust, after the servers became rows: the lightning, inlay hints, code vision ("0
  implementations"), the run icon at `main`, a type error with its message at the line's end
  and the related span's label, the linter's "cargo check" item, the quick fixes popup with
  its preview, completion on Ctrl+Space, while typing a word and after a `.`. As before.
- A checked JavaScript file (`// @ts-check`) with both servers: the type server's "Type
  'string' is not assignable to type 'number'." on line 3 and ESLint's "Unexpected var" and
  "'fixed' is never reassigned" on lines 4 and 5, three problems in the badge, each
  underlined, the status bar's "JavaScript".
- Alt+Enter on the `var` line: one popup headed by the problem, ESLint's five rows ("Fix
  this no-var problem", the two "Disable no-var" rows, "Show documentation for no-var",
  "Fix all auto-fixable problems") and then the type server's "Inline variable" and "Move to
  a new file". Enter on the first: `var` became `let`, through ESLint's own command and the
  `workspace/applyEdit` it sends.

- No server on `PATH`: two notifications, "TypeScript was not found ..." and "ESLint was
  not found ...", each with its install line and the link; the lightning red ("Smart Mode
  is partially on"). A click on ESLint's link ran `npm install --prefix
  <config>/servers/eslint --no-audit --no-fund vscode-langservers-extracted` (a scratch
  config folder), which left `servers/eslint/node_modules/.bin/vscode-eslint-language-server`.
- A TypeScript refactoring from the same popup ("Inline variable", the type server's row
  below ESLint's): the declaration's line gone and its use replaced by the value.
- `view.tsx`: the status bar's "TypeScript React", the grammar's colours with the server's
  semantic tokens over them, the type server's errors for a project without React's types.

**Found on the way.**

- **A TypeScript server downloads by itself.** Left alone, tsserver starts a typings
  installer that runs `npm install @types/<package>` for what a file imports (a file
  importing `react` was enough). The lane's first test runs and app runs did this into the
  real `~/.npm` cache and `~/.cache/typescript`. It is rule 4's case: the row now sets
  `typescript.disableAutomaticTypeAcquisition` (vtsls) and the
  `disableAutomaticTypingAcquisition` option (typescript-language-server), the user's
  `weep.typescript.disableAutomaticTypeAcquisition: false` turns it back on, and a test
  against the real server checks that no typings installer runs below it.
- vtsls asks for all its settings in one `workspace/configuration` item with an empty
  section and expects an object of sections (`typescript`, `javascript`, `vtsls`). WEEP
  answered its own section's tree, so nothing set under `weep.typescript.*` reached it,
  the line above included. A server with further sections now gets them all by name.

- ESLint's server (3.x, as `vscode-langservers-extracted` ships it) publishes no diagnostics:
  it advertises a diagnostic provider and waits to be asked. `weep_lsp::pull` asks; the
  client capability is not declared, so rust-analyzer and the type server go on publishing.
- The grammars' locals queries make tree-sitter-highlight colour a local's uses by its
  definition, which the document's own highlighting (from the tree it keeps) does not read:
  the two paths disagreed on the first JavaScript text. They are left out, and the equality
  test covers the three new grammars.
- vtsls puts `{"kind": "create", "options": {"ignoreIfExists": true}}` for the file it is
  about to edit in front of every refactoring's text edits. WEEP refused such an edit ("It
  creates, renames or deletes files"); a create that keeps an existing file is now no file
  operation (`weep_lsp::has_file_operations`).
- With two servers the quick fixes popup never opened: the first answer took the reply the
  last was to call. The gather now holds the reply and hands it over with the last answer
  only (tested).

### M11's end: the quiet test as scenes, and the 2026-12-05 pieces on screen (Linux, `xprobe.py` displays 165, 171 to 176 and 191 to 196, scale 2, 2026-12-05)

The working tree with the three lanes of 2026-12-05 (the servers' fixes, the web icons and
`complete-statement`, the tools' seams) built in release, and beside it the commit before
them (`94ec526`) built from `git archive` into a target folder of its own, so a difference
names the build that made it. Shots in the session's scratch (`m11q/q1/weep-new`,
`m11q/q1/weep-head`, `m11q/shots`), not in the repo.

**The quiet test** (`tools/fleet-probe/quiet.py`, new): every scene file with WEEP steps (44)
played on both builds, each on a fixture made anew as M10's pass made it (`make-conflicts.py
hunks` and `--hide cargo,rust-analyzer,rustup` for `hunks` and `confirm-check`, the error line
appended for `problems-forms`), WEEP under `strace -f -e trace=execve`, so every program it
starts is recorded however short-lived; then `compare.py` of each shot against Fleet's shots
of M10's pass (Fleet 1.48.261 has not changed; the newest of `r1` to `r10` per shot).

| What | Result |
|---|---|
| Shots | 311 a build; 41 pass, 132 differ, 138 have no Fleet shot or no scans |
| Today's tree against `94ec526` | the same verdict on all 311; 283 equal to the pixel, 28 not: the fixture's path in the terminal's prompt and in the empty pane's recent rows (each build's fixture had its own folder), the caret's blink phase, the order Smart Mode's inlay hints arrived in (`splits`), the process list (`debug` `attach`) |
| Against M10's table | the same verdict on every shot both runs have, but `light`'s four (pass in M10, differ in both builds now): the editor column's scan at x 1000 crosses line 27's text, which Smart Mode's inlay hints (`k:`, `v:`) now lengthen past it. Older than 2026-12-05; a scan to move, not a form |
| Programs started (both builds, all scenes) | `git`, `cargo` (and nixpkgs' `.cargo-wrapped`), `rustc`, `rust-analyzer`, `rust-analyzer-proc-macro-srv`, `rustup which cargo` (once a run, toolchain discovery), and the terminal scenes' `bash`, `sh`, `ps`, `clear`, `dircolors`, `seq`, `less`. No `node`, no TypeScript server, no ESLint, though `node` is on `PATH`; the same set from both builds |

**Seen in WEEP** (today's tree; vtsls 0.3.0, ESLint 10.3 and `vscode-langservers-extracted`
1.116 from nixpkgs on `PATH`, lldb-dap 21.1.8; scratch `XDG_CACHE_HOME` and `npm_config_cache`):

| What | Seen |
|---|---|
| A checked `.js` with both servers and an ESLint config | the type server's "Type 'string' is not assignable to type 'number'." with its related span's label "The expected type comes from property 'size' which is declared here on t…" on the line of the `@type` comment, and ESLint's "Unexpected var..." and "'fixed' is never reassigned...": three problems, each underlined |
| The quick fixes popup with both | ESLint's five rows, then the type server's "Inline variable" and "Move to a new file", under the problem's header (as 2026-12-03) |
| A linter that never answers code actions (a stand-in script as the project's `node_modules/.bin/vscode-eslint-language-server`: it publishes one warning and ignores `textDocument/codeAction`) | no popup in shots 0.6, 1.0 and 1.5 s after the request; the popup with the type server's two rows (and the preview) at 2.0 s |
| Processes on the web fixture | WEEP's children: `vtsls` (with its two tsserver processes) and ESLint's server; no typings installer |
| The `+` chooser on the web fixture, both skins | no Tests, Coverage or Cargo (Breakpoints ... Terminal); the click now opens it (on 2026-12-03 the driver's did not) |
| The `+` chooser on the Rust fixture | Cargo and Coverage listed (Tests open in that panel already) |
| A workspace whose only Rust package is in `tools/app` (no root `Cargo.toml`) | Tests, Cargo and Coverage in the chooser at the first look, 3.9 s after the process started (the window up and focused); so missing for less than that. The Cargo tool there shows its empty state ("Open a folder with a Cargo.toml...": the build tool is read at the root only) |
| File icons | tree, tabs and Goto's Files list: "JS" for `.js` and `.mjs`, "TS" for `.ts`, the atom for `.jsx` and `.tsx`; the same in the light theme; the tui skin's `▲` yellow, `▲` blue and `⊛` blue in the tree and on the tabs |
| Rust with rust-analyzer | code vision, inlay hints, the run icons, the "cargo check" item; a mismatched-types error with "expected due to this" at the line's end; Alt+Enter: "Rewrite as raw string" and the extract fixes with the preview; the `mod tests` run icon's Run: the Tests tool, 2 passed, 1 ignored, the tree; the Cargo tool with the package's four targets; `serde = "1.0.100"` hinted `: 1.0.229`; the `debug fixture` row debugged from the Run & Debug popup (Alt+Enter): the build with its JSON messages, lldb-dap, stopped on the breakpoint at line 6 with threads, frames and variables |

**Found on the way.**

- The problem hover card stays up beside an open quick fixes popup when the pointer was on
  the problem (both the web and the Rust pass); not looked into against the older build.
- With a narrow popup (two rows) the quick fix preview is as narrow, cutting each line after a
  dozen characters.
- The run icon's menu takes no Enter (nothing is highlighted); a click runs.
- Adding a dependency to the fixture's `Cargo.toml` let rust-analyzer's `cargo metadata`
  refresh the crates.io index's `config.json` and `.global-cache` in the real `~/.cargo`
  (xprobe gives WEEP the network); no crate was downloaded.

## Tab dragging and splits (Linux, `xprobe.py` displays 141 to 144, scale 2, 2026-12-05)

Fleet 1.48 offline in its sandbox and WEEP's release build of 2026-12-05 (`--skin tui` too), the
probe fixture with main.rs, config.json, Cargo.toml, notes.txt and settings.toml open (tab row
main.rs 388-475, config.json 480-590, Cargo.toml 600-710, notes.txt 720-815, settings.toml
822-948 at the window's 1280 × 800). Every drag was a press, a pause, motion in steps and shots
before the release; values in logical px (shots at 2 device px each). The scene is
`tools/fleet-probe/scenes/tab-drag.json` (both editors); the sweeps were driven by hand
(`open`, then one step at a time, a shot or a pixel sample after each 4-12 px of motion).
"Measured" is read off the shots; "seen" is behaviour in the shots without a number; "inferred"
is a reading of what was seen.

### Fleet: editor tabs

| What | Fleet | Source |
| --- | --- | --- |
| Drag threshold | 5 px of motion from the press does nothing, 6 px starts the drag (horizontal, two runs) | measured |
| Drag start | the dragged tab becomes the active tab of its split at once (the editor shows its file) and leaves the row: the others close up and a gap of its width opens where it would drop | seen |
| Ghost | the tab inside a 2 px `tab.focusOutline.dragAndDrop` ring (`#2A7DEB`), the ring outside the tab, the tab where the pointer holds it (pressed at 430 in a tab from 381.5, at 440 the ring starts at 390; at 420 a tab from 822.5 pressed at 880 has it at 360.5); its row is the tab's own until the pointer leaves it (the row's line kept while the pointer is anywhere in the row, free the moment it leaves, no slack: "The ghost's row and its blur" below). The tab is drawn as its row shows it: selected (white, semibold) while in its own row, plain once out of it. Under it a blur of what it covers (config.json's orange icon is a smudge under main.rs's ghost), so nothing under it can be read; over a filled zone it has the fill's colour. The same ghost over the row, over an editor body and over a panel | measured (ring 4 device px `#2A7DEB`; places from three shots); the blur seen. The first reading ("about 8 px left of the grab point", "a soft dark shadow") took the tab to start at its icon, 388, and the blur for a shadow |
| Reorder | the gap moves past a neighbour when the pointer crosses that neighbour's centre, the neighbour taken where it lies at that moment (a tab after the gap lies the gap's width further right): config.json dragged from the row's start passed Cargo.toml, then at 503-613, between 556 and 560; back, it passes it again only at that tab's new centre, 115 px further left. At the start the gap opens after the tabs whose centre the pointer has passed in the row as it lay, the dragged tab's own included: main.rs (centre 431) pressed at 430 and dragged to 436 put config.json before the gap at once, where config.json (centre 443) pressed at 430 kept the gap in its own place | measured (the 4 px sweep `fs430`-`fs600`, the scene's `threshold-6`, `reorder-520`, `reorder-560`); the first reading ("the neighbour's centre, closed up") did not fit `threshold-6` |
| Drop in the row | the tab lands in the gap and stays active | seen |
| Over an editor body | the split's tab row closes the gap (the tab is out of the row) and the split shows the tab it showed before the dragged one (main.rs, selected and focused, while settings.toml is dragged); the split gets a frame in `dragAndDrop.border.default` (`#0870E440`, shot `#092340`), 2 px thick and 2 px outside the island (device px 744-747 beside an island from 752, 64-67 above one from 72, scale 2), so in the middle of the 8 px gap, round the corners too; it brightens towards the pointer to `dragAndDrop.border.highlight` (`#0870E4`, shot up to `#0868D3`): all of it within about a tenth of the reach, then less in a straight line down to none at the reach, which is 0.6 of the target's shorter side (442 on the 896 × 736 split: 0.99 at 51 px, 0.54 at 225, 0.25 at 343, none at 478; 216 on the 360 wide left panel: 0.73 at 75, 0.47 at 125, 0.11 at 195, none at 215); the zone under the pointer filled with `dragAndDrop.background` (`#0870E426`, shot `#152639` on the island's `#18191B`), from the island's edge, no inset, square corners | measured (colours from the shots and `out/themes/dark.json`; the frame's place and the highlight read off `zone-left`, `zone-top` and `tool-bottom-half`, the blue channel every 30 px along the frame; the first reading had the frame 1 px, 1 px out) |
| Zones | left and right: the outer 20 % of the split's width (left 376-556 of 376-1272, right 1096-1272; on a 528 wide split 376-482 and 800-904); top and bottom: the outer 25 % of its height (on a 428 tall split 36-148 and 358-464); the rest is the centre. The filled area is the half of the split on that side (left zone: 376-824 of 376-1272) or, for the centre, the whole split | measured (sweeps; 20 % and 25 % fit both sizes) |
| Next to a closed panel | the outer 10 % of the editor area on the side of a closed panel opens that panel as a drop target while the drag lasts: right from x = 1184 (88 of 896), bottom from y = 700 (72 of 736). The opened panel shows its empty state and is filled as a target; it closes again when the pointer leaves it, and stays open when the drag ends over it (dropped or cancelled) | measured (two sweeps) |
| Drop on a side zone | the tab moves (not a copy) into a new split on that side, halves of the old one: left zone on 376-1272 gave 376-820 and 828-1272 (8 px gap); top zone gave a split above with halves of the height; the new split is active and focused | measured |
| Nesting | splits nest in both directions: left then top then left again gave three levels (a column split in two rows, the upper row split in two columns); `split-right` in a nested split splits that one again. No limit was met | seen (three levels) |
| Drop on the centre | the tab joins that split's tabs (dropped over another split's row it lands at the gap) | seen |
| Emptied split | the layout holds while a tab is dragged: a split whose last tab is out of its row stays where it is until the release, blank, with a small cross where its row began, and is filled whole wherever the pointer is in it (no side zones); it closes at the drop, the neighbour taking its space (`closeEmptySplit`, default true, was not changed). The first reading here had it close at once, during the drag: wrong | seen (the user's shot of Fleet, 2026-12-08: three splits, make_icons.py dragged out of the middle one; the cross's place read off it roughly, about 18 px in and down from the island's corner) |
| The same file twice | a split-right copy dragged into the original's split gives two tabs of the file in one row | seen |
| Escape | cancels at once, the button still down: the tab is back in its place in its split, which keeps it as the active tab; the ghost, the fill and the frame are gone, and further motion and the release do nothing; a panel opened by the drag stays open (the pointer was over it) | seen (run `esc`, Escape sent with `keyheld`: over a body, over the band-opened right panel). The three earlier sightings were `key escape`, which xdotool turns into release, Escape, press (`docs/probe-plan.md`): Fleet showed the same end, how is not known |
| Released outside the window | the tab opens in a window of its own ("A tab dragged out of the window" below). The first reading here, "nothing changes; the tab is back in its place", was wrong: it was read off a shot cropped to the first window, which shows the tab's row as it was a moment before the new window is there | seen (2026-12-08) |
| Auto-scroll | a full row did not scroll while the ghost sat at its left end for 1.8 s; the right end could not be tried apart from the panel band | seen (left end only) |
| Cursor | not observable (Xvfb shots carry no cursor) | — |
| Glitch | once, a drop on the top zone after the pointer had crossed the 8 px gap next to an open right panel lost the tab from view and left the drop frame on the split until a restart | seen once, not reproduced |

### Fleet: tool tabs and panels

| What | Fleet | Source |
| --- | --- | --- |
| Tool tabs drag | yes, as editor tabs: the same threshold, a small ghost (the tool's name in the ring), the tab leaves its row | seen |
| Zones over a panel | left and right panel: centre (the whole island), top 25 % and bottom 25 % (the half on that side is filled: 36-404 or 404-772 of 36-772; zone edges at y 214 and 592, steps of 12); no left or right zone (an x sweep over the left panel filled the whole island everywhere) | measured |
| Bottom panel | split into a left and a right half (an editor tab dropped on the bottom panel's right part made halves 376-820 and 828-1272 under the editor, island 472-772) | measured |
| Once only | a panel already in halves offers only the half under the pointer, whole (no zones inside a half): a second split of the same panel is refused | seen (left and bottom panels) |
| A half | an island of its own with its own tab row and `+`; halves of the panel, 8 px gap; an empty half shows the panel's empty state ("Bottom Panel" / "Right Panel", Open Tool) with a `×` at its top-left that closes the half | measured / seen |
| An empty panel | can be split: a tab dropped on the top zone of the closed right panel opened it with the tab in the top half and the bottom half empty | seen |
| Splitter between halves | the 8 px gap drags; each half keeps at least 73 px (the upper half stopped at 36-109, the lower at 699-772); no collapse | measured |
| Removing a half | dragging out a half's last tool closes the half and the panel is whole again; so does the empty half's `×` (seen, not clicked). Whether the half closes during the drag or at the drop was not looked at; an emptied editor split holds until the drop ("Emptied split" above) | seen |
| Tool tab into the editor | yes: over an editor split the same zones and fill as an editor tab; dropped in a split's row the tool becomes an editor tab there (History in the editor beside main.rs) | seen |
| Editor tab into a panel | yes: an editor tab dropped on a panel becomes a tab of that panel (notes.txt in the bottom panel, settings.toml previewed in a panel half's row) | seen |
| Escape with a tool tab | cancels as for an editor tab: Git, dragged over the left panel's bottom zone, was back in its row and its panel's active tab | seen (run `esc`, `keyheld`). The two earlier sightings of a committed drop were the driver's: `key escape` released the button first |
| Actions | `split-right`, `unsplit`, `focus-{left,right,top,bottom,first,last,next,previous}-split`, `move-tab-to-{left,right,top,bottom,first,last,next,previous}-split`, `hide-active-panel`, `hide-all-panels`, `toggle-{left,right,bottom}-panel` (`out/actions.txt`); `split-down` and `unsplit-all` only in `documentation.yaml`; no panel-split action and no panel split in a menu | inventory |
| Kept | Fleet's profile db (`localStorage/<id>/frontend/db.1.48.0.json`) records a `fleet.frontend.layout.ToolAnchor` per tool kind with a position: `MainPanel` (git-changes), `BottomPanel` (text-search), `RightPanelTop` (git-history), so the panel halves have names. A restart after the driver's SIGTERM came back with Fleet's default layout and no tabs; a clean quit was not reached (Ctrl+Q did nothing) | read off the profile; restart seen |

The model the user gave holds: the left and right panels split once into a top and a bottom
half, the bottom panel once into a left and a right half, the editor area in both directions
without limit. To it Fleet adds that tools and editor tabs cross between the two (a tool can
be an editor tab, a file a panel tab), that an empty panel can be split, and that the outer
10 % of the editor area opens a closed panel as a target.

### The ghost's row and its blur (Linux, `xprobe.py` display 237, scale 2, 2026-12-06)

Fleet 1.48 with the same five tabs; config.json (480-590) pressed at (535, 56), taken to 560 along
the row, then down and up in steps with a shot after each (scene in the session's scratch,
the tab-drag scene's opening with these steps). WEEP played the same steps on display 238.

| What | Fleet | WEEP | Source |
| --- | --- | --- | --- |
| The ghost's row | with the pointer in the row (y 36-76 on the split's 36-76 row) the ghost stays on the row's line, moving only along it (its ring 40-71.5 with the pointer at 56, 62, 66, 70, 72, 74 and 36, 40, 44, 48); the moment the pointer leaves the row it is free, the tab held where the pointer holds it (ring 60-91.5 at 76, 64-95.5 at 80; 20-47.5 at 32): no slack, no animation either way | the same (`tiling::ghost_row`, `GHOST_ROW_SLACK` 0; any split's row and any panel half's; the ring 40-71.5 at 56 and 74, free at 76 and 32 as Fleet's; a tool tab in the left panel's row the same, seen) | measured (`lock-*` shots, the ring's rows read off the image) |
| The blur under it | a covered label is a soft bar, an icon a soft spot: across the ghost over Cargo.toml's label (x 512) the background `#191919` rises to `#464646` at y 57 and back by y 69, half height at about 49.5 and 63.5; along it `#3B`-`#53` grey; nothing can be read. Over a split's body the code's text is blurred the same way, over the toolbar its title | on a tab row the covered tabs, each label taken as a bar of its text colour at 0.33 (3 px inside its line box), each icon as a spot 3 px inside its 16 px box, the selected one's fill as its box, all blurred by gpui's shadow, a Gaussian of sigma 5 (`drag_ghost::smudge`, `GHOST_FROST_SIGMA`, `GHOST_FROST_INSET`, `GHOST_FROST_INK`: estimates fitted to that profile; WEEP's at x 512: `#21` at 42, `#41` at 50, `#36` at 62, `#1D` at 69; along it `#2A`-`#52`). Off a row (over a body, a panel, the toolbar) nothing shows through: opaque in the island's colour, tinted over a filled zone | measured (Fleet's profile); WEEP's an estimate fitted to it |

### WEEP against it (the same drags)

After the tab-drag pass (2026-12-05; `tiling.rs`, `workspace/drag.rs`), played with the same
scene on displays 161 to 165 in the Fleet skin (dark and light) and the tui skin. The table
before the pass is in this file's history: no threshold, no gap, no zones, no drag of tool
tabs, a drop on the right-hand neighbour doing nothing, the slot left invisible by a release
outside the window, no focus after a drop in another split.

| What | WEEP | Fleet |
| --- | --- | --- |
| Threshold | 6 px from the press (gpui's own 2 px starts its drag; nothing shows before 6); a release before that is a click | 6 px |
| Drag start | the tab becomes its split's active one and leaves the row; the gap opens as Fleet's does | the same |
| Ghost | the tab in the 2 px ring where the pointer holds it, selected in its own row and plain out of it; on a tab row it keeps to the row's line while the pointer is in the row; there the row's tabs it covers show through blurred (a soft bar per label, a soft spot per icon); elsewhere opaque in the island's colour (tinted over a filled zone) | the same row lock; a blur of whatever lies under it |
| Reorder | Fleet's rule (`tiling::Strip::enter` and `cross`); row for row as Fleet's in `threshold-6`, `reorder-520`, `reorder-560`, `reorder-dropped`, but for WEEP's tabs lying up to 5 px further right along the row (an older difference of the tab row's) | — |
| Editor body | the five zones, the fill, the 2 px frame 2 px out with Fleet's highlight (at the frame's left edge `#084D9A` where Fleet has `#084890`, `#086EE1` at the brightest where Fleet has `#0867D1`: Fleet's stops a little short of the highlight colour); the split shows the tab it showed before | the same |
| Split by drag | any side, nested without limit; the new split has the tab, is active and has the keyboard focus (a typed Q lands in it); an emptied split stays until the drop, blank with the cross (drawn 20 in and down, the empty half's: estimate) and offered whole, then closes (`closeEmptySplit`); the gaps between splits drag and stop where any split on either side, nested ones included, would fall under 73 px along the drag (estimate; each side's least is what its own splits need at their ratios, gaps included) | the same; the minimum not measured |
| Panels | a half per panel, once; each half an island with its tab row and `+`; the gap drags, 73 px each; an empty half has the empty state and a `×` (its place an estimate); a half closes when its last tool is dropped elsewhere and holds during the drag, offered whole, as the splits do (Fleet's half during the drag not measured: estimate); a closed or empty panel splits by a drop; tool tabs drag within a row, to another panel or half | the same |
| Crossing | a tool dropped on a split is an editor tab showing the tool's own view (one view: a moved tool is asked for where it is); an editor tab dropped on a panel is a panel tab with its icon, its unsaved dot and close cross, closed through the same unsaved-changes question; `open-settings`, the Changed Files tab's openers and `terminal/jump-to-tool` show the tab where it was dropped rather than open a second one | the same, as far as seen |
| Band | the outer 10 % beside a closed panel opens it; it closes when the pointer leaves, stays after a drop or an Escape over it. Over a tab row (any split's, any panel half's) there is no band: the row's reorder wins, so an overflowing row's right end, a row's start beside a closed left panel and a low split's row in the bottom band stay rows (WEEP's choice, `tiling::band`; seen on screen 2026-12-05) | the same, but for the tab row: Fleet's case not measured |
| Escape | cancels both kinds of drag at once | the same |
| Released outside the window | a file's tab opens in a window of its own; any other tab is back in its row, active ("A tab dragged out of the window" below) | a new window for tools too |
| tui skin | the same model on cells (`docs/tui-skin.md`, Drag and drop) | — |
| Kept | panels' open state and size only (`layout.json`); no tabs, splits, halves or tool places | tool anchors at least |

What is left against Fleet, seen or known:

1. The ghost's blur is drawn, not a backdrop blur (gpui has none: no filter or layer effect,
   nothing drawn can be read back): on a tab row the covered tabs' labels and icons are
   painted again under it as blurred boxes (gpui's shadow), close to Fleet's but without
   the glyphs' shapes or the icons' colours; off a row (over a body, a panel, the toolbar)
   it is opaque where Fleet's shows the code or the title blurred.
2. An editor tab docked in a panel has no find bar and no Markdown layout button of its own
   split; `find` there opens the active split's bar.
3. A tool as an editor tab keeps the editor tab's form (the 16 px icon box, empty, and the
   close cross); Fleet's History tab in the editor row looked like a panel's tab (name alone).
   Not measured.
4. `move-tab-to-{left,right,top,bottom}-split` with no split on that side opens one there
   (as `move-tab-to-next-split` past the last did): Fleet's not probed. Which neighbour
   `focus-*-split` takes among several is the first by position: not probed either.
5. A corner of a split is the left or right zone (not measured); the bottom panel's left and
   right zones are 25 % (seen, not measured).
6. Nothing of the layout but the panels' open state and size outlives a restart.
7. Auto-scroll of a full tab row under the ghost: none (Fleet's left end did not scroll;
   its right end is unknown).
8. A pressed tab does not take Fleet's pressed fill before the drag starts, and the split's
   focused tab greys for that moment (the press moves the focus to the island; older).
9. A Debug or Tests tool among the editor's tabs, when shown again (read in the code), is made
   its split's active tab without the focus, as in a panel. (A run's tab there takes the focus
   with its split on a rerun, and a snapshot's diff tab dropped on a panel takes the new diff
   where it is and closes when a restore leaves no difference: both seen on a screen.)
10. The band gives way to a tab row (WEEP's choice; Fleet's behaviour there not measured). A
    tab dragged to an overflowing row's right end lands after the last tab shown, not at the
    row's true end, until the row auto-scrolls (7).
11. A window or panel resize that shrinks the editor area scales the splits by their ratios,
    so a split can fall under the 73 px minimum (a bottom panel opened by the band left two
    nested 73 px splits about 36 px tall); only a dragged gap keeps the minimum.

Values for WEEP from this pass (`theme.rs`, `metrics`; measured unless marked): `DRAG_THRESHOLD`
6; `DROP_ZONE_X` 20 % and `DROP_ZONE_Y` 25 % of a split; `PANEL_DROP_ZONE` 25 % (top and
bottom measured, the bottom panel's left and right an estimate); `PANEL_BAND` 10 % of the
editor area (none over a tab row: WEEP's choice, an estimate); `DROP_FRAME` 2 and `DROP_FRAME_GAP` 2; `DROP_FRAME_REACH` 0.6 of the target's
shorter side and `DROP_FRAME_CORE` a tenth of that (a fit to three shots); `PANEL_HALF_MIN`
73; `SPLIT_MIN` 73 (estimate: Fleet's editor splits were not dragged to their least), kept by a dragged
gap for every split on either side, nested ones included; new
splits and halves at half size with the 8 px gap. Estimates besides: the empty half's `×`
at the tab row's padding, the tui skin's least of 4 cells for a split (nested ones
included) or a half.

## A tab dragged out of the window (Linux, `xprobe.py` display 171, scale 2, 2026-12-08)

Fleet 1.48 offline in its sandbox, the window 1280 x 800 at (100, 100) on a screen of
1400 x 920, main.rs and config.json open. Each drag: a press on the tab, motion in steps to the
window's left edge and past it ((-10, 295), (-25, 300), (-45, 300) in the window's
coordinates), a shot of the whole screen with the button held, the release, a second shot,
and the windows listed with `xprobe.py windows`. Three drags: config.json out of two tabs,
then that tab out of the window it got (its only one), then the Search tool's tab.

| What | Fleet | How sure |
|---|---|---|
| When | the new window is there while the button is still held, once the pointer is outside the first window (listed by `windows` at the first step outside, (-5, 290)); the drag goes on in it: it had its left panel filled as a drop target under the held pointer, and the release dropped the tab there (config.json and Search ended as tabs of the new window's left panel in the second and third drags, in its split in the first) | seen; the release's part may be the driver's doing (xdotool moves the pointer, no window manager moves the window under it) |
| Where | its top-left corner at the pointer: (55, 400) after the release at (-45, 300), that is (55, 400) on the screen; in the two later drags (95, 390) and (90, 395), the first step outside the window. With the button held `windows` had it at (0, 0) | measured; whether it follows the held pointer on a desktop is not known |
| Size | the first window's (1280 x 800) | measured |
| What it holds | the same workspace (the toolbar names it and its branch), the dragged tab alone in its split, selected; the left panel open as in the first window, with its empty state: the tools did not come | seen |
| The first window | the tab is gone from it (moved); the tab beside it is the active one | seen |
| A window's last tab | the window it left closed: two windows listed before the second drag, two after, the new one in the old one's place in the list | seen |
| A tool's tab | the same: Search opened in a new window, as an editor tab of its split while held, and left the first window's left panel (Files, Git, History stayed) | seen |
| An unsaved file, another Fleet window under the pointer, a release back inside the first window | not looked at | — |

### WEEP against it

Built the same day (`tiling.rs`: `released_outside`, `torn_window`, `torn_closes`, tested;
`workspace/drag.rs`: `drag_released_out`), played with the same steps on displays 172 to 174
(the Fleet skin and `--skin tui`), config.json with typed, unsaved text.

| What | WEEP | Against Fleet |
|---|---|---|
| When | at the release outside the window (gpui ends the drag there with nothing hit); until then the drag is as it was: the ghost cut at the window's edge, the row without the tab, Escape or a way back inside undoing it | later than Fleet, which makes the window while the button is held. gpui cannot move a window, so one made under a held pointer could not follow it |
| Where | asked for with its corner at the release point, on the first window's display | as Fleet's where the system places a window where it is asked: Windows and macOS by gpui's code, neither run. On X11 gpui sets no position hint, so the window manager chooses (openbox put it at the screen's corner, (0, 0), where Fleet's ended at the pointer); on Wayland the compositor chooses, and a window's place is not known at all. Open |
| Size | the first window's; of a maximized or full-screen one, the size it had before | the same (Fleet's maximized case not seen) |
| What it holds | the same workspace, the file alone in its split, the caret where it was; the panels as the workspace's layout has them, with their tools (a WEEP window is a workspace window) | Fleet's panel came open and empty |
| Unsaved text | goes with the tab: the new window's document has it, unsaved, and the first window no longer holds the document (seen: the dot on the new tab, the file on disk unchanged, no "changed on disk" banner). While another tab of the first window shows the file, the text stays there and the new window reads the file. The undo history does not come | Fleet's not seen |
| The first window | the tab is gone, nothing asked; the tab beside it is active | the same |
| A window's last tab | the window closes, through `close-window`'s path, so what else it holds is asked about (seen: three windows' worth of drags left two) | the same |
| Tabs that stay | a tool's tab, Settings, Changed Files, an editor tab docked in a panel, a file gone from disk or too big to read: back in their place, as before | Fleet moves a tool's tab too. Not built: a WEEP tool's view (a shell, a run, a debug session) belongs to its window's workspace |
| Another WEEP window under the release | a new window all the same | Fleet's not seen. Not built |

## Labels cut with room to spare (Linux, 2026-12-05)

Not a Fleet measurement: two faults of WEEP's own found on the headless display.

- **A label in a box as wide as its own text** lost its end (`diff_vi…` in the Files tree and in
  the Search tool's rows, `inlay.…`): gpui's truncator adds up single glyph advances, the box is
  sized by the shaped line, and kerning ("_v", "y.") makes the shaped line the narrower. Such
  labels are now `label::fitted`, which compares the shaped line with the box (1 px of slack
  for the rounding of a box's edges, an estimate) and truncates only past it; a label whose box
  takes the room left in its row keeps gpui's `truncate()`. The tree gives the ellipsis to the
  last name of a row alone.
- **A plain menu's widest row** ended in "…" ("Toggle Bottom Pa…" in View): the menu's width
  left out the frame's 1 px border at each side, and summed shaped widths where the rows' boxes
  are those rounded up. The width now counts both, so a plain menu is 2 px wider than before.
  An estimate: Fleet's widest row was not measured, and the row's gap (40) and pads may be what
  should give instead.

## The resize highlight (Linux, 2026-12-05)

Fleet 1.48 on the headless display (`xprobe.py`, scale 2, dark theme, software rendering), the
pointer warped through XTEST and the gap read straight off the X server at 100 Hz. Batch 2's
"no hover highlight within 800 ms" was one warp into the gap: Fleet shows nothing until the
pointer moves again inside it.

| What | Fleet | WEEP |
| --- | --- | --- |
| The line | 2 px wide down the middle of the 8 px gap (371-373 in 368-376; 467-469 in the bottom panel's 464-472), for the whole gap's length | `RESIZE_LINE` 2, measured |
| Its colours | `highlight.resize.border.center.hovered` at the pointer ((8, 40, 75): `AccentTint_30` on the `#090909` window), falling in a straight line of sRGB values to the window's colour at both ends, whatever the pointer's place along it; the pointer moved, the peak moves | the same keys; each side painted in 12 pieces, gpui's two-stop gradient being curved |
| Pressed | `highlight.resize.border.center.pressed` at the pointer ((8, 112, 228), `Accent_90`), from the button's press on, through the drag (the line goes with the gap) until the release; the ends still reach (9, 9, 9), so `edge.pressed` (`AccentTint_5`, which would be (9, 14, 20)) is not what the line ends in | both states end in `edge.hovered`; `edge.pressed` is not read |
| The line's ends | the left panel's: 36 (the island's top) to 780, 8 px under the island's bottom (772); the bottom panel's: the editor island's 376 to about 1270 | the splitter's own box (the islands' extent): the 8 px under the island are not drawn |
| Timing | hidden to hovered about 95 ms, hovered to pressed and back about 130 ms, out about 60 ms, each after about 110 ms in which nothing changed (the renderer's lag, by the press's equal one) | `FADE_MS` 130 for every change, easing out: an estimate |

Not looked at in Fleet: the gap between two editor splits and between a panel's two halves
(WEEP draws the same line there), and the light themes (their keys differ only in values:
`edge.hovered` is `Transparent`, where WEEP fades the centre's colour out along the line).
The tui skin has its own splitter (`docs/tui-skin.md`) and draws none of this.

## The Markdown split dragged (Linux, a screencast, 2026-12-06)

A screencast of Fleet 1.48 (the user's, dark purple theme, a `CLAUDE.md` tab with the preview on
the right), read as 35 frames at 2 fps, 1288 x 887, at scale 2 (editor lines 44 px apart, the
island gap 16). Frames named `fNNN`; colours are video-compressed.

| What | Fleet (frames) | WEEP |
| --- | --- | --- |
| The line at rest | about 2 device px of the window's colour (#120D1E against the island's #1A1626; f027-f035 at x 640-641, f001 at 625-628), the same as the still in "Ported leftovers: markdown-port" | `MD_SPLIT_LINE` 2 in `background.primary`, as before |
| Its ends | from y 115, the tab row's bottom (island top 36 + 80), to 839, while the island's last row is 851: 12 device px short of the island's bottom, the same in f001, f017, f027 and f031; the top meets the tab row with no gap | the line stops `MD_SPLIT_INSET` 6 short of the island's bottom beside the preview; below it, short of both side edges (estimate: Below is not in the screencast) |
| Hover | the resize cursor and Fleet's resize highlight in place of the line (f009 fading in, f010 lit): purple peaking at the pointer (#924FC2 at y 428), fading to the island's colour towards both ends over the line's own length (lit from about 147 to 797), 4 device px wide, the dark line gone under it | `resize_line` on a handle as long as the line, the line hidden under it while lit |
| Drag | the line follows the pointer and both halves resize live: the split at x 732 (f010), 578 (f011), 674 (f012), 592 (f013), 574 (f014), 774 (f024), 640 (f025 on); the highlight stays lit through the drag | `md_split_moved`: the text half's share follows the line's centre (`split_ratio`, tested) |
| Pressed | not told apart from hovered: the drag frames' colours near the pointer (#9246C9, #9144C6) are within the video's noise of the hover frame's (#8C4BB7) | `resize_line`'s pressed colour, as the other gaps |
| Hit zone | not readable (the cursor's hot spot is not marked) | `MD_SPLIT_HIT` 8 across the line, over both halves' edges: an estimate, the island gap's |
| Minimum | not reached (the narrowest half seen is the preview's in f024, 776 to the island's edge at 1182: about 405 device px) | `MD_SPLIT_MIN` 73 each half, `SPLIT_MIN`'s: an estimate |
| Kept | (not shown) | per preview, a share for Right and one for Below, kept while the other layout shows, in memory with the rest of the preview's state (not in layout.json) |

The same frames show the gap between the editor island and a right panel dragged (f021-f023)
with the same highlight. The tui skin keeps its line on a column (row) of cells and is not
draggable.

## Junctions (WEEP's own, 2026-12-06)

Fleet has no junction: a press where two gaps meet takes one of them. WEEP's is its own design,
nothing here measured, every value an estimate.

- **Where.** Wherever a gap running top to bottom touches one running left to right: through
  each other (a cross) or one ending at the other's side (a T). Every kind of gap counts: beside a
  panel, between a panel's halves, between editor splits at any depth (`tiling::gaps`,
  `tiling::junctions`, from last frame's layout; a layout that moved since asks for one more
  frame).
- **What moves.** Every gap meeting at the crossing: a T moves the gap running through and the
  one ending in it; a cross moves all of both axes, so level gaps lined up across an upright one
  (two splits' gaps, or a panel's half-splitter in line with an editor split's gap across the
  panel's gap) move together and stay lined up. Each gap takes the pointer's coordinate along its
  own axis through its own drag: the panels' minimums and collapse, the halves' 73 px, the
  splits' least for nested splits, all unchanged. The layout is saved on the release.
- **Hit zone.** The 8 x 8 crossing grown by `JUNCTION_REACH` 4 on every side, 16 x 16; over the
  gaps it wins over the single splitters, and a gap is taken alone from 4 px past the crossing.
  The zone also covers a 4 x 4 corner of each island round it, most of it outside the islands'
  8 px rounding.
- **Look.** Every gap the junction moves shows Fleet's resize highlight, hovered while the
  pointer is over the zone and pressed through the drag, each line peaking at the pointer
  (clamped to the line's end for a gap ending there). The cursor is the crosshair: gpui has no
  four-way move cursor on any platform (`CursorStyle` stops at the two-way and diagonal resize
  cursors), and the crosshair is drawn on all three.
- **tui skin.** The same on cells: the junction is the one cell where two gap cells cross (no
  reach), and its gaps' double strokes show while it is hovered or dragged.

Since 2026-12-08 (the owner's shots): a line lit by a junction at one of its ends runs on
into the crossing gap up to the near edge of that gap's own line and keeps its peak colour
there, and every resize line lies on whole device pixels (`resize_line::across_gap` and
`junction_ends`, tested). So the two lines share an edge: no hole, no dim end over the other,
and no overlap, which showed as a brighter square since the lines are translucent. Seen on
display 93 at scale 1.5 and zoom 1.2 in Dark Purple, the bottom panel's gap meeting the left
panel's. A gap hovered alone ends where it did.

## The database tools (WEEP's own, 2026-12-06)

Fleet has none of this and no IDE's sizes, colours, words or pictures were taken
(`docs/roadmap.md`, the databases pack), so nothing here is measured: every value is an
estimate, and every size and colour that could be is an existing metric or token.

| What | Value | From |
|---|---|---|
| Database tool's rows | the file tree's pitch, inset, indent and icon gap; the Breakpoints header; `run_tool_button`; a quick button's box `icon_size + 4` | existing metrics |
| Its icons | `weep/database`, `weep/table`, `weep/column`, `weep/key` drawn for it (16 grid, 1 px strokes; expui's `nodes/*` are filled and paint as blobs); the rest existing expui and `weep/` icons; a glyph per row kind in the tui skin | WEEP's own |
| `LONG_NOTE` | 24 chars, from which a row's note gets a tooltip | estimate |
| `SKELETON_ROWS` | 8 rows in a connections file WEEP writes | estimate |
| The files' poll | 2 s | estimate |
| Grid row | the editor's line + 2 x `GRID_ROW_PAD` 1 (24 at zoom 1) | estimate |
| `GRID_PAD_X` | 8 | estimate |
| `GRID_EDGE_REACH` | 4 either side of a column's edge for a resize | estimate |
| `GRID_DETAIL_LINES` | 5 wrapped lines for a cut cell's value | estimate |
| `GRID_FOOTER_HEIGHT`, `GRID_FOOTER_BUTTON`, `GRID_FOOTER_PAD` | 28, 24, 8 | estimate |
| Grid colours | `editor_text`, `text_disabled` (NULL), `line_number`, the header in `text_secondary`, `separator`, `selection`, `border_focused`, the scrollbar's | existing tokens; Fleet's themes have no table keys |
| The grid's editing (step 7) | a changed cell in `diff_modified_bg`, an added row in `diff_added_bg`, a row to be deleted in `diff_deleted_bg` with its text struck through, their row numbers in `git_modified_text`, `git_added_text`, `git_deleted_text`; the cell editor in `input_bg` framed in `input_focus_border`; the count in `git_modified_text`; Submit a text button framed in `border_focused`; the footer's buttons `GRID_FOOTER_BUTTON` | existing tokens and metrics |
| `GRID_PREVIEW_LINES` | 6 lines of the statements' preview before it scrolls; the notes under the grid 3 wrapped lines at most | estimate |
| The grid's chords (step 7) | Enter and F2 edit, `secondary-alt-n` NULL, `secondary-alt-d` default, `alt-insert` add a row, `secondary-delete` and `secondary-backspace` delete rows, `secondary-alt-z` revert, `secondary-enter` submit | estimate (behaviour seen in DataGrip; the chords are WEEP's choice) |
| Model (`weep-db::grid`) | `PAGE_ROWS` 500 (the roadmap's), `CELL_MAX_CHARS` 200, `BYTES_SHOWN` 16, a column 4 to 40 chars by content and 2 to 400 by a drag, `DETAIL_MAX_CHARS` 4000 | estimate |
| CSV reader | the delimiter and header from the first 50 records within 64 KB; read in 64 KB chunks | estimate |
| The table button on a CSV file | the Markdown layout button's place and box (`md_layout_*`) | existing metrics |
| Query Output | the Breakpoints header's row for its strip, chips in the file tree's wash and radius, the Run tool's text for the log | existing metrics |
| `TIME_COLUMNS`, `LONG_LINE`, `TITLE_CHARS` | 14 mono chars for a log entry's time (a char taken as 0.6 of the font size), 60 chars from which a line gets a tooltip, 24 chars of a result tab's title | estimate |
| Marks in a SQL file | the running statement as an Info problem, an error's place as an Error problem one char wide | estimate |
| SQL in the editor | the names "SQL", "CSV", "TSV", `.ddl`, which key each construct takes, the outline's kinds, `complete-statement`'s form | not probed against Fleet |
| SQL completion (step 8) | Fleet's completion popup as it is; `.` the one trigger char; a table's row as `STRUCT` (a view's `INTERFACE`), a column's `FIELD`, a routine's `FUNCTION`, a schema's `MODULE`, an alias's `VARIABLE`, a join's condition `SNIPPET`, which only picks the glyph; a column's type at the row's right, `type (alias)` with more than one table; the keyword lists and the common functions per dialect | estimate |
| SQL inspections (step 8) | `INSPECT_DELAY` 500 ms after the last edit; unknown table, unknown column and ambiguous column as Error problems, UPDATE or DELETE without WHERE as Weak | estimate |
| Words | all of the tools', the dialogs', the log's and the toasts' are WEEP's own | WEEP's own |

## The Symbols tool (M12; Linux, `xprobe.py` display 105, scale 2, 2026-12-07)

Fleet 1.48's own tool, seen headless (Preview mode, no Smart Mode) on a Rust file with a
struct, an impl, an enum, a module and a function, then on a `.txt` file. WEEP's is
`structure_tool.rs` with `weep_syntax::outline`.

- Ids `new-symbols-tree-tool`, `jump-to-symbols-tree-tool` ("Opens the Symbols in File
  tool"); in the `+` chooser and on its tab the tool is "Symbols", with a tree icon
  (WEEP draws expui's `toolwindows/structure`). Chosen with Files the only tool on the left,
  it opened as the left panel's lower half.
- Empty: the empty tool, title "Symbols", "Open a file to see its symbols" with no editor,
  "This file type is not supported" on a `.txt` file. A grammar's file with no symbols was
  not seen ("No symbols in this file" is an estimate).
- Rows: every node open at first, in source order, no sorting control; a chevron box on
  every row, empty on a leaf; the kind's letter badge ("The Symbols tool's badges and impl
  rows", below); the signature as `show-file-symbols` shows it (`new(id: u32,
  name: &str) -> Self`, `id: u32`); an inherent impl named by its type, a trait's impl
  `Trait for Type` (below). Pitch the file tree's (26).
- Measured at scale 2: chevron glyph from 25 to 30.5, icon from 41.5, text from 60.5
  logical px past the island's left edge at depth 0, matching the file tree's pad (5),
  icon box (16) and gap (5) with the chevron box first; a member's icon 48 device px right
  of its item's: `SYMBOLS_TREE_INDENT` 24 (measured).
- Behaviour: the caret's node is selected (the unfocused fill) as the caret moves (which
  node, between two symbols too: "The node selected for a caret", below); the status bar's
  crumb is the innermost symbol's name ("The crumbs' rule"). A click on a row puts the caret at the start of the name
  (nothing selected), scrolls the editor there and keeps the focus in the tool (focused
  fill). Down moves the selection and the caret with it; Left on a member goes to its item
  without moving the caret, Left again closes it, the caret's hidden node then showing as
  the closed item. Enter on a node with members opens or closes it and gives the editor the
  focus at the symbol.

| What | Value | From |
|---|---|---|
| `SYMBOLS_TREE_INDENT` | 24 | measured (above) |
| Row pieces | `tree_row_height`, `tree_row_inset`, `tree_row_radius`, `tree_pad_left`, `icon_size`, `tree_icon_gap`, `panel_pad_x` | existing metrics, laid as seen |
| Colours | `list_bg_focused`, `list_bg_selected`, `list_bg_hovered`, `list_text`, `list_text_focused`, `icon_secondary` (the chevrons); the badges' below | existing tokens |
| "No symbols in this file" | the empty tool's words for a grammar's file with no symbols | estimate (unseen) |
| Side | the left panel (Fleet split it, Files above) | seen; WEEP opens it in the left panel as a tab |
| tui `TUI_INDENT` | 2 cells a level, the hierarchy tool's | estimate |

Against the IDEs (`../jetbrains-probe/platform/reports/01-common-tools-live.md`, section 1):
both have "Sort Alphabetically" off and follow the caret only with "Always Select Opened
Element" on (off by default); Fleet's tool has no sorting and follows the caret always. WEEP
keeps Fleet's form (following on, source order) and adds both switches as actions of its own,
`weep/symbols-tree/sort-alphabetically` (by the row's text, ignoring case) and
`weep/symbols-tree/follow-caret`, kept for the session (estimate: not in `layout.json`). Click,
arrow keys and Enter agree in all three; the tree updates while typing, without a save, in all
three (WEEP: on the next parse, the symbols moved through the edits meanwhile).

WEEP seen the same way (display 105, both skins): the empty tool, the tree with the caret's
node, a click and Down moving the caret with the focus kept, Left out and closed, Enter
closing `inner` and handing the focus over, a function typed at the end appearing and selected,
the sort switch, a `.txt` file's "This file type is not supported" (tui) and a Markdown file's
headings nested by level (tui).

### The Symbols tool's badges and impl rows (`xprobe.py` display 135, scale 2, 2026-12-07)

Fleet 1.48 in Preview (no Smart Mode), dark and light themes, on a Rust file (const, static,
type alias, macro, trait, struct, three impls, enum, mod, union, fn; then generic impls), a
TypeScript one (type alias, interface, enum, class, abstract class, namespace, functions,
consts) and a TOML, a JSON and a Markdown file. Every kind has a lettered badge in the 16 px
icon box, the letter white in both themes; the fills are exactly the `icon.background.*` keys'
values (`#E1465E`, `#E59408`, `#2A7DEB`, `#169068` sampled in the badges), except the key's.

| Kind (WEEP's `SymbolKind`) | Fleet's badge | Fill |
|---|---|---|
| fn, Rust method or associated fn (`Function`) | disc `f` | `icon.background.red` |
| TS method, constructor (`Method`) | disc `m` | `icon.background.red` |
| field, TS property, a TS enum member (`Field`) | disc `f` | `icon.background.yellow` |
| struct, union, type alias, TOML table (`Struct`, `Type`, `Table`) | disc `T` | `icon.background.blue` |
| TS class, abstract class (`Class`, new) | disc `C` | `icon.background.blue` |
| enum, Rust variant (`Enum`, `Variant`) | disc `E` | `icon.background.blue` |
| trait, TS interface, every impl (`Trait`, `Impl`) | disc `I` | `icon.background.green` |
| mod, TS namespace (`Module`) | rounded square, no letter | `icon.background.blue` |
| const, static (`Constant`, `Static`) | diamond `C` | `icon.background.yellow` |
| JSON key with a scalar, a JS object literal's property (`Key`) | disc `p` | `#A660D4`, palette `Purple_100`, read by no key |
| Markdown heading (`Heading`) | disc `α` | `icon.background.green` |

What Fleet's tool leaves out (`macro_rules!`, TOML keys, a TypeScript variable that is
neither exported nor an object), its JSON rows (`{}`, `[ ]`, quoted keys) and a heading's
`#`s were closed in the next pass: "The Symbols tool against Fleet's, per language", below,
which also corrects two rows of this table: a TypeScript type alias's row in Fleet is `I`
and reads `interface` (WEEP keeps `T` and the name), and Fleet does list an exported
top-level `const`, under a yellow disc `v`. In Goto's rows WEEP still draws a macro with the
function's badge (Fleet's Goto: a red `f`, seen), a top-level variable with the constant's
diamond and a TOML key with the key's `p` (estimates).

Impl rows read (the struct's row `Wrap<T>`, with the struct's generics):

| Source | Fleet's row |
|---|---|
| `impl Square` | `Square` |
| `impl<T> Wrap<T>` | `Wrap<T>` |
| `impl<'a> Wrap<&'a str>` | `Wrap<&'a str>` |
| `impl dyn std::any::Any` | `dyn std::any::Any` |
| `impl Shape for Square` | `Shape for Square` |
| `impl<T: Clone> Clone for Wrap<T>` | `Clone<T: Clone> for Wrap<T>` |
| `unsafe impl<T> Send for Wrap<T>` | `Send<T> for Wrap<T>` |
| `impl<T: Clone> From<T> for Square where T: Into<f64>` | `From<T><T: Clone> for Square` |
| `impl std::fmt::Display for Wrap<u8>` | `std::fmt::Display for Wrap<u8>` |

So a struct and its inherent impl read alike and the badge (`T` blue, `I` green) tells them
apart. WEEP's rows are `Symbol::signature` (`weep_syntax::symbols::impl_label`), which the
tool and `show-file-symbols` both show; `Symbol::name` (Goto's symbol search)
keeps `impl Shape for Square`. Fleet's `show-file-symbols` needs Smart Mode (Preview's Goto
`@` says "enable Smart Mode"); it was compared in the next pass (below), as were the crumbs.
WEEP's Rust walker now gives an associated fn `Function` (Fleet's `f`, not `m`).

| What | Value | From |
|---|---|---|
| `SYMBOL_BADGE_DISC` | 13 | measured: 26 device px |
| `SYMBOL_BADGE_SQUARE`, `SYMBOL_BADGE_SQUARE_RADIUS` | 12, 2 | measured 24 device px; the radius an estimate (about 4 device px) |
| Diamond | the whole 16 px box, WEEP's own `weep/badge-diamond.svg` | measured: 32 device px across |
| `SYMBOL_BADGE_LETTER` | JetBrains Mono at 11, semibold, centred | cap height measured (16 device px); face (the `I`'s serifs) and weight estimates |
| Letter colour | `#FFFFFF` (`structure_tool::BADGE_LETTER`) | seen white in both themes; no key (`text.bright` is black in light) |
| Key's fill | `#A660D4` (`structure_tool::BADGE_PURPLE`) | sampled; Fleet's `Purple_100`, no key reads it |
| Other fills | `icon_red`, `icon_yellow`, `icon_blue`, `icon_green` | `icon.background.*` keys, equal to the sampled pixels |

The badges are drawn (`structure_tool::badge`) for the tool, Goto's `goto/symbol` rows and
`show-file-symbols`: gpui paints an SVG as a one-colour mask, so the expui `nodes/*` discs had
all come out as one grey disc. The tui skin keeps its glyphs (`list_popup::icon_glyph`).


### The Symbols tool against Fleet's, per language (`xprobe.py` display 142, scale 2, 2026-12-07)

Fleet 1.48 in Preview on a fixture of this pass's own (a folder with no dependencies:
`src/main.rs`, `src/shapes.ts`, `src/vars.ts`, `src/app.js`, `src/view.tsx`, `Cargo.toml`,
`data.json`, `notes.md`, each with every construct named below), the tool dragged tall and
scrolled page by page; then the same folder with `--trust` (Smart Mode for Rust: the
lightning blue) for the crumbs, the Symbols in File popup and Goto. Shots, in the pass's
scratch folder: the tool `frs`'s `f3`/`f4`/`f5.png` (Rust), `fts.png`, `fv.png`
(TypeScript), `fjsx.png` (JavaScript and TSX), `fdata.png` (TOML, JSON, Markdown); the
crumbs `frs-`, `frs2-`, `frs3-`, `fts-`, `fv-`, `fdata-crumbs.png` and `srs-crumbs.png`
(Smart Mode); the popup `s1.png`; Goto `g.png`. WEEP's rows are
`weep_syntax::symbols` (`script.rs` for the web languages), each symbol saying which reader
shows it (`Shows`); the tests there hold Fleet's rows for shortened copies of the fixtures.

**Rust** (Fleet's row; a `-` is no row):

| Construct | Fleet | WEEP before | WEEP now |
|---|---|---|---|
| `use`, `extern crate` | - | - | - |
| `pub const LIMIT: usize`, `static mut COUNT: u32` | `LIMIT`, `COUNT` (diamond `C`) | `LIMIT: usize`, `COUNT: u32` | `LIMIT`, `COUNT` |
| `type Id = u32` | `Id` (`T`) | `Id` | `Id` |
| `macro_rules! square` | - | `square` (`f`) | - (Goto still finds it, as Fleet's does) |
| `extern "C" { fn abs(x: i32) -> i32; static errno: i32; }` | `abs(x: i32) → i32` (`f`) and `errno` (diamond `C`) where the block stands, no row for the block | - | the same two rows |
| `struct Wrap<T> { inner: T, pub count: usize }` | `Wrap<T>` with `inner: T`, `count: usize` (yellow `f`) | the same | the same |
| `struct Pair(u32, String);`, `struct Unit;` | `Pair`, `Unit`, no members | the same | the same |
| `impl<T> Wrap<T> { const START: usize = 0; fn get(&self) -> &T { fn helper(n: usize) -> usize {..} } }` | `Wrap<T>` (`I`), `START`, `get(&self) → &T` with `helper(n: usize) → usize` under it | `START: usize`; no `helper` | as Fleet |
| `trait Shape { type Output; const SIDES: u32; fn area(&self) -> f64; fn name(&self) -> String {..} }` | `Shape` (`I`), `Output` (`T`), `SIDES`, `area(&self) → f64`, `name(&self) → String` | no `Output`; `SIDES: u32` | as Fleet |
| `impl Shape for Unit { type Output = f64; const SIDES: u32 = 0; .. }` | `Shape for Unit`, `Output`, `SIDES`, `area(&self) → f64` | `SIDES: u32` | as Fleet |
| `enum Event { Quit, Key(char), Move { x: i32, y: i32 }, Code = 7 }` | `Event`, `Quit`, `Key`, `Move` with `x: i32`, `y: i32` (yellow `f`) under it, `Code` | no rows under `Move` | as Fleet |
| `union Bits { int: u32, float: f32 }` | `Bits` (`T`) with its fields | the same | the same |
| `mod inner { fn .. struct Deep {..} mod deeper { fn bottom() {} } }` | nested as written | the same | the same |
| `fn free(..) { let closure = \|x\| ..; fn nested(n: u32) -> u32 {..} }` | `free(a: u32, b: u32) → u32` with `nested(n: u32) → u32` under it; no closure | no `nested` | as Fleet |

Fleet's `→` is its UI font's ligature of `->`; WEEP's row holds `->` (the font's to draw).

**TypeScript and JavaScript.** The record above said Fleet lists no top-level `const`; it
lists the exported ones. What makes a variable a row was seen on `vars.ts`:

| Construct | Fleet | WEEP before | WEEP now |
|---|---|---|---|
| `export const limit = 3`, `export let`, `export var` | `limit` (yellow disc `v`) | `limit` (diamond `C`) | `limit` (`v`) |
| `const plain = 1`, `let counter = 0`, `var legacy` at the top level, not exported | - | a row each (diamond `C`) | - (Goto still finds them) |
| `export const double = (n: number): number => n * 2` | `double` (`v`) with `double(n: number)` (`f`) under it | `double` (`f`) | as Fleet |
| `const triple = function (n: number) {..}`, `const arrow = (a) => a`, `let f = () => {}`, not exported | `triple(n: number)` (`f`), no `v` row | `triple` | as Fleet |
| `const fnExpr = function named(b: number) {..}` | `named(b: number)` | `fnExpr` | as Fleet |
| `const o = { alpha: 1, beta: { gamma: 2 }, method() {}, arrowProp: (d: number) => d }`, exported or not | `o` (`v`) with `alpha` (purple `p`), `beta` with `gamma` under it, `method()` (`f`), `arrowProp` with `arrowProp(d: number)` (`f`) under it | `o` (diamond `C`) | as Fleet |
| `const [a, b] = ..` | - | - | - |
| `export const { c } = { c: 1 }` | `c` (`p`) | - | as Fleet |
| `const Klass = class { field = 1; run() {} }` | `Klass` (`C`) with its members | `Klass` (diamond `C`), no members | as Fleet |
| `const first = 1, second = 2` and `export const third = 3, fourth = () => {}` | `third` (`v`), `fourth` (`v`) with `fourth()`; no `first`, `second` | `first`, `second`, `third` (diamond `C`), `fourth` (`f`) | as Fleet |
| `export const E = class Named { go() {} }` | `E` (`v`) with `Named` (`C`) under it | `E` | as Fleet |
| `type Id = string \| number`, `type Pair<A, B> = {..}`, `type Fn = (x: number) => void` | a row reading `interface` under an `I`, whatever the alias | `Id` (`T`) | `Id` (`T`): kept, see "Left" |
| `interface Shape { readonly name: string; sides?: number; area(): number; scale(factor: number): Shape; (x: number): string; [key: string]: unknown }` | `Shape` (`I`) with `name`, `sides` (yellow `f`), `area`, `scale` (`m`, no brackets); no row for the call and the index signature | `area(): number`, `scale(factor: number): Shape` | as Fleet |
| `enum Colour { Red, Green = "green", Blue = 4 }`, `const enum Flag { On, Off }` | `Colour` (`E`) with `Red`, `Green`, `Blue` (yellow `f`) | no members | as Fleet |
| `class Circle implements Shape { static count = 0; readonly name = "circle"; private radius: number; #secret = 1; [key: string]: unknown; .. }` | `Circle` (`C`) with `count`, `name`, `radius`, `#secret` (yellow `f`, the name alone); no row for the index signature | the same | the same |
| `constructor(radius: number) { this.radius = radius; }` | `constructor(radius: number)` (`m`) with `radius` (yellow `f`) under it, from `this.radius =` | no row under it | as Fleet |
| `get diameter(): number`, `set diameter(value: number) { this.radius = .. }` | `diameter()`, `diameter(value: number)` with `radius` under it | `diameter(): number`, `diameter(value: number)` | as Fleet |
| `area(): number { const pi = ..; }`, `static unit(): Circle`, `private async load(path: string): Promise<void>` | `area()`, `unit()`, `load(path: string)`: the parameters and no return type; no row for a local variable | `area(): number`, .. | as Fleet |
| `handler = (event: string): void => {}` (a field) | `handler` (yellow `f`) with `handler(event: string)` (`f`) under it | `handler` | as Fleet |
| `abstract class Base { abstract render(): string; protected id = 0 }` | `Base` (`C`), `render()`, `id` | `render(): string` | as Fleet |
| `export namespace Geometry { export const origin = { x: 0, y: 0 }; export function distance(a: number, b: number): number; export class Point { x = 0 }; export namespace Deep { export function bottom(): void {} } }` | `Geometry` (blue square) with `origin` (`v`; `x`, `y` as `p` under it), `distance(a: number, b: number)`, `Point` with `x`, `Deep` with `bottom()` | `origin` (diamond `C`) with no rows under it, `distance(a: number, b: number): number`, `bottom(): void` | as Fleet |
| `namespace Plain { const hidden = 1; let hiddenLet = 2; export let shown = 3; function local() {} const localArrow = () => {} }` | `Plain` (blue square); every variable a `v` row, exported or not; `localArrow` with `localArrow()` under it | no row at all (a namespace without `export` was missed) | as Fleet |
| `declare module "ambient" { export function ambientFn(): void }` | `"ambient"` (blue square, in its quotes) with `ambientFn()` | `ambientFn(): void` | as Fleet |
| `declare function declared(x: number): void` | `declared(x: number)` | `declared(x: number): void` | as Fleet |
| `export function plain(a: string, b?: number): string { function innerFn() {} }` | `plain(a: string, b?: number)` with `innerFn()` under it | `plain(a: string, b?: number): string`, no `innerFn` | as Fleet |
| `function* generator()`, `async function later()`, `export default function main(args: string[]): void` | `generator()`, `later()`, `main(args: string[])` | with the return types | as Fleet |
| In a function's body: `const insideArrow = () => {}`, `class InsideClass { m() {} }`, `return function () {}` | `insideArrow()`, `InsideClass` with `m()`, `function()` (a function with no name), each under the function; no row for `const insideConst = 1` | none | as Fleet |
| `class Holder { static block = { key: 1 }; arrow = () => { const deep = () => {} }; method() { this.assigned = 1; const local = function () {} } }` | `block` with `key` (`p`); `arrow` with `arrow()` and under that `deep()`; `method()` with `assigned` (yellow `f`) and `local()` | `block`, `arrow`, `method()` | as Fleet |
| `export { plainConst }`, `export default plainLet`, `import ..` | - | - | - |
| JavaScript (`app.js`): the same without types | `double(n)`, `constructor(radius)`, `plain(a, b)`; a class's fields (`count`, `name`, `#secret`, `handler`); `const settings = { depth: 1, run() {} }` as `settings` (`v`), `depth` (`p`), `run()` (`f`); `export default class Widget` as `Widget` | `limit`, `counter`, `legacy` and `settings` (diamond `C`), `double`, `triple`; no field of a JavaScript class | as Fleet |
| TSX: `export const Header = ({ title }: Props) => <h1>{title}</h1>` | `Header` (`v`), `Header({ title }: Props)` (`f`), under it `h1` with a green `<>` for its badge | `Header` (`f`) | as Fleet |
| `export function Panel(props: Props) { return (<div><Header {...props} /></div>); }` | `Panel(props: Props)`, `div` (`<>`), `Header` (`<>`) under it | `Panel(props: Props)` | as Fleet |
| `class Legacy extends React.Component<Props> { state = { open: false }; render() { return <Panel .. />; } }` | `Legacy`, `state` with `open` (`p`), `render()` with `Panel` (`<>`) | no rows under `state` and `render()` | as Fleet |
| `const Memo = React.memo(Panel)` | - | `Memo` | - (Goto still finds it) |
| `<Legacy title="x" onClose={() => {}} />` in `App()` | `Legacy` (`<>`) with `function()` under it | - | as Fleet |

**TOML, JSON, Markdown:**

| Construct | Fleet | WEEP before | WEEP now |
|---|---|---|---|
| TOML `[package]`, `[profile.release]`, `[workspace.metadata.docs]` | one flat list of the tables by their whole names (`T`) | the same, with the keys under each | the tables alone |
| TOML keys, a key above every table, `[[bin]]` and its keys | - | a row each | - (Goto still finds them) |
| JSON root `{ .. }` | `object` under a blue `{}` | no row | as Fleet |
| JSON `"name": "x"`, a number, `true`, `null` | `"name"` in its quotes (purple `p`) | `name` | as Fleet |
| JSON `"nested": { .. }` | `"nested"` under a blue `{}`, its keys under it, to any depth | `nested` (`p`), three levels | as Fleet |
| JSON `"list": [1, 2]`, `"none": []` | `"list"` under a green `[ ]`, no rows under it | `list` (`p`) | as Fleet |
| JSON an array's `{ .. }` and `[3, 4]`, its other elements | `object` (`{}`) with its keys, `array` (`[ ]`); no row for a string or a number | none | as Fleet |
| Markdown `# Title`, `## First part`, `#### Deeper still` | `# Title`, `## First part`, ..: the `#`s kept, one flat list whatever the levels | `Title`, nested by level | as Fleet |
| Markdown `## Second part ##` | `## Second part` | `Second part ##` | as Fleet |
| Markdown setext headings (`===`, `---` under the text) | `# Setext top`, `## Setext second` | `Setext top`, both at the top level | as Fleet |
| Markdown `` ### `code` and *emphasis* `` | the source as written | the same without `###` | as Fleet |

New badges, all in Fleet's `icon.background.*` values as sampled: a variable's yellow
disc `v` (`#E59408`); `{}` in blue (`#2A7DEB`), `[ ]` and `<>` in green (`#169068`), drawn
with no disc. WEEP draws the three as text in the mono font in the badge's colour
(`SymbolKind::badge`, `BadgeShape::Glyph`).

**The tree's indent.** A JSON file nested five deep gives every level: icons at 48, 80,
112, 144 device px past a top-level row's, so the first level is in by 24 logical px and
each one after by 16 (`SYMBOLS_TREE_INDENT` 24 as measured before,
`SYMBOLS_TREE_INDENT_DEEPER` 16; `weep_syntax::outline::indent`). The popup's tree is
laid the same way in Fleet (24, then 16); WEEP's popup keeps Goto's own indent.

**The node selected for a caret.** With the caret in a symbol the tool selects the
innermost one; on a blank line between two members it selects the one that comes next
(line 15, between the macro and the `extern` block: `abs`; line 32, inside the impl
between `START` and `get`: `get`; line 45, in the trait between `SIDES` and `area`:
`area`; line 101, between `free` and `main`: `main`; after a field's comma the next
field); in a container's head and after its last member the container itself (`trait
Shape {`: `Shape`; `get`'s last lines, past `helper`: `get`). WEEP:
`weep_syntax::outline::Outline::at` (before, the innermost fold head's symbol by rows).
Before the file's first symbol was not seen (WEEP selects nothing there).

#### The crumbs' rule

The status bar's symbol crumb, in Preview and in Smart Mode alike (`frs-`, `frs2-`,
`frs3-crumbs.png` against `srs-crumbs.png`: the same names line for line): **one name,
never a chain**: that of the innermost symbol holding the caret, by the symbol's exact
extent and not by rows, and nothing where that symbol has no name of its own. The record
of the status bar above (`src / main.rs / Record` with the caret in `struct Record`) was
one symbol deep and was read as a chain; it is one crumb.

| Caret | Fleet's crumbs |
|---|---|
| in a free fn's body (`let closure ..` in `free`) | `src / main.rs / free` |
| in a nested fn (`n * 2` in `nested`, in `free`) | `.. / nested`; back in `free` past it: `.. / free` |
| in a method of an inherent impl (`&self.inner` in `get`) | `.. / get` |
| in a method of a trait's impl (`fmt` in `impl std::fmt::Display for Wrap<u8>`, `area` in `impl Shape for Unit`) | `.. / fmt`, `.. / area` |
| in an impl outside its members (`impl<T> Wrap<T> {`, the blank line after `START`) | none |
| in a trait: a default method's body, `type Output;`, `const SIDES`, a blank line between | `.. / name`, `.. / Output`, `.. / SIDES`, `.. / Shape` |
| in a struct's field (`inn\|er: T`); after the field's comma | `.. / inner`; `.. / Wrap` |
| in a variant (`Key(char)`, `Move { .. }`), after its comma | `.. / Key`, `.. / Move`; `.. / Event` |
| in a mod's fn (`inside` in `mod inner`), a mod's struct, a mod's mod, between its items | `.. / inside`, `.. / Deep`, `.. / deeper`, `.. / inner` |
| in `extern "C" {`, in its fn | none; `.. / abs` |
| in `macro_rules!` (head or body), a `use`, a blank line between items | none |
| TypeScript: in a class's method (`const pi ..` in `area`, in `Circle`) | `src / shapes.ts / area` |
| in a class's field name; in the `static` before it; in `export class Circle` | `.. / count`; `.. / Circle`; `.. / Circle` |
| in a namespace's function (`distance` in `Geometry`), in a nested namespace's | `.. / distance`, `.. / bottom`; in `export const origin`, before the name: `.. / Geometry` |
| in an interface's member, an enum's member | `.. / name`, `.. / area`, `.. / Red` |
| in an arrow function or a `function` with no name, whatever holds it (`const triple = function ..`, `export const double = (n) => ..`, a field's, a property's) | none |
| in `function named(b) {..}` held by a variable | `.. / named` |
| in `this.radius = radius` | none; elsewhere in the constructor `.. / constructor` |
| in a local `const insideConst = 1`, inside the declaration | `.. / insideConst` (no row of the tool) |
| in an object literal's property, a namespace's variable | `.. / alpha`, `.. / gamma`, `.. / hidden` |
| before a top-level variable's name (`export const limit`), in an `import` | none |
| Markdown: in a heading | `notes.md / ## First part`: the line as written (`## Second part ##` with its closing `#`s, a setext heading without any) |
| Markdown: in the text under a heading, however deep | none |
| JSON: in a key or its scalar value; in the root | `data.json / "name"`; `data.json / {` |
| JSON: in an array's object or array | the first line of its text: `{ "id": 1, "tags": ["a"] }`, `[3, 4]` |
| TOML: in a table's header or one of its keys | `Cargo.toml / package` |
| TOML: in a key above every table, in a `[[bin]]` table | none |

WEEP: `weep_syntax::crumb_at` over all the file's symbols, each with its `Crumb` (`Name`,
other words, `Blank` for an impl, a function with no name and a `this.x =`, `Skip` for
what is no crumb and lets the symbol around it show: a macro, a TOML key, a JSX
element). Before, WEEP showed the chain of enclosing symbols by rows (`impl
std::fmt::Display for Wrap<u8> / fmt`, `inner / deeper / bottom`, `# Title / ## First
part` under a nested heading; `w-before-crumbs`: read off the old walkers). `Document::symbol_chain` remains for a recent location's
"enclosing names", which is WEEP's own and unchanged.

#### The other readers of the list, seen in Smart Mode

- **Symbols in File** (`show-file-symbols`, Ctrl+Shift+O; `s1.png`): the tool's tree with
  its chevrons, row for row (`LIMIT` .. `helper(n: usize) → usize` under `get`), and no
  macro: `squ` typed there says "No symbols found". WEEP's popup now lists the tool's rows
  (`Document::outline_symbols`); before it listed every symbol. A chevron stands only
  on a row with rows under it (Fleet's `Pair` and `Unit` have none; WEEP drew one on every
  struct).
- **Goto's symbols** (Ctrl+K, a name typed; `g.png`): finds `square` (the macro, under a red
  `f`), `helper` and `nested` (the nested fns, their function greyed after the name),
  `abs` and `errno` (the `extern` block's), `Output` (the trait's and the impl's), `count`
  (the field, `Wrap<T>` after it), `Quit` (the variant, `Event` after it), `START`. So Goto
  finds what the tool lists and the macro besides: WEEP's Goto searches every symbol the
  tool shows that has a name of its own, and what the tool leaves out and WEEP's Goto found
  before (`macro_rules!`, a TypeScript or JavaScript top-level variable, TOML keys and
  `[[tables]]`). Fleet's Goto on a TypeScript file was not seen (no TypeScript server in
  the offline profile), so those stay as they were. WEEP's row is still the name alone
  with the file at the right; Fleet's greyed container after the name is not drawn.
- **The author code vision and a recent location's enclosing names** (WEEP's own) go by
  the declarations they had (`Shows::declared`): nothing this pass adds for the tool (a
  nested fn, an `extern` block's items, a variant's fields, a trait's associated type, an
  enum's members, what stands in a function's body) is among them. A namespace declared
  without `export` and its members, which the old walker missed, are; so are a
  JavaScript class's fields.
- The folds, `complete-statement` and the run icons do not read the symbols.

| What | Value | From |
|---|---|---|
| `SYMBOLS_TREE_INDENT_DEEPER` | 16 | measured: 32 device px a level from the second level on |
| `SYMBOL_BADGE_GLYPH` | JetBrains Mono at 13, bold, in the badge's colour | estimate: Fleet's `{}`, `[ ]`, `<>` are pictures about 13 logical px wide; WEEP's own drawing as text, `[ ]` without its space, `<>` as the font's ligature of the two |
| A variable's badge | disc `v`, `icon.background.yellow` | sampled `#E59408` |
| `{}`; `[ ]`, `<>` | `icon.background.blue`; `icon.background.green` | sampled `#2A7DEB`, `#169068` |
| `function`, `object`, `array`, `class` | the rows' words for a function, a JSON object or array, a class with no name | Fleet's words (seen), `class` an estimate (unseen) |

**Left**, each seen in Fleet and not taken:

- A TypeScript type alias: Fleet's row reads `interface` under an `I` for every alias and
  the crumb shows nothing in it; WEEP's row is the alias's name under `T` and its crumb the
  name. Fleet's row looks like a missing name, not a form.
- Fleet shows no crumb with the caret inside a JSON key's array of scalars (`"list": [1,
  |2]`) or its empty object, while a key's other values give the key; WEEP gives the key.
- Fleet's crumb in a JSX element was not seen (WEEP: the function around it).
- Goto's symbol rows do not show Fleet's greyed container; WEEP's Symbols in File popup
  keeps Goto's indent, not the tool's 24 then 16.
- Fleet's tool was not seen on an object literal that is a call's argument or on
  `module.exports = ..` (WEEP lists the functions found in them, no properties).


## M12: the author as code vision (Linux, `xprobe.py` display 110, scale 2, 2026-12-07)

Fleet 1.48 has no author in its code vision: its inventory has `editor.showCodeVision` and
`git/toggle-blame` and no key for an author, so the entry's form is Fleet's code vision row as
measured above and its behaviour the IDEs' (`../jetbrains-probe/platform/reports/01-common-tools-live.md`,
section 8). No new size, colour or delay: the entry is one more lens title (`CODE_VISION_*`,
`editor.interline.text.default` / `.hovered`, the `editor.interline.separator` rule between it and
a server's lens).

| What | Value | Status |
|---|---|---|
| The entry's words | `Ada Quill`, `Ada Quill +1` (the owner of most committed lines, then the other authors' count), `new *` when no line is committed, ` *` after a committed one with uncommitted lines | the first three both IDEs' (live probe); the trailing ` *` on a partly changed one an estimate |
| Where | after the server's lenses in the declaration's row (`1 implementation \| Ada Quill +1`), else a row of its own over each declaration the outline knows (fn, method, struct, enum, trait, impl, mod, const, static, type, macro; not fields or variants) | the kinds the IDEs'; the place WEEP's code vision row (the IDEs differ: RustRover above, WebStorm at the line's end) |
| A tie between two authors | the one whose newest line is newer, then the name first in order | estimate |
| When the blame is read | the disk poll's second, for a saved file on screen in the repository; again when HEAD's commit (read every fifth second) or the file's modification time changed | WEEP's own |
| Default | off (`weep.editor.showCodeAuthor`): Fleet's rows name no author, so the Fleet scenes stay as measured; the IDEs have it on | decision, `docs/weep-ids.md` |

Seen on the screen (a scratch repository: Ada Quill's commit, then Bo Marsh's adding a line to
the struct, `new` and `main`; rust-analyzer hidden): `Ada Quill +1` over `pub struct Record`,
`impl Record`, `pub fn new` (at its indent) and `fn main`, at the code vision row's height and
colour; the key turned on live made the rows appear within a second; a click on an entry opened
the blame column (`Dec 31, 2025 Ada Quill`, `Bo Marsh` on their rows) and the entry took the hover
colour; a second click closed it. A function typed at the end showed `new *` before and after the
save; committed from outside as Cy Fenn, it read `Cy Fenn` within the five seconds. With
rust-analyzer: `1 implementation | Ada Quill +1` over the struct, one row, the server's rule
between. The tui skin: the same titles in a row of cells (`Ada Quill +1`, `new *`).

## The Problems tool (M12, WEEP's own, 2026-12-07)

Fleet 1.48 has no list of a workspace's problems. Searched first (`tools/fleet-probe/out/`):
`actions.txt` has `editor/go-to-next-problem` and `editor/go-to-previous-problem`, the
documentation `editor/close-problems-view` (the per-file widget's), `settings.txt` nothing,
`icons.txt` `no-problems-found.svg` and `problems/checkmark.svg` (the status badge's); the
"Problems Panel" in `documentation.yaml.md` is rust-analyzer's own description of two of its
settings. The Tools list of a running Fleet has no Problems either ("M6 leftovers", above). So
the tool, its id (`weep/problems/jump-to-tool`) and its words are WEEP's own, nothing here is
measured against Fleet, and every size and colour is an existing metric or token:

| What | Value | From |
|---|---|---|
| Header | the Breakpoints tool's (`breakpoints_header`, `breakpoints_top`, `debug_section_pad_x`) | existing metrics |
| Count tags | the problems widget's tags: `file_status_size` tall, `file_status_radius`, `file_status_tag_pad_x`, `problems_tag_gap` apart, `problemsWidget.tag.error|warning|weakWarning.*` | measured for the widget (batch 11, "M10 forms: problems-forms") |
| A tag whose kind the filter leaves out | its words in `text.tertiary` without the fill, `ghost_hovered` under the pointer | estimate |
| Sort button | the widget's sliders button (20 px box, `weep/sliders` in `icon.secondary`); its menu the widget's "Sort by", 3.5 under the button, the right edges level | the widget's, its place an estimate |
| Rows | the Breakpoints and Debug tools' tree rows (`tree_row_height`, `tree_row_inset`, `tree_row_radius`, `debug_row_pad`, `debug_chevron_gap`); a problem's row one `debug_indent` in | existing metrics |
| Icons | a file's `assets::file_icon`, a problem's the widget's outline icon of its severity (`errorOutline`, `warningOutline`, `infoOutline`) | the widget's |
| Words | "N error(s)", "N warning(s)" (the widget's), "N weak warning(s)" (weak warnings and infos together, after `problemsWidget.tag.weakWarning`); the empty tool's title "No problems found" (Fleet's badge tooltip), its description WEEP's; `rustc E0308` and `:line:column` in `listItem.text.secondary` | estimates |
| Empty tool's icon | `weep/check` (the badge's check), glyph `✓` | WEEP's own |
| `REFRESH_DELAY` | 150 ms from a change to the open documents' problems being read again | estimate |
| Where it opens | the bottom panel (`workbench::tool_side`, as it was while the tool only showed its name) | estimate |

Behaviour is from the live pass on RustRover and WebStorm
(`../jetbrains-probe/platform/reports/01-common-tools-live.md`, section 3), taken where both
agree: a file's node with its problems under it, a click selects and Enter opens the editor at
the problem, errors cannot be hidden while the other kinds can, the list holds only what the
analysers already running have reported. Not taken: the IDEs' two tabs (File is Fleet's own
problems widget; the workspace list is one), "errors only" for the project (WEEP lists every
severity a server sends, the filter hides the rest), severity as the default order (the order
is the widget's own "Sort by", whose default Fleet set to Line Number), sort by name, group by
inspection, the bulb's fixes in place and the preview pane (left).

Seen on a screen (2026-12-07, `xprobe.py` display 103, scale 2, a debug build, the fixture
with a type error appended to `src/main.rs` and to `misc/debuggee.rs`, which stays closed):

| Scene | Fleet skin | Tui skin |
|---|---|---|
| Goto's Tools, "Problems", Enter | the tool opens in the bottom panel | the same |
| rust-analyzer running, 45 s | "3 errors" and "1 warning" tags, the sliders button at the right; `debuggee.rs misc 1` with the check's error (`rustc E0308 :21:22`) though the file was never opened; `main.rs src 3` with the server's warning (`rust-analyzer non_snake_case :34:9`) and both reports of the type error (`rust-analyzer E0308`, `rustc E0308`, as the widget lists them) | ` 3 errors  1 warning` in red and yellow, `[Sort]`, the same rows with `▾` and `✗` |
| a click on a row, then Enter | the row selected, a tooltip with the whole message; Enter: the caret at 34:9, the line centred, the editor focused | not tried |
| the sliders button | "Sort by" with a check at Line Number, under the button, right edges level; Severity puts the errors first | not tried |
| a click on "1 warning" | the tag loses its fill, the warning's row goes, `main.rs` counts 2 | the same state shown after the skin changed: `1 warning` dimmed |
| a workspace with nothing reported | the empty tool: the check, "No problems found", the description on four lines | `✓` and the same words |
| `misc/broken.rs` opened | not shot | "4 errors", `broken.rs misc`, the server's four "Syntax Error: ..." rows (their right ends under a toast) |
| no server (`--hide rust-analyzer`), the `cargo run` row run | after the build failed: "1 error", `main.rs src 1`, "mismatched types" `rustc E0308 :38:38` from the build's JSON messages | not tried |

## Goto's other kinds (M12, lane 8; built 2026-12-07, no Fleet pass)

Fleet's Goto tab lists files and symbols only, under "Found"; its filter row is Files ·
Symbols · Symbols in File, and nothing in `actions.txt` (the nine `goto/*` ids) names a run
configuration, a branch, a commit or a snapshot. Seen in Fleet 1.48 on Linux (xprobe,
display 108, a trusted scratch repository with branches `hotfix` and `feature/goto-kinds`, a
remote, four commits and a run.json with "say hello"): Ctrl+K and `hotfix`, `parser` (in every
commit subject) or `say` each gave "No files found. Use text search or enable Smart Mode to
search symbols." and nothing else. Every IDE's Search Everywhere has run
configurations and Git's commits and branches (the platform diff, section 5). So they come
into Goto's own tab as groups after "Found", each under its own header, and nothing of
Fleet's form changes: no new tab, no new filter button.

| What | Value | From |
|---|---|---|
| Groups | "Run Configurations", "Branches", "Snapshots", "Snippets", "Commits" as Goto's section headers (`goto_header_height`), after "Found", only with a typed query | WEEP's own words; existing metrics |
| Their order | by their best row's match (exact, prefix, a word, scattered), then the order above, after "Found"; a branch whose name starts with the query leads the whole list, above "Found" | the IDEs' All tab (live pass, below); the rest estimate (`weep_search::everywhere::order_groups`, `branches_lead`) |
| `GROUP_ROWS` | 5 rows a group in the Goto tab | estimate |
| `COMMIT_LIMIT` | the newest 5000 commits of HEAD, read once per opening on the background executor | estimate |
| `HASH_MIN` | 4 hex digits before a query matches a commit's id | git's shortest abbreviation |
| A commit's match | a hash prefix only, never its subject | the IDEs' Search Everywhere (live pass) |
| Rows | run: the run popup's type icon and the name; branch: `weep/git-branch`, the name, "current" at the right; commit: `expui/toolwindows/commit`, the subject, the author after it, `short id  date` at the right; snapshot: `weep/snapshot`, the Snapshots tool's first line, its time at the right | existing icons and row parts |
| `weep/goto/git` | the titled list (the Recent Workspaces form): "Branches and Commits", "Search branches and commit hashes", the branches and, with no query, the newest commits; "Reading branches and commits…" while git runs | WEEP's own words |
| Enter and Alt+Enter on a run row | Run and Debug, the Run & Debug popup's keys (batch 13); the IDEs put Debug on Enter and Run on Shift+Enter (live pass), which WEEP does not take, Fleet's own popup deciding | Fleet's chords there |
| Enter on a commit | the History tool on the whole repository and HEAD, the search and author emptied, the commit washed `listItem.background.selected` and scrolled to; the IDEs open their Log with the commit selected and its details (WEEP's History has no details pane) | live pass; the wash WEEP's own |
| Enter on a branch | the History tool with its branch chip set to the branch, its tip washed; never a checkout, as in both IDEs | live pass |
| The preview | hidden while one of these rows is selected (nothing to show), the list taking its room | estimate |

The IDEs' side is the live pass of RustRover and WebStorm
(`jetbrains-probe/platform/reports/01-common-tools-live.md`, section 6, 2026-12-07): All
mixes kinds; "feature" put the branch first; a commit is found by its hash prefix, not by its
message; Enter on a commit opens the Log on it; Enter on a branch shows the Log at its tip
and does not check it out; a run configuration's row is "Debug(Enter) / Run(Shift+Enter)".

## M12: type hierarchy and implementations for any server (WEEP's own, 2026-12-07)

Fleet 1.48 has no hierarchy tool and no gutter marks of this kind, so the surface is
WEEP's own, made of M9's pieces; what Fleet has is two ids, taken: `go-to-sub`
(`actions.txt`; Cmd+Alt+B and Alt+Shift+B in Fleet's own keymap, now in WEEP's bundled
one) and `go-to-super` (in the `vscode`, `emacs`, `visual-studio`, `sublimeText`,
`ij-classic` and `intellij` presets, no chord in Fleet's own keymap and so none in
WEEP's).

No new size or colour: the type hierarchy's tree is the call hierarchy's (the Breakpoints
and Debug tools' rows and header), and an overridden or overriding member's mark is the
implemented or implementing one's picture and colour with other words. Estimates, all
WEEP's own:

- The tool's name "Hierarchy" (it was "Call Hierarchy"), its place in the chooser's
  alphabetical list (after Git), the header's words (`Supertypes of X`, `Subtypes of X`,
  the button `Show Supertypes` / `Show Subtypes`), and that `weep/type-hierarchy` opens on
  the subtypes.
- The tooltips' words: "Is overridden in N places…", "Has N subtypes…", "Overrides
  <line>", "Implements an item in <file>" (M9's said "of a trait").
- The notifications' words where nothing answers: "<server> does not provide a type
  hierarchy", "None of this file's language servers provides …", "No language server is
  running for this file", "No type at the caret", "Nothing is implemented or overridden
  here", "No supertypes found".
- `MAX_ANCESTORS` = 24 (`weep_lsp::impls`): supertypes walked per type at most.
- The marks' pacing is M9's (400 ms, 4 requests out, 300 per file); a walk up one type's
  supertypes counts as one request out.

What the servers on this machine say (2026-12-07, tested in `weep-lsp`): rust-analyzer
2026-06-01 has `implementationProvider` and `declarationProvider` and no
`typeHierarchyProvider`; vtsls 0.3.0 answers `typeHierarchyProvider: false` and "Unhandled
method" to the prepare request (the WebStorm report's "vtsls only, checked" does not hold
for this version), has `implementationProvider` and answers on an interface, a class and
their members; gopls answers all three type hierarchy requests.

Seen (`xprobe.py`, display 104, scale 2, a debug build, scratch profile, both skins;
2026-12-07). On a TypeScript fixture with the real vtsls: the implemented and overridden
marks, and "TypeScript does not provide a type hierarchy" from `weep/type-hierarchy` and
from `go-to-super`, the tool not shown. With a stand-in in front of vtsls that adds a type
hierarchy read off the files' class heads: the upward marks ("Overrides describe():
string"), a click on one opening the parent member in the other file, the Hierarchy tool
with "Subtypes of Square" and, switched, Square, Base and Shape level by level, a click
on an interface's mark listing its four implementations in the inline panel, Alt+Shift+B
(`go-to-sub`) on an interface's field, `go-to-super` from a class's head to its one
supertype. On a Rust fixture with rust-analyzer: M9's marks as before, the recursion mark
among them, `go-to-super` from the body of an impl's method to the trait's, `go-to-sub` on
the trait, and "rust-analyzer does not provide a type hierarchy".

## M12: the TODO tool (WEEP's own, 2026-12-07)

Fleet 1.48 has no TODO tool (no action, setting or tool name in its inventory), so the tool is
made of the Search tool's measured pieces and nothing here is measured against Fleet.

| What | Value | From |
|---|---|---|
| Counter row, result rows, badges, the match's fill | the Search tool's (`search_counter_*`, `search_result_*`, `search_badge*`, `search.match.*`, its counter words) | existing metrics and tokens, M10's search-forms lane |
| Refresh button | the Search tool's sliders button's box (`search_sliders_button`), `expui/general/refresh` | existing metric, Apache-licensed icon |
| Tool icon | `expui/toolwindows/todo` | JetBrains' Apache-licensed expui set |
| Empty state | Fleet's empty tool; "No TODO items", "TODO and FIXME comments in the workspace's files are listed here", a Refresh button | the component measured in pass 24; the words WEEP's own |
| Its panel | the bottom one | estimate (where RustRover's TODO tool window docks, `rust-rover-probe/reports/05-settings-themes-ui.md`) |
| `RESCAN_MS` | 300 ms an open file's edits rest before it is scanned again | estimate |
| `comment.todo` in the editor | from the match to the comment's end on its line (its closing `*/` or `-->` left out), and the indented comment lines below it, the theme's colour | Fleet's theme key; Fleet's painting of it not seen |
| Behaviour | patterns `\btodo\b.*` and `\bfixme\b.*` without regard to case, comments only, a TODO's row its first line, indented following lines part of the same TODO, a count per file, the open documents' unsaved text | both IDEs alike (`../jetbrains-probe/platform/reports/01-common-tools-live.md`, 4) |

Seen on 2026-12-07 (`xprobe.py`, display 107, release build, scratch profile, a fixture of a
`.rs` file without a `Cargo.toml`, a `.ts`, a `README.md` and a `notes.txt`): in the Fleet skin
the tool in the bottom panel through Goto's Tools, "6 results in 4 files" with the refresh
button at the right, the file rows with their badges and the TODOs filled; a TODO in a Rust
string and one in Markdown prose not listed, the HTML comment's listed; Down to a row and Enter
opened `main.rs` with the TODO selected, the comment's TODO and the indented line below it in
`comment.todo`'s green; `weep.todo.patterns` set live to a pattern that matches nothing gave
the empty tool ("No TODO items", Refresh) and took the editor's paint away; `"("` gave the
counter's error in red. In the tui skin the same list as cell rows under the rule with the
count, and the empty tool's rows. Not seen: the tui `[↻]` (under the toasts rust-analyzer
raised for the fixture without a `Cargo.toml`).

## M12: the build tool's tool, Coverage, manifest help and the status slots made common (WEEP's own, 2026-12-07)

Fleet has none of the four and no IDE's sizes, colours, words or pictures were taken. The
surfaces are M9's (the Cargo tool's rows, the Coverage table, the linter's and the toolchain's
status items), now drawn from a build tool's, a checker's and a toolchain kind's data; no size
or colour was added. What is new is listed here as estimates.

| What | Value | From |
|---|---|---|
| `PROJECT_LIMIT` (`workspace/cargo.rs`) | 8 projects read per build tool; the rest is counted in a line under the tree | estimate |
| A project's row (several projects) | the tree's own row one level out: chevron, the build tool's icon, the folder in the workspace (`.` for the root's), the build tool's name as the note | existing metrics; the form is WEEP's own |
| Node icons | M9's per target kind, now by `weep_cargo::build::Icon`; new: a script `weep/console` (`$`), a group of choices `weep/sliders` (`≡`), any other group `expui/nodes/module`; an example its source file's icon (Rust's as before) | estimate |
| The tool with no build tool to speak for (`NO_TOOL`) | "Build", `expui/toolwindows/build`, "Nothing in this workspace has a build tool WEEP reads" | WEEP's own words, estimate |
| "Expand All", "Collapse All" in the `⋯` menu | menu rows before Refresh; the behaviour is both IDEs' (`../jetbrains-probe/platform/reports/01-common-tools-live.md`, 9), the words and the place WEEP's | WEEP's own words |
| The unread line | "N more manifests not read (the first 8 of a build tool are)" | WEEP's own words |
| Cargo's words (`weep_cargo::project::WORDS`) | M9's, unchanged, now data of the build tool | M9 |
| The checker's item | M9's words with the server's name from its row (`rust-analyzer`) and the command line from the checker | M9 |
| The toolchain selector's words | "holds no bin/cargo or bin/rustc" and the install line from the kind's `programs` and `install` | M10's words, now data |

## Recent locations (WEEP's own, M12)

Fleet has no recent-locations list. WEEP's is the Goto frame as Recent Workspaces and Insert
Live Template use it (a title in place of the tab chips) with the Goto tab's chip row under the
field and the preview under the list; every value below is an estimate.

| What | Value | Source |
|---|---|---|
| Rows | a place's row is a Goto row (`GOTO_ROW_PITCH` 26: the file's icon, name, folder in `listItem.text.secondary`; right-aligned in `text.secondary` the enclosing symbols joined by ` > ` and how long ago, two spaces apart); under it its lines of code at `GOTO_CODE_ROW_PITCH` 20 each, the number right-aligned in `editor.lineNumber` (the place's own line in the current line's colour), the code in the editor's font family at the UI size, coloured by the theme's `textAttributes` as the editor paints them, the query's hit in the search match colours | estimate |
| Code shown | the place's line and two each side (`CONTEXT_LINES` 2, five lines), blank edge lines dropped, the indent they share cut | the count from both IDEs (`jetbrains-probe/platform/reports/01-common-tools-live.md` section 5); dropping blank edges and the indent WEEP's |
| Time | `just now`, `N min ago`, `N h ago`, `yesterday`, `N days ago` | estimate (WEEP's words; the IDEs show a relative time) |
| Chip | one, "Changed", Primary when on, as the Goto tab's filter buttons | estimate (WEEP's word) |
| Field hint | "Search files and code" | estimate |
| Places kept | 25 (`MAX_PLACES`) | the IDEs' default (the live probe) |
| One place | two places within 3 lines in one file are one (`NEAR_LINES`) | estimate (the live probe did not settle the IDEs' distance) |
| The caret's place | left out of the list of all places, first in the changed list when changed | both IDEs (the live probe) |

## Bookmarks (M12, WEEP's own, 2026-12-07)

Fleet 1.48 has no bookmarks: no action id, settings key, theme key or icon in its inventory
(`tools/fleet-probe/out/`). The behaviour is what RustRover and WebStorm both do in the live
pass (`jetbrains-probe/platform/reports/01-common-tools-live.md`, section 2, and RustRover's
help page "Bookmarks"); no IDE's size, colour or word is taken. Every value is an estimate made of
existing metrics and tokens.

| What | Value | From |
|---|---|---|
| The gutter mark | expui's `gutter/bookmark.svg` (Apache-2.0) in its `icon_size` box at `fold_chevron_x`; where a chevron shows on the row, at `run_icon_x` over the number when no breakpoint, run icon, gutter mark or hint is there, else hidden | existing metrics |
| Its colour | `icon.background.yellow` (`icon_yellow`) | existing token |
| The Bookmarks tool's rows | the Search tool's result rows: `search_result_row`, `search_result_fill_inset`, `search_result_chevron_x` for a file, `search_result_line_x` for a bookmark, `tree_icon_gap`, the count's badge `search_badge*`; the list's top `git_field_top` and sides `panel_pad_x`; the field `search_result_row - 2 x search_result_fill_inset` tall | existing metrics |
| A bookmark's row | `line: text` or `line: description` (both IDEs' form), 1-based; an invalid one (its line deleted) in `text_tertiary` with `icon_secondary` | existing tokens |
| Its words | "Bookmarks", "Toggle Bookmark in the editor marks the caret's line", "Rename Bookmark", "Delete Bookmark", "Add Bookmark" and "Remove Bookmark" (the gutter's right-click menu), "Description", "Bookmark" (a mark's tooltip without a description) | WEEP's own |
| The `intellij` preset's chords | F11 toggle, Shift+F11 the tool (macOS F3, Cmd+F3) | IntelliJ's defaults (RustRover's help), free in Fleet's `intellij.json` |

## A panel's tab row too narrow for its tabs (Linux, `xprobe.py` display 131, scale 2, 2026-12-07)

Fleet 1.48 on the probe fixture (Preview mode), the left panel at its 360 px: Breakpoints,
Docker and Debug chosen from its `+` after Files, Search, Git and History, so seven tabs that
need 465.5 px; then the panel dragged to 200. Shots (scratch, not kept in the repository):
`f3` to `f7` (the row after each tool and wheel), `f11`/`f12` (a cut tab clicked), `f13`/`f14`
(the 200 px panel at both ends). WEEP's row is `workspace/tab_strip.rs` on
`tiling::RowScroll`.

| What | Fleet | WEEP |
|---|---|---|
| Tabs that do not fit | no tab shrinks, none is hidden, no label is cut to an ellipsis, no chevron or overflow glyph: the row scrolls sideways under the `+` | the same |
| The `+` | follows the last tab while they fit; once they do not, its 28 px box stays 4 px inside the island's right edge (336-364 in the island 8-368; 192-220 in the 200 px one) | `PANEL_TAB_PLUS_RIGHT` 4, measured (box 336-364) |
| Where the tabs show | from the island's left edge to the `+` box (8-336, 328 px); the row keeps its paddings inside: the first tab's box starts 6 in at the start, the last one's ends 6.5 before the `+` box at the end (329.5; scroll range 137.5 for the seven) | the same view; the last tab's box ends at 330 (`PANEL_TAB_MARGIN_RIGHT` 3 + `PANEL_TAB_PLUS_GAP` 4, as without overflow) |
| A cut end | fades into the island's colour over 12 px, a straight ramp (a selected tab's `#142F4D` to `#18191B` over device px 360-384 before a `+` box from 384), on the left from the island's edge, on the right up to the `+` box; an end with nothing beyond it has no fade | `PANEL_TAB_FADE` 12, measured; WEEP's ramp reads within one step of Fleet's on every pixel |
| The wheel over the row | a notch moves it 30 px (the vertical wheel; up brings the start back), stopping at the ends | `PANEL_TAB_WHEEL_LINE` 10 a line, gpui's notch being 3 lines: 30 px, measured |
| A tool opened, or a tab clicked | the row moves the least that shows the tab whole with the row's 6 px beyond it (a cut Docker clicked: its box's end to 329.5; a new last tab: the row's end); a click on a tab that shows whole moves nothing | the same (`RowScroll::reveal`; a clicked cut Symbols: its box's end to 330) |
| The panel resized | the row stays where it is: after the drag to 200 the active Docker was left cut by the fade | the same: only a tab that becomes active or is clicked is brought in |
| The row's scroll bar | a thumb 2 px thick on the island's top edge (device rows 72-75 of an island from 72), `#363739` on the island's `#18191B`, there 0.3 s after a notch, `#262728` at 0.7 s after a single one, gone at 1.7 s; never on hover alone. The seven tabs' thumb is 259.5 long and runs from 15 (7 inside the island) at the start to the island's right edge at the end, 0.683 px a scrolled px | `PANEL_TAB_BAR` 2 and `PANEL_TAB_BAR_INSET` 7 measured, the colour `scrollbar_thumb` (`#363739` in the shot); shown `PANEL_TAB_BAR_MS` 700 ms without dimming (estimate). WEEP's thumb is the view's share of that track (509 device px for WEEP's seven tabs against Fleet's 519 for its own seven, other tools: Fleet's length did not follow from the widths measured, so the proportion is an estimate). Dragging Fleet's thumb was not tried; WEEP's is not draggable |

The tui skin's form of it is in `docs/tui-skin.md`, "Tabs". Not measured: the same in Fleet's
bottom and right panels and in a half (taken to be the same row), a tab cut on the left
clicked (taken as the mirror image), and whether Fleet's row follows a tab dragged along it.

**Keys dead after a restart (WEEP's own defect, fixed 2026-12-07).** With no tab open the focus
went to the file tree's handle at startup and after a popup closed, whether or not a panel
showed the tree. A restored layout with the left panel closed, empty or on another tool leaves
that handle tracked by no element, so the keys reached the window's root only and no chord
answered until a click. Now the focus rests on the tree only while it is on screen, else on
the empty split (`focus_rest`, tested). Seen before and after on display 131 with
`XPROBE_KEEP_CONFIG=1`: bottom and right panels opened empty and the left one closed, WEEP
closed and started again, then Ctrl+K and Alt+1: no change in the window before, Goto and the
left panel after.

## Zoom against Fleet's, and the display's scale (Linux, `xprobe.py` displays 141–158, 2026-12-07)

The report: on KDE (Wayland, 3840 x 2160 screens at 145 %) WEEP and Fleet "look proportional at
100 % but not at 150 %, WEEP way more zoomed in". Fleet 1.48 and WEEP on one fixture, `main.rs`
open, window 1600 x 1000, `--scale 1`, Fleet's `zoomLevel` in its user settings and WEEP's
`--zoom`. Device px, the top of the selected tree row (`main.rs`, the 11th row) and the editor's
first line band (top, height):

| `zoomLevel` | row top, Fleet | row top, WEEP | line band, Fleet | line band, WEEP |
| --- | --- | --- | --- | --- |
| 0.7 | 234 | 234 | 53, 15 | 53, 15 |
| 1.0 | 337 | 337 | 76, 22 | 76, 22 |
| 1.1 | 365 | 375 | 84, 24 | 84, 24 |
| 1.25 | 426 | 415 | 95, 28 | 95, 28 |
| 1.5 | 505 | 504 | 114, 33 | 114, 33 |
| 1.75 | 594 | 584 | 133, 39 | 133, 39 |
| 2.0 | 673 | 673 | 152, 44 | 152, 44 |

So `zoomLevel` is the linear factor WEEP takes it for, in both: the toolbar, the tab row, the
island edges and the editor's lines fall on the same pixels to 1 px at every value, and WEEP
multiplies once. What is left is rounding where 26 px x zoom is no whole device pixel: over ten
tree rows Fleet is 10 px shorter than WEEP at 1.1 and 10–11 px longer at 1.25 and 1.75 (a row a
pixel taller or shorter; Fleet's rule is not worked out, WEEP's rows are not snapped). Not
fixed.

The difference on the desktop is the display's scale, not the zoom:

- Fleet on Linux draws at whole scales only. With `-Dsun.java2d.uiScale=1.45` (xprobe's
  `--scale 1.45`, zoom 1.0) its window is 2320 x 1450 and drawn at 1 device px per logical px
  (selected row top 336, as at scale 1); WEEP in the same window is at 1.45 (row top 491). With
  2 both are at 2 (every other xprobe pass).
- The owner's own shots agree: Fleet through XWayland (`Xft.dpi` 139, KWin's `[Xwayland]
  Scale=1.45`) has a tree row pitch of 52 device px at "200%" and 39 at `zoomLevel` 1.5, which is
  26 x zoom x 1.0. This replaces the "display's 1.38 scale times `zoomLevel` 2.0" reading at the
  top of this file for today's desktop: then XWayland windows were scaled by the compositor,
  now they scale themselves and Fleet does not.
- WEEP takes the compositor's scale (gpui: the Wayland output's fractional scale, `Xft.dpi`
  on X11), so on that screen it draws at 1.45 x zoom: WEEP at 1.0 is about Fleet at 1.5
  (1.45 against 1.5), WEEP at 1.5 is 2.18 against Fleet's 1.5.

Nothing changed in WEEP: following Fleet here would mean ignoring the display's scale, which
Fleet itself honours on Windows (1.5), macOS (2) and at whole scales on Linux. Not seen: WEEP
on the owner's real screen (no run outside xprobe), so its 1.45 there is read from gpui and
KWin's settings, not measured.

## The panel toggles' open state (Linux, `xprobe.py` display 97, scale 2, 2026-12-07)

Asked by the owner from two shots of Fleet (all three panels open, every toggle striped). Fleet
1.48 headless, the toggles clicked one by one (a first pass with Alt+1 and Alt+2 closed nothing: on
an open panel without the focus the chord left it open, which bears on the "not settled" note in
the `panels` row of the scene table above; not followed further here):

| state | the toggle's icon | WEEP |
|---|---|---|
| a panel closed | the box and the panel's divider only (the 16 px drawing WEEP had) | `weep/panel-{left,bottom,right}` |
| a panel open, empty ("Bottom Panel / Open Tool") or holding tools, focused or not | the panel's band striped: four 1 px diagonal strokes, clipped to the band | `weep/panel-{left,bottom,right}-open`, WEEP's own drawings |
| hovered | the same icon on the hover box; the stripes follow the panel, not the pointer | the same |

Geometry, read off the device pixels (2 per px) on the 16 px grid: the box 1.5–14.5 with radius
1.5, the divider at 5.5 (left), 10.5 (right), 10.5 (bottom), all 1 px strokes. The band's inside is
3 px across (2–5, 11–14, 11–14). The stripes repeat every 2.75 px, the first crossing the band's
middle at 3.875 (left and right: y 3.875, 6.625, 9.375, 12.125; bottom: x at the same values), and
lean 0.3 px per px across the band: in the side bands they fall to the right (`\`, the right
panel's the same as the left's, not mirrored), in the bottom band they lean as `/`. WEEP's
drawings, rendered through resvg at 32 px, lie on Fleet's strokes to under half a device px by
eye (no coverage fit): the spacing and lean are estimates from one scale. expui has no
toolwindow-layout icon with such a band, so the three are WEEP's own. The tui skin already had
its form (the panel's part filled when it shows, `docs/tui-skin.md`) and is unchanged.

## Workspace menu (Linux, `xprobe.py` display 87, scale 2, 2026-12-07)

Asked by the owner from a shot of Fleet on his desktop (150 %, six recent workspaces). Fleet
1.48 headless on a fresh profile (no recent workspaces), the name clicked, the rows hovered and
clicked one by one (`f-wsmenu-*`, kept in the lane's scratch):

| row | Fleet | WEEP (`workspace/workspace_menu.rs`) |
|---|---|---|
| the name | a ghost button, its background 6 either side of the name's ink, 28 tall, kept while the menu is open | the same (`WORKSPACE_NAME_PAD` 6, an estimate; the pad hangs outside the measured title, which keeps its place) |
| frame | left on the button's left (586 in a 1280 window), top on the toolbar's bottom (36); as wide as its rows (174.5 with no recents), at most about 400 (the owner's shot: 599 device px at 150 %), a recent row's path then cut with "..." | the same; `WORKSPACE_MENU_MAX_WIDTH` 400 (estimate) |
| Open... | the folder icon, Ctrl+O | `open`, WEEP's path prompt |
| Clone from Git... | the branch icon; opens the startup page's "Clone from Git" form in a window of its own (Source URL, Location, Clone) | grey: the form is not built (the main menu's Git "Clone..." is grey, the startup page leaves its tile out) |
| Connect To › | one row, "SSH..." | left out: remote workspaces are "Later or never" (the startup page leaves Connections out) |
| Rename Workspace... | the toolbar's name becomes a field with the name selected (the branch tag moves right); Enter keeps the name in the recent workspace's entry (`recent_ships.2.json`, `"name"`) and the toolbar shows it | `rename-workspace`: the same field, `TITLE_NAME_MAX_WIDTH` wide (estimate); the name goes to `layout.json`'s `workspaceName`; Escape or a click elsewhere leaves the name (Fleet's not seen); the window title keeps the folder's name (Fleet's not seen) |
| Recent workspaces | a title row in secondary text with Ctrl+Alt+W at its right; 29.5 tall at 150 %; "No recent workspaces" with no chord when there are none | a row made disabled with `RowExtra::title` (label and chord in `text.secondary`), the menu's 28 rows (1.5 short) |
| recents | the name, then its path with `~` in secondary text; the current workspace not listed | the same; a row opens the workspace in a window of its own (as Goto's Recent Workspaces). Fleet's workspaces of loose files ("theme.rs, Cargo.toml", "Untitled1" with no path) have no WEEP counterpart: WEEP's recents are folders |

Not seen: a click on Fleet's "Recent workspaces" title (WEEP's does nothing), a recent row's
click (no recents in the scratch profile).

## The pointer over Goto's rows, the highlighter's start, the frame rate counter (Linux, `xprobe.py` display 147, scale 2, 2026-12-07)

The owner's report: moving the pointer over Goto's rows lags. Scene `goto-hover` (shots, no
scans), Fleet 1.48 and WEEP on the probe fixture.

| Element | Fleet | WEEP |
| --- | --- | --- |
| the pointer over a row of Text Search, the preview shown | the row is washed (`listItem.background.hovered`) and after a rest shows its folder in a tooltip (`src / main.rs`); the selection and the preview stay where they were, 150 ms and 2 s later alike; Down moves on from the selected row, not from the one under the pointer (`search-hover`, `search-down`) | the row under the pointer took the selection and the preview at once. Now the same as Fleet (`GotoMode::hover_selects`, tested); the tooltip is not built |
| a click on a row beside the shown preview | a single click selects the row and shows its preview, a double click goes to it (the owner's own use of Fleet, 2026-12-08; not probed) | one click went. Now the same (`click_goes` in `goto.rs`, tested); with the preview hidden or in a list without one a single click still goes, which is an estimate |
| the same, the preview hidden (Alt+2) | the same: washed, not selected (`search-hidden-hover`, `search-hidden-down`) | the same: the rule goes by the list, not by whether its preview shows |
| the pointer over a row of the Files list | the same: washed, not selected, the preview stays on the first row (`files-hover`) | the same |
| the pointer over a row of Actions | the row takes the selection; Down moves on from it (`actions-hover`, `actions-down`) | was the same. Since 2026-12-08, at the owner's word, WEEP departs from this shot: in Actions, Tools and every other list the selection stays where a key or a click put it and the row under the pointer is only washed (`listItem.background.hovered`). Worth a second look at Fleet with a real pointer |
| the wheel over the preview | not probed | WEEP's rule that a wheel-scrolled preview kept crossed rows from taking the selection is gone with its reason (`PreviewPlace` keeps only the place shown) |

What the lag was. Every row the pointer crossed made a preview document, and
`Document::new` made a `weep_syntax::Highlighter`, whose `new` compiled the highlight queries
of all eight grammars: 203 to 232 ms on the main thread whatever the file (a 6.7 KB file
214 ms, a 362 KB one 215 ms; reading the file took 0.03 to 0.13 ms). Every file opened in a
tab paid the same, and so did each diff view (two highlighters), the debug console, the
macro expansion popup and each quick evaluate. Now a grammar's queries are compiled once a
process, the first time a text of that language is highlighted (`weep_syntax::compiled`,
tested), and a document's first parse does it on its own thread (`weep_syntax::warm`).

Measured with the release build under lavapipe (WEEP's own sources as the workspace, 80
files; timers round the calls, taken out again):

| What | Before | After |
| --- | --- | --- |
| `Highlighter::new` | 203 to 232 ms | under 0.01 ms |
| a grammar's first use, once a process | (in every `new`) | Rust 26 ms, TypeScript 48, TSX 47, SQL 88, JavaScript 20, Markdown 7.6, TOML 0.13, JSON 0.04 |
| a preview's document made (28 in the run: the pointer's sweep, then Down held) | 213.8 ms mean | 1.1 ms mean (0.8 to 1.7) |
| the pointer swept down and up nine rows of the Files list (17 rows taken) | 3207 ms in the handler, 216 at most for one row | 19.6 ms with the highlighter alone (1.9 at most); nothing with Fleet's rule, the handler returns at once and asks for no frame |

A preview is still read and made on the main thread when a key or a new list selects its
row: about 1 ms, so it is neither moved to another thread nor delayed. No delay before a
preview was added either: Fleet has none, and the pointer no longer asks for one.

The frame rate counter (`weep.showFrameRate`, `weep/toggle-frame-rate`; WEEP's own,
`docs/weep-ids.md`) is drawn as Fleet's tooltip box (its padding, radius, line and colours)
in the mono face, the tooltip's horizontal padding from the window's right edge and from the
status bar's top; in the `tui` skin a row of cells over the status row, ending at the
grid's right. Place and form are estimates (Fleet has no such thing). Under lavapipe at
2560 x 1600 a frame with Goto open took 20 to 24 ms, which says nothing of a GPU's.
Since 2026-12-08 it is on by default (the owner, for the alpha), names its values (`fps`,
`frame`, `max`) and has a graph of the rate over them: 28 px tall as wide as the text, a bar
a quarter second for half a minute, green, yellow or red by its share of the best rate seen
(90 % and 50 %); in the `tui` skin a row of block characters. Height, span, shares and the
three colours' keys are WEEP's own choices (estimates). `xprobe.py` and `winprobe.py` start
WEEP with `weep.showFrameRate` off, a scene's `weep-settings` over that, so no shot compared
with Fleet has it and no timing is taken while the window is drawn again in every frame.

## The scrollbar under the pointer (Linux, `xprobe.py` display 171, scale 2, 2026-12-07)

Asked by the owner: WEEP's bars could not be grabbed below 175 % zoom, and his shot of Fleet
(zoom 200 %, Dark Purple, the Files tool's thumb held) shows a bar 16 device px wide on a track.
Fleet 1.48 headless in Preview, Fleet Dark, on the fixture with 70 more files at its root (so
Files scrolls) and `long/thousand.txt` in the editor; shots scanned along rows and columns, and
the fades read with `tools/fleet-probe/xsample.py` (the colours at a few pixels, sampled about
20 000 times a second, a line at each change).

| | Fleet | WEEP (`scrollbar.rs`; the editor through the same state and paint) |
|---|---|---|
| the editor's thumb at rest | 6 wide, 1266-1272, always there | the same (`SCROLLBAR_THUMB`, as before) |
| a list's thumb at rest (Files) | none: nothing at 360-368 with the tree scrolled or the pointer on its rows. A wheel notch shows the 6 px thumb (`#363739`, `scrollbar.thumb.default` on the island), fading in; it starts to go about 1.5 s after the last notch and is gone 1.9-2.0 s after it (three runs; frames 40-50 ms apart) | a thumb always there → faded in by a scroll, `SCROLLBAR_LINGER_MS` 1500, then faded out (estimate to that grain). Every `scrollbar()` list and the data grid's two bars follow Files; only Files was probed |
| the pointer on the bar | the track over the whole height, 8 wide (1264-1272 in the editor, 360-368 in Files), `#2C2D2F` (`scrollbar.track.hovered` on `#18191B`), its ends round (radius 4: the second column ends 2 short); the thumb 8 wide too and `#505153` (`scrollbar.thumb.hovered`), wherever on the bar the pointer is | `SCROLLBAR_THUMB_HOVERED` 8; the track `wide / 2` round |
| what takes the pointer | exactly the 8: the bar shows at 1264 and 361, not at 1263, 1262, 359, nor past the island's edge | 12 (`SCROLLBAR_HIT`): WEEP's own, wider than Fleet's on the owner's word. The rows under it take no press; the wheel still scrolls them |
| the fade | track and thumb colour arrive over five frames 37 ms apart (track levels 0.45, 0.75, 0.85, 0.95, 1), about 150 ms, the steps getting smaller; leaving goes the same way. The first frame comes 110 ms after the pointer, as a press's does: the display's latency, no delay of Fleet's | `SCROLLBAR_FADE_MS` 150 with a quadratic ease-out (estimates from those frames) |
| the width | not animated: the thumb's eighth pixel is thumb-coloured one frame after the track first shows, and the thumb is 6 again only when the track is gone | 8 from the fade's first frame to its last |
| the thumb held | `#636466` (`scrollbar.thumb.pressed`), reached over the same 150 ms; with the pointer dragged far from the bar (to x 1000) the track and the pressed, 8 px thumb stay and the thumb follows 1:1; on release away from the bar everything goes back | the same: the hovered look and the pressed colour last as long as the drag |
| a press on the track | the thumb's middle jumps under the pointer and the press holds it (pressed colour): a click at y 600 left the editor's 24 px thumb at 588-612, a click at 85 at the top (76-100), a click at 600 in Files its 216 px thumb at 492-707.5. A second click there changes nothing; no paging | the same (`Thumb::press`) |
| the track's end | its round end stops short of the island's bottom edge (771.5): at 766.5 in the editor, at 767 in Files; its top starts with the view | `SCROLLBAR_TRACK_END` 4.5 for every bar (before, a list's hovered track ran over the island's round corner): WEEP's editor track then ends within 1 device px of Fleet's. Whether the thumb's travel ends there too was not seen: WEEP's runs the view's whole length |

Why WEEP's could not be grabbed, seen on the build before the change: the editor's bar was only
painted (a press on it placed the caret and a drag selected text); a list's bar took the pointer
on the 6 px thumb alone, through gpui's drag, which starts after 2 px of movement, and a press
on the track did nothing.

Not seen: Fleet's bars in popups, Settings and the terminal (WEEP's popup bar, 4.67 at rest,
grows by the same 2: an estimate), a horizontal bar, the pointer's shape on the bar (WEEP's
editor keeps the I-beam there), the light theme. The tui skin's bars are unchanged.

WEEP's popups all carry that bar (2026-12-08, WEEP only, `xprobe.py` display 87 in a 900 x 460
window): Goto's lists had none in the Fleet skin, and the lists as tall as their rows (Tools,
Actions, Run & Debug, Toolchains) ran past the window's bottom instead of scrolling. They now
end an island's margin above the window's edge and scroll from there. Not measured in Fleet:
where its popups end in a low window (estimate, no new constant: `GOTO_MAX_HEIGHT` less what
the window lacks), and its completion popup's bar and wheel (WEEP's scroll by whole rows).

## The panels' drawer (Linux, `xprobe.py` display 187, scale 2, 2026-12-08)

Asked by the owner: a panel opened or closed slides to its size like a drawer, optional, on by
default. Fleet has the key, `animationEnabled` ("Enable UI animations" on Settings, Application,
Appearance; default true), so WEEP reads that one and adds none of its own. What Fleet animates
with it, and how, was not measured: the time and the curve below are estimates.

| | WEEP | status |
| --- | --- | --- |
| the time | `drawer::DURATION_MS` 180 ms for a whole slide, a slide turned round half-way taking its share of that | estimate |
| the curve | ease-out cubic, `1 - (1 - t)^3` (`drawer::ease_out`) | estimate |
| what moves | the panel's islands are as big as the drawer has out, their corners round on every side, and what they hold keeps the panel's whole size, cut off at the island's outer edge (the window's side or foot), its edge at the gap moving with the gap (until 2026-12-09 the whole panel was cut by a straight clip, which squared the two corners at the window's edge for the slide); the 8 px gap grows from 0 with it; sizes rounded to whole logical px; the editor region is laid out again in each frame | WEEP's own form, estimate |
| when not | `animationEnabled` false (read in every frame, so it takes effect at once, a slide under way ending there); the `tui` skin; a window's first frame (a restored session); while a tab or a gap is dragged and in the frame after the drag (the held layout, a panel a drag opened or closed) | |

Seen under lavapipe (a frame about 50 ms, so three or four frames a slide), the 16 device px gap
beside the left panel read off a row of the screen at each change (`alt+1`): closing at x 736
(rest), 356, 112, gone; opening 70, 488, 674, 736; closed again 90 ms into an opening it
turned round where it was (660, 268, then 354, 632, 728, 736). The right panel (`alt+3`) and
the bottom one (`alt+2`) the same along their axes. With `"animationEnabled": false` written
to the running WEEP's settings.json the gap went from 736 to gone and back in one frame each;
the key removed, it slid again. The window asks for the next frame only while a drawer slides
(by the code; that it paints none afterwards was not measured). Not seen: a real GPU's frame rate, the
slide with a terminal or an editor docked in the panel, macOS and Windows, Fleet's own
animation.

## Smooth scrolling (Linux, `xprobe.py` displays 193 and 194, scale 2, 2026-12-08)

Fleet has the keys (`documentation.yaml`: `smoothScrolling`, "Enables animated transition of
scroll on mouse wheel events"; `scrollSensitivity`, "A multiplier to be used on the deltaX and
deltaY of mouse wheel scroll events"; `scrollLatching`, not taken up), so WEEP reads those two.
What Fleet 1.48 does with them was sampled with `xsample.py` (seven pixels down a glyph column
of a 3000-line text file, five in the Files tree, one wheel notch, two runs each):

| what | Fleet | WEEP |
|---|---|---|
| a notch, default settings | one change, 40-75 ms after the notch, nothing after it: the notch lands in one frame, editor and Files tree alike | the same with `smoothScrolling` off, its default for that reason |
| a notch, `smoothScrolling` true (in the user settings at the start) | the same single change: no animation seen on Xvfb (the key's effect, and its default's value, stay unknown; macOS and Windows not seen) | frames at 31, 91, 107, 124 and 207 ms after the notch (lavapipe), ending on the same rows as a jump |
| three notches, 50 ms apart, the glide set to 1000 ms | not applicable | two shots under way show part rows (lines 13.6 and 18.5 at the top), the last line 19 at the row's own place: 9 lines, 3 a notch, as without the glide. The Files tree the same through the window's listener |
| `smoothScrolling` turned off in the settings file meanwhile | not probed | the next notch lands at once (shot right after it), tree and editor |

Estimates, all WEEP's own (Fleet shows no glide to measure): the motion (a critically damped
spring in closed form, `smooth_scroll.rs`), `DURATION_MS` 150 (99 % of the way; the setting
`weep.smoothScrolling.duration`, 20 to 1000), `STEP_LINES` 1 (a wheel event of a line or more
is a notch and glides, a smaller one is a touchpad's or a free-spinning wheel's and is applied
as it comes; on Wayland and macOS, where gpui gives a touchpad in pixels, every scroll in
lines is a wheel's and glides, a high-resolution wheel's part notches too: `wheel::lines_are_wheels`),
the rest thresholds (a quarter pixel), the sensitivity's range (0.05 to 20).
Where the three rows sit on Fleet's Settings page was not seen (WEEP: Application,
Appearance). Not verified: a touchpad (X11 gives it as small line deltas, Wayland and macOS as
pixels: both take the direct path by the code, no device was driven), Windows and macOS, the
terminal's scrollback and popups under a glide (they go through the same listener as the
tree). Fleet's editor moves a notch by a distance that is no whole number of rows; WEEP's 3
rows a notch is unchanged.

## The Actions list's disabled rows

Fleet 1.48's Actions list (the user's screenshot of 2026-12-08, the list scrolled to its end on
the startup page): the actions that can be used come first in alphabetical order, the last of
them "Zoom Out"; under it, with no rule or heading, the ones that cannot, again alphabetical
("Add Next Item to Selection" ... "Stop"). A disabled row's title is the shortcut column's grey
(peak 154 against the hint's 153 in Fleet Dark, an enabled title 228): `listItem.text.secondary`.
Its shortcut is unchanged, and the pointer over it still gives the hovered wash.

WEEP: the same order and colour. An action is disabled when nothing would take it from where
the focus was as the panel opened: no listener on the focused element's path and no global one
(gpui's `is_action_available`), or an editor's action with no editor. Enter or a click on a
disabled row does nothing and leaves the panel open (estimate: not seen in Fleet). With a query
the disabled matches come after all the enabled ones (estimate). The Actions list is no longer
cut at Goto's 100 rows: it ended near "Next Tab" before.

Left: an action the workspace always listens for counts as usable even when it would do nothing
now (Rerun and Stop with no run, Close Tab with no tab), where Fleet greys these.

## The owner's notes of 2026-12-08: the Search tool's chevron, a long line, a panel's edge, the gutter's hint

From the owner's own shots of Fleet 1.48 and WEEP on Linux (scale 1.5; WEEP zoomed 1.2) and
their use of Fleet; nothing here was probed with `xprobe.py` in Fleet. WEEP after the change
was seen on display 93 (scale 2).

| Element | Fleet | WEEP |
| --- | --- | --- |
| the Search tool's replace chevron | hovered, a wash 22.5-51 x 161-191 device px with the island's edge at 13 and the field's border at 60: a 20 px box 6 from the island's edge, 6 before the field at 32; a "Toggle Replace" tooltip | a 16 px box 2 from the edge, no tooltip → `SEARCH_TOOL_CHEVRON_X` 6, `SEARCH_TOOL_CHEVRON_BOX` 20, the button's radius, the tooltip (measured from the shot) |
| typing past the text area's right edge, soft wrap off | the view scrolls sideways so the caret stays in view (the owner's report) | the editor never scrolled sideways for the caret → after every edit and caret move the view scrolls just far enough to keep the caret `EDITOR_SCROLL_MARGIN_COLUMNS` (4, estimate) inside both edges, back to the line's start whenever the caret shows from there (`scroll_x_to_show` in `editor.rs`, tested). Fleet's margin and its way back are unmeasured |
| a panel's gap dragged under the panel's minimum | the panel collapses, with the slide (the owner's report) | it collapsed in one frame → the drawer slides under this one drag as on any close (`follow_drawers`) |
| a closed panel's edge of the window | a drag from there opens the panel (the owner's report) | nothing to grab → a strip with the resize cursor and line on the window's left and right margin, and on the first `PANEL_EDGE_GRIP` (4, estimate) of the status bar under the islands (their last 4 with the status bar hidden; it lay over the islands at first, on the editor's bottom scroll bar), starts the same drag as the gap (`render_edge_grip`); the panel opens once the pointer is past its minimum. Fleet's strip is unmeasured; not built in the tui skin |
| the editor's bottom scroll bar | a line longer than the text area gives the pane a bar along its bottom: in the owner's shot a thumb on its track from the text's left edge (not the gutter's) to short of the island's right edge, a few px above the island's bottom | none → the upright bar's thumb, track, fades, press and drag along the text area's width at the view's bottom edge, whenever a line is longer than the text area and soft wrap is off (`hbar_thumb` and `content_width` in `editor.rs`; `Buffer::longest_line`, tested). The width is the longest line's chars at one space each plus the caret's margin, so a tab or a wide char counts short (estimate); the bar's inset from the island's bottom and its ends are not measured: Fleet's sits a little higher. Not in the tui skin, nor in hosted views |
| the gutter's breakpoint hint on a wrapped line | not looked at | the dim dot was drawn on every row of the hovered line → on its first row only, where the click takes |

## The web pack (Linux, `xprobe.py`, scale 2, 2026-12-08 and 09)

The pack's record is `docs/web.md`; each lane's own estimates are in its document under
`docs/web/`, gathered here. Fleet 1.48 was looked at twice for the pack: its "On reformat"
Settings page in the forms pass' shots of M10, found after the format lane was built, and the
markup lane's own pass. Everything else is WEEP's own and an estimate; no WebStorm size,
colour, word or picture was taken, and nothing was read from a class file of Fleet's (review
A1: what the format lane first took from them was withdrawn).

### Seen in Fleet

- **The "On reformat" page** (`tools/fleet-probe/out/m10/fleet-shots/start-forms/
  settings-workspace-scope-on-reformat.png` and `-end.png`; workspace scope). A group under
  Tools: "Run Prettier" (a dropdown reading "Never"), "Run for files" (an empty field with
  `{**/*,*}.{js,ts,jsx,tsx}` greyed in it), "Path to Prettier binary" (empty); under a sub-heading
  for ESLint, "Run ESLint" reading "If detected (run if found in the project)" and its "Run for
  files" `{**/*,*}.{js,ts,jsx,tsx}`; under one for StyleLint, "Run StyleLint" reading the same
  and `{**/*,*}.{css, less, scss}` (with the spaces). Under each mode a line points to the
  editor's reformat-on-save setting. WEEP's rows (`settings_schema.rs`) take these labels and
  defaults but Prettier's (WEEP's is `Auto`, the owner's decision 5, a departure); they draw
  neither the sub-headings nor the lines. The dropdown was never opened: its third choice's
  label is WEEP's ("On every file it takes") and the values `settings.json` holds are not known
  (to confirm: set the dropdown in Fleet under `xprobe.py` and read the file it writes).
- **The markup** (the markup lane, Fleet offline in its sandbox, display 231, Smart Mode off,
  the scene `tools/fleet-probe/scenes/web-markup.json`'s fixture; by eye, not by pixel).
  The status bar names "HTML" and "CSS". The file marks: a green `<>` for HTML; braces for
  JSON (orange), CSS (blue) and Less (violet); a pink swirl for SCSS. A `<style>`'s CSS and a
  `<script>`'s JavaScript are coloured by their own languages without Smart Mode. HTML: tag
  names blue, their brackets dim, attribute names violet, values pink, a comment grey,
  `<!doctype` in the keyword green with `html` violet, `&amp;` in the text's colour. CSS: an
  at-rule's word green, a string pink, the selectors violet, a property's name cyan, a custom
  property cyan where declared and blue inside `var()`, a value's word pink, a hex colour and
  a number with a unit yellow, a function's name violet, a bare number inside a function
  violet, a media feature's name violet. `comment-line` inside a `<script>` writes `//`;
  inside a `<style>` and in a `.css` file it sets the line between `/*` (at column 0) and `*/`
  (straight after the text), on a tag's line between `<!--` and `-->` after the indent, and
  the caret moves to the next line. The crumb: a tag's name inside an element, the selectors
  inside a rule. Fleet marks problems in the page without Smart Mode (6 in its widget).
- **Against WEEP**: the style sheet's colours agree but the bare number in a function (WEEP's
  `number.css`, yellow); the page's agree but the doctype (WEEP's is all `tag.html`) and the
  entity (WEEP's `entityReference.html`, Fleet's key, used where Fleet was not seen to);
  `comment-line`'s columns differ and WEEP's caret stays (older than the pack, every
  language). M11 had already seen Fleet's "Node.js 24.22.3" item, which the pack now draws.

### Estimates (WEEP's own)

| What | Value | Where, and why |
|---|---|---|
| A reformat step's timeout | `STEP_TIMEOUT` 5 s, every step | `workspace/smart/format.rs`; before, a server's formatting before a save had none |
| The app's own wait past a CLI step's timeout | `CLI_GRACE` 1 s, then its process group killed | `workspace/smart/format.rs` (review A5) |
| How often a CLI run looks whether its process ended | `TICK` 5 ms | `weep-format/src/run.rs` |
| A tool's error in a notification | `MESSAGE_LINES` 6 | `weep-format/src/run.rs` |
| The "On reformat" modes' JSON values | `"Auto"`, `"Disabled"`, `"Enabled"` | `weep-lang/src/formatters.rs`; no source WEEP may read names them |
| The third mode's label | "On every file it takes" | WEEP's words; Fleet's dropdown was not opened |
| Prettier's default mode | `Auto`, where Fleet's page shows "Never" | A departure, beside `showEmptyStateOnLastClosedWindow`'s (the owner's decision 5, WebStorm's default; confirmed by the owner 2026-12-09) |
| The reformat's notifications ("… not found", "… could not format …", "… did not answer in time", "Node.js not found") | WEEP's words | `workspace/smart/format.rs` |
| Which HTML and CSS node paints as which of Fleet's keys | `docs/web/markup.md`, "The four grammars" | The keys and their colours are Fleet's; the assignment was set against Fleet by eye ("Seen in Fleet") |
| The Symbols rows of a page and a style sheet | a tag row `tag#id.class` nested as written; a rule by its selectors (the class badge), an at-rule by its head (the module badge; `@keyframes`, `@mixin`, `@function` the function badge), custom properties and dialect variables (the variable badge) | Fleet's rows unseen |
| A colour's swatch | The colour's text underlined in the colour, at a problem's underline's thickness and place; in the tui skin a straight stroke along its cells' bottom | Fleet has no form |
| The colours asked of a server | 250 ms after the last change | `workspace/smart/markup.rs`; the semantic tokens' delay |
| `comment-line` in a language with block marks alone | The line set between the marks after the indent, a space inside each | Fleet's form seen; its columns differ |
| A schema fetch | 10 s, 8 MB | `weep-lsp/src/schemas.rs`; none measured |
| The schema refusal | "schema downloads are off (weep.json.schemaDownload.enable turns them on)" | WEEP's words, shown by the server as a warning on the file's first char |
| A missing optional server | The M11 notification as information, once on a machine | WEEP's own (rule 4) |
| HTML's and the style sheets' file icons | `weep/file-html` (`<>`, Fleet's shape) and `weep/file-css` (a hash for CSS, SCSS and Less), outline drawings on the 16 grid with 1 px strokes; in the tui skin `<` green, `#` blue, red, yellow | Fleet marks the style sheets with coloured braces and a swirl; gpui paints an icon in one colour, and braces are JSON's |
| The layers' depth | 3 | `weep-syntax/src/layers.rs`, a bound |
| The npm tool's words ("npm", "Packages", "More", "Open a folder with a package.json to see its scripts", "package.json was not read", "Reading package.json…", "Not changed"), a member's script "{package}: {script}", the note "Scripts run through pnpm (pnpm-lock.yaml)" | WEEP's words | `weep-npm/src/project.rs` |
| The build tool's tool named by several build tools | "Cargo and npm", under the first's icon; "Jump to {name} Tool", "Refresh {name} Projects" in Goto | `pack.rs` |
| A workspace's members read | 200 at most, a `**` looking 6 folders deep | `weep-npm/src/project.rs` |
| The version help's forms | "1.1.3, latest: 1.3.0", "not installed"; an outdated dependency a warning (WebStorm's level is lower; the help has errors and warnings only); the bump keeping the operator and the number of parts, `^x` for another shape | `weep-npm/src/help.rs` |
| The registry | revalidated after 30 min; 10 s a request; a search at most once a second, 20 hits; 60 names listed; 256 packages in memory; a document at most 64 MB | `weep-npm/src/registry.rs`, `help.rs` |
| The completion's trigger chars in `package.json` | `" ^ ~ . - @ /` | `weep-npm/src/help.rs` |
| A `nodejs.interpreters` entry | A path as a string, or an object with a `path`: the `node` program, its `bin`, or the folder holding `bin`; the selector's link adds the key as an unsaved edit | Fleet's data does not give the shape |
| A missing Node.js's install line | "nvm install x (fnm install x, volta install node@x)" | `weep-toolchain/src/node/mod.rs` |
| "No Node.js interpreter", "No Node.js interpreter there" | WEEP's words | `workspace/toolchains.rs` |
| The Node.js probe's timeout | 5 s, then `node --version` is killed | `weep-toolchain/src/node/mod.rs` (review A11) |
| The version managers' folder layouts | nvm, fnm, Volta, asdf, mise, n, nvm-windows as recalled | Not checked against an install; the build machine has none |
| The npm icon | `weep/npm`: a six-sided box with a gate in it, 16 units, 1 px strokes; `◇` in the tui skin where cargo's is `◆` | WEEP's own drawing |
| A test file's calls read again | 250 ms after the last edit | `workspace/test_icons.rs`; a server's runnables' delay |
| A test and a group starting on one row | The test's icon | As Rust's test before its module |
| The tests' words | the row `(file)` for a file that failed whole; "WEEP's test reporter said nothing; running again with the runner's own report."; "'<name>': <runner> is not installed in <folder> (no node_modules/<runner> there or above it)"; Mocha's coverage needing c8 or nyc; "No test runner is named in <folder>"; "the project's tests"; Node's TAP suite `tests` | `weep-run/src/testing/web.rs`, `weep-npm/src/cover.rs` |
| A debug server's announcement | `ANNOUNCE_TIMEOUT` 20 s | `weep-dap/src/server.rs` |
| The longest socket path asked for | `SOCKET_PATH_LIMIT` 100 bytes; past it a private folder under `/tmp` | `weep-dap/src/server.rs` |
| A child session's ids | its number above bit 40 (`SHIFT`); an id that does not fit aliased from 2^39 (`ALIAS`); the tree's breakpoint ids from 2^20 (`BREAKPOINT_BASE`) | `weep-dap/src/tree.rs` |
| The attach check | 5 s for an inspector and its answer, 2 s for `/json/list` | `weep-dap/src/js.rs` |
| The adapter's install | at most 16 MiB (`SIZE_LIMIT`), 120 s; a partial folder older than 10 min removed (`STALE_PARTIAL`) | `weep-dap/src/install.rs` |
| The run.json list fields' type (`nodeOptions`, `appOptions`, `commandLineOptions`, the runners' options) | A list of strings, or one string split as a shell splits it | Fleet's documentation gives each a sentence and no type |
| The debugger's words: the missing adapter, the install link and its toasts, the refusals of a row, the attach check's, a missing node's ("js-debug runs on Node.js: install it, or choose a Node.js toolchain") | WEEP's words | `weep-dap/src/adapters.rs`, `js.rs`, `server.rs`, `crates/weep/src/js_debug.rs`, `workspace/debug.rs` |

## The web pack, step 7: the frameworks (base lane, 2026-12-09)

Nothing of Fleet was measured by the base lane; every value below is WEEP's own until a lane
measures Fleet (`docs/web/frameworks.md`).

| What | Value | Where, and why |
|---|---|---|
| The components' names | "Vue", "Svelte", "Astro" | `weep-lang/src/table.rs`; Fleet's status bar not looked at |
| The components' colours | HTML's keys for the markup; Vue's `{{ }}` and Svelte's and Astro's braces `punctuation`, Svelte's block words `keyword`, Vue's directives `attributeName.html` | `weep-syntax/src/{vue,svelte,astro}.rs`; Fleet's not compared |
| The components' icons | `weep/file-vue` (a V), `weep/file-svelte` (an S curve), `weep/file-astro` (an A), outline letters on the 16 grid with 1 px strokes; in the tui skin `V` green, `S` red, `A` yellow | WEEP's own drawings; Fleet's pictures are not usable |
| How much of a style sheet Tailwind's marker reads | 64 KB (`Text::HEAD`) | The owner's decision 2 |
| A marker's and the plugins' answers | the index part of a marker by row, read off the main thread once an index and again on a save of a style sheet it reads; the folder part (a manifest's dependencies) by row and folder until a manifest is saved or the index is built again; the plugins until the index is built again | `workspace/smart/frameworks.rs` (the review) |
| A script file's unsaved text told to Svelte's server | 300 ms after the last edit (`TOLD_AFTER`) | `workspace/smart/frameworks.rs`; measured cost per keystroke in `docs/web/svelte.md` (a 5,000-line file: 337 KB, 0.7 ms of WEEP, about 3.5 ms of the server's CPU) |
| A server stopped because its reason went away (its marker, the last file of its languages) | `shutdown`, `exit` on its answer, killed after 5 s (`STOP_GRACE`) | `workspace/smart/frameworks.rs`; Tailwind's exited by itself with code 0 under `xprobe.py` |
| Tailwind's server missing | information, once on this machine (`optional`), not an error | `weep-lang/src/table.rs`; it only joins other languages' files (the review) |
| Several servers' completion | gathered, a server that has not answered after 1.5 s left out (`CODE_ACTIONS_WAIT`) when another found something; since the review an empty early answer waits for the others, up to 20 s | `workspace/smart.rs`, as the code actions |
| Volar's dead proxy | `http://127.0.0.1:9` | `weep-lang/src/table.rs`'s `HTTP_SECTION` (decision 3) |
| A relaying server without vtsls, a server without a TypeScript | "Vue needs vtsls as the TypeScript server, which loads its plugin; it was not started", "Astro needs TypeScript 6 or older: …", information once a session | WEEP's words, `workspace/smart/frameworks.rs` |
| A colour item's swatch in the completion popup (the Tailwind lane) | a square of `completion_icon` in the disc's place, `popup_row_radius` corners, a 1 px `text_tertiary` border, filled with the colour the item's documentation names; in the tui skin `■` in that colour | `editor/smart.rs`, `colour_of`; Fleet's popup not compared (its Tailwind plugin not run) |
| Colours asked again after a watched file's change (the Tailwind lane) | 1.5 s (`REBUILT_AFTER`) | `workspace/smart/frameworks.rs`; Tailwind's server rebuilt a version 4 project in about 0.5 s here and says nothing when done |
| Tailwind's `editor` section | Fleet's `editor.*` keys, `tabSize` 4 (Fleet's default) where the server's own default is 2 | `weep-lang/src/table.rs` |

### The Svelte lane (2026-12-09)

Nothing of Fleet measured either (`docs/web/svelte.md`); each value is WEEP's own.

| What | Value | Where, and why |
|---|---|---|
| A block's or a tag's word with its sigil (`{#if`, `{:else`, `{/each`, `{@html`), `as` | `keyword`; the braces `punctuation` | `weep-syntax/src/svelte.rs` |
| A component (`<Button>`, a capital first) and Svelte's own elements (`<svelte:head>`) | `tagName.custom.html`, as HTML's custom elements | The same |
| A snippet's name; the names a block binds (`as item, i`, `{:then v}`, `{:catch e}`, a snippet's parameters); a shorthand attribute (`{name}`, `{...rest}`) | `identifier.function.call` (the key a declaration paints as in WEEP's scripts too), `identifier.parameter`, `identifier.variable` | The same |
| A directive (`on:click`, `bind:value`, `class:x`, `use:x`) | `attributeName.html`, whole: the grammar has one node for it | The same |
| The `{…}` expressions' language | TypeScript in every component (TypeScript's grammar reads a script's JavaScript), each a quiet layer | Decision 9, measured (`docs/web/svelte.md`) |
| `isTrusted` | `true` | Decision 5: the server runs only with Smart Mode on |
| A script file's unsaved text to Svelte's server | the whole text, once a buffer version | `workspace/smart/frameworks.rs`; VS Code's extension sends the edits |

### The Astro lane (2026-12-09)

Fleet has nothing of Astro; each value is WEEP's own reading (`docs/web/astro.md`).

| What | Value | Where, and why |
|---|---|---|
| A component's tag (`<Card>`, `<UI.Button>`: a capital or a dot) | `identifier.type` | `weep-syntax/src/astro.rs`; what a component of a TSX file paints as in WEEP |
| A directive (`client:`, `server:`, `set:`, `is:`, `class:`, `define:`, `transition:`) | `metadata` | `astro.rs`; an instruction to the compiler, the key of attributes and decorators |
| A template literal attribute value | `attributeValue.html`, its inside TSX's | `astro.rs` |
| The `{…}` expressions | TSX layers, one per piece around the elements inside, their syntax errors unsaid | `astro.rs`, `layers.rs`' `weep.fragment`; measured in `docs/web/astro.md` |
| Astro's server's two warnings | "Astro is in package.json but not installed: …", "Astro's formatter needs Prettier and its Astro plugin in the project: npm install --save-dev prettier prettier-plugin-astro", the server's level, once a session | WEEP's words, `weep-lang/src/table.rs`' `ASTRO_MESSAGES` |

### The Vue lane: a component's colours measured (Linux, `xprobe.py` display 240, scale 2, 2026-12-09)

Fleet 1.48 offline in Preview, its dark theme, a component with every kind of directive
(`docs/web/vue.md`, "Colours against Fleet"); WEEP the same component with no server. Each
token's most common glyph colour sampled in both shots (30 boxes) and read back to the
theme's keys.

| What | Fleet | WEEP | Where |
|---|---|---|---|
| A tag, a component's tag (`MyButton`) | `tagName.html` | the same | `markup.rs` (HTML's) |
| A directive's name, argument, `@`, `#`, modifiers (`v-if`, `:label`'s `label`, `@click.stop`, `#footer`, `v-model.trim`, `[attr]`) | `attributeName.html` | the same | `weep-syntax/src/vue.rs` |
| `:` of a directive | text (`punctuation`'s colour) | `punctuation` | `vue.rs` |
| A directive's quotes | `attributeValue.html` | the same | `markup.rs` |
| A directive's value | script colours (`identifier.function.call` for a call, `number`, `keyword` for `in`, identifiers as text) | the same, a TypeScript layer | `vue.rs`'s injection |
| `{{ }}` and the text inside | text | `punctuation`, the text unpainted | `vue.rs` |
| `v-bind` of `v-bind:[attr]` | `metadata` (green) | `attributeName.html` | not followed: one sample, its rule unknown |
| `&amp;` in the template | `entityReference.html` | text | the grammar has no entity node in a template |

### Step 7's review: requests and settings (2026-12-09)

Nothing of Fleet measured (Fleet has no Vue server beside a TypeScript one to compare with);
each value is WEEP's own.

| What | Value | Where, and why |
|---|---|---|
| Find usages asked of several servers | every server waited for; once 1.5 s is over (`CODE_ACTIONS_WAIT`) what was found is shown and each later answer that finds something grows the list; given up at 20 s (`ASKED_WAIT`) | `workspace/smart.rs`' `Patient`. The review's trace: Vue's server answers `[]` at once, vtsls (loading its project) seconds later; the 1.5 s wait handed the empty answer over and said "No usages found" |
| What find usages says when given up with nothing found | "&lt;server&gt; did not answer" (the servers still out, by their row's name: "TypeScript did not answer"), information; "No usages found" only when every server answered | WEEP's words, `find_usages_at_caret` |
| Several servers' completion and code actions | at 1.5 s what arrived, if any found something; else the first answer that does, or all once all are in; at 20 s whatever arrived | `Gather`; an empty answer that came first no longer wins over one still out |
| Answered when a server exits | formatting, references, completion, code actions and a relayed `tsserver/request` (as `null` to the relaying server) | `replies_when_gone`; the others are dropped as before |
| The proxy in a Volar server's environment | `HTTP_PROXY`, `HTTPS_PROXY`, `http_proxy`, `https_proxy` set to the `http` section's proxy (the dead one unless the user's own downloads are on, or the user's own), `NO_PROXY` and `no_proxy` removed | `ServerCommand::set_proxy_env`; request-light 0.7.0 reads the first two pairs while Volar's `http` settings have not come, and no `NO_PROXY` |

## Keyboard navigation (M13; Linux, `xprobe.py` display 87, scale 2, 2026-12-09)

Fleet 1.48 offline in Preview (Smart Mode off), on the fixture and a scratch `kbd.txt`; each
chord driven by xdotool. The screenshots were kept outside the repository.

**The rule that sorts everything.** Fleet's keymap has no context conditions: no row of
`fleet.json` has a `when`. The focused component decides which of the ids sharing a chord it
reads: Space is `select` in a list and `toggle` on a check box; Ctrl+Enter is `confirm-dialog` in
a dialog, `open-in-tab` in Goto and `insert-new-line-below` in the editor; Ctrl+Down is
`navigate/edit` in a list and `editor/move-caret-to-next-symbol` in the editor. WEEP binds such
ids in each component's own key context (`keymap.rs`, `component_bindings`), so a user's keymap
that moves an id moves it everywhere.

| | Fleet | WEEP |
| --- | --- | --- |
| `focus-next` / `focus-prev` (Tab / Shift+Tab) | within the focused component only (a dialog, Goto, the find bar, one tool, Settings, the empty pane), always wrapping; never between the editor, panels, tab rows, toolbar or status bar; in the editor Tab indents | the same (`focus_cycle.rs`) |
| Panels | Alt+1/2/3: unfocused open panel → focus; focused → hide; hidden → show and focus. Ctrl+T, then Enter, focuses a tool. The toolbar's toggle buttons are not the keys: an open panel hides at once, focused or not (see "The toolbar's toggles and icons") | the same (`panel_toggle`, its `by_button`) |
| Escape | the innermost thing first (the tree's typed query, a menu, the find bar even with a button focused), then the editor; from Goto, back to where Goto was opened | |
| Space | a dialog's check box toggles, a button presses; a Goto chip becomes the filter and the focus goes back to the field; the Git list stages or unstages; results tools preview and keep the focus | lists and stops (`list.rs`, `focus_cycle.rs`) |
| Enter, Shift+Enter, Ctrl+Enter, F4 | Enter opens (tree: the preview tab made permanent, editor focused; Git list: Changed Files focused); Shift+Enter opens in the other or a new right split; Ctrl+Enter confirms a dialog whatever has the focus (Cancel included: it deleted a folder in the probe) and turns Goto's results into a panel tool; F4 and Ctrl+Down open the file itself (Git: the file, not its diff; Goto stays open) | |
| `editor/move-caret-to-next-symbol` / `-previous-symbol` (Ctrl+Down/Up; Ctrl+Shift on macOS) | the Symbols tool's items: the caret on the name, at column 1 for an item without one (an `impl`, a heading); a JSON key, and its object or array value at the `{` or `[`, nothing inside an array; `use`, docs, attributes and locals skipped; no wrap; plain text never moves. Rust fixture from 1:1: 7:12, 8:9, 9:9, 10:9, 13:1, 14:12, 18:8, 24:4 | the same, tested on the fixture's text (`weep-syntax` `symbols::caret_stops`) |
| `editor/delete-backward-until-start-of-line` / `-forward-until-end-of-line` | macOS chords only (Cmd+Backspace; Cmd+Delete and Ctrl+K). To column 1 with the indentation, or to the line's end; at a line's edge the line break, joining as Backspace or Delete would; each caret on its own line, one undo; a selection ignored, the cut from its caret | the same (`weep-text`) |
| `files/next-compact-folder` / `-previous-compact-folder` (Alt+Right/Left in the tree) | an underline on one name of `outer / middle / inner`, starting on the innermost, no wrap, reset when the row is left; F2 renames that name alone; Enter, Left and Right act on the whole chain | the same |
| The tree's keys | Home and End the first and last rows; Left collapses or goes to the parent, Right expands then goes to the first child; typing opens a small query field at the tree's top right, fuzzy matches in amber, the first jumped to, Up and Down only between matches | the same; PageUp/PageDown by a view's rows less one (not seen in Fleet: its tree fitted) |
| `files.keyboardNavigation` | read only as `"Highlight"` with a capital H; the documented `"highlight"` is ignored. By default every arrow press previews the file; in Highlight mode a 1 px outline moves, Space selects and previews, Enter acts on the outlined row; Space does nothing by default | the same (WEEP read any casing before) |
| `show-context-menu` (Shift+F10, Menu) | opens by the row, nothing highlighted, the first Down to the first item, Up wraps, Right a submenu with its first item highlighted, Left closes; no type-to-jump | the editor's at the caret; the focused view's own: in progress |
| `showShortcuts` | the chord pill only for chords with a modifier, fading in over about 2.5 s | |
| `goto_panel.showShortcuts` | no visible effect, on or off | |
| `remove-tab` (Shift+Tab) | never seen acting: Shift+Tab was `focus-prev` wherever tried | the editor's outdent |

Not settled: some Tab stops show no ring in Fleet (one each in the Delete dialog, the empty pane
and the Git tool, two in Settings); Ctrl+Tab's "Switch Files" stayed open after a synthetic Ctrl
release (perhaps xdotool's timing; WEEP's closes on `xprobe.py`'s `keyup ctrl`, "Ctrl+Tab's Switch
Files" below); PageUp/PageDown on a tree taller than its view.

Tab orders seen (each wraps):

- Trust dialog: Trust and Open, the check box, Preview.
- Delete dialog: Delete, the close cross, a stop with no ring, Cancel.
- Empty pane: nothing visible, then the Go To, Actions and New File tiles, a stop with no ring; the tree is not in the cycle.
- Goto with a query: the field, the Files, Symbols and Symbols in File chips, the preview (a blue frame and a "Press Enter to focus Editor" badge; Enter there opened the item and closed Goto), the preview toggle, open in panel. The arrows still move the list from the preview.
- Find bar: the field, Previous, Next, Aa, W, .*, Close, the expand chevron (the bar's own frame goes on that stop).
- Git tool: the commit field (focused when the tool opens), the AI icon, options (a disabled Commit is skipped), the changed files, the header's check box, the chevron of the branch row, a stop with no ring.
- Settings: the search field, Plugins, the page tree, two stops with no ring, then each control of the page in order.

### Estimates (WEEP's own)

| | WEEP | how |
| --- | --- | --- |
| The tree's query field | 56 × 24 logical with its 1 px border, 5.5 inside on the left and right, 12 in from the tree's right and 9 below the root row's top, the UI font | from Fleet's shots at 200 %; its offset from the island not measured, so the last two may be off by the panel's inset |
| The tree's matched characters | `search.match.background` under `search.match.text` | Fleet's pixels (#5C4013 in dark) match that key over the panel; that Fleet reads it is a guess |
| The compact folder's underline | 1 px, `tree.compactFolder.selector.default` and `.focused` | about two device rows in Fleet's shot |
| A list's page | 10 rows (`list::PAGE`), the Tests tool's earlier value | Fleet's lists fitted their views |
| Focus rings | 1 px `border.focused` inside and 2 px `focusOutline` outside; on a ticked check box `checkbox.on.focusBorder` and `checkbox.on.focusOutline`; radii from the element's own metric | Fleet's rings seen, not measured |

## The vim plugin (M13; Linux, `xprobe.py` display 93, scale 2, 2026-12-09)

Fleet 1.48 ships it as `fleet.plugins.vim`; its log names IdeaVim's engine (`vim.engine` 0.0.61).
Its one key is `vimEmulationEnabled`, the Settings check box "Enable Vim emulation"
("Experimental version with limited features"); no action has "vim" in its name. Keys were sent
120 ms apart: at 25 ms a key after a mode change was read in the old mode (`waX` deleted a
character), the plugin logged errors and once left its command line stuck until a restart.

| | Fleet (dark theme) |
| --- | --- |
| The mode pill | the far right of the status bar, after the language item; nothing in the editor's corner. NORMAL, INSERT, VISUAL, V-LINE, SELECT. 69 × 20 logical whatever the word, the word centred, radius about 4; right edge 8 from the window's (flush with the editor island), 4 above the window's foot and 4 below the island; capitals 8.5 tall (about a 12 px font), heavier than the status bar's words. Normal `#333333`, insert and visual `#234939`, select `#55346A` |
| Not seen | REPLACE (`R` does nothing); where `vim.mode.cmdLine.*` and `vim.mode.replace.*` paint: the command line takes the whole status bar, with no pill |
| The recording tag | 32 × 20 logical, 2 left of the pill: `#742831`, a 12 record icon in `#EC5D6F`, the register in capitals (`qa` shows A) in `#FFD8DA`; padding 4, 4, 4 |
| The caret | normal: a whole cell, 8 × 22, not blinking; insert: a bar about 2 wide, blinking; visual: the selection and a block; operator pending: a block; `r` pending: an underline about 2 tall; select: a bar |
| Pending keys | just left of the caret position item (`d`, `"a`, `3`, `^W`) |
| What works | nearly every motion, operator with counts and text object (`it`, `ip`, `is` too); `v`, `V`, `gv`, `o`, `gh`; Ctrl+A and Ctrl+X; registers `"a "A "0 "1 "- "_ "+`; `qa`, `qA`, `@a`; local and upper-case marks; `:s` with `g`, `c` and `&`, ranges, `:d :y :m :t :> :j :sort :%norm :&&`, `:'<,'>`; Ctrl+W `s`, `v`, `w`, `c`, `o` in the editor; every command at every caret, the first Escape leaving insert with the carets kept and the second removing them; a drag or double click entering VISUAL |
| What does nothing or the wrong thing | `.`; `R`; counts on `i`, `a`, `o`, `@@`, `{n}@a`; `3J` joins four lines; no visual block (Ctrl+V is Fleet's paste); `g_ gm gj gJ gq g?? gi U & ".`, visual `J` and `r`, Return, Space and Backspace as motions, insert's Ctrl+U and Ctrl+O; Ctrl+D half a page, then a whole one; `:w :wq :q :e :sp :vs :g :reg :marks :set` and `gt` silently nothing (`:w` does not save); one Escape closes the completion popup and leaves insert at once |
| Ctrl chords in normal mode | vim's: D U F B E Y O R A X W and `[`. Fleet's: V (paste), S, P, N, L, K, T, Shift+V, Shift+K, Comma, Alt+Down. Neither visibly: J, G |
| Elsewhere | only editors are modal: `j` and `k` in the tree open its speed search |

WEEP's `weep-vim` takes the plugin's forms (the words, the pending keys, the tag's capital, the
carets' rule, the two Escapes, the Ctrl chords it takes) and Vim's behaviour wherever the plugin
does nothing or the wrong thing. Not found out: the light theme's look beyond its values,
`gd` and `==` with a server, the command line's history, whether a `.ideavimrc` is read, the
terminal and the Markdown preview under vim.

### Vim mode in WEEP: what was taken and what is estimated

| | WEEP | status |
| --- | --- | --- |
| The pill and the tag | 69 × 20 and 32 × 20 logical, the tag 2 left of the pill, its icon 12, padding 4; colours from the 21 `vim.*` keys, resolved from Fleet's extracted themes into the bundled ones | Fleet's measurements above |
| The pill's radius and words | radius 4; 12 px, medium weight | estimates (the weight lightened from bold after a side-by-side with Fleet's shot) |
| The gap before the pill or the tag | 7 | estimate |
| The command line | its text 6 from the left, the mono face at 12; `:reg` and `:marks` in a small box over the status bar until the next key; one-line messages in place of the breadcrumbs | WEEP's own form, estimate |
| The record icon | a ring round a dot in `text.dangerous` | WEEP's own drawing: the expui set has no record icon |
| Ctrl+D and Ctrl+U in a list | half of the list's 10-row page | estimate |
| Completion and Escape | the first Escape closes the popup, the second leaves insert | WEEP's own: Fleet's plugin does both with one |

## The keyboard milestone's closing pass (Linux, `xprobe.py`, 2026-12-09)

The quiet test, vim off: `quiet.py` on 46 scenes (all but `web-markup`), 335 shots a build, 1eeb885
against the milestone's tip, under strace. `compare.py` gave both builds the same verdict on
every shot, and both started the same programs (`rustup` showing at random in one or the other,
as before). Of 75 shots whose pixels differ, every one was accounted for: Alt+1/2/3 focusing an
open panel before hiding it (`panels`, `splitters`, `tab-drag`; Fleet's own `panels-left-min`
now agrees), Git and History focusing their fields, the Settings rows for vim, the new "Close
Tool Tab" in Actions, the editor tab kept drawn as focused under the inline usages (as Fleet's
shot shows), and the harness's noise (paths, timings, toasts, the caret's blink).

Seen on screen in both skins: completion's two Escapes with rust-analyzer; Enter between braces
the same with vim on and off; the symbol moves on Fleet's line; key scrolling in Run output, the
Markdown preview and Memory; `j`, `k`, Ctrl+D and Ctrl+U in an 80-file tree and the TODO tool;
Tab in the Search tool with vim on; vim keys in Goto's field and in Search's results; the Escape
chain; Ctrl+W `h` into the Files tree and `l` back. Fixed on the way: the selected row left one
below the view in the TODO and Search tools (older than the milestone), and the Search tool's
Tab in the tui skin.

Left: with vim on, Ctrl+R is vim's redo (as in Fleet's plugin), so the Run & Debug popup has no
chord from the editor; Fleet's ringless Tab stops not copied.

Found after the pass (2026-12-09): ~~the first Alt+P after opening a file
through Goto or Ctrl+O is lost~~ (no bug of its own: the file, `longdoc.md`, was made while WEEP
ran, so Goto found nothing, Enter left Goto open and Alt+P went to its field; through Ctrl+O the
file opened with its preview shown, as Fleet's does, and Alt+P hid it, which read as nothing
happening; seen again in both skins: Alt+P acts on the first press after either open, with vim on
and off, 150 ms after Enter too, and Ctrl+F right after a Goto open);
~~files created while WEEP runs did not show in the tree or Goto~~ (never built, not a regression:
v0.4.2 and 1eeb885 read the folders only when WEEP itself created, renamed or deleted a file.
Now the disk poll looks at the folders the index walked and the folders the tree has open,
`weep_search::watch` and `workspace/folders.rs`: a `stat` each, a listing only where the time
moved, and the names decide, so content writes and saves through a rename do nothing. A change
in the index's folders is `files_changed`, one only in a tree folder the index skips, as a
git-ignored `big/`, reloads the tree. Seen in both skins: a file, a new folder two deep, a hidden
folder's file (in Goto too), a file in an opened git-ignored folder (in the tree, not Goto), a
delete and a rename, each within the poll's second. WEEP's own estimates: a folder whose time is
younger than 2 s (`watch::SETTLE`, FAT's tick) is listed on every look, and a look that took
longer than 100 ms waits ten times as long before the next (`next_look`)). Its review's
findings, fixed the same day: a build writing into an output folder the index walked (outside
a repository `.gitignore` was not read, so `target/` was) made every look a `files_changed`,
a full walk about once a second, and walks overlapped; two overlapping walks could end out of
order, the older index winning while the newer stamps stayed, a created file then missing for
good. Now one walk runs at a time and one asked for meanwhile runs after it (`folders.rs`,
`Walks`, as `refresh_git` does); a walk's stamps replace the index's folders only with its own
index, a look a walk started during is dropped (the walk's stamps stand and the next look finds
what it missed), and no look starts while a walk runs, so WEEP's own create, rename or delete is
not seen again as another program's; the walk's time and the tree's reload count in
`next_look` too. A folder holding a `CACHEDIR.TAG` (`watch::CACHE_TAG`; cargo's `target/` has
one) is not watched by the index or the tree, nor anything below it; it is still indexed and
shown, read again on the next walk or reload. `.gitignore` is honoured outside a repository too
(`require_git(false)`): nothing here records what Fleet does there, and the local history's
walk already did so; a folder not yet a repository names its build output in it all the same.
Measured on a scratch workspace of 20,026 folders (20,011 files, ext4 on NVMe, release build):
a walk 530–630 ms; a look at the 20,022 folders stamped 44 ms (median of 15, max 48 ms, a
`stat` each), so the poll stays at a second; a loop writing, renaming and deleting in
`target/` ten times a second gave 0 reports in 15 looks with the tag, and 9 in 10 without it.
WEEP itself under `xprobe.py` (display 260): 0.88 s of CPU in 20 s idle, 1.10 s in 25 s while
the loop wrote into the tagged `target/` (no refreshes: the looks alone), and 5.0 s in 25 s with
the tag removed, the walks then paced about 6 s apart instead of each second; a file created at
the root from outside showed in the tree and in Goto within 3 s.

Found after the pass, the frame rate counter's regular dips (2026-12-09; the owner's shot of
`weep.showFrameRate` on a build of this tip: yellow dips at a steady period, `max` 12 ms). Not
the watcher. Measured under `xprobe.py` (displays 306–309) with main-thread timing on a
generated copy of this checkout's shape: the sources, and every `target*` folder as empty files
of the same names, `CACHEDIR.TAG` where it is (39,610 folders; the index 277,927 files, the
looks 8,502 folders; `target-lane-a`, `-b` and `target-vim` have no tag and, like the tagged
`target-*` folders, are not git-ignored: only `/target` is). The disk poll's fifth-second git
refresh read `git status --untracked-files=all`, every file of the untracked build folders,
277,123 entries (28.8 MB of output, 1.0 s, off the main thread), then compared the new map
with the tree's and freed one on the main thread: 194–228 ms every 5 s, the frame gaps
(198–233 ms) at the same instants, and the Git tool's own refresh 0.6 s later freed its old
277,000 entries there too (24–30 ms). Frames themselves stayed short, so the dips were frames
not drawn while the main thread was busy, as guessed. The owner's period reads as 5 s too: the
owner's counter is 1.5 times this run's (its text's width), so its dips 147 px apart are
about 19 samples. The rest stayed small: a look 20–27 ms on its thread and under 2 ms on the
main one, reporting no change while nothing wrote; `check_disk`, the settings look and the
database store's look under 2 ms each. Two more passes over every file were found on the way,
run after each walk: the tools' reading of a new index (the languages present 607–618 ms, the
build tools' manifests 96–100 ms, the database files 62–64 ms; 770–785 ms in all) and, with
Smart Mode on, the frameworks' languages present when the markers' answer landed (650 ms, 1.4 s
after the walk). A build writing into an untagged untracked folder made a look report a change
every 13–14 s (the 1.2 s walk sets the pace), each such walk then holding the window 650 ms
or more. Now the refresh compares the statuses with the tree's (shared, `Arc`) on its own
thread and hands nothing over when they are the same; replaced maps, the Git tool's old entries
and the old index are freed off the main thread; the walk's thread also reads the languages
present, the manifests, the database files and the frameworks' languages; and
`weep_lang::present` looks a path's language up once instead of once a row. After, on the same
tree: no frame gap of 30 ms or more in 60 s still nor in 20 s of a loop writing into
`target-lane-a` (each walk's main-thread part 2–3 ms; 55 ms the first, at startup), the graph
level. A slow frame of 90–100 ms every 10.5 s in both builds is the probe's own shot
(ImageMagick's `import` of the root window every 10 s): it did not come in a run without shots.
No new constant. Left: the two `git status` runs every 5 s still cost about a second of CPU
each on their threads in such a tree.

Done after the pass (2026-12-09, seen in both skins under `xprobe.py`): the tui skin's Settings
page walks by Tab in the Fleet skin's order (the search field, the page list, every check box,
drop-down and field), the page scrolled by rows to the control reached, Shift+Tab from the
field going round to the page's last control; a stop Tab reaches inside a scrolled region is
brought into view once, in `focus_cycle.rs` for every view that marks its region (Settings,
the Git tool's Pull & Push block, the Changed Files cards, the Notifications list), and the
window is drawn once more after a Tab, so a component's frame lights for a stop that was out
of view; the Git tool's list in the tui skin shows its cursor on the first file while nothing
is selected; Memory's Home brings the address's row to the top in both skins (it went to the
top of the rows loaded round the address);
Parallel Stacks with nine threads (a fixture of eight workers parked at depths 0 to 7 under
lldb-dap) scrolled by Up, Down, Home and End in both skins with no change needed (the page keys not tried:
xprobe has no name for them).

## The toolbar's toggles and icons (Linux, `xprobe.py` displays 210 and 211, scale 2, 2026-12-09)

Fleet 1.48 offline in Preview on the fixture, 1280 x 800, after the owner's report that a
toggle button's first click on an open panel focused it (its tab lit) instead of hiding it.

| | Fleet | WEEP |
| --- | --- | --- |
| A click on the left toggle, the Files panel open and the editor focused | the panel hides at once; the editor keeps the focus | before: the panel took the focus and stayed (the keys' rule, Alt+1, shared by the buttons); now the same as Fleet's, in both skins |
| A second click | the panel shows with its Files tab focused | the same |
| A third click (the panel focused) | the panel hides, the editor takes the focus | the same |

Ink of the toolbar's icons, logical px (x and y ranges at 2 device px each):

| | Fleet | WEEP before | WEEP after |
| --- | --- | --- | --- |
| Logo | 9-25 x 10-26, 16 x 16, centre 17, 18 (Fleet's own picture) | Noto's face as a one-colour outline, 7.5-28.5 x 7.5-28.5 (21) | Noto's face in colour, 9-25 x 10.5-25.5 (`LOGO_SIZE` 16, `LOGO_INSET_RIGHT` 2: centre 17) |
| Main menu | 43-57 x 12-24 (three lines 14 wide, 12 apart top to bottom) | 44-56 x 13-22 (expui `general/menu`) | 43-57 x 12-24 (WEEP's own `weep/menu`) |
| Panel toggles | 75-89, 107-121, 139-153 x 11-25 | the same | the same |
| Separator | 168-169 x 8-28 (20 tall) | 10-26 (16) | 8-28 (`TOOLBAR_SEPARATOR_HEIGHT` 20) |
| Tools grid | three columns of dots 2.5-3 wide, 185-197 x 12-24 | dots 2 wide | dots 2.5 wide, 185-197 x 12-24 |
| Collaborate | 216-231 x 12-24 | 216-230.5 x 12-24.5 | the same |
| Search | 14 x 14, 1-15 in its 16 px box | 12 x 12 (expui `general/search`) | 14 x 14 (WEEP's own `weep/search`) |
| Lightning, run, bell, settings | 12 x 15, 12 x 14, 13 x 14, 13 x 15, each centred at 18 | 13 x 16 (on: WEEP's filled one), 11.5 x 14, 13 x 15 centred at 18.5, 14 x 14 | unchanged: the bell (expui `toolwindows/notifications`) sits 0.5 low, one device px; the settings gear is a different picture from Fleet's |

The logo is Noto Emoji's U+1F972 (`crates/weep/assets/icons/noto`): `logo-toolbar.svg` is
Noto's own drawing, unmodified (the owner's choice, 2026-12-10; it was `logo-small.svg`, the
face simplified for 16-24 px, before), with its view framed to the face, so it fills the 16 px
box as Fleet's logo does. gpui's `svg` paints one colour, so the
logo goes through `img` (resvg at twice the file's 16 px). The upstream file was checked
again against googlefonts/noto-emoji v2.034 (`svg/emoji_u1f972.svg` byte for byte, its
`svg/LICENSE` Apache-2.0). The application icons were already that colour face (rendered by
`tools/icons/make_icons.py` from `emoji_u1f972.svg` and `logo-small.svg`): not regenerated.
The tui skin's bar has no logo (`docs/tui-skin.md`), unchanged. Estimates: none; the logo's
own drawing differs from Fleet's, so only its box and centre are Fleet's.

## A panel's gap dragged past its minimum (Linux, `xprobe.py` displays 221 and 222, scale 2, 2026-12-09)

The owner's report: "When dragging the edge of a panel to collapse, in Fleet the panel will stop
at the smallest position momentarily while the user's mouse continues to move." Fleet 1.48 at
1280 x 800, no zoom, the fixture's workspace; the gap pressed and the pointer moved with
`xdotool` on the probe's display (a script over `xprobe.py`'s own `Run`: `mousedown`, then
`mousemove` in steps of 1 to 10 px with 0.05 to 0.6 s between them, `mouseup`), and after each
step one row (or column) of the window read back with `import` and run-length coded, so the
island's edge, the gap and the resize line's colour read to half a pixel. Sizes below are the
size the pointer asks for: the pointer less half the gap and the window's margin (left), the
window less its margin and the pointer plus half the gap (right), the islands' bottom less the
pointer plus half the gap (bottom).

| What | Fleet | WEEP |
| --- | --- | --- |
| left panel, dragged in 4 px steps every 0.45 s | the edge follows the pointer down to 200 (island 8-208, pointer 212), stays there while the pointer goes on for 100 px and 9.5 s (pointer 208 to 112), and collapses at 108 | `tiling::panel_drag`: the same |
| the hold's line | the panel holds while the pointer asks for 100 (pointer 112), and collapses at 98 (110); at 99 (111) it flickers, collapsing and reopening while the pointer rests, frame after frame (the slide's own layout feeding back, as it seems) | holds at 100, collapses under it, no flicker (the pointer reads half a pixel in under gpui, so the right panel goes at 1168 where Fleet's held: within one device pixel) |
| right panel | minimum 200 (island 1072-1272); held through pointer 1168 (100), collapsed at 1170 (98) | the same |
| bottom panel | minimum **200** (island 572-772, pointer 568); held through 665 (103), collapsed by 670 (98) | the same; `PANEL_MIN_HEIGHT` was 100 (an estimate) → 200 |
| a distance or a time | a distance: a pointer resting in the hold zone for 1 to 10 s changes nothing, and a single jump of the pointer to far past the line (212 to 60 in one motion) collapses at once | the same (`PANEL_COLLAPSE_SIZE` 100: half the minimum on every side, which of the two Fleet means is not told apart) |
| dragged back out before the release | a collapsed panel reopens at its minimum (200) when the pointer asks for 100 again, the same line both ways (the edge read 8-10, 8-122, 8-180 on the way: the drawer slides open), then follows the pointer past 200 | the same, with the drawer's slide (`follow_drawers`) |
| released in the hold zone | the panel stays at its minimum | the same |
| the resize line | pressed (`#0870e4`) in the gap through the whole drag, held at the panel's edge while the pointer is away in the hold zone; once collapsed, at the window's edge (3.5-5.5, bottom 775.5-777.5); back in the reopened gap after; dimmed to hover (`#08284b`) on release | the line lost its press when the panel collapsed and reopened (a new element) → `ResizeLine::held` keeps the gap's line and the edge's line pressed for the whole drag of that side (`splitter_dragged`) |
| editor splits | no hold and no collapse: the left split stopped at 75 wide (304-379) with the pointer on to 310 | unchanged: WEEP's splits stop at `SPLIT_MIN` 73 (an estimate; this reads 75, left for a pass of its own) |
| a quirk, not followed | from the window's edge, a single jump of the pointer to 300 opened the panel, and the release then shut it again; with steps between, the release kept it open | not followed |

The tui skin counts the hold zone in cells: the panel holds at its minimum's whole columns (rows)
and collapses when the gap's column asks for fewer than `PANEL_COLLAPSE_SIZE`'s whole cells
(`docs/tui-skin.md`, "Window and islands"). Shots: Fleet's left panel held with the pointer at
130 and collapsed with the pointer held at 100; WEEP's the same in both skins (the lane's scratch
folder).

## Reset to default (Linux, `xprobe.py` display 231, scale 2, 2026-12-09)

Fleet 1.48 offline in Preview, the Settings tab (Ctrl+Comma) on the fixture, dark theme. The
user's `settings.json` set `autoSave` `"Off"` (drop-down), `editor.fontSize` 15 (number field),
`editor.softWrapEnabled` and `vimEmulationEnabled` true (check boxes) and `editor.guides` `[100]`
(a list: an "Edit in settings.json" row); the workspace's `.fleet/settings.json` set `autoSave`
`"AfterDelay"`, `editor.showIndentGuides` false and `editor.lineSpacing` 2.0. The pointer was
moved by xdotool, and a step read the files after each click. Logical px; the card's left edge
is 690.

| | Fleet |
| --- | --- |
| a changed row, not hovered | the modified bar alone (2 × 24 at the card's left edge, `settings.modified.indicator`); nothing else |
| which rows are marked | those whose value **differs from Fleet's default**: `autoSave` written back as `"OnFocus"` stays in the file and is unmarked. In the workspace scope, the workspace file's own value against Fleet's default (the user's `"Off"` played no part) |
| the control | a ghost button left of the card, outside it: a 16 × 16 box at 668–684 (its right edge 6 before the card's edge), centred on the row's control line (407–423 on a row whose control is 403–427); a check box row's on its check line, not the description. Its icon a circular arrow turning back with a corner for its head (ink 11.5 px, 2.5–14 × 1.5–13 in the box) in `#E0E1E4` (`icon.primary`, also `ghostButton.off.text.default`); under the pointer the box fills `#2C2D2F` on `#18191B`, `ghostButton.off.background.hovered` (`#FFFFFF16`), corners about 2 |
| the hover zone | the row's label and control at the control's height (24) plus the button: shown at x 668–1140 and y 404–426 on a row at 415, not at 660 (in the gap), 1146 (right of the control, inside the card's padding), y 402 or 428 (the row's 40 px pitch outside the control), nor over an unmodified row |
| the tooltip | "Reset to default: " and the default as the row shows it: "Reset to default: On focus change" (drop-down: the option's label), "Reset to default: false" (check box), "Reset to default: 13.0" (number), "Reset to default: []" (list row); 16 below the pointer and at its x, Fleet's usual tooltip. It needs pointer motion over the button (a jump onto it and no motion showed none) |
| a click | writes **the default into the scope's own file, the key kept in its place**: `"autoSave": "OnFocus"`, `"editor.fontSize": 13.0`, `"editor.guides": []`; the rest of the file's text, a `//` comment and the keys' order included, unchanged. In the workspace scope it wrote Fleet's default (`"OnFocus"`) into `.fleet/settings.json`, not the user's `"Off"`; the row then shows "On focus change", unmarked. The bar goes at once; the button with it |
| keyboard | not reachable: Tab walks Theme, Zoom, Keymap, the keymap's pencil, Auto save, Enable Vim emulation, … with no stop for the button, and the button does not show while the row's control has the focus |
| a default that depends on the platform | not seen (no such row was changed) |

WEEP (`weep_settings::reset`, tested plain functions; `settings_view.rs`):

| | WEEP | status |
| --- | --- | --- |
| the mark | while the scope's value differs from the default (`reset::modified`, judged by `reset::marked`; numbers by value, so 13 is 13.0): the user's merged value (WEEP's file over Fleet's) in Global, the workspace file's own in the workspace scope. Before, it was "WEEP's file sets the key" | Fleet's rule |
| the mark of a key WEEP cannot write a default for, Global | judged by **WEEP's own file alone** (`Settings::own_value`): a reset takes the key out of WEEP's file, and a value Fleet's own file gives it then applies again; WEEP never writes Fleet's file and has no default to cover it with, so judged by the merged value the row stayed marked and the button did nothing (the review's probe: `files.exclude` set in both files). A value from Fleet's file alone is unmarked. Where Fleet's file sets the key the tooltip says so: "Reset to the value in Fleet's settings.json" (`reset::TOOLTIP_TO_FLEETS`). A key with a default to write needs no such rule: the default written into WEEP's file wins over Fleet's, so a reset leaves it unmarked whatever Fleet's file says. Tested before and after a reload and a fresh load (`reset.rs`) | WEEP's own (Fleet has one file) |
| the button | `SETTINGS_RESET_BOX` 16, `SETTINGS_RESET_GAP` 6, centred on the 40 px row (a check box row's first line); `ghostButton.off.background.hovered` / `.pressed`, the icon in `icon.primary` | measured; `SETTINGS_RESET_RADIUS` 2 an estimate (read off a corner's anti-aliasing) |
| the icon | `weep/reset`: WEEP's own drawing of the same idea (a ring of radius 5.3 turning back, an L for its head); the expui set's `general/reset` is a hooked arrow, `run/restart` turns the other way | WEEP's own |
| the hover zone | the label and the control at the control's height (a check box row: its check line), plus the button | Fleet's |
| the tooltip | "Reset to default: " and the drop-down's option label, else the default's JSON (`13.0`, `false`, `[]`); "Reset to default" alone where none can be named | Fleet's words |
| a click | the default written into the scope's file by the existing writers (`settings::set_value`, `set_workspace_value`): Global into WEEP's file, which wins over Fleet's, so the default applies whatever Fleet's file says; Fleet's file is never written. The writers re-serialise the file, so a comment in it is not kept (Fleet's is) | Fleet's behaviour, the comments aside |
| a default WEEP cannot write | a row whose schema default is `null` (unknown: the links but `editor.guides`, `terminal.caretShape`'s "Same as in the editor") and `terminal.profile.default` (the first shell found; the page's `pwsh` is Windows') take the key **out** of the scope's file (`Reset::Remove`; `Settings::unset`, Fleet's file's value then applies again); the tooltip names no value for them but a drop-down's label | WEEP's own; Fleet's form not seen |
| keyboard | the button is a Tab stop just before its row's control (only on a modified row), with the focus ring, in both skins (the tui's mark through `tui_stops`); Enter or Space resets and the focus goes to the stop after the button: the row's control, or on a link row (no stop of its own) the next row's stop; it shows while it or the row's control has the focus | WEEP's own (Fleet's has no stop) |
| scope routing | `reset::apply_global` (WEEP's file: `set` or `unset`) and `reset::apply_workspace` (`.fleet/settings.json`: Fleet's default or the key out), tested plain functions the app calls | WEEP's |
| `editor.guides`'s default | `[]` (the tooltip's), was `null` | measured |

Seen in WEEP on display 232 (scratch config, the same keys): the button's box at 1336–1368 device
px against Fleet's 1336–1368, centred on the row, its fill `#2C2D2F` and icon `#E0E1E4` as
Fleet's; "Reset to default: On focus change" under the pointer; a click wrote `"autoSave":
"OnFocus"` into WEEP's file (Global) and into `.fleet/settings.json` (workspace, the user's
`"Off"` left alone), the mark and button gone; Tab from the list reached the button (ringed)
and then the Font size field, Shift+Tab and Enter wrote `13.0` and left the focus in the field,
which shows `13.0`. In the tui skin `↩` replaced `●` under the pointer, a click reset, Tab
from the search field reached `Default profile`'s mark and Enter took `terminal.profile.default`
out of WEEP's file. Left: in a pane too narrow for the page list (`list_shown` false) the
button sits in the column's 6 px inset and is cut off by the pane; the button's pressed colour
is `ghostButton.off.background.pressed`, not seen in Fleet.

## A window too small for its islands (Linux, a screencast of Fleet 1.48, scale 2, 2026-12-09)

The owner's screencast: Fleet's window with the left, bottom and right panels open (empty), its
bottom-right corner dragged in until the window would go no smaller; the frames read at 8 a
second, a row and a column of each run-length coded (device px; logical = half).

| | Fleet | WEEP |
| --- | --- | --- |
| narrowing, first | the editor region shrinks (686 → 387) while both panels keep their widths | the same (`render_fleet_area`: the editor grows from nothing and holds its least size) |
| the editor's least width | **194** (the island held at 387 device px from then on) | `EDITOR_MIN_WIDTH` 194 (measured) |
| then | the right panel shrinks, its text wrapping again, to about its minimum (between 168 and 245: the text stopped wrapping again there; WEEP takes `PANEL_MIN_WIDTH` 200), then is cut off at the window's edge, keeping its width, until it is gone | the same: the editor and the right panel are one box that holds the editor's least width and the right gap, and cuts off the rest |
| then | only once the right panel is gone, the left panel shrinks, to **200** (433 → 200: `PANEL_MIN_WIDTH`, as its gap's hold) | the same |
| then | the editor, held at its least width, is cut at the window's edge, **with no right margin**: what is cut runs to the window's edge (the owner's screenshot of Fleet at its least width); the window stopped at **352** wide | the same: the window's right margin is the editor-and-right-panel box's own padding, so what overflows runs into it; `WINDOW_MIN_WIDTH` 352 (was 480, never measured), or more when the toolbar's kept buttons and right group need it at the zoom the window opens with (`toolbar::least_window_width`; gpui sets a window's least size only at its creation, and on X11 passes it as device pixels, so at scale 2 the window manager is told half of it: seen on `xprobe.py`, gpui's, not changed); `WINDOW_MIN_HEIGHT` 320 kept |
| lowering | the editor region shrinks (441 → 274 device px) while the bottom panel keeps its height, then the editor holds at **137** and the bottom panel gives way (shrinks, then is cut off at the status bar) | `EDITOR_MIN_HEIGHT` 137 (measured); the same order |
| widening again | not in the screencast | each column back to its own size in the reverse order (the panels' sizes are not changed by a squeeze) |
| a panel's gap dragged outward | not measured | stops where the editor reaches its least size and never pushes the other panel out (`tiling::panel_drag_max`; WEEP's own rule, estimate) |
| the toolbar's title | stays centred on the window and is truncated with an ellipsis ("Fleet demoing window resizi…", "Fleet demo…", "F…"), then dropped; it never overlaps the buttons, which keep their places, the rightmost cut off at the window's edge once the window is narrower than both groups | the title gets the room symmetric about the window's centre: twice the lesser distance from the centre to the left group's end or the right group's start, less `TOOLBAR_GAP` (4) before each group and the name button's `WORKSPACE_NAME_PAD` (6) at each end (`toolbar.rs`, `title_room`); the groups' extents come from the metrics |
| the left group | a second screencast (the toolbar alone, the window narrowed to its least): once the title is gone, the room between the last left button and Smart Mode shrinks freely to 50 icon to icon (38 box to box); below that the last button and the room shrink together, half each, the button sliding left until its icon nearly touches the one before (pressed in by 12: its 28 box down to its 16 icon), then it goes: Collaborate, then Tools, the separator going with it, then the right panel's toggle presses in (7 at the window's least width) | the same (`toolbar.rs`, `left_fit`; `TOOLBAR_GROUPS_GAP` 38, measured): the pressed button's box moves left over the gap before it; the right group never moves. Only Tools, Collaborate and the separator go: the logo, the main menu and the panel toggles always show and are never pressed in, and the right group always shows whole (the owner's ask, 2026-12-10, a deviation from Fleet, which presses the right panel's toggle in): the window's least width is what they need, `least_window_width` (324 at zoom 1 on Linux, so Fleet's 352 holds; on Windows with the caption buttons more), and should a zoom raised later need more (gpui cannot change a window's least size once it is open), whole buttons go on giving way: the panel toggles from the end, then Smart Mode, Run & Debug, Search and the bell, while the logo, the main menu and Settings stay (`squeeze`; the owner's order, 2026-12-10; seen at 300 % from 1000 wide down to 352 on `xprobe.py`) |
| the title with a branch | Fleet's branch name truncated before the name went (`weep ⤵ …n`, `we… ⤵ …`, `⤵…`, then the icon alone) | estimate (`fit_title`): the name truncates first, down to one character and "…", then the branch label likewise, then the tag is dropped and the name takes the room again; below one character and "…" no title is drawn |

WEEP seen on `xprobe.py` (display 87, scale 2) at widths 1280 to 480 and heights 800 to 320 with
the three panels open: the order above, and every column back at its size at 1280 x 800. The
tui skin keeps its own order (`tui_geometry`: the right panel first, then the left, the editor
at least 12 columns).

## Zoom by the wheel (WEEP's own; Linux, `xprobe.py` display 88, scale 2, 2026-12-10)

Fleet 1.48 has no wheel zoom and no zoom of one split or terminal, only `zoomLevel` and its
`zoom-*` actions (`docs/weep-ids.md`, "Zoom by the wheel"), so nothing here is measured: every
value is an estimate. The indicator is a popup card centred in the window (`popup.background`,
`popup.border`, the tooltip's shadow): the toolbar's 28 px ghost buttons 4 apart for minus and
plus, 4 of padding (`ZOOM_INDICATOR_PAD`), the label ("Editor", "Terminal", "Window") and
"Reset all" 8 in (`ZOOM_INDICATOR_LABEL_PAD`), the percentage in a box 44 wide
(`ZOOM_INDICATOR_PERCENT_WIDTH`) so the card keeps its width, the toolbar's separator before
"Reset all". It stays 1.5 s after the last change (the `showShortcuts` hint's time), longer while
the pointer is on it, and the wheel over it goes on zooming what it shows. A split's or a
terminal's zoom runs 50 % to 800 % in steps of 10 %; the window's 70 % to 300 % (Fleet documents
2.0 as `zoomLevel`'s top; raised to 3.0 at the owner's ask, 2026-12-10). A
notch is one step whatever lines gpui gives it (3 on Linux, one event a notch, seen in WEEP's log
under Xvfb); a touchpad's lines short of one count by 3 a step, its pixels by 40. Seen: two notches over
the editor with the card appearing under the pointer gave 120 %, one with Alt 110 % (`zoomLevel`
1.1), minus and plus on the card, "Reset all" (`zoomLevel` 1.0, `editorZoom` gone from
`layout.json`), a terminal at 130 % beside an editor at 120 %, the editor's 120 % kept across a
restart (26 px lines), the plain wheel still scrolling.

## Ctrl+Tab's "Switch Files" (the owner's screencast of Fleet 1.48, Linux, scale 2, 2026-12-10)

Fleet's `switch-to-next-file` (Ctrl+Tab) and `switch-to-previous-file` (Ctrl+Shift+Tab), with
three untitled files. Held Ctrl and Tab opens a card titled "Switch Files" listing the open
files in the order they were last shown, the current one first and the second row selected;
each Tab with Ctrl still held moves the selection down, and letting go of Ctrl shows the
selected file. A file never shown since it opened keeps its tab's place: the first list was the
tab row's (1, 2, 3 with 1 shown); after 2 was shown, 2, 1, 3; after 3, 3, 2, 1.

| What | Fleet (device px / 2) | WEEP |
|---|---|---|
| place | its top 28 below the top of the editor's island, covering the tab row's lower part; its sides 3 inside the island's, as wide as it | **WEEP's own** (the owner's ask, 2026-12-10): centred in the window, so always in the same place, and as wide as its longest row, at least `SWITCHER_MIN_WIDTH` 280, `SWITCHER_MARGIN` 40 from the window's edges, its rows scrolling past that (estimates) |
| frame | `popup.background` `#252629` (read 38,37,40 in the video), a 1 px `popup.border`, a shadow under it | the Goto frame's (`popup.goto.background`, the same colour), radius and shadow the popups' (estimate) |
| title | "Switch Files", semibold, 13 px (cap 9.5–10), 16 from the card's outer edge, its middle 19.75 below the top | 15 inside the border in a 38 tall header (middle at 20): `SWITCHER_TITLE_PAD_X`, `SWITCHER_HEADER_HEIGHT` |
| rows | 26 apart; the first row's box 46.5 below the card's top; the highlight 24 tall in its 26, 5.5 in from either outer edge, `list.background.focused`-blue; icon 16 with its box 13.5 in, the text's ink 35 in, 13 px | `GOTO_ROW_PITCH` 26, `SWITCHER_LIST_TOP` 7.5, `SWITCHER_ROW_HIGHLIGHT` 24, `SWITCHER_LIST_PAD_X` 4.5 (inside the border), the popup rows' 8 and 4 |
| bottom | 3.5 under the last row's box to the outer edge | `SWITCHER_BOTTOM_PAD` 2.5 inside the border |

WEEP's own besides (the owner's ask, 2026-12-10; Fleet's rows have no ×): as VS Code's, a
row's end holds a file with unsaved changes' solid dot (`DIRTY_DOT` 8), selected or not, the
editor tab's × (`expui/general/closeSmall`, `tabs.closeIcon` colours, `SWITCHER_CLOSE_GAP` 16
after the longest name) taking its place while the pointer is on the row; a saved file's × shows
on the selected or the hovered row, nothing on the others; Delete or Backspace, Ctrl
held or not, closes the selected row's
file: every tab of it, the row going and the list staying with the focus; a file with unsaved
changes is asked about as any closed tab is, the list making way for the question.

Estimates (not in the screencast): Ctrl+Shift+Tab opening on the last row; only editor tabs
listed (not Settings, a diff or a tool), a file in two splits once, opened in the active split's
tab when it has one; Escape, a click outside, Enter and a click on a row; the list opened from
Goto's Actions (no key held) staying until Enter, a click or Escape; the card following a window
resized while it shows (drawn again once the island has its new size). WEEP on `xprobe.py`: the
card's place and rows as above, Tab moving the selection, letting go of Ctrl (`keyup ctrl`)
opening the selected file, Enter likewise, the order following it, Escape keeping the file, the
card centred and fitted to its names at 1280 and 820 wide while it showed, Delete (Ctrl held)
and a click on a row's × each closing that file's tab with the list staying, then Ctrl let go
opening the selected one. gpui hands a modifier
change only along the focused element's path, so the release is heard on the card itself (its
`on_modifiers_changed`); a listener painted elsewhere (WEEP's first try) never hears it. A Ctrl
let go before the card's first frame is looked for once, then.

## Unsaved tabs, VS Code's way (WEEP's own, the owner's ask, 2026-12-10)

Fleet marks a tab with unsaved changes by a 4 px dot between its title and its × (batch 3,
`EDITOR_TAB_DOT`). WEEP puts a solid dot in the ×'s place instead, as VS Code does, and shows
the × while the pointer is on the tab (`DIRTY_DOT` 8 in the 16 px close box, the title's
colour; estimate). With `tabCloseButtonOnTheLeft` the tab keeps Fleet's form: the dot beside the
title, the × in the icon's place on hover. Seen on `xprobe.py`: the dot on the unsaved tab, the ×
on hover, a clean tab's × as before.

## The spellchecker (Linux, `xprobe.py` displays 91 to 94, scale 2, Fleet 1.48.261, 2026-12-10)

Fleet offline, fixture `tools/fleet-probe/make-spell-fixture.py` (make-fixture.py's workspace
with `notes.txt`, `typos.md` and `src/typos.rs` full of typos), scene
`tools/fleet-probe/scenes/spell.json`. Runs: Preview and `--trust` without the key, both with
`spellchecker.daemon.enable: true`, Preview with Grazie's daemon too. Smart Mode never came up
(no `language_server/` in the user's cache); the spellchecker is a frontend plugin and did not
need it. The shots are in the session's scratch folder, not kept.

| what | Fleet | source | WEEP |
|---|---|---|---|
| plugin | "Spellchecker", bundled: "Provides spelling checks for all text written in the code editor." | measured | `weep-spell` (spellbook, Hunspell's rules in Rust) with SCOWL's `en_US` bundled |
| switch | `spellchecker.daemon.enable`, off by default; no row on the Settings page ("spell", "dictionar", "typo": "No settings found") | measured; documentation.yaml | the key and its default; a "Spelling" group on the Editor page is WEEP's (the owner's ask; labels estimates) |
| dictionaries | `spellchecker.dictionaries.hunspell`: custom Hunspell dictionaries | documentation.yaml; not exercised | each path a `.dic` with its `.aff` beside it, or a list of words (the JetBrains IDEs' custom dictionary); `~` is the home; one that does not load is said on stderr |
| Smart Mode | not needed: Preview underlines the same | measured | the same |
| regions | plain text whole; Markdown headings and paragraphs; code: comments, the words of strings, a camelCase identifier's misspelt part (`recieved` of `recievedCount`); not inside a syntax error | measured | plain text whole (`.txt`, `.text`, README-like names, an unsaved file), Markdown's text runs (not code, HTML, autolinks or front matter), and in code the comments and strings of the tree (and its embedded layers). Identifiers are not checked (the owner's choice). In code text a run reading as code is skipped (`foo_bar`, `a::b`, `file.rs`, backticks), a string with no space is skipped, words with a digit, of one letter or all in capitals are never checked, a camel-case word is checked by its humps (`Html` right as `HTML`) |
| underline | `problem.info`: #A366C4, SOLID, UNDERLINE, 1.0 (all three themes); straight, 1 px; in a 22 px row top 19.5, bottom 1.5 above the row's bottom, 3.5 under the baseline; from the word's first cell to ~1 px short of its last | measured, pixels | `TYPO_UNDERLINE` 1, `TYPO_UNDERLINE_BOTTOM` 1.5 in `problem.info`'s colour, the word's full width (the 1 px short not taken); the tui skin draws it as an info problem's stroke |
| the word being typed | — | not looked at | a typo ending at the caret is not underlined until a space or a move (estimate, Notepad's and Chromium's way) |
| scrollbar mark | per line, #A366C4, 2 px tall, ~11.5 wide | measured | the info problem's mark per row |
| status badge, problems widget | not counted: green check with typos present | measured | not counted, not in the Problems tool |
| hover card | info icon; title the suggestion when exactly one, else "Incorrect spelling"; "<fix> Alt+Shift+Enter  All fixes... Alt+Enter"; with none only "Add '<word>' to the project dictionary Alt+Shift+Enter" | measured | the problem hover card's form with those words |
| quick fixes (Alt+Enter) | the same title in the header; the suggestions in the dictionary's order, then "Add '<word>' to the project dictionary"; footer "Preview fix Ctrl+P"; a suggestion replaces that occurrence only | measured | the same; at most 5 suggestions (estimate); the dictionary row's preview is empty (Fleet showed a card titled "project-dictionary.txt .fleet") |
| Alt+Shift+Enter | the card's first link | measured on the card | `apply-primary-quick-fix` on a typo applies its first row |
| project dictionary | `.fleet/project-dictionary.txt`, one word a line (`wrods\n`, then `wrods\nzxqvbnw`); applies at once | measured | the same file, a word appended as Fleet's second write (no newline after the last); read again when another program changes it; a file in no workspace uses `project-dictionary.txt` in WEEP's config folder |
| toast | "Add 'wrods' to the project dictionary" / "Applying Add 'wrods' to the project dictionary to 1 files!" | measured | not shown (left out) |
| context menu, actions | no spelling rows; no action ids | measured | the typo's rows (suggestions, the dictionary's row, a separator) at the menu's top: WEEP's, at the owner's ask, as Windows Notepad lists them |
| autocorrect | none | measured | WEEP's own, `weep.autocorrect.*` (`docs/weep-ids.md`) |

Unexplained: in `typos.md` the clause "This paragrah has a few typoes in it," is never flagged
by Fleet (Grazie on or off) while the same words are flagged elsewhere; WEEP flags them.
Unseen: F2/Ctrl+E and the problems widget with Smart Mode up; a Hunspell dictionary from the
key; apostrophes, digits and other languages; Windows and macOS.

## C and C++: the colours of a file (Linux, `xprobe.py` displays 237 and 238, scale 2, 2026-12-10)

The review of the contribution that brought C and C++ (`docs/roadmap.md`, "C and C++, rungs
0, 1 and 4"). No constant came with it; this is what Fleet 1.48 paints, Smart Mode off, on a
C++ and a C file of some thirty lines each (a scratch scene and fixture, not kept: the
`editor` scene's steps with Goto opening `shapes.cpp` and `list.c`), against WEEP on the
grammars' stock queries. Colours read off the shots, the dark theme's key beside each.

Alike in both: keywords the stock queries know (`keyword`, `#82D2CE`), the primitive types and
type names (`identifier.type`, `#87C3FF`: Fleet paints `int` as a type too), strings and
`<vector>` (`#E394DC`), numbers and a character (`#EBC88D`), calls (`max`, `printf`, a macro's
call; `identifier.function.call`), a field where it is read (`this->width_`, `n.value`;
`identifier.field`), `this` (`identifier.this`), enumerators (`#AF9CFF`), comments, operators
and punctuation (the text's own colour, so the unpainted `;` and `{` do not show). The status
bar's "C" and "C++".

| Token | Fleet | WEEP |
| --- | --- | --- |
| `#include`, `#define` | `#A8CC7C` (`metadata`) | `keyword` |
| a macro's name where it is defined (`LIMIT`, `MAX`) | the text's colour | `identifier.constant`, a function-like one as a call |
| a macro's value (`10`) | `number` | unpainted |
| an upper-case name where it is used (`LIMIT`), `NULL` | the text's colour | `identifier.constant` |
| a function's or method's name where it is declared (`area`, `count`, `main`) | `#FFFFFF` (`identifier.function.declaration`) | as a call |
| a constructor's and a destructor's name (`Shape(`, `~Shape`) | `identifier.type` | as a call; the destructor's unpainted |
| a field where it is declared or initialised (`int width_`, `: width_(width)`, `*next`) | the text's colour | `identifier.field` |
| a namespace's name (`app`, `std`) | `identifier.type` | unpainted |
| `true`, `goto`, `operator`, `static_cast` | `keyword` | unpainted; `static_cast` as a call |
| `nullptr` | `keyword` | `identifier.constant` |
| a label (`done:`, `goto done`) | the text's colour | `identifier.constant` |
| a template parameter where it is used (`Base<T>`, `std::vector<T>`) | the text's colour | `identifier.type` |
| the file's icon in the tree and the tab | a `C` and a `C` with two pluses | the plain file's |

Since 2026-12-11 each row but two is a pattern laid after the stock queries (`CC_HIGHLIGHTS`,
`C_HIGHLIGHTS` and `CPP_HIGHLIGHTS` in `weep-syntax`, as `TYPESCRIPT_PARAMETERS` is laid over
TypeScript's), and WEEP paints it as the Fleet column says; the WEEP column above is what the
stock queries alone gave. A name Fleet leaves in the text's colour is unpainted or, where it is
an identifier (a macro's name, an upper-case name), `identifier.variable`, the text's colour in
the bundled themes. Left: a template parameter where it is used stays `identifier.type`, the
tree giving it the node of any type's name. The icons are WEEP's own outline drawings,
`weep/file-c` (a C) and `weep/file-cpp` (a C with two pluses); in the tui skin `C` blue and
`C` red. Estimates, not measured: the other preprocessor words (`#if`, `#ifdef`, `#ifndef`,
`#else`, `#elif`, `#endif`, `#pragma`) as `metadata`; `register`, `restrict`, `constexpr`,
`alignas`, `alignof`, `_Atomic`, `_Generic`, `_Noreturn`, `noreturn`, `thread_local`, `asm`,
C's `auto`, `decltype` and `static_assert` as `keyword`; an upper-case enumerator where it is
used as a plain name, like a macro; a macro's value as a number only when it is one literal;
a designated initialiser's field and `Base<T>(w)` in an initialiser list as the stock queries
have them. Also seen in WEEP: with Smart Mode on and no clangd, the toast
"Smart Mode / clangd was not found: no clangd on PATH" as information, once.
