# overlordd hosts the omp children: implementation plan (stack PR 1, `feat/daemon-hosts-omp`)

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** overlordd's own `Supervisor` hosts every session's child and always persists it to `session-host.json`; the
`overlord session-host` process, its socket protocol, server and client go.

**Architecture:** `rpc/hosting.rs` becomes the only hosting path: `Hosting::load` takes a store lock, drops the previous
children's forms, reads the store and reaps orphans; `Hosting::resume` relaunches the stored sessions once the API
port is bound; `Hosting::close` stops every child at once, keeping them. Verbs, which run on runtimes of their own,
reach the supervisor in-process through an `OnRuntime` adapter handed down by the API (`Invocation.rpc` → `Ctx::rpc()`
→ `Swarm::of(…, rpc)`). An upgrade asks overlordd to stop its sessions at their quiet point (`POST /api/upgrade/quiesce`)
before the core job's restart; any other stop is SIGTERM at once.

**Tech Stack:** Rust 2024 workspace (tokio, axum + utoipa, nextest), bash 3.2 (`packaging/macos/supervise.sh`), Bun/TS
(`web/e2e/fake`, `web/src/features/setup`).

**Spec:** `docs/specs/2026-12-04-overlordd-architecture-design.md` — section 1, Delivery row 1, Testing item 1, Docs.
Base: `origin/refactor/remove-native-agent` at ee9cf13 (lands on `main` first; spec, Delivery). Every `file:line` below is
that branch's (`git show origin/refactor/remove-native-agent:<path>`), not `main`'s.

## Global Constraints

- Every pull request passes `just check`, `just test` (nextest, within `RS_TEST_BUDGET`), `just web-gate`,
  `just test-omp` (real omp) and `packaging/macos/supervise.test.sh` (spec, Testing).
- Store: path from `SESSION_HOST_STORE` (`session-host.json`), `StoredEntry` v2 format (`STORE_VERSION = 2`), written on
  every change it is written today (home, rename, start, stop, session-file change, set-model, move, handshake end,
  entry drop).
- Kept unchanged: the watch ring (`rpc/watch.rs`) and its cursor/hello/reset semantics, ask dialogs, restart backoff,
  the omp `rpc-ui` dialect, the allowlisted agent commands (`rpc/agent_commands.rs`), `foreground` (pid and argv).
- The `Backend` trait (`rpc/backend.rs`) stays; its implementations are the supervisor and in-memory test fakes.
- Upgrade restart: wait for every child's quiet point (`Supervisor::wait_quiet`, at most `QUIET_BOUND` = 15 min), keep
  the store, stop the children with SIGTERM. Any other stop: no wait.
- Boot: load the store, reap orphans (`orphan_alive`), `gone(None)`, relaunch each startable entry with `--resume`,
  continue an interrupted turn (`continue_cut_turn`, else `CUT_TURN_PROMPT`).
- The base has no native agent: omp is the only runtime (`SpawnSpec` has no `runtime`; protocol 6; the supervisor
  takes no agent command and runs `OVERLORD_OMP`). Test children are `fake-agent` as omp (`tests/it/support`
  `Fake::new` sets `OVERLORD_OMP` and `OVERLORD_EXE_BIN` to it); a fake child's argv is `omp --mode rpc-ui --no-ui …`,
  as the testkit's fake reports it today.
- Cross-PR (PR 2): the stored children are relaunched only after the API listener is bound (omp connects to
  `/api/mcp` once, at its start, with no reconnect).
- Commits are conventional (`feat(scope): …`, `refactor(scope): …`, `test(scope): …`, `docs: …`), each made with `git commit`.
- Single tests: `cargo nextest run -p overlord --test it -E 'test(<substring>)'` for `tests/it`, and
  `cargo nextest run -p overlord --lib <path::substring>` for the crate's unit tests.

## Deviations from the spec

1. **No path asks for a quiet-point restart today.** The spec says the upgrade restart is "the path that asks the
   session host for a `restart` today". Nothing sends that request in production: `Request::Restart` is only built by
   `Request::parse` (`rpc/protocol.rs:518`); `rpc/client.rs` has no `restart` op; the upgrade runs
   `launchctl kickstart -k …core` (`upgrade/run.rs:904`, `kickstart` at :622); launchd's SIGTERM reaches
   `supervise.sh`, whose `stop_all` SIGTERMs the session host (`HostExit::Stopped`, no wait). The only callers of
   `restart` are tests (`rpc_session_host.rs:762`, `:808`). **Resolution:** a new route `POST /api/upgrade/quiesce`
   (overlordd's bearer token only) runs `Backend::quiesce(QUIET_BOUND)`: wait for the quiet point, then stop every child
   keeping it in the store; no child starts after it. `overlord upgrade --apply` calls it before flipping `current`
   and kickstarting the core job (Task 5). overlordd then exits through the kickstart's SIGTERM, or by itself
   `QUIESCE_GRACE` (120 s) later when no SIGTERM came (Deviation 11); a failed call is logged and the upgrade proceeds
   (SIGTERM path; a cut turn continues at boot).
2. **Which verbs open the socket in the CLI process.** `cron run` (`cli/cron.rs:64`) and `supervisor tickets`
   (`cli/supervisor.rs:22`) are not local: they already run on overlordd through `POST /api/verb`
   (`cli/access.rs:173`, `:78`), and open the socket from inside overlordd, as every swarm verb does through
   `Swarm::of` (`swarm/mod.rs:88`). The verbs that open it in the CLI's own process are the `Access::Local` leaves
   `restore` and `sync` (`cli/access.rs` Local list; `cli/restore_sync.rs:14`). **Resolution:** every verb reaches
   overlordd's backend in-process: `Invocation.rpc` (set by `ChildVerbs`) → `Ctx::rpc()` → `Swarm::of(db, env, clock,
   rpc)`; `cron run` and `supervisor tickets` use `ctx.rpc()?`; `restore` becomes `Access::User` and `sync`
   `Access::Main`, so both run on overlordd like every other verb (Task 4a).
3. **Runtime affinity (addition).** Each async verb runs on a tokio runtime it builds and drops
   (`cli/mod.rs:636-643`). A `Supervisor::start` called from there would register the child's pipes on that runtime's
   driver and its reader tasks on its workers (`rpc/supervisor/child.rs`, `tokio::process`), all gone when the
   verb returns. **Resolution:** `rpc::on_runtime::OnRuntime`, a `Backend` that runs every op on overlordd's runtime
   (Task 3); `Hosting.rpc` is one.
4. **The in-memory fake cannot live in the testkit.** `overlord-testkit` never depends on `overlord`
   (`fake_session_host.rs:6-9`, its `Cargo.toml`), so it cannot implement `overlord::rpc::Backend`, and the crate's own
   unit tests (`session_host.rs:405-540`, `rpc/busy.rs:55-138`) need the fake too. **Resolution:** `FakeRpc` moves into
   `crates/overlord/src/rpc/fake.rs` as `FakeHost` (typed ops, same recorded calls and refusals, plus `FakeHost::down()`
   for "no host answers"); `overlord_testkit::fake_session_host` and `overlord_testkit::golden::fake_host` are deleted
   (Tasks 1, 4b). The plans above this one use `overlord::rpc::fake::{FakeHost, FakeRpc}`.
5. **One overlordd per state dir (addition).** The socket's lock (`server::claim_socket`) was what kept two hosts off
   the same children; without it a second `overlord daemon` on the same state dir would reap the first one's live
   children at its boot (`load_stored` → `orphan_alive` → `reap`). **Resolution:** `Hosting::load` takes
   `<store>.lock` (`session-host.json.lock`) and refuses while another holds it (Task 7).
6. **Boot order (addition, from PR 2).** Relaunch after `daemon::listen` binds: `Hosting::load` relaunches nothing;
   `Hosting::resume` runs after the bind (Task 7).
7. **`reap_last_job` keeps one session-host line.** The spec removes "the session-host lines of `reap_last_job`". The
   first job of this release can start while the previous release's session host is still stopping (`stop_all` does
   not wait). As `reap_last_job` already does for `agent-host.pid` (the release before), it keeps
   `stop_stale "$log/session-host.pid" session-host` for the release before this one (Task 9).
8. **Kept on purpose.** `SESSION_HOST_SOCKET` stays in `SECRET_FILES` (`overlord-core/src/state.rs:90`): the guard's
   `session-host-reach` rule and its tests use it, and PR 4's plan builds on that array; only
   `StateDir::session_host_socket()` goes. `rpc/protocol.rs` keeps its name and holds the `Backend`/store types
   (`SpawnSpec`, `SessionStatus`, `ContextUsage`, `StatusReply`, `Foreground`, `StreamingBehavior`,
   `IMAGE_MIME_TYPES`, `ImageContent`, `AskReply`): they are the agent's rpc-ui types. The preflight's `session-host`
   check stays (PR 4 relies on it); the web setup's "run `session-host --ping`" advice goes.
9. **Removed with the legacy conversion.** `daemon::rewrite_session_prompts` (`daemon/mod.rs:553-565`, called at :336)
   exists only to refill words the conversion wrote without a db; it goes with `convert_old_store`.
10. **Web e2e kit (addition).** `web/e2e/fake/kit.ts` starts fake-agent sessions with arbitrary `FAKE_AGENT_*` env
    through the socket (`host.ts`). Without it the kit needs a start that only tests use. **Resolution:**
    `POST /api/test/start`, compiled only into a build with debug assertions (`#[cfg(debug_assertions)]`: the debug
    `target/debug/overlord` the kit builds and runs, `web/e2e/fake/stack.ts` `binaries()`; never a release build,
    `packaging/release/build.sh` builds `--release`), routed only when `OVERLORD_UNDER_TEST=1`, bearer only, outside the
    OpenAPI document (Task 6).
