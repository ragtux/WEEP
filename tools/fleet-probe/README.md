# fleet-probe

The scripts that read Fleet's values, so a measurement can be redone when
Fleet moves. What they found on 2026-11-01 is written up in
`docs/fleet-probe.md`.

| Script | What it does |
| --- | --- |
| `extract-themes.py <Fleet dir or tar.gz> <out>` | pulls `fleet/themes/*.json` out of the distribution's jars and writes a `.resolved.json` beside each with palette names replaced by hex |
| `make-weep-themes.py <out> crates/weep/assets/themes` | writes WEEP's bundled themes (the subset of keys WEEP paints from) from those resolved files |
| `inventory.py <Fleet dir or tar.gz> <out>` | writes Fleet's own name lists (bound and documented action ids, settings keys, theme keys, icon names, plugin groups) and copies of its keymap presets and themes into `<out>` (`tools/fleet-probe/out/` is gitignored for this) |
| `coverage.py <out> [-v]` | reports how many of those actions, colour keys, text attributes and settings keys WEEP references; `-v` lists the missing ones |
| `rle.py <image> <geometry> [min-run]` | run-length encodes one row or column of a screenshot (`1x1120+20+0` is a column at x=20), which is how the first layout pass was measured |
| `make-fixture.py <dir>` | generates the deterministic fixture workspace both editors open (one file per grammar, a 1000-line file, a 300-column line, compact-folder chain, dotfiles, a 2 MB file, a git history with modified, added, renamed and untracked files) |
| `make-conflicts.py merge\|rebase\|branch\|hunks <dir>` | the git fixtures of the M10 git pass (not `make-fixture.py`'s): a merge stopped on UU, AA, DU and UD files, a stopped rebase, branches, or one commit ahead with three unstaged changes; each with a local bare origin beside it (`<dir>-origin.git`) and the identity in the repository's own config |
| `fixture-tests.py <dir>` | adds to a fixture what the run-icon and code-vision probes need (a library with a doctest, a trait with two impls, tests, a bench; rust-analyzer's reference lenses on) |
| `winprobe.py <command> ...` | Windows driver: launches Fleet or WEEP, places the client area at a logical size, sends keys, text and pointer events, grabs the client area; `run <scene> fleet|weep <fixture> <out>` plays a scene file unattended; `attach <scene> fleet <pid> <out>` plays it into a Fleet window that is already open (Fleet is a single instance, so `run` cannot start a second one) ||weep <fixture> <out>` plays a scene file unattended |
| `macprobe.py run <scene> fleet\|weep <fixture> <out>` | the macOS driver: plays the same scene files through `macinput.swift` (CGEvent keys and pointer, Accessibility window placement; compiled on first use), the scene's Windows chords sent as Fleet's mac ones through the keymap, shots with `screencapture` by window; needs Accessibility permission for the terminal, and quits the Fleet it launched after each run |
| `xprobe.py [--display N] [--scale S] [--scratch DIR] [--trust] [--online] run <scene> fleet\|weep <fixture> <out>` | the Linux driver, unattended and headless: each run on its own Xvfb display with openbox, `xdotool` for input, ImageMagick's `import` for shots, both editors at scale 2 (2560 x 1600 shots of a 1280 x 800 window); Fleet inside bubblewrap with a scratch home over the real one and no network, seeded read-only from the user's Fleet cache; `--trust` brings Fleet up in Smart Mode; `--fleet-settings FILE` gives `open` Fleet's user settings; runs on different display numbers go at once; `open` / `key` / `type` / `move` / `click` / `shot` / `close` drive one step at a time |
| `compare.py <scene> <fleet.png> <weep.png> [--diff out.png] [--markdown]` | run-length encodes the scene's scan lines on both shots, pairs the edges and prints the deltas in logical px; exit 1 when one is off by more than the tolerance |
| `xsample.py <display> <libX11.so.6> <tools.path> <secs> "x,y;..." [t,move,x,y \| t,down \| t,up \| t,wheel,4\|5 ...]` | timing on a display `xprobe.py open` left up: the colours at a few screen pixels read through Xlib thousands of times a second, a line at each change, with the pointer moved, pressed or wheeled at given seconds. For fades, delays and how long something lingers (`docs/fleet-probe.md`, "The scrollbar under the pointer") |
| `quiet.py [--weep EXE[,EXE2]] [--fleet-shots DIR] [--compare-only] <out>` | the quiet test of a phase 2 milestone (`docs/roadmap.md`): every scene with WEEP steps played through `xprobe.py` on fresh fixtures, each program WEEP starts recorded (under `strace -f -e trace=execve` when strace is on PATH), each shot compared with Fleet's by `compare.py`; with two binaries both play side by side and the report says where they differ (verdict, pixels, programs). Run inside the repo's nix-shell plus `nix-shell -p python3Packages.pillow strace` |
| `scenes/*.json` | one file per scene: window size, driver steps per editor, scan lines and colour samples. `editor` is the M0 reference scene; `light`, `panels`, `splitters` and `tabs` are M1's batches 1–3; `surface` and `surface2` are M2's batch 5, `find`, `fold` and `wrap` the M2 surfaces built after it; `goto` and `popups` are M3's batches 6 and 7, `settings` its batch 8, `dialogs` the notifications, rename and delete popups, `leftovers` what M3 still needed from Fleet (the modified-value mark, the auto save values, the shortcut overlay, the History tool), `git`, `git2`, `git3` and `git4` are M4's batch 10 (each later one a correction of the one before; `docs/fleet-probe.md`, ninth pass, says which shots came from which); `gutter` measures the gutter per `editor.fontSize` (run once per size); `smart` is M7's batch 12 (repaired in the M10 pass: it needs `xprobe.py --trust` on Fleet, waits for the servers, and has `weep_linux` steps for the lightning's place); `debug` is M8's batch 13 (written, not run yet); `caret-outline`, `caret-thin`, `find-selection`, `terminal-linux`, `rings` (every field's focus ring) and `scroll` (Page Down and Up and the caret's margins, on two files) are M10's (Linux: the Outline and VerticalThin carets and the smooth caret, the find bar on a multi-line selection, and the terminal with a POSIX shell: Fleet's empty editor, the search bar, one wheel notch, the tab's tooltip, the `+` chooser); `confirm`, `toast` and `search-tool` are the M10 workbench lane's (the folder Delete dialog and the empty Notifications popup; an error toast, hovered, and the popup holding it, Fleet's run with `--trust` and a `RUST_SRC_PATH` that does not exist; the panel's Search tool and Goto's typed prefixes); `hunks` is the M10 git pass (the Changed Files card's per-change checkbox and the push dialog, on `make-conflicts.py hunks`); `problems-forms` is the M10 problems-forms lane's (the problems widget's sort menu and expanded card, the quick fixes popup with its preview, the hover card; Fleet with `--trust` on the fixture with an error appended to `src/main.rs`); `settings-live` and `splits` (WEEP only) change the settings file mid-run and show one document in two splits. A scene's `fleet_settings` is written to Fleet's `settings.json` for the run; `weep_args` are extra WEEP arguments with `{workspace}` expanded |

A probe on Windows, start to finish (Python with Pillow; Fleet found through `FLEET_HOME` or `~/Downloads/Fleet-*`, WEEP through `WEEP_EXE`):

```
python make-fixture.py ~/weep-probe/probe-fixture-with-a-deliberately-long-workspace-name
python winprobe.py run scenes/editor.json fleet ~/weep-probe/probe-fixture-... ~/weep-probe/out
python winprobe.py run scenes/editor.json weep   ~/weep-probe/probe-fixture-... ~/weep-probe/out
python compare.py scenes/editor.json ~/weep-probe/out/editor-fleet-editor.png ~/weep-probe/out/editor-weep-editor.png --diff ~/weep-probe/out/editor-diff.png
```

A probe on Linux, start to finish, with no screen (NixOS; `docs/probe-plan.md`, "Linux, headless", has the rules and what Fleet needs):

```
S=<scratch>; F=$S/fx/probe-fixture-with-a-deliberately-long-workspace-name; P="python3 xprobe.py --scratch $S/x --display 81"
python3 make-fixture.py $F && $P run scenes/editor.json fleet $F $S/out
python3 make-fixture.py $F && nix-shell ../../shell.nix --run "$P run scenes/editor.json weep $F $S/out"
nix-shell -p python3Packages.pillow --run "python3 compare.py scenes/editor.json $S/out/editor-fleet-editor.png $S/out/editor-weep-editor.png"
```

On Windows, run the driver in the foreground only: its synthetic input goes to the window in front, and a run started in the background types into the terminal instead. Each WEEP launch gets a fresh `WEEP_CONFIG_DIR` under `%LOCALAPPDATA%\weep-probe`, so a run never inherits the last one's layout.

The harnesses still to build (WEEP's in-app `--probe` mode, the keymap oracle, the colour lint, the KDE launchers) are described in `docs/probe-plan.md`; the measurement batches they serve are in `docs/roadmap.md`.

Screenshots were taken with KDE's `spectacle -b -n -f -o out.png` while Fleet
ran on a scratch workspace; `magick <shot> -crop WxH+X+Y +repage win.png`
cuts the window out, and `rle.py` reads the boundaries off it. Fleet's
default keymap lives in `fleet/keymap/fleet.json` inside
`fleet.plugins.keymap.frontend-*.jar` (JSON with comments and trailing
commas); the subset WEEP binds is `crates/weep/assets/keymap/default.json`.
