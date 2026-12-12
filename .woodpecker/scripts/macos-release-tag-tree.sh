#!/usr/bin/env bash
# The fetch step of a manual macos-release run that names a TAG: the tag's own tree next to the workspace (the run was
# started on a branch), which becomes the TREE every later step builds in. The workspace keeps the workflow's scripts;
# the tag's tree keeps its own build.sh and build-app.sh, whatever its age. The clone step's credentials do not outlive
# it on this backend, so the fetch and the checkout authenticate with the read token the mint step wrote (ci-token.sh,
# kept for the step that looks at the release) in a header that lives in this script's environment and nowhere else.
set -euo pipefail
. "$HOME/release.env"
[ "$TREE_FROM_TAG" = 1 ] || { echo "no tag to fetch: building the checkout"; exit 0; }
. "$(dirname "${BASH_SOURCE[0]}")/ci-token.sh"
GH_TOKEN=$(ci_token release-read keep)
auth="$(printf 'x-access-token:%s' "$GH_TOKEN" | base64 | tr -d '\n')"
# The clone is partial: checking the tag out fetches its files from the remote, so the checkout needs the header too.
# git reads it from its environment: an argument would show the token to every process list on the host.
export GIT_CONFIG_COUNT=1
export GIT_CONFIG_KEY_0="http.https://github.com/.extraheader"
export GIT_CONFIG_VALUE_0="AUTHORIZATION: basic $auth"
git fetch --no-tags origin "+refs/tags/$TAG:refs/tags/$TAG"
tree=$HOME/tag-tree
git worktree add --detach "$tree" "refs/tags/$TAG"
printf 'TREE=%q\n' "$tree" >>"$HOME/release.env"
git -C "$tree" log -1 --format='%H %s'
