#!/usr/bin/env bash
# The API contract: the regenerated openapi.json (`just openapi`, which `just test` holds to the routes) breaks no client
# generated from the merge base of the pull request and its target branch, so a branch behind the target only reports
# its own changes. .base/ holds the head's history and origin/$CI_COMMIT_TARGET_BRANCH, cloned by linux-rust.yaml's
# merge-base step as root: safe.directory lets this step's uid read it.
set -euo pipefail
. .woodpecker/scripts/linux-env-rust.sh
base_git() { git -c safe.directory="$PWD/.base" -C .base "$@"; }
head=$(base_git rev-parse HEAD)
merge_base=$(base_git merge-base "$head" "origin/${CI_COMMIT_TARGET_BRANCH:?}")
base_git checkout --quiet --detach "$merge_base"
echo "contract diffs against $merge_base, the merge base of $head and origin/$CI_COMMIT_TARGET_BRANCH"
oasdiff breaking .base/openapi.json openapi.json --fail-on ERR --err-ignore .github/oasdiff-err-ignore.txt

# The plugin contract (docs/design/plugin-system/README.md section 8): a breaking change to /api/plugin/v1/ is contract
# major 2, so an ignore entry naming it passes only when the same change adds contract/plugin/v2/, and the manifest and
# bridge schemas are held to the merge base's by scripts/contract-breaking.ts.
if grep -q '/api/plugin/v1/' .github/oasdiff-err-ignore.txt && [ ! -d contract/plugin/v2 ]; then
  echo ".github/oasdiff-err-ignore.txt names /api/plugin/v1/: a breaking change there is contract major 2; add contract/plugin/v2/ or drop the entry" >&2
  exit 1
fi
bun scripts/contract-breaking.ts .base .
