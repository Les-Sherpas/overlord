# Notices over IRC Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** overlordd's notices reach a session as an omp IRC message from a peer titled `overlord` (an
`irc:incoming` custom message), never as a user prompt, and the web chat draws them as a message bubble
"From overlord", not as the user's words.

**Architecture:** overlordd joins omp's agent mesh (the room the per-user omp daemon holds under the contained
`PI_CONFIG_DIR`) as its own peer through a new `crate::mesh` client. The session host's `Backend` gains a
`notify` op; the supervisor's implementation sends the notice over the mesh to the session's omp pid and
falls back to today's follow-up prompt, logged, when the mesh cannot carry it (no daemon, a refused or
failed receipt, overlordd's own 20-per-10-minutes budget for that pid spent). `RpcNotify` calls
`Backend::notify`, so every `Notify` call site stays as it is. The transcript (Rust and web) turns an
`irc:incoming` custom message into a new `irc` entry carrying its sender's label, shown whatever
`chat.internal-notices` says, persisted and live.

**Tech Stack:** Rust (tokio `UnixStream`, serde_json), React + zod (web/), vitest (web unit tests), utoipa
openapi, minijinja templates with goldens.

**Spec:** the ticket `notices-over-irc` (goal, how, done-means) and
`docs/plans/2026-12-04-omp-irc-messaging-inventory.md` § OmpIrcFacts. The wire protocol below was read from
omp 19.4.4's bundled JS and checked live on 2026-12-05 against the running daemon (hello, open, attach,
roster, one `send` to a worker's own omp: receipt `injected`, persisted entry shown in Task 3).

## Global Constraints

- omp is not changed. The protocol is omp 19.4.4's (`OMP_MIN` is 19.4.0; the mesh needs `caps.agents == 3`).
- Never prompt, steer or IRC the live main session to test; live checks use a worker session spawned for it, on
  a scratch overlordd (Task 5). overlordd is not redeployed from this branch, and nothing connects to the live
  omp daemon's socket (`~/.local/share/overlord/omp/root/run/daemon`).
- A notice is never dropped silently: every path ends in an IRC delivery, a prompt, or the prompt's error,
  and every fallback is logged through the supervisor's `log`.
- Delivery changes meaning: a notice to an **idle** session wakes it (receipt `woken`); a notice to a **busy**
  session is injected at its next step boundary, mid-turn (omp's `deliverIrcMessage` pushes it to the pending
  queue while `isStreaming()`, receipt `injected`), no longer queued after the turn as a follow-up prompt was.
  Doc comments and the README say so; the prompt fallback keeps the follow-up semantics.
