#!/bin/bash
set -euo pipefail

version=${1:?usage: publish-playwake-cask.sh VERSION SHA256}
sha256=${2:?usage: publish-playwake-cask.sh VERSION SHA256}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && $sha256 =~ ^[0-9a-f]{64}$ ]] || {
    echo 'Expected a release version and a lowercase SHA-256 digest' >&2
    exit 1
}
if [[ -z ${TAP_GITHUB_TOKEN:-} ]]; then
    echo '::warning::TAP_GITHUB_TOKEN is missing. The Homebrew cask was not updated.'
    exit 0
fi
export GH_TOKEN="$TAP_GITHUB_TOKEN"
unset TAP_GITHUB_TOKEN

root=$(cd "$(dirname "$0")/.." && pwd)
tap=bshk-app/homebrew-tap
file=Casks/playwake.rb
contents=$(sed -e "s/@VERSION@/$version/g" -e "s/@SHA256@/$sha256/g" "$root/packaging/homebrew/playwake.rb.in" | base64 | tr -d '\r\n')
head=$(gh api "repos/$tap/git/ref/heads/main" --jq .object.sha)
if current=$(gh api "repos/$tap/contents/$file?ref=$head" --jq .content 2>/dev/null); then
    current=$(printf '%s' "$current" | tr -d '\r\n')
    if [[ "$current" == "$contents" ]]; then
        printf 'The Homebrew cask already points to Playwake %s.\n' "$version"
        exit 0
    fi
fi

# GitHub signs commits made by this mutation. The expected head prevents
# overwriting concurrent tap changes.
jq -n --arg repository "$tap" --arg head "$head" --arg file "$file" \
    --arg message "Update Playwake to $version" --arg contents "$contents" \
    '{query: "mutation($input: CreateCommitOnBranchInput!) { createCommitOnBranch(input: $input) { commit { url signature { isValid } } } }",
      variables: {input: {branch: {repositoryNameWithOwner: $repository, branchName: "main"},
                           expectedHeadOid: $head, message: {headline: $message},
                           fileChanges: {additions: [{path: $file, contents: $contents}]}}}}' |
    gh api graphql --input - | jq -er '.data.createCommitOnBranch.commit | select(.signature.isValid) | .url'
