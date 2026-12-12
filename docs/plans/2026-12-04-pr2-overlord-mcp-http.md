# Overlord's MCP server over HTTP (stack PR 2, `feat/overlord-mcp-http`) Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** omp reaches Overlord's tools through `${OVERLORD_URL}/api/mcp` as an ordinary `http` MCP server, and the stdio bridge (`mcp_bridge.rs`, the `overlord mcp` verb) is deleted.

**Architecture:** `omp::managed_entry` writes `{type: http, url: "${OVERLORD_URL}/api/mcp", headers: {Authorization: "Bearer ${OVERLORD_TOKEN}"}}` into the agent dir's `mcp.json`; omp expands both variables from the environment the supervisor gives each session. `overlord omp` fills the two variables itself from the API token, so a session-less omp sees an empty `overlord` server. omp is the only client of `/api/mcp` left: the native agent and its built-in mount went with `refactor/remove-native-agent` (#877), below this stack. `/api/mcp` itself is already a stateless Streamable HTTP server; this PR makes it answer `GET`/`DELETE` as the transport specifies (omp opens a `GET` after every `initialize`) and pins the rest of what omp needs with tests, one of them against the real omp.

**Tech Stack:** Rust (axum, utoipa-axum, reqwest in one test), omp ≥ 19.4.0 (`omp::OMP_MIN`; the wire facts below were observed on 19.4.3), nextest, README.

