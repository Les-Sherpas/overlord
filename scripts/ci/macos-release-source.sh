#!/usr/bin/env bash
# The first step of the release's macOS job: which tag this run builds and whether it publishes. The answers go to
# $HOME/release.env, which macos-release-env.sh gives every later step. The workflow checks the tag out, so the tree is
# always the checkout; a dispatched dry run (DRY_RUN) builds and checks everything and uploads nothing.
set -euo pipefail

[ "${CI_PIPELINE_EVENT:?}" = tag ] || { echo "FATAL: $CI_PIPELINE_EVENT is no event the macOS release builds on" >&2; exit 1; }
tag=${CI_COMMIT_TAG:?}
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: '$tag' is not a vX.Y.Z tag" >&2; exit 1; }
publish=1
case ${DRY_RUN:-} in '' | 0 | false) ;; *) publish=0 ;; esac

{
  printf 'TAG=%q\n' "$tag"
  printf 'VERSION=%q\n' "${tag#v}"
  printf 'TREE=%q\n' "$PWD"
  printf 'PUBLISH=%q\n' "$publish"
} >"$HOME/release.env"
cat "$HOME/release.env"
