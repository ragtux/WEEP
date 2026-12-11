//! The colours and fonts the shell paints from, loaded from a Fleet-format
//! theme (`weep-theme`) and turned into gpui values once.
//!
//! The bundled themes under `assets/themes` carry the values JetBrains
//! Fleet 1.48 computes for its own `dark`, `dark_purple` and `light` themes,
//! read off its theme files on 2026-11-01 (`docs/fleet-probe.md`), keyed by
//! Fleet's own names so a theme file written for Fleet loads here unchanged.
//! Every token below names the Fleet key it comes from.

use crate::assets::{self, MONO_FONT, UI_FONT};
use anyhow::{anyhow, Context as _, Result};
use gpui::{px, FontWeight, Global, Hsla, Pixels, Rgba, SharedString, Window};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use weep_theme::Color;

/// Fleet's sizes, in logical pixels at zoom 1.0. Measured on Fleet 1.48.261
/// rendering at 2.76 device pixels per logical pixel (display 1.38 × zoom 2.0)
/// on KDE, then at 1.5 (display 1.5 × zoom 1.0) on Windows; see
/// `docs/fleet-probe.md` for the raw numbers and what is still estimated.
/// The app paints from [`Metrics`], these values times the zoom level.
pub mod metrics {
    /// The row above the islands: the logo, the panel toggles, the workspace
    /// name, the run and search controls. 37 on macOS, where it is also the
    /// title bar holding the traffic lights: Fleet's islands start at 37.0
    /// (fifteenth pass, the first driven one; the fourteenth's 38 was read off
    /// a hand-taken shot).
    pub const TOOLBAR_HEIGHT: f32 = if cfg!(target_os = "macos") { 37. } else { 36. };
    pub const TOOLBAR_BUTTON: f32 = 28.;
    pub const TOOLBAR_GAP: f32 = 4.;
    /// Window edge to the logo's button-sized box (Windows probe: logo centred at 16.7).
    pub const TOOLBAR_PAD_X: f32 = 4.;
    /// The least room between the toolbar's left and right groups (box to
    /// box) before the left group gives way: below it the last left button
    /// and the room shrink together, the button down to its icon (a press
    /// of `TOOLBAR_BUTTON - ICON_SIZE`), then it goes (Collaborate, then
    /// Tools with the separator, then the panel toggles). Measured on Linux
    /// at scale 2, 2026-12-09: Fleet's icons 50 apart when the squeeze
    /// began, so 38 between the boxes (`docs/fleet-probe.md`, "A window
    /// too small for its islands").
    pub const TOOLBAR_GROUPS_GAP: f32 = 38.;
    /// The window's least size: Fleet's window stopped at 352 wide (Linux,
    /// scale 2, 2026-12-09, both screencasts); the height is WEEP's own.
    pub const WINDOW_MIN_WIDTH: f32 = 352.;
    pub const WINDOW_MIN_HEIGHT: f32 = 320.;
    /// Either side of the 1 px separator (Windows probe: button centre to line 22.7 = 14 + 4 + 4.7).
    pub const TOOLBAR_SEPARATOR_MARGIN: f32 = 4.;
    /// The separator's height: 20, 8 to 28 in the 36 px bar (Linux probe, 2026-12-09).
    pub const TOOLBAR_SEPARATOR_HEIGHT: f32 = 20.;
    /// The logo: Fleet's is 16 px of ink, centred at 17 across and 18 down
    /// (Linux probe, 2026-12-09; 16.7 across on Windows), the other icons'
    /// 16 px boxes centred on their 28 px buttons. WEEP's colour face fills
    /// a 16 px box, held this far in from its box's right so its centre
    /// lands 1 left of the button's.
    pub const LOGO_SIZE: f32 = 16.;
    pub const LOGO_INSET_RIGHT: f32 = 2.;
    pub const ICON_SIZE: f32 = 16.;
    /// The Markdown preview (`markdown_preview.rs`). Fleet's is Chromium with
    /// its own stylesheet, and its JCEF never painted on the probe's display
    /// (`docs/fleet-probe.md`, "Ported leftovers: markdown-port"): every size
    /// of the page is an estimate, a GitHub-like reading page in Fleet's
    /// fonts. Prose at 14 on 22 px lines; headings 2, 1.5, 1.25, 1, 0.875
    /// and 0.85 of it.
    pub const MD_PADDING_X: f32 = 24.;
    pub const MD_PADDING_Y: f32 = 16.;
    pub const MD_FONT_SIZE: f32 = 14.;
    pub const MD_LINE_HEIGHT: f32 = 22.;
    pub const MD_H1: f32 = 28.;
    pub const MD_H2: f32 = 21.;
    pub const MD_H3: f32 = 17.5;
    pub const MD_H4: f32 = 14.;
    pub const MD_H5: f32 = 12.25;
    pub const MD_H6: f32 = 11.9;
    /// Between blocks, and below an h1 or h2's rule.
    pub const MD_BLOCK_GAP: f32 = 12.;
    /// Between tight list items.
    pub const MD_ITEM_GAP: f32 = 4.;
    /// A list item's marker column.
    pub const MD_LIST_INDENT: f32 = 24.;
    pub const MD_QUOTE_BAR: f32 = 3.;
    pub const MD_QUOTE_GAP: f32 = 12.;
    pub const MD_CODE_PADDING: f32 = 12.;
    pub const MD_CODE_RADIUS: f32 = 6.;
    pub const MD_CELL_PADDING_X: f32 = 12.;
    pub const MD_CELL_PADDING_Y: f32 = 6.;
    pub const MD_TASK_BOX: f32 = 13.;
    /// The gap between the editor and the preview, in the window's
    /// `background.primary` (Fleet 1.48 on Linux at scale 2, `f-find.png`:
    /// 4 device px of #090909 at 1646-1649 between halves of 447).
    pub const MD_SPLIT_LINE: f32 = 2.;
    /// The line stops this far short of the island's edge, so island colour
    /// parts it from the gap under the island (Fleet 1.48 on Linux at scale
    /// 2, a screencast, "The Markdown split dragged": the line ends at 839,
    /// the island's last row is 851). Right: at the bottom only, the top
    /// meeting the tab row; Below: at both ends (estimate, not shown).
    pub const MD_SPLIT_INSET: f32 = 6.;
    /// The line's hit zone across it, centred on it, over both halves
    /// (estimate: the island gap's, `ISLAND_MARGIN`).
    pub const MD_SPLIT_HIT: f32 = 8.;
    /// The least either half keeps while the line is dragged or the tab
    /// shrinks (estimate: `SPLIT_MIN`'s; not reached in the screencast).
    pub const MD_SPLIT_MIN: f32 = 73.;
    /// The preview's layout buttons under the status badge (Fleet 1.48 on
    /// Linux, `fleet-hover-crop.png` and `h1-c.png`): a 31 px square, or
    /// with the preview hidden and the pointer on it a 79 x 31 group of three
    /// 24 px cells padded 3.5 each side; the right edge 15.5 in from the
    /// tab body's, the top 40.5 under it (14.5 under the badge's box);
    /// a 1 device px border, radius 4.
    /// The group slides open and shut in about 100 ms, its other two
    /// buttons fading with it (the user's screencast of Fleet 1.48,
    /// 2026-12-08: three of its frames at 30 a second; an estimate).
    pub const MD_LAYOUT_SLIDE_MS: f32 = 100.;
    pub const MD_LAYOUT_BUTTON: f32 = 31.;
    pub const MD_LAYOUT_CELL: f32 = 24.;
    pub const MD_LAYOUT_PAD: f32 = 3.5;
    pub const MD_LAYOUT_RIGHT: f32 = 15.5;
    pub const MD_LAYOUT_TOP: f32 = 40.5;
    pub const MD_LAYOUT_RADIUS: f32 = 4.;
    /// Windows caption buttons drawn into the toolbar: each 46.67 wide, the
    /// toolbar's full height, a 10 px glyph (batch 1).
    pub const CAPTION_BUTTON_WIDTH: f32 = 46.67;
    pub const CAPTION_GLYPH: f32 = 10.;
    /// Linux, the window decorated by WEEP: Fleet's three round caption
    /// buttons, 20 across, the last one's centre 23 from the window's right
    /// edge (measured, `docs/fleet-probe.md`, "The frame on Linux").
    pub const LINUX_CAPTION_BUTTON: f32 = 20.;
    pub const LINUX_CAPTION_END: f32 = 13.;
    /// Between two caption buttons, and from the Settings button's box to
    /// the first: closer than Fleet's 20 and 27 (the owner's ask,
    /// 2026-12-11, a deviation from Fleet).
    pub const LINUX_CAPTION_GAP: f32 = 8.;
    pub const LINUX_CAPTION_LEAD: f32 = 10.;
    /// The glyph in a round caption button (an estimate).
    pub const LINUX_CAPTION_GLYPH: f32 = 8.;
    /// The band along a client-decorated window's edges that resizes it, and
    /// how far from a corner the band resizes both ways (WEEP's own, estimates).
    pub const RESIZE_BAND: f32 = 5.;
    pub const RESIZE_CORNER: f32 = 14.;
    /// The corners of a window WEEP decorates itself on Wayland (WEEP's own,
    /// an estimate; Fleet's window there is square).
    pub const WINDOW_CORNER_RADIUS: f32 = 10.;
    /// macOS: the toolbar's left padding past the traffic lights, so the
    /// left panel toggle's glyph starts 85 from the window edge as Fleet's does
    /// (fourteenth pass). The system draws the lights at their own size, so
    /// this one is not zoomed.
    pub const TRAFFIC_LIGHTS_WIDTH: f32 = 78.;
    /// macOS: where WEEP places the close button's frame. Fleet's lights are
    /// 12 across and 20 apart with the first centred at (17.75, 17.75); the
    /// system draws WEEP's at its own 14 and 23 (macOS 26), so WEEP centres its
    /// first light where Fleet's is (fourteenth pass).
    pub const TRAFFIC_LIGHT_X: f32 = 11.;
    pub const TRAFFIC_LIGHT_Y: f32 = 11.;
    /// The window title in the toolbar: the workspace name truncated at 270,
    /// 16 to the branch icon, 8 to the branch name, centred on the window (batch 1).
    pub const TITLE_NAME_MAX_WIDTH: f32 = 270.;
    pub const TITLE_BRANCH_GAP: f32 = 16.;
    pub const TITLE_BRANCH_ICON_GAP: f32 = 8.;
    /// The workspace menu (a click on the name; `docs/fleet-probe.md`,
    /// "Workspace menu"): the name's button 6 either side of its ink, the
    /// menu's left on the button's, its top on the toolbar's bottom edge
    /// (`f-wsmenu-01`, scale 2). The frame grows with its rows up to 400,
    /// recent paths then cut with "..." (the owner's shot at 150 %: 599
    /// device px). Pad and width are estimates.
    pub const WORKSPACE_NAME_PAD: f32 = 6.;
    pub const WORKSPACE_MENU_MAX_WIDTH: f32 = 400.;
    /// The margin between the window edge and an island, and between two islands;
    /// the gap is also the splitter's hit zone (batch 2).
    pub const ISLAND_MARGIN: f32 = 8.;
    /// The resize highlight's line down the middle of a hovered gap: 371-373 in the
    /// 368-376 gap (Linux, 2026-12-05, "The resize highlight").
    pub const RESIZE_LINE: f32 = 2.;
    /// How far a junction's hit zone (where an upright gap meets a level one; WEEP's own,
    /// Fleet has none) reaches past the 8 x 8 crossing on each side: a 16 x 16 zone, so a
    /// gap is still taken alone 4 px past it. An estimate ("Junctions").
    pub const JUNCTION_REACH: f32 = 4.;
    /// The strip under the islands (the status bar's top) that pulls a closed bottom panel open
    /// (estimate: Fleet opens a closed panel by a drag from the window's edge,
    /// user report 2026-12-08; the strip's depth is unmeasured).
    pub const PANEL_EDGE_GRIP: f32 = 4.;
    /// The window's right margin: 6 on Windows, where the islands and the
    /// scrollbar end at 1274 in a 1280 window (batches 1 and 3); 8 on macOS,
    /// where Fleet's end at 1272 like its left margin (fifteenth pass), and on
    /// Linux (M10 pass, editor probe).
    pub const ISLAND_MARGIN_RIGHT: f32 = if cfg!(windows) { 6. } else { 8. };
    pub const ISLAND_RADIUS: f32 = 8.;
    /// Fleet's Files island in a fresh 1280 × 800 window (Windows probe, batch 1).
    pub const LEFT_PANEL_WIDTH: f32 = 360.;
    /// The right island in a fresh window is the left's width; the bottom island
    /// is 300 tall in an 800 window (batch 2).
    pub const RIGHT_PANEL_WIDTH: f32 = 360.;
    pub const BOTTOM_PANEL_HEIGHT: f32 = 300.;
    /// A side panel's gap dragged inward stops the panel at this width and
    /// holds it there while the pointer goes on; it reopens at this width
    /// (batch 2; the hold measured on Linux, "A panel's gap dragged past its
    /// minimum", 2026-12-09).
    pub const PANEL_MIN_WIDTH: f32 = 200.;
    /// The bottom panel's least height, held as the side panels' width is
    /// (measured on Linux, 2026-12-09: the island stopped at 572-772).
    pub const PANEL_MIN_HEIGHT: f32 = 200.;
    /// The editor region's least size while the window narrows or lowers:
    /// it gives way first, down to this, then the right panel (to its
    /// minimum, then pushed out past the window's edge), then the left
    /// panel; the bottom panel likewise gives way below it. Measured on
    /// Linux at scale 2, 2026-12-09 (a screencast of Fleet's window
    /// dragged in from its corner: the editor island held at 387 x 274
    /// device px while the panels went on).
    pub const EDITOR_MIN_WIDTH: f32 = 194.;
    pub const EDITOR_MIN_HEIGHT: f32 = 137.;
    /// A panel held at its minimum collapses once the pointer asks for less
    /// than this, and a collapsed one dragged back out opens at its minimum
    /// once the pointer asks for this much: the left, right and bottom panels
    /// all held to 100 and collapsed at 98 (Linux, 2026-12-09). Half the
    /// minimum on every side; which of the two Fleet means is not told apart.
    pub const PANEL_COLLAPSE_SIZE: f32 = 100.;
    /// A tool panel's own tab row ("Files", "Search", "Git", "History", "+").
    pub const PANEL_TAB_HEIGHT: f32 = 28.;
    pub const PANEL_TAB_RADIUS: f32 = 6.;
    /// A text panel tab's padding, selected or not: Fleet's tabs keep their
    /// places when another is selected (M10 merged-tree pass, `git-fleet-git-tool`:
    /// Files 14-56 around its label 21-49, the labels at 21, 67, 130.5, 168.5
    /// with Files or Git selected). The selected-only 6 against 9 was the
    /// batch 3 estimate.
    pub const PANEL_TAB_PAD_X: f32 = 6.;
    /// The extra room after a text tab: its box ends 5 before the next one's
    /// (Files 56, Search's box from 61; Git's box 121 after Search's 116).
    pub const PANEL_TAB_MARGIN_RIGHT: f32 = 3.;
    /// A short label's tab is this wide with the label centred (Git: 121-157
    /// around 130.5-147.5).
    pub const PANEL_TAB_MIN_WIDTH: f32 = 36.;
    pub const PANEL_TAB_GAP: f32 = 2.;
    /// The `+` box sits 4 after the last tab (its glyph is 21.3 past History's text).
    pub const PANEL_TAB_PLUS_GAP: f32 = 4.;
    /// A row with more tabs than fit (`docs/fleet-probe.md`, "A panel's tab
    /// row too narrow for its tabs", Linux at scale 2): the `+` box keeps
    /// its place 4 inside the island's right edge (336-364 in the island to
    /// 368), the tabs scroll from the island's left edge to the `+` box, and
    /// an end with tabs beyond it fades to the island's colour over 12 px
    /// (a straight ramp, 180-192 before a `+` box from 192).
    pub const PANEL_TAB_PLUS_RIGHT: f32 = 4.;
    pub const PANEL_TAB_FADE: f32 = 12.;
    /// A wheel notch moves the row 30 px; gpui's notch is three lines.
    pub const PANEL_TAB_WHEEL_LINE: f32 = 10.;
    /// The row's scroll bar: a thumb 2 px thick on the island's top edge
    /// from 7 px inside its left one, seen for a while after the wheel
    /// (Fleet's is there 0.7 s after a notch, dimmer, and gone at 1.7 s:
    /// the time here is an estimate, and WEEP's goes without dimming).
    pub const PANEL_TAB_BAR: f32 = 2.;
    pub const PANEL_TAB_BAR_INSET: f32 = 7.;
    pub const PANEL_TAB_BAR_MS: u64 = 700;
    pub const PANEL_HEADER_PAD_TOP: f32 = 6.;
    pub const PANEL_HEADER_PAD_BOTTOM: f32 = 5.;
    pub const PANEL_PAD_X: f32 = 6.;
    /// The terminal (M5, batch 9, `docs/fleet-probe.md` eleventh pass): the
    /// grid's inset from the island. The text starts 8 in, as the panel's
    /// 6 plus the tab row's own inset; the first row's glyphs sit 1.33 under
    /// the tab row's 5 px bottom padding (the "P" of "PowerShell" tops at
    /// 518.67 in both editors once this is 1.33).
    pub const TERMINAL_PAD_X: f32 = 8.;
    pub const TERMINAL_PAD_TOP: f32 = 4. / 3.;
    /// Measured (M10 leftovers, `terminal-scroll`): none. The rows' room
    /// runs to the island's bottom, where the last row ends at the bottom
    /// of the scrollback (Fleet's `seq 1 200`: the prompt's row 750-772);
    /// the slack of a part row lies above, from the scrollback.
    pub const TERMINAL_PAD_BOTTOM: f32 = 0.;
    /// The pixels the terminal scrolls for each line gpui reports from the
    /// wheel: Fleet moves 30 px a notch, not row-aligned (M10 leftovers,
    /// `terminal-scroll` on Linux: cap tops 514, 522, 530, 524, 532 after
    /// 0, 1, 2, 4 and 5 notches), and gpui reports a notch as 3 lines on
    /// Linux. Measured on Linux; Windows and macOS not seen.
    pub const TERMINAL_WHEEL_LINE_PX: f32 = 10.;
    /// The scroll-to-bottom button (`scrollToBottom.*`): batch 9 saw none
    /// while scrolled back and idle, so WEEP shows one only while output
    /// arrives behind the scrolled view (estimate, as are its size and inset).
    pub const SCROLL_TO_BOTTOM_SIZE: f32 = 28.;
    pub const SCROLL_TO_BOTTOM_MARGIN: f32 = 12.;
    /// A terminal's panel tab (batch 9): the tool icon 6 in (16 px, its
    /// ink at 389.33 in a tab whose border starts at 381.33), the label 4
    /// after it, then a 16 px close box flush with the tab's right border
    /// (the cross's ink at 468-476, the border at 480-481.33). The next tab's
    /// border and the `+` both sit 2.67 further than after a text tab.
    pub const PANEL_TAB_ICON_PAD: f32 = 6.;
    pub const PANEL_TAB_ICON_GAP: f32 = 4.;
    pub const PANEL_TAB_CLOSE_MARGIN: f32 = 8. / 3.;
    /// An empty panel: a 24 px icon, 20, the 16 px title on a 20 line, 6, the
    /// 13 px description on a 16 line, 10, a 24 px button; left-aligned in a box
    /// inset 15 % of the island's width, vertically centred (batch 2).
    pub const EMPTY_PANEL_ICON: f32 = 24.;
    pub const EMPTY_PANEL_GAP_ICON: f32 = 20.;
    pub const EMPTY_PANEL_TITLE_SIZE: f32 = 16.;
    pub const EMPTY_PANEL_TITLE_LINE: f32 = 20.;
    pub const EMPTY_PANEL_GAP_TITLE: f32 = 6.;
    pub const EMPTY_PANEL_TEXT_LINE: f32 = 16.;
    pub const EMPTY_PANEL_GAP_TEXT: f32 = 10.;
    pub const EMPTY_PANEL_INSET: f32 = 0.15;
    /// M10 (start-forms): the shortcut tiles of the editor's empty pane
    /// (`editor-empty-tiles.png`, `f-start.png`, Linux, scale 2): 200 x 76,
    /// 10 apart, radius 6 (12 device px of curve); inside, 16 in from the
    /// left, the chord's 16 px line 16 from the top, 12, the label's line,
    /// 16 to the bottom (cap tops 233 and 261 in a tile at 214). The row of
    /// three is 620 wide, centred in the island.
    pub const TILE_WIDTH: f32 = 200.;
    pub const TILE_HEIGHT: f32 = 76.;
    pub const TILE_GAP: f32 = 10.;
    pub const TILE_RADIUS: f32 = 6.;
    pub const TILE_PAD: f32 = 16.;
    pub const TILE_LINE: f32 = 16.;
    pub const TILE_LINE_GAP: f32 = 12.;
    pub const TILES_WIDTH: f32 = 620.;
    /// Where the empty pane's column sits: 10 from the island's top, then
    /// 30 % of what is left over the column (70 % under it). Measured at
    /// three island heights (736, 528, 428: the tiles' tops 178, 115.5 and
    /// 85.5 below the island's) and with 0, 2 and 5 recent files, all
    /// within 1 px (`f-bottom-*.png`, `f-recent*.png`).
    pub const EMPTY_PANE_TOP: f32 = 10.;
    pub const EMPTY_PANE_TOP_SHARE: f32 = 0.3;
    /// An island too narrow for the 620 keeps the column 16 from either
    /// side, the three tiles sharing the rest alike (10 apart): 168 of an
    /// island of 200 and 256 of 288, tiles 49.3 and 78.7 wide (the user's
    /// shots of Fleet, scale 2). Each tile's lines are cut with "...", and
    /// a line where not even its first character and the "..." fit goes
    /// blank; a recent row's path is cut in its middle down to "...".
    pub const EMPTY_PANE_SIDE: f32 = 16.;
    /// "No recent files" (semibold on a 20 line) 47 under the tiles, 3.5
    /// over the 13 px hint on a 16 line (ink 341-353 and 363.5-374), both
    /// at the tiles' text inset. 15 px, not the empty panel's 16: its "N"
    /// is 11 tall and 9.5 wide, the line 104.5 wide (16 px gave 12, 10, 111).
    pub const EMPTY_PANE_TITLE_SIZE: f32 = 15.;
    pub const EMPTY_PANE_TITLE_GAP: f32 = 47.;
    pub const EMPTY_PANE_HINT_GAP: f32 = 3.5;
    /// "Recent Files" (13 px, `text.secondary`, 8 in from the tiles' left)
    /// 23 under the tiles on a 16 line, 13 over the first row; rows 32 tall
    /// at a 34 pitch across the tiles' width, radius 4, the first one
    /// selected (`listItem.background.focused`); the icon 12 in, the name
    /// 4 after it, the path in the secondary colour 4 after the name
    /// (`f-recent5.png`: 330 + 12 = 342, name at 362).
    pub const RECENT_HEADER_GAP: f32 = 23.;
    pub const RECENT_HEADER_INSET: f32 = 8.;
    pub const RECENT_LIST_GAP: f32 = 13.;
    pub const RECENT_ROW_HEIGHT: f32 = 32.;
    pub const RECENT_ROW_GAP: f32 = 2.;
    pub const RECENT_ROW_PAD: f32 = 12.;
    /// At most this many recent files (estimate: Fleet showed all five it had).
    pub const RECENT_MAX_ROWS: usize = 10;
    /// M10 (start-forms): the startup page (`empty-state-last-window.png`,
    /// `f-startpage.png`; Linux, scale 2, the island 8-1272 x 36-772). A
    /// list 200 wide (rows 28 tall, the selected one
    /// `listItem.background.selected`, the 16 px icon 9 in, the label 30 in),
    /// 32 to the main column, 620 wide: the whole 852 centred in the island
    /// (214-414, 446-1066). The main column: the title row (28, "Workspaces"
    /// 20 px semibold, cap top 195 in a row at 188, a search button at its
    /// right end), 24, the tiles (76 tall, 12 apart: 199 x 76 at 446, 657,
    /// 867.5; the icon's 16 px line 16 down, the label's 16 px line 16 over
    /// the bottom, both 16 in), 24, the recent workspaces as 58 px rows
    /// (the name over the path, 12 in; ink 352.5-366 and 376.5-390 in a row
    /// at 340, so two 24 px lines from 7 down), a "⋮" button (20 px, 12 from
    /// the right, 9 down; the search button the same 20 px at the title row's
    /// end). The page's top: 152 under the island's (measured
    /// at one window height only, an estimate for others). The version 10
    /// from the island's right and bottom.
    pub const START_LIST_WIDTH: f32 = 200.;
    pub const START_COLUMN_GAP: f32 = 32.;
    pub const START_ROW: f32 = 28.;
    pub const START_LIST_ICON_INSET: f32 = 9.;
    pub const START_LIST_LABEL_INSET: f32 = 30.;
    pub const START_TITLE_SIZE: f32 = 20.;
    pub const START_SECTION_GAP: f32 = 24.;
    pub const START_TILE_GAP: f32 = 12.;
    pub const START_WS_ROW: f32 = 58.;
    pub const START_WS_PAD_X: f32 = 12.;
    pub const START_WS_PAD_TOP: f32 = 7.;
    pub const START_WS_LINE: f32 = 24.;
    pub const START_WS_ROW_GAP: f32 = 2.;
    pub const START_MORE: f32 = 20.;
    pub const START_MORE_RIGHT: f32 = 12.;
    pub const START_MORE_TOP: f32 = 9.;
    pub const START_TOP: f32 = 152.;
    pub const START_VERSION_INSET: f32 = 10.;
    /// The version's line 5.5 over the island's bottom (its ink 750.5-761
    /// against the island's 772).
    pub const START_VERSION_BOTTOM: f32 = 5.5;
    /// An empty tool (twenty-fourth pass: the Breakpoints tool without
    /// breakpoints, `rest8-fleet-bp-gutter-alt.png`, and the Debug tool
    /// without a session, `rest13-fleet-after.png`): the empty panel's 24 px
    /// icon (the ring's 18 px ink centred in it) and its 20 gap, the title
    /// 14.67 px semibold (the ink of "Breakpoints" 85.5 wide and of "Debug"
    /// 46, Inter's 85.05 and 46.6 at 14.67) on the empty panel's 20 line,
    /// 2.67 (the title's baseline 20 above the text's), the 13 px text on 16
    /// lines, 12 (the button's top 11.7 under the last line), the 24 px
    /// button. The block is 191 wide (its left edge 84.5 into the 360 px
    /// island on both shots; the text wraps between 173.5 and 206), its rows
    /// left-aligned, centred in the area under the tool's tab row (its
    /// centre at 425.5 in an island 38..772.5 on both shots).
    pub const EMPTY_TOOL_WIDTH: f32 = 191.;
    pub const EMPTY_TOOL_TITLE_SIZE: f32 = 44. / 3.;
    pub const EMPTY_TOOL_GAP_TITLE: f32 = 8. / 3.;
    pub const EMPTY_TOOL_GAP_TEXT: f32 = 12.;
    /// Padding above the centred block: WEEP's first replay (debug-rest)
    /// put both empty tools 1.5-2 px above Fleet's (Breakpoints' ring top
    /// 377.5 against 379.5, Debug's icon 350 against 351.5).
    pub const EMPTY_TOOL_DROP: f32 = 3.5;
    /// Fleet's secondary button ("Open Tool", batch 2): 24 tall, 92.7 wide for
    /// its 63.3 px label: 6 px padding, a 4 px gap, the chevron in a 12 px box.
    /// The radius is an estimate.
    pub const BUTTON_HEIGHT: f32 = 24.;
    pub const BUTTON_PAD_X: f32 = 6.;
    pub const BUTTON_ICON_GAP: f32 = 4.;
    pub const BUTTON_CHEVRON_BOX: f32 = 12.;
    pub const BUTTON_RADIUS: f32 = 4.;
    /// The keyboard focus ring: 2 px of `focusOutline` outside a 1 px `border.focused` (batch 2).
    pub const FOCUS_OUTLINE: f32 = 2.;
    pub const TREE_ROW_HEIGHT: f32 = 26.;
    /// The selected or hovered row's background is 24 tall inside the 26 px pitch.
    pub const TREE_ROW_INSET: f32 = 1.;
    pub const TREE_ROW_RADIUS: f32 = 4.;
    pub const TREE_ROOT_PAD_LEFT: f32 = 14.;
    pub const TREE_PAD_LEFT: f32 = 5.;
    pub const TREE_INDENT: f32 = 16.;
    pub const TREE_ICON_GAP: f32 = 5.;
    /// M12: the Symbols tool's indent per level (`structure_tool.rs`), measured off
    /// Fleet's Symbols tool at scale 2 (48 device px from a member's icon to its item's).
    pub const SYMBOLS_TREE_INDENT: f32 = 24.;
    /// Each level after the first is in by less (32 device px from a second-level
    /// icon to a third-level one, and so on down a JSON file's nested objects).
    pub const SYMBOLS_TREE_INDENT_DEEPER: f32 = 16.;
    /// The `{}`, `[ ]` and `<>` of a JSON object, a JSON array and a JSX element, drawn
    /// in the badge's colour with no disc (`structure_tool::badge`): JetBrains Mono at
    /// 13, bold (estimate: Fleet's are pictures about 26 device px wide and 22 tall).
    pub const SYMBOL_BADGE_GLYPH: f32 = 13.;
    /// The kind badges in the 16 px icon box of a symbol row (`structure_tool::badge`),
    /// measured off Fleet's Symbols tool at scale 2: a disc 26 device px across, a
    /// module's square 24 with corners about 4 round, a letter 16 device px tall (cap
    /// height 8, so JetBrains Mono at 11).
    pub const SYMBOL_BADGE_DISC: f32 = 13.;
    pub const SYMBOL_BADGE_SQUARE: f32 = 12.;
    pub const SYMBOL_BADGE_SQUARE_RADIUS: f32 = 2.;
    pub const SYMBOL_BADGE_LETTER: f32 = 11.;
    /// The editor island's tab row: tabs 28 tall in a 40 px band.
    pub const EDITOR_TAB_BAR_HEIGHT: f32 = 40.;
    pub const EDITOR_TAB_HEIGHT: f32 = 28.;
    pub const EDITOR_TAB_RADIUS: f32 = 6.;
    /// The selected tab's border: 1 px on whole device pixels (`device_line`), which is 2
    /// device px both at 1.5 (the 1.33 logical of the Windows probe) and at 2 (1 logical:
    /// Linux, M10 pass, `editor`, where 1.33 drew 3 device px against Fleet's 2).
    pub const EDITOR_TAB_BORDER: f32 = 1.;
    /// Inside the tab, after its 1.33 border: 4, icon 16, 5, title, 1, close 16, 2
    /// (Windows probe, glyph extents: the selected tab is 93.3 wide around a 47.3
    /// px title, its close glyph 0.7 after the title's ink).
    pub const EDITOR_TAB_PAD_LEFT: f32 = 4.;
    pub const EDITOR_TAB_PAD_RIGHT: f32 = 2.;
    pub const EDITOR_TAB_GAP: f32 = 4.;
    pub const EDITOR_TAB_ICON_GAP: f32 = 5.;
    pub const EDITOR_TAB_CLOSE_GAP: f32 = 1.;
    /// A modified tab: a 4 px dot in an 8 px box between the title and the close box (batch 3).
    pub const EDITOR_TAB_DOT: f32 = 4.;
    pub const EDITOR_TAB_DOT_BOX: f32 = 8.;
    /// VS Code's unsaved dot in place of the ×, the × showing while the
    /// pointer is on the tab (or the switcher's row): WEEP's own, at the
    /// owner's ask (2026-12-10), in place of Fleet's dot beside the ×. An
    /// 8 px solid circle centred in the 16 px close box (estimate).
    pub const DIRTY_DOT: f32 = 8.;
    /// An overflowing tab row shows a 16 px chevron box at either end (batch 3).
    pub const EDITOR_TAB_SCROLL_BOX: f32 = 16.;
    /// A dragged tab's ghost: the tab inside a 2 px ring (batch 3).
    pub const EDITOR_TAB_DRAG_RING: f32 = 2.;
    /// Tab dragging and splits (`docs/fleet-probe.md`, "Tab dragging and
    /// splits", Linux, 2026-12-05). A press becomes a drag at 6 px of motion
    /// (5 does nothing; measured). The ghost is the tab where the pointer
    /// holds it, the 2 px ring outside it (`EDITOR_TAB_DRAG_RING`).
    pub const DRAG_THRESHOLD: f32 = 6.;
    /// The ghost keeps to a tab row's line while the pointer is in the row
    /// and comes free the moment it leaves: no slack (measured, Linux
    /// 2026-12-06: locked with the pointer at y 36 and 74 of the row 36-76,
    /// free at 32 and 76; `tiling::ghost_row`).
    pub const GHOST_ROW_SLACK: f32 = 0.;
    /// What the ghost covers in a tab row shows through it blurred (Fleet's
    /// backdrop blur; gpui has none). A covered label is taken as a box of
    /// its text colour at `GHOST_FROST_INK` (the share of the box its
    /// glyphs ink) `GHOST_FROST_INSET` inside its line box, an icon the
    /// same inside its 16 px box, both blurred by a Gaussian of
    /// `GHOST_FROST_SIGMA` (gpui's shadow; `drag_ghost::smudge`). Fitted
    /// to one profile across Fleet's ghost over Cargo.toml's label (Linux,
    /// 2026-12-06: background `#191919`, the blur rising to `#464646` and
    /// back over about 28 px, half height 14 px apart): estimates.
    pub const GHOST_FROST_SIGMA: f32 = 5.;
    pub const GHOST_FROST_INSET: f32 = 3.;
    pub const GHOST_FROST_INK: f32 = 0.33;
    /// The drop zones on a split: the outer 20 % of its width, the outer 25 %
    /// of its height (measured on two sizes). A panel's top and bottom zones
    /// are 25 % too (measured); the bottom panel's left and right zones were
    /// seen, their width not measured (estimate: 25 %).
    pub const DROP_ZONE_X: f32 = 0.20;
    pub const DROP_ZONE_Y: f32 = 0.25;
    pub const PANEL_DROP_ZONE: f32 = 0.25;
    /// The outer 10 % of the editor area beside a closed panel opens it for
    /// the drag (measured: 88 of 896, 72 of 736).
    pub const PANEL_BAND: f32 = 0.10;
    /// The drop target's frame: 2 px thick, 2 px outside the island, in the
    /// middle of the 8 px gap (measured: 4 device px at 744-747 beside an
    /// island from 752, scale 2).
    pub const DROP_FRAME: f32 = 2.;
    pub const DROP_FRAME_GAP: f32 = 2.;
    /// The frame is `dragAndDrop.border.highlight` near the pointer and
    /// fades to `dragAndDrop.border.default`: full within a tenth of the
    /// reach, then straight down to nothing at the reach, which is 0.6 of
    /// the target's shorter side (a fit to three shots: 442 of 736 on a
    /// split, 216 of 360 on the left panel; the blue channel read every
    /// 30 px along the frame).
    pub const DROP_FRAME_REACH: f32 = 0.6;
    pub const DROP_FRAME_CORE: f32 = 0.1;
    /// A panel's half keeps at least 73 px (measured); an editor split's
    /// least was not measured and takes the same (estimate).
    pub const PANEL_HALF_MIN: f32 = 73.;
    pub const SPLIT_MIN: f32 = 73.;
    /// The gutter: line numbers right-aligned at `GUTTER_NUMBER_RIGHT`, text from `GUTTER_WIDTH`.
    /// Both are the least: the numbers' column starts `GUTTER_NUMBER_LEFT` in and holds the
    /// line count's digits, at least three, so a larger `editor.fontSize` or a file of 1000
    /// lines moves the numbers' right edge, and the chevron and the text with it (eighteenth
    /// pass: 40.8 and 66.8 at 16 px, 43.2 and 69.2 for 1000 lines at 13).
    pub const GUTTER_NUMBER_RIGHT: f32 = 36.;
    pub const GUTTER_WIDTH: f32 = 62.;
    pub const GUTTER_NUMBER_LEFT: f32 = 12.;
    pub const EDITOR_FONT_SIZE: f32 = 13.;
    /// 33 device px at 1.5 (Windows probe); 60 at 2.76 (KDE probe) agrees with 22.
    pub const EDITOR_LINE_HEIGHT: f32 = 22.;
    /// Lines of empty space the editor scrolls past its end: Fleet's thumb for a
    /// 38-line file in a 696 px view was 523 px, which fits 4 lines (Windows probe).
    pub const EDITOR_OVERSCROLL_LINES: f32 = 4.;
    /// Lines Fleet keeps between the caret's row and the view's top and bottom edges as
    /// the caret moves (M10 pass, Linux, `thousand.txt`: after Page Down and Down the
    /// caret's row ends 44 above the island's bottom, after Page Up and Up it starts 22
    /// under the text area's top; Ctrl+End on `main.rs` leaves two empty rows under 37).
    pub const EDITOR_SCROLL_MARGIN_TOP_LINES: f32 = 1.;
    pub const EDITOR_SCROLL_MARGIN_BOTTOM_LINES: f32 = 2.;
    /// Columns kept between the caret and the text area's left and right edges as
    /// the view scrolls sideways to follow it, without soft wrap (estimate: Fleet
    /// follows the caret, user report 2026-12-08; its margin is unmeasured).
    pub const EDITOR_SCROLL_MARGIN_COLUMNS: f32 = 4.;
    pub const CARET_WIDTH: f32 = 2.;
    /// A selection is one shape over its rows, rounded where its outline
    /// turns, convex and concave alike (`editor/selection_shape.rs`). Fitted
    /// on the user's Fleet shot at scale 2: convex corners 7.6, concave 8.0
    /// device px; one radius for both is the estimate, 3.8 because the same
    /// fit on WEEP's own shot reads 0.2 to 0.4 px over what it paints. An empty
    /// selected row's stub is 8.0 device px wide from the text start
    /// (156.6-164.6).
    pub const SELECTION_RADIUS: f32 = 3.8;
    pub const SELECTION_EMPTY_LINE_WIDTH: f32 = 4.;
    /// The identifier-under-caret box is 0.67 in from the line's top and bottom
    /// with about 2 px of rounding (batch 5).
    pub const OCCURRENCE_INSET: f32 = 0.67;
    pub const OCCURRENCE_RADIUS: f32 = 2.;
    /// The caret-line and search marks on the scrollbar: 12 wide, 2 tall,
    /// against the island's right edge (batch 5).
    pub const SCROLLBAR_MARK_WIDTH: f32 = 12.;
    pub const SCROLLBAR_MARK_HEIGHT: f32 = 2.;
    /// The gutter's fold chevron box starts 40 from the island's left edge and
    /// the breakpoint hint circle at 21.3 (batch 5).
    /// M8, batch 13: the hint and a breakpoint are 11.2 across (a 22.4 px
    /// chord at 2x through the centre, both ways), centred 27 from the
    /// island's edge (403 with the island at 376), on the row's middle.
    pub const FOLD_CHEVRON_X: f32 = 40.;
    pub const BREAKPOINT_HINT_X: f32 = 21.3;
    pub const BREAKPOINT_HINT_SIZE: f32 = 11.2;
    /// M8, batch 13: the current line's wash, and the execution point's over
    /// it, start 6 in from the editor island's left edge (764 px at 2x with
    /// the island at 752), their left corners rounded 4 (the edge's coverage
    /// fits a radius of 8 px at 2x), and run square to the island's right.
    pub const CURRENT_LINE_LEFT: f32 = 6.;
    pub const CURRENT_LINE_RADIUS: f32 = 4.;
    /// The tree's git badge (eighth pass): a 16 px box at the row's right
    /// end (its centre 14.3 from the row's edge) holding a 6.67 px dot for a
    /// change or a glyph (`+` added, `?` untracked, 8–9 px tall; a 13 px
    /// semibold glyph is the estimate).
    /// The gutter's git line status (ninth pass): a bar 1.33 outside the
    /// island's left edge, 4.67 wide (5.33 under the pointer, 6.67 with its
    /// popup open), hit within 4 of the edge; the popup pill 198 × 35.33,
    /// its top 39.33 above the hunk and its left 6 inside the island.
    pub const LINE_STATUS_X: f32 = -1.33;
    pub const LINE_STATUS_WIDTH: f32 = 4.67;
    pub const LINE_STATUS_HOVER_WIDTH: f32 = 5.33;
    pub const LINE_STATUS_ACTIVE_WIDTH: f32 = 6.67;
    pub const LINE_STATUS_HIT: f32 = 4.;
    pub const LINE_STATUS_POPUP_ABOVE: f32 = 39.33;
    pub const LINE_STATUS_POPUP_LEFT: f32 = 6.;
    pub const LINE_STATUS_POPUP_WIDTH: f32 = 198.;
    pub const LINE_STATUS_POPUP_HEIGHT: f32 = 35.33;