11. **An upgrade's stop that no restart follows (addition).** The spec has overlordd exit after its upgrade stop. With
    the stop asked over HTTP and the restart done by `launchctl kickstart -k` afterwards, a kickstart that fails (and
    whose `roll_back` kickstart fails too), or an `--apply` that dies between the two, would leave overlordd up with
    every session stopped and every start refused (`closing`) until something restarts it. **Resolution:** once a
    `quiesce` completes, overlordd exits by itself `QUIESCE_GRACE` = 120 s later when no SIGTERM came first
    (`Hosting::quiesce_lapsed`, `serve`'s stop; Tasks 2, 7); `supervise.sh` starts it again and the boot resumes the
    sessions on whatever tree `current` names then.
12. **The first upgrade into this release is not quiesced.** `upgrade-job.sh` runs `$root/current/bin/overlord upgrade
    --apply`, the binary of the release being replaced, which has no `quiesce` call: the upgrade from the previous
    release restarts the old session host with SIGTERM (its children stop at once, kept in its store, a cut turn
    continues at the new daemon's boot). The kickstart's order then: launchd SIGTERMs the old `supervise.sh` (the old
    tree's script), whose trap SIGTERMs the old session host and daemon by their pid files and exits without waiting;
    launchd starts the new tree's `supervise.sh` (the plist runs `@ROOT@/current/packaging/macos/supervise.sh`, now the
    new tree), whose `reap_last_job` stops a session host still stopping (`session-host.pid`, up to 10 s, then SIGKILL)
    before the new daemon starts; the daemon's `Hosting::load` reaps by pid the children the old host left in its store
    (`orphan_alive`) and resumes them after the bind. Upgrades from this release on are quiesced. A rollback from this
    release runs `previous/bin/overlord` (the old release): its session host adopts `session-host.json` unchanged (same
    v2 format); the `session-host.json.lock` file this release leaves is inert there.

## What this PR leaves (for PRs 2–5)

- `rpc/hosting.rs`: `Hosting { pub rpc }` with `Hosting::load(HostingOptions) -> Result<Hosting, Error>`,
  `resume(&self)`, `close(&self)`, `quiesce_lapsed(&self)`, `QUIESCE_GRACE`; `HostingOptions { store, env, clock, asks,
  log }` and `HostingOptions::for_daemon(env, db)`.
- `rpc::fake::{FakeHost, FakeRpc, FakeChild}`; `rpc::on_runtime::OnRuntime`; `Backend::quiesce`;
  `Supervisor::{quiesce, quiesced, shutdown}` (`shutdown` takes no argument).
- `Swarm::of(db, env, clock, rpc: Arc<dyn Backend>)`, `JobDeps.rpc`, `AdviseDeps::of(…, rpc)`,
  `ChildVerbs::of(env, rpc)`, `Invocation.rpc`, `Ctx::rpc()`.
- Test kit in `tests/it`: `verb_support::host(state_dir, Arc<dyn Backend>) -> Hosted`; `rpc_hosting.rs`.

## File structure

| File | Responsibility | Task |
|---|---|---|
| `crates/overlord/src/rpc/fake.rs` (new) | In-memory `Backend`: `FakeRpc` state, `FakeHost` (`of`, `new`, `down`) | 1, 2 |
| `crates/overlord/src/rpc/backend.rs` | `Backend::quiesce` (default refuses) | 2 |
| `crates/overlord/src/rpc/supervisor/mod.rs` | `quiesce`, concurrent `shutdown()`, starts refused while closing | 2, 7, 8 |
| `crates/overlord/src/rpc/supervisor/child.rs` | `launch` refuses/skips while closing | 2 |
| `crates/overlord/src/rpc/on_runtime.rs` (new) | `OnRuntime`: every op on one runtime | 3 |
| `crates/overlord/src/cli/mod.rs`, `api/verbs.rs`, `api/routes/{verb,mcp}.rs` | `Invocation.rpc`, `Ctx::rpc()`, `ChildVerbs` carries the backend | 4a |
| `crates/overlord/src/swarm/mod.rs`, `cli/*.rs`, `jobs/mod.rs`, `upgrade/{advise,handlers}.rs`, `daemon/mod.rs` | `Swarm::of(…, rpc)`, `JobDeps.rpc` | 4a |
| `crates/overlord/src/cli/access.rs` | `restore` the user, `sync` Main | 4a |
| `crates/overlord/tests/it/verb_support/mod.rs` | Per-state-dir test host registry | 4a, 4b |
| `crates/overlord/tests/it/*.rs` (CLI suites), `goldens/mod.rs` | Fake host in memory | 4b |
| `crates/overlord/src/api/routes/upgrade.rs`, `api/schema.rs`, `openapi.json` | `POST /api/upgrade/quiesce` | 5 |
| `crates/overlord/src/upgrade/run.rs` | `--apply` quiesces before the flip | 5 |
| `crates/overlord/src/api/test_start.rs` (new, `#[cfg(debug_assertions)]`), `api/mod.rs` | `POST /api/test/start` under test | 6 |
| `web/e2e/fake/{kit.ts,stack.ts}`, `web/e2e/fake/host.ts` (deleted) | e2e kit over HTTP | 6 |
| `crates/overlord/src/rpc/hosting.rs`, `daemon/mod.rs`, `daemon/compose.rs` | Always-own hosting, store lock, boot order, quiesce lapse | 7 |
| `crates/overlord/tests/it/daemon.rs` | Boot order through the real binary | 7 |
| `crates/overlord/tests/it/rpc_hosting.rs` (new; replaces `rpc_session_host.rs`) | Hosting acceptance tests | 7 |
| `rpc/{host_main,server,client}.rs`, `rpc/protocol.rs`, `rpc/frames.rs`, `rpc/supervisor/store.rs`, `cli/{mod,tree,access}.rs`, `overlord-core/src/state.rs`, `upgrade/run.rs`, goldens, bench, web setup | Session host process, socket and legacy conversion removed | 8 |
| `packaging/macos/supervise.sh`, `supervise.test.sh`, `launchagents/io.spare-cycles.overlord.core.plist.in` | Daemon-only supervisor | 9 |
| `README.md`, `skills/workspace-{create,restart,stop}/SKILL.md` | Behaviour docs | 10 |

---

### Task 1: An in-memory `Backend` in the crate (`rpc::fake`)

**Files:**
- Create: `crates/overlord/src/rpc/fake.rs`
- Modify: `crates/overlord/src/rpc/mod.rs` (module list)
- Test: unit tests inside `crates/overlord/src/rpc/fake.rs`

**Interfaces:**
- Consumes: `rpc::backend::{Backend, BoxFuture, WatchStream}`, `rpc::protocol::*` types, `AgentCommand::to_json`.
- Produces: `pub struct FakeChild { pub running: bool, pub pid: u32, pub argv: Vec<String>, pub session: Option<String>,
  pub settled: Option<bool>, pub asking: bool, pub model: Option<String>, pub label: String, pub cwd: Option<String> }`;
  `pub struct FakeRpc { pub sessions, pub calls: Vec<String>, pub specs: Vec<Value>, pub session_of: fn(&str) -> String,
  pub refuse_move: bool, pub lose_move: bool, .. }` with `FakeRpc::new()`, `child(&mut self, &str) -> &mut FakeChild`,
  `kill(&mut self, u32) -> Result<(), String>`; `#[derive(Clone, Default)] pub struct FakeHost` with
  `FakeHost::new()`, `FakeHost::of(Arc<Mutex<FakeRpc>>)`, `FakeHost::down()`, `rpc(&self) -> MutexGuard<'_, FakeRpc>`,
  and `impl Backend for FakeHost`. `FakeHost::down()` answers every op `Error::Unavailable("no session host is running: <op>")`.

- [ ] **Step 1: Write the module with its failing tests first** — create `crates/overlord/src/rpc/fake.rs` with only the
  tests module below and `pub mod fake;` added to `rpc/mod.rs` (alphabetical, after `pub mod busy;`).

```rust
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn it_starts_reports_and_stops_a_child_as_the_supervisor_does() {
        let host = FakeHost::new();
        host.home("A", "/w", "a").await.unwrap();
        let mut start = SpawnSpec::blank("A");
        start.model = Some("m".to_owned());
        host.start(&start).await.unwrap();
        let again = host.start(&SpawnSpec::blank("A")).await.unwrap_err();
        assert_eq!(again.message(), "rpc A is still running (pid 501)");
        let reply = host.status("A").await.unwrap();
        assert!(reply.known);
        let status = reply.status.unwrap();
        assert_eq!(status.session.as_deref(), Some("/s/A.jsonl"));
        assert_eq!(status.cwd.as_deref(), Some("/w"));
        assert_eq!(
            status.argv,
            ["omp", "--mode", "rpc-ui", "--no-ui", "--model", "m"]
        );
        assert_eq!(host.rpc().specs[0]["model"], "m");
        assert_eq!(host.fresh_session("A").await.unwrap(), "/s/A.jsonl.fresh");
        assert_eq!(host.stop("A").await.unwrap(), None);
        assert_eq!(
            host.status("A").await.unwrap(),
            StatusReply {
                known: false,
                status: None
            }
        );
        assert_eq!(
            host.watch("A", None).await.unwrap_err().message(),
            "the fake session host does not answer watch"
        );
        assert_eq!(
            host.rpc().calls,
            ["home A", "start A", "start A", "freshSession A", "stop A"]
        );
    }

    #[tokio::test]
    async fn a_killed_child_is_dropped_and_an_unsettled_one_keeps_its_session() {
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        rpc.lock().unwrap().child("A").settled = Some(false);
        let pid = rpc.lock().unwrap().sessions["A"].pid;
        let host = FakeHost::of(Arc::clone(&rpc));
        assert_eq!(
            host.fresh_session("A").await.unwrap_err().message(),
            "rpc A: mid-turn"
        );
        rpc.lock().unwrap().kill(pid).unwrap();
        assert!(rpc.lock().unwrap().sessions.is_empty());
        assert_eq!(rpc.lock().unwrap().calls, ["kill A"]);
        assert!(rpc.lock().unwrap().kill(pid).is_err());
    }

    #[tokio::test]
    async fn a_host_that_is_down_answers_every_op_unavailable() {
        let e = FakeHost::down().homes().await.unwrap_err();
        assert!(matches!(e, Error::Unavailable(_)), "{e:?}");
        assert_eq!(e.message(), "no session host is running: homes");
    }
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo nextest run -p overlord --lib rpc::fake`
Expected: FAIL to compile: `cannot find type FakeHost` / `FakeRpc`.

- [ ] **Step 3: Write the implementation above the tests**

```rust
//! An in-memory [`Backend`]: homes and children in a map, every call recorded, no process. It starts, switches, stops
//! and kills children the way overlordd's [`Supervisor`](super::Supervisor) does; [`FakeHost::down`] answers every op
//! `Unavailable`, as a session host that does not answer. For tests (this crate's and `tests/it`) and any harness that
//! runs no child: `overlord-testkit` cannot hold it, since it never depends on this crate.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use serde_json::Value;

use super::agent_commands::AgentCommand;
use super::backend::{Backend, BoxFuture, WatchStream};
use super::protocol::{
    AskReply, Foreground, ImageContent, SessionStatus, SpawnSpec, StatusReply, StreamingBehavior,
};
use super::watch::WatchCursor;

/// The argv every fake child runs before its flags: omp in `rpc-ui` mode, as `overlord-testkit`'s fake reported it (the
/// CLI suites' `foreground` assertions read it).
const AGENT_ARGV: [&str; 4] = ["omp", "--mode", "rpc-ui", "--no-ui"];

/// One session's child as the fake knows it; `running` false is a home with no process (between starts).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FakeChild {
    pub running: bool,
    pub pid: u32,
    pub argv: Vec<String>,
    pub session: Option<String>,
    pub settled: Option<bool>,
    pub asking: bool,
    pub model: Option<String>,
    pub label: String,
    pub cwd: Option<String>,
}

/// The default session of a started child whose spec restores none: `/s/<session>.jsonl`.
fn default_session(session: &str) -> String {
    format!("/s/{session}.jsonl")
}

fn agent_argv() -> Vec<String> {
    AGENT_ARGV.map(str::to_owned).to_vec()
}

fn not_running(session: &str) -> Error {
    Error::refused(format!("rpc {session} is not running"))
}

/// What the fake holds.
#[derive(Debug)]
pub struct FakeRpc {
    pub sessions: BTreeMap<String, FakeChild>,
    /// Every call, in order: `home A`, `start A`, `stop A`, `prompt A <text>`, `setModel A <model> <thinking|null>`,
    /// `freshSession A`, `move A <dir>`, `command A <kind>`, `kill A`, `quiesce`.
    pub calls: Vec<String>,
    /// Every `start`'s spec, as the store keeps it (`serde_json::to_value`).
    pub specs: Vec<Value>,
    /// The session a started child reports when its spec restores none.
    pub session_of: fn(&str) -> String,
    /// Every `move_session` is refused, as a `/move` that did not take.
    pub refuse_move: bool,
    /// The next `move_session` takes, then errs as a lost answer would (a timeout).
    pub lose_move: bool,
    pids: u32,
}

impl Default for FakeRpc {
    fn default() -> FakeRpc {
        FakeRpc::new()
    }
}

impl FakeRpc {
    /// No session; pids from 501.
    pub fn new() -> FakeRpc {
        FakeRpc {
            sessions: BTreeMap::new(),
            calls: Vec::new(),
            specs: Vec::new(),
            session_of: default_session,
            refuse_move: false,
            lose_move: false,
            pids: 500,
        }
    }

    fn next_pid(&mut self) -> u32 {
        self.pids += 1;
        self.pids
    }

    /// A running child for `session` (`omp --mode rpc-ui --no-ui`, settled, on its default session), which
    /// the test then shapes through the returned reference.
    pub fn child(&mut self, session: &str) -> &mut FakeChild {
        let pid = self.next_pid();
        let file = (self.session_of)(session);
        self.sessions.insert(
            session.to_owned(),
            FakeChild {
                running: true,
                pid,
                argv: agent_argv(),
                session: Some(file),
                settled: Some(true),
                ..FakeChild::default()
            },
        );
        self.sessions.entry(session.to_owned()).or_default()
    }

    /// `kill -TERM` from another process: the supervisor drops an entry its SIGTERM ended and never restarts it.
    pub fn kill(&mut self, pid: u32) -> Result<(), String> {
        let session = self
            .sessions
            .iter()
            .find(|(_, c)| c.running && c.pid == pid)
            .map(|(session, _)| session.clone())
            .ok_or_else(|| format!("no child with pid {pid}"))?;
        self.calls.push(format!("kill {session}"));
        self.sessions.remove(&session);
        Ok(())
    }

    fn running(&mut self, session: &str) -> Result<&mut FakeChild, Error> {
        self.sessions
            .get_mut(session)
            .filter(|c| c.running)
            .ok_or_else(|| not_running(session))
    }

    fn home(&mut self, session: &str, cwd: &str, label: &str) {
        self.calls.push(format!("home {session}"));
        let child = self.sessions.entry(session.to_owned()).or_default();
        child.cwd = Some(cwd.to_owned());
        label.clone_into(&mut child.label);
    }

    fn rename(&mut self, session: &str, label: &str) -> Result<(), Error> {
        let child = self
            .sessions
            .get_mut(session)
            .ok_or_else(|| Error::refused(format!("rpc {session}: no such home")))?;
        label.clone_into(&mut child.label);
        Ok(())
    }

    /// A child on the spec's restore, else its default session; refused while one runs.
    fn start(&mut self, spec: &SpawnSpec) -> Result<(), Error> {
        let session = spec.session.clone();
        self.calls.push(format!("start {session}"));
        self.specs
            .push(serde_json::to_value(spec).map_err(Error::internal)?);
        let known = self.sessions.get(&session).cloned().unwrap_or_default();
        if known.running {
            return Err(Error::refused(format!(
                "rpc {session} is still running (pid {})",
                known.pid
            )));
        }
        let pid = self.next_pid();
        let mut argv = agent_argv();
        if let Some(model) = &spec.model {
            argv.extend(["--model".to_owned(), model.clone()]);
        }
        for file in &spec.append_system_prompt {
            argv.extend(["--append-system-prompt".to_owned(), file.clone()]);
        }
        if let Some(restore) = &spec.restore {
            argv.extend(["--resume".to_owned(), restore.clone()]);
        }
        let file = spec
            .restore
            .clone()
            .unwrap_or_else(|| (self.session_of)(&session));
        let child = FakeChild {
            running: true,
            pid,
            argv,
            session: Some(file),
            settled: Some(true),
            asking: false,
            model: spec.model.clone(),
            label: spec.label.clone().unwrap_or(known.label),
            cwd: spec.cwd.clone().or(known.cwd),
        };
        self.sessions.insert(session, child);
        Ok(())
    }

    /// `{known, status}` as the supervisor answers it.
    fn status(&self, session: &str) -> StatusReply {
        let Some(c) = self.sessions.get(session) else {
            return StatusReply {
                known: false,
                status: None,
            };
        };
        StatusReply {
            known: true,
            status: Some(SessionStatus {
                running: c.running,
                ready: c.running,
                session: c.session.clone(),
                settled: if c.running { c.settled } else { None },
                pid: c.running.then_some(c.pid),
                argv: if c.running { c.argv.clone() } else { Vec::new() },
                asking: c.running && c.asking,
                cwd: c.cwd.clone(),
                context: None,
                compacting: false,
            }),
        }
    }

    fn set_model(&mut self, session: &str, model: &str, thinking: Option<&str>) -> Result<(), Error> {
        let child = self.running(session)?;
        child.model = Some(match thinking {
            Some(level) => format!("{model}:{level}"),
            None => model.to_owned(),
        });
        self.calls.push(format!(
            "setModel {session} {model} {}",
            thinking.unwrap_or("null")
        ));
        Ok(())
    }

    fn fresh_session(&mut self, session: &str) -> Result<String, Error> {
        let child = self.running(session)?;
        if child.asking || child.settled != Some(true) {
            return Err(Error::refused(format!("rpc {session}: mid-turn")));
        }
        let base = child
            .session
            .clone()
            .unwrap_or_else(|| format!("/s/{session}"));
        let fresh = format!("{base}.fresh");
        child.session = Some(fresh.clone());
        self.calls.push(format!("freshSession {session}"));
        Ok(fresh)
    }

    fn move_session(&mut self, session: &str, dir: &str) -> Result<String, Error> {
        let refused = self.refuse_move;
        let child = self.running(session)?;
        if child.asking || child.settled != Some(true) {
            return Err(Error::refused(format!("rpc {session}: mid-turn")));
        }
        // The agent's `/move` refuses a directory that does not exist, which the cwd read back then shows.
        if refused || !Path::new(dir).is_dir() {
            return Err(Error::refused(format!(
                "rpc {session}: /move {dir} did not take: its cwd is {}",
                child.cwd.as_deref().unwrap_or("unknown")
            )));
        }
        child.cwd = Some(dir.to_owned());
        self.calls.push(format!("move {session} {dir}"));
        if std::mem::take(&mut self.lose_move) {
            return Err(Error::refused(format!(
                "rpc {session}: no answer within 60s"
            )));
        }
        Ok(dir.to_owned())
    }

    fn command(&mut self, session: &str, command: &AgentCommand) -> Result<Value, Error> {
        self.running(session)?;
        let wire = command.to_json();
        let kind = wire["type"].as_str().unwrap_or("?");
        self.calls.push(format!("command {session} {kind}"));
        Ok(Value::Null)
    }
}

/// [`FakeRpc`] as a [`Backend`]: clones share it.
#[derive(Debug, Clone, Default)]
pub struct FakeHost {
    rpc: Arc<Mutex<FakeRpc>>,
    down: bool,
}

/// A refusal for the ops the fake does not play.
fn unanswered(op: &str) -> Error {
    Error::refused(format!("the fake session host does not answer {op}"))
}

impl FakeHost {
    /// No session yet.
    pub fn new() -> FakeHost {
        FakeHost::default()
    }

    /// Over `rpc`, which the test keeps to shape and read.
    pub fn of(rpc: Arc<Mutex<FakeRpc>>) -> FakeHost {
        FakeHost { rpc, down: false }
    }

    /// A session host that does not answer: every op is `Unavailable`.
    pub fn down() -> FakeHost {
        FakeHost {
            rpc: Arc::default(),
            down: true,
        }
    }

    /// The state, locked.
    pub fn rpc(&self) -> MutexGuard<'_, FakeRpc> {
        self.rpc.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `op`'s answer from `f` on the state, at once; `Unavailable` when down.
    fn reply<'a, T: Send + 'a>(
        &self,
        op: &str,
        f: impl FnOnce(&mut FakeRpc) -> Result<T, Error>,
    ) -> BoxFuture<'a, T> {
        let answer = if self.down {
            Err(Error::Unavailable(format!("no session host is running: {op}")))
        } else {
            f(&mut self.rpc())
        };
        Box::pin(async move { answer })
    }
}

impl Backend for FakeHost {
    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        self.reply("home", |r| {
            r.home(session, cwd, label);
            Ok(())
        })
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        self.reply("homes", |r| {
            Ok(r.sessions
                .iter()
                .map(|(session, c)| (session.clone(), c.label.clone()))
                .collect())
        })
    }
    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        self.reply("rename", |r| r.rename(session, label))
    }
    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        self.reply("start", |r| r.start(spec))
    }
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        self.reply("stop", |r| {
            r.calls.push(format!("stop {session}"));
            r.sessions.remove(session);
            Ok(None)
        })
    }
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        self.reply("status", |r| Ok(r.status(session)))
    }
    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        _behavior: Option<StreamingBehavior>,
        _images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        self.reply("prompt", |r| {
            r.calls.push(format!("prompt {session} {text}"));
            Ok(())
        })
    }
    fn recent<'a>(&'a self, _session: &'a str, _lines: i64) -> BoxFuture<'a, String> {
        self.reply("recent", |_| Ok(String::new()))
    }
    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        self.reply("foreground", |r| {
            Ok(r.sessions
                .get(session)
                .filter(|c| c.running)
                .map(|c| Foreground {
                    pid: c.pid,
                    argv: c.argv.clone(),
                }))
        })
    }
    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
    ) -> BoxFuture<'a, ()> {
        self.reply("set_model", |r| r.set_model(session, model, thinking))
    }
    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        self.reply("fresh_session", |r| r.fresh_session(session))
    }
    fn move_session<'a>(&'a self, session: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        self.reply("move_session", |r| r.move_session(session, dir))
    }
    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        self.reply("command", |r| r.command(session, command))
    }
    fn steer<'a>(
        &'a self,
        _session: &'a str,
        _text: &'a str,
        _images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        self.reply("steer", |_| Err(unanswered("steer")))
    }
    fn abort<'a>(&'a self, _session: &'a str) -> BoxFuture<'a, ()> {
        self.reply("abort", |_| Err(unanswered("abort")))
    }
    fn answer<'a>(
        &'a self,
        _session: &'a str,
        _pid: u32,
        _request: &'a str,
        _reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        self.reply("answer", |_| Err(unanswered("answer")))
    }
    fn watch<'a>(
        &'a self,
        _session: &'a str,
        _after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        self.reply("watch", |_| Err(unanswered("watch")))
    }
}
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo nextest run -p overlord --lib rpc::fake`
Expected: PASS, 3 tests.

- [ ] **Step 5: Commit**

```bash
git add crates/overlord/src/rpc/fake.rs crates/overlord/src/rpc/mod.rs
git commit -m "test(rpc): an in-memory Backend in the crate, FakeHost"
```

### Task 2: The supervisor's upgrade stop (`quiesce`) and a concurrent, keeping `shutdown`

**Files:**
- Modify: `crates/overlord/src/rpc/backend.rs` (trait `Backend`: new default method)
- Modify: `crates/overlord/src/rpc/supervisor/mod.rs:124-129` (`State.closing` doc), the shared state's fields beside
  `changes` (`:114`: `quiesced`), `:1218-1233` (`shutdown`), new `quiesce` and `quiesced` after `wait_quiet`
  (`:1248-1271`), `impl Backend for Supervisor` (`:1402-`)
- Modify: `crates/overlord/src/rpc/supervisor/child.rs:176-205` (`launch`: closing check)
- Modify: `crates/overlord/src/rpc/fake.rs` (`quiesce` for `FakeHost`)
- Modify: `crates/overlord/src/rpc/hosting.rs:96`, `crates/overlord/src/rpc/host_main.rs:182` (`shutdown()` call sites)
- Test: `crates/overlord/tests/it/rpc_supervisor.rs` (section "the quiet point")

**Interfaces:**
- Consumes: `Supervisor::wait_quiet(&self, Duration) -> Quiet`, `Quiet { waited: Duration, cut: Vec<(String, String)> }`.
- Produces: `Backend::quiesce(&self, bound: Duration) -> BoxFuture<'_, Quiet>` (default: refused
  `"this session host cannot stop its sessions for a restart"`); `Supervisor::quiesce(&self, bound: Duration) -> Quiet`;
  `Supervisor::shutdown(&self)` (no argument: stops every child at once and keeps the store); a `start` after either
  is refused `rpc <session>: overlordd is stopping its sessions to restart`; `Supervisor::quiesced(&self)` (async:
  resolves once a `quiesce` has completed, at once after one; never for a `shutdown` alone). Log lines:
  `overlordd: an upgrade's restart: waiting for a quiet point (at most <n> s)`,
  `overlordd: quiet after <s.s> s: stopping the sessions`,
  `overlordd: no quiet point after <s.s> s: stopping the sessions anyway, cutting <n> call(s): <session> <id>, …`.

- [ ] **Step 1: Write the failing test** — append to `rpc_supervisor.rs`, after
  `quiet_gives_up_at_the_bound_naming_the_cut_calls`; add `use overlord::rpc::supervisor::store::read_store;` to its
  imports.

```rust
#[tokio::test]
async fn quiesce_waits_for_the_running_call_then_stops_the_child_keeping_it_and_refuses_a_start() {
    let mut fake = Fake::new();
    let release = fake.release("release");
    fake.script(&held(&release));
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let (sup, logs, _) = supervisor(&fake, &clock, |o| o.store = Some(store.clone()));
    let (_stream, _call) = mid_call(&fake, &sup).await;
    let before = clock.sleepers();
    let quiescing = tokio::spawn({
        let sup = sup.clone();
        async move { sup.quiesce(QUIET_BOUND).await }
    });
    sleepers_above(&clock, before).await;
    assert!(!quiescing.is_finished());
    assert!(logs.has(
        "overlordd: an upgrade's restart: waiting for a quiet point (at most 900 s)"
    ));
    std::fs::write(&release, "").unwrap();
    let quiet = quiescing.await.unwrap();
    assert_eq!(quiet.cut, []);
    assert!(
        logs.lines()
            .iter()
            .any(|l| l.starts_with("overlordd: quiet after ") && l.ends_with(" s: stopping the sessions")),
        "{:?}",
        logs.lines()
    );
    assert!(
        !sup.status(SESSION)
            .await
            .unwrap()
            .status
            .is_some_and(|s| s.running)
    );
    let kept = read_store(&store, &logs.log_fn());
    assert_eq!(
        kept[SESSION].session.as_deref(),
        Some(fake.session_text().as_str())
    );
    let refused = sup.start(&spec(&fake)).await.unwrap_err();
    assert_eq!(
        refused.message(),
        format!("rpc {SESSION}: overlordd is stopping its sessions to restart")
    );
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo nextest run -p overlord --test it -E 'test(quiesce_waits_for_the_running_call)'`
Expected: FAIL to compile: `no method named quiesce found for struct Supervisor`.

- [ ] **Step 3: Implement**

In `rpc/supervisor/mod.rs`, replace the `closing` field doc in `struct State` with:

```rust
    /// Set by [`Supervisor::shutdown`]: no child starts any more, and the store keeps what it held for the next start.
    closing: bool,
```

In `struct Shared` (`:108-121`), after `changes`, add (initialized `watch::Sender::new(false)` in `Supervisor::new`):

```rust
    /// Set once an upgrade's stop ([`Supervisor::quiesce`]) completed: overlordd's hosting waits on it for the restart.
    quiesced: watch::Sender<bool>,
```

Replace `shutdown` (`:1218-1233`) with:

```rust
    /// Stop every child at once (SIGTERM, then SIGKILL after [`STOP_TIMEOUT`]), keeping each entry in the store for the
    /// next start to resume; each failure is a log line. No child starts once this begins.
    pub async fn shutdown(&self) {
        let sessions: Vec<String> = {
            let mut state = self.lock();
            state.closing = true;
            state.entries.keys().cloned().collect()
        };
        self.changed();
        let mut stops = tokio::task::JoinSet::new();
        for session in sessions {
            let sup = self.clone();
            stops.spawn(async move {
                match sup.stop(&session).await {
                    Ok(None) => {}
                    Ok(Some(failure)) => sup.log(&format!("rpc: {failure}")),
                    Err(e) => sup.log(&format!("rpc: stop {session}: {e}")),
                }
            });
        }
        while stops.join_next().await.is_some() {}
    }
```

Add after `wait_quiet`:

```rust
    /// An upgrade's restart: wait for the quiet point, at most `bound` on the clock, then [`Supervisor::shutdown`]. What
    /// it waited, and the calls the stop cut.
    pub async fn quiesce(&self, bound: Duration) -> Quiet {
        self.log(&format!(
            "overlordd: an upgrade's restart: waiting for a quiet point (at most {} s)",
            bound.as_secs()
        ));
        let quiet = self.wait_quiet(bound).await;
        let waited = quiet.waited.as_secs_f64();
        if quiet.cut.is_empty() {
            self.log(&format!(
                "overlordd: quiet after {waited:.1} s: stopping the sessions"
            ));
        } else {
            let calls: Vec<String> = quiet
                .cut
                .iter()
                .map(|(session, id)| format!("{session} {id}"))
                .collect();
            self.log(&format!(
                "overlordd: no quiet point after {waited:.1} s: stopping the sessions anyway, cutting {} call(s): {}",
                quiet.cut.len(),
                calls.join(", ")
            ));
        }
        self.shutdown().await;
        self.0.quiesced.send_replace(true);
        quiet
    }

    /// Resolves once a [`Supervisor::quiesce`] has completed (at once when one already did); a plain `shutdown` never
    /// sets it.
    pub async fn quiesced(&self) {
        let mut done = self.0.quiesced.subscribe();
        // `Err`: the sender is gone with the supervisor; nothing will quiesce it any more.
        if done.wait_for(|q| *q).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
```

In `impl Backend for Supervisor` add:

```rust
    fn quiesce(&self, bound: Duration) -> BoxFuture<'_, Quiet> {
        Box::pin(async move { Ok(Supervisor::quiesce(self, bound).await) })
    }
```

In `rpc/supervisor/child.rs` `launch`, right after `let mut state = lock(&self.0.state);` (`:182`):

```rust
        if state.closing {
            return match mode {
                Mode::Start => Err(Error::refused(format!(
                    "rpc {session}: overlordd is stopping its sessions to restart"
                ))),
                Mode::Resume | Mode::Tick(_) => Ok(None),
            };
        }
```

In `rpc/backend.rs`, add `use std::time::Duration;` and `use super::supervisor::Quiet;`, and after `move_session` in the
trait:

```rust
    /// An upgrade's restart: wait for the quiet point (no tool call running), at most `bound`, then stop every child,
    /// keeping it for the next start; no child starts after it. Refused by a backend that hosts no child.
    fn quiesce(&self, bound: Duration) -> BoxFuture<'_, Quiet> {
        let _ = bound;
        Box::pin(async {
            Err(Error::refused(
                "this session host cannot stop its sessions for a restart",
            ))
        })
    }
```

In `rpc/fake.rs` add `use std::time::Duration;` and `use super::supervisor::Quiet;`, and in `impl Backend for FakeHost`:

```rust
    fn quiesce(&self, _bound: Duration) -> BoxFuture<'_, Quiet> {
        self.reply("quiesce", |r| {
            r.calls.push("quiesce".to_owned());
            Ok(Quiet {
                waited: Duration::ZERO,
                cut: Vec::new(),
            })
        })
    }
```

Update the two callers: `rpc/hosting.rs:96` `own.supervisor.shutdown(false).await;` → `own.supervisor.shutdown().await;`,
and `rpc/host_main.rs:182` `supervisor.shutdown(true).await;` → `supervisor.shutdown().await;` (both files go in Tasks
7–8).

- [ ] **Step 4: Run the tests**

Run: `cargo nextest run -p overlord --test it -E 'test(rpc_supervisor::) | test(rpc_session_host::) | test(rpc_socket::)'`
Expected: PASS (the new test included).

- [ ] **Step 5: Commit**

```bash
git add crates/overlord/src/rpc crates/overlord/tests/it/rpc_supervisor.rs
git commit -m "feat(rpc): stop every child at a quiet point for an upgrade, at once otherwise"
```

### Task 3: `OnRuntime`, a backend pinned to overlordd's runtime

**Files:**
- Create: `crates/overlord/src/rpc/on_runtime.rs`
- Modify: `crates/overlord/src/rpc/mod.rs` (`pub mod on_runtime;`)
- Test: `crates/overlord/tests/it/rpc_supervisor.rs`

**Interfaces:**
- Consumes: `Backend` (with `quiesce`, Task 2), `WatchStream::new(rx, guard)`.
- Produces: `pub struct OnRuntime` with `OnRuntime::new(inner: Arc<dyn Backend>, handle: tokio::runtime::Handle) -> OnRuntime`
  and `impl Backend for OnRuntime`: every op is spawned on `handle` and runs to its end there; a dropped caller does not
  cancel it.

- [ ] **Step 1: Write the failing test** — append to `rpc_supervisor.rs`; add
  `use std::sync::Arc;`, `use overlord::rpc::Backend;` and `use overlord::rpc::on_runtime::OnRuntime;` to its imports.

```rust
/// A verb runs on a runtime of its own that ends with it: a child started from there through `OnRuntime` still answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_started_from_a_runtime_that_ended_keeps_answering_through_on_runtime() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    let rpc: Arc<dyn Backend> = Arc::new(OnRuntime::new(
        Arc::new(sup.clone()),
        tokio::runtime::Handle::current(),
    ));
    let started = std::thread::spawn({
        let rpc = Arc::clone(&rpc);
        let spec = spec(&fake);
        move || {
            let verb = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            verb.block_on(rpc.start(&spec))
        }
    })
    .join()
    .unwrap();
    started.unwrap();
    let mut stream = rpc.watch(SESSION, None).await.unwrap();
    rpc.prompt(SESSION, "hello", None, &[]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match stream.next().await.expect("the stream ended first") {
                WatchFrame::Event { event, .. } if event["type"] == "session_settled" => return,
                WatchFrame::Reset { reason } => panic!("reset: {reason}"),
                _ => {}
            }
        }
    })
    .await
    .expect("the child's turn never settled: its reader died with the verb's runtime");
    drop(stream);
    sup.stop(SESSION).await.unwrap();
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo nextest run -p overlord --test it -E 'test(through_on_runtime)'`
Expected: FAIL to compile: `unresolved import overlord::rpc::on_runtime`.

- [ ] **Step 3: Implement `rpc/on_runtime.rs`**

```rust
//! A [`Backend`] whose every op runs on one tokio runtime, overlordd's. Each async verb runs on a runtime of its own
//! that ends with the verb (`cli::Handler::Async`): a child the supervisor spawned from there would have its pipes on
//! that runtime's driver and its reader tasks on its workers, both gone once the verb returns.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use serde_json::Value;
use tokio::runtime::Handle;

use super::agent_commands::AgentCommand;
use super::backend::{Backend, BoxFuture, WatchStream};
use super::protocol::{
    AskReply, Foreground, ImageContent, SpawnSpec, StatusReply, StreamingBehavior,
};
use super::supervisor::Quiet;
use super::watch::WatchCursor;

/// `inner`, each op spawned on `handle`'s runtime.
#[derive(Debug, Clone)]
pub struct OnRuntime {
    inner: Arc<dyn Backend>,
    handle: Handle,
}

impl OnRuntime {
    pub fn new(inner: Arc<dyn Backend>, handle: Handle) -> OnRuntime {
        OnRuntime { inner, handle }
    }

    /// `op` run to its end on the runtime, whoever awaits it: dropping the answer's future does not cancel it.
    fn on<'a, T: Send + 'static>(
        &'a self,
        op: impl Future<Output = Result<T, Error>> + Send + 'static,
    ) -> BoxFuture<'a, T> {
        let task = self.handle.spawn(op);
        Box::pin(async move { task.await.map_err(Error::internal)? })
    }

    fn inner(&self) -> Arc<dyn Backend> {
        Arc::clone(&self.inner)
    }
}

impl Backend for OnRuntime {
    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        let (inner, session, cwd, label) =
            (self.inner(), session.to_owned(), cwd.to_owned(), label.to_owned());
        self.on(async move { inner.home(&session, &cwd, &label).await })
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        let inner = self.inner();
        self.on(async move { inner.homes().await })
    }
    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        let (inner, session, label) = (self.inner(), session.to_owned(), label.to_owned());
        self.on(async move { inner.rename(&session, &label).await })
    }
    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        let (inner, spec) = (self.inner(), spec.clone());
        self.on(async move { inner.start(&spec).await })
    }
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.stop(&session).await })
    }
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.status(&session).await })
    }
    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        let (inner, session, text, images) =
            (self.inner(), session.to_owned(), text.to_owned(), images.to_vec());
        self.on(async move { inner.prompt(&session, &text, behavior, &images).await })
    }
    fn recent<'a>(&'a self, session: &'a str, lines: i64) -> BoxFuture<'a, String> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.recent(&session, lines).await })
    }
    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.foreground(&session).await })
    }
    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
    ) -> BoxFuture<'a, ()> {
        let (inner, session, model, thinking) = (
            self.inner(),
            session.to_owned(),
            model.to_owned(),
            thinking.map(str::to_owned),
        );
        self.on(async move { inner.set_model(&session, &model, thinking.as_deref()).await })
    }
    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.fresh_session(&session).await })
    }
    fn move_session<'a>(&'a self, session: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        let (inner, session, dir) = (self.inner(), session.to_owned(), dir.to_owned());
        self.on(async move { inner.move_session(&session, &dir).await })
    }
    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        let (inner, session, command) = (self.inner(), session.to_owned(), command.clone());
        self.on(async move { inner.command(&session, &command).await })
    }
    fn steer<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        let (inner, session, text, images) =
            (self.inner(), session.to_owned(), text.to_owned(), images.to_vec());
        self.on(async move { inner.steer(&session, &text, &images).await })
    }
    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.abort(&session).await })
    }
    fn answer<'a>(
        &'a self,
        session: &'a str,
        pid: u32,
        request: &'a str,
        reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        let (inner, session, request, reply) =
            (self.inner(), session.to_owned(), request.to_owned(), reply.clone());
        self.on(async move { inner.answer(&session, pid, &request, &reply).await })
    }
    /// The inner stream stays on the runtime behind a relay: dropping the returned stream closes the relay's channel,
    /// which ends the relay there, and its drop of the inner stream unwatches there too.
    fn watch<'a>(
        &'a self,
        session: &'a str,
        after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move {
            let mut stream = inner.watch(&session, after).await?;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        () = tx.closed() => return,
                        frame = stream.next() => match frame {
                            Some(frame) => {
                                if tx.send(frame).is_err() {
                                    return;
                                }
                            }
                            None => return,
                        },
                    }
                }
            });
            Ok(WatchStream::new(rx, Box::new(())))
        })
    }
    fn quiesce(&self, bound: Duration) -> BoxFuture<'_, Quiet> {
        let inner = self.inner();
        self.on(async move { inner.quiesce(bound).await })
    }
}
```

If `AgentCommand` or `AskReply` is not `Clone`, add `Clone` to its derive (`rpc/agent_commands.rs`,
`rpc/protocol.rs`): both are plain data.

- [ ] **Step 4: Run the test**

Run: `cargo nextest run -p overlord --test it -E 'test(through_on_runtime)'`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/overlord/src/rpc crates/overlord/tests/it/rpc_supervisor.rs
git commit -m "feat(rpc): OnRuntime runs every backend op on overlordd's runtime"
```

### Task 4a: Verbs reach overlordd's backend in-process

**Files:**
- Modify: `crates/overlord/src/cli/mod.rs:94-` (`Ctx`), `:211` (`impl Ctx`), `:582-` (`Invocation`), `:721-`
  (`prepare`'s `Ctx { … }`)
- Modify: `crates/overlord/src/api/verbs.rs:39-58,99-127` (`ChildVerbs`), `crates/overlord/src/api/mod.rs:137-138`
  (`ApiDeps::new`), `crates/overlord/src/api/routes/verb.rs:48`, `crates/overlord/src/api/routes/mcp.rs:200`
- Modify: `crates/overlord/src/swarm/mod.rs:58,87-105` (`Swarm::of`)
- Modify: every `Swarm::of` caller: `cli/api.rs:81`, `cli/lifecycle.rs:67`, `cli/prompt.rs:112`,
  `cli/restore_sync.rs:14`, `cli/rule.rs:114`, `cli/scout.rs:41`, `cli/subject.rs:40`, `cli/triager.rs:22`,
  `cli/verbs.rs:264`, `daemon/mod.rs:476-481`, `upgrade/advise.rs:98-122`
- Modify: `crates/overlord/src/cli/cron.rs:6-13,59-72`, `crates/overlord/src/cli/supervisor.rs:6-31`
- Modify: `crates/overlord/src/jobs/mod.rs:38-48` (`JobDeps`), `crates/overlord/src/daemon/mod.rs:276-290` (`job_deps`),
  `crates/overlord/src/upgrade/handlers.rs:25`
- Modify: `crates/overlord/src/cli/access.rs` (`restore` → the user, `sync` → Main; its unit test)
- Modify: `crates/overlord/src/rpc/hosting.rs` (`own_hosting`'s `rpc` wrapped in `OnRuntime`)
- Modify (tests): `crates/overlord/tests/it/verb_support/mod.rs`, `daemon_loops.rs` (5 `Swarm::of` + `job_deps`),
  `hindsight.rs:635,746`, `telemetry_pass.rs:217`, `tickets.rs:534`, `todo_links.rs:208`, `watch429_pass.rs:587`,
  `backup.rs:678`, `cron.rs:689`, `jobs.rs:136`, `upgrade_cli.rs:942,964`

**Interfaces:**
- Consumes: `OnRuntime` (Task 3), `FakeHost::down()` (Task 1).
- Produces: `Invocation { principal, inputs, pub rpc: Option<Arc<dyn Backend>> }`; `Ctx.rpc: Option<Arc<dyn Backend>>`
  and `Ctx::rpc(&self) -> Result<Arc<dyn Backend>, Error>` (refused `Unavailable("no session host in this process: the
  verb runs on overlordd, through POST /api/verb")`); `ChildVerbs::of(env: &Env, rpc: Arc<dyn Backend>)`;
  `Swarm::of(db: Db, env: &Env, clock: Arc<dyn Clock>, rpc: Arc<dyn Backend>) -> Result<Swarm, Error>`;
  `JobDeps.rpc: Arc<dyn Backend>`; `AdviseDeps::of(db_path, env, clock, mail, rpc: Arc<dyn Backend>)`.

- [ ] **Step 1: Write the failing tests**

In `cli/access.rs`'s test module, extend `the_brief_verbs_are_any_sessions_and_the_admin_verbs_never_go_through_overlordd`
with (both now run on overlordd: neither can act on sessions where no supervisor is):

```rust
        assert_eq!(access_of("restore"), Some(Access::User));
        assert_eq!(access_of("sync"), Some(Access::Main));
```

`tests/it/remote_client.rs`'s `every_leaf_that_is_not_local_reaches_overlordd_without_opening_any_state` then covers
`restore` and `sync` too, unchanged.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run -p overlord --lib cli::access`
Expected: FAIL: `access_of("restore")` is `Some(Local)`.

- [ ] **Step 3: Implement the plumbing**

`cli/mod.rs`: add `use crate::rpc::backend::Backend;`. In `struct Ctx`, after `inputs`:

```rust
    /// The session host the verb acts through: overlordd's own, handed over with the run ([`Invocation::rpc`]); none
    /// for a verb run in a process that hosts no session.
    pub rpc: Option<Arc<dyn Backend>>,
```

In `impl Ctx`, after `caller`:

```rust
    /// The session host the verb acts through, or `Unavailable` where none was handed over: only overlordd runs the
    /// verbs that act on sessions.
    pub fn rpc(&self) -> Result<Arc<dyn Backend>, Error> {
        self.rpc.clone().ok_or_else(|| {
            Error::Unavailable(
                "no session host in this process: the verb runs on overlordd, through POST /api/verb".to_owned(),
            )
        })
    }
```

`Invocation` gains, after `inputs`:

```rust
    /// overlordd's session host, for the verbs that act on sessions; none in-process.
    pub rpc: Option<Arc<dyn Backend>>,
```

and `prepare`'s `Ok(Ctx { … })` gains `rpc: invocation.rpc,` after `inputs: invocation.inputs,` (move `principal` and
`inputs` out first as today; `invocation` is owned). The two struct literals in `api/routes/verb.rs:48` and
`api/routes/mcp.rs:200`, and `api/verbs.rs:99`, end with `rpc: None,` (the runner sets it).

`api/verbs.rs`:

```rust
#[derive(Clone)]
pub struct ChildVerbs {
    env: Env,
    exec: Arc<dyn Exec>,
    /// overlordd's session host, handed to every verb it runs.
    rpc: Arc<dyn Backend>,
}

impl ChildVerbs {
    /// The registry over `env`, its programs run for real, its verbs acting on the sessions through `rpc`.
    pub fn of(env: &Env, rpc: Arc<dyn Backend>) -> ChildVerbs {
        ChildVerbs {
            env: env.clone(),
            exec: Arc::new(RealExec::new(env.clone())),
            rpc,
        }
    }
}
```

and in `run_for`, take `mut invocation` and set `invocation.rpc = Some(Arc::clone(&self.rpc));` before the thread.
`ApiDeps::new` (`api/mod.rs:125`): `Arc::new(ChildVerbs::of(&swarm.env, Arc::clone(&rpc)))`.

`swarm/mod.rs`: replace `use crate::rpc::client::Client;` with `use crate::rpc::backend::Backend;` and `Swarm::of` with:

```rust
    /// The production seams over one db: `rpc` (overlordd's session host) behind [`RpcHost`], the real agent, the
    /// workspace's own messaging backend.
    pub fn of(db: Db, env: &Env, clock: Arc<dyn Clock>, rpc: Arc<dyn Backend>) -> Result<Swarm, Error> {
        let db = Arc::new(Mutex::new(db));
        Ok(Swarm {
            host: Arc::new(RpcHost::new(rpc, Arc::clone(&db))),
            call: Arc::new(mail_for(Arc::clone(&db), env.clone(), Arc::clone(&clock))),
            db,
            models: Arc::new(CatalogModels { env: env.clone() }),
            clock,
            env: env.clone(),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(crate::cron::index::SetEnabled),
            hooks: Arc::new(crate::hindsight::hooks::HindsightHooks::of(env)?),
        })
    }
```

(drop the now unused `StateDir` import if nothing else in the file uses it). Each verb caller passes `ctx.rpc()?` as the
fourth argument, e.g. `cli/verbs.rs:264` `Swarm::of(db, &ctx.env, Arc::clone(&ctx.clock), ctx.rpc()?)?`; in
`cli/restore_sync.rs:14` `Swarm::of(db, &ctx.env, ctx.clock.clone(), ctx.rpc()?)`.

`cli/cron.rs` `run_verb`:

```rust
/// `cron run`: its firing reads a role's state from overlordd's session host.
async fn run_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let db = ctx.take_db()?;
    let key = ctx.key()?.to_owned();
    let name = ctx.required("name")?.to_owned();
    let deps = FireDeps {
        rpc: ctx.rpc()?,
        force: ctx.args.flag("force"),
        clock: Arc::clone(&ctx.clock),
    };
    let row = run_now(&Arc::new(Mutex::new(db)), &key, &name, &deps).await?;
    Ok(Output::Json(Value::Object(row)))
}
```

(remove `use overlord_core::state::StateDir;` and `use crate::rpc::Client;`). `cli/supervisor.rs` `tickets_verb`:
`let rpc = ctx.rpc()?;` and `observe(&db, &key, rpc.as_ref()).await?` (same two imports removed; doc line: "`supervisor
tickets`: overlordd's session host is asked for the sessions and live states.").

`jobs/mod.rs` `JobDeps` gains, after `hooks`:

```rust
    /// overlordd's session host (a handler that rebriefs acts on the sessions through it).
    pub rpc: Arc<dyn crate::rpc::backend::Backend>,
```

`daemon/mod.rs` `job_deps`: `rpc: Arc::clone(&rt.rpc),`. `upgrade/advise.rs` `AdviseDeps::of` takes a fifth parameter
`rpc: Arc<dyn Backend>` (import `crate::rpc::backend::Backend`), and the `rebrief` closure clones it:
`let rpc = Arc::clone(&rpc);` beside `rebrief_env`, then `Swarm::of(Db::open(&path, &env)?, &env, clock, Arc::clone(&rpc))?`
inside. `upgrade/handlers.rs:25`: `AdviseDeps::of(&db_path, &deps.env, &deps.clock, deps.call, deps.rpc)?`.

`daemon/mod.rs:476-481`: the `open_swarm` closure becomes (the base's `swarm.host = Arc::new(RpcHost::new(…))` override
line goes: `Swarm::of` builds that host from `rpc` now)

```rust
        Arc::new(move || {
            let mut swarm = Swarm::of(open_db()?, &env, Arc::clone(&clock), Arc::clone(&rpc))?;
            swarm.hooks = Arc::clone(&hooks);
            Ok(swarm)
        })
```

and the `use crate::session_host::RpcHost;` import goes (`daemon/mod.rs:46`; nothing else in the file uses it).

`rpc/hosting.rs` `own_hosting`: the `Hosting { rpc: … }` line becomes
`rpc: Arc::new(OnRuntime::new(Arc::new(supervisor.clone()), tokio::runtime::Handle::current())),`
(import `super::on_runtime::OnRuntime`): the verbs now call overlordd's supervisor from their own runtimes.

`cli/access.rs`: remove `| "sync"` and `| "restore"` from the `Access::Local` arm; add `| "sync"` to the `Access::Main`
arm (after `"panel-read"`'s predecessor `"msg register-all"`) and `| "restore"` to the `Access::User` arm (after
`"memory init"`'s predecessor `"prompt unset"`).

- [ ] **Step 4: Update the tests that build these types**

- `tests/it/verb_support/mod.rs`: `EnvVerbs` becomes

```rust
/// The verbs, run in the environment the last command set, on the world's session host.
#[derive(Debug)]
struct EnvVerbs {
    env: Arc<Mutex<Env>>,
    rpc: Arc<dyn Backend>,
}

impl Verbs for EnvVerbs {
    fn run(&self, argv: &[String]) -> Result<Value, Error> {
        ChildVerbs::of(&self.env.lock().unwrap(), Arc::clone(&self.rpc)).run(argv)
    }

    fn run_for(&self, argv: &[String], invocation: Invocation) -> Result<Ran, Error> {
        ChildVerbs::of(&self.env.lock().unwrap(), Arc::clone(&self.rpc)).run_for(argv, invocation)
    }
}
```

  and `VerbServer::start` builds `let rpc: Arc<dyn Backend> = Arc::new(Client::new(StateDir::resolve(env).unwrap().session_host_socket()));`
  (this task keeps the CLI suites' socket fakes; Task 4b replaces it), then
  `Swarm::of(db, env, clock_from_env(env).unwrap(), Arc::clone(&rpc))`, `ApiDeps::new(swarm, Arc::clone(&rpc), …)`,
  `deps.verbs = Arc::new(EnvVerbs { env: Arc::clone(&shared), rpc });` (import `overlord::rpc::Backend`).
- Every other test `Swarm::of(db, env, clock)` call (`daemon_loops.rs` ×5 at :348, :499, :554, :580, :1003;
  `hindsight.rs:635`; `telemetry_pass.rs:217`; `tickets.rs:534`; `todo_links.rs:208`; `watch429_pass.rs:587`) gains
  `Arc::new(FakeHost::down())` as fourth argument (import `overlord::rpc::fake::FakeHost`): it reached a socket nobody
  served, and `down()` answers the same `Unavailable`.
- Every `JobDeps { … }` (`backup.rs:678`, `cron.rs:689`, `daemon_loops.rs:126`, `hindsight.rs:746`, `jobs.rs:136`)
  gains `rpc: Arc::new(FakeHost::down()),`.
- `upgrade_cli.rs:942,964`: `AdviseDeps::of(Path::new("/db"), &env, &clock, Arc::new(Mails::default()), Arc::new(FakeHost::down()))`.

- [ ] **Step 5: Run the suite**

Run: `cargo nextest run -p overlord`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/overlord
git commit -m "refactor(cli): verbs act on overlordd's session host in-process; restore and sync run on overlordd"
```

### Task 4b: The test suites' session host in memory

**Files:**
- Modify: `crates/overlord/tests/it/verb_support/mod.rs` (registry; `VerbServer::start` reads it)
- Modify: `crates/overlord/tests/it/goldens/mod.rs:34,119-126` (`GoldenHost`)
- Modify (fake host on the socket → in memory): `api_cli.rs`, `config_cli.rs`, `cron.rs`, `lifecycle_cli.rs`,
  `merge_cli.rs`, `msg_cli.rs`, `prompts.rs`, `remote_client.rs`, `restore_sync_cli.rs`, `rule_cli.rs`, `scout_cli.rs`,
  `scout_spawn.rs`, `subject_cli.rs`, `supervisor.rs`, `swarm_status.rs`, `todo_cli.rs`, `todo_replies.rs`,
  `triager_cli.rs`, `workspace_verbs.rs`
- Modify (socket nobody serves → `FakeHost::down()`): `notify.rs:39,513,538`, `jobs.rs:731`, `daemon_loops.rs:43,121`,
  `scout_scan.rs:30,1021`
- Modify: `crates/overlord/src/session_host.rs:405-540` (tests), `crates/overlord/src/rpc/busy.rs:55-138` (tests)
- Delete: `crates/overlord/tests/it/rpc_fake_host.rs` (and `mod rpc_fake_host;` in `tests/it/main.rs`),
  `crates/overlord-testkit/src/fake_session_host.rs` (and `pub mod fake_session_host;` in `overlord-testkit/src/lib.rs`),
  `crates/overlord-testkit/src/golden/fake_host.rs` (and `pub mod fake_host;` in `golden/mod.rs`)

**Interfaces:**
- Consumes: `FakeHost`, `FakeRpc` (Task 1).
- Produces: `crate::verb_support::host(state: &Path, rpc: Arc<dyn Backend>) -> Hosted` (`Hosted` unregisters on drop);
  `VerbServer::start(env)` runs its verbs on the host registered for `env`'s state dir, else on `FakeHost::down()`.

- [ ] **Step 1: The registry** — in `verb_support/mod.rs` add (imports: `std::path::{Path, PathBuf}`,
  `std::sync::{LazyLock, PoisonError}`, `overlord::rpc::fake::FakeHost`; drop `overlord::rpc::Client`):

```rust
/// The session hosts the tests serve, by state dir: what a verb run over that world acts on.
static HOSTS: LazyLock<Mutex<BTreeMap<PathBuf, Arc<dyn Backend>>>> = LazyLock::new(Mutex::default);

/// `rpc` as the session host of the world whose state dir is `state`, until the guard is dropped.
pub fn host(state: &Path, rpc: Arc<dyn Backend>) -> Hosted {
    HOSTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(state.to_path_buf(), rpc);
    Hosted(state.to_path_buf())
}

/// A served session host; dropping it takes it down.
#[derive(Debug)]
pub struct Hosted(PathBuf);

impl Drop for Hosted {
    fn drop(&mut self) {
        HOSTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
    }
}

/// The session host served for `env`'s world; one nobody serves does not answer.
fn host_of(env: &Env) -> Arc<dyn Backend> {
    let state = StateDir::resolve(env).unwrap().path().to_path_buf();
    HOSTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&state)
        .cloned()
        .unwrap_or_else(|| Arc::new(FakeHost::down()))
}
```

  and in `VerbServer::start` replace the `Client::new(…session_host_socket())` line with `let rpc = host_of(env);`.

- [ ] **Step 2: Move each CLI suite to the registry.** In every file of the "in memory" list, apply exactly:
  - `use overlord_testkit::fake_session_host::{FakeRpc, FakeSessionHost};` → `use overlord::rpc::fake::{FakeHost, FakeRpc};`
    (and `use crate::verb_support;` if the file does not import it yet);
  - a field `_host: FakeSessionHost` → `_host: verb_support::Hosted` (`supervisor.rs:190`: `Option<verb_support::Hosted>`);
  - `FakeSessionHost::serve(&<state dir>.join("session-host.sock"), <rpc>).unwrap()` (or with a `socket` variable
    holding that path) → `verb_support::host(&<state dir>, Arc::new(FakeHost::of(<rpc>)))`, where `<state dir>` is the
    `world.state_dir()` (or `self.world.state_dir()`) the socket path was built from; drop the then unused `socket`
    variable;
  - `Arc::new(Client::new(<that socket>))` → `Arc::new(FakeHost::of(Arc::clone(&rpc)))`; `supervisor.rs:241`
    `rpc: Client::new(socket)` → `rpc: FakeHost::of(rpc)` with the `Fixture.rpc` field typed `FakeHost`, and
    `supervisor.rs:222` `Client::new(dir.path().join("missing.sock"))` → `FakeHost::down()`;
  - `restore_sync_cli.rs:181-191` (`unreachable`): the host becomes `Arc::new(FakeHost::down())`;
  - drop `Client` from each `use overlord::rpc::{BoxFuture, Client};`;
  - `cron.rs:9`'s doc sentence becomes "and reach the session host in memory (`rpc::fake::FakeHost`)".
- [ ] **Step 3: The nobody-serves sockets.** `notify.rs:513,538`, `jobs.rs:731`, `daemon_loops.rs:121`,
  `scout_scan.rs:1021`: `Arc::new(Client::new(<path>))` → `Arc::new(FakeHost::down())`; drop the `Client` imports.
- [ ] **Step 4: The goldens' host.** In `goldens/mod.rs` replace the `fake_host::FakeHost` import with
  `use crate::verb_support;`, `use std::sync::Arc;`, `use overlord::rpc::{AskReply, Backend, BoxFuture, Foreground, ImageContent, SpawnSpec, StatusReply, StreamingBehavior, WatchCursor, WatchStream};`,
  `use overlord::rpc::agent_commands::AgentCommand;`, `use overlord_core::Error;`, `use serde_json::Value;` (whichever
  are not imported yet), add:

```rust
/// The scenarios' session host (`session_host` in scenarios.toml): `foreground` answers the pid each entry names
/// (`parent`: this process, an ancestor of every CLI a case runs) and every other op is refused, as the frozen
/// captures saw it.
#[derive(Debug)]
struct GoldenHost(BTreeMap<String, HostSession>);

fn unanswered<'a, T: Send + 'a>(op: &str) -> BoxFuture<'a, T> {
    let refused = Error::refused(format!("the fake session host does not answer {op}"));
    Box::pin(async move { Err(refused) })
}

impl Backend for GoldenHost {
    fn home<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        unanswered("home")
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        unanswered("homes")
    }
    fn rename<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        unanswered("rename")
    }
    fn start<'a>(&'a self, _: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        unanswered("start")
    }
    fn stop<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        unanswered("stop")
    }
    fn status<'a>(&'a self, _: &'a str) -> BoxFuture<'a, StatusReply> {
        unanswered("status")
    }
    fn prompt<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<StreamingBehavior>,
        _: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        unanswered("prompt")
    }
    fn recent<'a>(&'a self, _: &'a str, _: i64) -> BoxFuture<'a, String> {
        unanswered("recent")
    }
    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        let found = self.0.get(session).map(|host| Foreground {
            pid: match host {
                HostSession::Parent => std::process::id(),
                HostSession::Pid(pid) => *pid,
            },
            argv: vec!["overlord".to_owned()],
        });
        Box::pin(async move { Ok(found) })
    }
    fn set_model<'a>(&'a self, _: &'a str, _: &'a str, _: Option<&'a str>) -> BoxFuture<'a, ()> {
        unanswered("set_model")
    }
    fn fresh_session<'a>(&'a self, _: &'a str) -> BoxFuture<'a, String> {
        unanswered("fresh_session")
    }
    fn command<'a>(&'a self, _: &'a str, _: &'a AgentCommand) -> BoxFuture<'a, Value> {
        unanswered("command")
    }
    fn steer<'a>(&'a self, _: &'a str, _: &'a str, _: &'a [ImageContent]) -> BoxFuture<'a, ()> {
        unanswered("steer")
    }
    fn abort<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        unanswered("abort")
    }
    fn answer<'a>(&'a self, _: &'a str, _: u32, _: &'a str, _: &'a AskReply) -> BoxFuture<'a, ()> {
        unanswered("answer")
    }
    fn watch<'a>(&'a self, _: &'a str, _: Option<WatchCursor>) -> BoxFuture<'a, WatchStream> {
        unanswered("watch")
    }
}
```

  and in `replay` replace the `let _host = match &case.session_host { … };` block with

```rust
    let _host = case.session_host.as_ref().map(|sessions| {
        verb_support::host(&world.state_dir(), Arc::new(GoldenHost(sessions.clone())))
    });
```

  (`world.state_dir()` returns the path the socket was built from today; if it returns a `&Path`, call `.to_path_buf()`
  as the compiler asks). `HostSession` must be `Clone` (it is cloned into `Case` already).
- [ ] **Step 5: The crate's own unit tests.** `session_host.rs` tests: `use crate::rpc::fake::{FakeHost, FakeRpc};`
  replaces the testkit import and `crate::rpc::client::Client`; in `rpc_host_maps_the_hosts_answers_and_the_db_names_the_main`
  (and the second test at `:538`) delete the `dir`/`socket`/`_host` lines and build
  `RpcHost::new(Arc::new(FakeHost::of(Arc::clone(&rpc))), Arc::new(Mutex::new(db)))`. `rpc/busy.rs` tests: same import
  swap; `working_free_and_unknown_and_the_live_sessions` uses `let client = FakeHost::of(Arc::clone(&rpc));` (no
  socket); `a_host_that_does_not_answer_is_unknown_and_no_session` uses `let client = FakeHost::down();` and keeps its
  assertions (the messages start with `no session host is running`).
- [ ] **Step 6: Delete** the three files listed above and their `mod`/`pub mod` lines.
- [ ] **Step 7: Prove nothing references the testkit fakes**

Run: `rg -n "fake_session_host|FakeSessionHost|golden::fake_host" crates`
Expected: no output.

- [ ] **Step 8: Run the suites**

Run: `cargo nextest run -p overlord -p overlord-testkit`
Expected: PASS (goldens included: `goldens::` cases replay unchanged).

- [ ] **Step 9: Commit**

```bash
git add -A crates/overlord crates/overlord-testkit
git commit -m "test: the suites' session host in memory, no socket"
```

### Task 5: An upgrade stops the sessions at their quiet point first

**Files:**
- Modify: `crates/overlord/src/api/routes/upgrade.rs` (route `upgrade_quiesce`)
- Modify: `crates/overlord/src/api/schema.rs` (after `UpgradeBody`, `:3135-`: `UpgradeQuiesce`, `UpgradeQuiesceCutItem`)
- Modify: `crates/overlord/tests/it/api_support/mod.rs` (`FakeBackend::quiesce`)
- Modify: `crates/overlord/src/upgrade/run.rs:405-545` (`quiesce_daemon`, `QuiesceFn`, `ApplyDeps.quiesce`,
  `apply_deps`), `:855-949` (`upgrade_to`), tests `:1107-1195` (`Built`, `deps`) and new tests
- Modify: `openapi.json` (regenerated)
- Test: `crates/overlord/tests/it/api_upgrade.rs`, `crates/overlord/src/upgrade/run.rs` (unit tests)

**Interfaces:**
- Consumes: `Backend::quiesce` (Task 2), `QUIET_BOUND` (`rpc::supervisor`).
- Produces: `POST /api/upgrade/quiesce` → 200 `{"waited_s": f64, "cut": [{"session", "call"}]}` for the bearer
  token, 409 `only overlordd's own token stops the sessions for an upgrade` for anyone else, audited
  `upgrade.quiesce`; `pub async fn quiesce_daemon(env: &Env) -> Result<Value, Error>`;
  `pub type QuiesceFn = Arc<dyn Fn() -> Fut<'static, Result<Value, Error>> + Send + Sync>`; `ApplyDeps.quiesce`.

- [ ] **Step 1: Write the failing tests**

`api_support/mod.rs`: add `use std::time::Duration;`, `use overlord::rpc::supervisor::Quiet;`, and to
`impl Backend for FakeBackend`:

```rust
    fn quiesce(&self, _bound: Duration) -> BoxFuture<'_, Quiet> {
        ready(self.record(json!(["quiesce"])).map(|()| Quiet {
            waited: Duration::from_millis(1500),
            cut: vec![("Ann".to_owned(), "call-1".to_owned())],
        }))
    }
```

`api_upgrade.rs`: append

```rust
#[tokio::test]
async fn quiesce_stops_the_sessions_for_the_bearer_alone_audited() {
    let u = upgrade();
    let refused = u.call(Method::POST, "/upgrade/quiesce", true, None).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(u.last_audit(), ("upgrade.quiesce".into(), "refused".into()));
    assert!(u.f.rpc.calls().is_empty());
    let res = u.call(Method::POST, "/upgrade/quiesce", false, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        res.json(),
        json!({"waited_s": 1.5, "cut": [{"session": "Ann", "call": "call-1"}]})
    );
    assert_eq!(u.f.rpc.calls(), [json!(["quiesce"])]);
    assert_eq!(u.last_audit(), ("upgrade.quiesce".into(), "ok".into()));
}
```

`upgrade/run.rs` tests: add to `struct Built` a field `quiesced: Arc<Mutex<Vec<(usize, String)>>>`; in `deps(…)` create
`let quiesced = Arc::new(Mutex::new(Vec::new()));` and give `ApplyDeps`

```rust
                quiesce: {
                    let (kicks, quiesced, root) =
                        (Arc::clone(&kicks), Arc::clone(&quiesced), f.root.clone());
                    Arc::new(move || {
                        let current = std::fs::read_link(root.join("current"))
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        quiesced
                            .lock()
                            .unwrap()
                            .push((kicks.0.lock().unwrap().len(), current));
                        Box::pin(std::future::ready(Ok(json!({"waited_s": 0.0, "cut": []}))))
                    })
                },
```

and return `quiesced` in `Built`. New tests:

```rust
    #[tokio::test]
    async fn the_sessions_stop_at_their_quiet_point_before_the_flip_and_the_restart() {
        let f = Fixture::new();
        f.version(VA, "template", RAVEN_1);
        f.current(VA);
        let d = quick(&f, &[Some(B)]);
        upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(
            *d.quiesced.lock().unwrap(),
            [(0, format!("versions/{VA}"))]
        );
        assert_eq!(d.kicks.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_overlordd_that_cannot_be_asked_to_quiesce_is_restarted_anyway() {
        let f = Fixture::new();
        f.version(VA, "template", RAVEN_1);
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.quiesce = Arc::new(|| {
            Box::pin(std::future::ready(Err(Error::Unavailable(
                "connection refused".to_owned(),
            ))))
        });
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["action"], "upgraded");
        assert_eq!(d.kicks.0.lock().unwrap().len(), 1);
    }
```

(`quick`/`Fixture`/`VA`/`VB`/`B`/`RAVEN_1` are the module's existing test helpers; `Built` must not be destructured
elsewhere — if a test pattern-matches it, add `quiesced: _`.)

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run -p overlord --test it -E 'test(quiesce_stops_the_sessions)'` and
`cargo nextest run -p overlord --lib upgrade::run`
Expected: FAIL: 404 for `/api/upgrade/quiesce`; `no field quiesce on ApplyDeps`.

- [ ] **Step 3: Implement the route**

`schema.rs`, after `UpgradeBody`:

```rust
/// What `POST /api/upgrade/quiesce` found: how long overlordd waited for its quiet point, and the tool calls its stop
/// cut (none at a quiet point).
#[derive(Debug, Serialize, ToSchema)]
pub struct UpgradeQuiesce {
    pub waited_s: f64,
    #[schema(inline)]
    pub cut: Vec<UpgradeQuiesceCutItem>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UpgradeQuiesceCutItem {
    pub session: String,
    pub call: String,
}
```

`routes/upgrade.rs`: add `use crate::rpc::supervisor::QUIET_BOUND;`, the constant

```rust
const BEARER_ONLY: &str =
    "only overlordd's own token stops the sessions for an upgrade: `overlord upgrade --apply` sends it";
```

the router line `.routes(audited("upgrade.quiesce", Target::Fixed("upgrade")).on(routes!(upgrade_quiesce)))`, and

```rust
#[utoipa::path(
    post,
    path = "/upgrade/quiesce",
    tag = "upgrade",
    responses(
        (status = 200, description = "overlordd waited for its sessions' quiet point (no tool call running), at most 15 minutes, then stopped every session, keeping each for its next start; no session starts until it restarts", body = schema::UpgradeQuiesce),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "Not overlordd's bearer token", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error)
    )
)]
async fn upgrade_quiesce(call: Call) -> Result<Reply, ApiError> {
    if !matches!(call.principal, Some(Principal::Bearer)) {
        return Err(Error::refused(BEARER_ONLY).into());
    }
    let quiet = call.deps.rpc.quiesce(QUIET_BOUND).await?;
    ok(schema::UpgradeQuiesce {
        waited_s: quiet.waited.as_secs_f64(),
        cut: quiet
            .cut
            .into_iter()
            .map(|(session, call)| schema::UpgradeQuiesceCutItem { session, call })
            .collect(),
    })
}
```

Update the module doc's first sentence: "…and the user's three buttons, …; and overlordd's own stop before an upgrade
restarts it (`quiesce`, the bearer token alone)."

- [ ] **Step 4: Implement the call in `--apply`** (`upgrade/run.rs`). Add `use crate::rpc::supervisor::QUIET_BOUND;`.
  After `raven_answers`:

```rust
/// How long `--apply` waits on overlordd's quiet point: its bound, and a minute for the stop after it.
const QUIESCE_TIMEOUT: Duration = Duration::from_secs(QUIET_BOUND.as_secs() + 60);

