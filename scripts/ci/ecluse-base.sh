#!/usr/bin/env bash
# What this pull request run tested, for écluse (Les-Sherpas/ecluse README.md, "Landed without rebuild"): the checkout is
# refs/pull/<n>/merge, the head merged onto the base as it was when the run started; its first parent is that base, its
# second the head. Written as a notice annotation titled `ecluse-base` on this job's check run, which écluse reads with
# its App token: when every required job recorded the current tip of the base, écluse lands the pull request without a
# queue build, even if it was not rebased. Read from the raw commit, not `HEAD^1`: the parents of a shallow checkout's
# commit are not in the clone. A checkout that is no two-parent merge records nothing (écluse then builds).
set -euo pipefail
commit=$(git cat-file commit HEAD)
parents=$(sed -n 's/^parent //p' <<<"$commit")
tree=$(sed -n '1s/^tree //p' <<<"$commit")
if [ "$(wc -l <<<"$parents")" -ne 2 ] || [ -z "$tree" ]; then
  echo "HEAD $(git rev-parse HEAD) is not a pull request merge: no ecluse-base record"
  exit 0
fi
base=$(sed -n 1p <<<"$parents")
head=$(sed -n 2p <<<"$parents")
echo "::notice title=ecluse-base::base=$base head=$head tree=$tree"