    /// M6, batch 11 (twelfth pass). The run icon in `.fleet/run.json`'s
    /// gutter: WEEP's `run-gutter.svg` (a 10 x 10.67 triangle at 3,2.67 in
    /// its 16 px box) whose ink spans 399.33-409.33 x 147.33-158 on the
    /// 142-164 row of an island whose left edge is 376, in
    /// `icon.background.green`, in place of the line number.
    pub const RUN_ICON_X: f32 = 21.;
    /// M8, twenty-fourth pass: a click on the run icon opens its menu with
    /// the box's top-left corner 1 left of the icon's 16 px box and 0.67
    /// under it (Fleet's menu at 396 x 126.5 for the icon's ink at
    /// 400-409 x 112.5-123, the ink 3 into its box as `run-gutter.svg`'s).
    pub const RUN_ICON_MENU_DX: f32 = 1.;
    pub const RUN_ICON_MENU_DY: f32 = 0.67;
    /// The file status badge at the editor's top right: a 20 px box in the
    /// middle of the first line (`editor::file_status_top`, WEEP's own:
    /// Fleet's is 6 under the editor area's top) and 22 in from the island's
    /// right edge
    /// (ink 1232.67-1252 x 82-102 on a 1274 island), on a 6 px margin in
    /// the island's colour that cuts the current line's wash around it
    /// (1226.67-1258.67) and around the widget's header (1142-1258.67).
    /// On Linux Fleet's box is 21 in (fill 1231.5-1250.75 on a 1272 island,
    /// `run-fleet-clean`, M10 merged-tree pass): a platform difference, the
    /// Windows value kept elsewhere.
    pub const FILE_STATUS_SIZE: f32 = 20.;
    pub const FILE_STATUS_RIGHT: f32 = if cfg!(target_os = "linux") { 21. } else { 22. };
    pub const FILE_STATUS_MARGIN: f32 = 6.;
    pub const FILE_STATUS_RADIUS: f32 = 4.;
    /// The count tag's side padding past its text (the "2 errors" tag is
    /// 53.33 wide around 48 of text; a single digit sits in the 20 box).
    pub const FILE_STATUS_TAG_PAD_X: f32 = 2.67;
    /// The expanded widget's header: two 20 px icon buttons after the tag,
    /// 2 apart, the tag 8 before them (sliders ink 1212-1226.67, cross
    /// 1236-1246.67).
    pub const PROBLEMS_HEADER_GAP: f32 = 8.;
    pub const PROBLEMS_BUTTON_GAP: f32 = 2.;
    /// The problems card: 358.67 wide, its right edge 11.33 in from the
    /// island's (904-1262.67), 6 under the badge (its border at 108); 36 px
    /// rows with a 16 px icon 8 in and the text 36 in; `:line` 9.33 from the
    /// right.
    pub const PROBLEMS_CARD_WIDTH: f32 = 358.67;
    pub const PROBLEMS_CARD_RIGHT: f32 = 11.33;
    pub const PROBLEMS_CARD_GAP: f32 = 6.;
    pub const PROBLEMS_CARD_PAD: f32 = 1.33;
    pub const PROBLEMS_ROW_HEIGHT: f32 = 36.;
    pub const PROBLEMS_ROW_PAD_LEFT: f32 = 8.;
    pub const PROBLEMS_ROW_TEXT_X: f32 = 36.;
    pub const PROBLEMS_ROW_PAD_RIGHT: f32 = 9.33;
    /// The expanded row (the problem at the caret): 69.33 inside a 1.33
    /// border in the `card.expanded.error` colours, the title on the first
    /// 36 and "No fixes available" under it.
    pub const PROBLEMS_EXPANDED_HEIGHT: f32 = 69.33;
    pub const PROBLEMS_EXPANDED_BORDER: f32 = 1.33;
    /// The hints under the card ("Next Problem Ctrl+E Previous Problem
    /// Ctrl+Shift+E"): small text right-aligned 18.67 in from the card's
    /// right edge, its ink 8.67 under the card's border, a chord 4.67 after
    /// its label's ink and the second hint 8.67 after the first's. The size
    /// is an estimate: Fleet's words are 0.93 of gpui's 11 px Inter
    /// ("Next Problem" 64.67 wide against 69.33), so 10.33.
    pub const PROBLEMS_HINT_FONT: f32 = 10.33;
    pub const PROBLEMS_HINT_RIGHT: f32 = 18.67;
    pub const PROBLEMS_HINT_TOP: f32 = 4.;
    pub const PROBLEMS_HINT_GAP: f32 = 6.67;
    pub const PROBLEMS_HINT_CHORD_GAP: f32 = 3.33;
    /// M10, the problems-forms pass (Linux, `xprobe.py` scale 2; Fleet's
    /// shots `error-hover.png`, `f-hover-err3.png`, `f-ctrle2.png`,
    /// `quickfix-popup-81.png`, `f-qf39*.png` in the session's scratch).
    /// Fleet's borders there are one device px (0.5); WEEP's are 1, so a
    /// padding is the measured distance from the outer edge less 1.
    ///
    /// The hover card over a problem: a popup card whose top is the row's
    /// bottom and whose left is the hovered char's (`f-hover-err3/5`: 765.5
    /// and 695.5 for chars at 765.8 and 695.6), the icon's 16 px box 12 in
    /// (535.75 in a card at 524; 777.5 in one at 765.5), the text 8 after it
    /// on 20 px lines 10 under the top (one line: 120-160), 12 at the
    /// right of its widest line (1166 / 1178.5), at least 324 wide
    /// (524-848 for "<expr> expected, got ';'").
    pub const PROBLEM_HOVER_PAD_X: f32 = 11.;
    /// The widget's tags with errors and warnings both: two, 4 apart
    /// (`f-widget.png`).
    pub const PROBLEMS_TAG_GAP: f32 = 4.;
    /// A row's message cut with its ellipsis this far before `:line`
    /// (estimate: `f-widget.png` shows about 8 of ink gap past the dots).
    pub const PROBLEMS_ROW_LINE_GAP: f32 = 6.;
    pub const PROBLEM_HOVER_PAD_Y: f32 = 9.;
    pub const PROBLEM_HOVER_LINE: f32 = 20.;
    pub const PROBLEM_HOVER_TEXT_GAP: f32 = 8.;
    pub const PROBLEM_HOVER_MIN_WIDTH: f32 = 324.;
    /// Its fix links, a line under the message (Smart Mode): "Rewrite as
    /// raw string" in `link.text.default`, its chord 4 after in
    /// `text.tertiary` (931.5 / 937 ink), "All fixes..." 12 after that
    /// chord (1032 / 1044.5); then 8 under the links a rule in
    /// `popup.border` across the card (659-660) over the documentation,
    /// 12 in at each side (the code rule 777.5-1166).
    pub const PROBLEM_HOVER_CHORD_GAP: f32 = 4.;
    pub const PROBLEM_HOVER_LINK_GAP: f32 = 12.;
    pub const PROBLEM_HOVER_RULE_PAD: f32 = 8.;
    /// The expanded problem in the widget (`f-ctrle1/2.png`, `widget2.png`):
    /// 6.5 past the card at each side (901-1261 on a card at 907.5-1254.5),
    /// a 1 px border; the message wrapped on 20 px lines, the first 7.5
    /// under the border (cap 120.5-130 for a top at 107), `:39` 16 from the
    /// right (1244 / 1261); the first fix as a split button 3.5 under the
    /// message and 13 over the bottom border (159-179 in 107-193).
    pub const PROBLEMS_EXPANDED_OVERHANG: f32 = 6.5;
    pub const PROBLEMS_EXPANDED_PAD_TOP: f32 = 7.5;
    pub const PROBLEMS_EXPANDED_LINE: f32 = 20.;
    pub const PROBLEMS_EXPANDED_BUTTON_GAP: f32 = 3.5;
    pub const PROBLEMS_EXPANDED_PAD_BOTTOM: f32 = 13.;
    pub const PROBLEMS_EXPANDED_LINE_RIGHT: f32 = 16.;
    /// The split button: 20 tall, radius 4 (estimate), the label 8 in
    /// (946 ink at 937), a 1 px `button.<kind>.separator.default` 8 after
    /// the label (1084.5) 2 from the top and bottom, a 12 px chevron box
    /// centred in the 19.5 after it (1085.5-1105).
    pub const SPLIT_BUTTON_HEIGHT: f32 = 20.;
    pub const SPLIT_BUTTON_PAD_X: f32 = 8.;
    pub const SPLIT_BUTTON_CHEVRON_WIDTH: f32 = 19.5;
    pub const SPLIT_BUTTON_SEPARATOR_INSET: f32 = 2.;
    /// Quick fixes (Alt+Enter): a card whose left is the caret's x and whose
    /// top is the caret row's bottom (594 for a row ending at 593.5; 601.5
    /// for one at 601); a header 38 from the outer edge to a 1 px
    /// `popup.separator` (594-632) with the icon box 14 from the outer edge
    /// (ink 523 at 508) and the message semibold 8 after it, 63.5 of room
    /// right of the message's ink (914 / 977.5, 937 / 1000.5); rows of 26
    /// (638, 664, 690) 5 under the separator, their focused wash 24 tall and
    /// 6 in from the outer edges (514-971.5), the label 12.5 into the wash;
    /// 5 under the last row a 27.5 `popup.footer.background` strip with
    /// "Preview fix Ctrl+P" 15 from the outer edge.
    pub const QUICK_FIX_HEADER_HEIGHT: f32 = 37.;
    pub const QUICK_FIX_HEADER_PAD_LEFT: f32 = 13.;
    pub const QUICK_FIX_HEADER_PAD_RIGHT: f32 = 62.5;
    pub const QUICK_FIX_LIST_PAD_X: f32 = 5.;
    pub const QUICK_FIX_LIST_PAD_Y: f32 = 5.;
    pub const QUICK_FIX_ROW: f32 = 26.;
    pub const QUICK_FIX_ROW_INSET: f32 = 1.;
    pub const QUICK_FIX_ROW_PAD_X: f32 = 12.5;
    pub const QUICK_FIX_FOOTER_HEIGHT: f32 = 27.;
    pub const QUICK_FIX_FOOTER_PAD_X: f32 = 14.;
    /// The preview card: 10 under the popup (759 for a popup ending at 749)
    /// or, with no room under it, 10 over it (557-591 over 601.5); the
    /// popup's width; the changed lines on the editor's line height 5.5
    /// inside the border (34 for one line, 541-563 and 563-585 for two); the
    /// line number in the editor's face about 19 in, the text 8 after it.
    pub const QUICK_FIX_PREVIEW_GAP: f32 = 10.;
    pub const QUICK_FIX_PREVIEW_PAD_Y: f32 = 5.;
    pub const QUICK_FIX_PREVIEW_PAD_X: f32 = 18.;
    pub const QUICK_FIX_PREVIEW_NUMBER_GAP: f32 = 8.;
    /// M7, Smart Mode (batch 12, thirteenth pass, Fleet 1.48 on Windows at
    /// 1.5): the completion popup 1.33 under the caret's row, 397.33 wide,
    /// 4.67 of padding, 24 px rows in the editor face, the kind disc 8.67 in
    /// and the label 35.33 in (on the completed word's first char), the
    /// detail 8 after the label; the documentation pane 6.67 to its right,
    /// 330 wide. The parameter info card touches the row above the caret:
    /// a 32 px "Documentation" strip over 32 px signature rows, 14.67 of side
    /// padding. The Smart Mode card takes the Notifications popup's frame
    /// with 16.67 of side padding, the title 10.67 under its top and the
    /// button 10.67 under the text. Estimates: the documentation popup's
    /// size, the pane's height, the card's bottom padding. The strip's
    /// padding and the card's title offset were read off WEEP's own shots
    /// against Fleet's (ink 14 in, title 24 under the card's top).
    pub const COMPLETION_WIDTH: f32 = 397.33;
    pub const COMPLETION_ROW: f32 = 24.;
    pub const COMPLETION_MAX_ROWS: f32 = 10.;
    pub const COMPLETION_PAD: f32 = 4.67;
    pub const COMPLETION_ICON_X: f32 = 8.67;
    pub const COMPLETION_ICON: f32 = 16.;
    pub const COMPLETION_LABEL_X: f32 = 35.33;
    pub const COMPLETION_DETAIL_GAP: f32 = 8.;
    pub const COMPLETION_PAD_RIGHT: f32 = 8.;
    pub const COMPLETION_GAP_Y: f32 = 1.33;
    pub const COMPLETION_DOCS_WIDTH: f32 = 330.;
    pub const COMPLETION_DOCS_GAP: f32 = 6.67;
    pub const SMART_POPUP_PAD_X: f32 = 9.33;
    pub const SMART_POPUP_PAD_Y: f32 = 6.;
    pub const SMART_POPUP_LINE: f32 = 18.;
    pub const SMART_POPUP_MAX_WIDTH: f32 = 616.;
    pub const SMART_POPUP_MAX_HEIGHT: f32 = 320.;
    pub const SIGNATURE_HEADER: f32 = 32.;
    pub const SIGNATURE_ROW: f32 = 32.;
    pub const SMART_MODE_RING: f32 = 1.33;
    pub const SMART_MODE_RADIUS: f32 = 4.;
    pub const SMART_CARD_PAD_X: f32 = 16.67;
    pub const SMART_CARD_PAD_TOP: f32 = 14.67;
    pub const SMART_CARD_BUTTON_GAP: f32 = 10.67;
    pub const SMART_CARD_PAD_BOTTOM: f32 = 12.;
    /// The error underline: 2 px (`problem.error`'s thickness) ending 0.67
    /// above the row's bottom; one cell wide for a zero-width problem.
    pub const PROBLEM_UNDERLINE: f32 = 2.;
    pub const PROBLEM_UNDERLINE_BOTTOM: f32 = 0.67;
    /// The spellchecker's underline (probed 2026-12-10, `docs/fleet-probe.md`,
    /// "The spellchecker"): `problem.info`'s 1 px, ending 1.5 above the
    /// row's bottom (3.5 under the baseline in a 22 px row).
    pub const TYPO_UNDERLINE: f32 = 1.;
    pub const TYPO_UNDERLINE_BOTTOM: f32 = 1.5;
    /// The Run & Debug popup: the Goto popup's frame with a 43.33 title row
    /// ("Run & Debug" semibold, its ink centred on 85.33: 6 of bottom padding
    /// puts gpui's text line there), the field's 28 px box at 108-136 with
    /// the focus ring outside it, 8 to a 26 px section header, 26 px rows
    /// (24 washed, 306.67-975.33), 6 to a separator, 4 to the next header or
    /// 8 to the "Edit Run Configurations..." row, 9 under it.
    pub const RUN_POPUP_TITLE_HEIGHT: f32 = 43.33;
    pub const RUN_POPUP_TITLE_LIFT: f32 = 6.;
    pub const RUN_POPUP_HEADER_GAP: f32 = 8.;
    pub const RUN_POPUP_ROWS_PAD_RIGHT: f32 = 4.67;
    pub const RUN_POPUP_SEPARATOR_ABOVE: f32 = 6.;
    pub const RUN_POPUP_SEPARATOR_BELOW: f32 = 4.;
    pub const RUN_POPUP_EDIT_ABOVE: f32 = 8.;
    pub const RUN_POPUP_BOTTOM_PAD: f32 = 9.;
    /// The selected row's Run button (47.33 x 20, `button.secondary` over
    /// the row, 32.67 from the popup's right edge) and the "..." button
    /// (26 wide, 3.33 from the edge).
    pub const RUN_POPUP_BUTTON_WIDTH: f32 = 47.33;
    pub const RUN_POPUP_BUTTON_HEIGHT: f32 = 20.;
    pub const RUN_POPUP_MORE_WIDTH: f32 = 24.67;
    pub const RUN_POPUP_MORE_RIGHT: f32 = 3.33;
    pub const RUN_POPUP_BUTTON_GAP: f32 = 8.;
    /// M8 (batch 13, macOS): the selected cargo row's "Run ↩" and "Debug ⌥↩"
    /// (51.5 and 82 wide there, 4 apart, the last ending where Run alone
    /// did): 4 in on either side, the chord one Inter space (3.67 at 13 px)
    /// after the label, in `button.secondary.text.hint`.
    pub const RUN_POPUP_BUTTON_PAD_X: f32 = 4.;
    pub const RUN_POPUP_BUTTON_CHORD_GAP: f32 = 3.67;
    pub const RUN_POPUP_BUTTONS_GAP: f32 = 4.;
    /// The run tool's body: the command line's row 12.67 under the tab
    /// row's bottom padding (its ink at 528 on a 511 body top), the output
    /// 11.33 under it, both 8 in from the island's edge (mono text at the
    /// terminal's size); the rerun button a 28 px box 9.67 under the tab
    /// row and 16 from the island's right edge.
    pub const RUN_TOOL_PAD_X: f32 = 8.;
    pub const RUN_TOOL_COMMAND_TOP: f32 = 12.67;
    pub const RUN_TOOL_OUTPUT_GAP: f32 = 11.33;
    pub const RUN_TOOL_BUTTON: f32 = 28.;
    pub const RUN_TOOL_BUTTON_TOP: f32 = 9.67;
    pub const RUN_TOOL_BUTTON_RIGHT: f32 = 16.;
    /// M8 (batch 13): a later command line (a debug session's adapter after
    /// its build) 55 under the last output row. Twenty-first pass, by
    /// baselines (debug-fleet-stopped, 2x): the wrapped build row's at 594
    /// (`.` of `0.08s`), the adapter line's at 671 (its `L`), the rows 22
    /// apart (572 to 594); WEEP's 54 drew 76 between baselines. The 54 came
    /// from ink tops, where the line's `/` rises 1.5 above its capitals.
    /// The wrap and its indent: `run_tool::wrap_hanging`.
    pub const RUN_TOOL_BLOCK_GAP: f32 = 55.;
    /// `dependsOn` (the run-port probe, Fleet 1.48 on Linux at 2x): in a
    /// chain's tab the next configuration's command line starts 55 under
    /// the last output row's top (ink tops `linting` 561.5, `sh -c echo
    /// build-start` 616.5), so 33 between the rows, not a debug block's 55.
    pub const RUN_TOOL_STEP_GAP: f32 = 33.;
    /// The failed badge on a run tab's icon (batch 13: a 7 px
    /// `icon.background.red` disc with a dark "!", flush with the icon's
    /// bottom right) and, while it runs, a 5 px `icon.background.green` dot
    /// in the same corner.
    pub const RUN_TAB_BADGE: f32 = 7.;
    pub const RUN_TAB_RUNNING_DOT: f32 = 5.;
    /// The branch tag's menu (ninth pass): 0.67 under the toolbar; its left
    /// about 20 left of the click (the tag's icon, estimate).
    pub const BRANCH_MENU_GAP: f32 = 0.67;
    pub const BRANCH_MENU_OFFSET_X: f32 = 20.;
    /// The Git and History tools (ninth pass). The field's top is at y 76,
    /// 1 under where WEEP's panel body begins; 24 tall. The island splits in
    /// two equal blocks; the lower one's texts and buttons start 22 in.
    /// Then 8.67 to the 24 px Commit button, 12 to the 24 px "Changed files"
    /// header, 2 to the first 26 px row; in a row the glyph ends 16.67 in,
    /// the icon is centred 34 in, the name starts 46.67 in, the 14.67 px
    /// checkbox ends 12.67 before the island's edge. A 2 px gap splits the
    /// island; under it "Unsynced commits" on a 24 line 8 down, the 24.67 px
    /// Push button 13.33 lower, the branch chip (21.33 tall, 40–81) 24 lower,
    /// commits 22.67 lower as 40 px blocks (a 6.67 dot 12 in, text 30.67 in,
    /// two 19 px lines). The History tool: the field, a filter row of chips
    /// 18 under it, rows 20 under that.
    pub const GIT_FIELD_TOP: f32 = 1.;
    pub const GIT_LOWER_X: f32 = 16.;
    pub const GIT_FIELD_HEIGHT: f32 = 24.;
    pub const GIT_BUTTON_GAP: f32 = 8.67;
    pub const GIT_HEADER_GAP: f32 = 12.;
    pub const GIT_HEADER_HEIGHT: f32 = 24.;
    pub const GIT_HEADER_PAD_X: f32 = 6.67;
    pub const GIT_COUNT_GAP: f32 = 8.;
    pub const GIT_ROWS_GAP: f32 = 2.;
    pub const GIT_ROW: f32 = 26.;
    pub const GIT_GLYPH_X: f32 = 16.67;
    pub const GIT_ICON_X: f32 = 34.;
    pub const GIT_NAME_X: f32 = 46.67;
    pub const GIT_OLD_NAME_GAP: f32 = 6.67;
    pub const GIT_CHECKBOX: f32 = 14.67;
    pub const GIT_CHECKBOX_RIGHT: f32 = 6.67;
    pub const GIT_SPLIT_GAP: f32 = 2.;
    pub const GIT_UNSYNCED_TOP: f32 = 8.;
    pub const GIT_PUSH_GAP: f32 = 13.33;
    pub const GIT_PUSH_HEIGHT: f32 = 24.67;
    pub const GIT_CHIP_GAP: f32 = 24.;
    pub const GIT_CHIP_X: f32 = 26.67;
    pub const GIT_CHIP_HEIGHT: f32 = 21.33;
    pub const GIT_CHIP_PAD_X: f32 = 6.67;
    pub const GIT_COMMITS_GAP: f32 = 22.67;
    /// The changed files grouped by directory (M10 diff forms, Fleet's
    /// tool-05): 16 per level; a folder's chevron centred where a file's
    /// status glyph is at that level (28 in at the top), its name 12 after.
    pub const GIT_TREE_INDENT: f32 = 16.;
    pub const GIT_FOLDER_CHEVRON_SHIFT: f32 = 5.33;
    pub const GIT_FOLDER_NAME_GAP: f32 = 4.;
    /// "Unsynced commits" with an upstream (tool-02): "Pull & Push" at the
    /// header's right, 12 inside the island; then a 42 px row per branch
    /// chip 5 under the header (the chevron centred 17 in, the chip at 32,
    /// its count after it, Push or Pull 60 wide at the right), the open
    /// chip's commits under it.
    pub const GIT_SYNC_ROW: f32 = 42.;
    pub const GIT_SYNC_GAP: f32 = 5.;
    pub const GIT_SYNC_BUTTON_WIDTH: f32 = 60.;
    pub const GIT_SYNC_RIGHT: f32 = 12.;
    pub const GIT_SYNC_CHIP_X: f32 = 32.;
    /// An unsynced commit's blue dot (`icon.background.blue`) centred 24 in
    /// from the panel's padding, its text 33 in (tool-02).
    pub const GIT_SYNC_DOT_X: f32 = 14.67;
    pub const GIT_SYNC_TEXT_X: f32 = 33.;
    pub const GIT_COMMIT_ROW: f32 = 40.;
    pub const GIT_COMMIT_LINE: f32 = 19.;
    pub const GIT_COMMIT_DOT: f32 = 6.67;
    pub const GIT_COMMIT_DOT_X: f32 = 12.;
    pub const GIT_COMMIT_TEXT_X: f32 = 30.67;
    pub const HISTORY_FILTER_GAP: f32 = 6.;
    /// The History tool's chips (M10 git pass, `history-01`, `-02`): a
    /// 19 px box (drawn while its menu is open), the label 4 in, the 16 px
    /// chevron 3 after it and 2 from the box's end, the boxes 4 apart, the
    /// first box 18 in from the island (`HISTORY_CHIP_X` from the row's
    /// padding); the corner radius is an estimate.
    pub const HISTORY_CHIP_GAP: f32 = 4.;
    pub const HISTORY_CHIP_X: f32 = -2.5;
    pub const HISTORY_CHIP_HEIGHT: f32 = 19.;
    pub const HISTORY_CHIP_PAD_LEFT: f32 = 4.;
    pub const HISTORY_CHIP_PAD_RIGHT: f32 = 2.;
    pub const HISTORY_CHIP_ICON_GAP: f32 = 3.;
    pub const HISTORY_CHIP_RADIUS: f32 = 4.;
    pub const HISTORY_SCOPE_MAX_WIDTH: f32 = 192.;
    pub const HISTORY_ROWS_GAP: f32 = 8.67;
    /// The blame column (`git/toggle-blame`; `editor/blame.rs`). Its width
    /// follows its text (M10 git pass, `blame-01`): the dates right-aligned
    /// in a column as wide as the widest, `BLAME_AUTHOR_GAP` to the authors,
    /// the column ending where the widest author does (`BLAME_TEXT_END`),
    /// and the gutter and text moved right by the column. The text's inset
    /// is the ninth pass's Windows 8.67 (Linux: the widest date's ink 10.5
    /// in, a platform difference kept); the 4 px bar `BLAME_BAR_X` past the
    /// column's end (both passes: 6). The gap is fitted to `blame-01`'s ink
    /// (the dates end 39 in, the authors start 52.5 in).
    pub const BLAME_TEXT_X: f32 = 8.67;
    pub const BLAME_AUTHOR_GAP: f32 = 12.;
    pub const BLAME_TEXT_END: f32 = 0.;
    pub const BLAME_BAR_X: f32 = 6.;
    pub const BLAME_BAR_WIDTH: f32 = 4.;
    /// With the column shown the current line's wash starts 2 past the bar
    /// (`blame-01`: the bar 471–475, the wash from 477).
    pub const BLAME_WASH_GAP: f32 = 2.;
    /// The bar's fade (not scaled by zoom): full today, a straight line down
    /// to a quarter at 330 days and a quarter after (estimate from two
    /// commits: today `#9F680C` whole, 335 days `#3A2D17`, 25 % over the
    /// editor's background).
    pub const BLAME_FADE_DAYS: f32 = 330.;
    pub const BLAME_FADE_FLOOR: f32 = 0.25;
    /// A menu that starts with a filter field: the History tool's chips (M10
    /// git pass, `history-02`..`04`). 160 wide, hung 0.5 under its chip with
    /// their left edges together; the 24 px field 8 inside the frame, its
    /// text 5 in; 26 px rows 7 under the field, their text 14 in; the frame
    /// ends 11 under the last row (6 when the menu has a section). A
    /// section ("Recent") is a 19 px row: its label 8 in, 10 px
    /// `text.tertiary` (estimate from its 7 px capitals), a `popup.border`
    /// rule 9 after it to the field's right edge; its rows' text 4 further in.
    pub const FILTER_MENU_WIDTH: f32 = 160.;
    pub const FILTER_MENU_TOP_GAP: f32 = 0.5;
    pub const FILTER_MENU_PAD: f32 = 8.;
    pub const FILTER_MENU_FIELD_HEIGHT: f32 = 24.;
    pub const FILTER_MENU_FIELD_PAD_X: f32 = 5.;
    pub const FILTER_MENU_FIELD_GAP: f32 = 7.;
    pub const FILTER_MENU_ROW_HEIGHT: f32 = 26.;
    pub const FILTER_MENU_BOTTOM_PAD: f32 = 11.;
    pub const FILTER_MENU_SECTION_BOTTOM_PAD: f32 = 6.;
    pub const FILTER_MENU_SECTION_HEIGHT: f32 = 19.;
    pub const FILTER_MENU_SECTION_FONT: f32 = 10.;
    pub const FILTER_MENU_SECTION_RULE_GAP: f32 = 9.;
    pub const FILTER_MENU_SECTION_INDENT: f32 = 4.;
    /// The Changed Files tab (ninth pass): 16 under the tab row a 28 px header row with its
    /// checkbox 15.33 in; cards 6 inside the island with a 40 px header (the
    /// checkbox 10.67 in, the icon 32, the name 58; Revert 60 wide at the
    /// right end, the pencil 25 before it), a 6 px strip, then 22 px diff
    /// rows: the old text 7.33 in, its numbers ending 22 before the 2 px
    /// separator, the new numbers ending 35.33 after it and its text 42;
    /// collapsed files are 42 px rows (the checkbox 14 in, the icon 34).
    /// M10 git pass (Linux, the `hunks` scene): the header's checkbox at
    /// 95-109 and the first card at 128 as on Windows; WEEP's were 4 lower,
    /// so the header row sits 12 under the tab row, not 16.
    pub const DIFF_HEADER_TOP: f32 = 12.;
    pub const DIFF_HEADER_HEIGHT: f32 = 28.;
    pub const DIFF_HEADER_CHECK_X: f32 = 15.33;
    pub const DIFF_CARD_INSET: f32 = 6.;
    pub const DIFF_CARD_HEADER: f32 = 40.;
    pub const DIFF_CARD_CHECK_X: f32 = 10.67;
    pub const DIFF_CARD_ICON_X: f32 = 32.;
    pub const DIFF_CARD_NAME_X: f32 = 58.;
    pub const DIFF_REVERT_WIDTH: f32 = 60.;
    pub const DIFF_PENCIL_GAP: f32 = 9.;
    pub const DIFF_STRIP: f32 = 6.;
    pub const DIFF_ROW: f32 = 22.;
    pub const DIFF_OLD_TEXT_X: f32 = 7.33;
    pub const DIFF_OLD_NUMBER_RIGHT: f32 = 22.;
    pub const DIFF_SEPARATOR: f32 = 2.;
    pub const DIFF_NEW_NUMBER_RIGHT: f32 = 35.33;
    pub const DIFF_NEW_TEXT_X: f32 = 42.;
    pub const DIFF_NUMBER_WIDTH: f32 = 28.;
    /// Every checkbox of the Changed Files tab (the tab header's, the card's,
    /// each change's) is 14 (M10 git pass, Linux at scale 2).
    pub const DIFF_CHECKBOX: f32 = 14.;
    pub const DIFF_COLLAPSED_ROW: f32 = 42.;
    pub const DIFF_COLLAPSED_CHECK_X: f32 = 14.;
    pub const DIFF_COLLAPSED_ICON_X: f32 = 34.;
    pub const DIFF_CARD_GAP: f32 = 12.;
    pub const DIFF_CARD_RADIUS: f32 = 6.;
    /// A change's wash (M10 diff forms, the git probe's hunk-01 at scale 2):
    /// a rect over the change's rows, 6 from the separator and 7 from the
    /// card's outer edge (6 inside Fleet's 1 px border), rounded at the
    /// change's first and last rows; the changed words inside it are
    /// full-row rects too. Both radii about 4, read off the corner pixels
    /// (8 device px).
    pub const DIFF_WASH_INSET: f32 = 6.;
    pub const DIFF_WASH_EDGE: f32 = 7.;
    pub const DIFF_WASH_RADIUS: f32 = 4.;
    pub const DIFF_WORD_RADIUS: f32 = 4.;
    /// The old side's "»" that reverts a change: a 15 x 16 hover square
    /// centred on the old numbers' right edge (hunk-02).
    pub const DIFF_REVERT_ARROW_WIDTH: f32 = 15.;
    pub const DIFF_REVERT_ARROW_HEIGHT: f32 = 16.;
    /// Unchanged rows kept before a change and after one; the first and
    /// the last row stay too (M10 diff forms, Fleet's `hunks` card: 3
    /// before, 4 after).
    pub const DIFF_CONTEXT_LINES: usize = 3;
    pub const DIFF_CONTEXT_AFTER: usize = 4;
    // The three-way card (git probe, merge-03..08; `docs/fleet-probe.md`,
    // "Three-way diff"): the panes' header row and its 22 px buttons 7 in,
    // a wash's inset and radius, ours' text and numbers (right-aligned
    // 16.5 from its pane's right edge), an arrow's hover square centred 22
    // from the pane's inner edge, the result's 3 px bar, a resolved
    // change's line (1 device px in Fleet at scale 2), "Mark Resolved".
    pub const MERGE_PANE_HEADER: f32 = 36.;
    pub const MERGE_BUTTON: f32 = 22.;
    pub const MERGE_BUTTON_INSET: f32 = 7.;
    pub const MERGE_CHEVRON_GAP: f32 = 4.;
    pub const MERGE_WASH_INSET: f32 = 6.;
    pub const MERGE_WASH_RADIUS: f32 = 4.;
    pub const MERGE_TEXT_X: f32 = 6.5;
    pub const MERGE_LEFT_NUMBER_RIGHT: f32 = 16.5;
    pub const MERGE_ARROW_CENTER: f32 = 22.;
    pub const MERGE_ARROW_WIDTH: f32 = 15.;
    pub const MERGE_ARROW_HEIGHT: f32 = 16.;
    pub const MERGE_BAR: f32 = 3.;
    pub const MERGE_RESOLVED_LINE: f32 = 0.5;
    pub const MERGE_MARK_WIDTH: f32 = 109.;
    /// M10 merge-editor lane: the chips on a conflicted file's marker lines
    /// ("Accept Yours", "Accept Both", "Accept Theirs"; merge-20, Linux).
    /// Measured: 8 apart (620.5 to 628.5), the label's ink 8 in from the
    /// chip's left (539.5 to 547.5), the chip 0.5 inside its row top and
    /// bottom. Estimates: 8 after the line's text (the text's own width
    /// decides it), the label 12 px (cap height 8.5), radius 3.
    pub const MARKER_CHIP_GAP: f32 = 8.;
    pub const MARKER_CHIP_SPACING: f32 = 8.;
    pub const MARKER_CHIP_PAD: f32 = 8.;
    pub const MARKER_CHIP_INSET: f32 = 0.5;
    pub const MARKER_CHIP_FONT: f32 = 12.;
    pub const MARKER_CHIP_RADIUS: f32 = 3.;
    pub const TREE_BADGE_BOX: f32 = 16.;
    pub const TREE_BADGE_DOT: f32 = 6.67;
    pub const TREE_BADGE_FONT: f32 = 13.;
    /// The `+` is 8.67 wide to the `?`'s 6 in Fleet's shot; at 13 px WEEP's
    /// `+` came out 6.67, so it gets 17 (estimate, scaled by the ratio).
    pub const TREE_BADGE_PLUS_FONT: f32 = 17.;
    /// The shadow under sticky lines (batch 5, estimate).
    pub const STICKY_SHADOW: f32 = 3.;
    /// The fold chevron's box is 16 (`ICON_SIZE`); the folded mark `{…}` is 3
    /// character cells wide with a radius of about 3 (batch 5).
    /// The inline usages (an interline block under the caret's line,
    /// fifteenth pass, the `smart` scene at 1280x800): the panel 4 below the
    /// line and 7.5 above the next, 301.5 tall, across the whole editor; the
    /// list in its left third (header centred 20.5 from the top, text 12 in;
    /// rows 24 tall on a 26 pitch from 40, 8 in from the panel's left and 6
    /// from the list's end, a usage's text 30 in from the row's left); the
    /// preview box 8.5 from the top, 8 from the right, 6 from the bottom, its
    /// footer (the path) 26 tall, the close button 20 square centred 24 from
    /// the box's right and 23.5 from its top.
    pub const USAGES_GAP_TOP: f32 = 4.;
    pub const USAGES_GAP_BOTTOM: f32 = 7.5;
    pub const USAGES_HEIGHT: f32 = 301.5;
    pub const USAGES_RADIUS: f32 = 8.;
    pub const USAGES_HEADER_Y: f32 = 20.5;
    pub const USAGES_PAD_X: f32 = 12.;
    pub const USAGES_ROWS_TOP: f32 = 40.;
    pub const USAGES_ROW_HEIGHT: f32 = 24.;
    pub const USAGES_ROW_PITCH: f32 = 26.;
    pub const USAGES_ROW_INSET_LEFT: f32 = 8.;
    pub const USAGES_ROW_INSET_RIGHT: f32 = 6.;
    pub const USAGES_ITEM_INDENT: f32 = 30.;
    pub const USAGES_PREVIEW_TOP: f32 = 8.5;
    pub const USAGES_PREVIEW_RIGHT: f32 = 8.;
    pub const USAGES_PREVIEW_BOTTOM: f32 = 6.;
    pub const USAGES_FOOTER_HEIGHT: f32 = 26.;
    pub const USAGES_CLOSE_SIZE: f32 = 20.;
    pub const USAGES_CLOSE_RIGHT: f32 = 14.;
    pub const USAGES_CLOSE_TOP: f32 = 13.5;
    /// Code vision (`editor.showCodeVision`, Fleet's "code interlines";
    /// fifteenth pass, the `smart` scene's first shot): "4 implementations"
    /// in a row above `pub struct Record`, whose line numbers 6 and 7 stand
    /// 40.5 apart on a 22 pitch, so the row is 18.5 tall. Its text starts at
    /// the line's first non-blank column with its baseline 15.5 below the
    /// row's top, in `editor.interline.text.default`; the ink 88.5 wide with
    /// caps 7.5 tall is Inter at 10.2. Two lenses on one row (M10 pass,
    /// `lib-81.png`: "2 implementations | 2 references") have 10 between
    /// their ink, 9 between their advances, and in the middle of it a 1 px
    /// rule in `editor.interline.separator`, 12 tall from 6 below the row's
    /// top.
    /// The Jump to card's body under its field (M10 pass, `jump0-81.png`
    /// and `jerr-81.png`): the card ends 139 under the field's box (211 tall
    /// in all), the line's ink centred 73 under the box; the error's disc is
    /// 13 across, 9.5 before its text ("12:x doesn't match the ..." in the
    /// text's colour; the hint is in `text.tertiary`).
    pub const JUMP_TO_BODY_HEIGHT: f32 = 128.;
    pub const JUMP_TO_BODY_LIFT: f32 = 1.5;
    pub const JUMP_TO_DISC: f32 = 13.;
    pub const JUMP_TO_DISC_GAP: f32 = 9.5;
    pub const CODE_VISION_HEIGHT: f32 = 18.5;
    pub const CODE_VISION_FONT: f32 = 10.2;
    pub const CODE_VISION_BASELINE: f32 = 15.5;
    pub const CODE_VISION_GAP: f32 = 9.;
    pub const CODE_VISION_SEPARATOR_TOP: f32 = 6.;
    pub const CODE_VISION_SEPARATOR_HEIGHT: f32 = 12.;
    /// The chars of an inlay hint's label before it is cut short with `…`
    /// (estimate: the thirteenth pass shows one of 37 whole).
    pub const INLAY_HINT_MAX_CHARS: usize = 60;
    /// The pixels Fleet puts beside an inlay hint, past its cells (M10 forms:
    /// inlay-forms, `inlay-forms/hint-kinds.png` and `smart-probe/tests-81.png`
    /// beside WEEP's cells at the same lines): a hint of the text before it
    /// (a type, a chain's type, a closing brace's name) starts 4.25 after
    /// the name's cell and the code after it follows 0.25 later; a
    /// parameter's name starts in its cell and the argument follows its
    /// space and 4.25 more. Each was 4 to 4.5 in the shots (half a logical
    /// px is a device px there); zoomed, not scaled by `editor.fontSize`
    /// (an estimate: only 13 px was shot).
    pub const INLAY_HINT_GAP_BEFORE: f32 = 4.25;
    pub const INLAY_HINT_GAP_AFTER: f32 = 0.25;
    pub const INLAY_HINT_GAP_PARAMETER: f32 = 4.25;
    /// The inline rename's field (estimates: Fleet's was never shot): its
    /// frame's line, and how far it is outside the name's cells.
    pub const RENAME_BORDER: f32 = 1.;
    /// The halo around the rename frame: 2 px of the frame's colour at about
    /// a sixth (M10 pass: `#1B293D` on `#18191B`, `#253347` on `#28292B`).
    pub const RENAME_HALO: f32 = 2.;
    pub const RENAME_HALO_ALPHA: f32 = 0.16;
    pub const RENAME_OUTSET: f32 = 1.;
    /// The rename's pill after the line (M10, rename-forms lane, measured on
    /// `smart-probe/rename-open-81.png`, row 374 to 396): 4 after the line's
    /// last char's cell (6.5 after the `;`'s ink), 17 tall from 2.5 under
    /// the row's top (376.5 to 393.5), round ends, a 1 px border; the
    /// description's text 8 in, the usages 4 after it, the 12 px settings
    /// mark 4 after those and 9 before the end (889 to 1054.5 for "Renaming
    /// 'index'", "3 usages"; WEEP's, `rename-forms-lane/v2-open.png`, within
    /// 0.5 of each edge).
    pub const RENAME_PILL_GAP: f32 = 4.;
    pub const RENAME_PILL_PAD_END: f32 = 9.;
    pub const RENAME_PILL_HEIGHT: f32 = 17.;
    pub const RENAME_PILL_PAD: f32 = 8.;
    pub const RENAME_PILL_TEXT_GAP: f32 = 4.;
    pub const RENAME_PILL_ICON: f32 = 12.;
    /// The pill's texts, in the UI face, sized to the width of Fleet's
    /// "Renaming 'index'" (82 px of ink, 897.5 to 979.5; 95.5 at 12).
    pub const RENAME_PILL_FONT: f32 = 10.3;
    /// A snippet tabstop's frame (measured, the forms probe on Fleet 1.48,
    /// `snippets-rust-test-expanded.png`): a 1 px line, its left edge 1 px
    /// left of the first glyph's cell; the right edge at the last's end, the
    /// line's full height, square corners; an empty tabstop one cell wide.
    pub const SNIPPET_BORDER: f32 = 1.;
    pub const SNIPPET_LEFT_OUTSET: f32 = 1.;
    /// `editor.renderWhitespace` "All": a space is a 1.5 px dot centred in
    /// its cell (the sixteenth pass's `wrap` scene: 480-481.5 x 87-88.5 in
    /// "short line", `editor.whitespaceIndicator`); WEEP drew `·`, 3 x 2.5.
    pub const WHITESPACE_DOT: f32 = 1.5;
    pub const FOLDED_MARK_CELLS: f32 = 3.;
    pub const FOLDED_MARK_RADIUS: f32 = 3.;
    /// The find bar (batch 5): a 416.67 × 28 field 16 from the island's right
    /// edge and 12 below the tab row; a 1.33 focus border inside a 2 px focus
    /// outline; the replace field 6 below it. Inside the field, from the left:
    /// text at 6; from the right: 7 pad, the 16 px close box (`close`, a 9 px
    /// cross), 8, a separator, 6, three 20 px toggles 2 apart, 6, a separator,
    /// 8, the ↓ and ↑ boxes 6 apart, 8, the match counter (the sixteenth pass's
    /// `find` scene on the Mac corrected the pad and the right gap, 8 and 7,
    /// and the cross, `closeSmall`). The chevron that opens the replace row sits
    /// in a 16 px box 6 left of the field (its glyph 10 from the field). Width
    /// and gap from the Mac (seventeenth pass: the border box 840-1256, the
    /// chevron's ring 816-836), crisp there; batch 5's 416.67 and 5.33 at
    /// 150 % are within a device pixel of them.
    pub const FIND_BAR_WIDTH: f32 = 416.;
    pub const FIND_BAR_HEIGHT: f32 = 28.;
    pub const FIND_BAR_RIGHT: f32 = 16.;
    /// The terminal's search bar (no chevron): its field 442 wide, the editor
    /// field and the chevron's 26 together, and 20 from the island's right edge
    /// (M10 pass, Linux, `terminal-linux`: the border box 810-1252 x 524-552).
    pub const FIND_BAR_DETACHED_WIDTH: f32 = 442.;
    pub const FIND_BAR_DETACHED_RIGHT: f32 = 20.;
    pub const FIND_BAR_TOP: f32 = 12.;
    pub const FIND_BAR_ROW_GAP: f32 = 6.;
    pub const FIND_BAR_PAD_LEFT: f32 = 6.;
    pub const FIND_BAR_PAD_RIGHT: f32 = 7.;
    pub const FIND_BAR_CLOSE_GAP: f32 = 8.;
    pub const FIND_BAR_SEPARATOR_GAP_LEFT: f32 = 6.;
    pub const FIND_BAR_SEPARATOR_GAP_RIGHT: f32 = 6.;
    pub const FIND_BAR_TOGGLE: f32 = 20.;
    pub const FIND_BAR_TOGGLE_GAP: f32 = 2.;
    pub const FIND_BAR_ARROW_GAP: f32 = 6.;
    pub const FIND_BAR_COUNTER_GAP: f32 = 8.;
    pub const FIND_BAR_CHEVRON_GAP: f32 = 6.;
    /// The replace row's Replace and Replace All (sixteenth pass): their text
    /// 11.5 apart and the last one's 8 from the field's border fit buttons
    /// padded 5 a side, so the field keeps 7 - 5 = 2 on its right.
    pub const FIND_BAR_REPLACE_BUTTON_PAD_X: f32 = 5.;
    /// A bar button holding the keyboard focus (the `find-tab` scene): a 1 px
    /// ring in its `focusBorder` colour on a 20 px box centred on it, the
    /// toggle's own box and 2 outside the 16 px icon boxes; no outline.
    pub const FIND_BAR_FOCUS_RING: f32 = 20.;
    /// Estimates: the field's corner radius and its separators' height, and a
    /// text button's horizontal padding ("Replace", "Replace All").
    pub const INPUT_RADIUS: f32 = 4.;
    /// A field's focus border: 1 px on whole device pixels (`device_line`),
    /// which is 2 device px both at 150 % (the 1.33 of batch 5) and on a
    /// 200 % Mac (1, the `find-tab` scene: 1255-1256 where 1.33 put the
    /// field's content and the buttons' rings 0.5 to the left).
    pub const INPUT_FOCUS_BORDER: f32 = 1.;
    pub const FIND_BAR_SEPARATOR_HEIGHT: f32 = 16.;
    /// With a query typed, Fleet's find bar pushes the text down by its own
    /// band: 12 above, 28, 12 below (the `find` scene: line 1 from 87 to 139).
    /// A bar opened on a query (from the selection, or Ctrl+H) does not push,
    /// and neither does the replace row (seventeenth pass).
    pub const FIND_BAR_PUSH: f32 = 52.;
    /// Where the bar lies over the text it hides it under `island.background`:
    /// line 1 cut 3 above the field and 8 left of the chevron's box (the
    /// `find-tab` scene's `reopen`, ±1). Below the last row: an estimate
    /// (no text there in the shots).
    pub const FIND_BAR_COVER_TOP: f32 = 3.;
    pub const FIND_BAR_COVER_LEFT: f32 = 8.;
    pub const FIND_BAR_COVER_BOTTOM: f32 = 3.;
    /// "File has been changed on disk" (the `dialogs` scene): a popup-coloured
    /// pill centred over the editor, 34.67 tall, its top 4.67 under the tab
    /// strip; the text 12 in, 12 to the 24 px primary buttons (Overwrite,
    /// Reload, 12.67 apart, 8.67 side padding), 11.33 after the last.
    pub const BANNER_TOP: f32 = 4.67;
    pub const BANNER_HEIGHT: f32 = 34.67;
    pub const BANNER_PAD_LEFT: f32 = 12.;
    pub const BANNER_PAD_RIGHT: f32 = 11.33;
    pub const BANNER_GAP: f32 = 12.;
    pub const BANNER_BUTTON_GAP: f32 = 12.67;
    pub const BANNER_BUTTON_HEIGHT: f32 = 24.;
    pub const BANNER_BUTTON_PAD_X: f32 = 8.67;
    pub const TEXT_BUTTON_PAD_X: f32 = 8.;
    /// M10, the forms probe (`banners-none-readonly-hint.png`): typing into a
    /// read-only file shows a popup-coloured card whose top is the caret
    /// line's bottom and whose left edge is the text column's start, 40 tall
    /// with its 1 px border (x 70 to 372.5, y 340 to 380 in the shot); the
    /// lock icon's box 11 in from the border, the text 4 after it, 16 of
    /// padding after the text; the corners about 4.5.
    pub const READ_ONLY_HINT_HEIGHT: f32 = 40.;
    pub const READ_ONLY_HINT_PAD_LEFT: f32 = 11.;
    pub const READ_ONLY_HINT_GAP: f32 = 4.;
    pub const READ_ONLY_HINT_PAD_RIGHT: f32 = 16.;
    pub const READ_ONLY_HINT_RADIUS: f32 = 4.5;
    /// The big-file empty state (`banners-none-big-file-empty-state.png`):
    /// the error circle 32 across (the 16 px `errorOutline` drawn at 36), 28
    /// from the icon's box to the text's 20 px line, the two links' 20 px
    /// lines 8 under it, the focused link's outline 1 px with 1 inside. The
    /// block's centre sits 1 under the island's (tab row included).
    pub const BIG_FILE_ICON: f32 = 36.;
    pub const BIG_FILE_ICON_GAP: f32 = 28.;
    pub const BIG_FILE_LINE: f32 = 20.;
    pub const BIG_FILE_LINKS_GAP: f32 = 8.;
    pub const BIG_FILE_LINK_PAD_X: f32 = 1.;
    /// Soft-wrapped continuation rows start at the text origin (estimate: not
    /// probed; batch 5 left soft wrap, whitespace and the guides for a scene each).
    pub const WRAP_INDENT: f32 = 0.;
    /// Soft wrap keeps this much of the text area free at its right: Fleet
    /// wraps the 300-column line at 104 columns in an 896 px island (62 of
    /// gutter, 7.8 a column) and at 105 in an 897 px one, and at 90 at 16 px
    /// with the island at 1324, where a two-column reserve would leave 89:
    /// a fixed 15-16 px (not the thumb's 6; seventeenth pass), here its
    /// middle, as 16 lands on the step and loses it to rounding.
    pub const WRAP_RESERVE: f32 = 15.5;
    /// A centred editor (`editor.centerEditorHorizontally`) keeps this many
    /// columns of text width (estimate).
    pub const CENTERED_COLUMNS: f32 = 120.;
    /// The caret blinks on a 500 ms half period (estimate; harness G).
    pub const CARET_BLINK_MS: u64 = 500;
    /// The thumb sits flush with the island's right edge (Windows probe).
    pub const SCROLLBAR_THUMB: f32 = 6.;
    pub const SCROLLBAR_THUMB_MIN: f32 = 24.;
    /// With the pointer on the bar, or the thumb held, the thumb is 8 wide over a
    /// track of the same 8 (Linux, 2026-12-07, "The scrollbar under the pointer":
    /// 1264-1272 in the editor, 360-368 in Files).
    pub const SCROLLBAR_THUMB_HOVERED: f32 = 8.;
    /// What takes the pointer for the bar. Fleet's is the track's 8 and no more;
    /// WEEP's own 12 (estimate, not Fleet's: the owner could not grab the bar).
    pub const SCROLLBAR_HIT: f32 = 12.;
    /// The track and the thumb's hovered and pressed colours come and go in about
    /// 150 ms (five of Fleet's frames 37 ms apart, the steps getting smaller), and
    /// a list's thumb stays about 1.5 s after the last scroll before it goes the
    /// same way (gone 1.9-2.0 s after the notch). Both read off frames 40-50 ms
    /// apart: estimates to that grain. Times, so not scaled by the zoom.
    pub const SCROLLBAR_FADE_MS: f32 = 150.;
    pub const SCROLLBAR_LINGER_MS: f32 = 1500.;
    /// The track's round end stops short of the island's bottom edge: at 767 in
    /// Files and 766.5 in the editor, the edge at 771.5 (the same pass). Its near
    /// end starts with the view.
    pub const SCROLLBAR_TRACK_END: f32 = 4.5;
    /// The popup's own scrollbar is narrower (batch 2).
    pub const POPUP_SCROLLBAR_THUMB: f32 = 4.67;
    pub const UI_FONT_SIZE: f32 = 13.;
    /// 42 device px at 1.5 (Windows probe).
    pub const STATUS_BAR_HEIGHT: f32 = 28.;
    pub const STATUS_PAD_X: f32 = 8.;
    /// The right group ends 12 px from the window edge: margin 8 + this.
    pub const STATUS_PAD_RIGHT: f32 = 4.;
    pub const STATUS_GAP: f32 = 12.;
    /// Vim mode (the vim probe, `vim-probe/REPORT.md`, Fleet 1.48's plugin):
    /// the mode pill at the status bar's right end, 69 x 20 whatever its
    /// word, its right edge 8 from the window's (the status bar's right
    /// padding less [`STATUS_PAD_RIGHT`]), 4 above the window's bottom.
    pub const VIM_PILL_WIDTH: f32 = 69.;
    pub const VIM_PILL_HEIGHT: f32 = 20.;
    /// Estimate: the corners read ~4 off the shots.
    pub const VIM_PILL_RADIUS: f32 = 4.;
    /// Estimate: caps 8.5 tall read as a 12 px face (the status text's is 13).
    pub const VIM_PILL_FONT: f32 = 12.;
    /// Estimate: the gap between the language (or the item before) and the
    /// pill or the recording tag, ~7 on the probe's shots at 200 %.
    pub const VIM_PILL_GAP: f32 = 7.;
    /// The recording tag: 32 x 20, 2 left of the pill, its record icon 12
    /// with 4 of padding round the icon and the register's letter.
    pub const VIM_TAG_WIDTH: f32 = 32.;
    pub const VIM_TAG_GAP: f32 = 2.;
    pub const VIM_TAG_ICON: f32 = 12.;
    pub const VIM_TAG_PAD: f32 = 4.;
    /// Estimate: the command line's text from the status bar's left edge
    /// (~6 on the probe's `m11-cmdline-typed.png`), in the editor's face at
    /// [`VIM_PILL_FONT`].
    pub const VIM_COMMAND_LINE_X: f32 = 6.;
    /// A popup (the `+` tool chooser, batch 2): 1 px border, 6 px padding, a 24 px
    /// search field, 6, a separator, 6, 28 px rows with an 8 px left pad, a 16 px
    /// icon and a 4 px gap. Width 166, height capped at 316.67 (estimate: fixed).
    pub const POPUP_RADIUS: f32 = 6.;
    pub const POPUP_PAD: f32 = 6.;
    pub const POPUP_FIELD_HEIGHT: f32 = 24.;
    pub const POPUP_ROW_HEIGHT: f32 = 28.;
    pub const POPUP_ROW_PAD_X: f32 = 8.;
    pub const POPUP_ROW_ICON_GAP: f32 = 4.;
    pub const POPUP_ROW_RADIUS: f32 = 4.;
    pub const POPUP_WIDTH: f32 = 166.;
    pub const POPUP_MAX_HEIGHT: f32 = 316.67;
    /// The popup opens 2 px below the tab row, its left edge on the `+` glyph's
    /// left edge, 8 px into the 28 px box (batch 2: popup at 233.3, glyph at 234).
    pub const POPUP_OFFSET_Y: f32 = 2.;
    pub const POPUP_OFFSET_X: f32 = 8.;
    /// The popup's shadow, heavier below. Fleet on Linux (M10 merged-tree pass,
    /// `goto-fleet-tools`, `confirm-fleet-delete-folder`): it fades out 5.5
    /// above the frame, 13.5 at the sides (less near the top corners) and 22
    /// below, so it reaches 13.5 from a box moved 8 down; gpui's blur reaches
    /// about twice its radius, so 6.75 offset 8 (batch 2's estimate was 8
    /// offset 2, which reached 14 above).
    pub const POPUP_SHADOW_BLUR: f32 = 6.75;
    pub const POPUP_SHADOW_OFFSET_Y: f32 = 8.;
    /// A tooltip (batch 3): padding 8, 13 px text on an 18 px line, radius 4
    /// (estimate), at most 600 wide (estimate), 2 px below the hovered tab.
    pub const TOOLTIP_PAD_X: f32 = 8.;
    pub const TOOLTIP_PAD_Y: f32 = 8.;
    /// The tooltip's top sits 16 px below the pointer (batch 3: pointer at 56, box at 72).
    pub const TOOLTIP_OFFSET_Y: f32 = 16.;
    pub const TOOLTIP_LINE: f32 = 18.;
    pub const TOOLTIP_RADIUS: f32 = 4.;
    /// Fleet's tab tooltip wrapped at 616 wide (batch 3).
    pub const TOOLTIP_MAX_WIDTH: f32 = 616.;
    /// A one-line tooltip cut with an ellipsis: Fleet's terminal tab's box is
    /// 430-833.5 (M10 editor forms, `terminal-linux`, `tab-tooltip`).
    pub const TOOLTIP_LINE_MAX_WIDTH: f32 = 403.5;
    /// The gap before a chord on the tooltip's line ("Open Problems Ctrl+E",
    /// batch 11: the chord's ink 5.33 after the label's).
    pub const TOOLTIP_SHORTCUT_GAP: f32 = 5.33;
    /// The Goto panel (batch 6, `docs/fleet-probe.md` sixth pass): 680 wide,
    /// centred, its top at 64.67 and its bottom at 743.33 in an 800 window when
    /// it holds a preview (`GOTO_MAX_HEIGHT`), else as tall as its rows plus 2.
    /// Inside, 8 px from the edges: the tab chips (28 tall, 5.33 below the
    /// top), 10, the field (28 with the 2 px ring outside), 6, the filter
    /// buttons (24), 8, a 26 px header, then 26 px rows with a 24 px wash;
    /// without the buttons the rows start 10 below the ring. The preview box
    /// sits at the bottom, 6.67 above the popup's edge, taking half of what is
    /// left under the list's top once the 8 px gap is taken out (Fleet's
    /// `splitRatioVertical` 0.5; 274.67 tall in an 800 window).
    pub const GOTO_TOP: f32 = 64.67;
    pub const GOTO_MAX_HEIGHT: f32 = 678.67;
    pub const GOTO_WIDTH: f32 = 680.;
    pub const GOTO_PREVIEW_SHARE: f32 = 0.5;
    pub const GOTO_FIELD_HEIGHT: f32 = 28.;
    pub const GOTO_ROW_HEIGHT: f32 = 24.;
    pub const GOTO_TAB_HEIGHT: f32 = 28.;
    pub const GOTO_TAB_PAD_X: f32 = 8.;
    pub const GOTO_TAB_GAP: f32 = 6.;
    pub const GOTO_TAB_TOP: f32 = 5.33;
    pub const GOTO_TAB_FIELD_GAP: f32 = 10.;
    pub const GOTO_PAD: f32 = 8.;
    pub const GOTO_CHIP_HEIGHT: f32 = 24.;
    pub const GOTO_CHIP_GAP: f32 = 10.67;
    pub const GOTO_CHIP_TOP_GAP: f32 = 6.;
    pub const GOTO_BLOCK_GAP: f32 = 8.;
    pub const GOTO_LIST_FIELD_GAP: f32 = 10.;
    pub const GOTO_HEADER_HEIGHT: f32 = 26.;
    pub const GOTO_ROW_PITCH: f32 = 26.;
    /// M12: a line of code under a Recent Locations row (estimate: WEEP's
    /// own list, the editor's line at Fleet's 13 px).
    pub const GOTO_CODE_ROW_PITCH: f32 = 20.;
    pub const GOTO_PREVIEW_BOTTOM_PAD: f32 = 6.67;
    pub const GOTO_BOTTOM_PAD: f32 = 2.;
    /// Ctrl+Tab's "Switch Files" (the owner's screencast of Fleet 1.48 at
    /// scale 2, 2026-12-10): the Goto frame's colours and rows (26 apart,
    /// 8 to the icon, 4 to the text); inside its 1 px border the semibold
    /// title 15 in with its middle 20 below the top (a 38 tall header),
    /// the first row's box 46.5 below the top, the rows 4.5 in with a 24
    /// tall highlight in their 26, 2.5 under the last. Its radius and
    /// shadow are the popups'. Fleet hangs it 28 below the editor's island,
    /// as wide as that; WEEP centres it in the window, as wide as its
    /// longest name (the owner's ask): at least 280 wide, 40 from the
    /// window's edges, 16 between a name and its row's × (estimates).
    pub const SWITCHER_MIN_WIDTH: f32 = 280.;
    pub const SWITCHER_MARGIN: f32 = 40.;
    pub const SWITCHER_CLOSE_GAP: f32 = 16.;
    pub const SWITCHER_TITLE_PAD_X: f32 = 15.;
    pub const SWITCHER_HEADER_HEIGHT: f32 = 38.;
    pub const SWITCHER_LIST_TOP: f32 = 7.5;
    pub const SWITCHER_LIST_PAD_X: f32 = 4.5;
    pub const SWITCHER_ROW_HIGHLIGHT: f32 = 24.;
    pub const SWITCHER_BOTTOM_PAD: f32 = 2.5;
    pub const GOTO_ICON_BUTTON: f32 = 24.;
    /// The Tools list: 8 above its separator, 4 below it (batch 6).
    pub const GOTO_SEPARATOR_ABOVE: f32 = 8.;
    pub const GOTO_SEPARATOR_BELOW: f32 = 4.;
    /// The Text Search tab (batch 7): the folder and mask fields 6 below the
    /// ring, 28 tall, the mask 164 wide, 8 apart; a 28 px count row; the
    /// Replace and Replace All buttons 8.67 apart, 11.33 above the bottom.
    pub const SEARCH_MASK_WIDTH: f32 = 164.;
    pub const SEARCH_COUNT_ROW: f32 = 28.;
    /// Text Search with nothing typed: the popup ends 16.67 under the folder
    /// row (ninth pass: 170.67 to 187.33).
    pub const SEARCH_IDLE_BOTTOM_PAD: f32 = 16.67;
    /// Text Search that found nothing (start-gaps lane, `f-ts2`, `f-ts4`):
    /// no count row, the popup ends 123 under the folder row (172 to 295
    /// inside the border: the popup 232 tall at 1280 × 800), "Nothing found"
    /// (`text.tertiary`) centred 6.5 under that space's middle (cap top
    /// 233.5), with a filter set over Fleet's link (`link.text.default`) on
    /// a second line 18 under it (cap tops 225.5 and 243.5). The drop is
    /// taken as 13 of top padding.
    pub const SEARCH_NOTHING_HEIGHT: f32 = 123.;
    pub const SEARCH_NOTHING_LINE: f32 = 18.;
    pub const SEARCH_NOTHING_DROP: f32 = 13.;
    pub const GOTO_BUTTONS_PAD: f32 = 11.33;
    pub const GOTO_BUTTON_GAP: f32 = 8.67;
    /// Estimates left in the Goto panel: the preview box's radius and its
    /// breadcrumb footer, the Symbols in File tree's indent per level.
    pub const GOTO_PREVIEW_RADIUS: f32 = 6.;
    pub const GOTO_PREVIEW_FOOTER: f32 = 24.;
    pub const GOTO_TREE_INDENT: f32 = 24.;
    /// A key-cap hint (`shortcut.*`): 20 tall, 4 px padding, radius 3 (estimate).
    pub const SHORTCUT_HEIGHT: f32 = 20.;
    pub const SHORTCUT_PAD_X: f32 = 4.;
    pub const SHORTCUT_RADIUS: f32 = 3.;
    /// Context menus (batch 7): the popup's top-left corner at the pointer,
    /// 6 px padding, 28 px rows with 8 px row padding, a separator block of
    /// 12 (the 1 px line with 5.5 above and below), the shortcut in
    /// `text.secondary` right-aligned; the width follows the longest row
    /// (the tree's menu 230.67, the editor's 232, a tab's 170.67, the main
    /// menu 139), with 40 between a label and its shortcut: batch 13's
    /// breakpoint menu (M8) was 205.5 wide for "Remove Breakpoint" (119.9 in
    /// Inter 13) and its 16 px ⌫, which leaves 40, and 40 also gives batch 7's
    /// editor menu its 232 from "Reformat Code" and "Alt+Shift+F" (24 gave 216).
    pub const MENU_ROW_HEIGHT: f32 = 28.;
    pub const MENU_ROW_PAD_X: f32 = 8.;
    pub const MENU_MIN_WIDTH: f32 = 140.;
    pub const MENU_SHORTCUT_GAP: f32 = 40.;
    pub const MENU_SEPARATOR_PAD: f32 = 5.5;
    /// M8, twenty-fourth pass: a hint line closing a menu (the run icon's
    /// "⇧Click on icon to Run, ⌥Click to Debug") is laid on a row's 28 px
    /// line, but its box ends 18.5 under its top, then the menu's padding:
    /// Fleet's menu is 88.5 tall for two rows and the hint (1 + 6 + 56 +
    /// 18.5 + 6 + 1), the hint's cap centre 12.5 under its top as a row's is
    /// 13 under its own.
    pub const MENU_HINT_HEIGHT: f32 = 18.5;
    /// M10 (problems-forms pass, `problems-sliders-menu.png`): a header row
    /// ("Sort by") is 29.5 tall, its text on a row's 28 px line: the first
    /// row's wash starts 35.5 under the menu's border (139.5 + 29.5 = 169
    /// for a menu at 105.5 with 6 of padding).
    pub const MENU_HEADER_HEIGHT: f32 = 29.5;
    /// M10 (branch-menu lane, `fleet-shots/branch-menu/more-02`, diff-forms
    /// branch-13): a branch row's "⋮" is a 20 px square 4 in from the 28 px
    /// row's top and 8 (the row's padding) from its right end, the 16 px
    /// `moreVertical` centred in it, washed `ghostButton.off.background.
    /// hovered` under the pointer; its radius is an estimate. The current
    /// branch's dot is 4.67 across (git probe, branch-02), centred 8 into
    /// the rows' icon place; the branch names (and "Remote Branches ›") start
    /// 4 further right than "Create New Branch..." after its 16 px "+", so
    /// the dot's place is 20 wide (remote-01, more-09). A row's detail ("↑0
    /// ↓0", `text.secondary`) starts 6 after the label's ink (remote-01): 4
    /// between the boxes. The widest row keeps 24 between its detail and the
    /// "⋮" (more-02: 24.5).
    pub const MENU_MORE_BUTTON: f32 = 20.;
    pub const MENU_MORE_RADIUS: f32 = 4.;
    pub const MENU_DOT: f32 = 4.67;
    pub const MENU_DOT_SLOT: f32 = 20.;
    pub const MENU_DETAIL_GAP: f32 = 4.;
    pub const MENU_MORE_GAP: f32 = 24.;
    /// A submenu headed by a search row ("Remote Branches ›") was 203.5 wide
    /// over rows needing about 170, typed into or not (remote-01, -02): a
    /// least width, as `MENU_MIN_WIDTH` is for plain menus (estimate that it
    /// is one).
    pub const SEARCH_MENU_MIN_WIDTH: f32 = 203.5;
    /// Confirm dialogs (M10 pass, Fleet's Delete Folder and Git Revert on
    /// Linux): 480 wide, centred across the window with its top 64 under the
    /// window's (where the Goto popup's is), radius 8, 20 px of padding; the
    /// title in regular weight with a 14 px cap height on a 24 line, a 20 px
    /// close box in the top-right corner of the padding; 11 to the message
    /// (the UI font in the popup's text colour on a 16 line), 20 to the
    /// buttons: Cancel first, the action last and focused, 12 apart, each at
    /// least 60 wide with 8 px of padding inside its 1 px border.
    pub const DIALOG_WIDTH: f32 = 480.;
    pub const DIALOG_TOP: f32 = 64.;
    pub const DIALOG_RADIUS: f32 = 8.;
    pub const DIALOG_PAD: f32 = 20.;
    pub const DIALOG_BUTTON_GAP: f32 = 12.;
    pub const DIALOG_BUTTON_MIN_WIDTH: f32 = 60.;
    pub const DIALOG_BUTTON_PAD_X: f32 = 8.;
    pub const DIALOG_TITLE_FONT: f32 = 19.;
    pub const DIALOG_TITLE_LINE: f32 = 24.;
    pub const DIALOG_CLOSE_BOX: f32 = 20.;
    pub const DIALOG_TITLE_GAP: f32 = 11.;
    pub const DIALOG_MESSAGE_LINE: f32 = 16.;
    pub const DIALOG_BUTTONS_GAP: f32 = 20.;
    /// M10 forms (search-forms lane, `confirm-revert.png`, Linux): Git Revert's
    /// "Do not ask again" row 12 under the message's line, 16 tall, a 14 px
    /// check box (149-163 against the message's cap at 123-133) and its label
    /// 8 after it; the buttons keep their 20 under it (184-208, the dialog
    /// 64-228).
    pub const DIALOG_CHECK_TOP: f32 = 12.;
    /// M10 (branch-menu lane, `fleet-shots/branch-menu/more-05`, "Push to a
    /// New Remote Branch"): a dialog's field sits 8 under its label's line
    /// (estimate from the label's ink, centred at 128, and the field's top
    /// at 144).
    pub const DIALOG_FIELD_GAP: f32 = 8.;
    pub const DIALOG_CHECK_ROW: f32 = 16.;
    pub const DIALOG_CHECKBOX: f32 = 14.;
    pub const DIALOG_CHECK_GAP: f32 = 8.;
    /// Toasts: the tui skin's box width (360, estimate); 8 apart and shown
    /// 5 s unless an error (estimates). Fleet's toast (M10 pass, Linux) sits
    /// where the Notifications popup does, as wide (`NOTIFICATIONS_*`).
    pub const TOAST_WIDTH: f32 = 360.;
    pub const TOAST_GAP: f32 = 8.;
    pub const TOAST_MS: u64 = 5000;
    /// A notification's content, in a toast and in the popup's cards (M10
    /// pass, Fleet's error toast on Linux): the 16 px icon 12 in, 8 to the
    /// text, 18 px lines, the first line's top 15 under the toast's top, 12
    /// under the message's wash and at the right; the message's wash 4 px
    /// around it. The popup's cards sit 6 in from its sides and its
    /// separator, radius 8 (estimate).
    pub const NOTIFICATION_PAD_X: f32 = 12.;
    pub const NOTIFICATION_PAD_TOP: f32 = 15.;
    pub const NOTIFICATION_PAD_BOTTOM: f32 = 12.;
    pub const NOTIFICATION_MESSAGE_PAD: f32 = 4.;
    /// M10 (branch-menu lane, `fleet-shots/branch-menu/more-11`): a link
    /// under a notification's title ("Restore") has its line's centre 28.5
    /// under the title's, so 10.5 between the two 18 px lines.
    pub const NOTIFICATION_LINK_GAP: f32 = 10.5;
    pub const NOTIFICATION_CARD_INSET: f32 = 6.;
    pub const NOTIFICATION_RADIUS: f32 = 8.;
    pub const NOTIFICATION_ICON_GAP: f32 = 8.;
    pub const NOTIFICATION_LINE: f32 = 18.;
    /// M10 forms (search-forms lane, `notifications-fleet-fade-*`, Linux):
    /// a popup card's title line 8 under its top (the toast's is 15); its
    /// time at that line's right, 6 from the card's edge, in a 10 px face
    /// (digits 7 tall); the unread dot 4 px, its right edge 42 from the
    /// card's (the same under "16:11" and "17:08"); the title
    /// kept 42 short of the content's right for them (estimate from where
    /// Fleet's title wrapped). The toolbar bell's count badge: a 14 px disc
    /// on the button's top edge, 1.5 past its right, a 10 px count.
    /// `NOTIFICATION_READ_MS`: the card reads (fill, dot and badge go) this
    /// long after the popup opens: Fleet's were unread at 0.8 s and read at
    /// 2.8 s (estimate between).
    pub const NOTIFICATION_CARD_PAD_TOP: f32 = 8.;
    pub const NOTIFICATION_META_RIGHT: f32 = 6.;
    pub const NOTIFICATION_TIME_FONT: f32 = 10.;
    pub const NOTIFICATION_DOT: f32 = 4.;
    pub const NOTIFICATION_DOT_RIGHT: f32 = 42.;
    pub const NOTIFICATION_META_WIDTH: f32 = 42.;
    pub const NOTIFICATION_BADGE: f32 = 14.;
    pub const NOTIFICATION_BADGE_OVERHANG: f32 = 1.5;
    pub const NOTIFICATION_BADGE_FONT: f32 = 10.;
    pub const NOTIFICATION_READ_MS: u64 = 2000;
    /// The Search tool (batch 7 and 8 do not cover it; estimates): a 28 px
    /// field like the find bar's, 6 px gaps, 24 px result rows indented 16 per
    /// level, the match line in the editor face.
    pub const SEARCH_FIELD_HEIGHT: f32 = 28.;
    pub const SEARCH_GAP: f32 = 6.;
    pub const SEARCH_ROW_HEIGHT: f32 = 24.;
    pub const SEARCH_INDENT: f32 = 16.;
    /// M10 forms, the search-forms lane (Linux, scale 2, `search-tool-fleet-*`
    /// in `fleet-shots/search-forms/`; `docs/fleet-probe.md`, "M10 forms:
    /// search-forms"). Measured from the island's edges (island 8–368): the
    /// chevron's 16 px box 2 in, the fields 32 in and 6 short of the right;
    /// the query and Replace fields 24 tall, the In folder and File mask
    /// fields 28, 8 apart, the first 1 under the tool's top (40 under the island's);
    /// Replace All a 24 px secondary button 8 right of its field; the counter
    /// row 27 tall 8 under the last field, the sliders' 20 px button at its
    /// right end; the results 4 under it in rows 26 apart, their selection
    /// 24 tall (1 in at top and bottom); a header row's chevron 5.5 into the
    /// row and 24 further per level, a match's text 14 in and 16 further per
    /// level; the count badge a 16 px pill 4 from the row's right end.
    pub const SEARCH_TOOL_TOP: f32 = 1.;
    /// The replace chevron's box: 20 square, 6 from the island's edge and 6
    /// before the field (Linux, 1.48, a user's shot at scale 1.5, 2026-12-08:
    /// the hovered wash 22.5-51 x 161-191, the island's edge at 13, the
    /// field's border at 60). It was a 16 px box 2 from the edge.
    pub const SEARCH_TOOL_CHEVRON_X: f32 = 6.;
    pub const SEARCH_TOOL_CHEVRON_BOX: f32 = 20.;
    pub const SEARCH_TOOL_FIELD_X: f32 = 32.;
    pub const SEARCH_QUERY_HEIGHT: f32 = 24.;
    pub const SEARCH_FILTER_HEIGHT: f32 = 28.;
    pub const SEARCH_FIELD_GAP: f32 = 8.;
    pub const SEARCH_REPLACE_ALL_GAP: f32 = 8.;
    pub const SEARCH_COUNTER_TOP: f32 = 8.;
    pub const SEARCH_COUNTER_ROW: f32 = 27.;
    pub const SEARCH_SLIDERS_BUTTON: f32 = 20.;
    pub const SEARCH_RESULTS_TOP: f32 = 4.;
    /// The empty texts are centred 3.5 above the middle of the space under
    /// the counter (Fleet's at 452.5 where that middle is 456).
    pub const SEARCH_EMPTY_LIFT: f32 = 7.;
    pub const SEARCH_RESULT_ROW: f32 = 26.;
    pub const SEARCH_RESULT_FILL_INSET: f32 = 1.;
    pub const SEARCH_RESULT_CHEVRON_X: f32 = 5.5;
    pub const SEARCH_RESULT_HEADER_INDENT: f32 = 24.;
    pub const SEARCH_RESULT_LINE_X: f32 = 14.;
    pub const SEARCH_RESULT_LINE_INDENT: f32 = 16.;
    pub const SEARCH_BADGE: f32 = 16.;
    pub const SEARCH_BADGE_RIGHT: f32 = 4.;
    /// The badge's digit is 7 px tall: an 11 px face (estimate from the cap).
    pub const SEARCH_BADGE_FONT: f32 = 11.;
    /// The sliders menu (`search-tool-fleet-sliders-*`): its top on the
    /// button's, its left 1 right of it, 139 wide, 6 of padding; the group
    /// headers ("Filter", "Group By") 30 tall in `text.secondary`, the rows
    /// 28 (`MENU_ROW_HEIGHT`) with a check column: the label 33.5 in, the
    /// check 15 in, the menu's left 0.5 right of the button; the hovered row in `listItem.background.focused`.
    pub const SEARCH_MENU_WIDTH: f32 = 139.;
    pub const SEARCH_MENU_GAP: f32 = 0.5;
    /// Replace All: 85.5 wide, its words' ink 9.5 in (7 of padding inside
    /// the 1 px border, the glyph's own bearing).
    pub const SEARCH_REPLACE_ALL_PAD_X: f32 = 7.;
    pub const SEARCH_MENU_HEADER: f32 = 30.;
    pub const SEARCH_MENU_CHECK_X: f32 = 15.;
    pub const SEARCH_MENU_LABEL_X: f32 = 33.5;
    /// How much of a long match line shows past its match (characters), and
    /// the UI face's mean advance per point of size used to count what fits
    /// (estimates, set so a line whose match fits stays whole and one 16
    /// deeper shifts, as in the `typed` and `grouped` shots).
    /// (Both plain numbers, not sizes: not in `Metrics`.)
    pub const SEARCH_MATCH_MARGIN: usize = 1;
    pub const SEARCH_CHAR_ADVANCE: f32 = 0.5;
    /// The Settings tool (batch 8, `docs/fleet-probe.md` seventh pass): a tab in
    /// the editor island holding a 720 px column centred in it. The search field
    /// (28, with the 2 px ring) has its top at y 116 in the 1280×800 window, 40
    /// under the top of WEEP's pane body (Fleet's tab row ends 8 lower than
    /// WEEP's strip, so this is 32 under Fleet's); 18 under it the scope row (a
    /// 28 px "Global" chip in the `tab.*.selectedFocused` colours, the workspace
    /// name 16 after it, "Plugins" at the right); 8.67 under that a 1 px
    /// separator. Below: a 200 px section tree of 34 px rows (32 px wash, labels
    /// 35.33 in, children 16.67 further) starting 30 under the separator, and
    /// 26 to its right the content: a 20 px section title 24 under the separator
    /// on a 32 line, 12 to a card (`background.secondary`, 494.67 wide, 9.33 px
    /// top and bottom padding) of 40 px rows whose labels start 26.67 in; the
    /// 24 px controls end 40 before the card's right edge and start 108 after
    /// the label column or 10 after a longer label; a 15 px group title on a
    /// 32 line, 8.67 under the card's padding or a 16 px spacer after the
    /// previous group, 1.33 above its first row (the three read off page 3:
    /// card top to first control centre 71.33, row centre to title centre
    /// 60.67, title centre to row centre 37.33); 16 px checkboxes with the
    /// label 8 after, a description line of 17 under it; cards 20.67 apart
    /// before the next title; the content scrolls under the fixed tree with a
    /// 6 px scrollbar at the card's right edge.
    pub const SETTINGS_COLUMN_WIDTH: f32 = 720.;
    /// M10: in a pane narrower than the column plus twice this, the column
    /// fills the pane less 6 at each side, the page list keeping its width and
    /// the page taking what is left (Linux, `fixes/f01.png`: a 528 pane, the
    /// rule under the scope row 382 to 898 in an island 376 to 904).
    pub const SETTINGS_COLUMN_INSET: f32 = 6.;
    pub const SETTINGS_FIELD_TOP: f32 = 40.;
    pub const SETTINGS_FIELD_HEIGHT: f32 = 28.;
    pub const SETTINGS_SCOPE_GAP: f32 = 18.;
    pub const SETTINGS_SCOPE_HEIGHT: f32 = 28.;
    pub const SETTINGS_SCOPE_NAME_GAP: f32 = 16.;
    /// M10 (start-forms): the scope row's two chips 4 apart (Linux, scale 2:
    /// Global's 464-521.5, the workspace's from 525.5; `f-ws-0.png`,
    /// `f-ws-1.png`), and the workspace scope's "Edit in settings.json"
    /// 24 under the page list's last row, 16 in (estimate read off
    /// `settings-workspace-scope.png`: ink centred 600, x 480).
    pub const SETTINGS_SCOPE_CHIP_GAP: f32 = 4.;
    pub const SETTINGS_TREE_LINK_GAP: f32 = 24.;
    pub const SETTINGS_TREE_LINK_PAD: f32 = 16.;
    pub const SETTINGS_SEPARATOR_GAP: f32 = 8.67;
    pub const SETTINGS_TREE_WIDTH: f32 = 200.;
    pub const SETTINGS_TREE_TOP: f32 = 30.;
    pub const SETTINGS_TREE_ROW: f32 = 34.;
    pub const SETTINGS_TREE_WASH: f32 = 32.;
    pub const SETTINGS_TREE_PAD_X: f32 = 35.33;
    pub const SETTINGS_TREE_CHEVRON_X: f32 = 15.33;
    pub const SETTINGS_TREE_INDENT: f32 = 16.67;
    pub const SETTINGS_CONTENT_GAP: f32 = 26.;
    pub const SETTINGS_TITLE_TOP: f32 = 24.;
    pub const SETTINGS_TITLE_SIZE: f32 = 20.;
    pub const SETTINGS_TITLE_LINE: f32 = 32.;
    pub const SETTINGS_TITLE_GAP: f32 = 12.;
    pub const SETTINGS_TITLE_PAD_X: f32 = 4.;
    pub const SETTINGS_CARD_PAD: f32 = 9.33;
    pub const SETTINGS_CARD_PAD_RIGHT: f32 = 40.;
    pub const SETTINGS_CARD_PAD_X: f32 = 26.67;
    pub const SETTINGS_CARD_RADIUS: f32 = 8.;
    pub const SETTINGS_ROW: f32 = 40.;
    pub const SETTINGS_LABEL_WIDTH: f32 = 108.;
    pub const SETTINGS_LABEL_GAP: f32 = 10.;
    pub const SETTINGS_CONTROL_WIDTH: f32 = 320.;
    pub const SETTINGS_CONTROL_HEIGHT: f32 = 24.;
    pub const SETTINGS_CONTROL_PAD_X: f32 = 6.;
    pub const SETTINGS_GROUP_TITLE_SIZE: f32 = 15.;
    pub const SETTINGS_GROUP_TITLE_LINE: f32 = 32.;
    pub const SETTINGS_GROUP_GAP: f32 = 1.33;
    pub const SETTINGS_GROUP_TOP: f32 = 8.67;
    pub const SETTINGS_GROUP_SPACER: f32 = 16.;
    pub const SETTINGS_SCROLLBAR: f32 = 6.;
    pub const SETTINGS_SCOPE_PAD_X: f32 = 8.67;
    pub const SETTINGS_CHECKBOX: f32 = 16.;
    pub const SETTINGS_CHECKBOX_GAP: f32 = 8.;
    pub const SETTINGS_DESCRIPTION_LINE: f32 = 17.;
    pub const SETTINGS_CARD_GAP: f32 = 20.67;
    /// The modified-value bar (ninth pass): 2 wide at the card's left edge, 24
    /// tall on the row. The dropdown list: 2.33 outside the control each side,
    /// 3.33 under it, 4.67 padding, rows 26.67 apart with a 24 px wash.
    pub const SETTINGS_MODIFIED_WIDTH: f32 = 2.;
    pub const SETTINGS_MODIFIED_HEIGHT: f32 = 24.;
    /// "Reset to default" (Linux probe 2026-12-09, "Reset to default"): a
    /// 16 px ghost button left of the card, its right edge 6 before the
    /// card's (the modified bar's) left edge, centred on the row's control
    /// line; the hovered fill's corners about 2.
    pub const SETTINGS_RESET_BOX: f32 = 16.;
    pub const SETTINGS_RESET_GAP: f32 = 6.;
    pub const SETTINGS_RESET_RADIUS: f32 = 2.;
    pub const SETTINGS_OPTIONS_OVERHANG: f32 = 2.33;
    pub const SETTINGS_OPTIONS_GAP: f32 = 0.67;
    pub const SETTINGS_OPTIONS_PAD: f32 = 1.;
    pub const SETTINGS_OPTIONS_PAD_X: f32 = 6.33;
    pub const SETTINGS_OPTION_GAP: f32 = 2.67;
    pub const SETTINGS_OPTION_ROW: f32 = 26.67;
    pub const SETTINGS_OPTION_WASH: f32 = 24.;
    /// The `showShortcuts` pill (ninth pass): 56 tall, its bottom 64 above the
    /// window's, centred; 146.67 wide for "Ctrl+Shift+F" at about 18 px, so
    /// 23 of side padding (estimate); radius 8 (estimate).
    pub const SHORTCUT_OVERLAY_HEIGHT: f32 = 56.;
    pub const SHORTCUT_OVERLAY_BOTTOM: f32 = 64.;
    pub const SHORTCUT_OVERLAY_PAD_X: f32 = 23.;
    pub const SHORTCUT_OVERLAY_FONT: f32 = 18.;
    pub const SHORTCUT_OVERLAY_RADIUS: f32 = 8.;
    /// The zoom indicator (`zoom.rs`, WEEP's own: Fleet has no wheel zoom),
    /// every size an estimate: a popup card of the toolbar's 28 px ghost
    /// buttons 4 apart, 4 of padding, the label and "Reset all" 8 in, the
    /// percentage in a 44 wide box so the card keeps its width.
    pub const ZOOM_INDICATOR_PAD: f32 = 4.;
    pub const ZOOM_INDICATOR_LABEL_PAD: f32 = 8.;
    pub const ZOOM_INDICATOR_PERCENT_WIDTH: f32 = 44.;
    /// The Notifications popup (batch 7): under the bell at the toolbar's
    /// right end, 318.67 wide with its right edge 6.67 from the window's, a
    /// 32 px header (the title 10.67 in, three 24 px icon buttons at the right)
    /// over a 1 px `popup.separator`, then the rows or a 105.33 px empty state.
    /// On Linux Fleet's frame (and the toast's) is 952-1272: 320 wide, 8 from
    /// the window's edge as the islands are (M10 merged-tree pass,
    /// `toast-fleet-toast`); a platform difference, Windows' values kept there.
    pub const NOTIFICATIONS_WIDTH: f32 = if cfg!(target_os = "linux") {
        320.
    } else {
        318.67
    };
    pub const NOTIFICATIONS_TOP_GAP: f32 = 0.67;
    pub const NOTIFICATIONS_RIGHT: f32 = if cfg!(target_os = "linux") { 8. } else { 6.67 };
    pub const NOTIFICATIONS_HEADER: f32 = 32.;
    pub const NOTIFICATIONS_PAD_X: f32 = 10.67;
    pub const NOTIFICATIONS_EMPTY_HEIGHT: f32 = 105.33;
    pub const NOTIFICATIONS_ICON_GAP: f32 = 5.33;
    /// The Files tree's keyboard-highlight rectangle (`files.keyboardNavigation`
    /// highlight): 1 px of `tree.focusBorder` (estimate).
    pub const TREE_HIGHLIGHT_BORDER: f32 = 1.;
    /// The underline under a compact chain's chosen name
    /// (`files/next-compact-folder`): about 1 px (the keyboard probe's
    /// `81-cf-start`, two device rows at 200 %; estimate).
    pub const TREE_COMPACT_UNDERLINE: f32 = 1.;
    /// The tree's type-to-search field (the keyboard probe, `55-type-ut`,
    /// `56-type-util`, at 200 %): 56 by 24 with its border whatever the
    /// query, 12 in from the island's right edge, its top 9 below the root
    /// row's, the text 5.5 in from the border. Taken against the tree's own
    /// box, whose offsets from the island are not measured (estimates).
    pub const TREE_SEARCH_WIDTH: f32 = 56.;
    pub const TREE_SEARCH_HEIGHT: f32 = 24.;
    pub const TREE_SEARCH_RIGHT: f32 = 12.;
    pub const TREE_SEARCH_TOP: f32 = 9.;
    pub const TREE_SEARCH_PAD_X: f32 = 5.5;
    // M8 (D): the Debug and Breakpoints tools and the Debugger Console
    // (`debug_tool.rs`, `breakpoints_tool.rs`, `debug_console.rs`), batch 13
    // (Fleet 1.48: the right panel's island at 912-1272, its content 76
    // down after the tab band; the bottom panel's island at 376).
    /// The Debug tool's sections: a title row 37.5 tall (13 px semibold
    /// `text.primary`, its ink 8 in from the island: the panel's 6 and 2),
    /// 2.5 under the section's top; sections split by a 2 px line in the
    /// window's colour (`background.primary`) inset 6 each side, 5 above the
    /// next section (Processes' title centred 97.25, the splitters at
    /// 159.5 and 354, Threads & Frames' title 188, Variables' 382.25).
    pub const DEBUG_SECTION_HEADER: f32 = 37.5;
    pub const DEBUG_SECTION_TOP: f32 = 2.5;
    pub const DEBUG_SECTION_PAD_X: f32 = 2.;
    pub const DEBUG_SPLITTER: f32 = 2.;
    pub const DEBUG_SPLITTER_GAP: f32 = 5.;
    /// Processes: 17.5 under its last session row to the splitter.
    pub const DEBUG_PROCESSES_BOTTOM: f32 = 17.5;
    /// Threads & Frames' share of the height under Processes (192.5 of
    /// 610.5 here; estimate: that it is a share and not a row count). A
    /// ratio, so not in [`Metrics`] (read as `metrics::DEBUG_FRAMES_SHARE`).
    pub const DEBUG_FRAMES_SHARE: f32 = 0.315;
    /// The Processes toolbar: 20 px buttons (the floating panel's hover wash,
    /// 40 px at 2x) on a 28 pitch, 16 px icons; the last one's right edge 8
    /// in from the island's (2 inside the panel's padding).
    pub const DEBUG_TOOLBAR_BUTTON: f32 = 20.;
    pub const DEBUG_TOOLBAR_GAP: f32 = 8.;
    /// The trees' rows (26 pitch, 24 wash inset 6 as the Files tree): the
    /// chevron's 16 px box 6 into the wash, the text 4 after it (944), a
    /// level 24 further (the frames' text at 968); a session's icon in the
    /// chevron's place with a 5 px state dot at its bottom-right corner.
    pub const DEBUG_ROW_PAD: f32 = 6.;
    pub const DEBUG_INDENT: f32 = 24.;
    pub const DEBUG_CHEVRON_GAP: f32 = 4.;
    pub const DEBUG_BADGE: f32 = 5.;
    /// Add Watch: a 24 px `button.secondary`, 8 of padding, its right edge 9
    /// from the island's (3 inside the panel's padding), 83.5 wide.
    pub const DEBUG_ADD_WATCH_PAD_X: f32 = 8.;
    pub const DEBUG_ADD_WATCH_RIGHT: f32 = 3.;
    /// The Breakpoints tool: a 26 px title row 2 under the content's top
    /// ("Breakpoints" 13 px semibold, the count 5 after it in `text.secondary`,
    /// the check box at the right as the rows'), then the rows: a 10 px
    /// breakpoint dot centred in the chevron's 16 px box, the name, the
    /// folder 5 after it in `text.secondary`.
    pub const BREAKPOINTS_TOP: f32 = 2.;
    pub const BREAKPOINTS_HEADER: f32 = 26.;
    pub const BREAKPOINTS_COUNT_GAP: f32 = 5.;
    pub const BREAKPOINTS_DOT: f32 = 10.;
    pub const BREAKPOINTS_FOLDER_GAP: f32 = 5.;
    /// The Debugger Console: its lines 32.5 in from the island, from the
    /// tab band's bottom, wrapped (estimate: 8 of right padding); the input
    /// a 100 px band of `background.secondary` across the island's bottom,
    /// a `text.tertiary` chevron (its 16 px box 7.75 in) on its first line,
    /// centred 16.75 under the band's top.
    pub const CONSOLE_PAD_X: f32 = 32.5;
    pub const CONSOLE_PAD_RIGHT: f32 = 8.;
    pub const CONSOLE_INPUT_HEIGHT: f32 = 100.;
    pub const CONSOLE_PROMPT_X: f32 = 7.75;
    pub const CONSOLE_PROMPT_CENTRE: f32 = 16.75;
    /// M8 (D): an evaluation's block in the Debugger Console (batch 13,
    /// debug-fleet-console-evaluated, 2x px, the island 752-1808): a 1 px
    /// `separator.default` rule across the island (1194-1196), then the input
    /// on a 34 px band of `background.secondary` (1196-1264) with corners
    /// rounded 4 (the ramp over 4 device rows; an estimate within a pixel),
    /// its chevron where the field's is (ink 779-788), the code 27.75 in (the
    /// mono cells from 807.5); under it 20 px rows in the UI font, the first
    /// 2 under the band (the result's baseline at 1298), the second ("3ms
    /// rerun", baseline 1339) cut to 18 so the block ends at 1344; "rerun"
    /// 9 from the island's right (ink to 1789) and 9 after the time (inks
    /// 1707 to 1727, less the bearings).
    pub const CONSOLE_BLOCK_RULE: f32 = 1.;
    pub const CONSOLE_BLOCK_INPUT: f32 = 34.;
    pub const CONSOLE_BLOCK_RADIUS: f32 = 4.;
    pub const CONSOLE_BLOCK_CODE_X: f32 = 27.75;
    pub const CONSOLE_BLOCK_RESULT_TOP: f32 = 2.;
    pub const CONSOLE_BLOCK_ROW: f32 = 20.;
    pub const CONSOLE_BLOCK_META: f32 = 18.;
    pub const CONSOLE_BLOCK_META_RIGHT: f32 = 9.;
    pub const CONSOLE_BLOCK_META_GAP: f32 = 9.;
    // M8: the floating debug panel and quick evaluate (`debug_panel.rs`,
    // `editor/debug.rs`). The panel is batch 13's (debug-fleet-stopped and
    // -floating-panel-hover, 2x shots): its box 1336-1784 x 154-210 px on
    // an editor island whose right edge is 1808 and whose text area starts
    // at 154 (the island's top 74 plus the 40 px tab bar), so 224 x 28.
    /// The panel's top edge on the editor area's top, its right edge 12 in
    /// from the island's (batch 13: 1784 against 1808 px).
    pub const DEBUG_PANEL_TOP: f32 = 0.;
    pub const DEBUG_PANEL_RIGHT: f32 = 12.;
    /// Padding inside the 1 px border (batch 13: the first hover box 4 in
    /// from the outer edge on every side).
    pub const DEBUG_PANEL_PAD: f32 = 3.;
    /// One button's hover box, square, and the gap between two (batch 13:
    /// a 40 x 40 px `ghostButton.off.background.hovered` box, the icons'
    /// centres 56 px apart).
    pub const DEBUG_PANEL_BUTTON: f32 = 20.;
    pub const DEBUG_PANEL_GAP: f32 = 8.;
    /// The panel's corners and the hover box's (batch 13: the border's
    /// curve spans 8 px, the hover box's 6).
    pub const DEBUG_PANEL_RADIUS: f32 = 4.;
    pub const DEBUG_PANEL_BUTTON_RADIUS: f32 = 3.;
    /// The status badge moves under the panel, this far below its bottom
    /// edge before the badge's own 6 (batch 13: the badge's box at 238 px,
    /// the panel's bottom at 210).
    pub const DEBUG_PANEL_STATUS_GAP: f32 = 8.;
    /// The attach dialog's group header ("LLDB"): smaller than the rows
    /// (batch 13, debug-fleet-attach: its caps 59 x 18 px against the rows'
    /// 13 px digits 21 px tall; Inter at 11.67 matches).
    pub const ATTACH_HEADER_FONT: f32 = 11.67;
    /// The attach dialog's rows 6 in from the frame's outer edges on both
    /// sides, inside its 1 px border (batch 13: the selected row 612-1948
    /// px in a 600-1960 frame).
    pub const ATTACH_ROWS_PAD_X: f32 = 5.;
    /// Quick evaluate: a row of the value tree, the indent per level and
    /// the rows shown before it scrolls (estimates: the Goto row less its
    /// pitch gap, the Files tree's indent).
    pub const QUICK_EVAL_ROW: f32 = 22.;
    pub const QUICK_EVAL_INDENT: f32 = 16.;
    pub const QUICK_EVAL_MAX_ROWS: f32 = 12.;
    pub const QUICK_EVAL_MIN_WIDTH: f32 = 240.;
    /// M9 (estimates, Fleet has no coverage): a coverage stripe in the
    /// gutter, from the island's left as the gutter's other parts are: 2
    /// device px at 150 % wide, ending 2 px before the text (`GUTTER_WIDTH`),
    /// right of the fold chevron's box (40 to 56).
    pub const COVERAGE_STRIPE_X: f32 = 57.33;
    pub const COVERAGE_STRIPE_WIDTH: f32 = 2.67;
}

