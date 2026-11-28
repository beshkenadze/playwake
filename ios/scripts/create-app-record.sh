#!/bin/bash
# One-time setup, run by hand: registers the Bundle ID and creates the App Store
# Connect app record. Apple's API key cannot create app records, so fastlane
# signs in with an Apple ID and asks for its password and 2FA code.
#
#   ios/scripts/create-app-record.sh you@example.com
#
# Safe to rerun: fastlane skips what already exists.
set -euo pipefail

APPLE_ID=${1:-${FASTLANE_USER:-}}
[[ -n "$APPLE_ID" ]] || { echo "usage: $0 <apple-id>" >&2; exit 2; }

fastlane produce \
    --username "$APPLE_ID" \
    --team_id Q8H6GWJ658 \
    --app_identifier io.github.beshkenadze.playwake.ios \
    --app_name Playwake \
    --sku playwake-ios \
    --language en-US \
    --platform ios
