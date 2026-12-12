# SubmitQueue as the merge queue for overlord and vigie

Base: `main` at e5271441 (#943). Docs only. Ticket `submitqueue-trial`. Trial of [uber/submitqueue](https://github.com/uber/submitqueue)
at ef0e72f (2026-12-04), Apache-2.0.

This plan is the go/no-go input for the owner. Nothing here is switched on: SubmitQueue never pushed to `main` of overlord or
vigie during the trial, and no branch protection, ruleset or setting of either repository changed.

## Verdict

**Defer.** SubmitQueue does what it claims where the trial could run it: on the fake and local-git rungs it batched,
speculated and isolated failures correctly, and in shadow it read overlord's real pull requests fine. But on overlord
today it would add a build to every merge, and it leaves the 13 h p90 where it is:

- Today a session merges right after its rebase, without waiting for CI (the owner's rule; #942 and #943 merged while their
  `ci` run was still going). SubmitQueue always builds the combination before it lands: one more large-runner build per
  pull request, 4–7 min plus the wait for the single large slot.
- The 13 h p90 is, on the evidence below, review and ticket waiting rather than merge mechanics. SubmitQueue removes the
  one-grant-per-lane step and nothing else.
- What it would buy is a `main` that is always the tested combination. `ci.yml` does not run on `main`, so the trial
  could not count how often today's procedure leaves it red; 10 of 235 PR runs failed in the window, causes not traced.
- The two parts that matter most for us, the `github` merger landing a private PR and the `workflow_dispatch` build on
  the Hetzner runners, were not run: they need a token scoped to the sandbox repository alone, and none existed during
  the trial.

Revisit when one of these changes: a second large runner (so speculative builds run beside PR runs), a red `main` from
two PRs that passed separately, or a SubmitQueue release with production wiring. The switch below is written so that
it can be picked up then.

## What SubmitQueue is

Three Go services and two MySQL 8 databases, nothing else (the message queue is SQL tables, no broker):

| Piece | Role |
|---|---|
| gateway | gRPC entry point: `Land`, `Cancel`, status, list, history. No authentication of its own. |
| orchestrator | The pipeline: validate → batch → dependency analysis → speculate → build → land → conclude, each stage a consumer on the SQL queue. |
| Runway | Stateless lander: a dry-run mergeability check at validation, then the committing merge. |
| mysql-app, mysql-queue | Requests, batches, builds, speculation paths; queue messages, offsets, leases. |

Pluggable per queue (`profiles.yaml`, `merge.yaml`): change provider (`github` reads PR metadata and files through
GraphQL), conflict analyzer (`pathoverlap` by file or directory, `all`, `none`, Tango), build runner (`githubactions`,
`buildkite`, `fake`), merger (`github`, `git`, `noop`), scorer and the speculation build budget.

- **Validation** is not a push trigger and not GitHub checks. The `githubactions` runner calls `workflow_dispatch` on a
  workflow read from a trusted ref, with inputs `sq_base_uris` (the in-flight changes assumed to land first) and
  `sq_head_uris` (the batch under test), then polls that run by id. The workflow applies both lists itself on top of
  `main`. One dispatched run per speculation path; `speculator.buildBudget` caps how many run at once.
- **Landing.** The `github` merger calls GitHub's asynchronous merge API on the pull request (`direct_merge`, squash):
  GitHub records the PR as merged, applies its own branch rules, and lands a GitHub stack as one operation. The `git`
  merger cherry-picks and pushes with a token instead: the PR stays open and is never marked merged.
- **Stacks.** One land request carries an ordered list of PR URIs and lands all or none. Under the `github` merger it
  must be a real GitHub stack: the bottom PR based on `main`, no gap, in order. `Depends on #n` across separate PRs has
  no native meaning.
- **Enqueue.** Only through the gateway's gRPC `Land` call (a CLI ships). No webhook, no label trigger.
- **Maturity.** Repository created 2026-01, daily commits, 261 stars, 52 open issues, no release or tag; README: "under
  active development". The reference servers are demo-grade wiring: anonymous MySQL volumes (a restart forgets every
  request), queue names hard-coded in `MQ_TENANTS` and `queues.yaml`, a gateway with no auth, Bazel as the only build
  (plain `go build` of the three servers works).

## Trial

### Phase 2: sandbox (this Mac, docker compose project `sqtrial`, no shared infra)

Fake and local-git rungs (no credential):

