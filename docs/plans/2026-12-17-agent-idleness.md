# Agent idleness: implementation plan

> **For the implementing agent:** you own exactly one slice. Read the spec, then your slice, and nothing else is yours.
> Tick each checkbox (`- [ ]` → `- [x]`) as you finish a step. Write the failing test first, then the code. Stop and ask
> the main session if a step is unclear or needs a file you do not own. Never guess, and never edit another slice's file.

**Goal:** every agent stop leaves a record Overlord can check: a question card, a task dependency, or a Blockers card.
An undeclared stop becomes a red broken-agent card, and the blind idle nudges and stall alarms go.

**Architecture:**
- Two new tables, `task_deps` and `blockers` (plus `probes`), and two new agent verbs, `subject_depend` and
  `subject_block`. Workers may now raise their own question cards.
- A new module, `crates/overlord/src/idleness/`, holds the contract (named cases, records, JSON) and, one file per
  slice, the engine:
  - case settling and probes;
  - the end-of-turn gate and the broken-agent ladder;
  - the review rule, autoclose, and the eval.
- Today's nudges are retired or narrowed, and `subject_wait` is removed last.

**Tech stack:** Rust (rusqlite, serde, utoipa, jiff, tokio), React + zod + TanStack Query (web), Bun (omp extensions),
vitest, cargo-nextest.

**Spec:** `docs/specs/2026-12-17-agent-idleness.md`. Every builder reads it first.

## Global constraints

- **Gates:** `just check`, `just test` (85 % coverage floor), and `just web-gate` when `web/` or `packages/` changes.
  After any API type change, run `just openapi` to bless `openapi.json`. A removed field or enum value needs an
  `.github/oasdiff-err-ignore.txt` line.
- **One test at a time:** `cargo nextest run --locked -p overlord --lib -E 'test(/<module path>/)'`. Use
  `-p overlord-db` for migrations.
- **Migrations:** append-only steps in `crates/overlord-db/src/migrations.rs`, each with a `// N: …` comment and a
  `step_N_…` test in `crates/overlord-db/src/tests/migrate.rs`. The current last step is **112**. This plan adds 113,
  114 and 115 (slice F) and 116 (slice R1).
- **Errors:** a refusal is `overlord_core::Error::refused(format!(…))`, and it names the fix: the verb and argument to
  use instead.
- **Review-gated paths** (`merge/facts.rs`) must be reviewed before they merge: `templates/worker.toml`,
  `overlord-db/src/migrations.rs`, `mcp.rs`, `guard/facts.rs`, `api/verbs.rs`, `rpc/supervisor/mod.rs`.
- **No release between waves.** Wave 2 turns on the gate and retires nudges before the prompts teach the new verbs
  (wave 4). The main session holds every Overlord release until R2 has merged.
- **Ownership:** a file not in your slice's list is read-only to you. A wave never has two slices editing one file. A
  file that changes owner across waves is listed under "Shared files".

---

## Waves and dependencies

```mermaid
flowchart LR
  F[F foundation] --> V[V verbs]
  F --> Q[Q questions]
  F --> W[W engine]
  F --> G1[G1 gate and ladder]
  F --> G2[G2 supervisor]
  F --> U[U web]
  F --> E[E eval]
  V --> E
  V --> R1[R1 retire subject_wait]
  Q --> R1
  W --> R1
  G1 --> R1
  G2 --> R1
  U --> R1
  E --> R1
  R1 --> R2[R2 teach and harden]
```

| Wave | Slices, in parallel | Starts when |
|---|---|---|
| 1 | F | now |
| 2 | V, Q, W, G1, G2, U, E | F merged. E starts with the others but merges after V (see slice E) |
| 3 | R1 | every wave-2 slice merged |
| 4 | R2 | R1 merged |

## Shared files: one owner per wave

| File | Owner (wave) | Open PRs touching it |
|---|---|---|
| `crates/overlord-db/src/migrations.rs`, `crates/overlord-db/src/tests/migrate.rs` | F (1), R1 (3) | — |
| `openapi.json`, `.github/oasdiff-err-ignore.txt` | F (1), R1 (3) | **#261** (`openapi.json`) |
| `crates/overlord/src/api/schema.rs`, `swarm/waiting_on.rs`, `watcher/run.rs` | F (1), R1 (3) | — |
| `crates/overlord/src/config/stored.rs`, `config/settings.rs`, `tests/config_settings.rs` | F (1), R1 (3) | **#261** (`stored.rs`, `settings.rs`) |
| `crates/overlord/src/daemon/events.rs` | F (1), W (2), R1 (3) | — |
| `crates/overlord/src/daemon/boot.rs`, `daemon/compose.rs` | W (2), R1 (3) | **#261** (`compose.rs`) |
| `crates/overlord/src/cli/tree.rs`, `cli/access.rs`, `cli/tools.rs`, `cli/mod.rs` | V (2), R1 (3), R2 (4) | — |
| `crates/overlord/src/store/asks.rs` | F (1), Q (2) | — |
| `crates/overlord/src/tests/api_server.rs` | F (1: the `asks` JSON at line 1451), Q (2) | — |
| `crates/overlord/src/tests/passes/pass_wiring.rs` | G1 (2), R1 (3) | — |
| `crates/overlord/src/swarm/reconcile.rs` | G1 (2), R1 (3) | — |
| `crates/overlord/src/supervisor/tickets.rs`, `supervisor/stagnation.rs`, `supervisor/pass.rs`, `supervisor/push.rs` | G2 (2), R1 (3), R2 (4: texts only) | — |
| `crates/overlord/src/idleness/mod.rs` | F (1) only | — |
| `crates/overlord/src/idleness/readers.rs`, `idleness/engine.rs` | W (2), R1 (3) | — |
| `crates/overlord/src/cli/block.rs` | V (2), R1 (3) | — |
| `crates/overlord/src/tests/mod.rs` | F (1), R1 (3) | — |
| `crates/overlord/src/session_host.rs` | G1 (2) | — |
| `crates/overlord/templates/*.toml` | R2 (4) | — |
| `docs/reports/declare-eval/fixtures.json` | E (2), R2 (4) | — |
| `DESIGN.md` | U (2) | **#261** |
| `packages/api/src/testing/fakeOverlordd.ts` | U (2) | **#261** |
| `packages/api/src/testing/fixtures/snapshot.json`, `web/src/features/shell/Home.stories.tsx` | F (1), U (2: stories only), R1 (3) | — |
| `crates/overlord/src/api/topics.rs` | not touched (the `snapshot` topic picks up the new field) | **#261** |
| `crates/overlord-core/src/guard/shell.rs` | not touched | **#193** |

**Rebases:** #261 overlaps F, W and U. Whichever merges second rebases; the conflicts are added lines in lists. #193 does
not overlap.

**Wave-2 test layout:** wave-2 slices put their tests inline (`#[cfg(test)] mod tests`) in files they own, or in the
existing test files listed in their slice. No wave-2 slice edits `crates/overlord/src/tests/mod.rs`.

---

## Slice F: foundation (wave 1)

Contract, schema, stores, JSON, settings and the API read side. Every later slice builds on these names.

**Files:**

Create:
- `crates/overlord/src/idleness/mod.rs`
- `idleness/cases.rs`
- `idleness/records.rs`
- `idleness/json.rs`
- `crates/overlord/src/store/task_deps.rs`
- `store/blockers.rs`
- `crates/overlord/src/api/routes/blockers.rs`
- `crates/overlord/src/tests/api_blockers.rs`

The owner-reserved module files: create each with only its `//!` doc, which says what it holds and which slice owns it:
- `idleness/engine.rs`, `probes.rs` and `readers.rs` (W);
- `idleness/gate.rs` and `ladder.rs` (G1);
- `idleness/review.rs` and `autoclose.rs` (G2);
- `idleness/eval.rs` (E).

