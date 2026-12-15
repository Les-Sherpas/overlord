# Tasks natively multi-PR, multi-repo, CI watched

Status: approved by the owner, 2026-12-12, with the decisions below. Ticket `ticket-autoclose-multi-pr`. Slice 1 is #1275.

## Goal

A task holds N links. A link is one pull request (or the slot that will carry it) in any repository. Overlord keeps
every link's state and CI per check in one typed summary per task. It tells the holding session and the orchestrator
when something changes. A worker orders a slot and pushes; it calls no tool and no `gh` to attach or watch its PRs. A
task closes only when its session (or the main session) says so.

Non-goals: GitHub webhooks (polling stays; see Decisions), merge-queue policy (calls, trains, admin ladder are
unchanged), per-repo worktrees for a session (a session already opens what it needs).

## What exists (cited)

One PR per task on the task row, several PRs in a side table, CI per check only on merge slots, two pollers.

- Task row: `subjects.repo` is the local checkout path, not `owner/name` (`swarm/dispatch.rs:410-418`,
  `swarm/worktree.rs:167-174`); `branch` is `feat/<slug>` (`swarm/worktree.rs:337-339`). `pr_number`, `pr_url`,
  `pr_checks` hold one PR (`store/ticket_prs.rs:2`), written only by the `prs` pass (`swarm/pr_facts.rs:312-321`).
  `pr_checks` is `pass|fail|pending|none` over the whole rollup, without `merge.ignored-checks`
  (`overlord-core/src/github.rs:271-285`).
- Side table `ticket_prs (workspace, slug, repo, pr, state open|merged|closed, head_ref, how, seen_ts)`, PK
  `(workspace, repo, pr)` (`overlord-db/src/migrations.rs:1515-1523`); `how` is `branch|marker|stack|merge-slot|recorded`
  (`store/ticket_prs.rs:18-43`). Rows may name several repos, but the reader looks at one repo per task per pass:
  `set_repo` picks the worktree origin, else the slot repo, else `pr_url`'s (`swarm/pr_facts.rs:150`).
- Discovery: `prs` pass, `PR_TTL_SECONDS = 300` (`pr_facts.rs:41`), `PR_BATCH = 8` per round (`pr_facts.rs:48`), one
  `gh pr list --head <branch>` plus one `gh pr list --state open --limit 300` per repo (`overlord-core/src/github.rs:375-445`).
  Claims by branch (worktree branch, `feat/<slug>`, reflog checkouts), `Ticket: <slug>` marker, stack, slot
  (`swarm/pr_set.rs:44-130`, `store/ticket_prs.rs:61-127`).
- Merge slot: `merge_slot` has `repo` (`owner/name`), `base`, `pr` (NULL until attach), `head_sha`, no branch column
  (`migrations.rs:1276-1301`); `NewOrder` has no branch (`merge/slots.rs:950`). `merge attach` reads the PR with
  `gh pr view --json state,title,headRefOid,headRefName,baseRefName,mergeCommit,files,body,statusCheckRollup`
  (`merge/gh.rs:150-168`) and checks ownership in `ticket_owns` (`cli/merge.rs:603-652`).
- Slots pass: every 60 s round (`daemon/boot.rs:21`), one `gh pr view` per live slot with a PR (`merge/pass.rs:58`,
  `:341`), `ci_gating` minus `merge.ignored-checks` (`merge/ci.rs:160`), `record_ci` into `merge_slot.ci_head, ci_red,
  ci_pending, ci_red_since` (`merge/ci.rs:117`), `settle` for merged / closed outside / head moved / CI red on a ready
  slot (`merge/slots.rs:1809-1906`).
