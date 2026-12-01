#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/release-common.sh"

case "${1:-}" in
    '') tests=PlaywakeIOSTests ;;
    --ui-tests) tests=PlaywakeIOSUITests ;;
    *) die "unknown argument: $1" ;;
esac

# On a developer Mac, pass the existing simulator's UDID explicitly.
simulator=${PLAYWAKE_SIMULATOR_UDID:-}
if [[ -z "$simulator" ]]; then
    [[ ${GITHUB_ACTIONS:-} == true ]] ||
        die 'set PLAYWAKE_SIMULATOR_UDID to the existing iPhone 17 Pro simulator'
    simulator=$(xcrun simctl list devices available --json | jq -er '
        [(.devices["com.apple.CoreSimulator.SimRuntime.iOS-27-2"] // [])[]
         | select(.name == "iPhone 18 Pro") | .udid]
        | select(length == 1) | .[0]') ||
        die 'expected one available iPhone 18 Pro simulator on iOS 27.2'
fi
[[ "$simulator" =~ ^[0-9A-Fa-f-]{36}$ ]] || die 'invalid simulator UDID'

generate_project
build=(xcodebuild -jobs 4 -workspace "$IOS_DIR/PlaywakeIOS.xcworkspace" -scheme PlaywakeIOS
    -derivedDataPath "$IOS_DIR/build/ci/DerivedData" CODE_SIGNING_ALLOWED=NO)

if [[ "$tests" == PlaywakeIOSTests ]]; then
    "${build[@]}" -destination 'generic/platform=iOS' build
    "${build[@]}" -configuration Release -destination 'generic/platform=macOS,variant=Mac Catalyst' ARCHS=arm64 build
fi
"${build[@]}" -destination "platform=iOS Simulator,id=$simulator" \
    -parallel-testing-enabled NO -only-testing:"$tests" test