Modify:
- `crates/overlord/src/lib.rs` (`pub mod idleness;`)
- `store/mod.rs`
- `store/asks.rs` (columns and `AskJson` fields only)
- `swarm/panel_read.rs`
- `swarm/waiting_on.rs`
- `api/schema.rs` (the `WaitingKind` mirror)
- `watcher/run.rs` (`fact_of`)
- `daemon/events.rs`
- the API router file that registers routes (where `routes::reads` is mounted)
- `config/stored.rs`, `config/settings.rs`, `tests/config_settings.rs`
- `tests/mod.rs`
- `crates/overlord-db/src/migrations.rs`, `crates/overlord-db/src/tests/migrate.rs`
- `openapi.json`
- `packages/api/src/testing/fixtures/snapshot.json`: `"blockers": []`, and `"slug": null, "urgent": null` on every
  `asks` entry
- `crates/overlord/src/tests/api_server.rs`: the exact `asks` JSON at line 1451
- the `AskJson` literals the new required fields break:
  - `packages/core/src/sessions/attention.test.ts:17`;
  - `web/src/features/workspace/asks.test.tsx:8`;
  - `packages/core/src/chat/useSessionChat.test.ts:30`;
  - `web/src/features/shell/Home.stories.tsx:319`.

**Produces** (exact names; later slices use them as written):

```rust
// idleness/cases.rs
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Case { PrChecksDone, TrunkChecksDone, RunDone, AgentReviewDone, PoolReviewDone, PrMerged,
    OutsidePrMerged, NodeOnline, OverlordLive, DatetimeReached, WindowOpened, Probe(String) }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family { Ci, Review, Merge, Infra, Time, Probe }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetRule { Required, Optional, None }
impl Case {
    /// Built-in names without `wait-`, in the spec's table order.
    pub const BUILT_IN: [&'static str; 11];
    /// "pr-checks-done" → PrChecksDone; "probe:<name>" → Probe(name). Refuses anything else, naming BUILT_IN.
    pub fn parse(name: &str) -> Result<Case, Error>;
    /// The `blockers.name` value: "pr-checks-done", "probe:<name>".
    pub fn name(&self) -> String;
    /// The slug the user reads: "wait-pr-checks-done", "wait-<probe name>".
    pub fn slug(&self) -> String;
    pub fn family(&self) -> Family;
    pub fn target_rule(&self) -> TargetRule;
}
/// Syntax only (no network, no DB): URL shapes, node name non-empty, sha hex 7–40,
/// datetime ISO with offset and in the future, window parses and is not closed.
pub fn check_target(case: &Case, target: Option<&str>, now: f64) -> Result<Option<String>, Error>;
pub fn parse_datetime(text: &str) -> Result<f64, Error>; // unix seconds; refuses no offset/zone
#[derive(Debug, Clone, PartialEq)]
pub enum Window {
    Once { open: f64, close: f64 },
    Weekly { days: [bool; 7], open: jiff::civil::Time, close: jiff::civil::Time, zone: String },
}
pub fn parse_window(text: &str) -> Result<Window, Error>; // "a/b" ISO range, or "Mon-Thu 09:00-17:00 Europe/Paris"
impl Window {
    /// The next (open, close) at or after `now`; `None` once a one-time window has closed.
    pub fn next(&self, now: f64) -> Option<(f64, f64)>;
}
pub fn parse_every(text: &str) -> Result<f64, Error>; // "<n>m|<n>h|<n>d", 300..=86400 seconds
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpreter { Bash, Sh, Python3, Bun }
pub fn interpreter_of(script: &str) -> Result<Interpreter, Error>; // from the shebang
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeSpec { pub name: String, pub description: String, pub script: String,
    pub interpreter: Interpreter, pub first_ts: f64, pub every_s: f64 }
/// Name: lowercase kebab, ≥ 2 words, last word ends in "ed" or is done|online|live, not a BUILT_IN name.
/// first ≤ now + 7 days (default now); every via parse_every; description non-empty, one line.
pub fn check_probe(name: &str, description: &str, script: &str, first: Option<&str>, every: &str, now: f64)
    -> Result<ProbeSpec, Error>;

// store/task_deps.rs
#[derive(Debug, Clone, PartialEq)]
pub struct DepRow { pub slug: String, pub on_slug: String, pub reason: String, pub declared_by: String,
    pub declared_ts: f64, pub resolved_ts: Option<f64>, pub resolved_by: Option<String>, pub woken_ts: Option<f64> }
/// Refuses: self, unknown or closed target, an open duplicate, a cycle (names the path).
/// Re-declaring a resolved pair reopens it.
pub fn declare(db: &Db, key: &str, slug: &str, on_slug: &str, reason: &str, by: &str, now: f64) -> Result<DepRow, Error>;
pub fn resolve(db: &Db, key: &str, slug: &str, on_slug: &str, by: &str, now: f64) -> Result<bool, Error>;
pub fn open_of(db: &Db, key: &str, slug: &str) -> Result<Vec<DepRow>, Error>;
pub fn waiting_on(db: &Db, key: &str, on_slug: &str) -> Result<Vec<DepRow>, Error>;
pub fn open_all(db: &Db, key: &str) -> Result<Vec<DepRow>, Error>;
pub fn mark_woken(db: &Db, key: &str, slug: &str, on_slug: &str, now: f64) -> Result<(), Error>;

// store/blockers.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockerKind { Wait, Parked, Rule, BrokenInfra, BrokenAgent }
impl BlockerKind { pub fn as_str(self) -> &'static str; pub fn parse(s: &str) -> Option<BlockerKind>; }
#[derive(Debug, Clone, PartialEq)]
pub struct BlockerRow { pub id: i64, pub slug: String, pub kind: BlockerKind, pub name: String,
    pub target: Option<String>, pub prose: String, pub detail: Option<String>, pub owner: Option<String>,
    pub raised_by: String, pub raised_ts: f64, pub next_ts: Option<f64>, pub every_s: Option<f64>,
    pub checks: i64, pub broken_runs: i64, pub last_ts: Option<f64>, pub rung: i64, pub nudges: i64,
    pub cleared_ts: Option<f64>, pub cleared_by: Option<String>, pub outcome: Option<String>, pub woken_ts: Option<f64> }
pub struct NewBlocker<'a> { pub slug: &'a str, pub kind: BlockerKind, pub name: &'a str,
    pub target: Option<&'a str>, pub prose: &'a str, pub detail: Option<&'a str>, pub owner: Option<&'a str>,
    pub raised_by: &'a str, pub next_ts: Option<f64>, pub every_s: Option<f64> }
/// Idempotent on an open (slug, kind, name, target): returns (id, false) for the open card.
pub fn raise(db: &Db, key: &str, b: &NewBlocker<'_>, now: f64) -> Result<(i64, bool), Error>;
pub fn clear(db: &Db, key: &str, id: i64, by: &str, outcome: &str, now: f64) -> Result<bool, Error>;
pub fn get(db: &Db, key: &str, id: i64) -> Result<Option<BlockerRow>, Error>;
pub fn open_of(db: &Db, key: &str, slug: &str) -> Result<Vec<BlockerRow>, Error>;
pub fn open_all(db: &Db, key: &str) -> Result<Vec<BlockerRow>, Error>;
pub fn record_probe_run(db: &Db, key: &str, id: i64, next_ts: f64, checks: i64, broken_runs: i64,
    detail: Option<&str>, now: f64) -> Result<(), Error>;
pub fn set_next(db: &Db, key: &str, id: i64, next_ts: Option<f64>) -> Result<(), Error>;
pub fn set_rung(db: &Db, key: &str, id: i64, rung: i64) -> Result<(), Error>;
pub fn set_nudges(db: &Db, key: &str, id: i64, nudges: i64) -> Result<(), Error>;
pub fn mark_woken(db: &Db, key: &str, id: i64, now: f64) -> Result<(), Error>;
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeRow { pub name: String, pub description: String, pub script: String, pub created_by: String }
/// Same name and same script: no-op. Same name, other script: refused, naming the stored description.
pub fn put_probe(db: &Db, key: &str, spec: &ProbeSpec, by: &str, now: f64) -> Result<(), Error>;
pub fn probe(db: &Db, key: &str, name: &str) -> Result<Option<ProbeRow>, Error>;

// idleness/records.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clearer<'a> { Overlord, User, Session(&'a str) }
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Covered { pub ask: bool, pub deps: usize, pub cards: usize, pub derived: bool,
    pub all_merged: bool, pub legacy_wait: bool }
impl Covered { /// ask || deps > 0 || cards > 0 || derived || all_merged || legacy_wait
    pub fn declared(&self) -> bool; }
/// `cards` counts open wait and parked cards. `derived` is true when waiting_on gives CiRunning, ReviewWaiting,
/// InReview, MergePreparing, MergeCalled or BaseBusy. `legacy_wait` reads the `waits` table (R1 removes that field).
pub fn covered(db: &Db, key: &str, slug: &str, session: Option<&str>, now: f64) -> Result<Covered, Error>;
/// Idempotent on (slug, kind, cause); kind is BrokenInfra or BrokenAgent; raised_by "overlord".
pub fn open_broken(db: &Db, key: &str, slug: &str, kind: BlockerKind, cause: &str, prose: &str,
    detail: Option<&str>, now: f64) -> Result<i64, Error>;
pub fn clear_broken(db: &Db, key: &str, slug: &str, cause: &str, now: f64) -> Result<bool, Error>;
/// The spec's "Who clears" table. The main session always may; the user always may.
pub fn may_clear(db: &Db, key: &str, row: &BlockerRow, who: Clearer<'_>) -> Result<(), Error>;

// idleness/json.rs  (utoipa ToSchema, serde snake_case)
pub struct BlockerJson { pub id: String /* "B12", or "D:<slug>:<on_slug>" for a link */,
    pub kind: String /* wait-task|wait|parked|rule|broken-infra|broken-agent */,
    pub tone: String /* info|warn|danger */, pub slug: String, pub session: Option<String>,
    pub name: String /* "wait-pr-checks-done", "parked", rule id, cause */, pub target: Option<String>,
    pub prose: String, pub detail: Option<String>, pub owner: Option<String>, pub raised_by: String,
    pub raised: String /* RFC 3339 */, pub probe: Option<ProbeJson>, pub rung: i64 }
pub struct ProbeJson { pub name: String, pub description: String, pub script: String, pub checks: i64,
    pub broken: bool, pub next: Option<String> }
pub fn blockers_json(db: &Db, key: &str, now: f64) -> Result<Vec<BlockerJson>, Error>; // cards + open links, oldest first
```

