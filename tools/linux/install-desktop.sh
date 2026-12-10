#!/usr/bin/env bash
# Installs WEEP's menu entry and icon for the current user, so the desktop shows the logo
# for WEEP's windows, in the task manager and in the menus.
#
#   install-desktop.sh [path/to/weep]      install, Exec= the binary given or the one beside
#                                          this script (the release tarball's layout)
#   install-desktop.sh --uninstall         remove exactly the files below
#   install-desktop.sh --print-entry EXEC  print the entry with Exec=EXEC (package.sh's)
#
# WEEP's window has the app id `weep`; on Wayland the compositor takes the window's icon
# from the desktop entry named after it, so without `weep.desktop` Plasma shows a generic
# icon. Into $XDG_DATA_HOME (~/.local/share when unset):
#
#   applications/weep.desktop               the entry: Exec= the absolute binary, Icon=weep
#   icons/hicolor/16x16/apps/weep.svg       the logo's small drawing (logo-small.svg), at
#   icons/hicolor/22x22/apps/weep.svg       the sizes it is drawn for (14 to 18 px, 20 to
#   icons/hicolor/24x24/apps/weep.svg       26); the icon theme spec lets a sized folder
#                                           hold an SVG, and KDE and GTK read it
#   icons/hicolor/scalable/apps/weep.svg    the full drawing (emoji_u1f972.svg) at the other
#                                           sizes up to 63 px, and at 2x scale
#   icons/hicolor/256x256/apps/weep.png     64 px and up (hicolor's index lists 256x256
#                                           before scalable, from 64), and for programs
#                                           that read no SVG
#
# Then it refreshes the caches whose tools exist: KDE's sycoca (kbuildsycoca6, else
# kbuildsycoca5), and GTK's icon cache and the MIME cache only where the folder has one
# already, so it adds no file of its own. Directories it made stay. WEEP's action
# `weep/install-desktop-entry` writes the same files from the running binary
# (`crates/weep/src/desktop_entry.rs`, whose test holds the entry below to its own).
#
# The icons come from beside this script (`icons/` in the tarball) or, in the repository,
# from crates/weep/assets/icons.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# The entry, with $1 the Exec program (quoted as the desktop entry spec asks) and $2
# TryExec's value.
entry() {
cat <<ENTRY
[Desktop Entry]
Type=Application
Name=WEEP
GenericName=Code Editor
Comment=A native code editor in the shape of JetBrains Fleet
Exec=$1 %F
TryExec=$2
Icon=weep
Terminal=false
Categories=Development;IDE;TextEditor;
MimeType=text/plain;text/x-rust;application/json;text/x-toml;text/markdown;inode/directory;
StartupWMClass=weep
ENTRY
}

# A path as an Exec program: bare when it has only plain characters, else in double quotes
# with " ` $ \ escaped, then every backslash doubled (the value is a string) and % doubled.
exec_quote() {
    local p="$1"
    if [[ "$p" =~ ^[A-Za-z0-9/._+,:@=-]+$ ]]; then
        printf '%s' "$p"
        return
    fi
    p="${p//\\/\\\\}"; p="${p//\"/\\\"}"; p="${p//\`/\\\`}"; p="${p//\$/\\\$}"
    p="${p//\\/\\\\}"
    p="\"$p\""
    printf '%s' "${p//%/%%}"
}

# A path as a string value: backslashes doubled.
string_value() { printf '%s' "${1//\\/\\\\}"; }

data="${XDG_DATA_HOME:-}"
case "$data" in /*) ;; *) data="$HOME/.local/share" ;; esac
hicolor="$data/icons/hicolor"
files=(
    "$data/applications/weep.desktop"
    "$hicolor/16x16/apps/weep.svg"
    "$hicolor/22x22/apps/weep.svg"
    "$hicolor/24x24/apps/weep.svg"
    "$hicolor/scalable/apps/weep.svg"
    "$hicolor/256x256/apps/weep.png"
)

refresh() {
    if command -v kbuildsycoca6 >/dev/null; then kbuildsycoca6 >/dev/null 2>&1 || true
    elif command -v kbuildsycoca5 >/dev/null; then kbuildsycoca5 >/dev/null 2>&1 || true
    fi
    if [ -f "$hicolor/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null; then
        gtk-update-icon-cache -q -f -t "$hicolor" || true
    fi
    if [ -f "$data/applications/mimeinfo.cache" ] && command -v update-desktop-database >/dev/null; then
        update-desktop-database -q "$data/applications" || true
    fi
}

case "${1:-}" in
    --print-entry)
        [ $# -eq 2 ] || { echo "usage: $0 --print-entry EXEC" >&2; exit 2; }
        entry "$(exec_quote "$2")" "$(string_value "$2")"
        exit 0 ;;
    --uninstall)
        for f in "${files[@]}"; do
            if [ -e "$f" ]; then rm -f "$f"; echo "removed $f"; fi
        done
        refresh
        exit 0 ;;
    -h|--help)
        sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'
        exit 0 ;;
    -*) echo "usage: $0 [path/to/weep] | --uninstall | --print-entry EXEC" >&2; exit 2 ;;
esac

bin="${1:-$here/weep}"
[ -f "$bin" ] && [ -x "$bin" ] || { echo "no WEEP binary at $bin; give its path" >&2; exit 1; }
bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
case "$bin" in *$'\n'*) echo "a path with a newline cannot be an Exec line" >&2; exit 1 ;; esac

# The tarball's icons, or the repository's.
if [ -f "$here/icons/weep.svg" ]; then
    small="$here/icons/weep-small.svg"; full="$here/icons/weep.svg"; png="$here/icons/weep.png"
else
    icons="$here/../../crates/weep/assets/icons"
    small="$icons/noto/logo-small.svg"; full="$icons/noto/emoji_u1f972.svg"; png="$icons/weep/weep.png"
fi
for f in "$small" "$full" "$png"; do
    [ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

mkdir -p "$data/applications"
entry "$(exec_quote "$bin")" "$(string_value "$bin")" > "$data/applications/weep.desktop"
chmod 644 "$data/applications/weep.desktop"
for size in 16x16 22x22 24x24; do
    install -D -m 644 "$small" "$hicolor/$size/apps/weep.svg"
done
install -D -m 644 "$full" "$hicolor/scalable/apps/weep.svg"
install -D -m 644 "$png" "$hicolor/256x256/apps/weep.png"
for f in "${files[@]}"; do echo "wrote $f"; done
echo "Exec: $bin"
refresh
