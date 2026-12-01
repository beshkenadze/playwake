#!/bin/bash
# Build the Mac Catalyst app in Release, sign it with Developer ID, then let
# zamokctl notarize and staple it, pack a DMG and upload a Zamok draft.
# It never publishes: promote the draft by hand (see ios/README.md).
#
#   av run --profile apple-release -- ios/scripts/release-mac.sh [--no-upload]
#
# --no-upload stops after signing; nothing is sent to Apple or Zamok.
# DEVELOPER_ID_SHA1 picks the certificate when the keychain has several.
set -euo pipefail
source "$(dirname "$0")/release-common.sh"

UPLOAD=1
case "${1:-}" in
    "") ;;
    --no-upload) UPLOAD=0 ;;
    *) die "unknown argument: $1" ;;
esac

if [[ -z "${DEVELOPER_ID_SHA1:-}" ]]; then
    identities=$(security find-identity -v -p codesigning |
        awk -v team="($TEAM_ID)" '/Developer ID Application:/ && index($0, team) { print $2 }' | sort -u)
    [[ $(printf '%s' "$identities" | grep -c .) == 1 ]] ||
        die "expected one Developer ID Application identity for $TEAM_ID; set DEVELOPER_ID_SHA1"
    DEVELOPER_ID_SHA1=$identities
fi
if [[ $UPLOAD == 1 ]]; then
    require_env ZAMOK_API_KEY
    asc_auth
fi
release_inputs
generate_project

WORK="$OUT/mac"
DERIVED="$OUT/DerivedData-mac"
rm -rf -- "$WORK" "$DERIVED/Build/Products"
mkdir -p "$WORK"

# The Rust core is built for arm64 only. Signing happens below, inside out.
nice -n 10 xcodebuild build -quiet -jobs 4 \
    -workspace "$IOS_DIR/PlaywakeIOS.xcworkspace" -scheme PlaywakeIOS \
    -configuration Release -destination 'generic/platform=macOS,variant=Mac Catalyst' \
    -derivedDataPath "$DERIVED" ARCHS=arm64 CODE_SIGNING_ALLOWED=NO \
    MARKETING_VERSION="$VERSION" CURRENT_PROJECT_VERSION="$BUILD"

APP="$WORK/Playwake.app"
ditto "$DERIVED/Build/Products/Release-maccatalyst/Playwake.app" "$APP"

plist() { /usr/libexec/PlistBuddy -c "Print $1" "$APP/Contents/Info.plist"; }
[[ $(plist CFBundleShortVersionString) == "$VERSION" && $(plist CFBundleVersion) == "$BUILD" ]] ||
    die "the app does not carry version $VERSION ($BUILD)"
[[ -n $(plist SUPublicEDKey) && -n $(plist SUFeedURL) ]] || die "Sparkle keys are missing from Info.plist"
[[ -x "$APP/Contents/PlugIns/PlaywakeMacUpdater.bundle/Contents/MacOS/PlaywakeMacUpdater" ]] ||
    die "the Sparkle plug-in is missing"
[[ -d "$APP/Contents/PlugIns/PlaywakeMacUpdater.bundle/Contents/Frameworks/Sparkle.framework" ]] ||
    die "Sparkle.framework is missing from the plug-in"

python3 -I "$IOS_DIR/scripts/sign-mac-app.py" "$APP" "$DEVELOPER_ID_SHA1"

if [[ $UPLOAD == 0 ]]; then
    printf 'Signed, not notarized or uploaded: %s\n' "$APP"
    exit 0
fi

zamokctl release --config "$IOS_DIR/zamok.config.json" --artifact "$APP" --no-codesign \
    --short-version "$VERSION" --version "$BUILD" --output-dir "$WORK" \
    --format dmg --signing-identity-sha1 "$DEVELOPER_ID_SHA1" \
    --notary-api-key "$ASC_KEY_PATH" --notary-key-id "$ASC_KEY_ID" --notary-issuer "$ASC_ISSUER_ID" \
    --require-clean --git-directory "$IOS_DIR" --no-publish --no-verify

DMG=$(find "$WORK" -type f -name "Playwake-$VERSION.dmg")
[[ -f "$DMG" ]] || die "expected one Playwake-$VERSION.dmg from zamokctl in $WORK"
"$IOS_DIR/scripts/check-mac-dmg.sh" "$DMG"
spctl -a -vvv -t open --context context:primary-signature "$DMG"
xcrun stapler validate "$DMG"
if [[ -n ${PLAYWAKE_DMG_DIR:-} ]]; then
    mkdir -p "$PLAYWAKE_DMG_DIR"
    cp "$DMG" "$PLAYWAKE_DMG_DIR/"
fi
printf 'Zamok draft: Playwake %s (%s), %s\n' "$VERSION" "$BUILD" "$DMG"
printf 'Publish only with approval: zamokctl promote --config ios/zamok.config.json --short-version %s --version %s\n' \
    "$VERSION" "$BUILD"
