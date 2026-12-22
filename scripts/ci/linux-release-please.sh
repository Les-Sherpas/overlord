#!/usr/bin/env bash
# `linux-release-please.sh github-release|release-pr`: run the pinned release-please package with this repository's
# release configuration. Only release-pr uses the package's CLI.
# Both run as the release GitHub App, with the token the job's mint step wrote to .ci-tokens/release-please-<command>
# (ci-token.sh), in the `release` environment: github-release creates the v* tag, which the tag ruleset lets only the
# App create, and release-pr opens or updates the release pull request, whose pushes then start the pull request
# gates (the workflow's own token's would not). With DRY_RUN set (a manual run) nothing is created or changed.
#
# github-release leaves the release it cuts a GitHub prerelease, which no overlordd offers or installs
# (crates/overlord/src/upgrade/release.rs skips prereleases): its debs, apt packages and server images do not exist yet.
# release.yml's promote job makes it a full release once every one of them is published. The tag it cut goes to
# $GITHUB_OUTPUT as `tag=vX.Y.Z` only on a push that cut it, not when it already existed or on a main-ref recovery.
# It is read by tag, never off the release list, which GitHub serves seconds stale. The cut adapter accepts only
# $RELEASE_PR at this push's $GITHUB_SHA, or the exact historical commit, tag and notes authorized by the recovery.
#
# github-release is idempotent: a release cut by hand before this pipeline ran makes release-please fail with
# DuplicateReleaseError (after it already relabelled the pull request `autorelease: tagged`). It succeeds only if
# the requested release exists at the intended commit; a tag without its release still fails.
set -euo pipefail
command=${1:?usage: linux-release-please.sh github-release|release-pr}
case $command in
  github-release | release-pr) ;;
  *) echo "FATAL: $command is no release-please command this runs" >&2; exit 1 ;;
esac
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/ci-token.sh"
GH_TOKEN=$(ci_token "release-please-$command")
dry=()
case ${DRY_RUN:-} in '' | 0 | false) ;; *) dry=(--dry-run) ;; esac
if [ "$command" != github-release ]; then
  scripts/ci/release-please/node_modules/.bin/release-please "$command" \
    --token="$GH_TOKEN" \
    --repo-url="$CI_REPO" \
    --target-branch=main \
    --config-file=release-please-config.json \
    --manifest-file=.release-please-manifest.json \
    "${dry[@]}"
  exit
fi

api() {
  curl -fsS -H "Authorization: Bearer $GH_TOKEN" -H 'Accept: application/vnd.github+json' \
    -H 'X-GitHub-Api-Version: 2022-11-28' "$@"
}
# The HTTP status of the release of tag $1: 200 when it exists, 404 when not.
release_code() {
  curl -sS -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $GH_TOKEN" \
    -H 'Accept: application/vnd.github+json' "https://api.github.com/repos/$CI_REPO/releases/tags/$1"
}
output() { if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "$1" >>"$GITHUB_OUTPUT"; else echo "$1"; fi; }

check_tag_commit() {
  local response code target commit
  # The commit resolver can return 422 for a missing tag. Only an exact ref's 404 means absence.
  response=$(curl -sS -w $'\n%{http_code}' -H "Authorization: Bearer $GH_TOKEN" \
    -H 'Accept: application/vnd.github+json' "https://api.github.com/repos/$CI_REPO/git/ref/tags/$tag")
  code=${response##*$'\n'}
  if [ "$code" = 404 ]; then
    case $1 in optional | absent) return 0 ;; esac
  fi
  if [ "$1" = absent ]; then
    echo "FATAL: recovery requires no tag $tag (tag ref HTTP $code)" >&2
    return 1
  fi
  if [ "$code" = 200 ] &&
    target=$(jq -er --arg ref "refs/tags/$tag" --arg sha "$release_sha" '
      select(.ref == $ref) | .object |
      if .type == "commit" and .sha == $sha then "match"
      elif .type == "tag" then "annotated"
      else empty end
    ' <<<"${response%$'\n'*}"); then
    case $target in
      match) return 0 ;;
      annotated)
        if commit=$(api "https://api.github.com/repos/$CI_REPO/commits/refs/tags/$tag" | jq -er '.sha') &&
          [ "$commit" = "$release_sha" ]; then return 0; fi ;;
    esac
  fi
  echo "FATAL: $tag does not resolve to the release commit $release_sha (tag ref HTTP $code)" >&2
  return 1
}

release_sha=${RECOVERY_SHA:-$GITHUB_SHA}
if [ -n "${RECOVERY_SHA:-}" ]; then
  tag=${RECOVERY_TAG:?recovery requires the authorized tag}
  : "${RECOVERY_NOTES_SHA256:?recovery requires the authorized release notes}"
  check_tag_commit absent
else
  tag=v$(jq -er '."."' .release-please-manifest.json)
  check_tag_commit optional
fi
existed=$(release_code "$tag")
case $existed in
  200)
    if [ -n "${RECOVERY_SHA:-}" ]; then
      echo "FATAL: recovery requires no GitHub release for $tag" >&2
      exit 1
    fi ;;
  404) ;;
  *) echo "FATAL: GitHub answered $existed for the release of $tag: cannot tell whether this run cuts it" >&2; exit 1 ;;
esac
status=0
GH_TOKEN="$GH_TOKEN" GITHUB_SHA="$release_sha" node scripts/ci/release-please/cut.cjs "$tag" "${dry[@]}" || status=$?
if [ "$status" -eq 0 ]; then
  if [ "$existed" = 200 ] || [ ${#dry[@]} -gt 0 ]; then
    echo "$tag: no release cut by this run"
    output "tag="
    exit 0
  fi
  for _ in $(seq 20); do
    [ "$(release_code "$tag")" = 200 ] && break
    sleep 3
  done
  release=$(api "https://api.github.com/repos/$CI_REPO/releases/tags/$tag") || {
    echo "FATAL: $tag: release-please succeeded but no release for it showed up within 60 s" >&2
    exit 1
  }
  jq -e '.prerelease == true' <<<"$release" >/dev/null || {
    echo "FATAL: $tag was not cut as a prerelease" >&2
    exit 1
  }
  check_tag_commit required
  if [ -n "${RECOVERY_SHA:-}" ]; then
    echo "$tag is a prerelease; dispatch its immutable tag to ship it"
    output "tag="
  else
    echo "$tag is a prerelease until promote publishes it"
    output "tag=$tag"
  fi
  exit 0
fi
output "tag="

[ "$status" -eq 3 ] && [ -z "${RECOVERY_SHA:-}" ] || exit "$status"
code=$(release_code "$tag")
if [ "$code" != 200 ]; then
  echo "tag $tag exists but its GitHub release does not (HTTP $code): failing" >&2
  exit "$status"
fi
check_tag_commit required
echo "release $tag already exists, nothing to do"
