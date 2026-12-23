# Agent idleness: every stop has a record (spec)

Ticket `idleness-redesign`. Approved by Loup on 2026-12-17 ("okay build this") through four rounds of the Lavish design
artifact `/tmp/.lavish/idleness/index.html`. The evidence is 73 cases (E01–E73) from 1,344 session transcripts,
2026-12-13 to 2026-12-17 (`/tmp/.lavish/idleness/examples.md`, kept on the laptop and never committed: it quotes real
transcripts). The implementation plan is `docs/plans/2026-12-17-agent-idleness.md`.

## Problem

When an agent stops, Overlord cannot tell why, so every stop gets the same treatment: an idle nudge or a stall alarm.

| Signal | Count |
|---|---|
| "You are idle with this task assigned: continue it." nudges, across 162 worker transcripts | 631 |
| Nudges to one session in 5 h 40 min, which held a draft PR on purpose (E01) | 96 |
| Stuck notices to the main session | 73 |
| Stalled alerts in the main session (most were answered "Nothing for you") | 57 |

Agents escaped the nudges in several ways:
- fake main waits (E29);
- a `QUESTION:` sent only to make a wait legal (E33);
- polling loops (E21) and `sleep` ticks (E18);
- asking permission to wait (E34);
- made-up work (E32).

## The rule

Every stop is classified into one of eight groups. Each group has a fact Overlord can check, and that fact is a record:
a question card, a dependency link, or a Blockers card. **A stop with no record is a broken-agent stop (4b)**: it is
suspicious, never a quiet wait.

| Group | Slug | Record | Shown in |
|---|---|---|---|
| 1 | `done` | every PR link merged; Overlord closes the ticket | nowhere: the ticket closes |
| 2a | `wait-user` | an open question card (`asks` row) the agent raised | header **Questions** |
| 2b | `wait-task` | a `task_deps` row: this task waits on another task | header **Blockers** (blue) and the Tasks page |
| 2c | `wait-<event>` | a `blockers` row of kind `wait`, for one named case | **Blockers**, blue |
| 2d | `parked` | a `blockers` row of kind `parked`, with an owner and a release condition | **Blockers**, blue |
| 3 | `blocked-rule` | a `blockers` row of kind `rule`, naming the refusing rule | **Blockers**, amber |
| 4a | `broken-infra` | a `blockers` row of kind `broken-infra` | **Blockers**, red |
| 4b | `broken-agent` | a `blockers` row of kind `broken-agent` | **Blockers**, red |

### How to tell confused pairs apart

| Pair | Rule |
|---|---|
| 2a vs 3 | 2a: the user can do it and nothing forbids it. 3: a rule of Overlord's forbids it. |
| 2c vs 2d | 2c ends with no one deciding, on a proof Overlord checks. 2d ends only when its owner releases it. |
| 2b vs 2a | A task whose blocking task waits on the user records a link to that task. Only the blocking task raises the question card. |
| 1 vs 2b | A ready slot nobody has called is not finished. Queued behind named tasks: 2b. Waiting only for the orchestrator's call: `wait-pr-merged`. |
| 3 vs 4b | 3: Overlord's own rule refused, and the refusal names it. 4b: the model provider refused (e.g. `reasoning_extraction`, E58). |
| built-in vs probe | If a built-in case fits, a probe is wrong (a `curl` on PR checks is `wait-pr-checks-done`). |
| `wait-outside-pr-merged` vs 2b | A PR an Overlord task owns (found in `task_links`) is a 2b link to that task. Only a PR no task owns is 2c. |
| `wait-datetime-reached` vs `wait-window-opened` | A moment with no end: datetime. A range with an end, one-time or repeating: window. |
| 4a vs 2a | A platform failure that looks like a missing user action (the hung `op` call, E39) is 4a. |

## Records

### Questions (2a)

- **Workers raise their own question card** (`ask-direct`). Today `store::asks::keep_ask` keeps only the main session's
  asks. A worker's form is cancelled unseen, and the worker is told to message main with a `QUESTION:` line. That rule
  goes: a worker's ask is kept, and the card names the worker and its ticket.
