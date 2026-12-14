# Merge slots: order early, get a slot id, be called

Base: `main` at `78de04b3`. One repository (`spare-cycles/overlord`), one pull request.

## Why

Today a session asks for a merge ticket only once its pull request exists and its gate is green, so the
orchestrator sees a pull request at the last moment and plans the merge order with no idea what is coming.
A merge train could not be declared until every pull request it would carry existed.

The owner's intent, verbatim: "agents will be told to ask for a merge ticket whenever they know they will need one.
The orchestrator will then keep track of the merge queue giving positions to agents exactly like it happens at
McDonald's: we order, we get our order id (#452 for example) and we are called in by our slot id to gather our
order. … It also has the responsibility to create a release train if necessary, aggregating the slots into a
stack."

A **merge slot** replaces the merge ticket: ordered as soon as the session knows it will open a pull request,
attached to the pull request when it exists, made ready when the gate is green, then called by the orchestrator.

## The slot

One row of `merge_slot`: `workspace, slot_no, repo, base, slug, session, pr, head_sha, state, areas, size,
eta_minutes, depends, note, reviewer, called_ts, expires_ts, phase_ts, ordered_ts, updated_ts, async_review,
async_settled_ts`.

`slot_no` is the order id: a whole number, `#452`, reserved per workspace, monotonic, never reused. `slug` is
the work ticket that ordered it; `session` is that ticket's session, the one that builds, rebases and merges.
`pr` and `head_sha` are absent until the pull request is attached. `areas` is what the session expects to touch
(repeated `--areas`, path prefixes), `size` is `small | medium | large`, `eta_minutes` its rough estimate,
`depends` the slot numbers it must land after.

## State machine

```
ordered ──attach──▶ preparing ──update --ready──▶ ready ──call──▶ called ──merged PR──▶ merged
   │                    │                          │                 │
   │                    │                          │                 └─deadline passes──▶ expired
   └────────cancel──────┴────────────cancel────────┴────────────────cancel─▶ cancelled
                                                          expired ──update --ready──▶ ready
```

- `ordered`: the session knows it will open a pull request. It has no `pr` yet. Visible to the orchestrator with
  its areas, size and dependencies, so the plan sees work in flight.
- `preparing`: the pull request is attached (`merge attach`), its head read off GitHub. The review is asked
  here, so it runs while the gate does. A push to the pull request is `merge update --head` (or a new attach)
  and moves `head_sha`.
- `ready`: the session ran `merge update --ready`, its gate is green on the attached head. Only a ready slot is
  called.
- `called`: the orchestrator called it (`merge call`), with a deadline (`merge.ticket-ttl-minutes`, default 45).
  The session's notice holds the exact rebase-and-merge steps, the lane's `gh` account and merge method. The
  guard opens `gh pr merge` to that session for that pull request until the deadline. A call is extended
  (`merge extend`) or revoked (`merge revoke`). `--admin` is a second gate, never a substitute: the user's ladder
  (`merge.admin`, Settings → Merge) refuses it under `on`, and under the asking levels needs a yes
  the main session gives on the user's word (`merge admin ask`) for that pull request or, until revoked or forever, its repository.
- `merged`: GitHub shows the attached pull request merged. Terminal.
- `expired`: a call whose deadline passed. The session is told; `merge update --ready` requeues the slot on its
  current head (its age, and so its place, is kept), which is how a missed call requeues.
- `cancelled`: the session no longer needs the merge (or the orchestrator/main session dropped it). Terminal.

`depends` never names a slot a live train carries (`merge order|update` refuse it: that slot lands when the train merges), and a train's own slot never waits on the slots it carries: declaring or adopting drops those from its `depends` (logged `dependency-waived`), and the plan and the call see through one written before.

A slot riding a merge train keeps its own state (`ready` typically) and is never called: the train's own slot is.

## Verbs

