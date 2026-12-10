# The tui skin

`"weep.skin": "tui"` (or `--skin tui`) draws WEEP as a terminal program would look, while staying a
GPUI app. This file is the design: the rules every element follows, then each element's tui form.
Fleet stays the default skin and the reference. Everything here sits behind
`Skin::current(cx) == Skin::Tui` and leaves the Fleet branch untouched.

References: Cogmind (a strict grid with deliberate breaks), Dwarf Fortress and Caves of Qud (glyphs
as UI), tmux and vim (status line, command line), Neovide (a grid editor on a GPU).

## Rules

1. **One grid.** A cell is the mono font's advance by `round(editor.fontSize × zoom × spacing)`,
   where spacing is `editor.lineSpacing`, else 1.5 (`skin::Cell::current(cx)`). Everything in the
   window has a position and a size in whole cells: the editor's text, the tree's rows, frames,
   popups, buttons and the status bar. Text is the mono font at `cell.font_size`, and the line
   height is `cell.h`. The UI font is not used.
2. **Lines are geometry.** Box drawing is painted through the centres of cells (`skin::paint_frame`,
   `skin::rule`, `skin::guides`), never set as glyphs, so it joins across rows at any line height. A
   stroke is one device pixel per zoom step (`skin::stroke`), snapped to device pixels
   (`skin::snap`).
3. **Glyphs come from the mono font.** A mark is a char the mono font has (JetBrains Mono: arrows,
   geometric shapes, block elements, box drawing, `◆ ▸ ▾ ● ○ ■ □ ✓ × ⋯ ⏎ ↩ ↪ ⇥ ↑ ↓ ⊡ ⌸ ⋮ ±`). A char
   that falls back to another font breaks the grid. Where no char fits (the toolbar's pictograms,
   the search lens of a search field), paint a one- or two-cell drawing in the line colour. No SVG
   icons in the tui skin. The bundled font lacks, among chars one reaches for: `↵` (the hints
   use `⏎`), `↳` (the replace row and toggle and a quick fix's row use `↪`), `⌕` (the toolbar's
   painted lens), `▣` (`⊡`), `▤` and `▦` (`⌸`), `⫶` (`⋮`), `⎇`, `ϟ`, `⠿`, `◷`, `☐`, `↻`; and
   its `⊞` (U+229E) is drawn as `⊠`. `skin::glyph_tests` reads the font's `cmap` and fails on any
   char beyond ASCII in the app's string or char literals (tests aside) that the Regular or the
   Bold lacks (2026-12-07; before, `↵ ↳ ⌕ ▣ ▤ ▦ ⫶` were drawn from a fallback font).
4. **State is colour and reverse video, not outlines.** Selected: the row's whole cells filled
   (`list_bg_selected`, `list_bg_focused` when focused). Hovered: `list_bg_hovered`. Primary
   buttons, the active segment and toggles that are on: filled cells. Focus moves the island's frame
   to `border_focused`. No rounded fills except the frame corners and the scroll thumb, no shadows,
   no inset/outset padding that isn't a whole cell.
5. **Colours are Fleet's theme tokens.** Every Fleet theme works unchanged: `theme.rs` tokens only,
   never a literal colour.
6. **Motion snaps.** Scrolling, resizing and dragging land on whole cells. The editor scrolls by
   rows and columns, and a split moves by a column.
7. **Boxes.** A popup, menu, dialog, toast or multi-line tooltip is a `skin::boxed`: exact cells,
   the background filling its frame cells as a terminal fills them, a title or tabs set into the
   top edge (`skin::title`), `├──┤` rules where sections meet, and key hints set into the bottom
   edge. A box sits on whole cells of the window grid where it can.
8. **Words for chords.** A shortcut is printed as the keymap spells it (`⌘P`, `Ctrl+P`), in
   `text_tertiary`, right-aligned in its row.

## Shared pieces (`crates/weep/src/skin.rs`)

