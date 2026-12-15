#!/usr/bin/env bash
# Builds Natasha's RPM for Fedora.
#
# It makes a source tarball of Natasha with every crate vendored (casement,
# the library it is drawn with, among them: a git dependency, at the commit
# Cargo.lock names), so the build needs no network; then runs rpmbuild in
# target/rpmbuild (or $RPM_TOPDIR).
#
#   packaging/build-rpm.sh          # the RPM and the source RPM
#   packaging/build-rpm.sh --srpm   # only the source RPM (for mock or copr)
#
# It needs:
#   sudo dnf install rpm-build cargo rust gcc desktop-file-utils
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
top=${RPM_TOPDIR:-$root/target/rpmbuild}
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n1)
name=natasha-$version

build=-ba
case "${1:-}" in
    --srpm) build=-bs ;;
    "") ;;
    *) echo "usage: $0 [--srpm]" >&2; exit 2 ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo ":: copying Natasha ($root)"
mkdir -p "$work/$name"
tar -C "$root" --exclude=./target --exclude=./.git --exclude=./.claude -cf - . | tar -C "$work/$name" -xf -

echo ":: vendoring the crates"
(
    cd "$work/$name"
    mkdir -p .cargo
    cargo vendor --locked --quiet vendor > .cargo/config.toml
)

echo ":: listing their licenses"
(cd "$work/$name" && cargo metadata --format-version 1 --locked --offline) | python3 -I -c '
import json, sys
m = json.load(sys.stdin)
crates = sorted({(p["name"], p["version"], p.get("license") or "see its files") for p in m["packages"] if p["source"]})
print("Natasha is built with these crates, casement among them, vendored in its")
print("source package, under their licenses (some only build on other systems).")
print()
for name, version, license in crates:
    print(f"{name} {version}: {license}")
' > "$work/$name/LICENSE.dependencies"

echo ":: making $name.tar.gz"
mkdir -p "$top/SOURCES" "$top/SPECS"
tar -C "$work" -czf "$top/SOURCES/$name.tar.gz" "$name"
sed "s/@VERSION@/$version/g" "$root/packaging/natasha.spec" > "$top/SPECS/natasha.spec"

echo ":: rpmbuild $build"
rpmbuild --define "_topdir $top" "$build" "$top/SPECS/natasha.spec"

echo
echo "Built:"
find "$top/RPMS" "$top/SRPMS" -name "$name-*.rpm" -newer "$top/SPECS/natasha.spec" 2>/dev/null | sed 's/^/  /'
if [ "$build" = -ba ]; then
    echo "Install with:"
    echo "  sudo dnf install $(find "$top/RPMS" -name "$name-*.rpm" -newer "$top/SPECS/natasha.spec" | head -n1)"
fi
