#!/usr/bin/env bash
# The first step of the release's macOS job: which tag this run builds and whether it publishes. The answers go to
# $HOME/release.env, which macos-release-env.sh gives every later step. The workflow checks the tag out, so the tree is
# always the checkout; a pull request that touches the release build is the dry run of its own checkout: the same build
# and checks under the Cargo.toml version, nothing uploaded, and no release secret exists for it.
set -euo pipefail

publish=1
tree=$PWD
case ${CI_PIPELINE_EVENT:?} in
  tag)
    tag=${CI_COMMIT_TAG:?}
    case ${DRY_RUN:-} in '' | 0 | false) ;; *) publish=0 ;; esac
    ;;
  *)
    tag=
    publish=0
    ;;
esac

if [ -n "$tag" ]; then
  [[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: '$tag' is not a vX.Y.Z tag" >&2; exit 1; }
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
} >"$HOME/release.env"
cat "$HOME/release.env"
