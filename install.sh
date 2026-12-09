#!/usr/bin/env bash
# Builds The Software and installs it as `sw` in ~/usr/bin (or in the
# directory given): without arguments it opens the window, with them it runs
# a command (`sw export site index my-site`, see `sw help`).
set -euo pipefail

cd "$(dirname "$0")"
bindir="${1:-$HOME/usr/bin}"

cargo build --release -p sw-gui
mkdir -p "$bindir"
# A new file, not the running one rewritten.
install -m 755 target/release/sw-gui "$bindir/sw"
echo "installed $bindir/sw"
