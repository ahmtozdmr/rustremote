#!/usr/bin/env bash
# Gives the .deb of a beta a version that Debian sorts before the stable one:
# 0.3.7~beta.1. As 0.3.7-beta.1 it would count as newer than 0.3.7, and apt would
# refuse the stable version as a downgrade. The file name stays. Does nothing for
# a stable version. Used by release.yml after the package was built.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(node -p 'require("./src-tauri/tauri.conf.json").version')
case "$version" in
  *-beta.*) ;;
  *) exit 0 ;;
esac
package="target/release/bundle/deb/RustRemote_${version}_amd64.deb"
[ -f "$package" ] || { echo "beta-deb: not built: $package" >&2; exit 1; }
sorted="${version/-beta./\~beta.}"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
dpkg-deb -R "$package" "$work/package"
sed -i "s/^Version: .*/Version: $sorted/" "$work/package/DEBIAN/control"
dpkg-deb --root-owner-group -Zgzip -b "$work/package" "$work/new.deb" > /dev/null
[ "$(dpkg-deb -f "$work/new.deb" Version)" = "$sorted" ] || { echo "beta-deb: the version was not changed" >&2; exit 1; }
mv "$work/new.deb" "$package"
echo "beta-deb: $package has the version $sorted"