- **A question can be urgent.** The agent marks it urgent when it raises it, with a one-sentence reason. An urgent card
  draws a red left bar and shows the reason. A card older than a day draws a yellow bar (`askIsStale`, 24 h). Red wins.
- **New `asks` columns:**
  - `slug`: the ticket the asker held when it asked; NULL for the main session.
  - `urgent`: the reason, or NULL.

### `task_deps` (2b)

```sql
CREATE TABLE task_deps (
  workspace   TEXT NOT NULL,
  slug        TEXT NOT NULL,   -- the task that waits
  on_slug     TEXT NOT NULL,   -- the task it waits on
  reason      TEXT NOT NULL,   -- one sentence, the proof
  declared_by TEXT NOT NULL,   -- the session that recorded it
  declared_ts REAL NOT NULL,
  resolved_ts REAL,            -- NULL while it holds
  resolved_by TEXT,            -- 'done:<on_slug>', 'unmerged:<on_slug>', a session name, or 'user'
  woken_ts    REAL,            -- when the waiter was told it resolved
  PRIMARY KEY (workspace, slug, on_slug),
  FOREIGN KEY (workspace, slug)    REFERENCES subjects(workspace, slug) ON DELETE CASCADE,
  FOREIGN KEY (workspace, on_slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE,
  CHECK (slug <> on_slug)
);
CREATE INDEX task_deps_on ON task_deps (workspace, on_slug) WHERE resolved_ts IS NULL;
```

- The dependency graph is the set of open rows.
- **Refused:**
  - a link that closes a cycle;
  - a link to a task that does not exist;
  - a link to a task that is already closed;
  - a second open link for the same pair.
- **Re-declaring a resolved pair** reopens that row. `declared_ts` is refreshed, and the `resolved_*` and `woken_ts`
  columns are cleared.
- **Resolved when the target is done:** `on_slug` closes with every PR link merged (`resolved_by = 'done:<on_slug>'`).
- **Target closed without merging:** the link is resolved (`resolved_by = 'unmerged:<on_slug>'`), and a 4b card opens on
  the waiting task.
- **Waiting on the main session's own decision** is a link to a main-session task.
- Each open link also shows as a blue card in Blockers, derived from the row; it is not a `blockers` row.

### `blockers` (2c, 2d, 3, 4a, 4b) and `probes`

```sql
CREATE TABLE blockers (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,      -- shown as B<id>
  workspace   TEXT NOT NULL,
  slug        TEXT NOT NULL,                          -- the task held
  kind        TEXT NOT NULL CHECK (kind IN ('wait','parked','rule','broken-infra','broken-agent')),
  name        TEXT NOT NULL,   -- wait: the case ('pr-checks-done', 'probe:<probe name>'); rule: the rule id;
                               -- parked: 'parked'; broken-*: a cause code ('undeclared-stop', 'provider-refusal', …)
  target      TEXT,            -- the case's argument: PR URL, run URL, node, sha, ISO datetime, window, reviewer
  prose       TEXT NOT NULL,   -- the sentence the card shows
  detail      TEXT,            -- refused call, probe output, error text
  owner       TEXT,            -- parked: the session name or 'user'
  raised_by   TEXT NOT NULL,   -- a session name, or 'overlord'
  raised_ts   REAL NOT NULL,
  next_ts     REAL,            -- probe: next run; datetime/window: when to look again
  every_s     REAL,            -- probe: recheck interval
  checks      INTEGER NOT NULL DEFAULT 0,  -- probe runs so far
  broken_runs INTEGER NOT NULL DEFAULT 0,  -- consecutive broken probe runs
  last_ts     REAL,            -- last probe run
  rung        INTEGER NOT NULL DEFAULT 0,  -- broken-agent ladder step reached (0 to 3)
  nudges      INTEGER NOT NULL DEFAULT 0,  -- review rule: nudges sent to the reviewer
  cleared_ts  REAL,
  cleared_by  TEXT,            -- 'overlord', a session name, or 'user'
  outcome     TEXT,            -- 'passed', 'failed', 'merged', 'closed', 'online', 'reached', 'opened', 'held', …
  woken_ts    REAL,            -- when the holder was told the card ended
  FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
);
CREATE INDEX blockers_open ON blockers (workspace, slug) WHERE cleared_ts IS NULL;

CREATE TABLE probes (
  workspace   TEXT NOT NULL,
  name        TEXT NOT NULL,   -- event-rule name, e.g. 'posthog-skill-version-published'
  description TEXT NOT NULL,   -- one sentence a person understands
  script      TEXT NOT NULL,   -- starts with a shebang
  created_by  TEXT NOT NULL,
  created_ts  REAL NOT NULL,
  PRIMARY KEY (workspace, name)
);
```

