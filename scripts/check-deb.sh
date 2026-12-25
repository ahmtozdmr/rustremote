#!/usr/bin/env bash
# Installs the .deb that was just built and starts it once on a virtual screen.
# Used by release.yml in a container; needs root, xvfb and xauth.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(node -p 'require("./src-tauri/tauri.conf.json").version')
package="target/release/bundle/deb/RustRemote_${version}_amd64.deb"
[ -f "$package" ] || { echo "check-deb: not built: $package" >&2; exit 1; }
sha256sum "$package"

apt-get install -y --no-install-recommends "./$package"
name=$(dpkg-deb -f "$package" Package)
program=$(dpkg -L "$name" | grep '^/usr/bin/' | head -n 1)
[ -x "$program" ] || { echo "check-deb: no program in the package" >&2; exit 1; }
if ldd "$program" | grep 'not found'; then
  echo "check-deb: libraries are missing" >&2
  exit 1
fi

# It has to be still running after 20 seconds; `timeout` then ends it with 124.
home=$(mktemp -d)
status=0
HOME="$home" XDG_DATA_HOME="$home/data" XDG_CONFIG_HOME="$home/config" \
  xvfb-run -a timeout 20 "$program" || status=$?
if [ "$status" -ne 124 ]; then
  echo "check-deb: the program ended by itself with status $status" >&2
  exit 1
fi
echo "check-deb: $program starts"