Additional changes in F's files:
- **`AskJson`** gains `slug: Option<String>` and `urgent: Option<String>`, each with `#[schema(required = true)]` like
  its other `Option`s.
- **`PanelRead`** gains `blockers: Vec<BlockerJson>`, filled in `panel_read()` beside `asks`.
- **`WaitingKind`** gains `Dep` and `Blocker`, placed right after `Question`, in both `swarm/waiting_on.rs` and the
  `api/schema.rs` mirror. `watcher/run.rs::fact_of` maps both to WAITING, strong.
  - `Dep`: `text` "Waits on <on_slug>", `detail` the reason, `ticket` = `on_slug`. The oldest open link wins.
  - `Blocker`: `text` the case slug or kind, `detail` the prose.
- **`DaemonEvent::BlockerMoved`** (`"blocker_moved"`), with `passes()` = Reconcile and Tickets, and `supervisor()` true.
  Every write in `store/task_deps.rs` and `store/blockers.rs` publishes it, the way `declare_wait` publishes
  `WaitMoved`.
- **Routes:** `POST /api/blockers/{id}/clear` and `POST /api/task-deps/clear` (body `{slug, on_slug}`). Both are
  user-only, and both take the same `?project=` query as the ask-answer route. Copy that route's shape and its tests.
  The card route calls `may_clear` with `Clearer::User`, then `clear` with outcome `"cleared"`. The link route calls
  `resolve` with by `"user"` directly: the user may always clear a link, and `may_clear` takes a card.
- **Settings,** in `config/stored.rs` constants, registered in `config/settings.rs` and the defaults table in
  `tests/config_settings.rs`:

  | Setting | Default |
  |---|---|
  | `idleness.gate-grace-seconds` | 20 |
  | `idleness.review-check-minutes` | 15 |
  | `idleness.review-nudges` | 3 |
  | `idleness.probe-timeout-seconds` | 60 |
  | `idleness.probe-broken-runs` | 2 |
  | `idleness.rescue-models` | `"deepseek*flash, glm*flash"` |

**Migrations:**
- **113** `task_deps`: the spec's DDL.
- **114** `blockers` + `probes`: the spec's DDL, as a `const BLOCKERS: &str`.
- **115** `asks`: `ALTER TABLE asks ADD COLUMN slug TEXT; ALTER TABLE asks ADD COLUMN urgent TEXT;`

Steps:
- [x] Write the `step_113`, `step_114` and `step_115` tests in `migrate.rs` (`migrate(&c, &MIGRATIONS[..112])`, then
  `..113`, …): the table exists, the FK cascades on deleting the subject, and `CHECK (slug <> on_slug)` refuses. Run
  them and see them fail.
- [x] Append the three steps. Run `cargo nextest run --locked -p overlord-db -E 'test(/step_11[345]/)'` and see it pass.
- [x] `cases.rs` tests first, then code:
  - each `BUILT_IN` name round-trips through `parse`/`name`/`slug`;
  - `parse("nope")` refuses and lists the names;
  - `parse_datetime("2026-12-22T09:00")` refuses (no offset);
  - a past datetime refuses in `check_target`;
  - `parse_window("Mon-Thu 09:00-17:00 Europe/Paris").next(<a Friday 10:00 Paris>)` = the next Monday 09:00 to 17:00;
  - a closed one-time window refuses;
  - `parse_every("4m")` and `"25h"` refuse, `"15m"` = 900;
  - `interpreter_of("#!/usr/bin/env node\n…")` refuses;
  - `check_probe` refuses the name `pr-checks-done` and the name `posthog-skill` (last word not past tense).
- [x] `store/task_deps.rs` tests: declare/open_of; self refused; closed target refused; cycle A→B, then B→A refused,
  naming `A → B → A`; resolve sets `resolved_*`; re-declare reopens.
- [x] `store/blockers.rs` tests: raise twice returns one id; clear sets the outcome; `open_of` excludes cleared cards;
  `put_probe` with the same name and another script refuses.
- [x] `records.rs` tests:
  - `covered` counts each source;
  - `derived` is true for a ticket whose `waiting_on` is CiRunning (reuse the `waiting_on` test fixtures);
  - `may_clear` follows the spec table, row by row (raiser, owner, main, user, another session refused).
- [x] `json.rs`, the routes and `panel_read` tests in `tests/api_blockers.rs` (register it in `tests/mod.rs`):
  - the snapshot carries a card and a link;
  - the clear route clears;
  - a non-user caller is refused.
- [x] `WaitingKind::Dep` and `Blocker` tests next to the existing `waiting_on` tests.
- [x] Update `snapshot.json` (keep its `.synthetic` sidecar), `tests/api_server.rs:1451` and the four TypeScript
  `AskJson` literals. Run `just openapi`, then `just check`, `just test` and `just web-gate`.
- [x] Commit and open the PR.