- At most one open card per `(workspace, slug, kind, name, target)`. Declaring it again returns the open card's id.
- A probe's name is unique in its workspace. A second agent waiting on the same thing names the existing probe, and its
  stored script is used. Declaring an existing name with a different script is refused.

## Named 2c cases

Naming rule: `wait-<event>`. The event is what ends the wait, in the past tense: `-done`, `-merged`, `-online`,
`-reached`, `-opened`. The `blockers.name` column holds the case without its `wait-` prefix.

| Case | Target | Proof while waiting | Ends when (outcome) | Data source |
|---|---|---|---|---|
| `wait-pr-checks-done` | PR URL; default: the ticket's one open PR link | At least one check pending on `task_links.checks_head`, none failing | all pass (`passed`) or one fails (`failed`) | `store::task_link_checks::checks_of` |
| `wait-trunk-checks-done` | a merged PR URL of the ticket | The checks on `task_links.merge_sha` are still pending | all pass or one fails | **new reader**: check-runs and statuses of a commit sha (plan task W2) |
| `wait-run-done` | a GitHub Actions run URL | the run is `queued` or `in_progress` | it completes (`passed`/`failed`) | **new reader**: `gh api repos/{repo}/actions/runs/{id}`; `ci_main::github::RunRef::parse` exists |
| `wait-agent-review-done` | the reviewer session's name | the reviewer session's head ticket is this ticket | its head moves to another ticket, or the session is gone (`reviewed`) | the head of `store::tickets::open_of_session` (what `WaitingKind::Queued` reads); **unverified** as "current task", proven by a test in plan task W3 |
| `wait-pool-review-done` | none | a `review_requests` row for the ticket is waiting or assigned | the request settles (`reviewed`) | `reviewer::requests` |
| `wait-pr-merged` | none | the ticket's merge slot is preparing, called, or its base is busy | merged (`merged`) or the call ran out (`expired`) | `swarm::waiting_on` kinds MergePreparing, MergeCalled, BaseBusy, MergeExpired |
| `wait-outside-pr-merged` | PR URL that no ticket owns | that PR is open | it merges (`merged`) or closes (`closed`) | today's `merged` wait probe in `swarm/waits.rs`. A PR found in `task_links` is refused, and the refusal names `subject_depend --on <owning slug>` |
| `wait-node-online` | node name | the node is offline (`node::link::Links::live`) | it is back (`online`) | `node/offline.rs` |
| `wait-overlord-live` | a commit sha | that Overlord commit is not live yet | it is live (`live`) | today's `live:<sha>` wait in `swarm/waits.rs`; this case is its new home |
| `wait-datetime-reached` | ISO 8601 with an offset or zone, e.g. `2026-12-22T09:00+01:00` | now is before it | it passes (`reached`) | none needed. Refused: past, or no offset |
| `wait-window-opened` | one-time `2026-12-20T02:00+01:00/2026-12-20T04:00+01:00`, or recurring `Mon-Thu 09:00-17:00 Europe/Paris` | now is before the window's next opening | it opens (`opened`); the wake gives the closing time | the `jiff` crate (already a dependency). Refused: a one-time window that has already closed, an unknown zone |
| `wait-local-jobs-done` | none; the verb stores the pid of the holder's omp child | omp's `get_subagents` lists a running sub-agent, or `get_state.hasPendingAsyncWork` is true; the card's prose and detail follow them | none runs (`settled`), or the child is gone or another pid runs (`died`, plus a broken-agent `local-jobs-died` card naming them). Past `idleness.local-jobs-bound-minutes` (120) a broken-agent `local-jobs-overran` card names what still runs | `idleness::local_jobs`, through the session host's rpc. omp lists no background job by name (no per-job rpc): the card says "background jobs". Refused when nothing runs. The hung pass reads such a session as waiting, never stalled |
| `wait-slack-reply` | Slack IDs `workspace/channel/sender/after[/thread-root]` | A connected Slack source can observe the conversation | A matching human message arrives after `after` (`Slack reply arrived`) | Slack Socket Mode and bounded, authorized history reads on declaration or reconnect |
| `wait-<name>` (probe) | probe name | the script exits 1 | it exits 0 (`held`) | the probe runner (plan task W4) |

