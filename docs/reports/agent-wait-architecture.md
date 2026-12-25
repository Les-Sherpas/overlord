# Agent wait architecture audit

**Baseline:** [`0d985e31e004c331dbedc52cf85e6d695fc764d2`](https://github.com/Les-Sherpas/overlord/tree/0d985e31e004c331dbedc52cf85e6d695fc764d2)
on `main`. Line ranges in relative source links refer to that revision. This is a source audit, not
a change to runtime behavior or a report of production incidents. Independent reviewers checked the
three findings and the cited assertions; those tests were read, not run.

## Findings, in priority order

### High: the ticket dependency graph covers one declaration path

[`task_deps::declare`](https://github.com/Les-Sherpas/overlord/blob/0d985e31e004c331dbedc52cf85e6d695fc764d2/crates/overlord/src/store/task_deps.rs#L78-L131)
validates both tickets in one workspace, requires live endpoints, rejects duplicates, and checks
reverse reachability inside an [immediate SQLite transaction](../../crates/overlord-db/src/lib.rs#L423-L435).
Self-wait is the length-one case of the same acyclicity invariant; it is refused before opening the
transaction. The [store test](../../crates/overlord/src/store/task_deps.rs#L288-L323) asserts
refusal of length-one, length-two, and length-three cycles. Concurrent ordinary declarations
through this store path serialize the graph check and write.

The `ticket-closed` catalog watcher checks whether a named ticket is still open. Both watched
blocker and watched park admit `NotYet`, persist a blocker row, and do not enter that graph. A ticket
can therefore block its own automatic closure, and an explicit dependency plus a closure watcher
can form a cycle in either insertion order. The existing [park assertion](../../crates/overlord/src/cli/block.rs#L1941-L1961)
and [probe assertion](../../crates/overlord/src/cli/block.rs#L2316-L2332) use distinct tickets. A
human can remove the hold; that is recovery, not autonomous progress.
[Admission](../../crates/overlord/src/cli/block.rs#L719-L800) ·
[watcher](../../crates/overlord/conditions/ticket-closed.py#L4-L10) ·
[auto-close gate](../../crates/overlord/src/idleness/autoclose.rs#L44-L53)

| Edge | Self / direct / transitive cycles | Where the guarantee stops |
| --- | --- | --- |
| Explicit ticket dependency | Rejected within the explicit graph | No reachability through typed watcher, pending start or slot state. Terminal dependencies stop participating. |
| Built-in `ticket-closed` blocker or watched park | A live target, including self, can be `NotYet`; no reverse-path check | Same-family and mixed paths can close the graph. Other catalog conditions are not necessarily ticket dependencies. |
| Not-yet-startable FIFO ticket → current session head | Can close a path from the head back to its queued ticket | Applies to a pending start, not any two tickets on a session. Work already started out of order has no such start gate. [Start gate](../../crates/overlord/src/swarm/start.rs#L220-L256) · [reassignment](../../crates/overlord/src/swarm/reassign.rs#L111-L180) |
| Explicit live slot ordering | Initial order cannot name its not-yet-allocated slot. Updating a live slot can introduce self or mutual dependency; calling stays blocked | Slot-only diagnostic and `merge waive` already exist; do not assume every slot implies the owner ticket cannot progress. A valid first unmet edge can be named as the loop when the loop is on another branch. [Order](../../crates/overlord/src/merge/slots/transitions.rs#L84-L105) · [update](../../crates/overlord/src/merge/slots/transitions.rs#L503-L557) · [planner](../../crates/overlord/src/merge/slots/plan.rs#L164-L188) · [cycle and waiver test](../../crates/overlord/src/tests/merge_slots/plan.rs#L587-L631) |
| CI, run, release, agent-owned local job | Ownership is not a dependency edge | They can finish independently. Some merge waits do require the waiting agent to act; preserve the existing actor/driver rules, not a ban on waiting for one's own PR. |
| Question, plain park, message, clock, arbitrary probe | No static graph guarantee | Human, external, timeout and message paths can be valid. Free text and read-only predicates cannot prove which actor is required or whether there is an alternative. |

### High: durable settlement can lose the wake

The normal engine clears a native wait or probe (or resolves a dependency), then notifies the
current holder and conditionally stamps delivery. Failed or unavailable delivery does not reopen
the record; the next normal pass enumerates open work and does not retry the ended record. A crash
between settlement and send has the same gap. The migration-specific scan is not a general outbox.
Merge-slot events have a separate journal, and reconcile's `lost-wake` case diagnoses a stalled
holder only after a **positive** prior wake stamp. Neither replays failed normal delivery. Intentionally
quiet exits, such as closing the waiter before the dependency resolves, must remain quiet.
[Native terminal transition](../../crates/overlord/src/idleness/engine.rs#L977-L1001) ·
[probe and dependency transitions](../../crates/overlord/src/idleness/engine.rs#L1219-L1340) ·
[migration](../../crates/overlord/src/idleness/engine.rs#L541-L556) ·
[reconcile](../../crates/overlord/src/swarm/reconcile.rs#L354-L373) ·
[silent source-close assertion](../../crates/overlord/src/idleness/engine.rs#L2664-L2691)

The panel's **Done** and **Clear** share the API clear action. The API persists the clear without
notifying the holder; CLI hand-clear attempts notification. With automatic closure enabled, a
hand-clear of the last hold can leave an otherwise eligible ticket open until the idle holder shows
new activity. A gone holder has a separate recovery path. A successful response is not proof of
delivery, and accepted delivery need not mean a turn has happened.
[Panel controls](../../web/src/features/blockers/BlockerActions.tsx#L135-L145) ·
[API](../../crates/overlord/src/api/routes/blockers.rs#L113-L128) ·
[CLI](../../crates/overlord/src/cli/block.rs#L216-L273) ·
[auto-close](../../crates/overlord/src/idleness/autoclose.rs#L61-L85) ·
[gone-holder exception](../../crates/overlord/src/swarm/self_close.rs#L71-L86) ·
[API persistence assertion](../../crates/overlord/src/tests/api_blockers.rs#L137-L194)

### High: a declared wait is not proof its condition can be evaluated

The explicit PR URL path validates shape but does not require the link that the main-branch
`pr-checks-done` evaluator reads. An unlinked target can remain open without a verdict. A matching
closed PR ends that case; `trunk-checks-done` needs a merge SHA, so a closed-without-merge target
can remain open. A link can be discovered later; “unlinked now” is not “impossible.” Keep precise PR
observation policy separate from graph and delivery work.
[Admission](../../crates/overlord/src/cli/block.rs#L396-L435) ·
[decision](../../crates/overlord/src/idleness/engine.rs#L170-L186) ·
[readers](../../crates/overlord/src/idleness/engine.rs#L699-L758) ·
[linked trunk assertions](../../crates/overlord/src/idleness/engine.rs#L2161-L2200)

A probe admitted while healthy can keep holding when evaluations become `Broken`; the warning
is attempted only when the failure streak first reaches its threshold, even if delivery fails.
A later `NotYet` resets the streak; `Held`, `Missing`, and `Failed` end the card. The existing
three-failure assertion verifies one successful warning, not recovery after delivery refusal.
The supervisor's red-check timeout audit is a separate narrow guard, not a general progress budget.
[Probe outcomes](../../crates/overlord/src/idleness/engine.rs#L1219-L1274) ·
[warning assertion](../../crates/overlord/src/idleness/engine.rs#L2309-L2335) ·
[timeout audit](../../crates/overlord/src/supervisor/stalls.rs#L617-L698)

## Lifecycle boundaries

| Path | Durable state and release owner | Important boundary |
| --- | --- | --- |
| Ticket dependency, native wait, watched park/probe | Workspace ticket identity, link/card, target and applicable due time. Daemon reads stored facts, observes external facts or runs an admitted probe; terminal result releases the hold. | A due time is not a universally enforced deadline. Closing the waiter can intentionally cancel silently. Native settlement and positive delivery are different facts. |
| Plain park and hand-clear | Ticket/card; user or an authorized actor releases it. | The ordinary scheduler cannot infer when the user has done the work. Panel and CLI persistence agree; their wake behavior differs. |
| Question | Overlord records a user question; its CLI tells the caller to end the turn and expect an answer message. [Question binding](../../crates/overlord/src/cli/question.rs#L139-L153) | User decision, not a mandatory agent edge. |
| Ordinary peer IRC | Send the request and end the turn; Overlord's contract is that a later peer message can wake the session. There is no ticket blocker for the peer's turn. [Declared behavior](https://github.com/Les-Sherpas/overlord/blob/0d985e31e004c331dbedc52cf85e6d695fc764d2/crates/overlord/src/cli/tree.rs#L223-L229) | Distinct from any optional recipient-side OMP message wait. Recipient-side matching, persistence, and expiry are not established by this repository audit. |
| Slot/review, approval, CI, release and external run | Slot/review/check facts or external run identity. Merge and approval policies decide when actions become available; observers read terminal outcomes. | A wait must not bypass owner approval, current-head CI or the merge queue. A notification of tooling readiness is not a merge authorization. |
| Local jobs and `run_process` | Runtime job/agent observation, plus a durable `local-jobs-done` card when declared. | A foreground tool retaining a live child is not a durable agent park. Active jobs protect against the stalled-output recovery heuristic; this does not prove scheduler fairness. |

[CLI surface](../../crates/overlord/src/cli/tree.rs#L216-L250) ·
[work view](../../crates/overlord/src/swarm/waiting_on.rs#L510-L695) ·
[daemon triggers](../../crates/overlord/src/daemon/events.rs#L109-L134) ·
[local job assertions](../../crates/overlord/src/idleness/engine.rs#L2794-L2898)

## Implementation checklist

1. **Unify hard ticket-edge admission first.** In the transaction that commits `task_deps` or
   raises a typed `ticket-closed` hold, use canonical workspace and exact open-ticket identities,
   check the two edge types in both insertion orders and return the actual path on refusal. Recheck
   liveness when committing, not only on a first probe read. Preserve existing duplicate/card IDs,
   watcher result semantics versus explicit dependency closure outcomes, role checks and manual
   repair. Start by inspecting existing rows without rewriting them; do not make repair of old
   cycles depend on declaring a new wait.
2. **Handle dynamic gates as follow-ons.** A pending queue start is a real edge only while the
   session head prevents it. Reassignment stops the old holder before transfer: a new check must
   not refuse only after that side effect without a recoverable handoff. Slot edits need their own
   live-slot invariant and truthful planner witness. Preserve already-running out-of-order work,
   train semantics, waiver and cancellation. Do not blanket-connect owner tickets and slots.
3. **Make normal wake-on-transition durable separately.** Persist an owed wake with a `wait`
   identity and the state change, deliver outside the transaction, and make retries safe against
   duplicate transport, wrong assignment and obsolete waits. Define intended recipient semantics
   for ticket transfer vs a per-session stop before retrying. Bring panel and CLI hand-clear into
   one policy. Keep deliberate quiet terminal outcomes quiet; never turn every null stamp into a
   retroactive wake. Do not replace merge journals or message transport as part of this cut.
4. **Defer exact PR observation and unchecked-wait watchdog work.** Coordinate with [PR #441](https://github.com/Les-Sherpas/overlord/pull/441),
   whose proposal overlaps PR/trunk fallback, evaluator timestamps/counts, scheduling and watchdog
   presentation. It is not evidence for the baseline. Graph and wake work also touch blocker CLI,
   store or engine files, but should not change those evaluator contracts. Follow up only with
   distinct states for not yet observed, temporarily unavailable and known impossible, and an
   actionable failure notice without breaking legitimate long waits.

| Acceptance area | Cases to cover |
| --- | --- |
| Graph | Self, reciprocal and three-node cycle across each insertion order and both watched entry points; concurrent opposite declarations; workspace isolation; closed/missing endpoints; duplicates; independent own CI/run/jobs and human/timeout/message paths. Refusal writes no hold and names the actual cycle. |
| Dynamic gates | Newly queued vs already-running work; reassignment race and recoverability; slot self/mutual edge plus a valid first branch with the real cycle on another branch; existing waiver/train behavior. |
| Delivery | Terminal fact before and after park; crash just after settlement, restart, transient notification failure, duplicate acceptance, obsolete or reassigned recipient, manual API/CLI parity for an idle holder, quiet source-close and positive activity feedback. |
| Health | Wrong vs eventual binding; impossible trunk target; `Never` on declaration vs later `Broken` and recovery; failed warning delivery; repeated time waits without changed facts; active local job not mistaken for idle stall. |

Prompt guidance may improve declaration choice but cannot enforce canonical edges or deliver a
committed wake. A fast model can be evaluated separately in shadow mode for ambiguous intent, with
trusted state, abstention, and measured false positives and latency. It must not be required for
admission, scheduler progress or delivery. A unified graph of arbitrary messages/predicates or a
universal notification rewrite is not justified by these findings.
