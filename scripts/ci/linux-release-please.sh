#!/usr/bin/env bash
# `linux-release-please.sh github-release|release-pr`: one command of the release-please CLI that
# scripts/ci/release-please/ installs, on this repository's main, with the repository's config and manifest.
# The token is the one the workflow's mint step wrote for this command (ci-token.sh): the GitHub App
# les-sherpas-woodpecker-ci on this repository; with DRY_RUN set (a manual run) nothing is created or changed.
#
# github-release is idempotent: a release cut by hand before this pipeline ran makes release-please fail with
# DuplicateReleaseError (after it already relabelled the pull request `autorelease: tagged`). When every duplicate tag
# it names has its GitHub Release, there is nothing left to do and the step succeeds; a tag without its release still
# fails.
set -euo pipefail
command=${1:?usage: linux-release-please.sh github-release|release-pr}
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/ci-token.sh"
GH_TOKEN=$(ci_token "release-please-$command")
dry=()
case ${DRY_RUN:-} in '' | 0 | false) ;; *) dry=(--dry-run) ;; esac
run() {
  scripts/ci/release-please/node_modules/.bin/release-please "$command" \
    --token="$GH_TOKEN" \
    --repo-url="$CI_REPO" \
    --target-branch=main \
    --config-file=release-please-config.json \
    --manifest-file=.release-please-manifest.json \
    "${dry[@]}"
}
if [ "$command" != github-release ]; then
  run
  exit
fi

log=$(mktemp)
trap 'rm -f "$log"' EXIT
set +e
run 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
set -e
[ "$status" -eq 0 ] && exit 0

mapfile -t tags < <(grep -oE 'Duplicate release tag: [^[:space:]]+' "$log" | sed 's/^Duplicate release tag: //' | sort -u)
[ "${#tags[@]}" -gt 0 ] || exit "$status"
for tag in "${tags[@]}"; do
  code=$(curl -sS -o /dev/null -w '%{http_code}' \
    -H "Authorization: Bearer $GH_TOKEN" \
    -H 'Accept: application/vnd.github+json' \
    "https://api.github.com/repos/$CI_REPO/releases/tags/$tag")
  if [ "$code" != 200 ]; then
    echo "tag $tag exists but its GitHub release does not (HTTP $code): failing" >&2
    exit "$status"
  fi
done
echo "release ${tags[*]} already exists, nothing to do"
