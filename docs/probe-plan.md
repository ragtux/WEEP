# Probe plan: how Fleet gets measured, and the harnesses for it

Companion to `docs/roadmap.md` (what to build) and `docs/fleet-probe.md`
(what has been measured so far and where each value came from). This note
is the method: the sources in order of trust, the harnesses to build so a
probe is a command rather than an afternoon, and the batches of
measurements each milestone needs.

## Sources, most trusted first

1. **Fleet's data files.** Themes, keymaps, icons, fonts and the plugin
   `documentation.yaml` files are in the tarball and say exactly what Fleet
   uses. `tools/fleet-probe/inventory.py` extracts them. Found so far:
   - `fleet/themes/{dark,dark_purple,light}.json`: 684 colour keys, 157
     text attribute keys.
   - `fleet/keymap/fleet.json` plus seven presets: 203 bound action ids and
     every chord per platform.
   - 63 `documentation.yaml` files: 385 action ids and 430 settings keys,
     each with a one-line description. This is Fleet's own feature list.
   - `frontend/icons/dark/`: 441 icon names, the map for choosing expui
     equivalents (the SVGs themselves stay out of WEEP).
2. **Fleet's runtime state** in `~/.config/JetBrains/Fleet` and
   `~/.cache/JetBrains/Fleet`.
   - `localStorage/keymap.0.json` is Fleet's *resolved* keymap for this
     machine: 240 trigger → chord entries with Fleet's own key-code spelling
     (`Down[Arrow,Navigation]`, `I[Character,Letter]`) and presentable
     names. It is an oracle for `weep-keymap` (harness E).
   - `log/fleet.log` logs each window's logical size (1280 × 800 default),
     which pins the screenshot scale.
   - `localStorage/recent_ships.2.json` shows the launcher arguments Fleet
     accepts (`--scratch`; the jars also mention `--workspace`, `--wait`).
   - `settings.json` is the probe's control surface: `zoomLevel` and
     `theme` are read on launch.
3. **Fleet's Settings tool.** It shows the default of every one of the 430
   keys; a screenshot series of its pages is the cheapest way to get
   defaults that `documentation.yaml` does not carry (hover delay, caret
   blink, tab limit, scroll sensitivity).
4. **Screenshots** of Fleet on a fixture workspace, measured with
   `rle.py` / `compare.py`. The only source for geometry.
5. **Screen recordings** (`spectacle -R w`, frames via `ffmpeg`) for
   timings: hover delay, caret blink, animations, scroll speed.
6. **Fleet's public documentation** (jetbrains.com/help/fleet) for
   behaviour that only shows behind a dialog or a long interaction.
7. Memory: never. If a value has no source above, it is marked "estimate"
   in `fleet-probe.md` until it has one.

## Machine constraints and synthetic input

Three machines run the probes; the Linux one runs them unattended and is the one to use for
M10's pass (below, "Linux, headless"). On **Windows 11** (3840 × 2160 at 150 %,
Fleet unpacked from the Windows zip) everything is in one script,
`tools/fleet-probe/winprobe.py`, and needs no setup beyond Python with
Pillow: it finds the editor's window by process id, sets the *client* area
to the scene's logical size at the window's DPI, sends keys, text and
pointer events through `SendInput`, and grabs the client area with
`ImageGrab`. `winprobe.py run <scene> fleet|weep <fixture> <out>` is a whole
probe; `winprobe.py attach <scene> fleet <pid> <out>` plays the scene into a
Fleet window the user already has open (Fleet is a single instance, so a
second launch only hands the folder to the first). Fleet on Windows draws its own caption into the toolbar, so the
client area is the full window and the shots of both editors start at the
toolbar's top edge. Two things to know: Fleet's Trust dialog is dismissed
by Escape (Smart Mode stays off), and WEEP must be built with
`CARGO_TARGET_DIR` on a local disk when the repo is on a network share
(`WEEP_EXE` tells the driver where the binary is).