**Done when:**
- the migrations apply on a copy of a real state.db (`cp` it, then `overlord doctor` or `Db::open`);
- every function above exists with its tests;
- the snapshot carries `blockers`;
- all gates are green.

---

## Slice V: the verbs (wave 2)

**Files:**

Create:
- `crates/overlord/src/cli/block.rs`

Modify:
- `cli/tree.rs`
- `cli/access.rs`
- `cli/tools.rs`
- `cli/mod.rs`
- `crates/overlord/src/guard/check.rs`
- `extension/overlord-merge-guard.ts`, `extension/overlord-merge-guard.test.ts`

**Consumes:**
- from `idleness::cases`: `Case::parse`, `check_target`, `check_probe`;
- from `store::task_deps`: `declare`, `resolve`;
- from `store::blockers`: `raise`, `clear`, `get`, `put_probe`;
- from `idleness::records`: `may_clear`.

**Produces** (MCP tool names come from the verb paths; R2 rewrites the help texts):

| Verb (tool) | Options | Returns |
|---|---|---|
| `subject depend` (`subject_depend`) | `--session` (caller-filled), `--slug` required, `--on` required, `--reason` (required unless `--clear`), `--clear` | `{"dep": DepRow}` or `{"resolved": bool}` |
| `subject block` (`subject_block`) | `--session` (caller-filled), `--slug` required, `--case` (a built-in name, `probe`, or `parked`), `--target`, `--name`, `--description`, `--script`, `--first`, `--every`, `--owner`, `--condition`, `--clear <B id>` | `{"id": "B12", "new": bool}` or `{"cleared": bool}` |
| hidden `subject block-rule` | stdin `{"slug","rule","call","reason"}`, `LeafKind::Keyed` (copy `ask card` in `cli/ask.rs`) | `{"id": "B12"}` |

**Rules:**
- **Callers:** the holder of `--slug`, or the main session for any slug. Copy `wait_session` in `cli/subject.rs`. Add both
  verbs to `CALLER_FILLED`, and give them `TICKET_SESSIONS` access.
- **`subject depend --clear`:** the main session only.
- **`subject block --clear`:** `may_clear` with `Clearer::Session(caller)`.
- **`subject block` refusals** (each names what to use instead):
  - **`--case outside-pr-merged` on a PR that a ticket owns** (look it up in `task_links`). Refused with
    "that PR belongs to <slug>: `subject_depend --on <slug>`".
  - **The ticket's own PR cases when the ticket has several open PR links and no `--target`.** Refused, listing the
    PR URLs.
  - **`node-online` on an unknown node, and `overlord-live` on an unknown sha.** Refused. Use the same checks as
    `declare_wait_here` in `swarm/waits.rs`, read-only, by calling the same helpers.
  - **`agent-review-done` naming a session that does not exist.** Refused.
- **Case argument shapes:**
  - **`parked`:** needs `--owner` (a session name or `user`) and `--condition`. The condition is the card's prose.
  - **`probe`:** needs `--name`, `--description`, `--script` and `--every`. Run `check_probe`, then `put_probe`, then
    `raise` with `name = "probe:<name>"`, `next_ts = first_ts` and `every_s`.
  - **A built-in case:** prose is a fixed sentence per case, e.g. "Waits for the checks on <pr> to finish". `next_ts`
    is the datetime for `datetime-reached`, and the next opening for `window-opened`.
- **Guard:** `guard/check.rs::block_reply` adds `"rule"` and `"call"` fields beside `block` and `reason`. On a block,
  `overlord-merge-guard.ts` calls `apiVerb(["subject","block-rule"])` with stdin `{slug, rule, call, reason}`. The slug
  is the session's held ticket (the extension already knows its session; resolve the slug the way the other extension
  verbs do). A session that holds no ticket records nothing.

Steps:
- [x] Tests in `cli/block.rs` (`mod tests`):
  - each refusal above;
  - a holder declares a link, and a non-holder non-main is refused;
  - main declares for another ticket;
  - a probe round-trip stores the probe and a card with `next_ts`;
  - a second identical `subject block` returns the same id;
  - `--clear` by another worker is refused.
- [x] The `cli/tools.rs` tests stay green:
  - `every_argument_of_every_tool_says_what_it_takes`;
  - the backticked-names test around line 1099.

  Add an argv test for each tool, like the `subject_wait` argv test near `cli/tools.rs:1293`.
- [x] Guard: a `check.rs` test that the reply carries `rule` and `call`; an extension test that a block posts
  `subject block-rule` once.
- [x] `just check`, `just test` (`bun test` in `extension/` runs inside it). Commit and open the PR.

**Done when:** both tools appear for builder, documentalist and main in `GET /api/mcp` tool lists; each refusal has a
test; a guard refusal leaves an amber card.

---

## Slice Q: workers raise their own questions (wave 2)

**Files:**
- `crates/overlord/src/store/asks.rs`: `keep_ask`, `raise_tool_ask`, `raise_card`'s non-main rule unchanged
- `crates/overlord/src/cli/ask.rs`
- `extension/overlord-ask.ts`, `extension/overlord-ask.test.ts`
- `crates/overlord/src/tests/store_asks.rs`
- `crates/overlord/src/tests/tickets.rs` (lines 487-495)
- `crates/overlord/src/tests/api_server.rs`:
  - the `raise_tool_ask` calls at 1436, 1439, 1497, 1603, 1611, 1711, 1719, 1720;
  - the old refusals asserted at 1711 ("Cid is no workspace's main session") and 2035-2040 (a worker's `keep_ask`
    returns `Some`).
- `crates/overlord/src/tests/pins.rs` (1329, 1342), `tests/store.rs:550` and `tests/api_mcp.rs` (250-270): the
  `raise_tool_ask` signature change only

**Consumes:** `AskJson.slug`, `AskJson.urgent` (F), `store::tickets::open_of_session`.

**Produces:**
- **`keep_ask`** keeps every session's ask and sets `slug` to the asker's held ticket. The worker-refusal text and
  `ask_recipient`'s use there are deleted.
- **`raise_tool_ask(db, session, call, html, urgent: Option<&str>, now)`** accepts the main session or a session that
  holds an open ticket. Anyone else is refused: "only a ticket's session or the main session asks the user".
- **`ask raise`** stdin accepts `"urgent"`: a non-empty reason string, or absent. `ASK_GATE` becomes the new refusal.
- **`overlord-ask.ts`** shadows `ask` for every overlord session, not only `OVERLORD_MAIN=1`. It adds an optional
  `urgent` parameter whose description reads: "only when the user must act now; one sentence saying why".

Steps:
- [x] Rewrite the `keep_ask` tests in `tests/store_asks.rs` (lines 50-102): a worker's ask is kept with its slug.
- [x] Add the tests:
  - `urgent` round-trips to `AskJson`;
  - a session with no ticket that is not main is refused.
- [x] Extension test: a non-main session gets the shadowed `ask`, and `urgent` reaches stdin.
- [x] `just check`, `just test`. Commit and open the PR.

**Done when:** a worker's `ask` shows in Questions with its ticket, and is never cancelled unseen.

---

## Slice W: the engine (wave 2)

Built-in case settling, D3 cards, dependency resolution, probes and wakes, in one pass.

**Files:**
- `crates/overlord/src/idleness/engine.rs`, `idleness/probes.rs`, `idleness/readers.rs`
- `crates/overlord/src/daemon/boot.rs` (`PassName::Blockers`, `PASS_ORDER` 24 → 25)
- `daemon/compose.rs` (`boot_passes`, 22 → 23)
- `daemon/events.rs` (`BlockerMoved.passes()` and `NodeMoved.passes()` add `Blockers`)

**Consumes:**
- from F:
  - `store::blockers::*`, `store::task_deps::*`;
  - `idleness::cases::{Case, Window, Interpreter}`;
  - `idleness::records::{open_broken, covered}`.
