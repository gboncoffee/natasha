#!/usr/bin/env bash
# Builds Natasha and installs it: the program as `natasha` in ~/.local/bin
# (without arguments it opens the window, with them it runs a command:
# `natasha export site index my-site`, see `natasha help`), its menu entry in
# applications and its icon in icons/hicolor of the user's data directory,
# XDG_DATA_HOME (~/.local/share), where the desktop looks for them; or all of
# it under the prefix given, in <prefix>/bin and <prefix>/share.
set -euo pipefail

cd "$(dirname "$0")"
prefix="${1:-$HOME/.local}"
bindir="$prefix/bin"
if [[ $# -gt 0 ]]; then
    datadir="$prefix/share"
else
    datadir="${XDG_DATA_HOME:-$HOME/.local/share}"
fi

cargo build --release -p natasha-gui
mkdir -p "$bindir"
# A new file, not the running one rewritten.
install -m 755 target/release/natasha-gui "$bindir/natasha"
echo "installed $bindir/natasha"
[[ ":$PATH:" == *":$bindir:"* ]] || echo "warning: $bindir is not in PATH, so \`natasha\` will not be found by name" >&2

# The menu entry runs the program where it was installed, which may not be
# in the desktop's PATH.
mkdir -p "$datadir/applications"
sed -e "s|^Exec=natasha\$|Exec=\"$bindir/natasha\"|" -e "s|^TryExec=natasha\$|TryExec=$bindir/natasha|" \
    data/natasha.desktop > "$datadir/applications/natasha.desktop.new"
chmod 644 "$datadir/applications/natasha.desktop.new"
mv "$datadir/applications/natasha.desktop.new" "$datadir/applications/natasha.desktop"
echo "installed $datadir/applications/natasha.desktop"

for icon in data/icons/hicolor/*/apps/natasha.png; do
    install -D -m 644 "$icon" "$datadir/${icon#data/}"
done
# The theme's directory changed, so caches of it are stale (as the icon
# theme specification has it); the one GTK keeps is rebuilt if there is one.
touch "$datadir/icons/hicolor"
if [[ -f "$datadir/icons/hicolor/icon-theme.cache" ]] && command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -q -t "$datadir/icons/hicolor" || true
fi
echo "installed $datadir/icons/hicolor/*/apps/natasha.png"

# The desktop looks for menu entries and icons in XDG_DATA_HOME and in the
# directories of XDG_DATA_DIRS, nowhere else: in one of them, or in a
# directory linked from one (~/.local/share/applications -> <prefix>/share/...).
looked_in() {
    local dir dirs
    IFS=: read -ra dirs <<< "${XDG_DATA_HOME:-$HOME/.local/share}:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
    for dir in "${dirs[@]}"; do
        [[ -n $dir && "$dir/$1" -ef "$datadir/$1" ]] && return 0
    done
    return 1
}
looked_in applications || echo "warning: the desktop does not look in $datadir/applications, so it will not find the menu entry" >&2
looked_in icons || echo "warning: the desktop does not look in $datadir/icons, so it will not find the icon" >&2