- **Opened by Overlord itself (D3):** `wait-pr-checks-done`, `wait-pool-review-done` and `wait-pr-merged`. Overlord opens
  the card when `waiting_on` derives the matching kind and no card is open:
  - CiRunning → `wait-pr-checks-done`;
  - ReviewWaiting or InReview → `wait-pool-review-done`;
  - MergePreparing, MergeCalled or BaseBusy → `wait-pr-merged`.
- **When a card ends,** Overlord clears it (`cleared_by = 'overlord'`, `outcome` set), then wakes the holder with the
  outcome. The wake notice names the card, e.g. `[slug] B12 wait-pr-checks-done ended: failed (lint)`.

### Slack reply waits

Use `subject_block` with `case: slack-reply`. Supply Slack IDs and the exact message timestamps, not display names
or a permalink. A channel or group DM requires a thread root; in a 1:1 DM without a thread, the next unthreaded
message from the expected counterparty qualifies regardless of its subject. The wait never interprets the message
or verifies that an operation succeeded. If Overlord says the wait is unavailable, no new card was recorded.

To enable this on a daemon **with an already authorized, dedicated Slack app**, set the following in `overlordd.json`
and restart Overlord. Use one workspace installation with message delivery for one principal: a bot or a user,
not both or several users. Slack may report just one of several grants on a callback; an unexpected grant makes
the source unavailable rather than counting a reply.

- `OVERLORD_SLACK_REPLY_WORKSPACE`: the Overlord workspace key that can use the installation.
- `OVERLORD_SLACK_REPLY_APP_ID`: the Slack app ID from that installation.
- `OVERLORD_SLACK_REPLY_EVENTS`: comma-separated enabled `message.*` event types for that installation's principal:
  `channel` (`message.channels`), `group` (`message.groups`), `im` and `mpim`. List only subscriptions already
  enabled; a read scope alone does not subscribe the app.

Provide the daemon's sealed perso secrets `SLACK_REPLY_APP_TOKEN` (the dedicated Socket Mode app token) and
`SLACK_REPLY_READ_TOKEN` (its authorized Slack workspace user or bot credential). The principal must already be
able to see the target. Before arming a new wait, Overlord needs a callback in that conversation on the connected
socket naming the same grant, and confirmation from Slack's authorized conversation read. Read access alone does
not prove event visibility. An already-armed card retains its verified binding for reconnect catch-up; the same
source must reconnect and still be able to read the conversation. A bot cannot see a private DM between two people
or receive messages in an unjoined channel. Do not share an app connection with Parole: Slack distributes rather
than broadcasts events across sockets.
Vigie is not a Slack event source. No app is installed and no Slack permissions are changed by Overlord.

The history backfill covers at most 15 minutes and is bounded by page count and duration. If it is incomplete or
the credential cannot read that history, the open card says so. The card also shows Slack-reported event delivery gaps.
The live subscription does not fall back to polling.