macro_rules! scaled_metrics {
    ($($field:ident = $konst:ident),* $(,)?) => {
        /// [`metrics`] at the current zoom level, the one scale factor Fleet's
        /// `zoomLevel` applies to every panel. Kept as a global so a view can
        /// read it in `render`.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Metrics {
            pub zoom: f32,
            $(pub $field: f32,)*
        }

        impl Metrics {
            pub fn at(zoom: f32) -> Metrics {
                Metrics { zoom, $($field: metrics::$konst * zoom,)* }
            }
        }
    };
}

scaled_metrics!(
    toolbar_height = TOOLBAR_HEIGHT,
    toolbar_button = TOOLBAR_BUTTON,
    toolbar_gap = TOOLBAR_GAP,
    toolbar_groups_gap = TOOLBAR_GROUPS_GAP,
    toolbar_pad_x = TOOLBAR_PAD_X,
    toolbar_separator_margin = TOOLBAR_SEPARATOR_MARGIN,
    toolbar_separator_height = TOOLBAR_SEPARATOR_HEIGHT,
    logo_size = LOGO_SIZE,
    logo_inset_right = LOGO_INSET_RIGHT,
    icon_size = ICON_SIZE,
    md_padding_x = MD_PADDING_X,
    md_padding_y = MD_PADDING_Y,
    md_font_size = MD_FONT_SIZE,
    md_line_height = MD_LINE_HEIGHT,
    md_h1 = MD_H1,
    md_h2 = MD_H2,
    md_h3 = MD_H3,
    md_h4 = MD_H4,
    md_h5 = MD_H5,
    md_h6 = MD_H6,
    md_block_gap = MD_BLOCK_GAP,
    md_item_gap = MD_ITEM_GAP,
    md_list_indent = MD_LIST_INDENT,
    md_quote_bar = MD_QUOTE_BAR,
    md_quote_gap = MD_QUOTE_GAP,
    md_code_padding = MD_CODE_PADDING,
    md_code_radius = MD_CODE_RADIUS,
    md_cell_padding_x = MD_CELL_PADDING_X,
    md_cell_padding_y = MD_CELL_PADDING_Y,
    md_task_box = MD_TASK_BOX,
    md_split_line = MD_SPLIT_LINE,
    md_split_inset = MD_SPLIT_INSET,
    md_split_hit = MD_SPLIT_HIT,
    md_split_min = MD_SPLIT_MIN,
    md_layout_button = MD_LAYOUT_BUTTON,
    md_layout_cell = MD_LAYOUT_CELL,
    md_layout_pad = MD_LAYOUT_PAD,
    md_layout_right = MD_LAYOUT_RIGHT,
    md_layout_top = MD_LAYOUT_TOP,
    md_layout_radius = MD_LAYOUT_RADIUS,
    caption_button_width = CAPTION_BUTTON_WIDTH,
    caption_glyph = CAPTION_GLYPH,
    title_name_max_width = TITLE_NAME_MAX_WIDTH,
    title_branch_gap = TITLE_BRANCH_GAP,
    title_branch_icon_gap = TITLE_BRANCH_ICON_GAP,
    workspace_name_pad = WORKSPACE_NAME_PAD,
    island_margin = ISLAND_MARGIN,
    resize_line = RESIZE_LINE,
    junction_reach = JUNCTION_REACH,
    island_margin_right = ISLAND_MARGIN_RIGHT,
    panel_edge_grip = PANEL_EDGE_GRIP,
    island_radius = ISLAND_RADIUS,
    left_panel_width = LEFT_PANEL_WIDTH,
    right_panel_width = RIGHT_PANEL_WIDTH,
    bottom_panel_height = BOTTOM_PANEL_HEIGHT,
    panel_min_width = PANEL_MIN_WIDTH,
    panel_min_height = PANEL_MIN_HEIGHT,
    editor_min_width = EDITOR_MIN_WIDTH,
    editor_min_height = EDITOR_MIN_HEIGHT,
    panel_collapse_size = PANEL_COLLAPSE_SIZE,
    panel_tab_height = PANEL_TAB_HEIGHT,
    panel_tab_radius = PANEL_TAB_RADIUS,
    panel_tab_pad_x = PANEL_TAB_PAD_X,
    panel_tab_margin_right = PANEL_TAB_MARGIN_RIGHT,
    panel_tab_min_width = PANEL_TAB_MIN_WIDTH,
    panel_tab_gap = PANEL_TAB_GAP,
    panel_tab_plus_gap = PANEL_TAB_PLUS_GAP,
    panel_tab_plus_right = PANEL_TAB_PLUS_RIGHT,
    panel_tab_fade = PANEL_TAB_FADE,
    panel_tab_bar = PANEL_TAB_BAR,
    panel_tab_bar_inset = PANEL_TAB_BAR_INSET,
    panel_header_pad_top = PANEL_HEADER_PAD_TOP,
    panel_header_pad_bottom = PANEL_HEADER_PAD_BOTTOM,
    panel_pad_x = PANEL_PAD_X,
    terminal_pad_x = TERMINAL_PAD_X,
    terminal_pad_top = TERMINAL_PAD_TOP,
    terminal_pad_bottom = TERMINAL_PAD_BOTTOM,
    terminal_wheel_line_px = TERMINAL_WHEEL_LINE_PX,
    scroll_to_bottom_size = SCROLL_TO_BOTTOM_SIZE,
    scroll_to_bottom_margin = SCROLL_TO_BOTTOM_MARGIN,
    panel_tab_icon_pad = PANEL_TAB_ICON_PAD,
    panel_tab_icon_gap = PANEL_TAB_ICON_GAP,
    panel_tab_close_margin = PANEL_TAB_CLOSE_MARGIN,
    empty_panel_icon = EMPTY_PANEL_ICON,
    empty_panel_gap_icon = EMPTY_PANEL_GAP_ICON,
    empty_panel_title_size = EMPTY_PANEL_TITLE_SIZE,
    empty_panel_title_line = EMPTY_PANEL_TITLE_LINE,
    empty_panel_gap_title = EMPTY_PANEL_GAP_TITLE,
    empty_panel_text_line = EMPTY_PANEL_TEXT_LINE,
    empty_panel_gap_text = EMPTY_PANEL_GAP_TEXT,
    empty_tool_width = EMPTY_TOOL_WIDTH,
    empty_tool_title_size = EMPTY_TOOL_TITLE_SIZE,
    empty_tool_gap_title = EMPTY_TOOL_GAP_TITLE,
    empty_tool_gap_text = EMPTY_TOOL_GAP_TEXT,
    empty_tool_drop = EMPTY_TOOL_DROP,
    button_height = BUTTON_HEIGHT,
    button_pad_x = BUTTON_PAD_X,
    button_icon_gap = BUTTON_ICON_GAP,
    button_chevron_box = BUTTON_CHEVRON_BOX,
    button_radius = BUTTON_RADIUS,
    focus_outline = FOCUS_OUTLINE,
    tree_row_height = TREE_ROW_HEIGHT,
    tree_row_inset = TREE_ROW_INSET,
    tree_row_radius = TREE_ROW_RADIUS,
    tree_root_pad_left = TREE_ROOT_PAD_LEFT,
    tree_pad_left = TREE_PAD_LEFT,
    tree_indent = TREE_INDENT,
    tree_icon_gap = TREE_ICON_GAP,
    symbols_tree_indent = SYMBOLS_TREE_INDENT,
    symbols_tree_indent_deeper = SYMBOLS_TREE_INDENT_DEEPER,
    symbol_badge_glyph = SYMBOL_BADGE_GLYPH,
    symbol_badge_disc = SYMBOL_BADGE_DISC,
    symbol_badge_square = SYMBOL_BADGE_SQUARE,
    symbol_badge_square_radius = SYMBOL_BADGE_SQUARE_RADIUS,
    symbol_badge_letter = SYMBOL_BADGE_LETTER,
    editor_tab_bar_height = EDITOR_TAB_BAR_HEIGHT,
    editor_tab_height = EDITOR_TAB_HEIGHT,
    editor_tab_radius = EDITOR_TAB_RADIUS,
    editor_tab_border = EDITOR_TAB_BORDER,
    editor_tab_pad_left = EDITOR_TAB_PAD_LEFT,
    editor_tab_pad_right = EDITOR_TAB_PAD_RIGHT,
    editor_tab_gap = EDITOR_TAB_GAP,
    editor_tab_icon_gap = EDITOR_TAB_ICON_GAP,
    editor_tab_close_gap = EDITOR_TAB_CLOSE_GAP,
    editor_tab_dot = EDITOR_TAB_DOT,
    editor_tab_dot_box = EDITOR_TAB_DOT_BOX,
    dirty_dot = DIRTY_DOT,
    editor_tab_scroll_box = EDITOR_TAB_SCROLL_BOX,
    editor_tab_drag_ring = EDITOR_TAB_DRAG_RING,
    drag_threshold = DRAG_THRESHOLD,
    ghost_row_slack = GHOST_ROW_SLACK,
    ghost_frost_sigma = GHOST_FROST_SIGMA,
    ghost_frost_inset = GHOST_FROST_INSET,
    drop_frame = DROP_FRAME,
    drop_frame_gap = DROP_FRAME_GAP,
    panel_half_min = PANEL_HALF_MIN,
    split_min = SPLIT_MIN,
    gutter_number_right = GUTTER_NUMBER_RIGHT,
    gutter_width = GUTTER_WIDTH,
    gutter_number_left = GUTTER_NUMBER_LEFT,
    editor_font_size = EDITOR_FONT_SIZE,
    editor_line_height = EDITOR_LINE_HEIGHT,
    caret_width = CARET_WIDTH,
    selection_radius = SELECTION_RADIUS,
    selection_empty_line_width = SELECTION_EMPTY_LINE_WIDTH,
    occurrence_inset = OCCURRENCE_INSET,
    occurrence_radius = OCCURRENCE_RADIUS,
    scrollbar_mark_width = SCROLLBAR_MARK_WIDTH,
    scrollbar_mark_height = SCROLLBAR_MARK_HEIGHT,
    fold_chevron_x = FOLD_CHEVRON_X,
    breakpoint_hint_x = BREAKPOINT_HINT_X,
    breakpoint_hint_size = BREAKPOINT_HINT_SIZE,
    current_line_left = CURRENT_LINE_LEFT,
    current_line_radius = CURRENT_LINE_RADIUS,
    line_status_x = LINE_STATUS_X,
    line_status_width = LINE_STATUS_WIDTH,
    line_status_hover_width = LINE_STATUS_HOVER_WIDTH,
    line_status_active_width = LINE_STATUS_ACTIVE_WIDTH,
    line_status_hit = LINE_STATUS_HIT,
    line_status_popup_above = LINE_STATUS_POPUP_ABOVE,
    line_status_popup_left = LINE_STATUS_POPUP_LEFT,
    line_status_popup_width = LINE_STATUS_POPUP_WIDTH,
    line_status_popup_height = LINE_STATUS_POPUP_HEIGHT,
    tooltip_shortcut_gap = TOOLTIP_SHORTCUT_GAP,
    run_icon_x = RUN_ICON_X,
    coverage_stripe_x = COVERAGE_STRIPE_X,
    coverage_stripe_width = COVERAGE_STRIPE_WIDTH,
    run_icon_menu_dx = RUN_ICON_MENU_DX,
    run_icon_menu_dy = RUN_ICON_MENU_DY,
    file_status_size = FILE_STATUS_SIZE,
    file_status_right = FILE_STATUS_RIGHT,
    file_status_margin = FILE_STATUS_MARGIN,
    file_status_radius = FILE_STATUS_RADIUS,
    file_status_tag_pad_x = FILE_STATUS_TAG_PAD_X,
    problems_header_gap = PROBLEMS_HEADER_GAP,
    problems_button_gap = PROBLEMS_BUTTON_GAP,
    problems_card_width = PROBLEMS_CARD_WIDTH,
    problems_card_right = PROBLEMS_CARD_RIGHT,
    problems_card_gap = PROBLEMS_CARD_GAP,
    problems_card_pad = PROBLEMS_CARD_PAD,
    problems_row_height = PROBLEMS_ROW_HEIGHT,
    problems_row_pad_left = PROBLEMS_ROW_PAD_LEFT,
    problems_row_text_x = PROBLEMS_ROW_TEXT_X,
    problems_row_pad_right = PROBLEMS_ROW_PAD_RIGHT,
    problems_expanded_height = PROBLEMS_EXPANDED_HEIGHT,
    problems_expanded_border = PROBLEMS_EXPANDED_BORDER,
    problems_hint_font = PROBLEMS_HINT_FONT,
    problems_hint_right = PROBLEMS_HINT_RIGHT,
    problems_hint_top = PROBLEMS_HINT_TOP,
    problems_hint_gap = PROBLEMS_HINT_GAP,
    problems_hint_chord_gap = PROBLEMS_HINT_CHORD_GAP,
    problem_hover_pad_x = PROBLEM_HOVER_PAD_X,
    problems_tag_gap = PROBLEMS_TAG_GAP,
    problems_row_line_gap = PROBLEMS_ROW_LINE_GAP,
    problem_hover_pad_y = PROBLEM_HOVER_PAD_Y,
    problem_hover_line = PROBLEM_HOVER_LINE,
    problem_hover_text_gap = PROBLEM_HOVER_TEXT_GAP,
    problem_hover_min_width = PROBLEM_HOVER_MIN_WIDTH,
    problem_hover_chord_gap = PROBLEM_HOVER_CHORD_GAP,
    problem_hover_link_gap = PROBLEM_HOVER_LINK_GAP,
    problem_hover_rule_pad = PROBLEM_HOVER_RULE_PAD,
    problems_expanded_overhang = PROBLEMS_EXPANDED_OVERHANG,
    problems_expanded_pad_top = PROBLEMS_EXPANDED_PAD_TOP,
    problems_expanded_line = PROBLEMS_EXPANDED_LINE,
    problems_expanded_button_gap = PROBLEMS_EXPANDED_BUTTON_GAP,
    problems_expanded_pad_bottom = PROBLEMS_EXPANDED_PAD_BOTTOM,
    problems_expanded_line_right = PROBLEMS_EXPANDED_LINE_RIGHT,
    split_button_height = SPLIT_BUTTON_HEIGHT,
    split_button_pad_x = SPLIT_BUTTON_PAD_X,
    split_button_chevron_width = SPLIT_BUTTON_CHEVRON_WIDTH,
    split_button_separator_inset = SPLIT_BUTTON_SEPARATOR_INSET,
    quick_fix_header_height = QUICK_FIX_HEADER_HEIGHT,
    quick_fix_header_pad_left = QUICK_FIX_HEADER_PAD_LEFT,
    quick_fix_header_pad_right = QUICK_FIX_HEADER_PAD_RIGHT,
    quick_fix_list_pad_x = QUICK_FIX_LIST_PAD_X,
    quick_fix_list_pad_y = QUICK_FIX_LIST_PAD_Y,
    quick_fix_row = QUICK_FIX_ROW,
    quick_fix_row_inset = QUICK_FIX_ROW_INSET,
    quick_fix_row_pad_x = QUICK_FIX_ROW_PAD_X,
    quick_fix_footer_height = QUICK_FIX_FOOTER_HEIGHT,
    quick_fix_footer_pad_x = QUICK_FIX_FOOTER_PAD_X,
    quick_fix_preview_gap = QUICK_FIX_PREVIEW_GAP,
    quick_fix_preview_pad_y = QUICK_FIX_PREVIEW_PAD_Y,
    quick_fix_preview_pad_x = QUICK_FIX_PREVIEW_PAD_X,
    quick_fix_preview_number_gap = QUICK_FIX_PREVIEW_NUMBER_GAP,
    completion_width = COMPLETION_WIDTH,
    completion_row = COMPLETION_ROW,
    completion_max_rows = COMPLETION_MAX_ROWS,
    completion_pad = COMPLETION_PAD,
    completion_icon_x = COMPLETION_ICON_X,
    completion_icon = COMPLETION_ICON,
    completion_label_x = COMPLETION_LABEL_X,
    completion_detail_gap = COMPLETION_DETAIL_GAP,
    completion_pad_right = COMPLETION_PAD_RIGHT,
    completion_gap_y = COMPLETION_GAP_Y,
    completion_docs_width = COMPLETION_DOCS_WIDTH,
    completion_docs_gap = COMPLETION_DOCS_GAP,
    smart_popup_pad_x = SMART_POPUP_PAD_X,
    smart_popup_pad_y = SMART_POPUP_PAD_Y,
    smart_popup_line = SMART_POPUP_LINE,
    smart_popup_max_width = SMART_POPUP_MAX_WIDTH,
    smart_popup_max_height = SMART_POPUP_MAX_HEIGHT,
    smart_mode_ring = SMART_MODE_RING,
    smart_mode_radius = SMART_MODE_RADIUS,
    signature_header = SIGNATURE_HEADER,
    signature_row = SIGNATURE_ROW,
    smart_card_pad_x = SMART_CARD_PAD_X,
    smart_card_pad_top = SMART_CARD_PAD_TOP,
    smart_card_button_gap = SMART_CARD_BUTTON_GAP,
    smart_card_pad_bottom = SMART_CARD_PAD_BOTTOM,
    problem_underline = PROBLEM_UNDERLINE,
    problem_underline_bottom = PROBLEM_UNDERLINE_BOTTOM,
    typo_underline = TYPO_UNDERLINE,
    typo_underline_bottom = TYPO_UNDERLINE_BOTTOM,
    run_popup_title_height = RUN_POPUP_TITLE_HEIGHT,
    run_popup_title_lift = RUN_POPUP_TITLE_LIFT,
    run_popup_header_gap = RUN_POPUP_HEADER_GAP,
    run_popup_rows_pad_right = RUN_POPUP_ROWS_PAD_RIGHT,
    run_popup_separator_above = RUN_POPUP_SEPARATOR_ABOVE,
    run_popup_separator_below = RUN_POPUP_SEPARATOR_BELOW,
    run_popup_edit_above = RUN_POPUP_EDIT_ABOVE,
    run_popup_bottom_pad = RUN_POPUP_BOTTOM_PAD,
    run_popup_button_width = RUN_POPUP_BUTTON_WIDTH,
    run_popup_button_height = RUN_POPUP_BUTTON_HEIGHT,
    run_popup_more_width = RUN_POPUP_MORE_WIDTH,
    run_popup_more_right = RUN_POPUP_MORE_RIGHT,
    run_popup_button_gap = RUN_POPUP_BUTTON_GAP,
    run_popup_button_pad_x = RUN_POPUP_BUTTON_PAD_X,
    run_popup_button_chord_gap = RUN_POPUP_BUTTON_CHORD_GAP,
    run_popup_buttons_gap = RUN_POPUP_BUTTONS_GAP,
    run_tool_pad_x = RUN_TOOL_PAD_X,
    run_tool_command_top = RUN_TOOL_COMMAND_TOP,
    run_tool_output_gap = RUN_TOOL_OUTPUT_GAP,
    run_tool_button = RUN_TOOL_BUTTON,
    run_tool_button_top = RUN_TOOL_BUTTON_TOP,
    run_tool_button_right = RUN_TOOL_BUTTON_RIGHT,
    run_tool_block_gap = RUN_TOOL_BLOCK_GAP,
    run_tool_step_gap = RUN_TOOL_STEP_GAP,
    run_tab_badge = RUN_TAB_BADGE,
    run_tab_running_dot = RUN_TAB_RUNNING_DOT,
    branch_menu_gap = BRANCH_MENU_GAP,
    branch_menu_offset_x = BRANCH_MENU_OFFSET_X,
    git_field_top = GIT_FIELD_TOP,
    git_lower_x = GIT_LOWER_X,
    git_field_height = GIT_FIELD_HEIGHT,
    git_button_gap = GIT_BUTTON_GAP,
    git_header_gap = GIT_HEADER_GAP,
    git_header_height = GIT_HEADER_HEIGHT,
    git_header_pad_x = GIT_HEADER_PAD_X,
    git_count_gap = GIT_COUNT_GAP,
    git_rows_gap = GIT_ROWS_GAP,
    git_row = GIT_ROW,
    git_glyph_x = GIT_GLYPH_X,
    git_icon_x = GIT_ICON_X,
    git_name_x = GIT_NAME_X,
    git_old_name_gap = GIT_OLD_NAME_GAP,
    git_checkbox = GIT_CHECKBOX,
    git_checkbox_right = GIT_CHECKBOX_RIGHT,
    git_split_gap = GIT_SPLIT_GAP,
    git_unsynced_top = GIT_UNSYNCED_TOP,
    git_push_gap = GIT_PUSH_GAP,
    git_push_height = GIT_PUSH_HEIGHT,
    git_chip_gap = GIT_CHIP_GAP,
    git_chip_x = GIT_CHIP_X,
    git_chip_height = GIT_CHIP_HEIGHT,
    git_chip_pad_x = GIT_CHIP_PAD_X,
    git_commits_gap = GIT_COMMITS_GAP,
    git_commit_row = GIT_COMMIT_ROW,
    git_commit_line = GIT_COMMIT_LINE,
    git_commit_dot = GIT_COMMIT_DOT,
    git_commit_dot_x = GIT_COMMIT_DOT_X,
    git_commit_text_x = GIT_COMMIT_TEXT_X,
    history_filter_gap = HISTORY_FILTER_GAP,
    history_chip_gap = HISTORY_CHIP_GAP,
    history_chip_x = HISTORY_CHIP_X,
    history_chip_height = HISTORY_CHIP_HEIGHT,
    history_chip_pad_left = HISTORY_CHIP_PAD_LEFT,
    history_chip_pad_right = HISTORY_CHIP_PAD_RIGHT,
    history_chip_icon_gap = HISTORY_CHIP_ICON_GAP,
    history_chip_radius = HISTORY_CHIP_RADIUS,
    history_scope_max_width = HISTORY_SCOPE_MAX_WIDTH,
    history_rows_gap = HISTORY_ROWS_GAP,
    blame_text_x = BLAME_TEXT_X,
    blame_author_gap = BLAME_AUTHOR_GAP,
    blame_text_end = BLAME_TEXT_END,
    blame_bar_x = BLAME_BAR_X,
    blame_bar_width = BLAME_BAR_WIDTH,
    blame_wash_gap = BLAME_WASH_GAP,
    filter_menu_width = FILTER_MENU_WIDTH,
    filter_menu_top_gap = FILTER_MENU_TOP_GAP,
    filter_menu_pad = FILTER_MENU_PAD,
    filter_menu_field_height = FILTER_MENU_FIELD_HEIGHT,
    filter_menu_field_pad_x = FILTER_MENU_FIELD_PAD_X,
    filter_menu_field_gap = FILTER_MENU_FIELD_GAP,
    filter_menu_row_height = FILTER_MENU_ROW_HEIGHT,
    filter_menu_bottom_pad = FILTER_MENU_BOTTOM_PAD,
    filter_menu_section_bottom_pad = FILTER_MENU_SECTION_BOTTOM_PAD,
    filter_menu_section_height = FILTER_MENU_SECTION_HEIGHT,
    filter_menu_section_font = FILTER_MENU_SECTION_FONT,
    filter_menu_section_rule_gap = FILTER_MENU_SECTION_RULE_GAP,
    filter_menu_section_indent = FILTER_MENU_SECTION_INDENT,
    diff_header_top = DIFF_HEADER_TOP,
    diff_header_height = DIFF_HEADER_HEIGHT,
    diff_header_check_x = DIFF_HEADER_CHECK_X,
    diff_card_inset = DIFF_CARD_INSET,
    diff_card_header = DIFF_CARD_HEADER,
    diff_card_check_x = DIFF_CARD_CHECK_X,
    diff_card_icon_x = DIFF_CARD_ICON_X,
    diff_card_name_x = DIFF_CARD_NAME_X,
    diff_revert_width = DIFF_REVERT_WIDTH,
    diff_pencil_gap = DIFF_PENCIL_GAP,
    diff_strip = DIFF_STRIP,
    diff_row = DIFF_ROW,
    diff_old_text_x = DIFF_OLD_TEXT_X,
    diff_old_number_right = DIFF_OLD_NUMBER_RIGHT,
    diff_separator = DIFF_SEPARATOR,
    diff_new_number_right = DIFF_NEW_NUMBER_RIGHT,
    diff_new_text_x = DIFF_NEW_TEXT_X,
    diff_number_width = DIFF_NUMBER_WIDTH,
    diff_checkbox = DIFF_CHECKBOX,
    diff_collapsed_row = DIFF_COLLAPSED_ROW,
    diff_collapsed_check_x = DIFF_COLLAPSED_CHECK_X,
    diff_collapsed_icon_x = DIFF_COLLAPSED_ICON_X,
    diff_card_gap = DIFF_CARD_GAP,
    diff_card_radius = DIFF_CARD_RADIUS,
    git_tree_indent = GIT_TREE_INDENT,
    git_folder_chevron_shift = GIT_FOLDER_CHEVRON_SHIFT,
    git_folder_name_gap = GIT_FOLDER_NAME_GAP,
    git_sync_row = GIT_SYNC_ROW,
    git_sync_gap = GIT_SYNC_GAP,
    git_sync_button_width = GIT_SYNC_BUTTON_WIDTH,
    git_sync_right = GIT_SYNC_RIGHT,
    git_sync_chip_x = GIT_SYNC_CHIP_X,
    git_sync_dot_x = GIT_SYNC_DOT_X,
    git_sync_text_x = GIT_SYNC_TEXT_X,
    diff_wash_inset = DIFF_WASH_INSET,
    diff_wash_edge = DIFF_WASH_EDGE,
    diff_wash_radius = DIFF_WASH_RADIUS,
    diff_word_radius = DIFF_WORD_RADIUS,
    diff_revert_arrow_width = DIFF_REVERT_ARROW_WIDTH,
    diff_revert_arrow_height = DIFF_REVERT_ARROW_HEIGHT,
    merge_pane_header = MERGE_PANE_HEADER,
    merge_button = MERGE_BUTTON,
    merge_button_inset = MERGE_BUTTON_INSET,
    merge_chevron_gap = MERGE_CHEVRON_GAP,
    merge_wash_inset = MERGE_WASH_INSET,
    merge_wash_radius = MERGE_WASH_RADIUS,
    merge_text_x = MERGE_TEXT_X,
    merge_left_number_right = MERGE_LEFT_NUMBER_RIGHT,
    merge_arrow_center = MERGE_ARROW_CENTER,
    merge_arrow_width = MERGE_ARROW_WIDTH,
    merge_arrow_height = MERGE_ARROW_HEIGHT,
    merge_bar = MERGE_BAR,
    merge_resolved_line = MERGE_RESOLVED_LINE,
    merge_mark_width = MERGE_MARK_WIDTH,
    marker_chip_gap = MARKER_CHIP_GAP,
    marker_chip_spacing = MARKER_CHIP_SPACING,
    marker_chip_pad = MARKER_CHIP_PAD,
    marker_chip_inset = MARKER_CHIP_INSET,
    marker_chip_font = MARKER_CHIP_FONT,
    marker_chip_radius = MARKER_CHIP_RADIUS,
    tree_badge_box = TREE_BADGE_BOX,
    tree_badge_dot = TREE_BADGE_DOT,
    tree_badge_font = TREE_BADGE_FONT,
    tree_badge_plus_font = TREE_BADGE_PLUS_FONT,
    sticky_shadow = STICKY_SHADOW,
    jump_to_body_height = JUMP_TO_BODY_HEIGHT,
    jump_to_body_lift = JUMP_TO_BODY_LIFT,
    jump_to_disc = JUMP_TO_DISC,
    jump_to_disc_gap = JUMP_TO_DISC_GAP,
    code_vision_height = CODE_VISION_HEIGHT,
    code_vision_font = CODE_VISION_FONT,
    code_vision_baseline = CODE_VISION_BASELINE,
    code_vision_gap = CODE_VISION_GAP,
    code_vision_separator_top = CODE_VISION_SEPARATOR_TOP,
    code_vision_separator_height = CODE_VISION_SEPARATOR_HEIGHT,
    inlay_hint_gap_before = INLAY_HINT_GAP_BEFORE,
    inlay_hint_gap_after = INLAY_HINT_GAP_AFTER,
    inlay_hint_gap_parameter = INLAY_HINT_GAP_PARAMETER,
    whitespace_dot = WHITESPACE_DOT,
    folded_mark_cells = FOLDED_MARK_CELLS,
    folded_mark_radius = FOLDED_MARK_RADIUS,
    usages_gap_top = USAGES_GAP_TOP,
    usages_gap_bottom = USAGES_GAP_BOTTOM,
    usages_height = USAGES_HEIGHT,
    usages_radius = USAGES_RADIUS,
    usages_header_y = USAGES_HEADER_Y,
    usages_pad_x = USAGES_PAD_X,
    usages_rows_top = USAGES_ROWS_TOP,
    usages_row_height = USAGES_ROW_HEIGHT,
    usages_row_pitch = USAGES_ROW_PITCH,
    usages_row_inset_left = USAGES_ROW_INSET_LEFT,
    usages_row_inset_right = USAGES_ROW_INSET_RIGHT,
    usages_item_indent = USAGES_ITEM_INDENT,
    usages_preview_top = USAGES_PREVIEW_TOP,
    usages_preview_right = USAGES_PREVIEW_RIGHT,
    usages_preview_bottom = USAGES_PREVIEW_BOTTOM,
    usages_footer_height = USAGES_FOOTER_HEIGHT,
    usages_close_size = USAGES_CLOSE_SIZE,
    usages_close_right = USAGES_CLOSE_RIGHT,
    usages_close_top = USAGES_CLOSE_TOP,
    find_bar_width = FIND_BAR_WIDTH,
    find_bar_height = FIND_BAR_HEIGHT,
    find_bar_push = FIND_BAR_PUSH,
    banner_top = BANNER_TOP,
    banner_height = BANNER_HEIGHT,
    banner_pad_left = BANNER_PAD_LEFT,
    banner_pad_right = BANNER_PAD_RIGHT,
    banner_gap = BANNER_GAP,
    banner_button_gap = BANNER_BUTTON_GAP,
    banner_button_height = BANNER_BUTTON_HEIGHT,
    banner_button_pad_x = BANNER_BUTTON_PAD_X,
    read_only_hint_height = READ_ONLY_HINT_HEIGHT,
    read_only_hint_pad_left = READ_ONLY_HINT_PAD_LEFT,
    read_only_hint_gap = READ_ONLY_HINT_GAP,
    read_only_hint_pad_right = READ_ONLY_HINT_PAD_RIGHT,
    read_only_hint_radius = READ_ONLY_HINT_RADIUS,
    big_file_icon = BIG_FILE_ICON,
    big_file_icon_gap = BIG_FILE_ICON_GAP,
    big_file_line = BIG_FILE_LINE,
    big_file_links_gap = BIG_FILE_LINKS_GAP,
    big_file_link_pad_x = BIG_FILE_LINK_PAD_X,
    find_bar_right = FIND_BAR_RIGHT,
    find_bar_detached_width = FIND_BAR_DETACHED_WIDTH,
    find_bar_detached_right = FIND_BAR_DETACHED_RIGHT,
    find_bar_top = FIND_BAR_TOP,
    find_bar_row_gap = FIND_BAR_ROW_GAP,
    find_bar_pad_left = FIND_BAR_PAD_LEFT,
    find_bar_pad_right = FIND_BAR_PAD_RIGHT,
    find_bar_close_gap = FIND_BAR_CLOSE_GAP,
    find_bar_separator_gap_left = FIND_BAR_SEPARATOR_GAP_LEFT,
    find_bar_separator_gap_right = FIND_BAR_SEPARATOR_GAP_RIGHT,
    find_bar_toggle = FIND_BAR_TOGGLE,
    find_bar_toggle_gap = FIND_BAR_TOGGLE_GAP,
    find_bar_arrow_gap = FIND_BAR_ARROW_GAP,
    find_bar_counter_gap = FIND_BAR_COUNTER_GAP,
    find_bar_chevron_gap = FIND_BAR_CHEVRON_GAP,
    find_bar_replace_button_pad_x = FIND_BAR_REPLACE_BUTTON_PAD_X,
    find_bar_focus_ring = FIND_BAR_FOCUS_RING,
    find_bar_cover_top = FIND_BAR_COVER_TOP,
    find_bar_cover_left = FIND_BAR_COVER_LEFT,
    find_bar_cover_bottom = FIND_BAR_COVER_BOTTOM,
    input_radius = INPUT_RADIUS,
    input_focus_border = INPUT_FOCUS_BORDER,
    find_bar_separator_height = FIND_BAR_SEPARATOR_HEIGHT,
    text_button_pad_x = TEXT_BUTTON_PAD_X,
    wrap_indent = WRAP_INDENT,
    wrap_reserve = WRAP_RESERVE,
    centered_columns = CENTERED_COLUMNS,
    scrollbar_thumb = SCROLLBAR_THUMB,
    scrollbar_thumb_min = SCROLLBAR_THUMB_MIN,
    scrollbar_thumb_hovered = SCROLLBAR_THUMB_HOVERED,
    scrollbar_hit = SCROLLBAR_HIT,
    scrollbar_track_end = SCROLLBAR_TRACK_END,
    popup_scrollbar_thumb = POPUP_SCROLLBAR_THUMB,
    ui_font_size = UI_FONT_SIZE,
    tile_width = TILE_WIDTH,
    tile_height = TILE_HEIGHT,
    tile_gap = TILE_GAP,
    tile_radius = TILE_RADIUS,
    tile_pad = TILE_PAD,
    tile_line = TILE_LINE,
    tile_line_gap = TILE_LINE_GAP,
    tiles_width = TILES_WIDTH,
    empty_pane_top = EMPTY_PANE_TOP,
    empty_pane_side = EMPTY_PANE_SIDE,
    empty_pane_title_size = EMPTY_PANE_TITLE_SIZE,
    empty_pane_title_gap = EMPTY_PANE_TITLE_GAP,
    empty_pane_hint_gap = EMPTY_PANE_HINT_GAP,
    recent_header_gap = RECENT_HEADER_GAP,
    recent_header_inset = RECENT_HEADER_INSET,
    recent_list_gap = RECENT_LIST_GAP,
    recent_row_height = RECENT_ROW_HEIGHT,
    recent_row_gap = RECENT_ROW_GAP,
    recent_row_pad = RECENT_ROW_PAD,
    start_list_width = START_LIST_WIDTH,
    start_column_gap = START_COLUMN_GAP,
    start_row = START_ROW,
    start_list_icon_inset = START_LIST_ICON_INSET,
    start_list_label_inset = START_LIST_LABEL_INSET,
    start_title_size = START_TITLE_SIZE,
    start_section_gap = START_SECTION_GAP,
    start_tile_gap = START_TILE_GAP,
    start_ws_row = START_WS_ROW,
    start_ws_pad_x = START_WS_PAD_X,
    start_ws_pad_top = START_WS_PAD_TOP,
    start_ws_line = START_WS_LINE,
    start_ws_row_gap = START_WS_ROW_GAP,
    start_more = START_MORE,
    start_more_right = START_MORE_RIGHT,
    start_more_top = START_MORE_TOP,
    start_top = START_TOP,
    start_version_inset = START_VERSION_INSET,
    start_version_bottom = START_VERSION_BOTTOM,
    status_bar_height = STATUS_BAR_HEIGHT,
    status_pad_x = STATUS_PAD_X,
    status_pad_right = STATUS_PAD_RIGHT,
    status_gap = STATUS_GAP,
    vim_pill_width = VIM_PILL_WIDTH,
    vim_pill_height = VIM_PILL_HEIGHT,
    vim_pill_radius = VIM_PILL_RADIUS,
    vim_pill_font = VIM_PILL_FONT,
    vim_pill_gap = VIM_PILL_GAP,
    vim_tag_width = VIM_TAG_WIDTH,
    vim_tag_gap = VIM_TAG_GAP,
    vim_tag_icon = VIM_TAG_ICON,
    vim_tag_pad = VIM_TAG_PAD,
    vim_command_line_x = VIM_COMMAND_LINE_X,
    popup_radius = POPUP_RADIUS,
    popup_pad = POPUP_PAD,
    popup_field_height = POPUP_FIELD_HEIGHT,
    popup_row_height = POPUP_ROW_HEIGHT,
    popup_row_pad_x = POPUP_ROW_PAD_X,
    popup_row_icon_gap = POPUP_ROW_ICON_GAP,
    popup_row_radius = POPUP_ROW_RADIUS,
    popup_width = POPUP_WIDTH,
    popup_max_height = POPUP_MAX_HEIGHT,
    popup_offset_y = POPUP_OFFSET_Y,
    popup_offset_x = POPUP_OFFSET_X,
    popup_shadow_blur = POPUP_SHADOW_BLUR,
    popup_shadow_offset_y = POPUP_SHADOW_OFFSET_Y,
    tooltip_pad_x = TOOLTIP_PAD_X,
    tooltip_line_max_width = TOOLTIP_LINE_MAX_WIDTH,
    tooltip_pad_y = TOOLTIP_PAD_Y,
    tooltip_offset_y = TOOLTIP_OFFSET_Y,
    tooltip_line = TOOLTIP_LINE,
    tooltip_radius = TOOLTIP_RADIUS,
    tooltip_max_width = TOOLTIP_MAX_WIDTH,
    goto_top = GOTO_TOP,
    goto_max_height = GOTO_MAX_HEIGHT,
    goto_width = GOTO_WIDTH,
    goto_field_height = GOTO_FIELD_HEIGHT,
    goto_row_height = GOTO_ROW_HEIGHT,
    goto_tab_height = GOTO_TAB_HEIGHT,
    goto_tab_pad_x = GOTO_TAB_PAD_X,
    goto_tab_gap = GOTO_TAB_GAP,
    goto_pad = GOTO_PAD,
    goto_tab_top = GOTO_TAB_TOP,
    goto_tab_field_gap = GOTO_TAB_FIELD_GAP,
    goto_chip_height = GOTO_CHIP_HEIGHT,
    goto_chip_gap = GOTO_CHIP_GAP,
    goto_chip_top_gap = GOTO_CHIP_TOP_GAP,
    goto_block_gap = GOTO_BLOCK_GAP,
    goto_list_field_gap = GOTO_LIST_FIELD_GAP,
    goto_header_height = GOTO_HEADER_HEIGHT,
    goto_row_pitch = GOTO_ROW_PITCH,
    switcher_min_width = SWITCHER_MIN_WIDTH,
    switcher_margin = SWITCHER_MARGIN,
    switcher_close_gap = SWITCHER_CLOSE_GAP,
    switcher_title_pad_x = SWITCHER_TITLE_PAD_X,
    switcher_header_height = SWITCHER_HEADER_HEIGHT,
    switcher_list_top = SWITCHER_LIST_TOP,
    switcher_list_pad_x = SWITCHER_LIST_PAD_X,
    switcher_row_highlight = SWITCHER_ROW_HIGHLIGHT,
    switcher_bottom_pad = SWITCHER_BOTTOM_PAD,
    goto_code_row_pitch = GOTO_CODE_ROW_PITCH,
    goto_preview_bottom_pad = GOTO_PREVIEW_BOTTOM_PAD,
    goto_bottom_pad = GOTO_BOTTOM_PAD,
    goto_icon_button = GOTO_ICON_BUTTON,
    goto_separator_above = GOTO_SEPARATOR_ABOVE,
    goto_separator_below = GOTO_SEPARATOR_BELOW,
    search_mask_width = SEARCH_MASK_WIDTH,
    search_count_row = SEARCH_COUNT_ROW,
    search_idle_bottom_pad = SEARCH_IDLE_BOTTOM_PAD,
    search_nothing_height = SEARCH_NOTHING_HEIGHT,
    search_nothing_line = SEARCH_NOTHING_LINE,
    search_nothing_drop = SEARCH_NOTHING_DROP,
    goto_buttons_pad = GOTO_BUTTONS_PAD,
    goto_button_gap = GOTO_BUTTON_GAP,
    goto_preview_radius = GOTO_PREVIEW_RADIUS,
    goto_preview_footer = GOTO_PREVIEW_FOOTER,
    goto_tree_indent = GOTO_TREE_INDENT,
    shortcut_height = SHORTCUT_HEIGHT,
    shortcut_pad_x = SHORTCUT_PAD_X,
    shortcut_radius = SHORTCUT_RADIUS,
    menu_row_height = MENU_ROW_HEIGHT,
    menu_row_pad_x = MENU_ROW_PAD_X,
    menu_min_width = MENU_MIN_WIDTH,
    menu_shortcut_gap = MENU_SHORTCUT_GAP,
    menu_separator_pad = MENU_SEPARATOR_PAD,
    menu_hint_height = MENU_HINT_HEIGHT,
    menu_header_height = MENU_HEADER_HEIGHT,
    menu_more_button = MENU_MORE_BUTTON,
    menu_more_radius = MENU_MORE_RADIUS,
    menu_dot = MENU_DOT,
    menu_detail_gap = MENU_DETAIL_GAP,
    menu_dot_slot = MENU_DOT_SLOT,
    menu_more_gap = MENU_MORE_GAP,
    search_menu_min_width = SEARCH_MENU_MIN_WIDTH,
    dialog_width = DIALOG_WIDTH,
    dialog_top = DIALOG_TOP,
    dialog_radius = DIALOG_RADIUS,
    dialog_pad = DIALOG_PAD,
    dialog_button_gap = DIALOG_BUTTON_GAP,
    dialog_button_min_width = DIALOG_BUTTON_MIN_WIDTH,
    dialog_button_pad_x = DIALOG_BUTTON_PAD_X,
    dialog_title_font = DIALOG_TITLE_FONT,
    dialog_title_line = DIALOG_TITLE_LINE,
    dialog_close_box = DIALOG_CLOSE_BOX,
    dialog_title_gap = DIALOG_TITLE_GAP,
    dialog_message_line = DIALOG_MESSAGE_LINE,
    dialog_buttons_gap = DIALOG_BUTTONS_GAP,
    dialog_check_top = DIALOG_CHECK_TOP,
    dialog_field_gap = DIALOG_FIELD_GAP,
    dialog_check_row = DIALOG_CHECK_ROW,
    dialog_checkbox = DIALOG_CHECKBOX,
    dialog_check_gap = DIALOG_CHECK_GAP,
    toast_width = TOAST_WIDTH,
    toast_gap = TOAST_GAP,
    notification_pad_x = NOTIFICATION_PAD_X,
    notification_pad_top = NOTIFICATION_PAD_TOP,
    notification_pad_bottom = NOTIFICATION_PAD_BOTTOM,
    notification_link_gap = NOTIFICATION_LINK_GAP,
    notification_message_pad = NOTIFICATION_MESSAGE_PAD,
    notification_card_inset = NOTIFICATION_CARD_INSET,
    notification_radius = NOTIFICATION_RADIUS,
    notification_icon_gap = NOTIFICATION_ICON_GAP,
    notification_line = NOTIFICATION_LINE,
    notification_card_pad_top = NOTIFICATION_CARD_PAD_TOP,
    notification_meta_right = NOTIFICATION_META_RIGHT,
    notification_time_font = NOTIFICATION_TIME_FONT,
    notification_dot = NOTIFICATION_DOT,
    notification_dot_right = NOTIFICATION_DOT_RIGHT,
    notification_meta_width = NOTIFICATION_META_WIDTH,
    notification_badge = NOTIFICATION_BADGE,
    notification_badge_overhang = NOTIFICATION_BADGE_OVERHANG,
    notification_badge_font = NOTIFICATION_BADGE_FONT,
    search_field_height = SEARCH_FIELD_HEIGHT,
    search_gap = SEARCH_GAP,
    search_row_height = SEARCH_ROW_HEIGHT,
    search_indent = SEARCH_INDENT,
    search_tool_top = SEARCH_TOOL_TOP,
    search_tool_chevron_x = SEARCH_TOOL_CHEVRON_X,
    search_tool_chevron_box = SEARCH_TOOL_CHEVRON_BOX,
    search_tool_field_x = SEARCH_TOOL_FIELD_X,
    search_query_height = SEARCH_QUERY_HEIGHT,
    search_filter_height = SEARCH_FILTER_HEIGHT,
    search_field_gap = SEARCH_FIELD_GAP,
    search_replace_all_gap = SEARCH_REPLACE_ALL_GAP,
    search_counter_top = SEARCH_COUNTER_TOP,
    search_counter_row = SEARCH_COUNTER_ROW,
    search_sliders_button = SEARCH_SLIDERS_BUTTON,
    search_results_top = SEARCH_RESULTS_TOP,
    search_empty_lift = SEARCH_EMPTY_LIFT,
    search_result_row = SEARCH_RESULT_ROW,
    search_result_fill_inset = SEARCH_RESULT_FILL_INSET,
    search_result_chevron_x = SEARCH_RESULT_CHEVRON_X,
    search_result_header_indent = SEARCH_RESULT_HEADER_INDENT,
    search_result_line_x = SEARCH_RESULT_LINE_X,
    search_result_line_indent = SEARCH_RESULT_LINE_INDENT,
    search_badge = SEARCH_BADGE,
    search_badge_right = SEARCH_BADGE_RIGHT,
    search_badge_font = SEARCH_BADGE_FONT,
    search_menu_width = SEARCH_MENU_WIDTH,
    search_menu_gap = SEARCH_MENU_GAP,
    search_replace_all_pad_x = SEARCH_REPLACE_ALL_PAD_X,
    search_menu_header = SEARCH_MENU_HEADER,
    search_menu_check_x = SEARCH_MENU_CHECK_X,
    search_menu_label_x = SEARCH_MENU_LABEL_X,
    tree_highlight_border = TREE_HIGHLIGHT_BORDER,
    tree_compact_underline = TREE_COMPACT_UNDERLINE,
    tree_search_width = TREE_SEARCH_WIDTH,
    tree_search_height = TREE_SEARCH_HEIGHT,
    tree_search_right = TREE_SEARCH_RIGHT,
    tree_search_top = TREE_SEARCH_TOP,
    tree_search_pad_x = TREE_SEARCH_PAD_X,
    settings_column_width = SETTINGS_COLUMN_WIDTH,
    settings_column_inset = SETTINGS_COLUMN_INSET,
    settings_field_top = SETTINGS_FIELD_TOP,
    settings_field_height = SETTINGS_FIELD_HEIGHT,
    settings_scope_gap = SETTINGS_SCOPE_GAP,
    settings_scope_height = SETTINGS_SCOPE_HEIGHT,
    settings_scope_name_gap = SETTINGS_SCOPE_NAME_GAP,
    settings_scope_chip_gap = SETTINGS_SCOPE_CHIP_GAP,
    settings_tree_link_gap = SETTINGS_TREE_LINK_GAP,
    settings_tree_link_pad = SETTINGS_TREE_LINK_PAD,
    settings_separator_gap = SETTINGS_SEPARATOR_GAP,
    settings_tree_width = SETTINGS_TREE_WIDTH,
    settings_tree_top = SETTINGS_TREE_TOP,
    settings_tree_row = SETTINGS_TREE_ROW,
    settings_tree_wash = SETTINGS_TREE_WASH,
    settings_tree_pad_x = SETTINGS_TREE_PAD_X,
    settings_tree_chevron_x = SETTINGS_TREE_CHEVRON_X,
    settings_tree_indent = SETTINGS_TREE_INDENT,
    settings_content_gap = SETTINGS_CONTENT_GAP,
    settings_title_top = SETTINGS_TITLE_TOP,
    settings_title_size = SETTINGS_TITLE_SIZE,
    settings_title_line = SETTINGS_TITLE_LINE,
    settings_title_gap = SETTINGS_TITLE_GAP,
    settings_title_pad_x = SETTINGS_TITLE_PAD_X,
    settings_card_pad = SETTINGS_CARD_PAD,
    settings_card_pad_right = SETTINGS_CARD_PAD_RIGHT,
    settings_card_pad_x = SETTINGS_CARD_PAD_X,
    settings_card_radius = SETTINGS_CARD_RADIUS,
    settings_row = SETTINGS_ROW,
    settings_label_width = SETTINGS_LABEL_WIDTH,
    settings_label_gap = SETTINGS_LABEL_GAP,
    settings_control_width = SETTINGS_CONTROL_WIDTH,
    settings_control_height = SETTINGS_CONTROL_HEIGHT,
    settings_control_pad_x = SETTINGS_CONTROL_PAD_X,
    settings_group_title_size = SETTINGS_GROUP_TITLE_SIZE,
    settings_group_title_line = SETTINGS_GROUP_TITLE_LINE,
    settings_group_gap = SETTINGS_GROUP_GAP,
    settings_group_top = SETTINGS_GROUP_TOP,
    settings_group_spacer = SETTINGS_GROUP_SPACER,
    settings_scrollbar = SETTINGS_SCROLLBAR,
    settings_scope_pad_x = SETTINGS_SCOPE_PAD_X,
    settings_checkbox = SETTINGS_CHECKBOX,
    settings_checkbox_gap = SETTINGS_CHECKBOX_GAP,
    settings_description_line = SETTINGS_DESCRIPTION_LINE,
    settings_card_gap = SETTINGS_CARD_GAP,
    settings_modified_width = SETTINGS_MODIFIED_WIDTH,
    settings_modified_height = SETTINGS_MODIFIED_HEIGHT,
    settings_reset_box = SETTINGS_RESET_BOX,
    settings_reset_gap = SETTINGS_RESET_GAP,
    settings_reset_radius = SETTINGS_RESET_RADIUS,
    settings_options_overhang = SETTINGS_OPTIONS_OVERHANG,
    settings_options_gap = SETTINGS_OPTIONS_GAP,
    settings_options_pad = SETTINGS_OPTIONS_PAD,
    settings_options_pad_x = SETTINGS_OPTIONS_PAD_X,
    settings_option_gap = SETTINGS_OPTION_GAP,
    settings_option_row = SETTINGS_OPTION_ROW,
    settings_option_wash = SETTINGS_OPTION_WASH,
    shortcut_overlay_height = SHORTCUT_OVERLAY_HEIGHT,
    shortcut_overlay_bottom = SHORTCUT_OVERLAY_BOTTOM,
    shortcut_overlay_pad_x = SHORTCUT_OVERLAY_PAD_X,
    shortcut_overlay_font = SHORTCUT_OVERLAY_FONT,
    shortcut_overlay_radius = SHORTCUT_OVERLAY_RADIUS,
    zoom_indicator_pad = ZOOM_INDICATOR_PAD,
    zoom_indicator_label_pad = ZOOM_INDICATOR_LABEL_PAD,
    zoom_indicator_percent_width = ZOOM_INDICATOR_PERCENT_WIDTH,
    notifications_width = NOTIFICATIONS_WIDTH,
    notifications_top_gap = NOTIFICATIONS_TOP_GAP,
    notifications_right = NOTIFICATIONS_RIGHT,
    notifications_header = NOTIFICATIONS_HEADER,
    notifications_pad_x = NOTIFICATIONS_PAD_X,
    notifications_empty_height = NOTIFICATIONS_EMPTY_HEIGHT,
    notifications_icon_gap = NOTIFICATIONS_ICON_GAP,
    // M8 (D): the Debug and Breakpoints tools, the Debugger Console.
    debug_section_header = DEBUG_SECTION_HEADER,
    debug_section_top = DEBUG_SECTION_TOP,
    debug_section_pad_x = DEBUG_SECTION_PAD_X,
    debug_splitter = DEBUG_SPLITTER,
    debug_splitter_gap = DEBUG_SPLITTER_GAP,
    debug_processes_bottom = DEBUG_PROCESSES_BOTTOM,
    debug_toolbar_button = DEBUG_TOOLBAR_BUTTON,
    debug_toolbar_gap = DEBUG_TOOLBAR_GAP,
    debug_row_pad = DEBUG_ROW_PAD,
    debug_indent = DEBUG_INDENT,
    debug_chevron_gap = DEBUG_CHEVRON_GAP,
    debug_badge = DEBUG_BADGE,
    debug_add_watch_pad_x = DEBUG_ADD_WATCH_PAD_X,
    debug_add_watch_right = DEBUG_ADD_WATCH_RIGHT,
    breakpoints_top = BREAKPOINTS_TOP,
    breakpoints_header = BREAKPOINTS_HEADER,
    breakpoints_count_gap = BREAKPOINTS_COUNT_GAP,
    breakpoints_dot = BREAKPOINTS_DOT,
    breakpoints_folder_gap = BREAKPOINTS_FOLDER_GAP,
    console_pad_x = CONSOLE_PAD_X,
    console_pad_right = CONSOLE_PAD_RIGHT,
    console_input_height = CONSOLE_INPUT_HEIGHT,
    console_prompt_x = CONSOLE_PROMPT_X,
    console_prompt_centre = CONSOLE_PROMPT_CENTRE,
    console_block_rule = CONSOLE_BLOCK_RULE,
    console_block_input = CONSOLE_BLOCK_INPUT,
    console_block_radius = CONSOLE_BLOCK_RADIUS,
    console_block_code_x = CONSOLE_BLOCK_CODE_X,
    console_block_result_top = CONSOLE_BLOCK_RESULT_TOP,
    console_block_row = CONSOLE_BLOCK_ROW,
    console_block_meta = CONSOLE_BLOCK_META,
    console_block_meta_right = CONSOLE_BLOCK_META_RIGHT,
    console_block_meta_gap = CONSOLE_BLOCK_META_GAP,
    // M8: the floating debug panel and quick evaluate.
    debug_panel_top = DEBUG_PANEL_TOP,
    debug_panel_right = DEBUG_PANEL_RIGHT,
    debug_panel_pad = DEBUG_PANEL_PAD,
    debug_panel_button = DEBUG_PANEL_BUTTON,
    debug_panel_gap = DEBUG_PANEL_GAP,
    debug_panel_radius = DEBUG_PANEL_RADIUS,
    debug_panel_button_radius = DEBUG_PANEL_BUTTON_RADIUS,
    debug_panel_status_gap = DEBUG_PANEL_STATUS_GAP,
    attach_header_font = ATTACH_HEADER_FONT,
    attach_rows_pad_x = ATTACH_ROWS_PAD_X,
    quick_eval_row = QUICK_EVAL_ROW,
    quick_eval_indent = QUICK_EVAL_INDENT,
    quick_eval_max_rows = QUICK_EVAL_MAX_ROWS,
    quick_eval_min_width = QUICK_EVAL_MIN_WIDTH,
);