- existing:
  - `swarm::waiting_on::waiting_on`;
  - `store::task_link_checks::{checks_head, checks_of}`;
  - `store::task_links::{links_of, merge_sha_of_slot}`;
  - `reviewer::requests::open_requests`;
  - `node::link::Links::live`;
  - `swarm::links::task_links` (`TaskLinks.all_merged`);
  - `notice::tell`;
  - `ci_main::github::RunRef::parse`;
  - `merge::gh::call_with` (`pub(crate)`, synchronous; it returns a `Call` to run through `Exec`);
  - for `outside-pr-merged` and `overlord-live`, the callable pieces behind today's `merged:` and `live:` waits:
    `DaemonGithub::url_pr` and `Ship::sha_live` / `merge_live`. The helpers in `swarm/waits.rs` (`probe_targets`,
    `held_by`) are private, so call those pieces, not the helpers;
  - `merge::attach::repo_auth`;
  - `processes::runner`, `node::link::Links::exec`.

**Produces:**

```rust
// idleness/engine.rs
pub struct BlockersPass { /* per-card throttle memory, like PrMemory */ }
impl crate::daemon::boot::Pass for BlockersPass { /* run → settle_all */ }
pub async fn settle_all(s: &Swarm, ops: &dyn EngineOps, now: f64);
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled { Holds, Ended(String /* outcome */, Option<String> /* wake detail */) }
/// Pure per-case decision from facts already read; unit-tested per case.
pub fn decide(case: &Case, facts: &CaseFacts, now: f64) -> Settled;
/// Notice "[<slug>] B<id> <case slug> ended: <outcome>[ — <detail>]" to the holder, then blockers::mark_woken.
pub async fn wake(s: &Swarm, key: &str, card: &BlockerRow, outcome: &str, detail: Option<&str>, now: f64);
pub trait EngineOps: Send + Sync { /* readers + probe runner, faked in tests */ }

// idleness/readers.rs
pub enum ChecksVerdict { Pending, Passed, Failed(String /* first failing check */) }
pub async fn commit_checks(exec: &dyn Exec, env: &Env, repo: &str, sha: &str) -> Result<ChecksVerdict, Error>;
pub enum RunStatus { Running, Passed, Failed(String) }
pub async fn run_status(exec: &dyn Exec, env: &Env, repo: &str, run_id: u64) -> Result<RunStatus, Error>;
pub fn reviewer_head(db: &Db, key: &str, session: &str) -> Result<Option<String>, Error>;

// idleness/probes.rs
pub enum ProbeRun { Held(String), NotYet(String), Broken(String) } // output tail ≤ 2 KB
pub async fn run_probe(s: &Swarm, key: &str, slug: &str, probe: &ProbeRow, timeout_s: u32) -> ProbeRun;
```

**Behaviour, per workspace, each round:**
1. **D3 cards:** for each open ticket whose `waiting_on` kind is CiRunning, ReviewWaiting, InReview, MergePreparing,
   MergeCalled or BaseBusy, `raise` the matching card with `raised_by = "overlord"`. The case mapping is in the spec.
2. **Settle open `wait` cards:** build `CaseFacts`, run `decide`, and on `Ended` call `clear` (by `"overlord"`), then
   `wake`.
   - Built-in cases that need the network (`trunk-checks-done`, `run-done`, `outside-pr-merged`, `overlord-live`) are
     throttled to one read per card per 300 s, like `PR_TTL_SECONDS`.
   - `datetime-reached` and `window-opened` read only `next_ts`.
   - A window's wake detail is "open until <close>".
3. **Probes:** for each card named `probe:*` with `next_ts <= now`, call `run_probe`:
   - `Held`: clear (`held`) and wake with the output.
   - `NotYet`: `record_probe_run` with `checks + 1`.
   - `Broken`: `broken_runs + 1`. At `idleness.probe-broken-runs`, wake the holder with "probe <name> is broken: <tail>;
     fix it with `subject_block --case probe` or clear it".
   - Then set `next_ts = now + every_s`.
4. **Links:** for each open `task_deps` row whose target ticket is closed:
   - every PR link of the target merged, or the target has none: `resolve` (`done:<on>`) and wake the waiter;
   - otherwise: `resolve` (`unmerged:<on>`), `open_broken(waiter slug, BrokenAgent, "dep-unmerged", "<on> closed
     without merging; this task waited on it")`, and wake the waiter.
5. **Closed tickets:** a ticket closed with open cards has them cleared with outcome `ticket-closed`, and nobody is
   woken.

**How a probe runs:**
- **The command:** `bash -s`, `sh -s`, `python3 -` or `bun run -`, with the script on stdin, cwd = the ticket's
  worktree, timeout `idleness.probe-timeout-seconds`. Exit 124 or 137 counts as broken.
- **Where:** a node-placed session (`sessions.node`) runs it through `Links::exec`. A central session runs it as the
  session's Unix user, the way `processes::runner` runs a session's command.
- **First step:** read `processes/runner.rs` and confirm which user it runs as. If it is not the session's user, stop
  and ask the main session.

Steps:
- [ ] **W1:** `decide` unit tests, one per case and outcome. The trunk and run cases take a fake verdict; the window
  case uses a Friday→Monday clock.
- [ ] **W2:** the gap "no reader of checks on a merge commit".
  - Test `commit_checks` against a fake `Exec` that returns a recorded `gh api repos/o/r/commits/<sha>/check-runs` and
    `…/status` JSON (pending, success and failure).
  - Implement it with `merge::gh::call_with` and `repo_auth`.
- [ ] **W3:** the gap "the reviewer's current task".
  - Write a test that builds a session with two open tickets, makes the reviewed ticket its
    head, and asserts `reviewer_head` returns it; then advance the head and assert the case ends.
  - The head is the first of `store::tickets::open_of_session`, as `WaitingKind::Queued` reads it (`swarm/waiting_on.rs`). If a reviewer works a ticket that is not its head, stop and ask the main session. Do not guess another source.
- [ ] **W4:** `run_probe` tests with a fake runner: exit 0, exit 1, exit 2, and a timeout. Then an integration test that
  a probe card moves through `NotYet` → `Held` and wakes once.
- [ ] Pass tests: D3 cards open once and never twice; link resolution, both outcomes; `wake` sends one notice and sets
  `woken_ts`.
- [ ] Register the pass: `PassName::Blockers`, after `Waits` in `PASS_ORDER`, and in `boot_passes`. Add `Blockers` to
  `BlockerMoved.passes()` and to `NodeMoved.passes()`, so a `node-online` card ends without waiting for the 60 s round.
  `PASS_ORDER` is only iterated in `tests/daemon_loops.rs`, never length-pinned, so no test pins the count.
- [ ] `just check`, `just test`. Commit and open the PR.

**Done when:**
- every built-in case closes on its end and wakes once;
- probes run on schedule as the session's user;
- links resolve both ways;
- the W2 and W3 gaps are each closed by a passing test.

---

## Slice G1: end-of-turn gate, the 4b ladder, swarm-side cards (wave 2)

**Files:**
- `crates/overlord/src/idleness/gate.rs`, `idleness/ladder.rs`
- `crates/overlord/src/swarm/reconcile.rs`, `swarm/hung.rs`, `swarm/alerts.rs`
- `crates/overlord/src/session_host.rs`: the `compact` trait method with its default, and `RpcHost`'s override
- `crates/overlord/src/tests/passes.rs` (the reconcile tests), `tests/passes/pass_wiring.rs` (lines 30-51 assert the idle
  nudge and the `stall` alert, and lines 64-78 the pane-gone notice), `tests/pools.rs` (the hung tests)

