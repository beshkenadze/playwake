#!/bin/bash
# Run with the 1Password desktop app unlocked and CLI integration enabled.
set +x
set -euo pipefail

if [[ $# != 1 ]]; then
    printf 'Usage: %s <owner/repo>\n' "$0" >&2
    exit 2
fi
repo=$1
command -v op >/dev/null
command -v gh >/dev/null
gh auth status --hostname github.com >/dev/null

tmp=$(mktemp -d)
chmod 700 "$tmp"
trap 'rm -rf -- "$tmp"' EXIT
umask 077

# Read all inputs first, so a missing 1Password field cannot leave a partial setup.
op read --no-newline 'op://Developer/App Store Connect Notary Key/key-id' > "$tmp/ASC_KEY_ID"
op read --no-newline 'op://Developer/App Store Connect Notary Key/issuer-id' > "$tmp/ASC_ISSUER_ID"
op read --no-newline 'op://Developer/App Store Connect Notary Key/AuthKey.p8' > "$tmp/ASC_KEY_P8"
op read --no-newline 'op://Developer/Playwake Apple Distribution/certificate.p12' | base64 | tr -d '\r\n' > "$tmp/APPLE_DISTRIBUTION_P12_BASE64"
op read --no-newline 'op://Developer/Playwake Apple Distribution/password' > "$tmp/APPLE_DISTRIBUTION_P12_PASSWORD"
op read --no-newline 'op://Developer/Playwake Apple Distribution/AppStore.mobileprovision' | base64 | tr -d '\r\n' > "$tmp/APPLE_APP_STORE_PROFILE_BASE64"
op read --no-newline 'op://Developer/Playwake Developer ID Application/certificate.p12' | base64 | tr -d '\r\n' > "$tmp/APPLE_DEVELOPER_ID_P12_BASE64"
op read --no-newline 'op://Developer/Playwake Developer ID Application/password' > "$tmp/APPLE_DEVELOPER_ID_P12_PASSWORD"
op read --no-newline 'op://Private/Zamok/api-key' > "$tmp/ZAMOK_API_KEY"

for secret in "$tmp"/*; do
    [[ -s "$secret" ]] || { printf 'Empty secret: %s\n' "${secret##*/}" >&2; exit 1; }
done
for secret in "$tmp"/*; do
    gh secret set "${secret##*/}" --repo "$repo" --env apple-release < "$secret"
done
