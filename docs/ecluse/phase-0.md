# écluse phase 0: what was measured

Throwaway private repository `Les-Sherpas/mq-spike` (archived when idle, never deleted), one-step Woodpecker pipeline
(`ci/woodpecker/push/mq`), throwaway App `ecluse-spike`. Design under test: `designs/merge-queue-service.md` §2.2, §3.

## Run 1, 2026-12-14 (before the service existed; raw logs in the spike session's `evidence/`)

| | Assumption | Result |
|---|---|---|
| a | An App-token push of `mq/main/<entry>` triggers Woodpecker; the result lands as a commit status on that SHA | **Pass.** Push to final status 6 to 14 s for a one-step pipeline. `require_approval: forks` asks for no click. Statuses are created by the account that activated the repo, not by the App: checks are matched by name only. Woodpecker posts several `pending` statuses before the final one: judge the latest per name (`ci::from_github`). |
| b | GitHub's API squash merge gives the tree `git merge-tree` + `commit-tree` gives | **Fail as stated, 9 of 60 pull requests disagree, all renames.** A rename-blind 3-way merge (`git merge -s resolve`) agrees with GitHub on 60 of 60 (46 trees identical, 14 refusals identical). écluse therefore builds candidates with `-s resolve` (`git.rs`, test `an_edit_of_a_file_the_base_renamed_conflicts_as_github_refuses_it`) and keeps the tree check. |
| c | *Restrict updates* blocks a non-bypass user's merge and push, and lets the App merge | Blocking: **pass** (merge 405, push GH013). App merge under the rulesets: **not proven** (c4 confounded by c3). The App's direct push of a PR head to the base passed the `pull_request` rule (it counts as a push of a pull request's commit) and marked the PR merged: an écluse bug could land an unreviewed PR, so the App's key is the crown jewel (custody: state dir, 0600, never in chat). |

## Run 2, with écluse itself, 2026-12-16

App `les-sherpas-ecluse` (id 6249984) installed on `mq-spike` only; the throwaway ruleset "ecluse: updates" bypasses it
alone, "mergeability" (PR required, squash only) bypasses nobody. `ecluse serve` (release build of main `ac4f0af`) ran
as a throwaway process, `poll_seconds = 5`, `queue_checks = ["ci/woodpecker/push/mq"]` (a one-step Woodpecker pipeline,
Woodpecker freshly moved to GKE), `check_timeout_minutes = 15`. Ten PRs per batch, each adding one file, one of them
adding `FAIL` (the pipeline's red). Numbers from `ecluse metrics` over each batch's events; times in seconds.

| | Batch a, depth 1 (#64–#73) | Batch b, depth 3 (#74–#83) |
|---|---|---|
| Landed / ejected | 9 / 1 (`checks_failed`, #68) | 8 / 2 (`checks_failed` #77; `timeout` #82, below) |
| Labelled to last landing | 172 | 90 |
| Queue to land p50 / p90 / max | 87 / 147 / 147 | 38 / 71 / 71 |
| Build (push to green) p50 / p90 | 18 / 21 | 29 / 32 |
| Pass to land p50 / max | 0 / 0 | 0 / 10 |
| Builds per landing | 1.11 | 1.25 |
| Tree check halts | 0 of 9 | 0 of 8 |

**Closed from run 1:**
- **c4, the App's API merge under both rulesets: pass.** All 17 merges are `merged_by les-sherpas-ecluse[bot]`; their
  rule suites read `bypass` (only "ecluse: updates" bypassed, "mergeability" evaluated and passed through the PR).
- **The tree check held on every landing:** each squash GitHub made has the candidate's tree, on the tip écluse built on.

**Observed behaviour:**
- A red candidate: ejected within one pass of its status, with a PR comment linking the red pipeline, a failed
  `écluse` check run on the head, and the `queue` label removed. In batch b the red entry was the last of its window,
  so nothing behind it was rebuilding (`rebuilds` 0); the rebuild path is covered by
  `engine::tests::a_red_build_ejects_its_entry_and_rebuilds_the_ones_behind_it_without_it`.
- GitHub answered **500** to one merge (#81): logged, asked again next pass, landed. No double merge.
- **A lost status:** Woodpecker pipeline #25 for `mq/main/20` (#82) finished `success`, but its final commit status never
  reached GitHub (it stayed `pending`). écluse waited and ejected it as `timeout` after 15 min, as designed. Woodpecker's
  status reporting after its GKE move is the cause, not the queue; a lost status costs one `check_timeout_minutes`. For
  the product repositories, keep `check_timeout_minutes` near the pipeline's p90 plus margin, not the default 60.
- Depth 3 landed its batch about twice as fast as depth 1 (90 s against 172 s) at +0.14 builds per landing, with builds slower under the
  parallel load (29 s against 18 s): what the replay in `designs/merge-queue-algorithm-woodpecker.md` predicts.
- Every `mq/main/<id>` branch was deleted after its entry landed or left; run 1's four `mq/main/*` leftovers remain.

`mq-spike` is archived after this run.
