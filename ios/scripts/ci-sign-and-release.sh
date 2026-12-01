#!/bin/bash
# The hosted runner gets a fresh keychain. Keep private files out of the repo,
# artifacts and caches, and restore the old keychain search list on exit.
set +x
set -euo pipefail
source "$(dirname "$0")/release-common.sh"

case "${1:-}" in
    ios)
        require_env APPLE_DISTRIBUTION_P12_BASE64 APPLE_DISTRIBUTION_P12_PASSWORD APP_STORE_PROFILE_BASE64
        certificate=$APPLE_DISTRIBUTION_P12_BASE64
        password=$APPLE_DISTRIBUTION_P12_PASSWORD
        release='release-testflight.sh'
        ;;
    mac)
        require_env DEVELOPER_ID_P12 DEVELOPER_ID_P12_PASSWORD ZAMOK_API_KEY
        certificate=$DEVELOPER_ID_P12
        password=$DEVELOPER_ID_P12_PASSWORD
        release='release-mac.sh'
        ;;
    *) die 'expected ios or mac' ;;
esac
require_env NOTARY_KEY_P8 NOTARY_KEY_ID NOTARY_ISSUER PLAYWAKE_RELEASE_TAG PLAYWAKE_RELEASE_BUILD
[[ "$NOTARY_KEY_ID" =~ ^[A-Z0-9]+$ ]] || die 'invalid App Store Connect key ID'

umask 077
search_list=$(security list-keychains -d user)
work=$(mktemp -d "${RUNNER_TEMP:?}/playwake-signing.XXXXXX")
keychain="$work/signing.keychain-db"
old_keychains=()
while IFS= read -r entry; do
    [[ -n "$entry" ]] || continue
    entry=${entry#*\"}
    old_keychains+=("${entry%\"}")
done <<<"$search_list"
cleanup() {
    security list-keychains -d user -s ${old_keychains[@]+"${old_keychains[@]}"} || true
    security delete-keychain "$keychain" 2>/dev/null || true
    rm -rf -- "$work"
}
trap cleanup EXIT

keychain_password=$(openssl rand -hex 32)
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 7200 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
security list-keychains -d user -s "$keychain" ${old_keychains[@]+"${old_keychains[@]}"}

# Install the public intermediates from Apple PKI on fresh runners.
import_apple_ca() {
    local name=$1 digest=$2
    curl --fail --silent --show-error --retry 3 -o "$work/$name.cer" \
        "https://www.apple.com/certificateauthority/$name.cer"
    printf '%s  %s\n' "$digest" "$work/$name.cer" | shasum -a 256 -c -
    security import "$work/$name.cer" -k "$keychain"
}
if [[ $1 == ios ]]; then
    import_apple_ca AppleWWDRCAG3 dcf21878c77f4198e4b4614f03d696d89c66c66008d4244e1b99161aac91601f
else
    import_apple_ca DeveloperIDCA 7afc9d01a62f03a2de9637936d4afe68090d2de18d03f29c88cfb0b1ba63587f
    import_apple_ca DeveloperIDG2CA f16cd3c54c7f83cea4bf1a3e6a0819c8aaa8e4a1528fd144715f350643d2df3a
fi

printf '%s' "$certificate" | base64 --decode > "$work/certificate.p12"
security import "$work/certificate.p12" -k "$keychain" -f pkcs12 -P "$password" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" >/dev/null

export ASC_KEY_ID="$NOTARY_KEY_ID" ASC_ISSUER_ID="$NOTARY_ISSUER"
export ASC_KEY_PATH="$work/AuthKey_${ASC_KEY_ID}.p8"
printf '%s' "$NOTARY_KEY_P8" | base64 --decode > "$ASC_KEY_PATH"
if [[ $1 == ios ]]; then
    export APP_STORE_PROFILE_PATH="$work/AppStore.mobileprovision"
    printf '%s' "$APP_STORE_PROFILE_BASE64" | base64 --decode > "$APP_STORE_PROFILE_PATH"
fi
unset certificate password NOTARY_KEY_P8 NOTARY_KEY_ID NOTARY_ISSUER APP_STORE_PROFILE_BASE64
unset APPLE_DISTRIBUTION_P12_BASE64 APPLE_DISTRIBUTION_P12_PASSWORD
unset DEVELOPER_ID_P12 DEVELOPER_ID_P12_PASSWORD
"$IOS_DIR/scripts/$release"