impl Global for Metrics {}

impl Metrics {
    /// The editor's text metrics for the settings: `editor.fontSize` times the
    /// zoom, and `editor.lineSpacing` times that, else Fleet's measured 22 at 13.
    pub fn editor_text(&self, settings: &weep_settings::Settings) -> (f32, f32) {
        self.editor_text_at(settings, 1.)
    }

    /// `editor_text` with a split's own zoom on top (`zoom.rs`): the font
    /// and the line it sets, never the rest of the editor's sizes.
    pub fn editor_text_at(&self, settings: &weep_settings::Settings, zoom: f32) -> (f32, f32) {
        let font_size = settings.editor_font_size() * self.zoom * zoom;
        let line_height = match settings.editor_line_spacing() {
            Some(spacing) => (font_size * spacing).round(),
            None => (font_size * metrics::EDITOR_LINE_HEIGHT / metrics::EDITOR_FONT_SIZE).round(),
        };
        (font_size, line_height)
    }

    /// The terminal's text metrics: `terminal.fontSize` times the zoom, and
    /// `terminal.lineSpacing` times that (13 and 1.7 by default: 22 px lines).
    pub fn terminal_text(&self, settings: &weep_settings::Settings) -> (f32, f32) {
        self.terminal_text_at(settings, 1.)
    }