/// Ask overlordd, on the address it listens on and with its bearer token (`$OVERLORD_STATE_DIR/api-token`), to stop
/// its sessions at their quiet point (`POST /api/upgrade/quiesce`): what it answered, or why it could not be asked.
pub async fn quiesce_daemon(env: &Env) -> Result<Value, Error> {
    let host = crate::config::daemon::api_host(env)?;
    let url = format!("{}/api/upgrade/quiesce", origin(&host, &api_port(env)));
    let token = std::fs::read_to_string(StateDir::resolve(env)?.api_token_file())?;
    let bearer = format!("Bearer {}", token.trim());
    let reply = HttpClient::new(env)?
        .send(
            "POST",
            &url,
            &[("authorization", &bearer)],
            None,
            Some(QUIESCE_TIMEOUT),
        )
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    if !reply.ok() {
        return Err(Error::refused(format!(
            "POST {url}: {} {}",
            reply.status,
            reply.body.trim()
        )));
    }
    serde_json::from_str(&reply.body).map_err(Error::internal)
}

/// The sessions' stop before the restart.
pub type QuiesceFn = Arc<dyn Fn() -> Fut<'static, Result<Value, Error>> + Send + Sync>;
```

`ApplyDeps` gains, after `raven_health`:

```rust
    /// overlordd stops its sessions at their quiet point, before the flip and the restart.
    pub quiesce: QuiesceFn,
