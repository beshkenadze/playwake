#!/bin/bash
# One-time setup, run by hand: creates the App Store Connect app record.
# Apple's API key cannot create app records, so fastlane signs in with an
# Apple ID and asks for its password and 2FA code. The Bundle ID
# app.bshk.playwake is already registered in team Q8H6GWJ658, so the
# Developer Portal step is skipped.
#
#   ios/scripts/create-app-record.sh you@example.com
#
# If the Apple ID belongs to several App Store Connect teams, fastlane asks
# for one: pick Aleksandr Beshkenadze (Q8H6GWJ658), or set FASTLANE_ITC_TEAM_ID.
# Safe to rerun: an existing record is left alone. The full log is kept in
# $TMPDIR/playwake-produce.log.
set -uo pipefail

APPLE_ID=${1:-${FASTLANE_USER:-}}
[[ -n "$APPLE_ID" ]] || { echo "usage: $0 <apple-id>" >&2; exit 2; }
LOG="${TMPDIR:-/tmp}/playwake-produce.log"

fastlane produce --verbose \
    --username "$APPLE_ID" \
    --team_id Q8H6GWJ658 \
    --skip_devcenter \
    --app_identifier app.bshk.playwake \
    --app_name Playwake \
    --sku playwake-ios \
    --language en-US \
    --platform ios 2>&1 | tee "$LOG"
status=${PIPESTATUS[0]}

echo
if grep -q "Successfully created new app" "$LOG"; then
    echo "RESULT: the App Store Connect record was created."
elif grep -q "already exists (" "$LOG"; then
    echo "RESULT: the App Store Connect record already exists; nothing changed."
else
    echo "RESULT: no record was created (fastlane exit $status). Send $LOG to the release thread."
    exit 1
fi
