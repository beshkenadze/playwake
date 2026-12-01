#!/bin/bash
# Run with the 1Password desktop app unlocked and CLI integration enabled.
set +x
set -euo pipefail

if [[ $# != 0 ]]; then
    printf 'Usage: %s\n' "$0" >&2
    exit 2
fi
repo=bshk-app/playwake
command -v op >/dev/null
command -v gh >/dev/null
gh auth status --hostname github.com >/dev/null

tmp=$(mktemp -d)
chmod 700 "$tmp"
trap 'rm -rf -- "$tmp"' EXIT
umask 077

# Read all inputs first, so a missing 1Password field cannot leave a partial setup.
op read --no-newline 'op://Developer/Playwake Apple Distribution/certificate.p12' | base64 | tr -d '\r\n' > "$tmp/APPLE_DISTRIBUTION_P12_BASE64"
op read --no-newline 'op://Developer/Playwake Apple Distribution/password' > "$tmp/APPLE_DISTRIBUTION_P12_PASSWORD"

for secret in "$tmp"/*; do
    [[ -s "$secret" ]] || { printf 'Empty secret: %s\n' "${secret##*/}" >&2; exit 1; }
done
for secret in "$tmp"/*; do
    gh secret set "${secret##*/}" --repo "$repo" --env apple-release < "$secret"
done