### Linux, headless: `xprobe.py` (built 2026-12-02)

Both editors run on a virtual X display of their own (Xvfb with openbox), so a probe needs no
screen, no permission and no care for the desktop, and several go at once. The whole method:

```sh
cd <repo>                                            # NixOS: the gpui libraries come from nix-shell
nix-shell --run 'cargo build --release -p weep'      # once
S=<your scratch folder>; F=$S/fx/probe-fixture-with-a-deliberately-long-workspace-name
P="python3 tools/fleet-probe/xprobe.py --scratch $S/x --display 81"
python3 tools/fleet-probe/make-fixture.py $F && $P run tools/fleet-probe/scenes/find.json fleet $F $S/out
python3 tools/fleet-probe/make-fixture.py $F && nix-shell --run "$P run tools/fleet-probe/scenes/find.json weep $F $S/out"
nix-shell -p python3Packages.pillow --run "python3 tools/fleet-probe/compare.py \
  tools/fleet-probe/scenes/find.json $S/out/find-fleet-find.png $S/out/find-weep-find.png"
```

- **One display number per run** (`--display N`, never 0 or 1; a lane takes its own numbers and
  its own `--scratch`). Runs on different numbers go at once, two Fleets included: each
  display has its own Fleet home, and Fleet is a single instance per home only. A run takes
  about 15 s for WEEP and 25 s for Fleet plus the scene's waits.
- **Scale 2, zoom 1.0.** The window is the scene's `size` in logical pixels at
  `--scale` device pixels each (default 2: 2560 x 1600 for 1280 x 800), so an edge reads to
  half a logical pixel as on the Mac's Retina shots, without Fleet's `zoomLevel` 2.0 (which
  earlier Linux passes used, and which halves what fits in the window and leaves `zoomLevel`
  no longer free for a scene to set). The scale goes to WEEP as `GPUI_X11_SCALE_FACTOR` and
  to Fleet's JVM as `-Dsun.java2d.uiScale`; neither takes it from the display (`Xft.dpi` set
  with `xrdb` did nothing on Xvfb). Software rendering on both sides: WEEP through lavapipe,
  Fleet through Skia's raster backend (its OpenGL one fails on Xvfb and it falls back by
  itself; the log shows one `RenderException` per window).
- **The fixture is made anew before every run**: WEEP's rust-analyzer and a trusted Fleet's
  leave `target/` and `Cargo.lock` in it, which then show in the other editor's tree.
- **Fleet's profile.** Fleet runs inside bubblewrap with a scratch folder mounted over the
  home and over `XDG_RUNTIME_DIR`, in its own pid namespace and (unless `--online`) a network
  namespace with loopback only. So nothing reaches the real `~/.config/JetBrains`,
  `~/.cache/JetBrains`, `~/.java` or `~/.cargo` (all four turn up in the scratch home
  instead), stopping the run stops every process Fleet started, and Fleet neither downloads
  nor sends its automatic exception reports. Fleet works without the network: the log has
  only a failed fetch of `JetBrainsResourceMapping.json`.
