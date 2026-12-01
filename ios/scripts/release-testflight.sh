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
    --no-upload) DESTINATION='export' ;;
    *) die "unknown argument: $1" ;;
esac

if [[ $DESTINATION == upload || -z ${APP_STORE_PROFILE_PATH:-} ]]; then
    asc_auth
fi
release_inputs
generate_project

WORK="$OUT/ios"
rm -rf -- "$WORK"
mkdir -p "$WORK"
ARCHIVE="$WORK/Playwake.xcarchive"

if [[ -z ${APP_STORE_PROFILE_PATH:-} ]]; then
    # The manual path can obtain the profile through sigh.
    key_json=$(mktemp)
    trap 'rm -f "$key_json"' EXIT
    jq -n --arg id "$ASC_KEY_ID" --arg issuer "$ASC_ISSUER_ID" --rawfile key "$ASC_KEY_PATH" \
        '{key_id: $id, issuer_id: $issuer, key: $key, in_house: false}' > "$key_json"
    fastlane sigh --api_key_path "$key_json" --app_identifier "$BUNDLE_ID" --team_id "$TEAM_ID" \
        --provisioning_name "Playwake App Store" --output_path "$WORK" --filename AppStore.mobileprovision
    APP_STORE_PROFILE_PATH="$WORK/AppStore.mobileprovision"
fi

security cms -D -i "$APP_STORE_PROFILE_PATH" > "$WORK/AppStore.plist"
PROFILE_UUID=$(plutil -extract UUID raw "$WORK/AppStore.plist")
[[ $PROFILE_UUID =~ ^[0-9A-Fa-f-]{36}$ ]] || die "invalid provisioning profile UUID"
# Select an installed Apple Distribution identity included in the profile.
identities=$(security find-identity -v -p codesigning)
CERT_SHA1=$(python3 - "$WORK/AppStore.plist" "$TEAM_ID" "$BUNDLE_ID" "$identities" <<'PY'
import datetime
import hashlib
import plistlib
import sys

path, team, bundle, identities = sys.argv[1:]
with open(path, "rb") as stream:
    profile = plistlib.load(stream)
entitlements = profile["Entitlements"]
if (profile["ExpirationDate"] <= datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None)
        or team not in profile["TeamIdentifier"]
        or entitlements.get("application-identifier") != f"{team}.{bundle}"
        or entitlements.get("get-task-allow")
        or profile.get("ProvisionedDevices")
        or profile.get("ProvisionsAllDevices")):
    sys.exit("Expected a valid App Store profile for this team and bundle ID")

for certificate in profile["DeveloperCertificates"]:
    sha1 = hashlib.sha1(certificate).hexdigest().upper()
    if any(sha1 in line and "Apple Distribution:" in line for line in identities.splitlines()):
        print(sha1)
        break
else:
    sys.exit("No installed Apple Distribution identity matches the App Store profile")
PY
)

# Xcode 16+ installs manual profiles under UserData.
profile_dir="$HOME/Library/Developer/Xcode/UserData/Provisioning Profiles"
mkdir -p "$profile_dir"
installed_profile="$profile_dir/$PROFILE_UUID.mobileprovision"
if [[ ! "$APP_STORE_PROFILE_PATH" -ef "$installed_profile" ]]; then
    cp "$APP_STORE_PROFILE_PATH" "$installed_profile"
fi

nice -n 10 xcodebuild archive -quiet -jobs 4 \
    -workspace "$IOS_DIR/PlaywakeIOS.xcworkspace" -scheme PlaywakeIOS \
    -configuration Release -destination 'generic/platform=iOS' \
    -derivedDataPath "$OUT/DerivedData-ios" -archivePath "$ARCHIVE" \
    MARKETING_VERSION="$VERSION" CURRENT_PROJECT_VERSION="$BUILD" \
    CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM="$TEAM_ID" CODE_SIGN_IDENTITY="$CERT_SHA1" \
    PROVISIONING_PROFILE_SPECIFIER="$PROFILE_UUID"

if [[ -n ${PLAYWAKE_IPA_DIR:-} ]]; then
    python3 "$IOS_DIR/scripts/package-sideload-ipa.py" \
        "$ARCHIVE/Products/Applications/Playwake.app" "$PLAYWAKE_IPA_DIR/Playwake-$VERSION.ipa"
fi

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
export_args=(-exportArchive -jobs 4 -archivePath "$ARCHIVE"
    -exportOptionsPlist "$WORK/ExportOptions.plist" -exportPath "$WORK/export")
if [[ $DESTINATION == upload ]]; then
    export_args+=("${ASC_AUTH[@]}")
fi
xcodebuild "${export_args[@]}"

if [[ $DESTINATION == upload ]]; then
    printf 'Uploaded Playwake %s (%s). App Store Connect processes it before TestFlight shows it.\n' \
        "$VERSION" "$BUILD"
else
    printf 'Signed, not uploaded: %s\n' "$WORK/export"
fi
