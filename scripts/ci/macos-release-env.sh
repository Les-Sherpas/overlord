# Sourced by every build step of .github/workflows/release.yml after the first: the tag, the version, whether this run publishes
# (PUBLISH), whether the release already carries its runtime (PUBLISHED, set by the step that looks), and the tree the
# release is built from (TREE: the checkout, which the workflow checked the tag out at), which this leaves as the current
# directory. SCRIPTS is where this workflow's scripts stay.
SCRIPTS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$SCRIPTS/macos-env.sh"
. "$HOME/release.env"
export TAG VERSION TREE PUBLISH SCRIPTS
cd "$TREE"