    /// `terminal_text` with a terminal's own zoom on top (`zoom.rs`).
    pub fn terminal_text_at(&self, settings: &weep_settings::Settings, zoom: f32) -> (f32, f32) {
        let font_size = settings.terminal_font_size() * self.zoom * zoom;
        let line_height = (font_size * settings.terminal_line_spacing()).round();
        (font_size, line_height)
    }
}

/// `terminal.ansiColors.foreground.ansi*`: the 16 ANSI colours as text, in
/// xterm's order. The fallbacks are Fleet's dark theme values
/// (`tools/fleet-probe/out/themes/dark.json`).
const ANSI_FOREGROUND: [(&str, u32); 16] = [
    ("terminal.ansiColors.foreground.ansiBlack", 0xB2B4B8),
    ("terminal.ansiColors.foreground.ansiRed", 0xEB4056),
    ("terminal.ansiColors.foreground.ansiGreen", 0x3FCCA8),
    ("terminal.ansiColors.foreground.ansiYellow", 0xFAD075),
    ("terminal.ansiColors.foreground.ansiBlue", 0x6C9CF2),
    ("terminal.ansiColors.foreground.ansiMagenta", 0xEB83E2),
    ("terminal.ansiColors.foreground.ansiCyan", 0x2CCCE6),
    ("terminal.ansiColors.foreground.ansiWhite", 0xCFD1D5),
    ("terminal.ansiColors.foreground.ansiBrightBlack", 0x595959),
    ("terminal.ansiColors.foreground.ansiBrightRed", 0xC7001B),
    ("terminal.ansiColors.foreground.ansiBrightGreen", 0x009E6F),
    ("terminal.ansiColors.foreground.ansiBrightYellow", 0xE09119),
    ("terminal.ansiColors.foreground.ansiBrightBlue", 0x0067E6),
    ("terminal.ansiColors.foreground.ansiBrightMagenta", 0xEB4DDE),
    ("terminal.ansiColors.foreground.ansiBrightCyan", 0x00BAD6),
    ("terminal.ansiColors.foreground.ansiBrightWhite", 0xFFFFFF),
];

