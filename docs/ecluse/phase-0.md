# écluse phase 0: what was measured

Throwaway private repository `Les-Sherpas/mq-spike` (archived when idle, never deleted), one-step Woodpecker pipeline
(`ci/woodpecker/push/mq`), throwaway App `ecluse-spike`. Design under test: `designs/merge-queue-service.md` §2.2, §3.

## Run 1, 2026-12-14 (before the service existed; raw logs in the spike session's `evidence/`)

| | Assumption | Result |
|---|---|---|
| a | An App-token push of `mq/main/<entry>` triggers Woodpecker; the result lands as a commit status on that SHA | **Pass.** Push to final status 6 to 14 s for a one-step pipeline. `require_approval: forks` asks for no click. Statuses are created by the account that activated the repo, not by the App: checks are matched by name only. Woodpecker posts several `pending` statuses before the final one: judge the latest per name (`ci::from_github`). |
| b | GitHub's API squash merge gives the tree `git merge-tree` + `commit-tree` gives | **Fail as stated, 9 of 60 pull requests disagree, all renames.** A rename-blind 3-way merge (`git merge -s resolve`) agrees with GitHub on 60 of 60 (46 trees identical, 14 refusals identical). écluse therefore builds candidates with `-s resolve` (`git.rs`, test `an_edit_of_a_file_the_base_renamed_conflicts_as_github_refuses_it`) and keeps the tree check. |
| c | *Restrict updates* blocks a non-bypass user's merge and push, and lets the App merge | Blocking: **pass** (merge 405, push GH013). App merge under the rulesets: **not proven** (c4 confounded by c3). The App's direct push of a PR head to the base passed the `pull_request` rule (it counts as a push of a pull request's commit) and marked the PR merged: an écluse bug could land an unreviewed PR, so the App's key is the crown jewel (custody: state dir, 0600, never in chat). |

## Run 2, with écluse itself (this PR)

Procedure, on the server, with the new App installed on `mq-spike` only and the throwaway ruleset's bypass switched to it
(`mq-spike` is not managed in sherpas-infrastructure):

1. `ecluse.toml`: `poll_seconds = 5`, queue `Les-Sherpas/mq-spike#main`, `queue_checks = ["ci/woodpecker/push/mq"]`.
2. App merge under both rulesets (closes c4): label one open PR `queue`; expect `landed` and the tree check equal.
3. Depth 1 then depth 3, ten PRs each, one of them red (a `FAIL` file, as run 1's `CF`): `ecluse metrics` prints queue to
   land, build time, builds per landing, red rate.
4. Record the numbers below, archive `mq-spike`.

Results: see the pull request description (filled from `ecluse metrics` once the App is installed).
