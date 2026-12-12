# Sourced by every build step of macos-release.yaml after the first: the tag, the version, whether this run publishes
# (PUBLISH), whether the release already carries its runtime (PUBLISHED, set by the step that looks), and the tree the
# release is built from (TREE: the workspace, or the tag's own tree on a manual run), which this leaves as the current
# directory. SCRIPTS is where this workflow's scripts stay (an old tag's tree has none).
SCRIPTS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$SCRIPTS/macos-env.sh"
. "$HOME/release.env"
export TAG VERSION TREE PUBLISH SCRIPTS
cd "$TREE"