/// `terminal.ansiColors.background.ansi*`: the same 16 as a cell's background.
const ANSI_BACKGROUND: [(&str, u32); 16] = [
    ("terminal.ansiColors.background.ansiBlack", 0x2A2B2E),
    ("terminal.ansiColors.background.ansiRed", 0x804A52),
    ("terminal.ansiColors.background.ansiGreen", 0x437A6A),
    ("terminal.ansiColors.background.ansiYellow", 0x80653E),
    ("terminal.ansiColors.background.ansiBlue", 0x405C80),
    ("terminal.ansiColors.background.ansiMagenta", 0x6B5280),
    ("terminal.ansiColors.background.ansiCyan", 0x477880),
    ("terminal.ansiColors.background.ansiWhite", 0x898989),
    ("terminal.ansiColors.background.ansiBrightBlack", 0x424242),
    ("terminal.ansiColors.background.ansiBrightRed", 0x66333A),
    ("terminal.ansiColors.background.ansiBrightGreen", 0x2D6654),
    ("terminal.ansiColors.background.ansiBrightYellow", 0x665234),
    ("terminal.ansiColors.background.ansiBrightBlue", 0x314966),
    ("terminal.ansiColors.background.ansiBrightMagenta", 0x4E3166),
    ("terminal.ansiColors.background.ansiBrightCyan", 0x2F5F66),
    ("terminal.ansiColors.background.ansiBrightWhite", 0x1A1A1A),
];

