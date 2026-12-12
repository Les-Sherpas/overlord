# Front change stream and Overlord.app launcher URL Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** Replace every polling `refetchInterval` of the web app with one SSE change stream (`GET /api/stream`) that
names the reads whose answer changed, and make Overlord.app open the overlordd URL of `~/.config/overlord/client.json`.

**Architecture:** overlordd gets a `ChangeHub` (`crates/overlord/src/api/stream.rs`): while at least one stream is open,
one tick task (1 s) takes a fingerprint of every topic's read (`crates/overlord/src/api/topics.rs`, the same functions
the polled handlers answer with, extracted in Task 1) for the host and for each workspace a stream watches, and
broadcasts the topics whose fingerprint moved; each `GET /api/stream?project=<key>` forwards its workspace's and the
host's topics as `changed` events and sends a `ping` event every 15 s. The web shell opens one `EventSource`
(`web/src/features/shell/useChangeStream.ts`), maps each topic to the React Query keys of the read it follows
(`web/src/features/shell/changes.ts`) and invalidates them; a reconnect invalidates all; the not-answering banner and
the footer's dot follow the stream's state. `packaging/macos/app/launcher.sh` reads `url` from the client file with
`plutil` and branches loopback/remote; `packaging/macos/app/launcher.test.sh` drives it on stubs from `just test`.

**Tech Stack:** Rust (axum 0.8 SSE, tokio `broadcast`/`mpsc`, utoipa), nextest; React 19, TanStack Query 5, vitest
(jsdom), Storybook; bash 3.2 (`/bin/bash`), macOS `plutil`.

**Spec:** `docs/specs/2026-12-04-overlordd-architecture-design.md`, section 5 ("The front") and Testing item 5.

**Base:** branch `feat/front-change-stream`, on PR 4 `feat/mimic-gateway` (#884) → PR 3 `feat/mcp-auth-omp` (#882) →
`main` at bc0a3f70. `main` already holds the native agent's removal (#877: one-shots through `omp -p`, the catalog from
`omp models --json`, `models.yml` written by `crate::models_file`), PR 1 (#878: overlordd hosts every omp in process,
the session host is gone) and PR 2 (#879), merge tickets in place of the merge queue (#876: no `GET /api/merge`, no
`web/src/features/merge/`), and scouts and triage without sessions (#883). Session status comes through the `Backend`
trait (`deps.rpc`). Every path, line number, symbol and quoted sentence below was checked against that worktree on
2026-12-05; what this plan takes from the base and PR 3–4 is listed under **Preconditions**.

## Global Constraints

- `GET /api/stream` (SSE), one per front, sends `changed` events naming topics, plus a heartbeat every 15 s
  (`api::events::HEARTBEAT`).
- Topics, exactly: `snapshot`, `sessions`, `todos`, `status:<session>`, `titles:<session>`, `processes`, `usage`,
  `upgrade`, `preflight`, `mcp-auth`, `mimic`. Per-session topics cover every session of the workspace. The spec's
  `merge` topic is gone with the merge queue it followed (Deviation 10).
- While at least one stream is open a 1 s tick computes the fingerprints and emits the topics whose fingerprint changed;
  with no stream open the tick does not run. A topic's first fingerprint is its baseline, never a change. No
  fingerprint calls Mimic or spawns omp more often than once per 15 s: the `preflight` fingerprint is local (Deviation 2).
- The front ignores a topic it holds no query for; `changed` invalidates that topic's React Query keys; a reconnect,
  which follows a drop or a hidden tab shown again (Deviation 9), invalidates all. Every `refetchInterval` of the spec's
  table goes: `rg -n refetchInterval web/src` ends with no match.
- The chat stream `GET /api/sessions/{id}/events` stays as it is.
- Auth as the other routes: the passkey session cookie (`EventSource` with `withCredentials`) or a bearer token; CORS
  through `OVERLORD_WEB_ORIGINS` (the existing `gate::cors` layer covers `/api/*`). A session's client token is refused
  (the route is not in `session_reads`' allowlist).
- Launcher: no client file, or a loopback URL → install the LaunchAgents when the core job is missing, wait on
  `/healthz`, open the web app (through `/enroll#token=…` while a token waits); any other URL → open it, no
  `launchctl`, no local health wait, no enroll token.
- Checks every task leaves green: `just check`, `just test` (nextest within `RS_TEST_BUDGET`, then `extension/` bun
  tests, `supervise.test.sh`, and from Task 9 `app/launcher.test.sh`), `just web-gate`, `just test-omp`.
- `openapi.json` is regenerated with `just openapi` whenever a route or schema changes; `just test` fails on drift.
- Commits are conventional (`feat(scope): …`, `refactor(scope): …`, `test(scope): …`, `docs: …`).
- README sections whose behaviour changes are updated in the task that changes it: The web app, The usage bar, Install
  and run overlord on the Mac (Overlord.app), Develop and test, Run a fake overlord for the web app.
- Clippy runs `pedantic` with `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `as_conversions` warned and
  `-D warnings`: no `as`, no unwrap outside tests.

## Preconditions (verified on the worktree, 2026-12-05)

Each line names what this plan takes from the base and PR 3–4, and where it was found. Re-run the checks before Task 1;
if one no longer holds, stop and ask Main — do not adapt it silently.

1. **PR 4's `mimic_state`.** `crate::api::routes::reads::mimic_state(deps: &ApiDeps, checked_at_ms: f64) ->
   Result<crate::mimic::state::MimicState, Error>` (`pub(crate) async`, `routes/reads.rs` l. 362-369; it never answers
   `Err` today). `MimicState` (`mimic/state.rs` l. 84-104, camelCase) carries the read time as `checkedAt` and no other
   per-read field; `GET /api/mimic?project=` answers it. Its probe is bounded: `/v1/models` by `MODELS_TIMEOUT` (5 s,
   `mimic/gateway.rs`), `/status` by `MIMIC_TIMEOUT` (2 s, `usage/status.rs`); with no `mimic.url` or no key it asks
   nothing. Used by `api/topics.rs` (`mimic` topic, Task 3). Check: `rg -n "fn mimic_state|checked_at" crates/overlord/src`.
2. **`mimicQuery` is private.** `web/src/features/settings/MimicCard.tsx` l. 20: `function mimicQuery(project)`, with
   `refetchInterval: MIMIC_POLL_MS` (l. 15-22). `changes.ts` imports it, so Task 5 exports it and Task 7 drops its poll.
   Check: `rg -n "function mimicQuery" web/src`.
3. **MCP logins are present.** `crates/overlord/src/api/routes/mcp_auth.rs` (`servers` l. 247), `GET
   /api/mcp-auth/servers`, `web/src/features/settings/McpLogins.tsx` (`mcpLoginsQuery` l. 32, its `WAITING_POLL_MS`
   poll) and `McpLogins.test.tsx` all exist: the `mcp-auth` topic is part of this plan, unconditionally. `mcp_auth.rs`
   already imports `agent_dir` (`overlord_core::version`) and `AuthStore` (`crate::mcp_auth`); `crate::mcp_auth` also
   exports `mcp_config_file` (`mcp_auth/config.rs` l. 33). Check: `rg -ln "mcp-auth/servers" crates/overlord/src web/src`.
4. **The preflight's inputs.** `api/setup.rs` `preflight` (l. 92-133) probes Mimic (`mimic::state::probe`, over
   `mimic.url` in `overlordd.json` and Mimic's key file), asks `Backend::homes`, and lists the catalog (`omp models
   --json` over `models.yml`; `catalog::load` keeps it `CACHE_TTL`, 30 s). Its local inputs, all on the worktree:
   `crate::models_file::models_file(env: &Env) -> PathBuf`, `crate::catalog::CATALOG_ENV`,
   `crate::config::daemon::DaemonFile::of(env).path()` (`overlordd.json`) and
   `crate::mimic::config::key_file(env: &Env) -> Result<PathBuf, Error>` (`<state>/mimic-key`). `preflight_print`
   (Task 3) hashes those four files.
5. **The README and `setup/query.ts` as PR 4 left them.** The usage bar's "read every 15 s from `GET
   /api/usage/status`." (README l. 350-351, across a line break) and `setup/query.ts`'s doc ("…and every few seconds
   while no model is set up, so a Mimic that comes up shows with no press.") are the texts Tasks 7 and 8 replace.
6. **No merge queue.** `rg -n "getApiMerge|features/merge" web/src` and `rg -n 'path = "/merge"' crates/overlord/src`
   find nothing (#876): this plan has no `merge` topic (Deviation 10).

## Deviations from the spec

1. **The stream is per workspace: `GET /api/stream?project=<key>`.** Every polled read but `upgrade`, `preflight`,
   `mcp-auth`, `usage` and `mimic` takes `project` (`routes/reads.rs` `snapshot_read`, `todos`, `status`;
   `routes/panel.rs` `sessions`, `processes_read`), and topic names carry no workspace. Computing every
   workspace's snapshot every second for every front would multiply the tick's cost by the number of workspaces. The
   hub computes the host's topics once and each watched workspace's once per tick, whatever the number of streams.
   The subscription changes only when the shell's workspace changes (the shell's `project` prop), which reopens the
   stream; within a workspace it never changes, as the spec says.
2. **A topic is read every tick or every N ticks, and the preflight is not run by the tick.** The spec's "a 1 s tick
   computes a fingerprint per topic" would probe the host and Mimic every second. `api::setup::preflight` lists the
   catalog (`omp models --json`, a subprocess, cached 30 s by `catalog::load`) and probes Mimic's `/v1/models` (live,
   its key resolved first, on every call); `GET /api/mimic` asks Mimic afresh; `GET /api/processes` carries the host's
   measured load, which moves every pass. So the `preflight` topic's fingerprint is local: the bytes of `models.yml`
   (and of the `$OVERLORD_MODEL_CATALOG` file when set), of `overlordd.json` (`mimic.url`) and of Mimic's key file, and
   `Backend::homes`' count, every 5 ticks; Mimic coming
   up or going is the `mimic` topic's, which the web maps to the preflight's query too (`changes.ts`), so the page runs
   the real preflight once per change. Periods (`api/topics.rs`): `processes` 2 ticks (today's poll: 2 s),
   `preflight` 5 (today's wait poll: 5 s), `usage` 15 (today's poll, and `StatusReader` holds one answer 15 s), `mimic`
   15 (today's poll; at most one Mimic probe per 15 s while a page is open), `snapshot` the workspace's
   `panel.interval` in whole seconds rounded up (today's poll period; that setting would otherwise lose its only
   reader); every other topic 1. The host's topics and the workspaces' are taken concurrently, so a slow Mimic (its
   probe's timeout) never delays a session's `status:` topic.
3. **Not every fingerprint is a hash of the polled JSON body.** `titles:<session>`: the poll is `POST
   /sessions/{id}/titles` with the refs the page holds, which the server cannot replay; its answer moves only when a
   batch of the `Titler` ends, so the fingerprint is a per-session batch counter (`Titler::generation`, Task 2).
   `mcp-auth`: `GET /mcp-auth/servers` probes, over the network, every server with no stored login
   (`routes/mcp_auth.rs` `servers`); the poll waited for a login to land in `mcp-auth.json`, so the fingerprint hashes
   the bytes of `mcp.json` and `mcp-auth.json`. `usage` drops `at` (the read time, `usage/status.rs` `UsageStatus::json`)
   and `mimic` drops `checkedAt` before hashing: both move at every read. A failing read is fingerprinted by its status
   and words, so a read that starts or stops failing is a change.
4. **The heartbeat is a `ping` event, not an SSE comment.** `EventSource` never surfaces comments, and the page now
   learns that overlordd stopped answering from the stream alone (the snapshot poll that `NotAnswering` watched is
   gone): a stream silent for 35 s (two pings and a margin) is dropped and reopened.
5. **The not-answering banner and the footer's "Not answering" follow the stream.** `features/shell/NotAnswering.tsx`
   watched the snapshot poll (`useNotAnswering(project, enabled)`); with no poll it would never fire. It now reads the
   stream's `lostSince` (down, refused or silent without reopening) and keeps the 30 s delay. The reason line loses its
   "It said: <message>" variant: an `EventSource` error carries no status or body.
6. **One `changed` event per tick lists every changed topic** (`data: {"topics": [...]}`, schema `StreamChanged`), not
   one event per topic.
7. **A loopback client URL is opened on `localhost`, not as is.** `overlordd` writes its own host's client file with
   `bind::overlord_url` = `http://127.0.0.1:<port>` (`cli/enroll.rs` `enroll_host`), while the passkey origin defaults to
   `http://localhost:<port>` (README, Sign-in). Opening `127.0.0.1` would land on an origin the passkeys and CORS do not
   accept. The launcher keeps the URL's scheme, port and path and swaps a loopback host (`127.0.0.1`, `localhost`,
   `[::1]`) for `localhost`; `/healthz` is asked at the URL as written. Any other URL is opened as is.
8. **"The fake overlord needs a fake `/api/stream`" applies to one scenario only.** `just web-fake` runs the real
   `overlord daemon` (`web/e2e/fake/stack.ts`), which serves `/api/stream`. The `offline` scenario's intercept must now
   own the stream, else overlordd's open stream would outlive its 503s and the banner would never show (Task 8). Web
   unit tests stub `EventSource` globally (`web/src/test/fakeEventSource.ts`, Task 5).
9. **A hidden tab holds no stream.** Over plain HTTP/1.1 (overlordd serves no HTTP/2) a browser opens at most 6
   connections per origin, and each tab already holds one per open chat (`GET /api/sessions/{id}/events`); one more per
   tab would exhaust them with three chats open and stall every request of the origin. The hook closes its stream when
   `document.visibilityState` turns `hidden` (no banner: the time away does not count) and opens one when shown, that
   open reading every query again as a reopen does. With every tab hidden, no stream is open and the tick stops.
10. **No `merge` topic.** The spec's table lists `merge` (`merge/query.ts`), but #876 replaced the merge queue with
    merge tickets: `GET /api/merge`, its handler and `web/src/features/merge/` are gone, so no poll is left to replace.

## File structure

| File | Responsibility | Task |
|---|---|---|
| `crates/overlord/src/api/routes/reads.rs` | `snapshot` made `pub(crate)`; `usage_json`, `todos_page`, `todos_summary` extracted | 1 |
| `crates/overlord/src/api/reads.rs` | `roster` extracted from `session_summaries` | 1 |
| `crates/overlord/src/api/routes/panel.rs` | `processes_json` extracted; `Processes` `pub(crate)` | 1 |
| `crates/overlord/src/api/routes/setup.rs` | unchanged: the `preflight` topic does not run the preflight | — |
| `crates/overlord/src/api/routes/upgrade.rs` | `panel`/`status` over `ApiDeps`; `upgrade_json` extracted | 1 |
| `crates/overlord/src/api/routes/mcp_auth.rs` | `login_files` | 1 |
| `crates/overlord/src/titles.rs`, `api/routes/titles.rs` | per-session batch counter `Titler::generation` | 2 |
| `crates/overlord/src/api/stream.rs` (new) | `ChangeHub`, `Subscription`, `Changes`, fingerprints, the tick, the SSE answer | 3 |
| `crates/overlord/src/api/topics.rs` (new) | topic names, periods, `host_prints`, `workspace_prints` | 3 |
| `crates/overlord/src/config/stored.rs`, `crates/overlord-testkit/goldens/cli/config-get/stdout` | `panel.interval`'s note | 3 |
| `crates/overlord/src/api/routes/stream.rs` (new) | `GET /stream`, `StreamSeams` | 4 |
| `crates/overlord/src/api/{mod.rs,routes/mod.rs,schema.rs,events.rs,routes/events.rs}` | wiring, `StreamChanged`, `Pipe`/`session_alive` visibility | 3, 4 |
| `crates/overlord/tests/it/api_stream.rs` (new), `tests/it/main.rs`, `tests/it/api_titles.rs` | tests | 2, 3, 4 |
| `openapi.json` | regenerated | 4 |
| `web/src/test/fakeEventSource.ts` (new), `web/src/test/setup.ts` | the test double, stubbed for every unit test | 5 |
| `web/src/features/shell/changes.ts` (new) | topic → query keys, `invalidateTopics`, `changedTopics` | 5 |
| `web/src/features/shell/useChangeStream.ts` (new) | the hook, `StreamStateContext` | 5 |
| `web/src/features/shell/{Shell,NotAnswering,Footer}.tsx`, stories, tests; `web/src/lib/snapshot.ts`, `lib/todos.ts`, `shell/query.ts` | the shell holds the stream; banner and footer follow it; snapshot poll gone | 6 |
| `web/src/features/{chat,processes,usage,upgrade,setup,settings}/…`, `web/src/api/query.ts`, tests | every other poll gone | 7 |
| `web/e2e/fake/scenarios/offline.ts`, `README.md` | offline scenario owns the stream; docs | 8 |
| `packaging/macos/app/launcher.sh`, `packaging/macos/app/launcher.test.sh` (new), `justfile`, `README.md` | launcher URL; its test in `just test` | 9 |

---

### Task 1: Extract the polled reads into functions the stream can call

A pure refactor: each polled handler's body moves into a `pub(crate)` function that answers the same JSON, the handler
becomes `ok(that_fn(..)?)`. No behaviour changes; the existing route tests are the proof.

**Files:**
- Modify: `crates/overlord/src/api/routes/reads.rs` (`snapshot` l. 69, `todos` l. 233-264, `usage_status` l. 356-360)
- Modify: `crates/overlord/src/api/reads.rs` (`session_summaries` l. 73-112)
- Modify: `crates/overlord/src/api/routes/panel.rs` (`Processes` l. 347-356, `processes_read` l. 1073-1097)
- Modify: `crates/overlord/src/api/routes/upgrade.rs` (`panel`, `status`, `upgrade_status` and their callers)
- Modify: `crates/overlord/src/api/routes/mcp_auth.rs` (beside `servers`, l. 247)

**Interfaces:**
- Consumes: nothing new.
- Produces (all in the `overlord` crate):
  - `crate::api::routes::reads::snapshot(deps: &Shared, project: &str) -> Result<Value, ApiError>` (now `pub(crate)`, async)
  - `crate::api::routes::reads::usage_json(deps: &ApiDeps) -> Result<Value, ApiError>` (async)
  - `crate::api::routes::reads::todos_summary(deps: &ApiDeps, project: &str) -> Result<Value, ApiError>`
  - `crate::api::reads::roster(db: &Db, key: &str, now: f64) -> Result<Vec<(Session, Option<String>)>, Error>` (pub)
  - `crate::api::routes::panel::Processes` (`pub(crate)`, `Clone + Default`)
  - `crate::api::routes::panel::processes_json(deps: &ApiDeps, processes: &Processes, key: &str) -> Result<Value, ApiError>`
  - `crate::api::routes::upgrade::upgrade_json(deps: &Shared) -> Result<Value, ApiError>` (async)
  - `crate::api::routes::mcp_auth::login_files(env: &Env) -> [PathBuf; 2]`
  - Already there after PR 4 and used as is: `crate::api::routes::reads::mimic_state(deps: &ApiDeps, checked_at_ms: f64) -> Result<crate::mimic::state::MimicState, Error>` (async).

- [ ] **Step 1: Run the route tests before touching anything**

Run: `cargo nextest run -p overlord --test it api_panel api_setup api_upgrade api_mcp_auth api_session api_server usage_status`
Expected: PASS (the baseline this refactor must keep).

- [ ] **Step 2: `routes/reads.rs`: snapshot, usage, todos**

Make the snapshot read visible: `async fn snapshot(deps: &Shared, project: &str)` → `pub(crate) async fn snapshot(…)`
(body unchanged).

Replace `usage_status`'s body and add `usage_json` below it:

```rust
async fn usage_status(call: Call, Query(_): Query<Project>) -> Result<Reply, ApiError> {
    // The workspace stays a required query, as the contract says, though Mimic's answer is the host's.
    ok(usage_json(&call.deps).await?)
}

/// `GET /usage/status`'s answer, which the change stream's `usage` topic fingerprints.
pub(crate) async fn usage_json(deps: &ApiDeps) -> Result<Value, ApiError> {
    let reader = status_reader(deps);
    Ok(reader.read(deps.now() * 1000.0).await.json())
}
```

Replace the `todos` handler's body by a call to `todos_page`, which holds the old body, and add `todos_summary`:

```rust
async fn todos(
    call: Call,
    Query(filters): Query<TodoFilters>,
    Query(q): Query<PageQuery>,
) -> Result<Reply, ApiError> {
    ok(todos_page(&call.deps, &filters, &q)?)
}

/// One page of `filters`, in `q`'s order and window, as `GET /todos` answers it.
fn todos_page(deps: &ApiDeps, filters: &TodoFilters, q: &PageQuery) -> Result<Value, ApiError> {
    let project = &filters.project;
    let want = todo_filters(filters)?;
    let sort =
        parse_sort(q.sort.as_deref().unwrap_or_default(), &DEFAULT_SORT).map_err(bad_input)?;
    let limit = usize::try_from(q.limit).unwrap_or(MAX_LIMIT).min(MAX_LIMIT);
    let offset = usize::try_from(q.offset).unwrap_or(usize::MAX);
    let now = deps.now();
    let db = deps.db();
    let items =
        query::page(&db, project, &want, &sort, Some(limit), offset, now).map_err(bad_input)?;
    let ids: Vec<&str> = items.iter().map(|t| t.id.as_str()).collect();
    let mut by_todo = of_todos(&db, project, &ids)?;
    let followups: Vec<Vec<Followup>> = items
        .iter()
        .map(|t| by_todo.remove(&t.id).unwrap_or_default())
        .collect();
    Ok(serde_json::to_value(TodoPage {
        items: items
            .iter()
            .zip(&followups)
            .map(|(todo, followups)| Listed { todo, followups })
            .collect(),
        total: query::total(&db, project, &want, now)?,
        counts: query::counts(&db, project, &want, now)?,
        summary: query::summary(&db, project, now)?,
    })?)
}

/// `GET /todos?limit=0`: the workspace's counts, no filter and no row, which the rail's Inbox badge reads and the
/// change stream's `todos` topic fingerprints.
pub(crate) fn todos_summary(deps: &ApiDeps, project: &str) -> Result<Value, ApiError> {
    let filters = TodoFilters {
        project: project.to_owned(),
        band: None,
        age: None,
        source: None,
        level: None,
        state: None,
        commitment: None,
        q: None,
    };
    todos_page(deps, &filters, &PageQuery { sort: None, limit: 0, offset: 0 })
}
```

- [ ] **Step 3: `api/reads.rs`: the roster**

Add `use overlord_db::Db;` to the imports, then replace `session_summaries`' roster block with a call to the new `roster`:

```rust
/// Every session of workspace `key` with the ticket it holds: the main session first, then the workers and bare
/// sessions, then the standing ones.
pub fn roster(db: &Db, key: &str, now: f64) -> Result<Vec<(Session, Option<String>)>, Error> {
    let mut roster = vec![(main_session(db, key)?, None)];
    let every = ListOptions {
        profile: None,
        ..ListOptions::default()
    };
    for w in list_sessions(db, key, now, every)? {
        if w.profile.is_some_and(Profile::is_standing) {
            continue;
        }
        let ticket = w
            .open_subjects
            .split(' ')
            .find(|s| !s.is_empty())
            .map(|s| s.split(':').next().unwrap_or(s).to_owned());
        roster.push((w.session, ticket));
    }
    roster.extend(standing_sessions(db, key)?.into_iter().map(|s| (s, None)));
    Ok(roster)
}
```

and in `session_summaries`, the `let roster: Vec<(Session, Option<String>)> = { … };` block becomes:

```rust
    let roster = roster(&deps.db(), key, now)?;
```

(the guard is a temporary of that statement: it is released before the first `await`).

- [ ] **Step 4: `routes/panel.rs`: processes**

`struct Processes(Arc<OnceLock<ProcessesState>>);` (l. 349) becomes `pub(crate) struct Processes(Arc<OnceLock<ProcessesState>>);`
(its `#[derive(Clone, Default)]` and `fn get` stay; `ProcessesState` stays private, the type of a private field).
Replace the handler's body (`GET /merge` is gone since #876: nothing else to extract in this file):

```rust
async fn processes_read(
    call: Call,
    Extension(processes): Extension<Processes>,
    Query(Project { project: key }): Query<Project>,
) -> Result<Reply, ApiError> {
    ok(processes_json(&call.deps, &processes, &key)?)
}

/// This Mac's queue as `GET /processes` answers it, which the change stream's `processes` topic fingerprints (with a
/// `Processes` of its own).
pub(crate) fn processes_json(
    deps: &ApiDeps,
    processes: &Processes,
    key: &str,
) -> Result<Value, ApiError> {
    let state = processes.get(deps);
    assert_workspace(&deps.db(), key)?;
    let (_, view) = state.view(deps)?;
    let mut entries = Vec::with_capacity(view.entries.len());
    for e in &view.entries {
        // Each session's open ticket: its head.
        let ticket = e
            .session
            .as_deref()
            .map_or(Value::Null, |session| held_ticket(deps, &e.workspace, session));
        entries.push(state.entry_json(
            deps,
            e,
            vec![("ticket", ticket), ("footprint", Value::Null)],
        )?);
    }
    let Value::Object(mut out) = serde_json::to_value(&view)? else {
        return Err(Error::internal("the processes view is a JSON object").into());
    };
    out.insert("entries".to_owned(), Value::Array(entries));
    Ok(Value::Object(out))
}
```

- [ ] **Step 5: `routes/setup.rs` stays as it is**

The `preflight` topic fingerprints the preflight's local inputs, not its answer (Deviation 2): no extraction here.

- [ ] **Step 6: `routes/upgrade.rs`: status over the deps**

Add `use serde_json::Value;` and `ApiDeps` to the `use crate::api::{…}` line. Replace `panel`, `status` and
`upgrade_status`, and add `upgrade_json`:

```rust
/// The panel's deps: the seam, else overlordd's own over the API's env and clock.
fn panel(deps: &ApiDeps) -> Result<PanelDeps, Error> {
    match &deps.seams.upgrade.panel {
        Some(panel) => Ok(panel.clone()),
        None => PanelDeps::of(&deps.env, Arc::clone(&deps.clock)),
    }
}

/// The upgrade status, read off the async workers: it reads the release check's and the upgrade job's files.
async fn status(deps: &Shared, panel: &PanelDeps) -> Result<UpgradeStatus, Error> {
    let (deps, panel) = (Arc::clone(deps), panel.clone());
    tokio::task::spawn_blocking(move || read_status(&deps.db(), &panel))
        .await
        .map_err(Error::internal)?
}

/// `GET /upgrade`'s answer, which the change stream's `upgrade` topic fingerprints.
pub(crate) async fn upgrade_json(deps: &Shared) -> Result<Value, ApiError> {
    let panel = panel(deps)?;
    Ok(serde_json::to_value(status(deps, &panel).await?)?)
}
```

```rust
async fn upgrade_status(call: Call) -> Result<Reply, ApiError> {
    ok(upgrade_json(&call.deps).await?)
}
```

In `upgrade_request`, `upgrade_cancel` and `upgrade_check`, every `panel(&call)` becomes `panel(&call.deps)` and every
`status(&call, &panel)` becomes `status(&call.deps, &panel)`.

- [ ] **Step 7: `routes/mcp_auth.rs`: the login files**

Add `use std::path::PathBuf;`, and `mcp_config_file` to the `use crate::mcp_auth::{…}` list (l. 29-31; `agent_dir` and
`AuthStore` are imported already). Beside `servers` (l. 247):

```rust
/// The files `GET /mcp-auth/servers` reads where each server stands from: the agent dir's mcp.json and mcp-auth.json.
/// The change stream's `mcp-auth` topic hashes their bytes; the servers' own probes stay the read's.
pub(crate) fn login_files(env: &Env) -> [PathBuf; 2] {
    let dir = agent_dir(env);
    [mcp_config_file(&dir), AuthStore::of(&dir).path().to_owned()]
}
```

Two of the extracted functions have no caller until Task 3: `login_files` and `todos_summary` (every other one is
called by its handler, `roster` by `session_summaries`). Put
`#[allow(dead_code, reason = "the change stream's topics (api/topics.rs, next task) read it")]` above each of the two;
Task 3 removes both attributes.

- [ ] **Step 8: Run the same tests and clippy**

Run: `cargo nextest run -p overlord --test it api_panel api_setup api_upgrade api_mcp_auth api_session api_server usage_status`
Expected: PASS, same count as Step 1.
Run: `cargo clippy --locked -p overlord --all-targets -- -D warnings`
Expected: no warning.

- [ ] **Step 9: Commit**

```bash
git add crates/overlord/src/api/routes/reads.rs crates/overlord/src/api/reads.rs crates/overlord/src/api/routes/panel.rs \
  crates/overlord/src/api/routes/upgrade.rs crates/overlord/src/api/routes/mcp_auth.rs
git commit -m "refactor(api): the polled reads as functions their handlers and a change stream share"
```

---

### Task 2: A per-session counter of ended title batches

`titles:<session>` needs something that moves when that session's titles do. The `Titler` learns which session asked
for a batch and counts, per `(workspace, session)`, the batches that ended (titled or failed): the poll asked again
exactly then, since `pending` only falls when a batch ends.

**Files:**
- Modify: `crates/overlord/src/titles.rs` (`State` l. 200-206, `Titler::want` l. 243-270, `Titler::title` l. 272-297)
- Modify: `crates/overlord/src/api/routes/titles.rs:166`
- Test: `crates/overlord/tests/it/api_titles.rs`

**Interfaces:**
- Consumes: nothing.
- Produces: `Titler::want(&self, db: &Arc<Mutex<Db>>, key: &str, session: &str, missing: Vec<Wanted>) -> usize`;
  `Titler::generation(&self, key: &str, session: &str) -> u64` (0 before any batch of that session ended).

- [ ] **Step 1: Write the failing tests** (append to `crates/overlord/tests/it/api_titles.rs`)

```rust
#[tokio::test]
async fn a_titled_batch_moves_its_sessions_generation_and_no_other() {
    let f = Fixture::new();
    session(&f);
    let a = api(&f, false, "```json\n{\"2\": \"Gutter navigator\"}\n```");
    a.ask().await;
    a.settle().await;
    let titler = a.titler.get().unwrap();
    assert_eq!(titler.generation(KEY, "Ann"), 1);
    assert_eq!(titler.generation(KEY, "Bob"), 0);
}