| Scenario | Result |
|---|---|
| 8 synthetic changes, fake build | all landed in 13 s; overlapping ones speculated (`building ×3`) |
| 10 changes over 4 folders, real cherry-pick and push into a bare repo | all landed in 14 s, linear squash history, authors kept |
| two changes creating the same file + two disjoint | first landed, second `error: merge conflict` (terminal, no automatic retry), disjoint two landed |
| 10 changes, #3 and #6 fail their build | #3 and #6 rejected; #7 and #8, which depended on #3, still landed: the "#3 fails" path was built in parallel |

GitHub rung (`spare-cycles/submitqueue-sandbox`, Hetzner runners, `github` merger, `githubactions` runner):

Not run: both steps need a fine-grained token scoped to `spare-cycles/submitqueue-sandbox` alone (Contents,
Pull requests, Actions and Workflows read-write). The first token issued reached every spare-cycles repository and was
deleted; no sandbox-only token existed during the trial. Not tested therefore:

- the `githubactions` runner dispatching the sandbox's `ci.yml` on the Hetzner runners and reading the run's result;
- the `github` merger landing a private PR through GitHub's asynchronous merge API (squash, PR marked merged), and a
  stack of two landing as one operation;
- a semantic conflict (two PRs that pass alone and fail together) caught by the combined build.

The scenario is written but lives only on the trial's Mac, outside any repository: a sandbox commit with a dispatchable
`ci.yml`, the `apply-sq.sh` step that applies `sq_base_uris` then `sq_head_uris`, and a test script with a failure
marker, a pair of incompatible modules and a sorted registry that conflicts on overlapping inserts.

### Phase 3: shadow on overlord (read-only token, noop merger)

The shadow stack ran with the `github` change provider on a read-only token, the `pathoverlap` analyzer by file and the
noop merger: it reads the real PRs and computes batches and dependencies, and pushes nothing anywhere.

- **Replay** of the 53 PRs merged between 2026-12-05 14:43 and 2026-12-06 11:57 UTC: every one was accepted (metadata
  and file lists read fine on a private repo), and SubmitQueue recorded 50 dependency edges, each on a really shared
  file. 9 of 53 PRs share a file with a PR merged in the 9 minutes before; the longest dependency chain is 4; the hot
  files are `DESIGN.md` and the `config-get` golden.