**Spec:** `docs/specs/2026-12-04-overlordd-architecture-design.md`, section 2 ("Overlord's tools over MCP HTTP"), Delivery row 2, Testing item 2, Docs. Base: `feat/daemon-hosts-omp` (PR 1), on `refactor/remove-native-agent` (#877, head 65bbbd89; its review fix 2e5b7f77 touches none of this plan's files).

Line numbers below are #877's (read with `git show origin/refactor/remove-native-agent:<path>`); PR 1 moves some of them (it edits `api/routes/mcp.rs`, `cli/mod.rs`, `cli/access.rs`, `rpc/supervisor/`, `tests/it/api_support/mod.rs`, `tests/it/remote_client.rs`, `README.md`, the `usage-no-verb` golden). Every edit names its symbol: find the symbol, not the line.

## Global Constraints

- The managed `overlord` entry of `mcp.json` is exactly `{"type": "http", "url": "${OVERLORD_URL}/api/mcp", "headers": {"Authorization": "Bearer ${OVERLORD_TOKEN}"}}`; the server's name stays `overlord`, so tools stay `mcp__overlord_<verb>`.
- omp expands `${VAR}` in `url` and `headers` at discovery (omp docs, `mcp-config.md`, "Discovery-time `${...}` expansion"); `OVERLORD_URL` and `OVERLORD_TOKEN` are already in each session's env (`bind::session_env`).
- An omp outside any session, `overlord omp` (the user's TUI), gets `OVERLORD_URL` (the daemon's URL) and `OVERLORD_TOKEN` (the API token in `$OVERLORD_STATE_DIR/api-token`) from `overlord omp` itself. `/api/mcp` lists no tool to a caller that is not a session: that omp sees an empty `overlord` server, no 401, no tool.
- Unchanged: the per-role catalogue (`cli/tools.rs`), dispatch through `verbs.run_for` as the session, the `mcp.call` audit row, the guard's `overlord-tool` rule, and omp presenting MCP tools as bash commands (`tools.commands`).
- Removed: `mcp_bridge.rs`, the `overlord mcp` verb.
- omp stays contained exactly as #874 does it (`PI_CODING_AGENT_DIR`, `PI_CONFIG_DIR`/`PI_NATIVES_DIR` under `<overlord root>/omp`, the forced `--config` overlay, nothing under `~/.omp`); minimum omp version 19.4.0.
- No native agent: #877 removed `crates/overlord-agent`, `agent_cmd.rs`, `tests/it/agent_mcp.rs` and the `overlord agent` verb, so omp is the only client of the `overlord` server and nothing in this PR mounts it built in.
- Every pull request passes `just check`, `just test` (nextest within `RS_TEST_BUDGET`, then the extensions' bun tests, then `packaging/macos/supervise.test.sh`), `just web-gate`, `just test-omp` (real omp).
- README sections whose behaviour changes are updated in this PR (How the pieces talk → MCP tools for sessions; Configure the agent → `mcp.json`; `overlord omp`).
- Commits are conventional (`feat(scope): …`, `refactor(scope): …`, `test(scope): …`, `docs: …`), made with `git commit`.
- Run `cargo fmt --all` before each commit: the snippets below are written to be rustfmt-clean, but `just check` (`cargo fmt --all --check`) is the judge.

## Verified against the code and the real omp

Facts this plan rests on; each was checked while planning against `main`, and the code facts again on #877.

1. **omp 19.4.3 against a server that answers like `/api/mcp`** (stand-in HTTP server returning what `routes/mcp.rs` returns; omp launched contained with the managed entry, `OVERLORD_URL`/`OVERLORD_TOKEN` in its env). The exact sequence on the wire:
   1. `POST server/discover` (`MCP-Protocol-Version: 2026-07-28`, `Accept: application/json, text/event-stream`, `Authorization: Bearer <token>`) → the route's HTTP 200 JSON-RPC error `-32601`. omp treats an unrecognised JSON-RPC reply as "handshake-era server" and falls back (omp docs, `mcp-protocol-transports.md`, "Era detection"). No change needed.
   2. `POST initialize` with `protocolVersion: "2025-11-25"` → the route answers `2025-06-18` (its first revision, since it does not know `2025-11-25`). omp accepts it and sends `MCP-Protocol-Version: 2025-06-18` from then on. No change needed.
   3. `POST notifications/initialized` → 202, empty body. OK. No `Mcp-Session-Id` is issued, none is required, and no `DELETE` is ever sent.
   4. `GET` (`Accept: text/event-stream`), omp's optional listener → today **403 plus a `refused` audit row for a session token, 404 for the API token**. omp tolerates any non-SSE answer ("a GET answered with 405, another error status … runs without a listener"), but the audit row is noise on every session start and the transport specifies 405. **Fixed in Task 1.**
   5. `POST tools/list`, `POST tools/call` → JSON answers. With `tools.commands: true` (the overlay) the tool is listed in the system prompt as `mcp__overlord_<tool>` and called by a `bash` tool call whose command is `mcp__overlord_<tool> …`; the tool result carries the tool's text.
   6. The server's `instructions` reach omp's system prompt under "MCP Server Instructions" (this is how an empty server is observable).
2. **`/api/mcp` for a non-session** (`routes/mcp.rs:94-162`, `gate.rs`): `Principal::Bearer` (the API token) and `Principal::User` pass the gate, `session_of` is `None`, so `tools/list` is `[]`, `initialize` answers with the instructions "overlord's tools are a workspace session's: this caller is none, so it has none.", and `tools/call` is a refused tool result (`isError`). No 401. An existing test covers the user's token; Task 1 adds the API token.
3. **The route needs no `Accept` check** and answers `application/json` (`json_response`), a 202 with an empty body for any message without `id`.
4. **omp's tool call deadline** is 10 minutes by default; the bridge had the same omp-side deadline, so long verbs are not regressed.
5. **Settings › MCP logins read `mcp.json` on their own** (#877: `mcp_auth/config.rs::http_servers`, used by `routes/mcp_auth.rs::servers` and by `named`, the login's lookup): every enabled entry with `type: "http"` and a `url` (or a `url` and no `command`) is listed; one with an `Authorization` header of its own is `authorized`, shown `none` and never probed. The stdio `overlord` entry is invisible to it today; the `http` one would be listed (Deviation 2).
6. **The guard rule `overlord-tool`** (`crates/overlord-core/src/guard/rules/overlord.rs`, `crates/overlord/src/guard/session.rs:333`) keys on the verb path and the tool names `mcp__overlord_<verb>`; nothing references the bridge or the transport. Unchanged; the acceptance test of Task 6 asserts the tool names omp lists.
7. **`mcp.json` rewrite** (`omp.rs::ensure_mcp_json`, l.277-328): moves a non-empty `servers` to `mcpServers` when `mcpServers` is empty, then `insert("overlord", managed_entry())` (l.324): the old stdio entry is replaced whole on the next omp start, and `write_if_changed` leaves the file untouched when nothing changed.

## Preconditions from other PRs

1. **PR 1 relaunches the stored children only after the API listener is bound.** omp resolves `${OVERLORD_URL}` and connects to `/api/mcp` once, at its start, and has no reconnect: a failed connect leaves the `overlord` server `failed` for the life of the process (omp docs, `mcp-runtime-lifecycle.md`: "There is no reconnect ladder, crash breaker or background retry schedule in the session"; the first connect failure is recorded in the manager's `errors`). On #877, `daemon_hosting` starts the children (`daemon/mod.rs:457-458`) before `listen` binds the port (`:515`). PR 1 (its Task 7) makes the order `Hosting::load` → `listen(&env)` → `compose_loops` → `hosting.resume()` (the relaunch) → `daemon.run`: a bound listener queues connections in the kernel backlog until `daemon.run` serves, so a child relaunched at boot connects without a refusal. This PR depends on that order and does not enforce it: **Task 0 checks it before anything else.**
2. **Rollout and rollback need no step of their own.** An upgrade restarts overlordd, which stops every child and relaunches each at boot (PR 1); every omp start runs `omp::ensure`, which replaces the old stdio `overlord` entry whole (fact 7), so no child runs the deleted `overlord mcp` verb after the upgrade. A downgrade works the same way in reverse: the older binary's `ensure_mcp_json` replaces the `http` entry with its stdio one at the next omp start, and that binary still has the verb.
3. **What PR 3 (`docs/plans/2026-12-04-pr3-mcp-auth-omp.md`, its Preconditions 10-12 and Task 0) builds on; keep each as written here.** `omp::OVERLORD_SERVER`, `omp::MCP_AUTHORIZATION` and `managed_entry()` (Task 2); the `overlord` filter inside `mcp_auth/config.rs::http_servers` (Task 2); `api_mcp_auth.rs`'s `world()` listing `"overlord": overlord::omp::managed_entry()` first, with `servers_login_through_the_callback_and_logout` expecting no `overlord` row (Task 2); `OVERLORD_EXE` still in omp's launch env (Task 2); `omp_real.rs`'s `omp_real_sees_an_empty_overlord_server_with_the_api_token` and its `axum::http::Method` import (Task 6); and the sentences PR 3 edits by their text (Task 4's `cli/omp.rs` doc, Task 7's README).

## Deviations from the spec

The spec's section 2 is right about the endpoint and the entry. Checked against the code it misses four things; each gets a task.

1. **`GET`/`DELETE /api/mcp` are not answered as Streamable HTTP specifies.** The spec calls `/api/mcp` a ready "stateless Streamable HTTP MCP server". With a session token, the gate refuses `GET /api/mcp` (403) and writes a `refused` `read` audit row; with the API token or the user's, the answer is 404 (`api/mod.rs`: `.method_not_allowed_fallback(gate::no_route)` turns the 405 of every method router into `no_route`'s 404). omp opens that GET after every `initialize`. Resolution (Task 1): the gate lets a session's token through to `/api/mcp` for `POST`, `GET` and `DELETE` only (any other method stays a refused read, 403 and its audit row); the route answers `GET` and `DELETE` 405 with `Allow: POST`, no audit row. Audit and gate consequences: a session's `GET`/`DELETE` of `/api/mcp` leaves no `read` row any more, and nothing it can do there has an effect; `POST` keeps its `mcp.call` rows and the gate's access classes; a passkey session's `DELETE` without CSRF reaches the same 405 (the `Blocked` mark is never read: `no_stream` is not wrapped by `Guard`) instead of a CSRF 403, which changes nothing since the handler does nothing. `PUT`, `PATCH` and the rest keep answering 404 (the user, the API token) or 403 (a session), as for any other route.
2. **Settings → MCP logins would list the managed entry.** `mcp_auth/config.rs::http_servers` (fact 5) lists every `http` server of `mcp.json`; today the stdio `overlord` entry is invisible to it, the new `http` one would appear as a server with the literal URL `${OVERLORD_URL}/api/mcp` and a "none" state, and `named` would let `POST /api/mcp-auth/login {"server": "overlord"}` start a login against that literal URL. Resolution (Task 2): `http_servers` skips the server named `overlord`, which covers the list and the login lookup (PR 3's Task 0 checks for that filter in that file).
3. **A trailing slash in `OVERLORD_URL`.** The bridge trimmed it (`mcp_bridge.rs`: `trim_end_matches('/')`); `${OVERLORD_URL}/api/mcp` would turn it into `//api/mcp`, a 404. Resolution (Task 2): `bind::overlord_url` returns the URL without trailing slashes (it feeds both `OVERLORD_URL` in every session's env and `client enroll`).
4. **`overlord omp` on a host where overlordd never ran.** The spec reads the API token from `$OVERLORD_STATE_DIR/api-token`; that file is created by overlordd's first start. Resolution (Task 4): without the file, and without both variables already in the shell, `overlord omp` sets neither; omp then reports its `overlord` server as failed (placeholders stay literal) and everything else works. A shell that already holds `OVERLORD_URL` and `OVERLORD_TOKEN` keeps them.

## File structure

| File | Responsibility | Task |
|---|---|---|
| `crates/overlord/src/daemon/mod.rs` (read only) | boot-order precondition: bind before `hosting.resume()` | 0 |
| `crates/overlord/src/api/gate.rs` | a session's token reaches `/api/mcp` for POST, GET and DELETE | 1 |
| `crates/overlord/src/api/routes/mcp.rs` | GET/DELETE → 405 `Allow: POST`; module doc | 1 |
| `crates/overlord/tests/it/api_mcp.rs` | pins: omp's handshake, API token = empty server, 405 | 1 |
| `crates/overlord/src/omp.rs` | `OVERLORD_SERVER`, `MCP_URL`, `MCP_AUTHORIZATION`, `managed_entry` → http | 2 |
| `crates/overlord/src/bind.rs` | `overlord_url` without trailing slash | 2 |
| `crates/overlord/src/mcp_auth/config.rs`, `tests/it/api_mcp_auth.rs` | MCP logins skip the `overlord` entry | 2 |
| `crates/overlord/src/rpc/supervisor/mod.rs`, `rpc/supervisor/child.rs` | `OVERLORD_EXE` docs no longer name an MCP entry | 2 |
| `crates/overlord/src/cli/omp.rs`, `tests/it/omp_cli.rs` | `overlord omp` sets `OVERLORD_URL`/`OVERLORD_TOKEN` | 4 |
| `crates/overlord/src/mcp_bridge.rs` (deleted), `lib.rs`, `cli/mod.rs`, `cli/access.rs`, `tests/it/remote_client.rs`, `goldens/cli/usage-no-verb/stderr` | bridge and verb removed, tests migrated | 5 |
| `crates/overlord/tests/it/api_support/mod.rs`, `tests/it/omp_real.rs`, `justfile` | `just test-omp` acceptance through the http entry | 6 |
| `README.md`, `docs/FEATURES.md` | behaviour docs | 7 |

---

### Task 0: check the boot-order precondition (read-only, no commit)

**Files:** none modified. Read `crates/overlord/src/daemon/mod.rs` on the PR 1 branch this one is stacked on.

- [ ] **Step 1: Confirm the order**

Run: `rg -n 'listen\(&env\)|hosting\.resume\(\)|daemon\.run\(' crates/overlord/src/daemon/mod.rs`
Expected: the `listen(&env)` hit comes before the `hosting.resume()` hit, which comes before the `daemon.run(` hit. `Hosting::load` (children's store read, orphans reaped) may come earlier, but nothing before the bind may start a child. If the relaunch (`resume`, or the `daemon_hosting`/`Supervisor::start` of #877's shape) precedes `listen`, stop: PR 1 must be amended to relaunch after the bind. Do not work around it in this PR: omp connects once.

---

### Task 1: `/api/mcp` answers what omp and Streamable HTTP expect

**Files:**
- Modify: `crates/overlord/src/api/gate.rs:83-86` (the comment and guard of the `Principal::Child` arm)
- Modify: `crates/overlord/src/api/routes/mcp.rs:1-5` (module doc), `:9-12` (imports), `:28-34` (`router`), new `no_stream` after `router`
- Test: `crates/overlord/tests/it/api_mcp.rs` (append three tests)

**Interfaces:**
- Consumes: `Api`/`api()`/`a.rpc`/`a.listed`/`a.call`/`a.session` helpers already in `api_mcp.rs`; `api_support::{As, audit_rows, send}`.
- Produces: `GET`/`DELETE /api/mcp` → `405`, header `Allow: POST`, empty body, no audit row, for a session token, the API token and the user's token (a passkey session reaches the same route and the same answer; no test pins it). Any other method as a session (`PUT`) stays `403` with its `refused` row. `POST /api/mcp` unchanged. Nothing is added to `openapi.json` (the new route is a plain `.route`, undocumented like every non-`utoipa::path` method).

- [ ] **Step 1: Write the tests**

Append to `crates/overlord/tests/it/api_mcp.rs` (all names it uses are already imported there: `As`, `Method`, `StatusCode`, `send`, `audit_rows`, `json`):

```rust
#[tokio::test]
async fn omps_handshake_is_sent_to_initialize_and_to_the_revision_this_server_speaks() {
    let a = api();
    let ann = a.session("Ann");
    // omp's first POST is a 2026-07-28 `server/discover`. A JSON-RPC error answered with a 200 is how a
    // handshake-era server says "not me": omp then runs `initialize`.
    let discover = a.rpc(&ann, "server/discover", json!({})).await;
    assert_eq!(discover["error"]["code"], -32601, "{discover}");
    // omp's `initialize` asks for 2025-11-25, which this server does not speak: it answers its newest revision, which
    // omp accepts and then sends as `MCP-Protocol-Version`.
    let init = a
        .rpc(
            &ann,
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {"roots": {"listChanged": false}},
                "clientInfo": {"name": "omp-coding-agent", "version": "1.0.0"}
            }),
        )
        .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18", "{init}");
}

#[tokio::test]
async fn the_api_token_is_an_empty_server_not_a_refusal() {
    let a = api();
    // `overlord omp` hands omp the API token: its `overlord` server connects and offers nothing.
    let init = a
        .rpc(
            &As::Bearer,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
        )
        .await;
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("this caller is none"),
        "{init}"
    );
    assert!(a.listed(&As::Bearer).await.is_empty());
    let (texts, is_error) = a.call(&As::Bearer, "msg_inbox", json!({})).await;
    assert!(is_error, "{texts:?}");
}

#[tokio::test]
async fn the_streams_a_stateless_server_has_none_of_are_a_405_for_a_session_too() {
    let a = api();
    let loup = As::Header(format!(
        "Bearer {}",
        mint_loup_token(&a.f.open_db(), "laptop", 1.0).unwrap()
    ));
    for who in [a.session("Ann"), As::Bearer, loup] {
        for method in [Method::GET, Method::DELETE] {
            let res = send(&a.app, method.clone(), "/api/mcp", &who, None).await;
            assert_eq!(res.status, StatusCode::METHOD_NOT_ALLOWED, "{method} as {who:?}");
            assert_eq!(res.header("allow"), Some("POST"), "{method} as {who:?}");
        }
    }
    // omp's GET listener is no refused read: nothing reaches the audit trail.
    let rows = audit_rows(&a.f.open_db());
    assert!(
        rows.iter().all(|r| r.2.as_deref() != Some("/api/mcp")),
        "{rows:?}"
    );
    // The gate opens `/api/mcp` to a session for POST, GET and DELETE only: another method is still a refused read.
    let put = send(&a.app, Method::PUT, "/api/mcp", &a.session("Ann"), None).await;
    assert_eq!(put.status, StatusCode::FORBIDDEN, "{}", put.text);
}
```

- [ ] **Step 2: Run them to see the third fail**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(api_mcp::)'`
Expected: `the_streams_a_stateless_server_has_none_of_are_a_405_for_a_session_too` FAILS (`left: 403` for the session's GET, the first assertion); the two others PASS (they pin behaviour that already holds).

- [ ] **Step 3: Let a session's token through to `/api/mcp` for POST, GET and DELETE**

In `crates/overlord/src/api/gate.rs` replace the comment and guard of the `Principal::Child` arm (l.83-86, up to but not including the `{` that opens the arm's body):

```rust
        // A session's client token runs verbs, as such or as its profile's MCP tools (their access classes and
        // gates decide); any other request of a session's is one of the allowlisted reads.
        Principal::Child { .. }
            if (path == "/api/verb" || path == "/api/mcp") && parts.method == Method::POST =>
```

with:

```rust
        // A session's client token runs verbs, as such or as its profile's MCP tools (their access classes and
        // gates decide); any other request of a session's is one of the allowlisted reads. `/api/mcp` is also open to
        // its `GET` and `DELETE`: the route answers 405, as Streamable HTTP's clients (omp's GET listener) expect,
        // rather than this gate refusing, and auditing, a read no session may make. Any other method stays refused.
        Principal::Child { .. }
            if (path == "/api/verb" && parts.method == Method::POST)
                || (path == "/api/mcp"
                    && matches!(parts.method, Method::POST | Method::GET | Method::DELETE)) =>
```

- [ ] **Step 4: Answer 405 from the route**

In `crates/overlord/src/api/routes/mcp.rs`:

1. Module doc (l.1-5): after `A notification answers 202.` insert `\`GET\` and \`DELETE\` answer 405 (\`Allow: POST\`): there is no session to end and no server-to-client stream.`, and say `the other JSON-RPC methods write no row`. The doc becomes:

```rust
//! `POST /api/mcp`: a session's overlord verbs as MCP tools (Streamable HTTP, JSON answers only, stateless). One
//! JSON-RPC message per request: `initialize`, `ping`, `tools/list` (the caller's role's tools, `cli::tools`) and
//! `tools/call`, which builds the verb's argv and runs it as the session through the dispatcher `POST /api/verb` uses:
//! its access class and its gates decide, and the tool's text is the verb's stdout. A notification answers 202. `GET`
//! and `DELETE` answer 405 (`Allow: POST`): the server holds no session to end and opens no server-to-client stream.
//! Audited as `mcp.call`, target the tool; the other JSON-RPC methods write no row. omp reaches it through the
//! `overlord` entry of `mcp.json` (`crate::omp::managed_entry`).
```

2. Imports: replace `use axum::http::StatusCode;` with the first line below, and add the second after `use axum::response::Response;` (rustfmt keeps `use` lines sorted):

```rust
use axum::http::{HeaderValue, StatusCode, header};
use axum::routing::get;
```

3. Replace `router` (l.28-34) and add `no_stream` right after it:

```rust
pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(
            audited("mcp.call", Target::Body(tool_of))
                .cap(BodyCap::verb())
                .on(routes!(answer)),
        )
        .route("/mcp", get(no_stream).delete(no_stream))
}

/// Streamable HTTP's other two methods: the optional `GET` stream omp opens after `initialize`, and the `DELETE` that
/// ends a session. This server keeps no session and sends nothing unasked, which the transport has it say with a 405.
async fn no_stream() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST"));
    response
}
```

Leave the `#[utoipa::path]` doc comment of `answer` untouched: changing it would change `openapi.json`.

- [ ] **Step 5: Run the tests**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(api_mcp::) | test(api_session_reads::) | test(api_openapi::)'`
Expected: PASS (the three new tests, the session-reads gate tests, and `committed_openapi_is_the_generated_document`, which proves `openapi.json` did not drift).

- [ ] **Step 6: Commit**

```bash
git add crates/overlord/src/api/gate.rs crates/overlord/src/api/routes/mcp.rs crates/overlord/tests/it/api_mcp.rs
git commit -m "feat(mcp): /api/mcp answers GET and DELETE 405, so omp's stream probe is no refused read"
```

---

### Task 2: the managed entry becomes the http endpoint

**Files:**
- Modify: `crates/overlord/src/omp.rs:64-65` (`OVERLORD_EXE_VAR`'s doc), `:212-220` (`managed_entry`), `:324` (the insert), tests module (append)
- Modify: `crates/overlord/src/bind.rs:288-295` (`overlord_url`), tests module at the bottom
- Modify: `crates/overlord/src/mcp_auth/config.rs:1-4` (module doc), `:35-50` (`http_servers`), tests module (append)
- Modify: `crates/overlord/src/rpc/supervisor/mod.rs` (the doc of `Shared`'s `overlord_exe` field, the warning in `fn overlord_exe`), `crates/overlord/src/rpc/supervisor/child.rs` (the doc of `fn overlord_exe`)
- Test: `crates/overlord/tests/it/api_mcp_auth.rs:190-197` (the `mcp.json` fixture of `world()`)

**Interfaces:**
- Consumes: nothing from Task 1.
- Produces (used by Tasks 4 and 6, and by PR 3):
  - `pub const crate::omp::OVERLORD_SERVER: &str = "overlord"`
  - `pub const crate::omp::MCP_URL: &str = "${OVERLORD_URL}/api/mcp"`
  - `pub const crate::omp::MCP_AUTHORIZATION: &str = "Bearer ${OVERLORD_TOKEN}"`
  - `pub fn crate::omp::managed_entry() -> serde_json::Value` (same signature; now the http entry)
  - `crate::bind::overlord_url(env: &Env) -> String` (same signature; no trailing slash)

- [ ] **Step 1: Write the failing tests**

(a) `crates/overlord/src/omp.rs`, append inside `mod tests` (it already imports `serde_json::{Value, json}` and has `env_in`):

```rust
    #[test]
    fn the_managed_entry_is_overlordds_mcp_endpoint_over_http_with_the_sessions_token() {
        assert_eq!(
            managed_entry(),
            json!({
                "type": "http",
                "url": "${OVERLORD_URL}/api/mcp",
                "headers": {"Authorization": "Bearer ${OVERLORD_TOKEN}"}
            })
        );
    }

    #[test]
    fn the_stdio_entry_an_earlier_release_wrote_is_replaced_whole_and_then_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let file = dir.path().join("agent/mcp.json");
        std::fs::create_dir_all(dir.path().join("agent")).unwrap();
        std::fs::write(
            &file,
            r#"{"mcpServers":{"overlord":{"type":"stdio","command":"${OVERLORD_EXE}","args":["mcp"],"env":{"OVERLORD_URL":"${OVERLORD_URL}","OVERLORD_TOKEN":"${OVERLORD_TOKEN}"}},"exa":{"url":"https://x"}}}"#,
        )
        .unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["overlord"], managed_entry());
        assert_eq!(v["mcpServers"]["overlord"]["type"], "http");
        assert!(v["mcpServers"]["overlord"].get("command").is_none());
        assert_eq!(v["mcpServers"]["exa"]["url"], "https://x");
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            before,
            "rewritten although unchanged"
        );
    }
```

(b) `crates/overlord/src/bind.rs`: replace the test module's import line `use super::pane_era;` with the two lines below and append the test:

```rust
    use super::{overlord_url, pane_era};
    use overlord_core::Env;
```

```rust
    #[test]
    fn overlord_url_has_no_trailing_slash_for_the_mcp_entry_appends_a_path() {
        let named = Env::empty().with("OVERLORD_URL", "https://overlord.example//");
        assert_eq!(overlord_url(&named), "https://overlord.example");
        let own = Env::empty().with("OVERLORD_API_PORT", "7391");
        assert_eq!(overlord_url(&own), "http://127.0.0.1:7391");
    }
```

(c) `crates/overlord/tests/it/api_mcp_auth.rs`: add Overlord's own entry first in the fixture's `mcp.json` (`world()`, l.190). The existing assertion in `servers_login_through_the_callback_and_logout` (the list of five states, no `overlord`) then pins that MCP logins never list the managed entry, whatever it becomes:

```rust
        json!({"mcpServers": {
            "overlord": overlord::omp::managed_entry(),
            "docs": {"type": "http", "url": format!("{base}/mcp")},
```

(d) `crates/overlord/src/mcp_auth/config.rs`, append inside `mod tests` (it already has the `load` helper and `json!`). The entry is written out, not taken from `managed_entry()`, so the test fails before Step 3 whatever order the steps land in:

```rust
    #[test]
    fn overlords_own_entry_is_no_server_to_log_in_to() {
        let servers = load(
            &json!({"mcpServers": {
                "overlord": {"type": "http", "url": "${OVERLORD_URL}/api/mcp",
                             "headers": {"Authorization": "Bearer ${OVERLORD_TOKEN}"}},
                "docs": {"type": "http", "url": "http://d"},
            }})
            .to_string(),
        );
        let names: Vec<&str> = servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["docs"]);
    }
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run --locked -p overlord --lib -E 'test(omp::tests) | test(bind::tests) | test(mcp_auth::config)'` then `cargo nextest run --locked -p overlord --test it -E 'test(api_mcp_auth::)'`
Expected: FAIL: `the_managed_entry_is_overlordds…` (`type` is `stdio`), `the_stdio_entry…` (`type` is not `http`), `overlord_url_has_no_trailing_slash…` (`https://overlord.example//`) and `overlords_own_entry_is_no_server_to_log_in_to` (`overlord` listed). `servers_login_through_the_callback_and_logout` still PASSES here (the managed entry is still `stdio`, which `http_servers` never lists); it would fail after Step 3 without the filter, with an extra `("overlord", "none")` row.

- [ ] **Step 3: Implement**

In `crates/overlord/src/omp.rs` replace `managed_entry` (l.212-220) with:

```rust
/// The name of overlord's MCP server in every agent's `mcp.json`: its tools are `mcp__overlord_<verb>`.
pub const OVERLORD_SERVER: &str = "overlord";

/// Where overlordd serves it. omp replaces each `${…}` from the environment a session starts with
/// (`bind::session_env`); `overlord omp` gives an omp of the user's the same two variables (`cli::omp`).
pub const MCP_URL: &str = "${OVERLORD_URL}/api/mcp";

/// The session's own token, which `/api/mcp` takes for the session whose tools it lists.
pub const MCP_AUTHORIZATION: &str = "Bearer ${OVERLORD_TOKEN}";

/// The managed `overlord` entry of `mcp.json`: overlordd's `POST /api/mcp`, over HTTP.
pub fn managed_entry() -> Value {
    json!({
        "type": "http",
        "url": MCP_URL,
        "headers": {"Authorization": MCP_AUTHORIZATION},
    })
}
```

and in `ensure_mcp_json` (l.324) replace `.insert("overlord".to_owned(), managed_entry());` with `.insert(OVERLORD_SERVER.to_owned(), managed_entry());`.

`OVERLORD_EXE_VAR` (l.66) stays: `ensure` still puts `OVERLORD_EXE` in omp's environment (l.427), and PR 3's `!${OVERLORD_EXE} mcp-auth token` header needs it. Only its doc (l.64-65, "the managed `overlord` entry of `mcp.json` runs `${OVERLORD_EXE} mcp`") goes stale; replace those two lines with:

```rust
/// The variable an omp child gets naming Overlord's executable: an absolute path an `mcp.json` entry can run as
/// `${OVERLORD_EXE}`.
```

The supervisor says the same stale thing (find each with `rg -n "MCP entry" crates/overlord/src/rpc`; PR 1 may have moved them):
- `rpc/supervisor/mod.rs`, the doc of `Shared`'s `overlord_exe` field: ``The Overlord executable omp's MCP entry runs ([`crate::omp::OVERLORD_EXE_VAR`]), resolved once here.`` → ``The Overlord executable omp gets as [`crate::omp::OVERLORD_EXE_VAR`], resolved once here.``
- `rpc/supervisor/mod.rs`, `fn overlord_exe`: the warning `"overlord's own executable: {e}; omp's MCP entry cannot start it"` → `"overlord's own executable: {e}; omp gets an empty OVERLORD_EXE"` (no test reads it).
- `rpc/supervisor/child.rs`, the doc of `fn overlord_exe`: ``The Overlord executable omp's MCP entry runs, resolved once by [`Supervisor::new`].`` → ``The Overlord executable omp gets as `OVERLORD_EXE`, resolved once by [`Supervisor::new`].``

In `crates/overlord/src/bind.rs` replace `overlord_url`:

```rust
/// Where a client reaches overlordd's API, without a trailing slash (the managed MCP entry appends `/api/mcp`):
/// `OVERLORD_URL` when overlordd's config names one (a host another machine can reach), else its own loopback port.
pub fn overlord_url(env: &Env) -> String {
    env.get("OVERLORD_URL").map_or_else(
        || format!("http://127.0.0.1:{}", api_port(env)),
        |url| url.trim_end_matches('/').to_owned(),
    )
}
```

In `crates/overlord/src/mcp_auth/config.rs`:

1. Module doc (l.1-4) becomes:

```rust
//! `<agent dir>/mcp.json`, read for the HTTP servers MCP OAuth logs in to: the servers are `mcpServers`, or `servers`
//! when `mcpServers` is absent or empty. An entry with `url` (and no `command`, or `type: "http"`) is a Streamable HTTP
//! server; `enabled: false`, a stdio entry and any other `type` (`sse`) are skipped, and so is `overlord`, Overlord's
//! own server (`crate::omp::managed_entry`), which takes a session's token, never a login. Values are read as written:
//! no `${VAR}` replacement, no `!cmd` header.
```

2. `http_servers`: insert the filter between `.flatten()` and `.filter_map(|(name, entry)| server_of(name, entry))`, so it covers both the MCP logins list (`routes/mcp_auth.rs::servers`) and the login lookup (`named`):

```rust
        .flatten()
        // Overlord's own server takes the session's token, never a login: it is not the user's to log in to.
        .filter(|(name, _)| name.as_str() != crate::omp::OVERLORD_SERVER)
        .filter_map(|(name, entry)| server_of(name, entry))
```

- [ ] **Step 4: Run the tests**

Run: `cargo nextest run --locked -p overlord --lib -E 'test(omp::tests) | test(bind::tests) | test(mcp_auth::config)'` then `cargo nextest run --locked -p overlord --test it -E 'test(api_mcp_auth::) | test(omp_contained::) | test(enroll)'`
Expected: PASS. (`omp_contained::an_omp_child_is_contained…` compares `mcp.json`'s `overlord` entry to `managed_entry()`, so it follows the change.)

- [ ] **Step 5: Commit**

```bash
git add crates/overlord/src/omp.rs crates/overlord/src/bind.rs crates/overlord/src/mcp_auth/config.rs crates/overlord/src/rpc/supervisor/mod.rs crates/overlord/src/rpc/supervisor/child.rs crates/overlord/tests/it/api_mcp_auth.rs
git commit -m "feat(omp): the managed overlord entry is overlordd's /api/mcp over http"
```

---

### Task 3: removed (no native agent below this stack)

Nothing to do and nothing to commit. The plan hardened against `main` had the native agent mount the same `http` server here; `refactor/remove-native-agent` (#877), which this stack sits on, already deleted `crates/overlord-agent` (with `McpConfig::mount`), `crates/overlord/src/agent_cmd.rs`, `tests/it/agent_mcp.rs` and the `overlord agent` verb. The number is kept so that "Task 4" to "Task 7" here and "PR 2 Task 2" / "PR 2 Task 6" in PR 3's plan keep naming the same tasks.

---

### Task 4: `overlord omp` gives omp the URL and the API token

**Files:**
- Modify: `crates/overlord/src/cli/omp.rs` (whole file, 30 lines)
- Test: `crates/overlord/tests/it/omp_cli.rs` (append a helper and three tests)

**Interfaces:**
- Consumes: `crate::bind::overlord_url(&Env) -> String` (Task 2, no trailing slash), `StateDir::resolve(&Env) -> Result<StateDir, Error>` and `StateDir::api_token_file()` (`overlord-core/src/state.rs`).
- Produces: `overlord omp` runs omp with `OVERLORD_URL` and `OVERLORD_TOKEN` set: the shell's own when it holds both; else `overlord_url(env)` and the trimmed content of `<state dir>/api-token`; else neither.

- [ ] **Step 1: Write the failing tests**

Append to `crates/overlord/tests/it/omp_cli.rs` (the file already imports `BTreeMap` and `PermissionsExt as _`):

```rust
/// `overlord omp` run against a stub omp that prints its environment, from a bare one plus `extra`; the variables it
/// printed. `token` is written as the state dir's `api-token` when some.
fn omp_env(extra: &[(&str, &str)], token: Option<&str>) -> BTreeMap<String, String> {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    if let Some(token) = token {
        std::fs::write(state.join("api-token"), format!("{token}\n")).unwrap();
    }
    let stub = dir.path().join("omp-stub");
    std::fs::write(&stub, "#!/bin/sh\nenv\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_overlord"));
    command
        .arg("omp")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir.path().join("home"))
        .env("OVERLORD_ROOT", dir.path().join("root"))
        .env("OVERLORD_AGENT_DIR", dir.path().join("agent"))
        .env("OVERLORD_STATE_DIR", &state)
        .env("OVERLORD_OMP", &stub)
        .env("OVERLORD_API_PORT", "7391");
    for (name, value) in extra {
        command.env(name, value);
    }
    let out = command.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

#[test]
fn overlord_omp_gives_omp_overlordds_url_and_the_api_token_for_its_overlord_entry() {
    let env = omp_env(&[], Some("api-secret"));
    assert_eq!(env["OVERLORD_URL"], "http://127.0.0.1:7391");
    assert_eq!(env["OVERLORD_TOKEN"], "api-secret");
}

#[test]
fn an_overlord_url_and_token_already_in_the_shell_are_left_alone() {
    let env = omp_env(
        &[
            ("OVERLORD_URL", "https://o.example"),
            ("OVERLORD_TOKEN", "ovl_u_mine"),
        ],
        Some("api-secret"),
    );
    assert_eq!(env["OVERLORD_URL"], "https://o.example");
    assert_eq!(env["OVERLORD_TOKEN"], "ovl_u_mine");
}

#[test]
fn no_api_token_on_this_host_sets_neither_variable() {
    let env = omp_env(&[], None);
    assert!(
        !env.contains_key("OVERLORD_URL") && !env.contains_key("OVERLORD_TOKEN"),
        "{env:?}"
    );
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(omp_cli::)'`
Expected: `overlord_omp_gives_omp_overlordds_url_and_the_api_token…` FAILS (`OVERLORD_URL` missing from the printed environment: `index not found`); the other two PASS.

- [ ] **Step 3: Implement**

Replace `crates/overlord/src/cli/omp.rs` with:

```rust
//! `overlord omp`: the omp Overlord's sessions run on, contained (`crate::omp`), for what only its terminal UI does:
//! `/login`, `/mcp` OAuth logins, `/mcp list`. Its MCP logins are omp's own (its `agent.db`). No Overlord extension
//! loads: they serve sessions. Its `overlord` MCP server (the managed entry of `mcp.json`) is overlordd's `/api/mcp`,
//! which lists no tool to an omp that is no session: [`overlordd_vars`] gives it the URL and a token to connect with.

use std::collections::BTreeMap;
use std::io::ErrorKind;

use overlord_core::state::StateDir;
use overlord_core::{Env, Error};

use super::{Ctx, Output};

/// The two variables the managed `overlord` entry expands (`crate::omp::MCP_URL`, `MCP_AUTHORIZATION`): the shell's
/// own when it holds both (a session's, or a client's), else overlordd's URL with the API token this host's overlordd
/// keeps in `<state dir>/api-token`. None when no overlordd ever ran here: the entry's placeholders then stay literal
/// and omp reports that one server as failed, which costs nothing else.
fn overlordd_vars(env: &Env) -> Result<BTreeMap<String, String>, Error> {
    let held = |name: &str| env.get(name).is_some_and(|v| !v.is_empty());
    if held("OVERLORD_URL") && held("OVERLORD_TOKEN") {
        return Ok(BTreeMap::new());
    }
    let file = StateDir::resolve(env)?.api_token_file();
    let token = match std::fs::read_to_string(&file) {
        Ok(text) => text.trim().to_owned(),
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Error::internal(format!("{}: {e}", file.display()))),
    };
    if token.is_empty() {
        return Ok(BTreeMap::new());
    }
    Ok(BTreeMap::from([
        ("OVERLORD_URL".to_owned(), crate::bind::overlord_url(env)),
        ("OVERLORD_TOKEN".to_owned(), token),
    ]))
}

pub fn run(ctx: &Ctx) -> Result<Output, Error> {
    let exe = std::env::current_exe()
        .map_err(|e| Error::internal(format!("overlord's own executable: {e}")))?;
    let launch = crate::omp::ensure(&ctx.env, &exe.to_string_lossy(), false)?;
    let overlordd = overlordd_vars(&ctx.env)?;
    let (program, args) = launch
        .argv
        .split_first()
        .ok_or_else(|| Error::internal("omp: no program"))?;
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(ctx.env.vars())
        .envs(&overlordd)
        .envs(&launch.env);
    for name in &launch.unset {
        command.env_remove(name);
    }
    let status = command
        .status()
        .map_err(|e| Error::internal(format!("omp ({program}): {e}")))?;
    Ok(Output::Exit(status.code().unwrap_or(1)))
}
```

(`overlord_core::Env` is already a dependency of the crate; `Ctx.env` is an `Env`.)

- [ ] **Step 4: Run the tests**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(omp_cli::)'`
Expected: PASS (the pre-existing `overlord_omp_runs_the_contained_omp_and_exits_with_its_code` too: its home has no state dir, so no variable is added).

- [ ] **Step 5: Commit**

```bash
git add crates/overlord/src/cli/omp.rs crates/overlord/tests/it/omp_cli.rs
git commit -m "feat(omp): overlord omp gives omp overlordd's URL and the API token for its overlord entry"
```

---

### Task 5: delete the bridge and the `overlord mcp` verb

A mechanical removal; the grep in Step 5 proves nothing references what is gone.

**Files:**
- Delete: `crates/overlord/src/mcp_bridge.rs` (260 lines: `Post`, `Overlordd`, `overlordd`, `empty_answer`, `relayed`, `serve` and their tests)
- Modify: `crates/overlord/src/lib.rs:29` (drop `pub mod mcp_bridge;`)
- Modify: `crates/overlord/src/cli/mod.rs:5` (doc), `:796-809` (the `add_hidden("mcp", …)` block; PR 1 moves it down)
- Modify: `crates/overlord/src/cli/access.rs:31` (drop `| "mcp"` from the `Access::Local` list)
- Modify: `crates/overlord/tests/it/remote_client.rs:3-5` (module doc), `:482-549` (the `Mcp` struct, `impl Mcp`, `impl Drop for Mcp`), `:564-565` (the two `Mcp::start` calls); PR 1 moves both ranges one line up
- Golden: `crates/overlord-testkit/goldens/cli/usage-no-verb/stderr`

**Interfaces:**
- Consumes: Tasks 2 and 4 (nothing launches `overlord mcp` any more: omp's managed entry is http, and `overlord omp` gives that entry its variables).
- Produces: no `mcp` leaf in the registry; `remote_client`'s `Mcp` becomes an HTTP JSON-RPC client of `POST /api/mcp` with `Mcp::start(url: &str, token: &str) -> Mcp`, `Mcp::rpc(&mut self, method: &str, params: Value) -> Value`, `Mcp::ok(&mut self, tool: &str, arguments: Value) -> Value` (same call surface as today).

- [ ] **Step 1: Rewrite the remote-client MCP test to speak HTTP (the test that must keep proving the tools work from a stateless client)**

In `crates/overlord/tests/it/remote_client.rs`:

1. Module doc l.3-5: replace `(and again through their MCP tools, \`overlord mcp\` relaying to \`POST /api/mcp\`)` with `(and again through their MCP tools, straight at \`POST /api/mcp\` as omp reaches it)`.
2. Replace the `Mcp` struct, `impl Mcp` (`start`, `send`, `rpc`, `ok`) and `impl Drop for Mcp` (l.482-549, from the `/// One agent MCP connection` doc line through the closing brace of the `Drop` impl) with:

```rust
/// One agent's MCP connection: `POST /api/mcp` of overlordd at `url`, as the session `token` proves, the way omp
/// reaches it (JSON answers, a 202 to a notification, no session id).
struct Mcp {
    runtime: tokio::runtime::Runtime,
    http: reqwest::Client,
    endpoint: String,
    token: String,
    next: i64,
}

impl Mcp {
    fn start(url: &str, token: &str) -> Mcp {
        let mut mcp = Mcp {
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            endpoint: format!("{url}/api/mcp"),
            token: token.to_owned(),
            next: 0,
        };
        let init = mcp.rpc(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "agent", "version": "0"}}),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "overlord", "{init}");
        let (status, _) = mcp.post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        assert_eq!(status, 202);
        mcp
    }

    /// One message posted: the status and the body overlordd answered.
    fn post(&self, message: &Value) -> (u16, String) {
        self.runtime.block_on(async {
            let res = self
                .http
                .post(&self.endpoint)
                .bearer_auth(&self.token)
                .header("accept", "application/json, text/event-stream")
                .json(message)
                .send()
                .await
                .unwrap();
            (res.status().as_u16(), res.text().await.unwrap())
        })
    }

    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let mut message = json!({"jsonrpc": "2.0", "id": self.next, "method": method});
        message["params"] = params;
        let (status, text) = self.post(&message);
        assert_eq!(status, 200, "{text}");
        let answer: Value = serde_json::from_str(&text).unwrap_or_else(|_| panic!("{text:?}"));
        assert_eq!(answer["id"], self.next, "{answer}");
        answer
    }

    /// The tool's text as JSON when it succeeds, else a panic with what it said.
    fn ok(&mut self, tool: &str, arguments: Value) -> Value {
        let mut params = json!({"name": tool});
        params["arguments"] = arguments;
        let answer = self.rpc("tools/call", params);
        let text = answer["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{tool}: {answer}"))
            .to_owned();
        assert_eq!(answer["result"]["isError"], false, "{tool}: {answer}");
        serde_json::from_str(&text).unwrap_or_else(|_| json!(text.trim()))
    }
}
```

3. In `the_main_and_a_builder_do_their_job_over_their_mcp_tools_from_a_host_without_overlordds_state` replace the two `Mcp::start(&client, &url, &token(…))` calls with `Mcp::start(&url, &token(MAIN))` and `Mcp::start(&url, &token(ANN))`. Keep the `Session { … }.ok(&["msg", "register-all", …])` step and `client.assert_untouched()` (the registration still runs the `overlord` binary as a client).
4. If `cargo clippy` then reports an unused import in the file's `use std::io::{…}` line, remove exactly the unused names (`Recorder` and `Session` still use `BufRead`, `BufReader`, `Write`; check before editing).

- [ ] **Step 2: Run it against the live route (it passes before and after the deletion: that is the point)**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(remote_client::)'`
Expected: PASS.

- [ ] **Step 3: Delete the bridge and the verb**

1. `git rm crates/overlord/src/mcp_bridge.rs`
2. `crates/overlord/src/lib.rs`: delete the line `pub mod mcp_bridge;`.
3. `crates/overlord/src/cli/mod.rs`: delete the whole `registry.add_hidden("mcp", … )?;` block (#877 l.796-809, from `registry.add_hidden(` through the closing `)?;`), and change l.5 `Internal verbs (\`daemon\`, \`mcp\`, \`agent\`, …)` to `Internal verbs (\`daemon\`, \`omp\`, …)` (#877 already removed the `agent` verb; `daemon` and `omp` are the hidden top-level verbs left).
4. `crates/overlord/src/cli/access.rs`: delete the line `        | "mcp"` (l.31); keep `| "raven-mcp"` above it.
5. Bless the one golden that lists the registry's subcommands:

Run: `just golden-bless usage-no-verb`
Then: `git diff crates/overlord-testkit/goldens`
Expected: exactly one changed line in `cli/usage-no-verb/stderr`: `mcp, ` is gone from `[subcommands: …]`. Nothing else changes.

- [ ] **Step 4: Run the registry, goldens and access tests**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(/^(goldens|cli|remote_client)::/)'` and `cargo nextest run --locked -p overlord --lib -E 'test(access)'`
Expected: PASS. (`every_leaf_that_is_not_local_reaches_overlordd…` and the registry's "an access class for every leaf" checks prove no leaf lost or kept its class by accident.)

- [ ] **Step 5: Prove nothing references what is gone**

Run: `rg -n 'mcp_bridge|overlord mcp([^-]|$)|OVERLORD_EXE\} mcp([^-]|$)|MCP entry (runs|cannot)' --glob '!CHANGELOG.md' --glob '!docs/**' .`
Expected: no output except the README lines Task 7 rewrites (`README.md`: the `mcp.json` bullet of "Configure the agent", for `${OVERLORD_EXE} mcp`, and "MCP tools for sessions"). Any hit in `crates/`, `packaging/`, `extension/`, `scripts/`, `skills/`, `web/` is a missed reference: fix it here (Task 2 already rewrote the `OVERLORD_EXE` docs of `omp.rs` and `rpc/supervisor/`).
Then: `rg -n '"mcp"' crates packaging extension scripts`
Expected: hits only in `crates/overlord/src/msg/raven_mcp.rs` (raven's own `mcp` subcommand, unrelated), `crates/overlord/src/scout/fetch.rs` (a `Debug` field named `mcp`, unrelated) and the `omp.rs` test that writes the old stdio entry (Task 2). Any other hit is a missed reference.

- [ ] **Step 6: Commit**

```bash
git add -A crates/overlord/src crates/overlord/tests crates/overlord-testkit/goldens
git commit -m "refactor(mcp): remove the stdio bridge and the overlord mcp verb"
```

---

### Task 6: `just test-omp` acceptance through the http entry

Spec, Testing item 2: real omp lists Overlord's tools as commands through the `http` entry, one call runs the verb, and the `mcp.call` audit row is written; plus the empty server of `overlord omp` (the token it passes is the API token).

**Files:**
- Modify: `crates/overlord/tests/it/api_support/mod.rs` (two helpers, one `use`)
- Modify: `crates/overlord/tests/it/omp_real.rs` (module doc, imports, helpers, two tests)
- Modify: `justfile` (the `test-omp` doc string)

**Interfaces:**
- Consumes: `api_support::{Fixture, KEY, T0, TOKEN, app, audit_rows, send, As}` (existing); the managed entry written by `overlord::omp::ensure` (Task 2); the 405 from Task 1 (the audit assertion).
- Produces: `api_support::serve_loopback(router: Router) -> String` (the app served on `127.0.0.1:<port>`, its URL) and `api_support::register_mail(f: &Fixture, router: &Router)` (mail registered for the fixture's workspace, as `api_mcp::the_mail_tools_speak_as_the_caller` does inline); in `omp_real.rs`, `struct RpcOmp`, `start_omp(url, token) -> RpcOmp` and `tool_result_text`; tests `omp_real_lists_a_sessions_overlord_tools_as_commands_and_runs_one_over_http` and `omp_real_sees_an_empty_overlord_server_with_the_api_token`, both selected by `just test-omp` (`test(omp_real)`).

- [ ] **Step 1: Add the two helpers to `api_support`**

In `crates/overlord/tests/it/api_support/mod.rs` add the import `use overlord::store::tokens::mint_session_token;` next to the other `overlord::store::…` imports (l.26-27), and append after `app` (l.533-536):

```rust
/// `router` served on a loopback port until the test's runtime ends: its URL, `http://127.0.0.1:<port>`.
pub async fn serve_loopback(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    url
}

/// Mail registered for the fixture's workspace, as the mail tools' own tests do: its model set, then `msg
/// register-all` as Lead.
pub async fn register_mail(f: &Fixture, router: &Router) {
    f.open_db()
        .conn()
        .execute("UPDATE workspaces SET model='m' WHERE key=?", [KEY])
        .unwrap();
    let lead = As::Header(format!(
        "Bearer {}",
        mint_session_token(&f.open_db(), KEY, "Lead", T0).unwrap()
    ));
    let body = json!({"argv": ["msg", "register-all"]}).to_string();
    let said = send(router, Method::POST, "/api/verb", &lead, Some(&body))
        .await
        .json();
    assert_eq!(said["code"], 0, "{said}");
}
```

- [ ] **Step 2: Write the acceptance tests (they fail until the entry is http, which Task 2 did: they should pass on first run; the failing run is the sanity check below)**

In `crates/overlord/tests/it/omp_real.rs`:

1. Module doc: replace its first sentence with: `` The contained omp against the real binary (`just test-omp`): Overlord's extensions load, a 300-tool MCP server's schemas stay out of the request, a one-shot call (`omp -p`) answers bare, the catalog is omp's listing, and overlordd's own tools reach omp through the managed `http` entry (listed as commands, one call run and audited, an empty server for a caller that is no session). ``
2. Imports: `overlord_testkit::fake_anthropic::{self, FakeAnthropic}` is already imported. Change `use tokio::process::{ChildStdout, Command};` to `use tokio::process::{Child, ChildStdin, ChildStdout, Command};`, and add the lines below. The file already imports `overlord::model::{Omp, OneShot}` (the one-shot tests), so the rpc-ui driver below is `RpcOmp`, never `Omp`:

```rust
use crate::api_support::{
    As, Fixture, KEY, T0, TOKEN, app, audit_rows, register_mail, send, serve_loopback,
};
use axum::http::Method;
use overlord::store::tokens::mint_session_token;
```

3. Append at the end of the file:

```rust
/// A contained omp over rpc-ui whose `overlord` MCP server is the managed `http` entry. `url` and `token` are the two
/// variables its environment gives the entry's placeholders: what `bind::session_env` gives a session, or what
/// `overlord omp` gives the user's. No Overlord extension loads; its provider is a fake that answers `ok` until scripted.
struct RpcOmp {
    _child: Child,
    stdin: ChildStdin,
    lines: tokio::io::Lines<BufReader<ChildStdout>>,
    fake: FakeAnthropic,
    _reopen: Reopen,
    _tmp: TempDir,
}

async fn start_omp(url: &str, token: &str) -> RpcOmp {
    let tmp = TempDir::new().unwrap();
    let (env, agent, reopen) = contained(&tmp);
    let env = env.with("OVERLORD_URL", url).with("OVERLORD_TOKEN", token);
    let fake = FakeAnthropic::start().await;
    fake.write_models_yml(&agent, "fake", &["m"]);
    let launch = overlord::omp::ensure(&env, env!("CARGO_BIN_EXE_overlord"), false).unwrap();
    let mut cmd = Command::new(&launch.argv[0]);
    cmd.args(&launch.argv[1..])
        .args(["--mode", "rpc-ui", "--no-ui", "--model", "fake/m"])
        .env_clear()
        .envs(env.vars())
        .envs(&launch.env)
        .current_dir(tmp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for name in &launch.unset {
        cmd.env_remove(name);
    }
    let mut child = cmd.spawn().unwrap();
    let stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    frame_where(&mut lines, "ready", |f| f["type"] == "ready").await;
    RpcOmp {
        _child: child,
        stdin,
        lines,
        fake,
        _reopen: reopen,
        _tmp: tmp,
    }
}

impl RpcOmp {
    /// One prompt, its `prompt_result` waited for.
    async fn prompt(&mut self, id: &str, message: &str) {
        let line = format!(
            "{}\n",
            json!({"type": "prompt", "id": id, "message": message})
        );
        self.stdin.write_all(line.as_bytes()).await.unwrap();
        frame_where(&mut self.lines, "prompt_result", |f| {
            f["type"] == "prompt_result" && f["id"] == id
        })
        .await;
    }

    /// The requests of an agent turn (those that carry tools), in order.
    fn turns(&self) -> Vec<fake_anthropic::Recorded> {
        self.fake
            .messages()
            .into_iter()
            .filter(|m| !names(&m.body, "tools").is_empty())
            .collect()
    }
}

/// The text of the tool result a request carries as its last message.
fn tool_result_text(body: &Value) -> Option<String> {
    let last = body["messages"].as_array()?.last()?;
    let block = last["content"]
        .as_array()?
        .iter()
        .find(|b| b["type"] == "tool_result")?;
    Some(match &block["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        other => other.to_string(),
    })
}

#[ignore = "runs the real omp: just test-omp"]
#[tokio::test(flavor = "multi_thread")]
async fn omp_real_lists_a_sessions_overlord_tools_as_commands_and_runs_one_over_http() {
    if !omp_usable() {
        return;
    }
    let f = Fixture::new();
    let router = app(f.deps());
    let url = serve_loopback(router.clone()).await;
    register_mail(&f, &router).await;
    let token = mint_session_token(&f.open_db(), KEY, "Ann", T0).unwrap();

    let mut omp = start_omp(&url, &token).await;
    omp.prompt("p1", "hi").await;
    let turns = omp.turns();
    let first = &turns[0].body;
    // Ann is a builder: her role's tools are listed as commands (never as request tools), not the main session's.
    let system = first["system"].to_string();
    assert!(system.contains("mcp__overlord_msg_inbox"), "msg_inbox is not a command");
    assert!(system.contains("mcp__overlord_merge_enqueue"), "merge_enqueue is not a command");
    assert!(!system.contains("mcp__overlord_pin_add"), "a main-session tool is listed");
    let request_tools = names(first, "tools");
    assert!(
        request_tools.iter().all(|t| !t.contains("mcp__overlord")),
        "an overlord tool is a request tool: {request_tools:?}"
    );

    // One call, as the model makes it: a `bash` call of the tool's command. The tool names of the request carry the
    // provider's own spelling of `bash`, so the call is named from them.
    let bash = request_tools
        .into_iter()
        .find(|t| t.ends_with("bash"))
        .expect("a bash tool in the request");
    omp.fake.push(fake_anthropic::message(
        &[json!({"type": "tool_use", "id": "t1", "name": bash,
                 "input": {"command": "mcp__overlord_msg_inbox"}})],
        "tool_use",
    ));
    omp.fake.push(fake_anthropic::text("read it"));
    omp.prompt("p2", "check the mail").await;
    let result = omp
        .fake
        .messages()
        .iter()
        .find_map(|m| tool_result_text(&m.body))
        .expect("a request carried the tool's result");

    // The verb's own stdout, as the session.
    let who = As::Header(format!("Bearer {token}"));
    let body = json!({"argv": ["msg", "inbox", "--session", "Ann"]}).to_string();
    let ran = send(&router, Method::POST, "/api/verb", &who, Some(&body))
        .await
        .json();
    assert_eq!(ran["code"], 0, "{ran}");
    // omp may frame the command's output; the verb's own stdout is in it.
    let stdout = ran["stdout"].as_str().unwrap().trim();
    assert!(!stdout.is_empty(), "{ran}");
    assert!(result.contains(stdout), "{result:?} lacks {stdout:?}");

    let rows = audit_rows(&f.open_db());
    let call = rows
        .iter()
        .find(|r| r.1 == "mcp.call" && r.2.as_deref() == Some("msg_inbox"))
        .unwrap_or_else(|| panic!("no mcp.call row: {rows:?}"));
    assert!(
        call.0.as_deref().is_some_and(|s| s.contains("Ann")),
        "{call:?}"
    );
    // omp's GET listener probe was answered 405: no refused read reached the audit trail.
    assert!(
        rows.iter()
            .all(|r| !(r.1 == "read" && r.2.as_deref() == Some("/api/mcp"))),
        "{rows:?}"
    );
}

#[ignore = "runs the real omp: just test-omp"]
#[tokio::test(flavor = "multi_thread")]
async fn omp_real_sees_an_empty_overlord_server_with_the_api_token() {
    if !omp_usable() {
        return;
    }
    let f = Fixture::new();
    let url = serve_loopback(app(f.deps())).await;
    // What `overlord omp` passes an omp that is no session: overlordd's URL and the API token.
    let mut omp = start_omp(&url, TOKEN).await;
    omp.prompt("p1", "hi").await;
    let turns = omp.turns();
    let system = turns[0].body["system"].to_string();
    // Connected (its instructions reached the prompt: no 401), and offering nothing.
    assert!(system.contains("this caller is none, so it has none"), "no overlord instructions");
    assert!(!system.contains("mcp__overlord_"), "an overlord tool is listed");
}
```

- [ ] **Step 3: Run the acceptance with the real omp**

Run: `just test-omp`
Expected: PASS for the five tests #877 already has and both new ones (`OVERLORD_REQUIRE_OMP=1` makes a missing omp a failure, not a skip). Each new test takes a few seconds. The five older tests now start omp with an `overlord` entry whose `${OVERLORD_URL}` and `${OVERLORD_TOKEN}` their `contained()` environment leaves unset: omp reports that one server as failed and goes on (the case of Deviation 4). If one of them fails because of it, stop and report rather than giving `contained()` the variables.
Sanity check that the first new test exercises the http entry (optional, once): temporarily set `MCP_URL` in `crates/overlord/src/omp.rs` to `"${OVERLORD_URL}/nope"` and re-run `just test-omp`; both new tests must FAIL (no `mcp__overlord_msg_inbox` command / no instructions). Revert the change.

- [ ] **Step 4: Update the recipe's doc string**

In `justfile` replace the `[doc(...)]` of `test-omp` with:
`[doc("The contained omp against the real omp binary: extensions load, MCP schemas stay out of the request, overlordd's tools reach it over the http entry")]`

- [ ] **Step 5: Run the non-omp suite for the touched test files**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(api_mcp::) | test(api_mcp_auth::) | test(omp_contained::)'`
Expected: PASS (the ignored `omp_real` tests are skipped here; `api_support` compiles with its new helpers).

- [ ] **Step 6: Commit**

```bash
git add crates/overlord/tests/it/api_support/mod.rs crates/overlord/tests/it/omp_real.rs justfile
git commit -m "test(omp): real omp lists overlord's tools as commands over the http entry and runs one"
```

---

### Task 7: README, FEATURES, and the full gates

**Files:**
- Modify: `README.md` (five places, below; #877's line numbers, PR 1 moves them)
- Modify: `docs/FEATURES.md:151`

**Interfaces:**
- Consumes: the behaviour of Tasks 1, 2, 4 and 5.
- Produces: docs only.

- [ ] **Step 1: README, Configure the agent: the `mcp.json` bullet**

Replace the bullet that starts `- **\`mcp.json\`** lists the sessions' other MCP servers.` (#877 l.123-125, three lines) with the bullet below. Its last sentence must keep ending `and moves a \`servers\` list to \`mcpServers\`, the only key omp reads.`: PR 3 appends after that sentence, by its text.

```markdown
- **`mcp.json`** lists the sessions' other MCP servers. Overlord keeps its own `overlord` entry there, the sessions'
  tools ([MCP tools](#mcp-tools-for-sessions)): `{"type": "http", "url": "${OVERLORD_URL}/api/mcp", "headers":
  {"Authorization": "Bearer ${OVERLORD_TOKEN}"}}`, overlordd's own `POST /api/mcp`, both variables filled by omp from
  the session's environment. Settings → MCP logins does not list it: it takes the session's token, never a login.
  Overlord writes that entry at each omp start, and moves a `servers` list to `mcpServers`, the only key omp reads.
```

- [ ] **Step 2: README, `overlord omp`**

In the `### omp` paragraph beginning `` `overlord omp` opens the contained omp's terminal UI `` (#877 l.137-139), insert the sentences below between `(Settings → MCP logins, \`overlord mcp-auth\`).` and its inline ` Code: \`src/omp.rs\`, …` clause. Leave both as they are: PR 3 rewrites the first by its text, and PR 1 may have edited the paragraph around them.

```markdown
It gives omp `OVERLORD_URL` and `OVERLORD_TOKEN` for the `overlord` entry of `mcp.json`: the shell's own when it holds
both, else overlordd's URL with the API token in `$OVERLORD_STATE_DIR/api-token` (neither when no overlordd ever ran
on the host: omp then reports that one server as failed). That omp is no session, so `/api/mcp` lists it no tool: its
`overlord` server is empty.
```

- [ ] **Step 3: README, How the pieces talk**

In "The daemon and its HTTP API" (#877 l.157-158), replace `A session's client token,\nminted at its spawn, runs its verbs through \`POST /api/verb\` and opens only the live-check reads` with `A session's client token,\nminted at its spawn, runs its verbs through \`POST /api/verb\` and \`POST /api/mcp\` and opens only the live-check reads`.

Replace the "MCP tools for sessions" section body (#877 l.179-185, from `Each session's tools are named` through `Code: \`src/cli/tools.rs\`, \`src/api/routes/mcp.rs\`, \`src/mcp_bridge.rs\`.`) with:

```markdown
Each session's tools are named `mcp__overlord_<verb>`. `POST /api/mcp` (Streamable HTTP: JSON answers, no session id;
`GET` and `DELETE` answer 405, which a session's token may send, unaudited) serves a session token its profile's
curated catalogue: `tools/list`, and `tools/call` through `POST /api/verb`'s dispatcher, the tool's text being the
verb's stdout. omp reaches it through its `overlord` entry in `mcp.json`, with `OVERLORD_URL` and the session's
`OVERLORD_TOKEN`; any other token (the API token, the user's client token) gets an empty server, not a refusal. omp
presents the tools as bash commands, not as request schemas. The merge guard refuses those verbs in a session's shell
(rule `overlord-tool`).

Code: `src/cli/tools.rs`, `src/api/routes/mcp.rs`.
```

- [ ] **Step 4: FEATURES and the test table**

In `docs/FEATURES.md` l.151, after `Settings › MCP logins lists the HTTP servers of \`<agent dir>/mcp.json\`` add ` (Overlord's own \`overlord\` entry excepted)`; leave the rest of the bullet. (PR 3 replaces this whole bullet and, as its plan stands, drops the parenthesis: reported to PR 3, not handled here.)

In `README.md`, "Develop and test", the `just test-omp` row: replace `overlord's extensions load, and the MCP servers' tools stay commands rather than schemas in the request` with `overlord's extensions load, the MCP servers' tools stay commands rather than schemas in the request, and overlordd's own tools reach it over the \`http\` entry (listed as commands, one call run and audited; an empty server for a caller that is no session)`.

- [ ] **Step 5: Run every gate**

Run, each to completion, in this order:

```bash
just check
just test
just web-gate
just test-omp
git diff --exit-code openapi.json
```

Expected: all exit 0; `just test` ends with `test: <n> s wall (budget 20 s)` under budget, the bun extension tests pass and `packaging/macos/supervise.test.sh` passes; `git diff --exit-code openapi.json` prints nothing (Task 1's plain `.route` is undocumented, so the document did not move). If `just check` reports an unused import (`remote_client.rs`, `omp_real.rs`), remove exactly that.

- [ ] **Step 6: Final grep**

Run: `rg -n 'mcp_bridge|overlord mcp([^-]|$)|OVERLORD_EXE\} mcp([^-]|$)|MCP entry (runs|cannot)' --glob '!CHANGELOG.md' --glob '!docs/**' .`
Expected: no output.

- [ ] **Step 7: Commit**

```bash
git add README.md docs/FEATURES.md
git commit -m "docs: overlord's MCP server is /api/mcp over http"
```

---

## Self-review

**Spec coverage (section 2, Delivery row 2, Testing item 2, Docs).**

| Spec requirement | Task |
|---|---|
| Managed entry becomes the http entry (exact JSON) | 2 |
| omp expands `${VAR}`; vars already in the session env | verified (facts 1, "Verified"), asserted by Task 6 |
| `overlord omp` sets URL + API token; non-session = empty server, no 401 | 4 (vars), 1 (route pinned for the API token), 6 (real omp) |
| Unchanged: catalogue, `run_for` dispatch, `mcp.call` row, guard `overlord-tool`, `tools.commands` | verified (facts 2, 6); Task 6 asserts names, listing as commands, the audit row |
| Removed: `mcp_bridge.rs`, the `overlord mcp` verb | 5 |
| Native agent (spec section 3) | already gone on #877; Task 3 records it |
| `test-omp`: tools as commands via http, one call, `mcp.call` row | 6 |
| README: MCP tools for sessions; Configure the agent | 7 |
| Boot order: children connect to `/api/mcp` only after the listener is bound (PR 1) | 0 (check), "Preconditions from other PRs" |

Additions beyond the spec, each justified under "Deviations from the spec": 405 for GET/DELETE and the gate's POST/GET/DELETE opening (Task 1), MCP logins skip (Task 2), trailing slash (Task 2), `overlord omp` without a token file (Task 4). The one check the spec leaves implicit, boot order, is Task 0.

**Placeholder scan:** no TBD/TODO; every code step carries its code; every command has an expected result.

**Type and name consistency:** `OVERLORD_SERVER`, `MCP_URL`, `MCP_AUTHORIZATION`, `managed_entry` (Task 2) are the names `managed_entry`, `mcp_auth/config.rs`'s filter and the tests use (PR 3's Task 0 greps `OVERLORD_SERVER` and `MCP_AUTHORIZATION`); `Mcp::start(url, token)` (Task 5) matches both callers; `serve_loopback`/`register_mail` (Task 6) match their two uses; `RpcOmp`/`start_omp` (Task 6) do not collide with `overlord::model::Omp`, which `omp_real.rs` imports.

## Open risks

- **Boot order.** Task 0 verifies the PR 1 order; what remains is the window between the bind and `daemon.run` serving (connections queue in the kernel's listen backlog), during which an omp's first POST waits instead of failing. A relaunch before the bind, were PR 1 ever reordered, would leave every resumed session without `overlord` tools until its next restart.
- **[INFERENCE] omp may serve a cached `overlord` tool list to a relaunched session.** omp's store keeps list results of a handshake-era server for 30 days and answers `stale-ok` requests from it without contacting the server (omp docs, `mcp-runtime-lifecycle.md`, "Store" and "Lazy start"); its identity includes the `Authorization` header, i.e. the session token. A fresh spawn mints a new token (`swarm/launch.rs`: `mint_session_token`), hence a new identity; a boot relaunch reuses the stored spawn env. Whether the overlay's `mcp.shared: false` (in-process host) keeps that store across omp processes was not verified read-only. If it does, a relaunched session can show its previous run's tool list until its first call; the catalogue changes only with releases and the next fresh spawn starts clean. Accepted.
- **`overlord omp` puts the API bearer token in omp's environment.** That omp is the user's own terminal session (no Overlord extension, no guard), and the same token is readable by the user in `$OVERLORD_STATE_DIR/api-token`, but its `bash` tool and every process it starts inherit it. This is what the spec prescribes (section 2); a client token of the user's (`overlord client enroll`) would give the same empty server with less power, which would change the spec.
- **External `agent-skills` entry.** The comment of the deleted `mcp_bridge.rs` says an agent-skills repository ships an `overlord` entry (`mcp/servers.json`) running `overlord mcp`, which harnesses other than Overlord's omp read. It is not in this repository; after this PR it points at a verb that no longer exists. It must change to the http entry in that repository. Inside Overlord's omp the managed entry shadows it (native config wins by name).
- **`overlord omp` before overlordd's first start.** On a host with no `api-token` and no variables in the shell, `${OVERLORD_URL}` stays literal: omp lists the `overlord` server as failed at each start (Deviation 4). Accepted: everything else works, and the token exists from overlordd's first start on.
- **Scripted fake provider in the acceptance test.** `omp_real_lists_a_sessions…` pushes two scripted replies after its first turn; a request omp makes outside a turn (none observed with omp 19.4.3) would consume one and fail the test with "a request carried the tool's result" missing, not a false pass.
- **omp's era probe.** The route answers omp's `server/discover` with `-32601`, which omp 19.4.3 reads as "handshake-era server" and falls back from. A future omp that insisted on a modern answer would need `server/discover` served here; the new `omps_handshake_…` test pins today's answer.
- **`just golden-bless usage-no-verb` and PR 1.** PR 1 (session host removed) and this PR (`mcp` removed) rewrite the same `[subcommands: …]` line of that golden; whichever lands second re-blesses it on rebase.

## Hardening decisions

Choices made while hardening this plan without a user to ask; each is the conservative one consistent with the spec.

1. **What a session's token may send to `/api/mcp`.** Finding: the plan opened the gate to every method for a session. Options: (a) every method; (b) `POST`, `GET`, `DELETE`; (c) keep the gate and allowlist `GET /mcp` in `session_reads`. Choice: (b). Why: (a) turns a session's `PUT`/`PATCH` into an unaudited 404 where today it is a refused, audited read, a wider hole than omp's probe needs; (c) would write an `ok` read row at every omp start, the noise Task 1 removes. The transport specifies exactly `POST`, `GET` and `DELETE`.
2. **Other methods on `/api/mcp`.** Finding: the plan's doc claimed 405 for every method other than POST; `api/mod.rs` turns the 405 of every method router into `no_route`'s 404 (`.method_not_allowed_fallback`). Options: register every method on `no_stream`; document the truth. Choice: document it (`GET` and `DELETE` are 405, the rest as for any route). Why: the transport says nothing about other methods and a longer method list is more code for no consumer.
3. **Boot order.** Finding: the plan listed it only as an open risk. Options: enforce it here (move the relaunch); verify it here and stop when it fails; leave the risk. Choice: verify it as Task 0 and stop on failure. Why: the relaunch belongs to PR 1 (whose plan already states it); changing it here would conflict on rebase.
4. **Task 3 on #877.** Finding: the native agent's task (mount the same `http` server, `McpConfig::mount`, `agent_cmd::overlord_mcp`, `agent_mcp.rs`) targets code #877 deleted. Options: delete the task and renumber 4–7; keep the number as an explained empty task. Choice: keep the number. Why: PR 3's plan cites "PR 2 Task 2" and "PR 2 Task 6"; renumbering would silently re-point them.
5. **The real-omp comparison of the tool result.** Finding: `assert_eq!` against the verb's stdout would fail on any framing omp adds to a command's output. Choice: assert that the result contains the (non-empty) stdout. Why: the property under test is that the verb ran as the session and its stdout reached the model, not omp's formatting.
6. **Where the `overlord` filter lives on #877.** Finding: the plan filtered in `routes/mcp_auth.rs::http_servers`, which #877 moved to `mcp_auth/config.rs::http_servers`, shared by the logins list (`servers`) and the login lookup (`named`). Options: filter in `servers` only; filter in `http_servers`. Choice: `http_servers`, by name (`OVERLORD_SERVER`), pinned by a unit test with a literal `http` entry and by the `api_mcp_auth` fixture. Why: one filter covers both callers (a login can no more be started for `overlord` than listed), and PR 3's Task 0 requires the filter there.
7. **The real-omp driver's name.** Finding: `omp_real.rs` on #877 imports `overlord::model::Omp` (the one-shot runner), so the plan's `struct Omp` would not compile (E0255). Options: rename the import; rename the new struct. Choice: `RpcOmp`. Why: it leaves #877's tests untouched. PR 3's Precondition 12 lists `Omp` among the names PR 2 adds; reported to PR 3 (it only constrains which names PR 3 may add).
8. **Docs that said omp's MCP entry runs `OVERLORD_EXE`.** Finding: `omp.rs`'s `OVERLORD_EXE_VAR` doc and the supervisor's `overlord_exe` doc and warning describe the stdio entry this PR removes. Options: leave them to PR 3, which gives `OVERLORD_EXE` its next use; reword them here. Choice: reword here (Task 2), keep the variable. Why: they turn false in this PR; PR 3's header command needs the variable, so it stays.
9. **Wording PR 3 edits by its text.** Choice: Task 4 keeps the sentence "Its MCP logins are omp's own (its `agent.db`)." in `cli/omp.rs`; Task 7 keeps the `mcp.json` bullet ending "…and moves a `servers` list to `mcpServers`, the only key omp reads." and leaves "(Settings → MCP logins, `overlord mcp-auth`)." whole in `### omp`. Why: PR 3's Tasks 4 and 6 find those sentences verbatim.
10. **The wire facts on omp 19.4.4.** Finding: the omp installed now is 19.4.4; the wire sequence (fact 1) was observed on 19.4.3 while planning against `main`. Choice: not re-run read-only here. Why: #877 changed neither the route nor the entry's transport, PR 3 observed 19.4.4 running an `http` entry with an `Authorization` header end to end, and Task 6 runs the real omp against the real route before this PR merges.