- CI-red notice to the orchestrator (#1271): `tell_red_checks` (`merge/ci_red.rs`, called at `merge/pass.rs:425`),
  once per (head, check) under event `ci-red-told` (`ci_red.rs:30`), typed JSON block `{"notice":"ci-red","version":1,
  "on":…}` (`NOTICE_VERSION`, `ci_red.rs:32`; `RedOn`, `:46`). Woodpecker failed step and last 20 log lines through
  `ci_main/woodpecker.rs` with the `WOODPECKER_TOKEN` secret.
- Push and tag CI: `ci_main` watches one repo, `ci-main.repo` on `main` (`ci_main/pass.rs:41-44`), one `gh api graphql`
  per round over the last 50 commits (`ci_main/github.rs`), state in `<state>/ci-main.json`.
- Holder nudges: supervisor `ci_red_due` after `supervisor.ci-red-minutes` (`supervisor/tickets.rs`), `waiting_on`
  prefers the slot's red checks, then `pr_checks` (`swarm/waiting_on.rs:363-405`).
- Surfaces: `TableTicket.pr: Option<TicketPr{number,url}>` and `pr_state: PrCell` (`swarm/table.rs:83,107,125`);
  `PrCellKind` is one PR, no CI (`swarm/pr_cell.rs:25`). `SlotRow` has no CI (`swarm/status.rs:157-196`). The web reads
  them through the generated client (`web/src/features/sessions/PrStateCell.tsx`, `packages/core/src/sessions/pr.ts`).
  Live updates are SSE topic names; any snapshot change moves `snapshot` (`api/stream.rs`, `api/topics.rs:295-306`).
- No GitHub webhook intake: the only inbound hook is `POST /vigie/events` (`api/routes/vigie.rs:1-24`).

Gaps: one repo read per task; a slot does not know its branch, so a PR attaches only by tool call; per-check CI is
lost for PRs without a slot; the session learns of red CI only through the orchestrator or a 10-minute idle nudge;
push/tag pipelines are watched for one repo; two pollers read the same PRs on different clocks.

## Approaches

1. **Recommended: a `task_links` table owned by one watcher pass.** One row per link (slot and/or PR), CI per check in
   a child table, one GraphQL call per repo per round for every live link. The merge slot keeps the queue lifecycle and
   reads the watcher's facts instead of polling. `ticket_prs`, `merge_slot.ci_*` and `subjects.pr_*` go.
2. Extend `merge_slot` (add `branch`, per-check CI) and keep `ticket_prs` for PRs without a slot. Smaller migration,
   but two link concepts remain and a marker or stacked PR without a slot still has no CI.
3. Webhooks through Vigie (GitHub `pull_request`, `check_run`, `status` to Vigie, then `POST /vigie/events`). Lower
   latency, but needs a GitHub App webhook, Vigie changes and a fallback poll anyway. Can be added on top of 1 later.

## Design

### Data model

`task_links` (columns arrive with the slice that writes them; slice 2 has `link_id, workspace, slug, repo, base,
branch, pr, state, head, how, slot_no, seen_ts`):

| column | meaning |
|---|---|
| `link_id` | PK, an integer the surfaces show as `L<n>` |
| `slug` | the task |
| `repo` | `owner/name`, lowercased |
| `base` | branch it merges into (slot's base, else the PR's) |
| `branch` | head branch; known at order, before any PR |
| `pr`, `url`, `title`, `draft` | NULL until GitHub shows the PR |
| `state` | `pending` (no PR yet) · `open` · `merged` · `closed` · `refused` (reserved; a refused attach is a slot event, below) |
| `head`, `merge_sha` | from GitHub |
| `how` | `merge-slot` (a slot carries it, or its order created it) · `branch` · `marker` · `stack` · `recorded` (read again after it left the open list), the words `ticket_prs` used |
| `slot_no` | the merge slot carrying it, NULL for a PR with no slot |
| `opened_ts, merged_ts, closed_ts, seen_ts, note` | |

Unique `(workspace, repo, pr) WHERE pr IS NOT NULL` (a PR belongs to one task, as `ticket_prs` PK does today); unique
`(workspace, slot_no) WHERE slot_no IS NOT NULL`. Pending branches are not unique: two slots of a task in one repo may
share the default branch, and the first PR on it attaches to the oldest pending slot.

`task_link_checks (workspace, link_id, head, name, state pass|fail|pending, url, since, step, log)`, created by slice
4b (step 81, `store/task_link_checks.rs`), PK `(workspace, link_id, head, name)`: every check of the link's current head
(an older head's rows go when a newer one is read), `since` kept while the check says the same, `step` and `log` the
failed step and its log around the cause once `merge/ci_red.rs` read them. Names as `check_name` strips them
(`overlord-core/src/github.rs`); `merge.ignored-checks` applies when a verdict is computed (`merge::ci::gating_checks`),
not when stored, so the panel can show ignored checks greyed. `task_links.merge_sha` (step 81) is the commit a merged
link merged as.

### Link lifecycle

- **Order creates the link.** `merge_order` inserts the slot and a `pending` link in the same transaction
  (`merge/slots.rs` `order`): repo and base from the GitHub read it already does, `branch` from a new optional `branch`
  argument, defaulting to the worktree's current branch when the slot's repo is the worktree's origin, else
  `feat/<slug>`. A cancelled slot drops its pending link; any attach replaces it with the PR's link.
- **The PR attaches itself.** Each round the slots pass looks up the open PR whose head is the link's branch
  (`gh pr list --head`, slice 3a; folded into the batched read in 3b) and attaches it through the same checks
  `merge attach` runs (`merge/attach.rs`: ownership as in `ticket_owns`, Conventional title under
  `merge.conventional-owners`, open state), then asks the review and tells the session. A refusal is told to the
  session once per (PR, head, reason) as merge event `attach-refused`; the link stays pending and the next round
  retries.
- **A PR with no slot** (marker, stack, another branch of the worktree) becomes a link with `slot_no` NULL by the
  same claims `pr_set` applies today; it is watched and shown, never merged by a slot.
- **Head moves** are read, not reported: `merge_update head` becomes optional (the slots settlement already handles
  `head-moved`, `merge/slots.rs:1809-1846`). `ready` stays explicit: it is the session's claim that its gate is green.
- `merge_attach` stays, optional, for a PR the watcher cannot match (a branch renamed after the order).

### The task watcher pass

`swarm/task_watch.rs`, one boot pass every round (60 s), replacing `pr_facts.rs` and the GitHub read in
`merge/pass.rs`:

1. Group live links (state `pending`/`open`, plus `merged` links watched for post-merge CI, below) by repo.
2. One `gh api graphql` per repo, as the repo's `gh` account: aliased `pullRequest(number:)` for open links,
   aliased `pullRequests(headRefName:, first:1, states:[OPEN])` for pending ones, each with state, head, base, title,
   draft, mergeCommit and the head commit's `statusCheckRollup` contexts; plus `rateLimit { cost remaining }`, logged
   per round so the budget is measured, not guessed.
3. Write links and checks, compute a typed diff against what was stored, and emit events (below).
4. Hand the merge slots their facts: `settlement` reads the link instead of a `PrView`, so a slot is never read twice.

A repo whose read fails keeps its links as they were, and the error goes on the task's summary (`error`, `last_ok`)
the way the watcher's `WatcherOut` does today (`watcher/store.rs:62-73`).

### Events and notices (typed, versioned)

Each diff yields one of: `pr-opened`, `pr-attached`, `pr-refused`, `head-moved`, `check-red`, `checks-green`,
`pr-merged`, `pr-closed`, `all-merged`. They are recorded as `merge_event`/history entries and sent as notices whose
body ends with a fenced JSON block, as `CiRed` does. Slice 4a (`merge/link_notice.rs`) sends `check-red`, `pr-merged`,
`pr-closed` and `all-merged`, subject `[<slug>] task link: <repo>#<n> …`:

```json
{"notice":"task-link","version":1,"task":"slug","event":"check-red","slot":12,"repo":"o/r","pr":7,
 "head":"<sha40>","check":"linux-rust","url":"…","failed_step":{"step":"linux-rust/test","log":["…"]}}
```

- The holding session (the slot's session) gets every event of its task. `check-red` carries the Woodpecker failed
  step and its log around the cause (`ci_main/woodpecker.rs` `failed_step_log`, `ci_main/body.rs` `excerpt`), once
  per (head, check); it replaces the prose notice a ready slot's session got when its head turned red.
- The orchestrator keeps the `ci-red` v1 notice for live slots (`merge/ci_red.rs`). One read feeds both recipients,
  each deduplicated by its own event, `ci-red-told` (orchestrator) and `check-red-told` (holder), both `<head>
  <check>`, so a failed send to one is retried without resending to the other.
- `pr-merged` names the task's links still to land (`left`: pending or open). `all-merged` replaces it when none is
  left: "every PR merged; your next step, or `subject_close`". The task stays open (#1275); the supervisor's idle nudge
  and escalation stay the fallback. A slot's settle (merged, closed on GitHub, merged in a train) records its link's
  state in the same transaction. `pr-merged`, `all-merged` and `pr-closed` are sent by a sweep at the end of each
  slots round (`link_notice::tell_settled`) over the slots settled in the last hour whose holder was not told yet
  (event `link-settled-told`): a failed send is sent again next round, and a slot a merge train carried is told like
  any other (4b).
- The JSON shape is a contract: `contract/task-link/v2/notice.schema.json` (`just task-link-schema`) with one fixture
  per event, under `scripts/contract-breaking.ts` like `contract/node/v1`. v2 dropped `failed_step.log`: the log is
  in the prose only, fenced as untrusted data (`<untrusted origin="github-actions-log">`); v1 stays frozen.

### Push and tag CI on every linked repo

`ci_main` keeps its job for `ci-main.repo` (fix tickets, restarts). Slice 6 (`merge/post_merge.rs`): at the end of
each slots round, every repository and base a merge slot merged a link into within 24 h of its slot's merge event
(`task_links.merge_sha`; never `seen_ts`, which every read moves) has its history read once
(`ci_main::github::main_history`, Woodpecker statuses of `ci-main.woodpecker`). A push pipeline red on a link's merge
commit, and a tag pipeline red on that commit or a newer one, is told to the link's holder as `check-red` with `on:
push|tag` (an optional property of v1, absent for the pull request's own head). A red tag pipeline fans out: every link
merged within the window whose commit it holds is told, and the prose asks a holder whose change did not cause it to
say so. When the task is closed or no live session holds its slot, the orchestrator is told instead (`ci-red` `on:
push|tag`) and escalates to the main session, except on `ci-main.repo`'s `main`, which `ci_main` already tells. Each (commit,
pipeline, check) is said once per link (merge event `post-merge-red-told`); a notice that failed is sent again next
round.

### Surfaces

- API (slice 5, `swarm/links.rs`): `TableTicket.links: Vec<TaskLink>` and `TableTicket.all_merged`. A `TaskLink` is
  `{link, repo, base, branch, pr, url, state, merge_sha, slot, slot_state, review, checks: {head, pass, pending, fail:
  [{name, url, step, log}], ignored}}`; `SlotRow` gains the same `checks`. OpenAPI regenerated (`just openapi`). Slice
  7 drops `TableTicket.pr` and `pr_state` (and `swarm/pr_cell.rs`) with `subjects.pr_number`, with their
  `.github/oasdiff-err-ignore.txt` lines; the plugin API's `TicketV1.pr` stays, read from the newest link that names a
  pull request. Not carried: a link's `title` and `draft` (`task_links` stores neither) and a per-task read
  `error`/`last_ok` (the passes log a failed read; nothing stores it per task).
- Web (slice 5): the Tasks PR column shows one chip per link (`LinksCell`: CI dot, repo short name, `#n` or the
  pending branch, the slot); the CI dot is neutral at rest and takes the failure tone only for a failed check (DESIGN.md
  "Stay quiet until called"). The ticket dock tab lists its links (`TicketLinks`) with their state, slot, review,
  check counts and every failed check with its step and log. Logic in `packages/core/src/sessions/links.ts` (replacing
  `pr.ts`), views stay views (AGENTS.md web layering).
- `waiting_on` and the supervisor read `task_link_checks` (`swarm/waiting_on.rs:363-405`, `supervisor/tickets.rs`
  `ci_red_rows`).
- Brief: `merge.toml` step 2 drops `merge_attach` (automatic, 3a) and makes the `head` update optional (the new head is
  read within a minute, slice 5); step 7 names the task-link notices and says never run `gh` to watch a PR: the
  notices carry it (4a).

### Multi-repo

Links in different repos are first class: grouping by repo is the only place the repo matters. Merge order across
repos stays slot `depends` (`merge/slots.rs` `NewOrder.depends`). `subjects.repo` (the local checkout) is unchanged.

## Migration

Each slice migrates what it changes:

- Slice 2 (step 78): every `ticket_prs` row becomes a link with its branch, and the newest merge slot of the same task
  holding that pull request (its `slot_no` and base); then `ticket_prs` is dropped.
- Slice 3: every `ordered` slot without a PR becomes a `pending` link with `branch = subjects.branch`, else
  `'feat/' || slug`; every live slot with a PR missing a link gets one.
- Slice 4b (step 81): `merge_slot.ci_red` of a live slot's current head becomes `fail` rows (`ci_pending` cannot be
  split by name and is re-read by the first round); `merge_slot.ci_head`, `ci_red`, `ci_pending`, `ci_red_since` and
  `subjects.pr_checks` are dropped with their readers moved (`merge/ci.rs`, `merge/pass.rs`, `supervisor/tickets.rs`,
  `swarm/waiting_on.rs`, `swarm/pr_facts.rs`). `ci_override_head` and `ci_override_checks` stay on the slot: they are
  its session's decision, not a reading of CI.
- Slice 7 (step 83): a recorded `subjects.pr_number` no link names becomes one (open on an open task, merged when a
  merged slot of the task holds it, else closed); then `pr_number` and `pr_url` are dropped. Where one pull request of
  a task is asked for (the merge attach's ownership check, a verdict by ticket id, the train column, the plugin
  `TicketV1.pr`, the supervisor's nudge, a closing ticket's final state), it is the newest link that names one
  (`store::task_links::primary_pr`). `MERGED_TS_SQL` is the newest merge of any merged slot of the task. A task whose
  newest pull request is not the one attached needs that pull request in its links, a `Ticket: <slug>` body line or
  one of its branches, as before.

## Slices (one PR each)

1. A merge never closes a task (#1275).
2. `task_links` (step 78) replaces `ticket_prs`; `store/task_links.rs`; every reader moves; a merge attach records the
   slot carrying the link. No behavior change.
3. 3a (#1279): the link at order (`merge_order --branch`), migration 79 for slots ordered before, the attach by
   branch in the slots pass (`merge/attach.rs`). 3b (#1281): `merge/gh_batch.rs`, one GraphQL read per repository per
   round for the slots pass (its pull requests, its pending branches, `rateLimit`), replacing its per-slot `gh pr view`
   and the attach's `gh pr list`. 3c (#1286): the `prs` pass (`swarm/pr_facts.rs`) reads through the same batch, one
   call per repository for every due ticket (its branch's newest pull request, its recorded ones, the open list).
4. 4a (#1284): the `task-link` v1 notices to the holder (`check-red`, `pr-merged`, `pr-closed`, `all-merged`) and their
   contract; link state settled with its slot. 4b: `task_link_checks`, readers of slot CI moved, `merge_slot.ci_*` and
   `pr_checks` dropped, the settled notices swept and retried.
5. Surfaces: `TableTicket.links`, `SlotRow.checks`, web chips and dock tab, brief wording.
6. Push and tag CI on linked repos (`merge/post_merge.rs`).
7. `subjects.pr_number`/`pr_url` dropped; every reader on links (step 83).

## Testing

Unit tests only (AGENTS.md): the GraphQL reader against a scripted `Exec`; the diff → events function as a pure
function over (stored, read) pairs; auto-attach refusals (foreign PR, non-Conventional title); the migration's
backfill on fixture rows (`overlord-db` tests); the notice JSON against its contract fixtures; one in-process
round per slice through the existing pass fixtures (`tests/passes.rs`, `tests/merge_slots`).

## Decisions (the owner, 2026-12-12)

1. `merge_attach` stays, optional: the watcher attaches by branch; the verb is for a PR it cannot match.
2. Red push/tag CI on a linked repo after a merge goes to the open task's holder. With no open task holding a merge on
   that repo, the orchestrator gets it and escalates to the main session.
3. Cadence: a GraphQL poll every 60 s per repo now; webhooks through Vigie later, as a latency upgrade.
