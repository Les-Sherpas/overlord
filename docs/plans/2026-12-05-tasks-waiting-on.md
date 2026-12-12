# Tasks waiting on: implementation plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox as you finish a step, and stop to ask if
> any step is unclear — never guess.

**Goal:** every open ticket on the Tasks page whose pill reads Open or Waiting says what it waits on, derived on the
server from facts overlordd already holds; a ticket nothing explains reads "Waiting on: unknown" in the warning colour.

**Architecture:** a new pure-read module `crates/overlord/src/swarm/waiting_on.rs` derives one `WaitingOn` per open
ticket from the rows the existing readers already use (`store::capacity::session_capacity`, `subjects.pending_brief`,
`asks`, `pins.until`, `waits`, `merge_ticket` + `merge::tickets::{review_gate, review_state}` +
`reviewer::requests::open_merge_request` + `merge::lanes::lane_state`, the session row's `retired_ts`/`gone_ts`, and the
PR's checks). `swarm::table::table_json` attaches it to each open `TableTicket` as `waiting`, so `/api/snapshot`'s table
and `/api/tickets` both carry it. The PR facts pass, which already reads each PR's checks and drops them, records them
in a new `subjects.pr_checks` column. The web reads `waiting` in `lib/snapshot.ts` and draws it under the status pill
(tooltip, linked ticket) and as a "Waiting on" fact on the ticket's side panel.

**Tech stack:** Rust (rusqlite, serde, utoipa), React + zod + TanStack Table, vitest.

**Spec:** the ticket `tasks-waiting-on` (the user: "not knowing = stale task").

## Global constraints

- No change to how tickets are queued, merged or reviewed: read only, except the PR facts pass recording checks it
  already reads.
- One source of truth: reuse the store/merge/reviewer readers named above; no copy of their logic.
- Gates: `just check`, `just test`, `just web-gate` (lint, typecheck, web unit tests).

---

### Task 1: record the PR's checks

**Files:** `crates/overlord-db/src/migrations.rs` (step 36), `crates/overlord-db/tests/schema.rs` (`DEVIATIONS`'
`subjects` row), `crates/overlord/src/swarm/pr_facts.rs` (the `UPDATE` in `refresh_due_prs`).

- [x] Step 36: `ALTER TABLE subjects ADD COLUMN pr_checks TEXT;` (`pass`, `pending`, `fail`, `none`, NULL unread).
- [x] Update the `subjects` deviation's SQL with the new column, as SQLite prints an added column.
- [x] `refresh_due_prs` writes `pr_checks = pr.checks.as_str()` beside `pr_number`/`pr_url` (NULL with no PR).

### Task 2: derive the waiting fact

**Files:** create `crates/overlord/src/swarm/waiting_on.rs`; register it in `crates/overlord/src/swarm/mod.rs`.

**Produces:**

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitingKind { Unassigned, SessionGone, Queued, Starting, Ask, Question, Wait, CiFailing, LaneOff,
    MergeGranted, ReviewChanges, ReviewWaiting, InReview, LaneBusy, MergeGrant, CiRunning, Unknown }

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WaitingOn {
    pub kind: WaitingKind,
    /// The few words under the pill: "Queued behind M · State column as tags".
    pub text: String,
    /// The tooltip's sentence: who or what must move, and how.
    pub detail: String,
    /// The ticket it waits behind, by slug, for a link.
    pub ticket: Option<String>,
}

pub fn waiting_on(db: &Db, key: &str, now: f64) -> Result<HashMap<String, WaitingOn>, Error>
```

First cause wins, in this order, for each open ticket:

1. no session → `unassigned`;
2. its session retired, missing, or absent past `GONE_SECONDS` (`gone_ts`) → `session_gone`;
3. not its session's head (`session_capacity(...).queued` holds it) → `queued`, `ticket` = the running head;
4. `pending_brief` set → `starting`;
5. a pending ask of its session (`asks.state='pending'`) → `ask`;
6. an open main pin with `until ticket:<slug>` → `question` (the pin's text);
7. an unreleased wait of its session (`waits.released_ts IS NULL`) → `wait` (its facts); a `merged:` wait on the
   ticket's own pull request is skipped while it has a live merge ticket, which says more;
8. `pr_checks = 'fail'` → `ci_failing`;
9. a live merge ticket (`live_tickets`, its newest): lane off → `lane_off`; granted → `merge_granted`; review
   `Changes` → `review_changes`; `Pending` with an assigned request → `in_review`, else `review_waiting`; approved or no
   gate: another ticket of the lane granted → `lane_busy`, else `merge_grant`;
10. `pr_checks = 'pending'` → `ci_running`;
11. else `unknown`.

- [x] Unit tests, one per cause, on a `testdb` workspace, asserting `kind`, `text` and `ticket`.

### Task 3: carry it in the table and the contract

**Files:** `crates/overlord/src/swarm/table.rs` (`TableTicket.waiting`, filled for open tickets in `table_json`),
`crates/overlord/src/api/schema.rs` (`TicketsItemFields.waiting`, `TicketWaiting`, `WaitingKind`), `openapi.json`
(`just openapi`), web client (`bun run gen`).

- [x] `waiting: Option<WaitingOn>`, `skip_serializing_if = "Option::is_none"`, none on a closed ticket.
- [x] Bless `openapi.json`; regenerate the client.

### Task 4: draw it

**Files:** `web/src/lib/snapshot.ts` (`waiting` on `subjectSchema`, from the generated zod schema),
`web/src/features/sessions/waiting.tsx` (new: `WaitingLine`), `columns.tsx` (status cell: pill, then the line),
`TicketPanel.tsx` ("Waiting on" fact), `SessionsPage.tsx` (the linked ticket's href and follow), tests in
`sessions.test.tsx`.

- [x] Shown while the status is `open`, `between`, `stalled` or `stopped`; never on `working` or `done`.
- [x] `unknown`, or a ticket the server sent no fact for, reads "Waiting on: unknown" in `text-warn`.
- [x] A `queued` fact links its ticket's panel.
- [x] Tests: the line per status, the unknown warning, the queued link, the side panel fact.

### Task 5: verify

- [x] `just check`, `just test`, `just web-gate` through `run_process`.
- [x] The built daemon over a copy of the live state dir, web on it: N reads "Queued behind M · …" linked, a ticket
      with a requested merge ticket reads its merge cause; screenshot under `docs/screenshots/`, linked in the PR.