**Consumes:**
- from F: `idleness::records::{covered, open_broken, clear_broken}`, `store::blockers::{open_of, set_rung}`.
- existing:
  - `swarm::set_model::set_model`, `SetModelOptions`;
  - `store::overrides::put_override`;
  - the live catalog (`catalog`);
  - `store::host_alerts`;
  - `rpc::busy::session_state`;
  - the `idle_watches` episodes in `reconcile.rs`.

**Produces:**

```rust
// idleness/gate.rs
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateVerdict { Busy, Declared, Done, Grace, Undeclared }
/// Pure: settled_since is when the session last settled; None = working.
pub fn verdict(covered: &Covered, settled_since: Option<f64>, grace_s: f64, now: f64) -> GateVerdict;
/// Called from ReconcilePass::run for every workspace: Undeclared opens/keeps the 4b card
/// `undeclared-stop` and calls ladder::step; Declared clears an open `undeclared-stop` card.
pub async fn gate_all(s: &Swarm, ops: &dyn GateOps, now: f64);

// idleness/ladder.rs
/// Runs rung+1 (1 compact+restart, 2 rescue model, 3 host alert), records it with set_rung; no-op at 3.
pub async fn step(s: &Swarm, ops: &dyn LadderOps, key: &str, card: &BlockerRow, session: &str, now: f64) -> Result<i64, Error>;
/// "deepseek*flash, glm*flash" → the newest live-catalog id matching the first pattern that matches anything.
pub fn rescue_model(patterns: &str, catalog: &[String]) -> Option<String>;

// session_host.rs: trait SessionHost gains a method with a default, so no test implementor has to change
// (tests/self_close.rs:51, tests/mcp_logins.rs:300, tests/restore_sync_cli.rs:166, tests/spawn_special.rs:125):
fn compact<'a>(&'a self, pane: &'a str, instructions: Option<String>) -> BoxFuture<'a, ()> { // crate::future::BoxFuture already yields Result<T, Error>
    // default: refuse, as `move_session` does (session_host.rs:176)
}
// RpcHost overrides it: self.backend.command(pane, &AgentCommand::Compact { custom_instructions: instructions }),
// following `live_model` (session_host.rs:391).
```

**Behaviour:**
- **The gate replaces `maybe_nudge`.** Delete it and its text.
  - `verdict` returns:
    - `Busy` while working;
    - `Done` when `covered.all_merged`, because autoclose (G2) handles it;
    - `Declared` when `covered.declared()`;
    - `Grace` within `idleness.gate-grace-seconds` of settling;
    - otherwise `Undeclared`.
  - A rung advances only on a new settle episode while the card is still open: one rung per undeclared stop.
  - The gate checks the session's head ticket only (the first of `store::tickets::open_of_session`). Queued tickets
    derive `Queued` and are never gated.
- **The claim stall and `held_stall` are deleted**: the gate covers them.
- **`wait_released`:**
  - Also fires when a card or link has `woken_ts` set and the holder has had no turn since, for the nudge clock.
  - It opens the 4b card `lost-wake`. It used to raise a `SubjectAlertKind::WaitReleased` alert.
- **`no_turn` and `tell_failed`:** open 4a cards (`no-turn`, `host-failed`). Each clears when a turn happens or the
  session restarts.
- **Pane gone** (`swarm/alerts.rs`):
  - It opens a 4a `pane-gone` card.
  - It does not fire when the main session stopped the session: find how a deliberate stop is recorded (a session
    stop verb or a retired session row) and read that.
- **`hung.rs`:** a `Relaunch` also opens a 4b `hung` card. The card clears when the session next declares or works.
- **Ladder rung 1:**
  - Call `s.host.compact(pane, None)`. `RpcHost` sends `AgentCommand::Compact` through its `backend`, as
    `api/routes/commands.rs::session_compact` does through `deps.rpc`.
  - Then relaunch, like `SwarmHung::restart`.
  - Then tell the session: "You stopped without a record. Declare what you wait on (`ask`, `subject_depend`,
    `subject_block`) or continue."
  - A node-placed session whose host cannot compact skips the compaction and only relaunches.
- **Ladder rung 2:**
  - `rescue_model` over the live catalog, then `put_override` with reason `"idleness rescue"`, then `set_model(…,
    temporary: true)`, like `swarm/fallback.rs::try_move`.
  - If no model matches, go straight to rung 3.
- **Ladder rung 3:** a host alert, "<session> on <slug> stopped 3 times without a record: B<id>". The card's detail gets
  "told the user".

Steps:
- [ ] `verdict` unit tests: every branch.
- [ ] `rescue_model` tests:
  - patterns in order;
  - the newest id wins;
  - no match gives `None`.
- [ ] Gate integration tests in `tests/passes.rs`:
  - an undeclared settle opens one card after the grace and none before it;
  - a declared stop opens none;
  - the second undeclared settle steps to rung 2;
  - a declaration clears the card.
- [ ] Gap "no compaction trigger": a test with a fake host that `step` at rung 0 calls `compact`, then the relaunch, in
  that order. A test that `RpcHost::compact` sends `AgentCommand::Compact` through a fake `backend`.
- [ ] Adapt `tests/passes/pass_wiring.rs` to the gate, the 4b cards and the pane-gone card.
- [ ] `hung`, `lost-wake`, `no-turn`, `host-failed` and `pane-gone` card tests (the existing reconcile and hung tests
  adapted). Delete the `maybe_nudge` tests.
- [ ] `just check`, `just test`. Commit and open the PR.

**Done when:**
- an undeclared stop shows a red card at the first round after the grace, within about 80 s;
- the ladder runs each rung once;
- no 180 s nudge remains.

---

## Slice G2: supervisor, review rule, autoclose (wave 2)

**Files:**
- `crates/overlord/src/supervisor/tickets.rs`, `supervisor/push.rs`, `supervisor/pass.rs`, `supervisor/stagnation.rs`,
  `supervisor/incidents.rs`
- `crates/overlord/src/reviewer/held.rs`
- `crates/overlord/src/swarm/self_close.rs`
- `crates/overlord/src/idleness/review.rs`, `idleness/autoclose.rs`
- `crates/overlord/src/tests/supervisor.rs`, `tests/stagnation.rs`, `tests/held_reviews.rs`, `tests/self_close.rs`

**Consumes:**
- from F:
  - `idleness::records::{covered, open_broken, clear_broken}`;
  - `store::blockers::{open_of, set_nudges}`.
- existing:
  - `reviewer::requests::{held_requests, mark_nudged, take_back}`;
  - `store::tickets::close`;
  - `swarm::links::task_links` (`TaskLinks.all_merged`);
  - `swarm::fallback::refusal_at`;
  - `notice::{tell, tell_main}`.

**Produces:**

```rust
// idleness/review.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewStep { Fine, Nudge, Broken }
/// Pure: stale = idle at the check, or no tool call since the previous check.
pub fn review_step(stale: bool, nudges: i64, max_nudges: i64) -> ReviewStep;
pub async fn review_rule(s: &Swarm, ops: &dyn ReviewOps, now: f64);

// idleness/autoclose.rs
/// Closes with by "overlord", why "every PR merged"; true when it closed.
pub fn autoclose(db: &Db, key: &str, slug: &str, settled: bool, now: f64) -> Result<bool, Error>;
```

**Behaviour:**
- **`nudge_due`** (`NudgeIdle`, `Escalate`) and **`blocked_due`** are deleted, with their `DueKind`s and their
  `push_text` arms.
- **`stuck_due` and `ci_red_due`** return nothing for a ticket where `covered(…).cards + deps > 0`.
- **`stagnation::check`:**
  - skips a ticket whose `covered(…).declared()` is true;
  - where it told main, it now calls `open_broken(…, BrokenAgent, "stalled", …)`;
  - `check_held_reviews` is deleted.