#[tokio::test]
async fn a_failed_batch_moves_its_sessions_generation_too() {
    let f = Fixture::new();
    session(&f);
    let a = api(&f, true, "");
    a.ask().await;
    a.settle().await;
    assert_eq!(a.titler.get().unwrap().generation(KEY, "Ann"), 1);
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run -p overlord --test it api_titles::a_titled_batch api_titles::a_failed_batch_moves`
Expected: FAIL to compile: "no method named `generation` found for reference `&Titler`".

- [ ] **Step 3: Implement**

In `titles.rs`, `State` gains a field:

```rust
#[derive(Debug, Default)]
struct State {
    /// Hashes a batch is titling now.
    running: HashSet<String>,
    /// Hashes whose batch failed, and until when they are not asked again.
    failed: HashMap<String, f64>,
    /// Batches ended (titled or failed) per `(workspace, session)`: the change stream's `titles:<session>` fingerprint.
    generations: HashMap<(String, String), u64>,
}
```

`want` takes the session and hands it to each batch:

```rust
    /// Start titling `missing` (messages the table lacks) of `session` in workspace `key`, but those already on their
    /// way and those still waiting out a failure. Answers how many of `missing` are on their way now, these included:
    /// the web asks again when the session's generation ([`Titler::generation`]) moves.
    pub fn want(&self, db: &Arc<Mutex<Db>>, key: &str, session: &str, missing: Vec<Wanted>) -> usize {
```

and in its spawn loop:

```rust
        for batch in fresh.chunks(BATCH) {
            let me = self.clone();
            let db = Arc::clone(db);
            let key = key.to_owned();
            let session = session.to_owned();
            let batch = batch.to_vec();
            tokio::spawn(async move { me.title(&db, &key, &session, batch).await });
        }
```

`title` takes `session: &str` after `key` and, after the loop that clears `running`, counts the batch:

```rust
    /// One batch: the call, the rows, the batch off the running set whatever happened, and the session's generation
    /// moved once the rows are in.
    async fn title(&self, db: &Arc<Mutex<Db>>, key: &str, session: &str, batch: Vec<Wanted>) {
        // … unchanged down to the `for (at, w) in batch.iter().enumerate() { … }` loop …
        *state
            .generations
            .entry((key.to_owned(), session.to_owned()))
            .or_default() += 1;
    }
```

and a reader beside `idle`:

```rust
    /// How many batches of `session` in workspace `key` have ended: the change stream's `titles:<session>`
    /// fingerprint, which moves each time that session's titles land or fail.
    pub fn generation(&self, key: &str, session: &str) -> u64 {
        locked(&self.state)
            .generations
            .get(&(key.to_owned(), session.to_owned()))
            .copied()
            .unwrap_or(0)
    }
```

In `api/routes/titles.rs`, the one caller passes the session:

```rust
        titler(&call.deps).want(&call.deps.db, &rec.workspace, &rec.name, missing)
```

- [ ] **Step 4: Run the titles tests**

Run: `cargo nextest run -p overlord --test it api_titles`
Expected: PASS (the two new tests and every existing one).

- [ ] **Step 5: Commit**

```bash
git add crates/overlord/src/titles.rs crates/overlord/src/api/routes/titles.rs crates/overlord/tests/it/api_titles.rs
git commit -m "feat(titles): count each session's ended title batches"
```

---

### Task 3: The change hub: fingerprints, topics, and a tick that runs only while a stream is open

**Files:**
- Create: `crates/overlord/src/api/stream.rs`
- Create: `crates/overlord/src/api/topics.rs`
- Modify: `crates/overlord/src/api/mod.rs:9-30` (module list)
- Modify: `crates/overlord/src/api/events.rs:539` (`Pipe` visible to the crate)
- Modify: `crates/overlord/src/api/routes/reads.rs`, `crates/overlord/src/api/routes/mcp_auth.rs` (drop Task 1's two `allow(dead_code)`)
- Modify: `crates/overlord/src/config/stored.rs:568-576` (`panel.interval`'s note)
- Modify: `crates/overlord-testkit/goldens/cli/config-get/stdout` (blessed)
- Create: `crates/overlord/tests/it/api_stream.rs`; Modify: `crates/overlord/tests/it/main.rs` (`mod api_stream;` after `mod api_static;`)

**Interfaces:**
- Consumes: Task 1's functions; Task 2's `Titler::generation`; `crate::api::events::{Alive, HEARTBEAT}`.
- Produces (`crate::api::stream`, `pub mod stream` in `api/mod.rs`):
  - `pub const TICK: Duration` (1 s)
  - `pub struct Changes { pub host: Vec<String>, pub workspaces: BTreeMap<String, Vec<String>> }` with
    `pub fn for_project(&self, project: &str) -> Vec<String>`
  - `pub fn fingerprint(read: &Result<Value, ApiError>) -> u64`; `pub fn files_fingerprint(files: &[PathBuf]) -> u64`
  - `pub struct ChangeHub` (`Clone`): `pub fn new(tick: Duration) -> ChangeHub`, `pub fn ticking(&self) -> bool`,
    `pub fn subscribe(&self, deps: &Shared, project: &str) -> Subscription`
  - `pub struct Subscription { pub project: String, pub rx: broadcast::Receiver<Arc<Changes>>, .. }` (dropping it
    unwatches its workspace)
  - `pub fn changes_response(subscription: Subscription, heartbeat: Duration, alive: Option<Alive>) -> Response`
- Produces (`crate::api::topics`, `pub mod topics`): the topic name constants `SNAPSHOT`, `SESSIONS`, `TODOS`,
  `PROCESSES`, `USAGE`, `UPGRADE`, `PREFLIGHT`, `MCP_AUTH`, `MIMIC`; `pub async fn host_prints(deps: &Shared, tick: u64) -> Vec<(String, u64)>`;
  `pub async fn workspace_prints(deps: &Shared, processes: &Processes, project: &str, tick: u64) -> Vec<(String, u64)>`.

- [ ] **Step 1: Write the failing hub test** (`crates/overlord/tests/it/api_stream.rs`, new; add `mod api_stream;` to `main.rs`)

```rust
//! `GET /api/stream`: one front's change stream, through the router with the fake session host and a short tick; and
//! the hub's tick, which runs only while a stream is open.

use crate::api_support;

use std::sync::Arc;
use std::time::Duration;

use api_support::{Fixture, KEY};
use overlord::api::Shared;
use overlord::api::stream::ChangeHub;

#[tokio::test]
async fn the_tick_runs_only_while_a_stream_is_open() {
    let f = Fixture::new();
    let deps: Shared = Arc::new(f.deps());
    let hub = ChangeHub::new(Duration::from_millis(10));
    assert!(!hub.ticking(), "no stream, no tick");
    let one = hub.subscribe(&deps, KEY);
    let two = hub.subscribe(&deps, KEY);
    assert!(hub.ticking());
    drop(one);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(hub.ticking(), "one stream is still open");
    drop(two);
    for _ in 0..100 {
        if !hub.ticking() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the tick outlived its last stream");
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo nextest run -p overlord --test it api_stream`
Expected: FAIL to compile: "unresolved import `overlord::api::stream`".

- [ ] **Step 3: Write `crates/overlord/src/api/topics.rs`**

```rust
//! The change stream's topics ([`super::stream`]): each one a read a page polled before, and how often the tick takes
//! it. A topic's fingerprint is its answer's ([`fingerprint`]); `status:<session>` and `titles:<session>` exist for
//! every session of a workspace.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::reads::{roster, session_summaries, status_of};
use super::routes::mcp_auth::login_files;
use super::routes::panel::{Processes, processes_json};
use super::routes::reads::{mimic_state, snapshot, todos_summary, usage_json};
use super::routes::upgrade::upgrade_json;
use super::stream::{files_fingerprint, fingerprint};
use super::{ApiDeps, ApiError, Shared};
use crate::catalog::CATALOG_ENV;
use crate::config::daemon::DaemonFile;
use crate::config::row::PANEL_INTERVAL_DEFAULT;
use crate::config::stored::PANEL_INTERVAL;
use crate::mimic::config::key_file;
use crate::models_file::models_file;
use crate::store::stored::stored_int;

pub const SNAPSHOT: &str = "snapshot";
pub const SESSIONS: &str = "sessions";
pub const TODOS: &str = "todos";
pub const PROCESSES: &str = "processes";
pub const USAGE: &str = "usage";
pub const UPGRADE: &str = "upgrade";
pub const PREFLIGHT: &str = "preflight";
pub const MCP_AUTH: &str = "mcp-auth";
pub const MIMIC: &str = "mimic";

/// Ticks between two reads of `processes`: its host load moves at every pass; the page polled it every 2 s.
const PROCESSES_EVERY: u64 = 2;
/// Ticks between two preflight prints. The print is local (see [`preflight_print`]): no Mimic call, no omp.
const PREFLIGHT_EVERY: u64 = 5;
/// Ticks between two usage reads: overlordd holds one answer of Mimic's as long.
const USAGE_EVERY: u64 = 15;
/// Ticks between two Mimic states: each one asks Mimic afresh; the Mimic card polled every 15 s.
const MIMIC_EVERY: u64 = 15;

/// Whether a topic read every `every` ticks is due at `tick` (the first tick, 0, reads every topic).
fn due(tick: u64, every: u64) -> bool {
    tick % every.max(1) == 0
}

/// The snapshot's period in ticks: the workspace's `panel.interval` (ms) in whole seconds, rounded up, at least one.
fn snapshot_every(deps: &ApiDeps, project: &str) -> u64 {
    let ms = stored_int(&deps.db(), project, PANEL_INTERVAL, PANEL_INTERVAL_DEFAULT)
        .unwrap_or(PANEL_INTERVAL_DEFAULT);
    u64::try_from(ms).unwrap_or(1).div_ceil(1000).max(1)
}

/// `value` without `key`: a read time that moves at every read and says nothing changed.
fn without(mut value: Value, key: &str) -> Value {
    if let Some(map) = value.as_object_mut() {
        map.remove(key);
    }
    value
}

/// What `GET /setup/preflight` depends on, without running it (the preflight lists the catalog through
/// `omp models --json` and probes Mimic's `/v1/models`, which a tick must not do): `models.yml`, `overlordd.json`
/// (`mimic.url`), Mimic's key file and the catalog override file as bytes, and how many homes `Backend::homes` reports.
/// Mimic coming up or going is the `mimic` topic's, which the web maps to the preflight's query too.
async fn preflight_print(deps: &ApiDeps) -> u64 {
    let mut files = vec![models_file(&deps.env), DaemonFile::of(&deps.env).path().to_owned()];
    files.extend(key_file(&deps.env).ok());
    files.extend(deps.env.get(CATALOG_ENV).map(PathBuf::from));
    let homes = deps.rpc.homes().await.map(|h| json!(h.len())).map_err(ApiError::from);
    fingerprint(&Ok(json!([files_fingerprint(&files), fingerprint(&homes)])))
}

/// The host's topics due at `tick`, each with its fingerprint.
pub async fn host_prints(deps: &Shared, tick: u64) -> Vec<(String, u64)> {
    let mut out = vec![
        (UPGRADE.to_owned(), fingerprint(&upgrade_json(deps).await)),
        (MCP_AUTH.to_owned(), files_fingerprint(&login_files(&deps.env))),
    ];
    if due(tick, PREFLIGHT_EVERY) {
        out.push((PREFLIGHT.to_owned(), preflight_print(deps).await));
    }
    if due(tick, USAGE_EVERY) {
        let usage = usage_json(deps).await.map(|v| without(v, "at"));
        out.push((USAGE.to_owned(), fingerprint(&usage)));
    }
    if due(tick, MIMIC_EVERY) {
        let state = match mimic_state(deps, deps.now() * 1000.0).await {
            Ok(state) => serde_json::to_value(state).map_err(ApiError::from),
            Err(e) => Err(ApiError::from(e)),
        };
        out.push((MIMIC.to_owned(), fingerprint(&state.map(|v| without(v, "checkedAt")))));
    }
    out
}

/// Workspace `project`'s topics due at `tick`: its reads, then each session's status and titles.
pub async fn workspace_prints(
    deps: &Shared,
    processes: &Processes,
    project: &str,
    tick: u64,
) -> Vec<(String, u64)> {
    let now = deps.now();
    let mut out = Vec::new();
    if due(tick, snapshot_every(deps, project)) {
        out.push((SNAPSHOT.to_owned(), fingerprint(&snapshot(deps, project).await)));
    }
    let sessions = session_summaries(deps, project, now).await.map(Value::from);
    out.push((SESSIONS.to_owned(), fingerprint(&sessions)));
    out.push((TODOS.to_owned(), fingerprint(&todos_summary(deps, project))));
    if due(tick, PROCESSES_EVERY) {
        let read = processes_json(deps, processes, project);
        out.push((PROCESSES.to_owned(), fingerprint(&read)));
    }
    let roster = roster(&deps.db(), project, now);
    let Ok(roster) = roster else {
        return out;
    };
    let titler = deps.seams.titles.titler.get();
    for (session, _) in roster {
        let status = status_of(deps, &session).await;
        out.push((format!("status:{}", session.name), fingerprint(&status)));
        let ended = titler.map_or(0, |t| t.generation(&session.workspace, &session.name));
        out.push((format!("titles:{}", session.name), fingerprint(&Ok(json!(ended)))));
    }
    out
}
```

- [ ] **Step 4: Write `crates/overlord/src/api/stream.rs`**

```rust
//! `GET /stream`'s engine. One tick, shared by every open stream, takes each topic's fingerprint
//! ([`super::topics`]) for the host and for each workspace a stream watches, and broadcasts the topics whose fingerprint
//! moved. The tick runs only while a stream is open; a topic's first fingerprint is its baseline, never a change.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse as _, Response};
use overlord_core::json::stringify;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at};

use super::events::{Alive, Pipe};
use super::routes::panel::Processes;
use super::topics::{host_prints, workspace_prints};
use super::{ApiError, Shared};

/// How often the fingerprints are taken while a stream is open.
pub const TICK: Duration = Duration::from_secs(1);
/// Events a stream may leave unsent before it is ended.
const BACKLOG: usize = 64;
/// Ticks the broadcast keeps for a stream that has not taken them yet; one further behind is ended.
const LAG: usize = 16;

/// A read's fingerprint: its JSON answer hashed, or its failure (status and words) hashed, so a read that starts or
/// stops failing moves it too.
pub fn fingerprint(read: &Result<Value, ApiError>) -> u64 {
    let mut h = DefaultHasher::new();
    match read {
        Ok(value) => stringify(value).hash(&mut h),
        Err(e) => format!("{} {e}", e.status()).hash(&mut h),
    }
    h.finish()
}

/// Files' bytes hashed in order; a file that cannot be read hashes as empty.
pub fn files_fingerprint(files: &[PathBuf]) -> u64 {
    let mut h = DefaultHasher::new();
    for file in files {
        std::fs::read(file).unwrap_or_default().hash(&mut h);
    }
    h.finish()
}

/// What one tick found changed: the host's topics, and each watched workspace's.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Changes {
    pub host: Vec<String>,
    pub workspaces: BTreeMap<String, Vec<String>>,
}

impl Changes {
    /// The topics a stream of workspace `project` is sent: the host's, then its workspace's.
    pub fn for_project(&self, project: &str) -> Vec<String> {
        let mut topics = self.host.clone();
        topics.extend(self.workspaces.get(project).into_iter().flatten().cloned());
        topics
    }

    fn is_empty(&self) -> bool {
        self.host.is_empty() && self.workspaces.values().all(Vec::is_empty)
    }
}

/// The last fingerprint of each topic, the host's under `None`.
#[derive(Debug, Default)]
struct Fingerprints(HashMap<(Option<String>, String), u64>);

impl Fingerprints {
    /// Records `print` for `topic`; whether that is a change (a first print is a baseline).
    fn changed(&mut self, project: Option<&str>, topic: &str, print: u64) -> bool {
        self.0
            .insert((project.map(str::to_owned), topic.to_owned()), print)
            .is_some_and(|before| before != print)
    }

    /// Forgets the workspaces no stream watches now: a stream that comes back starts from a new baseline.
    fn keep(&mut self, projects: &[String]) {
        self.0
            .retain(|(project, _), _| project.as_ref().is_none_or(|p| projects.contains(p)));
    }
}

/// The open streams per workspace, and whether the tick runs.
#[derive(Debug, Default)]
struct Watched {
    projects: HashMap<String, usize>,
    ticking: bool,
}

#[derive(Debug)]
struct Inner {
    watched: Mutex<Watched>,
    tx: broadcast::Sender<Arc<Changes>>,
    tick: Duration,
}

/// The streams' shared tick and what it finds; clones share one.
#[derive(Debug, Clone)]
pub struct ChangeHub(Arc<Inner>);

impl ChangeHub {
    pub fn new(tick: Duration) -> ChangeHub {
        let (tx, _) = broadcast::channel(LAG);
        ChangeHub(Arc::new(Inner {
            watched: Mutex::default(),
            tx,
            tick,
        }))
    }

    fn watched(&self) -> MutexGuard<'_, Watched> {
        self.0.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the tick runs now.
    pub fn ticking(&self) -> bool {
        self.watched().ticking
    }

    /// A stream of workspace `project`: what each tick finds from now on; the tick starts if it was not running.
    pub fn subscribe(&self, deps: &Shared, project: &str) -> Subscription {
        let rx = self.0.tx.subscribe();
        let mut watched = self.watched();
        *watched.projects.entry(project.to_owned()).or_default() += 1;
        if !watched.ticking {
            watched.ticking = true;
            tokio::spawn(run(self.clone(), Arc::clone(deps)));
        }
        Subscription {
            hub: self.clone(),
            project: project.to_owned(),
            rx,
        }
    }
}

/// One open stream's place in the hub; dropped, its workspace is watched by one stream fewer.
#[derive(Debug)]
pub struct Subscription {
    hub: ChangeHub,
    pub project: String,
    pub rx: broadcast::Receiver<Arc<Changes>>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let mut watched = self.hub.watched();
        if let Some(count) = watched.projects.get_mut(&self.project) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                watched.projects.remove(&self.project);
            }
        }
    }
}