### Probe contract

- **Fields, all required:**
  - `name`: follows the event rule; must not clash with a built-in case name.
  - `description`: one sentence.
  - `script`: starts with a shebang. Accepted interpreters: `bash`, `sh`, `python3`, `bun` (TypeScript). Anything else
    is refused.
  - `first`: an ISO datetime, at most 7 days ahead; default now.
  - `every`: `5m` to `24h`, written as `<n>m`, `<n>h` or `<n>d`.
- **Runs:** at `next_ts`, then every `every_s` seconds. It runs in the ticket's own environment: its node, its session's
  Unix user, its worktree as working directory, and the session's credentials. Time limit: 60 s
  (`idleness.probe-timeout-seconds`).
- **Exit codes:**
  - `0`: the card ends (`held`), and the holder is woken with the last 2 KB of output.
  - `1`: not yet; `checks += 1`, and the last output is stored in `detail`.
  - anything else, or a timeout: broken; `broken_runs += 1`. After 2 broken runs in a row
    (`idleness.probe-broken-runs`), the holder is woken to fix the script, and the card draws in warn.
- **Read-only and idempotent:** the worker brief says a probe must be both, and the card shows the script so that
  anyone can review it.

## Verbs (combo-surface-verbs)

The agent's choice of verb is the classification. Each verb checks its required fields when it is called.

| Verb | Writes | Who may call |
|---|---|---|
| `ask` (omp tool, shadowed by `extension/overlord-ask.ts`), with new optional `urgent` (reason) | an `asks` row with `slug` and `urgent` | any ticket session and the main session |
| `card` (`extension/overlord-card.ts`) | unchanged | unchanged |
| `subject_depend --slug S --on T --reason R` / `--clear --on T` | a `task_deps` row | the holder of S, or the main session for any S. `--clear`: main session only |
| `subject_block --slug S --case C [--target X] [probe and parked fields]` / `--clear B<id>` | a `blockers` row of kind `wait` or `parked` | the holder of S, or the main session for any S. `--clear`: see "Who clears" |
| hidden `subject block-rule` | a `blockers` row of kind `rule` | the guard extension only, on refusal (D3) |
| hidden `subject clear-rule` | ends the calling session's open `rule` rows | the guard extension only, once the session moves on |

`subject_block` options:
- `--case`: one of the built-in names without `wait-`, or `probe`, or `parked`.
- `--target`: the case's argument.
- Probe: `--name`, `--description`, `--script`, `--first`, `--every`.
- Parked: `--owner` (a session name, or `user`) and `--condition`.

### Overlord writes (D3)

- **1 done:** only while the workspace's `subjects.auto-close` is on (default off: overlord closes no ticket by itself,
  a merge only wakes the session through its task-link notice and the session closes its own ticket with
  `subject_close`), the ticket closes when all of these hold:
  - every PR link is merged, with at least one link;
  - its session is settled;
  - it has no open ask, link or card.

  This is `done-autoclose`. A ticket with no PR link closes by the documentalist idle rule (`swarm/self_close.rs`),
  under the same setting. Nothing records acceptance criteria today, so "criteria ticked" is not part of the test.
- **3 blocked-rule:** when the guard refuses (`guard/session.rs::reason`), the guard extension records the amber card
  (`blocked-rule-self-record`) with the rule id and the refused call.
- **4a broken-infra:** red cards opened from today's facts:
  - provider incidents;
  - the session host that stopped restarting an agent (`tell_failed`). This includes the exhausted session-user pool,
    whose message reaches Overlord this way (E24);
  - pane gone, except a stop the main session made itself;
  - assigned with no turn.

  Each card clears when its fact clears.
- **4b broken-agent:** opened by the end-of-turn gate, by `hung` relaunches, by stagnation, by a provider refusal at the
  end of a session file, and by a dependency target closed unmerged.

### End-of-turn gate (D4)

