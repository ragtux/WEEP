#!/usr/bin/env python3
"""Render WEEP's logo into the application icons each platform wants.

    python tools/icons/make_icons.py         writes all three
    python tools/icons/make_icons.py --ico   just Windows

    crates/weep/assets/icons/weep/weep.ico    Windows: build.rs links it as the
                                              icon and version resource
    crates/weep/assets/icons/weep/weep.icns   macOS: WEEP.app's CFBundleIconFile
    crates/weep/assets/icons/weep/weep.png    Linux: the .desktop entry's icon

The logo is Noto Emoji's U+1F972 (Apache-2.0, see
`crates/weep/assets/icons/noto/LICENSE.txt`): `emoji_u1f972.svg` as Google
publishes it, and `logo-small.svg`, its simplified form, up to 24 px. Both are
rendered at each size on a transparent background.

Needs `rsvg-convert` (librsvg; on NixOS
`nix-shell -p librsvg --run 'python3 tools/icons/make_icons.py'`) and nothing
outside the standard library: the .ico and the .icns are written here, and their
entries are PNGs.
"""
import os
import struct
import subprocess
import sys

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ICONS = os.path.join(REPO, "crates", "weep", "assets", "icons")
LOGO = os.path.join(ICONS, "noto", "emoji_u1f972.svg")
LOGO_SMALL = os.path.join(ICONS, "noto", "logo-small.svg")
OUT = os.path.join(ICONS, "weep", "weep.ico")
OUT_ICNS = os.path.join(ICONS, "weep", "weep.icns")
OUT_PNG = os.path.join(ICONS, "weep", "weep.png")

# The largest size the simplified drawing is used for.
SMALL_MAX = 24
SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
# The .icns entry types, each a PNG at its pixel size: the 1x sizes (icp*) and
# the Retina pairs (ic11 is 16@2x, ic14 256@2x), as Apple's icon sets carry them.
ICNS_TYPES = [
    (b"icp4", 16), (b"icp5", 32), (b"ic11", 32), (b"ic12", 64),
    (b"ic07", 128), (b"ic13", 256), (b"ic08", 256), (b"ic14", 512),
    (b"ic09", 512), (b"ic10", 1024),
]
# Linux desktop icon: one PNG, at the size the menus and docks ask for most.
PNG_SIZE = 256


def render(size):
    """The logo as a PNG's bytes, `size` pixels square."""
    svg = LOGO_SMALL if size <= SMALL_MAX else LOGO
    return subprocess.run(
        ["rsvg-convert", "--width", str(size), "--height", str(size), "--format", "png", svg],
        check=True,
        stdout=subprocess.PIPE,
    ).stdout


def write(path, data):
    with open(path, "wb") as f:
        f.write(data)
    print(path)


def write_ico():
    """An .ico is a 6-byte header, a 16-byte entry per image, then the images."""
    images = [(size, render(size)) for size in SIZES]
    offset = 6 + 16 * len(images)
    entries = []
    for size, png in images:
        side = size % 256  # 256 is written as 0
        entries.append(struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(png), offset))
        offset += len(png)
    header = struct.pack("<HHH", 0, 1, len(images))
    write(OUT, header + b"".join(entries) + b"".join(png for _, png in images))


def write_icns():
    """An .icns is "icns" + total length, then type + length + payload per entry."""
    drawn = {size: render(size) for size in {size for _, size in ICNS_TYPES}}
    body = b"".join(
        kind + struct.pack(">I", len(drawn[size]) + 8) + drawn[size]
        for kind, size in ICNS_TYPES
    )
    write(OUT_ICNS, b"icns" + struct.pack(">I", len(body) + 8) + body)


def write_png():
    write(OUT_PNG, render(PNG_SIZE))


def main():
    wanted = [a for a in sys.argv[1:] if a.startswith("--")]
    for flag in wanted:
        if flag not in ("--ico", "--icns", "--png"):
            print("usage: make_icons.py [--ico] [--icns] [--png]", file=sys.stderr)
            return 2
    if not wanted or "--ico" in wanted:
        write_ico()
    if not wanted or "--icns" in wanted:
        write_icns()
    if not wanted or "--png" in wanted:
        write_png()


if __name__ == "__main__":
    sys.exit(main())