/// The tick: each period, the host's topics and every watched workspace's, the changed ones broadcast. It ends at the
/// first tick that finds no stream open, under the same lock a new stream takes to start it again.
async fn run(hub: ChangeHub, deps: Shared) {
    let mut prints = Fingerprints::default();
    let processes = Processes::default();
    let mut every = interval(hub.0.tick);
    every.set_missed_tick_behavior(MissedTickBehavior::Delay);
    for tick in 0_u64.. {
        every.tick().await;
        let projects: Vec<String> = {
            let mut watched = hub.watched();
            if watched.projects.is_empty() {
                watched.ticking = false;
                return;
            }
            watched.projects.keys().cloned().collect()
        };
        prints.keep(&projects);
        let mut changes = Changes::default();
        // The host's topics and the workspaces' at once: a slow Mimic read never holds back a session's status.
        let workspaces = async {
            let mut all = Vec::with_capacity(projects.len());
            for project in &projects {
                all.push((project, workspace_prints(&deps, &processes, project, tick).await));
            }
            all
        };
        let (host, workspaces) = tokio::join!(host_prints(&deps, tick), workspaces);
        for (topic, print) in host {
            if prints.changed(None, &topic, print) {
                changes.host.push(topic);
            }
        }
        for (project, found) in workspaces {
            for (topic, print) in found {
                if prints.changed(Some(project), &topic, print) {
                    changes.workspaces.entry(project.clone()).or_default().push(topic);
                }
            }
        }
        if !changes.is_empty() {
            let _ = hub.0.tx.send(Arc::new(changes));
        }
    }
}

/// A `changed` event: the topics, as `{"topics": [...]}` (`schema::StreamChanged`).
fn changed_event(topics: &[String]) -> Event {
    Event::default()
        .event("changed")
        .data(stringify(&json!({ "topics": topics })))
}