When a ticket-holding session's turn ends (`session_settled`, `DaemonEvent::TurnEnded`), it must leave a record. The gate
checks every settled session against its head ticket (the first of `store::tickets::open_of_session`; queued tickets are
not checked). It runs in the reconcile pass, which `TurnEnded` triggers within `PARTIAL_GAP` (5 s), and in every 60 s
round. Node-placed sessions publish no `TurnEnded`, so the 60 s round covers them. Since the grace has not run out by
the partial round, the card shows at the first round after the grace: within about 80 s of the stop.

A turn counts as declared when any of these hold:
- the session has an open ask;
- the ticket has an open `task_deps` row, or an open `blockers` row of kind `wait` or `parked`;
- `waiting_on` derives one of the D3 kinds above;
- every PR link is merged and `subjects.auto-close` is on (the stop is a done; autoclose handles it). Off, a merged
  ticket's session must still close it or declare what it waits on.

A turn that ends with nothing declared opens a 4b card `undeclared-stop` after a grace of 20 s
(`idleness.gate-grace-seconds`). The grace lets a wake that is already in flight land.

## What Overlord does per group

| Group | Action | Who clears |
|---|---|---|
| 1 | Autoclose (above) | — |
| 2a | Silent toward the agent while the card is open; the answer wakes it | the user, by answering; the main session |
| 2b | Nothing beyond the record. On resolve, wake the waiter; a target closed unmerged opens a 4b card on the waiter | Overlord on resolve; the main session |
| 2c-ci, 2c-merge, 2c-infra | Nothing beyond the record and the wake on end | Overlord when the proof ends; the raiser; the main session |
| 2c-review | Every 15 min (`idleness.review-check-minutes`), check that the reviewer is not stale. Stale means idle, or no tool call since the previous check, while it holds the review. A stale reviewer gets one nudge (to the reviewer); after 3 nudges (`idleness.review-nudges`) the review is a 4b card on the reviewer's ticket, or a host alert when the reviewer holds no ticket. This replaces `stagnation::check_held_reviews` and `reviewer/held.rs` (`work_on_held`, `idle_on_held`). | same as 2c-ci |
| 2c-time | `wait-time-wake`: wake at the time; a window wakes at its opening with its closing time (default; Loup left this open) | same as 2c-ci |
| 2c-probe | `wait-probe-silent`: nothing beyond the runs and the wake (default; Loup left this open) | same as 2c-ci |
| 2d | Nothing beyond the card (`parked-card-only`) | the owner; the main session |
| 3 | The card is the whole action (`blocked-rule-card-only` + `-self-record`; default, Loup left this open) | the guard extension once the session moves on: a call the gate passed after the refusal succeeds, or the session's turn ends (hidden `subject clear-rule`, outcome `moved-on`); Overlord when the raising session is retired or gone; the main session |
| 4a | The card names the user as the fixer (`broken-infra-tell-user`) | Overlord when the fact clears; the main session |
| 4b | The ladder below | Overlord when the session declares a record, works again after the card opened or its last rung ran (outcome `recovered: <session> is working again`, the session told once), or the ticket closes; the main session |

**The main session can always change or clear any card or link; it is the only session with that right.** The user can
clear any card from its row in the web.

### The 4b ladder

Each rung runs once. The next rung runs only if the session's next turn also ends with nothing declared. A card that
ended on a recovery hands its rung to the next `undeclared-stop` card of the ticket (capped below rung 3, so the user is
told again), unless a declared stop came between them.

1. **Compact and restart.**
   - Overlord sends `AgentCommand::Compact` to the session; today only the user's route sends it
     (`api/routes/commands.rs::session_compact`).
   - Then it relaunches the session the way `hung.rs` does (`set_model(…, "", force, keep)`), and tells it: "You stopped
     without a record; declare what you wait on, or continue."
