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
    simulator=$(xcrun simctl list devices available --json | jq -er '
        .devices["com.apple.CoreSimulator.SimRuntime.iOS-26-2"][]
        | select(.name == "iPhone 17 Pro") | .udid')
fi
[[ "$simulator" =~ ^[0-9A-Fa-f-]{36}$ ]] || die "expected one available iPhone 17 Pro simulator"

generate_project
build=(xcodebuild -jobs 4 -workspace "$IOS_DIR/PlaywakeIOS.xcworkspace" -scheme PlaywakeIOS
    -derivedDataPath "$IOS_DIR/build/ci/DerivedData" CODE_SIGNING_ALLOWED=NO)

if [[ "$tests" == PlaywakeIOSTests ]]; then
    "${build[@]}" -destination 'generic/platform=iOS' build
    "${build[@]}" -destination 'generic/platform=macOS,variant=Mac Catalyst' ARCHS=arm64 build
fi
"${build[@]}" -destination "platform=iOS Simulator,id=$simulator" \
    -parallel-testing-enabled NO -only-testing:"$tests" test