```

`apply_deps` builds it beside `health` (`let quiesce_env = env.clone();`):

```rust
        quiesce: Arc::new(move || {
            let env = quiesce_env.clone();
            Box::pin(async move { quiesce_daemon(&env).await })
        }),
```

In `upgrade_to`, between `let flip = Flip { … };` and `tracing::info!("overlord upgrade --apply: {} -> {}", …)`:

```rust
    // overlordd stops its sessions once no tool call runs (at most 15 minutes), keeping them for its next start: the
    // restart below then cuts nothing. One that cannot be asked is restarted anyway; a turn its stop cuts continues at
    // its next start.
    match (deps.quiesce)().await {
        Ok(quiet) => tracing::info!("overlord upgrade --apply: overlordd stopped its sessions: {quiet}"),
        Err(e) => tracing::info!(
            "overlord upgrade --apply: overlordd did not stop its sessions first ({}); restarting it anyway",
            e.message()
        ),
    }
```

Update `upgrade_to`'s doc: "…refuse with exit 3 when its `LaunchAgent` templates differ…, ask overlordd to stop its
sessions at their quiet point, flip `current`, restart the core job, …".

Failure paths after a successful quiesce (each leaves overlordd up with its sessions stopped and starts refused until it
restarts): the flip's `swap_link` errs (`upgrade_to` returns before any kickstart), the core kickstart fails and
`roll_back`'s kickstart fails too, or `--apply` itself dies. None is handled here: overlordd exits by itself
`QUIESCE_GRACE` after the quiesce when no SIGTERM came (Deviation 11, Task 7), and its supervisor's restart resumes the
sessions. A successful kickstart or a health failure (`roll_back` kickstarts `core` again) restarts overlordd anyway.
The HTTP wait is bounded by `QUIESCE_TIMEOUT`; an `--apply` that times out first proceeds with the kickstart while
overlordd's quiesce runs on to its end on its own runtime (`OnRuntime`: a dropped request does not cancel it), and the
SIGTERM then stops what is left at once.

- [ ] **Step 5: Regenerate the API document**

Run: `just openapi`
Expected: `openapi.json` gains `/api/upgrade/quiesce` and the two schemas; `git diff --stat openapi.json` shows only
additions.

- [ ] **Step 6: Run the tests**

Run: `cargo nextest run -p overlord --test it -E 'test(api_upgrade::) | test(api_openapi::)'` and
`cargo nextest run -p overlord --lib upgrade::run`, then `just web-gate` (the client is generated from the document).
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add crates/overlord openapi.json
git commit -m "feat(upgrade): overlordd stops its sessions at their quiet point before the restart"
```

### Task 6: The web e2e kit starts its fake sessions over HTTP

**Files:**
- Create: `crates/overlord/src/api/test_start.rs` (compiled only with debug assertions)
- Modify: `crates/overlord/src/api/mod.rs` (module list; `router`)
- Modify: `web/e2e/fake/kit.ts`, `web/e2e/fake/stack.ts:223`; Delete: `web/e2e/fake/host.ts`
- Test: `crates/overlord/tests/it/api_server.rs`

**Interfaces:**
- Consumes: `ApiDeps.rpc`, `api::extract::Json`, `Principal::Bearer`, `BODY_MAX`.
- Produces: `POST /api/test/start`, present only in a build with debug assertions (`#[cfg(debug_assertions)]`: the
  debug `overlord` the kit builds; the release tarball has no such route, whatever its env) and routed only when the
  daemon's env has `OVERLORD_UNDER_TEST=1`: body a `SpawnSpec` (`session`, `appendSystemPrompt`, `cwd`, `env`,
  `label`, `model`, `restore`), at most `BODY_MAX` (64 KiB), bearer only (409 otherwise), answers
  `{"pid": <child pid or null>}`. `Kit` takes `{ db, dir, url }`; `kit.pid(name)` returns the pid its start answered.
  Security: the bearer token already runs every verb as overlordd (`Principal::Bearer` → `caller::Principal::System`,
  `api/routes/verb.rs:87`), so a start with an arbitrary `env` gives its holder nothing new; the gates keep a test-only
  surface out of what ships.