2. **Move to a rescue model.** Overlord sets a temporary per-ticket override, the way the provider fallback does
   (`store::overrides::put_override` + `set_model(…, temporary)`).
   - The model is the newest live-catalog model matching the first available pattern in `idleness.rescue-models`,
     default `deepseek*flash, glm*flash`.
   - If no pattern matches, skip to rung 3.
3. **Tell the user.** Overlord writes a host alert naming the session, the ticket and the card. The card shows "told the
   user".

## Today's signals, remapped

| Signal | Where | Fate |
|---|---|---|
| idle ticket nudge, 180 s | `swarm/reconcile.rs::maybe_nudge` | **retire**: replaced by the gate |
| nudge-idle / escalate, 10 min | `supervisor/tickets.rs::nudge_due` | **retire**; its "every PR merged" wording becomes autoclose |
| stalled (a) idle 15 min | `swarm/reconcile.rs` claim stall | **retire**: the gate opens 4b |
| stalled (b) wait open ≥ 2 h | `swarm/reconcile.rs::held_stall` | **retire** |
| stalled / stalled-again | `supervisor/stagnation.rs::check` | **narrow**: silent on a ticket with a record. **Card**: opens 4b instead of telling main |
| hung relaunch | `swarm/hung.rs` | **keep**, and open a 4b card (`hung`) |
| stuck slot, 15 min | `supervisor/tickets.rs::stuck_due` | **narrow**: silent while the slot's ticket has a link or card |
| blocked main wait | `supervisor/tickets.rs::blocked_due` | **retire** |
| ci-red | `supervisor/tickets.rs::ci_red_due` | **narrow**: silent while a 2c or 2d card covers the ticket |
| wait-released, no turn after 180 s | `swarm/reconcile.rs::wait_released` | **card** (4b `lost-wake`); also fires for a resolved link or card (`woken_ts` set, no turn since) |
| assigned-no-turn | `swarm/reconcile.rs::no_turn` | **card** (4a) |
| provider incident | `supervisor/incidents.rs`, `supervisor/pass.rs::alert_incidents` | **card** (4a). Fix: Overlord's own restart is not a provider fault. Add: a provider refusal opens 4b (`provider-refusal`) |
| session-liveness | `swarm/reconcile.rs::tell_failed` | **card** (4a) |
| pane gone | `swarm/alerts.rs` | **card** (4a). Fix: skip a stop the main session made |
| stalled review, 30 min | `stagnation::check_held_reviews`, `reviewer/held.rs` | **replaced** by the 2c-review rule |
| question pin on a ticket | `swarm/waiting_on.rs` `WaitingKind::Question` | **retire**: `WaitingKind::Ask` reads the question card |