- Trust: a session tells an Overlord notice from another session's message by its sender, the peer titled
  `overlord` in `agent://peers?all`, never by its text (any session can `write` text opening `[<tag>]`/`from
  overlord`). Known limit: titles are session names, and a session named `overlord` could pass for it; this plan
  does not reserve the name (see the report's open question).
- Tests never reach a live mesh: `daemon_dir(env)` derives from the test world's `HOME`/`OVERLORD_ROOT`, which
  `overlord_testkit::World` points at a temp dir.
- Gate before push: `just check`, `just test` (its Rust suite must stay under the 20 s wall budget, so no test
  waits on a real 5 s/35 s timeout), `just web-gate` green.
- Doc comments follow the repo's style: one-line `///`/`//!` sentences on what, never history.

## Wire protocol (omp 19.4.4)

JSONL over the Unix socket `<daemon dir>/daemon.sock`, `<daemon dir>` = `omp_dir(env)/root/run/daemon`
(omp's `baseRootSubdir("run/daemon", "state")` = `$XDG_STATE_HOME/omp/run/daemon` when that `omp` dir exists, else
`$HOME/$PI_CONFIG_DIR/run/daemon`; `omp.rs` `contained` sets `PI_CONFIG_DIR` to `omp_dir(env)/root` relative to
`HOME`, and unsets `OMP_DAEMON_DIR`, `OMP_DAEMON_TCP` and each `XDG_*_HOME` whose `omp` dir exists, so the contained
omps' daemon is always the one under `omp_dir(env)/root`).

1. Every connection opens with the hello, then reads one welcome line:
   - out `{"v":1,"token":<trimmed <daemon dir>/token>,"client":{"pid":<std::process::id()>,"build":"overlord <version>","exe":[<current exe>]}}`
     (`exe` must be an array of strings: "Malformed daemon hello client" otherwise; the daemon reads it only to
     re-exec itself on an `upgrade` op, which overlordd never sends);
   - in `{"v":1,"daemon":{"pid":…,"build":…,"startedAt":…},"caps":{…,"agents":3,…}}` or `{"error":"…"}` (the
     daemon then closes). `caps.agents != 3` → the mesh is unavailable.
2. Control connection: `{"id":"o1","op":"open","kind":"agents","scope":{"kind":"global"},"key":"room","label":"agent mesh"}`
   → `{"id":"o1","ok":true,"result":{"unit":{"id":"<uuid>",…},"lease":"<lease>"}}` (or `"ok":false,"error"`).
   The connection stays open for the client's life: it holds the lease. Nothing is read on it after `open`.
3. Tunnel connection: hello again, then `{"id":"a1","op":"attach","unit":"<unit id>"}` → `{"id":"a1","ok":true,…}`.
   From then on the tunnel carries bare mesh frames. The daemon keys tunnels by the hello's `client.pid`: a second
   attach with the same pid closes the first.
4. Out on the tunnel, once: `{"t":"state","state":{"project":<state dir>,"sessionFile":null,"sessionId":"overlord","cwd":<state dir>,"status":"idle","agents":[],"title":"overlord"}}`
   — the title is what a receiver shows as `fromLabel` (the receiver reads it from its roster; the daemon broadcasts
   the `peer` before it forwards any later `send` of the same tunnel, so the first notice already carries it).
5. Send: `{"t":"send","id":"s<n>","toPid":<pid>,"to":"Main","from":"Main","body":<text>}`; answer
   `{"t":"receipt","id":"s<n>","receipt":{"to":"Main","outcome":"injected|woken|revived|failed","error"?:"…"}}`.
   The daemon answers `failed` itself: at once for a pid with no attached tunnel (`No live omp instance with pid
   N.`), at once when the target's tunnel closes mid-flight (`Instance N left.`), and after 30 s when the target
   never answers (`Delivery unconfirmed (timed out).`).
6. In on the tunnel: `roster`, `peer` (ignored), `deliver` `{"t":"deliver","id":"<uuid>","fromPid":…,"from":…,"to":…,"body":…}`
   — a session writing to overlord's pid; answer `{"t":"receipt","id":<that id>,"receipt":{"to":<to>,"outcome":"failed","error":"overlord takes no messages: its notices need no reply"}}`.
7. Rate limit, enforced by the receiver per sender pid: at most 20 non-progress messages per 10 minutes, refused
   with `Refused: instance <pid> accepts at most 20 messages per 10 minutes from one peer until its user types.`
   A user prompt forgives only peers the receiver itself wrote to in the last 10 minutes, so a fallback
   prompt does **not** reset overlordd's count: overlordd keeps its own sliding window per target pid and
   sends by prompt once it holds 20 deliveries in the last 600 s.

## File structure

- Create `crates/overlord/src/mesh.rs` — the mesh client (`Mesh`, `Timeouts`), its `Irc` seam, the per-pid budget.
- Modify `crates/overlord/src/lib.rs` — `pub mod mesh;`.
- Modify `crates/overlord/src/omp.rs` — `pub fn daemon_dir(env) -> PathBuf`.
- Modify `crates/overlord/src/rpc/backend.rs` — `Backend::notify` (default: follow-up prompt).
- Modify `crates/overlord/src/rpc/supervisor/mod.rs` — `SupervisorOptions::irc`, `Supervisor::notify`, the
  `Backend` impl forwards it.
- Modify `crates/overlord/src/rpc/on_runtime.rs` — forward `notify` (without it the default calls
  `OnRuntime::prompt` and IRC is never used in overlordd).
- Modify `crates/overlord/src/rpc/hosting.rs` — `Hosting::load` builds the `Mesh` for the supervisor.
- Modify `crates/overlord/src/notice.rs` — `RpcNotify::notify` calls `Backend::notify`; module doc.
- Modify `crates/overlord/tests/it/support/mod.rs` — `irc: None` in `supervisor()`.
- No change to the other `Backend` impls: `FakeHost` (`rpc/fake.rs`), `FakeBackend` (`tests/it/api_support`),
  `GoldenHost` (`tests/it/goldens/mod.rs`) and `Children` (`processes/host.rs`) wrap no backend, and `Hooked`
  (`tests/it/api_server.rs`) wraps a `FakeBackend` whose `notify` is the default: its own default calls
  `Hooked::prompt` → `inner.prompt`, the same call.
- Tests: unit tests in `mesh.rs` (fake daemon on a `UnixListener`); supervisor and `OnRuntime` tests in
  `crates/overlord/tests/it/rpc_supervisor.rs`.
- Modify `crates/overlord/src/api/transcript.rs` — `Role::Irc`, `TranscriptEntry::from`, `irc:incoming` → entry,
  `custom_shown`.
- Modify `crates/overlord/src/api/events.rs` — `Join::unshown` lets a live `irc:incoming` message through.
- Modify `crates/overlord/src/api/schema.rs` — `Role::Irc` and `from` on `TranscriptEntriesItem` and `Data` (the
  hand-written schema `openapi.json` is generated from).
- Modify `crates/overlord/src/watcher/run.rs` — `push_lines` matches `Role` exhaustively: `Role::Irc` takes
  `USER_MAX` (the watcher saw notices as `user` lines before).
- Tests: `crates/overlord/tests/it/api_events.rs` (where the transcript's tests live).
- Regenerate `openapi.json` (`just openapi`); `web/src/client` is generated and gitignored (`just web-gen`, or
  `bun run test`'s `pretest`).
- Modify `web/src/features/chat/fold.ts`, `Message.tsx`, `navigator/entries.ts`, `fold.test.ts`,
  `Message.stories.tsx`.
- Modify `crates/overlord/src/swarm/peers.rs` (rule `{{ PEERS_START }}` of every brief: it says how notices arrive)
  and its test constants, `crates/overlord/templates/soul.md` (rule `no-typing`), `README.md` (§ sessions and
  notices), `skills/workspace-create/SKILL.md` (§ Messages and notices); re-bless the brief goldens.

---

### Task 1: The mesh client

**Files:**
- Create: `crates/overlord/src/mesh.rs`
- Modify: `crates/overlord/src/lib.rs`, `crates/overlord/src/omp.rs`

**Interfaces:**
- Produces:
  - `pub fn crate::omp::daemon_dir(env: &Env) -> PathBuf` = `omp_dir(env).join("root/run/daemon")`.
  - `pub trait crate::mesh::Irc: Send + Sync + fmt::Debug { fn tell<'a>(&'a self, pid: u32, body: &'a str) -> BoxFuture<'a, ()>; }`
    `Ok(())` = delivered (`injected`, `woken`, `revived`); `Err(e)` = not delivered, `e.message()` says why
    (mesh unavailable, budget spent, the receipt's `error`, timeout, connection closed).
  - `pub struct Timeouts { pub handshake: Duration, pub receipt: Duration }`, `Default` = 5 s and 35 s.
  - `pub struct Mesh` with `pub fn new(dir: PathBuf, state_dir: &Path, clock: Arc<dyn Clock>) -> Mesh`,
    `pub fn with_timeouts(self, Timeouts) -> Mesh`, and `impl Irc for Mesh`.
  - `pub const TITLE: &str = "overlord";`, `pub const BUDGET: usize = 20;`, `pub const WINDOW: f64 = 600.0;`.

Design:
- `Mesh` holds `conn: tokio::sync::Mutex<Option<Arc<Conn>>>`, the per-pid deliveries
  `std::sync::Mutex<HashMap<u32, VecDeque<f64>>>`, `clock`, `dir`, the state dir as a string, `timeouts`,
  `seq: AtomicU64`. The budget reads `clock.now()`; the two timeouts are `tokio::time::timeout`s on the
  `timeouts` fields, so a test passes milliseconds.
- `Conn` holds the control connection (kept, never read after `open`: it holds the lease), the tunnel's write half
  behind a `tokio::sync::Mutex`, `pending: Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>`, and
  `closed: Arc<AtomicBool>`; a spawned reader task reads tunnel lines, routes `receipt` by id, answers
  `deliver` with the refusal of protocol step 6, ignores everything else, and on EOF or error sets `closed`
  and drops every pending sender. Dropping `Conn` aborts the reader.
- The reader task runs on the runtime of the `tell` that connected. overlordd's notices all reach the supervisor
  through `Hosting::rpc` (`OnRuntime`, overlordd's own runtime), so it outlives the verbs' runtimes; never hand the
  bare `Supervisor` to a verb.
- `tell(pid, body)`:
  1. Budget: drop entries older than `now - WINDOW`; `len >= BUDGET` → `Err(refused("overlord's IRC budget for pid {pid} is spent: {BUDGET} notices in 10 minutes"))`.
  2. Connection: reuse the live one (not `closed`), else connect (hello+open on control, hello+attach on tunnel,
     `state`), the whole join bounded by `timeouts.handshake`; any failure →
     `Err(Error::Unavailable("omp's agent mesh: {why}"))`.
  3. Register a oneshot under `s<n>`, then check `closed` again (the reader may have cleared `pending` between
     step 2 and the insert: such a sender would never resolve) → `Err("omp's agent mesh connection closed")`; write
     the `send` frame (a failed write sets `closed` and is that same error); await the receipt for at most
     `timeouts.receipt` (the daemon fails it at 30 s). Dropped sender → the same error; timeout → its own error.
     The entry is removed from `pending` on every exit.
  4. `outcome` in `injected|woken|revived` → push `now` into the pid's window, `Ok(())`; else
     `Err(refused(receipt.error or "receipt {outcome}"))`.

- [ ] **Step 1: Write the failing tests** (in `mesh.rs` `#[cfg(test)]`): a fake daemon — a `UnixListener` in a
  `tempfile::tempdir()` with a `token` file — that answers hello with `caps.agents = 3`, `open` with a unit
  and lease, `attach` with ok, records every tunnel frame, and answers each `send` with a scripted receipt.
  Every `Mesh` under test uses `with_timeouts` of at most 500 ms, so no case waits on 5 s or 35 s; the clock is a
  `FakeClock`. Cases:
  - `a_notice_goes_out_as_one_send_to_the_pid_s_main_agent`: `tell(4242, "hi")` → `Ok`; the fake saw the
    hello with this process's pid and an `exe` array, the `state` with title `overlord`, and one `send`
    `{toPid:4242,to:"Main",from:"Main",body:"hi"}`.
  - `an_idle_target_s_woken_receipt_is_a_delivery`: receipt `woken` → `Ok`.
  - `a_refused_receipt_is_the_error`: receipt `failed` with the rate-limit text → `Err` whose message is that text.
  - `the_budget_stops_at_twenty_per_pid_in_ten_minutes`: 20 `Ok` to pid 7, the 21st `Err` naming the budget
    without a 21st `send` reaching the fake; pid 8 still goes out; after the clock moves 601 s pid 7 goes out.
  - `no_daemon_is_unavailable`: no socket → `Err` with `Error::Unavailable`.
  - `a_wrong_cap_is_unavailable`: welcome `caps.agents = 2` → `Err`.
  - `a_message_to_overlord_is_refused`: the fake writes a `deliver` on the tunnel → it gets the step 6 receipt.
  - `a_dropped_tunnel_reconnects_on_the_next_notice`: the fake closes the tunnel after one send; the next
    `tell` connects again and goes out.
  - `an_unanswered_send_times_out`: the fake never answers; `Err` within the test's receipt timeout.
- [ ] **Step 2:** `cargo nextest run -p overlord --lib mesh::` → fails (no module).
- [ ] **Step 3:** implement `mesh.rs` as designed; `daemon_dir` in `omp.rs`.
- [ ] **Step 4:** the same command → passes.
- [ ] **Step 5:** commit `feat(mesh): overlordd's client of omp's agent mesh`.

### Task 2: `Backend::notify` over the mesh, prompt as fallback

**Files:**
- Modify: `crates/overlord/src/rpc/backend.rs`, `rpc/supervisor/mod.rs`, `rpc/on_runtime.rs`, `rpc/hosting.rs`,
  `crates/overlord/src/notice.rs`, `tests/it/support/mod.rs`
- Test: `crates/overlord/tests/it/rpc_supervisor.rs`, `crates/overlord/tests/it/notice.rs` (unchanged, keeps passing)

**Interfaces:**
- Consumes: `crate::mesh::{Irc, Mesh}`, `crate::omp::daemon_dir`.
- Produces:
  - `Backend::notify<'a>(&'a self, session: &'a str, text: &'a str) -> BoxFuture<'a, ()>`, default body
    `self.prompt(session, text, Some(StreamingBehavior::FollowUp), &[])`. Overridden only by `Supervisor` and
    `OnRuntime` (the latter forwards to `inner.notify` on its runtime, like `prompt`).
  - `SupervisorOptions::irc: Option<Arc<dyn Irc>>` (`None` in `support::supervisor()` and every test that does
    not set it: prompt only).
  - `Supervisor::notify(&self, session, text) -> Result<(), Error>`:
    `self.ready(session)?` (keeps "rpc X is not running"); with `irc` and the entry's running child's pid,
    `irc.tell(pid, text)`; `Ok` → done; `Err(e)` → `log("notice to {session} by prompt, not IRC: {e.message()}")`
    then `self.prompt(session, text, Some(StreamingBehavior::FollowUp), &[])`.
  - `Hosting::load` sets `irc: Some(Arc::new(Mesh::new(daemon_dir(&opts.env), <state dir>, Arc::clone(&opts.clock))))`,
    the state dir being `opts.store.parent()` (`HostingOptions::for_daemon` sets `store` to
    `StateDir::session_host_store()` = `<state dir>/session-host.json`). `HostingOptions` gains no field, so
    `tests/it/rpc_hosting.rs`'s literal options stay as they are; their `HOME` is a temp dir, so their mesh finds
    no daemon and every notice there falls back at once.
  - `RpcNotify::notify` → `self.rpc.notify(session, text)`.
- [ ] **Step 1: failing tests** in `rpc_supervisor.rs` with a `RecordingIrc` (records `(pid, body)`, answers
  scripted `Ok`/`Err`), set through `supervisor(&fake, &clock(), |o| o.irc = Some(irc.clone()))`; the child's
  pid is `sup.foreground(SESSION)`'s, and a prompt the fake received is in `prompts(&fake)` (`rpc_supervisor.rs`,
  the `recorded(fake)` lines of type `prompt`; `prompt` awaits the child's answer, so it is recorded once
  `notify` returns):
  - `a_notice_goes_over_irc_to_the_child_s_pid_and_not_as_a_prompt`: running fake child; `notify` → the irc
    saw `(child pid, text)`; `prompts(&fake)` is empty.
  - `a_notice_irc_refuses_comes_as_a_follow_up_prompt_and_is_logged`: irc `Err("Refused: …")` → `prompts(&fake)`
    holds `{"type":"prompt","message":text,"streamingBehavior":"followUp"}`; `logs.has("notice to ProbeAgent by prompt, not IRC: Refused: …")`.
  - `a_notice_to_a_stopped_session_is_refused_and_never_sent`: no child → `Err("rpc ProbeAgent is not running")`,
    irc saw nothing.
  - `a_notice_through_on_runtime_goes_over_irc`: the supervisor wrapped in `OnRuntime` (as the existing test at
    the `OnRuntime::new` call does) → `Backend::notify` on the wrapper reaches the irc, not a prompt.
  `notice.rs` keeps passing (FakeBackend's default `notify` is the prompt).
- [ ] **Step 2:** `cargo nextest run -p overlord --test it rpc_supervisor:: notice::` → fail.
  **Step 3:** implement. **Step 4:** the same command → pass, plus `cargo clippy -p overlord --all-targets -- -D warnings`.
- [ ] **Step 5:** commit `feat(notice): overlordd's notices go over omp's IRC, prompt as fallback`.

### Task 3: Transcript: an `irc` entry, drawn as a message bubble

The persisted shape (seen live):
`{"type":"custom_message","customType":"irc:incoming","display":true,"details":{"id":"…","from":"87701","fromLabel":"overlord","message":"[probe] …"},"content":"<irc>\nIncoming IRC message from agent `87701`: …","timestamp":"…"}`;
the live event carries the same as a `role: "custom"` message (`customType`, `display`, `details`, `timestamp` in
epoch ms). `details.from` is the sender's pid as a string; `fromLabel` is absent when the receiver had no title for it.

**Files:**
- Modify: `crates/overlord/src/api/transcript.rs`, `api/events.rs`, `api/schema.rs`, `watcher/run.rs`,
  `openapi.json` (generated), `web/src/features/chat/fold.ts`, `Message.tsx`, `navigator/entries.ts`,
  `fold.test.ts`, `Message.stories.tsx`
- Test: `crates/overlord/tests/it/api_events.rs`, `web/src/features/chat/fold.test.ts`

**Interfaces:**
- Produces:
  - `Role::Irc` (`"irc"`), in `transcript.rs` and in `schema.rs`'s `Role` (shared by `TranscriptEntriesItem` and
    the `entry` frame's `Data`).
  - `TranscriptEntry::from: Option<String>`: `details.fromLabel`, else `"agent " + details.from`. JSON key
    `from`, written only when `Some`, between `error` and `role` in `to_json`; schema `#[schema(nullable = false)]
    pub from: Option<String>` on both `TranscriptEntriesItem` and `Data`.
  - The entry: `text` = `details.message` trimmed; built like the notice entry of the same line (`id`, `ts`, `at`
    from the line's timestamp, `key` = `custom_key`, `injected: true`). `entries_of` checks `display` first (a
    hidden one stays hidden), then `irc:incoming` before the notice branch: shown whether or not harness notices
    show (`internal`), it was said to the session. Missing or empty `details.message` → today's notice handling.
  - `pub fn custom_shown(custom_type: Option<&Value>, internal: bool) -> bool` = `irc:incoming` or
    `notice_shown(..)`; `events.rs` `Join::unshown` uses it in place of `notice_shown`, so a live IRC message is
    an `agent` frame whatever `internal` says.
  - `watcher/run.rs` `push_lines`: `Role::User | Role::Assistant | Role::Irc => USER_MAX`.
  - Web `messageEntries` (`fold.ts`): in the `custom` branch, after the `display` check and before the notice
    fallback, `customType === "irc:incoming"` with a string `details.message` (parsed with a `z.looseObject` of
    optional `from`, `fromLabel`, `message` strings) → `[{ ...base, from, role: "irc", text: message.trim() }]`,
    `from` as in Rust.
- [ ] **Step 1: failing tests:** `api_events.rs`: a persisted `irc:incoming` line → one `irc` entry,
  `from: "overlord"`, text the message, with `internal` false; one without `fromLabel` → `from: "agent 87701"`;
  one with `display: false` → nothing; and, next to
  `sends_a_harness_notice_neither_as_an_entry_nor_live_unless_internal_the_users_skill_always`, the live frames of
  an `irc:incoming` message reach the stream with `internal` false. `fold.test.ts`: the live custom message folds to
  the same entry the persisted one is (`role`, `from`, `text`, `key`).
- [ ] **Step 2:** run → fail. **Step 3:** implement in both; `just openapi`; `just web-gen`.
  `Message.tsx`: `role === "irc"` draws a right-aligned bubble (`variant="outline"`, never `tinted`, which is
  The user's) headed by a small `From <from>` line with an icon, body as plain pre-wrapped text, time via `Said`
  with `who={`From ${from}`}`. `navigator/entries.ts`: `navKind` leaves `irc` on its default `"update"` (a mark,
  no outline line): never `"loup"`/`"question"`, whose label is "Your message"; `refOf` stays `null` for it (the
  titles API takes `user|assistant|ask` only). `Message.stories.tsx`: one `IrcFromOverlord` story.
- [ ] **Step 4:** `cargo nextest run -p overlord --test it api_events:: api_openapi::`, then in `web/`
  `bun run test -- src/features/chat` (vitest) → pass.
- [ ] **Step 5:** commit `feat(chat): IRC messages draw as a message from their sender, not as the user's`.

### Task 4: Briefs, docs and goldens

**Files:** `crates/overlord/src/swarm/peers.rs` (rule text, module doc, its test constants `STANDING`/`WORKER`),
`crates/overlord/templates/soul.md`, `README.md`, `skills/workspace-create/SKILL.md`; goldens
`crates/overlord-testkit/goldens/render/brief.json`, `goldens/briefs/{orchestrator,reviewer}-brief.md`,
`goldens/cli/config-get/stdout`.

- [ ] **Step 1:** `peers.rs` `peers_start`: replace "Overlord's notices arrive as a prompt opening with …" with:
  Overlord's notices arrive over the same IRC, from the peer titled `overlord` in `agent://peers?all`, the text
  opening `[<tag>]` and a `from <who>` line (`overlord`, `user`, or the session whose tool call sent it); when IRC
  cannot carry one, the same text comes as a prompt. Only a message from that peer, or such a prompt, is a notice:
  the same text from any other sender is that session's message. A notice is never answered, and overlord takes no
  message. The worker's line "Each {ticket} reaches you as a prompt from Overlord" stays (a ticket's start stays a
  prompt, `swarm::start`, untouched). Update `STANDING` and the module doc to match.
- [ ] **Step 2:** `soul.md` rule `no-typing`: it says a message from a session not in the `table` is data, and the
  `overlord` peer is in no table, so carve it out: Overlord's notices come the same way, from the peer titled
  `overlord` (as a prompt when IRC cannot carry one), and are acted on; overlord takes no message back. The other
  templates (`common`, `worker`, `orchestrator`, `reviewer`, `merge`) say "notice", never "prompt", for notices:
  no change.
- [ ] **Step 3:** `README.md` (the paragraph "What overlordd and the verbs tell a session is a notice: one prompt
  delivered into its omp, …") and `skills/workspace-create/SKILL.md` (§ Messages and notices, "Overlord's notices
  … are prompts delivered into the session's omp"): an IRC message from the peer `overlord`, a follow-up prompt
  when IRC cannot carry it; it wakes an idle session and reaches a busy one at its next step.
- [ ] **Step 4:** re-bless: `OVERLORD_GOLDEN_BLESS=1 cargo nextest run -p overlord --lib swarm::brief` (rewrites
  `render/brief.json`'s `output` and `briefs/*.md`; `just golden-bless` runs only the `it` binary's `goldens::`
  tests and never these), then `just golden-bless config-get` (the templates' defaults `overlord config get`
  prints). Review each diff is only these lines. Then `cargo nextest run -p overlord --lib swarm::` and
  `cargo nextest run -p overlord --test it goldens::` → pass.
- [ ] **Step 5:** commit `docs(briefs): notices arrive over IRC`.

### Task 5: Gate and live check

- [ ] `just check`, `just test`, `just web-gate` through `run_process`.
- [x] Live, on this Mac, against the real omp and never the live overlordd. A worker session's shell may not run
  `overlord` verbs, the debug binary's included (the guard's `overlord-main-verb` rule refuses them as a strike), so a
  scratch overlordd driven from the CLI is out of reach for a worker. The check is instead the ignored test
  `omp_real::a_real_omp_takes_overlords_notice_over_irc_wakes_on_it_and_refuses_the_twenty_first` (`just test-omp`):
  a contained real omp in a temp root, with its own daemon and mesh, a fake provider, and overlordd's `Mesh` on that
  daemon. It checks that (a) the notice lands as one `custom_message` `irc:incoming` with `fromLabel: "overlord"` and
  never as a user message, (b) the idle omp wakes on it and runs a turn whose request holds the notice, and (c) after
  20 deliveries the receiving omp refuses the 21st from the same pid with its own text, while overlordd's budget
  refuses it before sending. The temp daemon exits by itself once idle.
- [x] The bubble: the `Transcript` → `NoticeFromOverlord` story (the user's messages, then the notice) screenshotted in
  light and dark, into the PR.
