---
title: How WEEP is measured
description: How WEEP's sizes and colors are taken from a running Fleet — probe scenes, screenshot comparison, Fleet's own theme files — and recorded with their provenance.
---

# How WEEP is measured

Sizes and colors come from measurements and from Fleet's own theme files, never from
memory. When the two disagree, Fleet is measured again.

## Probes

A probe is a scripted scene — open this folder, show that popup — played into both with
real input. Both windows are captured at the same zoom and `tools/fleet-probe/compare.py`
compares the screenshots: island, tab and status-bar edges within one logical pixel, colors
exact. Thirteen batches, grouped by milestone, then a last pass over the standing
estimates.

JetBrains stopped Fleet in December 2025, so 1.48 is the last version there will be to
measure. On Linux the probe runs unattended: each editor on a virtual display of its own at
two device pixels per logical pixel, Fleet offline in a sandbox with a scratch home, so a
run touches neither the desktop nor the real profile. On Windows and macOS a driver sends
real input to a window on the desktop.

Where one screenshot is not enough, the pixels are read over time. The resize highlight in
a hovered gap was sampled a hundred times a second to get its ramp, its two colors and
how long it takes to change.

The other JetBrains IDEs are probed too, for what a tool does and never for how it looks:
sizes, colors and words stay Fleet's.

## Provenance

Constants live in one table (`metrics` in `crates/weep/src/theme.rs`), scaled by zoom, and
each is recorded in
[`docs/fleet-probe.md`](https://github.com/ragtux/WEEP/blob/main/docs/fleet-probe.md) with
its source — a probe screenshot, a Fleet file — or marked an estimate. Theme tokens are
named after the Fleet key they read.

## Inventory and coverage

`inventory.py` reads the tables Fleet ships — keymap, actions, settings, theme keys, icons
— and `coverage.py` reports how much of each WEEP covers. Those are the numbers on the
[roadmap](/docs/roadmap/).

## Clean room

The probes look at Fleet; they take nothing from it. Only the openly licensed fonts
ship.