- [ ] **Step 1: Write the failing test** — append to `api_server.rs`, importing from `crate::api_support` what the
  file does not import yet (`As`, `Fixture`, `T0`, `app`, `running`, `send`, `sign_in`) and `overlord::rpc::SpawnSpec`
  (the fixture's env is a `World`'s, which sets `OVERLORD_UNDER_TEST=1`):

```rust
#[cfg(debug_assertions)]
#[tokio::test]
async fn under_test_the_kits_start_runs_the_spec_and_answers_the_childs_pid_for_the_bearer_alone() {
    let f = Fixture::new();
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Ann".to_owned(), Some(running("Ann")));
    let mut deps = f.deps();
    deps.web = Some(Fixture::web(true));
    let app = app(deps);
    let spec = serde_json::to_string(&SpawnSpec::blank("Ann")).unwrap();
    let res = send(&app, Method::POST, "/api/test/start", &As::Bearer, Some(&spec)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json(), json!({"pid": 4242}));
    assert_eq!(f.rpc.calls()[0][0], "start");
    let session = As::Session(sign_in(&f.open_db(), T0));
    let refused = send(&app, Method::POST, "/api/test/start", &session, Some(&spec)).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo nextest run -p overlord --test it -E 'test(the_kits_start)'`
Expected: FAIL: 404.

- [ ] **Step 3: Implement** `api/test_start.rs`:

```rust
//! `POST /api/test/start`, compiled into a debug build only and routed only under `OVERLORD_UNDER_TEST=1`: the web e2e
//! kit (`web/e2e/fake/kit.ts`) runs a session's fake agent child on the spec it gives, with the `FAKE_AGENT_*`
//! variables no production start sets. The bearer token alone; not in the `OpenAPI` document.

use overlord_core::Error;
use serde_json::json;

use super::extract::Json;
use super::{ApiError, Call, Principal, Reply, ok};
use crate::rpc::SpawnSpec;

/// Whether `env` routes [`start`].
pub fn routed(env: &overlord_core::Env) -> bool {
    env.get("OVERLORD_UNDER_TEST") == Some("1")
}

/// Start `spec` on overlordd's session host; its child's pid.
pub async fn start(call: Call, Json(spec): Json<SpawnSpec>) -> Result<Reply, ApiError> {
    if !matches!(call.principal, Some(Principal::Bearer)) {
        return Err(Error::refused("the e2e kit's start takes the bearer token").into());
    }
    call.deps.rpc.start(&spec).await?;
    let status = call.deps.rpc.status(&spec.session).await?.status;
    ok(json!({ "pid": status.and_then(|s| s.pid) }))
}
```

`api/mod.rs`: `#[cfg(debug_assertions)] pub mod test_start;` in the module list, and in `router` right after
`let (api, _) = routes::router().split_for_parts();`:

```rust
    // The web e2e kit's start: a debug build under test only (`test_start`).
    #[cfg(debug_assertions)]
    let api = if test_start::routed(&deps.env) {
        api.route(
            "/test/start",
            axum::routing::post(test_start::start).layer(DefaultBodyLimit::max(BODY_MAX)),
        )
    } else {
        api
    };
```

(The route-level `DefaultBodyLimit` is the innermost, so it holds against the router-wide `disable()`: the route is
not wrapped in a `Guard`, which is what caps the others. It sits before the `gate` layer, so the gate authorizes it
like any route.)

(If `Call`, `Principal`, `Reply`, `ok`, `ApiError` are not re-exported at `crate::api`, import them from
`crate::api::http`, where `routes/upgrade.rs` gets them through `crate::api::{…}`.)

- [ ] **Step 4: Move the kit to HTTP.** Delete `web/e2e/fake/host.ts`. In `kit.ts`: the module doc's "the kit starts
  through its session-host socket" → "the kit starts through `POST /api/test/start`"; replace the `hostCall` import with
  `readFileSync` added to the `node:fs` import; in `class Kit` replace the `socket` field and constructor with

```ts
  /** The stack's overlordd: its origin. */
  private readonly url: string;
  /** Each started session's child pid, as its start answered. */
  private readonly pids = new Map<string, number>();
  /** Clears each timer `every` started. */
  private readonly clears: (() => void)[] = [];

  constructor(deps: { readonly db: Database; readonly dir: string; readonly url: string }) {
    this.db = deps.db;
    this.dir = deps.dir;
    this.url = deps.url;
  }

  /** `POST <path>` on the stack's overlordd with its bearer token (`<dir>/api-token`): its JSON answer. */
  private async post(path: string, body: unknown): Promise<unknown> {
    const token = readFileSync(join(this.dir, "api-token"), "utf8").trim();
    const answer = await fetch(`${this.url}${path}`, {
      body: JSON.stringify(body),
      headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
      method: "POST",
    });
    const text = await answer.text();
    if (!answer.ok) {
      throw new Error(`overlordd: POST ${path}: ${answer.status} ${text}`);
    }
    return JSON.parse(text) as unknown;
  }
```

  `start`'s `await hostCall(this.socket, { op: "start", spec: { … } });` becomes (the spec is the one it sends today,
  now the request body itself):

```ts
    const started = (await this.post("/api/test/start", {
      session: name,
      appendSystemPrompt: [],
      cwd: at.home,
      env: {
        FAKE_AGENT_PERSIST: "1",
        FAKE_AGENT_SESSION: at.file,
        FAKE_AGENT_SETTLED: spec.state === "working" ? "false" : "true",
        FAKE_AGENT_TEXT: spec.reply ?? "On it.",
        // What a bound session carries (`crates/overlord/src/bind.rs`): the fake's `ask:` runs `overlord ask raise`.
        OVERLORD_KEY: this.key,
        RAVEN_AGENT: name,
        ...spec.env,
      },
      label: name,
      model: null,
      restore: null,
    })) as { readonly pid?: number | null };
    if (typeof started.pid === "number") {
      this.pids.set(name, started.pid);
    }
```

  delete `prompt` (no scenario calls it: `rg -n "kit\.prompt\(" web/e2e` is empty), and replace `pid` with

```ts
  /** The pid of `name`'s child, as its start answered: a form it raised is answered on it. */
  pid(name: string): Promise<number> {
    const pid = this.pids.get(name);
    return pid === undefined
      ? Promise.reject(new Error(`${name} runs no child`))
      : Promise.resolve(pid);
  }
```

  `stack.ts:223`: `const kit = new Kit({ db, dir, url: upstream });`; and `binaries()`'s doc (`stack.ts:38-41`) gains
  "`$OVERLORD_BIN` must be a debug build: the kit's start (`POST /api/test/start`) is compiled into no release build."

- [ ] **Step 5: Run the checks**

Run: `cargo nextest run -p overlord --test it -E 'test(the_kits_start) | test(api_openapi::)'`, `just web-gate`, then
`cd web && bun e2e/fake/run.ts busy` for a few seconds (Ctrl-C): the busy scenario boots with its sessions running.
Expected: PASS; the fake stack's panel shows Ann working, Bob idle, Dov stopped.

- [ ] **Step 6: Commit**

```bash
git add -A crates/overlord web/e2e/fake
git commit -m "test(web): the e2e kit starts its fake sessions over HTTP, not the session-host socket"
```

### Task 7: overlordd always hosts the children, persisted, one per state dir, relaunched after the API binds

**Files:**
- Modify: `crates/overlord/src/rpc/hosting.rs` (whole file)
- Modify: `crates/overlord/src/rpc/supervisor/mod.rs:67-85` (`SupervisorOptions.store` doc)
- Modify: `crates/overlord/src/daemon/mod.rs:1-7` (module doc), `:44-46` (imports), `:410-549` (`serve`)
- Modify: `crates/overlord/src/daemon/compose.rs:37-39` (`Runtime` doc)
- Create: `crates/overlord/tests/it/rpc_hosting.rs`; Delete: `crates/overlord/tests/it/rpc_session_host.rs`
- Modify: `crates/overlord/tests/it/main.rs` (`mod rpc_session_host;` → `mod rpc_hosting;`)
- Test: `crates/overlord/tests/it/daemon.rs` (the real `overlord daemon`: the stored sessions relaunch after the bind)

**Interfaces:**
- Consumes: `Supervisor::{load_stored, resume, shutdown, quiesce}`, `OnRuntime`, `open_lock_file`.
- Produces: `pub struct HostingOptions { pub store: PathBuf, pub env: Env, pub clock: Arc<dyn Clock>,
  pub asks: Option<Arc<dyn AskSink>>, pub log: LogFn }` (no agent command: the base's supervisor runs omp,
  `OVERLORD_OMP`, and takes none), `HostingOptions::for_daemon(env: &Env, db: Db) -> Result<HostingOptions, Error>`;
  `pub struct Hosting { pub rpc: Arc<dyn Backend>, .. }` with `Hosting::load(HostingOptions) -> Result<Hosting, Error>`
  (lock refused: `another overlordd hosts the sessions of <store>: <store>.lock is held`), `resume(&self)`,
  `close(&self)` (idempotent), `quiesce_lapsed(&self)` (resolves [`QUIESCE_GRACE`] = 120 s on the clock after a
  completed `quiesce` that no stop followed; Deviation 11); `hosting::TICK` unchanged.

- [ ] **Step 1: Write the failing tests** — create `tests/it/rpc_hosting.rs` (and swap the `mod` line in `main.rs`;
  leave `rpc_session_host.rs` in place until Step 3):