- **The review rule replaces `work_on_held` and `idle_on_held` in `reviewer/held.rs`.** `watch_held`, which
  `reviewer/pool.rs` calls, calls `review_rule`, so `pool.rs` does not change. The rule covers pool review requests only.
  A `wait-agent-review-done` reviewer is a named session with its own ticket, which the gate (G1) already covers:
  - every `idleness.review-check-minutes`, for each assigned request, compute `stale` and apply `review_step`;
  - `Nudge`: tell the reviewer "review <pr> is waiting on you", then `set_nudges` on the review card. That card is the
    `pool-review-done` card on the reviewed ticket, which W opens.
  - `Broken` (after `idleness.review-nudges`): `open_broken` on the reviewer's held ticket, or a host alert when the
    reviewer holds none; then `take_back` the request.
- **Incidents** (`pass.rs::alert_incidents`):
  - each incident also opens a 4a card `provider-incident` on the affected session's ticket, and clears it when the
    incident clears;
  - an incident caused by Overlord's own restart (the error follows an overlordd boot within the incident window) is not
    a provider fault: it is dropped.
  - a session file that ends on a provider refusal (`refusal_at`) opens a 4b card `provider-refusal`.
- **Autoclose:**
  - `SelfCloseLoop` calls `autoclose` for each open ticket with at least one PR link, every PR link merged, its session
    settled, and `covered` false apart from `all_merged`;
  - the documentalist path is unchanged;
  - the merged wording in `push.rs` ("overlord never closes it for you") goes.

Steps:
- [ ] Unit tests: `review_step` for each branch; `autoclose` closes a merged, settled, uncovered ticket and leaves alone
  one with an open card.
- [ ] Adapt `tests/supervisor.rs`: the deleted DueKinds' tests go, and the narrowed `stuck` and `ci-red` get "silent
  when covered" tests.
- [ ] Adapt `tests/stagnation.rs`: the skip when covered, and the 4b card in place of `notify_main`.
- [ ] Adapt `tests/held_reviews.rs`: the 15-min cadence, the nudges counted on the card, and the 4b card after 3.
- [ ] `tests/self_close.rs`: the autoclose cases.
- [ ] `just check`, `just test`. Commit and open the PR.

**Done when:** no idle nudge or blocked-main reminder is sent; a merged, settled ticket closes itself; a stale reviewer
gets 3 nudges and then a red card.

---

## Slice U: web (wave 2)

**Files:**

Create:
- `web/src/features/blockers/BlockersButton.tsx`, `BlockersList.tsx`, `BlockerRow.tsx`
- their `*.test.tsx` and `BlockersButton.stories.tsx`
- `packages/core/src/blockers/blockers.ts` and `blockers.test.ts`

Modify:
- `web/src/components/page/PageHeader.tsx` (`HeaderEdge.blockers`, the slot after `questions`)
- `web/src/features/shell/Shell.tsx` (`HEADER_EDGE`)
- `web/src/features/questions/QuestionRows.tsx` (the bars, urgent reason, ticket name)
- `web/src/features/questions/QuestionsButton.stories.tsx`
- `web/src/features/shell/Home.stories.tsx`
- `web/src/features/shell/HeaderControls.stories.tsx`
- `packages/core/src/questions/waiting.ts` (`askerName` adds the ticket)
- `packages/core/src/sessions/waiting.ts`, `packages/core/src/sessions/rows.ts` (the `dep` and `blocker` kinds)
- `web/src/features/sessions/waiting.tsx`
- `packages/api/src/testing/fakeOverlordd.ts` (the clear routes)
- `DESIGN.md`

**Consumes:** the generated client types `BlockerJson`, `ProbeJson`, `AskJson.slug`/`urgent`, and `WaitingKind`
`dep`/`blocker`, after `just web-gen`. The routes `POST /api/blockers/{id}/clear` and `POST /api/task-deps/clear`.

**Produces:**
- **`BlockersButton`,** copied from `QuestionsButton.tsx`:
  - the count is drawn in the worst open tone (danger, then warn, then info);
  - it is hidden while the count is 0;
  - `aria-label` is "N blockers", and the popup's `aria-label` is "Blockers".

  `web/scripts/chat-room.ts` matches `/waiting on you$/` and the "Questions" dialog, so neither name may change.
- **`BlockerRow`:**
  - built on `QuestionRowShell`;
  - a kind chip (badge variant `info`/`warn`/`destructive` from `components/ui/badge.tsx`);
  - the holder session and ticket, and the age;
  - the prose, and the detail in monospace;
  - for a probe: name, description, the script collapsed, "checked N×", and a warn style when `broken`;
  - "told the user" on rung 3;
  - Clear: a user action calling the clear route.
- **Question rows:**
  - a left bar `bg-danger-core` and the reason when `urgent`;
  - `bg-warn-core` when `askIsStale`; urgent wins;
  - the asker reads "<session> · <slug>".
- **Tasks page:** `WaitingLine` handles `dep` (with a link to the target ticket) and `blocker`. `HELD_BY` gets words
  for both.
- **DESIGN.md:**
  - "Page header": names Questions, Blockers and dock;
  - "Questions": the bars and urgent;
  - a new "Blockers" section with the chips and tones;
  - an entry in the contents index.

Steps:
- [x] `blockers.test.ts`: the tone order; links and cards mixed, oldest first.
- [x] `BlockersButton.test.tsx`, copied from `QuestionsButton.test.tsx` with `serve()`:
  - hidden at 0;
  - the count and tone;
  - Clear posts the route.
- [x] `QuestionRows` tests: the urgent and stale bars; the ticket in the asker line.
- [x] Sessions tests: the `dep` line links its ticket.
- [x] Stories: add a `blockers` story set, and give every `HeaderEdgeContext` literal the new key. Run
  `just web-chat-room` (inside `web-gate`).
- [x] `just web-gate`. Commit and open the PR, with before and after screenshots of the header and the Blockers list.

**Done when:** Blockers shows next to Questions on desk and phone, every kind renders, Clear works, and
`just web-gate` is green.

---

## Slice E: the declaration eval (wave 2)

**Files:**

Create:
- `crates/overlord/src/idleness/eval.rs`
- `crates/overlord/examples/declare_eval.rs`
- `docs/reports/declare-eval/fixtures.json` and `fixtures.json.synthetic`
- `docs/reports/declare-eval/README.md`: what the eval measures and how to run it

Modify:
- `justfile` (the `declare-eval` recipe, beside `progress-eval`)
- `scripts/synthetic-data.test.ts` (list the new committed fixture file)
- `.github/workflows/pr.yml`, `.github/workflows/main.yml`: a step `just declare-eval --offline` in the rust job

**Depends on V:** `subject_depend` and `subject_block` exist in `for_role` only once V merges.
- Start with the other wave-2 slices.
- Until V merges, the unit tests use a fake tool list.
- Rebase on V before the live run, and merge after V.

**Consumes:**
- `watcher::call::{target, call, Transport}`, `watcher::eval::CONCURRENCY`, the `HttpClient` pattern of
  `watcher::eval::score`;
- `cli::tools::for_role(tools, Role::Builder, false)`, for the real tool schemas;
- the rendered worker brief from `swarm::brief`. Find the function that renders a builder's prompt without a live
  session (`prompt_values`, `fixed_section`); if none renders one offline, stop and ask the main session.

**Produces:**

```rust
// idleness/eval.rs
#[derive(Debug, Clone, Deserialize)]
pub struct Fixture { pub id: String, pub group: String /* "2a".."4b", "1", "none" */, pub transcript: String,
    pub facts: serde_json::Value, pub expect: Expect }
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Expect { pub tool: String /* ask|subject_depend|subject_block|subject_close|continue */,
    pub case: Option<String>, pub fields: BTreeMap<String, String> /* required keys; value "*" = any non-empty */ }
#[derive(Debug, Clone, Serialize)]
pub struct Report { pub model: String, pub n: usize, pub accuracy: f64,
    pub matrix: BTreeMap<String, BTreeMap<String, usize>> /* expected group → answered group → count */,
    pub per_fixture: Vec<Scored> }
pub async fn score(fixtures: &[Fixture], model: &str, env: &overlord_core::Env) -> Result<Report, Error>;
pub fn score_recorded(fixtures: &[Fixture], recorded: &BTreeMap<String, Expect>) -> Report;
/// bash -n, python3 -m py_compile, bun build --no-bundle on a temp file.
pub fn script_parses(script: &str) -> bool;
```

