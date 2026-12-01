#!/bin/bash
set -euo pipefail

repo=${GITHUB_REPOSITORY:?}
tag=${GITHUB_REF_NAME:?}
metadata=${IOS_APP_METADATA:?}
version=${tag#v}
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
filename="Playwake-$version.ipa"
branch=altstore
file=altstore-source.json
root=$(cd "$(dirname "$0")/.." && pwd)

# Read the published asset, so the feed never points to a draft or to an IPA
# that did not make it through the single GitHub Release publisher.
release=$(gh api "repos/$repo/releases/tags/$tag")
entry=$(jq -erc --arg name "$filename" --arg version "$version" --argjson app "$metadata" '
    select(.draft == false and .published_at != null) | .published_at as $date
    | .assets[] | select(.name == $name and (.digest | test("^sha256:[0-9a-f]{64}$")))
    | select($app.version == $version and ($app.buildVersion | test("^[1-9][0-9]*$")))
    | {version: $version, buildVersion: $app.buildVersion, date: $date,
       downloadURL: .browser_download_url, size: .size,
       sha256: (.digest | sub("^sha256:"; "")), minOSVersion: $app.minOSVersion}' <<<"$release")

head=$(gh api "repos/$repo/git/ref/heads/$branch" --jq .object.sha)
current=$(gh api "repos/$repo/contents/$file?ref=$head" --jq .content | base64 --decode)
updated=$(jq -e --argjson previous "$current" --argjson new "$entry" --argjson app "$metadata" '
    .apps[0].bundleIdentifier as $id
    | select($id == $app.bundleIdentifier and $id == $previous.apps[0].bundleIdentifier)
    | .apps[0].appPermissions = $app.appPermissions
    | .apps[0].versions = (
        ($previous.apps[0].versions | map(select(.version != $new.version or .buildVersion != $new.buildVersion))) + [$new]
        | sort_by([(.version | split(".") | map(tonumber)), (.buildVersion | tonumber)]) | reverse
      )' "$root/$file")

if [[ "$updated" == "$current" ]]; then
    printf 'AltStore source already includes %s.\n' "$tag"
    exit 0
fi

contents=$(printf '%s\n' "$updated" | base64 | tr -d '\r\n')
jq -n --arg repo "$repo" --arg branch "$branch" --arg head "$head" --arg file "$file" \
    --arg message "Update Playwake iOS source for $tag" --arg contents "$contents" \
    '{query: "mutation($input: CreateCommitOnBranchInput!) { createCommitOnBranch(input: $input) { commit { url signature { isValid } } } }",
      variables: {input: {branch: {repositoryNameWithOwner: $repo, branchName: $branch},
                           expectedHeadOid: $head, message: {headline: $message},
                           fileChanges: {additions: [{path: $file, contents: $contents}]}}}}' |
    gh api graphql --input - | jq -er '.data.createCommitOnBranch.commit | select(.signature.isValid) | .url'
