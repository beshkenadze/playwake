#!/bin/bash
# Archive the iOS app in Release and upload it to App Store Connect. The build
# is marked for internal TestFlight testing only: it cannot go to external
# testers or to the App Store.
#
#   av run --profile apple-release -- ios/scripts/release-testflight.sh [--no-upload]
#
# --no-upload signs the .ipa for the App Store into ios/build/release/ios
# and stops there.
set -euo pipefail
source "$(dirname "$0")/release-common.sh"

DESTINATION=upload
case "${1:-}" in
    "") ;;
    --no-upload) DESTINATION=export ;;
    *) die "unknown argument: $1" ;;
esac

asc_auth
release_inputs
generate_project

WORK="$OUT/ios"
rm -rf -- "$WORK"
mkdir -p "$WORK"
ARCHIVE="$WORK/Playwake.xcarchive"

nice -n 10 xcodebuild archive -quiet -jobs 4 \
    -workspace "$IOS_DIR/PlaywakeIOS.xcworkspace" -scheme PlaywakeIOS \
    -configuration Release -destination 'generic/platform=iOS' \
    -derivedDataPath "$OUT/DerivedData-ios" -archivePath "$ARCHIVE" \
    MARKETING_VERSION="$VERSION" CURRENT_PROJECT_VERSION="$BUILD" \
    "${ASC_AUTH[@]}"

# With only an API key Xcode signs with a cloud-managed certificate, which
# this key may not use. fastlane sigh makes (or reuses) an App Store profile
# for an Apple Distribution certificate in the local keychain instead.
key_json=$(mktemp)
trap 'rm -f "$key_json"' EXIT
jq -n --arg id "$ASC_KEY_ID" --arg issuer "$ASC_ISSUER_ID" --rawfile key "$ASC_KEY_PATH" \
    '{key_id: $id, issuer_id: $issuer, key: $key, in_house: false}' > "$key_json"
fastlane sigh --api_key_path "$key_json" --app_identifier "$BUNDLE_ID" --team_id "$TEAM_ID" \
    --provisioning_name "Playwake App Store" --output_path "$WORK" --filename AppStore.mobileprovision
security cms -D -i "$WORK/AppStore.mobileprovision" > "$WORK/AppStore.plist"
PROFILE_UUID=$(plutil -extract UUID raw "$WORK/AppStore.plist")
# The keychain can hold several "Apple Distribution" identities: sign with
# the one the profile names.
identities=$(security find-identity -v -p codesigning)
CERT_SHA1=
for i in 0 1 2 3 4 5; do
    der=$(plutil -extract "DeveloperCertificates.$i" raw "$WORK/AppStore.plist" 2>/dev/null) || break
    sha=$(printf '%s' "$der" | base64 -D | shasum -a 1 | awk '{ print toupper($1) }')
    if grep -q "$sha" <<<"$identities"; then CERT_SHA1=$sha; break; fi
done
[[ -n $CERT_SHA1 ]] || die "no certificate of the App Store profile is in the keychain"

cat > "$WORK/ExportOptions.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>method</key><string>app-store-connect</string>
	<key>destination</key><string>$DESTINATION</string>
	<key>teamID</key><string>$TEAM_ID</string>
	<key>signingStyle</key><string>manual</string>
	<key>signingCertificate</key><string>$CERT_SHA1</string>
	<key>provisioningProfiles</key>
	<dict><key>$BUNDLE_ID</key><string>$PROFILE_UUID</string></dict>
	<key>manageAppVersionAndBuildNumber</key><false/>
	<key>testFlightInternalTestingOnly</key><true/>
	<key>uploadSymbols</key><true/>
</dict>
</plist>
PLIST
xcodebuild -exportArchive -archivePath "$ARCHIVE" \
    -exportOptionsPlist "$WORK/ExportOptions.plist" -exportPath "$WORK/export" \
    "${ASC_AUTH[@]}"

if [[ $DESTINATION == upload ]]; then
    printf 'Uploaded Playwake %s (%s). App Store Connect processes it before TestFlight shows it.\n' \
        "$VERSION" "$BUILD"
else
    printf 'Signed, not uploaded: %s\n' "$WORK/export"
fi