/// `subscription` as an SSE answer: a `changed` event for each tick that found its workspace's or the host's topics
/// moved, and a `ping` event every `heartbeat` (an event, not a comment: the page takes silence for a dropped stream),
/// until the client goes or stops reading, the stream falls behind the tick, or a heartbeat finds `alive` false.
pub fn changes_response(
    mut subscription: Subscription,
    heartbeat: Duration,
    mut alive: Option<Alive>,
) -> Response {
    let (tx, rx) = mpsc::channel(BACKLOG);
    tokio::spawn(async move {
        let mut beat = interval_at(Instant::now() + heartbeat, heartbeat);
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let event = tokio::select! {
                biased;
                () = tx.closed() => break,
                found = subscription.rx.recv() => match found {
                    Ok(changes) => {
                        let topics = changes.for_project(&subscription.project);
                        if topics.is_empty() {
                            continue;
                        }
                        changed_event(&topics)
                    }
                    // Behind the tick: the stream ends, and the page's reconnect reads everything again.
                    Err(_) => break,
                },
                _ = beat.tick() => {
                    // Logged out or expired since it opened: the stream ends, and a reconnect meets the gate's 401.
                    if alive.as_mut().is_some_and(|alive| !alive()) {
                        break;
                    }
                    Event::default().event("ping").data("{}")
                }
            };
            if tx.try_send(event).is_err() {
                break;
            }
        }
        drop(subscription);
    });
    Sse::new(Pipe(rx)).into_response()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use overlord_core::Error;

    use super::*;

    #[test]
    fn a_stream_is_sent_the_hosts_topics_then_its_workspaces_only() {
        let changes = Changes {
            host: vec!["upgrade".into()],
            workspaces: BTreeMap::from([
                ("/a".to_owned(), vec!["snapshot".to_owned()]),
                ("/b".to_owned(), vec!["todos".to_owned()]),
            ]),
        };
        assert_eq!(changes.for_project("/a"), ["upgrade", "snapshot"]);
        assert_eq!(changes.for_project("/c"), ["upgrade"]);
    }

    #[test]
    fn a_topics_first_print_is_its_baseline_and_only_a_new_print_is_a_change() {
        let mut prints = Fingerprints::default();
        assert!(!prints.changed(Some("/a"), "todos", 1));
        assert!(!prints.changed(Some("/a"), "todos", 1));
        assert!(prints.changed(Some("/a"), "todos", 2));
        assert!(!prints.changed(None, "todos", 2), "the host's topics are apart from a workspace's");
        prints.keep(&[]);
        assert!(!prints.changed(Some("/a"), "todos", 3), "an unwatched workspace starts from a new baseline");
        assert!(prints.changed(None, "todos", 3), "the host's prints are kept");
    }

    #[test]
    fn a_print_follows_the_answer_and_its_failure() {
        let ok = |v: Value| fingerprint(&Ok(v));
        assert_eq!(ok(json!({ "a": 1 })), ok(json!({ "a": 1 })));
        assert_ne!(ok(json!({ "a": 1 })), ok(json!({ "a": 2 })));
        let gone = || fingerprint(&Err(ApiError::from(Error::NotFound("no child for Ann".into()))));
        assert_eq!(gone(), gone());
        assert_ne!(gone(), ok(Value::Null));
    }
}
```

- [ ] **Step 5: Wire the modules**

In `crates/overlord/src/api/mod.rs`, add `pub mod stream;` after `pub mod static_files;` and `pub mod topics;` after
`pub mod token;`. In `crates/overlord/src/api/events.rs`, `struct Pipe(Receiver<Event>);` becomes
`pub(crate) struct Pipe(pub(crate) Receiver<Event>);`. Remove the two `#[allow(dead_code, …)]` Task 1 put on
`todos_summary` and `login_files`.

- [ ] **Step 6: `panel.interval` says what it now does**

In `crates/overlord/src/config/stored.rs`, the `PANEL_INTERVAL` row's note:

```rust
        note: |_| "How often overlordd checks the panel for a change while a page is open, in whole seconds (rounded up).".to_owned(),
```

Run: `just golden-bless config-get`
Expected: `crates/overlord-testkit/goldens/cli/config-get/stdout` rewritten; `git diff` on it shows only that note.

- [ ] **Step 7: Run the tests**

Run: `cargo nextest run -p overlord --test it api_stream`
Expected: PASS (`the_tick_runs_only_while_a_stream_is_open`).
Run: `cargo nextest run -p overlord --lib api::stream`
Expected: PASS (3 tests).
Run: `cargo nextest run -p overlord --test it goldens:: config_settings`
Expected: PASS.

- [ ] **Step 8: Commit**

```bash
git add crates/overlord/src/api/stream.rs crates/overlord/src/api/topics.rs crates/overlord/src/api/mod.rs \
  crates/overlord/src/api/events.rs crates/overlord/src/api/routes/reads.rs crates/overlord/src/api/routes/mcp_auth.rs \
  crates/overlord/src/config/stored.rs crates/overlord-testkit/goldens/cli/config-get/stdout \
  crates/overlord/tests/it/api_stream.rs crates/overlord/tests/it/main.rs
git commit -m "feat(api): a change hub that fingerprints the polled reads while a stream is open"
```

---

### Task 4: `GET /api/stream`

**Files:**
- Create: `crates/overlord/src/api/routes/stream.rs`
- Modify: `crates/overlord/src/api/routes/mod.rs` (`pub mod stream;`, `.merge(stream::router())`)
- Modify: `crates/overlord/src/api/mod.rs:71-84` (`Seams` gains `pub stream: routes::stream::StreamSeams`)
- Modify: `crates/overlord/src/api/routes/events.rs:70` (`session_alive` becomes `pub(crate)`)
- Modify: `crates/overlord/src/api/schema.rs` (after `pub struct Titles`, l. 2990: `StreamChanged`)
- Modify: `openapi.json` (regenerated)
- Test: `crates/overlord/tests/it/api_stream.rs`

**Interfaces:**
- Consumes: `ChangeHub`, `TICK`, `changes_response` (Task 3); `api::events::HEARTBEAT`; `routes::events::session_alive`.
- Produces: `GET /api/stream?project=<key>` (`text/event-stream`, events `changed` with `{"topics": [string]}` and
  `ping` with `{}`); `routes::stream::StreamSeams { pub tick: Option<Duration>, pub heartbeat: Option<Duration> }`;
  `schema::StreamChanged`, generated for the web as `zStreamChanged` (`@/client/zod.gen`).

- [ ] **Step 1: Write the failing route tests** (in `api_stream.rs`: merge the `use` lines below into the file's top
  `use` block — `api_support::{As, Fixture, KEY, TOKEN, app, get, running, send}` becomes one line — and append the rest)

```rust
use std::net::SocketAddr;

use api_support::{As, TOKEN, app, get, running, send};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use overlord::api::openapi::document;
use serde_json::{Value, json};
use tower::ServiceExt as _;

const STREAM: &str = "/api/stream?project=%2Ftest%2Fworkspace";

/// An open stream as the client reads it: its body, and what arrived of the next message.
struct Wire {
    body: Body,
    text: String,
}

impl Wire {
    async fn open(api: &Router) -> Wire {
        let mut req = Request::builder()
            .uri(STREAM)
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
        let res = api.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()["content-type"], "text/event-stream");
        Wire {
            body: res.into_body(),
            text: String::new(),
        }
    }

    /// The next message (its event, its data) within `wait`; `None` when none came.
    async fn next(&mut self, wait: Duration) -> Option<(String, Value)> {
        use axum::body::HttpBody as _;
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            if let Some(end) = self.text.find("\n\n") {
                let block: String = self.text.drain(..end + 2).collect();
                if block.starts_with(':') {
                    continue;
                }
                let field = |name: &str| {
                    block
                        .lines()
                        .find_map(|l| l.strip_prefix(name)?.strip_prefix(": ").map(str::to_owned))
                };
                let data = field("data").unwrap_or_default();
                return Some((field("event").unwrap_or_default(), serde_json::from_str(&data).unwrap()));
            }
            let read = std::future::poll_fn(|cx| std::pin::Pin::new(&mut self.body).poll_frame(cx));
            let frame = tokio::time::timeout_at(deadline, read).await.ok()??;
            if let Ok(data) = frame.unwrap().into_data() {
                self.text.push_str(std::str::from_utf8(&data).unwrap());
            }
        }
    }

    /// The topics of the next `changed` event within `wait`, pings skipped; `None` when none came.
    async fn changed(&mut self, wait: Duration) -> Option<Vec<String>> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let (event, data) = self.next(left).await?;
            if event == "changed" {
                return Some(serde_json::from_value(data["topics"].clone()).unwrap());
            }
        }
    }
}

/// The API over `f` with a 20 ms tick.
fn api(f: &Fixture) -> Router {
    let mut deps = f.deps();
    deps.seams.stream.tick = Some(Duration::from_millis(20));
    app(deps)
}

#[tokio::test]
async fn needs_a_caller_and_a_workspace() {
    let f = Fixture::new();
    let api = api(&f);
    let anonymous = send(&api, Method::GET, STREAM, &As::Nobody, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(get(&api, "/api/stream").await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn names_a_topic_once_its_read_changes_and_only_then() {
    let f = Fixture::new();
    let api = api(&f);
    let mut wire = Wire::open(&api).await;
    // The first tick is the baseline; ticks that find nothing moved send nothing.
    assert_eq!(wire.changed(Duration::from_millis(300)).await, None);
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Ann".into(), Some(running("/s/ann.jsonl")));
    let topics = wire.changed(Duration::from_secs(5)).await.expect("Ann's start is named");
    assert!(topics.contains(&"status:Ann".to_owned()), "{topics:?}");
    assert!(topics.contains(&"sessions".to_owned()), "{topics:?}");
    for unmoved in ["status:Bob", "titles:Ann", "todos", "upgrade", "mcp-auth"] {
        assert!(!topics.contains(&unmoved.to_owned()), "{unmoved} in {topics:?}");
    }
    assert_eq!(wire.changed(Duration::from_millis(300)).await, None);
}

#[tokio::test]
async fn pings_every_heartbeat() {
    let f = Fixture::new();
    let mut deps = f.deps();
    deps.seams.stream.heartbeat = Some(Duration::from_millis(30));
    let api = app(deps);
    let mut wire = Wire::open(&api).await;
    assert_eq!(wire.next(Duration::from_secs(2)).await, Some(("ping".to_owned(), json!({}))));
}

#[test]
fn the_document_names_the_changed_event() {
    assert_eq!(
        document()["paths"]["/api/stream"]["get"]["responses"]["200"]["content"]["text/event-stream"]["schema"],
        json!({ "$ref": "#/components/schemas/StreamChanged" })
    );
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run -p overlord --test it api_stream`
Expected: FAIL to compile: "no field `stream` on type `Seams`".

- [ ] **Step 3: Implement the route** (`crates/overlord/src/api/routes/stream.rs`)

```rust
//! `GET /stream`: one front's change stream ([`crate::api::stream`]): `changed` events naming the topics whose reads
//! moved, for its workspace and the host, and a `ping` every heartbeat, for as long as its caller may read.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::Extension;
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;

use super::events::session_alive;
use crate::api::events::HEARTBEAT;
use crate::api::extract::Query;
use crate::api::gate::read;
use crate::api::schema::{self, Project};
use crate::api::stream::{ChangeHub, TICK, changes_response};
use crate::api::{ApiDeps, ApiError, Call, Reply, Shared};

/// What this group may be handed instead of its production default: a shorter tick and heartbeat.
#[derive(Debug, Default, Clone)]
pub struct StreamSeams {
    /// [`TICK`] by default.
    pub tick: Option<Duration>,
    /// [`HEARTBEAT`] by default.
    pub heartbeat: Option<Duration>,
}

/// The app's one hub, built on the first stream from the deps it reads with.
#[derive(Debug, Clone, Default)]
struct Hub(Arc<OnceLock<ChangeHub>>);

impl Hub {
    fn get(&self, deps: &ApiDeps) -> &ChangeHub {
        self.0
            .get_or_init(|| ChangeHub::new(deps.seams.stream.tick.unwrap_or(TICK)))
    }
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(read().on(routes!(stream).layer(Extension(Hub::default()))))
}

#[utoipa::path(
    get,
    path = "/stream",
    tag = "events",
    params(Project),
    responses(
        (status = 200, description = "The reads of the workspace and of the host that changed, as `changed` events naming their topics (`snapshot`, `sessions`, `todos`, `processes`, `usage`, `upgrade`, `preflight`, `mcp-auth`, `mimic`, and per session `status:<session>` and `titles:<session>`), and a `ping` event every 15 s", body = schema::StreamChanged, content_type = "text/event-stream"),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn stream(
    call: Call,
    Extension(hub): Extension<Hub>,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let subscription = hub.get(&call.deps).subscribe(&call.deps, &project);
    let heartbeat = call.deps.seams.stream.heartbeat.unwrap_or(HEARTBEAT);
    let alive = session_alive(&call.deps, call.principal.as_ref());
    Ok(Reply::raw(changes_response(subscription, heartbeat, alive)))
}
```

In `routes/events.rs`: `fn session_alive(` → `pub(crate) fn session_alive(`. In `routes/mod.rs`: `pub mod stream;` after
`pub mod sources;`, and `.merge(stream::router())` after `.merge(events::router())`. In `api/mod.rs`'s `Seams`, after
`pub titles: routes::titles::TitlesSeams,`: `pub stream: routes::stream::StreamSeams,`.

In `api/schema.rs`, after `pub struct Titles { … }`:

```rust
/// A `changed` event of `GET /stream`: the topics whose reads changed since the stream's last event.
#[derive(Debug, Serialize, ToSchema)]
pub struct StreamChanged {
    /// `snapshot`, `sessions`, `todos`, `processes`, `usage`, `upgrade`, `preflight`, `mcp-auth`, `mimic`; per session `status:<session>` and `titles:<session>`
    pub topics: Vec<String>,
}
```

- [ ] **Step 4: Regenerate the document**

Run: `just openapi`
Expected: `openapi.json` gains `/api/stream` and `components.schemas.StreamChanged`; `git diff --stat` shows only it.

- [ ] **Step 5: Run the tests**