- **Live** watcher (`gh` read-only, 90 s poll) submitted each open non-draft head with a green `ci` run and logged the
  real merges. From 2026-12-06 12:27 to 13:37 UTC it saw 8 real merges (#942, #943, #947, #948, #950, #951, #952,
  #954), opened 1.5 to 12 minutes before; 7 of them merged with no green `ci` run on their head, and #950 merged 19 s
  after its run went green, faster than the watcher's poll. The one head it queued was this plan's (#949). Under
  SubmitQueue none of the 8 would have landed before a build of it passed.

The noop merger and the instant fake build make shadow timings meaningless, so the comparison below is a model fed by
the measured CI facts.

### What the numbers say

Overlord, 2026-12-05 08:00 → 2026-12-06 12:30 UTC, Actions API:

| Fact | Value |
|---|---|
| merged PRs | 53 (peak 10 in one hour) |
| `ci` runs | 235, of which 90 cancelled, 54 skipped, 28 `action_required`, 10 failed, 53 succeeded: about 4.4 runs per merged PR |
| `hetzner-large` job (rust) | success p50 4.3 min, p90 6.9 min |
| wait for the large slot | p50 0.4 min, p90 7.8 min, max 26 min |
| large slot busy with overlord | 5.0 h of 21.6 h (23 %); peak hours 51 and 49 busy minutes |
| open → merged | p50 9.7 min, p90 65 min in this window |
| first green `ci` → merged | p50 14.8 min, p90 42.7 min |

Today a granted session rebases and merges without waiting for CI on the rebased head (the owner's rule). SubmitQueue
always builds the combination before it lands, so per PR it adds one large-slot build (4–7 min, plus slot wait) that
today's procedure skips, and it guarantees what today's does not: `main` is the tested combination.

Modelled on the same arrivals (each PR ready at its first green `ci` needs one build of the measured length on a FIFO
pool, and lands when its build passed and its file-overlapping predecessors landed), SubmitQueue's own step takes p50
7.6 min, p90 8.3 min on one large slot. That is not comparable to the measured 14.8 / 42.7 min, which also holds the
review and the grant; the comparable step today is a session's rebase and local gate, which takes minutes and no
runner. The model ignores the slot's other tenants (vigie and every personal repository) and the PR runs that keep
sharing it; at today's 23 % occupancy, one dispatched build per PR brings the slot near half-full on average and to
saturation in peak hours.

The 13 h p90 the ticket quotes is not in this window. Nothing in the window points at the runner (the slot wait is
0.4 min at the median); the reading here is review and ticket serialisation (requests waiting for a verdict, one grant
per lane). SubmitQueue removes the second, not the first.

## The switch

### How a PR reaches the queue

`merge_request` keeps its name and its review gate. Once the ticket has an approving verdict on its head, overlord
(not the session) calls the gateway's `Land` with `github://github.com/<owner>/<repo>/pull/<n>/<head_sha>` and stores
the returned `sqid` on the ticket. The session ends its turn as today; it never rebases, never runs `gh pr merge`.

- New ticket states: `queued` (sqid known), then `merged` (read by the existing `TicketsPass` from GitHub, the github
  merger marks the PR merged) or `rejected` (SubmitQueue's terminal error: build failed, conflict, stale head). A
  rejection is a `[merge] … rejected: <reason>` notice to the session, which fixes, pushes and asks again; a new head
  re-enters through the review gate.
- A push on a `queued` head: overlord calls `Cancel` for the old sqid (SubmitQueue also refuses a stale head at land).
- Stacks: a gh-stack is one `Land` with the stack's PR URIs bottom-first, sent when every layer has a verdict. A PR
  whose description says `Depends on <owner/repo>#<n>` is held by overlord until that PR merged, then sent; SubmitQueue
  is not told.

### What the orchestrator keeps

Reviews and the review gate, strikes, lanes (and `merge.enabled.*` for lanes that deploy: an off lane is never sent to
SubmitQueue), the ordering of `Depends on` and stacks, and the questions to the main session. It loses the grant: no
`merge_grant`, `merge_extend`, `merge_revoke` for a SubmitQueue lane; `merge_withdraw` becomes a `Cancel`. A lane
not moved to SubmitQueue keeps today's ticket procedure unchanged.

### Guard and worker rules

- Guard: unchanged for sessions. `gh pr merge` stays refused without a granted ticket, and a SubmitQueue lane grants
  none, so no session can merge there. The landing identity is the token Runway holds, outside every session.
- Brief: rule `merge` gains a SubmitQueue lane variant: "ask with `merge_request`; overlord queues it after review; a
  `rejected` notice means fix, push, ask again". Steps 4–5 of the merge procedure do not apply there.
- CI: a `submitqueue.yml` workflow on `main` with `workflow_dispatch` and the four `sq_*` inputs, which checks out
  `main`, applies each URI's `refs/pull/<n>/head` at the named SHA in order, then runs the same `rust` and `web` jobs on
  `vars.CI_RUNNER_*`. `ci.yml` keeps `pull_request` for review-time feedback.

### Where it runs

On the Mac as a launchd-managed compose project (or on a Hetzner host), with named MySQL volumes instead of the demo's
anonymous ones, `MQ_TENANTS` and `queues.yaml` listing one queue per repo, the gateway bound to localhost, and two
tokens: a fine-grained one per repo with Contents rw, Pull requests rw and Actions rw for Runway and the build runner.

### Rollback

Per lane, one setting: `merge.queue.<owner/repo>#<base> = tickets|submitqueue`. Back to `tickets`: overlord cancels
every queued sqid, turns `queued` tickets back into `requested`, and the orchestrator grants as before. Nothing in the
repositories changes (the dispatch workflow can stay). SubmitQueue down: tickets stay `queued`; the setting flips the
lane back.

## Risks

- **`main` is not protected.** The org is on the free plan with private repositories: `branches/main/protection` and
  `rulesets` both answer 403 "Upgrade to GitHub Pro". Any token with Contents write can push to `main`, Runway's
  included. The merge guard (sessions) and the Runway token's repository scope are the only walls.
- **One large runner slot.** SubmitQueue adds one large build per PR (more under speculation with failures). With the
  slot already shared by every spare-cycles and personal repository, peak hours queue builds, and the queue's latency
  becomes the slot's.
- **Young project.** No release; the server wiring we would run is its demo wiring. We would pin a commit and own the
  deployment.
- **Sessions lose the rebase step.** A semantic conflict now fails in SubmitQueue's build, not in a session that can fix
  it before merging; the session gets a rejection and redoes the work on a fresh head.
- **Gateway has no auth.** Bind it to localhost; anything on the host can enqueue.

## Next step

The owner's go on: (1) which repository first (vigie, lower traffic, is the cheaper first lane); (2) the always-on host; (3)
the per-repo token. Then the implementation is a feature in overlord: the lane setting, the gateway client, the ticket
states, the brief variant and the dispatch workflow.