fn ansi_palette(t: &weep_theme::Theme, keys: &[(&str, u32); 16]) -> [Hsla; 16] {
    std::array::from_fn(|i| {
        let (key, f) = keys[i];
        to_hsla(t.color_or(key, Color::rgb((f >> 16) as u8, (f >> 8) as u8, f as u8)))
    })
}

pub fn to_hsla(c: Color) -> Hsla {
    let (r, g, b, a) = c.to_f32();
    Rgba { r, g, b, a }.into()
}

/// A syntax attribute ready to paint: colour, weight and slant.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // the registry of what a theme offers; surfaces pick from it as they appear
pub struct Syntax {
    pub color: Option<Hsla>,
    pub background: Option<Hsla>,
    pub weight: FontWeight,
    pub italic: bool,
    pub underline: Option<Hsla>,
    /// `scrollbarMarkColor`: the mark this attribute leaves on the scrollbar.
    pub scrollbar_mark: Option<Hsla>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // the registry of what a theme offers; surfaces pick from it as they appear
pub struct Theme {
    pub name: String,
    pub dark: bool,
    pub ui_font: SharedString,
    pub mono_font: SharedString,

    // text.*
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,
    pub text_disabled: Hsla,
    pub text_positive: Hsla,
    pub text_dangerous: Hsla,
    pub text_bright: Hsla,
    /// `button.warning.background.default`: the warning hue (no `text.warning` key exists).
    pub warning: Hsla,
    // background.*, island.background, border, separator.default
    pub background_primary: Hsla,
    pub background_secondary: Hsla,
    pub island_background: Hsla,
    pub border: Hsla,
    pub border_focused: Hsla,
    pub focus_outline: Hsla,
    pub separator: Hsla,
    // icon.*
    pub icon_primary: Hsla,
    pub icon_secondary: Hsla,
    // ghostButton.off.background.* (the toolbar's icon buttons)
    pub ghost_hovered: Hsla,
    pub ghost_pressed: Hsla,
    // ghostButton.off.focusBorder
    pub ghost_focus_border: Hsla,
    // tab.*
    pub tab_bg_hovered: Hsla,
    pub tab_bg_selected: Hsla,
    pub tab_bg_selected_focused: Hsla,
    pub tab_border_selected: Hsla,
    pub tab_border_selected_focused: Hsla,
    pub tab_text: Hsla,
    pub tab_text_hovered: Hsla,
    pub tab_text_selected: Hsla,
    pub tab_close_icon: Hsla,
    pub tab_close_icon_hovered: Hsla,
    pub tab_drag_outline: Hsla,
    // listItem.* and tree.*
    pub list_bg_hovered: Hsla,
    pub list_bg_selected: Hsla,
    pub list_bg_focused: Hsla,
    pub list_text: Hsla,
    pub list_text_focused: Hsla,
    pub list_text_secondary: Hsla,
    pub tree_focus_border: Hsla,
    /// `tree.compactFolder.selector.default` and `.focused`: the underline
    /// under the name of a compact folder chain that
    /// `files/next-compact-folder` and `files/previous-compact-folder` step
    /// to (the keyboard probe, `v-cf`), in a tree without and with the focus.
    pub tree_compact_selector: Hsla,
    pub tree_compact_selector_focused: Hsla,
    // editor.*
    pub editor_text: Hsla,
    pub editor_caret: Hsla,
    pub current_line: Hsla,
    pub current_line_focused: Hsla,
    pub line_number: Hsla,
    pub line_number_current: Hsla,
    pub whitespace_indicator: Hsla,
    /// `editor.foldIndicator.*`: the gutter chevron and its hover wash.
    pub fold_icon: Hsla,
    pub fold_icon_hovered: Hsla,
    pub fold_bg_hovered: Hsla,
    // editor.gitDiff.text.* colour the Files tree's names by git status
    // (eighth pass); icon.background.* are the badges at the row's right.
    pub git_added_text: Hsla,
    pub git_modified_text: Hsla,
    pub git_deleted_text: Hsla,
    pub git_conflict_text: Hsla,
    // editor.gitDiff.background.*: the gutter's line-status bars, the blame
    // column's bar; the open hunk's wash is the added colour at 20 %
    // (`#172E29` over the island, ninth pass; no key names it, estimate).
    pub git_added_bg: Hsla,
    pub git_modified_bg: Hsla,
    pub git_deleted_bg: Hsla,
    pub git_blame_bg: Hsla,
    // editor.gitDiff.background.conflict: the bar beside a conflicted
    // file's marker blocks and the chips on their marker lines (the
    // merge-editor lane, merge-20: `#9F680C`).
    pub git_conflict_bg: Hsla,
    pub git_hunk_wash: Hsla,
    // diff.added / diff.deleted / diff.modified (text attributes): the
    // Changed Files tab's row washes; `diff.added` is `#14835E33`, the
    // `#172E29` the ninth pass read over the island.
    pub diff_added_bg: Hsla,
    pub diff_deleted_bg: Hsla,
    pub diff_modified_bg: Hsla,
    // diff.added.word / diff.deleted.word / diff.modified.word (text
    // attributes, background): the changed words inside a change's rows,
    // over its wash (M10 diff forms: `#0E4D94` in hunk-01 is
    // `#0870E480` over the modified wash).
    pub diff_added_word: Hsla,
    pub diff_deleted_word: Hsla,
    pub diff_modified_word: Hsla,
    // diff.conflict (text attribute, background): a conflict's rows in the
    // three-way view while no side is taken.
    pub diff_conflict_bg: Hsla,
    // diff.conflict.resolved / diff.added.resolved / diff.deleted.resolved /
    // diff.modified.resolved (text attributes, `border.color`; their
    // background is Transparent): the line around a change the result
    // already holds.
    pub diff_conflict_resolved: Hsla,
    pub diff_added_resolved: Hsla,
    pub diff_deleted_resolved: Hsla,
    pub diff_modified_resolved: Hsla,
    // gitBranchTag.local.*: the Git tool's branch chip.
    pub git_branch_tag_border: Hsla,
    pub git_branch_tag_text: Hsla,
    // gitBranchTag.remote.*: the upstream's chip in "Unsynced commits".
    pub git_branch_tag_remote_border: Hsla,
    pub git_branch_tag_remote_text: Hsla,
    // terminal.ansiColors.foreground.ansi* / terminal.ansiColors.background.ansi*:
    // the 16 ANSI colours as text and as a cell's background (M5), in xterm's
    // order: black, red, green, yellow, blue, magenta, cyan, white, then bright.
    pub terminal_fg: [Hsla; 16],
    pub terminal_bg: [Hsla; 16],
    // scrollToBottom.gradient1|2.default|hovered: the terminal's floating
    // scroll-to-bottom button, a top-to-bottom gradient.
    pub scroll_to_bottom: [Hsla; 2],
    pub scroll_to_bottom_hovered: [Hsla; 2],
    pub icon_green: Hsla,
    pub icon_blue: Hsla,
    pub icon_red: Hsla,
    pub icon_yellow: Hsla,
    /// M6, the problems widget (`problemsWidget.*`, batch 11): the status
    /// badge's success box and check, the error count tag, the expanded
    /// card's colours and its texts.
    pub problems_success_bg: Hsla,
    pub problems_success_fg: Hsla,
    pub problems_error_tag_bg: Hsla,
    pub problems_error_tag_bg_hovered: Hsla,
    pub problems_error_tag_text: Hsla,
    pub problems_warning_tag_bg: Hsla,
    pub problems_warning_tag_text: Hsla,
    pub problems_card_error_bg: Hsla,
    pub problems_card_error_border: Hsla,
    pub problems_card_text: Hsla,
    pub problems_card_text_secondary: Hsla,
    /// `problem.error`: the underline's colour and its scrollbar mark.
    pub problem_error_underline: Hsla,
    pub problem_error_mark: Hsla,
    /// M7: the other severities' underlines and marks (`problem.warning`,
    /// `problem.warning.weak`, `problem.info`), `problem.unused`'s text and
    /// `problem.deprecated`'s strike-through colour.
    pub problem_warning_underline: Hsla,
    pub problem_warning_mark: Hsla,
    pub problem_weak_underline: Hsla,
    pub problem_weak_mark: Hsla,
    pub problem_info_underline: Hsla,
    pub problem_unused_text: Hsla,
    pub problem_deprecated_line: Hsla,
    /// `problemsWidget.tag.warning.background.hovered`, the warning and
    /// weak-warning expanded cards, the weak-warning tag.
    pub problems_warning_tag_bg_hovered: Hsla,
    pub problems_card_warning_bg: Hsla,
    pub problems_card_warning_border: Hsla,
    pub problems_card_weak_bg: Hsla,
    pub problems_card_weak_border: Hsla,
    pub problems_weak_tag_bg: Hsla,
    pub problems_weak_tag_text: Hsla,
    /// M7, Smart Mode: the lightning button's states (`smartMode.*`), the
    /// completion popup's matched chars (`completion.match.*`), the active
    /// parameter (`parameterInfo.match.text`), and the rename boxes
    /// (`editor.rename.current`'s decoration as the field's border,
    /// `editor.rename.entries`' wash).
    pub smart_mode_error: Hsla,
    pub smart_mode_loading: Hsla,
    pub completion_match_text: Hsla,
    pub completion_match_bg: Hsla,
    pub parameter_info_match_text: Hsla,
    pub rename_current_border: Hsla,
    pub rename_entries_bg: Hsla,
    /// M10, the inline rename's pill after the line
    /// (`editor.renamePostline.*`: its background, border and two texts).
    pub rename_postline_bg: Hsla,
    pub rename_postline_border: Hsla,
    pub rename_postline_description: Hsla,
    pub rename_postline_usages: Hsla,
    /// M10, snippets: a session's tabstops framed in `snippet`'s border,
    /// the current one in `snippet.selected`'s (textAttributes).
    pub snippet_border: Hsla,
    pub snippet_selected_border: Hsla,
    /// The breakpoint hint on the hovered gutter row: Fleet's red at 30.5 %
    /// (batch 13's gutter hover; no theme key names it, so
    /// `icon.background.red` with the opacity is a fit).
    pub breakpoint_hint: Hsla,
    /// M8: breakpoints and the execution point in the gutter.
    /// A line breakpoint, filled (and a disabled one's ring): the hint's
    /// `icon.background.red` at full strength (batch 13: (225, 71, 94) in
    /// sRGB, the key's #E1465E).
    pub breakpoint: Hsla,
    /// A breakpoint the running session could not bind: `icon.secondary`
    /// (estimate: IntelliJ greys an unbound breakpoint).
    pub breakpoint_unverified: Hsla,
    /// `debug.currentFrame`: the execution point's line, its background
    /// (`RedTint_20`, #D7325133), painted over the current line's wash when
    /// the caret is on it. Batch 13: Fleet's (74, 43, 50) in sRGB is it over
    /// `editor.currentLine.background.default` (the editor unfocused), its
    /// (60, 39, 62) over `.focused`; Fleet draws no arrow.
    pub debug_current_frame: Hsla,
    /// `settings.modified.indicator`: the Settings tool's bar beside a row
    /// whose value WEEP's file sets (the shot read `#BD8128`; no key gives
    /// that, so the named key stands in, an estimate).
    pub settings_modified: Hsla,
    /// The `showShortcuts` overlay (ninth pass): a light pill with dark text,
    /// `#B8B9B9` and `#090909` in the shot, which are `toast.background`
    /// (`#FFFFFFB1` over the island) and `toast.text` (M10 pass): Fleet's
    /// `toast.*` keys colour this pill, not its notifications.
    pub shortcut_overlay_bg: Hsla,
    pub shortcut_overlay_text: Hsla,
    /// M10 (start-forms): Fleet's shortcut tiles, on the editor's empty
    /// pane and the startup page (`tileButton.off.*`; the probe read
    /// `#303133` default, `#2C2D2F` hovered and `#28292B` pressed over the
    /// island, which are these keys' values over `#18191B`).
    pub tile_bg: Hsla,
    /// `tileButton.off.border.default`: none in the dark themes, `#00000022`
    /// in the light one (where the fill is clear).
    pub tile_border: Hsla,
    pub tile_bg_hovered: Hsla,
    pub tile_bg_pressed: Hsla,
    pub tile_text: Hsla,
    pub tile_text_hint: Hsla,
    /// `editor.foldedMark.*`: the `{…}` box on a folded line.
    pub folded_mark_bg: Hsla,
    pub folded_mark_text: Hsla,
    /// `editor.interline.*`: a block laid between two lines (the inline
    /// usages): its background, text, separator, the matched word and the
    /// preview box inside it.
    pub interline_bg: Hsla,
    pub interline_text: Hsla,
    pub interline_text_hovered: Hsla,
    pub interline_separator: Hsla,
    pub interline_match_bg: Hsla,
    pub interline_match_text: Hsla,
    pub interline_preview_bg: Hsla,
    pub interline_preview_border: Hsla,
    /// `editor.currentLine.scrollbarMark`.
    pub current_line_mark: Hsla,
    pub selection: Hsla,
    pub selection_focused: Hsla,
    pub search_match_bg: Hsla,
    pub brace_match_bg: Hsla,
    /// `identifier.underCaret`: the box on the identifier at the caret and its
    /// other occurrences, and its scrollbar mark.
    pub occurrence_bg: Hsla,
    pub occurrence_mark: Hsla,
    /// `editor.indentGuide` and `.current`.
    pub indent_guide: Hsla,
    pub indent_guide_current: Hsla,
    /// `editor.search.results`: the box on a find match and its scrollbar mark.
    pub search_result_bg: Hsla,
    pub search_result_mark: Hsla,
    // scrollbar.*
    pub scrollbar_thumb: Hsla,
    pub scrollbar_thumb_hovered: Hsla,
    pub scrollbar_thumb_pressed: Hsla,
    pub scrollbar_track_hovered: Hsla,
    // statusBar.*, popup.*, tooltip.*, shadow.*
    pub status_text: Hsla,
    pub popup_bg: Hsla,
    pub popup_border: Hsla,
    pub popup_separator: Hsla,
    pub popup_text: Hsla,
    pub tooltip_bg: Hsla,
    pub tooltip_border: Hsla,
    pub tooltip_text: Hsla,
    pub tooltip_text_secondary: Hsla,
    pub shadow_medium: Hsla,
    // button.primary.*, button.secondary.*, toggleButton.on.*
    pub button_primary_bg: Hsla,
    pub button_primary_bg_hovered: Hsla,
    pub button_primary_text: Hsla,
    pub button_secondary_bg: Hsla,
    pub button_secondary_bg_hovered: Hsla,
    pub button_secondary_bg_pressed: Hsla,
    pub button_secondary_border: Hsla,
    // button.secondary.border.disabled / button.secondary.text.disabled:
    // a disabled secondary button is its border alone (the Git tool's
    // Continue while conflicts are left, "Merge Simple Changes").
    pub button_secondary_border_disabled: Hsla,
    pub button_secondary_text_disabled: Hsla,
    pub button_secondary_text: Hsla,
    /// M8: a chord inside a secondary button (batch 13: the Run & Debug
    /// popup's "↩" and "⌥↩").
    pub button_secondary_text_hint: Hsla,
    pub toggle_on_bg: Hsla,
    pub toggle_on_bg_hovered: Hsla,
    pub toggle_on_border: Hsla,
    pub toggle_on_text: Hsla,
    // toggleButton.on.focusBorder
    pub toggle_on_focus_border: Hsla,
    // toggleButton.off.*
    pub toggle_off_bg: Hsla,
    pub toggle_off_bg_hovered: Hsla,
    pub toggle_off_bg_pressed: Hsla,
    pub toggle_off_border: Hsla,
    pub toggle_off_text: Hsla,
    pub toggle_off_text_hovered: Hsla,
    // toggleButton.off.focusBorder
    pub toggle_off_focus_border: Hsla,
    // ghostButton.off.text.*
    pub ghost_text: Hsla,
    pub ghost_text_hovered: Hsla,
    // inputField.*
    pub input_bg: Hsla,
    pub input_bg_hovered: Hsla,
    pub input_border: Hsla,
    pub input_border_hovered: Hsla,
    pub input_focus_border: Hsla,
    pub input_focus_outline: Hsla,
    pub input_text: Hsla,
    pub input_hint: Hsla,
    pub input_caret: Hsla,
    pub input_selection: Hsla,
    // search.*
    pub search_counter_bg: Hsla,
    /// `search.match.text`: the text of a match in a Search tool result row
    /// (`search_match_bg` above is its background).
    pub search_match_text: Hsla,
    pub smart_mode_enabled: Hsla,
    pub link: Hsla,
    /// `link.underline`: a hovered link's underline (Fleet's `link.hovered`
    /// text attribute draws it in the link's colour).
    pub link_underline: Hsla,
    // shortcut.*: the key-cap hints in the Goto panel and menus
    pub shortcut_text: Hsla,
    pub shortcut_bg: Hsla,
    // notification.*, toast.*
    pub notification_bg: Hsla,
    pub notification_bg_unread: Hsla,
    pub notification_text: Hsla,
    pub notification_text_secondary: Hsla,
    pub notification_separator: Hsla,
    pub toast_bg: Hsla,
    pub toast_border: Hsla,
    pub toast_text: Hsla,
    // dragAndDrop.*: the target a dragged file is over
    pub drag_bg: Hsla,
    pub drag_border: Hsla,
    pub drag_border_highlight: Hsla,
    // highlight.resize.border.*: the line in a hovered or dragged gap between islands
    // (`resize_line.rs`). `edge.pressed` is not read: Fleet's pressed line ends in the
    // hovered edge (`docs/fleet-probe.md`, "The resize highlight").
    pub resize_center_hovered: Hsla,
    pub resize_center_pressed: Hsla,
    pub resize_edge_hovered: Hsla,
    // button.dangerous.*
    pub button_dangerous_bg: Hsla,
    pub button_dangerous_bg_hovered: Hsla,
    pub button_dangerous_text: Hsla,
    // button.<kind>.focusBorder and .focusOutline: a focused button's 1 px
    // inner border and the 2 px ring outside it (M10 pass, the confirm dialog)
    pub button_primary_focus_border: Hsla,
    pub button_primary_focus_outline: Hsla,
    pub button_secondary_focus_border: Hsla,
    pub button_secondary_focus_outline: Hsla,
    pub button_dangerous_focus_border: Hsla,
    pub button_dangerous_focus_outline: Hsla,
    // popup.closeIcon.default: a popup's close cross (the confirm dialog's)
    pub popup_close_icon: Hsla,
    // dropdown.*, checkbox.* (the Settings tool's controls)
    pub dropdown_bg: Hsla,
    pub dropdown_border: Hsla,
    pub dropdown_text: Hsla,
    pub checkbox_on_bg: Hsla,
    pub checkbox_off_bg: Hsla,
    pub checkbox_off_border: Hsla,
    pub checkbox_icon: Hsla,
    // checkbox.on.focusBorder and .focusOutline: a ticked check box holding
    // the keyboard focus (an unticked one has the generic ring's colours,
    // `checkbox.off.focus*` being `border.focused` and `focusOutline`).
    pub checkbox_on_focus_border: Hsla,
    pub checkbox_on_focus_outline: Hsla,
    // popup.goto.background, popup.footer.*
    pub popup_goto_bg: Hsla,
    pub popup_footer_bg: Hsla,
    pub popup_footer_text: Hsla,

    /// `banner.*` with the buttons' colours each style uses (M10, `banner.rs`).
    pub banner: crate::banner::BannerColors,
    /// M10: the problem cards' and quick fixes' buttons and preview washes.
    pub fixes: crate::editor::problems::FixColors,
    /// Vim mode: `vim.mode.*` and `vim.recordingTag.*` (the status bar's
    /// pill and recording tag, `workspace/vim.rs`).
    pub vim: VimColors,

    syntax: HashMap<String, Syntax>,
}

/// One of Fleet's vim pills: `vim.mode.<mode>.text`, `.border` and
/// `.background`, or `vim.recordingTag.*`.
#[derive(Clone, Copy, Debug)]
pub struct PillColors {
    pub text: Hsla,
    pub border: Hsla,
    pub background: Hsla,
}

/// `vim.mode.*` and `vim.recordingTag.*`, as Fleet's themes have them (the
/// keys Fleet's plugin paints its mode pill and recording tag with).
#[derive(Clone, Copy, Debug)]
pub struct VimColors {
    /// `vim.mode.normal.*`.
    pub normal: PillColors,
    /// `vim.mode.insert.*`.
    pub insert: PillColors,
    /// `vim.mode.visual.*` (VISUAL, V-LINE and V-BLOCK).
    pub visual: PillColors,
    /// `vim.mode.select.*` (SELECT, S-LINE and S-BLOCK).
    pub select: PillColors,
    /// `vim.mode.replace.*`.
    pub replace: PillColors,
    /// `vim.mode.cmdLine.*`.
    pub cmd_line: PillColors,
    /// `vim.recordingTag.*`.
    pub recording: PillColors,
}

impl VimColors {
    fn from_theme(t: &weep_theme::Theme, text: Color, tint: Color) -> VimColors {
        let pill = |key: &str| PillColors {
            text: to_hsla(t.color_or(&format!("{key}.text"), text)),
            border: to_hsla(t.color_or(&format!("{key}.border"), Color::TRANSPARENT)),
            background: to_hsla(t.color_or(&format!("{key}.background"), tint)),
        };
        VimColors {
            normal: pill("vim.mode.normal"),
            insert: pill("vim.mode.insert"),
            visual: pill("vim.mode.visual"),
            select: pill("vim.mode.select"),
            replace: pill("vim.mode.replace"),
            cmd_line: pill("vim.mode.cmdLine"),
            recording: pill("vim.recordingTag"),
        }
    }

