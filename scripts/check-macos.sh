#!/usr/bin/env bash
# Starts the macOS app that was just built and looks whether it stays open.
# Used by macos.yml. The pictures in `macos-check` are only for people.
set -euo pipefail
cd "$(dirname "$0")/.."

app="target/release/bundle/macos/RustRemote.app"
program="$app/Contents/MacOS/rustremote"
log="$HOME/Library/Application Support/org.rustremote.app/logs/app.log"
mkdir -p macos-check

codesign --verify --deep --strict --verbose=2 "$app"
lipo -archs "$program" | grep -qx arm64
plutil -p "$app/Contents/Info.plist" | tee macos-check/info.txt
grep -q NSLocalNetworkUsageDescription macos-check/info.txt
# Only libraries of the system: nothing from the folder of a package manager.
if otool -L "$program" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/Library/)'; then
  echo "check-macos: a library is not part of macOS" >&2
  exit 1
fi

open -n "$app"
sleep 20
pgrep -x rustremote || { echo "check-macos: the app is not open" >&2; cat "$log" >&2 || true; exit 1; }
screencapture -x macos-check/start.png || echo "check-macos: no picture"

# A second start brings the open window to the front and ends by itself.
"$program" &
second=$!
for _ in $(seq 15); do
  kill -0 "$second" 2>/dev/null || break
  sleep 1
done
if kill -0 "$second" 2>/dev/null; then
  echo "check-macos: the second start did not end" >&2
  exit 1
fi
wait "$second"
[ "$(pgrep -x rustremote | wc -l)" -eq 1 ]
tee macos-check/app.log < "$log"
echo "check-macos: the app starts, and only once"
