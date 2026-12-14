#!/usr/bin/env bash
# The API contract: the regenerated openapi.json (`just openapi`, which `just test` holds to the routes) breaks no client
# generated from the merge base of the pull request and its target branch, so a branch behind the target only reports
# its own changes. The workflow's checkout has fetch-depth: 0, so the merge base of HEAD and the target branch is known
# here; .base/ is a worktree of this checkout at it.
set -euo pipefail
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/linux-env-rust.sh"
target_branch=${CI_COMMIT_TARGET_BRANCH:?}
git fetch --no-tags origin "$target_branch"
head=$(git rev-parse HEAD)
merge_base=$(git merge-base "$head" "origin/$target_branch")
rm -rf .base
git worktree add --detach .base "$merge_base"
trap 'git worktree remove --force .base' EXIT
echo "contract diffs against $merge_base, the merge base of $head and origin/$target_branch"
oasdiff breaking .base/openapi.json openapi.json --fail-on ERR --err-ignore .github/oasdiff-err-ignore.txt

# The plugin contract (docs/design/plugin-system/README.md section 8): a breaking change to /api/plugin/v1/ is contract
# major 2, so an ignore entry naming it passes only when the same change adds contract/plugin/v2/, and the manifest and
# bridge schemas are held to the merge base's by scripts/contract-breaking.ts.
if grep -q '/api/plugin/v1/' .github/oasdiff-err-ignore.txt && [ ! -d contract/plugin/v2 ]; then
  echo ".github/oasdiff-err-ignore.txt names /api/plugin/v1/: a breaking change there is contract major 2; add contract/plugin/v2/ or drop the entry" >&2
  exit 1
fi
bun scripts/contract-breaking.ts .base .