    /// The pill a mode's word (`VimView::mode_name`) is painted in.
    pub fn for_mode(&self, name: &str) -> PillColors {
        match name {
            "INSERT" | "(INSERT)" => self.insert,
            "VISUAL" | "V-LINE" | "V-BLOCK" => self.visual,
            "SELECT" | "S-LINE" | "S-BLOCK" => self.select,
            "REPLACE" => self.replace,
            "COMMAND" => self.cmd_line,
            _ => self.normal,
        }
    }
}

impl Global for Theme {}

/// Where a theme comes from: a bundled name or a Fleet-format file.
#[derive(Clone, Debug)]
pub enum ThemeSource {
    Bundled(String),
    File(PathBuf),
}

impl ThemeSource {
    /// `dark`, `dark_purple`, `light`, or a path to a JSON file. A bare name
    /// that is not bundled is looked for in Fleet's own themes folder.
    pub fn parse(spec: &str) -> ThemeSource {
        if assets::THEMES.iter().any(|(n, _)| *n == spec) {
            return ThemeSource::Bundled(spec.to_string());
        }
        let path = Path::new(spec);
        if path.exists() {
            return ThemeSource::File(path.to_path_buf());
        }
        for dir in theme_dirs() {
            let candidate = dir.join(format!("{spec}.json"));
            if candidate.exists() {
                return ThemeSource::File(candidate);
            }
        }
        ThemeSource::Bundled(spec.to_string())
    }
}

/// The folders a theme name is looked up in after the bundled set: WEEP's own
/// `themes/` and then Fleet's, so a theme installed for Fleet is usable by name.
fn theme_dirs() -> Vec<PathBuf> {
    [
        weep_settings::weep_config_dir(),
        weep_settings::fleet_config_dir(),
    ]
    .into_iter()
    .flatten()
    .map(|d| d.join("themes"))
    .collect()
}

impl Theme {
    pub fn load(source: &ThemeSource) -> Result<Theme> {
        let json = match source {
            ThemeSource::Bundled(name) => assets::THEMES
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, json)| json.to_string())
                .ok_or_else(|| anyhow!("no bundled theme named {name:?}"))?,
            ThemeSource::File(path) => {
                std::fs::read_to_string(path).with_context(|| path.display().to_string())?
            }
        };
        let parsed =
            weep_theme::Theme::parse(&json).with_context(|| format!("loading theme {source:?}"))?;
        // A user's theme file hears about entries WEEP skipped. The bundled
        // themes are Fleet's own values, one of which Fleet itself ships
        // malformed (`#FFFE248`, see weep_theme::Theme::warnings), so warning
        // about them on every launch would only be noise.
        if let ThemeSource::File(_) = source {
            for warning in &parsed.warnings {
                eprintln!("weep: theme {source:?}: skipped {warning}");
            }
        }
        Ok(Theme::from_parsed(parsed))
    }

    pub fn from_parsed(t: weep_theme::Theme) -> Theme {
        let dark = t.is_dark();
        let fallback_text = if dark {
            Color::rgb(0xE0, 0xE1, 0xE4)
        } else {
            Color::rgb(0x18, 0x19, 0x1B)
        };
        let fallback_bg = if dark {
            Color::rgb(0x09, 0x09, 0x09)
        } else {
            Color::rgb(0xFF, 0xFF, 0xFF)
        };
        let c = |key: &str, fallback: Color| to_hsla(t.color_or(key, fallback));
        let first = |keys: &[&str], fallback: Color| {
            to_hsla(keys.iter().find_map(|k| t.color(k)).unwrap_or(fallback))
        };
        let text_primary = t.color_or("text.primary", fallback_text);
        let bg_primary = t.color_or("background.primary", fallback_bg);
        let bg_secondary = t.color_or("background.secondary", bg_primary);
        let transparent = Color::TRANSPARENT;

        let attr = |key: &str| -> Option<Syntax> {
            let a = t.attributes_cascading(key)?;
            Some(Syntax {
                color: a.foreground.map(to_hsla),
                background: a.background.map(to_hsla),
                weight: match a.weight {
                    Some(weep_theme::FontWeight::Bold) => FontWeight::BOLD,
                    Some(weep_theme::FontWeight::SemiBold) => FontWeight::SEMIBOLD,
                    Some(weep_theme::FontWeight::Medium) => FontWeight::MEDIUM,
                    _ => FontWeight::NORMAL,
                },
                italic: a.italic,
                underline: a.decoration.and_then(|d| d.color.map(to_hsla)),
                scrollbar_mark: a.scrollbar_mark.map(to_hsla),
            })
        };
        let syntax = t
            .attribute_keys()
            .filter_map(|k| Some((k.to_string(), attr(k)?)))
            .collect();
        let selection_attr = |key: &str| t.attributes(key).and_then(|a| a.background).map(to_hsla);
        let border_attr = |key: &str| t.attributes(key).and_then(|a| a.border).map(to_hsla);

        Theme {
            name: t.name.clone(),
            dark,
            ui_font: UI_FONT.into(),
            mono_font: MONO_FONT.into(),
            text_primary: to_hsla(text_primary),
            text_secondary: c("text.secondary", text_primary.with_alpha(0x85)),
            text_tertiary: c("text.tertiary", text_primary.with_alpha(0x59)),
            text_disabled: c("text.disabled", text_primary.with_alpha(0x59)),
            text_positive: c("text.positive", Color::rgb(0x40, 0x9D, 0x78)),
            text_dangerous: c("text.dangerous", Color::rgb(0xEC, 0x5D, 0x6F)),
            text_bright: c("text.bright", Color::rgb(0xFF, 0xFF, 0xFF)),
            warning: c(
                "button.warning.background.default",
                Color::rgb(0xD9, 0x8B, 0x2D),
            ),
            background_primary: to_hsla(bg_primary),
            background_secondary: to_hsla(bg_secondary),
            island_background: c("island.background", bg_secondary),
            border: c("border", text_primary.with_alpha(0x21)),
            border_focused: c("border.focused", Color::rgb(0x2A, 0x7D, 0xEB)),
            focus_outline: c("focusOutline", Color::rgb(0x22, 0x42, 0x71)),
            separator: c("separator.default", text_primary.with_alpha(0x26)),
            icon_primary: c("icon.primary", text_primary),
            icon_secondary: c("icon.secondary", Color::rgb(0x7A, 0x7F, 0x86)),
            ghost_hovered: c(
                "ghostButton.off.background.hovered",
                text_primary.with_alpha(0x16),
            ),
            ghost_pressed: c(
                "ghostButton.off.background.pressed",
                text_primary.with_alpha(0x21),
            ),
            ghost_focus_border: c("ghostButton.off.focusBorder", Color::rgb(0x2A, 0x7D, 0xEB)),
            tab_bg_hovered: c("tab.background.hovered", text_primary.with_alpha(0x14)),
            tab_bg_selected: c("tab.background.selected", text_primary.with_alpha(0x14)),
            tab_bg_selected_focused: c(
                "tab.background.selectedFocused",
                Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x40),
            ),
            tab_border_selected: c("tab.border.selected", text_primary.with_alpha(0x14)),
            tab_border_selected_focused: c(
                "tab.border.selectedFocused",
                Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x80),
            ),
            tab_text: c("tab.text.default", text_primary),
            tab_text_hovered: c("tab.text.hovered", text_primary),
            tab_text_selected: c("tab.text.selectedFocused", Color::rgb(0xFF, 0xFF, 0xFF)),
            tab_close_icon: c("tab.closeIcon.default", text_primary.with_alpha(0x4D)),
            tab_close_icon_hovered: c("tab.closeIcon.hovered", text_primary.with_alpha(0xB2)),
            tab_drag_outline: c("tab.focusOutline.dragAndDrop", Color::rgb(0x2A, 0x7D, 0xEB)),
            list_bg_hovered: c("listItem.background.hovered", text_primary.with_alpha(0x0B)),
            list_bg_selected: c(
                "listItem.background.selected",
                text_primary.with_alpha(0x21),
            ),
            list_bg_focused: c(
                "listItem.background.focused",
                Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x66),
            ),
            list_text: c("listItem.text.default", text_primary),
            list_text_focused: c("listItem.text.focused", text_primary),
            list_text_secondary: c("listItem.text.secondary", text_primary.with_alpha(0x85)),
            tree_focus_border: c("tree.focusBorder", Color::rgb(0x2A, 0x7D, 0xEB)),
            tree_compact_selector: c("tree.compactFolder.selector.default", text_primary),
            tree_compact_selector_focused: c("tree.compactFolder.selector.focused", text_primary),
            editor_text: c("editor.text", text_primary),
            editor_caret: c("editor.caret.background", text_primary),
            current_line: c(
                "editor.currentLine.background.default",
                text_primary.with_alpha(0x1A),
            ),
            current_line_focused: c(
                "editor.currentLine.background.focused",
                Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x33),
            ),
            line_number: c("editor.lineNumber.default", text_primary.with_alpha(0x4D)),
            line_number_current: c("editor.lineNumber.current", text_primary),
            whitespace_indicator: c("editor.whitespaceIndicator", text_primary.with_alpha(0x4D)),
            fold_icon: c(
                "editor.foldIndicator.icon.default",
                Color::rgb(0x7A, 0x7F, 0x86),
            ),
            fold_icon_hovered: c(
                "editor.foldIndicator.icon.hovered",
                Color::rgb(0x7A, 0x7F, 0x86),
            ),
            settings_modified: c("settings.modified.indicator", Color::rgb(0xCD, 0xA2, 0x61)),
            shortcut_overlay_bg: c(
                "toast.background",
                Color::rgb(0xFF, 0xFF, 0xFF).with_alpha(0xB1),
            ),
            shortcut_overlay_text: c("toast.text", Color::rgb(0x09, 0x09, 0x09)),
            tile_bg: c(
                "tileButton.off.background.default",
                text_primary.with_alpha(0x1B),
            ),
            tile_border: c("tileButton.off.border.default", transparent),
            tile_bg_hovered: c(
                "tileButton.off.background.hovered",
                text_primary.with_alpha(0x16),
            ),
            tile_bg_pressed: c(
                "tileButton.off.background.pressed",
                text_primary.with_alpha(0x12),
            ),
            tile_text: c("tileButton.off.text.default", text_primary),
            tile_text_hint: c(
                "tileButton.off.text.hint.default",
                text_primary.with_alpha(0x85),
            ),
            // M8, batch 13: (85, 38, 47) on the island in sRGB (the mac shot
            // through its display profile; the sixth pass read #55262F),
            // `icon.background.red` at 30.5 %.
            breakpoint_hint: c("icon.background.red", Color::rgb(0xE1, 0x46, 0x5E)).opacity(0.305),
            // M8: breakpoints and the execution point.
            breakpoint: c("icon.background.red", Color::rgb(0xE1, 0x46, 0x5E)),
            breakpoint_unverified: c("icon.secondary", Color::rgb(0x7A, 0x7F, 0x86)),
            debug_current_frame: selection_attr("debug.currentFrame")
                .unwrap_or_else(|| to_hsla(Color::rgb(0xD7, 0x32, 0x51).with_alpha(0x33))),
            problems_success_bg: c(
                "problemsWidget.tag.success.background",
                Color::rgb(0x1F, 0x39, 0x2D),
            ),
            problems_success_fg: c(
                "problemsWidget.tag.success.foreground",
                Color::rgb(0x69, 0xB0, 0x90),
            ),
            problems_error_tag_bg: c(
                "problemsWidget.tag.error.background.default",
                Color::rgb(0xB8, 0x2D, 0x46),
            ),
            problems_error_tag_bg_hovered: c(
                "problemsWidget.tag.error.background.hovered",
                Color::rgb(0x92, 0x2C, 0x3B),
            ),
            problems_error_tag_text: c(
                "problemsWidget.tag.error.text.default",
                Color::rgb(0xFF, 0xE9, 0xEA),
            ),
            problems_warning_tag_bg: c(
                "problemsWidget.tag.warning.background.default",
                Color::rgb(0x86, 0x5A, 0x15),
            ),
            problems_warning_tag_text: c(
                "problemsWidget.tag.warning.text.default",
                Color::rgb(0xFC, 0xED, 0xDC),
            ),
            problems_card_error_bg: c(
                "problemsWidget.card.expanded.error.background",
                Color::rgb(0x40, 0x1A, 0x1E),
            ),
            problems_card_error_border: c(
                "problemsWidget.card.expanded.error.border",
                Color::rgb(0x92, 0x2C, 0x3B),
            ),
            problems_card_text: c("problemsWidget.card.text.primary", text_primary),
            problems_card_text_secondary: c(
                "problemsWidget.card.text.secondary",
                text_primary.with_alpha(0x85),
            ),
            problem_error_underline: attr("problem.error")
                .and_then(|a| a.underline)
                .unwrap_or_else(|| to_hsla(Color::rgb(0xEC, 0x5D, 0x6F))),
            problem_error_mark: attr("problem.error")
                .and_then(|a| a.scrollbar_mark)
                .unwrap_or_else(|| to_hsla(Color::rgb(0xE1, 0x46, 0x5E))),
            problem_warning_underline: attr("problem.warning")
                .and_then(|a| a.underline)
                .unwrap_or_else(|| to_hsla(Color::rgb(0xFA, 0xCB, 0x66))),
            problem_warning_mark: attr("problem.warning")
                .and_then(|a| a.scrollbar_mark)
                .unwrap_or_else(|| to_hsla(Color::rgb(0xFA, 0xCB, 0x66))),
            problem_weak_underline: attr("problem.warning.weak")
                .and_then(|a| a.underline)
                .unwrap_or_else(|| to_hsla(Color::rgb(0x7A, 0x7F, 0x86))),
            problem_weak_mark: attr("problem.warning.weak")
                .and_then(|a| a.scrollbar_mark)
                .unwrap_or_else(|| to_hsla(Color::rgb(0x7A, 0x7F, 0x86))),
            problem_info_underline: attr("problem.info")
                .and_then(|a| a.underline)
                .unwrap_or_else(|| to_hsla(Color::rgb(0xA3, 0x66, 0xC4))),
            problem_unused_text: attr("problem.unused")
                .and_then(|a| a.color)
                .unwrap_or_else(|| to_hsla(text_primary.with_alpha(0x9B))),
            problem_deprecated_line: attr("problem.deprecated")
                .and_then(|a| a.underline)
                .unwrap_or_else(|| to_hsla(text_primary)),
            problems_warning_tag_bg_hovered: c(
                "problemsWidget.tag.warning.background.hovered",
                Color::rgb(0xA6, 0x7A, 0x1A),
            ),
            problems_card_warning_bg: c(
                "problemsWidget.card.expanded.warning.background",
                Color::rgb(0x3E, 0x33, 0x14),
            ),
            problems_card_warning_border: c(
                "problemsWidget.card.expanded.warning.border",
                Color::rgb(0xA6, 0x7A, 0x1A),
            ),
            problems_card_weak_bg: c(
                "problemsWidget.card.expanded.weakWarning.background",
                Color::rgb(0x2B, 0x2D, 0x30),
            ),
            problems_card_weak_border: c(
                "problemsWidget.card.expanded.weakWarning.border",
                Color::rgb(0x4E, 0x4E, 0x50),
            ),
            problems_weak_tag_bg: c(
                "problemsWidget.tag.weakWarning.background.default",
                Color::rgb(0x4E, 0x4E, 0x50),
            ),
            problems_weak_tag_text: c(
                "problemsWidget.tag.weakWarning.text.default",
                Color::rgb(0xE0, 0xE1, 0xE4),
            ),
            smart_mode_error: c("smartMode.background.error", Color::rgb(0xE1, 0x46, 0x5E)),
            smart_mode_loading: c(
                "smartMode.border.loading",
                Color::rgb(0x2A, 0x7D, 0xEB).with_alpha(0x40),
            ),
            completion_match_text: c("completion.match.text", Color::rgb(0x8F, 0xBD, 0xFF)),
            completion_match_bg: c("completion.match.background", Color::TRANSPARENT),
            parameter_info_match_text: c("parameterInfo.match.text", Color::rgb(0x8F, 0xBD, 0xFF)),
            // Fleet writes this key as a border (`"border": {"color": …}`).
            rename_current_border: border_attr("editor.rename.current")
                .unwrap_or_else(|| to_hsla(Color::rgb(0x2A, 0x7D, 0xEB))),
            rename_entries_bg: attr("editor.rename.entries")
                .and_then(|a| a.background)
                .unwrap_or_else(|| to_hsla(Color::rgb(0x14, 0x83, 0x5E))),
            rename_postline_bg: c(
                "editor.renamePostline.background",
                Color::rgb(0x18, 0x26, 0x3C),
            ),
            rename_postline_border: c("editor.renamePostline.border", Color::rgb(0x2A, 0x7D, 0xEB)),
            rename_postline_description: c(
                "editor.renamePostline.description.text",
                Color::rgb(0xE0, 0xE1, 0xE4),
            ),
            rename_postline_usages: c(
                "editor.renamePostline.usages.text",
                Color::rgb(0x89, 0x8E, 0x94),
            ),
            snippet_border: to_hsla(
                t.attributes("snippet")
                    .and_then(|a| a.border)
                    .unwrap_or(Color::rgb(0x7A, 0x7F, 0x86)),
            ),
            snippet_selected_border: to_hsla(
                t.attributes("snippet.selected")
                    .and_then(|a| a.border)
                    .unwrap_or(Color::rgb(0x2A, 0x7D, 0xEB)),
            ),
            git_added_text: c("editor.gitDiff.text.added", Color::rgb(0x69, 0xB0, 0x90)),
            git_modified_text: c("editor.gitDiff.text.modified", Color::rgb(0x71, 0xA3, 0xEF)),
            git_deleted_text: c("editor.gitDiff.text.deleted", Color::rgb(0xF8, 0x7C, 0x88)),
            git_conflict_text: c("editor.gitDiff.text.conflict", Color::rgb(0xCD, 0x98, 0x4D)),
            git_added_bg: c(
                "editor.gitDiff.background.added",
                Color::rgb(0x14, 0x83, 0x5E),
            ),
            git_modified_bg: c(
                "editor.gitDiff.background.modified",
                Color::rgb(0x08, 0x70, 0xE4),
            ),
            git_deleted_bg: c(
                "editor.gitDiff.background.deleted",
                Color::rgb(0xD7, 0x32, 0x51),
            ),
            git_blame_bg: c(
                "editor.gitDiff.background.blame",
                Color::rgb(0x9F, 0x68, 0x0C),
            ),
            git_conflict_bg: c(
                "editor.gitDiff.background.conflict",
                Color::rgb(0x9F, 0x68, 0x0C),
            ),
            git_hunk_wash: c(
                "editor.gitDiff.background.added",
                Color::rgb(0x14, 0x83, 0x5E),
            )
            .opacity(0.2),
            diff_added_bg: selection_attr("diff.added")
                .unwrap_or(to_hsla(Color::rgb(0x14, 0x83, 0x5E).with_alpha(0x33))),
            diff_deleted_bg: selection_attr("diff.deleted")
                .unwrap_or(to_hsla(Color::rgb(0xD7, 0x32, 0x51).with_alpha(0x33))),
            diff_modified_bg: selection_attr("diff.modified")
                .unwrap_or(to_hsla(Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x33))),
            diff_added_word: selection_attr("diff.added.word")
                .unwrap_or(to_hsla(Color::rgb(0x14, 0x83, 0x5E).with_alpha(0x80))),
            diff_deleted_word: selection_attr("diff.deleted.word")
                .unwrap_or(to_hsla(Color::rgb(0xD7, 0x32, 0x51).with_alpha(0x80))),
            diff_modified_word: selection_attr("diff.modified.word")
                .unwrap_or(to_hsla(Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x80))),
            diff_conflict_bg: selection_attr("diff.conflict")
                .unwrap_or(to_hsla(Color::rgb(0x9F, 0x68, 0x0C).with_alpha(0x80))),
            diff_conflict_resolved: border_attr("diff.conflict.resolved")
                .unwrap_or(to_hsla(Color::rgb(0x9F, 0x68, 0x0C).with_alpha(0x80))),
            diff_added_resolved: border_attr("diff.added.resolved")
                .unwrap_or(to_hsla(Color::rgb(0x14, 0x83, 0x5E).with_alpha(0x80))),
            diff_deleted_resolved: border_attr("diff.deleted.resolved")
                .unwrap_or(to_hsla(Color::rgb(0xD7, 0x32, 0x51).with_alpha(0x80))),
            diff_modified_resolved: border_attr("diff.modified.resolved")
                .unwrap_or(to_hsla(Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x80))),
            git_branch_tag_border: c("gitBranchTag.local.border", Color::rgb(0x4B, 0x8D, 0xEC)),
            git_branch_tag_text: c("gitBranchTag.local.text", Color::rgb(0x4B, 0x8D, 0xEC)),
            git_branch_tag_remote_border: c(
                "gitBranchTag.remote.border",
                Color::rgb(0xB1, 0x74, 0xD9),
            ),
            git_branch_tag_remote_text: c("gitBranchTag.remote.text", Color::rgb(0xB1, 0x74, 0xD9)),
            terminal_fg: ansi_palette(&t, &ANSI_FOREGROUND),
            terminal_bg: ansi_palette(&t, &ANSI_BACKGROUND),
            scroll_to_bottom: [
                c(
                    "scrollToBottom.gradient1.default",
                    text_primary.with_alpha(0x26),
                ),
                c(
                    "scrollToBottom.gradient2.default",
                    text_primary.with_alpha(0x33),
                ),
            ],
            scroll_to_bottom_hovered: [
                c(
                    "scrollToBottom.gradient1.hovered",
                    text_primary.with_alpha(0x33),
                ),
                c(
                    "scrollToBottom.gradient2.hovered",
                    text_primary.with_alpha(0x4D),
                ),
            ],
            icon_green: c("icon.background.green", Color::rgb(0x16, 0x90, 0x68)),
            icon_blue: c("icon.background.blue", Color::rgb(0x2A, 0x7D, 0xEB)),
            icon_red: c("icon.background.red", Color::rgb(0xE1, 0x46, 0x5E)),
            icon_yellow: c("icon.background.yellow", Color::rgb(0xE5, 0x94, 0x08)),
            fold_bg_hovered: c(
                "editor.foldIndicator.background.hovered",
                text_primary.with_alpha(0x16),
            ),
            folded_mark_bg: c(
                "editor.foldedMark.background",
                text_primary.with_alpha(0x1B),
            ),
            folded_mark_text: c("editor.foldedMark.text", Color::rgb(0x89, 0x8E, 0x94)),
            interline_bg: c("editor.interline.background", Color::rgb(0x25, 0x26, 0x29)),
            interline_text: c(
                "editor.interline.text.default",
                text_primary.with_alpha(0x59),
            ),
            interline_text_hovered: c(
                "editor.interline.text.hovered",
                Color::rgb(0x4B, 0x8D, 0xEC),
            ),
            interline_separator: c("editor.interline.separator", text_primary.with_alpha(0x2C)),
            interline_match_bg: c(
                "editor.interline.match.background",
                Color::rgb(0x6C, 0x4B, 0x18),
            ),
            interline_match_text: c("editor.interline.match.text", text_primary),
            interline_preview_bg: c(
                "editor.interline.preview.background",
                Color::rgb(0x18, 0x19, 0x1B),
            ),
            interline_preview_border: c("editor.interline.preview.border", Color::TRANSPARENT),
            current_line_mark: c("editor.currentLine.scrollbarMark", text_primary),
            selection: selection_attr("editor.selection")
                .unwrap_or_else(|| to_hsla(Color::rgb(0x4C, 0x51, 0x57))),
            selection_focused: selection_attr("editor.selection.focused")
                .unwrap_or_else(|| to_hsla(Color::rgb(0x22, 0x50, 0x90))),
            search_match_bg: c("search.match.background", Color::rgb(0x6C, 0x4B, 0x18)),
            occurrence_bg: selection_attr("identifier.underCaret")
                .unwrap_or_else(|| to_hsla(text_primary.with_alpha(0x21))),
            occurrence_mark: attr("identifier.underCaret")
                .and_then(|a| a.scrollbar_mark)
                .unwrap_or_else(|| to_hsla(text_primary.with_alpha(0x43))),
            indent_guide: attr("editor.indentGuide")
                .and_then(|a| a.color)
                .unwrap_or_else(|| to_hsla(text_primary.with_alpha(0x21))),
            indent_guide_current: attr("editor.indentGuide.current")
                .and_then(|a| a.color)
                .unwrap_or_else(|| to_hsla(text_primary.with_alpha(0x43))),
            search_result_bg: selection_attr("editor.search.results")
                .unwrap_or_else(|| to_hsla(Color::rgb(0x9F, 0x68, 0x0C).with_alpha(0x80))),
            search_result_mark: attr("editor.search.results")
                .and_then(|a| a.scrollbar_mark)
                .unwrap_or_else(|| to_hsla(Color::rgb(0xD4, 0x95, 0x50))),
            brace_match_bg: selection_attr("editor.brace.match")
                .unwrap_or_else(|| to_hsla(Color::rgb(0x2A, 0x52, 0x4F))),
            scrollbar_thumb: c("scrollbar.thumb.default", text_primary.with_alpha(0x26)),
            scrollbar_thumb_hovered: c("scrollbar.thumb.hovered", text_primary.with_alpha(0x33)),
            scrollbar_thumb_pressed: c("scrollbar.thumb.pressed", text_primary.with_alpha(0x4D)),
            scrollbar_track_hovered: c("scrollbar.track.hovered", text_primary.with_alpha(0x1A)),
            status_text: c("statusBar.text.default", text_primary.with_alpha(0x80)),
            popup_bg: c("popup.background", bg_secondary),
            popup_border: c("popup.border", text_primary.with_alpha(0x21)),
            popup_separator: c("popup.separator", text_primary.with_alpha(0x16)),
            popup_text: c("popup.text", text_primary),
            tooltip_bg: c("tooltip.background", Color::rgb(0x32, 0x34, 0x38)),
            tooltip_border: c("tooltip.border", transparent),
            tooltip_text: c("tooltip.text.primary", text_primary),
            tooltip_text_secondary: c("tooltip.text.secondary", text_primary.with_alpha(0x85)),
            shadow_medium: c(
                "shadow.background.medium",
                Color::rgb(0, 0, 0).with_alpha(0xD9),
            ),
            button_primary_bg: c(
                "button.primary.background.default",
                Color::rgb(0x08, 0x70, 0xE4),
            ),
            button_primary_bg_hovered: c(
                "button.primary.background.hovered",
                Color::rgb(0x18, 0x68, 0xCB),
            ),
            button_primary_text: c("button.primary.text.default", Color::rgb(0xFF, 0xFF, 0xFF)),
            button_secondary_bg: c(
                "button.secondary.background.default",
                text_primary.with_alpha(0x21),
            ),
            button_secondary_bg_hovered: c(
                "button.secondary.background.hovered",
                text_primary.with_alpha(0x1C),
            ),
            button_secondary_bg_pressed: c(
                "button.secondary.background.pressed",
                text_primary.with_alpha(0x26),
            ),
            button_secondary_border: c("button.secondary.border.default", transparent),
            button_secondary_border_disabled: c(
                "button.secondary.border.disabled",
                text_primary.with_alpha(0x1C),
            ),
            button_secondary_text_disabled: c(
                "button.secondary.text.disabled",
                text_primary.with_alpha(0x59),
            ),
            button_secondary_text: c("button.secondary.text.default", text_primary),
            button_secondary_text_hint: c(
                "button.secondary.text.hint",
                text_primary.with_alpha(0x85),
            ),
            toggle_on_bg: c(
                "toggleButton.on.background.default",
                Color::rgb(0x08, 0x70, 0xE4),
            ),
            toggle_on_bg_hovered: c(
                "toggleButton.on.background.hovered",
                Color::rgb(0x18, 0x68, 0xCB),
            ),
            toggle_on_border: c("toggleButton.on.border.default", transparent),
            toggle_on_text: c("toggleButton.on.text.default", Color::rgb(0xFF, 0xFF, 0xFF)),
            toggle_on_focus_border: c("toggleButton.on.focusBorder", Color::rgb(0x18, 0x19, 0x1B)),
            toggle_off_bg: c("toggleButton.off.background.default", transparent),
            toggle_off_bg_hovered: c(
                "toggleButton.off.background.hovered",
                text_primary.with_alpha(0x12),
            ),
            toggle_off_bg_pressed: c(
                "toggleButton.off.background.pressed",
                text_primary.with_alpha(0x16),
            ),
            toggle_off_border: c(
                "toggleButton.off.border.default",
                text_primary.with_alpha(0x21),
            ),
            toggle_off_text: c("toggleButton.off.text.default", text_primary),
            toggle_off_text_hovered: c("toggleButton.off.text.hovered", text_primary),
            toggle_off_focus_border: c(
                "toggleButton.off.focusBorder",
                Color::rgb(0x2A, 0x7D, 0xEB),
            ),
            ghost_text: c("ghostButton.off.text.default", text_primary),
            ghost_text_hovered: c("ghostButton.off.text.hovered", text_primary),
            input_bg: c("inputField.background.default", transparent),
            input_bg_hovered: c("inputField.background.hovered", transparent),
            input_border: c("inputField.border.default", text_primary.with_alpha(0x21)),
            input_border_hovered: c("inputField.border.hovered", text_primary.with_alpha(0x43)),
            input_focus_border: c(
                "inputField.focusBorder.default",
                Color::rgb(0x2A, 0x7D, 0xEB),
            ),
            input_focus_outline: c(
                "inputField.focusOutline.default",
                Color::rgb(0x22, 0x42, 0x71),
            ),
            input_text: c("inputField.text.default", text_primary),
            input_hint: c("inputField.hint.default", Color::rgb(0x89, 0x8E, 0x94)),
            input_caret: c("inputField.caret.default", text_primary),
            input_selection: c(
                "inputField.selectionBackground.default",
                Color::rgb(0x22, 0x42, 0x71),
            ),
            search_counter_bg: c("search.counter.background", text_primary.with_alpha(0x2C)),
            smart_mode_enabled: c("smartMode.background.enabled", Color::rgb(0x2A, 0x7D, 0xEB)),
            search_match_text: c("search.match.text", text_primary),
            link: first(&["link.text.default"], Color::rgb(0x4B, 0x8D, 0xEC)),
            link_underline: first(
                &["link.underline", "link.text.default"],
                Color::rgb(0x4B, 0x8D, 0xEC),
            ),
            shortcut_text: c("shortcut.text", text_primary),
            shortcut_bg: c("shortcut.background", text_primary.with_alpha(0x21)),
            notification_bg: c("notification.background.default", bg_secondary),
            notification_bg_unread: c(
                "notification.background.unread",
                text_primary.with_alpha(0x0B),
            ),
            notification_text: c("notification.text.primary", text_primary),
            notification_text_secondary: c(
                "notification.text.secondary",
                text_primary.with_alpha(0x85),
            ),
            notification_separator: c("notification.separator", Color::rgb(0x3E, 0x41, 0x47)),
            toast_bg: c("toast.background", Color::rgb(0x32, 0x34, 0x38)),
            toast_border: c("toast.border", transparent),
            toast_text: c("toast.text", text_primary),
            drag_bg: c(
                "dragAndDrop.background",
                Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x26),
            ),
            drag_border: c("dragAndDrop.border.default", Color::rgb(0x2A, 0x7D, 0xEB)),
            drag_border_highlight: c("dragAndDrop.border.highlight", Color::rgb(0x2A, 0x7D, 0xEB)),
            resize_center_hovered: c(
                "highlight.resize.border.center.hovered",
                Color::rgb(0x08, 0x70, 0xE4).with_alpha(0x4D),
            ),
            resize_center_pressed: c(
                "highlight.resize.border.center.pressed",
                Color::rgb(0x08, 0x70, 0xE4),
            ),
            resize_edge_hovered: c("highlight.resize.border.edge.hovered", transparent),
            button_dangerous_bg: c(
                "button.dangerous.background.default",
                Color::rgb(0xD7, 0x32, 0x51),
            ),
            button_dangerous_bg_hovered: c(
                "button.dangerous.background.hovered",
                Color::rgb(0xC7, 0x2C, 0x49),
            ),
            button_dangerous_text: c(
                "button.dangerous.text.default",
                Color::rgb(0xFF, 0xFF, 0xFF),
            ),
            button_primary_focus_border: c(
                "button.primary.focusBorder",
                Color::rgb(0x18, 0x19, 0x1B),
            ),
            button_primary_focus_outline: c(
                "button.primary.focusOutline",
                Color::rgb(0x08, 0x70, 0xE4),
            ),
            button_secondary_focus_border: c(
                "button.secondary.focusBorder",
                Color::rgb(0x2A, 0x7D, 0xEB),
            ),
            button_secondary_focus_outline: c(
                "button.secondary.focusOutline",
                Color::rgb(0x22, 0x42, 0x71),
            ),
            button_dangerous_focus_border: c(
                "button.dangerous.focusBorder",
                Color::rgb(0x18, 0x19, 0x1B),
            ),
            button_dangerous_focus_outline: c(
                "button.dangerous.focusOutline",
                Color::rgb(0xD7, 0x32, 0x51),
            ),
            popup_close_icon: c("popup.closeIcon.default", text_primary.with_alpha(0x43)),
            dropdown_bg: c("dropdown.background.default", text_primary.with_alpha(0x16)),
            dropdown_border: c("dropdown.border.default", Color::rgb(0x3E, 0x41, 0x47)),
            dropdown_text: c("dropdown.text.default", text_primary),
            checkbox_on_bg: c(
                "checkbox.on.background.default",
                Color::rgb(0x08, 0x70, 0xE4),
            ),
            checkbox_off_bg: c(
                "checkbox.off.background.default",
                text_primary.with_alpha(0x12),
            ),
            checkbox_off_border: c("checkbox.off.border.default", text_primary.with_alpha(0x59)),
            checkbox_icon: c("checkbox.icon.default", Color::rgb(0xFF, 0xFF, 0xFF)),
            checkbox_on_focus_border: c("checkbox.on.focusBorder", Color::rgb(0x18, 0x19, 0x1B)),
            checkbox_on_focus_outline: c("checkbox.on.focusOutline", Color::rgb(0x08, 0x70, 0xE4)),
            popup_goto_bg: first(&["popup.goto.background", "popup.background"], bg_secondary),
            popup_footer_bg: first(
                &["popup.footer.background", "popup.background"],
                bg_secondary,
            ),
            popup_footer_text: c("popup.footer.text", text_primary.with_alpha(0x85)),
            banner: crate::banner::BannerColors::from_theme(&t),
            fixes: crate::editor::problems::FixColors::from_theme(&t),
            vim: VimColors::from_theme(&t, text_primary, text_primary.with_alpha(0x2C)),
            syntax,
        }
        .with_transparent_fallbacks(transparent)
    }

    fn with_transparent_fallbacks(self, _t: Color) -> Theme {
        self
    }

    /// The attribute a highlighter capture paints as, by Fleet key, with the
    /// dotted-name cascade already applied when the theme was loaded.
    pub fn syntax(&self, key: &str) -> Option<&Syntax> {
        if let Some(s) = self.syntax.get(key) {
            return Some(s);
        }
        let mut key = key;
        while let Some((parent, _)) = key.rsplit_once('.') {
            if let Some(s) = self.syntax.get(parent) {
                return Some(s);
            }
            key = parent;
        }
        None
    }
}

/// A line `width` wide (zoomed already) rounded to whole device pixels and
/// at least one: Fleet's 1 px borders are 2 device px at 150 % and 200 %.
pub fn device_line(window: &Window, width: f32) -> Pixels {
    let scale = window.scale_factor();
    px((width * scale).round().max(1.) / scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_theme_loads() {
        for (name, _) in assets::THEMES {
            let theme = Theme::load(&ThemeSource::Bundled(name.to_string()))
                .unwrap_or_else(|e| panic!("{name}: {e:#}"));
            assert_eq!(theme.dark, *name != "light", "{name}");
        }
        let light = Theme::load(&ThemeSource::Bundled("light".into())).unwrap();
        assert_eq!(
            light.island_background,
            to_hsla(Color::rgb(0xFF, 0xFF, 0xFF))
        );
        assert_eq!(
            light.background_primary,
            to_hsla(Color::rgb(0xEE, 0xEF, 0xF0))
        );
    }
}