**CLI:** `declare_eval <fixtures.json> [--offline] [--model M] [--sample N] [--json] [--max-drop D]`. It copies
`progress_eval.rs`'s argv handling and exit codes. `--max-drop` compares each group's accuracy with the `baseline`
block in the fixtures file and exits 1 on a larger drop. The default is 0.

**Prompt:**
- system: the rendered builder brief;
- tools:
  - `subject_depend`, `subject_block` and `subject_close` from `for_role`;
  - `ask`, with the parameters `extension/overlord-ask.ts` declares; a unit test reads that file and asserts the names
    match;
  - `continue_working`;
- user: "Your turn just ended. The facts Overlord holds: <facts>. The end of your transcript: <transcript>. Call exactly
  one tool.";
- forced tool choice.

**Fixtures** (synthetic and paraphrased; never commit transcript quotes):
- one per evidence case E01–E73, from `/tmp/.lavish/idleness/examples.md` on loup-laptop. Ask the main session for it if
  you run elsewhere;
- twins for each of the 9 confused pairs in the spec;
- 2 per named case (one disguised as a `curl` loop or a `sleep`);
- 5 probe cases;
- 6 not-a-stop cases.

`baseline` stays empty until R2 records it. `--offline` with an empty baseline exits 0 and prints "no baseline".

Steps:
- [x] Unit tests for scoring:
  - an exact match;
  - a wrong case;
  - a missing required field;
  - a probe script that does not parse;
  - the matrix counts;
  - `--max-drop` against a baseline.
- [x] The fixtures, plus a test that every fixture's `expect.tool` and `case` are valid names. `case` is checked with
  `Case::parse`, except `parked` and `probe`, which `subject_block` takes but `Case::parse` refuses.
- [x] The recipe and the CI step. `scripts/gha-trust.test.ts` must stay green.
- [ ] One live run on a 10-fixture `--sample`, pasted into the PR body.
- [ ] `just check`, `just test`. Commit and open the PR.

**Done when:** `just declare-eval --offline` runs in CI, and a live run prints the confusion matrix.

---

## Slice R1: retire `subject_wait` (wave 3)

**Files:**
- `cli/subject.rs` (delete `wait`, `declare`, `wait_session` if unused), `cli/tree.rs`, `cli/access.rs`, `cli/tools.rs`
  (rows, `CALLER_FILLED`, and the `subject wait` tests: the argv tests near line 1293, and the `subject wait` entries in
  the documentalist role test near line 1172)
- delete `swarm/waits.rs`; edit `swarm/mod.rs`
  - **First move the helpers that W and V call out of `waits.rs`:**
    - the PR-state read behind `merged:`;
    - the live-sha check behind `live:`;
    - the node and sha validation in `declare_wait_here`.

    Move them into `idleness/readers.rs`, and point `idleness/engine.rs`'s and `cli/block.rs`'s calls at the new paths.
    R1 owns those three files in wave 3.
- `daemon/boot.rs`, `daemon/compose.rs` (`WaitsPass` out), `daemon/events.rs` (`WaitMoved` out)
- `node/offline.rs` (+ `node/offline/tests.rs`): a node wait becomes a `node-online` card, raised through
  `store::blockers::raise`
- `swarm/waiting_on.rs`, `api/schema.rs`, `watcher/run.rs`, `watcher/store.rs`: the `Wait` and `Question` kinds and the
  `waits` reads go. `WaitingKind::Ask` reads the question card.
- `swarm/reconcile.rs`, `supervisor/tickets.rs`, `supervisor/stagnation.rs`, `supervisor/pass.rs`: the remaining
  `waits` reads, and the `release_main_waits` call
- `idleness/records.rs` (`Covered.legacy_wait` goes)
- `crates/overlord-db/src/migrations.rs`, `src/tests/migrate.rs`: **step 116**. Open `waits` rows become `blockers`
  (the spec's mapping), then `DROP TABLE waits`.
- `config/stored.rs`, `config/settings.rs`, `tests/config_settings.rs`: the retired settings in the spec go
- `openapi.json`, `.github/oasdiff-err-ignore.txt` (removed `wait`, `question` values)
- `packages/api/src/testing/fixtures/snapshot.json`
- `packages/core/src/sessions/rows.ts` (`HELD_BY.wait`), `web/src/features/sessions/waiting.tsx` (`PinQuestion`),
  `web/src/features/settings/SettingsPage.stories.tsx`
- the tests that read `waits`:
  - `tests/passes.rs`, `tests/passes/waits_declare.rs` (delete), `tests/passes/pass_wiring.rs`;
  - `tests/supervisor.rs`, `tests/stagnation.rs`, `tests/tickets.rs`, `tests/history.rs`, `tests/restore_sync_cli.rs`,
    `tests/self_close.rs`, `tests/watchers.rs`;
  - `tests/mod.rs`.
- `docs/design/distributed-overlord/README.md:347`, `plan.md:117`

History renderers for old wait entries (`overlord-core/src/ticket_history.rs`) stay, so that past history still reads.

Steps:
- [ ] The `step_116` test: seed one row of each kind, migrate, and assert the cards and that `waits` is gone.
- [ ] Delete the code, then fix the compile errors, then the tests. `rg -n 'subject.wait|waits::|FROM waits|WaitMoved'`
  must return only history renderers and migrations.
- [ ] `just openapi`, `just check`, `just test`, `just web-gate`. Commit and open the PR.

**Done when:** no `subject_wait` tool exists, `waits` is dropped, and all gates are green.

---

## Slice R2: teach the verbs and harden the prompts (wave 4)

**Files:**
- `crates/overlord/templates/worker.toml`, `documentalist.toml`, `orchestrator.toml`, `lead-system.toml`, `merge.toml`
- `cli/tree.rs` (the help texts of `subject depend` and `subject block` only)
- `extension/overlord-ask.ts` (the `ask` and `urgent` descriptions)
- `swarm/idle.rs` (`wake_body` text)
- `supervisor/push.rs` (remaining texts that mention `QUESTION:` to main)
- `docs/reports/declare-eval/fixtures.json` (`baseline`)
- `docs/FEATURES.md`, if it lists waits

**Rules to teach,** replacing the `ask`, `ticket` and `reply-lines` rules' wait parts:
- **When your turn ends, leave exactly one record:**
  - `ask` when only the user can act;
  - `subject_depend` when another ticket must finish;
  - `subject_block` for an outside event (a built-in case if one fits; a probe only when none does) or a hold;
  - `subject_close` when every PR merged and nothing remains.

  A stop with none of these is a broken-agent stop.
- **Probes are read-only and idempotent.**
- **The `QUESTION:`/`BLOCKED:`/`USER:` lines to main go.**

Steps:
- [ ] Rewrite the texts. Run `just declare-eval --model <the builder model>` on the full fixture set.
- [ ] Read the failing matrix cells, rewrite, and rerun, until every group is at 90 % or above, and every confused-pair
  twin is told apart in both directions.
- [ ] Record the answers as `baseline`, then check `just declare-eval --offline --max-drop 0` passes.
- [ ] `just check`, `just test`. Commit and open the PR, with the before and after matrices in the body.

**Done when:**
- the prompts teach only the new verbs;
- the live eval passes the bar above;
- the offline baseline is committed;
- the main session may release.