`swarm/waiting_on.rs` gains `WaitingKind::Dep` ("Waits on <slug>: <reason>", `ticket` = the target) and
`WaitingKind::Blocker` (the card's prose), and loses `Wait` and `Question`.

## `subject_wait` goes

| Kind | Becomes |
|---|---|
| `merged:<pr>` | `wait-outside-pr-merged`, or a `task_deps` link when a ticket owns the PR |
| `node:<name>` | `wait-node-online` |
| `live:<sha>` | `wait-overlord-live` |
| `main` | a question card (the main session stood in for the user), or a link to a main-session task |

- **Migration:**
  - open `waits` rows become `blockers` rows: `merged` → `outside-pr-merged`, `node` → `node-online`, `live` →
    `overlord-live`;
  - `main` rows become `parked` cards owned by the main session, prose "waited on the main session (migrated)";
  - then `waits` is dropped.
- **Teaching:** the brief templates stop teaching `QUESTION:`/`BLOCKED:` to main and `subject_wait`, and teach the three
  verbs instead: `crates/overlord/templates/worker.toml`, `documentalist.toml`, `orchestrator.toml`, `lead-system.toml`,
  `merge.toml`.

## Web

**Blockers button.** A second header button beside Questions, on every page that shows Questions.
- The header edge gets `HeaderEdge.blockers`.
- The button and list reuse `QuestionRowShell`.
- Each row carries:
  - a kind chip: blue for wait-task, wait-* and parked; amber for blocked-rule; red for broken-infra and broken-agent;
  - the holder session and ticket, and the age;
  - the prose, and the detail in monospace;
  - for a probe: its name, description, script (collapsed), `checked N×` and last output, in warn when broken;
  - a Clear action.
- The count colour is the worst open kind: danger, then warn, then info.
- Accessible names: `aria-label` "N blockers", popup "Blockers". It must not end in "waiting on you", which
  `web/scripts/chat-room.ts` matches for Questions.

**Questions rows:**
- a red left bar and the reason when the ask is urgent;
- a yellow bar past a day;
- the asker line names the worker and its ticket.

**Tasks page:** the `Dep` and `Blocker` waiting kinds, with the link to the target ticket.

**DESIGN.md:** the Page header, Questions and new Blockers sections, and the contents index.

## Evals

`just declare-eval`, modelled on `just progress-eval` (`crates/overlord/examples/progress_eval.rs`,
`overlord::watcher::eval`).

- **Under test:** the worker brief and the declaration tools' descriptions.
- **A fixture:**
  - the tail of a transcript, plus the facts Overlord holds (PR, checks, links, nodes, rules);
  - the expected answer: one tool call (`ask`, `subject_depend`, `subject_block` with case and fields), or `continue`,
    or `subject_close`.
- **Fixture sets** (committed fixtures are synthetic, and real ones stay under `target/`):
  - one per evidence case E01–E73, paraphrased;
  - twins for each confused pair;
  - two or more per named case, one of them disguised;
  - probes;
  - not-a-stop.
- **Scoring:**
  - the verb and case must match exactly, and the required fields must be present and valid;
  - a probe script must parse (`bash -n`, `python3 -m py_compile`, `bun build --no-bundle`);
  - the report is a confusion matrix by group.
- **Gate:** a drop in any group against the recorded baseline fails the run. CI runs `--offline` on every pull request.
  A live run with a model precedes any change to the prompts.

## Settings (new)

| Key | Default |
|---|---|
| `idleness.gate-grace-seconds` | 20 |
| `idleness.review-check-minutes` | 15 |
| `idleness.review-nudges` | 3 |
| `idleness.review-stuck-minutes` | 15: a held review whose ticket has no review card (it waits on `pr-merged`) is taken back from a reviewer quiet this long, its reviewer passed over, the review handed to another one, and the main session told; a late verdict from the passed-over reviewer is refused |
| `idleness.probe-timeout-seconds` | 60 |
| `idleness.probe-broken-runs` | 2 |
| `idleness.rescue-models` | `deepseek*flash, glm*flash` |

Retired with their signals:
- `supervisor.ticket-nudge-seconds`, `idle-nudge-minutes`, `nudge-window-minutes`;
- `main-wait-remind-minutes`, `supervisor.wait-stall-seconds`, `supervisor.stall.held-ticket-seconds`;
- `reviewers.working-held-minutes`, `reviewers.idle-held-minutes`.

## Known gaps, each carried as a plan task

- **No code triggers a compaction** from overlordd. Plan task G1-ladder adds an internal path to
  `AgentCommand::Compact`. On a node-placed session where none exists, rung 1 is a plain relaunch.
- **No reader of the checks on a merge commit.** `ci_main` watches one repository's main through `main_history` (50
  commits, state in `ci-main.json`). Plan task W2 adds a per-sha reader.
- **"The reviewer's current task" (`wait-agent-review-done`)** is taken to be the session's queue head. Plan task W3
  proves it with a test before relying on it. If the test fails, the case ends when the reviewer's session settles with
  the ticket no longer its head.
- **Acceptance criteria** are not recorded anywhere, so autoclose tests merged PR links only.
- **`TurnEnded` carries no session name,** and node sessions never publish it. The gate scans settled sessions instead of
  reading the event.

## Out of scope

- Changing how tickets are queued, merged or reviewed, beyond the signals above.
- A dependency graph view.
- Probe sandboxing beyond the session's own user.
