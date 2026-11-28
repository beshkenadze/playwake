#!/bin/sh
# Builds the iOS app, runs the in-app loopback lab, and prints the median
# end-to-end latency (ms, capture -> decoded pixels rendered) as a single
# number on stdout. Diagnostics go to stderr. Lower is better.
set -eu

IOS_ROOT=$(cd "$(dirname "$0")/.." && pwd)
BUNDLE=io.github.beshkenadze.playwake.ios
WARMUP=${WARMUP:-44}
SAMPLES=${SAMPLES:-60}

UDID=${SIM_UDID:-}
if [ -z "$UDID" ]; then
    UDID=$(xcrun simctl list devices booted | sed -n 's/.*(\([0-9A-F-]\{36\}\)) (Booted).*/\1/p' | head -n 1)
fi
[ -n "$UDID" ] || { echo "no booted simulator" >&2; exit 1; }

(
    cd "$IOS_ROOT"
    tuist generate --no-open
) >&2

xcodebuild -workspace "$IOS_ROOT/PlaywakeIOS.xcworkspace" -scheme PlaywakeIOS \
    -configuration Debug -sdk iphonesimulator -destination "id=$UDID" \
    -derivedDataPath "$IOS_ROOT/build/DerivedData" build -quiet >&2

APP="$IOS_ROOT/build/DerivedData/Build/Products/Debug-iphonesimulator/Playwake.app"

# Keep the signed-in session across the reinstall, each file where it was:
# the state directory whole, and what an older build left in Documents.
STATE_DIR="Library/Application Support/$BUNDLE"
SESSION_TMP=$(mktemp -d)
mkdir "$SESSION_TMP/Documents"
if OLD_DATA=$(xcrun simctl get_app_container "$UDID" "$BUNDLE" data 2>/dev/null); then
    [ -d "$OLD_DATA/$STATE_DIR" ] && cp -Rp "$OLD_DATA/$STATE_DIR" "$SESSION_TMP/state"
    for f in "$OLD_DATA"/Documents/playwake-session*.json; do
        [ -f "$f" ] && cp -p "$f" "$SESSION_TMP/Documents/" || true
    done
fi

xcrun simctl terminate "$UDID" "$BUNDLE" 2>/dev/null || true
xcrun simctl uninstall "$UDID" "$BUNDLE" >/dev/null 2>&1 || true
xcrun simctl install "$UDID" "$APP"

NEW_DATA=$(xcrun simctl get_app_container "$UDID" "$BUNDLE" data)
if [ -d "$SESSION_TMP/state" ]; then
    mkdir -p "$(dirname "$NEW_DATA/$STATE_DIR")"
    cp -Rp "$SESSION_TMP/state" "$NEW_DATA/$STATE_DIR"
fi
mkdir -p "$NEW_DATA/Documents"
for f in "$SESSION_TMP"/Documents/*.json; do
    [ -f "$f" ] && cp -p "$f" "$NEW_DATA/Documents/" || true
done
rm -rf "$SESSION_TMP"
# shellcheck disable=SC2086
xcrun simctl launch "$UDID" "$BUNDLE" -autolab -playoutMs 0 ${LAUNCH_ARGS:-} >/dev/null
sleep "$WARMUP"

DATA=$(xcrun simctl get_app_container "$UDID" "$BUNDLE" data)
LOG="$DATA/Documents/lab.log"
LINES=$(grep '^stats ' "$LOG" 2>/dev/null | tail -n "$SAMPLES")
[ -n "$LINES" ] || { echo "no stats in $LOG" >&2; tail -n 20 "$LOG" >&2 2>/dev/null || true; exit 1; }

echo "--- samples (last $SAMPLES) ---" >&2
printf '%s\n' "$LINES" >&2

printf '%s\n' "$LINES" |
    awk -F'e2e ' '{split($2, a, " ms"); print a[1]}' |
    sort -n |
    awk '{v[NR] = $1} END {print (NR % 2 ? v[(NR + 1) / 2] : (v[NR / 2] + v[NR / 2 + 1]) / 2)}'
