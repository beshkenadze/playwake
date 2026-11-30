#!/bin/bash
# Checks release_inputs in throwaway repositories:
#   bash ios/scripts/tests/release-common-test.sh
set -uo pipefail
COMMON="$(cd "$(dirname "$0")/.." && pwd)/release-common.sh"
failures=0

# $1 name, $2 expected exit status, $3 setup commands run inside a fresh repo.
check() {
    local repo status
    repo=$(mktemp -d)
    (cd "$repo" && git init -q && git -c user.name=t -c user.email=t@t commit -q --allow-empty -m one &&
        eval "$3") >/dev/null 2>&1
    (source "$COMMON"; IOS_DIR="$repo"; release_inputs) >/dev/null 2>&1
    status=$?
    rm -rf -- "$repo"
    if [[ $status != "$2" ]]; then
        printf 'FAIL %s: exit %s, expected %s\n' "$1" "$status" "$2"
        failures=$((failures + 1))
    else
        printf 'ok   %s\n' "$1"
    fi
}

check "release tag" 0 'git tag v1.2.3'
check "prerelease tag" 1 'git tag v1.3.0-rc.1'
check "dirty tree" 1 'git tag v1.2.3 && touch new-file'
check "unreadable index" 1 'git tag v1.2.3 && printf junk > "$(git rev-parse --git-dir)/index"'
exit $((failures > 0))
