# Merge orchestrator: replace the merge queue with granted merge tickets

Base: `main` at f15b8060 (#874, contained omp). One repository (spare-cycles/overlord), one pull request.

## Goal

Overlord's daemon no longer plans, rebases or merges. A standing agent, the **orchestrator**, decides when each
pull request may merge and grants it a **merge ticket**. Only a granted session may run `gh pr merge`, and only for the
ticket's pull request. The orchestrator cannot merge itself. The merge procedure is a shared prompt every session
reads except the lead. The pipeline skills (`do`, `feature`, `bugfix`, `campaign`, `sanitize`, `research` and the
skills they call) ship from this repository, and `dispatch.do-skill` turns them on and off.

## Decisions (settled with the owner)

| # | Decision |
|---|---|
| 1 | The daemon enforces who grants: a `merge_ticket` row is written only by the orchestrator session's verb call; the guard opens `gh pr merge` only for the calling session's live ticket. |
| 2 | The worker session rebases, waits for CI and runs `gh pr merge --match-head-commit`. A ticket expires on a TTL. |
| 3 | The old queue is removed whole: planner, gates, loop, tables, `/merge` page, CLI verbs. The reviewer pool stays; a verdict attaches to the ticket request. |
| 4 | The pipeline skills move into `skills/` of this repository, with an on/off option. The merge procedure is not in them: it is the shared prompt `templates/merge.md`, appended after the common prompt for every session except the main session. The skills say "run the merge procedure you already know". |

Open readings, taken unless the owner says otherwise: the on/off option is the existing `dispatch.do-skill`; skills keep their
names; the 16 names of `packaging/pipeline-skills.txt` are all embedded.

## What the guard can and cannot enforce

It sees `gh pr merge`, `gh api` merges, `hub merge` and pushes to protected branches, and refuses them. After this change
`gh pr merge <n> --repo <owner/name>` passes only when the calling session holds a `granted`, unexpired ticket for that
repository and number. The guard cannot see a rebase: "rebase only once granted" is a rule of the shared prompt, not a
wall. GitHub branch protection stays the real wall (`extension/overlord-merge-guard.ts` header).

## Data model

Migration step N in `crates/overlord-db/src/migrations.rs` and `schema.sql`:

```sql
CREATE TABLE merge_ticket (
  workspace TEXT NOT NULL, repo TEXT NOT NULL, pr INTEGER NOT NULL,
  base TEXT NOT NULL, slug TEXT NOT NULL, session TEXT NOT NULL,
  head_sha TEXT NOT NULL,
  state TEXT NOT NULL,            -- requested | granted | merged | closed | expired | withdrawn | revoked
  requested_ts REAL NOT NULL, granted_ts REAL, expires_ts REAL,
  note TEXT, reviewer TEXT, phase_ts REAL, updated_ts REAL NOT NULL,
  PRIMARY KEY (workspace, repo, pr)
);
CREATE INDEX merge_ticket_state ON merge_ticket (workspace, state);
```

Kept: `merge_event` (the ticket log: `requested, granted, revoked, withdrawn, expired, merged, merged-outside,
closed-outside, head-moved`), `merge_reviews`, `review_requests`, `lane_facts`. Dropped: `merge_queue`, `merge_after`,
`merge_plan`, `queue_view_shadow`, and the `merge_queue` entity of the fact log (`EntityTable::Queue`). Settings rows
`merge.enabled.*` are deleted; `merge.repo.<repo>.account|method` stay, because the grant mail names the account and the
method. In-flight rows of `merge_queue` with a non-`done` phase become `requested` tickets in the same migration (their
head is stored), so a pull request in the lane at upgrade time is not lost.

## Verbs

| Verb | Caller | Behaviour |
|---|---|---|
| `merge request --pr --repo` (replaces `enqueue`) | ticket session or main | Insert/refresh the ticket as `requested` on the current head; open the review request as `enqueue` did (`ask_at_enqueue`); mail the orchestrator in thread `[merge] owner/repo#n` with the ticket, its review state and the lane's other tickets. No orchestrator session → `mail_main` `[overlord-merge] R#n needs you`. |
| `merge withdraw` (replaces `dequeue`) | owner session or main | `requested` or `granted` → `withdrawn`. |
| `merge status` | anyone | Tickets by lane with state, age, verdict. |
| `merge grant --pr --repo [--ttl-minutes]` | orchestrator only | Refused unless the ticket is `requested`, its head is the PR's current head, the lane's review gate has an approving verdict for that head, and the session is not the orchestrator's own. Sets `granted`, `expires_ts` (default `merge.ticket-ttl-minutes` = 45). Mails the worker in its ticket thread with the exact steps and the `gh` account and method of the lane. |
| `merge revoke --pr --repo --reason` | orchestrator or main | `granted` → `revoked`; mails the worker. |
| `merge extend --pr --repo` | orchestrator | Renews a live ticket's expiry once per call. |
| `review verdict` | unchanged | Also wakes the orchestrator when a verdict lands on a requested ticket. |

`merge move|yield|pin` (the user) disappear. The user keeps `merge revoke`.

A `TicketsPass` in the daemon (every 60 s, like the reviewers pass) settles tickets: PR merged → `merged` (event
`merged` when the ticket was `granted`, else `merged-outside`); PR closed → `closed`; `granted` past `expires_ts` →
`expired`, mail to worker and orchestrator; head moved on a `requested` ticket → `head-moved`, verdict reset, orchestrator
re-mailed. A merged ticket is the fact `self_close` and `supervisor::tickets` read for READY and DONE.

## Guard

`crates/overlord-core/src/guard/rules/gh.rs::gh_command`: `pr merge` now resolves a target `(repo, number)` from
`--repo/-R` (or the clone's origin through the existing repo resolver) and a numeric or URL positional. It asks
`Probe::merge_ticket(session, repo, pr)` (a new Probe method next to `owner`); true → no hit. A branch-name target, a
missing number or an unresolvable repo → hit `gh-pr-merge` with text "name the pull request by number and `--repo`".
Auto-merge flags (`--auto`) and `--admin` always hit. `hub merge`, `gh api` merges and protected pushes are unchanged.
The probe reads `merge_ticket` through `crates/overlord/src/guard/facts.rs`. `Probe` has nine implementations
(`context.rs` `Host`, `guard_support` `World` and `Broken`, `DetectProbe`, `HostProbe`, and the `FixedProbe`, `Gated`,
`Fixed`, `Failing` test doubles): the new method is required, never defaulted, so each one answers it. `Probe::owner`'s
doc and `facts.rs::owner_of` (which joins `merge_queue`) move to `merge_ticket`. The rule `overlord-merge-queue` (move,
pin, yield) goes with those verbs, and `overlord-merge-foreign` now covers `request|withdraw` on another session's ticket.
`grant|extend|revoke` are refused by the verb, not by a guard rule: see Verbs.

## The orchestrator role

- `Profile::Orchestrator` (`crates/overlord/src/profile.rs`): standing, one per workspace, no instance key, name
  `orchestrator`, prompt id `orchestrator`, task `Swarm merge orchestrator`, icon, vocab term `Orchestrator`.
  `STANDING` gains it; `Role::Orchestrator` in `cli/tools.rs` with tools `msg_send|reply|inbox`, `merge_status`,
  `merge_grant`, `merge_revoke`, `merge_extend`, `reviewer_show`, `subject_show`, read-only board verbs; `runtime.orchestrator`
  setting (default `omp`); `set_model` arms; `prompts/mod.rs` entry.
- `templates/orchestrator.md`: its work. It reads each request mail and `merge_status`, grants one ticket at a time per
  lane unless the pull requests touch disjoint paths and none depends on another, waits for CI of the last merge on the
  base branch before the next grant on the same lane, orders migrations and dependent pull requests first, prefers
  small and approved heads, extends or revokes a ticket that stalls, and mails the main session (`QUESTION:`/`BLOCKED:`)
  only for what it cannot decide. It never runs `gh pr merge`, never pushes, never edits code.
- Keeper: `crates/overlord/src/orchestrator/keep.rs`, a pass modelled on `reviewer::pool::keep_pool` with size 1:
  spawn when missing, respawn after two gone ticks, relaunch on a changed model. Registered in `daemon/compose.rs` next to
  the reviewers pass; restored at boot by `swarm/restore.rs` like the other standing sessions. Setting
  `orchestrator.model` (empty: the workspace's, mimic tier when mimic mode is on).

## Prompts

- `templates/merge.md` (new, embedded as `MERGE_TEMPLATE` in `swarm/brief.rs`): the merge procedure for every session
  except the main session: (1) gate green and push landed; (2) `merge_request`; (3) end the turn and wait, never rebase,
  push-to-merge or run `gh pr merge` before a grant mail; (4) on the grant mail: fetch, rebase on the base, resolve
  conflicts, run the gate, push `--force-with-lease`, wait for the lane's checks on that exact head, then
  `GH_TOKEN=$(gh auth token -u <account>) gh pr merge <n> --repo <owner/name> --<method> --match-head-commit <sha>`;
  (5) a grant expiring, a refusal or a red check: `merge_status`, mail the orchestrator in the ticket thread, never retry
  blind; (6) after the merge, end the turn; (7) never review, grant or revoke. `write_session_prompt` appends it after
  the common prompt for every profile but `Soul`.
- `worker.md`: rules `reply-lines`, `gate`, `merge`, `follow-ups` rewritten to point at the shared procedure; READY now
  means a ticket in `requested` or `granted`. `soul.md`: the queue lines become the orchestrator's; main still never
  merges. `reviewer.md`: review requests name tickets.
- Goldens: `goldens/render/brief.json`, `goldens/briefs/*`.

## Skills

- Copy into `skills/<name>/SKILL.md` (and their `references/` and `scripts/`) from Les-Sherpas/agent-skills
  (`do`, `research`, `bugfix`, `feature`, `campaign`, `sanitize`) and from an agent-skills repository (`write-plan`,
  `harden-plan`, `execute-plan`, `brainstorm-design`, `debug-systematically`, `scan-code-quality`, `refine-document`,
  `strip-legacy-content`, `cite-or-refuse`, `fact-check-document`). In `feature`, `bugfix`, `campaign`, `sanitize`,
  the Merge stage reads: "Run the merge procedure from your system prompt." `campaign`'s `gh stack merge` stage becomes
  a ticket per layer in stack order.
- `crates/overlord/src/session_files/pipelines.rs`: `SKILLS_REPO`, `SKILLS_CLI` and the install are removed; `missing()`
  checks the shipped skills are present in the agent dir's `skills/` (written at launch like the extensions, from the
  binary). `dispatch.do-skill` off removes nothing from disk; it stops the `/skill:do` prefix. A new row
  `skills.pipelines` (`on|off`, default `on`) is not added: the existing setting is the switch.
- `packaging/pipeline-skills.txt` and `just overlord-install-skills` shrink to the `gh stack` tool check.

## Removal list

Delete: `crates/overlord/src/merge/` except `lanes.rs` (kept trimmed to the `merge.repo.<repo>.account|method` registry,
`gh_account` and the method read; its `lane_enabled`, `LANE_DEFAULT_OFF`, gate steps and `merge.enabled.*` go), `merge/gh.rs`'s
reads the ticket module still needs, and `review.rs`'s verdict gate (moved into `tickets.rs`). The `merge.gate` job
(`GATE_JOB`, its 4 dedicated consumers in `daemon/compose.rs`, `merge/orphans.rs`, `daemon/restart.rs` cleanup) goes: a
repository with no CI is gated by the worker's own run of rule `gate`, which the grant mail reminds. Also delete the
queue verbs of `cli/merge.rs`, `cli/tree.rs:166-200` entries, `api/routes/panel.rs` merge routes, `api/schema.rs` merge
types, `openapi.json` entries, `web/src/features/merge/`, `web/src/routes/_authed/merge.tsx`, `components/panel/Section.tsx`
entry, `panel.section.merge` flag, tests and goldens that pin them (`merge_cli.rs`, `merge_pass.rs`,
`goldens/cli/help/overlord__merge*`, `config-get` merge rows). Rewire readers: `supervisor/tickets.rs`,
`swarm/self_close.rs`, `swarm/reconcile.rs`, `swarm/pr_facts.rs`, `pins.rs`, `telemetry/pass.rs`, `telemetry/otel.rs`
(`overlord.merge.row.duration` becomes ticket request-to-merge), `wake/kind.rs`, `guard/session.rs` wording,
`main_only.rs`, `swarm/dispatch.rs` (`gh_account` import). README sections "The merge train" and the `/merge` row are
rewritten.

## Tasks

Each task ends with its checks green and a commit.

1. **Tickets in the db.** Migration N, `schema.sql`, `schema-v103` golden successor, `state/kinds.rs` without `Queue`,
   `migrate.rs` test: old rows convert; non-`done` rows become `requested`; dropped tables are gone; second run no-op.
2. **Ticket module.** `crates/overlord/src/merge/` replaced by `crates/overlord/src/merge/tickets.rs`
   (`request, withdraw, grant, revoke, extend, settle`) and the review gate that `merge/review.rs` held; unit tests for
   every transition and each grant refusal (stale head, no verdict, wrong caller, orchestrator as owner).
3. **Verbs and access.** `merge request|withdraw|status|grant|revoke|extend`. No new `Access` class: the six verbs are
   `Access::Any`, and `grant|extend` check the caller's profile in the verb (`require_orchestrator`, beside
   `own_row`/`require_loup_queue` in `cli/merge.rs`), `revoke` accepts the orchestrator, the main session and the user;
   `tools.rs` rows list each verb for its role only. Help goldens.
4. **Guard.** `Probe::merge_ticket`, `gh.rs` target parsing, new refusal wordings in `guard/session.rs`, vectors in
   `guard_fallback_vectors.json`, rule tests in `guard_rules.rs` (granted passes, no ticket refuses, other PR's ticket
   refuses, branch-name target refuses, `--auto` refuses, orchestrator refuses).
5. **TicketsPass and readers.** The settle pass; `supervisor::tickets`, `self_close`, `reconcile`, `pr_facts`, `pins`,
   `telemetry`, `wake::kind` read tickets.
6. **Orchestrator role.** `Profile::Orchestrator` (every exhaustive `match` on `Profile` in `profile.rs`, `cli/tools.rs`,
   `runtime.rs` `RuntimeRole::of_session`, `swarm/brief.rs::profile_brief_template`, `set_model.rs`), `RuntimeRole::Orchestrator`
   with `RUNTIME_ORCHESTRATOR` in `config/stored.rs` (const, the role list at `:114`, the row at `:532`) and the
   `config-get` golden, template, tool role, `orchestrator.model`, keeper pass, restore, wake on request: `merge request`
   mails it; extension `overlord-wake.ts` needs no change (mail wakes).
7. **Prompts.** `merge.md` opens with who does what (a ticket session requests and merges, the orchestrator alone grants,
   everyone else never merges and never asks), then gives the ticket session's procedure; it reaches every session but
   `Soul`, the orchestrator, reviewer, scout and triager included, so it must read correctly to them. `write_session_prompt`
   appends it except for `Soul`; `worker.md`/`soul.md`/`reviewer.md` edits; goldens regenerated. New setting
   `merge.ticket-ttl-minutes` (Section::Merge, int, default 45, min 5) registered in `config/stored.rs` with its
   `config-get` golden row. One grant per lane at a time is the orchestrator's policy, not a daemon rule: the daemon
   refuses a second `grant` only for the same pull request.
8. **Delete the old queue.** Everything in the removal list; API, openapi, web; README.
9. **Skills.** Copy, edit, embed, `pipelines.rs`, packaging, `session_files` write at launch, README "Install the skills".
10. **Verify.** `just check`, `just test`, `just web-gate`, `just test-omp`; an end-to-end integration test with the fake
    agent: worker requests, orchestrator grants, the guard passes `gh pr merge` for that PR only, the ticket settles
    `merged`.

## Risks

- The guard cannot see a rebase: a worker that rebases before a grant is caught by the prompt, not the wall.
- A TTL that is too short strands a worker mid-rebase: `extend` and the default 45 minutes.
- Orchestrator down: requests wait; `mail_main` fires after `supervisor.stuck-minutes`, and the user (or main) can `grant`
  nothing; `revoke` only. A main-session `grant` is deliberately refused, to keep decision 1 absolute.
- Upgrade: in-flight rows convert to `requested`; a worker mid-merge at upgrade time loses nothing but must request again.