```rust
//! overlordd hosting the sessions' children (`rpc::hosting`) over `fake-agent` as omp (`OVERLORD_OMP`, set by
//! `support::Fake::new`): the store kept and resumed, a turn cut by a kill or a SIGTERM continued at the next boot, the
//! upgrade's quiet point and its lapse, the adoption of the previous release's session-host store with its orphan, one
//! overlordd per state dir, and nothing relaunched before `resume` (which overlordd calls once its API listens).

use crate::support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use overlord::rpc::hosting::{Hosting, HostingOptions, QUIESCE_GRACE};
use overlord::rpc::supervisor::store::{StoredEntry, read_store};
use overlord::rpc::supervisor::{LogFn, QUIET_BOUND};
use overlord::rpc::{AskSink, Backend, SessionStatus, SpawnSpec, WatchCursor, WatchFrame, WatchStream};
use overlord_core::FakeClock;
use overlord_testkit::fake_agent::{
    self,
    script::{Assistant, Block, BlockKind, On, Script, Tool, Turn},
};
use serde_json::{Map, json};
use support::{AskAnswer, Asks, Fake, T0, argvs, from_mode};
use tokio::sync::mpsc;

const SESSION: &str = "HostedAgent";

fn store(fake: &Fake) -> PathBuf {
    fake.root().join("session-host.json")
}

fn spec(fake: &Fake) -> SpawnSpec {
    let mut spec = SpawnSpec::blank(SESSION);
    spec.cwd = Some(fake.root().to_string_lossy().into_owned());
    spec.env = BTreeMap::from([
        ("RAVEN_AGENT".to_owned(), SESSION.to_owned()),
        ("OVERLORD_KEY".to_owned(), "/test".to_owned()),
        ("OVERLORD_PROFILE".to_owned(), "worker".to_owned()),
    ]);
    spec.label = Some("hosted agent".to_owned());
    spec
}

/// The hosting's log lines as they come.
#[derive(Debug)]
struct Lines {
    rx: mpsc::UnboundedReceiver<String>,
    seen: Vec<String>,
}

impl Lines {
    fn new() -> (LogFn, Lines) {
        let (tx, rx) = mpsc::unbounded_channel();
        let log: LogFn = Arc::new(move |line: &str| {
            let _ = tx.send(line.to_owned());
        });
        (log, Lines { rx, seen: Vec::new() })
    }

    /// The next line containing `what`.
    async fn until(&mut self, what: &str) -> String {
        loop {
            let Some(line) = self.rx.recv().await else {
                panic!("the log ended before {what:?}: {:?}", self.seen);
            };
            self.seen.push(line.clone());
            if line.contains(what) {
                return line;
            }
        }
    }
}

fn options(fake: &Fake, clock: &FakeClock, asks: Option<Arc<dyn AskSink>>, log: LogFn) -> HostingOptions {
    HostingOptions {
        store: store(fake),
        env: fake.env.clone(),
        clock: Arc::new(clock.clone()),
        asks,
        log,
    }
}

/// overlordd's boot over the fake's store: loaded, then resumed.
async fn boot_with(fake: &Fake, clock: &FakeClock, asks: Option<Arc<dyn AskSink>>) -> (Hosting, Lines) {
    let (log, lines) = Lines::new();
    let hosting = Hosting::load(options(fake, clock, asks, log))
        .await
        .unwrap();
    hosting.resume();
    (hosting, lines)
}

async fn boot(fake: &Fake, clock: &FakeClock) -> (Hosting, Lines) {
    boot_with(fake, clock, None).await
}

/// Until `session` reads ready (its handshake done): its status.
async fn until_ready(rpc: &dyn Backend, session: &str) -> SessionStatus {
    let mut last = None;
    for _ in 0..600 {
        let status = rpc.status(session).await.unwrap().status;
        if let Some(ready) = status.as_ref().filter(|s| s.ready) {
            return ready.clone();
        }
        last = status;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{session} never got ready: {last:?}");
}

fn alive(pid: u32) -> bool {
    let pid = rustix::process::Pid::from_raw(i32::try_from(pid).unwrap()).unwrap();
    rustix::process::test_kill_process(pid).is_ok()
}

fn stored(fake: &Fake) -> BTreeMap<String, StoredEntry> {
    let (log, _) = Lines::new();
    read_store(&store(fake), &log)
}

/// The argument after `flag` in `argv`.
fn after<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    let at = argv.iter().position(|a| a == flag)?;
    argv.get(at + 1).map(String::as_str)
}

fn kind(frame: &WatchFrame) -> String {
    match frame {
        WatchFrame::Hello { .. } => "hello".to_owned(),
        WatchFrame::Event { event, .. } => event["type"].as_str().unwrap_or("?").to_owned(),
        WatchFrame::Reset { .. } => "reset".to_owned(),
    }
}

/// The stream's frames up to and including the first of type `what`.
async fn until_kind(stream: &mut WatchStream, what: &str) -> Vec<WatchFrame> {
    let mut frames = Vec::new();
    loop {
        let frame = stream.next().await.expect("the stream ended first");
        let done = kind(&frame) == what;
        frames.push(frame);
        if done {
            return frames;
        }
    }
}

/// A turn holding its one tool call until `release` exists, played on each prompt, streamed without pauses.
fn held_turn(release: &Path) -> Script {
    let text = |text: &str| Block {
        kind: BlockKind::Text,
        text: text.to_owned(),
    };
    let mut args = Map::new();
    args.insert("command".to_owned(), json!("make"));
    let mut script = Script::new(vec![Turn {
        user: "build it".to_owned(),
        messages: vec![
            Assistant {
                blocks: vec![text("building")],
                tools: vec![Tool {
                    name: "bash".to_owned(),
                    args,
                    result: "built".to_owned(),
                    image: None,
                    release: Some(release.to_path_buf()),
                }],
            },
            Assistant {
                blocks: vec![text("done")],
                tools: Vec::new(),
            },
        ],
    }]);
    script.on = On::Prompt;
    script.every_ms = 0;
    script.chunk = 64;
    script
}

/// `SESSION` homed, started, watched, prompted with the held turn, up to its call's `tool_execution_start` (the watch
/// dropped then): the call's id and that frame's cursor.
async fn mid_call(fake: &Fake, rpc: &dyn Backend) -> (String, WatchCursor) {
    rpc.home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    rpc.start(&spec(fake)).await.unwrap();
    let mut w = rpc.watch(SESSION, None).await.unwrap();
    rpc.prompt(SESSION, "build it", None, &[]).await.unwrap();
    let frames = until_kind(&mut w, "tool_execution_start").await;
    let Some(WatchFrame::Event { pid, seq, event }) = frames.last() else {
        panic!("{frames:?}");
    };
    let call = event["toolCallId"].as_str().unwrap().to_owned();
    (call, WatchCursor { pid: *pid, seq: *seq })
}

/// overlordd killed outright: its hosting booted on a runtime of its own, `SESSION` taken mid-call, then that runtime
/// dropped and the hosting with it, as a SIGKILL leaves them: the store's lock released, the child left running with
/// its stdin closed. The child's pid.
fn killed_mid_call(fake: &Fake, clock: &FakeClock) -> u32 {
    std::thread::scope(|s| {
        s.spawn(|| {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            let (hosting, pid) = rt.block_on(async {
                let (hosting, _) = boot(fake, clock).await;
                let (_, cursor) = mid_call(fake, hosting.rpc.as_ref()).await;
                (hosting, cursor.pid)
            });
            rt.shutdown_background();
            drop(hosting);
            pid
        })
        .join()
        .unwrap()
    })
}

// ── resumed after a kill, a SIGTERM, an upgrade ───────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_session_resumes_on_its_file_after_overlordd_is_killed_mid_turn_and_the_turn_continues() {
    let mut fake = Fake::new().with("FAKE_AGENT_INTERRUPTED", "1");
    let release = fake.release("never");
    fake.script(&held_turn(&release));
    let clock = FakeClock::new(T0);
    let killed = killed_mid_call(&fake, &clock);
    assert_eq!(stored(&fake)[SESSION].pid, Some(killed));
    let (hosting, mut lines) = boot(&fake, &clock).await;
    let resumed = until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_ne!(resumed.pid, Some(killed));
    assert_eq!(resumed.session.as_deref(), Some(fake.session_text().as_str()));
    assert_eq!(after(&resumed.argv, "--resume"), Some(fake.session_text().as_str()));
    lines
        .until(&format!("rpc: {SESSION} resumed its interrupted turn"))
        .await;
    hosting.close().await;
}

#[tokio::test]
async fn sigterm_stops_the_children_at_once_mid_call_keeping_them_and_the_next_boot_continues_the_turn() {
    let mut fake = Fake::new().with("FAKE_AGENT_INTERRUPTED", "1");
    let release = fake.release("never");
    fake.script(&held_turn(&release));
    let clock = FakeClock::new(T0);
    let (hosting, _) = boot(&fake, &clock).await;
    let (_, cursor) = mid_call(&fake, hosting.rpc.as_ref()).await;
    // The call never ends and the fake clock never moves: a stop that waited for the quiet point would never return.
    tokio::time::timeout(Duration::from_secs(20), hosting.close())
        .await
        .expect("the stop waited for the quiet point");
    let mode = std::fs::metadata(store(&fake)).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(
        stored(&fake)[SESSION].session.as_deref(),
        Some(fake.session_text().as_str())
    );
    drop(hosting);
    let (hosting, mut lines) = boot(&fake, &clock).await;
    let resumed = until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_ne!(resumed.pid, Some(cursor.pid));
    lines
        .until(&format!("rpc: {SESSION} resumed its interrupted turn"))
        .await;
    hosting.close().await;
}

#[tokio::test]
async fn an_upgrade_restart_waits_for_the_running_call_then_stops_the_child_and_the_next_boot_resumes_it() {
    let mut fake = Fake::new();
    let release = fake.release("release");
    fake.script(&held_turn(&release));
    let clock = FakeClock::new(T0);
    let (hosting, mut lines) = boot(&fake, &clock).await;
    let (_, cursor) = mid_call(&fake, hosting.rpc.as_ref()).await;
    let quiescing = tokio::spawn({
        let rpc = Arc::clone(&hosting.rpc);
        async move { rpc.quiesce(QUIET_BOUND).await }
    });
    lines
        .until("overlordd: an upgrade's restart: waiting for a quiet point (at most 900 s)")
        .await;
    clock.advance(Duration::from_mins(14));
    let status = hosting.rpc.status(SESSION).await.unwrap().status.unwrap();
    assert_eq!(status.pid, Some(cursor.pid));
    assert!(!quiescing.is_finished());
    std::fs::write(&release, "").unwrap();
    let quiet = quiescing.await.unwrap().unwrap();
    assert!(quiet.cut.is_empty(), "{quiet:?}");
    lines.until("overlordd: quiet after").await;
    assert!(
        !hosting
            .rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .is_some_and(|s| s.running)
    );
    let refused = hosting
        .rpc
        .start(&spec(&fake))
        .await
        .unwrap_err();
    assert!(refused.message().contains("overlordd is stopping its sessions to restart"), "{refused:?}");
    assert_eq!(
        stored(&fake)[SESSION].session.as_deref(),
        Some(fake.session_text().as_str())
    );
    hosting.close().await;
    drop(hosting);
    let (hosting, _) = boot(&fake, &clock).await;
    let resumed = until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_ne!(resumed.pid, Some(cursor.pid));
    assert_eq!(after(&resumed.argv, "--resume"), Some(fake.session_text().as_str()));
    hosting.close().await;
}

#[tokio::test]
async fn an_upgrade_restart_stops_anyway_at_15_min_of_fake_clock_naming_the_cut_call() {
    let mut fake = Fake::new();
    let release = fake.release("never");
    fake.script(&held_turn(&release));
    let clock = FakeClock::new(T0);
    let (hosting, mut lines) = boot(&fake, &clock).await;
    let (call, _) = mid_call(&fake, hosting.rpc.as_ref()).await;
    let quiescing = tokio::spawn({
        let rpc = Arc::clone(&hosting.rpc);
        async move { rpc.quiesce(QUIET_BOUND).await }
    });
    lines.until("overlordd: an upgrade's restart: waiting").await;
    clock.advance(QUIET_BOUND);
    let quiet = quiescing.await.unwrap().unwrap();
    assert_eq!(quiet.cut, [(SESSION.to_owned(), call.clone())]);
    assert_eq!(quiet.waited, QUIET_BOUND);
    lines
        .until(&format!(
            "overlordd: no quiet point after 900.0 s: stopping the sessions anyway, cutting 1 call(s): {SESSION} {call}"
        ))
        .await;
    assert!(stored(&fake).contains_key(SESSION));
    hosting.close().await;
}

#[tokio::test]
async fn an_upgrade_stop_no_restart_followed_lapses_after_its_grace_so_overlordd_exits_and_resumes() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (hosting, _) = boot(&fake, &clock).await;
    let hosting = Arc::new(hosting);
    let lapsed = tokio::spawn({
        let hosting = Arc::clone(&hosting);
        async move { hosting.quiesce_lapsed().await }
    });
    // No quiesce yet: the grace does not run, however far the clock moves.
    clock.advance(QUIESCE_GRACE * 2);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!lapsed.is_finished());
    let before = clock.sleepers();
    hosting.rpc.quiesce(QUIET_BOUND).await.unwrap();
    for _ in 0..200 {
        if clock.sleepers() > before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    clock.advance(QUIESCE_GRACE - Duration::from_secs(1));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!lapsed.is_finished());
    clock.advance(Duration::from_secs(1));
    tokio::time::timeout(Duration::from_secs(5), lapsed)
        .await
        .expect("the lapse never came")
        .unwrap();
    hosting.close().await;
}

// ── boot ───────────────────────────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn adopts_the_previous_releases_store_reaping_its_orphan_and_dropping_its_forms() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    // The orphan: an rpc agent still holding the session, its stdin kept open, as a SIGKILLed session host leaves one.
    let mut orphan = tokio::process::Command::new(fake_agent::binary())
        .args(["--mode", "rpc-ui", "--no-ui"])
        .env_clear()
        .envs(fake.env.vars())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let orphan_pid = orphan.id().unwrap();
    let _stdin = orphan.stdin.take().unwrap();
    let ended = tokio::spawn(async move { orphan.wait().await.unwrap() });
    // The previous release's `session-host.json`, as its session host wrote it (store v2, protocol 6).
    let entry = json!({
        "label": "hosted agent",
        "pid": orphan_pid,
        "session": fake.session_text(),
        "spec": serde_json::to_value(spec(&fake)).unwrap(),
    });
    std::fs::write(
        store(&fake),
        json!({ "sessions": { SESSION: entry }, "version": 2 }).to_string(),
    )
    .unwrap();
    let (asks, _raised) = Asks::new(AskAnswer::Keep);
    let (hosting, _) = boot_with(&fake, &clock, Some(Arc::clone(&asks) as Arc<dyn AskSink>)).await;
    let end = ended.await.unwrap();
    assert!(end.signal() == Some(15) || end.code() == Some(143), "{end:?}");
    assert_eq!(*asks.gone.lock().unwrap(), [None]);
    let resumed = until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_ne!(resumed.pid, Some(orphan_pid));
    assert_eq!(resumed.session.as_deref(), Some(fake.session_text().as_str()));
    assert_eq!(from_mode(&resumed.argv)[..2], ["--mode", "rpc-ui"]);
    hosting.close().await;
}

#[tokio::test]
async fn loading_relaunches_nothing_until_resume() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (first, _) = boot(&fake, &clock).await;
    first
        .rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    first.rpc.start(&spec(&fake)).await.unwrap();
    first.close().await;
    drop(first);
    assert_eq!(argvs(&fake).len(), 1);
    let (log, _lines) = Lines::new();
    let hosting = Hosting::load(options(&fake, &clock, None, log))
        .await
        .unwrap();
    assert_eq!(argvs(&fake).len(), 1);
    assert!(
        !hosting
            .rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .is_some_and(|s| s.running)
    );
    hosting.resume();
    until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_eq!(argvs(&fake).len(), 2);
    hosting.close().await;
}

#[tokio::test]
async fn a_second_overlordd_on_the_same_state_dir_is_refused_before_it_reaps_anything() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (first, _) = boot(&fake, &clock).await;
    first
        .rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    first.rpc.start(&spec(&fake)).await.unwrap();
    let pid = until_ready(first.rpc.as_ref(), SESSION).await.pid.unwrap();
    let (log, _lines) = Lines::new();
    let refused = Hosting::load(options(&fake, &clock, None, log))
        .await
        .unwrap_err();
    assert!(
        refused
            .message()
            .starts_with(&format!("another overlordd hosts the sessions of {}", store(&fake).display())),
        "{refused:?}"
    );
    assert!(alive(pid));
    assert_eq!(until_ready(first.rpc.as_ref(), SESSION).await.pid, Some(pid));
    first.close().await;
}
```

  Then port these tests from `rpc_session_host.rs` (as on the base branch) into `rpc_hosting.rs`, under the `// ── boot`
  heading, with the helpers above, by these substitutions only: `start_host(&fake, &clock).await` →
  `boot(&fake, &clock).await` (bind `(host, _)`); `boot_daemon(&fake, &clock).await` and `Client::new(socket(&fake))` →
  the booted `host.rpc` (`host.rpc.as_ref()` where a `&dyn Backend` is taken); `stop_host(host).await` →
  `host.close().await; drop(host);`; `until_all_ready(&fake, &[X]).await` → `until_ready(host.rpc.as_ref(), X).await;`;
  `status(x)` → `x.status(SESSION).await.unwrap().status.unwrap()`; `root(&fake)` →
  `fake.root().to_string_lossy().into_owned()` (`spec(&fake)` is unchanged: the file's own one-argument `spec`):
  - `resumes_a_session_on_the_model_it_was_switched_to_not_the_one_it_started_on`
  - `fresh_session_over_the_socket` → named `fresh_session_moves_a_settled_session_to_a_fresh_one`
  - `forgets_a_session_stopped_explicitly_the_next_session_host_does_not_resume_it` → `…_the_next_boot_does_not_resume_it`
  - `keeps_a_home_never_started_as_a_home_the_next_session_host_starts_no_agent_for_it` → `…_the_next_boot_starts_no_agent_for_it`
  - `starts_with_no_session_from_a_corrupt_store_and_does_not_crash`
  - `overlordd_hosting_keeps_a_mains_form_for_loup_to_answer` (with `Hosting::load(HostingOptions::for_daemon(&fake.env, state_db(&fake)).unwrap()).await.unwrap()` then `.resume()`, and its `state_db` helper)
  - `fresh_session_is_refused_with_no_new_session_sent_when_unsettled_or_with_no_child`
  - `a_veto_keeps_the_session`
  - `the_kept_spec_carries_the_sessions_names_its_token_and_ravens_address_never_another_secret`

  Not ported (what they test is gone): `keeps_a_bound_rpc_session_through_an_overlordd_restart_same_pid_same_session`,
  `resumes_its_sessions_after_its_own_restart_…` (replaced by the kill and SIGTERM tests above),
  `stops_the_child_a_killed_session_host_left_behind_…` (replaced by the adoption tests),
  `falls_back_to_overlordd_hosting_…`, `neither_overlordd_nor_a_session_host_serves_a_socket_…`,
  `refuses_a_session_host_while_overlordd_hosts_…`, `never_takes_the_children_over_…`,
  `a_daemon_restart_mid_turn_keeps_the_child_and_replays_what_it_missed`, `restart_waits_…` and `restart_proceeds_…`
  (replaced by the two upgrade tests), `restart_is_refused_on_a_daemon_hosted_socket`,
  `the_old_session_host_store_is_converted_once_into_sessions` (Task 8 removes the conversion).

  And append to `tests/it/daemon.rs` (imports added: `std::io::BufRead as _`, `std::sync::mpsc`,
  `overlord_testkit::fake_agent`, `serde_json::json`) the boot order through the real binary, which no in-process test
  can show (`serve` is private and binds a real port):

```rust
/// A stored session is relaunched only once the API listens: omp connects to `/api/mcp` once, at its start.
#[test]
fn relaunches_the_stored_sessions_only_once_its_api_listens() {
    let world = World::new();
    let session = world.root().join("Ann.jsonl");
    std::fs::write(&session, "").unwrap();
    let spec = json!({
        "session": "Ann", "cwd": world.root(), "env": {}, "label": "Ann", "model": null, "restore": null,
        "appendSystemPrompt": [],
    });
    std::fs::create_dir_all(world.state_dir()).unwrap();
    std::fs::write(
        world.state_dir().join("session-host.json"),
        json!({ "version": 2, "sessions": { "Ann": { "label": "Ann", "pid": null, "session": session, "spec": spec } } })
            .to_string(),
    )
    .unwrap();
    let port = free_port();
    let mut child = daemon(&world, port)
        .env("OVERLORD_OMP", fake_agent::binary())
        .env("OVERLORD_EXE_BIN", fake_agent::binary())
        .env("OVERLORD_AGENT_DIR", world.root().join("agent"))
        .spawn()
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let stderr = child.stderr.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let mut seen = Vec::new();
    while !seen.iter().any(|l: &String| l.contains("overlordd: resuming Ann")) {
        let Ok(line) = rx.recv_timeout(Duration::from_secs(10)) else {
            panic!("no `overlordd: resuming Ann` within 10 s: {seen:#?}");
        };
        seen.push(line);
    }
    let bound = seen.iter().position(|l| l.contains("overlordd: api on http://"));
    let resumed = seen.iter().position(|l| l.contains("overlordd: resuming Ann"));
    assert!(bound.is_some() && bound < resumed, "{seen:#?}");
    assert!(stop(&mut child).success());
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run -p overlord --test it -E 'test(rpc_hosting::)'`
Expected: FAIL to compile: `no function or associated item named load found for struct Hosting`, `no field store on HostingOptions`.

- [ ] **Step 3: Rewrite `rpc/hosting.rs`**

```rust
//! overlordd's sessions' children: its own [`Supervisor`], kept in the store (`session-host.json`), one overlordd per
//! state dir. [`Hosting::load`] takes the store's lock, drops the forms the previous children raised, reads the store
//! and reaps the children a previous overlordd left running; [`Hosting::resume`] relaunches the stored sessions, once
//! the API listens (an omp child connects to `/api/mcp` once, at its start); [`Hosting::close`] stops every child at
//! once, keeping each for the next start. An upgrade's restart stops them at their quiet point first
//! ([`Supervisor::quiesce`], `POST /api/upgrade/quiesce`).

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::state::{StateDir, open_lock_file};
use overlord_core::{Clock, Env, Error, SystemClock};
use overlord_db::Db;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::backend::{AskSink, Backend};
use super::on_runtime::OnRuntime;
use super::supervisor::{LogFn, Supervisor, SupervisorOptions};
use crate::store::asks::StoreAsks;

/// How often a child whose restart delay elapsed is started again.
pub const TICK: Duration = Duration::from_millis(250);
/// How long [`Hosting::load`] retries a held store lock, and how often: a flock lives on the open file description, so
/// an overlordd that just ended keeps it alive through a child forked meanwhile until that child's `exec` closes it.
const CLAIM_PATIENCE: Duration = Duration::from_secs(1);
const CLAIM_STEP: Duration = Duration::from_millis(20);
/// How long overlordd waits, after an upgrade's stop ([`Supervisor::quiesce`]), for the restart that stop announced
/// (`overlord upgrade --apply` kickstarts the core job at once): past it, [`Hosting::quiesce_lapsed`] resolves and
/// overlordd exits by itself, so its supervisor starts it again and the boot resumes the sessions the stop left stopped.
pub const QUIESCE_GRACE: Duration = Duration::from_secs(120);
```

  The base's `hosting.rs` has no `agent_command` (the supervisor runs omp from `OVERLORD_OMP`); then:

```rust
/// What the hosting needs.
pub struct HostingOptions {
    /// The kept entries (`session-host.json`); its lock is `<store>.lock`.
    pub store: PathBuf,
    /// The environment every child starts from.
    pub env: Env,
    pub clock: Arc<dyn Clock>,
    /// Where the children's forms go; `None`: each is cancelled at once.
    pub asks: Option<Arc<dyn AskSink>>,
    pub log: LogFn,
}

impl std::fmt::Debug for HostingOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostingOptions")
            .field("store", &self.store)
            .field("clock", &self.clock)
            .field("asks", &self.asks)
            .finish_non_exhaustive()
    }
}

impl HostingOptions {
    /// overlordd's: the state dir's store, the system clock, an `info` event per log line, and
    /// the forms its children raise kept on `db` ([`StoreAsks`]).
    pub fn for_daemon(env: &Env, db: Db) -> Result<HostingOptions, Error> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        Ok(HostingOptions {
            store: StateDir::resolve(env)?.session_host_store(),
            env: env.clone(),
            clock: Arc::clone(&clock),
            asks: Some(Arc::new(StoreAsks::new(db, clock))),
            log: Arc::new(|line: &str| tracing::info!("{line}")),
        })
    }
}

/// overlordd's children, from its boot to its stop.
pub struct Hosting {
    /// Every op on overlordd's own runtime ([`OnRuntime`]): the API's, the passes', and the verbs', whose runtimes end
    /// with them.
    pub rpc: Arc<dyn Backend>,
    supervisor: Supervisor,
    clock: Arc<dyn Clock>,
    log: LogFn,
    /// The loaded sessions [`Hosting::resume`] relaunches.
    to_resume: Mutex<Vec<String>>,
    tick: Mutex<Option<JoinHandle<()>>>,
    /// Held while this overlordd runs; the kernel releases it when the process dies.
    _lock: File,
}

impl std::fmt::Debug for Hosting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hosting")
            .field("rpc", &self.rpc)
            .field("supervisor", &self.supervisor)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hosting {
    /// overlordd's boot, before its API binds: the store's lock (refused while another overlordd holds it, before
    /// anything is reaped), the previous children's forms dropped (`gone(None)`: a relaunched child does not hold its
    /// predecessor's forms), the store read and its orphans reaped. Nothing is relaunched yet.
    pub async fn load(opts: HostingOptions) -> Result<Hosting, Error> {
        let lock_file = claim_store(&opts.store).await?;
        if let Some(asks) = &opts.asks {
            asks.gone(None);
        }
        let supervisor = Supervisor::new(SupervisorOptions {
            env: opts.env,
            clock: Arc::clone(&opts.clock),
            store: Some(opts.store),
            asks: opts.asks,
            log: Arc::clone(&opts.log),
            on_exit: None,
        });
        let to_resume = supervisor.load_stored().await;
        let rpc: Arc<dyn Backend> = Arc::new(OnRuntime::new(
            Arc::new(supervisor.clone()),
            Handle::current(),
        ));
        Ok(Hosting {
            rpc,
            supervisor,
            clock: opts.clock,
            log: opts.log,
            to_resume: Mutex::new(to_resume),
            tick: Mutex::new(None),
            _lock: lock_file,
        })
    }

    /// Relaunch the loaded sessions on their session files (`--resume`; an interrupted turn continues) and start the
    /// restart tick. overlordd calls it once its API listens; a second call relaunches nothing.
    pub fn resume(&self) {
        let sessions = std::mem::take(&mut *lock(&self.to_resume));
        if !sessions.is_empty() {
            (self.log)(&format!("overlordd: resuming {}", sessions.join(", ")));
        }
        self.supervisor.resume(&sessions);
        let mut tick = lock(&self.tick);
        if tick.is_none() {
            *tick = Some(spawn_tick(
                self.supervisor.clone(),
                Arc::clone(&self.clock),
            ));
        }
    }

    /// overlordd stopping (SIGTERM, a failed start): every child stopped at once, each kept in the store for the next
    /// start. Again, it stops nothing more.
    pub async fn close(&self) {
        let tick = lock(&self.tick).take();
        if let Some(tick) = tick {
            tick.abort();
        }
        self.supervisor.shutdown().await;
    }

    /// Resolves [`QUIESCE_GRACE`] on the clock after an upgrade's stop completed ([`Supervisor::quiesced`]); never
    /// before one. overlordd's `serve` stops on it as on SIGTERM: an upgrade whose restart never came (the kickstart
    /// failed, `--apply` died) does not leave overlordd up with its sessions stopped and every start refused.
    pub async fn quiesce_lapsed(&self) {
        self.supervisor.quiesced().await;
        self.clock.sleep(QUIESCE_GRACE).await;
    }
}

/// Take `store`'s lock (`<store>.lock`), retried for [`CLAIM_PATIENCE`]; refused while another overlordd holds it.
async fn claim_store(store: &Path) -> Result<File, Error> {
    let mut path = store.as_os_str().to_owned();
    path.push(".lock");
    let path = PathBuf::from(path);
    let file = open_lock_file(&path)?;
    let deadline = std::time::Instant::now() + CLAIM_PATIENCE;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        if std::time::Instant::now() >= deadline {
            return Err(Error::refused(format!(
                "another overlordd hosts the sessions of {}: {} is held",
                store.display(),
                path.display()
            )));
        }
        tokio::time::sleep(CLAIM_STEP).await;
    }
}

/// The tick loop: every `TICK` on `clock`, a `tick()` of its own (one that hangs in a handshake never holds the next).
pub fn spawn_tick(supervisor: Supervisor, clock: Arc<dyn Clock>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            clock.sleep(TICK).await;
            let supervisor = supervisor.clone();
            tokio::spawn(async move { supervisor.tick().await });
        }
    })
}
```

  (`spawn_tick` stays `pub` until Task 8 deletes `host_main.rs`, its other caller: `rpc/host_main.rs:19` imports
  `super::hosting::spawn_tick` and still compiles.) `SupervisorOptions.store`'s doc (`rpc/supervisor/mod.rs:72-74`)
  becomes "The file the entries are kept in: every change is written there, and `load_stored` + `resume` start them
  again after a restart. `None`: nothing is kept (the supervisor tests)."

- [ ] **Step 4: Rewire `daemon/mod.rs`.** Imports: replace `use crate::rpc::client::Client;` and
  `use crate::rpc::hosting::{HostingOptions, daemon_hosting};` with `use crate::rpc::hosting::{Hosting, HostingOptions};`.
  Module doc lines 5-7 become: "An API that cannot bind ends the daemon non-zero, so its supervisor starts it again,
  where a daemon without its API would run on and look healthy to launchd. SIGTERM or SIGINT stops the sessions'
  children at once (kept for the next start), then the loops once they end their pass, waiting at most
  [`LOOP_GRACE`]." Replace `serve` (base `:410-549`) with the function below. It keeps every step of the base's
  `serve` (the scheduler, `startup.run`, `repair_provider_models`, the API db, `compose::parts`, the `jobs` pass, the
  pin, `crate::omp::refresh_readiness` before `/healthz` answers and its `READINESS_EVERY` loop, the compose, the
  listener, `take_back`); what changes is the hosting (loaded first, resumed after the bind, closed on every way out),
  the scheduler's `FireDeps.rpc`, and `open_swarm` (no `swarm.host` override: `Swarm::of` takes `rpc`, Task 4a):

```rust
/// One overlordd per state dir: load the sessions' store (a second overlordd ends here, before it reaps anything),
/// start the cron scheduler and reconcile it, run the start's schedules, compose the job tables (a mismatch is the
/// daemon's error), bind `OVERLORD_API_HOST`:`OVERLORD_API_PORT`, and only then relaunch the stored sessions: an omp
/// child connects to `/api/mcp` once, at its start, and the bound listener queues it until the API serves. Then run
/// every loop until `signal`, which stops the children at once; they stay in the store for the next start, as they do
/// when anything on the way fails.
async fn serve(
    env: Env,
    clock: Arc<dyn Clock>,
    startup: Startup,
    signal: impl Future<Output = ()> + Send,
) -> Result<(), Error> {
    let open_db: Arc<dyn Fn() -> Result<Db, Error> + Send + Sync> = {
        let env = env.clone();
        Arc::new(move || {
            let dir = StateDir::resolve(&env)?;
            Db::open(&overlord_db::path_in(dir.path()), &env)
        })
    };
    let dir = StateDir::resolve(&env)?;
    // Built before the children are loaded, so a failure leaves nothing to stop.
    let hooks: Arc<dyn Hooks> = Arc::new(HindsightHooks::of(&env)?);
    let hosting = Hosting::load(HostingOptions::for_daemon(&env, open_db()?)?).await?;
    let ran: Result<(), Error> = async {
        let rpc: Arc<dyn Backend> = Arc::clone(&hosting.rpc);
        // The scheduler's own handle, as TS's `start` connects one; a firing reads a role's state from its child.
        let scheduler = CronScheduler::new(
            shared(open_db()?),
            FireDeps {
                rpc: Arc::clone(&rpc),
                force: false,
                clock: Arc::clone(&clock),
            },
        );
        let jobs = reconcile(&open_db()?, &scheduler, clock.now())?;
        tracing::info!(
            "cron: scheduler up, {}",
            serde_json::json!({ "jobs": jobs })
        );
        startup.run(open_db.as_ref(), &env, clock.as_ref()).await;
        // Providers `models.yml` has without their models: probing them waits on the network, so not on the start.
        tokio::spawn({
            let env = env.clone();
            async move {
                crate::api::setup::repair_provider_models(&env).await;
            }
        });
        // The API's own connection; without it there is no API.
        let db = match open_db() {
            Ok(db) => Some(db),
            Err(e) => {
                tracing::info!("overlordd: api db not open: {e}");
                None
            }
        };
        let open_swarm: OpenSwarm = {
            let (open_db, env, clock, rpc, hooks) = (
                Arc::clone(&open_db),
                env.clone(),
                Arc::clone(&clock),
                Arc::clone(&rpc),
                Arc::clone(&hooks),
            );
            Arc::new(move || {
                let mut swarm = Swarm::of(open_db()?, &env, Arc::clone(&clock), Arc::clone(&rpc))?;
                swarm.hooks = Arc::clone(&hooks);
                Ok(swarm)
            })
        };
        let rt = Runtime {
            env: env.clone(),
            clock: Arc::clone(&clock),
            rpc,
            open_db: Arc::clone(&open_db),
            open_swarm,
            hooks,
        };
        let mut parts = compose::parts(&rt);
        // 11's `jobs` pass, from every seed the layers gave.
        parts.passes.set(
            PassName::Jobs,
            Box::new(JobsPass::new(parts.seeds.clone(), None)),
        );
        let tables = std::mem::take(&mut parts.tables);
        let commit = read_pin(&version_file(&env)).commit;
        // Whether omp can run sessions, known before `/healthz` answers (an upgrade landing on a Mac without a usable
        // omp must not see its commit there), then again every minute, so installing omp heals it without a restart.
        crate::omp::refresh_readiness(&env).await;
        tokio::spawn({
            let (env, clock) = (env.clone(), Arc::clone(&clock));
            async move {
                loop {
                    clock.sleep(crate::omp::READINESS_EVERY).await;
                    crate::omp::refresh_readiness(&env).await;
                }
            }
        });
        // The API both UIs read and act through: one that cannot bind or build ends overlordd non-zero, so its
        // supervisor starts it again, where an overlordd without its API would run on and look healthy to launchd.
        let started = match JobTables::compose(tables) {
            Ok(tables) => match &db {
                Some(_) => match listen(&env).await {
                    Ok(listener) => {
                        api_router(&rt, commit.as_deref(), parts.footprint_running.clone())
                            .map(|router| (tables, Some(listener), router))
                    }
                    Err(e) => Err(e),
                },
                // No API without its db: the router is never served.
                None => Ok((tables, None, axum::Router::new())),
            },
            Err(e) => Err(e),
        }
        .and_then(|(tables, api, router)| {
            compose_loops(&rt, parts, tables, &scheduler, dir.path())
                .map(|built| (built, api, router))
        });
        let ((daemon, consumers, gates), api, router) = started?;
        // The API port is bound: no other overlordd runs on this host, so what its consumers held is the dead run's.
        if let (Some(db), Some(_)) = (&db, &api) {
            restart::take_back(db, dir.path(), &hostname(), clock.now());
        }
        // Bound, and only now: a relaunched omp child reaches `/api/mcp` at its start.
        hosting.resume();
        tracing::info!("overlordd: up, {consumers} consumers, {gates} gate consumers");
        // The signal stops the children at once, before the loops end their pass; so does an upgrade's stop that no
        // restart followed within `QUIESCE_GRACE`: overlordd then exits by itself and its supervisor starts it again.
        let stop = async {
            tokio::select! {
                () = signal => {}
                () = hosting.quiesce_lapsed() => tracing::info!(
                    "overlordd: no restart came within {} s of an upgrade's stop: exiting, so the next start resumes the sessions",
                    crate::rpc::hosting::QUIESCE_GRACE.as_secs()
                ),
            }
            hosting.close().await;
        };
        let ran = daemon.run(api, router, stop).await;
        drop(db);
        ran
    }
    .await;
    hosting.close().await;
    tracing::info!("overlordd: stopped");
    ran
}
```

  `daemon/compose.rs:37-39`'s doc: "What every plug-in sees: the daemon's env and clock, the session host's verbs
  (`Hosting.rpc`: overlordd's own supervisor, on its runtime), a fresh db handle per call, a `Swarm` over one (its
  `host` on `rpc`), and the Hindsight hooks (…)".

- [ ] **Step 5: Delete `tests/it/rpc_session_host.rs`** (its kept cases now live in `rpc_hosting.rs`).

- [ ] **Step 6: Run the tests**

Run: `cargo nextest run -p overlord --test it -E 'test(rpc_hosting::) | test(daemon::) | test(daemon_loops::) | test(api_server::)'`
Expected: PASS. Then `cargo nextest run -p overlord` for the whole crate: PASS.

- [ ] **Step 7: Commit**

```bash
git add -A crates/overlord
git commit -m "feat(daemon): overlordd hosts every session's child, kept in its store and relaunched once its API listens"
```

### Task 8: Remove the session-host process, its socket and the legacy store conversion

**Files:**
- Delete: `crates/overlord/src/rpc/host_main.rs`, `crates/overlord/src/rpc/server.rs`, `crates/overlord/src/rpc/client.rs`,
  `crates/overlord/tests/it/session_host_cli.rs`, `crates/overlord/tests/it/rpc_socket.rs`,
  `crates/overlord-testkit/goldens/cli/session-host-ping/`, `crates/overlord-testkit/goldens/cli/session-host-ping-none/`
- Modify: `crates/overlord/src/rpc/mod.rs`, `rpc/protocol.rs`, `rpc/frames.rs`, `rpc/watch.rs` (test at `:504-524`),
  `rpc/hosting.rs` (`spawn_tick` private), `rpc/supervisor/mod.rs` (docs `:1-2`, `:45`, `:104`),
  `rpc/supervisor/store.rs` (`:1-3`, `:12`, `:18-28`, `:60-130`, `:154-270`, `:305-311` doc)
- Modify: `crates/overlord/src/cli/mod.rs:816,891-919`, `cli/tree.rs:63-67`, `cli/access.rs:32`
- Modify: `crates/overlord/src/daemon/mod.rs:336-339,553-565` (`rewrite_session_prompts`)
- Modify: `crates/overlord-core/src/state.rs:74-90,120-132,362,502`, `crates/overlord/src/upgrade/run.rs:18,776-782`
- Modify: `crates/overlord/tests/it/rpc_watch.rs:1-5,307-end`, `crates/overlord/tests/it/main.rs`
- Modify: `crates/overlord-testkit/goldens/scenarios.toml:23-26` (the `session_host` key's doc), `:105-112`, goldens
  `cli/help/overlord/stdout`,
  `cli/usage-no-verb/stderr` (re-blessed)
- Modify: `crates/overlord-testkit/src/bench/mod.rs:58-68,345-395`
- Modify: `web/src/features/setup/ModelPart.tsx:23,35-36,434-465`, `web/src/features/setup/Detail.tsx`,
  `web/src/features/setup/SetupPage.stories.tsx:79-85`

**Interfaces:**
- Consumes: everything of Tasks 1–7 (nothing calls the socket any more).
- Produces: `crate::rpc` re-exports `AskReply, Foreground, ImageContent, SessionStatus, SpawnSpec,
  StatusReply, StreamingBehavior` (no `Client`, `host_at`, `HostOwner`, `PROTOCOL`); no `overlord session-host` verb;
  `StateDir::session_host_socket()` and `AGENT_HOST_V2_STORE` gone; `SESSION_HOST_SOCKET` stays in `SECRET_FILES`.

- [ ] **Step 1: The tests that change first.** In `rpc/protocol.rs`'s test module delete `every_request`,
  `every_request_round_trips_through_its_wire_form`, `names_the_session_of_the_ops_that_have_one`,
  `refuses_an_unknown_op_and_a_missing_field`, `prompt_with`, `refuses_images_beyond_the_cap_or_outside_agents_shape`,
  `a_prompt_without_behavior_or_images_carries_neither_key`, `reads_a_hello_and_names_its_owner`,
  `replies_are_ok_or_error_and_nothing_else` (keep `image()`, `a_status_without_cwd_reads_as_no_home`,
  `reads_an_ask_reply_of_either_shape_and_refuses_other_values`, `an_image_serialises_as_agents_image_content`,
  `a_blank_spec_names_only_the_session`); replace `a_spec_still_carrying_a_runtime_parses_and_the_key_is_ignored`
  (it reads through the deleted `spec` field parser) with the store's serde reading, and add the image and behaviour
  cases the deleted ones carried:

```rust
    #[test]
    fn a_spec_still_carrying_a_runtime_parses_and_the_key_is_ignored() {
        let mut v = serde_json::to_value(SpawnSpec::blank("Ann")).unwrap();
        v["runtime"] = json!("native");
        assert_eq!(
            serde_json::from_value::<SpawnSpec>(v).unwrap(),
            SpawnSpec::blank("Ann")
        );
    }

    #[test]
    fn an_image_is_the_agents_shape_and_nothing_else() {
        let ok = json!({ "type": "image", "data": "aGk=", "mimeType": "image/png" });
        assert_eq!(ImageContent::parse(ok).unwrap(), image());
        for bad in [
            json!({ "type": "image", "data": "aGk=", "mimeType": "image/bmp" }),
            json!({ "type": "image", "data": "", "mimeType": "image/png" }),
            json!({ "type": "image", "data": "aGk=", "mimeType": "image/png", "x": 1 }),
            json!({ "type": "text", "data": "aGk=", "mimeType": "image/png" }),
            json!({ "data": "aGk=", "mimeType": "image/png" }),
        ] {
            assert!(ImageContent::parse(bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(
            serde_json::to_value(StreamingBehavior::FollowUp).unwrap(),
            json!("followUp")
        );
    }
```

  Delete `rpc/watch.rs`'s `a_replay_of_the_whole_ring_fits_the_session_hosts_outbox` (the outbox was the socket's).
  Delete `tests/it/session_host_cli.rs` and `tests/it/rpc_socket.rs` and their `mod` lines in `tests/it/main.rs`. In
  `tests/it/rpc_watch.rs` delete from the `// ── watching over the session-host socket` comment (`:307`) to the end of
  the file, and end the module doc after "…`watch.rs`'s unit tests.)" (drop "the socket cases come with the
  session-host socket"). In `crates/overlord-testkit/goldens/scenarios.toml` delete the `session-host-ping-none` and
  `session-host-ping` scenarios (`:105-112`) and their two golden directories, and make the `session_host` key's doc
  (`:23-26`) "(optional) the session host a case's verbs act on, in memory (`verb_support::host`, Task 4b): it answers
  `foreground` for each entry it names …" (rest of the sentence unchanged).

- [ ] **Step 2: Remove the code.**
  - Delete `rpc/host_main.rs`, `rpc/server.rs`, `rpc/client.rs`. `rpc/mod.rs` becomes:

```rust
//! `src/rpc/*`: overlordd's sessions' children. One contained `omp --mode rpc-ui` child per session ([`supervisor`])
//! that overlordd hosts ([`hosting`]), reached through [`Backend`] ([`on_runtime`] pins it to overlordd's runtime;
//! [`fake`] is the in-memory one the tests use).

pub use backend::{Ask, AskSink, Backend, BoxFuture, WatchStream};
pub use protocol::{
    AskReply, Foreground, ImageContent, SessionStatus, SpawnSpec, StatusReply,
    StreamingBehavior,
};
pub use supervisor::{LogFn, Supervisor, SupervisorOptions};
pub use watch::{WatchCursor, WatchFrame};

pub mod agent_commands;
pub mod backend;
pub mod busy;
pub mod fake;
pub mod frames;
pub mod hosting;
pub mod live;
pub mod on_runtime;
pub mod protocol;
pub mod supervisor;
pub mod watch;
```

  - `rpc/protocol.rs`: delete `PROTOCOL`, `HostOwner` (and its impls), `Hello`, `MAX_IMAGES`, `enum Request` and
    `type Fields`, `take`, `string`, `nullable_string`, `pid`, `images`, `behavior`, `spec`, `cursor`, `impl Request`,
    `images_json`, `ok_reply`, `err_reply`, `parse_reply`; the module doc becomes "The types of the session host's ops
    ([`super::Backend`]) and of its store: what a child is started with and what overlordd knows of it, and the shapes
    the agent's rpc-ui takes for a prompt's images and a form's answer." Remove the imports the compiler then reports
    unused (`cargo clippy` runs with `-D warnings`).
  - `rpc/frames.rs`: delete `REPLY_MAX`; module doc "The cap on a line read from an omp child's stdout (through
    [`overlord_core::lines::LineReader`]), in bytes." and `FRAME_MAX`'s doc "The longest line read from a child's
    stdout or stderr."
  - `rpc/hosting.rs`: `pub fn spawn_tick` → `fn spawn_tick`.
  - `rpc/supervisor/store.rs`: delete `OLD_STORE_VERSION`, `OldEntry`, `OldSpec`, `OldStoreIn`, `OLD_LEAD_LABEL`,
    `MAIN_LABEL`, `convert_old_store`, `profile_of_role`, `convert_entries`, and in `read_store` the four lines before
    `let text = …` (`let old = …` and its `if`); `read_store`'s doc ends after "never a crash loop."; the module doc
    becomes "The supervisor's file side: the store (`session-host.json`: `readStore` and the write `persist` does),
    the orphan check (`orphanAlive`, `ProcessReader`) and `exitedMidTurn`."; `orphan_alive`'s doc: "True when `pid`
    still runs an rpc agent (`rpc-ui` one of its arguments): a child a killed overlordd, or the previous release's
    session host, left behind; …" (rest unchanged). Drop the imports that only the conversion used
    (`AGENT_HOST_V2_STORE`, `Profile`, `COMMON_TEMPLATE`, `CommonFields`, `render_common`, `write_session_prompt`,
    `brief_dir`, `Vocabulary`, `brief_terms`, and `Runtime`/`Error` if unused).
  - `rpc/supervisor/mod.rs`: module doc lines 1-2 "One contained `omp --mode rpc-ui` child per session, spawned,
    handshaken, restarted, stopped, in overlordd."; `ORPHAN_TIMEOUT`'s doc (`:45`) "How long an orphan of a killed
    overlordd, or of the previous release's session host, gets after SIGTERM."
  - `cli/mod.rs`: delete `registry.set("session-host", Handler::async_fn(session_host))?;` and `fn session_host` with
    its doc; `cli/tree.rs`: delete the `("session-host", bare_verb(…))` entry (`:63-67`); `cli/access.rs`: delete
    `| "session-host"`.
  - `daemon/mod.rs`: delete `rewrite_session_prompts` and its call in `compose_loops`
    (`if let Err(e) = rewrite_session_prompts(…) { … }`), and the imports only it used (`session_prompt`, `ListOptions`,
    `sessions`, `workspace_keys`).
  - `overlord-core/src/state.rs`: delete `AGENT_HOST_V2_STORE` with its doc and `StateDir::session_host_socket()`;
    docs: `SESSION_HOST_SOCKET` "The socket the previous release's session host served, in the state dir: kept in
    [`SECRET_FILES`], so the guard still bars a session from a stale one."; `SESSION_HOST_STORE` "overlordd's kept
    sessions' children, in the state dir (the name the previous release's session host gave it)."; `SECRET_FILES`
    "(the previous release's session-host socket, the API token, the enroll token)"; `session_host_store()`
    "overlordd's kept entries (`{"sessions": …, "version": 2}`), 0600: what it resumes at its start." In its tests,
    `dir.session_host_socket()` (`:362`) → `dir.path().join(SESSION_HOST_SOCKET)` (import the constant) and delete the
    `session_host_socket` assertion at `:502`.
  - `upgrade/run.rs`: drop `AGENT_HOST_V2_STORE` from the import, the three lines removing
    `{AGENT_HOST_V2_STORE}.converted` in `commit_upgrade`, and ", and the release before sessions' converted agent-host
    store deleted: past this upgrade nothing can roll back to it" from its doc.
  - `overlord-testkit/src/bench/mod.rs`: delete `"session_host_rss_kb",` from `METRICS`, the `session_host` spawn
    block and its 500 ms probe, its `metrics.insert`, and `drop(session_host);`; `say("starting the daemon")`.
  - Web: in `ModelPart.tsx` delete `PING` and its doc, import only `TechnicalDetail` from `./Detail`, and make
    `HostDown`'s text "The service that runs {SESSIONS} on this Mac is not answering. It restarts on its own within a
    minute, and an upgrade restarts it too." with the `<Command command={PING} />` line removed; in `Detail.tsx` delete
    `Command` and the `useState` and `Button` imports; in `SetupPage.stories.tsx` the story doc "overlordd's sessions do
    not answer." and its detail `"overlordd's sessions did not answer"`.

- [ ] **Step 3: Re-bless the goldens the verb list changes**

Run: `just golden-bless usage-no-verb help`
Expected: `git diff --stat crates/overlord-testkit/goldens` shows only `cli/help/overlord/stdout` (the `session-host`
row gone) and `cli/usage-no-verb/stderr` (`session-host, ` gone from `[subcommands: …]`); the deleted scenario dirs.

- [ ] **Step 4: Prove nothing references what went**

Run: `rg -n 'session_host_socket|host_main|HostOwner|rpc::PROTOCOL|daemon_hosting|claim_socket|rpc::client|rpc::server|AGENT_HOST_V2|convert_old_store|rewrite_session_prompts|REPLY_MAX|session-host --ping|run_session_host' crates web/src web/e2e`
(`packaging` is Task 9's: `supervise.sh` still pings until then; a bare `\bPROTOCOL\b` would also hit
`mcp_bridge.rs`, which PR 2 removes, and `web/src/features/chat/navigator/entries.ts`.)
Expected: no output.

- [ ] **Step 5: Run the gates**

Run: `just check`, `cargo nextest run --workspace`, `just web-gate`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add -A crates web/src
git commit -m "refactor(rpc): remove overlord session-host, its socket protocol, server and client, and the legacy store conversion"
```

### Task 9: The core job supervises the daemon alone

**Files:**
- Modify: `packaging/macos/supervise.sh` (whole file), `packaging/macos/supervise.test.sh` (whole file)
- Modify: `packaging/macos/launchagents/io.spare-cycles.overlord.core.plist.in:3-10` (comment only)
- Unchanged on purpose: `crates/overlord/src/upgrade/testdata/core-{3.1.1,4.0.0}.plist.in` (frozen templates of past
  releases; `assert_same_templates` drops comments, so the comment edit is no template change for an upgrade)

**Interfaces:**
- Consumes: `overlord daemon` stops its children on SIGTERM (Task 7).
- Produces: functions `stamp`, `named_pid`, `supervise_daemon`, `stop_all`, `stop_stale`, `reap_last_job`; gone:
  `session_host_up`, `alert_main`, `give_up`, `idle_forever`, `supervise_session_host`, `watch_both`, `HOST_TAKEN`,
  `given_up`.

- [ ] **Step 1: Rewrite the test first** — `packaging/macos/supervise.test.sh`:

```bash
#!/bin/bash
# packaging/macos/supervise.sh's daemon supervision against a stub `overlord`: the daemon starts at once and again on
# each exit; a stop reaches the supervisor and the daemon by its pid file; a job start reaps what the last job left,
# the previous releases' session hosts included; a reused pid is never signalled.
# Run with macOS's /bin/bash (the one the core job runs), plain `bash` elsewhere:
# `/bin/bash packaging/macos/supervise.test.sh`.
set -euo pipefail

supervise=$(cd "$(dirname "$0")" && pwd)/supervise.sh
bash_bin=${BASH:-bash}
failures=0

# One case's world: a state dir, and a stub that appends "overlord $*" to $STUB_CALLS; `overlord daemon` exits at once.
setup() {
  root=$(mktemp -d)
  mkdir -p "$root/bin" "$root/state/logs"
  cat >"$root/bin/overlord" <<'STUB'
#!/bin/bash
echo "overlord $*" >>"$STUB_CALLS"
exit 0
STUB
  chmod +x "$root/bin/overlord"
  export STUB_CALLS=$root/calls PATH="$root/bin:$PATH" OVERLORD_STATE_DIR=$root/state OVERLORD_SUPERVISE_SOURCE_ONLY=1
  log=$root/state/logs
  : >"$STUB_CALLS"
}

# The script's functions.
load() {
  # shellcheck source=packaging/macos/supervise.sh
  source "$supervise"
}

# `$2…` in the background for `$1` seconds, then killed: macOS ships no `timeout`.
run_for() {
  local secs=$1 pid
  shift
  "$@" &
  pid=$!
  command sleep "$secs"
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
}

check() {
  if eval "$2"; then
    echo "ok   - $1"
  else
    echo "FAIL - $1"
    failures=$((failures + 1))
  fi
}

calls() {
  grep -c -- "$1" "$STUB_CALLS" || true
}

# A killed child of this shell stays a zombie until this shell reaps it, and `kill -0` still answers for a zombie.
# These stand-ins are started from a subshell that exits at once, so they are orphans: `kill -0` then says the truth.
# `spawn <secs> [name]`: a sleep whose command line reads `name` (`overlord daemon 300`), as ps shows the real ones.
spawn() { ( exec -a "${2:-sleep}" sleep "$1" >/dev/null 2>&1 & echo $! ); }
# The same, deaf to SIGTERM: a hung daemon. It prints its own pid: bash 5.3's `$!` for this job is not a pid.
spawn_deaf() {
  ( "$bash_bin" -c 'echo $$; exec >/dev/null 2>&1; trap "" TERM; exec -a "$0" sleep "$1"' "$2" "$1" & )
}

# A signal is delivered asynchronously: up to 2 s for every named pid to be gone.
gone() {
  local pid _
  for _ in $(seq 200); do
    for pid in "$@"; do
      kill -0 "$pid" 2>/dev/null && { command sleep 0.01; continue 2; }
    done
    return 0
  done
  return 1
}

# The daemon starts at once, and again after each exit, its pid file gone once it exited.
setup
run_for 1 "$bash_bin" -c 'source "$0"; sleep() { command sleep 0.05; }; supervise_daemon' "$supervise"
check "the daemon starts and starts again after it exits" '[ "$(calls "^overlord daemon$")" -ge 2 ]'
check "nothing but the daemon is started" '[ "$(grep -vc "^overlord daemon$" "$STUB_CALLS")" = 0 ]'

# Stopping the job: the supervisor, then the daemon named by its pid file.
setup
pid_supervisor=$(spawn 300)
pid_daemon=$(spawn 300 "overlord daemon")
echo "$pid_daemon" >"$log/daemon.pid"
(
  load
  stop_all "$pid_supervisor"
)
check "a stop kills the supervisor and the daemon" 'gone "$pid_supervisor" "$pid_daemon"'

# A stop whose pid file names a pid since reused: nothing but the supervisor is signalled.
setup
pid_supervisor=$(spawn 300)
reused_daemon=$(spawn 300)
echo "$reused_daemon" >"$log/daemon.pid"
(
  load
  stop_all "$pid_supervisor"
)
check "a stop never signals a reused pid" 'gone "$pid_supervisor" && kill -0 "$reused_daemon"'
kill "$reused_daemon" 2>/dev/null || true

# A job start: a daemon the last job left hung (deaf to SIGTERM, holding the port) is killed, the files go; so are the
# previous release's `overlord session-host`, the one before's `overlord agent-host`, and the TS runtime's `overlordd`.
setup
hung=$(spawn_deaf 300 "overlord daemon")
old_host=$(spawn 300 "overlord session-host")
old_agent_host=$(spawn 300 "overlord agent-host")
old_ts=$(spawn 300 overlordd)
echo "$hung" >"$log/daemon.pid"
echo "$old_host" >"$log/session-host.pid"
echo "$old_agent_host" >"$log/agent-host.pid"
echo "$old_ts" >"$log/overlordd.pid"
(
  load
  reap_last_job
) 2>/dev/null
check "a start stops the previous release's session host" 'gone "$old_host"'
check "a start stops the release before's agent host" 'gone "$old_agent_host"'
check "a start SIGKILLs a daemon that ignores SIGTERM" 'gone "$hung"'
check "a start stops a pre-cutover overlordd" 'gone "$old_ts"'
check "and removes the pid files" '[ ! -e "$log/daemon.pid" ] && [ ! -e "$log/session-host.pid" ] && [ ! -e "$log/agent-host.pid" ] && [ ! -e "$log/overlordd.pid" ]'
kill -9 "$hung" "$old_host" "$old_agent_host" "$old_ts" 2>/dev/null || true

# A job start whose pid file names a reused pid: the file goes, the pid is left alone.
setup
reused=$(spawn 300)
echo "$reused" >"$log/daemon.pid"
(
  load
  stop_stale "$log/daemon.pid" "overlord daemon"
)
check "a start never signals a reused pid" 'kill -0 "$reused" 2>/dev/null && [ ! -e "$log/daemon.pid" ]'
kill "$reused" 2>/dev/null || true

if [ "$failures" = 0 ]; then
  echo "all passed"
fi
exit "$failures"
```

- [ ] **Step 2: Run it against the old script**

Run: `/bin/bash packaging/macos/supervise.test.sh`
Expected: FAIL: "nothing but the daemon is started" (the old `supervise_daemon` asks `session-host --ping` first).

- [ ] **Step 3: Rewrite `packaging/macos/supervise.sh`**

```bash
#!/bin/bash
# The core LaunchAgent's one process (io.spare-cycles.overlord.core): `overlord daemon`, restarted here on each exit
# (1 s, doubling to 30 s, back to 1 s after a minute up). overlordd runs every session's child itself: its stop stops
# them, keeping them in its store, and its next start resumes them. The supervisor ending (it never does by itself)
# ends the job with 1, and launchd starts it again.
#
# Written for macOS's /bin/bash 3.2, which the plist runs: no `wait -n`, no `sleep infinity`.
#
# The job carries AbandonProcessGroup: launchd stopping it signals this script alone. This script stops the daemon
# itself (its pid file), which stops the sessions' children; a daemon killed outright leaves them running, and the next
# daemon's start reaps them before it resumes their sessions.
#
# `OVERLORD_SUPERVISE_SOURCE_ONLY=1` defines the functions below and returns, starting nothing: the shell test
# (packaging/macos/supervise.test.sh) drives them on stub commands.
set -euo pipefail

log=${OVERLORD_STATE_DIR:-$HOME/.local/state/overlord}/logs
mkdir -p "$log"

stamp() {
  date -u +%Y-%m-%dT%H:%M:%SZ
}

# The pid the file $1 names, when that process still runs a command naming $2 (`overlord daemon`, `session-host`):
# once the process is gone, its pid may belong to anything, which no signal here may reach. Fails otherwise.
named_pid() {
  local pid
  [ -s "$1" ] || return 1
  pid=$(cat "$1")
  case $(ps -o command= -p "$pid" 2>/dev/null) in
    *"$2"*) echo "$pid" ;;
    *) return 1 ;;
  esac
}

# `overlord daemon`, run again on each exit (1 s, doubling to 30 s, back to 1 s after a minute up), its pid on file so
# stopping the job can stop it.
supervise_daemon() {
  local delay=1 started now rc pid
  while :; do
    started=$(date +%s)
    rc=0
    overlord daemon >>"$log/daemon.log" 2>&1 &
    pid=$!
    echo "$pid" >"$log/daemon.pid"
    wait "$pid" || rc=$?
    rm -f "$log/daemon.pid"
    now=$(date +%s)
    echo "$(stamp) overlord-core: overlord daemon exited $rc" >>"$log/daemon.log"
    if [ $((now - started)) -ge 60 ]; then delay=1; fi
    sleep "$delay"
    delay=$((delay * 2 > 30 ? 30 : delay * 2))
  done
}

# The supervisor first, so it does not restart what it watched; then the daemon by its pid file. No wait: launchd gives
# the job a few seconds; the next start reaps what outlived it (`stop_stale`).
stop_all() {
  local pid
  kill "$@" 2>/dev/null || true
  if pid=$(named_pid "$log/daemon.pid" "overlord daemon"); then kill "$pid" 2>/dev/null || true; fi
}

# What an earlier job's pid file $1 names, still running $2 (a hung daemon would hold the API port, so the new one
# could not bind): SIGTERM, up to 10 s, then SIGKILL. The file goes either way.
stop_stale() {
  local pid _
  if pid=$(named_pid "$1" "$2"); then
    echo "$(stamp) overlord-core: $2 ($pid) outlived the last job; stopping it" >&2
    kill "$pid" 2>/dev/null || true
    for _ in $(seq 100); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$pid" 2>/dev/null; then
      echo "$(stamp) overlord-core: $2 ($pid) ignored SIGTERM for 10 s; SIGKILL" >&2
      kill -9 "$pid" 2>/dev/null || true
    fi
  fi
  rm -f "$1"
}

# What the last job left running, at a job start: its daemon. The previous release ran the sessions' children in
# `overlord session-host` (`session-host.pid`), the one before in `overlord agent-host` (`agent-host.pid`): the first
# job of a newer release stops one still running, so the daemon's start reaps its children and resumes their sessions.
# The TS runtime's daemon, from before the cutover: the first Rust job reaps one its last job left holding the port.
reap_last_job() {
  stop_stale "$log/agent-host.pid" agent-host
  stop_stale "$log/session-host.pid" session-host
  stop_stale "$log/daemon.pid" "overlord daemon"
  stop_stale "$log/overlordd.pid" overlordd
}

if [ "${OVERLORD_SUPERVISE_SOURCE_ONLY:-}" = 1 ]; then
  return 0
fi

reap_last_job
supervise_daemon &
daemon_supervisor=$!
# launchd's SIGTERM (a stop, `kickstart -k`): `wait` returns at once and bash runs the trap.
trap 'stop_all "$daemon_supervisor"; exit 0' TERM INT

wait "$daemon_supervisor" || true
echo "$(stamp) overlord-core: the daemon's supervisor exited; launchd restarts the job" >&2
stop_all "$daemon_supervisor"
exit 1
```

  The plist's comment (`io.spare-cycles.overlord.core.plist.in:3-10`) becomes:

```xml
<!--
  overlord's core LaunchAgent: packaging/macos/supervise.sh, which runs and restarts `overlord daemon`.
  Rendered and loaded by packaging/macos/install, which fills each placeholder.

  AbandonProcessGroup: a stop or a restart of this job must not SIGKILL the sessions' children overlordd started in its
  process group; supervise.sh stops overlordd, which stops them and keeps them for its next start
  (crates/overlord/src/rpc/hosting.rs).
-->
```

- [ ] **Step 4: Run the shell test and the template test**

Run: `/bin/bash packaging/macos/supervise.test.sh` and
`cargo nextest run -p overlord --lib upgrade::run`
Expected: `all passed`; the template tests PASS (a comment is no template change).

- [ ] **Step 5: Commit**

```bash
git add packaging/macos
git commit -m "refactor(packaging): the core job supervises overlord daemon alone"
```

### Task 10: README

**Files:**
- Modify: `README.md` (intro `:5-6`, install table `:44`, "Upgrade overlord" `:84-88`, "### omp" `:131-136`, "How the
  pieces talk" `:140-143`, "The session host" `:161-174`, "Restart" `:386-392`, "Develop and test" `:535`)
- Modify: `skills/workspace-create/SKILL.md:5,12`, `skills/workspace-restart/SKILL.md:6,12`,
  `skills/workspace-stop/SKILL.md:12` (they name the `overlord session-host` process, which is gone)

**Interfaces:**
- Consumes: the behaviour of Tasks 2–9.
- Produces: docs only.

- [ ] **Step 1: Edit the sections.**
  - Intro, the sentence "Each session is a child of overlord's session host:" → "Each session is a child of the
    daemon:" (the rest of the sentence unchanged).
  - Install table row `core`: "| `core` | `overlord daemon`, which runs every session's child, under
    `packaging/macos/supervise.sh` |".
  - "Upgrade overlord", the paragraph "The upgrade job runs `overlord upgrade --apply <X.Y.Z>` outside the core job. It
    downloads the release, checks it against its `SHA256SUMS`, installs `versions/X.Y.Z`, flips `current` and restarts
    the core job; …" → "…installs `versions/X.Y.Z`, asks the daemon to stop its sessions at their quiet point
    ([Sessions run under the daemon](#sessions-run-under-the-daemon)), flips `current` and restarts the core job; …"
    (rest unchanged).
  - "### omp": "…fails to start: the session host's log says why, and it retries after a back-off." → "…fails to
    start: the daemon's log says why, and it retries after a back-off."
  - "How the pieces talk", after its first paragraph add: "The daemon runs every session's agent itself and talks to
    it over the child's stdin and stdout (omp's `rpc-ui` mode)."
  - Replace the whole "### The session host" section (heading through its `Code:` line) with:

```markdown
### Sessions run under the daemon

`overlord daemon` runs every session's agent, the main session's included, as its own child: omp
(`omp --mode rpc-ui`). It keeps them in `$OVERLORD_STATE_DIR/session-host.json` (0600): each session's start
spec, the session file it runs and its last child's pid. One daemon hosts a state dir at a time
(`session-host.json.lock`); a second one refuses to start.

At its start the daemon reads that file, stops any child a previous daemon left running, drops the forms those children
raised, and, once its API listens, starts each session again on its session file (`--resume`): a turn the stop cut
continues. A daemon stop (launchd, `launchctl kickstart -k`, SIGTERM) stops the children at once, keeping them in the
file. An upgrade first asks the daemon to stop them at a quiet point (`POST /api/upgrade/quiesce`, its bearer token
alone): once no session runs a tool call, at most 15 minutes, after which the calls still running are cut. A daemon
that no restart reaches within 2 minutes of that stop exits by itself, so its supervisor starts it and the sessions
resume.

The core LaunchAgent's supervisor restarts `overlord daemon` on each exit (1 s, doubling to 30 s, back to 1 s after a
minute up).

Code: `src/rpc/hosting.rs`, `src/rpc/supervisor/`, `packaging/macos/supervise.sh`.
```

  - "Restart": "Each session with no running agent child in the session host is started there on the session the
    daemon recorded for it" → "Each session with no running child in the daemon is started on the session the daemon
    recorded for it"; "A running session is left alone, so after a daemon restart, which the session host survives,
    the pass changes nothing." → "A running session is left alone: one the daemon resumed from `session-host.json` at
    its start is not started twice."
  - "Develop and test", the `just test` row: "…then `packaging/macos/supervise.test.sh` (needs `jq`)" → "…then
    `packaging/macos/supervise.test.sh`" (the doorbell that used `jq` is gone).
  - The three workspace skills: `workspace-create` ":5 an rpc child of overlord's session host," → "an rpc child of
    overlord's daemon,", ":12 overlord's session host (`overlord session-host`, beside `overlord daemon`)," →
    "overlord's daemon (`overlord daemon`, which runs every session),"; `workspace-restart` ":6 child of overlord's
    session host," → "child of overlord's daemon," and ":11-12 overlord's session host (`overlord session-host`, beside
    `overlord daemon`)," → "overlord's daemon (`overlord daemon`),"; `workspace-stop` ":11-12 overlord's session host
    (`overlord session-host`, beside `overlord daemon`)." → "overlord's daemon (`overlord daemon`)." (Its `:35` "checks
    with the session host" names the role, which the daemon now plays: unchanged. The briefs' "rpc child of overlord's
    session host" in `crates/overlord/templates/*.md` is the same role word and stays: changing it re-blesses every
    brief golden.)

- [ ] **Step 2: Check no stale mention is left**

Run: `rg -n "session host|session-host" README.md skills/workspace-*/SKILL.md`
Expected: in README only `session-host.json` and `session-host.json.lock` in "Sessions run under the daemon"; in the
skills only `workspace-stop`'s `:35` role sentence.

- [ ] **Step 3: Commit**

```bash
git add README.md skills
git commit -m "docs: sessions run under the daemon; the session host is gone"
```

### Task 11: The pull request's gates

- [ ] **Step 1:** Run `just check` — Expected: PASS.
- [ ] **Step 2:** Run `just test` — Expected: PASS within `RS_TEST_BUDGET` (default 20 s wall locally, 180 in CI's
  `ci.yml` env; the build is not timed) (the Rust suite, `extension/`'s bun tests, `supervise.test.sh`). The new
  `rpc_hosting` tests run real `fake-agent` children (a second-overlordd test spends one 1 s lock retry; the lapse test
  runs on the fake clock) and `daemon::relaunches_the_stored_sessions_only_once_its_api_listens` boots the real binary
  (about as long as the file's other `/healthz` tests); nextest runs them in parallel. If the wall budget is exceeded,
  report the timing rather than raising the budget.
- [ ] **Step 3:** Run `just web-gate` — Expected: PASS.
- [ ] **Step 4:** Run `just test-omp` — Expected: PASS (real omp; the contained omp's tests do not touch the socket).
- [ ] **Step 5:** Run `just web-e2e` — Expected: PASS (the kit's sessions start over `POST /api/test/start`, on the
  debug build `stack.ts` builds).

## Self-review

- Spec section 1, bullet by bullet: daemon-hosted only, store always kept (Task 7, `HostingOptions.store`); `Backend`
  kept, fakes in memory (Tasks 1, 4b); kept-unchanged list untouched (watch ring, asks, backoff, dialect, agent
  commands); upgrade stop waits for the quiet point (Tasks 2, 5), any other stop does not (Task 2 `shutdown`, Task 7
  `close` on the signal); boot load/reap/`gone(None)`/resume/continue (Task 7 `Hosting::load` + `resume`, existing
  `continue_cut_turn`); old store adopted as is with its orphan reaped (Task 7 adoption tests); removals (Task 8, Task 9);
  `cron run` / `supervisor tickets` through REST (Task 4a; Deviation 2); `foreground` (supervisor unchanged; Task 4b
  goldens).
- Testing item 1: the hosting tests run on `fake-agent` as omp (`OVERLORD_OMP`, `support::Fake::new`); killed mid-turn
  resumes and continues (Task 7); upgrade waits, SIGTERM does not (Task 7); adoption with orphan, asks dropped,
  relaunched (Task 7); boot order through the real binary (Task 7, `daemon.rs`).
- Docs: README "How the pieces talk", "The session host" rewritten (Task 10).
- Type names used across tasks: `FakeHost::{new, of, down, rpc}`, `FakeRpc`, `OnRuntime::new`, `Backend::quiesce`,
  `Supervisor::{quiesce, quiesced, shutdown}`, `Quiet`, `Hosting::{load, resume, close, quiesce_lapsed}`,
  `QUIESCE_GRACE`, `HostingOptions { store, … }`,
  `Swarm::of(…, rpc)`, `Ctx::rpc`, `Invocation.rpc`, `ChildVerbs::of(env, rpc)`, `JobDeps.rpc`,
  `verb_support::{host, Hosted}`, `GoldenHost`, `quiesce_daemon`, `QuiesceFn`, `ApplyDeps.quiesce`,
  `schema::{UpgradeQuiesce, UpgradeQuiesceCutItem}`, `test_start::{routed, start}`.

## Open risks

- A quiesce that succeeded followed by no restart (failed kickstarts, a dead `--apply`, a failed flip) leaves overlordd
  up with its sessions stopped for `QUIESCE_GRACE` (2 min), after which it exits and its supervisor restarts it; today
  the same failure leaves them running.
- `OnRuntime` ops run to their end even when the caller gives up (a verb's timeout): a `start` the caller abandoned
  still starts.
- `restore` and `sync` now run on overlordd: a caller that ran them as local verbs with no daemon up now gets the
  client's "overlordd is not running" refusal.
- `POST /api/test/start` exists only in debug builds (`#[cfg(debug_assertions)]`), and there only under
  `OVERLORD_UNDER_TEST=1` with the bearer token; a `just web-fake` run with `OVERLORD_BIN` pointing at a release build
  fails at its first start.
- The bearer token is all `POST /api/upgrade/quiesce` asks for; PR 2 hands it to `overlord omp` (the user's TUI) as
  `OVERLORD_TOKEN`, so a process running under that TUI could stop the sessions too. It could already run every verb
  as overlordd with it.
- `just golden-bless usage-no-verb` rewrites the same `[subcommands: …]` line PRs 2 and 3 rewrite: whichever lands
  second re-blesses on rebase.
- `killed_mid_call` simulates a SIGKILL in-process (runtime dropped, child left running with its stdin closed); a real
  SIGKILL also closes the stdout pipe, which the simulation does too when the dropped tasks release it.

## Hardening decisions

Taken without the user (the conservative option consistent with the spec), each with what it chose between:

1. **Base branch.** The stack now sits on `origin/refactor/remove-native-agent` (native agent, runtime rows,
   `OVERLORD_AGENT_BIN`, `agent_command` gone; protocol 6). Options: keep the plan's native-runtime steps for PR 3 to
   remove, or drop them. Chosen: dropped; every `file:line` re-pointed at that branch; the hosting tests run once, on
   `fake-agent` as omp; `FakeHost`'s argv is the testkit fake's `omp --mode rpc-ui --no-ui`, so the CLI suites'
   `foreground` assertions stay as they are.
2. **The e2e kit's test-only start.** Options: (a) route it in every build behind `OVERLORD_UNDER_TEST=1` + bearer
   (as planned); (b) a cargo feature the kit builds with (`--features`), which `just test`'s plain nextest run would
   not compile, leaving the route's test unrun; (c) `#[cfg(debug_assertions)]`. Chosen (c), plus the env and bearer
   gates and a 64 KiB body cap: the kit already builds and runs the debug binary, the test profile has debug
   assertions so `just test` covers it, and no release build carries the route. No existing seam could replace it:
   the kit drives a separate `overlord daemon` process, and `ApiDeps.seams` are in-process only.
3. **Quiesce semantics on a failed restart.** Options: (a) quiesce only blocks new turns and leaves the children up
   (no stop, so a failed kickstart costs nothing; but the spec's upgrade stop "stops the children with SIGTERM and
   exits", and a later SIGTERM would cut turns started meanwhile); (b) quiesce stops the children and overlordd exits
   at once (its supervisor restarts it before the kickstart, a race that restarts twice); (c) quiesce stops the
   children, and overlordd exits by itself `QUIESCE_GRACE` = 120 s later unless the kickstart's SIGTERM came first.
   Chosen (c): the spec's stop, and every failure path between the stop and the restart heals within two minutes.
4. **Boot order test.** `daemon::serve` is private and binds a real port. Chosen: a black-box test in
   `tests/it/daemon.rs` over the real binary (seeded `session-host.json`, `fake-agent` as omp), asserting the log line
   `overlordd: api on http://…` precedes `overlordd: resuming Ann`; plus the in-process
   `loading_relaunches_nothing_until_resume`.
5. **Skills naming the removed process.** `skills/workspace-{create,restart,stop}/SKILL.md` tell agents the
   `overlord session-host` process runs beside the daemon. Chosen: rewritten in Task 10 (they are instructions agents
   act on). The briefs' role phrase "rpc child of overlord's session host" stays (a role name; changing it re-blesses
   every brief golden).