For a session (its work ticket's session, or the main session on its behalf):

| Verb | Does |
|---|---|
| `merge order --repo --base --areas --size --eta-minutes --depends` | Reserves a slot `ordered`; prints its `#n`. Refused for another session's work ticket. |
| `merge attach --slot --pr` | Reads the pull request off GitHub, refuses a closed one or another lane's base, records `pr`/`head_sha`, asks the review, moves the slot to `preparing`. |
| `merge update --slot [--head] [--ready [--ci-override <reason>]] [--areas] [--size] [--eta-minutes] [--depends] [--note]` | Refreshes the attached head, marks the gate green (`ready`; refused while a check on the head is red or running, unless `--ci-override` logs why), edits what the plan reads. |
| `merge cancel --slot [--note]` | Cancels an ordered, preparing, ready, called or expired slot. |

For the orchestrator alone:

| Verb | Does |
|---|---|
| `merge plan` | The call order it would use, every slot including the not-ready ones: position, lane, areas, size, dependencies, and for each why it is not callable yet. |
| `merge call --slot [--ttl-minutes]` | `ready` → `called`; the checks the old grant made: lane on, head current, review approved or low-risk, no conflicting called slot in the lane, dependencies merged. Tells the session. |
| `merge extend --slot [--ttl-minutes]` | Renews a live call. |
| `merge revoke --slot --reason` | Takes a call back (the orchestrator, the main session or the user). |
| `merge waive --slot [--dependency] --reason` | Drops a dependency (default: all) a slot waits on: a cycle, a holder that stalled, one its session set by mistake. Logged as `dependency-waived` with the reason in the slot's history and told to its session (the orchestrator, the main session or the user). |
| `merge train declare --repo --base --driver --slots …` | Reserves a train on a lane before its pull request exists and names the slots it carries, in order. |
| `merge train add --id --slot` / `merge train drop --id --slot --note` / `merge train end --id --note` | Changes what a train carries. |

Everyone reads `merge status` (the McDonald's board: slot id, session, ticket, state, position, called/ETA) and
`merge plan`.

The old path is gone: `merge request`, `merge withdraw`, `merge grant`, and `merge_ticket` itself.

## Calling order

`merge plan` (and the order `merge call` expects) computes, over the workspace's live slots:

1. **Called first**, by call time: a call in flight is not reordered.
2. **Ready**, small before large, then oldest order first. A slot that shares a change with an already placed ready
   or called slot is deferred behind it, so two pull requests that would conflict never run side by side. Once both
   heads' changed files are read (`merge_head_facts`), the files alone decide: a slot declaring `crates` holds back
   only slots whose diffs touch a file its own diff touches. A slot with no pull request or an unread head falls back
   to its declared `areas` (prefixes meeting at a `/`). `merge call` applies the same rule to the called slots of the
   base, and refuses a slot whose own files, or a called slot's, are not read yet.
3. **Preparing**, then **ordered**: they only ever fill a position after every ready slot of their lane, so the
   board shows where the work in flight will land. They never defer a ready slot: overlap orders only slots whose
   pull requests are ready or called, and a slot with no pull request attached holds nothing back, however large or
   early it is (the plan line of a ready slot says so when one overlaps it).

Left out of the order entirely, each with its reason: a slot on a lane that is off (its merge deploys, or the user
switched it off), a slot whose `depends` are not all `merged` or `cancelled` (the session named them; overlap never becomes one,
and a cycle is said so in its plan line), and a slot riding a merge train
(the train's own slot is the one called). Positions are per lane; lanes are interleaved by the same rule, so the
board reads as one queue.

`merge call` refuses on the facts the old grant refused on and additionally refuses a slot that is not `ready`, a
slot riding a train, and a slot whose dependencies are unmet.

## Trains from slots

A train is `merge_train` (lane, driver, state `assembling | live | merged | ended`, its own pull request, its
own slot) plus `merge_train_member` (the carried slots, in order, each with the head the train contains and the
commit that landed it). Declaring a train before any pull request exists only needs slots, so the orchestrator
can aggregate slots that touch the same area and hand the driver one stack.

The driver orders and attaches its own slot for the train's pull request (body `Carries #a, #b` naming the
carried pull requests); that slot's attach adopts the declared train, which becomes `live`. One review of the
train's diff covers every carried slot; one call merges them all. When the train merges, overlord marks each
carried slot `merged` (`merged-in-train`, remembering the commit) and closes the carried pull requests with
"Merged in #<train>". A carried slot taken off (`merge train drop`) or left behind is `ready` again on its own
head, keeping its verdict. A declared train whose driver is gone is ended by overlord.

## Migration (schema step 55)

`merge_slot` is created and filled from `merge_ticket`: `requested` → `ready`, `granted` → `called` with its
`called_ts`/`expires_ts`, `carried` → `ready` (and its train membership is kept), `merged` → `merged`,
`closed`/`withdrawn` → `cancelled`, `expired`/`revoked` → `expired`. `ordered_ts` is `requested_ts`, so age and
position carry over. Slots are numbered per workspace in creation order.

`merge_event` is rebuilt with `slot_no` (nullable `repo`/`pr`: an event can belong to a slot with no pull
request yet) and its rows mapped to their ticket's slot. `merge_train_member` is rebuilt keyed by
`(workspace, train_id, slot_no)`, its `pr` nullable; `merge_train` gains `slot_no`, resolved from `train_pr`.
`merge_ticket` is dropped.

## What stays

The review gate (`merge_reviews`, `merge_head_facts`, the pool's `review_requests`), the lanes and their
switches, the low-risk rule, the guard's `gh pr merge` call check, the settle pass, report pinning, the late-verdict
follow-up, and every board read are kept; they read a slot instead of a ticket.

## Risks

- The guard cannot see a rebase: "rebase only once called" is the brief's rule, as before.
- An expired call requeues only when its session marks the slot ready again; the pass tells it, and the plan
  shows `expired` with that reason.
- A slot's session is its ticket's: `subject assign`, `subject reassign` and the main session's rename move the
  ticket's live slots (ordered … expired) and the open trains the old session drove for them to the new session, in
  the same transaction. Assign and reassign log `holder-moved` in the slot's history, revoke a called slot (its notice
  went to the old session; the new one marks it ready again) and tell the orchestrator. The rename keeps a call: the
  same agent goes on under the new name. Merged and cancelled slots keep the session that held them.
- A slot ordered early holds no pull request: `merge plan` must keep reading it, and the panel must show it.