| piece | what |
|---|---|
| `Cell::current(cx)` | the cell; `cols(n)`, `rows(n)`, `fit(extent, pitch)`, `text_cols(s)` |
| `framed` | an island filling its parent: frame, strip in the top edge, body one cell in |
| `boxed` | a box of exact cells with rules, strip, body and background |
| `paint_frame` | the frame and its rules, for a canvas that already has its bounds |
| `title` | ` text ` set into an edge |
| `rule` | `─` across a row, inside a body |
| `guides` | tree guides `│ ├─ └─` |
| `paint_scrollbar` | a one-cell column: rail and a thumb half a cell wide, in whole rows |
| `button` | `[ Label ]`, a filled block when primary |
| `checkbox`, `radio` | `[x]` `[ ]`, `(•)` `( )` |
| `file_glyph` | a file's glyph and colour by its language in `weep-lang`'s table (`◆` Rust yellow, `≡` TOML blue, `{` JSON green, `¶` Markdown, `▲` JavaScript yellow and TypeScript blue, `⊛` JSX and TSX blue; the web pack's `<` HTML green, `#` CSS blue, SCSS red and Less yellow), else by extension (`■` a lock file, `·` the rest) |
| `redraw` | another frame, for grids read back while painting |
| `RowScroll` | a list's first row in whole rows: wheel, reveal, reset (rule 6) |
| `FrameBars` | the scroll bars a view's lists set on its island's right frame line, dragged and paged by rows |

## Elements

### Window and islands
- The window is one grid. Islands (panels, editor splits) are `framed`, separated by one empty
  cell, so their frames sit a cell apart and their rows line up across the window. The gap
  column between two islands is the splitter: hovering it draws a `┃` (two strokes) in
  `border_focused`, and dragging moves it by whole columns. A panel's gap dragged inward stops
  the panel at its minimum (200 px at the cell's pitch, rounded up to whole columns or rows) and
  holds it there while the pointer goes on through the hold zone, the `┃` kept lit in the gap;
  the panel collapses when the gap's cell asks for fewer cells than `PANEL_COLLAPSE_SIZE`'s
  (100 px, rounded up), and dragged back out reopens at its minimum on that same cell
  (`docs/fleet-probe.md`, "A panel's gap dragged past its minimum"). No slide: the panel goes
  in one frame. The cell where an upright gap
  meets a level one is a junction (WEEP's own, `docs/fleet-probe.md`, "Junctions"): hovering it
  draws both gaps' strokes, and dragging moves both, each by whole cells along its own axis.
- A panel or split that is focused has its frame in `border_focused`, the rest in `border`.
- Empty editor area (no tab open): the frame with `WEEP` drawn as a 5-row block-element banner in
  `text_tertiary`, and under it the hints as rows: `⌘P  Goto file`, `⌘N  New file` and so on;
  then, when there are recent files, a blank row, `Recent Files` in `text_secondary` and a row
  each (a cell in: the name in `text_primary`, two cells, the full path cut in its middle with `…`
  in `text_tertiary`), the selected one filled with `list_bg_focused`, as wide as the chords or
  64 cells (WEEP's own), centred; Up, Down and Enter as the Fleet skin's list, a click opens
  one. The same rows as the Fleet skin's (at most `RECENT_MAX_ROWS`); the banner gives way when
  the pane is too short for both, then the rows are cut.

### Toolbar (title bar)
- One row of cells, plus the rows the platform's caption needs (macOS traffic lights), with the
  content row centred. No background other than the window's.
- Left: panel toggles as two-cell drawings of the layout (a box with its left, bottom or right
  part filled when that panel shows) and the tool launcher `∷`.
- Centre: `⊡ src  ⎇ tui-skin`, the workspace name and the branch tag (the branch tag is text
  after a painted branch mark, the font having no `⎇`, and its menu is a box).
- Right: the Smart Mode mark (`⚡`, the font having no `ϟ`, in `smart_mode_*`
  colours), `▷` run (Fleet's outlined triangle, the same while debugging), search (a painted lens: the font has no `⌕`), the notification mark (`●` with a count when unread, `⊘` when muted) and `≡`
  settings. Each is one cell with a cell of gap, and a hover fills the cell.

### Tabs (the island's top edge)
- Set into the frame's top edge from the third column: ` ◆ name ● ` per tab. Selected and focused:
  filled with `tab_bg_selected_focused` (reverse video); selected: `tab_bg_selected`. Others are
  plain text on the frame line, with one cell of line between tabs.
- `●` dirty; `×` replaces it on hover (one cell, not two: no reserved gap when clean). Preview tabs
  are italic.
- The panel's tool tabs (Files, Search, Git, History, `+`) use the same form.
- A panel's tabs that do not fit (`workspace/tab_strip.rs`, Fleet's row in
  `docs/fleet-probe.md`, "A panel's tab row too narrow for its tabs"): every tab stays in the
  strip and the strip scrolls by whole cells in the room before the ` + `, which keeps its place
  at the strip's end (the top edge less two cells at either end and the `+`'s three). The wheel
  over the strip moves it a cell a line (three cells a notch on Linux). A tab that becomes the
  active one, or is clicked, is brought into view whole, one cell clear of the room's end; a
  resize leaves the strip where it is. An end with tabs beyond it shows `‹` or `›` in its outer
  cell, in `text_tertiary` (Fleet fades that end; no scroll bar, the marks say it).
- The `+` chooser (and the empty panel's `[ Open Tool ▾ ]`): a box 24 cells wide, its corner on
  the cell under the trigger's first one: `›` and the query (the hint "Search" in `input_hint`), a
  rule, a row per tool, the selected one filled. The tools in both skins' lists (this one and
  Goto's Tools) go by name ignoring case, `Terminal`, `Tests`, `TODO` (`Tool::ALL`; 2026-12-07,
  before bytewise, `TODO` first). Placed as the Fleet skin's
  (`menu_placement::dropdown_cells`): under the trigger when all its rows fit there, else on the
  side with more rows (over the trigger, its last row on the row above it), no taller than that
  side, and inside the grid's columns. With more tools than rows the list scrolls by rows: the
  wheel, and the selection as Up and Down move it; its scroll bar is on the frame's right edge
  beside the rows.

### Editor
- **Rows on the grid:** line height = `cell.h`, text at `cell.font_size`, so column `n` of a line
  sits at `text_left + n × cell.w`. Vertical scroll by whole rows; horizontal scroll by whole
  columns. The body starts one cell in from the frame.
- **Gutter, in cells, left to right:** run/breakpoint (1 cell: `▶` run icon (run.json, Rust sources), `●` breakpoint, `○`
  hint on hover), line numbers right-aligned (the digit count of the last line, at least 3),
  line status (1 cell), fold (1 cell: `▾` open on hover or at a fold head, `▸` folded, always
  shown when folded), then 1 cell of space before the text. Current line number in
  `line_number_current`.
- **Breakpoints and the execution point (M8):** the first cell holds, by precedence, a
  breakpoint (`●` in `breakpoint`, `○` disabled, `●` in `breakpoint_unverified` when the
  session could not bind it), the run icon, the hint. A click on that cell toggles the line's
  breakpoint; a right click on a breakpoint opens its menu (Remove Breakpoint, Disable or Enable
  Breakpoint, a rule, View All Breakpoints) as a boxed menu at the cell. The execution point's
  line fills its whole row of cells with `debug_current_frame` (half strength for a caller
  frame) over the current line's fill; no arrow, as in Fleet. A click on the run icon opens a
  boxed menu on the row under it, its frame on the icon's column: ` ▶ Run 'name'  ⇧⌘R `,
  ` ● Debug 'name'  ⌥⌘R ` (glyphs in `icon_green`), then the hint `⇧Click on icon to Run,
  ⌥Click to Debug` as a dim row; Shift+click runs, Alt+click debugs, a right click on the run
  icon does nothing.
- **Line status (git):** in its cell, a bar a third of a cell wide at the cell's left for added
  (`git_added_bg`) and modified lines, and a `▁`-like wedge at the row's bottom edge for deleted
  lines; hover widens it to the full cell, and the status popup is a box.
- **Current line:** the whole row of cells filled (`current_line`/`current_line_focused`), gutter
  included (the Fleet skin's 6 px inset and rounded left end have no cell form).
- **Caret:** `editor.caretShape` drawn on cells: bar = a stroke twice the line width at the
  cell's left edge, the full row; block = the cell filled in `editor_caret` with its char redrawn
  in the background colour; underline = the cell's bottom fifth. Blink as Fleet.
- **Selection:** whole cells, no radius; an empty selected line shows one cell; a line's
  selection runs to the end of the text plus one cell when the newline is selected.
- **Occurrences, brace match, search matches:** whole cells filled, no inset, no radius.
- **Indent guides:** a vertical line through the centre of the indent column's first cell,
  `indent_guide`, the current block's in `indent_guide_current`. Visual guides (rulers): a line on
  the column's left edge.
- **Whitespace:** `·` and `→`, as now.
- **Folded block:** `⋯` in one cell filled with `folded_mark_bg`, flanked by the kept text.
- **Problems:** an error's range underlined by a straight stroke at the bottom of its cells
  (errors `problem_error_underline`; warnings dashed, one cell on, half a cell off; weak ones
  dotted); unused code dimmed. The gutter cell left of the text shows nothing extra: the badge
  says it.
- **Problems badge:** set into the frame's top edge at the right: ` ✓ ` on success, ` ✗ 3  ▲ 1 `
  with error and warning colours, a filled cell when hovered. The problems widget opens under it as
  a box with one row per problem: `✗ 12:5  message`. M10: a ` ≡ ` after the box's title opens the
  "Sort by" menu (Line Number, Severity, the current one checked) under the pointer.
- **Quick fixes (M10):** a box under the caret's row (over it when there is no room), the problem
  as its title (`✗ message`), a row per fix (the selected filled, a disabled one dim), "Preview fix
  Ctrl+P" set into the bottom edge; the preview a second box under it, a row per changed line: its
  number in `line_number`, then the text with the changed words filled in the diff word colours.
- **Scrollbar:** the frame's right edge is the rail: the thumb (half a cell wide, whole rows) sits
  on the right frame line, from the body's first row to its last. Scrollbar marks (search,
  problems, changes) are one-cell ticks on the same line in their mark colours.
- **Sticky lines:** the top rows of the body, filled with the editor background, with a `─` rule
  painted along the bottom edge of the last sticky row (no shadow).
- **Soft wrap:** continuation rows show `↪` in the fold cell's column, and the wrap indent is
  whole cells.
- **Blame:** a column of cells left of the gutter, as wide as its words: each chunk's date in
  Fleet's forms (`16:21` today, `Jan 1` this year, `Dec 31, 2025` before) right-aligned in the
  widest date's cells, two blank cells, the author (cut with `…` at 16 cells), one blank cell;
  in `text_tertiary`, the hovered commit's rows filled with `git_blame_bg`. No bar (its fade by
  age is the Fleet skin's); an uncommitted row carries no words and does not split a chunk.
- **Run icons and status popups, the line-status popup:** boxes.
- **Inlay hints:** in their own whole cells, in `text_tertiary`, with no pill background; a
  server's padding is a cell. Italic as in the Fleet skin (JetBrains Mono's italic has the
  regular's advance), which also keeps a hint and the text beside it from joining in a
  ligature. The caret, the selection and every box are on the cells of the text as drawn, and
  indent guides move right past a hint inside the indent.
- **Inline rename (M10):** the name is edited in the text, as in the Fleet skin. No frame: a
  stroke along the bottom of the name's cells in `rename_current_border`; the editor's own caret
  and selection. The pill is a run of cells one cell after the line's end in
  `rename_postline_bg`: a cell, "Renaming 'index'" in `rename_postline_description`, a cell,
  "3 usages" in `rename_postline_usages`, a cell, the settings mark in one cell, a cell. The
  symbol's other occurrences are whole cells filled with `rename_entries_bg`.
- **Snippet tabstops (M10):** no frame: a stroke along the bottom of each tabstop's cells, as the
  inline rename's field has, in `snippet_selected_border` for the active tabstop (its first
  occurrence in each copy) and `snippet_border` for the others and `$0`; an empty tabstop's
  stroke is one cell wide. A tabstop's choices open in the completion popup's form, as the
  file's snippets do (rows `key  description`). Several carets show `N carets` in the status
  bar.
- **Code vision:** a whole row of cells above the declaration, the lens titles (`4 implementations`)
  in the line's columns from its first non-blank one, in `editor.interline.text.default`
  (`.hovered` under the pointer); the row scrolls like a line. Two titles are three cells apart,
  a line through the middle one's centre the row's height in `editor.interline.separator`
  (Fleet's rule between two lenses; `2 implementations │ Ada Quill +1`, the line painted, as
  the Query Output's tabs part theirs; 2026-12-07, before only a blank cell).
  M12: the author (`weep.editor.showCodeAuthor`: `Ada Quill +1`, `new *`) is one more title in that
  row after the server's, or a row of its own over a declaration no server lens is on; the
  same cells, colours and separator, nothing of its own.

### Find / replace bar
- A command line at the bottom of the editor's island: a rule across the frame (`├──┤`) and one
  row under it (two with replace): `/ query▏          [Aa] [W] [.*]  3/17  ↑ ↓ ×`. The replace row
  reads `↪ text▏   [ Replace ] [ All ]` (`↪` and the toggle `[↪]` were `↳` until 2026-12-07,
  which the font lacks; Goto's Text Search has the same row). Option toggles are filled when on. No match: the
  counter is `0/0` in `text_dangerous`.

### Goto (and every list popup: usages, declarations, recent files, run popup)
- A box centred under the toolbar on whole cells, ~60% of the window's columns. Its top edge
  holds the tabs (`Goto  Actions  Tools  Text Search`, the active one filled) and the layout
  toggles at its right end as text marks.
- Row 1: the query as an input: `› query▏`. Row 2: the scope chips as text segments `Files
  Symbols  Symbols in File`, the active one filled. Then a rule.
- List rows: `◆ name  dim/path`, the matched chars in `completion_match_text`, the selected row
  filled. A right column with the secondary text or the chord.
- The preview, when on, is a second box region on the right, split from the list by a vertical
  rule joining the frame (`┬ │ ┴`), showing the file's lines with line numbers on the grid.
- The bottom edge carries key hints: ` ⏎ open  ⇥ preview  esc close ` (every box's hints:
  `⏎` since 2026-12-07, before `↵`, which the font lacks). Empty: `Nothing found`
  centred in `text_tertiary`. Text Search that found nothing: the box shrinks to its fields,
  the rule (no count in it) and `Nothing found`, with a filter set over Fleet's link on the next
  row in `link` (`Search in the whole project`, `Search without file mask`, `Search without
  filters`), which empties those fields and searches again.
- The run popup (Run & Debug): no tabs, `Run & Debug` in the top edge; the configuration at
  run.json's caret first; the selected row ends in `[ Run ↩ ] [ Debug ⌥↩ ] ⋯` (Debug on `cargo`
  rows, as Fleet's "Run ↩" and "Debug ⌥↩" buttons; the platform's chords off macOS); the
  bottom edge's hints ` ↩ run  ⌥↩ debug  esc close `.
- `weep/insert-live-template` (M10, WEEP's own; Fleet has no snippet list): no tabs,
  `Insert Live Template` in the top edge as `Recent Workspaces` has; rows `prefix  description`; the bottom edge's hints ` ⏎ insert  esc close `.
- M12, the Goto tab's other kinds: with a query, after `Found` the groups `Run Configurations`,
  `Branches`, `Snapshots`, `Snippets`, `Commits` as headings in the list; a run row marked as in
  the run popup (`$`, the language's glyph, `▶`), a branch `├` (the font has no `⎇`) in `text_secondary` with
  `current` at the right, a commit `●` in `text_tertiary` with `short id  date` at the right, a
  snapshot `◶` (the font has no `◷`) with its time. `weep/goto/git`: no tabs, `Branches and Commits` in the top edge,
  hints ` ⏎ open  esc close `. A branch that starts with the query leads, its heading in the top
  rule. While one of these rows is selected the preview region is not drawn. The History tool
  washes the commit Goto chose, or a chosen branch's tip (`list_bg_selected`), and scrolls it
  into view.
- `weep/recent-locations` (M12, WEEP's own): no tabs, `Recent Locations` in the top edge; row
  2 the one chip ` Changed `, filled when on. Each place is a list row (`◆ name  dim/folder`, the
  enclosing symbol and how long ago in the right column, at most half the row: the time always
  whole, the symbol cut with `…` before it, and gone when fewer than two of its cells would be
  left, `list_popup::fit_right`; the Fleet skin's column cuts the symbol alone too; 2026-12-07,
  before the cut took the time) over its five lines of code, a row each: the number right-aligned
  in `line_number` (the place's own line in `line_number_current`), a cell, the code in the
  theme's syntax colours cut to the list's columns. The preview on the right as Goto's. The
  bottom edge's hints ` ⏎ open  del remove  esc close `.
- Ctrl+Tab's "Switch Files" (`switcher.rs`) is this box with the title ` Switch Files ` and no
  count; letting go of Ctrl opens the selected row as in the Fleet skin, and Delete closes the
  selected row's file (the Fleet skin's rows also have a ×; these have none).

### Jump to (`goto/line`)
- A Goto box, ` Jump to ` in the top edge and `› 29:5▏` on row 1. After Enter on a bad value the box adds a rule and a
  row under it: `● doesn't match the (+/-)line:(+/-)column pattern` in `text_dangerous` (the
  dot and the text share the row, cut with `…` in a narrow window). The bottom edge:
  ` ⏎ jump  esc close `.

### Completion, parameter info, documentation
- Completion: a box at the caret's cell, one row below it (above when there's no room), no
  title. Rows: kind glyph (1 cell: `ƒ` function, `◇` struct/type, `▪` field, `·` other; a
  colour item, Tailwind's or the CSS server's, `■` in its own colour), the label with
  matched chars in `completion_match_text`, the detail right-aligned in `text_tertiary`.
  The selected row is filled.
- Documentation: a box beside the completion box (sharing its frame column when they touch),
  the Markdown as plain wrapped lines on the grid.
- Parameter info: a one-row box above the caret, the current parameter in
  `parameter_info_match_text`, bold.

### Markdown preview
- The right half of the editor's island, a column of the grid between it and the text with a
  line in `border` down its centre. Everything in the mono font at `cell.font_size` on rows of
  `cell.h`, one cell of padding left and right, a blank row between blocks, scrolled by whole rows.
- Headings bold, h1 and h2 underlined, all at the grid's size. Emphasis italic, strong bold,
  inline code on `background_primary` cells, links in `link` underlined.
- Lists: the marker (`•` `◦` `▪`, `1.`, `[x]` `[ ]`) in `text_secondary`, the text a cell after
  it, so a level indents by whole cells. Tight lists have no blank rows.
- Quotes: a line through the centre of the first column, a cell, then the text in
  `text_secondary`. Rules and the table's head rule: a `─` line through the cells' centres.
- Code blocks: their rows on `background_primary` cells, one cell in, highlighted as the editor
  is. Tables: columns as wide as their longest cell plus two cells, no vertical lines.
- Images: `⊡ alt` (2026-12-07, before `▣`, which the font lacks) in `text_secondary` (a grid shows no pictures). HTML: its source in
  `text_tertiary`.
- The Below layout puts it under the text behind a row with a line through its centre; Only
  fills the body with it. No layout button is drawn on the grid (Fleet's is a hover group of
  icons): Alt+P hides and shows the preview in its layout, right by default; the status badge
  stays in the editor's frame.

### Inline usages (find usages)
- A box filling the interline block between the caret's line and the next: whole rows of the
  grid (the block's height is re-rounded to the tui row on a skin switch or a zoom), across the
  editor's columns. ` Usages 6 in 1 file ` set into the top edge, ` × ` at its right end.
- The list in the left third, a rule joining the box (`┬ │ ┴`) to the preview on the right
  (the read-only editor on the grid). A file row `▾ ◆ main.rs  src        6`; a usage row
  indented four cells, the match filled with `editor.interline.match.background`, a row too
  long for its cells dropping just enough of its start for the match to fit. The selected row
  filled.
- The bottom edge: ` ⏎ open  esc close ` at the left, the path at the right.

### Menus (context, main, branch)
- A box with no title. Rows: `  Label            ⌘C ` with one cell of margin, the shortcut
  right-aligned in `text_tertiary`; disabled rows in `text_disabled`; separators are rules that
  join the frame; a submenu row ends in `▸`; a checked row starts with `✓`. The hovered or
  selected row is filled.
- The branch tag's menu (M10 branch-menu lane): a branch row is ` ● main ↑0 ↓0 ` with `●` in
  `icon_blue` on the current branch and a blank cell pair on the others ("Remote Branches ▸"
  starts there too), the counts one cell after the name in `text_tertiary`; the hovered or
  selected row ends in `⋮`, a click on it (or Right) opens the branch's rows as a submenu box
  beside the row; Delete is in `button_dangerous_bg`. "Remote Branches ▸" opens a filter box:
  the `›` input row, a rule, the rows, its first row level with the parent's row; typing
  filters, Escape clears the text, then closes every box. A row's tooltip ("Checkout
  'feature'") shows over the menu.

### Dialogs
- A box centred in the window, the title set into the top edge, the message as wrapped lines,
  then a blank row and the buttons right-aligned: `[ Cancel ] [ Don't Save ] [ Save ]`, the
  primary one filled; a dangerous one filled with `button_dangerous_bg`. Git Revert's and Git
  Push's "Do not ask again" is a row `[ ] Do not ask again` (`[x]` ticked) with a blank row
  under it, between the message and the buttons; a click on the row ticks it. "Push to a New
  Remote Branch" has its label row ("Branch name", `text_secondary`), the `›` input row and a
  blank row there instead. A toast with a link ("Restore") has it on a row of its own under
  the text, in `link`. The buttons are the caller's list reversed, as in the Fleet skin:
  `[ Cancel ] [ Discard and Close ]` (2026-12-06; before, the tui row had the action first).

### Notifications
- A toast is a box at the window's bottom right above the status bar, with a coloured `▌` cell at
  the left of its title row (info `icon_blue`, warning `warning`, error `text_dangerous`),
  the text wrapped and its actions as buttons. The Notifications popup is a box under the
  toolbar's mark: one row group per notification, separated by rules, unread ones marked `●`.

### Tooltips
- One line: a row of cells on `tooltip_bg`, one cell of margin each side, no frame. Several
  lines: a box. They sit on whole cells next to their target.

### Inputs
- A single-line input is a row of cells on `input_bg`: the text, a bar caret on a cell edge
  (the block caret when `editor.caretShape` is block), the selection in whole cells, the hint in
  `input_hint`. Focused: the cell before the text shows `›` in `input_focus_border`.

### Status bar
- One row of cells, tmux-like (as built): segments of text separated by `│`, the workspace
  segment filled, the language, encoding, line ending and position on the right; a segment
  hovered is filled.
- M10: the toolchain in use (`workspace/toolchains.rs`, "Rust 1.95.0") is the last ` text `
  segment, after the language's, a `│` before it, only while a file of its language is in
  the workspace; a click opens the selector (`toolchain_popup.rs`): a box titled
  `Toolchains`, the `›` input row, a rule, then the add row with `Edit in settings.json` in
  the link colour at its end and a row per toolchain, a `✓` cell on the current one, the
  path dim after the name.

### Vim mode (`vimEmulationEnabled`, `workspace/vim.rs`)
- **The pill**: the last segment of the status bar, a cell after the item before it, ` NORMAL `
  (` INSERT `, ` VISUAL `, ` V-LINE `, ...) in bold in the mode's `vim.mode.<mode>.text` on its
  `.background` (V-BLOCK as visual, S-LINE and S-BLOCK as select, COMMAND as `cmdLine`), no
  rule before it. While a macro records, ` ●A ` in `vim.recordingTag.*` and a blank cell go
  before it.
- **Pending keys** (`d`, `"a`, `3`, `^W`) go in the caret position's segment, before the
  position, two cells apart.
- **The command line** takes the whole row: `:` and the text from the first column, the caret
  an inverted cell (`editor_caret` behind the char, the island's background as the char);
  `:s///c`'s question the same without the caret.
- **Messages**: a message replaces the crumbs (an error in `text_dangerous`); one of several
  lines (`:reg`, `:marks`) is a box of cells over the status bar's left end on `popup_bg` with
  a `popup_border` frame, its lines in `popup_text`, until the next key.
- **Carets**: normal, visual and operator-pending mode draw the block caret (the editor's
  `Block`: a filled cell, the char inverted, never blinking); insert and select the bar;
  `r` and replace mode the underline. A single-line field in vim's normal mode
  (`weep.vim.fields`) draws its block caret too.
- **The search highlight** (`hlsearch`, incsearch, `:s///c`'s match) is the find bar's match
  box.

### Files tool
- As built: rows of whole cells, `├─ └─` guides, `▸ ▾` folders, a glyph per file type, git letters
  in the last column. Drag targets fill their row in `drag_bg`; a drop line is a rule.
- The keyboard (2026-12-09): a compact chain's chosen name (Alt+Left, Alt+Right) underlined in
  `tree.compactFolder.selector.*`; type-to-search's query as one row of cells at the tree's top
  right, `›` in `input_focus_border` then the query, on `island_background`; the matched chars'
  cells filled in `search.match.*`. "Highlight" mode's outline stays the hovered fill (rule 4).

### Search tool (find in files)
- The query and, while open, the replace row as input rows, each with its label in a fixed
  column (`find`, `repl`), the option toggles `[Aa] [W] [.*]` filled when on; the folder and
  mask rows (`dir`, `mask`) only while Filter: Scope and File Mask are checked. A rule with
  Fleet's count set in (`8 results in 1 file`) and `[≡]` at its right end: the sliders menu,
  shown while open as two rows under the rule, `Filter    [x] Scope [ ] File Mask` and
  `Group By  [ ] Folder`.
- Results as a tree with the Files tool's guides, two cells deeper per level: a folder row
  (Group By: Folder) `▾ ▪ name  8`, a file row `▾ ◆ name  dim/dir  8` (a blank cell between the
  chevron and the glyph, as the Bookmarks tool's; 2026-12-07, before `▾◆`), then a row per match
  `├─12│ text with the match filled`. Nothing typed, or nothing found, says Fleet's words
  centred in the space below.

### Git tool
- The commit message as a multi-row input region on `input_bg` (whole rows), then a row:
  `[x] Amend      [ Commit ] [ Push ↑2 ]`.
- Sections are rules with a title set in: `── Changes 3 ─────` and `── Unversioned 1 ───`. A
  file row: `[x] M ◆ name  dim/dir`, the letter in the git colours. Unsynced commits as
  history rows. With an upstream the button row adds `[ Pull ↓n ]` after Push; the options
  chip `[ ≡ ▾ ]` opens Fleet's options menu ("Group by / Directory", "Amend Commit"), whose
  button then reads `[ Amend Commit ]`. Grouping by directory is not drawn in cells yet (the
  tui list stays flat).
- The keyboard (2026-12-09): the files list holding the focus fills its selected row with
  `list_bg_focused` (`list_bg_selected` otherwise); with no row selected its first file, where
  Down goes, is the cursor, filled with `list_bg_hovered` as the Files tree's highlighted row.
- History tool: a graph column painted as geometry (`│` rails, `●` commits, merges as diagonals
  through cell centres), then `3aa57f3  subject…  author  2h` columns. Chips (branch, path,
  author filters) are `[ label ▾ ]` segments, filled while their menu is open. A chip's menu is
  a box whose first row is its field (`›Branch`), a rule joining the frame under it, then the
  rows; a section label ("Recent") is a dim row and its rows sit one cell further in.

### Changed Files (diff view)
- One box per changed file: the file's name and stats set into its top edge (` ◆ name +12 -3 `),
  and `[ Stage ] [ Revert ]` at its right end. Inside, two columns of rows split by a vertical
  rule joining the box (`┬ │ ┴`), each with its own line-number gutter in cells; added rows filled
  with `diff_added_bg`, deleted with `diff_deleted_bg`, changed with `diff_modified_bg`; hunks
  separated by a `⋯ 12 lines ⋯` row. Each change's first row shows `[x]`, `[-]` or `[ ]` (all,
  part or none of it staged) right-aligned in the new side's number cells instead of the number;
  a click stages or unstages that change alone, while `[ Stage ]` takes the whole file.
  The old side's number cells of a change's first row hold `»` instead (a tracked file): a
  click reverts that change in the file's document, as Fleet's "»" does. A whole change takes
  one fill (a line replaced by three is `diff_modified_bg` on all three rows), and the changed
  words inside it are the cells' background in `diff_*_word`.
- A conflicted file: three columns, ours, the result and theirs, split by two rules joining
  the box, under a row of `[ Accept 'main' ▾ ]`, `[ Merge Simple Changes ]` and
  `[ Accept 'feature' ▾ ]`. Ours' numbers stand at its column's right edge. A conflict fills its
  rows with `diff_conflict_bg`, a change one side made alone with `diff_modified_bg` on that side
  and the result; `»` and `«` in the number cells of its first row take that side into the
  result, which then shows that side's lines unfilled (no inset, rounding, top line or bar
  in cells). The result column is the rows of the result's document (the Fleet skin hosts an
  editor there; the tui skin does not yet, so nothing is typed into it here). The top edge has
  `[ Open ] [ Mark Resolved ]`. While a conflict is left no `[x]` mark shows in the tab or the
  Git tool, whose buttons are `[ Continue ] [ Abort ]` (`[ Skip ]` between them in a rebase)
  over a "Resolve conflicts" section.
- The conflicted file in an editor: a marker block's rows fill their cells `diff_conflict_bg`
  (not the `=======` line), and `[ Accept Yours ]` `[ Accept Both ]` on the opening line,
  `[ Accept Theirs ]` on the closing one, a cell after the text, in
  `editor.gitDiff.background.conflict`; a click takes that side.

### Terminal tool
- Already a cell grid: its cell becomes `skin::Cell` (the terminal's own font size and spacing
  are ignored in the tui skin so it shares the grid), inside the panel frame; terminal tabs in the
  frame's top edge; the cursor drawn as the editor's caret.
- Find: the editor's command line under the grid (the grid gives it its rows; the rule joins
  the frame `├──┤`): `/ query▏   [Aa] [W] [.*]  3/17  ↑ ↓ ×`, no `↪`. Matches fill their cells
  as the editor's do, the current one in the selection's colour.

### Run tool
- A tab per run in the panel's top edge (` ▶ name ` running in `text_positive`, ` ■ name ` when
  done; the exit code set into the bottom edge). Row 1: the command line in `text_secondary`,
  then a rule, then the output on the grid (stderr in the terminal's ANSI red);
  `[ ▶ Rerun ] [ ■ Stop ]` right-aligned on row 1. A long output line wraps at the grid's
  columns with Fleet's hanging indent (`run_tool::wrap_hanging`: the line's own leading blanks
  start each further row); command lines are cut at the frame, as Fleet cuts them.
- A `dependsOn` chain's tab: each further step's command line opens its block under a blank row
  (the tui form of the Fleet skin's `RUN_TOOL_STEP_GAP`: a blank row rather than a rule, as
  the Markdown preview parts its blocks; a debug session's adapter line too), and so does the
  row a chain
  ends with early (‘build’ exited with code 3, so ‘deploy’ did not run, in `text_dangerous`;
  a stop's in `text_secondary`).
- A debug session's tab (M8) is the same tool: row 1 the build's command line, the output its
  build's text, the adapter's command line (`text_secondary`) and the debuggee's output; the
  state in the rule (`running`, `exit 0`, `stopped`, `failed`); Rerun restarts the session.

### Settings
- A tab with two regions split by a vertical rule: the page list on the left (rows, the
  selected one filled; a section with groups starts with `▾`, `▸` while a click on the mark
  has hidden them) and the page on the right. A setting is a row: `Label ........  value`,
  the leader dots in `text_tertiary`, the value right-aligned: check boxes `[x]`, dropdowns
  `[ dark          ▾ ]` (opening a menu box), numbers and text as inputs; a modified setting
  has `●` in `settings_modified` before its label. Group headings are rules with a title set in.
- Reset to default: on a modified row under the pointer the `●` turns into `↩` in
  `text_primary` (an arrow the font has; it lacks `↻`), a cell that resets on a click with Fleet's
  tooltip ("Reset to default: On focus change"); it is a Tab stop before the row's control
  (`tui_stops`; a link row's mark is its only stop), filled while focused, showing `↩` then
  too. Enter or Space on it resets and hands the focus to the stop after it.
- The scope row (M10): ` Global ` and ` workspace ` side by side after the search field, the scope
  shown filled as a selected tab, the other a click away; the workspace scope's toolchain row is
  `[ Rust 1.95.0  ▾ ]` and opens the Toolchains box.
- The keyboard (2026-12-09): Tab walks the Fleet skin's order, the search field, the page
  list, then every reset mark, check box, drop-down and field of the page top to bottom, the page scrolled
  by whole rows to bring the one reached into view. A check box or drop-down holding the
  focus has its cells (`[x]`, `[ dark ▾ ]`) filled with `list_bg_focused` in
  `list_text_focused`, as a focused stop; a field shows its `›`; the page list holding it
  fills its selected row with `list_bg_focused`. Space and Enter press, Up and Down set a
  drop-down's option.

### Prompts (popup under the toolbar), recent workspaces
- Boxes, as Goto.
- `open` (Ctrl+O): ` Open ` in the top edge, the path as the `›` row (a long one shifted to show
  the caret), a rule, the folder's entries as rows, `! File not found` under the field for a
  path not there, the bottom edge's hints ` ⏎ open  ⇥ complete  esc cancel `.

### Startup page (M10, `start_page.rs`)
- The window with no workspace: an empty bar row, then a box of whole cells titled `Workspaces`
  centred in the window: `[ Open... ]  [ New File ]` a cell in, a rule, the recent workspaces as
  rows (name, then the path in `text_tertiary` cut with `…`), the selected one filled. The
  search adds a field row under the buttons; Open... shows `open`'s prompt (below). The editor's empty pane keeps its welcome
  (the banner and the chords): it is the tui form of Fleet's tiles, with the recent files under
  it as the Fleet skin's pane has them.

### Drag and drop
- The dragged tab or file is a one-row box following the pointer, snapped to cells; the drop
  target's frame turns `drag_border_highlight`; a split target fills its half in `drag_bg`.
- Tabs drag as in the Fleet skin (`workspace/drag.rs`, the same decisions from `tiling.rs`), on
  cells. An editor tab's box is ` ◆ name ` (the file's glyph), a tool tab's ` ▪ name `; neither
  shows before the pointer is 6 px from the press. The dragged tab leaves its strip and the
  others close up; where it would land the strip has a gap of the tab's cells, the frame's line
  hidden under it.
- Over a split's body: the outer 20 % of its columns are the left and right zones, the outer
  25 % of its rows the top and bottom ones, the rest the centre. The zone's cells (the half on
  that side, to the nearest column or row, or the whole split) are filled in `drag_bg` over the
  text, and the split's frame is drawn again in `drag_border_highlight`, whole (no fade towards
  the pointer: a line of the grid has one colour). A panel is the same with its own zones: top
  and bottom for a side panel, left and right for the bottom one, none once it is in halves.
- A drop on a side zone makes a split there: the two share the cells, less the gap column (row),
  the odd cell going to the first. Splits nest; every gap between two is a splitter as the
  panels' are (`┃` or `━━` on hover, moved by whole cells, each split on either side, nested
  ones included, keeping 4 along the drag).
- A panel in halves is two framed islands a cell apart, each with its tabs and `+` in its own
  top edge; the gap is a splitter too. An empty half has ` × ` before its title in the frame,
  which closes the half.
- A tool among the editor's tabs is ` ▪ name ` in the strip and its view in the body, its lists'
  scroll bar on the frame as in a panel. An editor tab in a panel is a panel tab with a `×` on
  hover (`●` in that cell while it has unsaved edits); the editor's badge and scroll bar sit on the panel's frame.
- The outer 10 % of the editor region beside a closed panel opens that panel while the drag
  lasts, as in the Fleet skin, except over a strip of tabs, where the strip's reorder wins.
- A file's tab let go outside the window opens in a window of its own, as in the Fleet skin:
  the same decision, nothing of it drawn by the skin (the box is cut at the window's edge).

### Floating debug panel, quick evaluate, attach to process (M8)
- The floating debug panel: a three-row box at the top right of the active editor (one cell in
  from its edge), Fleet's eight buttons, each three cells: ` ▶ ` resume ` ‖ ` pause ` ↩ `
  restart ` ■ ` stop ` ↪ ` step over ` ↓ ` step into ` ↑ ` step out ` □ ` (Fleet's unprobed last
  button, inert), filled on hover; resume in `text_positive`, stop in `text_dangerous`, the ones
  that cannot act now in `text_disabled`. No handle: it does not move. The status badge goes
  to the row under the box.
- Quick evaluate (and the value on hover, which shows only a value, never an error, and only
  for code): a box on the row under the expression (above it without room): a row per value, `▸`/`▾` and `name = value` indented two cells a level, the
  type right-aligned in `text_tertiary`; under a rule `[ Add to Watches ]`; ` ⏎ expand  esc
  close ` in the bottom edge while it has the keyboard (its frame then `border_focused`).
- Attach to process: a Goto box of fixed height, ` Attach to Process ` in the top edge, `› query`
  on row 1, a rule, the `LLDB` header in `text_secondary`, then ` pid name` rows with the
  name's matched chars coloured; ` ⏎ attach  esc close ` in the bottom edge.

### Debug, Breakpoints and Debugger Console tools (M8)
- Debug tool: Fleet's column of three sections on whole rows, each under a section rule with
  its title set in. `── Processes ──` carries the session toolbar at its right end, the
  floating panel's eight three-cell buttons ` ▶  ‖  ↩  ■  ↪  ↓  ↑  □ ` (resume in `icon_green`,
  stop in `icon_red`, the ones that cannot act now in `text_disabled`, `□` inert), then a row
  per session ` ● debug fixture`, the dot red while stopped, green while running, dim
  otherwise, the active session filled. `── Threads & Frames ──` takes Fleet's share (31.5 %)
  of the rows under Processes: a thread row `▾ 1: tid=3212558 "main"` (`▸` folded), its frames
  two cells further in as names only, the selected frame filled; the debuggee's state (running,
  exited, failed) as a dim row while not stopped. `── Variables ── [ Add Watch ]`: the watches
  (`○`) and the scopes, `▸ ▾` chevrons, two cells a level, a variable as `name: {type} value`
  and a watch as `expr = {type} value` (Fleet's text; the type in `text_secondary`, the scopes
  named by the adapter: lldb-dap's Locals, Globals, Registers). Each list
  scrolls on its own, its bar on the island's right frame line; the selected row is filled
  in `list_bg_focused` in the section with the keyboard (Tab moves it), `list_bg_selected`
  elsewhere.
- Breakpoints tool: the title row ` Breakpoints 1` with `[x]` (`[-]` when some are off) at its
  right end, then a row per breakpoint ` ● debuggee.rs:7 misc` (the folder in
  `text_secondary`; `○` disabled, `●` in `breakpoint_unverified` when unbound) with its own
  `[x]` at the right. A right click on a row opens a boxed menu: Remove Breakpoint `⌫`,
  Disable/Enable Breakpoint. Exception breakpoints and the properties are hidden
  (`SHOW_BREAKPOINT_EXTRAS`, as Fleet shows neither); when on, ` Exception Breakpoints 7` and
  a row per filter ` ◆ Rust: on panic [x]` (`◇` off) follow the line breakpoints, and a
  selected line breakpoint's properties take the last five rows: `── debuggee.rs:7 ──`,
  ` [x] Enabled`, then the ` condition` / ` log` / ` hit count` fields (labels in an 11-cell
  column) on `input_bg`. The `BreakpointsTool` key context covers the list only; the fields
  sit under `BreakpointProperties`.
- Debug tool: every frame in the list's text colour (Fleet dims no library frame); a panic
  stop's status row `Panic: <message>` in `text_dangerous`.
- Empty tool (Breakpoints with none, Debug with no live session): on the tool's grid, a block
  28 cells wide (cols−2 when narrower), centred both ways, rows left-aligned: the icon glyph in
  `icon_primary` (`○` Breakpoints, `¤` Debug), a blank row, the title in `text_primary`, the
  description wrapped on words in `text_tertiary` (Fleet's line breaks), then for Debug a
  blank row and `[ Run & Debug ⌘R ]` (the chord in `button_secondary_text_hint`).
- Debugger Console: the lines on the grid (first `Console is in 'commands' mode, prefix
  expressions with '?'.`, a blank row, `Launching: <program>`), each typed line a block as in
  Fleet's: a `─` rule in `separator` before it (and after it, before plain lines), the input
  row `› ?total * 2` on `background_secondary` with the chevron in `text_tertiary` and the
  input in Rust's highlighting on the grid's font, the answer two cells in (`{int} 28`, the
  type in `text_secondary`; a command's output a row per line, `error:` lines in
  `text_dangerous`), then `3ms  rerun` ending one cell from the right edge (the time in
  `text_tertiary`, `rerun` in `link`, a click sending the input again as a new block); then a
  rule, and the field as the last row (`› expression▏` while focused).

### The Rust tools (M9)

Tests, Call Hierarchy, Cargo, Coverage, Memory, Disassembly and Parallel Stacks
(`rust_tools.rs` and a file each) are, in the skeleton, the empty tool on the grid: the
glyph (`✓ ≡ ◆ ▌ ▒ ≣ ⋮`; Parallel Stacks' was `⫶`, which the font lacks), a blank row, the title, the description wrapped at 28 cells. A
view's root comes from `ToolShell::root`, which sets the grid's font, measures the grid
(`ToolShell::tui_grid`) and clears the frame's scroll bars (`ToolShell::tui_bars`, which a
list fills with `FrameBars::add` and the island's frame draws on its right edge). The
status bar's linter item is a ` text ` segment before the line ending's, a `│` after it.
Each lane adds its tool's own form here as it builds it.

- **Hierarchy** (`hierarchy_tool.rs`; "Call Hierarchy" until M12). Row 1: one cell in,
  the title (`Callers of fact`, `Subtypes of Shape`) in `text_primary`, cut to the room,
  and one cell from the right edge the switch in brackets in `text_secondary`, naming the
  other direction of the same hierarchy (`[Callees]`, `[Callers]`, `[Supertypes]`,
  `[Subtypes]`). Then a row per node: one cell and two per level of indent, `▾ ` or `▸ `
  (two blanks for a node with nothing under it) in `icon_primary`, the name in `list_text`,
  a blank and `file:line` in `list_text_secondary` (` loading…` after it while a level is
  asked for). The type hierarchy's rows are the call hierarchy's. The gutter's marks keep
  their three glyphs (`↓ ↑ ∞`): an overridden member or an extended class is `↓`, an
  overriding member `↑`, told apart by the tooltip's words.
- **Tests** (`test_tool.rs`). Row 1: the tests done and the time in `text_secondary`
  (`17 of 18 tests, 3.0 s`), then `[ ▶ Rerun ] [ ▶ Failed ] [ ■ Stop ] [ ↑ ] [ ↓ ] [ ± Diff ]
  [ ● Debug ]` right-aligned, one that cannot act in `text_disabled`. A row too narrow for the
  totals and the labelled buttons (71 cells, 58 without Rerun Failed) drops the labels:
  `[ ▶ ] [ ▶ ] [ ■ ] [ ↑ ] [ ↓ ] [ ± ] [ ● ]`, the totals cut with `…` before them; under 43
  columns the brackets go too (`▶ ▶ ■ ↑ ↓ ± ●`). Without its word Rerun Failed's `▶` is
  `text_dangerous` while it can act (`test_tool::tui_buttons_form`, tested). Row 2: a rule with the
  run's state set in (`running`, `passed`, `failed`, `stopped`) and the counts after it, each in
  its colour (`10 failed` in `text_dangerous`, `5 passed` in `text_positive`, the rest in
  `text_secondary`). Then two lists with a line between them (`skin::vrule`): the tree on two
  fifths of the columns, the selected row's output on the rest; under 64 columns the output goes
  under the tree behind a rule. A tree row: one cell, two per level of indent, `▾`/`▸` in two
  cells for a group, the state's glyph in two (`✓` `text_positive`, `×` `text_dangerous`, `●`
  running in `link`, `○` ignored, `·` waiting, `■` stopped, the last three in `text_secondary`),
  the name cut with `…`, the time right-aligned in `list_text_secondary`. The output wraps on its
  columns with the run tool's hanging indent; the tool's own words and a test's name over its
  output are `text_secondary`, the console's stderr the terminal's ANSI red. Both lists scroll
  by rows with their bars on the island's frame.
- **Cargo** (`cargo_tool.rs`). Row 1: ` Packages 2` (the count in `text_secondary`) with
  `[ Refresh ] [ ⋯ ]` right-aligned (`⋯` opens the boxed menu: Enable All Features, Disable
  Default Features, Reset Features to Cargo's Defaults, Refresh). A status row while it reads
  (`Reading the workspace…`, `text_secondary`) or after a failed refresh (`text_dangerous`).
  Then the tree on whole rows, one cell and two per level of indent: a package `▾ probe-core
  0.2.0`, its targets with a kind glyph (`□` lib and proc-macro, `■` bin, `○` example, `✓`
  test, `±` bench, `⋯` build script) and the kind after the name (`demo example, needs extra`,
  `list_text_secondary`), `▶` (run) and `●` (debug) in `icon_green` in two cells each at the
  right end of a target that has them; `▾ Features 2 of 4 on`; a feature `[x] fancy` with what
  it lists after its name, or for one kept on by something else `[x]` in `text_disabled`, the
  name in `list_text_secondary` and the reason (`listed by default, app depends on it`). The
  caveats of the features' rust-analyzer form, one row each in `text_tertiary`, under the list.
  Arrows move and fold, Enter or Space runs, folds or ticks. A failed first read is the empty
  tool (`◆`, `cargo metadata failed`, cargo's words, `[ Refresh ]`).
  M12, the same view for any build tool (the rows are `weep_cargo::build::Node`s; the header's
  word, the `⋯` menu's presets, the empty tool's glyph, title and text are the build tool's
  `Words`): a node with children takes the chevron, one with a check box `[x]`, any other its
  icon's glyph (the kinds above, `$` a script, `≡` a group of choices, the build tool's own
  glyph for a unit). With more than one project (two build tools, or packages no workspace
  joins) each gets a row of its own over its nodes, one level out: `▾ tools/gen Cargo` (its
  folder in the workspace, `.` for the root's, then the build tool's name in
  `list_text_secondary`); one project alone has no such row. A manifest the limit left unread
  is said under the list in `text_tertiary`, with the caveats. The `⋯` menu ends in Expand
  All, Collapse All and Refresh (both IDEs' build tool windows have the three).
- **Coverage** (`coverage.rs`). Row 1: ` Coverage` and the totals `12/17  70.6%` before
  `[ Run ] [ Clear ]`; row 2 the state (what ran and the route in `text_secondary`; `Tests
  failed; …` or a failed run in `text_dangerous`; `Running … under coverage…`). Then a row per
  file ` lib.rs core/src` (the folder in `list_text_secondary`) with the lines `11/12` in a
  10-cell column and the percentage in a 7-cell one, right-aligned, the percentage
  `text_positive` at 80 % and up, `text_dangerous` under 50 %. Enter or a click opens the file
  at its first missed line. With nothing measured: the empty tool (`▌`), its words the reason
  coverage cannot run when it cannot, and `[ Run with Coverage ]`.
- **Run tool, apply fix** (`run_tool.rs`): under a diagnostic with a machine-applicable
  suggestion, a row `Apply fix: <the help's text>` in `link`, clickable; then `Fix applied: …`
  in `text_positive` or `Fix not applied: <why>` in `text_dangerous`. Not wrapped.

### The editor's annotations (M9)

- Line-end notes: after the row's last cell and two blank ones, the worst problem's first
  line and then the related spans' labels, each in its severity's colour, cut with `…` in
  the last free cell before the frame; none under six cells.
- A related span: a dotted stroke along the bottom of its cells, as a weak warning's.
- Gutter marks in the first cell, where `▶` and `●` go: `↓` implemented, `↑` implementing
  (both `icon_green`), `∞` recursive (`icon_blue`). A breakpoint or a run icon takes the
  cell first; the line number stays, as it does beside `▶`.
- Coverage: the right third of the line-status cell (the git bar is its left third; a
  hovered or open hunk fills the cell over it), `icon_green`, `icon_yellow`, `icon_red`.
- The macro expansion: a box under the call's row (above without room), ` Expansion of
  vec!  1-13 of 44 ` set into its top edge, a row a line, long lines cut by the frame;
  it scrolls by rows.

### Snapshots, banners and the Gallery tool (M10)

- **Snapshots tool** (`snapshots_tool.rs`): one row per snapshot, newest first: ` ● ` in
  `text_tertiary`, the changed files (`main.rs, lib.rs +3`, or `Before restore: …`) in
  `list_text`, cut with `…` a blank cell before the time (2026-12-07, before the `…` touched
  it), the time (`10:01 Dec 2, 2026`) in `list_text_secondary` at the right; the
  selected row filled, with `[ Restore ]` after the time. A right click opens the row menu
  (Show Changes, Restore..., Delete...). Empty: the empty tool's rows (`◶`, "No snapshots",
  `[ Make Snapshot ]`).
- **Banners** (`banner.rs`): a floating banner is a box framed in its style's
  `banner.border.*` on `banner.background.*`, the text wrapped in its rows after the icon's
  glyph, the actions right-aligned on the first row: `[ Cancel ]` plain, `[ Reload ]` filled
  with the style's button colours, links in `link`, `×` for the cross. An inline banner is the
  same rows on `banner.inline.background` with no frame.
- **Gallery tool** (`gallery_tool.rs`): ` Banners`, then each example as a section rule with
  its name set in, the banners stacked with a blank row between, a variation's label in the
  first 14 cells; scrolled by whole rows.

### Symbols tool (M12, `structure_tool.rs`)

The outline of the active editor's file on whole rows, as the hierarchy tool's: one cell,
two per level of indent, `▾`/`▸` in two cells for a node with members (two blanks on a
leaf), the kind's glyph in two cells in its colour (`list_popup::icon_glyph`, Goto's:
`◇` in `icon_green` for a trait, an interface or an impl, in `icon_blue` for the other
types, so a struct and its impl, whose rows read alike, differ as Fleet's `T` and `I` badges
do), the signature in `list_text` (`list_text_focused` on the selected row while the tool has
the focus) cut with `…`; the selected row filled. Scrolled by rows with the bar on the
island's frame. The rows are the fleet skin's (Fleet's per language, `docs/fleet-probe.md`,
"The Symbols tool against Fleet's, per language"): the same symbols, the same text (a JSON
key in its quotes, a heading with its `#`s, a function with its parameters), two cells a
level at every depth (the fleet skin's 24 px then 16 has no cell form). The kinds that
pass added have no glyph of their own and take their nearest kind's: a variable the
constant's `▪`, a JSON object `◇` in `icon_blue`, a JSON array `▪`, a JSX element the
heading's `·` (Fleet's `v` disc, `{}`, `[ ]`, `<>`). The status bar's symbol crumb is
one name in both skins, the innermost symbol's, as Fleet's. Empty: the empty tool's rows (`≡`, "Symbols", then "Open a file to see
its symbols", "This file type is not supported" or "No symbols in this file").

### TODO tool (M12, `todo_tool.rs`)

- Row 1: a rule with the counter set in (the Search tool's words, `3 results in 2 files`, or a
  bad pattern's error in `text_dangerous`) and `[Refresh]` at its right end, as the
  Search tool's `[≡]` and the Problems tool's `[Sort]` (the font has no `↻`; 2026-12-07, before
  `[↻]`, drawn from a fallback font).
- Then the Search tool's result rows (`search_tool::ResultList::tui_row`): a file row
  `▾ ◆ name  dir` (the blank cell after the chevron since 2026-12-07) with its count at the right end, a match `├─ 12│ text` with the match
  filled in `search.match.*`; scrolled by whole rows, the bar on the island's right edge.
- Nothing found: the empty tool's rows (`□`, "No TODO items", `[ Refresh ]`; the font has no `☐`).
- In the editor a comment's TODO to the comment's end on its line takes `comment.todo`'s
  colour, as in the Fleet skin.

### File states (M10, `file_states.rs`)

- A file gone from disk: its tab's title struck through, as in the Fleet skin.
- The read-only card: a box of three rows on `popup_bg`, framed in `popup_border`, its top
  row the one under the caret's, its left on the text column, the words one cell in (no
  lock: the mono font has none).
- The big-file empty state: centred rows, `(!)` in `icon_red`, a blank row, the sentence in
  `text_primary`, a blank row, the two links in `link`, the first filled with
  `list_bg_focused` while the editor has the focus.

### Databases (the databases pack, `docs/databases.md`)

Seen on SQLite under `xprobe.py`, 2026-12-06.

- **Database tool** (`database_tool.rs`). Row 1: ` Connections 2` (the count in
  `text_secondary`) with `[ Refresh ] [ Edit ]` right-aligned. Then the tree on whole rows in
  the Cargo tool's form: one cell in, two per level, `▾`/`▸` in place of the mark on a node
  that opens, a leaf's mark (`▪` column, `*` key, `→` foreign key, `≡` index, `✓` check, `!`
  trigger, `ƒ` routine, `#` sequence) in `text_secondary`, the label, then the note
  (`SQLite 3.54.1`, `TEXT not null`, `current`) a cell after it in `list_text_secondary` (an
  error's words in `text_dangerous`). The connection's button is two cells at the right end:
  `▶` connect in `icon_green`, `■` disconnect. The right-click menu is the boxed menu. Empty:
  the empty tool (`◆`, "Database", the words, `[ Open Connections File ]`).
- **Console.** A `.sql` file's statements take `▶` in the gutter's first cell; the inspections
  underline as problems do. The connection is the last ` text ` segment of the status bar
  (` shop (manual): transaction open `). A click opens a Goto box titled ` Connections `, the
  count at its right end, rows ` ◆ shop  SQLite        this file's ` and
  ` · Open Connections File `, the bottom edge's hints ` ⏎ open  esc close `.
- **Query Output** (`query_output.rs`). Row 1 is the tabs: a cell, `Log`, then per result a
  painted line (`skin::vrule`, geometry, not the `│` glyph) between blank cells and the title,
  ` · ` (`*` when pinned) and ` × `. The shown title is filled with `tab_bg_selected_focused`
  while the tool has the focus, `tab_bg_selected` otherwise. The transaction's words sit at
  the strip's right end. Under it, the log (time in a 13-cell column in `text_tertiary`, the
  entry in its tone, bar on the frame) or the grid.
- **Data grid** (`data_grid.rs`, also a CSV file's table). Cells on the grid: a column is its
  chars with a cell either side, and the line between columns runs through the centre of its
  right cell. The row numbers are a frozen column right-aligned in `line_number`
  (`line_number_current` on the selection's rows), and the header is one frozen row with the
  name in `text_secondary` (`text_primary` over the selection) and the type a cell after it in
  `text_tertiary`. Under the header a rule runs along the row's bottom edge (the sticky lines'
  form) and ends on the last column's line. The selection's cells are filled with
  `list_bg_selected`, the current cell with `list_bg_focused` while focused; there is no
  outline. NULL is `text_disabled`. Pending changes fill whole cells: a changed cell
  `diff_modified_bg`, an added row `diff_added_bg`, a row to delete `diff_deleted_bg` with its
  text struck through, and the row number in the git colours. The cell editor covers its cell
  on `input_bg`, its `›` in the column's first cell so the text keeps its place. Scroll bars: a
  one-cell column at the right and a one-row rail at the bottom, the thumb half a cell thick in
  whole cells. A cut cell's full value and the edit's words or preview take rows under the
  grid behind a `─` rule row (the run tool's form). The footer is one row: `< > >|` (a cell
  either side of each) and `1-500+` at the left, then right-aligned `2 changes` in
  `git_modified_text`, ` +row  -row  revert  sql ` (`sql` filled while the preview shows), a
  blank cell, `[ Submit ]` (filled while there is something to submit), ` export `; a
  read-only result shows `read-only` in place of the edit words. When the row is too narrow,
  the right group takes a second row (seen at 64 columns only).
- Left as found: the result tabs cut a second tab's `×` at the frame when they overflow; the
  grid's vertical thumb starts on the header row; in the tree a node's chevron takes the place
  of its kind's mark, so a table and a view differ only by their group. Not seen in this skin:
  the running statement's mark, export, the password prompt, a page past the first and its
  question.

### The Problems tool (M12, `problems_tool.rs`)

- Row 1: one cell in, the counts as words in their icons' colours (`icon_red`, `icon_yellow`,
  `text_secondary`), two cells apart (`2 errors  1 warning  3 weak warnings`; a kind with none
  is left out), and `[Sort]` right-aligned in `text_secondary`, one cell from the frame. A click
  on the warnings' or the weak warnings' count takes its kind out of the list or puts it back
  (errors always show); a kind left out is drawn in `text_tertiary`. `[Sort]` opens the
  widget's "Sort by" menu.
- Then the list on whole rows (`tui_list`, its scroll bar on the frame). A file's row:
  ` ▾ name folder` (`▸` when closed; the folder in `list_text_secondary`) and the count of its
  listed problems right-aligned, one cell from the frame. A problem's row: three cells in, the
  severity's glyph in its icon's colour (`✗ ▲ △ ●`, the quick fixes popup's), the message on
  one line, then right-aligned who reports it and ` :line:column ` in `list_text_secondary`. A
  message too long is cut with `…`; the place is always whole, and who reports it gets at most
  half of the row.
- A click selects a row; a double click or Enter goes to a problem's place or folds a file
  (the grid's chevron is not a target of its own).
- Empty: the empty tool's rows (`✓`, "No problems found", the description).
- Seen under `xprobe.py` on the Rust fixture, 2026-12-07: the header, a closed file's and the
  open file's rows, the selected row, the warnings filtered out, the empty tool.

### Bookmarks (M12, `bookmarks.rs`, `bookmarks_tool.rs`)

- Gutter: `■` in `icon_yellow` in the fold cell; on a row whose fold cell shows `▾` or `▸`,
  in the first cell when that holds no breakpoint, run icon or gutter mark (the bookmark
  goes over the hint), else not shown. A click on it in the fold cell removes it.
- Bookmarks tool: a file row `▾ ◆ name  dim/dir  2` (`▸` folded; a blank cell between the
  chevron and the glyph, 2026-12-07, before `▾◆`), then a row per bookmark
  `   ■ 12: text` or `   ■ 12: description`: two cells of indent, the glyph in `icon_yellow`,
  a cell, the words in `list_text`; a bookmark whose line was deleted all in `text_tertiary`
  with its line's old text. The selected row filled; while renaming, `12: ` then the field
  (`input_bg`). The empty state as rows (`■`, "Bookmarks"). The gutter's right-click menu
  (Add or Remove Bookmark) is a boxed menu at the cell, from the first cell or the fold cell
  (the number cells keep the editor's menu).
- Seen under `xprobe.py` on a Rust fixture, 2026-12-07: next and previous bookmark, an invalid
  row, the rename field; the author entry's click (the blame column), the gutter marks' clicks,
  `go-to-sub`, `go-to-super` and the type hierarchy's notification; Goto's commit, run, snapshot
  and snippet rows with Enter and `weep/goto/git`; a Cargo target run; Rerun Failed; the
  Problems tool's click, Enter, filter and sort; TODO's `[Refresh]` and empty state; recent
  locations' Delete and Changed chip; the Symbols tool's two switches.

### The web pack (`docs/web.md`)

The pack draws almost nothing new: its surfaces are the forms above (the run icons and their
menu, the Tests tool, the build tool's tool, the toolchain's item and selector, the Debug
tools, the notifications, the Settings rows), filled by other data.

- **File glyphs** (`file_glyph`): `<` in `icon_green` for HTML; `#` for the style sheets, in
  `icon_blue` for CSS, `icon_red` for SCSS and `icon_yellow` for Less (all ASCII, in the mono
  font; Fleet's `<>` and coloured braces and swirl have no one-cell form, and `{` is JSON's).
  `jsonc` files (`tsconfig.json` among them) take JSON's `{` in `icon_green`.
- **A colour in the text** (`BoxKind::Colour`): a straight stroke along the bottom of its cells
  in the colour itself, drawn before a problem's stroke on the same cells, so a problem's lies
  over it. Seen on `red`, `#3366cc` and `rgb(…)`.
- **npm's kind of project** in the build tool's tool: `◇` where cargo's package is `◆`
  (`Words::glyph`, in the bundled JetBrains Mono, checked by hand against its `cmap`: the
  app's glyph test does not read `weep-npm`); a script row is the build tool's `$`. In the
  Fleet skin the same row shows `weep/npm`. With a `Cargo.toml` and a `package.json` the
  tab reads `Cargo and npm`, and each project gets the header row M12 gave several projects
  (`▾ web npm`).
- **Test calls** take the run icon's `▶` in the gutter's first cell on every `describe`, `it`
  and `test` row (seen), as a Rust test does; their run fills the Tests tool's tree as above.
- **A web debug session**: a process is a thread of the one session (`main.js [<pid>]`), so the
  Debug tool's thread list reads as the process list with no new row form; "Starting…" while
  the adapter starts. Not seen in this skin.
- Seen under `xprobe.py`, 2026-12-08 and 09: the page's colours with the style's and the
  script's layers, the file glyphs in the tree and on the tabs, the HTML server's problems, the
  colour strokes; the scripts' run icons, the version hints and findings, the Node.js item and
  the "Toolchains" selector, the npm tool's tree; the test calls' icons and a run in the Tests
  tool. Not seen: the reformat's notifications, the "On reformat" and lookups rows, the
  debugger on a web session, the attach dialog's js-debug choice.

## Checking it

Screenshots of the real window are the test. Where no input can be scripted (macOS without
accessibility permission), `WEEP_KEYS` drives a new window from inside: comma-separated steps of
gpui keystrokes (`cmd-p`, `comma` for `,`), `type:text`, `wait:ms`, and mouse steps in logical
window pixels split by `;`: `move:x;y`, `click:x;y`, `dclick:x;y`, `rclick:x;y`, `shift-click:x;y`, `alt-click:x;y`, `scroll:x;y;dy` (negative
scrolls down), `drag:x1;y1;x2;y2` and `hold:x1;y1;x2;y2` (a drag left pressed, for the ghost).
Run with `--skin tui` and a scratch `WEEP_CONFIG_DIR`, and capture only WEEP's window. Synthetic
input lands only while the window is active, so run one probe at a time.

Open points:
- The documentation box beside the completion box draws its own line next to the completion
  box's frame instead of sharing one column.
- A live window resize is clamped in code (whole rows kept) but not yet seen on screen.

