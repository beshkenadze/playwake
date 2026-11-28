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

export_options "$WORK/ExportOptions.plist" app-store-connect "$DESTINATION" \
    '<key>manageAppVersionAndBuildNumber</key><false/>
	<key>testFlightInternalTestingOnly</key><true/>
	<key>uploadSymbols</key><true/>'
xcodebuild -exportArchive -archivePath "$ARCHIVE" \
    -exportOptionsPlist "$WORK/ExportOptions.plist" -exportPath "$WORK/export" \
    "${ASC_AUTH[@]}"

if [[ $DESTINATION == upload ]]; then
    printf 'Uploaded Playwake %s (%s). App Store Connect processes it before TestFlight shows it.\n' \
        "$VERSION" "$BUILD"
else
    printf 'Signed, not uploaded: %s\n' "$WORK/export"
fi
