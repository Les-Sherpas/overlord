#!/usr/bin/env bash
# The first step of macos-release.yaml: which tag this run builds, from which tree, and whether it publishes. The
# answers go to $HOME/release.env, which macos-release-env.sh gives every later step.
#   tag event      the pushed vX.Y.Z tag, built from the workspace Woodpecker cloned at it; publishes.
#   manual         the TAG variable (re-runs a failed release, or adds the app to a release cut before this existed),
#                  built from that tag's own tree (macos-release-tag-tree.sh) whatever the branch the run was started on;
#                  publishes unless the DRY_RUN variable is set (1). macos-release.yaml starts no manual run without TAG.
#   anything else  (a pull request that touches the release build) a dry run of the checkout: the same build and
#                  checks under the Cargo.toml version, nothing uploaded, and no release secret exists for it.
set -euo pipefail

publish=1
tree=$PWD
tree_from_tag=0
case ${CI_PIPELINE_EVENT:?} in
  tag) tag=${CI_COMMIT_TAG:?} ;;
  manual)
    tag=${TAG:-}
    case ${DRY_RUN:-} in '' | 0 | false) ;; *) publish=0 ;; esac
    ;;
  *)
    tag=
    publish=0
    ;;
esac

if [ -n "$tag" ]; then
  [[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: '$tag' is not a vX.Y.Z tag" >&2; exit 1; }
  if [ "$CI_PIPELINE_EVENT" = manual ]; then tree_from_tag=1; fi
else
  publish=0
  version=$(cd "$tree" && sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
  tag=v$version
fi

{
  printf 'TAG=%q\n' "$tag"
  printf 'VERSION=%q\n' "${tag#v}"
  printf 'TREE=%q\n' "$tree"
  printf 'PUBLISH=%q\n' "$publish"
  printf 'TREE_FROM_TAG=%q\n' "$tree_from_tag"
} >"$HOME/release.env"
cat "$HOME/release.env"