Run: `cargo nextest run -p overlord --test it api_stream api_openapi api_session_reads`
Expected: PASS (`api_session_reads`' `is_refused_on_every_route_the_allowlist_leaves_out_writes_first` walks every
route of the document, so it now also finds `/stream` refused to a session's token).

- [ ] **Step 6: Commit**

```bash
git add crates/overlord/src/api/routes/stream.rs crates/overlord/src/api/routes/mod.rs crates/overlord/src/api/mod.rs \
  crates/overlord/src/api/routes/events.rs crates/overlord/src/api/schema.rs openapi.json crates/overlord/tests/it/api_stream.rs
git commit -m "feat(api): GET /api/stream, one change stream per front"
```

---

### Task 5: The web's change stream: topic map, hook, and a test double

**Files:**
- Create: `web/src/test/fakeEventSource.ts`
- Modify: `web/src/test/setup.ts` (stub `EventSource` before every unit test)
- Create: `web/src/features/shell/changes.ts`, `web/src/features/shell/changes.test.ts`
- Create: `web/src/features/shell/useChangeStream.ts`, `web/src/features/shell/useChangeStream.test.tsx`
- Modify: `web/src/features/chat/navigator/useTitles.ts:58` (export `titlesKey`, use it in the query key)
- Modify: `web/src/features/settings/MimicCard.tsx` (`function mimicQuery` → `export function mimicQuery`: Precondition 2)

**Interfaces:**
- Consumes: `zStreamChanged` (generated by `bun run gen` from Task 4's `openapi.json`); the query factories
  `snapshotQuery` (`@/lib/snapshot`), `sessionsQuery` (`./query`), `todosKey` (`@/lib/todos`), `sessionStatusQuery`
  (`@/features/chat/query`), `processesQuery`, `usageStatusQuery`, `upgradeQuery`, `preflightQuery`,
  `mcpLoginsQuery` (`@/features/settings/McpLogins`), `mimicQuery` (`@/features/settings/MimicCard`).
- Produces:
  - `titlesKey(session: string, project: string): readonly ["chat-titles", string, string]` (`useTitles.ts`)
  - `changedTopics(data: string): readonly string[]`, `topicKeys(project: string, topic: string): readonly QueryKey[]`,
    `invalidateTopics(queryClient: QueryClient, project: string, topics: readonly string[]): Promise<void>` (`changes.ts`)
  - `RETRY_MS = 3_000`, `SILENT_MS = 35_000`, `type StreamState = { readonly lostSince: number | null }`,
    `StreamStateContext` (default `{ lostSince: null }`), `useChangeStream(project: string): StreamState` (`useChangeStream.ts`)
  - `FakeEventSource` with static `all`, `last()`, and `open()`, `emit(name, data)`, `fail(refused?)`, `close()`,
    fields `url`, `withCredentials`, `closed`, `readyState` (`@/test/fakeEventSource`)

- [ ] **Step 1: The test double** (`web/src/test/fakeEventSource.ts`)

```ts
/**
 * A fake `EventSource` (jsdom has none): the test opens it, sends it named events, fails it, and sees the code's own
 * `close`. Every one built since the last reset is in `FakeEventSource.all`; `src/test/setup.ts` stubs the global with
 * it before each test.
 */
export class FakeEventSource {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSED = 2;
  static all: FakeEventSource[] = [];

  /** The newest one built. */
  static last(): FakeEventSource {
    const source = FakeEventSource.all.at(-1);
    if (source === undefined) {
      throw new Error("no EventSource was opened");
    }
    return source;
  }

  readonly url: string;
  readonly withCredentials: boolean;
  readonly listeners = new Map<string, ((event: MessageEvent) => void)[]>();
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  readyState = FakeEventSource.CONNECTING;
  closed = false;

  constructor(url: string, init?: EventSourceInit) {
    this.url = url;
    this.withCredentials = init?.withCredentials ?? false;
    FakeEventSource.all.push(this);
  }

  addEventListener(name: string, fn: (event: MessageEvent) => void): void {
    this.listeners.set(name, [...(this.listeners.get(name) ?? []), fn]);
  }

  /** The connection answered. */
  open(): void {
    this.readyState = FakeEventSource.OPEN;
    this.onopen?.();
  }

  /** One message: its event name and data. */
  emit(name: string, data: string): void {
    for (const fn of this.listeners.get(name) ?? []) {
      fn({ data, lastEventId: "" } as MessageEvent);
    }
  }

  /** The connection lost: the browser retries it itself (`CONNECTING`), or, `refused` (a non-200), gives up (`CLOSED`). */
  fail(refused = false): void {
    this.readyState = refused ? FakeEventSource.CLOSED : FakeEventSource.CONNECTING;
    this.onerror?.();
  }

  close(): void {
    this.closed = true;
    this.readyState = FakeEventSource.CLOSED;
  }
}
```

In `web/src/test/setup.ts`, import `vi` with the other vitest names and the double, and stub it first thing in the
`beforeEach` (vitest's `unstubGlobals: true` restores the global after each test):

```ts
import { afterEach, beforeEach, vi } from "vitest";
import { FakeEventSource } from "./fakeEventSource";
```

```ts
beforeEach(() => {
  FakeEventSource.all = [];
  vi.stubGlobal("EventSource", FakeEventSource);
  stubMatchMedia(false);
  takeUnmatched();
  serve({});
});
```

- [ ] **Step 2: Write the failing tests**

`web/src/features/shell/changes.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { sessionStatusQuery } from "@/features/chat/query";
import { titlesKey } from "@/features/chat/navigator/useTitles";
import { processesQuery } from "@/features/processes/query";
import { mimicQuery } from "@/features/settings/MimicCard";
import { preflightQuery } from "@/features/setup/query";
import { todosKey } from "@/lib/todos";
import { changedTopics, topicKeys } from "./changes";

const P = "/p";

describe("a change's topics", () => {
  it("reads the topics of a changed event, and nothing from data that does not fit", () => {
    expect(changedTopics('{"topics":["snapshot","status:w1:p1"]}')).toEqual(["snapshot", "status:w1:p1"]);
    expect(changedTopics("not json")).toEqual([]);
    expect(changedTopics('{"topic":"snapshot"}')).toEqual([]);
  });

  it("maps a topic to its read's query, a session's after the first colon, and an unknown topic to none", () => {
    expect(topicKeys(P, "processes")).toEqual([processesQuery(P).queryKey]);
    expect(topicKeys(P, "todos")).toEqual([todosKey(P)]);
    expect(topicKeys(P, "status:w1:p1")).toEqual([sessionStatusQuery("w1:p1", P).queryKey]);
    expect(topicKeys(P, "titles:Ann")).toEqual([titlesKey("Ann", P)]);
    expect(topicKeys(P, "coming-soon")).toEqual([]);
    expect(topicKeys(P, "coming:soon")).toEqual([]);
  });

  it("reads the preflight again when Mimic's state moves: the preflight's own print is local", () => {
    expect(topicKeys(P, "mimic")).toEqual([mimicQuery(P).queryKey, preflightQuery.queryKey]);
  });
});
```

`web/src/features/shell/useChangeStream.test.tsx`:

```tsx
import { QueryClient, QueryClientProvider, type QueryKey } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { sessionStatusQuery } from "@/features/chat/query";
import { processesQuery } from "@/features/processes/query";
import { snapshotQuery } from "@/lib/snapshot";
import { FakeEventSource } from "@/test/fakeEventSource";
import { RETRY_MS, SILENT_MS, useChangeStream } from "./useChangeStream";

const P = "/p";
const SNAPSHOT: QueryKey = snapshotQuery(P).queryKey;
const PROCESSES: QueryKey = processesQuery(P).queryKey;
const STATUS: QueryKey = sessionStatusQuery("w1:p1", P).queryKey;

/** The hook over a client holding three reads, none stale. */
function mount() {
  const queryClient = new QueryClient();
  for (const key of [SNAPSHOT, PROCESSES, STATUS]) {
    queryClient.setQueryData(key, {});
  }
  const wrapper = ({ children }: { readonly children: ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );
  const hook = renderHook(() => useChangeStream(P), { wrapper });
  const stale = (key: QueryKey) => queryClient.getQueryState(key)?.isInvalidated;
  return { hook, stale };
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("the change stream", () => {
  it("opens one stream for the workspace, with its credentials, and closes it on unmount", () => {
    const { hook } = mount();
    expect(FakeEventSource.all).toHaveLength(1);
    const source = FakeEventSource.last();
    expect(source.url).toBe("/api/stream?project=%2Fp");
    expect(source.withCredentials).toBe(true);
    hook.unmount();
    expect(source.closed).toBe(true);
  });

  it("makes stale the queries of the topics a change names, and no other", async () => {
    const { stale } = mount();
    const source = FakeEventSource.last();
    act(() => {
      source.open();
      source.emit("changed", JSON.stringify({ topics: ["snapshot", "status:w1:p1", "coming-soon"] }));
    });
    await waitFor(() => expect(stale(SNAPSHOT)).toBe(true));
    expect(stale(STATUS)).toBe(true);
    expect(stale(PROCESSES)).toBe(false);
  });

  it("reads nothing again at the first open, everything at a reopen after a drop", async () => {
    const { hook, stale } = mount();
    const source = FakeEventSource.last();
    act(() => source.open());
    expect(stale(PROCESSES)).toBe(false);
    expect(hook.result.current.lostSince).toBeNull();
    act(() => source.fail());
    expect(hook.result.current.lostSince).not.toBeNull();
    act(() => source.open());
    await waitFor(() => expect(stale(PROCESSES)).toBe(true));
    expect(stale(SNAPSHOT)).toBe(true);
    expect(hook.result.current.lostSince).toBeNull();
  });

  it("opens a new stream after a refusal, once RETRY_MS has passed", () => {
    vi.useFakeTimers();
    mount();
    const first = FakeEventSource.last();
    act(() => first.fail(true));
    expect(first.closed).toBe(true);
    act(() => vi.advanceTimersByTime(RETRY_MS - 1));
    expect(FakeEventSource.all).toHaveLength(1);
    act(() => vi.advanceTimersByTime(1));
    expect(FakeEventSource.all).toHaveLength(2);
  });

  it("drops a stream silent past SILENT_MS, a ping keeping it, and opens another", () => {
    vi.useFakeTimers();
    const { hook } = mount();
    const first = FakeEventSource.last();
    act(() => first.open());
    act(() => vi.advanceTimersByTime(SILENT_MS - 1));
    act(() => first.emit("ping", "{}"));
    act(() => vi.advanceTimersByTime(SILENT_MS - 1));
    expect(first.closed).toBe(false);
    act(() => vi.advanceTimersByTime(1));
    expect(first.closed).toBe(true);
    expect(hook.result.current.lostSince).not.toBeNull();
    act(() => vi.advanceTimersByTime(RETRY_MS));
    expect(FakeEventSource.all).toHaveLength(2);
  });

  it("holds no stream while the tab is hidden, and reads everything again once it is shown", async () => {
    const { hook, stale } = mount();
    const first = FakeEventSource.last();
    act(() => first.open());
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(first.closed).toBe(true);
    expect(hook.result.current.lostSince).toBeNull();
    visibility.mockReturnValue("visible");
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(FakeEventSource.all).toHaveLength(2);
    act(() => FakeEventSource.last().open());
    await waitFor(() => expect(stale(PROCESSES)).toBe(true));
  });
});
```

- [ ] **Step 3: Run them to see them fail**

Run: `cd web && bun run test src/features/shell/changes.test.ts src/features/shell/useChangeStream.test.tsx`
Expected: FAIL: "Failed to resolve import "./changes"" and "./useChangeStream".

- [ ] **Step 4: Implement**

In `web/src/features/chat/navigator/useTitles.ts`, after `titleId`:

```ts
/** The root of a session's titles queries: the change stream's `titles:<session>` invalidates it. */
export function titlesKey(session: string, project: string) {
  return ["chat-titles", session, project] as const;
}
```

and the query's key becomes `queryKey: [...titlesKey(session, project), ids],`.

`web/src/features/shell/changes.ts`:

```ts
/**
 * What a change stream's topic (`crates/overlord/src/api/topics.rs`) makes stale on this front: the query of the read
 * it follows. A topic this front reads nothing of maps to no query.
 */
import type { QueryClient, QueryKey } from "@tanstack/react-query";
import { zStreamChanged } from "@/client/zod.gen";
import { titlesKey } from "@/features/chat/navigator/useTitles";
import { sessionStatusQuery } from "@/features/chat/query";
import { processesQuery } from "@/features/processes/query";
import { mcpLoginsQuery } from "@/features/settings/McpLogins";
import { mimicQuery } from "@/features/settings/MimicCard";
import { preflightQuery } from "@/features/setup/query";
import { upgradeQuery } from "@/features/upgrade/query";
import { usageStatusQuery } from "@/features/usage/query";
import { snapshotQuery } from "@/lib/snapshot";
import { todosKey } from "@/lib/todos";
import { sessionsQuery } from "./query";

/** The topics one `changed` event names (`StreamChanged`); none when its data does not fit. */
export function changedTopics(data: string): readonly string[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(data);
  } catch {
    return [];
  }
  const read = zStreamChanged.safeParse(parsed);
  return read.success ? read.data.topics : [];
}

/**
 * The queries topic `topic` makes stale in workspace `project`. A per-session topic is `status:<session>` or
 * `titles:<session>`: the session's name follows the first colon, and may hold colons of its own.
 */
export function topicKeys(project: string, topic: string): readonly QueryKey[] {
  const colon = topic.indexOf(":");
  if (colon !== -1) {
    const session = topic.slice(colon + 1);
    switch (topic.slice(0, colon)) {
      case "status":
        return [sessionStatusQuery(session, project).queryKey];
      case "titles":
        return [titlesKey(session, project)];
      default:
        return [];
    }
  }
  switch (topic) {
    case "snapshot":
      return [snapshotQuery(project).queryKey];
    case "sessions":
      return [sessionsQuery(project).queryKey];
    case "todos":
      return [todosKey(project)];
    case "processes":
      return [processesQuery(project).queryKey];
    case "usage":
      return [usageStatusQuery(project).queryKey];
    case "upgrade":
      return [upgradeQuery.queryKey];
    case "preflight":
      return [preflightQuery.queryKey];
    case "mcp-auth":
      return [mcpLoginsQuery().queryKey];
    case "mimic":
      // Mimic coming up or going is also what the setup's preflight waits on; its own print is local (topics.rs).
      return [mimicQuery(project).queryKey, preflightQuery.queryKey];
    default:
      return [];
  }
}

/** Every query `topics` make stale, invalidated: the ones on screen are read again at once. */
export async function invalidateTopics(
  queryClient: QueryClient,
  project: string,
  topics: readonly string[],
): Promise<void> {
  await Promise.all(
    topics
      .flatMap((topic) => topicKeys(project, topic))
      .map((queryKey) => queryClient.invalidateQueries({ queryKey })),
  );
}
```

`web/src/features/shell/useChangeStream.ts`:

```ts
import { useQueryClient } from "@tanstack/react-query";
import { createContext, useEffect, useState } from "react";
import { env } from "@/env";
import { changedTopics, invalidateTopics } from "./changes";

/** How long after a refused or silent stream the next one is opened. */
export const RETRY_MS = 3_000;
/** Silence past two of overlordd's 15 s pings, with a margin: the connection is taken as dropped. */
export const SILENT_MS = 35_000;

/** Since when the change stream has been down (dropped, refused or silent) without opening again; null while open. */
export type StreamState = { readonly lostSince: number | null };

/** The shell's change stream's state, which the not-answering banner and the footer read; open outside a shell. */
export const StreamStateContext = createContext<StreamState>({ lostSince: null });

/**
 * Workspace `project`'s change stream (`GET /api/stream`): each `changed` event invalidates its topics' queries, so a
 * page reads again only what overlordd says changed. The first open invalidates nothing; an open that follows a time
 * without a stream (a drop, a hidden tab) invalidates every query. The browser reopens a dropped stream itself; one it
 * gives up on (a refusal) or one silent past `SILENT_MS` is closed here and opened again after `RETRY_MS`. A hidden tab
 * holds no stream: a browser opens at most 6 HTTP/1.1 connections per origin, the chats' streams among them.
 */
export function useChangeStream(project: string): StreamState {
  const queryClient = useQueryClient();
  const [lostSince, setLostSince] = useState<number | null>(null);
  useEffect(() => {
    let source: EventSource | null = null;
    let retry: number | undefined;
    let watchdog: number | undefined;
    /** Whether the next open follows a time without a stream, and so reads everything again. */
    let missed = false;
    let stopped = false;
    const lost = (): void => setLostSince((since) => since ?? Date.now());
    const close = (): void => {
      source?.close();
      source = null;
      clearTimeout(watchdog);
      clearTimeout(retry);
    };
    const reopen = (): void => {
      close();
      lost();
      retry = window.setTimeout(connect, RETRY_MS);
    };
    const heard = (): void => {
      clearTimeout(watchdog);
      watchdog = window.setTimeout(reopen, SILENT_MS);
    };
    const connect = (): void => {
      if (stopped) {
        return;
      }
      if (document.visibilityState === "hidden") {
        missed = true;
        return;
      }
      const query = new URLSearchParams({ project });
      const es = new EventSource(`${env.VITE_OVERLORD_API ?? ""}/api/stream?${query}`, {
        withCredentials: true,
      });
      source = es;
      heard();
      es.onopen = () => {
        heard();
        setLostSince(null);
        if (missed) {
          void queryClient.invalidateQueries();
        }
        missed = true;
      };
      es.onerror = () => {
        lost();
        if (es.readyState === EventSource.CLOSED) {
          reopen();
        }
      };
      es.addEventListener("ping", heard);
      es.addEventListener("changed", (event) => {
        heard();
        void invalidateTopics(queryClient, project, changedTopics(event.data));
      });
    };
    const onVisibility = (): void => {
      if (document.visibilityState === "hidden") {
        close();
        missed = true;
        setLostSince(null);
      } else if (source === null) {
        clearTimeout(retry);
        connect();
      }
    };
    document.addEventListener("visibilitychange", onVisibility);
    connect();
    return () => {
      stopped = true;
      document.removeEventListener("visibilitychange", onVisibility);
      close();
    };
  }, [project, queryClient]);
  return { lostSince };
}
```

- [ ] **Step 5: Run the tests**

Run: `cd web && bun run test src/features/shell/changes.test.ts src/features/shell/useChangeStream.test.tsx src/features/chat`
Expected: PASS (the chat tests: `useTitles.test.tsx` and `useSessionEvents.test.tsx`, whose own `FakeSource` stub
replaces the global one).

- [ ] **Step 6: Commit**

```bash
git add web/src/test/fakeEventSource.ts web/src/test/setup.ts web/src/features/shell/changes.ts \
  web/src/features/shell/changes.test.ts web/src/features/shell/useChangeStream.ts \
  web/src/features/shell/useChangeStream.test.tsx web/src/features/chat/navigator/useTitles.ts \
  web/src/features/settings/MimicCard.tsx
git commit -m "feat(web): a change stream hook that invalidates the queries of the topics overlordd names"
```

---

### Task 6: The shell holds the stream; the banner and the footer follow it

**Files:**
- Modify: `web/src/features/shell/Shell.tsx` (imports l. 46, 53; `ShellView` l. 72-98; `useRailLinks` l. 121-133; `Shell` l. 313-331, 461, 468, 519)
- Modify: `web/src/features/shell/NotAnswering.tsx` (whole file), `NotAnswering.stories.tsx` (whole file), `notAnswering.test.tsx` (whole file)
- Modify: `web/src/features/shell/Footer.tsx:56,107-117`, `Footer.stories.tsx:1-55,102-110`, `footer.test.tsx:86-95,148-160`
- Modify: `web/src/features/shell/shell.test.tsx` (one new test)
- Modify: `web/src/lib/snapshot.ts:14-49`, `web/src/features/shell/query.ts:8-15`, `web/src/lib/todos.ts:5,63,79,94`

**Interfaces:**
- Consumes: `useChangeStream`, `StreamStateContext` (Task 5); `FakeEventSource`.
- Produces: `NotAnswering()` (no props); `useNotAnswering(): Silence | null`; `type Silence = { readonly since: number }`;
  `DOWN_AFTER_MS` (30 s, unchanged); `Footer({ onSettings })`; `LOADER_FRESH_MS = 2_000` (`@/lib/snapshot`, replaces
  `POLLED_FRESH_MS`); `snapshotPoll`, `snapshotEvery` and `SNAPSHOT_INTERVAL_DEFAULT_MS` deleted.

- [ ] **Step 1: Write the failing tests**

Replace `web/src/features/shell/notAnswering.test.tsx`:

```tsx
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeEventSource } from "@/test/fakeEventSource";
import { DOWN_AFTER_MS, NotAnswering } from "./NotAnswering";
import { StreamStateContext, useChangeStream } from "./useChangeStream";

/** The banner under the shell's change stream, without the rest of the shell. */
function Banner() {
  const stream = useChangeStream("/test/workspace");
  return (
    <StreamStateContext.Provider value={stream}>
      <NotAnswering />
    </StreamStateContext.Provider>
  );
}

function renderBanner(): void {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Banner />
    </QueryClientProvider>,
  );
}

async function advance(ms: number): Promise<void> {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

function banner(): HTMLElement | null {
  return screen.queryByRole("alert");
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("NotAnswering", () => {
  it("stays hidden while the stream is open, and through a drop shorter than the delay", async () => {
    renderBanner();
    const stream = FakeEventSource.last();
    act(() => stream.open());
    await advance(2 * DOWN_AFTER_MS);
    expect(banner()).toBeNull();
    act(() => stream.fail());
    await advance(DOWN_AFTER_MS - 1000);
    expect(banner()).toBeNull();
    act(() => stream.open());
    await advance(2 * DOWN_AFTER_MS);
    expect(banner()).toBeNull();
  });

  it("shows once the stream has been down for the whole delay, and goes when it opens again", async () => {
    renderBanner();
    act(() => FakeEventSource.last().open());
    // overlordd stops: the stream drops, then every reopen is refused.
    act(() => FakeEventSource.last().fail(true));
    await advance(DOWN_AFTER_MS - 1000);
    expect(banner()).toBeNull();
    await advance(2000);
    const shown = banner();
    expect(shown?.textContent).toMatch(/^Overlord isn't answering \(since \d{1,2}:\d\d[^)]*\)\./u);
    expect(shown?.textContent).toContain("The page shows the last data it got.");
    expect(shown?.textContent).toContain("The connection to it failed");
    act(() => FakeEventSource.last().open());
    await advance(1000);
    expect(banner()).toBeNull();
  });

  it("shows when the first stream never opens", async () => {
    renderBanner();
    act(() => FakeEventSource.last().fail(true));
    await advance(DOWN_AFTER_MS + 1000);
    expect(banner()).not.toBeNull();
  });

  it("goes for this silence when dismissed, and says the next one again", async () => {
    renderBanner();
    act(() => FakeEventSource.last().fail(true));
    await advance(DOWN_AFTER_MS + 1000);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss the connection warning" }));
    expect(banner()).toBeNull();
    act(() => FakeEventSource.last().open());
    act(() => FakeEventSource.last().fail(true));
    await advance(DOWN_AFTER_MS + 1000);
    expect(banner()).not.toBeNull();
  });
});
```

In `web/src/features/shell/shell.test.tsx`, add `import { FakeEventSource } from "@/test/fakeEventSource";` and, in
`describe("the signed-in shell", …)`:

```tsx
  it("opens one change stream, for its workspace", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/tasks");
    expect(await screen.findByText("the page")).toBeTruthy();
    expect(FakeEventSource.all.map((s) => s.url)).toEqual(["/api/stream?project=%2Ftest%2Fworkspace"]);
  });
```

In `web/src/features/shell/footer.test.tsx`, the `footerStatus` case's silence loses its `failure`:

```tsx
    const silence = { since: new Date(2026, 0, 1, 6, 31).getTime() };
```

- [ ] **Step 2: Run them to see them fail**

Run: `cd web && bun run test src/features/shell`
Expected: FAIL: the old `NotAnswering` ignores the stream (it watches the snapshot, an unrouted `GET /api/snapshot`
here), so no banner shows after a stream failure; the shell test finds `FakeEventSource.all` empty (the shell opens no
stream yet). The footer case passes either way: vitest does not type-check, and the next steps make the type match.

- [ ] **Step 3: Implement `NotAnswering.tsx`** (whole file)

```tsx
import { CloudOffIcon, XIcon } from "lucide-react";
import { useContext, useState } from "react";
import { Button } from "@/components/ui/button";
import { useNow } from "@/lib/now";
import { clockTime } from "@/lib/time";
import { StreamStateContext } from "./useChangeStream";

/** How long the change stream stays down, while the page keeps reopening it, before overlordd counts as silent. */
export const DOWN_AFTER_MS = 30_000;

/** Since when overlordd has gone unanswered, once that counts as not answering. */
export type Silence = { readonly since: number };

/**
 * Whether overlordd stopped answering: the shell's change stream (`useChangeStream`) has been down `DOWN_AFTER_MS` —
 * dropped, refused or silent, and not opened again. A tab in the background closes its stream and starts afresh when
 * shown, so its time away never counts. `null` while overlordd answers.
 */
export function useNotAnswering(): Silence | null {
  const { lostSince } = useContext(StreamStateContext);
  const now = useNow();
  if (lostSince === null || now - lostSince < DOWN_AFTER_MS) {
    return null;
  }
  return { since: lostSince };
}

/** The shell's banner while overlordd is not answering. No Retry: the stream keeps reopening, and it goes at the first open. */
export function NotAnswering() {
  const silence = useNotAnswering();
  // Dismissed for this silence only: the next one, or the next visit, says it again.
  const [dismissed, setDismissed] = useState<number | null>(null);
  if (silence === null || silence.since === dismissed) {
    return null;
  }
  return (
    <div
      className="flex items-start gap-3 border-b border-warn-border bg-warn-soft px-4 py-2 text-sm text-warn"
      role="alert"
    >
      <CloudOffIcon aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
      <p className="min-w-0 flex-1 text-pretty">
        <span className="font-semibold">
          Overlord isn't answering (since {clockTime(silence.since)}).
        </span>{" "}
        The page shows the last data it got. The connection to it failed: overlordd may be stopped, or this device
        offline.
      </p>
      <Button
        aria-label="Dismiss the connection warning"
        className="shrink-0"
        onClick={() => setDismissed(silence.since)}
        size="icon-sm"
        title="Dismiss"
        variant="ghost"
      >
        <XIcon aria-hidden="true" />
      </Button>
    </div>
  );
}
```

- [ ] **Step 4: `Footer.tsx` reads the stream**

The `Footer` props shrink to `onSettings` (its `project` and `enabled` fed only the silence):

```tsx
export function Footer({
  onSettings,
}: {
  /** Opens the settings modal over the page. */
  readonly onSettings: () => void;
}) {
  const silence = useNotAnswering();
```

(the rest of the body is unchanged). In `footer.test.tsx`'s `renderFooter`, `<Footer enabled onSettings={() => (settingsAsked += 1)} project={PROJECT} />`
becomes `<Footer onSettings={() => (settingsAsked += 1)} />`.

`Footer.stories.tsx`: drop the `QueryClient` and `snapshotQuery` imports and the `silent` function; add
`import { StreamStateContext } from "./useChangeStream";`; `InSidebar` takes the stream's state:

```tsx
/** The footer as the shell draws it: at the foot of the sidebar, open or collapsed to its rail, under a stream down since `lostSince`. */
function InSidebar({
  open,
  lostSince = null,
}: {
  readonly open: boolean;
  readonly lostSince?: number | null;
}) {
  return (
    <StreamStateContext.Provider value={{ lostSince }}>
      <SidebarProvider className="min-h-96" defaultOpen={open}>
        <Sidebar collapsible="icon">
          <SidebarFooter className="mt-auto">
            <Footer onSettings={fn()} />
          </SidebarFooter>
        </Sidebar>
      </SidebarProvider>
    </StreamStateContext.Provider>
  );
}
```

and the `NotAnswering` story:

```tsx
export const NotAnswering: Story = {
  args: { lostSince: Date.now() - 5 * 60_000 },
  parameters: { api: { "GET /api/upgrade": CURRENT } },
};
```

`NotAnswering.stories.tsx` (whole file):

```tsx
import type { Meta, StoryObj } from "@storybook/react-vite";
import { NotAnswering } from "./NotAnswering";
import { StreamStateContext } from "./useChangeStream";

const meta = {
  component: NotAnswering,
  decorators: [
    (Story) => (
      <StreamStateContext.Provider value={{ lostSince: Date.now() - 5 * 60_000 }}>
        <div className="w-[min(60rem,100vw)]">
          <Story />
        </div>
      </StreamStateContext.Provider>
    ),
  ],
  parameters: { docs: { story: { inline: false } }, layout: "padded" },
  title: "Features/Shell/NotAnswering",
} satisfies Meta<typeof NotAnswering>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The change stream down for five minutes: overlordd stopped, or this device offline. */
export const ConnectionLost: Story = {};
```

- [ ] **Step 5: `lib/snapshot.ts` loses the poll**

Replace lines 14-49 (from `const readSnapshot` to the end of `snapshotPoll`) with:

```ts
const readSnapshot = sdkQuery(getApiSnapshot, getApiSnapshotQueryKey);

/**
 * How long a read stays fresh for a route's loader and the page or card that mounts after it, so a navigation asks
 * overlordd once; the shell's change stream (`useChangeStream`) makes it stale whenever overlordd says it changed.
 */
export const LOADER_FRESH_MS = 2_000;

/**
 * The snapshot's one query: every page, the shell and a chat read the same payload under the same key, a route's loader
 * warms it, a mutation invalidates it through `snapshotQuery(project).queryKey`, and so does the change stream's
 * `snapshot` topic. It carries no poll.
 */
export function snapshotQuery(project: string) {
  return queryOptions({ ...readSnapshot({ query: { project } }), staleTime: LOADER_FRESH_MS });
}
```

In `web/src/features/shell/query.ts`: `import { LOADER_FRESH_MS } from "@/lib/snapshot";`, `staleTime: LOADER_FRESH_MS`,
and the `sessionsQuery` doc becomes "The workspace's sessions with their profile, whether each is the main one, runs and
works; the change stream's `sessions` topic makes it stale." In `web/src/lib/todos.ts`: the import becomes
`import { LOADER_FRESH_MS } from "./snapshot";` and the three `staleTime: POLLED_FRESH_MS` become `staleTime: LOADER_FRESH_MS`.

- [ ] **Step 6: `Shell.tsx` holds the stream**

- Line 46: `import { readPanel, shown, snapshotEvery, snapshotPoll } from "@/lib/snapshot";` becomes `import { readPanel, shown, snapshotQuery } from "@/lib/snapshot";`; add `import { StreamStateContext, useChangeStream } from "./useChangeStream";`.
- `ShellView`: delete `readonly interval: number;` and, in `shellView`, `interval: snapshot.interval,`.
- `useRailLinks`' todos query: delete `refetchInterval: snapshotEvery(view?.interval),`.
- In `Shell`, the snapshot query and its comment become:

```tsx
  // The main session, its state and the workspace's words, from the snapshot every page reads under the
  // same key. No poll: the change stream re-reads it, the todos and the sessions when overlordd says they changed, and
  // its state drives the not-answering banner and the footer's dot.
  const stream = useChangeStream(project);
  const snapshot = useQuery({
    ...snapshotQuery(project),
    enabled: workspace !== undefined,
    select: shellView,
  });
```

- The sessions query: delete `refetchInterval: snapshotEvery(snapshot.data?.interval),`.
- `<Footer enabled={workspace !== undefined} onSettings={openSettings} project={project} />` → `<Footer onSettings={openSettings} />`.
- `<NotAnswering enabled={workspace !== undefined} project={project} />` → `<NotAnswering />`.
- The returned tree is wrapped: `return (<StreamStateContext.Provider value={stream}><SidebarProvider …>…</SidebarProvider></StreamStateContext.Provider>);`.

- [ ] **Step 7: Run the shell's tests, the type check and the lint**

Run: `cd web && bun run test src/features/shell src/lib src/routes`
Expected: PASS.
Run: `cd web && bun run typecheck && bun run lint`
Expected: no error; `rg -n "snapshotPoll|snapshotEvery|POLLED_FRESH_MS" src` prints nothing.

- [ ] **Step 8: Commit**

```bash
git add web/src/features/shell web/src/lib/snapshot.ts web/src/lib/todos.ts
git commit -m "feat(web): the shell holds the change stream; not answering follows it, the snapshot poll goes"
```

---

### Task 7: Every other poll goes

Each read below loses its `refetchInterval` (and the constants that only fed it); the change stream's topic for it
(`changes.ts`) is what reads it again now.

| Read | File | Poll removed | Topic |
|---|---|---|---|
| session status | `web/src/features/chat/query.ts:21-45` | `STATUS_INTERVAL_MS` (5 s) | `status:<session>` |
| titles | `web/src/features/chat/navigator/useTitles.ts:6-7,59-60` | `PENDING_INTERVAL_MS` (4 s while `pending > 0`) | `titles:<session>` |
| processes | `web/src/features/processes/query.ts:14-27` | `PROCESSES_POLL_MS` (2 s) | `processes` |
| usage | `web/src/features/usage/query.ts` | `USAGE_POLL_MS` (15 s) | `usage` |
| upgrade | `web/src/features/upgrade/query.ts` | `POLL_MS`/`FOLLOW_MS` (30 s / 2 s while running) | `upgrade` (and the reconnect after overlordd's restart) |
| preflight | `web/src/features/setup/query.ts` | `WAIT_MS` (5 s while the `models` check fails) | `preflight` |
| MCP logins | `web/src/features/settings/McpLogins.tsx:22-23,70-73` | `WAITING_POLL_MS` (3 s while a login tab is open) | `mcp-auth` |
| Mimic card | `web/src/features/settings/MimicCard.tsx:15-22` | `MIMIC_POLL_MS` (15 s) | `mimic` |

The conditional polls (titles while pending, preflight while models fail, MCP logins while a login waits, the upgrade's
2 s follow) all become topic-driven: each waited for a change overlordd now announces.

**Files:**
- Modify: the eight files of the table; `web/src/features/usage/UsageBar.tsx:8,119`; `web/src/api/query.ts:7`
- Test: `web/src/features/settings/McpLogins.test.tsx`, `web/src/features/shell/footer.test.tsx`,
  `web/src/features/chat/navigator/useTitles.test.tsx`, `web/src/lib/polled.test.tsx` (header only),
  `web/src/sw/worker.test.ts`

**Interfaces:**
- Consumes: `invalidateTopics` (Task 5), `useChangeStream` (Task 5), `FakeEventSource`, `LOADER_FRESH_MS` (Task 6).
- Produces: `USAGE_EVERY_MS = 15_000` (`@/features/usage/query`, replaces `USAGE_POLL_MS`); `PROCESSES_POLL_MS` deleted.

- [ ] **Step 1: Rewrite the poll-bound tests**

`McpLogins.test.tsx`: hold the client so the test can play the stream. Add
`import { invalidateTopics } from "@/features/shell/changes";`, declare `let queryClient: QueryClient;` beside
`calls`, and in `beforeEach` build it before `render`:

```tsx
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <Announce.Provider value={announced}>
        <McpLogins />
      </Announce.Provider>
    </QueryClientProvider>,
  );
```

Replace the test "waits, on a new login of a logged-in server, until its new token lands" with:

```tsx
  it("waits, on a new login of a logged-in server, until the stream brings its new token", async () => {
    const notion = await item("notion");
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const tab = { close: vi.fn(), location: { href: "" } };
    vi.stubGlobal(
      "open",
      vi.fn(() => tab),
    );
    await userEvent.click(within(notion).getByRole("button", { name: "Log in again" }));
    await waitFor(() => expect(tab.location.href).toBe(AUTHORIZE));
    const reads = () => calls.filter((c) => c.path === "/api/mcp-auth/servers").length;
    const before = reads();
    // No timer reads the list again while the OAuth tab is open.
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    expect(reads()).toBe(before);
    // mcp-auth.json moved, but not with this login yet: the server still reads as it did.
    await act(() => invalidateTopics(queryClient, "/p", ["mcp-auth"]));
    await waitFor(() => expect(reads()).toBeGreaterThan(before));
    expect(announced).not.toHaveBeenCalled();
    const renewed = EXPIRES + 3_600_000;
    servers = servers.map((s) => (s.name === "notion" ? { ...s, expires: renewed } : s));
    await act(() => invalidateTopics(queryClient, "/p", ["mcp-auth"]));
    await waitFor(() => expect(announced).toHaveBeenCalledWith("Logged in to notion."));
  });
```

`footer.test.tsx`: add `import { FakeEventSource } from "@/test/fakeEventSource";` and
`import { useChangeStream } from "./useChangeStream";`, a probe that holds a stream the way the shell does:

```tsx
/** The shell's change stream, without the shell. */
function StreamProbe() {
  useChangeStream(PROJECT);
  return null;
}
```

rendered in `renderFooter`'s root component next to `<RailState />`. Replace the test "follows a running upgrade
through overlordd's restart to Up to date, with no reload" with:

```tsx
  it("follows a running upgrade through overlordd's restart to Up to date, with no reload", async () => {
    status = { ...AVAILABLE, requested_ts: 1_800_000_000, state: "running" };
    renderFooter();
    await screen.findByRole("button", { name: /Upgrading…/u });
    const stream = FakeEventSource.last();
    act(() => stream.open());
    // overlordd stops for the restart: the stream drops, and the browser's retries meet a closed port.
    down = true;
    act(() => stream.fail());
    // The new release answers: the stream opens again, and every read is taken anew.
    down = false;
    status = { ...CURRENT, installed: B };
    act(() => stream.open());
    expect(
      await screen.findByRole("button", { name: /^overlord 0\.4\.0: Up to date/u }),
    ).toBeTruthy();
  });
```

(`act` joins the `@testing-library/react` import.)

`useTitles.test.tsx`: add `act` to the testing-library import, `vi`/`afterEach` to vitest's, `QueryClient` stays,
`import { invalidateTopics } from "@/features/shell/changes";`, and:

```tsx
describe("the titles still being written", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("are asked again when the stream says the session's titles changed, never on a timer", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let pending = 2;
    const asked: TitleRef[][] = [];
    serve({
      "POST /api/sessions/:id/titles": ({ body }) => {
        const items = (body as { items: TitleRef[] }).items;
        asked.push(items);
        return pending > 0
          ? { enabled: true, pending, titles: [] }
          : { enabled: true, pending: 0, titles: items.map((i) => ({ ...i, title: `title of ${i.key}` })) };
      },
    });
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const refs = refsUpTo(2);
    const { result } = renderHook(() => useTitles("Lead", "/p", refs, true), {
      wrapper: ({ children }: { readonly children: ReactNode }) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    });
    await waitFor(() => expect(asked).toHaveLength(1));
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    expect(asked).toHaveLength(1);
    pending = 0;
    await act(() => invalidateTopics(client, "/p", ["titles:Lead"]));
    await waitFor(() => expect(result.current.get("user|user:1")).toBe("title of user:1"));
    expect(asked).toHaveLength(2);
  });
});
```

`worker.test.ts`: add `"/api/stream?project=%2Fp",` to the `it.each` list after `"/api/sessions/a1/events",` (the
service worker must leave the change stream to the network like every `/api/*` read).

`polled.test.tsx`: the header becomes "The reads the change stream keeps fresh: a route's loader warms one and the
page mounting after it takes that read as is, so a navigation asks overlordd once; an invalidation (a write's, or a
`changed` topic's) still reads again at once." and the `describe` title "a streamed read warmed by a loader".

- [ ] **Step 2: Run them to see them fail**

Run: `cd web && bun run test src/features/settings/McpLogins.test.tsx src/features/chat/navigator/useTitles.test.tsx`
Expected: FAIL: the MCP list and the titles are read again by their timers (`expected 2 to be 1`).

- [ ] **Step 3: Remove the polls**

`chat/query.ts`: delete `STATUS_INTERVAL_MS` and its doc; add `import { LOADER_FRESH_MS } from "@/lib/snapshot";`; in
`sessionStatusQuery`, delete `refetchInterval: STATUS_INTERVAL_MS,` and its comment, and `staleTime: STATUS_INTERVAL_MS - 1_000,`
becomes:

```ts
    // The home's loader and the chat mounting after it share one read; the stream's `status:<session>` makes it stale.
    staleTime: LOADER_FRESH_MS,
```

`useTitles.ts`: delete `PENDING_INTERVAL_MS` and its doc, and the `refetchInterval: (query) => …` property; the hook's
doc sentence "asked once per new message, then every few seconds while some are being written" becomes "asked once per
new message, then again each time the change stream's `titles:<session>` says a batch of them ended"; the comment
"the titles still being written are asked again by the pending poll on the same list" becomes "the titles still being
written are asked again on the same list when the stream says so".

`processes/query.ts`: delete `PROCESSES_POLL_MS` and its doc; add `import { LOADER_FRESH_MS } from "@/lib/snapshot";`;
`processesQuery` becomes:

```ts
/** This Mac's processing queue, one read for every surface that shows it; the change stream's `processes` topic re-reads it. */
export function processesQuery(project: string) {
  return queryOptions({
    ...readProcesses({ query: { project } }),
    // The route's loader and the page mounting after it share one read.
    staleTime: LOADER_FRESH_MS,
  });
}
```

and `useEntryVerb`'s doc "reading the queue again at once rather than at the next poll" becomes "reading the queue again
at once rather than when the stream says so".

`usage/query.ts` (whole file):

```ts
import { queryOptions } from "@tanstack/react-query";
import { sdkQuery } from "@/api/query";
import { getApiUsageStatusQueryKey } from "@/client/@tanstack/react-query.gen";
import { getApiUsageStatus } from "@/client/sdk.gen";

/** How often overlordd reads Mimic's line while a page is open (the change stream's `usage` topic): the bar's clock step. */
export const USAGE_EVERY_MS = 15_000;

const readUsageStatus = sdkQuery(getApiUsageStatus, getApiUsageStatusQueryKey);

/** The usage bar's one query: Mimic's status, or none when Mimic does not answer; the stream's `usage` topic re-reads it. */
export function usageStatusQuery(project: string) {
  return queryOptions(readUsageStatus({ query: { project } }));
}
```

`UsageBar.tsx`: `import { USAGE_EVERY_MS, usageStatusQuery } from "./query";` and `useNowEvery(USAGE_EVERY_MS)`.

`upgrade/query.ts` (whole file):

```ts
import { queryOptions } from "@tanstack/react-query";
import { sdkQuery } from "@/api/query";
import { getApiUpgradeQueryKey } from "@/client/@tanstack/react-query.gen";
import { getApiUpgrade } from "@/client/sdk.gen";

/**
 * The upgrade's status: the change stream's `upgrade` topic re-reads it as the upgrade moves, and the stream's reopen
 * after overlordd's restart reads it from the new release.
 */
export const upgradeQuery = queryOptions(sdkQuery(getApiUpgrade, getApiUpgradeQueryKey)());
```

`setup/query.ts` (whole file):

```ts
import { queryOptions } from "@tanstack/react-query";
import { sdkQuery } from "@/api/query";
import { getApiSetupPreflightQueryKey } from "@/client/@tanstack/react-query.gen";
import { getApiSetupPreflight } from "@/client/sdk.gen";

/**
 * What `create` needs on this host. Each read probes the host, so it reads again only when the change stream's
 * `preflight` topic moves (models.yml or the session homes changed) or its `mimic` topic does (Mimic came up or went),
 * on "Check again", and on coming back to the tab. No automatic retry: a failed read shows at once, and "Check again" is
 * its retry.
 */
export const preflightQuery = queryOptions({
  ...sdkQuery(getApiSetupPreflight, getApiSetupPreflightQueryKey)(),
  refetchOnWindowFocus: "always",
  retry: false,
  staleTime: Number.POSITIVE_INFINITY,
});
```

`McpLogins.tsx`: delete `WAITING_POLL_MS` and its doc; `useQuery({ ...mcpLoginsQuery(), refetchInterval: … })` becomes
`useQuery(mcpLoginsQuery())`; the file header's "and the list reads the states again until that server shows a new
login" becomes "and the list, read again each time the change stream says mcp.json or mcp-auth.json moved, waits until
that server shows a new login"; the comment above `waiting` "the list is read again until that server shows logged in
with another state or expiry" becomes "the list's reads are watched until that server shows logged in with another state
or expiry"; the effect's comment "A login left unfinished stops the polling once overlordd no longer waits for it
either." becomes "A login left unfinished is no longer waited for once overlordd no longer waits for it either."

`MimicCard.tsx`: delete `MIMIC_POLL_MS` and its doc line; `mimicQuery` becomes (exported again: `changes.ts` reads it):

```ts
/** The Mimic card's read; the change stream's `mimic` topic re-reads it when Mimic's state moves. */
export function mimicQuery(project: string) {
  return readMimic({ query: { project } });
}
```

`api/query.ts:7`: "A factory adds its own extras (`refetchInterval`, `staleTime`, `retry`)" becomes "A factory adds its
own extras (`staleTime`, `retry`)".

- [ ] **Step 4: Run the web gate**

Run: `rg -n "refetchInterval" web/src`
Expected: no output.
Run: `just web-gate`
Expected: lint, typecheck and every unit test pass.

- [ ] **Step 5: Commit**

```bash
git add web/src
git commit -m "feat(web): no page polls; each read follows its change stream topic"
```

---

### Task 8: The offline scenario ends the stream; the README describes the stream

**Files:**
- Modify: `web/e2e/fake/scenarios/offline.ts` (whole file)
- Modify: `README.md` (The web app; The usage bar; Develop and test; Run a fake overlord for the web app)

**Interfaces:** consumes the route (Task 4) and the web behaviour (Tasks 5-7); produces nothing code reads.

- [ ] **Step 1: The scenario owns its stream** (`web/e2e/fake/scenarios/offline.ts`, whole file)

```ts
import type { Scenario } from "../scenario.ts";

/** How long overlordd answers after the first `/api` request: long enough for the shell to draw once. */
const UP_FOR_MS = 5000;

/** An open change stream that sends nothing and ends after `ms`, as overlordd's does when it stops. */
function streamFor(ms: number): Response {
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(new TextEncoder().encode(": open\n\n"));
      setTimeout(() => controller.close(), ms);
    },
  });
  return new Response(body, {
    headers: { "cache-control": "no-cache", "content-type": "text/event-stream" },
  });
}

export const offline: Scenario = {
  description:
    "overlordd answers for 5 s after the first page load, then ends the change stream and fails every /api route but the session's with 503: the shell's banner shows 30 s later.",
  seed: async (kit) => {
    await kit.session("Ann", { state: "working" });
    kit.ticket({ session: "Ann", slug: "stripe-webhooks", title: "Retry Stripe webhooks on 5xx" });
    await kit.startMain();
    let down: number | null = null;
    return {
      intercept: (request) => {
        const { pathname } = new URL(request.url);
        if (!pathname.startsWith("/api/") || pathname === "/api/auth/me") {
          return null;
        }
        down ??= Date.now() + UP_FOR_MS;
        const left = down - Date.now();
        if (left > 0) {
          // The stream is the scenario's own until then: overlordd's would stay open through the 503s below.
          return pathname === "/api/stream" ? streamFor(left) : null;
        }
        return Response.json(
          { error: "overlordd is not answering (the offline scenario)" },
          { status: 503 },
        );
      },
    };
  },
};
```

Run: `just web-e2e` (or, faster, `cd web && bunx playwright test e2e/scenarios.spec.ts -g offline`)
Expected: "the shell says overlordd stopped answering" passes within its 60 s.

- [ ] **Step 2: README, The web app**

After the paragraph that ends "`just web-dev` runs Vite on `:5173`, proxying `/api` to the daemon." insert:

```markdown
Every page holds one change stream, `GET /api/stream?project=<workspace>` (SSE; the passkey cookie, or a bearer). While
one is open, overlordd takes each topic's read on a 1 s tick, for the host and for each workspace a stream watches, and
sends `changed` with the topics whose answer moved; the page reads those queries again. No page polls.

| Topic | Follows | Taken every |
|---|---|---|
| `snapshot` | `GET /api/snapshot` | the workspace's `panel.interval`, in whole seconds |
| `sessions` | `GET /api/sessions` | 1 s |
| `todos` | `GET /api/todos?limit=0` (the Inbox's counts) | 1 s |
| `processes` | `GET /api/processes` | 2 s |
| `status:<session>` | `GET /api/sessions/<session>/status`, for every session of the workspace | 1 s |
| `titles:<session>` | the session's model-written titles: a batch ended | 1 s |
| `upgrade` | `GET /api/upgrade` | 1 s |
| `mcp-auth` | the agent dir's `mcp.json` and `mcp-auth.json` | 1 s |
| `preflight` | `models.yml`, `overlordd.json`, Mimic's key file and the session homes' count (the preflight itself runs only when the page reads it); `mimic` moving also re-reads it | 5 s |
| `usage` | `GET /api/usage/status` | 15 s |
| `mimic` | `GET /api/mimic` | 15 s |

A `ping` event every 15 s keeps the stream open; one silent for 35 s is dropped and opened again, and a reopen reads
every query again. While the stream stays down 30 s, the page says "Overlord isn't answering" and the rail's footer "Not
answering". A chat's own stream, `GET /api/sessions/<name>/events`, is apart. Code: `src/api/stream.rs`,
`src/api/topics.rs`, `src/api/routes/stream.rs`, `web/src/features/shell/useChangeStream.ts`.
```

- [ ] **Step 3: README, The usage bar**

Its first sentence's "read every 15 s from `GET /api/usage/status`." becomes "read from `GET /api/usage/status` each
time the change stream's `usage` topic moves (overlordd reads Mimic every 15 s while a page is open)." The rest of the
paragraph, as PR 4 left it, stays.

- [ ] **Step 4: README, Develop and test**

After "A web unit test answers the daemon's requests with `serve()` from `web/src/test/fakeOverlordd.ts`; a request no
route names fails the test." add: "Its `EventSource` is `web/src/test/fakeEventSource.ts`'s, which the test opens,
feeds and fails." In the scenarios table, the `offline` row becomes:

```markdown
| `offline` | the daemon answers for 5 s after the first page load, then ends the change stream and 503s: the shell's banner 30 s later |
```

The PWA section ("The installed app (PWA)") already says the worker never caches `/api/*` "(reads, the SSE streams,
auth)", which covers `/api/stream`: no change there.

- [ ] **Step 5: Commit**

```bash
git add web/e2e/fake/scenarios/offline.ts
git commit -m "test(web): the offline scenario ends the change stream before its 503s"
git add README.md
git commit -m "docs: the web app's change stream replaces its polls"
```

---

### Task 9: Overlord.app opens the client file's URL

**Files:**
- Modify: `packaging/macos/app/launcher.sh` (whole file)
- Create: `packaging/macos/app/launcher.test.sh` (mode 0755)
- Modify: `justfile:5,23-24` (`test` runs it)
- Modify: `README.md` (Install and run overlord on the Mac; Develop and test's `just test` row)

**Interfaces:**
- Consumes: the client file `~/.config/overlord/client.json`, `{"url": "<url>", "token": "<token>"}`
  (`crates/overlord/src/client.rs` `Endpoint`, `crates/overlord-core/src/state.rs` `CLIENT_FILE_TAIL`), written by
  `overlord client enroll --url` and by overlordd for its own host (`http://127.0.0.1:<port>`).
- Produces: the launcher's behaviour; `launcher.test.sh` in `just test` (so in CI's `just test` job).

- [ ] **Step 1: Write the failing test** (`packaging/macos/app/launcher.test.sh`)

```bash
#!/bin/bash
# packaging/macos/app/launcher.sh against stub commands: with no client file, or a loopback URL in it, the launcher
# installs the LaunchAgents when the core job is missing, waits on /healthz and opens the web app on localhost (the
# enrollment page while a token waits); any other URL it opens as is, touching neither launchd nor a local daemon.
# Run with macOS's /bin/bash (the one Overlord.app execs): `/bin/bash packaging/macos/app/launcher.test.sh`. On macOS
# the launcher reads the client file with the real plutil; where there is none (Linux CI) a stand-in reads the one key.
set -euo pipefail

launcher=$(cd "$(dirname "$0")" && pwd)/launcher.sh
failures=0
real_plutil=0
if command -v plutil >/dev/null 2>&1; then
  real_plutil=1
fi

# One case's world under a temp dir: HOME, the state dir, the runtime whose bin holds the stubs, and Overlord.app's
# Contents with the launcher and a stub installer. Each stub appends "<name> <args>" to $STUB_CALLS; launchctl succeeds
# (the core job is loaded) only when $JOB_LOADED is 1; curl (the daemon answering), open and osascript always succeed.
setup() {
  root=$(mktemp -d)
  mkdir -p "$root/home/.config/overlord" "$root/state" "$root/runtime/bin" "$root/Overlord.app/Contents/Resources"
  cp "$launcher" "$root/Overlord.app/Contents/Resources/launcher.sh"
  for name in launchctl curl open osascript; do
    cat >"$root/runtime/bin/$name" <<STUB
#!/bin/bash
echo "$name \$*" >>"\$STUB_CALLS"
[ "$name" != launchctl ] || [ "\${JOB_LOADED:-0}" = 1 ]
STUB
    chmod +x "$root/runtime/bin/$name"
  done
  printf '#!/bin/bash\necho install >>"$STUB_CALLS"\n' >"$root/Overlord.app/Contents/Resources/install"
  chmod +x "$root/Overlord.app/Contents/Resources/install"
  if [ "$real_plutil" = 0 ]; then
    # `plutil -extract <key> raw -o - <file>` on a flat JSON object: the key's string value, else exit 1.
    cat >"$root/runtime/bin/plutil" <<'STUB'
#!/bin/bash
value=$(sed -n "s/.*\"$2\": *\"\([^\"]*\)\".*/\1/p" "$6" 2>/dev/null)
[ -n "$value" ] || exit 1
printf '%s\n' "$value"
STUB
    chmod +x "$root/runtime/bin/plutil"
  fi
  export STUB_CALLS=$root/calls HOME=$root/home OVERLORD_STATE_DIR=$root/state OVERLORD_ROOT=$root/runtime \
    OVERLORD_LOGIN_PATH=/usr/bin:/bin:/usr/sbin:/sbin JOB_LOADED=0
  unset OVERLORD_API_PORT OVERLORD_API_HOST OVERLORD_LABEL_SUFFIX
  : >"$STUB_CALLS"
}

launch() {
  "${BASH:-bash}" "$root/Overlord.app/Contents/Resources/launcher.sh"
}

# The client file, naming `$1`.
client() {
  printf '{"url": "%s", "token": "t0k"}\n' "$1" >"$HOME/.config/overlord/client.json"
}

check() {
  if eval "$2"; then
    echo "ok   - $1"
  else
    echo "FAIL - $1"
    failures=$((failures + 1))
  fi
}

called() {
  grep -qF -- "$1" "$STUB_CALLS"
}

opened() {
  grep -qxF -- "open $1" "$STUB_CALLS"
}

# No client file, no core job: install, wait on the default port, open localhost.
setup
launch
check "no file: the missing job is installed" 'called install'
check "no file: /healthz is asked on 127.0.0.1:7380" 'called "http://127.0.0.1:7380/healthz"'
check "no file: the web app opens on localhost" 'opened "http://localhost:7380"'

# No client file, the job loaded, an enroll token waiting: the enrollment page.
setup
JOB_LOADED=1
printf ' tok3n \n' >"$OVERLORD_STATE_DIR/web-enroll-token"
launch
check "a loaded job is not installed again" '! called install'
check "a waiting token opens the enrollment page" 'opened "http://localhost:7380/enroll#token=tok3n"'

# A loopback client URL: its port, its health, opened on localhost.
setup
JOB_LOADED=1
client "http://127.0.0.1:7390"
launch
check "loopback: /healthz is asked at the file's URL" 'called "http://127.0.0.1:7390/healthz"'
check "loopback: the web app opens on localhost at the file's port" 'opened "http://localhost:7390"'

# An IPv6 loopback URL with a trailing slash.
setup
JOB_LOADED=1
client "http://[::1]:7391/"
launch
check "[::1]: /healthz is asked at the file's URL" 'called "http://[::1]:7391/healthz"'
check "[::1]: the web app opens on localhost" 'opened "http://localhost:7391"'

# A remote URL: opened as is, even with a token waiting; no launchd, no health wait, no install.
setup
client "https://mac.tail1234.ts.net"
printf 'tok3n\n' >"$OVERLORD_STATE_DIR/web-enroll-token"
launch
check "remote: only the URL is opened" '[ "$(cat "$STUB_CALLS")" = "open https://mac.tail1234.ts.net" ]'

# A client file with no url: as with no file.
setup
JOB_LOADED=1
printf '{"token": "t0k"}\n' >"$HOME/.config/overlord/client.json"
launch
check "no url in the file: the web app opens on localhost" 'opened "http://localhost:7380"'

if [ "$failures" -gt 0 ]; then
  echo "$failures failed"
  exit 1
fi
```

Run: `chmod +x packaging/macos/app/launcher.test.sh && /bin/bash packaging/macos/app/launcher.test.sh`
Expected: FAIL lines for the loopback, `[::1]`, remote and (for `[::1]`/7390) health cases — today's launcher ignores
the file and opens `http://localhost:7380` — and exit 1.

- [ ] **Step 2: Implement** (`packaging/macos/app/launcher.sh`, whole file)

```bash
#!/bin/bash
# Overlord.app's launcher, exec'd by its Mach-O main executable (crates/overlord-app) from Contents/Resources: open the
# overlordd that ~/.config/overlord/client.json names (`url`, written by `overlord client enroll`, the file the CLI
# reads). No file, or a loopback URL: install the LaunchAgents when the core job is missing, wait for
# `overlord daemon`, open the web app on localhost, the passkeys' origin (the enrollment page while a one-time token
# waits, so the first passkey can be made). Any other URL, a remote overlordd's: open it as is.
# OVERLORD_STATE_DIR, OVERLORD_API_PORT, OVERLORD_API_HOST, OVERLORD_LABEL_SUFFIX and OVERLORD_ROOT come from the
# environment, with the live defaults; Contents/Resources/install reads the same ones. launcher.test.sh beside it
# drives it on stub commands.
set -euo pipefail

root=${OVERLORD_ROOT:-$HOME/.local/share/overlord}
# From Finder this app gets only /usr/bin:/bin:/usr/sbin:/sbin: overlord's bin, then the user's login shell's PATH, as
# Contents/Resources/install builds it for the jobs.
login_path=${OVERLORD_LOGIN_PATH:-$("${SHELL:-/bin/zsh}" -lc 'printf "%s" "$PATH"' </dev/null 2>/dev/null || true)}
login_path=${login_path:-$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin}
export PATH="$root/bin:$login_path"

contents=$(cd "$(dirname "$0")/.." && pwd)
state=${OVERLORD_STATE_DIR:-$HOME/.local/state/overlord}
port=${OVERLORD_API_PORT:-7380}
# Where the daemon listens (crates/overlord/src/config/daemon.rs's API host), an IPv6 address in brackets.
host=${OVERLORD_API_HOST:-127.0.0.1}
case $host in *:*) host="[$host]" ;; esac
label=io.spare-cycles.overlord.core${OVERLORD_LABEL_SUFFIX:-}

# The web app's address and where to ask for the daemon's health: this Mac's defaults, or the client file's URL.
web=http://localhost:$port
health=http://$host:$port/healthz
client=$HOME/.config/overlord/client.json
url=
if [ -s "$client" ]; then
  url=$(plutil -extract url raw -o - "$client" 2>/dev/null || true)
fi
case $url in
  http://* | https://*) ;;
  *) url= ;;
esac
if [ -n "$url" ]; then
  url=${url%/}
  rest=${url#*://}
  authority=${rest%%/*}
  case $authority in
    127.0.0.1 | 127.0.0.1:* | localhost | localhost:* | "[::1]" | "[::1]":*) ;;
    *)
      # A remote overlordd: nothing of it runs here.
      open "$url"
      exit 0
      ;;
  esac
  # Loopback: the same port and path on localhost, the origin the passkeys and CORS accept.
  case $authority in
    *:*[0-9]) port_part=:${authority##*:} ;;
    *) port_part= ;;
  esac
  web=${url%%://*}://localhost$port_part${rest#"$authority"}
  health=$url/healthz
fi

alert() {
  osascript -e "display alert \"$1\" message \"$2\"" >/dev/null 2>&1 || true
  exit 1
}

if ! launchctl print "gui/$(id -u)/$label" >/dev/null 2>&1; then
  mkdir -p "$state/logs"
  if ! "$contents/Resources/install" >>"$state/logs/install.log" 2>&1; then
    alert "Overlord could not install" "The installer failed; its output: $state/logs/install.log"
  fi
fi

up=0
for _ in $(seq 60); do
  if curl -fsS -m 2 -o /dev/null "$health" 2>/dev/null; then
    up=1
    break
  fi
  sleep 1
done
[ "$up" = 1 ] || alert "Overlord did not start" "overlord daemon did not answer at ${health%/healthz} within 60 s; logs: $state/logs"

if [ -s "$state/web-enroll-token" ]; then
  open "$web/enroll#token=$(tr -d '[:space:]' <"$state/web-enroll-token")"
else
  open "$web"
fi
```

- [ ] **Step 3: Run the test**

Run: `/bin/bash packaging/macos/app/launcher.test.sh`
Expected: every line `ok   - …`, exit 0.

- [ ] **Step 4: `just test` runs it**

In the `justfile`, the `test` recipe's doc (line 5) ends "…, then packaging/macos/supervise.sh's and
packaging/macos/app/launcher.sh's", and after the `supervise.test.sh` line:

```just
    # Overlord.app's launcher: no client file, loopback and remote URLs, against stub launchctl, curl and open.
    /bin/bash "{{justfile_directory()}}/packaging/macos/app/launcher.test.sh"
```

Run: `just test`
Expected: the Rust suite, the extension tests, `supervise.test.sh`, then the launcher's `ok` lines; exit 0.

- [ ] **Step 5: README**

In "Install and run overlord on the Mac", the paragraph "`Overlord.app` runs the installer when the core job is
missing, waits for the daemon's `/healthz`, then opens the web app (its enrollment page while a token waits).
`just mac-app <out>` assembles it …" becomes:

```markdown
`Overlord.app` opens the overlordd named by `url` in `~/.config/overlord/client.json` (`overlord client enroll --url`,
the file the CLI reads). With no file, or a loopback URL, it runs the installer when the core job is missing, waits for
the daemon's `/healthz`, then opens the web app on `localhost` at that port (its enrollment page while a token waits);
any other URL, a remote overlordd's, it opens as is. `just mac-app <out>` assembles it (`packaging/macos/app/`; its
executable, which execs the launcher script, is `crates/overlord-app`).
```

In "Develop and test", the `just test` row's "then `packaging/macos/supervise.test.sh` (needs `jq`)" becomes "then
`packaging/macos/supervise.test.sh` (needs `jq`) and `packaging/macos/app/launcher.test.sh`".

- [ ] **Step 6: Commit**

```bash
git add packaging/macos/app/launcher.sh packaging/macos/app/launcher.test.sh justfile README.md
git commit -m "feat(app): Overlord.app opens the overlordd of the client file"
```

---

## Final check (after Task 9)

- [ ] Run: `just check && just test && just web-gate && just test-omp`
  Expected: all pass. `rg -n refetchInterval web/src` prints nothing; `git status` is clean.

## Self-review

**Spec coverage (section 5 and Testing item 5):**

| Spec requirement | Task |
|---|---|
| `GET /api/stream` (SSE), `changed` events naming topics, 15 s heartbeat | 3 (`changes_response`), 4 (route) |
| Topic table: `snapshot`, `sessions`, `todos`, `status:<session>`, `titles:<session>`, `processes`, `usage`, `upgrade`, `preflight`, `mcp-auth`, `mimic` (the spec's `merge` has no read left: Deviation 10) | 3 (`topics.rs`), 5 (`changes.ts`) |
| 1 s tick only while ≥ 1 stream is open; emits topics whose fingerprint changed | 3 (`ChangeHub`, `run`, `Fingerprints`; tests `the_tick_runs_only_while_a_stream_is_open`, `a_topics_first_print_is_its_baseline…`), 4 (`names_a_topic_once_its_read_changes_and_only_then`) |
| Per-session topics for every session, status through `Backend` | 3 (`workspace_prints` over `roster`, `status_of` → `deps.rpc.status`) |
| Front ignores an unknown topic | 5 (`topicKeys` → `[]`, tested) |
| One `EventSource` in the shell, `withCredentials`; `changed` invalidates; reconnect invalidates all | 5 (hook, tests), 6 (Shell, `shell.test.tsx`) |
| Every `refetchInterval` of the table goes | 6 (`lib/snapshot.ts`, `Shell.tsx` ×2), 7 (the other eight); `rg` check |
| Chat stream unchanged | no task touches `api/events.rs` beyond `Pipe`'s visibility |
| Auth as the other routes, CORS through `OVERLORD_WEB_ORIGINS` | 4 (route behind `gate`; `needs_a_caller_and_a_workspace`; `session_alive`) |
| Launcher: client file `url`, loopback/no-file vs remote | 9 (script, `launcher.test.sh`) |
| Launcher test "like supervise.test.sh", run where it runs | 9 (`justfile` `test`, so CI's `just test`) |
| README: the web app, the usage bar, Overlord.app | 8, 9 |

**Placeholder scan:** no TBD/TODO; every code step carries its code, checked against the worktree (base `main`
bc0a3f70, PR 3, PR 4) on 2026-12-05.

**Type consistency:** `fingerprint(&Result<Value, ApiError>) -> u64`, `files_fingerprint(&[PathBuf]) -> u64`,
`host_prints(&Shared, u64)` / `workspace_prints(&Shared, &Processes, &str, u64) -> Vec<(String, u64)>`,
`ChangeHub::{new, ticking, subscribe}`, `Subscription { project, rx }`, `changes_response(Subscription, Duration,
Option<Alive>)`, `StreamSeams { tick, heartbeat }`, `Titler::{want(db, key, session, missing), generation(key,
session)}`; web: `changedTopics`, `topicKeys`, `invalidateTopics`, `titlesKey`, `useChangeStream`, `StreamStateContext`,
`StreamState.lostSince`, `RETRY_MS`, `SILENT_MS`, `DOWN_AFTER_MS`, `useNotAnswering()`, `Silence.since`,
`LOADER_FRESH_MS`, `USAGE_EVERY_MS`, `FakeEventSource.{all, last, open, emit, fail, close}` — the same names in every
task that uses them.

## Open risks

- **Text drift.** Every quoted handler body, line number and sentence was re-read on 2026-12-05. A commit landing on
  the stack after that may move them; the moves stay mechanical (the same meaning on the text found).
- **Tick cost.** Each watched workspace costs a snapshot read every `panel.interval` and one `Backend::status` per
  session per tick (twice: `sessions` and `status:*`), in process on overlordd's own supervisor (#878).
- **A change between a page's first reads and the stream's baseline** (at most one tick) is not announced until the
  read changes again; the next change, a focus refetch or a reopen catches it.
- **Preflight and Mimic cost.** The `preflight` print is local (files and `homes`); the only Mimic calls a tick makes
  are the `mimic` topic's (one probe per 15 s) and the `usage` topic's (`/status`, held 15 s by `StatusReader`), while
  at least one visible page is open. Raise `MIMIC_EVERY` if Mimic minds.
- **Connections per origin.** A hidden tab closes its stream (Deviation 9), but every visible window on overlordd's
  origin still holds one stream plus one per open chat; six at once stall that origin's requests over HTTP/1.1.
- **Volatile fields.** The route test relies on the Fixture's reads being stable from tick to tick under `FixedClock`.
  A read that turns out to carry a per-read time would emit its topic every tick; strip that field in `topics.rs` the
  way `usage` drops `at`.

## Hardening decisions

1. **Preflight fingerprint.** Finding: on the base, `GET /setup/preflight` probes Mimic's `/v1/models` live on every
   call (`api/setup.rs` `mimic_setup` → `models_file::probe`, its key resolved first) and lists the catalog through
   `omp models --json` (`catalog::load`, cached 30 s); fingerprinting its answer every 5 ticks meant one Mimic call per
   5 s and an omp subprocess per 30 s for as long as any page is open. Options: (a) keep the body hash and accept it;
   (b) cache the preflight answer in the hub; (c) fingerprint its local inputs and let the `mimic` topic carry Mimic's
   state to the preflight query. Chosen: (c) — no network or subprocess per tick, and the page still runs the real
   preflight once per change; the spec's "fingerprint from the reads the polls make" bends for this one topic.
2. **Host and workspace prints run concurrently.** Finding: a sequential tick waited on Mimic's probe timeout before
   any session's status. Chosen: `tokio::join!` of host and workspace prints.
3. **Hidden tabs close their stream** (Deviation 9). Finding: six HTTP/1.1 connections per origin, chat streams
   included. Options: accept; close while hidden; one stream shared across tabs (`SharedWorker`/`BroadcastChannel`).
   Chosen: close while hidden — smallest change, and it lets the server's tick stop when nothing is shown. Each return
   to a tab reads every query once, as a reconnect does.
4. **`launcher.test.sh` runs in CI.** Finding: CI's `just test` runs on Linux (`.github/workflows/ci.yml`: `CI_RUNNER_LARGE`, else `ubuntu-latest`), where there is no
   `plutil`, so the original "skip without plutil" never ran the launcher test in CI. Chosen: a `sed` stand-in for
   `plutil -extract … raw` installed in the stubs' bin only when no real `plutil` exists; macOS still runs the real one.
5. **Reconciled with `main` bc0a3f70 and PR 4 (#884), 2026-12-05.**
   - *`merge` topic dropped.* #876 removed `GET /api/merge`, its handler and `web/src/features/merge/`.
     Options: drop the topic; keep it over a merge-ticket read. Chosen: drop (Deviation 10) — no poll is left, and a
     merge-ticket read that needs to stay fresh adds its own topic in the PR that adds the read.
   - *`mcp-auth` unconditional.* PR 3/4 kept `routes/mcp_auth.rs`, `GET /api/mcp-auth/servers` and `McpLogins.tsx`
     (Precondition 3); every "only while kept" branch is gone, and `login_files` imports from `crate::mcp_auth`.
   - *Preflight print widened.* PR 4 made `mimic.url` (`overlordd.json`) and Mimic's key file inputs of the models
     check (Precondition 4). Options: leave them to the `mimic` topic (15 s); hash them in `preflight_print` (5 s).
     Chosen: hash them — the conservative reading of the old Precondition 4, two local file reads per 5 ticks.
   - *`usage_json` compile fix.* `status_reader` answers `&StatusReader`, not a `Result`: no `?`.
   - *Base wording.* PR 1 (#878) and PR 2 (#879) are on `main`; the session host is gone, so the tick's status reads
     are in process.