- **What Fleet needs from the real profile**, copied read-only on a display's first run
  (450 MB, kept between runs in `<scratch>/d<N>/fleet-home/.cache`): `language_server/`
  (the bundled rust-analyzer 2025-01-28, which is Smart Mode for Rust), `download-api/`
  (the same as archives, the terminal's shell integration, the embedded browser) and
  `fleet-jcef-*`. And one config file, made new for every run with the rest of the config
  folder: `localStorage/license-agreement-submission.0.json`, the user's own acceptance.
  Without it Fleet opens on "Choose Your Region" and the licence agreement, which a probe
  does not answer (`XPROBE_VIRGIN=1` shows that first start). No login is asked for.
  What is not on the disk is gone: `fleet-backend-252.16528` (the IntelliJ backend behind
  Smart Mode for Kotlin, Java and the other backend languages) answers 403 from
  plugins.jetbrains.com in the user's own log and was never downloaded.
- **Trust and Smart Mode.** A new profile shows "Trust and Open Folder in Smart Mode?" on
  the workspace. The scenes press Escape (Preview: Smart Mode off). With `--trust` the driver
  writes what "Trust and Open" would (the folder in `localStorage/trusted/`, under a host id
  it also writes), no dialog shows and **Smart Mode for Rust comes up**: the lightning turns
  blue, code vision, inlay hints, run icons and diagnostics show, rust-analyzer reports
  `health: ok`. It is quiet only 40 s after the window (it indexes the standard library), so
  a Smart Mode scene waits that long before its first shot. Two things the driver does for
  it: `RUST_SRC_PATH` from the `rust-analyzer` wrapper on PATH (a nixpkgs rustc has no
  `rust-src`; without it Fleet's toast says "can't load standard library"), and
  `rust-analyzer.procMacro.enable: false` in the workspace's `.fleet/settings.json` for the
  run, as `macprobe.py` (so Fleet counts no derived implementations in its code vision where
  WEEP, with the toolchain's own rust-analyzer, does).
- **Fleet on Linux is not Fleet on Windows in two places** the comparisons will meet: its
  toolbar ends in three window buttons (minimise, maximise, close), which
  moves the toolbar's right icons left, and the island's right edge sits 8 px from the
  window's, where Windows measured 6 (WEEP has 6). The window also has a 1 device px border.
- **Chords** are sent as the scene writes them: Fleet's keymap has the same chord on Windows
  and Linux for every action WEEP binds (`git/revert` alone is bound on Windows only; the
  driver says so when a scene sends it). `steps.fleet_linux` / `steps.weep_linux` override.
- **Function keys** go by keycode: asked for the keysym `F2`, xdotool held Alt for it on
  these displays (the server's keymap carries a VT switch on the key's upper levels), so
  both editors got Alt+F2 and did nothing. `xprobe.py` now sends F1 to F12 as evdev
  keycodes, with the chord's own modifiers. Fleet's Goto and Actions lists need 1.5 to 3 s after typing before
  Enter, and its Jump to card a second (Enter sooner reads the old value and the card
  keeps "doesn't match…").
- **`--hide cargo,rustc`** gives the editor a PATH without those programs (one folder of
  links to the rest). Fleet's rust-analyzer is its own copy in the scratch home's cache.
- **Step by step**, for finding a scene's coordinates: `$P open fleet $F`, then `$P key
  ctrl+k`, `$P type main.rs`, `$P move 640 400`, `$P click`, `$P shot $S/out/look.png`
  (read the png; logical px = device px / 2), `$P close`. Always `close`: it stops the
  editor and the display. A stand-in `xdg-open` records in `<scratch>/d<N>/xdg-open.log`;
  each program's output is in `<scratch>/d<N>/{fleet,weep,xvfb,openbox}.log`, Fleet's own log
  in `fleet-home/.cache/JetBrains/Fleet/log/fleet.log`.
- **Nothing opens outside.** gpui's `open_url` runs `xdg-open`, then the `open` crate's
  fallbacks `gio open`, `gnome-open`, `kde-open6`, `kde-open5`, `kde-open`, and only when all
  fail the desktop portal over D-Bus. Every one of the six gets a recording stand-in first on
  PATH (`<scratch>/d<N>/xdg-open.log`, the program's name before the arguments for all but
  `xdg-open`); a WEEP run also gets a runtime folder of its own (`d<N>/weep-run` as
  `XDG_RUNTIME_DIR`, as Fleet's sandbox has) and `DBUS_SESSION_BUS_ADDRESS` naming a socket
  that does not exist, so no session bus is reachable. `XPROBE_BUS=<address>` gives WEEP a
  session bus the caller started for the run in place of the missing one (a `dbus-daemon` with
  a config of its own and `gnome-keyring-daemon --unlock --components=secrets` on it, both
  with scratch `HOME`, `XDG_DATA_HOME` and `XDG_RUNTIME_DIR`, show the keyring; `secret-tool`
  on the same bus reads it); the user's own bus is refused. `HOME` itself is the real one in
  every run, so what a program finds through it is the user's: WEEP's DuckDB loaded an
  extension installed under the real `~/.duckdb` (2026-12-06, nothing written); type no
  `INSTALL` in a probe. `XPROBE_NO_OPENER=1` (for every step of
  the run, not only `open`) leaves the stand-ins out and hides the system's six. Checked
  2026-12-02 (editor-gaps lane): with no opener a link click in the Markdown preview left WEEP
  with no child process and no socket but its two to the X server, nothing in the log; before
  the six were covered, the same click with `xdg-open` alone hidden reached `gio`/`kde-open`,
  which started the user's Chrome on the real profile (it aborted at once on its profile lock:
  "Failed to create a ProcessSingleton for your profile directory"); so never hide `xdg-open`
  by hand with `--hide`, use `XPROBE_NO_OPENER`.
- **A click is a press, 100 ms and a release** (`XPROBE_CLICK_HOLD_MS`): gpui's
  `InteractiveText` (the Markdown preview's links) drops a click whose press and release land in
  one frame, as xdotool's own `click` does. A double click is still xdotool's. The `editor`,
  `find`, `rings` and `tabs` scenes ran through on WEEP with it.
- First results (2026-12-02, `editor` and `find` on both): every frame edge of `editor`
  (toolbar, islands, tab row, tree rows, current line, status bar) within 1 px and all five
  colour samples equal; off are the two scans that run through text (`tab row`, `root row`:
  glyph gaps count as runs at scale 2), Fleet's lightning under the x=1000 column and the
  2 px of the right margin. `find`: the same state in all five shots; Fleet's field sits those
  2 px left, and its focused field has a halo (`#224271`, 86 to 89 and 116 to 118 down x=1000)
  that WEEP's does not show.

### KDE on the desktop (superseded by the above; kept for the record)

On **KDE Plasma 6.6 on Wayland**, NVIDIA, no `xdotool`, `ydotool` or `wtype`
installed, three routes to drive the windows exist (checked 2026-11-01):

- **KWin scripting over D-Bus** works now from the sandbox: `qdbus
  org.kde.KWin /Scripting loadScript <file.js>` then `run`, and the script
  can list windows (`workspace.windowList()`, Fleet is `resourceClass
  "jetbrains-fleet"`), set `frameGeometry`, activate and close them. Output
  via `print()` lands in `journalctl --user`. This replaces cropping and
  gives both editors the same window size and position.
- **ydotool** (uinput): `/dev/uinput` exists and the module is loaded, but
  the user has no access. NixOS needs `programs.ydotool.enable = true;`,
  the user in the `ydotool` group, a rebuild and a re-login. Then
  `ydotool key`, `ydotool mousemove -a`, `ydotool click` drive any
  compositor with no dialogs. Recommended route.
- **xdg-desktop-portal RemoteDesktop** (KDE backend, version 2, keyboard
  and pointer and touch) is available without any system change. It needs
  a D-Bus client that handles the request signals (no Python D-Bus module
  is installed; a small Rust tool on `ashpd` would do), shows one
  permission dialog that a restore token then skips, and absolute pointer
  motion also needs a ScreenCast stream. Fallback if the rebuild is
  unwanted.

Other constraints:

- Screenshots: `spectacle -b -n -a -e -S -o out.png` captures the active
  window without decoration or shadow (to verify on the first run; the M0
  batch used full-screen shots and cropped). `-d <ms>` delays.
- Fleet runs at the user's zoom 2.0 on a 1.38-scale display, so 2.76 device
  px per logical px. WEEP must run at the same zoom for pixel comparison
  (M1 adds `--zoom`).
- The shell sandbox cannot see GUI processes; windows are closed through
  the KWin script (`window.closeWindow()`) or the editor's own close chord.
- Until synthetic input is set up, interaction probes are semi-manual: the
  harness prints the step, the user performs it, the harness shoots on a
  delay. Roughly 70 such steps across the twelve batches, most of them in
  the Settings tool (batch 8) and editor states (batch 5); batch 1 needs
  none.

## Harnesses

Each is a script under `tools/fleet-probe/` unless noted. Build them in this
order; A–D unblock M1, E and F are an afternoon each and pay off at once.
Status (2026-11-02): A, B, D and H exist for Windows (`make-fixture.py`,
`winprobe.py`, `compare.py`, with scenes `editor`, `light`, `panels`,
`splitters`, `tabs`, `settings-live`, `splits`, `surface`, `surface2`, and
the M2 scenes `find`, `find-tab`, `fold` and `wrap` (compared on the Mac, fifteenth to seventeenth passes), the M5 scenes `terminal` and `terminal2` (compared, eleventh pass), the M6 scene `run` (compared, twelfth pass), the M7 scene `smart` (WEEP's side only, thirteenth pass) and the M3 scenes `goto` and `popups`
shot on both editors on 2026-11-02, their `compare.py` pass still to run); C's in-app probe
mode, E, F's lint and the KDE launchers are still to do. B's settings override is the scene's
`fleet_settings` object (written to Fleet's `settings.json` for the run and
restored after); a WEEP launch gets a fresh `WEEP_CONFIG_DIR` so no layout or
setting carries over between runs, and the `weep-settings` step rewrites that
file mid-scene for live-reload probes.

**The driver only ever runs in the foreground.** It sends keys and clicks
with `SendInput`, which go to whatever window is in front; it refuses to send
when the launched editor does not hold the foreground, but a run started in
the background still types into the terminal that started it before the
guard can tell. Start a run, let it take the screen, and read the shots after.

### A. Fixture workspace: `make-fixture.py <dir>`

A generated, deterministic folder both editors open, so the same names and
content sit on both sides of a comparison.

- A root with a long name (truncation), a single-child chain
  (`outer/middle/inner/` for compact folders), three levels of nesting, a
  dotfile (hidden-files toggle), one file per supported language, a 1000-line
  file (scrollbar, line-number width), a 300-column line (horizontal
  scroll, soft wrap), a file with tabs, CRLF and non-ASCII, an empty file, a
  2 MB file (big-file threshold), a `.editorconfig`, a `.fleet/run.json`.
- `git init` with one commit, then a modified, an added, a renamed and an
  untracked file, so git colours and gutter marks have something to show.
- Generated, not committed (the `.git` and the big file would be noise).

### B. Fleet launcher: `probe-fleet.sh <scene> [zoom] [theme]` (Windows: `winprobe.py run <scene> fleet`)

Backs up `~/.config/JetBrains/Fleet/settings.json`, writes the wanted
`zoomLevel` and `theme`, launches
`/nix/store/*-jetbrains-fleet-*/bin/jetbrains-fleet <fixture>`, prints the
scene's manual steps (which file to open, which panel to show), then
captures `out/<scene>-fleet-z<zoom>-<theme>.png` after a delay and restores
settings. The fixture lives under the trusted root `~/bstore2/raga/repos`
so the Smart Mode dialog does not appear.

### C. WEEP probe mode: `weep --probe <scene.json>` (in the app)

WEEP does not need screenshot code of its own; it needs to reach the same
state as Fleet without a mouse. Add to `crates/weep/src/main.rs`:

- `--window-size 1280x800`, `--zoom 2.0`, `--theme` (exists).
- `--probe <scene.json>`: after the first frame, dispatch the listed
  actions and arguments in order (`open fixture/src/main.rs`,
  `goto/line 42`, `toggle-bottom-panel`, `select 10:4-12:9`, `focus files`),
  then stay open for the external screenshot. Actions are the Fleet ids
  already mapped in `keymap.rs`, so a scene file reads the same for both
  editors. Optional `--exit-after <ms>` for unattended runs.
- `probe-weep.sh <scene>` wraps it: `nix-shell --run 'cargo run --release -p
  weep -- --probe scenes/<scene>.json <fixture>'`, then the same `spectacle`
  call as B.

### D. Comparison: `compare.py <scene> <fleet.png> <weep.png>` (built)

- A scene file (`scenes/<name>.json`) lists the driver steps per editor
  (`steps.fleet`, `steps.weep`, in `winprobe.py`'s vocabulary), extra
  launch arguments (`weep_args`, with `{workspace}` expanded), and **scan
  lines**: columns and rows to run-length encode, each with a name and the
  edges expected along it (toolbar bottom, island top, first tab, status
  bar top). This generalises `rle.py`.
- Output: a table per scan line (edge name, Fleet px, WEEP px, both in
  logical px, delta), a side-by-side image with the scan lines drawn
  (`--diff`), and a non-zero exit if any delta exceeds the tolerance (1
  logical px by default). `--markdown` prints rows in the format of
  `fleet-probe.md`'s table so a passing probe can be pasted into the record.
  Runs shorter than `--min-run` (2 logical px) are skipped, so glyph stems
  do not count as edges; scan lines should still be placed through fills
  and borders rather than through text.
- Colour checks: for named sample points, read the pixel on both sides and
  the theme key it should equal; this catches a wash or a border drawn from
  the wrong key.

### E. Keymap oracle: test in `weep-keymap`

Resolve `fleet.json` for `linux` with `weep-keymap`, load
`~/.config/JetBrains/Fleet/localStorage/keymap.0.json`, and assert the
trigger → chord table matches (translating Fleet's `keyCode` spelling to
gpui's). Ignored when the file is absent so CI stays green; run locally it
proves platform resolution, chord precedence and key naming against Fleet's
own output. Also yields the key-code vocabulary for `weep-keymap`'s
keystroke spelling.

### F. Coverage and lint

- `coverage.py` (exists): actions, colour keys, text attributes and settings
  keys WEEP references versus Fleet's lists; `-v` prints what is missing.
- `lint-colors.sh`: fails if `crates/weep/src` contains a literal colour
  (`rgb(0x`, `rgba(0x`, `hsla(`, `#` + hex) outside `theme.rs`'s fallback
  table, so every painted colour traces to a Fleet key.
- `icon-map.json`: Fleet icon name → WEEP asset path, maintained by hand;
  a check lists Fleet icons the roadmap's current milestone needs that have
  no mapping.

### H. Input driver: `winprobe.py` (Windows, built), `macprobe.py` (macOS, built), `xprobe.py` (Linux, built)

On Linux `xprobe.py` plays the same scene files on a virtual display ("Linux, headless"
above): `xdotool` for keys, text and the pointer (XTEST, on the run's own display), `import`
for shots, the same steps (`key`, `type`, `move`, `click`, `drag`, `hover`, `wheel`,
`mousedown`, `mouseup`, `keyheld`, `wait`, `shot`, `pixel`, `maximize`, `restore`, `weep-settings`), `run`
for a scene and `open` / one step / `close` from a shell. The KDE route below was never built.
A key pressed while `mousedown` holds a button is `keyheld`, never `key`: `key` goes through
`xdotool key --clearmodifiers`, which counts a held button as a modifier, so it releases the
button, sends the key and presses the button again. Escape in a drag sent with `key` is a drop
followed by Escape (found on 2026-12-05: Fleet's "Escape in a tool tab's drag commits the drop"
was this, not Fleet).

On Windows one script does the window placement and the input, with the
same step vocabulary the scene files use (`key`, `type`, `move`, `click`,
`drag`, `hover`, `wait`, `shot`, `pixel`), one command per step from a
shell or the whole scene with `run`. On KDE:

`kwin.js` helpers loaded through `qdbus`: find the Fleet or WEEP window by
resource class, move it to a fixed position and size (1280 × 800 logical),
activate it, close it. `drive.sh` wraps `ydotool` with a tiny step
vocabulary shared with scene files: `key ctrl+shift+f`, `type "query"`,
`move x y` (window-relative logical coordinates, converted with the scale
read from KWin), `click`, `drag x1 y1 x2 y2`, `hover x y ms`, `wait ms`,
`shot name`, plus `mousedown` / `mouseup` for a shot mid-drag and `maximize`
/ `restore`. With this every batch below runs unattended; a scene becomes
one JSON file executed against Fleet (through the driver) and against WEEP
(through `--probe`, or the same driver for mouse-only states).

### G. Timing probes: `record-fleet.sh <scene>`

`spectacle -R w` records the Fleet window; `ffmpeg -vf
"select=gt(scene\,0.001),showinfo"` lists frames where pixels changed, and
the gaps between them give hover delay, blink period and animation length.
Semi-manual like B. Used for the few values the Settings tool does not
show.

## Probe batches, in roadmap order

Each batch produces rows in `fleet-probe.md`, constants in
`theme.rs::metrics`, and a scene file. Values marked "estimate" in
`fleet-probe.md` are the first targets.

| # | Batch | For | What to measure |
| --- | --- | --- | --- |
| 1 | Zoom and light | M1 | Repeat the M0 table at zoom 1.0 to confirm linear scaling; light theme shot of the same scene; window at 1280 × 800 and maximised. |
| 2 | Panels | M1 | Default left panel width (currently 300, estimate), splitter width and hit zone, minimum sizes, bottom and right panel default sizes, panel tab row with Files · Search · Git · History and the `+`, tab padding and gap, island shadow and border. |
| 3 | Editor tabs | M1 | Tab padding, icon gap, close-button geometry and hover, modified dot, selected and hover colours, radius, overflow behaviour, preview tab styling, drag feedback. |
| 4 | Tree | M1/M3 | Second and third level indent (16, estimate), chevron box, row radius (4, estimate), hover vs selected vs focused vs unfocused colours, compact folder slash, file icon size and gap, git status colours per state, hidden files. |
| 5 | Editor surface | M2 | Caret width and blink, selection corners, occurrence highlight, bracket match box, find bar height and field geometry, toggle buttons, soft-wrap indicator, indent guides, folding gutter and markers, line-status marks, scrollbar marks, sticky lines, whitespace glyphs, `editor.guides` line. |
| 6 | Goto panel | M3 | Size, position, field, list item height, icon column, shortcut hints, preview split, empty state. |
| 7 | Popups | M3 | Context menu item height, padding, separators, shortcut column, submenu arrow; main menu; tooltip padding and delay; notifications, toasts, banners; confirm dialog layout and buttons. |
| 8 | Settings tool | M3 | Page layout, search field, section headers, `tileButton`, `checkbox`, `combobox`, `dropdown`, every `button` variant and state, `pillButton`, `link`; and read every default value off the pages. |
| 9 | Terminal | M5 | Padding, font metrics, caret, tab title, scroll-to-bottom button, selection colour. | Scenes: `scenes/terminal.json`, `scenes/terminal2.json`, run on both editors 2026-11-02 (eleventh pass). |
| 10 | Git and diff | M4 | Changes list rows, commit field, history table, blame column, diff colours and gutter, side-by-side split, 3-way view. | Scenes: `scenes/git*.json`, run on Fleet 2026-11-02 (ninth pass). |
| 11 | Run and problems | M6 | Run gutter icons, run popup, build output tool, problems widget colours and layout, file status badge states. | Scene: `scenes/run.json`, run on both editors 2026-11-02 (twelfth pass). |
| 12 | Smart Mode | M7 | Completion popup rows and documentation pane, parameter info, quick-fix menu, code vision line, lightning states. | Scene: `scenes/smart.json`, run on WEEP and played into the open Fleet with `attach` 2026-11-03 (thirteenth pass: the lightning, the completion popup, the documentation pane, the parameter card and the Smart Mode card measured; the declaration, usages and diagnostics shots still to catch after the Jump-to prompt derailed the run). |
| 13 | Debugger | M8 | Gutter breakpoint (enabled, disabled, hovered), the execution line, the Debug tool's frames, variables (one expanded) and watches, the Debugger Console's output and an evaluated expression, the Breakpoints tool, the floating debug panel and its tooltips, quick evaluate and the value on hover, the attach dialog. | Scene: `scenes/debug.json` (written 2026-11-04, not run yet: its coordinates are estimates to correct from the first shots; the fixture's `misc/debuggee.rs` and its `debug fixture` cargo row are what it stops in). |

## Probing the IDEs (phase 2)

Phase 2 of the roadmap takes features from the other JetBrains IDEs. They
are probed for what a feature does, never for how it looks: WEEP's looks
stay Fleet's (the roadmap's rule 6). The method is the RustRover probe's
(`../rust-rover-probe/`, its `reports/00-synthesis.md` and
`live/README.md`), made general.

- **Where.** Outside this repo: `../jetbrains-probe/<ide>/`, and
  `../jetbrains-probe/platform/` for what they share, each laid out as the
  RustRover one: `reports/`, `raw/`, `scripts/`, `live/`, `help/`. The
  installs are Toolbox's (`~/.local/share/JetBrains/Toolbox/apps/<ide>`).
  JetBrains' help pages and screenshots of the IDEs are their copyrighted
  material: read them there, copy no text or image into this repo.
- **Clean room.** As for RustRover: descriptors, message bundles, keymaps,
  schemes, shipped scripts and config files are read; no class file is.
- **Step 0, the platform diff.** Before any one IDE: what the installs
  share. Done 2026-12-02 as a static pass over ten installs (eight on
  build 263): every XML descriptor in every jar, compared id by id for
  plugins, tool windows, actions and groups, status bar items, settings
  pages, run configuration and breakpoint types, Search Everywhere,
  languages, inspections, and the servers and adapters the IDEs plug into
  the platform's own LSP and DAP clients. Each id is "in all eight", "in
  most", "in some" or "one IDE's own". The report is
  `../jetbrains-probe/platform/reports/00-platform-diff.md`, the tables
  `raw/diff-*.tsv`, and `scripts/extract.py` then `diff.py` regenerate
  them (run again when PhpStorm or RubyMine is installed). What all share
  is the common layer's task list (M12); what one has alone is its pack's
  rung 6. Left of step 0: ids are not yet matched to their labels, what
  is registered in code (the Run, Debug, Find, Services and Build tool
  windows, the main toolbar, menu contents, every default) needs the live
  pass, and the platform's 1,276 common actions are not yet held against
  Fleet's ids and WEEP's own.
- **Static pass, then live pass**, per IDE. Live on a hidden virtual display
  with a scratch profile, never the user's desktop or profile; `strace` for
  the command lines the IDE starts. Where the two disagree the live pass
  wins. Each claim is tagged read, observed, inferred or recalled.
- **The report sorts by cost to WEEP**, not by the IDE's menus: tier 1 is
  presentation over data WEEP's server, adapter or the language's tools
  already give, tier 2 is native work that stands alone, tier 3 needs the
  IDE's engine and is out.
- **Then the open side is checked on this machine**: that the server has the
  request, the adapter the capability, the test runner the output, in the
  versions installed. The probe's columns about them are general knowledge
  until then.
- **Fleet first.** For each feature the probe turns up, look in
  `tools/fleet-probe/out/actions.txt` and `settings.txt` before naming
  anything: Fleet 1.48 has ids and keys for several languages WEEP has not
  reached.

## What the probes cannot settle

Behaviour that depends on Fleet's backend (semantic colours, completion
ranking), on JetBrains services, or on interactions that need a mouse the
harness cannot drive. For those, the order is: Fleet documentation, then
the Settings tool's description text, then a stated assumption in
`fleet-probe.md`.
