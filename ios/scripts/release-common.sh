# Shared by the release scripts; sourced, not run.
# Manual releases use the nearest v* tag and commit count. GitHub Actions
# supplies the triggering tag and a build number checked against ASC.

IOS_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
TEAM_ID=Q8H6GWJ658
BUNDLE_ID=app.bshk.playwake
OUT="$IOS_DIR/build/release"

die() { printf 'error: %s\n' "$*" >&2; exit 1; }

require_env() {
    local name
    for name; do
        [[ -n "${!name:-}" && "${!name}" != av://* ]] ||
            die "$name is not set; run this script through: av run --profile apple-release -- $0"
    done
}

# Sets VERSION and BUILD. A release must come from committed, full history.
release_inputs() {
    local changes tag
    changes=$(git -C "$IOS_DIR" status --porcelain) || die "git status failed"
    [[ -z "$changes" ]] || die "commit the working tree first"
    [[ "$(git -C "$IOS_DIR" rev-parse --is-shallow-repository)" == false ]] ||
        die "a shallow clone gives wrong build numbers"
    if [[ -n "${PLAYWAKE_RELEASE_TAG:-}" ]]; then
        tag=$PLAYWAKE_RELEASE_TAG
        [[ $(git -C "$IOS_DIR" rev-parse --verify "refs/tags/$tag^{commit}") == "$(git -C "$IOS_DIR" rev-parse HEAD)" ]] ||
            die "release tag $tag does not point to HEAD"
    else
        tag=$(git -C "$IOS_DIR" describe --tags --abbrev=0 --match 'v[0-9]*') || die "no v* tag"
    fi
    VERSION=${tag#v}
    [[ $VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "tag $tag is not vMAJOR.MINOR.PATCH"
    BUILD=${PLAYWAKE_RELEASE_BUILD:-$(git -C "$IOS_DIR" rev-list --count HEAD)}
    [[ $BUILD =~ ^[1-9][0-9]{0,3}$ ]] || die "invalid build number: $BUILD"
    printf 'note: Playwake %s (%s)\n' "$VERSION" "$BUILD" >&2
}

# Sets ASC_AUTH: lets xcodebuild create signing certificates and profiles with
# the App Store Connect API key instead of an Xcode account.
asc_auth() {
    require_env ASC_KEY_ID ASC_ISSUER_ID
    ASC_KEY_PATH=${ASC_KEY_PATH:-"$HOME/.appstoreconnect/private_keys/AuthKey_${ASC_KEY_ID}.p8"}
    [[ -f "$ASC_KEY_PATH" ]] || die "missing App Store Connect key file AuthKey_<ASC_KEY_ID>.p8"
    ASC_AUTH=(-allowProvisioningUpdates
        -authenticationKeyPath "$ASC_KEY_PATH"
        -authenticationKeyID "$ASC_KEY_ID"
        -authenticationKeyIssuerID "$ASC_ISSUER_ID")
}

# In a git worktree Tuist needs an ios/Tuist directory to find the project root.
generate_project() {
    local made=0
    if [[ ! -e "$IOS_DIR/Tuist" ]]; then
        mkdir "$IOS_DIR/Tuist"
        made=1
    fi
    local status=0
    (cd "$IOS_DIR" && tuist generate --no-open) || status=$?
    if [[ $made == 1 ]]; then rmdir "$IOS_DIR/Tuist"; fi
    [[ $status == 0 ]] || die "tuist generate failed"
}
